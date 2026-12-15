//! Opt-in APFS synthetic fixtures. No access to user media or GUI configuration.
mod support;
use openjoincut_engine::{
    batch::{self, Input, Settings},
    probe, CancelToken, Hardware,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

fn ff(args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-n"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}
fn file(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn x265_keeps_native_depth_and_full_levels_in_one_queue() {
    let root =
        PathBuf::from(std::env::var_os("OPENJOINCUT_TEST_DIR").expect("isolated APFS test root"));
    support::require_apfs(&root).unwrap();
    let dir = root.join(format!(
        "transcode-signal-{}",
        openjoincut_engine::control::nonce()
    ));
    std::fs::create_dir(&dir).unwrap();
    let ten = dir.join("ten.mp4");
    let full = dir.join("full.mp4");
    ff(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:r=30:d=1,format=yuv420p10le",
        "-c:v",
        "libx264",
        "-profile:v",
        "high10",
        file(&ten),
    ]);
    // Interior samples from two constant planes detect range compression even if tags are correct.
    ff(&["-f","lavfi","-i","nullsrc=s=320x180:r=30:d=1,geq=lum='if(lt(X,160),5,250)':cb=128:cr=128,setparams=range=full","-c:v","libx264","-color_range","pc","-crf","0",file(&full)]);
    let inputs: Vec<_> = [&ten, &full]
        .into_iter()
        .map(|p| Input {
            path: file(p).to_owned(),
            source: Default::default(),
        })
        .collect();
    let settings = Settings {
        preset: "x265-medium".into(),
        hw: "cpu".into(),
        skip_target: false,
        ..Default::default()
    };
    let jobs = batch::plan("ffprobe", &inputs, &settings, "20261213_1200").unwrap();
    batch::validate_plan(&jobs).unwrap();
    let results = batch::run(
        "ffmpeg",
        &inputs,
        &settings,
        &Hardware::cpu(),
        jobs,
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    assert!(results.iter().all(|j| j.status == "done"), "{results:?}");
    let out = probe::probe("ffprobe", &results[0].output).unwrap();
    assert_eq!(out.video.pix_fmt, "yuv420p10le");
    assert_eq!(out.video.profile, "Main 10");
    let out = probe::probe("ffprobe", &results[1].output).unwrap();
    assert_eq!(out.video.color_range, "pc");
    for path in [file(&full), results[1].output.as_str()] {
        let raw = ff(&[
            "-xerror",
            "-i",
            path,
            "-vf",
            "extractplanes=y",
            "-f",
            "rawvideo",
            "-",
        ]);
        assert_eq!(raw.len(), 30 * 320 * 180);
        for frame in raw.chunks_exact(320 * 180) {
            assert!(
                frame[90 * 320 + 80].abs_diff(5) <= 3 && frame[90 * 320 + 240].abs_diff(250) <= 3
            );
        }
    }
    for j in results {
        std::fs::remove_file(j.output).unwrap();
    }
    for p in [ten, full] {
        std::fs::remove_file(p).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}
