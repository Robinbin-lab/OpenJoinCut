use openjoincut_engine::{batch::{self,Settings,Input},probe::{self,SourceOptions},Hardware,CancelToken};
use std::{path::PathBuf,process::Command};
struct Folder(PathBuf);
impl Drop for Folder{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
#[test]
fn custom_folder_collects_independent_outputs_from_different_source_directories_without_overwriting(){
 let base=std::env::var_os("OPENJOINCUT_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
 let root=Folder(base.join(format!("batch-folder-test-{}",std::process::id())));std::fs::create_dir_all(&root.0).unwrap();
 let mut inputs=vec![];let mut original=vec![];
 for (i,fps) in [25,30].iter().enumerate(){
  let folder=root.0.join(format!("source {i}"));std::fs::create_dir(&folder).unwrap();let p=folder.join("同名视频.mp4");
  let o=Command::new("ffmpeg").args(["-v","error","-y","-f","lavfi","-i",&format!("testsrc2=s=128x72:r={fps}:d=1"),"-c:v","libx264","-pix_fmt","yuv420p"]).arg(&p).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));
  original.push(std::fs::read(&p).unwrap());inputs.push(Input{path:p.to_string_lossy().into_owned(),source:SourceOptions::default()});
 }
 let folder=root.0.join("自定义 输出");std::fs::create_dir(&folder).unwrap();
 let settings=Settings{preset:"custom".into(),codec:"h264".into(),hw:"cpu".into(),skip_target:false,folder:folder.to_string_lossy().into_owned(),..Default::default()};
 let jobs=batch::plan("ffprobe",&inputs,&settings,"20261111_1430").unwrap();assert!(jobs.iter().all(|j|std::path::Path::new(&j.output).parent()==Some(folder.as_path())));assert_ne!(jobs[0].output,jobs[1].output);
 let results=batch::run("ffmpeg",&inputs,&settings,&Hardware::cpu(),jobs,&CancelToken::new(),|_|{}).unwrap();assert!(results.iter().all(|j|j.status=="done"),"{results:?}");
 for (i,job) in results.iter().enumerate(){
  let m=probe::probe("ffprobe",&job.output).unwrap();assert!((m.video.fps-[25.,30.][i]).abs()<0.01);let o=Command::new("ffmpeg").args(["-v","error","-xerror","-i",&job.output,"-f","null","-"]).output().unwrap();assert!(o.status.success());assert_eq!(std::fs::read(&inputs[i].path).unwrap(),original[i]);assert_eq!(std::fs::read_dir(std::path::Path::new(&inputs[i].path).parent().unwrap()).unwrap().count(),1);
 }
 assert_eq!(std::fs::read_dir(&folder).unwrap().count(),2);
 let repeated=batch::plan("ffprobe",&inputs,&settings,"20261111_1430").unwrap();assert!(repeated.iter().all(|j|!results.iter().any(|done|done.output==j.output)));
 let source_settings=Settings{folder:String::new(),..settings};let jobs=batch::plan("ffprobe",&inputs,&source_settings,"20261111_1431").unwrap();for(i,job)in jobs.iter().enumerate(){assert_eq!(std::path::Path::new(&job.output).parent(),std::path::Path::new(&inputs[i].path).parent());}
}
