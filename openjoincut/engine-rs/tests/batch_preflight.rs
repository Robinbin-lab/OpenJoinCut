//! Build23: opt-in unsupported-input skips, with operational errors still fatal.
use openjoincut_engine::{batch::{self,Input,Settings},CancelToken,Hardware};
use std::{path::{Path,PathBuf},process::Command};
fn ff(a:&[&str]){let o=Command::new("ffmpeg").args(a).output().unwrap();assert!(o.status.success(),"{}",String::from_utf8_lossy(&o.stderr));}
fn inputs(paths:&[PathBuf])->Vec<Input>{paths.iter().map(|p|Input{path:p.to_string_lossy().into(),source:Default::default()}).collect()}
#[test]
fn unsupported_skip_is_opt_in_nonempty_readonly_and_never_skips_operational_errors(){
 let base=PathBuf::from(std::env::var_os("OPENJOINCUT_TEST_DIR").expect("isolated APFS test root"));openjoincut_engine::fs_policy::ensure_mutation_allowed(&base).unwrap();let r=base.join(format!("preflight-{}",openjoincut_engine::control::nonce()));std::fs::create_dir(&r).unwrap();let clean=r.join("Healthy.mp4");let bad=r.join("Unsupported clock.mp4");let out=r.join("output");std::fs::create_dir(&out).unwrap();
 ff(&["-v","error","-f","lavfi","-i","testsrc2=s=320x180:r=30:d=4","-f","lavfi","-i","sine=f=440:r=48000:d=4","-c:v","libx264","-threads","2","-preset","ultrafast","-bf","2","-g","30","-c:a","aac",clean.to_str().unwrap()]);
 ff(&["-v","error","-i",clean.to_str().unwrap(),"-map","0","-c","copy","-bsf:v","setts=pts='DTS+gte(N,30)*128':dts='DTS+gte(N,30)*128'",bad.to_str().unwrap()]);
 let original=std::fs::read(&clean).unwrap();let bad_original=std::fs::read(&bad).unwrap();let all=inputs(&[bad.clone(),clean.clone()]);let mut s=Settings{preset:"custom".into(),codec:"h264".into(),hw:"cpu".into(),threads:Some(2),skip_target:false,folder:out.to_string_lossy().into(),..Default::default()};
 assert!(!s.skip_unsupported);assert!(batch::check_read_only("ffmpeg",&all,&s,"20261112_2330",None).is_err());
 s.skip_unsupported=true;let checked=batch::check_read_only("ffmpeg",&all,&s,"20261112_2330",None).unwrap();assert_eq!(checked["jobs"][0]["status"],"skipped");assert_eq!(checked["jobs"][0]["timing_status"],"unsupported");assert!(!checked["jobs"][0]["error"].as_str().unwrap().is_empty());assert!(std::fs::read_dir(&out).unwrap().next().is_none());
 let plan=batch::plan("ffprobe",&all,&s,"20261112_2330").unwrap();batch::validate_plan(&plan).unwrap();let runnable=plan.iter().filter(|j|j.status=="pending").cloned().collect();let results=batch::run("ffmpeg",&all,&s,&Hardware::cpu(),runnable,&CancelToken::new(),|_|{}).unwrap();assert_eq!(results.len(),1);assert_eq!(results[0].status,"done");assert!(!Path::new(&plan[0].output).exists());ff(&["-v","error","-xerror","-err_detect","explode","-i",&results[0].output,"-f","null","-"]);
 let mut no_continue=s.clone();no_continue.continue_on_error=false;let mixed=batch::plan("ffprobe",&all,&no_continue,"20261112_2335").unwrap();batch::validate_plan(&mixed).unwrap();assert_eq!(mixed[0].status,"skipped");
 let mut huge=plan.clone();huge[1].duration=1e12;let mut costly=s.clone();costly.rate_control="bitrate".into();costly.bitrate_kbps=Some(1000000);assert!(batch::execution_check(&all,&costly,&huge).is_err(),"insufficient space cannot be skipped");
 let only_bad=inputs(&[bad]);let e=batch::check_read_only("ffmpeg",&only_bad,&s,"20261112_2331",None).unwrap_err();assert!(e.message.contains("全部素材"));assert_eq!(e.jobs[0].status,"skipped");
 let missing=inputs(&[r.join("missing.mp4"),clean.clone()]);assert!(batch::check_read_only("ffmpeg",&missing,&s,"20261112_2332",None).is_err());
 let mut invalid=s.clone();let blocked=r.join("not-a-directory");std::fs::write(&blocked,b"owned test file").unwrap();invalid.folder=blocked.join("output").to_string_lossy().into();let e=batch::check_read_only("ffmpeg",&all,&invalid,"20261112_2333",None).unwrap_err();assert_eq!(e.kind,"EXECUTION_PREFLIGHT");
 #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;let denied=r.join("denied");std::fs::create_dir(&denied).unwrap();std::fs::set_permissions(&denied,std::fs::Permissions::from_mode(0o500)).unwrap();invalid.folder=denied.to_string_lossy().into();let result=batch::check_read_only("ffmpeg",&all,&invalid,"20261112_2334",None);std::fs::set_permissions(&denied,std::fs::Permissions::from_mode(0o700)).unwrap();assert!(result.is_err());}
 assert_eq!(std::fs::read(clean).unwrap(),original);assert_eq!(std::fs::read(&all[0].path).unwrap(),bad_original);
 let legacy:Settings=serde_json::from_str("{}").unwrap();assert!(!legacy.skip_unsupported);let restored:Settings=serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();assert!(restored.skip_unsupported);
 // Only remove the uniquely created synthetic fixture directory.
 std::fs::remove_dir_all(r).unwrap();
}
