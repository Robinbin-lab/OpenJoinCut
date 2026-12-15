//! Lightweight postconditions. One metadata probe, no frame/packet enumeration or decoder.
use crate::{probe::{self,MediaInfo},diagnostics::{LogSummary,Warning},MergeError};
#[derive(Debug,Clone,Default,serde::Serialize,serde::Deserialize,PartialEq)]
pub struct Check {pub status:String,pub issues:Vec<String>,pub warnings:Vec<Warning>,pub bytes:u64,pub elapsed_ms:u64}
#[derive(Debug,Clone,serde::Serialize,serde::Deserialize)]
pub struct Expected {
 #[serde(default,skip_serializing_if="Option::is_none")]
 pub(crate) signal:Option<crate::transcode_signal::Signal>,
 pub container:String,pub codec:String,pub width:u32,pub height:u32,
 pub fps:Option<f64>,pub audio:Option<(String,u32,u32)>,
 pub duration:f64,pub video_duration:Option<f64>,pub audio_duration:Option<f64>,pub tolerance:f64,pub input_bytes:u64,pub compare_frame_counts:bool,
}
impl Expected {
 pub fn source(info:&MediaInfo,path:&str,duration:f64)->Self{Self{signal:None,container:std::path::Path::new(path).extension().unwrap_or_default().to_string_lossy().to_lowercase(),codec:info.video.codec.clone(),width:info.video.width,height:info.video.height,fps:None,audio:info.audio.as_ref().map(|a|(a.codec.clone(),a.channels,a.sample_rate)),duration,video_duration:Some(duration),audio_duration:info.audio.as_ref().map(|_|duration),tolerance:1.0,input_bytes:0,compare_frame_counts:false}}
 pub fn target(&mut self,t:&crate::plan::Target,has_audio:bool){self.codec=t.codec.clone();self.width=t.video.width;self.height=t.video.height;self.fps=Some(t.video.fps);self.audio=has_audio.then(||(t.audio.codec.clone(),t.audio.channels,t.audio.sample_rate));}
}
fn valid_clock(s:&str)->bool{let Some((n,d))=s.split_once('/')else{return false};matches!((n.parse::<u64>(),d.parse::<u64>()),(Ok(n),Ok(d))if n>0&&d>0)}
pub fn evaluate(out:&MediaInfo,log:&LogSummary,e:&Expected,bytes:u64)->Check{
 let mut c=Check{status:"passed".into(),bytes,..Default::default()};
 let mut fail=|s:&str|c.issues.push(s.into());
 let container=match e.container.as_str(){"mp4"|"mov"|"m4v"=>out.container.split(',').any(|s|s=="mov"||s=="mp4"),"mkv"=>out.container.split(',').any(|s|s=="matroska"),"ts"=>out.container=="mpegts",x=>out.container.split(',').any(|s|s==x)};
 if bytes==0{fail("输出文件为空");}if !container{fail("输出容器不符合任务要求");}
 if out.video.codec!=e.codec{fail("视频编码不符合任务要求");}if (out.video.width,out.video.height)!=(e.width,e.height){fail("分辨率不符合实际输出方案");}
 if let Some(signal)=e.signal { if let Err(reason)=signal.verify(&out.video) { fail(&reason); } }
 if !valid_clock(&out.video.time_base){fail("输出视频时间基无效");}
 if let Some(fps)=e.fps{if !out.timing.nominal_fps.unwrap_or(out.video.fps).is_finite()||out.timing.nominal_fps.unwrap_or(out.video.fps)<=0.||(out.timing.nominal_fps.unwrap_or(out.video.fps)-fps).abs()>0.02_f64.max(fps*0.001){fail("输出帧率不符合指定的恒定帧率方案");}}
 if e.fps.is_some_and(|fps|(out.video.fps-fps).abs()>0.02_f64.max(fps*0.001)){c.warnings.push(Warning{code:"AVERAGE_FRAME_RATE_DIFFERS".into(),message:"平均帧率与目标标称帧率不同；可能由时长边界或混合时间轴引起，未据此确认丢帧。".into()});}
 let tolerance=e.tolerance.max(e.duration*0.001).max(2./out.video.fps.max(1.));
 if !out.duration.is_finite()||out.duration<=0.||(out.duration-e.duration).abs()>tolerance{fail("总体时长超出当前处理方式的合理范围");}
 for (name,actual,wanted) in [("视频",out.timing.video.duration,e.video_duration),("音频",out.audio_index.and_then(|i|out.timing.audio.get(&i)).and_then(|t|t.duration),e.audio_duration)]{
  if let (Some(a),Some(b))=(actual,wanted){if (a-b).abs()>tolerance{c.issues.push(format!("{name}轨道时长与处理方案不符"));}}
  else if wanted.is_some(){c.warnings.push(Warning{code:"STREAM_DURATION_UNAVAILABLE".into(),message:format!("{name}轨道未提供独立时长；已检查总体时长，未据此声称全片完整。")});}
 }
 match (&out.audio,&e.audio){(None,Some(_))=>c.issues.push("需要保留的音轨缺失".into()),(Some(_),None)=>c.issues.push("输出出现了未要求的音轨".into()),(Some(a),Some((codec,ch,sr)))=>{if a.codec!=*codec||a.channels!=*ch||a.sample_rate!=*sr{c.issues.push("音频编码、声道或采样率不符合处理策略".into());}},_=>{}}
 if log.chapter_reference_error_lines>0{c.issues.push("成片章节引用无效".into());}if log.error_lines>log.chapter_reference_error_lines{c.issues.push("成片探测报告错误（归因未知），详见诊断摘要".into());}
 if e.input_bytes>0&&bytes>e.input_bytes.saturating_add(e.input_bytes/20){c.warnings.push(Warning{code:"OUTPUT_LARGER_THAN_INPUT".into(),message:"成片体积大于原素材；质量编码不保证压缩率，未据此判定文件损坏。".into()});}
 if !c.issues.is_empty(){c.status="failed".into();}c
}
pub(crate) fn inspect(ffprobe:&str,path:&str,e:&Expected)->Result<(Check,MediaInfo,LogSummary),MergeError>{let start=std::time::Instant::now();let bytes=std::fs::File::open(path).and_then(|f|f.metadata()).map_err(|e|MergeError::Io(format!("输出不可读取：{e}")))?.len();let (out,log)=probe::probe_with_diagnostics(ffprobe,path).map_err(MergeError::Probe)?;let mut c=evaluate(&out,&log,e,bytes);c.elapsed_ms=start.elapsed().as_millis() as u64;Ok((c,out,log))}
pub(crate) fn require(c:&Check,path:&str)->Result<(),MergeError>{if c.status=="passed"{Ok(())}else{Err(MergeError::Io(format!("基础输出检查失败：{}；未发布成片，暂存位置：{path}",c.issues.join("；"))))}}
#[cfg(test)]mod tests{
 use super::*;
 fn sample()->MediaInfo{probe::parse_probe_json(r#"{"streams":[{"index":0,"codec_type":"video","codec_name":"h264","width":320,"height":180,"time_base":"1/15360","avg_frame_rate":"30/1","duration":"4"},{"index":1,"codec_type":"audio","codec_name":"aac","channels":2,"sample_rate":"48000","duration":"4"}],"format":{"duration":"4","format_name":"mov,mp4,m4a,3gp,3g2,mj2"}}"#,"/synthetic/source.mp4").unwrap()}
 #[test]fn postconditions_are_independent_and_metadata_only(){let info=sample();let mut e=Expected::source(&info,"result.mp4",4.);e.fps=Some(30.);let mut log=LogSummary::default();log.capture_complete=true;assert_eq!(evaluate(&info,&log,&e,100).status,"passed");
 for kind in 0..10{let mut bad=info.clone();match kind{0=>bad.video.codec="hevc".into(),1=>bad.video.width=640,2=>bad.video.height=360,3=>bad.container="matroska".into(),4=>bad.audio=None,5=>bad.audio.as_mut().unwrap().channels=1,6=>bad.audio.as_mut().unwrap().sample_rate=44100,7=>bad.video.fps=25.,8=>bad.video.time_base="0/0".into(),_=>bad.timing.video.duration=Some(1.)};assert_eq!(evaluate(&bad,&log,&e,100).status,"failed","case {kind}");}
 let mut out=info.clone();out.timing.audio.get_mut(&1).unwrap().duration=Some(0.1);assert_eq!(evaluate(&out,&log,&e,100).status,"failed");
 }
 #[test]fn variable_rate_missing_durations_and_larger_size_are_not_corruption(){let mut info=sample();let mut e=Expected::source(&info,"result.mp4",4.);e.input_bytes=100;info.video.fps=29.62;info.timing=Default::default();let c=evaluate(&info,&LogSummary::default(),&e,200);assert_eq!(c.status,"passed");assert!(c.warnings.iter().any(|w|w.code=="OUTPUT_LARGER_THAN_INPUT"));assert!(c.warnings.iter().any(|w|w.code=="STREAM_DURATION_UNAVAILABLE"));}
 #[test]fn copied_legal_track_offsets_need_not_be_forcibly_aligned(){let mut info=sample();info.timing.video.duration=Some(3.);info.timing.audio.get_mut(&1).unwrap().duration=Some(4.);let mut e=Expected::source(&info,"result.mp4",4.);e.video_duration=Some(3.);assert_eq!(evaluate(&info,&LogSummary::default(),&e,100).status,"passed");}
}
