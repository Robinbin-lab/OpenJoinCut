//! 变速集成测试：真起 ffmpeg，验证输出时长按倍率变化。

use std::path::PathBuf;
use std::process::Command;

use openjoincut_engine::command::EncodeOptions;
use openjoincut_engine::probe::probe;
use openjoincut_engine::split::{split_file, SplitBy, SplitOptions};
use openjoincut_engine::timeline::{render_timeline, TimelineItem, TimelineOptions};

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
    let d = std::env::temp_dir().join(format!("ob_spd_{}_{}", std::process::id(), tag));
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

fn audio_duration(path: &str) -> f64 {
    let out = Command::new("ffprobe")
        .args([
            "-v", "error", "-select_streams", "a:0",
            "-show_entries", "stream=duration", "-of", "csv=p=0",
        ])
        .arg(path)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0.0)
}

fn run_speed(tag: &str, speed: f64, expect: f64) {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir(tag);
    let src = dir.join("src.mp4");
    make_clip(&src, 4); // 4 秒
    let src_str = src.to_string_lossy().into_owned();
    let info = probe("ffprobe", &src_str).expect("probe");

    let mut infos = std::collections::HashMap::new();
    infos.insert(src_str.clone(), info.clone());

    let out = dir.join("out.mp4");
    let out_str = out.to_string_lossy().into_owned();
    let opts = TimelineOptions {
        encode: EncodeOptions { speed: Some(speed), ..Default::default() },
        force_encode: true,
        ..Default::default()
    };
    render_timeline(
        "ffmpeg",
        &[TimelineItem::new(&src_str, 0.0, info.duration)],
        &infos,
        &out_str,
        &opts,
        |_| {},
    )
    .expect("渲染失败");

    let d = duration_of(&out_str);
    assert!(
        (d - expect).abs() < 0.45,
        "速度 {speed}x 时输出应约 {expect}s，实际 {d}s"
    );
    // 音视频时长要匹配（atempo 生效）
    let a = audio_duration(&out_str);
    if a > 0.0 {
        assert!(
            (a - d).abs() < 0.5,
            "音视频时长应匹配：video={d} audio={a}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn speed_two_times_halves_duration() {
    run_speed("x2", 2.0, 2.0);
}

#[test]
fn speed_half_doubles_duration() {
    run_speed("x05", 0.5, 8.0);
}

#[test]
fn speed_four_times_quarters_duration() {
    // 需要 atempo 串联两级
    run_speed("x4", 4.0, 1.0);
}

#[test]
fn speed_one_keeps_duration() {
    run_speed("x1", 1.0, 4.0);
}

#[test]
fn split_with_speed_shortens_each_part() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("split_spd");
    let src = dir.join("src.mp4");
    make_clip(&src, 4);
    let src_str = src.to_string_lossy().into_owned();
    let info = probe("ffprobe", &src_str).expect("probe");

    let opts = SplitOptions {
        encode: EncodeOptions { speed: Some(2.0), ..Default::default() },
        force_encode: true,
        ..Default::default()
    };
    let r = split_file("ffmpeg", &src_str, &info, SplitBy::Count(2), "mp4", &opts, |_| {})
        .expect("分割失败");

    assert_eq!(r.outputs.len(), 2);
    for out in &r.outputs {
        let d = duration_of(out);
        // 4s 视频 2 倍速 = 2s，对半切每段 1s
        assert!((d - 1.0).abs() < 0.4, "每段应约 1s，实际 {d}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
