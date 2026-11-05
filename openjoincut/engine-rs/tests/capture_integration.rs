//! 截图集成测试：真起 ffmpeg，验证抽出来的图片有效。

use std::path::PathBuf;
use std::process::Command;

use openjoincut_engine::capture::{
    capture_frame, default_capture_path, CaptureOptions,
};

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn workdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ob_cap_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn make_clip(path: &PathBuf, dur: u32) {
    let st = Command::new("ffmpeg")
        .args([
            "-hide_banner", "-v", "error", "-y",
            "-f", "lavfi", "-i", &format!("testsrc2=s=640x360:r=30:d={dur}"),
            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
        ])
        .arg(path)
        .status()
        .expect("ffmpeg");
    assert!(st.success());
}

/// 读图片尺寸（用 ffprobe，避免引入 image 依赖）
fn image_size(path: &str) -> (u32, u32) {
    let out = Command::new("ffprobe")
        .args([
            "-v", "error", "-select_streams", "v:0",
            "-show_entries", "stream=width,height", "-of", "csv=p=0",
        ])
        .arg(path)
        .output()
        .expect("ffprobe");
    let s = String::from_utf8_lossy(&out.stdout);
    let mut it = s.trim().split(',');
    let w = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let h = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    (w, h)
}

#[test]
fn captures_png_at_original_size() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("png");
    let src = dir.join("clip.mp4");
    make_clip(&src, 3);
    let out = dir.join("shot.png");

    let bytes = capture_frame(
        "ffmpeg",
        &src.to_string_lossy(),
        &out.to_string_lossy(),
        &CaptureOptions { time: 1.5, ..Default::default() },
    )
    .expect("截图失败");

    assert!(bytes > 1000, "PNG 应有一定大小，实际 {bytes}");
    assert_eq!(image_size(&out.to_string_lossy()), (640, 360));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn captures_jpeg_with_scale() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("jpg");
    let src = dir.join("clip.mp4");
    make_clip(&src, 3);
    let out = dir.join("shot.jpg");

    capture_frame(
        "ffmpeg",
        &src.to_string_lossy(),
        &out.to_string_lossy(),
        &CaptureOptions { time: 0.5, quality: 90, width: Some(320), ..Default::default() },
    )
    .expect("截图失败");

    assert_eq!(image_size(&out.to_string_lossy()), (320, 180));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn captures_at_zero_second() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("zero");
    let src = dir.join("clip.mp4");
    make_clip(&src, 2);
    let out = dir.join("shot.png");
    let bytes = capture_frame(
        "ffmpeg",
        &src.to_string_lossy(),
        &out.to_string_lossy(),
        &CaptureOptions::default(),
    )
    .expect("第 0 帧截图失败");
    assert!(bytes > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_input_reports_error() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("bad");
    let r = capture_frame(
        "ffmpeg",
        &dir.join("nope.mp4").to_string_lossy(),
        &dir.join("o.png").to_string_lossy(),
        &CaptureOptions::default(),
    );
    assert!(r.is_err(), "不存在的输入应报错");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn default_path_is_sibling_of_source() {
    let p = default_capture_path("C:/videos/movie.mp4", 12.5, "png");
    assert!(p.contains("movie_00-00-12.500.png"), "{p}");
    assert!(p.replace('\\', "/").starts_with("C:/videos/"), "{p}");
}
