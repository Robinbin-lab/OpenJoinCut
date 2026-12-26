//! 合并规划：基准规格选择 + 策略判定 + 逐文件动作。

use crate::fingerprint::{audio_key, video_key};
use crate::probe::MediaInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strategy {
    /// 全部指纹一致 → concat demuxer + 码流拷贝
    CopyConcat,
    /// 多数一致 + 少量异类 → 只归一化异类，再 TS 拼接
    Hybrid,
    /// 全部不一致 → filter_complex concat 全量重编码
    EncodeConcat,
}

impl Strategy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Strategy::CopyConcat => "copy-concat",
            Strategy::Hybrid => "hybrid",
            Strategy::EncodeConcat => "encode-concat",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    /// 视频+音频都匹配 → 直接拷贝
    Copy,
    /// 视频匹配、音频不匹配（含缺音轨）→ 视频拷贝 + 音频归一化
    Remux,
    /// 视频不匹配 → 重编码
    Transcode,
}

impl FileAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            FileAction::Copy => "copy",
            FileAction::Remux => "remux",
            FileAction::Transcode => "transcode",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Copy,
    Hybrid,
    Encode,
}

impl Default for Mode {
    fn default() -> Self {
        Mode::Auto
    }
}

impl Mode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Some(Mode::Auto),
            "copy" => Some(Mode::Copy),
            "hybrid" => Some(Mode::Hybrid),
            "encode" => Some(Mode::Encode),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TargetVideo {
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub pix_fmt: String,
    pub fps: f64,
    pub sar: String,
    pub color_range: String,
    pub color_transfer: String,
    pub profile: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TargetAudio {
    pub codec: String,
    pub channels: u32,
    pub sample_rate: u32,
    pub src_codec: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub video: TargetVideo,
    pub audio: TargetAudio,
    /// 归一化后的 ffmpeg 编码器名（h264_nvenc / libx264 / …）
    pub encoder: String,
    /// "h264" | "hevc"
    pub codec: String,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub playback_reason: Option<String>,
    pub strategy: Strategy,
    pub target: Target,
    pub actions: Vec<FileAction>,
    pub inputs: Vec<MediaInfo>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TargetOverride {
    pub base_index: Option<usize>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub pix_fmt: Option<String>,
    /// 强制输出编码："h264" | "hevc"；None = 跟随基准文件
    pub codec: Option<String>,
}

impl TargetOverride {
    pub fn is_empty(&self) -> bool {
        self.base_index.is_none()
            && self.width.is_none()
            && self.height.is_none()
            && self.fps.is_none()
            && self.pix_fmt.is_none()
            && self.codec.is_none()
    }
}

/// 默认严格跟随首个视频；显式基准由 plan_with 选择。
pub fn pick_target(inputs: &[MediaInfo], hardware: &crate::hw::Hardware) -> Target {
    let base = &inputs[0];
    let max_fps = base.video.fps;

    // 音频基准：有音轨的文件里出现次数最多的规格
    let mut audio_groups: Vec<((String, u32, u32), usize)> = Vec::new();
    for i in inputs {
        if let Some(a) = &i.audio {
            let k = (a.codec.clone(), a.channels, a.sample_rate);
            match audio_groups.iter_mut().find(|(gk, _)| *gk == k) {
                Some((_, n)) => *n += 1,
                None => audio_groups.push((k, 1)),
            }
        }
    }
    audio_groups.sort_by(|a, b| b.1.cmp(&a.1));
    let src_codec = audio_groups
        .first()
        .map(|(k, _)| k.0.clone())
        .unwrap_or_else(|| "aac".to_string());

    let codec = if base.video.codec.eq_ignore_ascii_case("hevc")
        || base.video.codec.eq_ignore_ascii_case("h265")
    {
        "hevc"
    } else {
        "h264"
    };

    let encoder = match codec {
        "hevc" => hardware
            .hevc
            .clone()
            .unwrap_or_else(|| "libx265".to_string()),
        _ => hardware
            .h264
            .clone()
            .unwrap_or_else(|| "libx264".to_string()),
    };

    let pix_fmt = if base.video.pix_fmt.starts_with("yuv420p") {
        base.video.pix_fmt.clone()
    } else {
        "yuv420p".to_string()
    };

    Target {
        video: TargetVideo {
            codec: base.video.codec.clone(),
            width: base.video.display_dimensions().0,
            height: base.video.display_dimensions().1,
            pix_fmt,
            fps: max_fps,
            sar: "1:1".to_string(),
            color_range: base.video.color_range.clone(),
            color_transfer: base.video.color_transfer.clone(),
            profile: base.video.profile.clone(),
        },
        audio: TargetAudio {
            codec: "aac".to_string(),
            channels: 2,
            sample_rate: 48000,
            src_codec,
        },
        encoder,
        codec: codec.to_string(),
    }
}

/// 单个文件相对目标规格需要做什么。
pub fn file_action(input: &MediaInfo, base: &MediaInfo) -> FileAction {
    let v_match = video_key(input) == video_key(base);
    let a_match = audio_key(input) == audio_key(base);
    match (v_match, a_match) {
        (true, true) => FileAction::Copy,
        (true, false) => FileAction::Remux,
        _ => FileAction::Transcode,
    }
}

pub fn plan(inputs: &[MediaInfo], mode: Mode, hardware: &crate::hw::Hardware) -> Plan {
    plan_with(inputs, mode, hardware, None)
}

/// 当前导出通道可直接封装的码流。预览与执行共用，避免 UI 承诺无法执行的高速模式。
pub fn copy_stream_reason(inputs: &[MediaInfo], ext: &str) -> Option<String> {
    let ext=ext.to_ascii_lowercase();let ext=ext.as_str();
    if !matches!(ext, "mp4" | "mov" | "mkv" | "ts") {
        return Some("当前高速通道不支持此输出容器".into());
    }
    for input in inputs {
        if !matches!(input.video.codec.as_str(), "h264" | "hevc") {
            return Some(format!("当前高速通道不支持 {} 视频，请使用编码模式", input.video.codec));
        }
        if let Some(a) = &input.audio {
            let compatible=matches!(a.codec.as_str(), "aac" | "mp3" | "ac3") ||
                (matches!(ext,"mov"|"mkv") && (a.codec.starts_with("pcm_") || matches!(a.codec.as_str(),"alac"|"flac"|"opus"|"vorbis"|"eac3"|"dts")));
            if !compatible {
                return Some(format!("当前高速通道不支持 {} 音频，请使用编码模式", a.codec));
            }
        }
    }
    None
}

// Compare decoder configuration, not only its byte length. MPEG-TS intermediates
// cannot promise a single HEVC configuration across independent encoders.
pub(crate) fn apple_hevc(ext: &str, codec: &str, count: usize) -> bool {
    cfg!(target_os="macos") && count > 1 && codec == "hevc"
        && (ext.eq_ignore_ascii_case("mp4") || ext.eq_ignore_ascii_case("mov"))
}

fn hevc_copy_problem(inputs: &[MediaInfo]) -> Option<&'static str> {
    let first = &inputs.first()?.video;
    if inputs.iter().any(|i| i.video.codec != "hevc") {
        return Some("素材的视频编码不同");
    }
    if inputs.iter().any(|i| i.video.codec_tag != "hvc1" || i.video.extradata_size < 23 || i.video.config_hash.is_none()) {
        return Some("无法确认各段 H.265 配置适合直接拼接");
    }
    if inputs.iter().any(|i| i.video.config_hash != first.config_hash) {
        return Some("各段 H.265 解码参数不同");
    }
    None
}

pub fn fast_mode_reason(
    inputs: &[MediaInfo], ov: Option<&TargetOverride>, speed: Option<f64>, tone_map: bool, ext: &str,
) -> Option<String> {
    let first = match inputs.first() {
        Some(first) => first,
        None => return Some("请先选择视频".into()),
    };
    if crate::command::normalize_speed(speed) != 1.0 {
        return Some("改变播放速度需要重新编码".into());
    }
    if tone_map { return Some("HDR 色调映射需要重新编码".into()); }
    if let Some(reason) = copy_stream_reason(inputs, ext) { return Some(reason); }
    if apple_hevc(ext, &first.video.codec, inputs.len()) {
        if let Some(reason) = hevc_copy_problem(inputs) { return Some(reason.into()); }
    }
    if inputs.iter().any(|i| file_action(i, first) != FileAction::Copy) {
        return Some("素材的视频或音频规格不一致，无法全部直接拷贝".into());
    }
    if let Some(o) = ov {
        let v = &first.video;
        if o.width.is_some_and(|n| n != v.width)
            || o.height.is_some_and(|n| n != v.height)
            || o.fps.is_some_and(|n| (n - v.fps).abs() > 0.0001)
            || o.pix_fmt.as_ref().is_some_and(|n| n != &v.pix_fmt)
            || o.codec.as_ref().is_some_and(|n| n != &v.codec) {
            return Some("改变编码、尺寸或帧率需要重新编码".into());
        }
    }
    None
}

pub fn fast_timeline_reason(inputs: &[MediaInfo], ov: Option<&TargetOverride>, speed: Option<f64>, ext: &str) -> Option<String> {
    fast_mode_reason(inputs, ov, speed, false, ext).or_else(|| {
        inputs.iter().find(|i| !i.video.pix_fmt.starts_with("yuv420p"))
            .map(|i| format!("当前截取/分割通道需转换 {} 像素格式，请使用编码模式", i.video.pix_fmt))
    })
}

/// 拼接的实际规划；显式高速请求必须通过与界面相同的兼容性检查。
pub fn export_plan(
    inputs: &[MediaInfo], mode: Mode, hardware: &crate::hw::Hardware,
    ov: Option<&TargetOverride>, speed: Option<f64>, tone_map: bool, ext: &str,
) -> Result<Plan, String> {
    if inputs.is_empty() { return Err("请先选择视频".into()); }
    if mode == Mode::Copy {
        if let Some(reason) = fast_mode_reason(inputs, ov, speed, tone_map, ext) {
            return Err(format!("高速模式不可用：{reason}"));
        }
    }
    if ov.and_then(|o|o.base_index).is_some_and(|i|i>=inputs.len()) { return Err("输出基准素材不存在，请重新选择".into()); }
    let actual_mode = if crate::command::normalize_speed(speed) != 1.0 || tone_map
        || copy_stream_reason(inputs, ext).is_some() { Mode::Encode } else { mode };
    let mut p = plan_with(inputs, actual_mode, hardware, ov);
    if apple_hevc(ext, &p.target.codec, inputs.len()) && p.strategy != Strategy::EncodeConcat {
        let problem = hevc_copy_problem(inputs).or_else(||
            p.actions.contains(&FileAction::Transcode).then_some("部分素材需要重新编码，无法直接沿用原视频的解码参数"));
        if let Some(reason) = problem {
            if mode == Mode::Copy { return Err(format!("高速模式不可用：{reason}")); }
            p.playback_reason = Some(format!("{reason}。为兼容 Mac 快速预览，将整段视频统一编码为 H.265。"));
            p.strategy = Strategy::EncodeConcat;
        }
    }
    if p.strategy == Strategy::EncodeConcat { p.actions.fill(FileAction::Transcode); }
    // Every hybrid segment must expose the same audio layout. A leading muted
    // segment cannot be copied as video-only when later segments contain audio.
    if p.strategy == Strategy::Hybrid && inputs.iter().any(|i|i.audio.is_some())
        && inputs.iter().any(|i| audio_key(i)!=audio_key(&inputs[0]) || i.audio.as_ref().is_some_and(|a|a.codec!="aac"||a.channels!=2||a.sample_rate!=48000)) {
        for action in &mut p.actions {if *action==FileAction::Copy {*action=FileAction::Remux;}}
    }
    Ok(p)
}

/// 带目标规格覆盖的规划（预设用）。
///
/// 覆盖会同时改变“基准规格”与每文件的动作判定 —— 例如把输出强制成 1280×720 后，
/// 原本可以 `copy` 的 1080p 文件也必须 `transcode`。
pub fn plan_with(
    inputs: &[MediaInfo],
    mode: Mode,
    hardware: &crate::hw::Hardware,
    ov: Option<&TargetOverride>,
) -> Plan {
    let index = ov.and_then(|o|o.base_index).unwrap_or(0).min(inputs.len()-1);
    let base = inputs[index].clone();
    let mut target = pick_target(std::slice::from_ref(&base), hardware);

    // 应用目标规格覆盖：合成一个“有效基准”，后面的动作判定都相对它
    let mut effective_base = base.clone();
    if let Some(o) = ov {
        if o.is_empty() {
            // 无字段时视作未覆盖
        } else {
            if let Some(w) = o.width {
                effective_base.video.width = w;
            }
            if let Some(h) = o.height {
                effective_base.video.height = h;
            }
            if let Some(f) = o.fps {
                if f > 0.0 {
                    effective_base.video.fps = f;
                }
            }
            if let Some(p) = &o.pix_fmt {
                effective_base.video.pix_fmt = p.clone();
            }
            if let Some(c) = &o.codec {
                let c = c.to_ascii_lowercase();
                let codec = if c == "hevc" || c == "h265" { "hevc" } else { "h264" };
                effective_base.video.codec = codec.to_string();
                target.codec = codec.to_string();
                target.encoder = match codec {
                    "hevc" => hardware.hevc.clone().unwrap_or_else(|| "libx265".to_string()),
                    _ => hardware.h264.clone().unwrap_or_else(|| "libx264".to_string()),
                };
            }
            target.video.width = o.width.unwrap_or(target.video.width);
            target.video.height = o.height.unwrap_or(target.video.height);
            target.video.fps = effective_base.video.fps;
            target.video.pix_fmt = effective_base.video.pix_fmt.clone();
        }
    }

    let actions: Vec<FileAction> = inputs
        .iter()
        .map(|i| file_action(i, &effective_base))
        .collect();
    let non_copy = actions.iter().filter(|a| **a != FileAction::Copy).count();
    let transcode = actions.iter().filter(|a| **a == FileAction::Transcode).count();

    // 注意：不能用“所有输入指纹相同”作判据 —— 目标规格被覆盖时，
    // 即使输入两两相同（如强制 1280x720），也全都得转码。以 non_copy 为准。
    let strategy = match mode {
        Mode::Copy => Strategy::CopyConcat,
        Mode::Encode => Strategy::EncodeConcat,
        Mode::Hybrid => {
            if non_copy == 0 {
                Strategy::CopyConcat
            } else {
                Strategy::Hybrid
            }
        }
        Mode::Auto => {
            if non_copy == 0 {
                Strategy::CopyConcat
            } else if transcode == inputs.len() {
                Strategy::EncodeConcat
            } else {
                // Preserve compatible video regardless of how many other clips differ.
                Strategy::Hybrid
            }
        }
    };

    Plan {
        playback_reason: None,
        strategy,
        target,
        actions,
        inputs: inputs.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::Hardware;
    use crate::probe::{AudioInfo, MediaInfo, VideoInfo};

    fn media(w: u32, h: u32, fps: f64, with_audio: bool) -> MediaInfo {
        MediaInfo {
            timing:Default::default(),
            container_video_frames: None,
            audio_tracks:vec![], audio_index:None, picture_override:None,
            file: format!("{w}x{h}_{fps}_{with_audio}.mp4"),
            duration: 5.0,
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
    fn first_source_wins_over_majority_pixels_and_fps_and_selected_baseline_is_honored() {
        let inputs=vec![media(640,360,25.,true),media(1920,1080,60.,true),media(1920,1080,60.,true)];
        let p=plan(&inputs,Mode::Auto,&Hardware::cpu());
        assert_eq!((p.target.video.width,p.target.video.fps),(640,25.));
        assert_eq!(p.strategy,Strategy::Hybrid);assert_eq!(p.actions[0],FileAction::Copy);
        let o=TargetOverride{base_index:Some(1),..Default::default()};
        let p=plan_with(&inputs,Mode::Auto,&Hardware::cpu(),Some(&o));
        assert_eq!((p.target.video.width,p.target.video.fps),(1920,60.));assert_eq!(p.actions[1],FileAction::Copy);
        let invalid=TargetOverride{base_index:Some(10),..Default::default()};
        assert!(export_plan(&inputs,Mode::Auto,&Hardware::cpu(),Some(&invalid),None,false,"mp4").is_err());
    }

    #[test]
    fn all_identical_picks_copy() {
        let inputs = vec![media(1920, 1080, 30.0, true), media(1920, 1080, 30.0, true)];
        let p = plan(&inputs, Mode::Auto, &Hardware::cpu());
        assert_eq!(p.strategy, Strategy::CopyConcat);
        assert!(p.actions.iter().all(|a| *a == FileAction::Copy));
    }

    #[test]
    fn majority_matching_picks_hybrid() {
        // 2 个 1080p30 + 1 个 720p25 → hybrid
        let inputs = vec![
            media(1920, 1080, 30.0, true),
            media(1280, 720, 25.0, true),
            media(1920, 1080, 30.0, true),
        ];
        let p = plan(&inputs, Mode::Auto, &Hardware::cpu());
        assert_eq!(p.strategy, Strategy::Hybrid);
        assert_eq!(p.actions[1], FileAction::Transcode);
        assert_eq!(p.actions[0], FileAction::Copy);
        assert_eq!(p.target.video.width, 1920);
        assert_eq!(p.target.video.fps, 30.0);
    }

    #[test]
    fn missing_audio_becomes_remux_not_transcode() {
        // 视频一致、第三个缺音轨 → remux（不重编码视频）
        let inputs = vec![
            media(1920, 1080, 30.0, true),
            media(1920, 1080, 30.0, true),
            media(1920, 1080, 30.0, false),
        ];
        let p = plan(&inputs, Mode::Auto, &Hardware::cpu());
        assert_eq!(p.actions[2], FileAction::Remux);
        assert_eq!(p.strategy, Strategy::Hybrid);
    }

    #[test]
    fn all_different_preserves_first_video() {
        let inputs = vec![
            media(1920, 1080, 30.0, true),
            media(1280, 720, 25.0, true),
            media(640, 480, 24.0, true),
        ];
        let p = plan(&inputs, Mode::Auto, &Hardware::cpu());
        assert_eq!(p.strategy, Strategy::Hybrid);
        assert_eq!(p.actions[0], FileAction::Copy);
    }

    #[test]
    fn explicit_modes_are_honored() {
        let inputs = vec![media(1920, 1080, 30.0, true), media(1280, 720, 25.0, true)];
        assert_eq!(plan(&inputs, Mode::Copy, &Hardware::cpu()).strategy, Strategy::CopyConcat);
        assert_eq!(plan(&inputs, Mode::Encode, &Hardware::cpu()).strategy, Strategy::EncodeConcat);
    }

    #[test]
    fn hardware_encoder_is_selected_when_available() {
        let inputs = vec![media(1920, 1080, 30.0, true), media(1280, 720, 25.0, true)];
        let hw = Hardware::forced("nvenc");
        let p = plan(&inputs, Mode::Encode, &hw);
        assert_eq!(p.target.encoder, "h264_nvenc");
        let p_cpu = plan(&inputs, Mode::Encode, &Hardware::cpu());
        assert_eq!(p_cpu.target.encoder, "libx264");
    }

    #[test]
    fn target_override_forces_transcode_of_matching_files() {
        // 两个同规格文件，本来全 copy；强制 1280x720 后两个都得转码
        let inputs = vec![media(1920, 1080, 30.0, true), media(1920, 1080, 30.0, true)];
        let plain = plan(&inputs, Mode::Auto, &Hardware::cpu());
        assert_eq!(plain.strategy, Strategy::CopyConcat);
        assert!(plain.actions.iter().all(|a| *a == FileAction::Copy));

        let ov = TargetOverride { width: Some(1280), height: Some(720), ..Default::default() };
        let p = plan_with(&inputs, Mode::Auto, &Hardware::cpu(), Some(&ov));
        assert_eq!(p.target.video.width, 1280);
        assert_eq!(p.target.video.height, 720);
        assert!(p.actions.iter().all(|a| *a == FileAction::Transcode));
        assert_eq!(p.strategy, Strategy::EncodeConcat);
    }

    #[test]
    fn empty_override_keeps_behaviour() {
        let inputs = vec![media(1920, 1080, 30.0, true), media(1920, 1080, 30.0, true)];
        let a = plan(&inputs, Mode::Auto, &Hardware::cpu());
        let b = plan_with(&inputs, Mode::Auto, &Hardware::cpu(), Some(&TargetOverride::default()));
        assert_eq!(a.strategy, b.strategy);
        assert_eq!(a.actions, b.actions);
    }

    #[test]
    fn override_fps_only() {
        let inputs = vec![media(1920, 1080, 30.0, true), media(1920, 1080, 30.0, true)];
        let ov = TargetOverride { fps: Some(60.0), ..Default::default() };
        let p = plan_with(&inputs, Mode::Auto, &Hardware::cpu(), Some(&ov));
        assert!((p.target.video.fps - 60.0).abs() < 1e-9);
        assert!(p.actions.iter().all(|a| *a == FileAction::Transcode));
    }

    #[test]
    fn fast_availability_checks_inputs_and_output_changes() {
        let a = media(1920, 1080, 30.0, true);
        let same = vec![a.clone(), a.clone()];
        assert!(fast_mode_reason(&same, None, None, false, "mp4").is_none());
        assert!(fast_mode_reason(&same, None, Some(2.0), false, "mp4").unwrap().contains("速度"));
        assert!(fast_mode_reason(&same, None, None, true, "mp4").unwrap().contains("HDR"));
        let ov = TargetOverride { width: Some(1280), ..Default::default() };
        assert!(fast_mode_reason(&same, Some(&ov), None, false, "mp4").is_some());
        let different = vec![a.clone(), media(1280, 720, 25.0, false)];
        assert!(fast_mode_reason(&different, None, None, false, "mp4").unwrap().contains("不一致"));
        let mut unsupported = a;
        unsupported.video.codec = "vp9".into();
        assert!(fast_mode_reason(&[unsupported], None, None, false, "mp4").unwrap().contains("vp9"));
        assert!(fast_mode_reason(&same, None, None, false, "webm").is_some());
        let mut chroma444 = same[0].clone(); chroma444.video.pix_fmt = "yuv444p".into();
        assert!(fast_mode_reason(std::slice::from_ref(&chroma444), None, None, false, "mp4").is_none());
        assert!(fast_timeline_reason(&[chroma444], None, None, "mp4").is_some());
    }

    #[test]
    fn execution_plan_rejects_forced_copy_and_reports_real_encoding() {
        let same = vec![media(1920, 1080, 30.0, true); 2];
        let hw = Hardware::cpu();
        assert!(export_plan(&same, Mode::Copy, &hw, None, Some(2.0), false, "mp4").is_err());
        let mut mixed = same.clone(); mixed.push(media(720, 1280, 25.0, false));
        assert!(export_plan(&mixed, Mode::Copy, &hw, None, None, false, "mp4").is_err());
        assert_eq!(export_plan(&mixed, Mode::Auto, &hw, None, None, false, "mp4").unwrap().strategy, Strategy::Hybrid);
        for (speed, tone) in [(Some(2.0), false), (None, true)] {
            let p = export_plan(&same, Mode::Auto, &hw, None, speed, tone, "mp4").unwrap();
            assert_eq!(p.strategy, Strategy::EncodeConcat);
            assert!(p.actions.iter().all(|a| *a == FileAction::Transcode));
        }
    }

    #[cfg(target_os="macos")]
    #[test]
    fn mac_hevc_single_configuration_required_for_mp4_join() {
        let mut a = media(1920, 1080, 30., true);
        a.video.codec = "hevc".into();
        a.video.codec_tag = "hvc1".into();
        a.video.extradata_size = 139;
        a.video.config_hash = Some("same".into());
        let hw = Hardware::forced("videotoolbox");
        let check = |b: &MediaInfo, mode, ext| export_plan(&[a.clone(), b.clone()], mode, &hw, None, None, false, ext);
        let direct = check(&a, Mode::Auto,"mp4").unwrap();
        assert_eq!(direct.strategy, Strategy::CopyConcat);
        let mut b = a.clone();
        b.audio.as_mut().unwrap().sample_rate = 44100;
        assert_eq!(check(&b, Mode::Auto,"mov").unwrap().strategy, Strategy::Hybrid);
        b = a.clone();
        b.video.config_hash = Some("diff".into());
        assert!(check(&b,Mode::Copy,"mp4").is_err());
        for ext in ["MP4","mov"] {
            let p = check(&b, Mode::Auto, ext).unwrap();
            assert!(p.playback_reason.is_some());
            assert_eq!(p.strategy, Strategy::EncodeConcat);
            assert_eq!(p.actions, vec![FileAction::Transcode;2]);
        }
        b.video.config_hash = None;
        assert!(check(&b, Mode::Copy,"mp4").is_err());
        b = a.clone();
        b.video.codec_tag = "hev1".into();
        assert!(check(&b, Mode::Copy,"mov").is_err());
        b = media(1920, 1080, 30.,true);
        for mode in [Mode::Auto,Mode::Hybrid] {
            let p = check(&b,mode,"mp4").unwrap();
            assert_eq!(p.strategy, Strategy::EncodeConcat);
            assert!(p.playback_reason.is_some());
            let args = crate::command::build_encode_concat(&p,"out.mp4",&Default::default());
            assert_eq!(args.windows(2).filter(|v| *v==["-tag:v","hvc1"]).count(),1);
        }
        assert_eq!(check(&b, Mode::Auto,"mkv").unwrap().strategy,Strategy::Hybrid);
        assert!(check(&b, Mode::Encode,"mp4").unwrap().playback_reason.is_none());
    }
}
