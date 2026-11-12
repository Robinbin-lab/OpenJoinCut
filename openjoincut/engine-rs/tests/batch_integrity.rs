//! Explicit APFS synthetic regression. No private media and no NTFS writes.
use openjoincut_engine::{batch::{self, Input, Settings}, CancelToken, Hardware};
use std::{path::{Path,PathBuf},process::Command};
fn run(bin:&str,args:&[&str])->Vec<u8>{let o=Command::new(bin).args(args).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));o.stdout}
fn root()->PathBuf{let b=PathBuf::from(std::env::var_os("OPENJOINCUT_TEST_DIR").expect("explicit APFS test root"));openjoincut_engine::fs_policy::ensure_mutation_allowed(&b).unwrap();let r=b.join(format!("integrity-{}",openjoincut_engine::control::nonce()));std::fs::create_dir(&r).unwrap();r}
fn input(r:&Path)->PathBuf{let p=r.join("clean error name.mp4");run("ffmpeg",&["-v","error","-f","lavfi","-i","testsrc2=s=320x180:r=30:d=4","-f","lavfi","-i","sine=f=440:r=48000:d=4","-c:v","libx264","-preset","ultrafast","-threads","2","-g","30","-bf","2","-c:a","aac","-shortest",p.to_str().unwrap()]);p}
fn damaged(p:&Path,out:&Path,video:bool,audio:bool){let data=run("ffprobe",&["-v","error","-show_packets","-of","json",p.to_str().unwrap()]);let v:serde_json::Value=serde_json::from_slice(&data).unwrap();let mut bytes=std::fs::read(p).unwrap();for (yes,kind) in [(video,"video"),(audio,"audio")]{if !yes{continue;}let packet=v["packets"].as_array().unwrap().iter().find(|p|p["codec_type"]==kind&&p["pts_time"].as_str().unwrap().parse::<f64>().unwrap()>2.1).unwrap();let pos=packet["pos"].as_str().unwrap().parse::<usize>().unwrap();let size=packet["size"].as_str().unwrap().parse::<usize>().unwrap();if kind=="video"{bytes[pos..pos+4].copy_from_slice(&[0x7f,0xff,0xff,0xff]);}else{bytes[pos..pos+size].fill(0xff);}}
std::fs::write(out,bytes).unwrap();}
fn settings(r:&Path)->Settings{let out=r.join("output");std::fs::create_dir_all(&out).unwrap();Settings{preset:"custom".into(),codec:"h264".into(),hw:"cpu".into(),threads:Some(2),folder:out.to_string_lossy().into(),skip_target:false,repair_bframes:Some(false),..Default::default()}}
fn inputs(p:&[PathBuf])->Vec<Input>{p.iter().map(|p|Input{path:p.to_string_lossy().into(),source:Default::default()}).collect()}
#[test]
fn product_light_checks_do_not_claim_external_integrity_and_do_not_hide_observed_damage(){
 let r=root();let clean=input(&r);let video=r.join("source-damaged.mp4");let audio=r.join("audio-invalid.mp4");damaged(&clean,&video,true,false);damaged(&clean,&audio,false,true);
 let sources=inputs(&[video,audio,clean]);let s=settings(&r);let plan=batch::plan("ffprobe",&sources,&s,"20261112_1500").unwrap();let mut stages=vec![];
 let jobs=batch::run("ffmpeg",&sources,&s,&Hardware::cpu(),plan,&CancelToken::new(),|e|stages.push(e.job.stage)).unwrap();
 assert_eq!(jobs.iter().map(|j|j.status.as_str()).collect::<Vec<_>>(),["source_damaged","done","done"]);
 assert!(!Path::new(&jobs[0].output).exists());assert!(Path::new(&jobs[0].retained_output).is_file());assert!(batch::retry_save_with("ffmpeg",jobs[0].clone(),&sources).is_err());
 for j in &jobs[1..]{assert!(j.diagnostics.as_ref().unwrap().basic_checks_passed);assert!(Path::new(&j.output).is_file());let value=serde_json::to_value(j).unwrap();assert!(value["diagnostics"].get("full_decode_verified").is_none());}
 assert!(!stages.iter().any(|s|s=="full_decode"));
 // An independent strict audio decode catches the copied bad AAC. It is not a product check.
 let external=Command::new("ffmpeg").args(["-v","error","-xerror","-err_detect","explode","-i",&jobs[1].output,"-map","0:a:0","-f","null","-"]).output().unwrap();assert!(!external.status.success());
 cleanup(&r);
}
fn cleanup(r:&Path){for e in std::fs::read_dir(r).unwrap(){let p=e.unwrap().path();if p.is_dir()&&!p.is_symlink(){cleanup(&p)}else{std::fs::remove_file(p).unwrap();}}std::fs::remove_dir(r).unwrap();}
#[test]fn legacy_strict_options_do_not_reenable_removed_code(){let mut value=serde_json::to_value(Settings::default()).unwrap();value["verification"]="full".into();let s:Settings=serde_json::from_value(value).unwrap();s.validate().unwrap();assert!(serde_json::to_value(s).unwrap().get("verification").is_none());}
