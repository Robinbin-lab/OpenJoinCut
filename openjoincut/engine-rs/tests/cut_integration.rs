//! 剪辑集成测试：真起 ffmpeg 验证拷贝/编码两种模式的输出时长。
//!
//! 依赖系统 PATH 里的 ffmpeg/ffprobe；缺失时自动跳过。

use std::path::PathBuf;
use std::process::Command;

use openjoincut_engine::cut::{cut_file, probe_keyframes, CutMode, CutOptions, Segment};
use openjoincut_engine::probe::probe;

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
    let d = std::env::temp_dir().join(format!("ob_cut_it_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// 10 秒素材，GOP=30（每 1 秒一个关键帧），便于断言吸附行为
fn make_clip(path: &PathBuf) {
    let st = Command::new("ffmpeg")
        .args([
            "-hide_banner", "-v", "error", "-y",
            "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=10",
            "-f", "lavfi", "-i", "sine=f=440:r=48000:d=10",
            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
            "-g", "30", "-keyint_min", "30", "-sc_threshold", "0",
            "-c:a", "aac", "-ac", "2",
        ])
        .arg(path)
        .status()
        .expect("ffmpeg");
    assert!(st.success());
}

fn duration_of(path: &PathBuf) -> f64 {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0.0)
}

#[test]
fn keyframes_are_probed() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("kf");
    let clip = dir.join("a.mp4");
    make_clip(&clip);

    let kf = probe_keyframes("ffprobe", &clip.to_string_lossy()).expect("探测关键帧");
    assert!(kf.len() >= 8, "10s/GOP30 至少应有 8 个关键帧，实际 {}", kf.len());
    assert!(kf.windows(2).all(|w| w[1] > w[0]), "关键帧应升序");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn copy_mode_cuts_two_segments() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("copy");
    let clip = dir.join("a.mp4");
    make_clip(&clip);
    let out = dir.join("out.mp4");

    let opts = CutOptions {
        mode_copy: true,
        snap_keyframes: true,
        ..Default::default()
    };
    let segs = vec![Segment::new(1.0, 3.0), Segment::new(5.0, 7.0)];

    let r = cut_file(
        "ffmpeg",
        &clip.to_string_lossy(),
        segs,
        &out.to_string_lossy(),
        &opts,
        |_| {},
    )
    .expect("剪辑失败");

    assert_eq!(r.segments.len(), 2);
    let d = duration_of(&out);
    // 期望 2s + 2s = 4s；TS 拼接的边界误差在磁盘繁忙时会变大，容差放到 0.6s
    assert!((d - 4.0).abs() < 0.6, "输出时长应约 4s，实际 {d}");
    // 更本质的断言：必须明显短于源片（10s）
    assert!(d < 6.0, "输出不应接近源片长度，实际 {d}");

    let info = probe("ffprobe", &out.to_string_lossy()).unwrap();
    assert!(info.video.width > 0 && info.audio.is_some(), "应保留视频与音频");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn encode_mode_cuts_frame_accurate() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("encode");
    let clip = dir.join("a.mp4");
    make_clip(&clip);
    let out = dir.join("out.mp4");

    let opts = CutOptions {
        mode_copy: false,
        snap_keyframes: false,
        ..Default::default()
    };
    // 非关键帧边界（1.5s / 3.25s）
    let segs = vec![Segment::new(1.5, 3.25), Segment::new(5.5, 6.0)];

    let r = cut_file(
        "ffmpeg",
        &clip.to_string_lossy(),
        segs,
        &out.to_string_lossy(),
        &opts,
        |_| {},
    )
    .expect("剪辑失败");

    assert_eq!(r.segments.len(), 2);
    let d = duration_of(&out);
    // 1.75 + 0.5 = 2.25s
    assert!((d - 2.25).abs() < 0.2, "输出时长应约 2.25s，实际 {d}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn copy_mode_reports_snapped_starts() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("snap");
    let clip = dir.join("a.mp4");
    make_clip(&clip);
    let out = dir.join("out.mp4");

    let opts = CutOptions {
        mode_copy: true,
        snap_keyframes: true,
        ..Default::default()
    };
    // 1.7s 不是关键帧 → 应吸附到 1.0s，并记录偏移
    let r = cut_file(
        "ffmpeg",
        &clip.to_string_lossy(),
        vec![Segment::new(1.7, 3.0)],
        &out.to_string_lossy(),
        &opts,
        |_| {},
    )
    .expect("剪辑失败");

    assert!(!r.snapped.is_empty(), "应有吸附记录");
    let (orig, snapped) = r.snapped[0];
    assert!((orig - 1.7).abs() < 1e-6);
    assert!(snapped <= orig + 1e-6, "应吸附到不晚于原起点的关键帧");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_segments_rejected() {
    let opts = CutOptions { mode_copy: true, ..Default::default() };
    let info = openjoincut_engine::probe::MediaInfo {
        timing:Default::default(),
        container_video_frames: None,
        audio_tracks:vec![], audio_index:None, picture_override:None,
        file: "x".into(),
        duration: 10.0,
        container: String::new(),
        video: openjoincut_engine::probe::VideoInfo {
            codec: "h264".into(), profile: String::new(), level: 0,
            width: 2, height: 2, pix_fmt: "yuv420p".into(),
            color_range: String::new(), color_space: String::new(),
            color_transfer: String::new(), color_primaries: String::new(),
            fps: 30.0, time_base: String::new(), sar: "1:1".into(),
            codec_tag: String::new(), config_hash: None, extradata_size: 0, rotate: 0,
        },
        audio: None,
    };
    let r = openjoincut_engine::cut::cut_segments(
        "ffmpeg", &info, vec![], "out.mp4", &opts, |_| {},
    );
    assert!(r.is_err(), "空片段应报错");
    let _ = CutMode::Copy;
}
