
/* ---------------------- 分割模式 ---------------------- */

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use openjoincut_engine::{command::EncodeOptions, probe};

use crate::{ffmpeg_bin, hardware_cached, to_override, AppState, TargetReq};

#[derive(Deserialize)]
pub(crate) struct SplitRequest {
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
    /// 源文件
    file: String,
    /// 分割方式：count | duration | size
    by: String,
    /// 段数 / 每段秒数 / 每段字节数
    value: f64,
    /// 输出扩展名（mp4/mkv/mov）；留空则跟随源文件
    ext: Option<String>,
    output: Option<String>,
    hw: Option<String>,
    quality: Option<u32>,
    bitrate_kbps: Option<u32>,
    audio_bitrate_kbps: Option<u32>,
    threads: Option<u32>,
    /// 播放速度倍率（1.0/None = 不变速）
    speed: Option<f64>,
    /// true = 重编码（帧精确）；false/None = 关键帧对齐拷贝
    force_encode: Option<bool>,
    target: Option<TargetReq>,
}

#[derive(Serialize)]
pub(crate) struct SplitSummaryDto {
    diagnostics:Option<serde_json::Value>,
    exact_cuts:Vec<openjoincut_engine::exact_cut::Report>,
    outputs: Vec<String>,
    output_bytes: u64,
    part_count: usize,
    elapsed_ms: u64,
    cancelled: bool,
}

#[tauri::command]
pub(crate) async fn split_file(
    app: AppHandle,
    state: State<'_, AppState>,
    req: SplitRequest,
) -> Result<SplitSummaryDto, String> {
    use openjoincut_engine::split::{split_file_to as run_split, SplitBy, SplitOptions};

    let (token, _job) = state.begin_job()?;

    let ffmpeg = ffmpeg_bin();
    let hardware = hardware_cached(&state, &ffmpeg, req.hw.as_deref());
    let ffprobe = probe::ffprobe_from_ffmpeg(&ffmpeg);

    let mut info = probe::probe(&ffprobe, &req.file).map_err(|e| e.to_string())?;
    req.source.apply(&mut info)?;

    let by = match req.by.as_str() {
        "duration" => SplitBy::Duration(req.value.max(0.1)),
        "size" => SplitBy::Size(req.value.max(1.0) as u64),
        _ => SplitBy::Count(req.value.max(1.0) as u32),
    };

    // 输出扩展名：显式指定优先，否则跟随源文件
    let ext = req.ext.filter(|e| !e.trim().is_empty()).unwrap_or_else(|| {
        std::path::Path::new(&req.file)
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mp4".into())
    });

    req.picture.validate()?;
    if req.mode.as_deref() == Some("copy") && info.picture_override.as_ref().unwrap_or(&req.picture).active() { return Err("高速模式不可用：旋转或翻转画面需要重新编码".into()); }
    if req.mode.as_deref() == Some("copy") {
        if let Some(reason) = openjoincut_engine::plan::fast_timeline_reason(
            std::slice::from_ref(&info), to_override(req.target.as_ref()).as_ref(), req.speed, &ext,
        ) { return Err(format!("高速模式不可用：{reason}")); }
    }

    let opts = SplitOptions {
        work_dir:None,
        exact_fast:req.exact_fast,
        target: to_override(req.target.as_ref()),
        encode: EncodeOptions {
            encoding_profile: req.encoding_profile,
            picture: req.picture,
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
        force_encode: req.force_encode.unwrap_or(false),
        cancel: Some(token.clone()),
    };

    let file = req.file.clone();
    let app_p = app.clone();
    let ffmpeg_p = ffmpeg.clone();

    let execution=req.execution;let destination=req.output.clone().unwrap_or_else(||file.clone());
    let result = tauri::async_runtime::spawn_blocking(move || {
        let started=std::time::Instant::now();let mut transit=crate::transfer::prepare(&app_p,&execution,&[file.clone()],&destination,&token)?;
        let mut info=info;let mut opts=opts;let file=if let Some(t)=transit.as_ref(){info.file=t.record.copies[0].clone();opts.work_dir=Some(t.record.root.clone().into());t.record.copies[0].clone()}else{file};
        let local=if let Some(t)=transit.as_mut(){Some(t.local_output(&destination)?)}else{req.output};
        let mut last=-1;let mut result=run_split(&ffmpeg_p,&file,&info,by,&ext,&opts,local.as_deref(),|p|{let pct=(p*100.).round() as i32;if pct!=last{last=pct;let _=app_p.emit("merge-progress",pct);}})?;
        if let Some(t)=transit.as_mut(){t.ready(&result.outputs,&destination)?;let out=crate::transfer::finish(&app_p,t,&ffmpeg_p,&token)?;result.outputs=out.outputs;}
        result.elapsed_ms=started.elapsed().as_millis();Ok::<_,openjoincut_engine::MergeError>(result)
    })
    .await
    .map_err(|e| format!("任务调度失败: {e}"))?;

    match result {
        Ok(r) => {
            let bytes: u64 = r
                .outputs
                .iter()
                .filter_map(|p| std::fs::metadata(p).ok().map(|m| m.len()))
                .sum();
            let _ = app.emit("split-done", &r.outputs);
            Ok(SplitSummaryDto {
                diagnostics:Some(serde_json::json!({"parts":r.diagnostics})),
                exact_cuts:r.exact_cuts,
                part_count: r.outputs.len(),
                outputs: r.outputs,
                output_bytes: bytes,
                elapsed_ms: r.elapsed_ms as u64,
                cancelled: false,
            })
        }
        Err(openjoincut_engine::MergeError::Cancelled) => Ok(SplitSummaryDto {
            diagnostics:None,exact_cuts:vec![],
            outputs: vec![],
            output_bytes: 0,
            part_count: 0,
            elapsed_ms: 0,
            cancelled: true,
        }),
        Err(e) => {
            let _ = app.emit("merge-error", format!("{e}"));
            Err(format!("{e}"))
        }
    }
}

/// 预览分割结果（不落盘）：返回每段的起止时间与文件名
#[derive(Serialize)]
pub(crate) struct SplitPartDto {
    index: usize,
    start: f64,
    end: f64,
    name: String,
}

#[tauri::command]
pub(crate) fn preview_split(file: String, by: String, value: f64, ext: Option<String>) -> Result<Vec<SplitPartDto>, String> {
    use openjoincut_engine::split::{compute_parts, part_path, SplitBy};

    let ffprobe = probe::ffprobe_from_ffmpeg(&ffmpeg_bin());
    let info = probe::probe(&ffprobe, &file).map_err(|e| e.to_string())?;
    let total_bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);

    let by = match by.as_str() {
        "duration" => SplitBy::Duration(value.max(0.1)),
        "size" => SplitBy::Size(value.max(1.0) as u64),
        _ => SplitBy::Count(value.max(1.0) as u32),
    };
    let ext = ext.filter(|e| !e.trim().is_empty()).unwrap_or_else(|| "mp4".into());

    Ok(compute_parts(info.duration, by, total_bytes)
        .into_iter()
        .map(|p| SplitPartDto {
            index: p.index,
            start: p.start,
            end: p.end,
            name: part_path(&file, p.index, &ext)
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
                .to_string(),
        })
        .collect())
}
