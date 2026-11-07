//! Decode distinct synthetic tones to verify the selected stream, not just command text.
use std::{path::PathBuf,process::Command,collections::HashMap};
use openjoincut_engine::{smart_merge,MergeOptions,Mode,Hardware,probe::{self,SourceOptions},timeline::{self,TimelineItem,TimelineOptions},split::{self,SplitBy,SplitOptions}};
fn run(args:&[&str]){let o=Command::new("ffmpeg").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));}
fn dir(tag:&str)->PathBuf{let d=std::env::temp_dir().join(format!("ojc-audio-{}-{tag}",std::process::id()));std::fs::create_dir_all(&d).unwrap();d}
fn fixture(d:&std::path::Path)->String{
 let p=d.join("dual.mp4");run(&["-v","error","-y","-f","lavfi","-i","testsrc2=s=160x90:r=30:d=3","-f","lavfi","-i","sine=f=440:r=48000:d=3","-f","lavfi","-i","sine=f=880:r=48000:d=3","-map","0:v","-map","1:a","-map","2:a","-c:v","libx264","-g","30","-bf","2","-c:a","aac","-ac","2","-metadata:s:a:0","language=eng","-metadata:s:a:1","language=jpn",p.to_str().unwrap()]);p.to_string_lossy().into_owned()
}
fn choice(index:i32)->SourceOptions{SourceOptions{audio_stream:Some(index),..Default::default()}}
fn tone(p:&str,start:f64,expected:f64){
 let o=Command::new("ffmpeg").args(["-v","error","-ss",&start.to_string(),"-i",p,"-t","0.5","-map","0:a:0","-ac","1","-ar","48000","-f","f32le","-"]).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));
 let samples:Vec<f64>=o.stdout.chunks_exact(4).map(|x|f32::from_le_bytes(x.try_into().unwrap()) as f64).collect();assert!(samples.len()>20000);
 let power=|f:f64|{let (mut re,mut im)=(0.,0.);for (i,x) in samples.iter().enumerate(){let a=i as f64*f*std::f64::consts::TAU/48000.;re+=x*a.cos();im+=x*a.sin();}re*re+im*im};
 if expected==0.{assert!(samples.iter().all(|x|x.abs()<0.002));}else{let other=if expected==440.{880.}else{440.};assert!(power(expected)>power(other)*100.,"wrong tone in {p} at {start}");}
}
fn silent(p:&str){assert!(probe::probe("ffprobe",p).unwrap().audio.is_none(),"muted export contains audio");}
#[test]
fn join_routes_honor_per_material_audio_and_mute(){
 let d=dir("join");let src=fixture(&d);let info=probe::probe("ffprobe",&src).unwrap();assert_eq!(info.audio_tracks.len(),2);assert_eq!(info.audio_tracks[1].language,"jpn");
 for mode in [Mode::Copy,Mode::Encode,Mode::Hybrid]{
  let out=d.join(format!("{mode:?}.mp4"));smart_merge("ffmpeg",&[src.clone(),src.clone()],out.to_str().unwrap(),&MergeOptions{mode,hardware:Some(Hardware::cpu()),sources:vec![choice(2),choice(1)],..Default::default()},|_|{}).unwrap();
  tone(out.to_str().unwrap(),0.6,880.);tone(out.to_str().unwrap(),3.6,440.);
  let out=d.join(format!("mute-{mode:?}.mp4"));smart_merge("ffmpeg",&[src.clone(),src.clone()],out.to_str().unwrap(),&MergeOptions{mode,hardware:Some(Hardware::cpu()),sources:vec![choice(-1),choice(-1)],..Default::default()},|_|{}).unwrap();silent(out.to_str().unwrap());
 }
 let out=d.join("mixed-mute.mp4");smart_merge("ffmpeg",&[src.clone(),src.clone()],out.to_str().unwrap(),&MergeOptions{mode:Mode::Auto,hardware:Some(Hardware::cpu()),sources:vec![choice(-1),choice(2)],..Default::default()},|_|{}).unwrap();tone(out.to_str().unwrap(),0.6,0.);tone(out.to_str().unwrap(),3.6,880.);
 let existing=d.join("existing.mp4");std::fs::write(&existing,b"keep existing export").unwrap();let r=smart_merge("ffmpeg",&[src],existing.to_str().unwrap(),&MergeOptions{sources:vec![choice(99)],..Default::default()},|_|{});assert!(r.is_err());assert_eq!(std::fs::read(existing).unwrap(),b"keep existing export");std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn cut_split_and_timestamp_repair_use_selected_audio(){
 let d=dir("cut");let src=fixture(&d);
 for selected in [2,-1]{for encode in [false,true]{
  let mut info=probe::probe("ffprobe",&src).unwrap();choice(selected).apply(&mut info).unwrap();
  let out=d.join(format!("cut-{selected}-{encode}.mp4"));let items=[TimelineItem::new(src.clone(),0.5,2.5)];let infos=HashMap::from([(src.clone(),info.clone())]);
  timeline::render_timeline("ffmpeg",&items,&infos,out.to_str().unwrap(),&TimelineOptions{force_encode:encode,..Default::default()},|_|{}).unwrap();
  if selected==-1{silent(out.to_str().unwrap());}else{tone(out.to_str().unwrap(),0.6,880.);}
  let out=d.join(format!("split-{selected}-{encode}.mp4"));let result=split::split_file_to("ffmpeg",&src,&info,SplitBy::Count(2),"mp4",&SplitOptions{force_encode:encode,..Default::default()},Some(out.to_str().unwrap()),|_|{}).unwrap();
  for p in result.outputs {if selected==-1{silent(&p);}else{tone(&p,0.5,880.);}}
 }}
 #[cfg(target_os="macos")] {
  let broken=d.join("broken.mp4");run(&["-v","error","-y","-i",&src,"-map","0","-c","copy","-bsf:v","setts=pts=DTS",broken.to_str().unwrap()]);
  let out=d.join("repaired.mp4");smart_merge("ffmpeg",&[broken.to_string_lossy().into_owned()],out.to_str().unwrap(),&MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),sources:vec![choice(2)],..Default::default()},|_|{}).unwrap();tone(out.to_str().unwrap(),0.6,880.);
 }
 std::fs::remove_dir_all(d).unwrap();
}
