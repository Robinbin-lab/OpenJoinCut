//! 输出容器集成测试：真起 ffmpeg，验证 MKV / MOV / MP4 都能正确出片。
//!
//! 依赖系统 PATH 里的 ffmpeg/ffprobe；缺失时自动跳过。

use std::path::PathBuf;
use std::process::Command;

use openjoincut_engine::container::Container;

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
    let d = std::env::temp_dir().join(format!("ob_ct_{}_{}", std::process::id(), tag));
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
    assert!(st.success(), "生成素材失败: {path:?}");
}

/// 用 concat demuxer + 容器参数做一次重封装，返回是否成功
fn remux_to(src: &PathBuf, dst: &PathBuf) -> bool {
    let list = dst.with_extension("txt");
    std::fs::write(&list, format!("file '{}'", src.to_string_lossy().replace('\\', "/"))).unwrap();

    let mut args: Vec<String> = vec![
        "-hide_banner".into(), "-y".into(), "-v".into(), "error".into(),
        "-f".into(), "concat".into(), "-safe".into(), "0".into(),
        "-i".into(), list.to_string_lossy().into_owned(),
        "-c".into(), "copy".into(),
    ];
    openjoincut_engine::container::push_muxer(&mut args, &dst.to_string_lossy());
    args.push(dst.to_string_lossy().into_owned());

    Command::new("ffmpeg")
        .args(&args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn probe_container(path: &PathBuf) -> String {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=format_name", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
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
fn mkv_output_is_valid() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("mkv");
    let src = dir.join("src.mp4");
    make_clip(&src, 3);

    let out = dir.join("out.mkv");
    assert_eq!(Container::from_path(&out.to_string_lossy()), Container::Mkv);
    assert!(remux_to(&src, &out), "MKV 重封装失败");

    // matroska 的 format_name 是 "matroska,webm"
    let fmt = probe_container(&out);
    assert!(fmt.contains("matroska"), "容器应是 matroska，实际 {fmt}");
    let d = duration_of(&out);
    assert!((d - 3.0).abs() < 0.3, "MKV 时长应约 3s，实际 {d}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mov_output_is_valid() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("mov");
    let src = dir.join("src.mp4");
    make_clip(&src, 3);

    let out = dir.join("out.mov");
    assert_eq!(Container::from_path(&out.to_string_lossy()), Container::Mov);
    assert!(remux_to(&src, &out), "MOV 重封装失败");

    let fmt = probe_container(&out);
    assert!(fmt.contains("mov"), "容器应是 mov，实际 {fmt}");
    let d = duration_of(&out);
    assert!((d - 3.0).abs() < 0.3, "MOV 时长应约 3s，实际 {d}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mp4_output_still_works() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("mp4");
    let src = dir.join("src.mp4");
    make_clip(&src, 2);

    let out = dir.join("out.mp4");
    assert!(remux_to(&src, &out), "MP4 重封装失败");
    let fmt = probe_container(&out);
    assert!(fmt.contains("mp4"), "容器应是 mp4，实际 {fmt}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 回归：给 matroska 传 `-movflags` 会直接失败。
/// 这里验证我们的容器参数确实避开了这个坑。
#[test]
fn mkv_does_not_get_movflags() {
    let mut args: Vec<String> = Vec::new();
    openjoincut_engine::container::push_muxer(&mut args, "x.mkv");
    assert!(!args.iter().any(|a| a == "-movflags"), "matroska 不能带 -movflags: {args:?}");
    assert!(args.windows(2).any(|w| w == ["-f", "matroska"]), "{args:?}");
}
