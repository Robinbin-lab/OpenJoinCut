#![cfg(target_os="macos")]
use std::{path::{Path,PathBuf},process::Command};
use openjoincut_engine::{smart_merge,MergeOptions,Mode,Hardware,CancelToken,MergeError};
fn run(args:&[&str]) { let o=Command::new("ffmpeg").args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr)); }
fn dir(tag:&str)->PathBuf { let p=std::env::temp_dir().join(format!("ob_direct_{}_{tag}",std::process::id()));std::fs::create_dir_all(&p).unwrap();p }
fn probe(p:&Path)->serde_json::Value { let o=Command::new("ffprobe").args(["-v","error","-show_streams","-show_chapters","-show_format","-of","json"]).arg(p).output().unwrap();assert!(o.status.success());serde_json::from_slice(&o.stdout).unwrap() }
fn fixture(d:&Path,broken:bool)->String {
 let raw=d.join("raw.mp4");let meta=d.join("chapters.txt");let p=d.join("source.mp4");
 std::fs::write(&meta,";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=4000\ntitle=Chapter = 一\n").unwrap();
 run(&["-v","error","-y","-f","lavfi","-i","testsrc2=s=320x240:r=30:d=4","-f","lavfi","-i","sine=f=440:r=48000:d=4","-vf","setsar=4/3","-c:v","libx264","-bf","3","-g","30","-pix_fmt","yuv420p","-c:a","aac","-ac","2",raw.to_str().unwrap()]);
 let mut args=vec!["-v","error","-y","-i",raw.to_str().unwrap(),"-f","ffmetadata","-i",meta.to_str().unwrap(),"-map","0:v:0","-map","0:a:0","-map_chapters","1","-c","copy","-aspect","4:3"];
 if broken { args.extend(["-bsf:v","setts=pts=DTS"]); }
 args.push(p.to_str().unwrap());run(&args);p.to_string_lossy().into_owned()
}
fn hashes(p:&str,stream:&str)->Vec<String>{
 let mut c=Command::new("ffmpeg");c.args(["-v","error","-i",p,"-map",stream,"-c","copy"]);
 if stream=="0:v:0"{c.args(["-bsf:v","h264_mp4toannexb,filter_units=pass_types=1-5"]);}
 let o=c.args(["-f","framehash","-"]).output().unwrap();assert!(o.status.success());String::from_utf8_lossy(&o.stdout).lines().filter(|l|!l.starts_with('#')).filter_map(|l|l.split(',').nth(5).map(|x|x.trim().to_string())).collect()
}
#[test]
fn broken_b_frame_timing_is_repaired_without_recoding_and_chapters_sar_survive(){
 let d=dir("repair");let src=fixture(&d,true);let out=d.join("joined.mp4");
 let r=smart_merge("ffmpeg",&[src.clone(),src.clone()],out.to_str().unwrap(),&MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();
 assert_eq!(r.diagnostics.as_ref().unwrap()["route"],"repair-then-copy-concat");assert_eq!(r.diagnostics.as_ref().unwrap()["repaired_timestamp_files"],2);
 let meta=probe(&out);assert_eq!(meta["chapters"].as_array().unwrap().len(),2);assert_eq!(meta["streams"][0]["sample_aspect_ratio"],"1:1");
 for stream in ["0:v:0","0:a:0"]{let h=hashes(&src,stream);let next=if stream=="0:a:0"{h[1..].to_vec()}else{h.clone()};let all=[h,next].concat();assert_eq!(hashes(out.to_str().unwrap(),stream),all,"payload changed (only the following clip's AAC preroll may be omitted): {stream}");}
 let o=Command::new("ffprobe").args(["-v","error","-select_streams","v:0","-show_frames","-show_entries","frame=pts_time,sample_aspect_ratio","-of","json"]).arg(&out).output().unwrap();
 let frames:serde_json::Value=serde_json::from_slice(&o.stdout).unwrap();let ts:Vec<f64>=frames["frames"].as_array().unwrap().iter().map(|v|v["pts_time"].as_str().unwrap().parse().unwrap()).collect();
 assert!(frames["frames"].as_array().unwrap().iter().all(|f|f["sample_aspect_ratio"]=="1:1"),"decoded SPS aspect ratio differs from container");
 assert_eq!(ts.len(),240);assert!(ts.windows(2).all(|p|p[1]>p[0]&&(p[1]-p[0])<0.035),"presentation clock has a gap or reversal");
 let decoded=Command::new("ffmpeg").args(["-v","warning","-i",out.to_str().unwrap(),"-map","0:v:0","-map","0:a:0","-fps_mode","passthrough","-f","null","-"]).output().unwrap();assert!(decoded.status.success());assert!(decoded.stderr.is_empty(),"{}",String::from_utf8_lossy(&decoded.stderr));
 std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn healthy_b_frame_timestamps_are_not_repaired_and_mov_mkv_work(){
 let d=dir("healthy");let src=fixture(&d,false);
 for ext in ["mp4","mov","mkv"]{let out=d.join(format!("normal.{ext}"));let r=smart_merge("ffmpeg",&[src.clone(),src.clone()],out.to_str().unwrap(),&MergeOptions{mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();
 assert_eq!(r.diagnostics.unwrap()["repaired_timestamp_files"],0);assert_eq!(probe(&out)["chapters"].as_array().unwrap().len(),2);
 let h=hashes(&src,"0:v:0");assert_eq!(hashes(out.to_str().unwrap(),"0:v:0"),[h.clone(),h].concat());}
 std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn cancel_direct_job_preserves_existing_output_and_cleans_staging(){
 let d=dir("cancel");let src=fixture(&d,false);let out=d.join("existing.mp4");std::fs::write(&out,b"existing output").unwrap();let token=CancelToken::new();
 let r=smart_merge("ffmpeg",&[src.clone(),src],out.to_str().unwrap(),&MergeOptions{mode:Mode::Copy,hardware:Some(Hardware::cpu()),cancel:Some(token.clone()),..Default::default()},|p|{if p>0.1{token.cancel();}});
 assert!(matches!(r,Err(MergeError::Cancelled)));assert_eq!(std::fs::read(&out).unwrap(),b"existing output");assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|x|x.file_name().to_string_lossy().starts_with(".openjoincut-export")));
 std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn chapters_longer_than_an_hour_keep_quicktime_track_times() {
 let d=dir("long_chapters");let src=fixture(&d,false);let long=d.join("long.mp4");let meta=d.join("long-chapters.txt");
 // Stretch packet clocks, not pixels: a tiny fixture exercises a > 1 hour chapter.
 std::fs::write(&meta,";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=4000000\ntitle=Long chapter\n").unwrap();
 run(&["-v","error","-y","-itsscale","1000","-i",&src,"-f","ffmetadata","-i",meta.to_str().unwrap(),"-map","0:v:0","-map","0:a:0","-map_chapters","1","-c","copy","-movie_timescale","1000",long.to_str().unwrap()]);
 let out=d.join("long-joined.mp4");
 smart_merge("ffmpeg",&[long.to_string_lossy().into_owned(),long.to_string_lossy().into_owned()],out.to_str().unwrap(),&MergeOptions{mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();
 let metadata=probe(&out);let chapters=metadata["chapters"].as_array().unwrap();assert_eq!(chapters.len(),2);
 let end=chapters[0]["end_time"].as_str().unwrap().parse::<f64>().unwrap();assert!(end>3900.0&&end<4001.0,"long chapter truncated: {end}");
 let chapter_stream=metadata["streams"].as_array().unwrap().iter().find(|s|s["codec_type"]=="data").unwrap();
 let tick=chapter_stream["time_base"].as_str().unwrap().split('/').map(|s|s.parse::<f64>().unwrap()).collect::<Vec<_>>();
 assert!(tick[0]/tick[1]<=0.001,"chapter clock is too coarse");
 assert!(chapter_stream["duration"].as_str().unwrap().parse::<f64>().unwrap()>7800.0);
 std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn declared_mid_file_hold_is_preserved_without_inventing_a_cfr_clock() {
 let d=dir("bad_clock");let raw=d.join("raw.mp4");let src=d.join("broken.mp4");let out=d.join("fixed.mp4");
 run(&["-v","error","-y","-f","lavfi","-i","testsrc2=s=160x90:r=30:d=8","-c:v","libx264","-bf","3","-g","30",raw.to_str().unwrap()]);
 run(&["-v","error","-y","-i",raw.to_str().unwrap(),"-c","copy","-bsf:v","setts=pts='DTS+gte(N,180)*40':dts='DTS+gte(N,180)*40'",src.to_str().unwrap()]);
 let original=std::fs::read(&src).unwrap();
 let result=smart_merge("ffmpeg",&[src.to_string_lossy().into_owned()],out.to_str().unwrap(),&MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{});
 let stats=result.unwrap().diagnostics.unwrap();assert_eq!(stats["default_visible_slots"],true);
 assert_eq!(hashes(src.to_str().unwrap(),"0:v:0"),hashes(out.to_str().unwrap(),"0:v:0"));
 let clock=|path:&Path|{let o=Command::new("ffprobe").args(["-v","error","-select_streams","v:0","-show_packets","-show_entries","packet=pts,duration,flags","-of","json"]).arg(path).output().unwrap();let x:serde_json::Value=serde_json::from_slice(&o.stdout).unwrap();let mut slots:Vec<_>=x["packets"].as_array().unwrap().iter().filter(|p|!p["flags"].as_str().unwrap().contains('D')).map(|p|(p["pts"].as_i64().unwrap(),p["duration"].as_i64().unwrap())).collect();slots.sort();slots};
 // MP4 stts describes decode durations. After POC correction a packet duration
 // need not belong to the same presentation slot; sorted PTS must retain the hold.
 assert_eq!(clock(&src).iter().map(|x|x.0).collect::<Vec<_>>(),clock(&out).iter().map(|x|x.0).collect::<Vec<_>>(),"declared presentation positions/hold changed");
 assert_eq!(std::fs::read(&src).unwrap(),original);
 assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|x|x.file_name().to_string_lossy().starts_with(".openjoincut-export")));
 std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn compatible_hevc_keeps_chapters_and_copies_picture_payloads() {
 let d=dir("hevc");let avc=fixture(&d,false);let src=d.join("hevc.mp4");let out=d.join("joined.mp4");
 run(&["-v","error","-y","-i",&avc,"-c:v","libx265","-preset","ultrafast","-x265-params","log-level=error:pools=2","-c:a","copy","-tag:v","hvc1",src.to_str().unwrap()]);
 assert_eq!(openjoincut_engine::bframes::inspect(src.to_str().unwrap()).unwrap().status,"unsupported");
 let result=smart_merge("ffmpeg",&[src.to_string_lossy().into_owned(),src.to_string_lossy().into_owned()],out.to_str().unwrap(),&MergeOptions{mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();
 assert!(result.transcoded.is_empty());assert_eq!(result.diagnostics.unwrap()["route"],"direct-remux");
 let metadata=probe(&out);assert_eq!(metadata["chapters"].as_array().unwrap().len(),2);assert_eq!(metadata["streams"][0]["codec_name"],"hevc");
 assert_eq!(metadata["streams"][0]["codec_tag_string"],"hvc1");
 let mixed_source=d.join("hev1.mp4");
 run(&["-v","error","-y","-i",src.to_str().unwrap(),"-map","0:v:0","-map","0:a:0",
       "-c","copy","-tag:v","hev1",mixed_source.to_str().unwrap()]);
 let mixed_output=d.join("mixed.mp4");
 let mixed=smart_merge("ffmpeg",&[src.to_string_lossy().into_owned(),mixed_source.to_string_lossy().into_owned()],
     mixed_output.to_str().unwrap(),&MergeOptions{mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{});
 #[cfg(target_os="macos")]
 {
  assert!(mixed.err().unwrap().to_string().contains("高速模式不可用"));
  assert!(!mixed_output.exists());
 }
 #[cfg(not(target_os="macos"))]
 {
  assert!(mixed.unwrap().transcoded.is_empty());
  assert_eq!(probe(&mixed_output)["streams"][0]["codec_tag_string"],"hev1");
 }
 let hevc_hashes=|path:&Path| {
  let o=Command::new("ffmpeg").args(["-v","error","-i",path.to_str().unwrap(),"-map","0:v:0","-c","copy","-bsf:v","hevc_mp4toannexb,filter_units=pass_types=0-31","-f","framehash","-"]).output().unwrap();assert!(o.status.success());
  String::from_utf8_lossy(&o.stdout).lines().filter(|l|!l.starts_with('#')).filter_map(|l|l.split(',').nth(5).map(|h|h.trim().to_string())).collect::<Vec<_>>()
 };
 let h=hevc_hashes(&src);assert_eq!(hevc_hashes(&out),[h.clone(),h].concat());
 let o=Command::new("ffmpeg").args(["-v","warning","-i",out.to_str().unwrap(),"-f","null","-"]).output().unwrap();assert!(o.status.success());assert!(o.stderr.is_empty(),"{}",String::from_utf8_lossy(&o.stderr));
 std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn timing_inspection_distinguishes_normal_b_frames_and_opt_in_repair() {
 let d=dir("inspection");let src=fixture(&d,false);
 let clear=openjoincut_engine::bframes::inspect(&src).unwrap();
 assert_eq!(clear.status,"no_issue");assert!(clear.b_frames>0);assert!(!clear.anomaly);
 let src=fixture(&d,true);
 let broken=openjoincut_engine::bframes::inspect(&src).unwrap();
 assert_eq!(broken.status,"repairable");assert!(broken.anomaly && broken.reordered_frames>0);
 let out=d.join("unchecked.mp4");
 let result=smart_merge("ffmpeg",&[src.clone()],out.to_str().unwrap(),&MergeOptions{mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();
 let diag=result.diagnostics.unwrap();assert_eq!(diag["repaired_timestamp_files"],0);assert_eq!(diag["detected_timestamp_files"],1);
 let unchecked=openjoincut_engine::bframes::inspect(out.to_str().unwrap()).unwrap();assert!(unchecked.anomaly,"unchecked unexpectedly repaired timestamps");
 for stream in ["0:v:0","0:a:0"]{assert_eq!(hashes(&src,stream),hashes(out.to_str().unwrap(),stream));}
 assert!(openjoincut_engine::bframes::inspect(d.join("missing.mp4").to_str().unwrap()).is_err());
 std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn repair_precedes_encoding_and_preserves_decoded_picture_order() {
 let d=dir("repair_encode");let src=fixture(&d,true);let reference=d.join("fixed.mp4");let out=d.join("encoded.mp4");
 let mut opts=MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()};
 smart_merge("ffmpeg",&[src.clone()],reference.to_str().unwrap(),&opts,|_|{}).unwrap();
 opts.mode=Mode::Encode;opts.encode.quality=Some(0);
 let result=smart_merge("ffmpeg",&[src],out.to_str().unwrap(),&opts,|_|{}).unwrap();
 assert_eq!(result.diagnostics.as_ref().unwrap()["repaired_timestamp_files"],1);
 assert_eq!(result.diagnostics.as_ref().unwrap()["requires_encoding"],true);
 assert_eq!(result.transcoded.len(),1);
 let frames=|path:&Path|{let o=Command::new("ffmpeg").args(["-v","error","-i",path.to_str().unwrap(),"-an","-pix_fmt","yuv420p","-fps_mode","passthrough","-f","framehash","-"]).output().unwrap();assert!(o.status.success());String::from_utf8_lossy(&o.stdout).lines().filter(|l|!l.starts_with('#')).filter_map(|l|l.split(',').nth(5).map(|s|s.trim().to_string())).collect::<Vec<_>>()};
 let expected=frames(&reference);let actual=frames(&out);
 // The audio-clock reconciliation can repeat one picture when converting back to exact 30 fps.
 let mut unique = actual.clone();unique.dedup();assert_eq!(unique.len(),expected.len());
 assert!(unique.iter().zip(&expected).all(|(a,b)|a==b),"encoding used broken presentation order");
 std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn he_aac_clock_is_derived_from_decoded_sample_rate_without_recoding() {
 let d=dir("he_aac");let base=fixture(&d,false);
 for (profile,rate,bitrate) in [(4,44100,48000),(28,48000,32000)] {
  let healthy=d.join(format!("he-{profile}.mp4"));let broken=d.join(format!("flat-{profile}.mp4"));let out=d.join(format!("fixed-{profile}.mp4"));
  // AudioToolbox generates only synthetic sine audio. SBR doubles samples per
  // access unit; HE-AAC v2 also exercises parametric stereo.
  run(&["-v","error","-y","-i",&base,"-c:v","copy","-c:a","aac_at","-profile:a",&profile.to_string(),"-ar",&rate.to_string(),"-ac","2","-b:a",&bitrate.to_string(),healthy.to_str().unwrap()]);
  assert!(probe(&healthy)["streams"][1]["profile"].as_str().unwrap().contains("HE-AAC"));
  assert_eq!(openjoincut_engine::bframes::inspect(healthy.to_str().unwrap()).unwrap().status,"no_issue");
  run(&["-v","error","-y","-i",healthy.to_str().unwrap(),"-map","0:v:0","-map","0:a:0","-c","copy","-bsf:v","setts=pts=DTS",broken.to_str().unwrap()]);
  assert_eq!(openjoincut_engine::bframes::inspect(broken.to_str().unwrap()).unwrap().status,"repairable");
  let input=broken.to_string_lossy().into_owned();
  let mut options=MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()};
  let result=smart_merge("ffmpeg",std::slice::from_ref(&input),out.to_str().unwrap(),&options,|_|{}).unwrap();
  assert_eq!(result.diagnostics.unwrap()["repaired_timestamp_files"],1);
  for stream in ["0:v:0","0:a:0"]{assert_eq!(hashes(&input,stream),hashes(out.to_str().unwrap(),stream));}
  let original=probe(&broken);let audio_duration=original["streams"][1]["duration"].as_str().unwrap().parse::<f64>().unwrap();
  let single=probe(&out);assert!((single["streams"][0]["duration"].as_str().unwrap().parse::<f64>().unwrap()-4.0).abs()<0.0001);assert!((single["streams"][1]["duration"].as_str().unwrap().parse::<f64>().unwrap()-audio_duration).abs()<0.0001);
  // HE-AAC's second preroll packet straddles the audible boundary. MP4
  // cannot represent its per-clip trim at a join; require audio permission.
  let err=smart_merge("ffmpeg",&[input.clone(),input.clone()],out.to_str().unwrap(),&options,|_|{}).unwrap_err();assert!(err.to_string().contains("audio_timing"),"{err}");
  options.repair_policy=openjoincut_engine::RepairPolicy::Audio;
  let joined=smart_merge("ffmpeg",&[input.clone(),input.clone()],out.to_str().unwrap(),&options,|_|{}).unwrap();assert_eq!(joined.diagnostics.unwrap()["audio_encoded_files"],2);
  let h=hashes(&input,"0:v:0");assert_eq!(hashes(out.to_str().unwrap(),"0:v:0"),[h.clone(),h].concat());
  let joined_meta=probe(&out);let vd=joined_meta["streams"][0]["duration"].as_str().unwrap().parse::<f64>().unwrap();let ad=joined_meta["streams"][1]["duration"].as_str().unwrap().parse::<f64>().unwrap();assert!((vd-(audio_duration+4.0)).abs()<0.04 && (ad-2.0*audio_duration).abs()<0.04,"audio-only compatibility changed clip clocks: {vd}, {ad}");
  run(&["-v","error","-i",out.to_str().unwrap(),"-map","0:v:0","-map","0:a:0","-f","null","-"]);
 }
 std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn video_only_flattened_pts_remain_repairable() {
 let d=dir("video_only");let base=fixture(&d,true);let src=d.join("video.mp4");let out=d.join("fixed.mp4");
 run(&["-v","error","-y","-i",&base,"-map","0:v:0","-c","copy",src.to_str().unwrap()]);
 assert_eq!(openjoincut_engine::bframes::inspect(src.to_str().unwrap()).unwrap().status,"repairable");
 smart_merge("ffmpeg",&[src.to_string_lossy().into_owned()],out.to_str().unwrap(),&MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();
 assert_eq!(hashes(src.to_str().unwrap(),"0:v:0"),hashes(out.to_str().unwrap(),"0:v:0"));
 assert!(!openjoincut_engine::bframes::inspect(out.to_str().unwrap()).unwrap().anomaly);
 std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn declared_aac_clock_extension_is_preserved_instead_of_rejected() {
 let d=dir("audio_discontinuity");let base=fixture(&d,true);let src=d.join("audio-gap.mp4");let out=d.join("existing.mp4");
 run(&["-v","error","-y","-i",&base,"-map","0:v:0","-map","0:a:0","-c","copy","-bsf:a","setts=pts='PTS+gte(N,160)*48':dts='DTS+gte(N,160)*48'",src.to_str().unwrap()]);
 std::fs::write(&out,b"previous completed export").unwrap();
 let result=smart_merge("ffmpeg",&[src.to_string_lossy().into_owned()],out.to_str().unwrap(),&MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();
 assert_eq!(result.diagnostics.unwrap()["audio_timeline_preserved"],true);
 let clock=|p:&Path|{let x=Command::new("ffprobe").args(["-v","error","-select_streams","a:0","-show_packets","-show_entries","packet=pts,dts,duration:packet_side_data=skip_samples","-of","json"]).arg(p).output().unwrap();serde_json::from_slice::<serde_json::Value>(&x.stdout).unwrap()};
 assert_eq!(clock(&src),clock(&out),"the declared one millisecond extension must not be closed");
 assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|x|x.file_name().to_string_lossy().starts_with(".openjoincut-export")));
 std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn continuous_short_aac_packet_inside_track_is_repaired_losslessly() {
 let d=dir("short_aac");let base=fixture(&d,true);let src=d.join("short.mp4");let out=d.join("fixed.mp4");
 // A splice edit shortens packet 159 to 576 samples; packet 160 starts at
 // its actual end. This is continuous, unlike the deliberate gap above.
 run(&["-v","error","-y","-i",&base,"-map","0:v:0","-map","0:a:0","-c","copy","-bsf:a","setts=pts='PTS-gte(N,160)*448':dts='DTS-gte(N,160)*448'",src.to_str().unwrap()]);
 assert_eq!(openjoincut_engine::bframes::inspect(src.to_str().unwrap()).unwrap().status,"repairable");
 let r=smart_merge("ffmpeg",&[src.to_string_lossy().into_owned()],out.to_str().unwrap(),&MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()},|_|{}).unwrap();
 assert_eq!(r.diagnostics.as_ref().unwrap()["short_audio_packets"],1);
 assert_eq!(r.diagnostics.as_ref().unwrap()["repaired_timestamp_files"],1);
 for stream in ["0:v:0","0:a:0"]{assert_eq!(hashes(src.to_str().unwrap(),stream),hashes(out.to_str().unwrap(),stream));}
 let packets=|p:&Path|{let o=Command::new("ffprobe").args(["-v","error","-select_streams","a:0","-show_packets","-show_entries","packet=pts,duration","-of","json"]).arg(p).output().unwrap();let v:serde_json::Value=serde_json::from_slice(&o.stdout).unwrap();v["packets"].as_array().unwrap().iter().map(|p|(p["pts"].as_i64().unwrap(),p["duration"].as_i64().unwrap())).collect::<Vec<_>>()};
 let source=packets(&src);let fixed=packets(&out);assert_eq!(source.len(),fixed.len());
 assert!(fixed.iter().any(|(_,duration)|*duration==576));
 assert!(fixed.windows(2).all(|p|p[1].0==p[0].0+p[0].1),"short edit produced an audio gap or overlap");
 for (s,f) in source.iter().zip(&fixed).take(source.len()-1){assert_eq!(s.1,f.1);assert_eq!(s.0-source[0].0,f.0-fixed[0].0);}
 let o=Command::new("ffmpeg").args(["-v","warning","-i",out.to_str().unwrap(),"-map","0:v:0","-map","0:a:0","-f","null","-"]).output().unwrap();assert!(o.status.success());assert!(o.stderr.is_empty(),"{}",String::from_utf8_lossy(&o.stderr));
 std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn video_without_b_frames_is_not_a_timing_anomaly() {
 let d=dir("no_b");let src=d.join("source.mp4");
 run(&["-v","error","-y","-f","lavfi","-i","testsrc2=s=160x90:r=30:d=1","-c:v","libx264","-bf","0",src.to_str().unwrap()]);
 let report=openjoincut_engine::bframes::inspect(src.to_str().unwrap()).unwrap();
 assert_eq!(report.status,"no_issue");assert_eq!(report.b_frames,0);assert!(!report.anomaly);
 std::fs::remove_dir_all(d).unwrap();
}
