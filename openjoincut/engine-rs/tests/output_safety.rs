//! APFS-only regression for publication cleanup and the CLI's read-only check service.
mod support;
use openjoincut_engine::{
    batch::{self, Input, Settings},
    staging::{Execution, Task},
    CancelToken, Hardware,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
};
fn root(name: &str) -> PathBuf {
    let base = PathBuf::from(
        std::env::var_os("OPENJOINCUT_TEST_DIR").expect("explicit APFS test root is required"),
    );
    support::require_apfs(&base).expect("APFS test root required");
    let p = base.join(format!("{name}-{}", openjoincut_engine::control::nonce()));
    std::fs::create_dir(&p).unwrap();
    p
}
fn ff(a: &[&str]) {
    let o = Command::new("ffmpeg").args(a).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}
fn input(root: &Path) -> Input {
    let p = root.join("Source name.mp4");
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
        p.to_str().unwrap(),
    ]);
    Input {
        path: p.to_string_lossy().into_owned(),
        source: Default::default(),
    }
}
fn settings(root: &Path) -> Settings {
    Settings {
        preset: "custom".into(),
        codec: "h264".into(),
        hw: "cpu".into(),
        threads: Some(1),
        skip_target: false,
        folder: root.join("output").to_string_lossy().into_owned(),
        ..Default::default()
    }
}
fn snapshot(root: &Path) -> Vec<String> {
    fn walk(p: &Path, root: &Path, result: &mut Vec<String>) {
        let mut paths: Vec<_> = std::fs::read_dir(p)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        paths.sort();
        for f in paths {
            let m = std::fs::symlink_metadata(&f).unwrap();
            if m.file_type().is_symlink() {
                result.push(format!(
                    "{} link {}",
                    f.strip_prefix(root).unwrap().display(),
                    std::fs::read_link(&f).unwrap().display()
                ));
            } else if m.is_dir() {
                result.push(format!(
                    "{} dir {:?}",
                    f.strip_prefix(root).unwrap().display(),
                    m.modified().unwrap()
                ));
                walk(&f, root, result);
            } else {
                result.push(format!(
                    "{} {} {:?} {}",
                    f.strip_prefix(root).unwrap().display(),
                    m.len(),
                    m.modified().unwrap(),
                    openjoincut_engine::control::fingerprint(&std::fs::read(&f).unwrap())
                ));
            }
        }
    }
    let mut s = vec![];
    walk(root, root, &mut s);
    s
}
#[test]
#[cfg(unix)]
fn cli_check_service_is_read_only_and_never_invokes_an_encoder() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let r = root("read-only-check");
    let source = input(&r);
    let work = r.join("ssd");
    std::fs::create_dir(&work).unwrap();
    let counter = r.join("unexpected-ffmpeg-call");
    let wrapper = r.join("ffmpeg");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf called > '{}'\nexit 97\n",
            counter.to_string_lossy().replace('\'', "'\\''")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let real = String::from_utf8(
        Command::new("which")
            .arg("ffprobe")
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    symlink(real.trim(), r.join("ffprobe")).unwrap();
    let mut s = settings(&r);
    s.folder = r.join("absent/nested").to_string_lossy().into_owned();
    s.execution = Execution {
        mode: "ssd".into(),
        work_dir: work.to_string_lossy().into_owned(),
        verification: "sha256".into(),
    };
    let before = snapshot(&r);
    let rejected = batch::check_read_only(
        wrapper.to_str().unwrap(),
        std::slice::from_ref(&source),
        &s,
        "20261111_2000",
        None,
    ).unwrap_err();
    assert_eq!(rejected.kind, "PLAN_FAILED");
    assert!(rejected.message.contains("SSD 中转暂不提供"));
    assert_eq!(snapshot(&r), before);
    assert!(!counter.exists());

    s.execution = Execution::default();
    let report = batch::check_read_only(
        wrapper.to_str().unwrap(),
        &[source.clone()],
        &s,
        "20261111_2000",
        None,
    )
    .unwrap();
    assert_eq!(report["read_only"], true);
    assert_eq!(report["write_probe_performed"], false);
    assert_eq!(report["hardware_probe_performed"], false);
    assert_eq!(report["executed"], false);
    assert_eq!(snapshot(&r), before);
    assert!(!counter.exists());
    assert!(!r.join("absent").exists());
    assert_eq!(std::fs::read_dir(&work).unwrap().count(), 0);
    s.hw = "auto".into();
    let before = snapshot(&r);
    let report = batch::check_read_only(
        wrapper.to_str().unwrap(),
        &[source.clone()],
        &s,
        "20261111_2000",
        None,
    )
    .unwrap();
    assert_eq!(report["hardware_runtime_verified"], false);
    assert_eq!(snapshot(&r), before);
    assert!(!counter.exists());
    s.width = Some(641);
    s.height = Some(360);
    assert!(batch::check_read_only(
        wrapper.to_str().unwrap(),
        &[source.clone()],
        &s,
        "20261111_2000",
        None
    )
    .is_err());
    assert_eq!(snapshot(&r), before);
    s.width = None;
    s.height = None;
    let denied = r.join("denied");
    std::fs::create_dir(&denied).unwrap();
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o555)).unwrap();
    s.folder = denied.to_string_lossy().into_owned();
    let before = snapshot(&r);
    let result = batch::check_read_only(
        wrapper.to_str().unwrap(),
        &[source],
        &s,
        "20261111_2000",
        None,
    );
    assert_eq!(snapshot(&r), before);
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(result.is_err());
    std::fs::remove_dir_all(r).unwrap();
}
#[test]
fn direct_output_cleanup_failure_is_not_encode_failure_and_retry_does_not_encode() {
    let r = root("direct-cleanup");
    let source = input(&r);
    let s = settings(&r);
    let jobs = batch::plan("ffprobe", &[source.clone()], &s, "20261111_2001").unwrap();
    let mut user_file = None;
    let jobs = batch::run(
        "ffmpeg",
        &[source.clone()],
        &s,
        &Hardware::cpu(),
        jobs,
        &CancelToken::new(),
        |e| {
            if e.job.stage == "saving" && !e.job.retained_output.is_empty() {
                let f = Path::new(&e.job.retained_output)
                    .parent()
                    .unwrap()
                    .join("user-file.txt");
                std::fs::write(&f, b"not owned by the output layer").unwrap();
                user_file = Some(f);
            }
        },
    )
    .unwrap();
    let j = &jobs[0];
    assert_eq!(j.status, "cleanup_pending", "{j:?}");
    assert_eq!(j.progress, 100.);
    assert!(j.error.contains("待清理"));
    let bytes = std::fs::read(&j.output).unwrap();
    ff(&["-v", "error", "-xerror", "-i", &j.output, "-f", "null", "-"]);
    let user = user_file.unwrap();
    assert_eq!(
        std::fs::read(&user).unwrap(),
        b"not owned by the output layer"
    );
    std::fs::remove_file(&source.path).unwrap();
    let again = batch::retry_save_with("not-an-encoder", j.clone(), &[source.clone()]).unwrap();
    assert_eq!(again.status, "cleanup_pending");
    assert_eq!(std::fs::read(&j.output).unwrap(), bytes);
    std::fs::remove_file(user).unwrap();
    let done = batch::retry_save_with("not-an-encoder", again, &[source]).unwrap();
    assert_eq!(done.status, "done");
    assert!(done.retained_output.is_empty());
    assert_eq!(std::fs::read(&done.output).unwrap(), bytes);
    std::fs::remove_dir_all(r).unwrap();
}
#[test]
fn ssd_return_cleanup_failure_keeps_verified_success_and_retries_only_cleanup() {
    let r = root("ssd-return-cleanup");
    let source = input(&r);
    let work = r.join("ssd");
    std::fs::create_dir(&work).unwrap();
    let output = r.join("output/final.mp4");
    let execution = Execution {
        mode: "ssd".into(),
        work_dir: work.to_string_lossy().into_owned(),
        verification: "sha256".into(),
    };
    let mut task = Task::prepare(
        &execution,
        &[source.path.clone()],
        output.to_str().unwrap(),
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    let local = task.local_output(output.to_str().unwrap()).unwrap();
    ff(&[
        "-v",
        "error",
        "-i",
        &task.record.copies[0],
        "-c",
        "copy",
        &local,
    ]);
    task.ready(&[local], output.to_str().unwrap()).unwrap();
    let mut unknown = None;
    let outcome = task
        .publish("ffmpeg", &CancelToken::new(), |p| {
            if p.stage == "returning" {
                let record: serde_json::Value =
                    openjoincut_engine::control::read_json(Path::new(&p.recovery)).unwrap();
                let temporary = record["outputs"][0]["return_cleanup"][0].as_str().unwrap();
                let f = Path::new(temporary).parent().unwrap().join("user-file.txt");
                std::fs::write(&f, b"keep user file").unwrap();
                unknown = Some(f);
            }
        })
        .unwrap();
    assert!(outcome.cleanup_pending);
    assert!(task.record.outputs[0].verified);
    let bytes = std::fs::read(&outcome.outputs[0]).unwrap();
    ff(&[
        "-v",
        "error",
        "-xerror",
        "-i",
        &outcome.outputs[0],
        "-f",
        "null",
        "-",
    ]);
    drop(task);
    let unknown = unknown.unwrap();
    assert_eq!(std::fs::read(&unknown).unwrap(), b"keep user file");
    std::fs::remove_file(unknown).unwrap();
    std::fs::remove_file(source.path).unwrap();
    let done = openjoincut_engine::staging::retry(
        &outcome.recovery,
        "not-an-encoder",
        &CancelToken::new(),
        |_| {},
    )
    .unwrap();
    assert!(!done.cleanup_pending);
    assert_eq!(std::fs::read(&done.outputs[0]).unwrap(), bytes);
    std::fs::remove_dir_all(r).unwrap();
}
