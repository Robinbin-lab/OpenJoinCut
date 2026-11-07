//! Conservative smart cut: Baseline H.264, CFR, no B pictures, MP4/MOV.
//! Only boundary GOPs are encoded. Complete IDR GOPs keep compressed payloads.
//! AVC1 declares both source and boundary parameter sets before the first picture;
//! every result is decoded before commit (AVC3 is not supported by AVFoundation).
use std::{collections::HashMap,io::Read,path::Path,process::{Output,Stdio},thread,time::Duration};
use crate::{MediaInfo,MergeError,CancelToken,timeline::{TimelineItem,TimelineOptions}};
#[derive(Debug,Clone,Default,serde::Serialize)]
pub struct Report {pub copied_frames:usize,pub encoded_frames:usize,pub fallback_reason:Option<String>}
pub fn unavailable(info:&MediaInfo,opts:&TimelineOptions,ext:&str)->Option<String>{
 let v=&info.video;
 if v.codec!="h264"||!matches!(v.profile.as_str(),"Constrained Baseline"|"Baseline")||v.pix_fmt!="yuv420p" {return Some("首版精确高速仅支持无 B 帧的 8 位 H.264 Baseline 素材".into());}
 if ![24.,25.,30.,50.,60.].contains(&v.fps)||v.sar!="1:1"||v.rotate.rem_euclid(360)!=0||v.is_hdr(){return Some("当前帧率、显示比例或画面方向需要帧精确编码".into());}
 if !matches!(ext,"mp4"|"mov"){return Some("精确高速目前仅支持 MP4 / MOV 输出".into());}
 if info.picture_override.as_ref().unwrap_or(&opts.encode.picture).active()||crate::command::normalize_speed(opts.encode.speed)!=1.||opts.encode.tone_map||opts.target.as_ref().is_some_and(|t|!t.is_empty()) {return Some("画面调整、变速或指定输出规格需要帧精确编码".into());}
 None
}
// Bounded capture with cancellation, including long packet scans and validation.
fn capture(program:&str,args:&[String],cancel:Option<&CancelToken>)->Result<Output,MergeError>{
 let mut child=crate::proc::command(program).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e|MergeError::Spawn(e.to_string()))?;
 let read=|pipe:Box<dyn Read+Send>,limit:u64|thread::spawn(move||{let mut pipe=pipe;let mut bytes=Vec::new();let result=pipe.by_ref().take(limit+1).read_to_end(&mut bytes);let _=std::io::copy(&mut pipe,&mut std::io::sink());(result,bytes)});
 let stdout=read(Box::new(child.stdout.take().unwrap()),64*1024*1024);let stderr=read(Box::new(child.stderr.take().unwrap()),2*1024*1024);
 let mut cancelled=false;
 let status=loop{if cancel.is_some_and(CancelToken::is_cancelled){cancelled=true;let _=child.kill();}
  if let Some(s)=child.try_wait().map_err(|e|MergeError::Io(e.to_string()))?{break s;}thread::sleep(Duration::from_millis(30));};
 let (a,stdout)=stdout.join().map_err(|_|MergeError::Io("扫描读取失败".into()))?;let (b,stderr)=stderr.join().map_err(|_|MergeError::Io("扫描读取失败".into()))?;
 if cancelled{return Err(MergeError::Cancelled);}a.and(b).map_err(|e|MergeError::Io(e.to_string()))?;
 if stdout.len()>64*1024*1024||stderr.len()>2*1024*1024{return Err(MergeError::Io("素材超出精确高速检测范围".into()));}
 Ok(Output{status,stdout,stderr})
}
fn args(values:&[&str])->Vec<String>{values.iter().map(|s|s.to_string()).collect()}
fn scan(ffmpeg:&str,path:&str,cancel:Option<&CancelToken>)->Result<Vec<(f64,f64,bool)>,MergeError>{
 let out=capture(&crate::probe::ffprobe_from_ffmpeg(ffmpeg),&args(&["-v","error","-select_streams","v:0","-show_entries","packet=pts_time,dts_time,flags","-of","csv=p=0",path]),cancel)?;
 if !out.status.success(){return Err(MergeError::Io("无法读取精确高速时间轴".into()));}
 let mut result=vec![];for line in String::from_utf8_lossy(&out.stdout).lines().filter(|l|!l.trim().is_empty()){
  let row:Vec<_>=line.split(',').collect();if row.len()<3{continue;}
  let p=row[0].parse::<f64>().map_err(|_|MergeError::Io("视频时间戳缺失".into()))?;let d=row[1].parse::<f64>().map_err(|_|MergeError::Io("视频解码时间戳缺失".into()))?;
  result.push((p,d,row[2].contains('K')));
 }Ok(result)
}
fn headers_safe(ffmpeg:&str,path:&str,cancel:Option<&CancelToken>)->Result<bool,MergeError>{
 let out=capture(ffmpeg,&args(&["-v","info","-i",path,"-map","0:v:0","-c:v","copy","-bsf:v","trace_headers","-frames:v","1","-f","null","-"]),cancel)?;
 let text=String::from_utf8_lossy(&out.stderr);
 let ids:Vec<_>=text.lines().filter(|l|l.contains("seq_parameter_set_id")||l.contains("pic_parameter_set_id")).collect();
 Ok(out.status.success()&&!ids.is_empty()&&ids.iter().all(|l|l.split('=').next_back().is_some_and(|v|v.trim()=="0"))&&text.lines().any(|l|l.contains("nal_unit_type")&&l.split('=').next_back().is_some_and(|v|v.trim()=="5")))
}
struct Temp(std::path::PathBuf);impl Drop for Temp{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}
pub fn attempt(ffmpeg:&str,items:&[TimelineItem],infos:&HashMap<String,MediaInfo>,output:&str,opts:&TimelineOptions,progress:&mut impl FnMut(f64))->Result<Report,MergeError>{
 let fail=|reason:&str|Report{fallback_reason:Some(reason.into()),..Default::default()};
 let Some(first)=items.first() else{return Ok(fail("没有截取区间"));};
 if items.iter().any(|i|i.file!=first.file){return Ok(fail("精确高速目前只处理单素材截取"));}
 let info=infos.get(&first.file).ok_or_else(||MergeError::Io("缺少素材信息".into()))?;
 let ext=Path::new(output).extension().and_then(|s|s.to_str()).unwrap_or("mp4");
 if let Some(reason)=unavailable(info,opts,ext){return Ok(fail(&reason));}
 let work=Temp(crate::workdir::create(None,"ojc_exact")?);
 let result=(||{
  let packets=scan(ffmpeg,&info.file,opts.cancel.as_ref())?;let fps=info.video.fps;
  if packets.is_empty()||!packets[0].2||packets.iter().enumerate().any(|(n,(p,d,_))|!p.is_finite()||!d.is_finite()||(p-d).abs()>0.00002||(*p-n as f64/fps).abs()>0.00002){return Ok(fail("检测到 B 帧、变帧率或异常时间戳，改用帧精确编码"));}
  if !headers_safe(ffmpeg,&info.file,opts.cancel.as_ref())?{return Ok(fail("视频参数集或关键帧超出已验证范围，改用帧精确编码"));}
  let keys:Vec<usize>=packets.iter().enumerate().filter_map(|(i,p)|p.2.then_some(i)).chain(std::iter::once(packets.len())).collect();
  let mut pieces=vec![];let mut ranges=vec![];let mut report=Report::default();
  for item in items {
   let start=(item.start*fps-0.00001).ceil().max(0.) as usize;let end=((item.end*fps-0.00001).ceil().max(0.) as usize).min(packets.len());
   if end<=start{return Err(MergeError::Io("截取区间不包含完整画面".into()));}
   let left=keys.iter().copied().find(|&k|k>=start&&k<end);let right=keys.iter().copied().rev().find(|&k|k<=end&&k>start);
   let mut add=|a:usize,b:usize,copy:bool|{if b>a {pieces.push((a,b,copy));if copy{report.copied_frames+=b-a;}else{report.encoded_frames+=b-a;}}};
   if let (Some(l),Some(r))=(left,right){if l<r{add(start,l,false);add(l,r,true);add(r,end,false);}else{add(start,end,false);}}else{add(start,end,false);}
   ranges.push((start as f64/fps,(end-start) as f64/fps));
  }
  if report.copied_frames==0{return Ok(fail("区间内没有可直接拷贝的完整 GOP，使用帧精确编码"));}
  progress(0.08);let total_frames=report.copied_frames+report.encoded_frames;let mut list=String::new();let mut completed=0;let mut boundary=None;
  for (index,(a,b,copy)) in pieces.iter().enumerate(){
   let name=format!("part_{index}.ts");let path=work.0.join(&name);let duration=(*b-*a) as f64/fps;
   let mut command=args(&["-v","warning","-y","-ss",&format!("{:.9}",*a as f64/fps),"-i",&info.file,"-t",&format!("{duration:.9}"),"-map","0:v:0","-an"]);
   if *copy{command.extend(args(&["-c:v","copy"]));}else{command.extend(args(&["-c:v","libx264","-profile:v","baseline","-bf","0","-pix_fmt","yuv420p","-crf",&opts.encode.quality.unwrap_or(18).to_string(),"-preset","fast","-x264-params","sps-id=16:repeat-headers=1"]));}
   command.extend(args(&["-f","mpegts",&path.to_string_lossy()]));
   crate::timeline::run(ffmpeg,&command,"精确高速：边界 GOP",duration,opts.cancel.as_ref(),&mut |_|{})?;
   if !copy && boundary.is_none(){boundary=Some(path.clone());}
   if *copy&&!headers_safe(ffmpeg,&path.to_string_lossy(),opts.cancel.as_ref())?{return Ok(fail("复制段未从已验证的 IDR 开始，改用帧精确编码"));}
   list.push_str(&format!("file '{name}'\n"));completed+=b-a;progress(0.08+0.62*completed as f64/total_frames as f64);
  }
  let list_path=work.0.join("segments.txt");std::fs::write(&list_path,list).map_err(|e|MergeError::Io(e.to_string()))?;
  // Declare every SPS/PPS in avcC, including a tail-only encoded boundary. Merely
  // inserting new parameter sets mid-stream is insufficient for system decoders.
  let pictures=work.0.join("pictures.h264");
  crate::timeline::run(ffmpeg,&args(&["-v","warning","-y","-f","concat","-safe","0","-i",&list_path.to_string_lossy(),"-map","0:v:0","-c:v","copy","-bsf:v","h264_mp4toannexb","-f","h264",&pictures.to_string_lossy()]),"精确高速：汇集码流",0.,opts.cancel.as_ref(),&mut |_|{})?;
  let combined=work.0.join("combined.h264");let mut combined_file=std::fs::File::create(&combined).map_err(|e|MergeError::Io(e.to_string()))?;
  let mut header_inputs=vec![std::path::PathBuf::from(&info.file)];if let Some(path)=boundary{header_inputs.push(path);}
  for (n,input) in header_inputs.iter().enumerate(){
   let header=work.0.join(format!("headers_{n}.h264"));
   crate::timeline::run(ffmpeg,&args(&["-v","warning","-y","-i",&input.to_string_lossy(),"-map","0:v:0","-c:v","copy","-frames:v","1","-bsf:v","h264_mp4toannexb,filter_units=pass_types=7|8","-f","h264",&header.to_string_lossy()]),"精确高速：系统解码参数",0.,opts.cancel.as_ref(),&mut |_|{})?;
   let mut input=std::fs::File::open(header).map_err(|e|MergeError::Io(e.to_string()))?;std::io::copy(&mut input,&mut combined_file).map_err(|e|MergeError::Io(e.to_string()))?;
  }
  {use std::io::Write;let mut input=std::fs::File::open(pictures).map_err(|e|MergeError::Io(e.to_string()))?;let mut buffer=[0u8;65536];loop{
   if opts.cancel.as_ref().is_some_and(CancelToken::is_cancelled){return Err(MergeError::Cancelled);}
   let bytes=input.read(&mut buffer).map_err(|e|MergeError::Io(e.to_string()))?;if bytes==0{break;}combined_file.write_all(&buffer[..bytes]).map_err(|e|MergeError::Io(e.to_string()))?;
  }}drop(combined_file);
  // Stage next to the destination so committing is an atomic rename on its volume.
  let parent=Path::new(output).parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
  let stage=Temp(crate::workdir::create(Some(parent),"ojc_exact_export")?);let staged=stage.0.join(format!("result.{ext}"));
  let mut command=args(&["-v","warning","-y","-r",&fps.to_string(),"-f","h264","-i",&combined.to_string_lossy()]);
  let mut filters=vec![];
  if info.audio.is_some(){for (n,(start,duration)) in ranges.iter().enumerate(){
   command.extend(args(&["-ss",&format!("{start:.9}"),"-t",&format!("{duration:.9}"),"-i",&info.file]));
   filters.push(format!("[{}:{}]aresample=48000:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo,apad,atrim=duration={duration:.9},asetpts=N/SR/TB[a{n}]",n+1,info.audio_spec()));
  }
  filters.push(format!("{}concat=n={}:v=0:a=1[aout]",(0..ranges.len()).map(|n|format!("[a{n}]")).collect::<String>(),ranges.len()));
  command.extend(args(&["-filter_complex",&filters.join(";")]));}
  command.extend(args(&["-map","0:v:0","-c:v","copy","-bsf:v",&format!("setts=pts=N/({fps}*TB):dts=N/({fps}*TB):duration=1/({fps}*TB)"),"-tag:v","avc1"]));
  if info.audio.is_some(){command.extend(args(&["-map","[aout]"]));command.extend(crate::command::audio_encode_args(&opts.encode));}
  crate::container::push_muxer(&mut command,&staged.to_string_lossy());command.extend(args(&["-avoid_negative_ts","disabled","-use_editlist","1"]));command.push(staged.to_string_lossy().into_owned());
  crate::timeline::run(ffmpeg,&command,"精确高速：封装音视频",total_frames as f64/fps,opts.cancel.as_ref(),&mut |_|{})?;progress(0.8);
  let verified=scan(ffmpeg,&staged.to_string_lossy(),opts.cancel.as_ref())?;
  if verified.len()!=total_frames||verified.iter().enumerate().any(|(n,(p,d,_))|(*p-n as f64/fps).abs()>0.00002||(p-d).abs()>0.00002){return Ok(fail("接缝时间轴验证未通过，改用帧精确编码"));}
  let decoded=capture(ffmpeg,&args(&["-v","warning","-xerror","-i",&staged.to_string_lossy(),"-map","0:v:0","-f","null","-"]),opts.cancel.as_ref())?;
  if !decoded.status.success()||!decoded.stderr.is_empty(){return Ok(fail("接缝解码验证未通过，改用帧精确编码"));}
  if opts.cancel.as_ref().is_some_and(CancelToken::is_cancelled){return Err(MergeError::Cancelled);}
  std::fs::rename(staged,output).map_err(|e|MergeError::Io(e.to_string()))?;progress(1.);Ok(report)
 })();
 match result {Err(MergeError::Cancelled)=>Err(MergeError::Cancelled),Err(_)=>Ok(fail("精确高速验证未通过，已改用帧精确编码")),ok=>ok}
}
