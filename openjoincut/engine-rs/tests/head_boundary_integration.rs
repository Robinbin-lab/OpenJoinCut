#![cfg(target_os = "macos")]
use std::{path::{Path,PathBuf},process::Command};
use openjoincut_engine::{bframes, smart_merge, CancelToken, MergeError, MergeOptions, Mode, Hardware};

fn run(args:&[&str]) -> Vec<u8> {
    let o=Command::new("ffmpeg").args(args).output().unwrap();
    assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));o.stdout
}
fn folder(tag:&str)->PathBuf {
    let p=std::env::temp_dir().join(format!("ojc-head-{}-{tag}",std::process::id()));
    std::fs::create_dir_all(&p).unwrap();p
}
fn fixture(d:&Path,video_only:bool,late_gap:bool)->(String,String) {
    let raw=d.join("raw.mp4");let reference=d.join("reference.mp4");let flat=d.join("flat.mp4");
    run(&["-v","error","-y","-f","lavfi","-i","testsrc2=s=320x180:r=2997/50:d=4","-f","lavfi","-i","sine=f=440:r=48000:d=4",
        "-c:v","libx264","-bf","3","-g","60","-pix_fmt","yuv420p","-video_track_timescale","11988","-c:a","aac","-ac","2",raw.to_str().unwrap()]);
    let mut args=vec!["-v","error","-y","-i",raw.to_str().unwrap(),"-map","0:v:0"];
    if !video_only {args.extend(["-map","0:a:0","-bsf:a","setts=pts=PTS-1600:dts=DTS-1600"]);}
    args.extend(["-c","copy",reference.to_str().unwrap()]);run(&args);
    let expr=if late_gap {"setts=pts='DTS-if(eq(N,0),52,0)+gte(N,180)*40':dts='DTS-if(eq(N,0),52,0)+gte(N,180)*40'"}
        else {"setts=pts='DTS-if(eq(N,0),52,0)':dts='DTS-if(eq(N,0),52,0)'"};
    run(&["-v","error","-y","-i",reference.to_str().unwrap(),"-map","0:v:0","-map","0:a:0?","-c","copy","-bsf:v",expr,"-video_track_timescale","11988",flat.to_str().unwrap()]);
    (reference.to_string_lossy().into_owned(),flat.to_string_lossy().into_owned())
}
fn options()->MergeOptions {MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()}}
fn payload(path:&str,stream:&str)->Vec<String> {
    let mut args=vec!["-v","error","-i",path,"-map",stream,"-c","copy"];
    if stream=="0:v:0" {args.extend(["-bsf:v","h264_mp4toannexb,filter_units=pass_types=1-5"]);}
    args.extend(["-f","framehash","-"]);
    String::from_utf8(run(&args)).unwrap().lines().filter(|l|!l.starts_with('#')).map(|l|l.split(',').nth(5).unwrap().trim().to_owned()).collect()
}
fn pictures(path:&str)->Vec<String> {
    let data=run(&["-v","error","-i",path,"-map","0:v:0","-pix_fmt","yuv420p","-fps_mode","passthrough","-f","framehash","-"]);
    String::from_utf8(data).unwrap().lines().filter(|l|!l.starts_with('#')).map(|l|l.trim().to_owned()).collect()
}
fn audio(path:&str)->Vec<u8>{run(&["-v","error","-i",path,"-map","0:a:0","-c:a","pcm_s16le","-f","hash","-hash","sha256","-"])}
fn audio_packets(path:&str)->serde_json::Value {
    let o=Command::new("ffprobe").args(["-v","error","-select_streams","a:0","-show_packets","-show_entries","packet=pts,dts,duration:packet_side_data=skip_samples","-of","json",path]).output().unwrap();
    assert!(o.status.success());serde_json::from_slice(&o.stdout).unwrap()
}
fn decode(path:&str){let o=Command::new("ffmpeg").args(["-v","warning","-i",path,"-f","null","-"]).output().unwrap();assert!(o.status.success());assert!(o.stderr.is_empty(),"{}",String::from_utf8_lossy(&o.stderr));}

#[test]
fn edited_head_recovers_reference_picture_order_and_keeps_audio_priming_and_tail(){
    let d=folder("reference");let (reference,flat)=fixture(&d,false,false);let out=d.join("fixed.mp4");let output=out.to_str().unwrap();
    let report=bframes::inspect(&flat).unwrap();assert_eq!(report.status,"repairable");assert!(report.head_boundary);
    let result=smart_merge("ffmpeg",&[flat.clone()],output,&options(),|_|{}).unwrap();
    assert!(result.transcoded.is_empty());assert_eq!(result.diagnostics.unwrap()["head_boundary_files"],1);
    for stream in ["0:v:0","0:a:0"]{assert_eq!(payload(&flat,stream),payload(output,stream));}
    assert_eq!(pictures(&reference),pictures(output),"repaired frames or presentation clock differ from the original healthy CFR reference");
    assert_eq!(audio(&reference),audio(output));assert_eq!(audio(&flat),audio(output));
    assert_eq!(audio_packets(&flat),audio_packets(output),"AAC edit offset, skip_samples, or final duration changed");
    decode(output);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn video_only_edited_head_is_repaired_without_creating_audio(){
    let d=folder("video-only");let (reference,flat)=fixture(&d,true,false);let out=d.join("fixed.mp4");
    smart_merge("ffmpeg",&[flat.clone()],out.to_str().unwrap(),&options(),|_|{}).unwrap();
    assert_eq!(pictures(&reference),pictures(out.to_str().unwrap()));assert_eq!(payload(&flat,"0:v:0"),payload(out.to_str().unwrap(),"0:v:0"));
    assert!(audio_packets(out.to_str().unwrap())["packets"].as_array().unwrap().is_empty());decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn edited_head_keeps_a_declared_later_video_hold_and_default_visible_pictures(){
    let d=folder("late-gap");let (_,flat)=fixture(&d,false,true);let out=d.join("fixed.mp4");
    assert_eq!(bframes::inspect(&flat).unwrap().status,"repairable");
    let result=smart_merge("ffmpeg",&[flat.clone()],out.to_str().unwrap(),&options(),|_|{}).unwrap();
    assert_eq!(result.diagnostics.unwrap()["default_visible_slots"],true);
    let hashes=|p:&str|pictures(p).iter().map(|line|line.rsplit(',').next().unwrap().trim().to_owned()).collect::<Vec<_>>();
    assert_eq!(hashes(&flat),hashes(out.to_str().unwrap()));
    assert_eq!(audio_packets(&flat),audio_packets(out.to_str().unwrap()));decode(out.to_str().unwrap());
    assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|e|e.file_name().to_string_lossy().starts_with(".openjoincut-export")));std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn edited_head_preserves_a_declared_audio_extension_without_normalizing_it(){
    let d=folder("audio-gap");let (_,flat)=fixture(&d,false,false);let gap=d.join("gap.mp4");let out=d.join("existing.mp4");
    run(&["-v","error","-y","-i",&flat,"-map","0:v:0","-map","0:a:0","-c","copy","-bsf:a","setts=pts='PTS+gte(N,150)*48':dts='DTS+gte(N,150)*48'",gap.to_str().unwrap()]);
    std::fs::write(&out,b"previous output").unwrap();
    let result=smart_merge("ffmpeg",&[gap.to_string_lossy().into_owned()],out.to_str().unwrap(),&options(),|_|{}).unwrap();
    assert_eq!(result.diagnostics.unwrap()["audio_timeline_preserved"],true);
    assert_eq!(audio_packets(gap.to_str().unwrap()),audio_packets(out.to_str().unwrap()));
    assert_eq!(audio(gap.to_str().unwrap()),audio(out.to_str().unwrap()));decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn multiple_edited_heads_keep_video_and_require_permission_for_partial_audio_preroll(){
    let d=folder("multi");let (_,flat)=fixture(&d,false,false);let out=d.join("joined.mp4");
    let error=smart_merge("ffmpeg",&[flat.clone(),flat.clone()],out.to_str().unwrap(),&options(),|_|{}).unwrap_err();assert!(error.to_string().contains("audio_timing"));assert!(!out.exists());
    let mut opts=options();opts.repair_policy=openjoincut_engine::RepairPolicy::Audio;opts.no_overwrite=true;
    std::fs::write(&out,b"another output").unwrap();
    let occupied=smart_merge("ffmpeg",&[flat.clone(),flat.clone()],out.to_str().unwrap(),&opts,|_|{}).unwrap_err();
    assert!(occupied.to_string().contains("输出文件已存在"),"{occupied}");
    assert_eq!(std::fs::read(&out).unwrap(),b"another output");
    std::fs::remove_file(&out).unwrap();
    let result=smart_merge("ffmpeg",&[flat.clone(),flat.clone()],out.to_str().unwrap(),&opts,|_|{}).unwrap();
    assert!(result.transcoded.is_empty());let diag=result.diagnostics.unwrap();assert_eq!(diag["route"],"repair-then-copy-concat");assert_eq!(diag["requires_encoding"],true);assert_eq!(diag["repaired_timestamp_files"],2);assert_eq!(diag["audio_encoded_files"],2);assert_eq!(diag["video_encoded"],false);
    let expected=payload(&flat,"0:v:0");assert_eq!(payload(out.to_str().unwrap(),"0:v:0"),[expected.clone(),expected].concat());
    assert_eq!(pictures(out.to_str().unwrap()).len(),480);decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn edited_head_repair_precedes_requested_encoding(){
    let d=folder("encode");let (_,flat)=fixture(&d,false,false);let reference=d.join("copy.mp4");let out=d.join("encoded.mp4");
    smart_merge("ffmpeg",&[flat.clone()],reference.to_str().unwrap(),&options(),|_|{}).unwrap();
    let mut opts=options();opts.mode=Mode::Encode;opts.encode.quality=Some(0);
    let result=smart_merge("ffmpeg",&[flat],out.to_str().unwrap(),&opts,|_|{}).unwrap();
    assert_eq!(result.diagnostics.unwrap()["repaired_timestamp_files"],1);assert_eq!(result.transcoded.len(),1);
    let a=pictures(reference.to_str().unwrap());let b=pictures(out.to_str().unwrap());
    let hashes=|rows:Vec<String>|rows.into_iter().map(|l|l.split(',').nth(5).unwrap().trim().to_owned()).collect::<Vec<_>>();
    assert_eq!(hashes(a),hashes(b));decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn cancelling_edited_head_repair_preserves_existing_output(){
    let d=folder("cancel");let (_,flat)=fixture(&d,false,false);let out=d.join("existing.mp4");std::fs::write(&out,b"old output").unwrap();
    let token=CancelToken::new();let mut opts=options();opts.cancel=Some(token.clone());
    let result=smart_merge("ffmpeg",&[flat],out.to_str().unwrap(),&opts,|p|{if p>0.1{token.cancel();}});
    assert!(matches!(result,Err(MergeError::Cancelled)));assert_eq!(std::fs::read(&out).unwrap(),b"old output");std::fs::remove_dir_all(d).unwrap();
}
