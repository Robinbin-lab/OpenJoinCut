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
