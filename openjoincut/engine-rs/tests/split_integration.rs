//! 分割模式集成测试：真起 ffmpeg，验证切出来的每个分段都正确。

use std::path::PathBuf;
use std::process::Command;

use openjoincut_engine::probe::probe;
use openjoincut_engine::split::{compute_parts, split_file, SplitBy, SplitOptions};

#[test]
fn split_respects_selected_output_directory_and_basename() {
    assert!(has_ffmpeg(), "ffmpeg is required for this integration test");
    let dir = workdir("output_location");
    let src = dir.join("source.mp4");
    make_clip(&src, 2);
    let destination = dir.join("selected output");
    std::fs::create_dir(&destination).unwrap();
    let base = destination.join("我的分割.mkv").to_string_lossy().into_owned();
    let input = src.to_string_lossy().into_owned();
    let info = probe("ffprobe", &input).unwrap();
    let opts = SplitOptions { force_encode: true, ..Default::default() };
    let result = openjoincut_engine::split::split_file_to(
        "ffmpeg", &input, &info, SplitBy::Count(2), "mkv", &opts, Some(&base), |_| {},
    ).unwrap();
    assert_eq!(result.outputs.len(), 2);
    for (i, out) in result.outputs.iter().enumerate() {
        assert_eq!(PathBuf::from(out), destination.join(format!("我的分割_part{:02}.mkv", i+1)));
        assert!((duration_of(out)-1.0).abs()<0.15);
    }
    assert!(!dir.join("source_part01.mkv").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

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
    let d = std::env::temp_dir().join(format!("ob_sp_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn make_clip(path: &PathBuf, dur: u32) {
    let st = Command::new("ffmpeg")
        .args([
            "-hide_banner", "-v", "error", "-y",
            "-f", "lavfi", "-i", &format!("testsrc2=s=320x240:r=30:d={dur}"),
            "-f", "lavfi", "-i", &format!("sine=f=440:r=48000:d={dur}"),
            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
            "-g", "30", "-keyint_min", "30", "-sc_threshold", "0",
            "-c:a", "aac", "-ac", "2",
        ])
        .arg(path)
        .status()
        .expect("ffmpeg");
    assert!(st.success());
}

fn duration_of(path: &str) -> f64 {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0.0)
}

#[test]
fn split_into_four_parts() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("four");
    let src = dir.join("clip.mp4");
    make_clip(&src, 8);

    let src_str = src.to_string_lossy().into_owned();
    let info = probe("ffprobe", &src_str).expect("probe");

    let opts = SplitOptions { force_encode: true, ..Default::default() };
    let r = split_file("ffmpeg", &src_str, &info, SplitBy::Count(4), "mp4", &opts, |_| {})
        .expect("分割失败");

    assert_eq!(r.outputs.len(), 4, "应产出 4 个文件");
    for (i, out) in r.outputs.iter().enumerate() {
        assert!(std::path::Path::new(out).exists(), "第 {i} 段不存在: {out}");
        let d = duration_of(out);
        assert!((d - 2.0).abs() < 0.4, "第 {i} 段应约 2s，实际 {d}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_by_duration_with_tail() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("dur");
    let src = dir.join("clip.mp4");
    make_clip(&src, 5);

    let src_str = src.to_string_lossy().into_owned();
    let info = probe("ffprobe", &src_str).expect("probe");

    // 5s 每 2s → 2 + 2 + 1
    let parts = compute_parts(info.duration, SplitBy::Duration(2.0), 0);
    assert_eq!(parts.len(), 3);

    let opts = SplitOptions { force_encode: true, ..Default::default() };
    let r = split_file("ffmpeg", &src_str, &info, SplitBy::Duration(2.0), "mp4", &opts, |_| {})
        .expect("分割失败");

    assert_eq!(r.outputs.len(), 3);
    let last = duration_of(r.outputs.last().unwrap());
    assert!((last - 1.0).abs() < 0.4, "最后一段应约 1s，实际 {last}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_to_mkv_container() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("mkv");
    let src = dir.join("clip.mp4");
    make_clip(&src, 4);

    let src_str = src.to_string_lossy().into_owned();
    let info = probe("ffprobe", &src_str).expect("probe");

    let opts = SplitOptions { force_encode: true, ..Default::default() };
    let r = split_file("ffmpeg", &src_str, &info, SplitBy::Count(2), "mkv", &opts, |_| {})
        .expect("分割失败");

    assert_eq!(r.outputs.len(), 2);
    for out in &r.outputs {
        assert!(out.ends_with(".mkv"), "扩展名应为 .mkv: {out}");
        let o = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "format=format_name", "-of", "csv=p=0"])
            .arg(out)
            .output()
            .expect("ffprobe");
        let fmt = String::from_utf8_lossy(&o.stdout).trim().to_string();
        assert!(fmt.contains("matroska"), "应为 matroska，实际 {fmt}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_progress_reaches_one() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("prog");
    let src = dir.join("clip.mp4");
    make_clip(&src, 3);
    let src_str = src.to_string_lossy().into_owned();
    let info = probe("ffprobe", &src_str).expect("probe");

    let mut last = 0.0f64;
    let opts = SplitOptions { force_encode: true, ..Default::default() };
    split_file("ffmpeg", &src_str, &info, SplitBy::Count(3), "mp4", &opts, |p| {
        assert!((0.0..=1.0).contains(&p), "进度越界: {p}");
        last = p;
    })
    .expect("分割失败");

    assert!((last - 1.0).abs() < 1e-9, "进度应到 1.0，实际 {last}");
    let _ = std::fs::remove_dir_all(&dir);
}
