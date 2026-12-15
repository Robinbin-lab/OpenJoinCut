//! Fault injection only modifies this test's newly generated staged output.
mod support;
#[cfg(unix)]
#[test]
fn known_dangling_chapter_reference_is_remuxed_without_changing_packet_clocks_or_payloads() {
    check_chapter_remux("h264", "avc1");
}

#[cfg(unix)]
#[test]
fn hevc_chapter_remux_keeps_hvc1() {
    check_chapter_remux("hevc", "hvc1");
}

#[cfg(unix)]
fn check_chapter_remux(codec: &str, sample_entry: &str) {
    use openjoincut_engine::{self as e, Hardware, MergeOptions, Mode};
    use std::{
        os::unix::fs::{symlink, PermissionsExt},
        path::{Path, PathBuf},
        process::Command,
    };
    let base =
        PathBuf::from(std::env::var_os("OPENJOINCUT_TEST_DIR").expect("explicit APFS test root"));
    support::require_apfs(&base).unwrap();
    let cross_work=std::env::var_os("OPENJOINCUT_CROSS_VOLUME_TEST_DIR").map(PathBuf::from);
    if let Some(p)=cross_work.as_ref(){support::require_apfs(p).unwrap();#[cfg(unix)]{use std::os::unix::fs::MetadataExt;assert_ne!(std::fs::metadata(p).unwrap().dev(),std::fs::metadata(&base).unwrap().dev(),"cross-volume test must use distinct devices");}}
    let r = base.join(format!("chapter-remux-{codec}-{}", e::control::nonce()));
    std::fs::create_dir(&r).unwrap();
    let which = |name: &str| {
        let o = Command::new("/usr/bin/which").arg(name).output().unwrap();
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    };
    let ff = which("ffmpeg");
    let fp = which("ffprobe");
    let run = |args: &[&str]| {
        let o = Command::new(&ff).args(args).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    let raw = r.join("raw.mp4");
    let src = r.join("source.mp4");
    let metadata = r.join("chapters.txt");
    std::fs::write(&metadata,";FFMETADATA1\ntitle=Keep global title\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=2000\ntitle=Keep chapter title\n").unwrap();
    run(&[
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=160x90:rate=30:duration=2",
        "-f",
        "lavfi",
        "-i",
        "sine=sample_rate=48000:duration=2",
        "-c:v",
        "libx264",
        "-c:a",
        "aac",
        raw.to_str().unwrap(),
    ]);
    run(&[
        "-v",
        "error",
        "-i",
        raw.to_str().unwrap(),
        "-i",
        metadata.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-map_chapters",
        "1",
        "-map_metadata",
        "1",
        "-c",
        "copy",
        src.to_str().unwrap(),
    ]);
    let bin = r.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let wrapper = bin.join("ffmpeg");
    symlink(&fp, bin.join("ffprobe")).unwrap();
    let body = r#"#!/usr/bin/env python3
import subprocess,sys,json,struct,pathlib
args=sys.argv[1:]
p=subprocess.run([REAL_FFMPEG]+args)
if p.returncode==0 and args and pathlib.Path(args[-1]).name=='chapter-rebuilt.mp4':assert pathlib.Path(args[-1]).parent.name.startswith('.openjoincut-export-job_')
if p.returncode==0 and args and pathlib.Path(args[-1]).name=='result.mp4':
 out=pathlib.Path(args[-1]);data=bytearray(out.read_bytes())
 command=[REAL_FFPROBE,'-v','error','-show_packets','-show_data_hash','sha256','-show_entries','packet=stream_index,pts,dts,duration,data_hash','-of','json',str(out)]
 pathlib.Path(BASELINE).write_bytes(subprocess.check_output(command))
 def boxes(start,end):
  while start<end:
   size=struct.unpack_from('>I',data,start)[0];head=8
   if size==1:size=struct.unpack_from('>Q',data,start+8)[0];head=16
   if size==0:size=end-start
   assert size>=head and start+size<=end
   yield bytes(data[start+4:start+8]),start+head,start+size
   start+=size
 patched=0
 for kind,a,b in list(boxes(0,len(data))):
  if kind!=b'moov':continue
  for kind,a,b in list(boxes(a,b)):
   if kind!=b'trak':continue
   for kind,a,b in list(boxes(a,b)):
    if kind!=b'tref':continue
    for kind,a,b in list(boxes(a,b)):
     if kind==b'chap':
      for off in range(a,b,4):struct.pack_into('>I',data,off,0);patched+=1
 assert patched>0
 out.write_bytes(data)
 probe=subprocess.run([REAL_FFPROBE,'-v','error','-show_streams','-show_format','-of','json',str(out)],capture_output=True)
 pathlib.Path(BAD_PROBE).write_bytes(probe.stdout)
 pathlib.Path(BAD_LOG).write_bytes(probe.stderr)
sys.exit(p.returncode)
"#;
    let baseline = r.join("packets-before-injection.json");
    let body = body
        .replace("REAL_FFMPEG", &serde_json::to_string(&ff).unwrap())
        .replace("REAL_FFPROBE", &serde_json::to_string(&fp).unwrap())
        .replace(
            "BASELINE",
            &serde_json::to_string(&baseline.to_string_lossy()).unwrap(),
        )
        .replace(
            "BAD_PROBE",
            &serde_json::to_string(&r.join("invalid-probe.json").to_string_lossy()).unwrap(),
        )
        .replace(
            "BAD_LOG",
            &serde_json::to_string(&r.join("invalid-probe.log").to_string_lossy()).unwrap(),
        );
    std::fs::write(&wrapper, body).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let out = r.join("recovered.mp4");
    let result = e::smart_merge(
        wrapper.to_str().unwrap(),
        &[src.to_string_lossy().into_owned()],
        out.to_str().unwrap(),
        &MergeOptions {
            mode: Mode::Encode,
            target_override: Some(e::plan::TargetOverride {
                codec: Some(codec.into()),
                ..Default::default()
            }),
            work_dir:cross_work.clone(),
            hardware: Some(Hardware::cpu()),
            encode: e::command::EncodeOptions {
                threads: Some(1),
                ..Default::default()
            },
            ..Default::default()
        },
        |_| {},
    )
    .unwrap();
    let invalid = std::fs::read_to_string(r.join("invalid-probe.log")).unwrap();
    assert!(invalid.contains("Referenced QT chapter track not found"));
    let info = e::probe::parse_probe_json(
        &std::fs::read_to_string(r.join("invalid-probe.json")).unwrap(),
        "/synthetic/invalid.mp4",
    )
    .unwrap();
    let expected = e::output_check::Expected::source(&info, "invalid.mp4", info.duration);
    let log: e::diagnostics::LogSummary = serde_json::from_value(
        result.diagnostics.as_ref().unwrap()["operation"]["recovered_stages"][0]["run"]["log"]
            .clone(),
    )
    .unwrap();
    let check = e::output_check::evaluate(&info, &log, &expected, 100);
    assert_eq!(check.status, "failed");
    assert!(check.issues.iter().any(|i| i.contains("章节引用无效")));
    let diagnostics = result.diagnostics.unwrap();
    assert!(diagnostics["operation"]["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w["code"] == "CHAPTER_REFERENCES_REBUILT"));
    assert_eq!(
        diagnostics["operation"]["recovered_stages"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(diagnostics["operation"]["basic_check"]["status"], "passed");
    assert!(e::chapters::invalid_references(out.to_str().unwrap())
        .unwrap()
        .is_empty());
    let packet_args = [
        "-v",
        "error",
        "-show_packets",
        "-show_data_hash",
        "sha256",
        "-show_entries",
        "packet=stream_index,pts,dts,duration,data_hash",
        "-of",
        "json",
        out.to_str().unwrap(),
    ];
    let o = Command::new(&fp).args(packet_args).output().unwrap();
    assert!(o.status.success());
    assert!(!String::from_utf8_lossy(&o.stderr).contains("Referenced QT chapter"));
    let before: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&baseline).unwrap()).unwrap();
    let after: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    for index in [0, 1] {
        let packets = |v: &serde_json::Value| {
            v["packets"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|p| p["stream_index"] == index)
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            packets(&before),
            packets(&after),
            "compressed payload/PTS/DTS/duration changed for stream {index}"
        );
    }
    run(&[
        "-v",
        "error",
        "-xerror",
        "-i",
        out.to_str().unwrap(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0",
        "-f",
        "null",
        "-",
    ]);
    let info = Command::new(&fp)
        .args([
            "-v",
            "error",
            "-show_chapters",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
            out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let info: serde_json::Value = serde_json::from_slice(&info.stdout).unwrap();
    assert_eq!(info["streams"][0]["codec_tag_string"], sample_entry);
    assert_eq!(info["format"]["tags"]["title"], "Keep global title");
    assert_eq!(info["chapters"][0]["tags"]["title"], "Keep chapter title");
    // A failed remux must retain the already-encoded staged file, not publish
    // it or delete it while unwinding the outer merge operation.
    let failing=std::fs::read_to_string(&wrapper).unwrap().replace("p=subprocess.run([", "if args and pathlib.Path(args[-1]).name=='chapter-rebuilt.mp4':sys.exit(91)\np=subprocess.run([");
    std::fs::write(&wrapper, failing).unwrap();
    let failed = r.join("failed-remux.mp4");
    let error = e::smart_merge(
        wrapper.to_str().unwrap(),
        &[src.to_string_lossy().into_owned()],
        failed.to_str().unwrap(),
        &MergeOptions {
            mode: Mode::Encode,
            work_dir:cross_work.clone(),
            hardware: Some(Hardware::cpu()),
            ..Default::default()
        },
        |_| {},
    )
    .unwrap_err();
    assert!(error.to_string().contains("章节封装失败"));
    assert!(!failed.exists());
    let staged = std::fs::read_dir(&r)
        .unwrap()
        .flatten()
        .map(|x| x.path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".openjoincut-export-job_")
        })
        .unwrap();
    assert!(staged.join("result.mp4").is_file());
    assert!(staged.join("completed.json").is_file());
    assert!(
        !e::chapters::invalid_references(staged.join("result.mp4").to_str().unwrap())
            .unwrap()
            .is_empty()
    );
    // Same invalid-reference reader is used before remediation. Deliberately bad
    // fixtures are separately retained by the wrapper only inside this test root.
    assert!(Path::new(&src).exists());
    std::fs::remove_dir_all(r).unwrap();
}
