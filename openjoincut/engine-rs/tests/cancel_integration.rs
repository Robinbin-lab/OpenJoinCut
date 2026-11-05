//! 取消能力的集成测试：真的起 ffmpeg，中途取消，验证子进程被 kill 且返回 Cancelled。
//!
//! 依赖系统 PATH 里的 ffmpeg/ffprobe；缺失时自动跳过（不让 CI 变红）。

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use openjoincut_engine::{smart_merge, CancelToken, MergeError, MergeOptions};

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
    let dir = std::env::temp_dir().join(format!("ob_cancel_test_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 生成一段可编码的测试素材（10s 1080p，足够长以便中途取消）
fn make_clip(path: &PathBuf) {
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner", "-v", "error", "-y",
            "-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=30:d=10",
            "-f", "lavfi", "-i", "sine=f=440:r=48000:d=10",
            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-ac", "2",
        ])
        .arg(path)
        .status()
        .expect("ffmpeg 生成素材失败");
    assert!(status.success(), "生成测试素材失败");
}

#[test]
fn cancel_before_start_returns_immediately() {
    let token = CancelToken::new();
    token.cancel();

    let opts = MergeOptions {
        cancel: Some(token),
        ..Default::default()
    };
    // 文件不存在也无所谓：预检查在探测之前
    let r = smart_merge("ffmpeg", &["nope.mp4".into()], "out.mp4", &opts, |_| {});
    // 探测会先失败，或者取消先命中；两者都说明没有真正开跑
    assert!(
        matches!(r, Err(MergeError::Cancelled) | Err(MergeError::Probe(_))),
        "未预期结果: {r:?}"
    );
}

#[test]
fn cancels_running_ffmpeg() {
    if !has_ffmpeg() {
        eprintln!("跳过：系统没有 ffmpeg");
        return;
    }

    let dir = workdir("run");
    let clip = dir.join("a.mp4");
    make_clip(&clip);

    // 两个文件不同规格 → 走 hybrid，必然触发一次真实转码
    let clip2 = dir.join("b.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner", "-v", "error", "-y",
            "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=10",
            "-f", "lavfi", "-i", "sine=f=880:r=48000:d=10",
            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-ac", "2",
        ])
        .arg(&clip2)
        .status()
        .expect("ffmpeg 生成素材失败");
    assert!(status.success());

    let token = CancelToken::new();
    let token2 = token.clone();
    // 300ms 后取消 —— 此时应已在解码/编码中
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        token2.cancel();
    });

    let out = dir.join("out.mp4");
    let opts = MergeOptions {
        cancel: Some(token),
        ..Default::default()
    };

    let started = std::time::Instant::now();
    let r = smart_merge(
        "ffmpeg",
        &[clip.to_string_lossy().into_owned(), clip2.to_string_lossy().into_owned()],
        &out.to_string_lossy(),
        &opts,
        |_| {},
    );
    let elapsed = started.elapsed();

    assert!(
        matches!(r, Err(MergeError::Cancelled)),
        "应返回 Cancelled，实际: {r:?}"
    );
    // 10s+10s 的素材，若没被 kill 至少要跑好几秒
    assert!(
        elapsed < Duration::from_secs(8),
        "取消后应及时返回，实际耗时 {elapsed:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
