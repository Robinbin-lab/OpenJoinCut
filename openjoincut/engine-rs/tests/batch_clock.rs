//! Short real FFmpeg fixtures. Enable in an isolated APFS test directory.
#![cfg(unix)]
mod support;
use openjoincut_engine::{
    batch::{self, Input, Settings},
    CancelToken, Hardware,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

fn dir() -> PathBuf {
    let root = PathBuf::from(std::env::var_os("OPENJOINCUT_TEST_DIR").unwrap());
    support::require_apfs(&root).unwrap();
    let d = root.join(format!("clock-{}", openjoincut_engine::control::nonce()));
    fs::create_dir(&d).unwrap();
    d
}
fn fixture(d: &Path, name: &str, filter: &str) -> Input {
    let p = d.join(name);
    let mixed = filter.starts_with("settb=");
    let s = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-n",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            if mixed {
                "testsrc2=size=320x180:r=30000/1001:d=9"
            } else {
                "testsrc2=size=320x180:r=30000/1001:d=4"
            },
            "-f",
            "lavfi",
            "-i",
            if mixed {
                "sine=f=440:r=48000:d=10.01"
            } else {
                "sine=f=440:r=48000:d=4"
            },
            "-vf",
            filter,
            "-enc_time_base:v",
            "1:90000",
            "-fps_mode",
            "passthrough",
            "-c:v",
            "libx264",
            "-bf",
            if mixed { "0" } else { "3" },
            "-c:a",
            "aac",
        ])
        .arg(&p)
        .status()
        .unwrap();
    assert!(s.success());
    Input {
        path: p.to_string_lossy().into(),
        source: Default::default(),
    }
}
fn times(path: &str) -> Vec<i64> {
    let p = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "frame=pts_time",
            "-of",
            "csv=p=0",
            path,
        ])
        .output()
        .unwrap();
    assert!(p.status.success() && p.stderr.is_empty());
    let t: Vec<_> = String::from_utf8(p.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| (l.split(',').next().unwrap().parse::<f64>().unwrap() * 1e6).round() as i64)
        .collect();
    assert!(t.len() > 80 && t.windows(2).all(|p| p[0] < p[1]));
    t
}
fn run(d: &Path, ff: &str, inputs: &[Input]) -> Vec<batch::Job> {
    let s = Settings {
        preset: "custom".into(),
        codec: "hevc".into(),
        hw: "cpu".into(),
        quality: Some(17),
        audio_mode: "auto".into(),
        skip_target: false,
        folder: d.to_string_lossy().into(),
        ..Default::default()
    };
    let jobs = batch::plan("ffprobe", inputs, &s, "20261214_0100").unwrap();
    batch::validate_plan(&jobs).unwrap();
    batch::run(
        ff,
        inputs,
        &s,
        &Hardware::cpu(),
        jobs,
        &CancelToken::new(),
        |_| {},
    )
    .unwrap()
}
#[test]
fn software_passthrough_cfr_and_vfr_keep_decoded_pts() {
    let d = dir();
    let inputs = [
        fixture(&d, "cfr.mp4", "null"),
        fixture(&d, "vfr.mp4", "select='not(eq(mod(n,7),3))'"),
    ];
    let jobs = run(&d, "ffmpeg", &inputs);
    assert_eq!(jobs.len(), 2);
    for j in jobs {
        assert_eq!(j.status, "done", "{}", j.error);
        let a = times(&j.input);
        let b = times(&j.output);
        assert_eq!(a, b);
        if j.input.ends_with("vfr.mp4") {
            assert!(a.windows(2).any(|w| w[1] - w[0] > 60000));
        }
    }
}
#[test]
fn zero_exit_with_video_clock_correction_withholds_output() {
    let d = dir();
    let inputs = [fixture(&d, "clip.mp4", "null")];
    let wrapper = d.join("ffmpeg");
    fs::write(&wrapper,r#"#!/bin/sh
echo '[vost#0:0/libx265 @ 0x1] [warning] Non-monotonic DTS; previous: 1001, current: 1001; changing to 1002.' >&2
exec ffmpeg "$@"
"#).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    let probe = d.join("ffprobe");
    fs::write(&probe, "#!/bin/sh\nexec ffprobe \"$@\"\n").unwrap();
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o700)).unwrap();
    let j = run(&d, wrapper.to_str().unwrap(), &inputs).remove(0);
    let diag = j.diagnostics.as_ref().unwrap();
    assert_eq!(diag.process.exit_code, Some(0));
    assert!(diag.basic_checks_passed);
    assert_eq!(j.status, "review_required", "{}", j.error);
    assert!(j.error.contains("时间戳"));
    assert!(!Path::new(&j.output).exists() && Path::new(&j.retained_output).is_file());
    assert!(batch::retry_save_with("ffmpeg", j, &inputs).is_err());
}

#[test]
fn first_five_seconds_do_not_set_the_clock_for_the_rest_of_the_stream() {
    let d = dir();
    // Initial 23.976 cadence, then 29.97. Deliberately reproduce the low
    // nominal rate even though the subsequent pictures arrive more often.
    let input = fixture(
        &d,
        "mixed.mp4",
        "settb=1/90000,setpts='if(lt(N,120),round(N*3753.75),450450+(N-120)*3003)'",
    );
    let times_in = times(&input.path);
    assert_eq!(times_in.len(), 270);
    let step = |i: usize| times_in[i + 1] - times_in[i];
    assert!(step(0) > 41000 && step(240) < 34000);
    let j = run(&d, "ffmpeg", &[input]).remove(0);
    assert_eq!(j.status, "done", "{}", j.error);
    assert_eq!(times_in, times(&j.output));
    assert_eq!(j.diagnostics.unwrap().process.log.video_timestamp_lines, 0);
}
