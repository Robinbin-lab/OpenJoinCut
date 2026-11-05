//! 截图：从视频里抽一帧存成图片。
//!
//! 用途和 Bandicut 的相机按钮一致 —— 预览到某一眼好的画面，直接存图。
//! 实现上走 `-ss` 精确定位 + 单帧输出，不整段解码。

use std::path::Path;

use crate::proc::command;
use crate::MergeError;

/// 支持的图片格式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
}

impl ImageFormat {
    pub fn from_path(path: &str) -> Self {
        match Path::new(path)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
            .as_str()
        {
            "jpg" | "jpeg" => ImageFormat::Jpeg,
            "webp" => ImageFormat::Webp,
            _ => ImageFormat::Png,
        }
    }

    pub fn extension(&self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
        }
    }

    /// ffmpeg 的编码器名
    pub fn encoder(&self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "mjpeg",
            ImageFormat::Webp => "libwebp",
        }
    }

    /// 质量参数（PNG 用 compression_level，其它用 qscale）
    fn quality_args(&self, quality: u32) -> Vec<String> {
        let q = quality.clamp(1, 100);
        match self {
            // PNG 无损，quality 映射成压缩级别（0-9，越大越小）
            ImageFormat::Png => {
                let level = ((100 - q) as f64 / 100.0 * 9.0).round().clamp(0.0, 9.0) as u32;
                vec!["-compression_level".into(), level.to_string()]
            }
            // mjpeg / webp 的 qscale 是 2(好)~31(差)
            ImageFormat::Jpeg => {
                let qs = (31.0 - (q as f64 / 100.0) * 29.0).clamp(2.0, 31.0);
                vec!["-q:v".into(), format!("{qs:.1}")]
            }
            ImageFormat::Webp => {
                vec!["-quality".into(), q.to_string()]
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct CaptureOptions {
    pub picture: crate::picture::Picture,
    /// 时间点（秒）
    pub time: f64,
    /// 质量 1-100
    pub quality: u32,
    /// 缩放宽度；None = 原始尺寸
    pub width: Option<u32>,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self { picture:Default::default(), time: 0.0, quality: 95, width: None }
    }
}

/// 构造抽帧命令（纯函数，便于单测）
pub fn build_capture(input: &str, out: &str, opts: &CaptureOptions) -> Vec<String> {
    let fmt = ImageFormat::from_path(out);
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-y".into(),
        "-v".into(),
        "error".into(),
    ];

    // 输入侧 -ss：快速定位到关键帧，再解码到精确位置
    if opts.time > 0.0 {
        args.extend(["-ss".into(), format!("{:.6}", opts.time)]);
    }
    args.extend(["-i".into(), input.into()]);

    // 只取一帧
    args.extend(["-frames:v".into(), "1".into()]);

    let mut filters=opts.picture.filters();
    if let Some(w) = opts.width.filter(|w| *w > 0) { filters.push(format!("scale={}:-2:flags=lanczos",w)); }
    if !filters.is_empty() { args.extend(["-vf".into(), filters.join(",")]); }

    args.extend(["-c:v".into(), fmt.encoder().into()]);
    args.extend(fmt.quality_args(opts.quality));
    // PNG 要显式指定 pix_fmt，避免 10bit 源出怪色
    if fmt == ImageFormat::Png {
        args.extend(["-pix_fmt".into(), "rgb24".into()]);
    }
    args.extend(["-f".into(), "image2".into()]);
    args.push(out.into());
    args
}

/// 抽一帧存成图片，返回文件字节数。
pub fn capture_frame(
    ffmpeg: &str,
    input: &str,
    out: &str,
    opts: &CaptureOptions,
) -> Result<u64, MergeError> {
    opts.picture.validate().map_err(MergeError::Io)?;
    crate::output::protect_inputs(out, [input])?;
    let args = build_capture(input, out, opts);
    let output = command(ffmpeg)
        .args(&args)
        .output()
        .map_err(|e| MergeError::Spawn(e.to_string()))?;

    if !output.status.success() {
        return Err(MergeError::Ffmpeg {
            stage: "capture".to_string(),
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }

    let bytes = std::fs::metadata(out).map(|m| m.len()).unwrap_or(0);
    if bytes == 0 {
        return Err(MergeError::Io(format!("截图未生成内容: {out}")));
    }
    Ok(bytes)
}

/// 生成默认输出文件名：`<源文件去扩展名>_<时间戳>.<ext>`
pub fn default_capture_path(input: &str, time: f64, ext: &str) -> String {
    let p = Path::new(input);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "frame".into());
    let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    // 00-00-05.250 → 便于排序
    let h = (time / 3600.0).floor() as u32;
    let m = ((time % 3600.0) / 60.0).floor() as u32;
    let s = time % 60.0;
    let tag = format!("{h:02}-{m:02}-{s:06.3}");
    dir.join(format!("{stem}_{tag}.{ext}"))
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_from_extension() {
        assert_eq!(ImageFormat::from_path("a.png"), ImageFormat::Png);
        assert_eq!(ImageFormat::from_path("a.JPG"), ImageFormat::Jpeg);
        assert_eq!(ImageFormat::from_path("a.jpeg"), ImageFormat::Jpeg);
        assert_eq!(ImageFormat::from_path("a.webp"), ImageFormat::Webp);
        assert_eq!(ImageFormat::from_path("a.unknown"), ImageFormat::Png);
        assert_eq!(ImageFormat::from_path("noext"), ImageFormat::Png);
    }

    #[test]
    fn capture_command_seeks_and_takes_one_frame() {
        let opts = CaptureOptions { time: 5.25, quality: 95, width: None, ..Default::default() };
        let args = build_capture("in.mp4", "out.png", &opts);
        assert!(args.windows(2).any(|w| w == ["-ss", "5.250000"]), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["-frames:v", "1"]), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["-c:v", "png"]), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["-pix_fmt", "rgb24"]), "{args:?}");
        assert_eq!(args.last().unwrap(), "out.png");
    }

    #[test]
    fn capture_no_seek_at_zero() {
        let opts = CaptureOptions { time: 0.0, ..Default::default() };
        let args = build_capture("in.mp4", "out.png", &opts);
        assert!(!args.iter().any(|a| a == "-ss"), "0 秒不应带 -ss: {args:?}");
    }

    #[test]
    fn capture_jpeg_uses_mjpeg() {
        let opts = CaptureOptions::default();
        let args = build_capture("in.mp4", "out.jpg", &opts);
        assert!(args.windows(2).any(|w| w == ["-c:v", "mjpeg"]), "{args:?}");
        assert!(!args.iter().any(|a| a == "-pix_fmt"), "jpeg 不需要指定 pix_fmt");
    }

    #[test]
    fn capture_webp_uses_libwebp() {
        let args = build_capture("in.mp4", "out.webp", &CaptureOptions::default());
        assert!(args.windows(2).any(|w| w == ["-c:v", "libwebp"]), "{args:?}");
    }

    #[test]
    fn capture_width_adds_scale() {
        let opts = CaptureOptions { width: Some(1280), ..Default::default() };
        let args = build_capture("in.mp4", "out.png", &opts);
        let vf = &args[args.iter().position(|a| a == "-vf").unwrap() + 1];
        assert!(vf.contains("scale=1280:-2"), "{vf}");
    }

    #[test]
    fn default_path_encodes_time() {
        let p = default_capture_path("C:/v/movie.mp4", 65.5, "png");
        assert!(p.ends_with("movie_00-01-05.500.png"), "{p}");
    }
}
