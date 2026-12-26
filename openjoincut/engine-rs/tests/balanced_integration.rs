#![cfg(target_os="macos")]
use std::{path::{Path,PathBuf},process::Command};
use openjoincut_engine::{smart_merge,MergeOptions,Mode,Hardware,command::EncodeOptions,plan::TargetOverride};
struct MediaDir(PathBuf);
impl Drop for MediaDir{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
fn run(args:&[&str])->String{let o=Command::new("ffmpeg").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));String::from_utf8_lossy(&o.stdout).into_owned()}
fn fixture(p:&Path,size:&str,fps:&str){run(&["-v","error","-y","-f","lavfi","-i",&format!("testsrc2=s={size}:r={fps}:d=2"),"-f","lavfi","-i","sine=f=660:r=48000:d=2","-c:v","libx264","-preset","ultrafast","-g","30","-pix_fmt","yuv420p","-c:a","aac","-ac","2",p.to_str().unwrap()]);}
fn probe(p:&Path)->serde_json::Value{let o=Command::new("ffprobe").args(["-v","error","-show_streams","-show_format","-of","json"]).arg(p).output().unwrap();assert!(o.status.success());serde_json::from_slice(&o.stdout).unwrap()}
fn audio_hash(p:&Path)->String{run(&["-v","error","-i",p.to_str().unwrap(),"-map","0:a:0","-c","copy","-f","hash","-"])}
#[test]
fn first_and_selected_baselines_preserve_video_and_balanced_uses_real_hevc_hardware(){
 let root=std::env::var_os("OPENJOINCUT_TEST_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
 let d=MediaDir(root.join(format!("balanced-{}",std::process::id())));std::fs::create_dir_all(&d.0).unwrap();
 let a=d.0.join("a.mp4");let b=d.0.join("b.mp4");fixture(&a,"320x180","25");fixture(&b,"640x360","30");
 let paths=vec![a.to_string_lossy().into_owned(),b.to_string_lossy().into_owned(),b.to_string_lossy().into_owned()];
 let opts=MergeOptions{mode:Mode::Auto,hardware:Some(Hardware::cpu()),..Default::default()};
 let out=d.0.join("first.mp4");let result=smart_merge("ffmpeg",&paths,out.to_str().unwrap(),&opts,|_|{}).unwrap();
 assert_eq!(result.transcoded,vec![paths[1].clone(),paths[2].clone()]);let p=probe(&out);assert_eq!(p["streams"][0]["width"],320);assert_eq!(p["streams"][0]["nb_frames"],"150", "expected 6 seconds at first clip 25 fps");
 run(&["-v","error","-xerror","-i",out.to_str().unwrap(),"-f","null","-"]);
 let selected=d.0.join("selected.mp4");let mut opts=opts.clone();opts.target_override=Some(TargetOverride{base_index:Some(1),..Default::default()});
 let result=smart_merge("ffmpeg",&paths,selected.to_str().unwrap(),&opts,|_|{}).unwrap();assert_eq!(result.transcoded,vec![paths[0].clone()]);assert_eq!(probe(&selected)["streams"][0]["width"],640);
 run(&["-v","error","-xerror","-i",selected.to_str().unwrap(),"-f","null","-"]);
 let hardware=openjoincut_engine::hw::detect("ffmpeg");assert_eq!(hardware.hevc.as_deref(),Some("hevc_videotoolbox"),"Mac hardware test requires VideoToolbox access");
 let opts=MergeOptions{mode:Mode::Encode,hardware:Some(hardware),target_override:Some(TargetOverride{codec:Some("hevc".into()),..Default::default()}),encode:EncodeOptions{encoding_profile:"balanced-hevc".into(),..Default::default()},..Default::default()};
 for (name,inputs) in [("hevc-single",vec![paths[0].clone()]),("hevc-merge",paths.clone())]{
  let out=d.0.join(format!("{name}.mp4"));let result=smart_merge("ffmpeg",&inputs,out.to_str().unwrap(),&opts,|_|{}).unwrap();assert_eq!(result.transcoded.len(),inputs.len());let p=probe(&out);assert_eq!(p["streams"][0]["codec_name"],"hevc");assert_eq!(p["streams"][0]["codec_tag_string"],"hvc1");assert_eq!(p["streams"][0]["width"],320);
  run(&["-v","error","-xerror","-i",out.to_str().unwrap(),"-f","null","-"]);
  if inputs.len()==1{assert_eq!(audio_hash(&a),audio_hash(&out),"single conversion changed selected AAC payload");}
 }
 let hevc_first=d.0.join("hevc-single.mp4");let mixed=d.0.join("hevc-first-mixed.mp4");
 let mixed_inputs=vec![hevc_first.to_string_lossy().into_owned(),paths[1].clone()];
 let mixed_opts=MergeOptions{mode:Mode::Auto,hardware:opts.hardware.clone(),..Default::default()};
 let result=smart_merge("ffmpeg",&mixed_inputs,mixed.to_str().unwrap(),&mixed_opts,|_|{}).unwrap();assert_eq!(result.transcoded, mixed_inputs);
 assert!(result.plan.playback_reason.is_some());
 assert_eq!(result.diagnostics.unwrap()["mac_preview_seconds"].as_array().unwrap().len(),4);
 assert_eq!(probe(&mixed)["streams"][0]["codec_name"],"hevc");
 assert_eq!(probe(&mixed)["streams"][0]["codec_tag_string"],"hvc1");
 run(&["-v","error","-xerror","-i",mixed.to_str().unwrap(),"-f","null","-"]);
 let delayed=d.0.join("video-delayed.mp4");run(&["-v","error","-y","-itsoffset","0.2","-i",a.to_str().unwrap(),"-i",a.to_str().unwrap(),"-map","0:v:0","-map","1:a:0","-c","copy",delayed.to_str().unwrap()]);
 let out=d.0.join("delayed-hevc.mp4");smart_merge("ffmpeg",&[delayed.to_string_lossy().into_owned()],out.to_str().unwrap(),&opts,|_|{}).unwrap();
 let p=probe(&out);let video=p["streams"][0]["start_time"].as_str().unwrap().parse::<f64>().unwrap();
 assert!((video-0.2).abs()<0.041,"video/audio offset changed: {p}");assert_eq!(audio_hash(&delayed),audio_hash(&out));

}
