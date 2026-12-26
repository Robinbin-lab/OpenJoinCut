//! ffmpeg 命令行构造（纯函数，便于快照测试）。
//!
//! 参数顺序与 JS 参考实现保持一致，便于 A/B 比对。

use crate::plan::{FileAction, Plan, Target};
use crate::probe::MediaInfo;

#[derive(Debug, Clone, Default)]
pub struct EncodeOptions {
    pub encoding_profile: String,
    pub picture: crate::picture::Picture,
    /// x264 CRF 语义 0-51；None → 按编码器默认
    pub quality: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    pub audio_bitrate_kbps: Option<u32>,
    pub gpu_decode: bool,
    pub hw_family: Option<String>,
    pub tone_map: bool,
    /// 编码线程数；None/0 = 交给编码器自己决定（libx264 默认吃满所有核）
    pub threads: Option<u32>,
    /// 播放速度倍率（0.5 = 半速，2.0 = 双倍速）。1.0/None 表示不变速。
    pub speed: Option<f64>,
}

/// 变速倍率归一化：非有限值、<=0、或接近 1 都当作「不变速」。
pub fn normalize_speed(speed: Option<f64>) -> f64 {
    match speed {
        Some(s) if s.is_finite() && s > 0.0 && (s - 1.0).abs() > 1e-6 => s.clamp(0.1, 100.0),
        _ => 1.0,
    }
}

/// 视频变速：`setpts=(PTS-STARTPTS)/倍率`。
/// 倍率 > 1 变快（时间戳被压缩），< 1 变慢。
pub fn video_speed_filter(opts: &EncodeOptions) -> Option<String> {
    let s = normalize_speed(opts.speed);
    if (s - 1.0).abs() < 1e-9 {
        None
    } else {
        Some(format!("setpts=(PTS-STARTPTS)/{s:.6}"))
    }
}

/// 音频变速：`atempo` 只接受 0.5~2.0，超出的需要串联多个。
///
/// 例如 4 倍速 → `atempo=2.0,atempo=2.0`；0.25 倍速 → `atempo=0.5,atempo=0.5`。
pub fn atempo_chain(speed: f64) -> Option<String> {
    if !speed.is_finite() || speed <= 0.0 || (speed - 1.0).abs() < 1e-9 {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let mut s = speed;
    while s > 2.0 + 1e-9 {
        parts.push("atempo=2.0".into());
        s /= 2.0;
    }
    while s < 0.5 - 1e-9 {
        parts.push("atempo=0.5".into());
        s /= 0.5;
    }
    parts.push(format!("atempo={s:.6}"));
    Some(parts.join(","))
}

/// 音频侧的变速滤镜片段（带前导逗号，方便直接拼进滤镜串）。不变速时返回空串。
pub fn atempo_suffix(opts: &EncodeOptions) -> String {
    match atempo_chain(normalize_speed(opts.speed)) {
        Some(c) => format!(",{c}"),
        None => String::new(),
    }
}

const AUDIO_RATE: u32 = 48000;

fn audio_bitrate(opts: &EncodeOptions) -> u32 {
    opts.audio_bitrate_kbps.unwrap_or(192)
}

/// Balanced is an explicit Mac SDR preset, never an implicit CPU fallback.
pub fn validate_profile(inputs:&[MediaInfo], target:&Target, profile:&str)->Result<(),String>{
    if profile.is_empty() || profile=="h264" || profile=="custom" {return Ok(());}
    if profile!="balanced-hevc" {return Err("未知编码方案".into());}
    if target.codec!="hevc" || target.encoder!="hevc_videotoolbox" {return Err("均衡方案需要可用的 H.265 Apple 硬件编码器，请选择其他方案".into());}
    if target.video.pix_fmt!="yuv420p" || inputs.iter().any(|i|matches!(i.video.color_transfer.as_str(),"smpte2084"|"arib-std-b67") || i.video.pix_fmt.contains("10") || i.video.pix_fmt.contains("12")) {
        return Err("均衡方案目前支持 8 位 SDR；HDR 或高位深素材请使用自定义设置".into());
    }
    Ok(())
}
pub fn target_encoder_args(target:&Target,opts:&EncodeOptions)->Vec<String>{
    if opts.encoding_profile=="balanced-hevc" {
        // q:v is VideoToolbox's 0..100 scale, not CPU CRF or a VMAF target.
        let quality=if (target.video.width as u64)*(target.video.height as u64)<=1920*1080 {73}else{68};
        return vec!["-c:v".into(),"hevc_videotoolbox".into(),"-q:v".into(),quality.to_string(),
            "-allow_sw".into(),"0".into(),"-realtime".into(),"0".into(),"-tag:v".into(),"hvc1".into()];
    }
    encoder_args(&target.codec,&target.encoder,opts)
}

/// 编码器参数（硬件/软件各自的最优组合）。
pub fn encoder_args(codec: &str, encoder: &str, opts: &EncodeOptions) -> Vec<String> {
    let q = opts.quality.unwrap_or(if codec == "hevc" { 24 } else { 21 });
    let br = opts.bitrate_kbps;
    let v = |s: &str| s.to_string();

    let vbr = |preset: &str, cq: u32| -> Vec<String> {
        let mut a = vec![v("-preset"), v(preset), v("-rc"), v("vbr")];
        match br {
            Some(b) => {
                a.extend([v("-b:v"), format!("{b}k"), v("-maxrate"), format!("{}k", b + b / 2), v("-bufsize"), format!("{}k", b * 2)]);
            }
            None => a.extend([v("-cq"), cq.to_string(), v("-b:v"), v("0"), v("-spatial-aq"), v("1")]),
        }
        a
    };

    let mut a: Vec<String> = match encoder {
        "h264_nvenc" => {
            let mut x = vec![v("-c:v"), v(encoder), v("-tune"), v("hq")];
            x.extend(vbr("p5", q));
            x
        }
        "hevc_nvenc" => {
            let mut x = vec![v("-c:v"), v(encoder), v("-tune"), v("hq")];
            x.extend(vbr("p5", q + 3));
            x
        }
        "h264_qsv" => {
            let mut x = vec![v("-c:v"), v(encoder), v("-preset"), v("medium")];
            match br {
                Some(b) => x.extend([v("-b:v"), format!("{b}k")]),
                None => x.extend([v("-global_quality"), q.to_string()]),
            }
            x
        }
        "hevc_qsv" => {
            let mut x = vec![v("-c:v"), v(encoder), v("-preset"), v("medium")];
            match br {
                Some(b) => x.extend([v("-b:v"), format!("{b}k")]),
                None => x.extend([v("-global_quality"), (q + 3).to_string()]),
            }
            x
        }
        "h264_amf" => {
            let mut x = vec![v("-c:v"), v(encoder), v("-quality"), v("balanced")];
            match br {
                Some(b) => x.extend([v("-b:v"), format!("{b}k")]),
                None => x.extend([
                    v("-rc"), v("cqp"),
                    v("-qp_i"), q.to_string(),
                    v("-qp_p"), q.to_string(),
                    v("-qp_b"), (q + 2).to_string(),
                ]),
            }
            x
        }
        "hevc_amf" => {
            let mut x = vec![v("-c:v"), v(encoder), v("-quality"), v("balanced")];
            match br {
                Some(b) => x.extend([v("-b:v"), format!("{b}k")]),
                None => x.extend([
                    v("-rc"), v("cqp"),
                    v("-qp_i"), (q + 3).to_string(),
                    v("-qp_p"), (q + 3).to_string(),
                ]),
            }
            x
        }
        "h264_videotoolbox" | "hevc_videotoolbox" => {
            let qv = std::cmp::max(1, 100_i64 - (q as i64) * 16 / 10);
            let mut x = vec![v("-c:v"), v(encoder)];
            match br {
                Some(b) => x.extend([v("-b:v"), format!("{b}k")]),
                None => x.extend([v("-q:v"), qv.to_string()]),
            }
            x.extend([v("-allow_sw"), v("1"), v("-realtime"), v("0")]);
            x
        }
        "libx265" => {
            let mut x = vec![v("-c:v"), v(encoder), v("-preset"), v("medium")];
            if let Some(t) = opts.threads.filter(|t| *t > 0) {
                x.extend([v("-threads"), t.to_string()]);
            }
            match br {
                Some(b) => x.extend([v("-b:v"), format!("{b}k")]),
                None => x.extend([v("-crf"), (q + 3).to_string()]),
            }
            x.extend([v("-tag:v"), v("hvc1")]);
            x
        }
        _ => {
            let mut x = vec![v("-c:v"), v("libx264"), v("-preset"), v("medium")];
            if let Some(t) = opts.threads.filter(|t| *t > 0) {
                x.extend([v("-threads"), t.to_string()]);
            }
            match br {
                Some(b) => x.extend([v("-b:v"), format!("{b}k")]),
                None => x.extend([v("-crf"), q.to_string()]),
            }
            x
        }
    };
    a.shrink_to_fit();
    a
}

pub fn audio_encode_args(opts: &EncodeOptions) -> Vec<String> {
    vec![
        "-c:a".into(), "aac".into(),
        "-b:a".into(), format!("{}k", audio_bitrate(opts)),
        "-ar".into(), AUDIO_RATE.to_string(),
        "-ac".into(), "2".into(),
    ]
}

fn gpu_decode_args(i: &MediaInfo, opts: &EncodeOptions) -> Vec<String> {
    if !opts.gpu_decode {
        return vec![];
    }
    let c = i.video.codec.as_str();
    match opts.hw_family.as_deref() {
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

/// 单路视频归一化滤镜链。
pub fn video_filter_chain(i: &MediaInfo, t: &Target, opts: &EncodeOptions) -> Vec<String> {
    let mut c: Vec<String> = Vec::new();
    if opts.gpu_decode && opts.hw_family.as_deref() == Some("nvenc") {
        c.push("hwdownload".into());
        c.push("format=nv12".into());
    }
    let picture = i.picture_override.as_ref().unwrap_or(&opts.picture);
    c.extend(picture.filters());
    let (w,h)=i.video.display_dimensions();
    let (w,h)=picture.dimensions(w,h);
    let scaled = picture.active() || w != t.video.width || h != t.video.height;
    if scaled {
        c.push(format!(
            "scale={}:{}:force_original_aspect_ratio=decrease:flags=lanczos",
            t.video.width, t.video.height
        ));
        c.push(format!(
            "pad={}:{}:(ow-iw)/2:(oh-ih)/2:color=black",
            t.video.width, t.video.height
        ));
    }
    // 缩放后 scale 会按取整误差回写 SAR（实测 1280x720 → 1080x1920 得到 1216:1215），
    // concat 滤镜要求所有输入 SAR 完全一致，否则直接报
    // "Input link parameters do not match"。所以缩放过就必须归一。
    if scaled || i.video.sar != "1:1" {
        c.push("setsar=1".into());
    }
    if (i.video.fps - t.video.fps).abs() > 0.001 {
        c.push(format!("fps={}", t.video.fps));
    }
    if i.video.pix_fmt != t.video.pix_fmt {
        c.push(format!("format={}", t.video.pix_fmt));
    }
    if opts.tone_map && i.video.is_hdr() {
        c.push("zscale=transfer=linear".into());
        c.push("tonemap=hable:param=1.4".into());
        c.push("zscale=transfer=bt709:primaries=bt709:matrix=bt709".into());
        c.push("format=yuv420p".into());
    }
    match video_speed_filter(opts) {
        Some(f) => c.push(f),
        None => c.push("setpts=PTS-STARTPTS".into()),
    }
    c
}

/// 全量重编码：`filter_complex concat`（Bandicut 编码模式等价实现）。
pub fn build_encode_concat(plan: &Plan, out: &str, opts: &EncodeOptions) -> Vec<String> {
    build_encode_concat_impl(plan, out, opts, None)
}

/// Encode selected ranges in a single graph, avoiding per-segment AAC priming and TS seams.
pub(crate) fn build_encode_timeline(plan: &Plan, out: &str, opts: &EncodeOptions, ranges: &[(f64, f64)]) -> Vec<String> {
    build_encode_concat_impl(plan, out, opts, Some(ranges))
}
fn build_encode_concat_impl(plan: &Plan, out: &str, opts: &EncodeOptions, ranges: Option<&[(f64, f64)]>) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let copy_audio = opts.encoding_profile=="balanced-hevc" && plan.inputs.len()==1 && ranges.is_none()
        && normalize_speed(opts.speed)==1.0 && plan.inputs[0].audio.as_ref().is_some_and(|a|a.codec=="aac");
    let has_audio = !copy_audio && plan.inputs.iter().any(|i|i.audio.is_some());
    let atempo = atempo_suffix(opts);
    let speed = normalize_speed(opts.speed);
    for (idx, i) in plan.inputs.iter().enumerate() {
        let mut chain = video_filter_chain(i, &plan.target, opts);
        if copy_audio {for f in &mut chain {if f=="setpts=PTS-STARTPTS" {*f="setpts=PTS".into();}}}
        let speed_duration = i.duration / speed;
        if speed != 1.0 || ranges.is_some() {
            // Resample each segment after setpts so concat does not infer its
            // last frame duration from the original (unscaled) frame interval.
            chain.push(format!("fps={}:start_time=0", plan.target.video.fps));
            chain.push(format!("trim=duration={speed_duration:.6}"));
        }
        let vc = chain.join(",");
        parts.push(format!("[{idx}:v:0]{vc}[v{idx}]"));
        let audio_end = if speed != 1.0 || ranges.is_some() {
            format!(",apad,atrim=duration={speed_duration:.6}")
        } else { String::new() };
        if has_audio { match &i.audio {
            Some(_) => parts.push(format!(
                "[{idx}:{audio}]aresample={AUDIO_RATE}:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo{atempo}{audio_end},asetpts=N/SR/TB[a{idx}]", audio=i.audio_spec()
            )),
            None => parts.push(format!(
                "anullsrc=r={AUDIO_RATE}:cl=stereo,atrim=0:{:.6},asetpts=N/SR/TB[a{idx}]",
                i.duration / speed
            )),
        } }
    }
    let labels: String = (0..plan.inputs.len())
        .map(|i| if has_audio {format!("[v{i}][a{i}]")}else{format!("[v{i}]")})
        .collect();
    parts.push(format!(
        "{labels}concat=n={}:v=1:a={}[vout]{}",
        plan.inputs.len(), if has_audio{1}else{0}, if has_audio{"[aout]"}else{""}
    ));

    let mut args: Vec<String> = vec![
        "-hide_banner".into(), "-y".into(),
        "-v".into(), "warning".into(),
        "-progress".into(), "pipe:1".into(),
        "-nostats".into(),
    ];
    for (index, i) in plan.inputs.iter().enumerate() {
        args.extend(gpu_decode_args(i, opts));
        if let Some((start, duration)) = ranges.and_then(|r| r.get(index)) {
            args.extend(["-ss".into(), format!("{start:.6}"), "-t".into(), format!("{duration:.6}")]);
        }
        args.extend(["-fflags".into(), "+genpts".into(), "-i".into(), i.file.clone()]);
    }
    args.extend(["-filter_complex".into(), parts.join(";")]);
    args.extend(["-map".into(), "[vout]".into()]);
    if has_audio { args.extend(["-map".into(), "[aout]".into()]); }
    args.extend(target_encoder_args(&plan.target, opts));
    let ext = std::path::Path::new(out).extension().and_then(|e| e.to_str()).unwrap_or("");
    if crate::plan::apple_hevc(ext, &plan.target.codec, plan.inputs.len())
        && !args.iter().any(|s|s=="-tag:v") {
        args.extend(["-tag:v".into(),"hvc1".into()]);
    }
    args.extend(["-pix_fmt".into(), plan.target.video.pix_fmt.clone()]);
    if copy_audio {args.extend(["-map".into(),format!("0:{}",plan.inputs[0].audio_spec()),"-c:a".into(),"copy".into()]);}
    if has_audio { args.extend(audio_encode_args(opts)); }
    args.extend(["-fps_mode".into(), if copy_audio{"passthrough"}else{"cfr"}.into()]);
    crate::container::push_muxer(&mut args, out);
    crate::container::push_movie_clock(&mut args,out,if copy_audio{plan.inputs[0].audio.as_ref().map(|a|a.sample_rate)}else if has_audio{Some(AUDIO_RATE)}else{None});
    args.push(out.into());
    args
}

/// 单文件归一化片段（hybrid 用），输出 MPEG-TS（Annex-B）。
pub fn build_segment(
    input: &MediaInfo,
    target: &Target,
    action: FileAction,
    out_ts: &str,
    opts: &EncodeOptions,
) -> Vec<String> {
    build_segment_with_audio(input,target,action,out_ts,opts,true)
}
pub(crate) fn build_segment_with_audio(input:&MediaInfo,target:&Target,action:FileAction,out_ts:&str,
    opts:&EncodeOptions, want_audio:bool) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(), "-y".into(),
        "-v".into(), "warning".into(),
        "-progress".into(), "pipe:1".into(), "-nostats".into(),
    ];

    match action {
        FileAction::Copy => {
            args.extend(["-fflags".into(), "+genpts".into(), "-i".into(), input.file.clone()]);
            args.extend(["-map".into(), "0:v:0".into()]);
            input.map_audio(&mut args, 0);
            args.extend(["-c".into(), "copy".into()]);
            args.extend(["-f".into(), "mpegts".into(), out_ts.into()]);
        }
        FileAction::Remux => {
            args.extend(["-fflags".into(), "+genpts".into(), "-i".into(), input.file.clone()]);
            if input.audio.is_some() {
                args.extend(["-map".into(), "0:v:0".into()]);
                input.map_audio(&mut args, 0);
                args.extend(["-c:v".into(), "copy".into()]);
                args.extend(["-af".into(), format!(
                    "aresample={AUDIO_RATE}:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo{at},asetpts=N/SR/TB",
                    at = atempo_suffix(opts)
                )]);
                args.extend(audio_encode_args(opts));
            } else if want_audio {
                args.extend([
                    "-f".into(), "lavfi".into(),
                    "-t".into(), format!("{:.6}", input.duration / normalize_speed(opts.speed)),
                    "-i".into(), format!("anullsrc=r={AUDIO_RATE}:cl=stereo"),
                ]);
                args.extend(["-map".into(), "0:v:0".into(), "-map".into(), "1:a:0".into()]);
                args.extend(["-c:v".into(), "copy".into()]);
                args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), format!("{}k", audio_bitrate(opts))]);
            } else {
                args.extend(["-map".into(),"0:v:0".into(),"-c:v".into(),"copy".into()]);
            }
            args.extend(["-f".into(), "mpegts".into(), out_ts.into()]);
        }
        FileAction::Transcode => {
            let mut vc = video_filter_chain(input, target, opts);
            // transcode 分支：unscaled 输入也要归一化到目标规格
            if !vc.iter().any(|f| f.starts_with("scale=")) && input.video.pix_fmt != target.video.pix_fmt {
                vc.insert(vc.len() - 1, format!("format={}", target.video.pix_fmt));
            }
            let vchain = vc.join(",");

            args.extend(gpu_decode_args(input, opts));
            args.extend(["-fflags".into(), "+genpts".into(), "-i".into(), input.file.clone()]);
            if input.audio.is_some() {
                args.extend(["-filter_complex".into(), format!(
                    "[0:v]{vchain}[v];[0:{audio}]aresample={AUDIO_RATE}:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo{at},asetpts=N/SR/TB[a]",
                    at = atempo_suffix(opts), audio=input.audio_spec()
                )]);
                args.extend(["-map".into(), "[v]".into(), "-map".into(), "[a]".into()]);
            } else if want_audio {
                args.extend([
                    "-f".into(), "lavfi".into(),
                    "-t".into(), format!("{:.6}", input.duration / normalize_speed(opts.speed)),
                    "-i".into(), format!("anullsrc=r={AUDIO_RATE}:cl=stereo"),
                ]);
                args.extend(["-filter_complex".into(), format!("[0:v]{vchain}[v]")]);
                args.extend(["-map".into(), "[v]".into(), "-map".into(), "1:a:0".into()]);
                args.extend(["-shortest".into()]);
            } else {
                args.extend(["-filter_complex".into(),format!("[0:v:0]{vchain}[v]"),"-map".into(),"[v]".into()]);
            }
            args.extend(target_encoder_args(target, opts));
            args.extend(["-pix_fmt".into(), target.video.pix_fmt.clone()]);
            if want_audio { args.extend(audio_encode_args(opts)); }
            args.extend(["-f".into(), "mpegts".into(), out_ts.into()]);
        }
    }
    args
}

/// 码流级拼接：concat demuxer → 按扩展名重封装（MP4/MOV/MKV/WebM/TS）。
pub fn build_concat_from_segments(out: &str, list_file: &str) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(), "-y".into(),
        "-v".into(), "warning".into(),
        "-progress".into(), "pipe:1".into(),
        "-nostats".into(),
        "-f".into(), "concat".into(),
        "-safe".into(), "0".into(),
        "-i".into(), list_file.into(),
        "-c".into(), "copy".into(),
    ];
    // 容器参数在调用方展开前补齐（-movflags 只有 MP4/MOV 认识，不能无脑加）
    crate::container::push_muxer(&mut args, out);
    args.push(out.into());
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::Hardware;
    use crate::plan::{plan, Mode};
    use crate::probe::{AudioInfo, MediaInfo, VideoInfo};

    /* ---------------- 变速 ---------------- */

    #[test]
    fn normalize_speed_handles_degenerate_values() {
        assert_eq!(normalize_speed(None), 1.0);
        assert_eq!(normalize_speed(Some(1.0)), 1.0);
        assert_eq!(normalize_speed(Some(0.0)), 1.0);
        assert_eq!(normalize_speed(Some(-2.0)), 1.0);
        assert_eq!(normalize_speed(Some(f64::NAN)), 1.0);
        assert_eq!(normalize_speed(Some(f64::INFINITY)), 1.0);
        assert!((normalize_speed(Some(2.0)) - 2.0).abs() < 1e-9);
        assert!((normalize_speed(Some(0.5)) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn atempo_none_at_normal_speed() {
        assert!(atempo_chain(1.0).is_none());
        assert!(atempo_chain(0.0).is_none());
        assert!(atempo_chain(f64::NAN).is_none());
    }

    #[test]
    fn atempo_single_stage_in_range() {
        assert_eq!(atempo_chain(1.5).unwrap(), "atempo=1.500000");
        assert_eq!(atempo_chain(0.5).unwrap(), "atempo=0.500000");
        assert_eq!(atempo_chain(2.0).unwrap(), "atempo=2.000000");
    }

    #[test]
    fn atempo_chains_beyond_range() {
        // 4 倍速 → 两级 2.0
        let c = atempo_chain(4.0).unwrap();
        assert_eq!(c.matches("atempo=").count(), 2, "{c}");
        assert!(c.contains("2.000000"), "{c}");
        // 0.25 倍速 → 两级 0.5
        let c = atempo_chain(0.25).unwrap();
        assert_eq!(c.matches("atempo=").count(), 2, "{c}");
        assert!(c.contains("0.500000"), "{c}");
    }

    #[test]
    fn video_speed_filter_uses_setpts() {
        let mut o = EncodeOptions::default();
        assert!(video_speed_filter(&o).is_none(), "默认不应加速率滤镜");
        o.speed = Some(2.0);
        let f = video_speed_filter(&o).unwrap();
        assert!(f.starts_with("setpts=(PTS-STARTPTS)/"), "{f}");
        assert!(f.contains("2.000000"), "{f}");
    }

    #[test]
    fn atempo_suffix_has_leading_comma() {
        let mut o = EncodeOptions::default();
        assert_eq!(atempo_suffix(&o), "");
        o.speed = Some(2.0);
        assert!(atempo_suffix(&o).starts_with(",atempo="), "{}", atempo_suffix(&o));
    }

    #[test]
    fn encode_concat_includes_speed_filters() {
        let a = media(1920, 1080, 30.0, true, 5.0);
        let b = media(1280, 720, 25.0, true, 4.0);
        let hw = Hardware::cpu();
        let p = plan(&[a, b], Mode::Encode, &hw);
        let mut o = EncodeOptions::default();
        o.speed = Some(2.0);
        let args = build_encode_concat(&p, "out.mp4", &o);
        let fc = &args[args.iter().position(|x| x == "-filter_complex").unwrap() + 1];
        assert!(fc.contains("setpts=(PTS-STARTPTS)/2.000000"), "{fc}");
        assert!(fc.contains("atempo=2.000000"), "{fc}");
    }

    /// 回归（BUG-01）：缩放补边后 SAR 会被 scale 回写成 1216:1215 之类，
    /// concat 要求所有输入 SAR 一致，不归一就直接失败。
    #[test]
    fn scaled_input_always_gets_setsar() {
        let portrait = media(1080, 1920, 30.0, true, 4.0);
        let landscape = media(1280, 720, 25.0, true, 4.0);
        let hw = Hardware::cpu();
        let p = plan(&[portrait, landscape], Mode::Encode, &hw);
        let o = EncodeOptions::default();
        for i in &p.inputs {
            let chain = video_filter_chain(i, &p.target, &o);
            let scaled = chain.iter().any(|f| f.starts_with("scale="));
            if scaled {
                let pad = chain.iter().position(|f| f.starts_with("pad=")).expect("缩放后应补边");
                let sar = chain.iter().position(|f| f == "setsar=1").expect("缩放后必须 setsar=1");
                assert!(sar > pad, "setsar 必须在 pad 之后: {chain:?}");
            }
        }
    }

    #[test]
    fn encode_concat_has_no_speed_filter_by_default() {
        let a = media(1920, 1080, 30.0, true, 5.0);
        let hw = Hardware::cpu();
        let p = plan(&[a], Mode::Encode, &hw);
        let o = EncodeOptions::default();
        let args = build_encode_concat(&p, "out.mp4", &o);
        let fc = &args[args.iter().position(|x| x == "-filter_complex").unwrap() + 1];
        assert!(!fc.contains("atempo"), "{fc}");
        assert!(fc.contains("setpts=PTS-STARTPTS"), "{fc}");
    }

    fn media(w: u32, h: u32, fps: f64, audio: bool, dur: f64) -> MediaInfo {
        MediaInfo {
            timing:Default::default(),
            container_video_frames: None,
            audio_tracks:vec![], audio_index:None, picture_override:None,
            file: format!("{w}x{h}@{fps}_{audio}.mp4"),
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
            audio: audio.then(|| AudioInfo {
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

    fn opts() -> EncodeOptions {
        EncodeOptions { quality: Some(21), ..Default::default() }
    }

    #[test]
    fn encode_concat_filtergraph_snapshot() {
        let inputs = vec![media(1920, 1080, 30.0, true, 5.0), media(1280, 720, 25.0, false, 4.0)];
        let p = plan(&inputs, Mode::Encode, &Hardware::cpu());
        let args = build_encode_concat(&p, "out.mp4", &opts());

        let fc_idx = args.iter().position(|a| a == "-filter_complex").expect("有 filter_complex");
        let fc = &args[fc_idx + 1];

        assert!(fc.contains("[0:v:0]"), "第一路视频标签: {fc}");
        assert!(fc.contains("scale=1920:1080:force_original_aspect_ratio=decrease:flags=lanczos"), "{fc}");
        assert!(fc.contains("pad=1920:1080:(ow-iw)/2:(oh-ih)/2:color=black"), "{fc}");
        assert!(fc.contains("fps=30"), "{fc}");
        assert!(fc.contains("setpts=PTS-STARTPTS"), "{fc}");
        // 第二路无音轨 → 补静音
        assert!(fc.contains("anullsrc=r=48000:cl=stereo,atrim=0:4.000000"), "{fc}");
        assert!(fc.contains("concat=n=2:v=1:a=1[vout][aout]"), "{fc}");
        assert!(args.contains(&"libx264".to_string()) || args.contains(&"-crf".to_string()));
    }

    #[test]
    fn copy_segment_has_no_reencode() {
        let m = media(1920, 1080, 30.0, true, 5.0);
        let inputs = vec![m.clone(), m.clone()];
        let p = plan(&inputs, Mode::Hybrid, &Hardware::cpu());
        let args = build_segment(&m, &p.target, FileAction::Copy, "seg.ts", &opts());
        assert!(args.windows(2).any(|w| w == ["-c", "copy"]), "{args:?}");
        assert!(!args.iter().any(|a| a == "-c:v"), "copy 段不该出现 -c:v: {args:?}");
        assert!(args.windows(2).any(|w| w == ["-f", "mpegts"]));
    }

    #[test]
    fn remux_segment_adds_silence_when_audio_missing() {
        let with = media(1920, 1080, 30.0, true, 5.0);
        let without = media(1920, 1080, 30.0, false, 3.0);
        let p = plan(&[with, without.clone()], Mode::Hybrid, &Hardware::cpu());
        let args = build_segment(&without, &p.target, FileAction::Remux, "seg.ts", &opts());
        assert!(args.windows(2).any(|w| w == ["-c:v", "copy"]), "视频应拷贝: {args:?}");
        assert!(args.iter().any(|a| a.contains("anullsrc")), "应补静音: {args:?}");
        assert!(args.windows(2).any(|w| w == ["-t", "3.000000"]));
    }

    #[test]
    fn nvenc_quality_maps_to_cq() {
        let a = encoder_args("h264", "h264_nvenc", &opts());
        assert!(a.windows(2).any(|w| w == ["-cq", "21"]), "{a:?}");
        assert!(a.windows(2).any(|w| w == ["-b:v", "0"]), "CQ 模式应禁用码率: {a:?}");
    }

    #[test]
    fn bitrate_overrides_quality() {
        let o = EncodeOptions { bitrate_kbps: Some(8000), ..Default::default() };
        let a = encoder_args("h264", "h264_nvenc", &o);
        assert!(a.windows(2).any(|w| w == ["-b:v", "8000k"]), "{a:?}");
        assert!(!a.iter().any(|x| x == "-cq"), "给码率时不该再用 CQ: {a:?}");
    }
}
