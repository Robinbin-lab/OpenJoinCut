use openjoincut_engine::{batch::{self,Settings,Input},probe::SourceOptions,Hardware,CancelToken};
use std::{path::{Path,PathBuf},process::Command};
struct Folder(PathBuf);impl Drop for Folder{fn drop(&mut self){if std::env::var_os("OPENJOINCUT_KEEP_TEST_MEDIA").is_none(){let _=std::fs::remove_dir_all(&self.0);}}}
fn setup(name:&str)->(Folder,Vec<Input>,Settings){
 let base=std::env::var_os("OPENJOINCUT_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
 let root=Folder(base.join(format!("{name}-{}",std::process::id())));std::fs::create_dir(&root.0).unwrap();
 let p=root.0.join("合成 样本.mp4");let o=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","testsrc2=s=128x72:r=30:d=1","-c:v","libx264","-pix_fmt","yuv420p"]).arg(&p).output().unwrap();assert!(o.status.success());
 let inputs=vec![Input{path:p.to_string_lossy().into_owned(),source:SourceOptions::default()}];
 let settings=Settings{preset:"custom".into(),codec:"hevc".into(),hw:"cpu".into(),skip_target:false,folder:root.0.join("成片").to_string_lossy().into_owned(),..Default::default()};(root,inputs,settings)
}
fn decode(p:&str){let o=Command::new("ffmpeg").args(["-v","error","-xerror","-i",p,"-f","null","-"]).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));}
#[test]
fn real_filesystem_save_and_preflight_do_not_overwrite(){
 let (_root,inputs,s)=setup("filesystem-save");let original=std::fs::read(&inputs[0].path).unwrap();
 let jobs=batch::plan("ffprobe",&inputs,&s,"20261111_1400").unwrap();let output=jobs[0].output.clone();let mut stages=vec![];
 let result=batch::run("ffmpeg",&inputs,&s,&Hardware::cpu(),jobs,&CancelToken::new(),|e|stages.push(e.job.stage)).unwrap();assert_eq!(result[0].status,"done","{result:?}");assert!(stages.contains(&"saving".into()));decode(&output);
 let before=std::fs::read(&output).unwrap();let jobs=batch::plan("ffprobe",&inputs,&s,"20261111_1400").unwrap();assert_ne!(output,jobs[0].output);assert_eq!(std::fs::read(&output).unwrap(),before);assert_eq!(std::fs::read(&inputs[0].path).unwrap(),original);
}
#[test]
fn failed_save_retains_validated_media_and_retry_never_encodes(){
 let (root,inputs,s)=setup("retained-save");let jobs=batch::plan("ffprobe",&inputs,&s,"20261111_1401").unwrap();let output=jobs[0].output.clone();
 // Simulate a competing writer after encoding and validation, before final save.
 let result=batch::run("ffmpeg",&inputs,&s,&Hardware::cpu(),jobs,&CancelToken::new(),|e|{if e.job.stage=="saving"{std::fs::write(&output,b"existing unrelated file").unwrap();}}).unwrap();
 let job=result[0].clone();assert_eq!(job.status,"save_error","{result:?}");assert!(!job.retained_output.is_empty());assert!(Path::new(&job.retained_output).exists());decode(&job.retained_output);
 if let Some(report)=std::env::var_os("OPENJOINCUT_RETAIN_FIXTURE"){
  std::fs::write(report,serde_json::to_vec_pretty(&serde_json::json!({"inputs":inputs,"settings":s,"jobs":result})).unwrap()).unwrap();return;
 }
 let bytes=std::fs::read(&job.retained_output).unwrap();let restored:batch::Job=serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
 // Source removed deliberately: save-only retry must not need it or invoke FFmpeg.
 std::fs::remove_file(&inputs[0].path).unwrap();let done=batch::retry_save(restored,&inputs).unwrap();assert_eq!(done.status,"done");assert_ne!(done.output,output);assert_eq!(std::fs::read(&done.output).unwrap(),bytes);decode(&done.output);assert_eq!(std::fs::read(&output).unwrap(),b"existing unrelated file");assert!(!Path::new(&job.retained_output).exists());
 if std::env::var_os("OPENJOINCUT_KEEP_TEST_MEDIA").is_some(){std::fs::write(root.0.join("result.json"),serde_json::to_vec_pretty(&result).unwrap()).unwrap();}
}
#[test]
fn preflight_failure_stops_before_encoding(){
 let (_root,inputs,mut s)=setup("preflight-stop");s.folder=inputs[0].path.clone();let jobs=batch::plan("ffprobe",&inputs,&s,"20261111_1402").unwrap();let mut emitted=vec![];let result=batch::run("ffmpeg",&inputs,&s,&Hardware::cpu(),jobs,&CancelToken::new(),|e|emitted.push(e));assert!(result.is_err());assert!(emitted.is_empty());
}
