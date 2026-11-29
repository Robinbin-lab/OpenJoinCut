//! 输出容器（封装格式）。
//!
//! 之前引擎固定输出 MP4，导致界面上「文件格式」下拉形同虚设。
//! 这里把「扩展名 → muxer + 容器专属参数」集中起来，
//! 三条渲染路径（全量编码 / 分段拼接 / 时间轴）共用同一套判定。
//!
//! 注意：`-movflags` 只有 MP4/MOV 的 muxer 认识，
//! 传给 matroska 会直接报 `Option movflags not found`，所以必须按容器分支。

/// 支持的输出容器
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Mov,
    Mkv,
    Webm,
    Ts,
}

impl Container {
    /// 由输出路径的扩展名推断；无法识别时按 MP4 处理（最常见）。
    pub fn from_path(path: &str) -> Self {
        let ext = path
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "mov" => Container::Mov,
            "mkv" | "mka" | "mks" => Container::Mkv,
            "webm" => Container::Webm,
            "ts" | "m2ts" | "mts" => Container::Ts,
            _ => Container::Mp4,
        }
    }

    /// ffmpeg 的 `-f` 值
    pub fn muxer(&self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mov => "mov",
            Container::Mkv => "matroska",
            Container::Webm => "webm",
            Container::Ts => "mpegts",
        }
    }

    /// 规范化扩展名（不带点）
    pub fn extension(&self) -> &'static str {
        match self {
            Container::Mp4 => "mp4",
            Container::Mov => "mov",
            Container::Mkv => "mkv",
            Container::Webm => "webm",
            Container::Ts => "ts",
        }
    }

    /// 容器专属输出参数。MP4/MOV 加 faststart（把索引前置，便于边下边播）；
    /// 其它容器不加 —— 尤其不能加 `-movflags`，matroska muxer 不认识。
    pub fn output_args(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        match self {
            Container::Mp4 | Container::Mov => {
                v.extend(["-movflags".to_string(), "+faststart".to_string()]);
            }
            Container::Mkv | Container::Webm | Container::Ts => {}
        }
        // 通用：把负时间戳归零，避免部分播放器首帧花屏
        v.extend(["-avoid_negative_ts".to_string(), "make_zero".to_string()]);
        v
    }

    /// 该容器是否支持给定的视频编码（用于提前给出可读错误，而不是让 ffmpeg 报一堆）。
    /// WebM 只认 VP8/VP9/AV1；其余容器 H.264/H.265 都支持。
    pub fn supports_codec(&self, codec: &str) -> bool {
        let c = codec.to_ascii_lowercase();
        match self {
            Container::Webm => matches!(c.as_str(), "vp8" | "vp9" | "av1"),
            _ => true,
        }
    }
}

impl Default for Container {
    fn default() -> Self {
        Container::Mp4
    }
}

/// 给输出路径追加容器的 `-f` 参数与容器专属选项。
pub fn push_muxer(args: &mut Vec<String>, out: &str) {
    let c = Container::from_path(out);
    args.extend(["-f".to_string(), c.muxer().to_string()]);
    args.extend(c.output_args());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_by_extension() {
        assert_eq!(Container::from_path("a.mp4"), Container::Mp4);
        assert_eq!(Container::from_path("a.MOV"), Container::Mov);
        assert_eq!(Container::from_path("dir/b.mkv"), Container::Mkv);
        assert_eq!(Container::from_path("c.webm"), Container::Webm);
        assert_eq!(Container::from_path("d.ts"), Container::Ts);
    }

    #[test]
    fn unknown_extension_falls_back_to_mp4() {
        assert_eq!(Container::from_path("noext"), Container::Mp4);
        assert_eq!(Container::from_path("weird.xyz"), Container::Mp4);
        assert_eq!(Container::from_path(""), Container::Mp4);
    }

    #[test]
    fn muxers_are_correct() {
        assert_eq!(Container::Mp4.muxer(), "mp4");
        assert_eq!(Container::Mov.muxer(), "mov");
        assert_eq!(Container::Mkv.muxer(), "matroska");
        assert_eq!(Container::Webm.muxer(), "webm");
        assert_eq!(Container::Ts.muxer(), "mpegts");
    }

    #[test]
    fn faststart_only_for_mp4_and_mov() {
        for c in [Container::Mp4, Container::Mov] {
            assert!(c.output_args().iter().any(|a| a == "+faststart"), "{c:?}");
        }
        for c in [Container::Mkv, Container::Webm, Container::Ts] {
            assert!(
                !c.output_args().iter().any(|a| a == "-movflags"),
                "{c:?} 不能带 -movflags，matroska muxer 会报错"
            );
        }
    }

    #[test]
    fn webm_rejects_h264() {
        assert!(!Container::Webm.supports_codec("h264"));
        assert!(!Container::Webm.supports_codec("hevc"));
        assert!(Container::Webm.supports_codec("vp9"));
    }

    #[test]
    fn push_muxer_appends_f_and_args() {
        let mut a = Vec::new();
        push_muxer(&mut a, "x.mkv");
        assert!(a.windows(2).any(|w| w == ["-f", "matroska"]), "{a:?}");
        assert!(!a.iter().any(|x| x == "-movflags"), "{a:?}");
    }
}

/// Movie clock is explicit and follows output audio precision; does not change stream clocks.
pub(crate) fn push_movie_clock(args:&mut Vec<String>,out:&str,audio_rate:Option<u32>){if matches!(Container::from_path(out),Container::Mp4|Container::Mov){args.extend(["-movie_timescale".into(),audio_rate.filter(|r|*r>0).unwrap_or(1000).to_string()]);}}
