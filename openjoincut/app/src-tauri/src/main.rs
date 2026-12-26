// 防止 release 构建时弹出控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod mpv;
mod presets;
mod project;
mod recovery;
mod capture_cmd;
mod split_cmd;
mod batch_cmd;
mod agent;
mod transfer;
mod dependencies;
mod timing_cmd;
mod preferences;
mod player_controls;
#[cfg(feature = "qa")]
mod qa;

use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use openjoincut_engine::{
    command::EncodeOptions,
    hw,
    plan::{self, FileAction, Mode, Strategy, TargetOverride},
    probe, smart_merge, CancelToken, MergeOptions,
};

/* ----------------------------- 状态 ----------------------------- */

#[derive(Default)]
struct AppState {
    agent:agent::Control,
    preferences: Mutex<preferences::Preferences>,
    closing: std::sync::atomic::AtomicBool,
    workspace: Mutex<project::WorkspaceState>,
    project_guard: std::sync::atomic::AtomicBool,
    project_exit_confirmed: std::sync::atomic::AtomicBool,
    cancel: Mutex<Option<CancelToken>>,
    preview: Mutex<Option<mpv::Player>>,
    /// 原生子窗口（必须在 UI 线程创建，所以与 mpv 实例分开存）
    preview_window: Mutex<Option<mpv::ChildWindow>>,
    /// 硬件编码器探测结果缓存（探测要试跑 8 次 ffmpeg，绝不能每次规划都跑）
    hw: std::sync::OnceLock<hw::Hardware>,
    /// 关键帧缓存：路径 → 时间戳列表（切换文件时避免重复扫描）
    keyframes: Mutex<std::collections::HashMap<String, Vec<f64>>>,
}

/// Keep ownership until the worker has actually exited, including preflight errors.
struct JobGuard<'a>(&'a Mutex<Option<CancelToken>>);
impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.0.lock() { *slot = None; }
    }
}
impl AppState {
    fn begin_job(&self) -> Result<(CancelToken, JobGuard<'_>), String> {
        let mut slot = self.cancel.lock().map_err(|_| "状态锁失效".to_string())?;
        if slot.is_some() { return Err("已有任务在运行".into()); }
        let token = CancelToken::new();
        *slot = Some(token.clone());
        Ok((token, JobGuard(&self.cancel)))
    }
}

#[cfg(test)]
mod job_tests {
    use super::*;
    #[test]
    fn failed_preflight_releases_job_slot() {
        let state = AppState::default();
        let result: Result<(), String> = (|| {
            let (_token, _job) = state.begin_job()?;
            Err("probe failed".into())
        })();
        assert!(result.is_err());
        assert!(state.begin_job().is_ok());
    }
    #[test]
    fn cancelling_does_not_allow_overlapping_workers() {
        let state = AppState::default();
        let (token, job) = state.begin_job().unwrap();
        token.cancel();
        assert!(state.begin_job().is_err());
        drop(job);
        assert!(state.begin_job().is_ok());
    }
}

/* ----------------------------- DTO ----------------------------- */

#[derive(Serialize)]
struct VideoDto {
    codec: String,
    profile: String,
    width: u32,
    height: u32,
    pix_fmt: String,
    fps: f64,
    extradata_size: i64,
    rotate: i32,
}

#[derive(Serialize)]
struct AudioDto {
    codec: String,
    channels: u32,
    sample_rate: u32,
}

#[derive(Serialize)]
struct FileDto {
    path: String,
    name: String,
    duration: f64,
    video: VideoDto,
    audio: Option<AudioDto>,
    audio_tracks: Vec<probe::AudioTrack>,
    action: Option<String>,
}

#[derive(Serialize)]
struct PlanDto {
    playback_reason: Option<String>,
    strategy: String,
    smart_strategy: String,
    fast_available: bool,
    fast_reason: Option<String>,
    audio: String,
    audio_compatibility:bool,
    encoder: String,
    width: u32,
    height: u32,
    fps: f64,
    pix_fmt: String,
    files: Vec<FileDto>,
}

#[derive(Serialize)]
struct HwDto {
    h264: Option<String>,
    hevc: Option<String>,
    family: Option<String>,
    gpu_decode: Option<String>,
    is_cpu: bool,
    tone_map_available: bool,
}

#[derive(Serialize)]
struct MergeSummaryDto {
    diagnostics: Option<serde_json::Value>,
    strategy: String,
    output: String,
    elapsed_ms: u64,
    transcoded: Vec<String>,
    output_bytes: u64,
    cancelled: bool,
}

#[derive(Deserialize, Default)]
struct TargetReq {
    base_index: Option<usize>,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<f64>,
    codec: Option<String>,
}

#[derive(Deserialize)]
struct MergeRequest {
    #[serde(default)]execution:openjoincut_engine::staging::Execution,
    #[serde(default)]
    encoding_profile: String,
    #[serde(default)]
    sources: Vec<probe::SourceOptions>,
    #[serde(default)]
    picture: openjoincut_engine::picture::Picture,
    #[serde(default)]
    repair_bframes: bool,
    #[serde(default)]
    repair_policy: openjoincut_engine::RepairPolicy,
    #[serde(default)]
    retry_audio_compatibility: bool,
    paths: Vec<String>,
    output: String,
    mode: String,
    quality: Option<u32>,
    bitrate_kbps: Option<u32>,
    audio_bitrate_kbps: Option<u32>,
    gpu_decode: Option<bool>,
    tone_map: Option<bool>,
    hw: Option<String>,
    threads: Option<u32>,
    /// 播放速度倍率（1.0/None = 不变速）
    speed: Option<f64>,
    #[serde(default)]
    target: Option<TargetReq>,
}

/* --------------------------- 工具函数 --------------------------- */

/// 用户指定的 ffmpeg 路径（优先于环境变量）
static FFMPEG_OVERRIDE: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

fn ffmpeg_bin() -> String {
    if let Ok(g) = FFMPEG_OVERRIDE.read() {
        if let Some(p) = g.as_ref().filter(|p| !p.trim().is_empty()) {
            return p.clone();
        }
    }
    dependencies::ffmpeg()
}

#[tauri::command]
fn set_ffmpeg_path(path: Option<String>) -> Result<(), String> {
    let mut g = FFMPEG_OVERRIDE.write().map_err(|_| "锁失效".to_string())?;
    *g = path.filter(|p| !p.trim().is_empty());
    Ok(())
}

fn parse_mode(s: &str) -> Mode {
    Mode::parse(s).unwrap_or(Mode::Auto)
}

fn to_file_dto(m: &openjoincut_engine::MediaInfo) -> FileDto {
    let name = Path::new(&m.file)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| m.file.clone());
    FileDto {
        path: m.file.clone(),
        audio_tracks: m.audio_tracks.clone(),
        name,
        duration: m.duration,
        video: VideoDto {
            codec: m.video.codec.clone(),
            profile: m.video.profile.clone(),
            width: m.video.width,
            height: m.video.height,
            pix_fmt: m.video.pix_fmt.clone(),
            fps: m.video.fps,
            extradata_size: m.video.extradata_size,
            rotate: m.video.rotate,
        },
        audio: m.audio.as_ref().map(|a| AudioDto {
            codec: a.codec.clone(),
            channels: a.channels,
            sample_rate: a.sample_rate,
        }),
        action: None,
    }
}

fn hardware_for(ffmpeg: &str, forced: Option<&str>) -> hw::Hardware {
    match forced {
        None | Some("auto") => hw::detect(ffmpeg),
        Some("cpu") => hw::Hardware::cpu(),
        Some(f) => hw::Hardware::forced(f),
    }
}

/// 带缓存的硬件探测：auto 只探测一次
fn hardware_cached(state: &AppState, ffmpeg: &str, forced: Option<&str>) -> hw::Hardware {
    match forced {
        Some(f) if f != "auto" => hardware_for(ffmpeg, Some(f)),
        _ => state.hw.get_or_init(|| hw::detect(ffmpeg)).clone(),
    }
}

fn to_override(t: Option<&TargetReq>) -> Option<TargetOverride> {
    t.map(|t| TargetOverride {
        base_index: t.base_index,
        width: t.width,
        height: t.height,
        fps: t.fps,
        pix_fmt: None,
        codec: t.codec.clone(),
    })
}

/* --------------------------- Commands --------------------------- */

#[tauri::command]
async fn hw_info(state: State<'_, AppState>) -> Result<HwDto, String> {
    let ffmpeg = ffmpeg_bin();
    let h = hardware_cached(&state, &ffmpeg, None);
    let filters = openjoincut_engine::proc::command(&ffmpeg).args(["-hide_banner", "-filters"]).output()
        .ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let has_filter = |name: &str| filters.lines().any(|line| line.split_whitespace().nth(1) == Some(name));
    Ok(HwDto {
        tone_map_available: has_filter("zscale") && has_filter("tonemap"),
        is_cpu: h.is_cpu(),
        h264: h.h264,
        hevc: h.hevc,
        family: h.family,
        gpu_decode: h.gpu_decode,
    })
}

#[tauri::command]
async fn probe_files(paths: Vec<String>) -> Result<Vec<FileDto>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let ffprobe = probe::ffprobe_from_ffmpeg(&ffmpeg_bin());
    // 并发探测（每次 ffprobe 约 100~300ms，串行 10 个文件就是 2~3 秒）
    const MAX_PAR: usize = 8;
    let mut out: Vec<FileDto> = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(MAX_PAR) {
        let handles: Vec<_> = chunk
            .iter()
            .map(|p| {
                let fp = ffprobe.clone();
                let p = p.clone();
                std::thread::spawn(move || {
                    // 先查存在性：不存在的路径交给 ffprobe 会报出莫名其妙的
                    // 「Illegal byte sequence」（中文路径的编码回退），用户看不懂
                    let meta = std::fs::metadata(&p).map_err(|_| format!("文件不存在: {p}"))?;
                    if meta.len() == 0 {
                        return Err(format!("文件为空（0 字节）: {p}"));
                    }
                    probe::probe(&fp, &p)
                        .map(|m| to_file_dto(&m))
                        .map_err(|e| e.to_string())
                })
            })
            .collect();
        for h in handles {
            out.push(h.join().map_err(|_| "探测线程崩溃".to_string())??);
        }
    }
    Ok(out)
}

#[tauri::command]
async fn plan_preview(
    state: State<'_, AppState>,
    paths: Vec<String>,
    sources: Option<Vec<probe::SourceOptions>>,
    mode: String,
    target: Option<TargetReq>,
    operation: Option<String>,
    picture: Option<openjoincut_engine::picture::Picture>,
    speed: Option<f64>,
    tone_map: Option<bool>,
    ext: Option<String>,
    hw: Option<String>,
    encoding_profile:Option<String>,
    repair_bframes:Option<bool>,
    repair_policy:Option<openjoincut_engine::RepairPolicy>,
) -> Result<PlanDto, String> {
    if paths.is_empty() {
        return Err("没有输入文件".into());
    }
    let ffmpeg = ffmpeg_bin();
    let ffprobe = probe::ffprobe_from_ffmpeg(&ffmpeg);

    let mut inputs = Vec::with_capacity(paths.len());
    let sources = sources.unwrap_or_default();
    if !sources.is_empty() && sources.len()!=paths.len() { return Err("素材设置数量不匹配".into()); }
    for (index,p) in paths.iter().enumerate() {
        let mut info=probe::probe(&ffprobe,p).map_err(|e| e.to_string())?;
        if let Some(source)=sources.get(index) { source.apply(&mut info)?; }
        inputs.push(info);
    }

    let hardware = hardware_cached(&state, &ffmpeg, hw.as_deref());
    let ov = to_override(target.as_ref());
    let ext = ext.as_deref().unwrap_or("mp4");
    let picture = picture.unwrap_or_default(); picture.validate()?;
    let timeline = matches!(operation.as_deref(), Some("cut" | "split"));
    let tone_map = tone_map.unwrap_or(false) && !timeline;
    let fast_reason = if inputs.iter().any(|i|i.picture_override.as_ref().unwrap_or(&picture).active()) { Some("旋转或翻转画面需要重新编码".into()) } else if timeline { plan::fast_timeline_reason(&inputs, ov.as_ref(), speed, ext) }
        else { plan::fast_mode_reason(&inputs, ov.as_ref(), speed, tone_map, ext) };
    // 截取/分割的智能模式保留帧精确边界，实际使用编码模式。
    let smart_mode = if timeline { plan::Mode::Encode } else { plan::Mode::Auto };
    let repair=repair_bframes.unwrap_or(false)&&!timeline;let policy=repair_policy.unwrap_or_default();
    let smart = openjoincut_engine::picture::compatibility_plan(&inputs, smart_mode, &hardware, ov.as_ref(), speed, tone_map, ext, &picture,repair,policy)?;
    let mode = parse_mode(&mode);
    let p = if mode == plan::Mode::Auto || (mode == plan::Mode::Copy && fast_reason.is_some()) {
        smart.clone()
    } else {
        openjoincut_engine::picture::compatibility_plan(&inputs, mode, &hardware, ov.as_ref(), speed, tone_map, ext, &picture,repair,policy)?
    };
    openjoincut_engine::command::validate_profile(&inputs,&p.target,encoding_profile.as_deref().unwrap_or(""))?;
    let copying = p.strategy == plan::Strategy::CopyConcat;
    let audio_compatibility=copying&&repair&&policy!=openjoincut_engine::RepairPolicy::Lossless&&plan::copy_stream_reason(&inputs,ext).is_some();
    let audio = if inputs.iter().all(|i|i.audio.is_none()) { "无音频".into() } else if audio_compatibility {"AAC · 2Ch · 48 KHz（必要时兼容编码）".into()}else if copying {
        inputs[0].audio.as_ref().map(|a| format!("{} · {}Ch · {} KHz · 原样拷贝", a.codec, a.channels, a.sample_rate / 1000))
            .unwrap_or_else(|| "无音频".into())
    } else { "AAC · 2Ch · 48 KHz（需要时补静音）".into() };

    let files = inputs
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let mut dto = to_file_dto(m);
            dto.action = Some(p.actions[i].as_str().to_string());
            dto
        })
        .collect();

    Ok(PlanDto {
        playback_reason: p.playback_reason.clone(),
        strategy: p.strategy.as_str().to_string(),
        smart_strategy: smart.strategy.as_str().to_string(),
        fast_available: fast_reason.is_none(),
        fast_reason,
        audio,
        audio_compatibility,
        encoder: if copying { format!("{} · 原样拷贝", inputs[0].video.codec.to_uppercase()) } else { p.target.encoder.clone() },
        width: if copying { inputs[0].video.width } else { p.target.video.width },
        height: if copying { inputs[0].video.height } else { p.target.video.height },
        fps: if copying { inputs[0].video.fps } else { p.target.video.fps },
        pix_fmt: if copying { inputs[0].video.pix_fmt.clone() } else { p.target.video.pix_fmt.clone() },
        files,
    })
}

#[tauri::command]
async fn start_merge(
    app: AppHandle,
    state: State<'_, AppState>,
    req: MergeRequest,
) -> Result<MergeSummaryDto, String> {
    if req.paths.is_empty() {
        return Err("没有输入文件".into());
    }

    let (token, _job) = state.begin_job()?;

    let ffmpeg = ffmpeg_bin();
    let hardware = hardware_cached(&state, &ffmpeg, req.hw.as_deref());

    let audio_retry = req.retry_audio_compatibility;
    let mode = parse_mode(&req.mode);
    let offer_audio_retry = !audio_retry && mode != plan::Mode::Encode
        && (!req.repair_bframes || req.repair_policy == openjoincut_engine::RepairPolicy::Lossless);
    let opts = MergeOptions {
        sources: req.sources,
        repair_bframes: audio_retry || req.repair_bframes,
        repair_policy: if audio_retry { openjoincut_engine::RepairPolicy::Audio } else { req.repair_policy },
        no_overwrite: audio_retry,
        stage:Some(openjoincut_engine::StageCallback::new({let app=app.clone();move |stage|{let _=app.emit("merge-stage",stage);}})),
        mode: if audio_retry { plan::Mode::Copy } else { mode },
        encode: EncodeOptions {
            encoding_profile: req.encoding_profile.clone(),
            picture: req.picture.clone(),
            quality: req.quality,
            bitrate_kbps: req.bitrate_kbps,
            audio_bitrate_kbps: req.audio_bitrate_kbps,
            gpu_decode: req.gpu_decode.unwrap_or(false),
            hw_family: hardware.family.clone(),
            tone_map: req.tone_map.unwrap_or(false),
            threads: req.threads,
            speed: req.speed,
        },
        hardware: Some(hardware),
        target_override: to_override(req.target.as_ref()),
        cancel: Some(token.clone()),
        ..Default::default()
    };

    let paths = req.paths.clone();
    let output = req.output.clone();let execution=req.execution;
    let app_p = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let started=std::time::Instant::now();let mut transit=crate::transfer::prepare(&app_p,&execution,&paths,&output,&token)?;
        let sources=transit.as_ref().map(|t|t.record.copies.clone()).unwrap_or(paths);
        let local=if let Some(t)=transit.as_mut(){t.local_output(&output)?}else{output.clone()};
        let mut opts=opts;if let Some(t)=transit.as_ref(){opts.work_dir=Some(t.record.root.clone().into());}
        let mut last = -1i32;
        let mut result=smart_merge(&ffmpeg, &sources, &local, &opts, |p| {
            let pct = (p * 100.0).round() as i32;if pct != last {last = pct;let _ = app_p.emit("merge-progress", pct);}
        })?;
        if let Some(t)=transit.as_mut(){t.ready(&[result.output.clone()],&output)?;let finished=crate::transfer::finish(&app_p,t,&ffmpeg,&token)?;result.output=finished.outputs[0].clone();let mut d=result.diagnostics.unwrap_or_else(||serde_json::json!({}));d["transfer"]=serde_json::to_value(finished).unwrap();result.diagnostics=Some(d);}
        result.elapsed_ms=started.elapsed().as_millis();Ok::<_,openjoincut_engine::MergeError>(result)
    })
    .await
    .map_err(|e| format!("任务调度失败: {e}"))?;

    match result {
        Ok(r) => {
            let output_bytes = std::fs::metadata(&r.output).map(|m| m.len()).unwrap_or(0);
            let _ = app.emit("merge-done", &r.output);
            Ok(MergeSummaryDto {
                diagnostics: r.diagnostics,
                strategy: r.strategy.as_str().to_string(),
                output: r.output,
                elapsed_ms: r.elapsed_ms as u64,
                transcoded: r.transcoded,
                output_bytes,
                cancelled: false,
            })
        }
        Err(openjoincut_engine::MergeError::Cancelled) => Ok(MergeSummaryDto {
            diagnostics: None,
            strategy: "-".into(),
            output: String::new(),
            elapsed_ms: 0,
            transcoded: vec![],
            output_bytes: 0,
            cancelled: true,
        }),
        Err(e) => {
            let _ = app.emit("merge-error", format!("{e}"));
            if let openjoincut_engine::MergeError::Compatibility { kind, .. } = &e {
                if offer_audio_retry && matches!(kind.as_str(), "audio_timing" | "audio_encoding_required") {
                    return Err(serde_json::json!({
                        "kind": "merge_audio_compatibility", "reason": kind, "message": e.to_string()
                    }).to_string());
                }
            }
            Err(e.input_failure().and_then(|failure|serde_json::to_string(failure).ok()).or_else(||e.output_pending().map(|v|v.to_string())).unwrap_or_else(||format!("{e}")))
        }
    }
}

#[tauri::command]
fn cancel_merge(state: State<'_, AppState>) -> Result<(), String> {
    let slot = state.cancel.lock().map_err(|_| "状态锁失效".to_string())?;
    match slot.as_ref() {
        Some(t) => {
            t.cancel();
            Ok(())
        }
        None => Err("没有正在运行的任务".into()),
    }
}

#[tauri::command]
fn list_presets() -> Vec<presets::Preset> {
    presets::all_presets()
}

#[tauri::command]
fn save_preset(preset: presets::Preset) -> Result<(), String> {
    presets::upsert_user_preset(preset)
}

#[tauri::command]
fn delete_preset(name: String) -> Result<(), String> {
    presets::delete_user_preset(&name)
}

/// 用系统默认播放器打开已生成的本地视频。
#[tauri::command]
fn play_output(path: String) -> Result<(), String> {
    let path = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    if !path.is_file() { return Err("输出文件不存在".into()); }
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(&path).status();
    #[cfg(target_os = "windows")]
    let result = std::process::Command::new("explorer").arg(&path).status();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let result = std::process::Command::new("xdg-open").arg(&path).status();
    if result.map_err(|e| e.to_string())?.success() { Ok(()) }
    else { Err("系统无法打开此视频，请检查默认播放器".into()) }
}

/// 在文件管理器中定位输出文件
#[tauri::command]
fn reveal_path(path: String) -> Result<(), String> {
    // 文件还不存在时退化为打开父目录（用户常在没有输出文件时点「打开目录」）
    let target = if Path::new(&path).exists() {
        path.clone()
    } else {
        Path::new(&path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|p| Path::new(p).exists())
            .ok_or_else(|| format!("路径不存在: {path}"))?
    };
    let path = target;
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // explorer 的 /select, 语法要求路径**自己带引号**：
        //   explorer /select,"C:\a b\c.mp4"
        // 用 raw_arg 原样传入，避免 Rust 给整个参数再加一层引号（那样会变成打开「此电脑」）。
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        let mut command=std::process::Command::new("open");
        if !Path::new(&path).is_dir(){command.arg("-R");}
        command.arg(&path).spawn().map_err(|e|e.to_string())?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let parent = Path::new(&path).parent().unwrap_or(Path::new("."));
        std::process::Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn strategy_list() -> Vec<&'static str> {
    vec![
        Strategy::CopyConcat.as_str(),
        Strategy::Hybrid.as_str(),
        Strategy::EncodeConcat.as_str(),
    ]
}

#[tauri::command]
fn action_names() -> Vec<&'static str> {
    vec![
        FileAction::Copy.as_str(),
        FileAction::Remux.as_str(),
        FileAction::Transcode.as_str(),
    ]
}

#[derive(Serialize)]
struct PreviewStateDto {
    attached: bool,
    time_pos: f64,
    duration: f64,
    paused: bool,
    width: i64,
    height: i64,
}

fn preview_err(e: mpv::MpvError) -> String {
    e.to_string()
}

/// 取当前平台的原生句柄：Windows = HWND，macOS = NSView*。
///
/// Mac 使用独立 NSOpenGLView 与 libmpv render API，Windows 保留 HWND 路径。
#[cfg(target_os = "windows")]
fn host_handle(window: &tauri::Window) -> Result<isize, String> {
    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
    Ok(hwnd.0 as isize)
}

#[cfg(target_os = "macos")]
fn host_handle(window: &tauri::Window) -> Result<isize, String> {
    Ok(window.ns_view().map_err(|e| e.to_string())? as isize)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn host_handle(_window: &tauri::Window) -> Result<isize, String> {
    Err("当前平台尚未实现原生预览".to_string())
}

/// 创建（或重定位）预览子窗口。坐标是 CSS 像素，内部按 DPI 缩放。
///
/// 这里只做窗口创建/定位（快），**不初始化 mpv** —— 那要加载 117MB DLL，
/// 放到 `preview_load` 的异步线程里做，避免选完文件 UI 卡住。
#[tauri::command]
async fn preview_attach(
    window: tauri::Window,
    state: State<'_, AppState>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    // AppKit uses points; the native render surface handles backing pixels.
    #[cfg(target_os = "macos")]
    let scale = 1.0;
    #[cfg(not(target_os = "macos"))]
    let scale = window.scale_factor().unwrap_or(1.0);
    let (px, py) = ((x * scale).round() as i32, (y * scale).round() as i32);
    let (pw, ph) = (
        (w * scale).round().max(1.0) as i32,
        (h * scale).round().max(1.0) as i32,
    );

    let mut slot = state.preview_window.lock().map_err(|_| "状态锁失效".to_string())?;
    match slot.as_ref() {
        Some(win) => {
            win.set_rect(px, py, pw, ph);
            Ok(())
        }
        None => {
            let parent = host_handle(&window)?;
            let child = mpv::ChildWindow::create(parent, px, py, pw, ph).map_err(preview_err)?;
            *slot = Some(child);
            Ok(())
        }
    }
}

#[tauri::command]
async fn preview_load(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let preferences=state.preferences.lock().map_err(|_|"设置锁失效")?.clone();
    // 首次调用时在异步线程里初始化 mpv（慢）
    {
        let mut guard = state.preview.lock().map_err(|_| "状态锁失效".to_string())?;
        if guard.is_none() {
            let hwnd = {
                let win = state.preview_window.lock().map_err(|_| "状态锁失效".to_string())?;
                win.as_ref().ok_or("预览窗口未创建")?.hwnd()
            };
            *guard = Some(mpv::Player::attach(hwnd).map_err(preview_err)?);
        }
    }
    let slot = state.preview.lock().map_err(|_| "状态锁失效".to_string())?;
    let p = slot.as_ref().ok_or("预览未初始化")?;
    preferences::apply_player(p,&preferences)?;
    p.load(&path).map_err(preview_err)
}

#[tauri::command]
async fn preview_seek(state: State<'_, AppState>, seconds: f64, exact: bool) -> Result<(), String> {
    let slot = state.preview.lock().map_err(|_| "状态锁失效".to_string())?;
    let p = slot.as_ref().ok_or("预览未初始化")?;
    p.seek(seconds, exact).map_err(preview_err)
}

#[tauri::command]
async fn preview_step(state: State<'_, AppState>, frames: i32) -> Result<(), String> {
    let slot = state.preview.lock().map_err(|_| "状态锁失效".to_string())?;
    let p = slot.as_ref().ok_or("预览未初始化")?;
    p.step(frames).map_err(preview_err)
}

#[tauri::command]
async fn preview_toggle_pause(state: State<'_, AppState>) -> Result<bool, String> {
    let slot = state.preview.lock().map_err(|_| "状态锁失效".to_string())?;
    let p = slot.as_ref().ok_or("预览未初始化")?;
    p.toggle_pause().map_err(preview_err)
}

#[tauri::command]
async fn preview_state(state: State<'_, AppState>) -> Result<PreviewStateDto, String> {
    let empty = || PreviewStateDto {
        attached: false,
        time_pos: 0.0,
        duration: 0.0,
        paused: true,
        width: 0,
        height: 0,
    };
    let Ok(slot) = state.preview.lock() else {
        return Ok(empty());
    };
    let Some(p) = slot.as_ref() else {
        return Ok(empty());
    };
    Ok(PreviewStateDto {
        attached: true,
        time_pos: p.get_double("time-pos").unwrap_or(0.0),
        duration: p.get_double("duration").unwrap_or(0.0),
        paused: p.get_flag("pause").unwrap_or(true),
        width: p.get_i64("width").unwrap_or(0),
        height: p.get_i64("height").unwrap_or(0),
    })
}

/// 硬件解码器名称。只在加载后调一次（`get_string` 会分配，不适合高频轮询）。
#[tauri::command]
async fn preview_set_volume(state: State<'_, AppState>, volume: f64) -> Result<(), String> {
    let slot = state.preview.lock().map_err(|_| "状态锁失效".to_string())?;
    let Some(p) = slot.as_ref() else {
        return Ok(());
    };
    p.set_volume(volume.clamp(0.0, 100.0)).map_err(preview_err)
}

#[tauri::command]
async fn preview_hwdec(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let slot = state.preview.lock().map_err(|_| "状态锁失效".to_string())?;
    let Some(p) = slot.as_ref() else {
        return Ok(None);
    };
    Ok(p.get_string("hwdec-current"))
}

#[tauri::command]
async fn preview_detach(state: State<'_, AppState>) -> Result<(), String> {
    let player={state.preview.lock().map_err(|_|"状态锁失效")?.take()};
    drop(player); // Native teardown dispatches to main; never hold the player mutex here.
    let window={state.preview_window.lock().map_err(|_|"状态锁失效")?.take()};drop(window);
    Ok(())
}

#[derive(Deserialize)]
struct SegmentReq {
    start: f64,
    end: f64,
}

#[derive(Deserialize)]
struct CutRequest {
    path: String,
    output: String,
    segments: Vec<SegmentReq>,
    /// true = 码流拷贝（高速），false = 重编码（帧精确）
    mode_copy: bool,
    snap: bool,
    hw: Option<String>,
    quality: Option<u32>,
    bitrate_kbps: Option<u32>,
    audio_bitrate_kbps: Option<u32>,
    threads: Option<u32>,
    /// 播放速度倍率（1.0/None = 不变速）
    speed: Option<f64>,
}

#[derive(Serialize)]
struct CutSummaryDto {
    output: String,
    output_bytes: u64,
    segment_count: usize,
    elapsed_ms: u64,
    duration: f64,
    snapped: Vec<(f64, f64)>,
    cancelled: bool,
}

#[tauri::command]
async fn probe_keyframes(state: State<'_, AppState>, path: String) -> Result<Vec<f64>, String> {
    if let Ok(cache) = state.keyframes.lock() {
        if let Some(v) = cache.get(&path) {
            return Ok(v.clone());
        }
    }
    let ffprobe = probe::ffprobe_from_ffmpeg(&ffmpeg_bin());
    let list = openjoincut_engine::cut::probe_keyframes(&ffprobe, &path)
        .map_err(|e| e.to_string())?;
    if let Ok(mut cache) = state.keyframes.lock() {
        cache.insert(path, list.clone());
    }
    Ok(list)
}

#[tauri::command]
async fn cut_segments(
    app: AppHandle,
    state: State<'_, AppState>,
    req: CutRequest,
) -> Result<CutSummaryDto, String> {
    if req.segments.is_empty() {
        return Err("没有片段".into());
    }

    let (token, _job) = state.begin_job()?;

    let ffmpeg = ffmpeg_bin();
    let hardware = hardware_cached(&state, &ffmpeg, req.hw.as_deref());
    let opts = openjoincut_engine::cut::CutOptions {
        mode_copy: req.mode_copy,
        snap_keyframes: req.snap,
        encode: EncodeOptions {
            encoding_profile: String::new(),
            picture: Default::default(),
            quality: req.quality,
            bitrate_kbps: req.bitrate_kbps,
            audio_bitrate_kbps: req.audio_bitrate_kbps,
            gpu_decode: false,
            hw_family: hardware.family.clone(),
            tone_map: false,
            threads: req.threads,
            speed: req.speed,
        },
        cancel: Some(token.clone()),
    };

    let segs: Vec<openjoincut_engine::Segment> = req
        .segments
        .iter()
        .map(|s| openjoincut_engine::Segment::new(s.start, s.end))
        .collect();
    let path = req.path.clone();
    let output = req.output.clone();
    let app_p = app.clone();

    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut last = -1i32;
        openjoincut_engine::cut::cut_file(&ffmpeg, &path, segs, &output, &opts, |p| {
            let pct = (p * 100.0).round() as i32;
            if pct != last {
                last = pct;
                let _ = app_p.emit("cut-progress", pct);
            }
        })
    })
    .await
    .map_err(|e| format!("任务调度失败: {e}"))?;

    match result {
        Ok(r) => {
            let output_bytes = std::fs::metadata(&r.output).map(|m| m.len()).unwrap_or(0);
            let duration = r.segments.iter().map(|s| s.duration()).sum();
            let _ = app.emit("cut-done", &r.output);
            Ok(CutSummaryDto {
                output: r.output,
                output_bytes,
                segment_count: r.segments.len(),
                elapsed_ms: r.elapsed_ms as u64,
                duration,
                snapped: r.snapped,
                cancelled: false,
            })
        }
        Err(openjoincut_engine::MergeError::Cancelled) => Ok(CutSummaryDto {
            output: String::new(),
            output_bytes: 0,
            segment_count: 0,
            elapsed_ms: 0,
            duration: 0.0,
            snapped: vec![],
            cancelled: true,
        }),
        Err(e) => {
            let _ = app.emit("cut-error", format!("{e}"));
            Err(e.input_failure().and_then(|failure|serde_json::to_string(failure).ok()).or_else(||e.output_pending().map(|v|v.to_string())).unwrap_or_else(||format!("{e}")))
        }
    }
}

/// 调试用：通过环境变量 `OPENJOINCUT_AUTOLOAD` 自动加载一个文件（便于无头验证）
#[tauri::command]
fn debug_autoload() -> Vec<String> {
    std::env::var("OPENJOINCUT_AUTOLOAD")
        .map(|v| {
            v.split(';')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
fn output_size(path: String) -> u64 {
    std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
}


/* ---------------------- 统一时间轴 ---------------------- */

#[derive(Deserialize)]
struct TimelineItemReq {
    file: String,
    start: f64,
    end: f64,
}

#[derive(Deserialize)]
struct TimelineRequest {
    #[serde(default)]execution:openjoincut_engine::staging::Execution,
    #[serde(default)]
    encoding_profile: String,
    #[serde(default)]
    exact_fast:bool,
    #[serde(default)]
    source: probe::SourceOptions,
    #[serde(default)]
    picture: openjoincut_engine::picture::Picture,
    mode: Option<String>,
    items: Vec<TimelineItemReq>,
    output: String,
    hw: Option<String>,
    quality: Option<u32>,
    bitrate_kbps: Option<u32>,
    audio_bitrate_kbps: Option<u32>,
    threads: Option<u32>,
    snap: Option<bool>,
    /// true = 强制重编码（帧精确切割，慢）
    force_encode: Option<bool>,
    /// 播放速度倍率（1.0/None = 不变速）
    speed: Option<f64>,
    target: Option<TargetReq>,
}

#[derive(Serialize)]
struct TimelineSummaryDto {
    diagnostics:Option<serde_json::Value>,
    exact_cut:Option<openjoincut_engine::exact_cut::Report>,
    output: String,
    output_bytes: u64,
    item_count: usize,
    elapsed_ms: u64,
    duration: f64,
    actions: Vec<String>,
    snapped: Vec<SnapDto>,
    cancelled: bool,
}

#[derive(Serialize)]
struct SnapDto {
    index: usize,
    from: f64,
    to: f64,
}

#[tauri::command]
async fn render_timeline(
    app: AppHandle,
    state: State<'_, AppState>,
    req: TimelineRequest,
) -> Result<TimelineSummaryDto, String> {
    use openjoincut_engine::timeline::{render_timeline as render, TimelineItem, TimelineOptions};

    if req.items.is_empty() {
        return Err("时间轴是空的".into());
    }

    let (token, _job) = state.begin_job()?;

    let ffmpeg = ffmpeg_bin();
    let hardware = hardware_cached(&state, &ffmpeg, req.hw.as_deref());
    let ffprobe = probe::ffprobe_from_ffmpeg(&ffmpeg);

    // 探测所有出现过的文件（每个只探一次）
    let mut infos = std::collections::HashMap::new();
    for it in &req.items {
        if infos.contains_key(&it.file) {
            continue;
        }
        let mut info = probe::probe(&ffprobe, &it.file).map_err(|e| e.to_string())?;
        req.source.apply(&mut info)?;
        infos.insert(it.file.clone(), info);
    }

    req.picture.validate()?;
    if req.mode.as_deref() == Some("copy") && infos.values().any(|i|i.picture_override.as_ref().unwrap_or(&req.picture).active()) { return Err("高速模式不可用：旋转或翻转画面需要重新编码".into()); }
    if req.mode.as_deref() == Some("copy") {
        let inputs: Vec<_> = infos.values().cloned().collect();
        let ext = std::path::Path::new(&req.output).extension().and_then(|e| e.to_str()).unwrap_or("mp4");
        if let Some(reason) = plan::fast_timeline_reason(&inputs, to_override(req.target.as_ref()).as_ref(), req.speed, ext) {
            return Err(format!("高速模式不可用：{reason}"));
        }
    }

    let items: Vec<TimelineItem> = req
        .items
        .iter()
        .map(|i| TimelineItem::new(i.file.clone(), i.start, i.end))
        .collect();

    let opts = TimelineOptions {
        work_dir:None,
        exact_fast:req.exact_fast,
        target: to_override(req.target.as_ref()),
        encode: EncodeOptions {
            encoding_profile: req.encoding_profile.clone(),
            picture: req.picture.clone(),
            quality: req.quality,
            bitrate_kbps: req.bitrate_kbps,
            audio_bitrate_kbps: req.audio_bitrate_kbps,
            gpu_decode: false,
            hw_family: hardware.family.clone(),
            tone_map: false,
            threads: req.threads,
            speed: req.speed,
        },
        hw_family: hardware.family.clone(),
        snap_keyframes: req.snap.unwrap_or(true),
        force_encode: req.force_encode.unwrap_or(false),
        cancel: Some(token.clone()),
    };

    let output = req.output.clone();
    let app_p = app.clone();
    let items_for_job = items.clone();

    let execution=req.execution;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let started=std::time::Instant::now();let mut originals:Vec<String>=infos.keys().cloned().collect();originals.sort();
        let mut transit=crate::transfer::prepare(&app_p,&execution,&originals,&output,&token)?;
        let mut items=items_for_job;let mut infos=infos;let mut opts=opts;
        let local=if let Some(t)=transit.as_mut(){
            let mapping:std::collections::HashMap<_,_>=originals.iter().cloned().zip(t.record.copies.iter().cloned()).collect();
            infos=infos.into_iter().map(|(p,mut info)|{let new=mapping[&p].clone();info.file=new.clone();(new,info)}).collect();for it in &mut items{it.file=mapping[&it.file].clone();}opts.work_dir=Some(t.record.root.clone().into());t.local_output(&output)?
        }else{output.clone()};
        let mut last=-1;let mut result=render(&ffmpeg,&items,&infos,&local,&opts,|p|{let pct=(p*100.).round() as i32;if pct!=last{last=pct;let _=app_p.emit("merge-progress",pct);}})?;
        if let Some(t)=transit.as_mut(){t.ready(&[result.output.clone()],&output)?;let out=crate::transfer::finish(&app_p,t,&ffmpeg,&token)?;result.output=out.outputs[0].clone();}
        result.elapsed_ms=started.elapsed().as_millis();Ok::<_,openjoincut_engine::MergeError>(result)
    })
    .await
    .map_err(|e| format!("任务调度失败: {e}"))?;

    match result {
        Ok(r) => {
            let output_bytes = std::fs::metadata(&r.output).map(|m| m.len()).unwrap_or(0);
            let duration = r.items.iter().map(|i| i.duration()).sum();
            let _ = app.emit("merge-done", &r.output);
            Ok(TimelineSummaryDto {
                diagnostics:Some(serde_json::json!({"operation":r.diagnostics})),
                exact_cut:r.exact_cut,
                output: r.output,
                output_bytes,
                item_count: r.items.len(),
                elapsed_ms: r.elapsed_ms as u64,
                duration,
                actions: r.actions.iter().map(|a| a.as_str().to_string()).collect(),
                snapped: r
                    .snapped
                    .iter()
                    .map(|(i, f, t)| SnapDto { index: *i, from: *f, to: *t })
                    .collect(),
                cancelled: false,
            })
        }
        Err(openjoincut_engine::MergeError::Cancelled) => Ok(TimelineSummaryDto {
            diagnostics:None,exact_cut:None,
            output: String::new(),
            output_bytes: 0,
            item_count: 0,
            elapsed_ms: 0,
            duration: 0.0,
            actions: vec![],
            snapped: vec![],
            cancelled: true,
        }),
        Err(e) => {
            let _ = app.emit("merge-error", format!("{e}"));
            Err(e.input_failure().and_then(|failure|serde_json::to_string(failure).ok()).or_else(||e.output_pending().map(|v|v.to_string())).unwrap_or_else(||format!("{e}")))
        }
    }
}


/* ---------------------- 缩略图 ---------------------- */

/// 极简 base64（避免为了一个功能引入依赖）
fn b64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// 取某个文件在指定时间点的一帧缩略图（PNG，data URL）
#[tauri::command]
async fn thumbnail(path: String, time: Option<f64>, width: Option<u32>) -> Result<String, String> {
    let ffmpeg = ffmpeg_bin();
    let w = width.unwrap_or(160);
    let t = time.unwrap_or(0.0);
    let out = tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = openjoincut_engine::proc::command(&ffmpeg);
        cmd.args(["-hide_banner", "-v", "error"]);
        if t > 0.0 {
            cmd.args(["-ss", &format!("{t:.3}")]);
        }
        cmd.args(["-i", &path]);
        cmd.args(["-frames:v", "1"]);
        cmd.args(["-vf", &format!("scale={w}:-2")]);
        cmd.args(["-f", "image2pipe", "-vcodec", "png", "-"]);
        cmd.output()
    })
    .await
    .map_err(|e| format!("任务失败: {e}"))?
    .map_err(|e| format!("ffmpeg 启动失败: {e}"))?;

    if !out.status.success() || out.stdout.is_empty() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(format!("data:image/png;base64,{}", b64(&out.stdout)))
}


#[tauri::command]
async fn preview_set_visible(state: State<'_, AppState>, visible: bool) -> Result<(), String> {
    let slot = state.preview_window.lock().map_err(|_| "状态锁失效".to_string())?;
    if let Some(w) = slot.as_ref() {
        w.show(visible);
    }
    Ok(())
}

mod menu;
mod lifecycle;
mod window_size;

#[tauri::command]
fn app_info() -> Result<serde_json::Value, String> {
    serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../release.json")))
        .map_err(|e| format!("发行信息无法读取：{e}"))
}

fn main() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .setup(|app| { menu::install(app)?; lifecycle::install(app)?; window_size::install(app); let _=openjoincut_engine::staging::set_registry_dir(presets::config_dir().join("staging-registry")); let handle=app.handle().clone();std::thread::spawn(move||{if let Err(error)=agent::install(&handle){let _=handle.emit("control-error",openjoincut_engine::control::Response::error(74,"CONTROL_INIT",error));}}); Ok(()) })
        .on_window_event(|window, event| {
            window_size::event(window,event);
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state=window.state::<AppState>();
                if state.project_guard.load(std::sync::atomic::Ordering::SeqCst) && !state.project_exit_confirmed.load(std::sync::atomic::Ordering::SeqCst) {
                    api.prevent_close(); let _ = window.emit("project-close-request", ());
                }
            }
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id.starts_with("ob.") { let _ = app.emit("menu-action", id); }
        });
    #[cfg(feature = "qa")]
    let builder = builder.plugin(qa::plugin());
    builder
        .invoke_handler(tauri::generate_handler![
            app_info,
            preferences::load_preferences,
            preferences::default_preferences,
            preferences::save_preferences,
            preferences::existing_outputs,
            player_controls::preview_tracks,
            player_controls::preview_select_track,
            player_controls::preview_audio_stream,
            player_controls::preview_picture,
            player_controls::preview_stop,
            player_controls::preview_options,
            menu::show_app_menu,
            transfer::retry_transfer,
            transfer::transfer_state,
            transfer::cleanup_transfer,
            agent::control_status,
            agent::pause_batch,
            batch_cmd::plan_batch,
            batch_cmd::start_batch,
            batch_cmd::retry_batch_save,
            project::read_project,
            recovery::recovery_list,recovery::recovery_read,recovery::recovery_save,recovery::recovery_clear,
            recovery::recent_projects,recovery::remember_project,
            project::save_project,
            project::project_dirty,
            project::project_exit,
            hw_info,
            probe_files,
            plan_preview,
            timing_cmd::inspect_bframes,
            start_merge,
            retry_output_save,
            cancel_merge,
            list_presets,
            save_preset,
            delete_preset,
            reveal_path,
            play_output,
            strategy_list,
            action_names,
            preview_attach,
            preview_load,
            preview_seek,
            preview_step,
            preview_toggle_pause,
            preview_state,
            preview_hwdec,
            preview_set_volume,
            preview_detach,
            probe_keyframes,
            cut_segments,
            debug_autoload,
            output_size,
            set_ffmpeg_path,
            render_timeline,
            thumbnail,
            preview_set_visible,
            split_cmd::split_file,
            split_cmd::preview_split,
            capture_cmd::capture_frame,
            capture_cmd::capture_default_path,
            #[cfg(feature = "qa")]
            qa::qa_config,
            #[cfg(feature = "qa")]
            qa::qa_save_report,
            #[cfg(feature = "qa")]
            qa::qa_native_snapshot,
            #[cfg(feature = "qa")]
            qa::qa_resize,
            #[cfg(feature = "qa")]
            qa::qa_move
        ])
        .build(tauri::generate_context!())
        .expect("OpenJoinCut 启动失败")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                window_size::flush(app);
                let state = app.state::<AppState>();
                if state.project_guard.load(std::sync::atomic::Ordering::SeqCst) && !state.project_exit_confirmed.load(std::sync::atomic::Ordering::SeqCst) {
                    api.prevent_exit(); let _ = app.emit("project-close-request", ()); return;
                }
                if !state.closing.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    api.prevent_exit();
                    let app = app.clone();
                    std::thread::spawn(move || {
                        let state = app.state::<AppState>();
                        if let Ok(slot) = state.cancel.lock() {
                            if let Some(token) = slot.as_ref() { token.cancel(); }
                        }
                        // Drop on a worker: renderer teardown dispatches to the main loop.
                        let player = state.preview.lock().ok().and_then(|mut slot| slot.take());
                        drop(player);
                        let view = state.preview_window.lock().ok().and_then(|mut slot| slot.take());
                        drop(view);
                        for _ in 0..100 {
                            if state.cancel.lock().map(|s| s.is_none()).unwrap_or(true) { break; }
                            std::thread::sleep(std::time::Duration::from_millis(30));
                        }
                        app.exit(0);
                    });
                }
            }
        });
}

#[tauri::command]
async fn retry_output_save(app:AppHandle,state:State<'_,AppState>,path:String)->Result<serde_json::Value,String>{
 let (token,_job)=state.begin_job()?;let ffmpeg=ffmpeg_bin();let retained=path.clone();
 let result=tauri::async_runtime::spawn_blocking(move||openjoincut_engine::retry_output_save(&ffmpeg,&retained,&token)).await.map_err(|e|e.to_string())?;
 match result{Ok(v)=>{let _=app.emit("merge-done",v["output"].clone());Ok(v)},Err(e)=>Err(serde_json::json!({"kind":"output_pending","path":path,"message":e.to_string(),"cancelled":matches!(&e,openjoincut_engine::MergeError::Cancelled)}).to_string())}
}
