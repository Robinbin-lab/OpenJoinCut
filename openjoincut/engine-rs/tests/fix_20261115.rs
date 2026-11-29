//! Controlled APFS regressions only. No real media or historical staging paths.
mod support;
use openjoincut_engine::{
    self as engine, batch, smart_merge, CancelToken, Hardware, MergeOptions, Mode,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};
fn root(tag: &str) -> PathBuf {
    let base =
        PathBuf::from(std::env::var_os("OPENJOINCUT_TEST_DIR").expect("explicit APFS test root"));
    support::require_apfs(&base).unwrap();
    let p = base.join(format!("fix-{tag}-{}", engine::control::nonce()));
    std::fs::create_dir(&p).unwrap();
    p
}
fn run(bin: &str, args: &[&str]) -> std::process::Output {
    let o = Command::new(bin).args(args).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o
}
fn json(args: &[&str]) -> serde_json::Value {
    serde_json::from_slice(&run("ffprobe", args).stdout).unwrap()
}
fn fixture(r: &Path, name: &str, repair: bool) -> String {
    let raw = r.join(format!("{name}-raw.mp4"));
    let meta = r.join(format!("{name}.txt"));
    let out = r.join(format!("{name}.mp4"));
    std::fs::write(&meta,format!(";FFMETADATA1\ntitle=Synthetic {name}\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=2000\ntitle={name} A\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=2000\nEND=4000\ntitle={name} B\n")).unwrap();
    run(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=30:duration=4",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=4",
            "-c:v",
            "libx264",
            "-g",
            "30",
            "-bf",
            "2",
            "-c:a",
            "aac",
            raw.to_str().unwrap(),
        ],
    );
    let mut args = vec![
        "-v",
        "error",
        "-i",
        raw.to_str().unwrap(),
        "-i",
        meta.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-map_chapters",
        "1",
        "-c",
        "copy",
    ];
    if repair {
        args.extend(["-bsf:v", "setts=pts=DTS"]);
    }
    args.push(out.to_str().unwrap());
    run("ffmpeg", &args);
    out.to_string_lossy().into_owned()
}
fn decode(p: &str) {
    let o = run(
        "ffmpeg",
        &[
            "-v", "error", "-xerror", "-i", p, "-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-",
        ],
    );
    assert!(!String::from_utf8_lossy(&o.stderr).contains("Referenced QT chapter"));
    let data = json(&[
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_frames",
        "-show_entries",
        "frame=best_effort_timestamp_time",
        "-of",
        "json",
        p,
    ]);
    let times = data["frames"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            f["best_effort_timestamp_time"]
                .as_str()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert!(!times.is_empty());
    assert!(times[0].abs() < 0.1);
    assert!(
        times.windows(2).all(|p| p[1] > p[0] && p[1] - p[0] < 0.1),
        "frame clock/join boundary discontinuity"
    );
    let info = json(&[
        "-v",
        "error",
        "-show_streams",
        "-show_format",
        "-of",
        "json",
        p,
    ]);
    let streams = info["streams"].as_array().unwrap();
    let v = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
    let a = streams.iter().find(|s| s["codec_type"] == "audio").unwrap();
    assert_eq!(v["width"], 160);
    assert_eq!(v["height"], 90);
    assert_eq!(v["r_frame_rate"], "30/1");
    assert_eq!(a["codec_name"], "aac");
    assert_eq!(a["sample_rate"], "48000");
    let duration = |s: &serde_json::Value| s["duration"].as_str().unwrap().parse::<f64>().unwrap();
    assert!((duration(v) - duration(a)).abs() < 0.1);
    assert!((duration(v) - times.last().unwrap() - 1. / 30.).abs() < 0.1);
}
#[test]
#[cfg(target_os = "macos")]
fn chapter_merge_encode_copy_and_repair_keep_all_titles_and_valid_references() {
    let r = root("chapters");
    for repair in [false, true] {
        let src = (0..3)
            .map(|i| fixture(&r, &format!("{repair}-{i}"), repair))
            .collect::<Vec<_>>();
        for mode in [Mode::Copy, Mode::Encode] {
            let out = r.join(format!("{repair}-{mode:?}.mp4"));
            let result = smart_merge(
                "ffmpeg",
                &src,
                out.to_str().unwrap(),
                &MergeOptions {
                    mode,
                    repair_bframes: repair,
                    hardware: Some(Hardware::cpu()),
                    encode: engine::command::EncodeOptions {
                        threads: Some(1),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                |_| {},
            )
            .unwrap();
            assert!(result.diagnostics.is_some());
            assert!(engine::chapters::invalid_references(out.to_str().unwrap())
                .unwrap()
                .is_empty());
            let o = run(
                "ffprobe",
                &[
                    "-v",
                    "error",
                    "-show_chapters",
                    "-show_streams",
                    "-of",
                    "json",
                    out.to_str().unwrap(),
                ],
            );
            assert!(!String::from_utf8_lossy(&o.stderr).contains("Referenced QT chapter"));
            let x: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
            let chapters = x["chapters"].as_array().unwrap();
            assert_eq!(chapters.len(), 6);
            for (n, c) in chapters.iter().enumerate() {
                assert_eq!(
                    c["tags"]["title"],
                    format!("{repair}-{} {}", n / 2, if n % 2 == 0 { "A" } else { "B" })
                );
                let start = c["start_time"].as_str().unwrap().parse::<f64>().unwrap();
                assert!((start - n as f64 * 2.).abs() < 0.08, "{c}");
            }
            decode(out.to_str().unwrap());
            let frames = json(&[
                "-v",
                "error",
                "-count_frames",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=nb_read_frames,duration",
                "-of",
                "json",
                out.to_str().unwrap(),
            ]);
            assert_eq!(frames["streams"][0]["nb_read_frames"], "360");
        }
        let resized = r.join(format!("{repair}-resized.mp4"));
        run(
            "ffmpeg",
            &[
                "-v",
                "error",
                "-i",
                &src[1],
                "-vf",
                "scale=176:96",
                "-c:v",
                "libx264",
                "-c:a",
                "copy",
                "-map_chapters",
                "0",
                resized.to_str().unwrap(),
            ],
        );
        let hybrid = vec![
            src[0].clone(),
            resized.to_string_lossy().into_owned(),
            src[2].clone(),
        ];
        let out = r.join(format!("{repair}-hybrid.mp4"));
        smart_merge(
            "ffmpeg",
            &hybrid,
            out.to_str().unwrap(),
            &MergeOptions {
                mode: Mode::Hybrid,
                repair_bframes: repair,
                hardware: Some(Hardware::cpu()),
                ..Default::default()
            },
            |_| {},
        )
        .unwrap();
        let data = json(&[
            "-v",
            "error",
            "-show_chapters",
            "-of",
            "json",
            out.to_str().unwrap(),
        ]);
        assert_eq!(data["chapters"].as_array().unwrap().len(), 6);
        assert!(engine::chapters::invalid_references(out.to_str().unwrap())
            .unwrap()
            .is_empty());
        decode(out.to_str().unwrap());
    }
    std::fs::remove_dir_all(r).unwrap();
}
fn corrupt_packet(path: &str, stream: &str) {
    let packets = json(&[
        "-v",
        "error",
        "-select_streams",
        stream,
        "-show_packets",
        "-show_entries",
        "packet=pos,size,pts_time",
        "-of",
        "json",
        path,
    ]);
    let packets = packets["packets"].as_array().unwrap();
    let packet = &packets[packets.len() * 3 / 4];
    let pos = packet["pos"].as_str().unwrap().parse::<usize>().unwrap();
    let size = packet["size"].as_str().unwrap().parse::<usize>().unwrap();
    let mut b = std::fs::read(path).unwrap();
    b[pos..pos + size].fill(0xff);
    std::fs::write(path, b).unwrap();
}
#[test]
#[cfg(target_os = "macos")]
fn audio_precheck_identifies_first_or_second_input_and_never_falls_back_to_silence() {
    let r = root("audio");
    let healthy = fixture(&r, "healthy", true);
    let bad = fixture(&r, "bad-audio", true);
    corrupt_packet(&bad, "a:0");
    let bad_video = fixture(&r, "bad-video", true);
    corrupt_packet(&bad_video, "v:0");
    for index in [0, 1] {
        for policy in [
            engine::RepairPolicy::Lossless,
            engine::RepairPolicy::Audio,
            engine::RepairPolicy::Full,
        ] {
            let mut inputs = vec![healthy.clone(), healthy.clone()];
            inputs[index] = bad.clone();
            let before = std::fs::read(&bad).unwrap();
            let out = r.join(format!("bad-{index}-{policy:?}.mp4"));
            let stages = Arc::new(Mutex::new(vec![]));
            let observed = stages.clone();
            let error = smart_merge(
                "ffmpeg",
                &inputs,
                out.to_str().unwrap(),
                &MergeOptions {
                    mode: Mode::Encode,
                    repair_bframes: true,
                    repair_policy: policy,
                    hardware: Some(Hardware::cpu()),
                    stage: Some(engine::StageCallback::new(move |s| {
                        observed.lock().unwrap().push(s)
                    })),
                    ..Default::default()
                },
                |_| {},
            )
            .unwrap_err();
            let f = error.input_failure().expect("structured audio failure");
            assert_eq!(f.input, bad);
            assert_eq!(f.stream_kind, "audio");
            assert_eq!(f.stream_index, Some(1));
            assert_eq!(f.stage, "audio_check");
            assert!(f.media_time_seconds.is_none());
            assert!(f.detail.contains("Error") || f.detail.contains("error"));
            assert!(!out.exists());
            assert!(!stages.lock().unwrap().contains(&"video_encode"));
            assert_eq!(std::fs::read(&bad).unwrap(), before);
        }
    }
    let out = r.join("healthy-joined.mp4");
    smart_merge(
        "ffmpeg",
        &[healthy.clone(), healthy],
        out.to_str().unwrap(),
        &MergeOptions {
            mode: Mode::Copy,
            repair_bframes: true,
            hardware: Some(Hardware::cpu()),
            ..Default::default()
        },
        |_| {},
    )
    .unwrap();
    decode(out.to_str().unwrap());
    let error = smart_merge(
        "ffmpeg",
        &[bad_video],
        r.join("bad-video-out.mp4").to_str().unwrap(),
        &MergeOptions {
            mode: Mode::Encode,
            repair_bframes: true,
            hardware: Some(Hardware::cpu()),
            ..Default::default()
        },
        |_| {},
    )
    .unwrap_err();
    assert!(
        error.input_failure().is_none(),
        "video damage must not be labeled as an audio failure"
    );
    std::fs::remove_dir_all(r).unwrap();
}
#[test]
#[cfg(target_os = "macos")]
fn queue_reclaims_registered_media_around_dsstore_and_recovers_cleanup_without_encoding() {
    let r = root("queue-cleanup");
    let src = fixture(&r, "flattened", true);
    let before = std::fs::read(&src).unwrap();
    let inputs = vec![
        batch::Input {
            path: src.clone(),
            source: Default::default()
        };
        3
    ];
    let s = batch::Settings {
        preset: "custom".into(),
        codec: "h264".into(),
        hw: "cpu".into(),
        threads: Some(1),
        skip_target: false,
        folder: r.join("out").to_string_lossy().into_owned(),
        ..Default::default()
    };
    let jobs = batch::plan("ffprobe", &inputs, &s, "20261115_1000").unwrap();
    let done = batch::run(
        "ffmpeg",
        &inputs,
        &s,
        &Hardware::cpu(),
        jobs,
        &CancelToken::new(),
        |e| {
            if e.job.stage == "saving" && e.job.index != 1 {
                let folder = Path::new(&e.job.retained_output).parent().unwrap();
                std::fs::write(folder.join(".DS_Store"), b"controlled test metadata").unwrap();
            }
        },
    )
    .unwrap();
    for job in done {
        if job.index == 1 {
            assert_eq!(job.status, "done");
            decode(&job.output);
            continue;
        }
        assert_eq!(job.status, "cleanup_pending", "{}", job.error);
        assert!(job.diagnostics.as_ref().unwrap().basic_checks_passed);
        assert_eq!(job.diagnostics.as_ref().unwrap().save_result, "saved");
        let folder = Path::new(&job.retained_output).parent().unwrap();
        assert!(!folder.join("timing.mov").exists());
        assert!(folder.join("completed.json").exists());
        assert!(folder.join("cleanup.json").exists());
        let bytes = std::fs::read(&job.output).unwrap();
        decode(&job.output);
        let restored: batch::Job =
            serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
        let pending = batch::retry_save_with("__must_not_encode__", restored, &inputs).unwrap();
        assert_eq!(pending.status, "cleanup_pending");
        assert_eq!(std::fs::read(&pending.output).unwrap(), bytes);
        std::fs::remove_file(folder.join(".DS_Store")).unwrap();
        let done = batch::retry_save_with("__must_not_encode__", pending, &inputs).unwrap();
        assert_eq!(done.status, "done");
        assert_eq!(std::fs::read(&done.output).unwrap(), bytes);
        assert!(!folder.exists());
        let repeated = batch::retry_save_with("__must_not_encode__", done, &inputs).unwrap();
        assert_eq!(repeated.status, "done");
    }
    assert_eq!(std::fs::read(src).unwrap(), before);
    std::fs::remove_dir_all(r).unwrap();
}
