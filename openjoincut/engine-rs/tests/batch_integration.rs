use openjoincut_engine::{batch::{self,Settings,Input},probe::{self,SourceOptions},CancelToken,Hardware};
use std::{path::PathBuf,process::Command};
struct Fixture(PathBuf);
impl Drop for Fixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
fn ff(args:&[&str])->Vec<u8>{let o=Command::new("ffmpeg").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));o.stdout}
fn source(path:&str,size:&str,fps:&str,audio:bool){let mut args=vec!["-v","error","-y","-f","lavfi","-i"];let video=format!("testsrc2=s={size}:r={fps}:d=2");args.push(&video);if audio{args.extend(["-f","lavfi","-i","sine=f=440:r=48000:d=2","-f","lavfi","-i","sine=f=880:r=48000:d=2","-map","0:v:0","-map","1:a:0","-map","2:a:0"]);}args.extend(["-c:v","libx264","-preset","ultrafast","-pix_fmt","yuv420p","-c:a","aac",path]);ff(&args);}
fn input(path:&str,audio:Option<i32>)->Input{Input{path:path.into(),source:SourceOptions{audio_stream:audio,picture:None}}}
fn opts()->Settings{Settings{preset:"custom".into(),codec:"h264".into(),hw:"cpu".into(),skip_target:false,..Default::default()}}
fn fixture()->Fixture{let base=std::env::var_os("OPENJOINCUT_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);let d=Fixture(base.join(format!("batch-tests-{}",std::process::id())));std::fs::create_dir_all(&d.0).unwrap();d}
fn verify(path:&str){ff(&["-v","error","-xerror","-i",path,"-f","null","-"]);}
#[test]
fn queue_preserves_independent_specs_audio_selection_handles_failure_collision_and_cancel(){
 let d=fixture();let a=d.0.join("素材 A.mp4");let b=d.0.join("竖屏 B.mp4");let a=a.to_str().unwrap();let b=b.to_str().unwrap();source(a,"320x180","25",true);source(b,"180x320","30",false);
 let original=std::fs::read(a).unwrap();let inputs=vec![input(a,Some(2)),input(b,None)];let s=opts();
 let jobs=batch::plan("ffprobe",&inputs,&s,"20261111_1430").unwrap();assert_eq!(jobs.len(),2);assert!(jobs[0].output.ends_with("素材 A_H264_20261111_1430.mp4"));
 let mut events=vec![];let result=batch::run("ffmpeg",&inputs,&s,&Hardware::cpu(),jobs,&CancelToken::new(),|e|events.push(e)).unwrap();assert!(result.iter().all(|j|j.status=="done"),"{result:?}");
 let first=probe::probe("ffprobe",&result[0].output).unwrap();let second=probe::probe("ffprobe",&result[1].output).unwrap();assert_eq!((first.video.width,first.video.height),(320,180));assert_eq!((second.video.width,second.video.height),(180,320));assert!((first.video.fps-25.).abs()<0.001);assert!((second.video.fps-30.).abs()<0.001);assert!(second.audio.is_none());
 for job in &result{verify(&job.output);assert!((probe::probe("ffprobe",&job.output).unwrap().duration-2.).abs()<0.2);}
 let source_hash=ff(&["-v","error","-i",a,"-map","0:2","-c","copy","-f","hash","-"]);let output_hash=ff(&["-v","error","-i",&result[0].output,"-map","0:a:0","-c","copy","-f","hash","-"]);assert_eq!(source_hash,output_hash,"wrong audio track or AAC packet changed");
 let jobs=batch::plan("ffprobe",&inputs,&s,"20261111_1430").unwrap();assert!(jobs[0].output.contains(" (2).mp4"));
 let mut skip=s.clone();skip.collision="skip".into();assert!(batch::plan("ffprobe",&inputs,&skip,"20261111_1430").unwrap().iter().all(|j|j.status=="skipped"));
 let mut duplicate=inputs.clone();duplicate.push(inputs[0].clone());let jobs=batch::plan("ffprobe",&duplicate,&s,"20261111_1431").unwrap();assert_ne!(jobs[0].output,jobs[2].output);
 let token=CancelToken::new();let stop=token.clone();let mut cancelled_progress=0.;let result=batch::run("ffmpeg",&inputs,&s,&Hardware::cpu(),jobs[..2].to_vec(),&token,|e|{if e.job.status=="running"{stop.cancel();}cancelled_progress=e.overall;}).unwrap();assert_eq!(cancelled_progress,0.,"cancelled file counted as fully processed");assert_eq!(result[0].status,"cancelled");assert_eq!(result[1].status,"pending");assert!(!std::path::Path::new(&result[0].output).exists());
 let jobs=batch::plan("ffprobe",&inputs,&s,"20261111_1432").unwrap();std::fs::rename(a,d.0.join("temporarily-away.mp4")).unwrap();let result=batch::run("ffmpeg",&inputs,&s,&Hardware::cpu(),jobs,&CancelToken::new(),|_|{}).unwrap();assert_eq!(result[0].status,"error");assert_eq!(result[1].status,"done");verify(&result[1].output);std::fs::rename(d.0.join("temporarily-away.mp4"),a).unwrap();
 let mut fixed=s.clone();fixed.width=Some(640);fixed.height=Some(360);fixed.fps=Some(24.);fixed.speed=2.;fixed.audio_mode="aac".into();fixed.channels=Some(2);fixed.sample_rate=Some(44100);fixed.rate_control="bitrate".into();fixed.bitrate_kbps=Some(1200);
 let jobs=batch::plan("ffprobe",&inputs[..1],&fixed,"20261111_1433").unwrap();let result=batch::run("ffmpeg",&inputs[..1],&fixed,&Hardware::cpu(),jobs,&CancelToken::new(),|_|{}).unwrap();assert_eq!(result[0].status,"done","{result:?}");let m=probe::probe("ffprobe",&result[0].output).unwrap();assert_eq!((m.video.width,m.video.height),(640,360));assert_eq!(m.video.fps,24.);assert!((m.duration-1.).abs()<0.15);assert_eq!(m.audio.as_ref().unwrap().sample_rate,44100);assert_eq!(m.audio.as_ref().unwrap().channels,2);verify(&result[0].output);
 #[cfg(target_os="macos")]{
   let hardware=openjoincut_engine::hw::detect("ffmpeg");assert_eq!(hardware.hevc.as_deref(),Some("hevc_videotoolbox"));let balanced=Settings{skip_target:false,..Default::default()};
   let jobs=batch::plan("ffprobe",&inputs,&balanced,"20261111_1434").unwrap();let result=batch::run("ffmpeg",&inputs,&balanced,&hardware,jobs,&CancelToken::new(),|_|{}).unwrap();assert!(result.iter().all(|j|j.status=="done"),"{result:?}");for j in &result{let p=probe::probe("ffprobe",&j.output).unwrap();assert_eq!(p.video.codec,"hevc");assert_eq!(p.video.codec_tag,"hvc1");verify(&j.output);}
   let already=vec![input(&result[0].output,None)];assert_eq!(batch::plan("ffprobe",&already,&Settings::default(),"20261111_1435").unwrap()[0].status,"skipped");
   let mut edit=Settings::default();edit.width=Some(640);edit.height=Some(360);assert_eq!(batch::plan("ffprobe",&already,&edit,"20261111_1435").unwrap()[0].status,"pending");
 }
 assert_eq!(std::fs::read(a).unwrap(),original);
 assert!(!std::fs::read_dir(&d.0).unwrap().any(|e|e.unwrap().file_name().to_string_lossy().starts_with(".openjoincut-export")));
 assert!(events.iter().any(|e|e.job.index==1 && e.job.status=="running"));
}

#[cfg(unix)]
#[test]
fn batch_parallelism_caps_running_encoders_and_preserves_queue_order() {
    use std::{collections::HashSet, os::unix::fs::PermissionsExt};
    let base = std::env::var_os("OPENJOINCUT_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = Fixture(base.join(format!("batch-parallel-{}", std::process::id())));
    std::fs::create_dir(&d.0).unwrap();
    let sample = d.0.join("sample.mp4");
    let sample = sample.to_str().unwrap();
    source(sample, "160x90", "30", true);
    let original = std::fs::read(sample).unwrap();
    let inputs = vec![input(sample, Some(1)); 5];
    let ffmpeg = Command::new("which").arg("ffmpeg").output().unwrap();
    let ffprobe = Command::new("which").arg("ffprobe").output().unwrap();
    let ffmpeg = std::str::from_utf8(&ffmpeg.stdout).unwrap().trim();
    let ffprobe = std::str::from_utf8(&ffprobe.stdout).unwrap().trim();
    let wrapper = d.0.join("ffmpeg");
    let gate = d.0.join("gate");
    let script = format!(r#"#!/bin/sh
for arg do
    if [ "$arg" = "-progress" ]; then
        countdown=250
        until [ -f {gate:?} ]; do
            [ "$countdown" -gt 0 ] || exit 72
            countdown=$((countdown-1))
            sleep 0.02
        done
        break
    fi
done
exec {ffmpeg:?} "$@"
"#);
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(ffprobe, d.0.join("ffprobe")).unwrap();

    let legacy: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(legacy.parallel_jobs, 1);
    assert!(serde_json::to_value(legacy).unwrap().get("parallel_jobs").is_none());
    for limit in [0, 5] {
        assert!(Settings { parallel_jobs: limit, ..opts() }.validate().is_err());
    }

    for limit in 1..=4 {
        if gate.exists() { std::fs::remove_file(&gate).unwrap(); }
        let settings = Settings { parallel_jobs: limit, ..opts() };
        let jobs = batch::plan(ffprobe, &inputs, &settings, &format!("20261130_120{limit}")).unwrap();
        let mut encoding = HashSet::new();
        let mut previous = 0.;
        let completed = batch::run(wrapper.to_str().unwrap(), &inputs, &settings, &Hardware::cpu(), jobs,
            &CancelToken::new(), |event| {
                let j = event.job;
                assert!(event.overall >= previous);
                previous = event.overall;
                if j.status == "running" && j.stage == "encoding" {
                    encoding.insert(j.index);
                    assert!(encoding.len() <= limit);
                    if encoding.len() == limit && !gate.exists() { std::fs::write(&gate, b"go").unwrap(); }
                } else { encoding.remove(&j.index); }
            }).unwrap();
        assert!(gate.exists());
        assert_eq!(previous, 100.);
        for (i,j) in completed.iter().enumerate() {
            assert_eq!(j.index,i);
            assert_eq!(j.status, "done", "{}", j.error);
            verify(&j.output);
        }
        assert_eq!(completed.iter().map(|j| &j.output).collect::<HashSet<_>>().len(), inputs.len());
    }

    std::fs::remove_file(&gate).unwrap();
    let settings = Settings { parallel_jobs: 3, ..opts() };
    let jobs = batch::plan(ffprobe, &inputs, &settings, "20261130_1205").unwrap();
    let token = CancelToken::new();
    let mut encoding = HashSet::new();
    let stopped = batch::run(wrapper.to_str().unwrap(), &inputs, &settings, &Hardware::cpu(), jobs, &token, |e| {
        if e.job.status == "running" && e.job.stage == "encoding" {
            encoding.insert(e.job.index);
            if encoding.len() == 3 { token.cancel(); }
        }
    }).unwrap();
    assert_eq!(stopped.iter().filter(|j| j.status == "cancelled").count(), 3);
    assert_eq!(stopped.iter().filter(|j| j.status == "pending").count(), 2);
    assert!(stopped.iter().all(|j| !PathBuf::from(&j.output).exists()));
    let mut resumed = stopped;
    for j in &mut resumed { j.status="pending".into(); }
    let result = batch::run(ffmpeg, &inputs, &settings, &Hardware::cpu(), resumed, &CancelToken::new(), |_| {}).unwrap();
    assert!(result.iter().all(|j|j.status=="done"), "{result:?}");
    let missing = d.0.join("missing-at-runtime.mp4");
    std::fs::copy(sample, &missing).unwrap();
    let mut mixed = inputs.clone();
    mixed[0] = input(missing.to_str().unwrap(), Some(1));
    let stop_on_error = Settings { parallel_jobs: 2, continue_on_error: false, ..opts() };
    let keep_going = Settings { continue_on_error: true, ..stop_on_error.clone() };
    let stopped_plan = batch::plan(ffprobe, &mixed, &stop_on_error, "20261130_1206").unwrap();
    let continuing_plan = batch::plan(ffprobe, &mixed, &keep_going, "20261130_1207").unwrap();
    std::fs::remove_file(missing).unwrap();
    let failed = batch::run(ffmpeg, &mixed, &stop_on_error, &Hardware::cpu(), stopped_plan, &CancelToken::new(), |_| {}).unwrap();
    assert_eq!(failed[0].status, "error");
    assert!(failed[2..].iter().all(|j|j.status=="pending"), "{failed:?}");
    let continued = batch::run(ffmpeg, &mixed, &keep_going, &Hardware::cpu(), continuing_plan, &CancelToken::new(), |_| {}).unwrap();
    assert_eq!(continued[0].status, "error");
    assert!(continued[1..].iter().all(|j|j.status=="done"), "{continued:?}");
    assert_eq!(std::fs::read(sample).unwrap(), original);
    assert!(!std::fs::read_dir(&d.0).unwrap().any(|e|e.unwrap().file_name().to_string_lossy().starts_with(".openjoincut-export")));
}
