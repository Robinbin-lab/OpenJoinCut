#![cfg(target_os="macos")]
use std::{path::{Path,PathBuf},process::Command};
use openjoincut_engine::{smart_merge,MergeOptions,Mode,Hardware,RepairPolicy,CancelToken,MergeError};
fn run(args:&[&str])->Vec<u8>{let r=Command::new("ffmpeg").args(args).output().unwrap();assert!(r.status.success(),"{}",String::from_utf8_lossy(&r.stderr));r.stdout}
fn dir(tag:&str)->PathBuf{let p=std::env::temp_dir().join(format!("ojc-compatible-{}-{tag}",std::process::id()));std::fs::create_dir_all(&p).unwrap();p}
fn fixture(d:&Path,shift:&str,audio:&str,ext:&str)->(String,String){
 let reference=d.join("reference.mp4");let flat=d.join(format!("flat.{ext}"));
 run(&["-v","error","-y","-f","lavfi","-i","testsrc2=s=320x180:r=30:d=4","-f","lavfi","-i","sine=f=440:r=48000:d=4","-c:v","libx264","-bf","3","-g","60","-pix_fmt","yuv420p","-c:a","aac","-ac","2",reference.to_str().unwrap()]);
 let mut args=vec!["-v","error","-y","-i",reference.to_str().unwrap(),"-map","0:v:0","-map","0:a:0","-c:v","copy","-bsf:v","setts=pts=DTS","-c:a",audio];
 if !shift.is_empty(){args.extend(["-bsf:a",shift]);}
 args.push(flat.to_str().unwrap());run(&args);
 (reference.to_string_lossy().into_owned(),flat.to_string_lossy().into_owned())
}
fn opts()->MergeOptions{MergeOptions{repair_bframes:true,mode:Mode::Copy,hardware:Some(Hardware::cpu()),..Default::default()}}
fn packet_hashes(path:&str,stream:&str)->Vec<String>{
 let mut a=vec!["-v","error","-i",path,"-map",stream,"-c","copy"];
 if stream=="0:v:0"{a.extend(["-bsf:v","h264_mp4toannexb,filter_units=pass_types=1-5"]);}
 a.extend(["-f","framehash","-"]);String::from_utf8(run(&a)).unwrap().lines().filter(|l|!l.starts_with('#')).map(|l|l.split(',').nth(5).unwrap().trim().into()).collect()
}
fn audio_timeline(path:&str)->serde_json::Value{
 let r=Command::new("ffprobe").args(["-v","error","-select_streams","a:0","-show_packets","-show_entries","packet=pts,dts,duration:packet_side_data=skip_samples","-of","json",path]).output().unwrap();assert!(r.status.success());serde_json::from_slice(&r.stdout).unwrap()
}
fn pictures(path:&str)->Vec<String>{String::from_utf8(run(&["-v","error","-i",path,"-map","0:v:0","-fps_mode","passthrough","-f","framehash","-"])).unwrap().lines().filter(|l|!l.starts_with('#')).map(|l|l.split(',').nth(5).unwrap().trim().into()).collect()}
fn pcm(path:&str)->Vec<u8>{run(&["-v","error","-i",path,"-map","0:a:0","-c:a","pcm_s16le","-f","hash","-hash","sha256","-"])}
fn decode(path:&str){let x=Command::new("ffmpeg").args(["-v","warning","-i",path,"-f","null","-"]).output().unwrap();assert!(x.status.success());assert!(x.stderr.is_empty(),"{}",String::from_utf8_lossy(&x.stderr));}

#[test]
fn extended_aac_duration_keeps_original_audio_clock_payload_pcm_and_video_order(){
 let d=dir("extended");let(reference,flat)=fixture(&d,"setts=pts='PTS+gte(N,100)*768':dts='DTS+gte(N,100)*768'","copy","mp4");let out=d.join("fixed.mp4");let output=out.to_str().unwrap();
 let r=smart_merge("ffmpeg",&[flat.clone()],output,&opts(),|_|{}).unwrap();let stats=r.diagnostics.unwrap();
 assert_eq!(stats["audio_timeline_preserved"],true);assert_eq!(stats["extended_audio_packets"],1);assert_eq!(stats["requires_encoding"],false);
 for s in ["0:v:0","0:a:0"]{assert_eq!(packet_hashes(&flat,s),packet_hashes(output,s));}
 assert_eq!(audio_timeline(&flat),audio_timeline(output));assert_eq!(pcm(&flat),pcm(output));assert_eq!(pictures(&reference),pictures(output));decode(output);std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn multiple_declared_holds_and_short_edits_are_preserved_without_flattening(){
 let d=dir("holds");let(reference,flat)=fixture(&d,"setts=pts='PTS+gte(N,60)*768+gte(N,110)*384-gte(N,140)*448':dts='DTS+gte(N,60)*768+gte(N,110)*384-gte(N,140)*448'","copy","mp4");let out=d.join("fixed.mp4");
 let r=smart_merge("ffmpeg",&[flat.clone()],out.to_str().unwrap(),&opts(),|_|{}).unwrap();assert_eq!(r.diagnostics.unwrap()["extended_audio_packets"],2);
 assert_eq!(audio_timeline(&flat),audio_timeline(out.to_str().unwrap()));assert_eq!(pictures(&reference),pictures(out.to_str().unwrap()));assert_eq!(pcm(&flat),pcm(out.to_str().unwrap()));decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn non_aac_audio_is_copied_when_the_container_can_store_it(){
 let d=dir("pcm");let(reference,flat)=fixture(&d,"","pcm_alaw","mov");let out=d.join("fixed.mov");
 let r=smart_merge("ffmpeg",&[flat.clone()],out.to_str().unwrap(),&opts(),|_|{}).unwrap();assert_eq!(r.diagnostics.unwrap()["audio_timeline_preserved"],true);
 assert_eq!(packet_hashes(&flat,"0:a:0"),packet_hashes(out.to_str().unwrap(),"0:a:0"));assert_eq!(pcm(&flat),pcm(out.to_str().unwrap()));assert_eq!(pictures(&reference),pictures(out.to_str().unwrap()));decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn audio_encoding_requires_permission_and_preserves_video_packets(){
 let d=dir("audio-fallback");let(reference,flat)=fixture(&d,"","pcm_alaw","mov");let out=d.join("fixed.mp4");std::fs::write(&out,b"previous output").unwrap();
 let e=smart_merge("ffmpeg",&[flat.clone()],out.to_str().unwrap(),&opts(),|_|{}).unwrap_err();assert!(e.to_string().contains("audio_encoding_required"),"{e}");assert_eq!(std::fs::read(&out).unwrap(),b"previous output");
 let mut options=opts();options.repair_policy=RepairPolicy::Audio;
 let r=smart_merge("ffmpeg",&[flat.clone()],out.to_str().unwrap(),&options,|_|{}).unwrap();let stats=r.diagnostics.unwrap();assert_eq!(stats["audio_encoded"],true);assert_eq!(stats["video_encoded"],false);
 assert_eq!(packet_hashes(&flat,"0:v:0"),packet_hashes(out.to_str().unwrap(),"0:v:0"));assert_eq!(pictures(&reference),pictures(out.to_str().unwrap()));decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn complete_encoding_happens_after_safe_order_recovery(){
 let d=dir("full");let(reference,flat)=fixture(&d,"setts=pts='PTS+gte(N,100)*768':dts='DTS+gte(N,100)*768'","copy","mp4");let out=d.join("encoded.mp4");let mut options=opts();options.mode=Mode::Encode;options.repair_policy=RepairPolicy::Full;options.encode.quality=Some(0);
 let r=smart_merge("ffmpeg",&[flat],out.to_str().unwrap(),&options,|_|{}).unwrap();assert_eq!(r.diagnostics.unwrap()["video_encoded"],true);assert_eq!(r.transcoded.len(),1);assert_eq!(pictures(&reference),pictures(out.to_str().unwrap()));decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_late_video_clock_change_stops_even_when_full_encoding_is_allowed(){
 let d=dir("unsafe-video");let(_,flat)=fixture(&d,"","copy","mp4");let bad=d.join("bad.mp4");run(&["-v","error","-y","-i",&flat,"-c","copy","-bsf:v","setts=pts='PTS+gte(N,90)*100':dts='DTS+gte(N,90)*100'",bad.to_str().unwrap()]);let out=d.join("existing.mp4");std::fs::write(&out,b"keep previous").unwrap();let mut options=opts();options.repair_policy=RepairPolicy::Full;
 assert!(smart_merge("ffmpeg",&[bad.to_string_lossy().into_owned()],out.to_str().unwrap(),&options,|_|{}).is_err());assert_eq!(std::fs::read(&out).unwrap(),b"keep previous");std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn compatibility_cancellation_leaves_no_partial_result_or_overwritten_file(){
 let d=dir("cancel");let(_,flat)=fixture(&d,"setts=pts='PTS+gte(N,100)*768':dts='DTS+gte(N,100)*768'","copy","mp4");let out=d.join("existing.mp4");std::fs::write(&out,b"keep previous").unwrap();let token=CancelToken::new();let mut options=opts();options.cancel=Some(token.clone());
 let result=smart_merge("ffmpeg",&[flat],out.to_str().unwrap(),&options,|p|{if p>0.3{token.cancel();}});assert!(matches!(result,Err(MergeError::Cancelled)));assert_eq!(std::fs::read(&out).unwrap(),b"keep previous");assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|f|f.file_name().to_string_lossy().starts_with(".openjoincut-export")));std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn undecodable_audio_never_triggers_a_silent_transcoding_fallback(){
 use std::io::{Seek,SeekFrom,Write};
 let d=dir("corrupt");let(_,flat)=fixture(&d,"setts=pts='PTS+gte(N,100)*768':dts='DTS+gte(N,100)*768'","copy","mp4");
 let x=Command::new("ffprobe").args(["-v","error","-select_streams","a:0","-show_packets","-show_entries","packet=pos,size","-of","json",&flat]).output().unwrap();let x:serde_json::Value=serde_json::from_slice(&x.stdout).unwrap();let pkt=&x["packets"][80];
 let pos=pkt["pos"].as_str().unwrap().parse::<u64>().unwrap();let size=pkt["size"].as_str().unwrap().parse::<usize>().unwrap();
 let mut f=std::fs::OpenOptions::new().write(true).open(&flat).unwrap();f.seek(SeekFrom::Start(pos)).unwrap();f.write_all(&vec![0;size]).unwrap();drop(f);
 let out=d.join("existing.mp4");std::fs::write(&out,b"previous completed file").unwrap();let mut options=opts();options.repair_policy=RepairPolicy::Full;
 assert!(smart_merge("ffmpeg",&[flat],out.to_str().unwrap(),&options,|_|{}).is_err());assert_eq!(std::fs::read(&out).unwrap(),b"previous completed file");std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn delayed_audio_is_not_rebased_to_the_first_video_frame(){
 let d=dir("audio-delay");let(reference,base)=fixture(&d,"","copy","mp4");let flat=d.join("delayed.mp4");
 run(&["-v","error","-y","-i",&base,"-itsoffset","2","-i",&base,"-map","0:v:0","-map","1:a:0","-c","copy",flat.to_str().unwrap()]);
 let out=d.join("fixed.mp4");let r=smart_merge("ffmpeg",&[flat.to_string_lossy().into_owned()],out.to_str().unwrap(),&opts(),|_|{}).unwrap();
 assert_eq!(r.diagnostics.unwrap()["audio_timeline_preserved"],true);assert_eq!(audio_timeline(flat.to_str().unwrap()),audio_timeline(out.to_str().unwrap()));assert_eq!(pcm(flat.to_str().unwrap()),pcm(out.to_str().unwrap()));assert_eq!(pictures(&reference),pictures(out.to_str().unwrap()));decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn multiple_inputs_with_extended_audio_keep_their_internal_holds(){
 let d=dir("multiple-inputs");let(_,flat)=fixture(&d,"setts=pts='PTS+gte(N,100)*768':dts='DTS+gte(N,100)*768'","copy","mp4");let out=d.join("joined.mp4");
 let r=smart_merge("ffmpeg",&[flat.clone(),flat.clone()],out.to_str().unwrap(),&opts(),|_|{}).unwrap();assert_eq!(r.diagnostics.unwrap()["repaired_timestamp_files"],2);
 let expected=packet_hashes(&flat,"0:v:0");assert_eq!(packet_hashes(out.to_str().unwrap(),"0:v:0"),[expected.clone(),expected].concat());
 let clock=audio_timeline(out.to_str().unwrap());let count=clock["packets"].as_array().unwrap().iter().filter(|p|p["duration"]==1792).count();assert_eq!(count,2);assert_eq!(pictures(out.to_str().unwrap()).len(),240);decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn multiple_pcm_inputs_can_encode_only_audio_with_explicit_permission(){
 let d=dir("multiple-pcm");let(_,flat)=fixture(&d,"","pcm_alaw","mov");let out=d.join("joined.mp4");let mut options=opts();options.repair_policy=RepairPolicy::Audio;
 let r=smart_merge("ffmpeg",&[flat.clone(),flat.clone()],out.to_str().unwrap(),&options,|_|{}).unwrap();let stats=r.diagnostics.unwrap();assert_eq!(stats["audio_encoded_files"],2);assert_eq!(stats["video_encoded"],false);
 let expected=packet_hashes(&flat,"0:v:0");assert_eq!(packet_hashes(out.to_str().unwrap(),"0:v:0"),[expected.clone(),expected].concat());assert_eq!(pictures(out.to_str().unwrap()).len(),240);decode(out.to_str().unwrap());std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn intermediate_chapter_probe_is_resolved_only_after_final_chapter_verification() {
    use std::os::unix::fs::PermissionsExt;

    let d = dir("intermediate-chapter-recheck");
    let (_, flat) = fixture(&d, "", "pcm_alaw", "mov");
    let chapters = d.join("chapters.txt");
    std::fs::write(&chapters, ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=4000\ntitle=Test chapter\n").unwrap();
    let source = d.join("with-chapter.mov");
    let source = source.to_str().unwrap();
    run(&["-v", "error", "-i", &flat, "-i", chapters.to_str().unwrap(), "-map", "0:v:0", "-map", "0:a:0",
        "-map_chapters", "1", "-c", "copy", source]);
    let probe = d.join("probe");
    let mut options = opts();
    options.ffprobe = Some(probe.to_string_lossy().into_owned());
    options.repair_policy = RepairPolicy::Audio;
    let inputs = [source.to_owned(), source.to_owned()];
    let probe_script = |extra: &str, final_chapters: &str| {
        std::fs::write(&probe, format!(r#"#!/bin/sh
for last do :; done
if [ "${{last##*/}}" = result.mp4 ] && [ "$3" = -show_chapters ]; then
  {final_chapters}
fi
ffprobe "$@"
status=$?
if [ "${{last##*/}}" = timing_0.mp4 ]; then
  printf '%s\n' '[mov @ test] Referenced QT chapter track not found' >&2
  {extra}
fi
exit "$status"
"#)).unwrap();
        std::fs::set_permissions(&probe, std::fs::Permissions::from_mode(0o700)).unwrap();
    };
    probe_script(":", ":");
    let out = d.join("verified.mp4");
    let result = smart_merge("ffmpeg", &inputs, out.to_str().unwrap(), &options, |_| {}).unwrap();
    let report = &result.diagnostics.unwrap()["operation"];
    assert_eq!(report["final_chapter_recheck"]["verified_chapters"], 2);
    assert_eq!(report["recovered_stages"][0]["run"]["log"]["chapter_reference_error_lines"], 1);
    assert_eq!(report["observed_error"], false);
    assert!(openjoincut_engine::chapters::invalid_references(out.to_str().unwrap()).unwrap().is_empty());
    decode(out.to_str().unwrap());

    let out = d.join("save-conflict.mp4");
    let mut conflict = false;
    let pending = smart_merge("ffmpeg", &inputs, out.to_str().unwrap(), &options, |p| {
        if p >= 0.99 && !conflict {
            std::fs::write(&out, b"existing file").unwrap();
            conflict = true;
        }
    }).unwrap_err();
    let pending = pending.output_pending().expect("preserved completed file");
    let saved = openjoincut_engine::retry_output_save("ffmpeg", pending["path"].as_str().unwrap(), &CancelToken::new()).unwrap();
    assert_eq!(saved["diagnostics"]["operation"]["final_chapter_recheck"]["verified_chapters"], 2);
    assert_eq!(std::fs::read(out).unwrap(), b"existing file");
    decode(saved["output"].as_str().unwrap());

    for (label, extra, final_chapters, error) in [
        ("decode-error", "printf '%s\\n' '[h264 @ test] Error while decoding' >&2", ":", "观察到重要异常"),
        ("missing-chapters", ":", "printf '%s\\n' '{\"chapters\":[]}'; exit 0", "成片章节复查失败"),
    ] {
        probe_script(extra, final_chapters);
        let out = d.join(format!("{label}.mp4"));
        let rejected = smart_merge("ffmpeg", &inputs, out.to_str().unwrap(), &options, |_| {}).unwrap_err();
        assert!(rejected.to_string().contains(error), "{rejected}");
        assert!(!out.exists());
    }
    std::fs::remove_dir_all(d).unwrap();
}
