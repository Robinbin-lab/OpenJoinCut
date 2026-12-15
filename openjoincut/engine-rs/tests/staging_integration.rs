mod support;
use openjoincut_engine::{
    batch::{self, Input, Settings},
    probe::{self},
    render_timeline, smart_merge,
    split::split_file_to,
    staging::{self, Execution, Task},
    CancelToken, Hardware, MergeOptions, Mode, SplitBy, SplitOptions, TimelineItem,
    TimelineOptions,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
};
struct Fixture {
    root: PathBuf,
    work: PathBuf,
    input: String,
    output: PathBuf,
}
fn cleanup_fixture(f: Fixture) {
    for directory in [&f.root, &f.work] {
        support::require_apfs(directory)
            .expect("test cleanup is APFS-only");
        std::fs::remove_dir_all(directory).unwrap();
    }
}

fn ff(args: &[&str]) {
    let r = Command::new("ffmpeg").args(args).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}
fn fixture(name: &str) -> Fixture {
    let base = std::env::var_os("OPENJOINCUT_TEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let a = std::env::var_os("OPENJOINCUT_SSD_TEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    support::require_apfs(&base)
        .expect("test input/output root is APFS-only");
    support::require_apfs(&a)
        .expect("test work root is APFS-only");
    let id = format!(
        "{name}-{}-{}",
        std::process::id(),
        openjoincut_engine::control::nonce()
    );
    let root = base.join(&id);
    let work = a.join(format!("{id}-ssd"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("user-sentinel.txt"), b"keep user files").unwrap();
    let input = root.join("Original name.mp4");
    ff(&[
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=s=160x90:r=30:d=2",
        "-f",
        "lavfi",
        "-i",
        "sine=f=440:r=48000:d=2",
        "-c:v",
        "libx264",
        "-bf",
        "2",
        "-c:a",
        "aac",
        "-shortest",
        input.to_str().unwrap(),
    ]);
    let output = root.join("outputs");
    std::fs::create_dir(&output).unwrap();
    Fixture {
        root,
        work,
        input: input.to_string_lossy().into_owned(),
        output,
    }
}
fn exec(f: &Fixture) -> Execution {
    Execution {
        mode: "ssd".into(),
        work_dir: f.work.to_string_lossy().into_owned(),
        verification: "sha256".into(),
    }
}
fn decode(p: &str) {
    ff(&["-v", "error", "-xerror", "-i", p, "-f", "null", "-"]);
}
fn ready(f: &Fixture) -> Task {
    let dest = f.output.join("Original name_H265_20261111_1600.mp4");
    let mut t = Task::prepare(
        &exec(f),
        &[f.input.clone()],
        dest.to_str().unwrap(),
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    let local = t.local_output(dest.to_str().unwrap()).unwrap();
    ff(&[
        "-v",
        "error",
        "-i",
        &t.record.copies[0],
        "-c",
        "copy",
        &local,
    ]);
    t.ready(&[local], dest.to_str().unwrap()).unwrap();
    t
}
#[test]
fn batch_preserves_direct_output_and_rejects_new_staged_requests() {
    let f = fixture("batch-transfer");
    let bytes = std::fs::read(&f.input).unwrap();
    let inputs = vec![Input {
        path: f.input.clone(),
        source: Default::default(),
    }];
    let direct = Settings {
        preset: "custom".into(),
        codec: "h264".into(),
        hw: "cpu".into(),
        threads: Some(1),
        skip_target: false,
        folder: f.output.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let jobs = batch::plan("ffprobe", &inputs, &direct, "20261111_1600").unwrap();
    let results = batch::run(
        "ffmpeg",
        &inputs,
        &direct,
        &Hardware::cpu(),
        jobs,
        &CancelToken::new(),
        |_| {},
    ).unwrap();
    let j = &results[0];
    assert_eq!(j.status, "done", "{results:?}");
    assert!(j.output.contains("Original name_H264_20261111_1600"));
    decode(&j.output);
    let encoded = std::fs::read(&j.output).unwrap();
    let withdrawn = Settings { execution: exec(&f), ..direct };
    let err = batch::plan("ffprobe", &inputs, &withdrawn, "20261111_1600").unwrap_err();
    assert!(err.contains("SSD 中转暂不提供"), "{err}");
    assert_eq!(std::fs::read_dir(&f.output).unwrap().count(), 1);
    assert_eq!(std::fs::read(&j.output).unwrap(), encoded);
    assert_eq!(std::fs::read(&f.input).unwrap(), bytes);
    assert_eq!(std::fs::read_dir(&f.work).unwrap().count(), 1);
    assert_eq!(std::fs::read(f.work.join("user-sentinel.txt")).unwrap(), b"keep user files");
    cleanup_fixture(f);
}
#[test]
fn merge_cut_and_split_use_ssd_without_changing_modes() {
    let f = fixture("all-staged-modes");
    for mode in [Mode::Copy, Mode::Auto, Mode::Encode] {
        let dest = f.output.join(format!("merge-{mode:?}.mp4"));
        let mut t = Task::prepare(
            &exec(&f),
            &[f.input.clone(), f.input.clone()],
            dest.to_str().unwrap(),
            &CancelToken::new(),
            |_| {},
        )
        .unwrap();
        let out = t.local_output(dest.to_str().unwrap()).unwrap();
        let opts = MergeOptions {
            mode,
            hardware: Some(Hardware::cpu()),
            work_dir: Some(t.record.root.clone().into()),
            ..Default::default()
        };
        let r = smart_merge("ffmpeg", &t.record.copies, &out, &opts, |_| {}).unwrap();
        if mode == Mode::Copy {
            assert_eq!(r.strategy, openjoincut_engine::Strategy::CopyConcat)
        }
        t.ready(&[r.output], dest.to_str().unwrap()).unwrap();
        let done = t.publish("ffmpeg", &CancelToken::new(), |_| {}).unwrap();
        assert!(!done.cleanup_pending);
        decode(&done.outputs[0]);
    }
    for force in [false, true] {
        let dest = f.output.join(format!("cut-{force}.mp4"));
        let mut t = Task::prepare(
            &exec(&f),
            &[f.input.clone()],
            dest.to_str().unwrap(),
            &CancelToken::new(),
            |_| {},
        )
        .unwrap();
        let file = t.record.copies[0].clone();
        let info = probe::probe("ffprobe", &file).unwrap();
        let infos = HashMap::from([(file.clone(), info)]);
        let local = t.local_output(dest.to_str().unwrap()).unwrap();
        let r = render_timeline(
            "ffmpeg",
            &[TimelineItem::new(file, 0., 1.)],
            &infos,
            &local,
            &TimelineOptions {
                force_encode: force,
                snap_keyframes: true,
                work_dir: Some(t.record.root.clone().into()),
                ..Default::default()
            },
            |_| {},
        )
        .unwrap();
        t.ready(&[r.output], dest.to_str().unwrap()).unwrap();
        let r = t.publish("ffmpeg", &CancelToken::new(), |_| {}).unwrap();
        decode(&r.outputs[0]);
    }
    let dest = f.output.join("split.mp4");
    let mut t = Task::prepare(
        &exec(&f),
        &[f.input.clone()],
        dest.to_str().unwrap(),
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    let file = t.record.copies[0].clone();
    let info = probe::probe("ffprobe", &file).unwrap();
    let local = t.local_output(dest.to_str().unwrap()).unwrap();
    let r = split_file_to(
        "ffmpeg",
        &file,
        &info,
        SplitBy::Count(2),
        "mp4",
        &SplitOptions {
            force_encode: true,
            work_dir: Some(t.record.root.clone().into()),
            ..Default::default()
        },
        Some(&local),
        |_| {},
    )
    .unwrap();
    t.ready(&r.outputs, dest.to_str().unwrap()).unwrap();
    let done = t.publish("ffmpeg", &CancelToken::new(), |_| {}).unwrap();
    assert_eq!(done.outputs.len(), 2);
    for p in done.outputs {
        decode(&p)
    }
    assert_eq!(std::fs::read_dir(&f.work).unwrap().count(), 1);
    cleanup_fixture(f);
}
#[test]
fn return_failure_retains_complete_media_and_retry_does_not_require_source() {
    let f = fixture("return-failure");
    let mut t = ready(&f);
    let record = t.record_path();
    let local = t.record.outputs[0].local.clone();
    let bytes = std::fs::read(&local).unwrap();
    std::fs::remove_dir(&f.output).unwrap();
    std::fs::write(&f.output, b"block return path").unwrap();
    assert!(t.publish("ffmpeg", &CancelToken::new(), |_| {}).is_err());
    drop(t);
    assert!(Path::new(&local).exists());
    std::fs::remove_file(&f.input).unwrap();
    std::fs::remove_file(&f.output).unwrap();
    std::fs::create_dir(&f.output).unwrap();
    let done = staging::retry(&record, "ffmpeg", &CancelToken::new(), |_| {}).unwrap();
    assert!(!done.cleanup_pending);
    assert_eq!(std::fs::read(&done.outputs[0]).unwrap(), bytes);
    decode(&done.outputs[0]);
    assert!(!Path::new(&record).exists());
    cleanup_fixture(f);
}
#[test]
fn cancel_copy_and_return_are_distinct_and_do_not_delete_user_files() {
    let f = fixture("cancel-transfer");
    let token = CancelToken::new();
    let mut interrupted = String::new();
    let result = Task::prepare(
        &exec(&f),
        &[f.input.clone()],
        f.output.join("cancel.mp4").to_str().unwrap(),
        &token,
        |p| {
            if p.stage == "copying" {
                interrupted = p.recovery;
                token.cancel()
            }
        },
    );
    assert!(matches!(
        result,
        Err(openjoincut_engine::MergeError::Cancelled)
    ));
    // Scope exit must leave an identifiable record for explicit cleanup.
    assert!(Path::new(&interrupted).is_file());
    assert!(!staging::is_ready(&interrupted));
    assert!(!f.output.join("cancel.mp4").exists());
    let mut partial = Task::resume(&interrupted).unwrap();
    assert_eq!(partial.record.phase, "copying");
    partial.cleanup().unwrap();
    assert!(!Path::new(&interrupted).exists());
    assert_eq!(std::fs::read_dir(&f.work).unwrap().count(), 1);
    let mut t = ready(&f);
    let record = t.record_path();
    let token = CancelToken::new();
    assert!(t
        .publish("ffmpeg", &token, |p| if p.stage == "returning" {
            token.cancel()
        })
        .is_err());
    drop(t);
    assert!(staging::is_ready(&record));
    let r = staging::retry(&record, "ffmpeg", &CancelToken::new(), |_| {}).unwrap();
    decode(&r.outputs[0]);
    assert_eq!(
        std::fs::read(f.work.join("user-sentinel.txt")).unwrap(),
        b"keep user files"
    );
    cleanup_fixture(f);
}
#[test]
fn cleanup_failure_keeps_final_success_and_never_deletes_unlisted_files() {
    let f = fixture("cleanup-scope");
    let mut t = ready(&f);
    let unknown = Path::new(&t.record.root).join("user-added.txt");
    std::fs::write(&unknown, b"not ours").unwrap();
    let r = t.publish("ffmpeg", &CancelToken::new(), |_| {}).unwrap();
    assert!(r.cleanup_pending);
    decode(&r.outputs[0]);
    let bytes = std::fs::read(&r.outputs[0]).unwrap();
    assert_eq!(std::fs::read(&unknown).unwrap(), b"not ours");
    drop(t);
    std::fs::remove_file(unknown).unwrap();
    let done = staging::retry(&r.recovery, "ffmpeg", &CancelToken::new(), |_| {}).unwrap();
    assert!(!done.cleanup_pending);
    assert_eq!(std::fs::read(&done.outputs[0]).unwrap(), bytes);
    cleanup_fixture(f);
}
#[test]
fn preflight_space_and_directory_relationships_fail_before_copy() {
    let f = fixture("staging-preflight");
    let e = exec(&f);
    assert!(staging::budget(
        &e,
        &[f.input.clone()],
        &[f.output.join("ok.mp4").to_string_lossy().into_owned()],
        Some(u64::MAX),
        false
    )
    .unwrap_err()
    .contains("空间不足"));
    assert!(staging::budget(
        &e,
        &[f.input.clone()],
        &[f.work
            .join(".openjoincut-stage_other/bad.mp4")
            .to_string_lossy()
            .into_owned()],
        None,
        false
    )
    .is_err());
    assert_eq!(std::fs::read_dir(&f.work).unwrap().count(), 1);
    cleanup_fixture(f);
}
#[test]
fn forged_cleanup_manifest_and_source_symlinks_cannot_escape_ownership() {
    let f = fixture("manifest-guard");
    let mut t = ready(&f);
    assert!(t.local_output("/unused/task.json").is_err());
    let record = t.record_path();
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
    data["owned"]
        .as_array_mut()
        .unwrap()
        .push("../user-sentinel.txt".into());
    std::fs::write(&record, serde_json::to_vec(&data).unwrap()).unwrap();
    assert!(Task::resume(&record).is_err());
    assert!(t.cleanup().is_err());
    assert_eq!(
        std::fs::read(f.work.join("user-sentinel.txt")).unwrap(),
        b"keep user files"
    );
    cleanup_fixture(f);
}
#[test]
fn legacy_decode_selection_is_migrated_without_a_decoder_pass() {
    let f = fixture("decode-verification");
    let mut t = ready(&f);
    t.record.verification = "sha256".into();
    let mut stages = Vec::new();
    let r = t
        .publish("ffmpeg", &CancelToken::new(), |p| stages.push(p.stage))
        .unwrap();
    assert!(!stages.contains(&"decode_verify".into()));
    assert!(r.timings_ms.contains_key("copying"));
    assert!(r.timings_ms.contains_key("processing"));
    assert!(r.timings_ms.contains_key("returning"));
    assert!(r.timings_ms.contains_key("verifying"));
    cleanup_fixture(f);
}
