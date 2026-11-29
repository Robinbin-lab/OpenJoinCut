#![cfg(target_os="macos")]
mod support;
use openjoincut_engine::{batch::{self,Input,Settings},probe::SourceOptions,CancelToken,Hardware};
use std::{path::Path,process::Command};
fn run(tool:&str,args:&[&str])->Vec<u8>{let x=Command::new(tool).args(args).output().unwrap();assert!(x.status.success(),"{}",String::from_utf8_lossy(&x.stderr));x.stdout}
fn name(p:&Path)->&str{p.to_str().unwrap()}
fn pictures(p:&str)->Vec<String>{String::from_utf8(run("ffmpeg",&["-v","error","-i",p,"-map","0:v:0","-fps_mode","passthrough","-f","framemd5","-"])).unwrap().lines().filter(|x|!x.starts_with('#')).map(|x|x.rsplit(',').next().unwrap().trim().into()).collect()}
fn audio(p:&str)->serde_json::Value{serde_json::from_slice(&run("ffprobe",&["-v","error","-select_streams","a:0","-show_packets","-show_data_hash","sha256","-show_entries","packet=pts,dts,duration,data_hash,side_data_list","-of","json",p])).unwrap()}
#[test]
fn flat_body_valid_tail_preserves_default_visible_pictures_holds_and_audio(){
 let root=std::env::temp_dir().join(format!("ojc-segment-clock-{}",std::process::id()));support::require_apfs(&root).unwrap();std::fs::create_dir(&root).unwrap();
 let raw=root.join("reference.mp4");let source=root.join("mixed.mp4");
 run("ffmpeg",&["-v","error","-y","-f","lavfi","-i","testsrc2=s=640x360:r=30000/1001:d=15.015","-f","lavfi","-i","sine=f=440:r=48000:d=15.015","-c:v","libx264","-bf","3","-g","150","-keyint_min","150","-sc_threshold","0","-x264-params","open-gop=0","-video_track_timescale","30000","-c:a","aac",name(&raw)]);
 run("ffmpeg",&["-v","error","-y","-i",name(&raw),"-map","0","-c","copy","-bsf:v","setts=pts='if(lt(N,300),DTS,PTS)+gte(N,200)*17':dts='DTS+gte(N,200)*17'","-video_track_timescale","30000",name(&source)]);
 let before=std::fs::read(&source).unwrap();let expected=pictures(name(&source));assert_eq!(expected.len(),448,"fixture must retain two hidden edit-list packets");
 let packets:serde_json::Value=serde_json::from_slice(&run("ffprobe",&["-v","error","-select_streams","v","-show_packets","-show_entries","packet=pts,dts,duration,flags","-of","json",name(&source)])).unwrap();let rows=packets["packets"].as_array().unwrap();assert_eq!(rows.len(),450);assert!(rows[..300].iter().all(|p|p["pts"]==p["dts"]));assert!(rows[300..].iter().any(|p|p["pts"]!=p["dts"]));assert_ne!(rows[199]["duration"],rows[198]["duration"],"fixture must preserve a declared hold");
 // Prove this media fixture still trips the baseline avg-fps clock rule,
 // before the valid-tail boundary; ordinary trimming/remuxing is not enough.
 let meta:serde_json::Value=serde_json::from_slice(&run("ffprobe",&["-v","error","-select_streams","v:0","-show_entries","stream=avg_frame_rate,time_base","-of","json",name(&source)])).unwrap();
 let rational=|key:&str|{let x:Vec<i128>=meta["streams"][0][key].as_str().unwrap().split('/').map(|s|s.parse().unwrap()).collect();(x[0],x[1])};let (fn_,fd)=rational("avg_frame_rate");let (tn,td)=rational("time_base");let first=rows[0]["dts"].as_i64().unwrap() as i128;
 let old_failure=rows.iter().enumerate().position(|(n,p)|{let numerator=n as i128*fd*td;let denominator=fn_*tn;let expected=first+(2*numerator+denominator)/(2*denominator);p["pts"]!=p["dts"]||(p["dts"].as_i64().unwrap() as i128-expected).abs()>1}).unwrap();assert!(old_failure<300,"fixture lost the early average-fps trigger");eprintln!("retained media trigger: baseline rejects packet {old_failure} before mixed tail at 300");
 let input=vec![Input{path:name(&source).into(),source:SourceOptions::default()}];let settings=Settings{preset:"custom".into(),codec:"h264".into(),hw:"cpu".into(),quality:Some(0),skip_target:false,..Default::default()};
 let plan=batch::plan("ffprobe",&input,&settings,"20000101_0101").unwrap();assert_eq!(plan[0].timing_status,"repairable");
 let result=batch::run("ffmpeg",&input,&settings,&Hardware::cpu(),plan,&CancelToken::new(),|_|{}).unwrap();let job=&result[0];
 assert_eq!(job.status,"done","{job:#?}");assert_eq!(pictures(&job.output),expected,"default visible pictures were added, lost or reordered");assert_eq!(audio(&job.output),audio(name(&source)),"AAC packet clock, priming or payload changed");
 let d=job.diagnostics.as_ref().unwrap();let repair=d.timing_repair.as_ref().unwrap();assert_eq!(repair["default_visible_slots"],true);assert_eq!(repair["hidden_packets"],2);assert_eq!(repair["valid_pts_gops"],1);assert!(job.timings_ms.contains_key("repair"));assert!(job.timings_ms.contains_key("total"));
 run("ffmpeg",&["-v","error","-xerror","-err_detect","explode","-i",&job.output,"-map","0:v","-map","0:a","-f","null","-"]);assert_eq!(before,std::fs::read(&source).unwrap());
 // Explicit test-owned files only; unexpected entries are preserved.
 for p in [&raw,&source,Path::new(&job.output)]{std::fs::remove_file(p).unwrap();}std::fs::remove_dir(root).unwrap();
}

#[test]
fn coarse_millisecond_clock_keeps_one_tick_alternation_instead_of_accumulating_drift(){
 use openjoincut_engine::{smart_merge,MergeOptions,Mode};
 let root=std::env::temp_dir().join(format!("ojc-coarse-clock-{}",std::process::id()));support::require_apfs(&root).unwrap();std::fs::create_dir(&root).unwrap();let raw=root.join("reference.mp4");let src=root.join("flat.mp4");let out=root.join("fixed.mp4");
 run("ffmpeg",&["-v","error","-f","lavfi","-i","testsrc2=s=320x180:r=24000/1001:d=6.006","-c:v","libx264","-bf","3","-g","48","-video_track_timescale","1000",name(&raw)]);
 run("ffmpeg",&["-v","error","-i",name(&raw),"-c","copy","-bsf:v","setts=pts=DTS","-video_track_timescale","1000",name(&src)]);
 let table=|p:&Path|->(Vec<i64>,Vec<i64>,(i128,i128)){
  let x:serde_json::Value=serde_json::from_slice(&run("ffprobe",&["-v","error","-select_streams","v:0","-show_streams","-show_packets","-show_entries","stream=time_base:packet=pts,dts,flags","-of","json",name(p)])).unwrap();
  let tb:Vec<i128>=x["streams"][0]["time_base"].as_str().unwrap().split('/').map(|s|s.parse().unwrap()).collect();let rows=x["packets"].as_array().unwrap();let mut pts:Vec<_>=rows.iter().filter(|p|!p["flags"].as_str().unwrap().contains('D')).map(|p|p["pts"].as_i64().unwrap()).collect();pts.sort();(pts,rows.iter().map(|p|p["dts"].as_i64().unwrap()).collect(),(tb[0],tb[1]))
 };
 let (before,decode,tb)=table(&src);let steps:std::collections::HashSet<_>=decode.windows(2).map(|p|p[1]-p[0]).collect();assert_eq!(steps,std::collections::HashSet::from([41,42]));assert_eq!(tb,(1,1000));
 let repaired=smart_merge("ffmpeg",&[name(&src).into()],name(&out),&MergeOptions{mode:Mode::Copy,repair_bframes:true,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();assert_eq!(repaired.diagnostics.unwrap()["default_visible_slots"],true);
 let (after,after_decode,otb)=table(&out);assert_eq!(before.len(),after.len());for(a,b)in before.iter().zip(&after){assert_eq!(*a as i128*tb.0*otb.1,*b as i128*otb.0*tb.1,"display clock was flattened");}
 for(a,b)in decode.windows(2).zip(after_decode.windows(2)){assert_eq!((a[1]-a[0]) as i128*tb.0*otb.1,(b[1]-b[0]) as i128*otb.0*tb.1,"decode intervals changed");}
 assert_eq!(pictures(name(&src)),pictures(name(&out)));run("ffmpeg",&["-v","error","-xerror","-i",name(&out),"-f","null","-"]);
 for p in [&raw,&src,&out]{std::fs::remove_file(p).unwrap();}std::fs::remove_dir(root).unwrap();
}
