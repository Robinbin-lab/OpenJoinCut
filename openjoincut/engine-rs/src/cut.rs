//! 片段剪辑（Cut）：把单个输入按若干 `[start, end)` 区间切出来再拼成一条。
//!
//! 两种模式：
//! - [`CutMode::Copy`]   —— 码流拷贝，**起点会吸附到不晚于 start 的关键帧**（快、无损，但边界偏移动）
//! - [`CutMode::Encode`] —— 重编码，帧精确（慢，但边界准）
//!
//! 对应 Bandicut 的"高速模式 / 编码模式"（见 `analysis/bandicut/`）。


use std::path::Path;



use crate::command::{audio_encode_args, encoder_args, EncodeOptions};
use crate::cancel::CancelToken;
use crate::probe::MediaInfo;
use crate::MergeError;

/// 一个保留区间（秒）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
}

impl Segment {
    pub fn new(start: f64, end: f64) -> Self {
        Self { start, end }
    }
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutMode {
    Copy,
    Encode,
}

impl CutMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "copy" | "highspeed" | "high-speed" => Some(CutMode::Copy),
            "encode" | "encoding" => Some(CutMode::Encode),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            CutMode::Copy => "copy",
            CutMode::Encode => "encode",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CutOptions {
    pub mode_copy: bool,
    pub snap_keyframes: bool,
    pub encode: EncodeOptions,
    pub cancel: Option<CancelToken>,
}

#[derive(Debug, Clone)]
pub struct CutResult {
    pub diagnostics:crate::diagnostics::OperationReport,
    pub output: String,
    /// 实际使用的区间（已排序、已吸附）
    pub segments: Vec<Segment>,
    /// 因关键帧吸附产生的偏移：(原 start, 实际 start)
    pub snapped: Vec<(f64, f64)>,
    pub elapsed_ms: u128,
}

/* ------------------------- 区间规范化 ------------------------- */

/// 排序 + 丢弃非法区间 + 裁剪到 [0, duration]
pub fn normalize_segments(mut segs: Vec<Segment>, duration: f64) -> Vec<Segment> {
    segs.retain(|s| s.end > s.start && s.start >= 0.0);
    for s in &mut segs {
        s.start = s.start.min(duration);
        s.end = s.end.min(duration);
    }
    segs.retain(|s| s.end - s.start > 1e-6);
    segs.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    // 合并重叠区间
    let mut out: Vec<Segment> = Vec::with_capacity(segs.len());
    for s in segs {
        match out.last_mut() {
            Some(last) if s.start <= last.end + 1e-9 => {
                last.end = last.end.max(s.end);
            }
            _ => out.push(s),
        }
    }
    out
}

/// 把 `start` 吸附到"不晚于它的最后一个关键帧"；没有更早的则取第一个关键帧。
pub fn snap_to_keyframe(start: f64, keyframes: &[f64]) -> f64 {
    if keyframes.is_empty() {
        return start;
    }
    let mut best = keyframes[0];
    for &k in keyframes {
        if k <= start + 1e-9 {
            best = k;
        } else {
            break;
        }
    }
    best
}

/* ------------------------- 关键帧探测 ------------------------- */

/// 用 ffprobe 读视频流的关键帧时间戳（秒，升序）。
///
/// 用 **packet 级**扫描（不解码，只解复用），比 `-skip_frame nokey` 快一个数量级：
/// 后者要跑完整条解码链，长视频上会卡好几秒。
pub fn probe_keyframes(ffprobe: &str, file: &str) -> Result<Vec<f64>, MergeError> {
    let out = crate::proc::command(ffprobe)
        .args([
            "-v", "error",
            "-select_streams", "v:0",
            "-show_entries", "packet=pts_time,flags",
            "-of", "csv=p=0",
            file,
        ])
        .output()
        .map_err(|e| MergeError::Spawn(e.to_string()))?;

    if !out.status.success() {
        return Err(MergeError::Ffmpeg {
            stage: "probe_keyframes".into(),
            code: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        });
    }
    Ok(parse_keyframe_packets(&String::from_utf8_lossy(&out.stdout)))
}

/// 解析 `pts_time,flags` 的 CSV 行，只保留带 `K` 标志的包。
pub fn parse_keyframe_packets(csv: &str) -> Vec<f64> {
    let mut v: Vec<f64> = csv
        .lines()
        .filter_map(|l| {
            let mut it = l.trim().split(',');
            let t = it.next()?.trim();
            let flags = it.next().unwrap_or("");
            if !flags.contains('K') {
                return None;
            }
            t.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.0)
        })
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    v
}

/// 解析 `pts_time` 的 CSV 行（忽略 `N/A`、空行、非数字）。
pub fn parse_keyframes(csv: &str) -> Vec<f64> {
    let mut v: Vec<f64> = csv
        .lines()
        .filter_map(|l| l.trim().trim_end_matches(',').parse::<f64>().ok())
        .filter(|x| x.is_finite() && *x >= 0.0)
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    v
}

/* ---------------------------- 命令构造 ---------------------------- */

/// 拷贝模式：单段 → MPEG-TS（Annex-B，便于拼接不同 SPS/PPS）
pub fn build_copy_segment(input: &str, seg: Segment, out_ts: &str) -> Vec<String> {
    // -ss/-to 都在 -i 前：ffmpeg 会 seek 到「不晚于 start 的关键帧」再写。
    // 关键帧稀疏时切出来的片段会比请求的长（会吸附到上一个关键帧）——
    // 这是码流拷贝的固有行为，调用方应通过 probe_keyframes 提前告知用户。
    vec![
        "-hide_banner".into(), "-y".into(),
        "-v".into(), "warning".into(),
        "-ss".into(), format!("{:.6}", seg.start),
        "-to".into(), format!("{:.6}", seg.end),
        "-i".into(), input.into(),
        "-map".into(), "0:v:0".into(),
        "-map".into(), "0:a:0?".into(),
        "-c".into(), "copy".into(),
        "-f".into(), "mpegts".into(),
        out_ts.into(),
    ]
}

/// 编码模式：一次 filter_complex 完成所有 trim + concat（只解码一遍）
pub fn build_encode_cut(
    info: &MediaInfo,
    segments: &[Segment],
    output: &str,
    opts: &EncodeOptions,
) -> Vec<String> {
    let has_audio = info.audio.is_some();
    let picture=info.picture_override.as_ref().unwrap_or(&opts.picture).filters();
    let picture=if picture.is_empty(){String::new()}else{format!(",{}",picture.join(","))};
    let mut parts: Vec<String> = Vec::new();
    for (i, s) in segments.iter().enumerate() {
        parts.push(format!(
            "[0:v]trim=start={:.6}:end={:.6},setpts=PTS-STARTPTS{picture}[v{i}]",
            s.start, s.end
        ));
        if has_audio {
            parts.push(format!(
                "[0:{audio}]atrim=start={:.6}:end={:.6},asetpts=N/SR/TB[a{i}]",
                s.start, s.end, audio=info.audio_spec()
            ));
        }
    }
    let labels: String = (0..segments.len())
        .map(|i| if has_audio { format!("[v{i}][a{i}]") } else { format!("[v{i}]") })
        .collect();
    let maps = if has_audio { "v=1:a=1" } else { "v=1:a=0" };
    parts.push(format!("{labels}concat=n={}:{maps}[vout]{}", segments.len(),if has_audio {"[aout]"}else{""}));

    let codec = if info.video.codec.eq_ignore_ascii_case("hevc") { "hevc" } else { "h264" };
    let encoder = match (codec, opts.hw_family.as_deref()) {
        ("hevc", Some("nvenc")) => "hevc_nvenc",
        ("hevc", Some("qsv")) => "hevc_qsv",
        ("hevc", Some("amf")) => "hevc_amf",
        ("hevc", Some("videotoolbox")) => "hevc_videotoolbox",
        ("hevc", _) => "libx265",
        (_, Some("nvenc")) => "h264_nvenc",
        (_, Some("qsv")) => "h264_qsv",
        (_, Some("amf")) => "h264_amf",
        (_, Some("videotoolbox")) => "h264_videotoolbox",
        _ => "libx264",
    };

    let mut args: Vec<String> = vec![
        "-hide_banner".into(), "-y".into(),
        "-v".into(), "warning".into(),
        "-progress".into(), "pipe:1".into(),
        "-nostats".into(),
        "-fflags".into(), "+genpts".into(),
        "-i".into(), info.file.clone(),
        "-filter_complex".into(), parts.join(";"),
        "-map".into(), "[vout]".into(),
    ];
    if has_audio {
        args.extend(["-map".into(), "[aout]".into()]);
    }
    args.extend(encoder_args(codec, encoder, opts));
    args.extend(["-pix_fmt".into(), info.video.pix_fmt.clone()]);
    if has_audio {
        args.extend(audio_encode_args(opts));
    }
    args.extend([
        "-fps_mode".into(), "cfr".into(),
        "-movflags".into(), "+faststart".into(),
        "-avoid_negative_ts".into(), "make_zero".into(),
        output.into(),
    ]);
    args
}

pub fn build_concat(out: &str, list_file: &str) -> Vec<String> {
    vec![
        "-hide_banner".into(), "-y".into(),
        "-v".into(), "warning".into(),
        "-progress".into(), "pipe:1".into(),
        "-nostats".into(),
        "-f".into(), "concat".into(),
        "-safe".into(), "0".into(),
        "-i".into(), list_file.into(),
        "-c".into(), "copy".into(),
        "-movflags".into(), "+faststart".into(),
        "-avoid_negative_ts".into(), "make_zero".into(),
        out.into(),
    ]
}

/* ------------------------------ 执行 ------------------------------ */

pub(crate) fn run(ffmpeg:&str,args:&[String],stage:&str,total:f64,cancel:Option<&CancelToken>,progress:impl FnMut(f64))->Result<(),MergeError>{crate::run_ffmpeg(ffmpeg,args,stage,total,cancel,progress)}

/// 执行剪辑。
pub fn cut_segments(ffmpeg:&str,info:&MediaInfo,segments:Vec<Segment>,output:&str,opts:&CutOptions,on_progress:impl FnMut(f64))->Result<CutResult,MergeError>{
 crate::output::protect_inputs(output,[info.file.as_str()])?;
    if !std::path::Path::new(output).parent().unwrap_or(std::path::Path::new(".")).is_dir(){return Err(MergeError::Io("输出目录不存在，请先选择已有目录".into()));}let scope=crate::diagnostics::Scope::new(vec![info.file.clone()]);let mut stage=crate::output::StagedOutput::new(output)?;
 let result=cut_segments_impl(ffmpeg,info,segments,&stage.path(),opts,on_progress);
 let mut r=match result{Ok(r)=>r,Err(e)=>{if let Err(c)=stage.cleanup(){return Err(MergeError::Io(format!("{e}；{c}")));}return Err(e)}};
 let mut expected=crate::output_check::Expected::source(info,output,r.segments.iter().map(Segment::duration).sum());
 if !opts.mode_copy{expected.codec=if info.video.codec=="hevc"{"hevc"}else{"h264"}.into();let p=info.picture_override.as_ref().unwrap_or(&opts.encode.picture);let (w,h)=info.video.display_dimensions();(expected.width,expected.height)=p.dimensions(w,h);if info.audio.is_some(){expected.audio=Some(("aac".into(),2,48000));}}
 stage.accept_written_file(std::path::Path::new(&stage.path()).file_name().unwrap().to_str().unwrap())?;stage.retain()?;
 let (check,_,_)=crate::output_check::inspect(&crate::probe::ffprobe_from_ffmpeg(ffmpeg),&stage.path(),&expected)?;crate::output_check::require(&check,&stage.path())?;
 r.diagnostics=scope.report();r.diagnostics.warnings.extend(check.warnings.clone());r.diagnostics.basic_check=Some(check);
 if r.diagnostics.needs_review(){return Err(MergeError::Io(format!("截取时观察到重要异常（归因见诊断），成片保留：{}；{}",stage.path(),serde_json::to_string(&r.diagnostics).unwrap_or_default())));}
 stage.commit()?;stage.release();if let Some(n)=stage.cleanup_after_save(){r.diagnostics.warnings.push(crate::diagnostics::Warning{code:"TEMP_CLEANUP_PENDING".into(),message:n.message});}r.output=output.into();Ok(r)
}
fn cut_segments_impl(
    ffmpeg: &str,
    info: &MediaInfo,
    segments: Vec<Segment>,
    output: &str,
    opts: &CutOptions,
    mut on_progress: impl FnMut(f64),
) -> Result<CutResult, MergeError> {
    crate::output::protect_inputs(output, [info.file.as_str()])?;
    let started = std::time::Instant::now();
    let segs = normalize_segments(segments, info.duration);
    if segs.is_empty() {
        return Err(MergeError::Io("没有有效片段".into()));
    }
    let total: f64 = segs.iter().map(Segment::duration).sum();

    opts.encode.picture.validate().map_err(MergeError::Io)?;
    if opts.mode_copy && info.picture_override.as_ref().unwrap_or(&opts.encode.picture).active(){return Err(MergeError::Io("高速模式不可用：旋转或翻转画面需要重新编码".into()));}
    if !opts.mode_copy {
        let args = build_encode_cut(info, &segs, output, &opts.encode);
        run(ffmpeg, &args, "cut(encode)", total, opts.cancel.as_ref(), &mut on_progress)?;
        on_progress(1.0);
        return Ok(CutResult {
            diagnostics:Default::default(),
            output: output.to_string(),
            segments: segs,
            snapped: vec![],
            elapsed_ms: started.elapsed().as_millis(),
        });
    }

    // 拷贝模式：先吸附关键帧，再逐段拷贝，最后拼接
    let keyframes = if opts.snap_keyframes {
        probe_keyframes(&crate::probe::ffprobe_from_ffmpeg(ffmpeg), &info.file).unwrap_or_default()
    } else {
        Vec::new()
    };

    let mut snapped = Vec::new();
    let mut effective = Vec::with_capacity(segs.len());
    for s in &segs {
        let start = if opts.snap_keyframes {
            snap_to_keyframe(s.start, &keyframes)
        } else {
            s.start
        };
        if (start - s.start).abs() > 1e-9 {
            snapped.push((s.start, start));
        }
        effective.push(Segment::new(start, s.end));
    }

    let work = crate::workdir::OwnedWork::create(None, "ob_cut")?;
    let mut parts = Vec::with_capacity(effective.len());
    let result = (|| -> Result<(), MergeError> {
        for (i, seg) in effective.iter().enumerate() {
            let seg_path = work.join(format!("seg_{i:04}.ts"))?;
            let seg_str = seg_path.to_string_lossy().into_owned();
            let mut args = build_copy_segment(&info.file, *seg, &seg_str);
            let audio_map=args.iter().position(|s|s=="0:a:0?").unwrap();
            if info.audio.is_some(){args[audio_map]=format!("0:{}",info.audio_spec());}else{args.drain(audio_map-1..=audio_map);}
            run(
                ffmpeg,
                &args,
                &format!("cut(segment {i})"),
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
        let last=args.pop().unwrap();crate::container::push_movie_clock(&mut args,output,info.audio.as_ref().map(|a|a.sample_rate));args.push(last);
        run(ffmpeg, &args, "cut(concat)", total, opts.cancel.as_ref(), &mut on_progress)
    })();

    work.cleanup_notice();
    result?;
    on_progress(1.0);

    Ok(CutResult {
        diagnostics:Default::default(),
        output: output.to_string(),
        segments: effective,
        snapped,
        elapsed_ms: started.elapsed().as_millis(),
    })
}

/// 便捷：从文件路径探测 + 剪辑
pub fn cut_file(
    ffmpeg: &str,
    input: &str,
    segments: Vec<Segment>,
    output: &str,
    opts: &CutOptions,
    on_progress: impl FnMut(f64),
) -> Result<CutResult, MergeError> {
    let ffprobe = crate::probe::ffprobe_from_ffmpeg(ffmpeg);
    let info = crate::probe::probe(&ffprobe, input).map_err(MergeError::Probe)?;
    cut_segments(ffmpeg, &info, segments, output, opts, on_progress)
}

/// 输出文件名后缀（保留原扩展名）
pub fn with_suffix(path: &str, suffix: &str) -> String {
    let p = Path::new(path);
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "mp4".into());
    let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    dir.join(format!("{stem}{suffix}.{ext}")).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_sorts_and_clamps() {
        let segs = vec![
            Segment::new(5.0, 8.0),
            Segment::new(0.0, 2.0),
            Segment::new(20.0, 30.0), // 超出时长 → 夹紧后退化被丢弃
        ];
        let out = normalize_segments(segs, 10.0);
        assert_eq!(out, vec![Segment::new(0.0, 2.0), Segment::new(5.0, 8.0)]);
    }

    #[test]
    fn normalize_drops_invalid_and_merges_overlap() {
        let segs = vec![
            Segment::new(3.0, 2.0),   // 反的 → 丢
            Segment::new(1.0, 4.0),
            Segment::new(3.5, 6.0),   // 与上一个重叠 → 合并
            Segment::new(8.0, 9.0),
        ];
        let out = normalize_segments(segs, 10.0);
        assert_eq!(out, vec![Segment::new(1.0, 6.0), Segment::new(8.0, 9.0)]);
    }

    #[test]
    fn snap_picks_last_keyframe_not_after_start() {
        let kf = vec![0.0, 1.0, 2.0, 3.0, 4.0];
        assert_eq!(snap_to_keyframe(2.5, &kf), 2.0);
        assert_eq!(snap_to_keyframe(3.0, &kf), 3.0);
        assert_eq!(snap_to_keyframe(0.5, &kf), 0.0);
        assert_eq!(snap_to_keyframe(99.0, &kf), 4.0);
        assert_eq!(snap_to_keyframe(1.0, &[]), 1.0);
    }

    #[test]
    fn parse_keyframes_handles_noise() {
        let csv = "0.000000\nN/A\n0.500000,\n\n1.000000\n0.500000\n";
        assert_eq!(parse_keyframes(csv), vec![0.0, 0.5, 1.0]);
    }

    #[test]
    fn parse_packets_keeps_only_keyframes() {
        // ffprobe -show_entries packet=pts_time,flags 的真实输出形状
        let csv = "0.000000,K_\n0.033333,__\n0.066667,__\n1.000000,K_\n1.033333,__\n2.000000,K__\n";
        assert_eq!(parse_keyframe_packets(csv), vec![0.0, 1.0, 2.0]);
    }

    #[test]
    fn parse_packets_ignores_garbage() {
        let csv = "N/A,K_\n\n0.5,K_\n";
        assert_eq!(parse_keyframe_packets(csv), vec![0.5]);
    }

    #[test]
    fn copy_segment_uses_stream_copy() {
        let args = build_copy_segment("in.mp4", Segment::new(1.5, 3.25), "seg.ts");
        assert!(args.windows(2).any(|w| w == ["-c", "copy"]));
        assert!(args.windows(2).any(|w| w == ["-ss", "1.500000"]));
        assert!(args.windows(2).any(|w| w == ["-to", "3.250000"]));
        assert!(args.windows(2).any(|w| w == ["-f", "mpegts"]));
    }

    fn media(with_audio: bool) -> MediaInfo {
        use crate::probe::{AudioInfo, VideoInfo};
        MediaInfo {
            timing:Default::default(),
            container_video_frames: None,
            audio_tracks:vec![], audio_index:None, picture_override:None,
            file: "in.mp4".into(),
            duration: 10.0,
            container: "mp4".into(),
            video: VideoInfo {
                codec: "h264".into(),
                profile: "High".into(),
                level: 41,
                width: 1920,
                height: 1080,
                pix_fmt: "yuv420p".into(),
                color_range: "tv".into(),
                color_space: "bt709".into(),
                color_transfer: "bt709".into(),
                color_primaries: "bt709".into(),
                fps: 30.0,
                time_base: "1/15360".into(),
                sar: "1:1".into(),
                codec_tag: "avc1".into(), config_hash: None,
                extradata_size: 41,
                rotate: 0,
            },
            audio: with_audio.then(|| AudioInfo {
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

    #[test]
    fn encode_cut_filtergraph_snapshot() {
        let segs = vec![Segment::new(1.0, 2.0), Segment::new(5.0, 6.5)];
        let args = build_encode_cut(&media(true), &segs, "out.mp4", &EncodeOptions::default());
        let fc = &args[args.iter().position(|a| a == "-filter_complex").unwrap() + 1];
        assert!(fc.contains("[0:v]trim=start=1.000000:end=2.000000,setpts=PTS-STARTPTS[v0]"), "{fc}");
        assert!(fc.contains("[0:a:0]atrim=start=1.000000:end=2.000000,asetpts=N/SR/TB[a0]"), "{fc}");
        assert!(fc.contains("[0:v]trim=start=5.000000:end=6.500000,setpts=PTS-STARTPTS[v1]"), "{fc}");
        assert!(fc.contains("concat=n=2:v=1:a=1[vout][aout]"), "{fc}");
    }

    #[test]
    fn encode_cut_without_audio_uses_video_only() {
        let segs = vec![Segment::new(1.0, 2.0)];
        let args = build_encode_cut(&media(false), &segs, "out.mp4", &EncodeOptions::default());
        let fc = &args[args.iter().position(|a| a == "-filter_complex").unwrap() + 1];
        assert!(fc.contains("concat=n=1:v=1:a=0"), "{fc}");
        assert!(!args.iter().any(|a| a == "[aout]"), "不该映射音频: {args:?}");
    }

    #[test]
    fn suffix_preserves_extension() {
        let s = with_suffix("/tmp/a/b.mp4", "_cut");
        assert!(s.ends_with("b_cut.mp4"), "{s}");
    }
}
