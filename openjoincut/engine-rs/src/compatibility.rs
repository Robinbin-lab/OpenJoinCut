//! Ordered, bounded fallback. Filesystem/decode/ambiguous-video failures never
//! become permission to transcode or to invent a new presentation timeline.
use std::path::Path;
use serde::{Serialize,Deserialize};
use crate::{bframes,direct_concat,probe,MediaInfo,MergeError,MergeOptions,CancelToken};

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum RepairPolicy { #[default] Lossless, Audio, Full }

pub(crate) fn eligible(error:&MergeError)->bool{
    matches!(error,MergeError::Compatibility{kind,..} if kind=="audio_timing" || kind=="container")
}
fn incompatible(kind:&str,message:impl Into<String>)->MergeError{MergeError::Compatibility{kind:kind.into(),message:message.into()}}

pub(crate) fn validate_audio(ffmpeg:&str,input:&MediaInfo,opts:&MergeOptions)->Result<(),MergeError>{
    if input.audio.is_none(){return Ok(());}
    crate::stage(opts,"audio_check");
    let args=vec!["-v".into(),"error".into(),"-xerror".into(),"-err_detect".into(),"explode".into(),"-i".into(),input.file.clone(),
        "-map".into(),format!("0:{}",input.audio_spec()),"-c:a".into(),"pcm_f32le".into(),"-f".into(),"null".into(),"-".into()];
    match crate::run_ffmpeg(ffmpeg,&args,"音轨完整解码检查",input.duration,opts.cancel.as_ref(),|_|{}) {
        Err(MergeError::Ffmpeg{code,stderr,..})=>Err(MergeError::InputCheck(crate::diagnostics::InputFailure{
            kind:"input_check".into(),input:input.file.clone(),stream_kind:"audio".into(),stream_index:input.audio_index,
            stage:"audio_check".into(),media_time_seconds:None,exit_code:code,detail:crate::tail(&stderr,3000),cleanup_warning:None,
        })),other=>other,
    }
}

/// Reuse the video-only repairer and copy the independent original audio clock.
/// Only a proven audio/container limitation may enter the audio encoder fallback.
pub(crate) fn repair<F:FnMut(f64)>(ffmpeg:&str,input:&MediaInfo,out:&str,work:&Path,opts:&MergeOptions,mut progress:F)
    ->Result<serde_json::Value,MergeError>{
    let report=bframes::inspect_audio(&input.file,-1).map_err(MergeError::Io)?;
    if report.status=="no_issue"{
        return direct_concat::compatible(std::slice::from_ref(input),out,false,opts.cancel.as_ref(),&mut progress)?
            .ok_or_else(||incompatible("container","当前容器不能原样保存素材，请调整输出设置"));
    }
    if report.status!="repairable"{
        return Err(incompatible("video_timing","不能可靠恢复该视频的显示顺序；未开始兼容转码"));
    }
    validate_audio(ffmpeg,input,opts)?;
    crate::stage(opts,"lossless_compatibility");
    match direct_concat::compatible(std::slice::from_ref(input),out,true,opts.cancel.as_ref(),&mut progress){
        Ok(Some(mut stats))=>{stats["compatibility_level"]="lossless".into();stats["audio_encoded"]=false.into();stats["requires_encoding"]=false.into();return Ok(stats);}
        Ok(None)=>{},
        Err(e) if eligible(&e)=>{},
        Err(e)=>return Err(e),
    }
    if opts.repair_policy==RepairPolicy::Lossless && opts.mode!=crate::Mode::Encode{
        return Err(incompatible("audio_encoding_required","视频可恢复，但音轨无法按原样写入当前容器；可在原输出设置中允许音频兼容编码，或选择编码模式"));
    }
    if input.audio.is_none(){return Err(incompatible("container","目标容器无法保存已恢复的视频；请调整输出格式或选择编码模式"));}
    let video_path=work.join("compatible-video.mp4").to_string_lossy().into_owned();
    crate::stage(opts,"video_order");
    let mut video=input.clone();video.audio=None;video.audio_index=None;
    direct_concat::compatible(&[video],&video_path,true,opts.cancel.as_ref(),&mut |p|progress(0.45*p))?
        .ok_or_else(||incompatible("video_timing","无法无损恢复视频；未转码未知顺序的画面"))?;
    let (video_shift,origin)=origins(&opts.ffprobe.clone().unwrap_or_else(||probe::ffprobe_from_ffmpeg(ffmpeg)),input)?;
    let mut args:Vec<String>=["-v","warning","-y","-progress","pipe:1","-nostats","-copyts","-itsoffset"].into_iter().map(str::to_string).collect();
    args.extend([format!("{video_shift:.9}"),"-i".into(),video_path,"-itsoffset".into(),format!("{:.9}",-origin),"-i".into(),input.file.clone(),
        "-map".into(),"0:v:0".into(),"-map".into(),format!("1:{}",input.audio_spec()),"-map_metadata".into(),"1".into(),"-map_chapters".into(),"1".into(),
        "-c:v".into(),"copy".into(),"-af".into(),"aresample=48000:async=1:min_hard_comp=0.000001:first_pts=0".into()]);
    args.extend(crate::command::audio_encode_args(&opts.encode));
    direct_concat::preserve_video_tag(&mut args, &input.video, out);
    crate::container::push_muxer(&mut args,out);
    // Match the existing audio mux clock policy. An automatic LCM of the
    // track clocks can overflow a signed 32-bit QT chapter sample duration.
    crate::container::push_movie_clock(&mut args, out, Some(48000));
    args.extend(["-avoid_negative_ts".into(),"disabled".into(),out.into()]);
    crate::stage(opts,"audio_encode");
    crate::run_ffmpeg(ffmpeg,&args,"音频兼容编码（视频原样保留）",input.duration,opts.cancel.as_ref(),|p|progress(0.45+0.55*p))?;
    Ok(serde_json::json!({"route":"video-repair-audio-encode","repaired_timestamp_files":1,"detected_timestamp_files":1,
        "compatibility_level":"audio","audio_encoded":true,"requires_encoding":true,"video_encoded":false}))
}

fn origins(ffprobe:&str,input:&MediaInfo)->Result<(f64,f64),MergeError>{
    let o=crate::proc::command(ffprobe).args(["-v","error","-show_entries","stream=index,codec_type,start_time","-of","json",&input.file])
        .output().map_err(|e|MergeError::Spawn(e.to_string()))?;
    if !o.status.success(){return Err(MergeError::Io(String::from_utf8_lossy(&o.stderr).into_owned()));}
    let x:serde_json::Value=serde_json::from_slice(&o.stdout).map_err(|e|MergeError::Io(e.to_string()))?;
    let streams=x["streams"].as_array().ok_or_else(||incompatible("source_changed","素材流信息已变化"))?;
    let start=|s:&serde_json::Value|s["start_time"].as_str().and_then(|x|x.parse::<f64>().ok()).filter(|x|x.is_finite()).unwrap_or(0.0);
    let v=streams.iter().find(|s|s["codec_type"]=="video").map(start).unwrap_or(0.0);
    let a=streams.iter().find(|s|match input.audio_index{Some(n)=>s["index"].as_u64()==Some(n.into()),None=>s["codec_type"]=="audio"}).map(start).unwrap_or(v);
    let origin=v.min(a);Ok((v-origin,origin))
}

/// Normalize only audio on inputs whose video clock has already been proven.
/// Used for per-clip decoder trims that cannot be represented losslessly at a
/// container join. The decoded presentation timeline supplies silence/trim.
pub(crate) fn normalize_audio<F:FnMut(f64)>(ffmpeg:&str,input:&MediaInfo,out:&str,opts:&MergeOptions,mut progress:F)->Result<(),MergeError>{
    validate_audio(ffmpeg,input,opts)?;
    crate::stage(opts,"audio_encode");
    let mut args=vec!["-v".into(),"warning".into(),"-xerror".into(),"-y".into(),"-progress".into(),"pipe:1".into(),"-nostats".into(),"-copyts".into(),"-i".into(),input.file.clone(),"-map".into(),"0:v:0".into()];
    input.map_audio(&mut args,0);
    args.extend(["-map_metadata".into(),"0".into(),"-map_chapters".into(),"0".into(),"-c:v".into(),"copy".into(),"-af".into(),"aresample=48000:async=1:min_hard_comp=0.000001:first_pts=0".into()]);
    args.extend(crate::command::audio_encode_args(&opts.encode));
    direct_concat::preserve_video_tag(&mut args, &input.video, out);
    crate::container::push_muxer(&mut args,out);
    crate::container::push_movie_clock(&mut args, out, Some(48000));
    args.extend(["-avoid_negative_ts".into(),"disabled".into(),out.into()]);
    crate::run_ffmpeg(ffmpeg,&args,"拼接音频兼容编码（视频原样保留）",input.duration,opts.cancel.as_ref(),&mut progress)
}

pub(crate) fn cancelled(cancel:Option<&CancelToken>)->Result<(),MergeError>{
    if cancel.is_some_and(CancelToken::is_cancelled){Err(MergeError::Cancelled)}else{Ok(())}
}
