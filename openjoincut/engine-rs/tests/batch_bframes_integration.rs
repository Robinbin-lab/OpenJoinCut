#![cfg(target_os="macos")]
use openjoincut_engine::{batch::{self,Input,Settings},bframes,probe::{self,SourceOptions},CancelToken,Hardware};
use std::{path::PathBuf,process::Command};
struct Fixture(PathBuf);
impl Drop for Fixture{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
fn ff(args:&[&str])->Vec<u8>{let o=Command::new("ffmpeg").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));o.stdout}
fn path(p:&std::path::Path)->&str{p.to_str().unwrap()}
fn hashes(file:&str)->Vec<String>{String::from_utf8(ff(&["-v","error","-i",file,"-map","0:v:0","-fps_mode","passthrough","-f","framemd5","-"])).unwrap().lines().filter(|l|!l.starts_with('#')).map(|l|l.rsplit(',').next().unwrap().trim().to_string()).collect()}
fn audio(file:&str,track:&str)->Vec<u8>{ff(&["-v","error","-i",file,"-map",track,"-c","copy","-f","hash","-"])}
fn inspect(file:&str)->bframes::TimingReport{bframes::inspect_audio(file,-1).unwrap()}
#[test]
fn repairs_before_transcode_preserves_frame_order_audio_and_handles_unsafe_inputs_per_file(){
 let root=std::env::var_os("OPENJOINCUT_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
 let f=Fixture(root.join(format!("batch-bframes-{}",std::process::id())));std::fs::create_dir_all(&f.0).unwrap();
 let reference=f.0.join("reference.mp4");let flat=f.0.join("flat.mp4");let extended=f.0.join("extended.mp4");let unsafe_clock=f.0.join("unsafe-clock.mp4");
 ff(&["-v","error","-y","-f","lavfi","-i","testsrc2=s=320x180:r=30:d=4","-f","lavfi","-i","sine=f=440:r=48000:d=4","-f","lavfi","-i","sine=f=880:r=48000:d=4","-map","0:v","-map","1:a","-map","2:a","-c:v","libx264","-preset","fast","-bf","3","-g","30","-pix_fmt","yuv420p","-c:a","aac",path(&reference)]);
 ff(&["-v","error","-y","-i",path(&reference),"-map","0","-c","copy","-bsf:v","setts=pts=DTS",path(&flat)]);
 ff(&["-v","error","-y","-i",path(&flat),"-map","0","-c","copy","-bsf:a","setts=pts='PTS+gte(N,100)*768':dts='DTS+gte(N,100)*768'",path(&extended)]);
 ff(&["-v","error","-y","-i",path(&reference),"-map","0","-c","copy","-bsf:v","setts=pts='DTS+gte(N,30)*128':dts='DTS+gte(N,30)*128'",path(&unsafe_clock)]);
 assert_eq!(inspect(path(&flat)).status,"repairable");assert_eq!(inspect(path(&extended)).status,"repairable");let bad=inspect(path(&unsafe_clock));assert!(bad.anomaly&&bad.status!="repairable","{bad:?}");
 let original=std::fs::read(&flat).unwrap();let selected=SourceOptions{audio_stream:Some(2),picture:None};
 let inputs=vec![Input{path:path(&flat).into(),source:selected.clone()},Input{path:path(&extended).into(),source:selected.clone()},Input{path:path(&reference).into(),source:selected.clone()}];
 let s=Settings{preset:"custom".into(),codec:"h264".into(),hw:"cpu".into(),quality:Some(0),skip_target:false,..Default::default()};
 let jobs=batch::plan("ffprobe",&inputs,&s,"20261111_1430").unwrap();assert!(jobs.iter().all(|j|j.status=="pending"));assert_eq!(jobs[0].timing_status,"repairable");
 let mut stages=Vec::new();let done=batch::run("ffmpeg",&inputs,&s,&Hardware::cpu(),jobs,&CancelToken::new(),|e|stages.push(e.job.stage)).unwrap();
 assert!(done.iter().all(|j|j.status=="done"),"{done:?}");assert!(done[0].repair_applied&&done[1].repair_applied&&!done[2].repair_applied);assert!(stages.contains(&"repairing".into()));
 let expected=hashes(path(&reference));assert_eq!(expected.len(),120);
 for (i,j) in done.iter().enumerate(){assert_eq!(hashes(&j.output),expected,"frame display order changed in item {i}");ff(&["-v","error","-xerror","-i",&j.output,"-f","null","-"]);assert!((probe::probe("ffprobe",&j.output).unwrap().duration-4.).abs()<0.2);assert_eq!(audio(&inputs[i].path,"0:2"),audio(&j.output,"0:a:0"),"selected AAC payload changed");}
 let unchanged=vec![Input{path:path(&flat).into(),source:SourceOptions::default()}];let mut skip=Settings{preset:"custom".into(),codec:"h264".into(),hw:"cpu".into(),..Default::default()};assert_eq!(batch::plan("ffprobe",&unchanged,&skip,"20261111_1431").unwrap()[0].status,"pending","repairable target-codec file incorrectly skipped");skip.repair_bframes=Some(false);assert_eq!(batch::plan("ffprobe",&unchanged,&skip,"20261111_1431").unwrap()[0].status,"skipped");
 let changing=f.0.join("changes-after-plan.mp4");std::fs::copy(&flat,&changing).unwrap();let moving=vec![Input{path:path(&changing).into(),source:selected.clone()},inputs[2].clone()];
 let jobs=batch::plan("ffprobe",&moving,&s,"20261111_1432").unwrap();std::fs::copy(&unsafe_clock,&changing).unwrap();let result=batch::run("ffmpeg",&moving,&s,&Hardware::cpu(),jobs,&CancelToken::new(),|_|{}).unwrap();assert_eq!(result[0].status,"error");assert!(result[0].error.contains("安全修复范围"));assert!(result[0].diagnostics.as_ref().unwrap().failure_stage.is_some());assert!(result[0].timings_ms.contains_key("total"));assert_eq!(result[0].diagnostics.as_ref().unwrap().process_input_origin,"unknown");assert_eq!(result[0].diagnostics.as_ref().unwrap().source_integrity,"unknown");assert_eq!(result[1].status,"done");assert!(!std::path::Path::new(&result[0].output).exists());
 let mut stopping=s.clone();stopping.continue_on_error=false;std::fs::copy(&flat,&changing).unwrap();let jobs=batch::plan("ffprobe",&moving,&stopping,"20261111_1433").unwrap();std::fs::copy(&unsafe_clock,&changing).unwrap();let result=batch::run("ffmpeg",&moving,&stopping,&Hardware::cpu(),jobs,&CancelToken::new(),|_|{}).unwrap();assert_eq!(result[0].status,"error");assert_eq!(result[1].status,"pending");
 let cancel=CancelToken::new();let stop=cancel.clone();let jobs=batch::plan("ffprobe",&inputs[..1],&s,"20261111_1434").unwrap();let result=batch::run("ffmpeg",&inputs[..1],&s,&Hardware::cpu(),jobs,&cancel,|e|if e.job.stage=="repairing"{stop.cancel()}).unwrap();assert_eq!(result[0].status,"cancelled");assert!(!std::path::Path::new(&result[0].output).exists());
 assert_eq!(std::fs::read(&flat).unwrap(),original);assert!(!std::fs::read_dir(&f.0).unwrap().any(|e|e.unwrap().file_name().to_string_lossy().starts_with(".openjoincut-export")));
 let hardware=openjoincut_engine::hw::detect("ffmpeg");assert_eq!(hardware.hevc.as_deref(),Some("hevc_videotoolbox"));
 let jobs=batch::plan("ffprobe",&inputs[..1],&Settings::default(),"20261111_1435").unwrap();let result=batch::run("ffmpeg",&inputs[..1],&Settings::default(),&hardware,jobs,&CancelToken::new(),|_|{}).unwrap();assert_eq!(result[0].status,"done","{result:?}");assert!(result[0].repair_applied);assert_eq!(probe::probe("ffprobe",&result[0].output).unwrap().video.codec,"hevc");ff(&["-v","error","-xerror","-i",&result[0].output,"-f","null","-"]);
}
#[test]
fn edited_head_repair_then_transcode_keeps_reference_pictures_and_original_audio(){
 let root=std::env::var_os("OPENJOINCUT_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
 let f=Fixture(root.join(format!("batch-bframes-head-{}",std::process::id())));std::fs::create_dir_all(&f.0).unwrap();
 let raw=f.0.join("raw.mp4");let reference=f.0.join("reference.mp4");let flat=f.0.join("flat.mp4");
 ff(&["-v","error","-y","-f","lavfi","-i","testsrc2=s=320x180:r=2997/50:d=4","-f","lavfi","-i","sine=f=440:r=48000:d=4","-c:v","libx264","-bf","3","-g","60","-pix_fmt","yuv420p","-video_track_timescale","11988","-c:a","aac","-ac","2",path(&raw)]);
 ff(&["-v","error","-y","-i",path(&raw),"-map","0:v:0","-map","0:a:0","-bsf:a","setts=pts=PTS-1600:dts=DTS-1600","-c","copy",path(&reference)]);
 ff(&["-v","error","-y","-i",path(&reference),"-map","0:v:0","-map","0:a:0","-c","copy","-bsf:v","setts=pts='DTS-if(eq(N,0),52,0)':dts='DTS-if(eq(N,0),52,0)'","-video_track_timescale","11988",path(&flat)]);
 let report=inspect(path(&flat));assert!(report.head_boundary&&report.status=="repairable");
 let before=std::fs::read(&flat).unwrap();let inputs=vec![Input{path:path(&flat).into(),source:SourceOptions::default()}];let settings=Settings{preset:"custom".into(),codec:"h264".into(),hw:"cpu".into(),quality:Some(0),skip_target:false,..Default::default()};
 let jobs=batch::plan("ffprobe",&inputs,&settings,"20261111_1430").unwrap();let result=batch::run("ffmpeg",&inputs,&settings,&Hardware::cpu(),jobs,&CancelToken::new(),|_|{}).unwrap();let job=&result[0];assert_eq!(job.status,"done","{job:?}");assert!(job.repair_applied);assert_eq!(hashes(&job.output),hashes(path(&reference)));assert_eq!(audio(&job.output,"0:a:0"),audio(path(&flat),"0:a:0"));ff(&["-v","error","-xerror","-i",&job.output,"-f","null","-"]);assert_eq!(std::fs::read(&flat).unwrap(),before);
}
