//! 统一时间轴：把「剪切」和「合并」统一成同一个模型。
//!
//! 输出内容 = 一串 [`TimelineItem`]（文件 + 起止时间），按顺序渲染。
//! 这样 Bandicut 那种"所有文件排在一条时间轴上"的交互就有了引擎支撑：
//!
//! ```text
//! [A.mp4 0-24s][B.mp4 0-22s][A.mp4 5-8s][C.mp4 10-15s]
//!        └──────────── 一次渲染成一条视频 ────────────┘
//! ```
//!
//! 逐项决策（与合并引擎的策略一脉相承）：
//! - `Copy`     整文件 + 规格匹配     → 码流拷贝（零损失）
//! - `TrimCopy` 片段 + 规格匹配       → 裁切拷贝（起点吸附到关键帧）
//! - `Transcode` 规格不匹配            → 归一化重编码
//!
//! 全部 `Copy` 时走 concat demuxer 直接拼接；否则逐段转成 MPEG-TS 再拼
//! （TS 内联 SPS/PPS，能安全处理不同参数的片段）。

use std::collections::HashMap;


use crate::cancel::CancelToken;
use crate::command::{audio_encode_args, encoder_args, EncodeOptions};
use crate::cut::{parse_keyframe_packets, snap_to_keyframe};
use crate::fingerprint::{audio_key, video_key};
use crate::plan::{pick_target, TargetOverride};
use crate::probe::MediaInfo;
use crate::MergeError;

/// 时间轴上的一个条目：某个文件的某个区间
#[derive(Debug, Clone, PartialEq)]
pub struct TimelineItem {
    pub file: String,
    pub start: f64,
    pub end: f64,
}

impl TimelineItem {
    pub fn new(file: impl Into<String>, start: f64, end: f64) -> Self {
        Self {
            file: file.into(),
            start,
            end,
        }
    }
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemAction {
    /// 整文件、规格匹配 → 直接拷贝
    Copy,
    /// 片段、规格匹配 → 裁切拷贝（起点吸附关键帧）
    TrimCopy,
    /// 规格不匹配 → 归一化重编码
    Transcode,
}

impl ItemAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            ItemAction::Copy => "copy",
            ItemAction::TrimCopy => "trim-copy",
            ItemAction::Transcode => "transcode",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TimelineOptions {
    pub work_dir:Option<std::path::PathBuf>,
    pub exact_fast: bool,
    pub target: Option<TargetOverride>,
    pub encode: EncodeOptions,
    pub hw_family: Option<String>,
    /// 裁切拷贝时是否把起点吸附到关键帧（false = 交给 ffmpeg 自己 seek）
    pub snap_keyframes: bool,
    /// 强制重编码：每段都走 Transcode，帧精确但慢（对应界面上的「编码模式」）
    pub force_encode: bool,
    pub cancel: Option<CancelToken>,
}

#[derive(Debug, Clone)]
pub struct TimelineResult {
    pub diagnostics:crate::diagnostics::OperationReport,
    pub exact_cut: Option<crate::exact_cut::Report>,
    pub output: String,
    pub elapsed_ms: u128,
    pub items: Vec<TimelineItem>,
    pub actions: Vec<ItemAction>,
    /// (item 下标, 原起点, 吸附后起点)
    pub snapped: Vec<(usize, f64, f64)>,
}

/* --------------------------- 规划 --------------------------- */

/// 由输入条目推导每项的动作（纯函数，便于单测）
pub fn plan_items(
    items: &[TimelineItem],
    infos: &HashMap<String, MediaInfo>,
    base: &MediaInfo,
) -> Vec<ItemAction> {
    plan_items_ex(items, infos, base, false)
}

/// 同 [`plan_items`]，但可强制全部重编码（帧精确）。
pub fn plan_items_ex(
    items: &[TimelineItem],
    infos: &HashMap<String, MediaInfo>,
    base: &MediaInfo,
    force_encode: bool,
) -> Vec<ItemAction> {
    items
        .iter()
        .map(|it| {
            if force_encode {
                return ItemAction::Transcode;
            }
            let Some(info) = infos.get(&it.file) else {
                return ItemAction::Transcode;
            };
            let full = it.start <= 1e-3 && it.end >= info.duration - 1e-3;
            let vmatch = video_key(info) == video_key(base);
            let amatch = audio_key(info) == audio_key(base);
            if vmatch && amatch {
                if full {
                    ItemAction::Copy
                } else {
                    ItemAction::TrimCopy
                }
            } else {
                ItemAction::Transcode
            }
        })
        .collect()
}

/* --------------------------- 命令构造 --------------------------- */

fn gpu_decode_args(info: &MediaInfo, hw_family: Option<&str>) -> Vec<String> {
    let c = info.video.codec.as_str();
    match hw_family {
        Some("nvenc") if matches!(c, "h264" | "hevc" | "av1") => {
            vec!["-hwaccel".into(), "cuda".into(), "-hwaccel_output_format".into(), "cuda".into()]
        }
        Some("qsv") if matches!(c, "h264" | "hevc") => vec!["-hwaccel".into(), "qsv".into()],
        Some("videotoolbox") if matches!(c, "h264" | "hevc") => {
            vec!["-hwaccel".into(), "videotoolbox".into()]
        }
        _ => vec![],
    }
}

fn video_chain(info: &MediaInfo, base: &MediaInfo, opts: &TimelineOptions) -> Vec<String> {
    let mut c = Vec::new();
    if opts.hw_family.as_deref() == Some("nvenc") {
        c.push("hwdownload".into());
        c.push("format=nv12".into());
    }
    let (bw, bh) = (base.video.width, base.video.height);
    let scaled = info.video.width != bw || info.video.height != bh;
    if scaled {
        c.push(format!(
            "scale={bw}:{bh}:force_original_aspect_ratio=decrease:flags=lanczos"
        ));
        c.push(format!("pad={bw}:{bh}:(ow-iw)/2:(oh-ih)/2:color=black"));
    }
    // 同 command.rs：缩放后 SAR 可能变成 1216:1215 之类，拼接前必须归一
    if scaled || info.video.sar != "1:1" {
        c.push("setsar=1".into());
    }
    if (info.video.fps - base.video.fps).abs() > 0.001 {
        c.push(format!("fps={}", base.video.fps));
    }
    if info.video.pix_fmt != base.video.pix_fmt {
        c.push(format!("format={}", base.video.pix_fmt));
    }
    if opts.encode.tone_map && info.video.is_hdr() {
        c.push("zscale=transfer=linear".into());
        c.push("tonemap=hable:param=1.4".into());
        c.push("zscale=transfer=bt709:primaries=bt709:matrix=bt709".into());
        c.push("format=yuv420p".into());
    }
    match crate::command::video_speed_filter(&opts.encode) {
        Some(f) => c.push(f),
        None => c.push("setpts=PTS-STARTPTS".into()),
    }
    c
}

/// 单个条目的 TS 片段命令
pub fn build_item_segment(
    info: &MediaInfo,
    item: &TimelineItem,
    action: ItemAction,
    base: &MediaInfo,
    out_ts: &str,
    opts: &TimelineOptions,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-v".into(),
        "warning".into(),
    ];

    match action {
        ItemAction::Copy => {
            args.extend(["-fflags".into(), "+genpts".into(), "-i".into(), info.file.clone()]);
            args.extend(["-map".into(), "0:v:0".into()]);
            info.map_audio(&mut args, 0);
            args.extend(["-c".into(), "copy".into()]);
        }
        ItemAction::TrimCopy => {
            // -ss/-to 都在 -i 前：会吸附到不晚于 start 的关键帧（码流拷贝固有行为）
            args.extend(["-fflags".into(), "+genpts".into()]);
            args.extend(["-ss".into(), format!("{:.6}", item.start)]);
            args.extend(["-to".into(), format!("{:.6}", item.end)]);
            args.extend(["-i".into(), info.file.clone()]);
            args.extend(["-map".into(), "0:v:0".into()]);
            info.map_audio(&mut args, 0);
            args.extend(["-c".into(), "copy".into()]);
        }
        ItemAction::Transcode => {
            let chain = video_chain(info, base, opts).join(",");
            args.extend(gpu_decode_args(info, opts.hw_family.as_deref()));
            args.extend(["-fflags".into(), "+genpts".into()]);
            args.extend(["-ss".into(), format!("{:.6}", item.start)]);
            args.extend(["-to".into(), format!("{:.6}", item.end)]);
            args.extend(["-i".into(), info.file.clone()]);

            if info.audio.is_some() {
                args.extend(["-filter_complex".into(), format!(
                    "[0:v]{chain}[v];[0:{audio}]aresample=48000:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo{at},asetpts=N/SR/TB[a]",
                    at = crate::command::atempo_suffix(&opts.encode), audio=info.audio_spec()
                )]);
                args.extend(["-map".into(), "[v]".into(), "-map".into(), "[a]".into()]);
            } else {
                let dur = item.duration().max(0.01) / crate::command::normalize_speed(opts.encode.speed);
                args.extend([
                    "-f".into(), "lavfi".into(),
                    "-t".into(), format!("{dur:.6}"),
                    "-i".into(), "anullsrc=r=48000:cl=stereo".into(),
                ]);
                args.extend(["-filter_complex".into(), format!("[0:v]{chain}[v]")]);
                args.extend(["-map".into(), "[v]".into(), "-map".into(), "1:a:0".into()]);
                args.extend(["-shortest".into()]);
            }

            let codec = base.video.codec.eq_ignore_ascii_case("hevc");
            let encoder = match (codec, opts.hw_family.as_deref()) {
                (true, Some("nvenc")) => "hevc_nvenc",
                (true, Some("qsv")) => "hevc_qsv",
                (true, Some("amf")) => "hevc_amf",
                (true, Some("videotoolbox")) => "hevc_videotoolbox",
                (true, _) => "libx265",
                (false, Some("nvenc")) => "h264_nvenc",
                (false, Some("qsv")) => "h264_qsv",
                (false, Some("amf")) => "h264_amf",
                (false, Some("videotoolbox")) => "h264_videotoolbox",
                _ => "libx264",
            };
            args.extend(encoder_args(
                if codec { "hevc" } else { "h264" },
                encoder,
                &opts.encode,
            ));
            args.extend(["-pix_fmt".into(), base.video.pix_fmt.clone()]);
            args.extend(audio_encode_args(&opts.encode));
        }
    }

    args.extend(["-f".into(), "mpegts".into(), out_ts.into()]);
    args
}

pub fn build_concat(out: &str, list_file: &str) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-v".into(),
        "warning".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-f".into(),
        "concat".into(),
        "-safe".into(),
        "0".into(),
        "-i".into(),
        list_file.into(),
        "-c".into(),
        "copy".into(),
    ];
    // 容器参数（-movflags 只有 MP4/MOV 认识）
    crate::container::push_muxer(&mut args, out);
    args.push(out.into());
    args
}

/* --------------------------- 执行 --------------------------- */

pub(crate) fn run(ffmpeg:&str,args:&[String],stage:&str,total:f64,cancel:Option<&CancelToken>,progress:impl FnMut(f64))->Result<(),MergeError>{crate::run_ffmpeg(ffmpeg,args,stage,total,cancel,progress)}

/// 渲染整条时间轴。`infos` 需覆盖 `items` 里出现的所有文件。
pub fn render_timeline(
    ffmpeg: &str,
    items: &[TimelineItem],
    infos: &HashMap<String, MediaInfo>,
    output: &str,
    opts: &TimelineOptions,
    mut on_progress: impl FnMut(f64),
) -> Result<TimelineResult, MergeError> {
    if items.is_empty(){return Err(MergeError::NoInputs);}
    crate::output::protect_inputs(output,items.iter().map(|i|i.file.as_str()))?;
    if !std::path::Path::new(output).parent().unwrap_or(std::path::Path::new(".")).is_dir(){return Err(MergeError::Io("输出目录不存在，请先选择已有目录".into()));}
    let scope=crate::diagnostics::Scope::new(items.iter().map(|i|i.file.clone()).collect());
    let mut staged=crate::output::StagedOutput::new(output)?;let path=staged.path();
    let result=render_timeline_impl(ffmpeg,items,infos,&path,opts,&mut on_progress);
    let mut result=match result{Ok(r)=>r,Err(e)=>{if let Err(c)=staged.cleanup(){return Err(MergeError::Io(format!("{e}；{c}")));}return Err(e)}};
    staged.accept_written_file(std::path::Path::new(&path).file_name().unwrap().to_str().unwrap())?;staged.retain()?;
    let first=infos.get(&items[0].file).ok_or(MergeError::NoInputs)?;
    let duration=items.iter().enumerate().map(|(n,i)|i.end-result.snapped.iter().find(|(j,_,_)|*j==n).map(|(_,_,to)|*to).unwrap_or(i.start)).sum::<f64>()/crate::command::normalize_speed(opts.encode.speed);
    let mut expected=crate::output_check::Expected::source(first,output,duration);
    if result.actions.iter().any(|a|*a==ItemAction::Transcode){
        let hw=crate::Hardware::forced(opts.hw_family.as_deref().unwrap_or("cpu"));
        let mut distinct=Vec::new();for i in items{if !distinct.iter().any(|v:&MediaInfo|v.file==i.file){distinct.push(infos[&i.file].clone());}}
        let target=crate::picture::export_plan(&distinct,crate::Mode::Encode,&hw,opts.target.as_ref(),opts.encode.speed,false,&expected.container,&opts.encode.picture).map_err(MergeError::Io)?.target;
        expected.target(&target,distinct.iter().any(|i|i.audio.is_some()));
        if !result.actions.iter().all(|a|*a==ItemAction::Transcode)&&opts.target.as_ref().is_none_or(|o|o.fps.is_none()){expected.fps=None;}
    }else if result.exact_cut.as_ref().is_some_and(|r|r.fallback_reason.is_none())&&first.audio.is_some(){expected.audio=Some(("aac".into(),2,48000));}
    let (check,_,_)=crate::output_check::inspect(&crate::probe::ffprobe_from_ffmpeg(ffmpeg),&path,&expected)?;crate::output_check::require(&check,&path)?;
    result.diagnostics=scope.report();result.diagnostics.warnings.extend(check.warnings.clone());result.diagnostics.basic_check=Some(check);
    if result.diagnostics.needs_review(){return Err(MergeError::Io(format!("时间轴处理存在重要异常，成片保留：{path}；{}",serde_json::to_string(&result.diagnostics).unwrap_or_default())));}
    staged.commit()?;staged.release();if let Some(n)=staged.cleanup_after_save(){result.diagnostics.warnings.push(crate::diagnostics::Warning{code:"TEMP_CLEANUP_PENDING".into(),message:n.message});}
    result.output=output.into();Ok(result)
}
fn render_timeline_impl(ffmpeg:&str,items:&[TimelineItem],infos:&HashMap<String,MediaInfo>,output:&str,opts:&TimelineOptions,mut on_progress:&mut dyn FnMut(f64))->Result<TimelineResult,MergeError>{
    crate::output::protect_inputs(output, items.iter().map(|item| item.file.as_str()))?;
    for item in items {
        if !item.start.is_finite()||!item.end.is_finite()||item.start<0.||item.end<=item.start||infos.get(&item.file).is_none_or(|i|item.end>i.duration+0.05) {return Err(MergeError::Io("截取区间无效".into()));}
    }
    if items.is_empty() {
        return Err(MergeError::NoInputs);
    }
    let started = std::time::Instant::now();
    if opts.exact_fast {
        let report=crate::exact_cut::attempt(ffmpeg,items,infos,output,opts,&mut on_progress)?;
        if report.fallback_reason.is_none(){return Ok(TimelineResult {diagnostics:Default::default(),exact_cut:Some(report),output:output.into(),elapsed_ms:started.elapsed().as_millis(),items:items.to_vec(),actions:vec![ItemAction::TrimCopy;items.len()],snapped:vec![]});}
        let mut fallback=opts.clone();fallback.exact_fast=false;fallback.force_encode=true;
        let parent=std::path::Path::new(output).parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
        let work=crate::workdir::OwnedWork::create(Some(parent),"ojc_exact_fallback")?;
        let staged=work.join(std::path::Path::new(output).file_name().unwrap())?;
        let result=render_timeline_impl(ffmpeg,items,infos,&staged.to_string_lossy(),&fallback,&mut |p|on_progress(0.8+0.2*p));
        let result=result.and_then(|mut r|{std::fs::rename(&staged,output).map_err(|e|MergeError::Io(e.to_string()))?;r.output=output.into();r.elapsed_ms=started.elapsed().as_millis();r.exact_cut=Some(report);Ok(r)});
        work.cleanup_notice();return result;
    }

    // 基准规格：首个源（可用 override 覆盖）
    let distinct: Vec<MediaInfo> = {
        let mut seen = std::collections::HashSet::new();
        items
            .iter()
            .filter(|i| seen.insert(i.file.clone()))
            .filter_map(|i| infos.get(&i.file).cloned())
            .collect()
    };
    if distinct.is_empty() {
        return Err(MergeError::Io("没有可用的输入文件信息".into()));
    }
    let hw = crate::hw::Hardware::forced(opts.hw_family.as_deref().unwrap_or("cpu"));
    opts.encode.picture.validate().map_err(MergeError::Io)?;
    let mut target = pick_target(&distinct, &hw);
    for info in &distinct {if let Some(p)=&info.picture_override {p.validate().map_err(MergeError::Io)?;}}
    let first_picture=distinct[0].picture_override.as_ref().unwrap_or(&opts.encode.picture);
    if distinct.iter().any(|i|i.picture_override.as_ref().unwrap_or(&opts.encode.picture).active()) {
        let (w,h)=distinct[0].video.display_dimensions();
        (target.video.width,target.video.height)=first_picture.dimensions(w,h);
    }
    if let Some(o) = &opts.target {
        if let Some(w) = o.width {
            target.video.width = w;
        }
        if let Some(h) = o.height {
            target.video.height = h;
        }
        if let Some(f) = o.fps.filter(|f| *f > 0.0) {
            target.video.fps = f;
        }
        if let Some(c) = &o.codec {
            let c = c.to_ascii_lowercase();
            target.codec = if c == "hevc" || c == "h265" { "hevc".into() } else { "h264".into() };
            target.encoder = match (target.codec.as_str(), opts.hw_family.as_deref()) {
                ("hevc", Some("nvenc")) => "hevc_nvenc".into(),
                ("hevc", Some("qsv")) => "hevc_qsv".into(),
                ("hevc", Some("amf")) => "hevc_amf".into(),
                ("hevc", Some("videotoolbox")) => "hevc_videotoolbox".into(),
                ("hevc", _) => "libx265".into(),
                (_, Some("nvenc")) => "h264_nvenc".into(),
                (_, Some("qsv")) => "h264_qsv".into(),
                (_, Some("amf")) => "h264_amf".into(),
                (_, Some("videotoolbox")) => "h264_videotoolbox".into(),
                _ => "libx264".into(),
            };
        }
    }

    crate::command::validate_profile(&distinct,&target,&opts.encode.encoding_profile).map_err(MergeError::Io)?;

    // 有效基准：把 override 应用到 base 上，供动作判定使用
    let first = &distinct[0];
    let mut base = first.clone();
    base.video.width = target.video.width;
    base.video.height = target.video.height;
    base.video.fps = target.video.fps;
    base.video.codec = target.codec.clone();
    base.video.pix_fmt = target.video.pix_fmt.clone();

    // 变速必须重编码（码流拷贝改不了时长）
    let force_encode = opts.force_encode || infos.values().any(|i|i.picture_override.as_ref().unwrap_or(&opts.encode.picture).active())
        || crate::command::normalize_speed(opts.encode.speed) != 1.0;
    let actions = plan_items_ex(items, infos, &base, force_encode);
    let total: f64 = items.iter().map(TimelineItem::duration).sum::<f64>()
        / crate::command::normalize_speed(opts.encode.speed);
    if actions.iter().all(|a| *a == ItemAction::Transcode) {
        let inputs = items.iter().map(|item| {
            let mut info = infos.get(&item.file).cloned().ok_or_else(|| MergeError::Io(format!("缺少文件信息: {}", item.file)))?;
            if !item.start.is_finite() || !item.end.is_finite() || item.start < 0.0 || item.duration() <= 0.0 {
                return Err(MergeError::Io("截取区间无效".into()));
            }
            info.duration = item.duration();
            Ok(info)
        }).collect::<Result<Vec<_>, MergeError>>()?;
        let plan = crate::plan::Plan { playback_reason:None, strategy:crate::plan::Strategy::EncodeConcat,
            actions:vec![crate::plan::FileAction::Transcode; inputs.len()], inputs, target };
        let ranges:Vec<_> = items.iter().map(|item| (item.start,item.duration())).collect();
        let args = crate::command::build_encode_timeline(&plan, output, &opts.encode, &ranges);
        run(ffmpeg, &args, "encode timeline", total, opts.cancel.as_ref(), &mut on_progress)?;
        on_progress(1.0);
        return Ok(TimelineResult {diagnostics:Default::default(),exact_cut:None,output:output.into(),elapsed_ms:started.elapsed().as_millis(),items:items.to_vec(),actions,snapped:vec![]});
    }
    let work = crate::workdir::OwnedWork::create(opts.work_dir.as_deref(), "ob_timeline")?;
    let mut snapped = Vec::new();

    let result = (|| -> Result<(), MergeError> {
        // 关键帧缓存（仅 TrimCopy 且开启吸附时需要）
        let mut kf_cache: HashMap<String, Vec<f64>> = HashMap::new();

        let mut parts: Vec<String> = Vec::with_capacity(items.len());
        for (idx, item) in items.iter().enumerate() {
            let info = infos
                .get(&item.file)
                .ok_or_else(|| MergeError::Io(format!("缺少文件信息: {}", item.file)))?;
            let mut eff = item.clone();

            if actions[idx] == ItemAction::TrimCopy && opts.snap_keyframes {
                if !kf_cache.contains_key(&item.file) {
                    let kf = probe_keyframes_cached(ffmpeg, &item.file).unwrap_or_default();
                    kf_cache.insert(item.file.clone(), kf);
                }
                let kfs = &kf_cache[&item.file];
                let s = snap_to_keyframe(item.start, kfs);
                if (s - item.start).abs() > 1e-9 {
                    snapped.push((idx, item.start, s));
                    eff.start = s;
                }
            }

            let seg = work.join(format!("seg_{idx:05}.ts"))?;
            let seg_str = seg.to_string_lossy().into_owned();
            let args = build_item_segment(info, &eff, actions[idx], &base, &seg_str, opts);
            run(
                ffmpeg,
                &args,
                &format!("item {idx} ({})", actions[idx].as_str()),
                total,
                opts.cancel.as_ref(),
                &mut on_progress,
            )?;
            parts.push(seg_str);
        }

        let list = work.join("concat.txt")?;
        let body = parts
            .iter()
            .map(|p| format!("file '{}'", p.replace('\\', "/").replace('\'', "'\\''")))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&list, body).map_err(|e| MergeError::Io(e.to_string()))?;
        let mut args = build_concat(output, &list.to_string_lossy());
        let final_path=args.pop().unwrap();crate::container::push_movie_clock(&mut args,output,base.audio.as_ref().map(|a|a.sample_rate));args.push(final_path);
        run(ffmpeg, &args, "concat", total, opts.cancel.as_ref(), &mut on_progress)
    })();

    work.cleanup_notice();
    result?;
    on_progress(1.0);

    Ok(TimelineResult {
        diagnostics:Default::default(),
        exact_cut:None,
        output: output.to_string(),
        elapsed_ms: started.elapsed().as_millis(),
        items: items.to_vec(),
        actions,
        snapped,
    })
}

fn probe_keyframes_cached(ffprobe_ffmpeg: &str, file: &str) -> Result<Vec<f64>, MergeError> {
    let ffprobe = crate::probe::ffprobe_from_ffmpeg(ffprobe_ffmpeg);
    let out = crate::proc::command(&ffprobe)
        .args([
            "-v", "error",
            "-select_streams", "v:0",
            "-show_entries", "packet=pts_time,flags",
            "-of", "csv=p=0",
            file,
        ])
        .output()
        .map_err(|e| MergeError::Spawn(e.to_string()))?;
    Ok(parse_keyframe_packets(&String::from_utf8_lossy(&out.stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::{AudioInfo, VideoInfo};

    fn media(name: &str, w: u32, h: u32, fps: f64, dur: f64) -> MediaInfo {
        MediaInfo {
            timing:Default::default(),
            container_video_frames: None,
            audio_tracks:vec![], audio_index:None, picture_override:None,
            file: name.into(),
            duration: dur,
            container: "mp4".into(),
            video: VideoInfo {
                codec: "h264".into(),
                profile: "High".into(),
                level: 41,
                width: w,
                height: h,
                pix_fmt: "yuv420p".into(),
                color_range: "tv".into(),
                color_space: "bt709".into(),
                color_transfer: "bt709".into(),
                color_primaries: "bt709".into(),
                fps,
                time_base: "1/15360".into(),
                sar: "1:1".into(),
                codec_tag: "avc1".into(), config_hash: None,
                extradata_size: 41,
                rotate: 0,
            },
            audio: Some(AudioInfo {
                codec: "aac".into(),
                profile: "LC".into(),
                channels: 2,
                layout: "stereo".into(),
                sample_rate: 48000,
                codec_tag: "mp4a".into(),
                extradata_size: 2,
            }),
        }
    }

    fn infos(list: &[MediaInfo]) -> HashMap<String, MediaInfo> {
        list.iter().map(|m| (m.file.clone(), m.clone())).collect()
    }

    #[test]
    fn full_matching_file_is_copy() {
        let a = media("a.mp4", 1920, 1080, 30.0, 10.0);
        let map = infos(&[a.clone()]);
        let items = vec![TimelineItem::new("a.mp4", 0.0, 10.0)];
        assert_eq!(plan_items(&items, &map, &a), vec![ItemAction::Copy]);
    }

    #[test]
    fn subrange_matching_file_is_trim_copy() {
        let a = media("a.mp4", 1920, 1080, 30.0, 10.0);
        let map = infos(&[a.clone()]);
        let items = vec![TimelineItem::new("a.mp4", 2.0, 6.0)];
        assert_eq!(plan_items(&items, &map, &a), vec![ItemAction::TrimCopy]);
    }

    #[test]
    fn different_spec_is_transcode() {
        let a = media("a.mp4", 1920, 1080, 30.0, 10.0);
        let b = media("b.mp4", 1280, 720, 25.0, 8.0);
        let map = infos(&[a.clone(), b.clone()]);
        let items = vec![
            TimelineItem::new("a.mp4", 0.0, 10.0),
            TimelineItem::new("b.mp4", 0.0, 8.0),
        ];
        assert_eq!(
            plan_items(&items, &map, &a),
            vec![ItemAction::Copy, ItemAction::Transcode]
        );
    }

    #[test]
    fn mixed_timeline_actions() {
        // Bandicut 式混合：A 全片、B 全片、A 的片段
        let a = media("a.mp4", 1920, 1080, 30.0, 10.0);
        let b = media("b.mp4", 1920, 1080, 30.0, 8.0);
        let map = infos(&[a.clone(), b.clone()]);
        let items = vec![
            TimelineItem::new("a.mp4", 0.0, 10.0),
            TimelineItem::new("b.mp4", 0.0, 8.0),
            TimelineItem::new("a.mp4", 3.0, 5.0),
        ];
        assert_eq!(
            plan_items(&items, &map, &a),
            vec![ItemAction::Copy, ItemAction::Copy, ItemAction::TrimCopy]
        );
    }

    #[test]
    fn unknown_file_falls_back_to_transcode() {
        let a = media("a.mp4", 1920, 1080, 30.0, 10.0);
        let map = infos(&[a.clone()]);
        let items = vec![TimelineItem::new("missing.mp4", 0.0, 5.0)];
        assert_eq!(plan_items(&items, &map, &a), vec![ItemAction::Transcode]);
    }

    #[test]
    fn trim_copy_segment_uses_ss_to_copy() {
        let a = media("a.mp4", 1920, 1080, 30.0, 10.0);
        let opts = TimelineOptions::default();
        let item = TimelineItem::new("a.mp4", 2.5, 6.25);
        let args = build_item_segment(&a, &item, ItemAction::TrimCopy, &a, "s.ts", &opts);
        assert!(args.windows(2).any(|w| w == ["-ss", "2.500000"]), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["-to", "6.250000"]), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["-c", "copy"]), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["-f", "mpegts"]));
    }

    #[test]
    fn transcode_segment_has_filters_and_encoder() {
        let a = media("a.mp4", 1920, 1080, 30.0, 10.0);
        let b = media("b.mp4", 1280, 720, 25.0, 8.0);
        let opts = TimelineOptions::default();
        let item = TimelineItem::new("b.mp4", 0.0, 8.0);
        let args = build_item_segment(&b, &item, ItemAction::Transcode, &a, "s.ts", &opts);
        let fc = &args[args.iter().position(|x| x == "-filter_complex").unwrap() + 1];
        assert!(fc.contains("scale=1920:1080"), "{fc}");
        assert!(fc.contains("fps=30"), "{fc}");
        assert!(args.iter().any(|x| x == "libx264"), "{args:?}");
    }

    #[test]
    fn empty_items_rejected() {
        let map = HashMap::new();
        let opts = TimelineOptions::default();
        let r = render_timeline("ffmpeg", &[], &map, "o.mp4", &opts, |_| {});
        assert!(matches!(r, Err(MergeError::NoInputs)));
    }
}
