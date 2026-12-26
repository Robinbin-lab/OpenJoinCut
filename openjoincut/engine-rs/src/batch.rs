//! Independent transcodes with a bounded queue. No concatenate stage and no shared source baseline.
use serde::{Deserialize, Serialize};
use std::{collections::{HashMap, HashSet}, path::{Path,PathBuf}, sync::{mpsc, Mutex}};
use crate::transcode_signal::Signal;
use crate::{probe::{self,MediaInfo,SourceOptions}, command::{self,EncodeOptions}, hw::Hardware, CancelToken, MergeError};

#[derive(Debug,Clone,Serialize,Deserialize,PartialEq)]
#[serde(default,deny_unknown_fields)]
pub struct Settings {
    pub preset:String, pub codec:String, pub hw:String, pub rate_control:String,
    pub quality:Option<u32>, pub bitrate_kbps:Option<u32>,
    pub width:Option<u32>, pub height:Option<u32>, pub fps:Option<f64>, pub fit:String, pub speed:f64,
    pub audio_mode:String, pub audio_bitrate_kbps:u32, pub sample_rate:Option<u32>, pub channels:Option<u32>,
    pub format:String, pub folder:String, pub collision:String, pub skip_target:bool, pub continue_on_error:bool,
    /// Opt-in: skip only a definite unsupported input, never operational errors.
    pub skip_unsupported:bool,
    /// Number of files processed at once. One keeps the default serial behavior.
    #[serde(skip_serializing_if = "serial_batch")]
    pub parallel_jobs: usize,
    pub threads:Option<u32>, pub keyframe_interval:Option<u32>,
    /// None enables repair automatically only for detected, covered anomalies.
    pub repair_bframes:Option<bool>,
    pub execution:crate::staging::Execution,
    // Read historical Build21 projects without re-enabling their removed decoder option.
    #[serde(default,skip_serializing,rename="verification")]
    pub legacy_verification:Option<String>,
}
fn serial_batch(count: &usize) -> bool { *count == 1 }
impl Default for Settings {fn default()->Self{Self{
    preset:"balanced-hevc".into(),codec:"hevc".into(),hw:"auto".into(),rate_control:"quality".into(),quality:None,bitrate_kbps:None,
    width:None,height:None,fps:None,fit:"fit".into(),speed:1.,audio_mode:"auto".into(),audio_bitrate_kbps:192,sample_rate:None,channels:None,
    format:"mp4".into(),folder:String::new(),collision:"rename".into(),skip_target:true,continue_on_error:true,skip_unsupported:false,parallel_jobs:1,threads:None,keyframe_interval:None,repair_bframes:None,execution:Default::default(),legacy_verification:None,
}}}
impl Settings {
    pub fn validate_new_task(&self)->Result<(),String>{
        self.execution.validate_new_task()?;
        self.validate()
    }
    pub fn validate(&self)->Result<(),String>{
        self.execution.validate()?;
        if !(1..=4).contains(&self.parallel_jobs) { return Err("并发数必须为 1 至 4".into()); }
        if !["balanced-hevc","h264","custom","x265-medium"].contains(&self.preset.as_str()) || !["h264","hevc"].contains(&self.codec.as_str()) || !["auto","cpu"].contains(&self.hw.as_str()) || !["quality","bitrate"].contains(&self.rate_control.as_str()) || !["fit","fill","stretch"].contains(&self.fit.as_str()) || !["auto","copy","aac","none"].contains(&self.audio_mode.as_str()) || !["mp4","mov","mkv"].contains(&self.format.as_str()) || !["rename","skip"].contains(&self.collision.as_str()) {return Err("转码设置包含不支持的选项".into());}
        if !self.speed.is_finite() || !(0.1..=100.).contains(&self.speed) || self.fps.is_some_and(|n|!n.is_finite() || !(1.0..=240.).contains(&n)) || self.width.is_some()!=self.height.is_some() || [self.width,self.height].iter().flatten().any(|n|!(2..=16384).contains(n) || n%2!=0) || self.quality.is_some_and(|q|q>51) || self.bitrate_kbps.is_some_and(|b|!(100..=1000000).contains(&b)) || !(16..=1536).contains(&self.audio_bitrate_kbps) || self.sample_rate.is_some_and(|r|![22050,32000,44100,48000,88200,96000].contains(&r)) || self.channels.is_some_and(|c|![1,2,6,8].contains(&c)) || self.threads.is_some_and(|t|!(1..=64).contains(&t)) || self.keyframe_interval.is_some_and(|n|!(1..=10000).contains(&n)) {return Err("转码数值超出支持范围".into());}
        if self.rate_control=="bitrate" && self.bitrate_kbps.is_none(){return Err("请填写目标视频码率".into());}
        if self.preset=="balanced-hevc" && (self.codec!="hevc" || self.hw!="auto" || self.rate_control!="quality" || self.quality.is_some()){return Err("均衡预设参数不一致，请切换自定义".into());}
        if self.preset=="x265-medium" && (self.codec!="hevc" || self.hw!="cpu" || self.rate_control!="quality" || self.quality.is_some() || self.bitrate_kbps.is_some() || self.threads.is_some() || self.keyframe_interval.is_some()) {return Err("x265 预设使用 CPU、medium、CRF 20，其他参数请切换自定义".into());}
        if self.folder.contains('\0') || self.folder.len()>8192 || (!self.folder.is_empty() && !Path::new(&self.folder).is_absolute()){return Err("请选择有效的绝对输出目录".into());}
        Ok(())
    }
}
#[derive(Debug,Clone,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Input {pub path:String, #[serde(default)] pub source:SourceOptions}
#[derive(Debug,Clone,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Job {
    #[serde(default, skip_serializing_if="Vec::is_empty")]
    pub warnings:Vec<crate::diagnostics::Warning>,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub diagnostics:Option<crate::diagnostics::TranscodeDiagnostics>,
    pub index:usize,pub input:String,pub output:String,
    #[serde(deserialize_with="legacy_job_status")] pub status:String,pub error:String,
    pub duration:f64,pub progress:f64,pub output_bytes:u64,
    #[serde(default)] pub timing_status:String,
    #[serde(default)] pub timing_reason:String,
    #[serde(default)] pub repair_applied:bool,
    #[serde(default)] pub stage:String,
    #[serde(default)] pub retained_output:String,
    #[serde(default)] pub transfer_recovery:String,
    #[serde(default)] pub transfer:Option<crate::staging::Progress>,
    #[serde(default)] pub timings_ms:std::collections::BTreeMap<String,u64>,
}
fn legacy_job_status<'de,D:serde::Deserializer<'de>>(d:D)->Result<String,D::Error>{let s=String::deserialize(d)?;Ok(match s.as_str(){"verification_pending"=>"review_required".into(),"verification_failed"=>"output_invalid".into(),_=>s})}
#[derive(Debug,Clone,Serialize)]
pub struct Event {pub job:Job,pub overall:f64}
fn io(s:impl Into<String>)->MergeError{MergeError::Io(s.into())}
fn eligible(info:&MediaInfo,s:&Settings)->bool{
    // Skip only a genuinely unchanged target. Explicit edits must be applied.
    info.video.codec==s.codec && s.width.is_none() && s.fps.is_none() && s.speed==1. && s.audio_mode=="auto" && s.sample_rate.is_none() && s.channels.is_none() && s.quality.is_none() && s.rate_control=="quality" && s.keyframe_interval.is_none() && info.picture_override.as_ref().is_none_or(|p|!p.active()) && info.audio_index==info.audio_tracks.first().map(|t|t.index) && Path::new(&info.file).extension().is_some_and(|e|e.eq_ignore_ascii_case(&s.format))
}
fn timing(info:&MediaInfo)->Result<crate::bframes::TimingReport,String>{
    // Video inspection must not reject an independently valid audio clock.
    crate::bframes::inspect_batch(&info.file)
}
fn repair_enabled(s:&Settings)->bool{s.repair_bframes!=Some(false)}
fn check_timing(report:&crate::bframes::TimingReport,s:&Settings)->Result<(),String>{
    if repair_enabled(s) && report.anomaly && report.status!="repairable" {
        return Err(format!("B 帧时间戳异常超出安全修复范围（{}）；未开始转码，不猜测画面顺序",report.reason));
    }
    Ok(())
}
fn available_name(path:&Path,used:&HashSet<PathBuf>)->PathBuf{
    let mut p=path.to_path_buf();let stem=path.file_stem().unwrap_or_default().to_string_lossy();let ext=path.extension().unwrap_or_default().to_string_lossy();let mut n=2;
    while p.exists() || std::fs::symlink_metadata(&p).is_ok() || used.contains(&p) {p=path.with_file_name(crate::names::fit(&stem,&format!(" ({n}).{ext}")));n+=1;}
    p
}
pub fn plan(ffprobe:&str,inputs:&[Input],s:&Settings,stamp:&str)->Result<Vec<Job>,String>{
    s.validate_new_task()?;
    if inputs.is_empty() || inputs.len()>1000{return Err("请添加 1 至 1000 个视频".into());}
    if stamp.len()!=13 || stamp.as_bytes()[8]!=b'_' || !stamp.chars().enumerate().all(|(i,c)|i==8 || c.is_ascii_digit()){return Err("输出时间标记无效".into());}
    let mut used=HashSet::new();let mut jobs=Vec::new();
    for (index,input) in inputs.iter().enumerate(){
        input.source.validate()?;
        let path=Path::new(&input.path);if !path.is_absolute(){return Err("素材必须使用绝对路径".into());}
        let folder=if s.folder.is_empty(){path.parent().ok_or("素材目录无效")?.to_path_buf()}else{PathBuf::from(&s.folder)};
        let name=crate::names::fit(&path.file_stem().unwrap_or_default().to_string_lossy(),&format!("_{}_{stamp}.{}",if s.codec=="hevc"{"H265"}else{"H264"},s.format));
        let candidate=folder.join(name);
        let exists=candidate.exists() || std::fs::symlink_metadata(&candidate).is_ok() || used.contains(&candidate);
        let output=if s.collision=="rename"{available_name(&candidate,&used)}else{candidate};used.insert(output.clone());
        let mut job=Job{warnings:vec![],diagnostics:None,index,input:input.path.clone(),output:output.to_string_lossy().into_owned(),status:"pending".into(),error:String::new(),duration:0.,progress:0.,output_bytes:0,timing_status:String::new(),timing_reason:String::new(),repair_applied:false,stage:String::new(),retained_output:String::new(),transfer_recovery:String::new(),transfer:None,timings_ms:Default::default()};
        match probe::probe(ffprobe,&input.path){
            Ok(mut info)=>{
                job.duration=info.duration;
                let checked=(||->Result<bool,String>{
                    input.source.apply(&mut info)?;
                    let report=timing(&info)?;job.timing_status=report.status.clone();job.timing_reason=report.reason.clone();
                    if let Err(e)=check_timing(&report,s){
                        if s.skip_unsupported && report.status=="unsupported" {
                            job.status="skipped".into();job.stage="preflight_unsupported".into();job.error=e;return Ok(false);
                        }
                        return Err(e);
                    }
                    Ok(report.status=="repairable" && repair_enabled(s))
                })();
                match checked {
                    Ok(_) if job.stage=="preflight_unsupported"=>{},
                    Err(e)=>{job.status="error".into();job.error=e;},
                    Ok(_needs_repair) if exists && s.collision=="skip"=>{job.status="skipped".into();job.error="同名输出已存在".into();},
                    Ok(false) if s.skip_target && eligible(&info,s)=>{job.status="skipped".into();job.error="已符合目标编码与格式，无需重复转码".into();},
                    _=>{
                        if let Err(reason)=Signal::source(&info.video,&s.codec,s.hw=="auto"){
                            job.error=reason;
                            if s.skip_unsupported {job.status="skipped".into();job.stage="preflight_unsupported".into();}
                            else {job.status="error".into();}
                        }
                    }
                }
            },
            Err(e)=>{job.status="error".into();job.error=e.to_string();}
        }
        jobs.push(job);
    }
    Ok(jobs)
}
/// Common GUI/CLI acceptance boundary. Runtime continue_on_error is independent.
pub fn validate_plan(jobs:&[Job])->Result<(),String>{
    if let Some(j)=jobs.iter().find(|j|j.status=="error"){return Err(format!("第 {} 个文件未通过预检。{}",j.index+1,j.error));}
    if !jobs.is_empty() && jobs.iter().all(|j|j.status=="skipped" && j.stage=="preflight_unsupported") {
        return Err("全部素材均不支持，未创建空任务；请查看逐文件跳过原因".into());
    }
    Ok(())
}
pub fn execution_check(inputs:&[Input],settings:&Settings,jobs:&[Job])->Result<crate::staging::Budget,String>{
    settings.execution.validate_new_task()?;
    let paths:Vec<_>=inputs.iter().filter(|i|Path::new(&i.path).is_file()).map(|i|i.path.clone()).collect();let outputs:Vec<_>=jobs.iter().filter(|j|j.status=="pending").map(|j|j.output.clone()).collect();
    let estimate=settings.bitrate_kbps.map(|rate|(jobs.iter().map(|j|j.duration/settings.speed).fold(0.,f64::max)*(rate+settings.audio_bitrate_kbps) as f64*125.) as u64);
    let mut budget=crate::staging::budget(&settings.execution,&paths,&outputs,estimate,true)?;
    let estimates:Vec<_>=jobs.iter().filter(|j|j.status=="pending").map(|j|{
       let source=std::fs::metadata(&j.input).map(|m|m.len()).unwrap_or(0);let bits=settings.bitrate_kbps.map(|r|(j.duration/settings.speed*(r+settings.audio_bitrate_kbps) as f64*125.) as u64).unwrap_or(0);Ok((j.output.clone(),source.saturating_mul(2).max(bits)))
    }).collect::<Result<_,String>>()?;
    budget.final_output_required=crate::staging::volume_budget(&estimates)?;
    let mut checked=HashSet::new();for j in jobs.iter().filter(|j|j.status=="pending"){if checked.insert(Path::new(&j.output).parent()){crate::output::read_only_preflight(&j.output).map_err(|e|e.to_string())?;}}Ok(budget)

}
pub fn validate_commands(ffmpeg:&str,inputs:&[Input],settings:&Settings,hardware:&Hardware,jobs:&[Job])->Result<(),String>{
 for j in jobs.iter().filter(|j|j.status=="pending"){let mut info=probe::probe(&probe::ffprobe_from_ffmpeg(ffmpeg),&j.input).map_err(|e|e.to_string())?;inputs[j.index].source.apply(&mut info)?;command_args(&info,settings,hardware,&j.output)?;}
 Ok(())
}
#[derive(Debug)]
pub struct CheckError { pub code:i32, pub kind:&'static str, pub message:String, pub jobs:Vec<Job> }
impl std::fmt::Display for CheckError {fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{write!(f,"{}",self.message)}}
impl std::error::Error for CheckError {}
impl CheckError {fn arguments(message:String)->Self{Self{code:2,kind:"PLAN_FAILED",message,jobs:vec![]}}fn filesystem(message:String)->Self{Self{code:71,kind:"EXECUTION_PREFLIGHT",message,jobs:vec![]}}}
/// Builds the same plan and command arguments without encoding or mutating target paths.
pub fn check_read_only(ffmpeg:&str,inputs:&[Input],settings:&Settings,stamp:&str,cached_hardware:Option<&Hardware>)->Result<serde_json::Value,CheckError>{
    let jobs=plan(&probe::ffprobe_from_ffmpeg(ffmpeg),inputs,settings,stamp).map_err(CheckError::arguments)?;
    if let Err(message)=validate_plan(&jobs){return Err(CheckError{code:2,kind:"PLAN_FAILED",message,jobs})}
    let provisional;
    let hardware=if settings.hw=="cpu"{provisional=Hardware::cpu();&provisional}else if let Some(h)=cached_hardware{h}else{
        // Validate command shape only; do not claim that a hardware encoder was tested.
        provisional=Hardware::forced(if cfg!(target_os="macos"){"videotoolbox"}else{"nvenc"});&provisional
    };
    validate_commands(ffmpeg,inputs,settings,hardware,&jobs).map_err(|message|CheckError{code:2,kind:"ENCODING_PARAMETERS",message,jobs:vec![]})?;
    let budget=execution_check(inputs,settings,&jobs).map_err(CheckError::filesystem)?;
    let checks:Vec<_>=jobs.iter().filter(|j|j.status=="pending").map(|j|crate::output::read_only_preflight(&j.output).map_err(|e|CheckError::filesystem(e.to_string()))).collect::<Result<_,_>>()?;
    let work_allowed=if settings.execution.enabled(){crate::fs_policy::staging_filesystem_allowed(&crate::fs_policy::filesystem(Path::new(&settings.execution.work_dir)).map_err(CheckError::filesystem)?)}else{true};
    let execution_allowed=work_allowed&&checks.iter().all(|c|c.execution_allowed);
    Ok(serde_json::json!({"read_only":true,"executed":false,"write_probe_performed":false,"hardware_probe_performed":false,"hardware_runtime_verified":settings.hw=="cpu"||cached_hardware.is_some(),"execution_allowed":execution_allowed,"write_policy":"filesystem permissions and exclusive non-overwrite save; staging remains restricted","save_capability":"metadata-only; actual save is not guaranteed","execution_budget":budget,"output_checks":checks,"inputs":inputs,"settings":settings,"jobs":jobs}))
}
pub fn recover_after_interruption(job:&mut Job){
 if ["full_decode","output_check"].contains(&job.stage.as_str())&&!job.retained_output.is_empty(){job.status="review_required".into();job.error="旧版校验中断的成片已保留；本版已移除通用全片校验，不自动提交旧成片，请人工复核".into();return;}
 if !job.transfer_recovery.is_empty()&&crate::staging::is_ready(&job.transfer_recovery){job.status="save_error".into();job.error="上次回传或校验中断，已完成的 SSD 成片已保留；只需重试保存".into();}
 else if job.stage=="saving"&&!job.retained_output.is_empty(){job.status="save_error".into();job.error="上次保存中断，可仅重试保存".into();}
 else{job.status="cancelled".into();job.error="上次处理被中断，可清理本任务未完成副本后继续".into();}
}
pub fn cleanup_interrupted(job:&Job)->Result<(),String>{if !job.transfer_recovery.is_empty()&&Path::new(&job.transfer_recovery).exists(){if crate::staging::is_ready(&job.transfer_recovery){return Err("此项目已完成编码，请仅重试保存，未重新编码".into())}let mut t=crate::staging::Task::resume(&job.transfer_recovery).map_err(|e|e.to_string())?;t.cleanup().map_err(|e|format!("未完成中转副本清理失败，未重复复制或编码：{e}"))?;}Ok(())}
fn movie_timescale(info:&MediaInfo,s:&Settings)->u32 {
    // Match the native repair muxer's clock policy. FFmpeg9's automatic LCM
    // can make a long QT chapter packet exceed signed32 duration. Use the
    // output audio sample clock to preserve edit-list precision; never change
    // the video/audio track clocks or use a millisecond clock for copied audio.
    if s.audio_mode!="none" {
        if let Some(audio)=info.audio.as_ref() {
            let rate=s.sample_rate.unwrap_or(audio.sample_rate);
            if rate>0{return rate;}
        }
    }
    1000
}
struct Transcode {
    args:Vec<String>,
    expected:crate::output_check::Expected,
}

fn command_args(info:&MediaInfo,s:&Settings,hw:&Hardware,output:&str)->Result<Vec<String>,String>{
    Ok(prepare_transcode(info,s,hw,output)?.args)
}

// One plan produces both the encoder command and its save-time postconditions.
fn prepare_transcode(info:&MediaInfo,s:&Settings,hw:&Hardware,output:&str)->Result<Transcode,String>{
    let hardware=s.hw=="auto";
    let signal=Signal::source(&info.video,&s.codec,hardware)?;
    let fmt=signal.encoder_format(hardware);
    let cpu=Hardware::cpu();
    let hw=if hardware {hw} else {&cpu};
    let ov=crate::TargetOverride{width:s.width,height:s.height,fps:s.fps,codec:Some(s.codec.clone()),pix_fmt:Some(fmt.into()),..Default::default()};
    let picture=info.picture_override.clone().unwrap_or_default();
    let plan=crate::picture::export_plan(&[info.clone()],crate::Mode::Encode,hw,Some(&ov),Some(s.speed),false,&s.format,&picture)?;
    signal.validate_encoder(&plan.target.encoder)?;
    if matches!(s.preset.as_str(),"balanced-hevc"|"hevc-q73") && plan.target.encoder!="hevc_videotoolbox" {
        return Err("需要 Apple H.265 硬件编码器，请选择 x265 软件编码。".into());
    }
    if s.hw=="auto" && ((s.codec=="hevc" && hw.hevc.is_none()) || (s.codec=="h264" && hw.h264.is_none())) {return Err("所选硬件编码器不可用，请明确选择 CPU 编码后重试".into());}
    let opts=EncodeOptions{encoding_profile:s.preset.clone(),quality:if s.preset=="x265-medium"{Some(17)}else{s.quality},bitrate_kbps:if s.rate_control=="bitrate"{s.bitrate_kbps}else{None},threads:s.threads,speed:Some(s.speed),..Default::default()};
    let mut a=vec!["-hide_banner".into(),"-nostdin".into(),"-loglevel".into(),"level+info".into(),"-y".into(),"-i".into(),info.file.clone(),"-map".into(),"0:v:0".into()];
    let mut filters=picture.filters();
    if let (Some(w),Some(h))=(s.width,s.height){filters.push(match s.fit.as_str(){"fill"=>format!("scale={w}:{h}:force_original_aspect_ratio=increase:force_divisible_by=2,crop={w}:{h},setsar=1"),"stretch"=>format!("scale={w}:{h},setsar=1"),_=>format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1")});}
    signal.filters(&mut filters,fmt);
    if let Some(f)=command::video_speed_filter(&opts){filters.push(f);}
    if let Some(fps)=s.fps{filters.push(format!("fps={fps}"));}
    if !filters.is_empty(){a.extend(["-vf".into(),filters.join(",")]);}
    a.extend(command::target_encoder_args(&plan.target,&opts));
    // An explicitly selected hardware path must never fall back to software.
    if plan.target.encoder.ends_with("videotoolbox") {if let Some(i)=a.iter().position(|x|x=="-allow_sw"){a[i+1]="0".into();}}
    signal.options(&mut a,&info.video);
    // passthrough alone still rounds VFR frames to the inverse nominal fps.
    // Keep the actual encoder input clock (including repaired intermediates).
    // Leave existing hardware profiles and explicit retiming paths unchanged.
    if s.fps.is_none() && s.speed == 1.0 && (!hardware || signal.extended_sdr()) {
        a.extend(["-enc_time_base:v".into(), "demux".into()]);
    }
    a.extend(["-pix_fmt".into(),fmt.into(),"-fps_mode".into(),if s.fps.is_some(){"cfr"}else{"passthrough"}.into()]);
    if let Some(g)=s.keyframe_interval{a.extend(["-g".into(),g.to_string()]);}
    if s.codec=="hevc" && !a.windows(2).any(|p|p==["-tag:v","hvc1"]) {a.extend(["-tag:v".into(),"hvc1".into()]);}
    let mut copy=false;
    if info.audio.is_some() && s.audio_mode!="none" {
        info.map_audio(&mut a,0);
        let compatible=s.format=="mkv" || matches!(info.audio.as_ref().unwrap().codec.as_str(),"aac"|"mp3"|"alac"|"ac3"|"eac3");
        copy=match s.audio_mode.as_str(){"copy"=>{if !compatible || s.speed!=1. || s.sample_rate.is_some() || s.channels.is_some(){return Err("原样保留音频与当前容器、变速或音频参数不兼容，请选择自动或 AAC".into());}true},"auto"=>compatible && s.speed==1. && s.sample_rate.is_none() && s.channels.is_none(),_=>false};
        if copy {a.extend(["-c:a".into(),"copy".into()]);}else{
            a.extend(["-c:a".into(),"aac".into(),"-b:a".into(),format!("{}k",s.audio_bitrate_kbps)]);
            if let Some(r)=s.sample_rate{a.extend(["-ar".into(),r.to_string()]);}
            if let Some(c)=s.channels{a.extend(["-ac".into(),c.to_string()]);}
            if let Some(f)=command::atempo_chain(s.speed){a.extend(["-af".into(),f]);}
        }
    } else {a.push("-an".into());}
    a.extend(["-map_metadata".into(),"0".into(),"-map_chapters".into(),if s.speed==1.{"0"}else{"-1"}.into(),"-metadata:s:v:0".into(),"rotate=0".into()]);
    if s.format!="mkv"{a.extend(["-movflags".into(),"+faststart".into(),"-movie_timescale".into(),movie_timescale(info,s).to_string()]);}
    a.extend(["-progress".into(),"pipe:1".into(),"-nostats".into(),output.into()]);
    let duration=info.duration/s.speed;
    let mut e=crate::output_check::Expected::source(info,output,duration);
    e.signal=Some(signal);
    e.compare_frame_counts=s.fps.is_none()&&s.speed==1.;e.codec=s.codec.clone();e.width=plan.target.video.width;e.height=plan.target.video.height;e.fps=s.fps;
    e.video_duration=info.timing.video.duration.map(|d|d/s.speed);e.audio_duration=info.audio_index.and_then(|i|info.timing.audio.get(&i)).and_then(|t|t.duration).map(|d|d/s.speed);
    e.audio=if s.audio_mode=="none"{None}else{info.audio.as_ref().map(|a|if copy{(a.codec.clone(),a.channels,a.sample_rate)}else{("aac".into(),s.channels.unwrap_or(a.channels),s.sample_rate.unwrap_or(a.sample_rate))})};
    Ok(Transcode{args:a,expected:e})
}
pub fn run<F>(ffmpeg:&str,inputs:&[Input],settings:&Settings,hardware:&Hardware,mut jobs:Vec<Job>,cancel:&CancelToken,mut emit:F)->Result<Vec<Job>,String>
where F:FnMut(Event){
    settings.validate_new_task()?;
    if inputs.is_empty() || inputs.len()>1000 || jobs.len()>inputs.len(){return Err("转码队列无效".into());}
    let mut indices=HashSet::new();let mut destinations=HashSet::new();
    for j in &jobs {if j.index>=inputs.len() || inputs[j.index].path!=j.input || !indices.insert(j.index) || !Path::new(&j.output).is_absolute() || !destinations.insert(PathBuf::from(&j.output)) || !["pending"].contains(&j.status.as_str()) || !j.duration.is_finite() || j.duration<=0. {return Err("转码任务无效，请重新建立队列".into());}crate::output::protect_inputs(&j.output,inputs.iter().map(|i|i.path.as_str())).map_err(|e|e.to_string())?;}
    // Check all destinations before the first expensive encode, and again per job.
    let mut checked=HashSet::new();
    for j in &jobs {if checked.insert(Path::new(&j.output).parent()){crate::output::preflight(&j.output).map_err(|e|format!("输出目录 {}：{e}",Path::new(&j.output).parent().unwrap().display()))?;}}
    execution_check(inputs,settings,&jobs)?;
    let workers = settings.parallel_jobs.min(jobs.len());
    if workers == 0 { return Ok(jobs); }

    let mut progress = HashMap::new();
    let total: f64 = jobs.iter().map(|job| job.duration).sum();
    let mut processed = 0.;
    let mut report = |job: Job| {
        let fraction = match job.status.as_str() {
            "running" | "cancelled" => job.progress.clamp(0., 99.) / 100.,
            _ => 1.,
        };
        let amount = job.duration * fraction;
        let last: &mut f64 = progress.entry(job.index).or_default();
        processed += (amount - *last).max(0.);
        *last = last.max(amount);
        // Journaling and GUI events stay on the caller's thread.
        let overall = if progress.len() == indices.len() && processed >= total * (1. - 1e-12) {
            100.
        } else {
            (processed / total * 100.).clamp(0., 99.99)
        };
        emit(Event { job, overall });
    };
    let context = BatchRun { ffmpeg, inputs, settings, hardware, cancel, destinations: Mutex::new(destinations) };
    if workers == 1 {
        for job in &mut jobs {
            let Some(_work) = cancel.enter() else { break };
            context.process(job, |j| report(j.clone()));
            report(job.clone());
            if stops_queue(job, settings) { break; }
        }
    } else {
        let queue = Mutex::new((jobs.iter_mut(), false));
        let (sender, receiver) = mpsc::sync_channel(0);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let sender = sender.clone();
                let queue = &queue;
                let context = &context;
                scope.spawn(move || loop {
                    let job = {
                        let mut state = queue.lock().unwrap();
                        if state.1 || context.cancel.is_cancelled() { break; }
                        state.0.next()
                    };
                    let Some(job) = job else { break };
                    let Some(_work) = context.cancel.enter() else { break };
                    if queue.lock().unwrap().1 { break; }
                    context.process(job, |j| { let _ = sender.send(j.clone()); });
                    if stops_queue(job, context.settings) {
                        queue.lock().unwrap().1 = true;
                    }
                    let _ = sender.send(job.clone());
                });
            }
            drop(sender);
            for job in receiver { report(job); }
        });
    }
    Ok(jobs)
}

fn stops_queue(job: &Job, settings: &Settings) -> bool {
    job.status == "cancelled" || (!settings.continue_on_error
        && matches!(job.status.as_str(), "error" | "save_error" | "source_damaged" | "output_invalid" | "review_required"))
}

struct BatchRun<'a> {
    ffmpeg: &'a str,
    inputs: &'a [Input],
    settings: &'a Settings,
    hardware: &'a Hardware,
    cancel: &'a CancelToken,
    destinations: Mutex<HashSet<PathBuf>>,
}

impl BatchRun<'_> {
    fn process(&self, j: &mut Job, mut emit: impl FnMut(&Job)) {
        let Self { ffmpeg, inputs, settings, hardware, cancel, destinations } = self;
        let cancel = *cancel;
        let scope=crate::diagnostics::Scope::new(vec![j.input.clone()]);
        let job_started=cancel.active_time();let mut repair_started=None;let mut processing_started=None;
        j.timings_ms.clear();
        j.status="running".into();j.error.clear();j.warnings.clear();j.diagnostics=None;j.progress=0.;j.repair_applied=false;j.stage="checking".into();emit(j);
        let mut direct_stage=None;
        let result=(||->Result<u64,MergeError>{
            let (mut info,input_probe)=probe::probe_with_diagnostics(&probe::ffprobe_from_ffmpeg(ffmpeg),&j.input).map_err(MergeError::Probe)?;
            j.diagnostics=Some(crate::diagnostics::TranscodeDiagnostics{input_probe:input_probe.clone(),source_container_frames:info.container_video_frames,process_input_origin:"unknown".into(),source_integrity:"unknown".into(),frame_count_comparison:"not_checked".into(),execution_result:"in_progress".into(),save_result:"not_attempted".into(),..Default::default()});
            let mut repair_probe=None;let mut timing_repair=None;
            inputs[j.index].source.apply(&mut info).map_err(io)?;
            let original_info=info.clone();let source_container_frames=info.container_video_frames;
            if std::fs::symlink_metadata(&j.output).is_ok() {
                if settings.collision == "skip" { return Err(io("同名输出已存在")); }
                let mut reserved = destinations.lock().unwrap();
                let next = available_name(Path::new(&j.output), &reserved);
                j.output = next.to_string_lossy().into_owned();
                reserved.insert(next);
            }
            crate::output::protect_inputs(&j.output,inputs.iter().map(|i|i.path.as_str()))?;
            crate::output::preflight(&j.output)?;
            let final_output=j.output.clone();
            let mut transit=if settings.execution.enabled(){
                Some(crate::staging::Task::prepare(&settings.execution,&[j.input.clone()],&final_output,cancel,|p|{j.stage=p.stage.clone();j.transfer_recovery=p.recovery.clone();j.transfer=Some(p);emit(j);})?)
            }else{None};
            if let Some(t)=transit.as_ref(){info=probe::probe(&probe::ffprobe_from_ffmpeg(ffmpeg),&t.record.copies[0]).map_err(MergeError::Probe)?;inputs[j.index].source.apply(&mut info).map_err(io)?;}
            direct_stage=if transit.is_none(){Some(crate::output::StagedOutput::new(&j.output)?)}else{None};
            let stage=&mut direct_stage;
            let processing_path=if let Some(t)=transit.as_mut(){t.local_output(&j.output)?}else{stage.as_ref().unwrap().path()};
            let processing_dir=if let Some(t)=transit.as_ref(){PathBuf::from(&t.record.root)}else{stage.as_ref().unwrap().directory().to_path_buf()};
            let report=timing(&info).map_err(io)?;j.timing_status=report.status.clone();j.timing_reason=report.reason.clone();
            check_timing(&report,settings).map_err(io)?;
            cancel.checkpoint();
            if cancel.is_cancelled(){return Err(MergeError::Cancelled);}
            let needs_repair=repair_enabled(settings) && report.status=="repairable";
            let repair_share=if needs_repair{0.25}else{0.};
            // Validate output settings before performing a potentially expensive repair.
            let mut prepared=prepare_transcode(&info,settings,hardware,&processing_path).map_err(io)?;
            if needs_repair {
                repair_started=Some(cancel.active_time());j.stage="repairing".into();emit(j);
                let fixed=processing_dir.join("timing.mov").to_string_lossy().into_owned();
                if let Some(t)=transit.as_mut(){t.local_output(&fixed)?;t.local_output(&processing_dir.join("compatible-video.mp4").to_string_lossy())?;}else if let Some(stage)=stage.as_mut(){stage.register_file("timing.mov")?;stage.register_file("compatible-video.mp4")?;}
                let mut source=info.clone();if settings.audio_mode=="none"{source.audio=None;source.audio_index=None;}
                let options=crate::MergeOptions{mode:crate::Mode::Copy,repair_bframes:true,repair_policy:crate::RepairPolicy::Lossless,cancel:Some(cancel.clone()),..Default::default()};
                let mut on_repair=|p:f64|{
                    j.progress=(repair_share*p*100.).clamp(0.,99.);emit(j);
                };
                let diagnostics=if report.reason=="head_pts_rotation" {
                    crate::direct_concat::repair_head(&source,&fixed,cancel,&mut on_repair)?
                } else {
                    crate::compatibility::repair(ffmpeg,&source,&fixed,&processing_dir,&options,&mut on_repair)?
                };
                timing_repair=Some(diagnostics.clone());j.diagnostics.as_mut().unwrap().timing_repair=timing_repair.clone();
                j.timings_ms.insert("repair".into(),cancel.active_time().saturating_sub(repair_started.take().unwrap()).as_millis() as u64);
                if diagnostics["repaired_timestamp_files"].as_u64()!=Some(1) || diagnostics["requires_encoding"].as_bool()==Some(true){return Err(io("修复结果未通过无损检查，未开始转码"));}
                if let Some(stage)=stage.as_mut(){stage.accept_written_file("timing.mov")?;stage.accept_written_file("compatible-video.mp4")?;}
                let picture=info.picture_override.clone();
                let (fixed_info,fixed_probe)=probe::probe_with_diagnostics(&probe::ffprobe_from_ffmpeg(ffmpeg),&fixed).map_err(MergeError::Probe)?;
                info=fixed_info;repair_probe=Some(fixed_probe);
                // The repaired intermediate contains the chosen audio track as its first track.
                // Never reapply the original stream number to this remapped intermediate.
                info.picture_override=picture;j.repair_applied=true;
                let repaired=prepare_transcode(&info,settings,hardware,&processing_path).map_err(io)?;
                if repaired.expected.signal!=prepared.expected.signal {
                    return Err(io("时间轴修复改变了位深或亮度范围，已停止转码。"));
                }
                prepared=repaired;
            }
            let Transcode{args:a,mut expected}=prepared;
            expected.input_bytes=std::fs::metadata(&original_info.file).map(|m|m.len()).unwrap_or(0);
            let encode_started=cancel.active_time();processing_started=Some(encode_started);j.stage="encoding".into();emit(j);
            j.diagnostics.as_mut().unwrap().process_input_origin=if needs_repair{"intermediate"}else{"original"}.into();
            let process=crate::run_ffmpeg_diagnostics(ffmpeg,&a,"独立转码",info.duration/settings.speed,Some(cancel),|p|{
                let fraction=repair_share+(1.-repair_share)*p.clamp(0.,1.);
                let elapsed=cancel.active_time().saturating_sub(encode_started);let media_total=info.duration/settings.speed;let done=media_total*p;let rate=done/elapsed.as_secs_f64().max(0.001);j.transfer=Some(crate::staging::Progress{stage:"encoding".into(),percent:p*100.,done,total:media_total,rate,remaining_seconds:if rate>0.{Some((media_total-done)/rate)}else{None},elapsed_ms:elapsed.as_millis() as u64,unit:"media_seconds".into(),recovery:j.transfer_recovery.clone()});
                j.progress=(fraction*100.).clamp(0.,99.);emit(j);
            })?;
            j.diagnostics=Some(crate::diagnostics::TranscodeDiagnostics::started(process,source_container_frames));
            j.diagnostics.as_mut().unwrap().process_input_origin=if needs_repair{"intermediate"}else{"original"}.into();
            j.diagnostics.as_mut().unwrap().timing_repair=timing_repair;
            j.diagnostics.as_mut().unwrap().input_probe=input_probe;
            j.diagnostics.as_mut().unwrap().repair_probe=repair_probe;
            j.diagnostics.as_mut().unwrap().observed_stage_error=scope.report().observed_error;
            j.diagnostics.as_mut().unwrap().last_critical_stage=scope.report().last_critical_stage;
            j.diagnostics.as_mut().unwrap().stages=scope.report().runs;
            j.warnings=j.diagnostics.as_ref().unwrap().warnings();
            if cancel.is_cancelled(){return Err(MergeError::Cancelled);}
            if let Some(stage)=stage.as_mut(){let name=Path::new(&processing_path).file_name().unwrap().to_string_lossy();stage.accept_written_file(&name)?;}
            let bytes=std::fs::metadata(&processing_path).map_err(|e|io(e.to_string()))?.len();
            j.timings_ms.insert("processing".into(),cancel.active_time().saturating_sub(encode_started).as_millis() as u64);
            if let Some(stage)=stage.as_mut(){
                stage.retain()?;j.retained_output=processing_path;
                finish_direct(ffmpeg,j,&expected,cancel,stage,|job|emit(job))
            }else{
                // SSD execution remains frozen for this delivery.
                validate_output(ffmpeg,j,&expected,&processing_path,|job|emit(job))?;
                if quarantine_status(j).is_some(){return Err(io("成片需隔离复核，SSD 流程本轮未验收，未提交成片"));}
                j.stage="saving".into();j.progress=99.;j.retained_output=processing_path.clone();
                let t=transit.as_mut().unwrap();
                t.ready(&[processing_path],&j.output)?;j.transfer_recovery=t.record_path();
                match t.publish(ffmpeg,cancel,|p|{j.stage=p.stage.clone();j.transfer=Some(p);emit(j);}){
                    Ok(result)=>{j.output=result.outputs[0].clone();j.timings_ms=result.timings_ms;j.transfer_recovery=result.recovery;j.retained_output.clear();if result.cleanup_pending{j.stage="cleanup_pending".into();}else{j.transfer=None;}Ok(bytes)},Err(e)=>Err(e)
                }
            }

        })();
        if let Err(e)=&result{if let Some(f)=e.input_failure(){j.diagnostics.get_or_insert_with(Default::default).input_failure=Some(f.clone());}}
        match result {Ok(bytes)=>{j.status=if ["cleanup_pending","source_damaged","output_invalid","review_required"].contains(&j.stage.as_str()){j.stage.as_str()}else{"done"}.into();j.output_bytes=bytes;j.progress=100.;if j.status=="done"{j.stage="done".into();}},Err(MergeError::Cancelled)=>{j.status=if j.retained_output.is_empty(){"cancelled"}else{"save_error"}.into();j.error=if j.status=="save_error"{"回传已停止，SSD 成片已保留，可仅重试回传保存"}else{"已取消，可从本文件开头重试"}.into();},Err(e)=>{j.status=if !j.retained_output.is_empty(){"save_error"}else if settings.collision=="skip" && e.to_string().contains("同名输出已存在"){"skipped"}else{"error"}.into();j.error=e.to_string();}}
        if let Some(start)=repair_started{j.timings_ms.insert("repair".into(),cancel.active_time().saturating_sub(start).as_millis() as u64);}
        if let Some(start)=processing_started{j.timings_ms.entry("processing".into()).or_insert(cancel.active_time().saturating_sub(start).as_millis() as u64);}
        j.timings_ms.insert("total".into(),cancel.active_time().saturating_sub(job_started).as_millis() as u64);
        let d=j.diagnostics.get_or_insert_with(Default::default);d.stages=scope.report().runs;
        if ["error","cancelled"].contains(&j.status.as_str()) {d.failure_stage=Some(d.input_failure.as_ref().map(|f|f.stage.clone()).unwrap_or_else(||j.stage.clone()));d.failure_detail=Some(j.error.clone());d.execution_result=if j.status=="cancelled"{"cancelled"}else{"failed"}.into();}
        if let Some(d)=j.diagnostics.as_mut(){d.save_result=match j.status.as_str(){"done"|"cleanup_pending"=>"saved","save_error"=>"pending",_=>"withheld"}.into();}
        if let Some(stage)=direct_stage.as_ref(){if !stage.is_retained()&&["error","cancelled"].contains(&j.status.as_str()){if let Err(e)=stage.cleanup(){j.error.push_str(&format!("；临时文件待清理 {}：{e}",stage.directory().display()));}}}
        if !j.transfer_recovery.is_empty()&&!Path::new(&j.transfer_recovery).exists(){j.transfer_recovery.clear();}
    }
}

/// Abnormal artifacts stay inside their owned export directory, never at the final filename.
pub fn isolated(job:&Job)->bool{["source_damaged","output_invalid","review_required"].contains(&job.status.as_str())}
fn quarantine_status(job:&Job)->Option<&'static str>{
    let d=job.diagnostics.as_ref()?;
    if !d.basic_checks_passed{Some("output_invalid")}
    else if d.source_damaged(){Some("source_damaged")}
    else if d.needs_review(){Some("review_required")}else{None}
}
fn validate_output(ffmpeg:&str,j:&mut Job,e:&crate::output_check::Expected,path:&str,mut emit:impl FnMut(&Job))->Result<(),MergeError>{
 let start=std::time::Instant::now();let checked=crate::output_check::inspect(&probe::ffprobe_from_ffmpeg(ffmpeg),path,e);
 let d=j.diagnostics.get_or_insert_with(Default::default);d.source_integrity=if d.source_damaged(){"damaged_observed"}else if d.process_input_origin=="intermediate"&&d.process.log.input_decode_error_lines>0{"unknown_intermediate_error"}else if d.process.log.h264_reference_lines>0{"reference_anomaly_unconfirmed"}else{"not_observed"}.into();
 match checked{Ok((c,out,log))=>{d.output_probe=log;d.check_metadata(out.container_video_frames,e.compare_frame_counts);d.basic_checks_passed=c.status=="passed";d.basic_check=Some(c);},Err(err)=>{d.basic_checks_passed=false;d.basic_check=Some(crate::output_check::Check{status:"failed".into(),issues:vec![err.to_string()],..Default::default()});}}
 j.timings_ms.insert("output_check".into(),start.elapsed().as_millis() as u64);j.warnings=j.diagnostics.as_ref().unwrap().warnings();if let Some(c)=&j.diagnostics.as_ref().unwrap().basic_check{j.warnings.extend(c.warnings.clone());}emit(j);Ok(())
}
fn finish_direct(ffmpeg:&str,j:&mut Job,e:&crate::output_check::Expected,cancel:&CancelToken,stage:&mut crate::output::StagedOutput,mut emit:impl FnMut(&Job))->Result<u64,MergeError>{
    let path=stage.path();j.retained_output=path.clone();j.stage="output_check".into();emit(j);
    let bytes=std::fs::metadata(&path).map_err(|e|io(e.to_string()))?.len();
    validate_output(ffmpeg,j,e,&path,&mut emit)?;
    if let Some(status)=quarantine_status(j){
        j.stage=status.into();j.error=match status{
            "source_damaged"=>"源解码发现损坏；容错生成的成片已隔离，未作为普通成功输出".into(),
            "output_invalid"=>format!("成片基础检查失败，已隔离；不允许仅重试保存绕过校验：{}",j.diagnostics.as_ref().unwrap().basic_check.as_ref().map(|c|c.issues.join("；")).unwrap_or_default()),
            _ if j.diagnostics.as_ref().is_some_and(|d| d.process.log.video_timestamp_lines > 0) =>
                "视频时间戳异常，文件已暂存。请检查播放是否流畅。".into(),
            _ if j.diagnostics.as_ref().is_some_and(|d| d.process.log.h264_reference_lines > 0) =>
                "H.264 参考帧异常，成片已隔离。请检查画面。".into(),
            _=>"诊断或帧数元数据存在待复核差异，成片已隔离；尚未确认实际丢帧".into(),
        };emit(j);return Ok(bytes);
    }
    if cancel.is_cancelled(){return Err(MergeError::Cancelled);}
    j.stage="saving".into();j.progress=99.;emit(j);stage.commit_new()?;stage.release();
    if let Some(notice)=stage.cleanup_after_save(){j.stage="cleanup_pending".into();j.error=notice.message;}else{j.retained_output.clear();j.stage="done".into();}Ok(bytes)
}

/// Commit completed media only. No source probe, decoder or encoder is invoked.
pub fn retry_save(job:Job,inputs:&[Input])->Result<Job,String>{retry_save_with("ffmpeg",job,inputs)}
pub fn retry_save_with(ffmpeg:&str,job:Job,inputs:&[Input])->Result<Job,String>{retry_save_controlled(ffmpeg,job,inputs,&CancelToken::new(),|_|{})}
pub fn retry_save_controlled(ffmpeg:&str,mut job:Job,inputs:&[Input],cancel:&CancelToken,mut emit:impl FnMut(&Job))->Result<Job,String>{
    if job.status=="done"&&job.retained_output.is_empty(){return Ok(job);}
    if job.diagnostics.as_ref().is_some_and(|d|!d.basic_checks_passed||d.source_damaged()||d.needs_review()){return Err("成片未通过校验或需隔离复核，不能通过仅重试保存提交".into());}
    if !job.transfer_recovery.is_empty()&&["save_error","cleanup_pending"].contains(&job.status.as_str()){
        if job.index>=inputs.len()||inputs[job.index].path!=job.input{return Err("任务素材身份不符".into());}
        let mut latest=None;let recovery=job.transfer_recovery.clone();match crate::staging::retry(&recovery,ffmpeg,cancel,|p|{latest=Some(p.clone());job.stage=p.stage.clone();job.transfer=Some(p);emit(&job);}){
            Ok(outcome)=>{job.output=outcome.outputs[0].clone();job.output_bytes=outcome.output_bytes;job.timings_ms=outcome.timings_ms;job.transfer_recovery=outcome.recovery;job.status=if outcome.cleanup_pending{"cleanup_pending"}else{"done"}.into();job.stage=job.status.clone();job.progress=100.;job.retained_output.clear();job.error=if outcome.cleanup_pending{"成片已完成，临时文件待清理"}else{""}.into();job.transfer=latest;},
            Err(e)=>{job.error=format!("{e}；SSD 成片保留，未重新编码");job.transfer=latest;}
        }return Ok(job);
    }
    if job.status=="cleanup_pending"&&job.transfer_recovery.is_empty(){
        if job.index>=inputs.len()||inputs[job.index].path!=job.input||job.retained_output.is_empty(){return Err("没有可恢复的清理记录".into())}
        let stage=crate::output::StagedOutput::resume_cleanup(&job.retained_output,&job.output).map_err(|e|e.to_string())?;
        match stage.cleanup(){Ok(())=>{job.status="done".into();job.stage="done".into();job.error.clear();job.retained_output.clear();},Err(e)=>job.error=format!("成片已完成，临时文件仍待清理：{e}")}
        return Ok(job)
    }
    if job.status!="save_error" || job.index>=inputs.len() || inputs[job.index].path!=job.input || job.retained_output.is_empty(){return Err("没有可重试保存的成片".into());}
    let mut stage=crate::output::StagedOutput::resume(&job.retained_output,&job.output).map_err(|e|e.to_string())?;
    let output=available_name(Path::new(&job.output),&HashSet::new()).to_string_lossy().into_owned();
    crate::output::protect_inputs(&output,inputs.iter().map(|i|i.path.as_str())).map_err(|e|e.to_string())?;
    crate::output::read_only_preflight(&output).map_err(|e|e.to_string())?;

    let bytes=std::fs::metadata(stage.path()).map_err(|e|e.to_string())?.len();
    match stage.commit_new_to(&output){
        Ok(())=>{job.output=output;job.output_bytes=bytes;job.status="done".into();job.stage="done".into();job.progress=100.;job.error.clear();stage.release();if let Some(notice)=stage.cleanup_after_save(){job.status="cleanup_pending".into();job.stage="cleanup_pending".into();job.error=notice.message;}else{job.retained_output.clear();}},
        Err(e)=>{job.error=format!("{e}；成片仍保留，可再次仅重试保存");}
    }
    if let Some(d)=job.diagnostics.as_mut(){d.save_result=if ["done","cleanup_pending"].contains(&job.status.as_str()){"saved"}else{"pending"}.into();}
    Ok(job)
}

#[cfg(test)] mod tests {
    use super::*;
    #[test]fn mp4_mov_movie_clock_uses_output_audio_rate_not_stream_lcm(){
        let info=probe::parse_probe_json(r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":1280,"height":720,"pix_fmt":"yuv420p","avg_frame_rate":"2997/100","time_base":"1/11988"},{"codec_type":"audio","codec_name":"aac","channels":2,"sample_rate":"44100","time_base":"1/44100"}],"format":{"duration":"3428.101","format_name":"mov,mp4"}}"#,"/test/input.mp4").unwrap();
        let mut settings=Settings{preset:"custom".into(),hw:"cpu".into(),..Default::default()};
        for format in ["mp4","mov"] {
            settings.format=format.into();let args=command_args(&info,&settings,&Hardware::cpu(),&format!("/test/output.{format}")).unwrap();
            assert!(args.windows(2).any(|p|p==["-movie_timescale","44100"]));
            assert!(!args.iter().any(|p|p=="-video_track_timescale"));
            assert!(!args.iter().any(|p|p=="-r"));
        }
        assert!(3429_i64*44100 < i32::MAX as i64);
        assert!(330_i64*14685300 > i32::MAX as i64);
        settings.audio_mode="none".into();assert_eq!(movie_timescale(&info,&settings),1000);
        settings.audio_mode="aac".into();settings.sample_rate=Some(48000);assert_eq!(movie_timescale(&info,&settings),48000);
        settings.format="mkv".into();let args=command_args(&info,&settings,&Hardware::cpu(),"/test/output.mkv").unwrap();
        assert!(!args.iter().any(|p|p=="-movie_timescale"));
    }
    #[test]fn old_job_defaults_to_unverified_and_new_diagnostics_roundtrip(){
        let legacy=serde_json::json!({"index":0,"input":"/test/input.mp4","output":"/test/output.mp4","status":"done","error":"","duration":10.,"progress":100.,"output_bytes":4000});
        let mut job:Job=serde_json::from_value(legacy).unwrap();assert!(job.warnings.is_empty()&&job.diagnostics.is_none());
        let mut diagnostics=crate::diagnostics::TranscodeDiagnostics::started(Default::default(),Some(70328));diagnostics.check_metadata(Some(70314),true);
        job.warnings=diagnostics.warnings();job.diagnostics=Some(diagnostics);
        let restored:Job=serde_json::from_value(serde_json::to_value(&job).unwrap()).unwrap();assert_eq!(restored,job);assert!(restored.diagnostics.unwrap().basic_check.is_none());
    }
    #[test]fn balanced_q73_encoding_contract_keeps_original_media_parameters(){
        let info=probe::parse_probe_json(r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"pix_fmt":"yuv420p","avg_frame_rate":"2997/100","time_base":"1/11988"},{"codec_type":"audio","codec_name":"aac","channels":2,"sample_rate":"44100"}],"format":{"duration":"330","format_name":"mp4"}}"#,"/test/input.mp4").unwrap();
        let args=command_args(&info,&Settings::default(),&Hardware::forced("videotoolbox"),"/test/output.mp4").unwrap();
        for pair in [["-c:v","hevc_videotoolbox"],["-q:v","73"],["-allow_sw","0"],["-realtime","0"],["-pix_fmt","yuv420p"],["-fps_mode","passthrough"],["-c:a","copy"],["-movie_timescale","44100"]] {
            assert!(args.windows(2).any(|p|p==pair),"missing {pair:?}: {args:?}");
        }
        assert_eq!(args.windows(2).filter(|p|*p==["-tag:v","hvc1"]).count(),1);
        for flag in ["-r","-vf","-s","-ar","-color_range","-colorspace","-color_primaries","-color_trc","-video_track_timescale"] {assert!(!args.iter().any(|a|a==flag),"unexpected {flag}");}
    }
    #[test]fn bounded_diagnostic_job_has_a_small_serialized_budget(){
        let mut log=crate::diagnostics::LogSummary::default();log.capture_complete=true;
        for i in 0..100 {log.observe_probe_error(&format!("[error] {i} {}","x".repeat(1000)));}
        let mut d=crate::diagnostics::TranscodeDiagnostics::started(crate::diagnostics::RunDiagnostics{exit_code:Some(0),log:log.clone(),..Default::default()},Some(70328));
        d.input_probe=log.clone();d.repair_probe=Some(log.clone());d.output_probe=log;d.check_metadata(Some(70314),true);
        let mut job:Job=serde_json::from_value(serde_json::json!({"index":0,"input":"/test/input.mp4","output":"/test/output.mp4","status":"done","error":"","duration":10.,"progress":100.,"output_bytes":4000})).unwrap();
        job.warnings=d.warnings();job.diagnostics=Some(d);
        let bytes=serde_json::to_vec(&job).unwrap().len();assert!(bytes<12*1024,"job diagnostics too large: {bytes}");
        assert!(bytes*1000<16*1024*1024,"ordinary1000-item diagnostic payload exceeds project budget");
    }
    #[test]fn invalid_settings_and_conflicting_balanced_parameters_rejected(){let mut s=Settings::default();s.width=Some(1280);assert!(s.validate().is_err());s.width=None;s.hw="cpu".into();assert!(s.validate().is_err());s.preset="custom".into();assert!(s.validate().is_ok());s.speed=f64::NAN;assert!(s.validate().is_err());}
    #[test]fn names_preserve_extensionless_stem_and_never_replace(){let root=crate::workdir::create(None,"batch-names").unwrap();let p=root.join("视频_H265_20261111_1430.mp4");std::fs::write(&p,b"keep").unwrap();let second=available_name(&p,&HashSet::new());assert!(second.ends_with("视频_H265_20261111_1430 (2).mp4"));let mut used=HashSet::new();used.insert(second);assert!(available_name(&p,&used).ends_with("视频_H265_20261111_1430 (3).mp4"));assert_eq!(std::fs::read(p).unwrap(),b"keep");std::fs::remove_dir_all(root).unwrap();}
    #[test]fn staged_commit_refuses_existing_destination(){let root=crate::workdir::create(None,"batch-atomic").unwrap();let p=root.join("out.mp4");std::fs::write(&p,b"original").unwrap();{let mut s=crate::output::StagedOutput::new(p.to_str().unwrap()).unwrap();std::fs::write(s.path(),b"new").unwrap();assert!(s.commit_new().is_err());s.release();s.cleanup().unwrap();}assert_eq!(std::fs::read(p).unwrap(),b"original");assert_eq!(std::fs::read_dir(&root).unwrap().count(),1);std::fs::remove_dir_all(root).unwrap();}
}
#[cfg(test)]
mod signal_tests {
    use super::*;
    fn input(fmt: &str, range: &str) -> MediaInfo {
        let json = serde_json::json!({"streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"pix_fmt":fmt,"color_range":range,"r_frame_rate":"30/1","avg_frame_rate":"30/1","time_base":"1/15360","duration":"3"},{"codec_type":"audio","codec_name":"aac","channels":2,"sample_rate":"44100"}],"format":{"duration":"3","format_name":"mp4"}});
        probe::parse_probe_json(&json.to_string(), "/test/input.mp4").unwrap()
    }
    fn cpu() -> Settings {
        Settings {
            preset: "x265-medium".into(),
            hw: "cpu".into(),
            ..Default::default()
        }
    }
    #[test]
    fn encoder_clock_follows_software_passthrough_only() {
        for (fmt,range) in [("yuv420p","tv"), ("yuv420p10le","tv"), ("yuvj420p","pc")] {
            for (fps,speed) in [(None,1.), (Some(24.),1.), (None,1.5)] {
                let settings = Settings { fps, speed, ..cpu() };
                let args = command_args(&input(fmt,range),&settings,&Hardware::cpu(),"out.mp4").unwrap();
                assert_eq!(args.windows(2).filter(|w| *w == ["-enc_time_base:v","demux"]).count(), usize::from(fps.is_none() && speed == 1.));
            }
        }
    }
    #[test]
    fn mixed_sources_keep_individual_depth_range_and_audio() {
        let settings = cpu();
        settings.validate().unwrap();
        for (fmt, range, pixel, full) in [
            ("yuv420p10le", "unknown", "yuv420p10le", false),
            ("yuv420p10le", "pc", "yuv420p10le", true),
            ("yuvj420p", "pc", "yuv420p", true),
            ("yuv420p", "pc", "yuv420p", true),
            ("yuv420p", "tv", "yuv420p", false),
        ] {
            let info = input(fmt, range);
            let result = prepare_transcode(
                &info,
                &settings,
                &Hardware::forced("videotoolbox"),
                "result.mp4",
            )
            .unwrap();
            let args = &result.args;
            for pair in [
                ["-c:v", "libx265"],
                ["-crf", "20"],
                ["-preset", "medium"],
                ["-pix_fmt", pixel],
                ["-fps_mode", "passthrough"],
                ["-c:a", "copy"],
            ] {
                assert!(args.windows(2).any(|p| p == pair), "{pair:?}");
            }
            assert_eq!(args.windows(2).any(|p| p == ["-color_range:v", "pc"]), full);
            assert_eq!(
                args.iter().any(|x| x.contains("in_range=pc:out_range=pc")),
                full
            );
            let mut out = info.clone();
            out.video.codec = "hevc".into();
            let check = |o: &MediaInfo| {
                crate::output_check::evaluate(o, &Default::default(), &result.expected, 100).status
            };
            assert_eq!(check(&out), "passed");
            out.video.pix_fmt = if pixel == "yuv420p" {
                "yuv420p10le"
            } else {
                "yuv420p"
            }
            .into();
            assert_eq!(check(&out), "failed");
            out.video.pix_fmt = fmt.into();
            out.video.color_range = if full { "unknown" } else { "pc" }.into();
            assert_eq!(check(&out), "failed");
        }
    }
    #[test]
    fn videotoolbox_main10_no_software_fallback_or_downgrade() {
        let info = input("yuv420p10le", "tv");
        let args = command_args(
            &info,
            &Settings::default(),
            &Hardware::forced("videotoolbox"),
            "result.mp4",
        )
        .unwrap();
        for pair in [
            ["-c:v", "hevc_videotoolbox"],
            ["-allow_sw", "0"],
            ["-profile:v", "main10"],
            ["-pix_fmt", "p010le"],
        ] {
            assert!(args.windows(2).any(|p| p == pair));
        }
        for hw in [Hardware::cpu(), Hardware::forced("nvenc")] {
            assert!(command_args(&info, &Settings::default(), &hw, "x.mp4").is_err());
        }
        assert!(command_args(
            &input("yuv420p10le", "pc"),
            &Settings::default(),
            &Hardware::forced("videotoolbox"),
            "x.mp4"
        )
        .is_err());
    }
    #[test]
    fn unsafe_formats_and_hdr_rejected_before_processing() {
        for fmt in ["yuv422p10le", "yuv420p12le", "yuv420p16le", "unknown"] {
            assert!(command_args(&input(fmt, "tv"), &cpu(), &Hardware::cpu(), "x.mp4").is_err());
        }
        let mut info = input("yuv420p10le", "tv");
        let settings = Settings {
            preset: "custom".into(),
            codec: "h264".into(),
            ..cpu()
        };
        assert!(command_args(&info, &settings, &Hardware::cpu(), "x.mp4")
            .unwrap_err()
            .contains("10 位"));
        for transfer in ["smpte2084", "arib-std-b67"] {
            info.video.color_transfer = transfer.into();
            assert!(command_args(&info, &cpu(), &Hardware::cpu(), "x.mp4")
                .unwrap_err()
                .contains("HDR"));
        }
        assert!(command_args(&input("yuvj420p", "tv"), &cpu(), &Hardware::cpu(), "x.mp4").is_err());
    }
}
