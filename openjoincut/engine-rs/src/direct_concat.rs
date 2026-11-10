//! Compatible inputs go directly to the final container, without intermediate TS files.
use std::{fs, path::Path};
use crate::{probe, CancelToken, MediaInfo, MergeError};

fn io(e: impl std::fmt::Display) -> MergeError { MergeError::Io(e.to_string()) }
fn escape(s: &str) -> String { s.replace('\\', "\\\\").replace('=', "\\=").replace(';', "\\;").replace('#', "\\#").replace('\n', "\\\n") }

/// Portable FFmpeg route; preserve the first file's metadata and all source chapters.
pub(crate) fn command(ffmpeg: &str, inputs: &[MediaInfo], output: &str, work: &Path) -> Result<Vec<String>, MergeError> {
    let manifest = work.join("direct.ffconcat");
    let mut list = String::from("ffconcat version 1.0\n");
    let mut metadata = String::from(";FFMETADATA1\n");
    let mut offset = 0.0;
    for input in inputs {
        list.push_str(&format!("file '{}'\n", input.file.replace('\\', "/").replace('\'', "'\\''")));
        let result = crate::proc::command(&probe::ffprobe_from_ffmpeg(ffmpeg)).args(["-v","error","-show_chapters","-of","json",&input.file]).output().map_err(io)?;
        if !result.status.success() { return Err(io(String::from_utf8_lossy(&result.stderr))); }
        let root: serde_json::Value = serde_json::from_slice(&result.stdout).map_err(io)?;
        if let Some(chapters) = root["chapters"].as_array() {
            for c in chapters {
                let parse = |key: &str| c[key].as_str().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
                let start = parse("start_time").max(0.0); let end = parse("end_time").min(input.duration);
                if end <= start { continue; }
                metadata.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000000\nSTART={}\nEND={}\n", ((offset+start)*1e6).round() as i64, ((offset+end)*1e6).round() as i64));
                if let Some(tags) = c["tags"].as_object() { for (k,v) in tags { if let Some(v) = v.as_str() { metadata.push_str(&format!("{}={}\n",escape(k),escape(v))); } } }
            }
        }
        offset += input.duration;
    }
    fs::write(&manifest,list).map_err(io)?;
    let chapters = work.join("chapters.ffmetadata"); fs::write(&chapters,metadata).map_err(io)?;
    let mut args: Vec<String> = ["-hide_banner","-y","-v","warning","-progress","pipe:1","-nostats","-f","concat","-safe","0","-i"].into_iter().map(str::to_string).collect();
    args.extend([manifest.to_string_lossy().into_owned(),"-f".into(),"ffmetadata".into(),"-i".into(),chapters.to_string_lossy().into_owned(),"-map".into(),"0:v:0".into(),"-map".into(),"0:a:0?".into(),"-map_metadata".into(),"0".into(),"-map_chapters".into(),"1".into(),"-c".into(),"copy".into()]);
    // Keep both the output container and parameter-set aspect ratios consistent.
    let v=&inputs[0].video;
    if v.width>0 && v.height>0 { let sar: Vec<_> = v.sar.split(':').filter_map(|s|s.parse::<u32>().ok()).collect(); if sar.len()==2 && sar[0]>0 && sar[1]>0 {
        args.extend(["-aspect:v:0".into(), format!("{}:{}",u64::from(v.width)*u64::from(sar[0]),u64::from(v.height)*u64::from(sar[1]))]);
        let filter = match v.codec.as_str() { "h264" => Some("h264_metadata"), "hevc" => Some("hevc_metadata"), _ => None };
        if let Some(filter) = filter { args.extend(["-bsf:v".into(), format!("{filter}=sample_aspect_ratio={}/{}",sar[0],sar[1])]); }
    } }
    crate::container::push_muxer(&mut args,output);
    if Path::new(output).extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("mp4")||s.eq_ignore_ascii_case("mov")) { args.extend(["-movie_timescale".into(),"1000".into()]); }
    args.push(output.into());Ok(args)
}

#[cfg(target_os="macos")]
pub(crate) fn native<F: FnMut(f64)>(inputs: &[MediaInfo], output: &str, repair_bframes: bool, cancel: Option<&CancelToken>, progress: &mut F) -> Result<Option<serde_json::Value>,MergeError> {
    native_flags(inputs,output,if repair_bframes{1}else{2},cancel,progress)
}

pub(crate) fn compatible<F: FnMut(f64)>(inputs:&[MediaInfo],output:&str,repair:bool,cancel:Option<&CancelToken>,progress:&mut F)->Result<Option<serde_json::Value>,MergeError>{
    native_flags(inputs,output,2|i32::from(repair),cancel,progress)
}

#[cfg(target_os="macos")]
fn native_flags<F: FnMut(f64)>(inputs: &[MediaInfo], output: &str, flags: i32, cancel: Option<&CancelToken>, progress: &mut F) -> Result<Option<serde_json::Value>,MergeError> {
    use std::ffi::{CString,CStr,c_char,c_int,c_void};
    unsafe extern "C" { fn ob_direct_concat(count:c_int,paths:*const *const c_char,audio_indices:*const c_int,destination:*const c_char,sar_num:c_int,sar_den:c_int,repair_bframes:c_int,control:extern "C" fn(*mut c_void,f64)->c_int,opaque:*mut c_void,error:*mut c_char,error_size:usize,report:*mut c_char,report_size:usize)->c_int; }
    struct Context<'a,F> { progress:&'a mut F,cancel:Option<&'a CancelToken>,panicked:bool }
    extern "C" fn control<F:FnMut(f64)>(opaque:*mut c_void,p:f64)->c_int {
        let c=unsafe{&mut *(opaque as *mut Context<'_,F>)};
        if c.cancel.is_some_and(CancelToken::is_cancelled) || c.panicked { return 1; }
        if p>=0.0 && std::panic::catch_unwind(std::panic::AssertUnwindSafe(||(c.progress)(p))).is_err() { c.panicked=true;return 1; }
        0
    }
    let paths:Vec<CString>=inputs.iter().map(|i|CString::new(i.file.as_str()).map_err(io)).collect::<Result<_,_>>()?;
    let pointers:Vec<_>=paths.iter().map(|s|s.as_ptr()).collect();
    let parent=Path::new(output).parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    struct Staging(std::path::PathBuf);
    impl Drop for Staging { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
    let stage=Staging(crate::workdir::create(Some(parent),".openjoincut-export")?);
    let staged=stage.0.join(format!("output.{}",Path::new(output).extension().and_then(|s|s.to_str()).unwrap_or("mp4")));
    let destination=CString::new(staged.to_string_lossy().as_bytes()).map_err(io)?;
    let sar:Vec<i32>=inputs[0].video.sar.split(':').filter_map(|s|s.parse().ok()).collect();
    let (sn,sd)=if sar.len()==2&&sar[0]>0&&sar[1]>0{(sar[0],sar[1])}else{(1,1)};
    let mut ctx=Context{progress,cancel,panicked:false};let mut error=[0i8;1024];let mut report=[0i8;2048];
    let audio_indices:Vec<i32>=inputs.iter().map(MediaInfo::audio_native_index).collect();
    let ret=unsafe{ob_direct_concat(inputs.len() as c_int,pointers.as_ptr(),audio_indices.as_ptr(),destination.as_ptr(),sn,sd,flags,control::<F>,&mut ctx as *mut _ as *mut c_void,error.as_mut_ptr(),error.len(),report.as_mut_ptr(),report.len())};
    let result=match ret {
        0 => { let stats=serde_json::from_str(unsafe{CStr::from_ptr(report.as_ptr())}.to_str().map_err(io)?).map_err(io); stats.and_then(|s| { fs::rename(&staged,output).map_err(io)?; Ok(Some(s)) }) },
        2 => Ok(None),
        3 if !ctx.panicked => Err(MergeError::Cancelled),
        _ => {
            let message=unsafe{CStr::from_ptr(error.as_ptr())}.to_string_lossy().into_owned();
            let details:serde_json::Value=serde_json::from_str(&unsafe{CStr::from_ptr(report.as_ptr())}.to_string_lossy()).unwrap_or_default();
            match details["failure_kind"].as_str() {
                Some(kind) if kind!="io" => Err(MergeError::Compatibility{kind:kind.into(),message}),
                _ => Err(io(format!("直接拼接失败：{message}"))),
            }
        },
    };
    result
}

#[cfg(not(target_os="macos"))]
pub(crate) fn native<F:FnMut(f64)>(_:&[MediaInfo],_:&str,_:bool,_:Option<&CancelToken>,_:&mut F)->Result<Option<serde_json::Value>,MergeError>{Ok(None)}

#[cfg(not(target_os="macos"))]
fn native_flags<F:FnMut(f64)>(_:&[MediaInfo],_:&str,_:i32,_:Option<&CancelToken>,_:&mut F)->Result<Option<serde_json::Value>,MergeError>{Ok(None)}
