//! openjoincut-engine
//!
//! 智能视频合并引擎。三级策略（自动选择）：
//!   1. `copy-concat`   全部指纹一致 → 直接复用封装（零重编码）
//!   2. `hybrid`        多数一致 + 少量异类 → 只归一化异类，再经 MPEG-TS 拼接
//!   3. `encode-concat` 全部不一致 → `filter_complex concat` 全量重编码
//!
//! Mac 同规格素材直接写出；混合处理仍使用 TS 中间态。硬件探测实际运行一帧。

mod direct_concat;
#[cfg(target_os="macos")]
mod apple_preview;
pub mod bframes;
pub mod batch;
mod transcode_signal;
pub mod control;
pub mod diagnostics;
pub mod output_check;
pub mod chapters;
mod names;
mod save_recovery;
pub mod staging;
pub mod cancel;
pub mod capture;
pub mod command;
pub mod picture;
pub mod container;
pub mod cut;
pub mod fingerprint;
pub mod hw;
pub mod plan;
pub mod probe;
pub mod proc;
pub mod split;
pub mod timeline;
pub mod exact_cut;
mod compatibility;
mod workdir;
mod output;
pub mod fs_policy;

use std::path::PathBuf;
use std::process::Stdio;

pub use cancel::CancelToken;
pub use capture::{build_capture, capture_frame, default_capture_path, CaptureOptions, ImageFormat};
pub use command::EncodeOptions;
pub use container::Container;
pub use cut::{CutMode, CutOptions, CutResult, Segment};
pub use timeline::{render_timeline, ItemAction, TimelineItem, TimelineOptions, TimelineResult};
pub use hw::Hardware;
pub use plan::{FileAction, Mode, Plan, Strategy, TargetOverride};
pub use probe::MediaInfo;
pub use compatibility::RepairPolicy;

#[derive(Clone)]
pub struct StageCallback(std::sync::Arc<dyn Fn(&'static str)+Send+Sync>);
impl std::fmt::Debug for StageCallback{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{f.write_str("StageCallback")}}
impl StageCallback{pub fn new(f:impl Fn(&'static str)+Send+Sync+'static)->Self{Self(std::sync::Arc::new(f))}}
fn stage(options:&MergeOptions,key:&'static str){if let Some(f)=&options.stage{(f.0)(key);}}
pub use split::{compute_parts, part_path, split_file, Part, SplitBy, SplitOptions, SplitResult};

#[derive(Debug)]
pub enum MergeError {
    Probe(probe::ProbeError),
    InputCheck(diagnostics::InputFailure),
    OutputPending {path:String,message:String},
    Spawn(String),
    Ffmpeg { stage: String, code: Option<i32>, stderr: String },
    Io(String),
    /// Media compatibility failures are distinct from filesystem failures.
    Compatibility { kind: String, message: String },
    NoInputs,
    /// 调用方通过 [`CancelToken`] 主动取消
    Cancelled,
}

impl std::fmt::Display for MergeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MergeError::Probe(e) => write!(f, "{e}"),
            MergeError::OutputPending{path,message}=>write!(f,"{message}；成片已保留：{path}"),
            MergeError::InputCheck(e) => write!(f,"{}：音轨 #{} 检查失败；阶段：{}；媒体位置：未知。请更换文件或选择其他音轨。\n{}",std::path::Path::new(&e.input).file_name().unwrap_or_default().to_string_lossy(),e.stream_index.map(|n|n.to_string()).unwrap_or_else(||"未知".into()),e.stage,e.detail),
            MergeError::Spawn(e) => write!(f, "进程启动失败: {e}"),
            MergeError::Ffmpeg { stage, code, stderr } => {
                let code = match code {
                    Some(c) => format!("退出码 {c}"),
                    None => "被终止".to_string(),
                };
                write!(f, "{stage} 失败（{code}）\n{}", tail(stderr, 3000))
            }
            MergeError::Io(e) => write!(f, "IO 错误: {e}"),
            MergeError::Compatibility { kind, message } => {
                write!(f, "兼容检查未通过（{kind}）：{message}")?;
                if kind=="audio_timing"{write!(f,"\n当前组合不能无损保留音轨边界。可返回设置，选择“必要时仅编码音频”后重试；视频优先原样保留。")?;}
                Ok(())
            },
            MergeError::NoInputs => write!(f, "至少需要一个输入文件"),
            MergeError::Cancelled => write!(f, "已取消"),
        }
    }
}

impl MergeError {
    pub fn output_pending(&self)->Option<serde_json::Value>{if let Self::OutputPending{path,message}=self{Some(serde_json::json!({"kind":"output_pending","path":path,"message":message}))}else{None}}
    pub fn input_failure(&self)->Option<&diagnostics::InputFailure>{if let Self::InputCheck(f)=self{Some(f)}else{None}}
    fn cleanup_context(self,note:String)->Self{match self{Self::InputCheck(mut f)=>{f.cleanup_warning=Some(note);Self::InputCheck(f)},other=>Self::Io(format!("{other}；{note}"))}}
}
impl std::error::Error for MergeError {}

/// 取末尾约 `n` 字节，**按字符边界**截断。
///
/// 以前直接 `&s[len-n..]` 按字节切：stderr 里有中文路径时，切点落在多字节字符中间
/// 会 panic，任务线程挂掉后界面永远停在「运行中」。
fn tail(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut start = s.len() - n;
    while start < s.len() && !s.is_char_boundary(start) {
        start += 1;
    }
    s[start..].to_string()
}

#[cfg(test)]
mod tail_tests {
    use super::*;

    #[test]
    fn tail_never_splits_multibyte_chars() {
        // 每个汉字 3 字节，任意截断长度都不能 panic
        let s = "逆向开发/输出目录/文件名".repeat(200);
        for n in 1..40 {
            let t = tail(&s, n);
            assert!(t.len() <= n, "n={n} 结果 {} 字节", t.len());
            assert!(s.ends_with(&t));
        }
    }

    #[test]
    fn ffmpeg_error_shows_plain_exit_code() {
        let e = MergeError::Ffmpeg { stage: "concat".into(), code: Some(-2), stderr: "x".into() };
        let msg = format!("{e}");
        assert!(msg.contains("退出码 -2"), "{msg}");
        assert!(!msg.contains("Some("), "{msg}");
        let e = MergeError::Ffmpeg { stage: "concat".into(), code: None, stderr: String::new() };
        assert!(format!("{e}").contains("被终止"));
    }
}

#[derive(Debug, Clone, Default)]
pub struct MergeOptions {
    /// Per input output audio and picture selections; an empty list uses defaults.
    pub sources: Vec<probe::SourceOptions>,
    /// Explicit opt-in for the supported H.264 PTS repair. Default is false.
    pub repair_bframes: bool,
    /// Never re-encode audio implicitly in a lossless export.
    pub repair_policy: RepairPolicy,
    /// A retry publishes only to a new destination, never over a pre-existing file.
    pub no_overwrite: bool,
    pub stage: Option<StageCallback>,
    pub mode: Mode,
    pub encode: EncodeOptions,
    /// 传给 None 表示自动探测
    pub hardware: Option<Hardware>,
    /// 临时目录（None → 系统临时目录）
    pub work_dir: Option<PathBuf>,
    pub ffprobe: Option<String>,
    /// 目标规格覆盖（预设用）
    pub target_override: Option<TargetOverride>,
    /// 取消令牌
    pub cancel: Option<CancelToken>,
}

#[derive(Debug, Clone)]
pub struct MergeResult {
    pub strategy: Strategy,
    pub output: String,
    pub elapsed_ms: u128,
    /// 被重编码/重封装的输入（copy 之外的动作）
    pub transcoded: Vec<String>,
    pub diagnostics: Option<serde_json::Value>,
    pub plan: Plan,
}

/// 解析 ffmpeg 进度输出中的 `out_time_us=`。
fn parse_progress(line: &str) -> Option<f64> {
    let l = line.trim();
    let v = l.strip_prefix("out_time_us=")?;
    v.parse::<u64>().ok().map(|us| us as f64 / 1e6)
}

fn run_ffmpeg<F>(
    ffmpeg: &str,
    args: &[String],
    stage: &str,
    total: f64,
    cancel: Option<&CancelToken>,
    on_progress: F,
) -> Result<(), MergeError>
where
    F: FnMut(f64),
{
    let mut args=args.to_vec();
    if let Some(i)=args.iter().position(|a|a=="-v"||a=="-loglevel"){if let Some(level)=args.get_mut(i+1){if !level.contains("level+"){*level=format!("level+{level}");}}}
    if !args.iter().any(|a|a=="-progress"){args.splice(0..0,["-progress".into(),"pipe:1".into(),"-nostats".into()]);}
    run_ffmpeg_diagnostics(ffmpeg, &args, stage, total, cancel, on_progress).map(|d| { let inputs=args.windows(2).filter(|p|p[0]=="-i").map(|p|p[1].clone()).collect::<Vec<_>>(); diagnostics::observe_run_inputs(stage, &inputs, &d); })
}

fn run_ffmpeg_diagnostics<F>(
    ffmpeg: &str,
    args: &[String],
    stage: &str,
    total: f64,
    cancel: Option<&CancelToken>,
    mut on_progress: F,
) -> Result<diagnostics::RunDiagnostics, MergeError>
where
    F: FnMut(f64),
{
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;

    if let Some(c)=cancel { c.checkpoint(); }
    if cancel.is_some_and(|c| c.is_cancelled()) {
        return Err(MergeError::Cancelled);
    }

    let mut child = crate::proc::command(ffmpeg)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| MergeError::Spawn(e.to_string()))?;

    // stdout 行 → 进度通道（避免阻塞主循环）
    let (tx, rx) = mpsc::channel::<f64>();
    let stdout_handle = child.stdout.take().map(|out| {
        std::thread::spawn(move || {
            let mut counts = diagnostics::ProgressCounts::default();
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                counts.observe(&line);
                if let Some(t) = parse_progress(&line) {
                    if tx.send(t).is_err() {
                        break;
                    }
                }
            }
            counts
        })
    });
    // stderr 单独收，同时抽干防止管道写满死锁
    let stderr_handle = child.stderr.take().map(|se| {
        std::thread::spawn(move || {
            let mut summary = diagnostics::LogSummary::default();
            summary.capture_complete = true;
            for line in BufReader::new(se).lines() {
                match line {
                    Ok(line) => summary.observe(&line),
                    Err(_) => { summary.capture_complete = false; break; }
                }
            }
            summary
        })
    });

    let mut cancelled = false;
    let status = loop {
        while let Ok(t) = rx.try_recv() {
            if total > 0.0 {
                on_progress((t / total).clamp(0.0, 1.0));
            }
        }
        #[cfg(target_os="macos")]
        if let Some(token) = cancel.filter(|token| token.pause_requested()) {
            match token.suspend_child(&mut child) {
                Ok(Some(st)) => break st,
                Ok(None) => {}
                Err(e) => {
                    token.cancel();
                    return Err(MergeError::Spawn(format!("暂停或继续编码失败：{e}")));
                }
            }
        }
        if !cancelled && cancel.is_some_and(|c| c.is_cancelled()) {
            cancelled = true;
            let _ = child.kill();
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(40)),
            Err(e) => return Err(MergeError::Spawn(e.to_string())),
        }
    };

    let progress = stdout_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    let log = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();

    if cancelled {
        return Err(MergeError::Cancelled);
    }
    if !status.success() {
        return Err(MergeError::Ffmpeg {
            stage: stage.to_string(),
            code: status.code(),
            stderr: format!("{}\n{}", log.issue_examples.join("\n"), log.stderr_tail),
        });
    }
    Ok(diagnostics::RunDiagnostics { exit_code: status.code(), progress, log })
}

#[cfg(all(test, unix))]
mod process_diagnostic_contract_tests {
    use super::*;
    #[test]
    fn successful_mock_process_keeps_input_errors_and_progress_without_running_media_tools() {
        let script = "printf '%s\\n' 'frame=70314' 'dup_frames=0' 'drop_frames=0' 'out_time_us=1000000' 'progress=end'; printf '%s\\n' '[h264 @ mock] [error] Invalid NAL unit size (100 > 4)' >&2";
        let result=run_ffmpeg_diagnostics("/bin/sh", &["-c".into(),script.into()], "mock", 1., None, |_|{}).unwrap();
        assert_eq!(result.exit_code,Some(0));assert_eq!(result.progress.frame,Some(70314));assert_eq!(result.progress.drop_frames,Some(0));
        assert!(result.progress.end_reported&&result.log.capture_complete);
        assert!(result.log.input_decode_error_lines>0);
        let mut d=diagnostics::TranscodeDiagnostics::started(result,Some(70328));d.check_metadata(Some(70314),true);
        assert!(d.warnings().iter().any(|w|w.code=="INPUT_DECODE_ERROR"));
        assert!(d.warnings().iter().any(|w|w.code=="FRAME_COUNT_METADATA_MISMATCH"));
        assert!(d.basic_check.is_none());
    }
    #[test]
    fn mock_nonzero_exit_and_cancel_still_fail() {
        let result=run_ffmpeg_diagnostics("/bin/sh", &["-c".into(),"printf '%s\\n' '[error] mock failure' >&2; exit 9".into()], "mock", 1., None, |_|{});
        assert!(matches!(result,Err(MergeError::Ffmpeg{code:Some(9),..})));
        let token=CancelToken::new();token.cancel();
        assert!(matches!(run_ffmpeg("__must_not_spawn__",&[],"mock",1.,Some(&token),|_|{}),Err(MergeError::Cancelled)));
    }
}

/// 智能合并入口。
pub fn smart_merge<F>(
    ffmpeg: &str,
    files: &[String],
    output: &str,
    options: &MergeOptions,
    mut on_progress: F,
) -> Result<MergeResult, MergeError>
where
    F: FnMut(f64),
{
    let scope=diagnostics::Scope::new(files.to_vec());
    if files.is_empty() {
        return Err(MergeError::NoInputs);
    }
    output::protect_inputs(output, files.iter().map(String::as_str))?;
    if options.no_overwrite && std::fs::symlink_metadata(output).is_ok() {
        return Err(MergeError::Io("输出文件已存在，请更换文件名".into()));
    }
    let started = std::time::Instant::now();
    stage(options,"preflight");

    let ffprobe = options
        .ffprobe
        .clone()
        .unwrap_or_else(|| probe::ffprobe_from_ffmpeg(ffmpeg));

    let mut inputs: Vec<MediaInfo> = Vec::with_capacity(files.len());
    if !options.sources.is_empty() && options.sources.len()!=files.len() { return Err(MergeError::Io("素材设置数量与输入不一致".into())); }
    for (index,f) in files.iter().enumerate() {
        let mut input=probe::probe(&ffprobe, f).map_err(MergeError::Probe)?;
        if let Some(source)=options.sources.get(index) { source.apply(&mut input).map_err(MergeError::Io)?; }
        inputs.push(input);
    }

    let hardware = options
        .hardware
        .clone()
        .unwrap_or_else(|| hw::detect(ffmpeg));

    let ext = std::path::Path::new(output).extension().and_then(|e| e.to_str()).unwrap_or("mp4");
    let plan = picture::compatibility_plan(
        &inputs,
        options.mode,
        &hardware,
        options.target_override.as_ref(),
        options.encode.speed, options.encode.tone_map, ext, &options.encode.picture,options.repair_bframes,options.repair_policy,
    ).map_err(|message|MergeError::Compatibility{kind:if message.contains("音频"){"audio_encoding_required"}else{"output_settings"}.into(),message})?;
    command::validate_profile(&inputs,&plan.target,&options.encode.encoding_profile).map_err(MergeError::Io)?;
    let total: f64 = inputs.iter().map(|i| i.duration).sum::<f64>()
        / command::normalize_speed(options.encode.speed);
    let cancel = options.cancel.clone();
    let destination=output.to_owned();
    let mut staged=output::StagedOutput::new(output)?;
    let staged_path=staged.path();let output=staged_path.as_str();
    let work = match workdir::OwnedWork::create(options.work_dir.as_deref(), "smartmerge"){Ok(work)=>work,Err(e)=>{let _=staged.cleanup();return Err(e)}};

    let _=work.join("compatible-video.mp4")?;let _=work.join("direct.ffconcat")?;let _=work.join("chapters.ffmetadata")?;
    let mut diagnostics = None;
    let mut executed_strategy=plan.strategy;
    let result = (|| -> Result<Vec<String>, MergeError> {
        let mut transcoded: Vec<String> = Vec::new();

        let mut execution_plan = plan.clone();
        let mut prepared = 0usize;
        let mut encoded_audio = 0usize;
        let mut extended_audio_packets=0u64;
        // Prepare every affected clip on its own original clock. In particular,
        // multi-file repairs must not fall back to the old audio-driven video
        // stretching path, and each clip's priming metadata remains independent.
        let prepass = options.repair_bframes && (plan.strategy != Strategy::CopyConcat || inputs.len()>1);
        // Encoding does not by itself recover the lost presentation order. Repair
        // affected inputs first, then apply the user's encoding/output settings.
        if prepass {
            for (idx, input) in inputs.iter().enumerate() {
                let report = bframes::inspect_audio(&input.file,input.audio_native_index()).map_err(MergeError::Io)?;
                if report.anomaly && report.status != "repairable" {
                    return Err(MergeError::Io("检测到当前规则无法安全修复的时间戳异常；请取消修复或更换素材".into()));
                }
                if report.status != "repairable" { continue; }
                let prepared_ext=if plan.strategy==Strategy::CopyConcat{ext}else{"mov"};
                let fixed = work.join(format!("timing_{idx}.{prepared_ext}"))?.to_string_lossy().into_owned();
                let d = compatibility::repair(ffmpeg,input,&fixed,&work,options,
                    &mut |p| on_progress(0.2 * (idx as f64 + p) / inputs.len() as f64))?;
                work.accept_written_file(std::path::Path::new(&fixed))?;work.accept_written_file(&std::path::Path::join(&work,"compatible-video.mp4"))?;
                if d["repaired_timestamp_files"].as_u64() != Some(1) {
                    return Err(MergeError::Io("素材检测结果已变化，请重新检测".into()));
                }
                execution_plan.inputs[idx] = probe::probe(&ffprobe, &fixed).map_err(MergeError::Probe)?;
                execution_plan.inputs[idx].picture_override=input.picture_override.clone();
                encoded_audio += usize::from(d["audio_encoded"].as_bool()==Some(true));
                extended_audio_packets+=d["extended_audio_packets"].as_u64().unwrap_or(0);
                prepared += 1;
            }
            diagnostics = Some(serde_json::json!({"route":"repair-then-process", "repaired_timestamp_files":prepared,
                "detected_timestamp_files":prepared, "requires_encoding":plan.strategy != Strategy::CopyConcat,
                "audio_encoded_files":encoded_audio,"video_encoded":plan.strategy==Strategy::EncodeConcat}));
        }
        let mut progress = |p: f64| on_progress(if prepass { 0.2 + 0.8 * p } else { p });
        match plan.strategy {
            Strategy::EncodeConcat => {
                stage(options,"video_encode");
                let mut args = command::build_encode_concat(&execution_plan, output, &options.encode);
                let metadata=work.join("chapters.ffmetadata")?;let count=chapters::metadata(ffmpeg,&inputs,command::normalize_speed(options.encode.speed),&metadata)?;chapters::attach(&mut args,execution_plan.inputs.len(),&metadata,count);
                run_ffmpeg(ffmpeg, &args, "encode-concat", total, cancel.as_ref(), &mut progress)?;
                transcoded.extend(files.iter().cloned());
            }
            Strategy::CopyConcat => {
                stage(options,"timeline_check");
                let attempt=if options.repair_bframes && inputs.len()==1 && !prepass {
                    compatibility::repair(ffmpeg,&inputs[0],output,&work,options,&mut progress).map(Some)
                }else if prepass {direct_concat::compatible(&execution_plan.inputs,output,false,cancel.as_ref(),&mut progress)}
                    else {direct_concat::native(&inputs,output,options.repair_bframes,cancel.as_ref(),&mut progress)};
                diagnostics=match attempt{
                    Ok(d)=>d,
                    Err(e) if options.repair_bframes && compatibility::eligible(&e)=>None,
                    Err(e)=>return Err(e),
                };
                if diagnostics.is_none() && options.repair_bframes {
                    if inputs.len()==1 && !prepass {
                        let d=compatibility::repair(ffmpeg,&inputs[0],output,&work,options,&mut progress)?;
                        diagnostics=Some(d);
                    } else {
                        for (idx,input) in inputs.iter().enumerate(){
                            let report=bframes::inspect_audio(&input.file,-1).map_err(MergeError::Io)?;
                            if !report.anomaly{continue;}
                            if prepass{continue;}
                            let fixed=work.join(format!("compatible-{idx}.mp4"))?.to_string_lossy().into_owned();
                            let d=compatibility::repair(ffmpeg,input,&fixed,&work,options,&mut |p|progress(0.4*(idx as f64+p)/inputs.len() as f64))?;
                            work.accept_written_file(std::path::Path::new(&fixed))?;work.accept_written_file(&std::path::Path::join(&work,"compatible-video.mp4"))?;
                            execution_plan.inputs[idx]=probe::probe(&ffprobe,&fixed).map_err(MergeError::Probe)?;
                            execution_plan.inputs[idx].picture_override=input.picture_override.clone();
                            encoded_audio+=usize::from(d["audio_encoded"].as_bool()==Some(true));
                            extended_audio_packets+=d["extended_audio_packets"].as_u64().unwrap_or(0);prepared+=1;
                        }
                        let mut join=direct_concat::compatible(&execution_plan.inputs,output,false,cancel.as_ref(),&mut |p|progress(0.4+0.6*p));
                        if join.as_ref().is_err_and(compatibility::eligible) && options.repair_policy!=RepairPolicy::Lossless {
                            // Per-clip AAC/HE-AAC trims can straddle a join. Never
                            // discard their audible samples or stretch video.
                            for idx in 0..execution_plan.inputs.len(){
                                if execution_plan.inputs[idx].audio.is_none(){continue;}
                                let input=&execution_plan.inputs[idx];let fixed=work.join(format!("audio-compatible-{idx}.mp4"))?.to_string_lossy().into_owned();
                                compatibility::normalize_audio(ffmpeg,input,&fixed,options,&mut |p|progress(0.4+0.3*(idx as f64+p)/inputs.len() as f64))?;
                                work.accept_written_file(std::path::Path::new(&fixed))?;
                                let picture=input.picture_override.clone();execution_plan.inputs[idx]=probe::probe(&ffprobe,&fixed).map_err(MergeError::Probe)?;execution_plan.inputs[idx].picture_override=picture;
                            }
                            encoded_audio=execution_plan.inputs.iter().filter(|i|i.audio.is_some()).count();
                            join=direct_concat::compatible(&execution_plan.inputs,output,false,cancel.as_ref(),&mut |p|progress(0.7+0.29*p));
                        }
                        let join=match join{
                            Err(MergeError::Compatibility{kind,..}) if kind=="container" && options.repair_policy==RepairPolicy::Full=>{
                                // Inputs already have proven presentation order. Only
                                // a container limitation can authorize this last tier.
                                stage(options,"video_encode");
                                let args=command::build_encode_concat(&execution_plan,output,&options.encode);
                                run_ffmpeg(ffmpeg,&args,"完整兼容编码",total,cancel.as_ref(),&mut progress)?;
                                executed_strategy=Strategy::EncodeConcat;transcoded.extend(files.iter().cloned());
                                Some(serde_json::json!({"route":"compatibility-encode-concat","video_encoded":true,"requires_encoding":true}))
                            }
                            other=>other?,
                        };
                        if let Some(mut d)=join{
                            d["route"]="repair-then-copy-concat".into();d["repaired_timestamp_files"]=prepared.into();
                            d["audio_encoded_files"]=encoded_audio.into();d["requires_encoding"]=(encoded_audio>0||executed_strategy==Strategy::EncodeConcat).into();
                            d["audio_encoded"]=(encoded_audio>0).into();d["video_encoded"]=(executed_strategy==Strategy::EncodeConcat).into();
                            d["audio_timeline_preserved"]=(encoded_audio==0).into();d["extended_audio_packets"]=extended_audio_packets.into();
                            diagnostics=Some(d);
                        }
                    }
                }
                if diagnostics.is_none() {
                    if options.repair_bframes && prepared==0 {
                        return Err(MergeError::Io("当前组合无法直接无损修复，请选择编码模式后重试（将重新编码）".into()));
                    }
                    let copy_inputs=if prepared>0 {&execution_plan.inputs}else{&inputs};
                    let mut portable=copy_inputs.clone();
                    // The concat demuxer requires a uniform stream layout. Normalize
                    // stream selection losslessly before its portable fallback.
                    if copy_inputs.iter().any(|i|i.audio_tracks.len()>1 || (i.audio.is_none()&&!i.audio_tracks.is_empty())) {
                        for (index,input) in copy_inputs.iter().enumerate() {
                            let selected=work.join(format!("selected_{index}.mkv"))?.to_string_lossy().into_owned();
                            let mut args=vec!["-v".into(),"warning".into(),"-y".into(),"-progress".into(),"pipe:1".into(),"-i".into(),input.file.clone(),"-map".into(),"0:v:0".into()];
                            input.map_audio(&mut args,0);
                            args.extend(["-map_metadata".into(),"0".into(),"-map_chapters".into(),"0".into(),"-c".into(),"copy".into(),selected.clone()]);
                            run_ffmpeg(ffmpeg,&args,"select audio",input.duration,cancel.as_ref(),|_|{})?;
                            portable[index]=probe::probe(&ffprobe,&selected).map_err(MergeError::Probe)?;
                        }
                    }
                    let args = direct_concat::command(ffmpeg, &portable, copy_inputs, output, &work)?;
                    run_ffmpeg(ffmpeg, &args, "direct-concat", total, cancel.as_ref(), &mut progress)?;
                    diagnostics = Some(serde_json::json!({"route":"concat-demuxer"}));
                }
                if prepass && diagnostics.as_ref().is_some_and(|d|d["route"]!="repair-then-copy-concat") {
                    let join_route = diagnostics.as_ref().and_then(|d| d["route"].as_str()).unwrap_or("unknown").to_owned();
                    diagnostics = Some(serde_json::json!({"route":"repair-then-copy-concat", "join_route":join_route,
                        "repaired_timestamp_files":prepared, "detected_timestamp_files":prepared,
                        "requires_encoding":encoded_audio>0||executed_strategy==Strategy::EncodeConcat,
                        "audio_encoded_files":encoded_audio,"audio_encoded":encoded_audio>0,"video_encoded":executed_strategy==Strategy::EncodeConcat,
                        "audio_timeline_preserved":encoded_audio==0,"extended_audio_packets":extended_audio_packets}));
                }
            }
            Strategy::Hybrid => {
                let mut segments: Vec<String> = Vec::new();
                let mut completed=0.0;
                for (idx, input) in execution_plan.inputs.iter().enumerate() {
                    stage(options,"segment");
                    let action = plan.actions[idx];
                    let seg = work.join(format!("seg_{idx:04}.ts"))?;
                    let seg_str = seg.to_string_lossy().into_owned();
                    let args = command::build_segment_with_audio(input, &plan.target, action, &seg_str, &options.encode,
                        execution_plan.inputs.iter().any(|i|i.audio.is_some()));
                    run_ffmpeg(
                        ffmpeg,
                        &args,
                        &format!("segment {idx} ({})", action.as_str()),
                        input.duration / command::normalize_speed(options.encode.speed),
                        cancel.as_ref(),
                        &mut |p|progress(0.7*(completed+p*input.duration)/inputs.iter().map(|i|i.duration).sum::<f64>()),
                    )?;
                    if action != FileAction::Copy {
                        transcoded.push(files[idx].clone());
                    }
                    segments.push(seg_str);
                    completed+=input.duration;
                }

                let list_file = work.join("concat.txt")?;
                let list_body: String = segments
                    .iter()
                    .map(|s| format!("file '{}'", s.replace('\\', "/").replace('\'', "'\\''")))
                    .collect::<Vec<_>>()
                    .join("\n");
                std::fs::write(&list_file, list_body).map_err(|e| MergeError::Io(e.to_string()))?;

                let mut args = command::build_concat_from_segments(output, &list_file.to_string_lossy());
                let final_path=args.pop().unwrap();
                // The planner allows HEVC TS joins only for identical hvc1 configurations
                // with no video re-encode. Do not relabel arbitrary mixed streams.
                if plan::apple_hevc(ext, &plan.target.codec, inputs.len()) {
                    args.extend(["-tag:v:0".to_owned(), "hvc1".to_owned()]);
                }
                container::push_movie_clock(&mut args,output,inputs.iter().any(|i|i.audio.is_some()).then_some(plan.target.audio.sample_rate));args.push(final_path);
                let metadata=work.join("chapters.ffmetadata")?;let count=chapters::metadata(ffmpeg,&inputs,command::normalize_speed(options.encode.speed),&metadata)?;chapters::attach(&mut args,1,&metadata,count);
                stage(options,"joining");
                run_ffmpeg(ffmpeg, &args, "concat", total, cancel.as_ref(), &mut |p|progress(0.7+0.29*p))?;
            }
        }
        let expected=merge_expected(&inputs,&plan,executed_strategy,options,&diagnostics,&destination,total,files);
        if let Err(error)=chapters::rebuild_if_needed(ffmpeg,&inputs,output,&work,options,&mut staged,&expected,files){
            staged.accept_written_file(std::path::Path::new(output).file_name().unwrap().to_str().unwrap())?;
            staged.retain()?;
            if staged.directory().join("save-recovery.json").is_file(){return Err(MergeError::OutputPending{path:output.into(),message:format!("章节修复已完成，保存交接失败，可仅重试保存：{error}")});}
            return Err(MergeError::Io(format!("视频处理已结束，但章节封装失败；成片未发布，暂存位置：{output}；{error}")));
        }
        Ok(transcoded)
    })();

    work.cleanup_notice();

    let transcoded = match result{Ok(v)=>v,Err(e)=>{if !staged.is_retained(){if let Err(cleanup)=staged.cleanup(){return Err(e.cleanup_context(format!("临时文件待清理 {}：{cleanup}",staged.directory().display())))}}return Err(e)}};
    if let Err(e)=compatibility::cancelled(cancel.as_ref()){let _=staged.cleanup();return Err(e)}
    stage(options,"finalize");
    staged.accept_written_file(std::path::Path::new(&staged_path).file_name().unwrap().to_str().ok_or_else(||MergeError::Io("暂存文件名无效".into()))?)?;
    staged.retain()?;
    let expected=merge_expected(&inputs,&plan,executed_strategy,options,&diagnostics,&destination,total,files);
    let checked=output_check::inspect(&ffprobe,output,&expected).map_err(|e|MergeError::Io(format!("{e}；暂存成片已保留：{output}")))?;
    output_check::require(&checked.0,output)?;
    if scope.has_intermediate_chapter_errors() {
        // The staged output already passed the MP4 reference check (or rebuild)
        // and its own metadata probe. Also verify that no chapters were lost.
        let count = chapters::verify_after_intermediate_error(&ffprobe, &inputs, output)
            .map_err(|e| MergeError::Io(format!("成片章节复查失败：{e}；暂存成片已保留：{output}")))?;
        scope.resolve_intermediate_chapters(count);
    }
    let mut report=scope.report();report.warnings.extend(checked.0.warnings.clone());report.basic_check=Some(checked.0);
    if report.needs_review(){return Err(MergeError::Io(format!("处理完成但观察到重要异常，未作为普通成功输出；成片保留：{output}；{}",serde_json::to_string(&report).unwrap_or_default())));}
    let d=diagnostics.get_or_insert_with(||serde_json::json!({}));d["operation"]=serde_json::to_value(&report).unwrap();
    let name=std::path::Path::new(output).file_name().unwrap().to_str().unwrap();
    #[cfg(target_os="macos")]
    if plan::apple_hevc(ext, &checked.1.video.codec, inputs.len()) {
        stage(options, "apple_preview");
        let points = apple_preview::verify(output, &inputs, &checked.1,
            command::normalize_speed(options.encode.speed), cancel.as_ref())?;
        d["mac_preview_seconds"] = serde_json::json!(points);
    }
    staged.save_recovery(name,&expected,files,&report)?;
    let saved = if options.no_overwrite { staged.commit_new() } else { staged.commit() };
    saved.map_err(|e|MergeError::OutputPending{path:output.into(),message:format!("视频处理已完成，保存失败，可仅重试保存：{e}")})?;staged.release();
    if let Some(notice)=staged.cleanup_after_save(){diagnostics.as_mut().unwrap()["output_cleanup"]=serde_json::to_value(notice).unwrap();}
    on_progress(1.0);

    Ok(MergeResult {
        strategy: executed_strategy,
        output: destination,
        elapsed_ms: started.elapsed().as_millis(),
        transcoded,
        diagnostics,
        plan,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffmpeg_progress_line() {
        assert_eq!(parse_progress("out_time_us=1500000"), Some(1.5));
        assert_eq!(parse_progress("  out_time_us=0  "), Some(0.0));
        assert_eq!(parse_progress("frame=10"), None);
        assert_eq!(parse_progress("out_time_us=N/A"), None);
    }

    #[test]
    fn ffprobe_path_derivation() {
        use std::path::Path;
        assert_eq!(probe::ffprobe_from_ffmpeg("ffmpeg"), "ffprobe");
        // 同目录同名替换，分隔符跟随平台
        let directory = Path::new("bin");
        let executable = directory.join("ffmpeg.exe");
        let expected = directory.join("ffprobe.exe");
        assert_eq!(probe::ffprobe_from_ffmpeg(&executable.to_string_lossy()), expected.to_string_lossy());
        #[cfg(windows)]
        assert_eq!(probe::ffprobe_from_ffmpeg("C:\\bin\\ffmpeg.exe"), "C:\\bin\\ffprobe.exe");
        let expect_unix = Path::new("/usr/local/bin").join("ffprobe");
        assert_eq!(
            probe::ffprobe_from_ffmpeg("/usr/local/bin/ffmpeg"),
            expect_unix.to_string_lossy()
        );
    }

    #[test]
    fn empty_inputs_rejected() {
        let r = smart_merge("ffmpeg", &[], "out.mp4", &MergeOptions::default(), |_| {});
        assert!(matches!(r, Err(MergeError::NoInputs)));
    }
}

pub fn retry_output_save(ffmpeg:&str,path:&str,cancel:&CancelToken)->Result<serde_json::Value,MergeError>{save_recovery::retry(ffmpeg,path,cancel)}

fn merge_expected(inputs:&[MediaInfo],plan:&plan::Plan,executed_strategy:Strategy,options:&MergeOptions,diagnostics:&Option<serde_json::Value>,destination:&str,total:f64,files:&[String])->output_check::Expected {
    let mut expected=output_check::Expected::source(&inputs[0],destination,total);
    let audio_encoded=diagnostics.as_ref().is_some_and(|d|d["audio_encoded"].as_bool()==Some(true));
    if executed_strategy!=Strategy::CopyConcat{expected.target(&plan.target,inputs.iter().any(|i|i.audio.is_some()));if executed_strategy==Strategy::Hybrid&&options.target_override.as_ref().is_none_or(|o|o.fps.is_none()){expected.fps=None;}}
    else {
       // Native/concat joins retain legal gaps: preceding clips occupy their
       // AV span, not just the video duration. Do not incorrectly sum track durations.
       let spans=inputs.iter().map(|i|{let v=i.timing.video.duration?;let a=i.audio_index.and_then(|n|i.timing.audio.get(&n)).and_then(|t|t.duration).unwrap_or(v);Some(v.max(a))}).collect::<Option<Vec<_>>>();
       if let (Some(spans),Some(last))=(spans,inputs.last()){let before=spans[..spans.len()-1].iter().sum::<f64>();expected.video_duration=last.timing.video.duration.map(|d|before+d);expected.audio_duration=last.audio_index.and_then(|n|last.timing.audio.get(&n)).and_then(|t|t.duration).map(|d|before+d);}else{expected.video_duration=None;expected.audio_duration=None;}
       if audio_encoded{expected.audio=Some(("aac".into(),2,48000));expected.audio_duration=Some(total);}}
    expected.input_bytes=files.iter().filter_map(|p|std::fs::metadata(p).ok()).map(|m|m.len()).sum();
    expected
}
