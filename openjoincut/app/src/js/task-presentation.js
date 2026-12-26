/* Presentation only: task status, diagnostics and retry eligibility stay unchanged. */
// Project IPC may reorder object properties. Array order remains meaningful.
function stableBatchKey(value){
  const normalize=v=>Array.isArray(v)?v.map(normalize):v&&typeof v==="object"?Object.fromEntries(Object.keys(v).sort().map(k=>[k,normalize(v[k])])):v;
  return JSON.stringify(normalize(value));
}
function userFacingError(error, fallback="处理失败，原因未知。请查看错误详情。") {
  const text=String(error||"");
  const audio=parseMergeAudioCompatibility(text);
  if(audio)return audio.reason==="audio_timing"?"音轨时间轴无法直接拼接。":"当前格式无法原样保存音轨。";
  if(/输出文件已存在，请更换文件名/.test(text))return "输出文件已存在，请更换文件名。";
  const pending=parseOutputPending(text);
  if(pending?.cancelled)return "保存已停止，成片已保留。";
  if(pending)return /章节/.test(pending.message)?"章节已修复，尚未保存。可重试保存。":"视频处理已完成，尚未保存。可重试保存，无需重新编码。";
  const failure=parseInputFailure(text);
  if(failure)return `${failure.input.split(/[\\/]/).pop()}：音轨 #${failure.stream_index??"未知"} 无法解码（修复前检查）。位置：${failure.media_time_seconds==null?"未知":failure.media_time_seconds+" 秒"}。请更换文件或选择其他音轨。`;

  if(/输出文件名过长/.test(text))return "输出文件名过长，请缩短后重试。";
  if(/输出文件.*变化|无法安全替换/.test(text))return "输出文件已变化，成片已保留。请使用新的文件名。";
  if(/Mac 无法预览成片|成片缺少 Mac 快速预览|无法确定成片的预览位置/.test(text))return "成片未通过 Mac 快速预览检查，已暂存。请尝试 H.264 编码。";
  if(/章节封装失败/.test(text))return "视频处理已结束，但章节封装失败。成片暂存在工作目录，请查看错误详情。";
  if(/No space left on device|空间不足|剩余空间不足/i.test(text))return "磁盘空间不足，请释放空间或更换输出目录。";
  if(/Permission denied|Read-only file system|只读文件系统|没有写入权限/i.test(text))return "输出目录不可写，请检查权限或更换目录。";
  if(/No such file or directory|素材不存在|文件不存在/i.test(text))return "找不到所需文件，请检查磁盘连接或重新选择。";
  if(/Invalid data found when processing input|Error while decoding|corrupt decoded frame|corrupt input packet/i.test(text))return "部分视频数据无法读取，请查看错误详情。";
  if(/不符合|时长.*不符|音轨缺失/.test(text))return "输出文件与设置不符，请检查导出设置后重试。";
  return fallback;
}
function warningText(warning){
 const labels={H264_REFERENCE_ANOMALY:"H.264 参考帧异常",VIDEO_TIMESTAMP_ANOMALY:"视频时间戳异常",CHAPTER_REFERENCES_REBUILT:"章节引用已重建",TEMP_CLEANUP_PENDING:"临时文件清理失败",OUTPUT_LARGER_THAN_INPUT:"成片体积大于原素材",FRAME_COUNT_METADATA_MISMATCH:"文件记录的帧数与原素材不同",AVERAGE_FRAME_RATE_DIFFERS:"平均帧率与设置不同",STREAM_DURATION_UNAVAILABLE:"部分轨道缺少时长信息",INPUT_CHAPTER_REFERENCE_ERROR:"原素材章节信息异常",REPAIR_CHAPTER_REFERENCE_ERROR:"修复文件章节信息异常",OUTPUT_CHAPTER_REFERENCE_ERROR:"成片章节信息异常",INPUT_PROBE_ERROR:"读取原素材信息时出现错误",REPAIR_PROBE_ERROR:"读取修复文件信息时出现错误",OUTPUT_PROBE_ERROR:"读取成片信息时出现错误",DIAGNOSTICS_INCOMPLETE:"处理记录不完整",INPUT_DECODE_ERROR:"部分视频数据无法读取",FFMPEG_ERROR_LOG:"处理过程中出现错误",SOURCE_CORRUPTION_SUSPECTED:"发现视频数据异常",FFMPEG_WARNING_LOG:"处理日志包含提示",PROCESS_STAGE_DIAGNOSTIC:"处理过程中出现异常",FFMPEG_REPORTED_DROPS:"处理过程中有丢帧记录",FFMPEG_REPORTED_DUPLICATES:"处理过程中有重复帧记录"};
 return labels[warning.code]||warning.message||"处理日志包含提示";
}
function timingSummary(reports){
 const count=predicate=>reports.filter(predicate).length;
 const parts=[[count(r=>r.status==="repairable"),"个可无损修复"],[count(r=>r.anomaly&&r.status!=="repairable"),"个暂时无法修复"],[count(r=>r.status==="unsupported"&&!r.anomaly),"个暂不支持检测"],[count(r=>r.status==="error"&&!r.anomaly),"个检测失败"]].filter(([n])=>n).map(([n,text])=>`${n} ${text}`);
 return parts.join(" · ")||"开头抽查未发现时间轴异常";
}
function batchJobView(job) {
  const status={pending:"等待处理",running:"正在转码",done:"已完成",error:"处理失败",save_error:"转码完成，保存失败",cleanup_pending:"已完成",cancelled:"已停止",skipped:"已跳过",source_damaged:"原视频损坏",output_invalid:"输出文件异常",review_required:"处理异常"}[job.status]||"状态未知";
  const messages={
    pending:"",running:"",done:"",
    error:userFacingError(job.diagnostics?.input_failure?JSON.stringify(job.diagnostics.input_failure):job.error),
    save_error:"请重试保存，无需重新转码。",
    cleanup_pending:"成片已保存，临时文件清理失败。",
    cancelled:"继续时将重新处理当前文件。",
    skipped:job.stage==="preflight_unsupported"?"暂不支持此视频，原因见详情。":/符合目标/.test(job.error||"")?"符合目标规格。":/同名/.test(job.error||"")?"存在同名文件。":"原因见详情。",
    source_damaged:"原视频部分内容无法读取，请更换文件或重新下载。",
    output_invalid:job.diagnostics?.basic_check?.issues?.join("；")||"请查看详情和生成文件。",
    review_required:job.diagnostics?.process?.log?.video_timestamp_lines?"文件已暂存，请检查播放是否流畅。":job.diagnostics?.process?.log?.h264_reference_lines?"成片已隔离，请检查画面。":"转码时出现异常，请查看详情和生成文件。"
  };
  const warnings=job.warnings||[];
  return {status,message:messages[job.status]??"无法识别此状态，请查看详情。",warning:[...new Set(warnings.map(warningText))].join("；"),warnings};
}
function batchQueueView(jobs, running, saving=false) {
  const count=status=>jobs.filter(j=>j.status===status).length;
  const done=count("done")+count("cleanup_pending"), failed=count("error");
  const review=jobs.filter(j=>["source_damaged","output_invalid","review_required"].includes(j.status)).length;
  const pending=count("pending")+count("cancelled"), save=count("save_error"), skipped=count("skipped");
  const parts=[`已完成 ${done} / ${jobs.length}`];
  for(const [label,n] of [["失败",failed],["待保存",save],["异常",review],["已跳过",skipped],["等待",pending]])if(n)parts.push(`${label} ${n}`);
  const title=running?(saving?"正在保存视频":"正在批量转码"):(failed||review||save)?[failed?`${failed} 个文件处理失败`:"",save?`${save} 个文件尚未保存`:"",review?`${review} 个文件处理异常`:""].filter(Boolean).join(" · "):pending?"已停止":skipped===jobs.length&&jobs.length?"已跳过":"已完成";
  return {title,summary:parts.join(" · "),pending};
}

function parseInputFailure(value){
 try{const text=String(value||""),start=text.indexOf("{");if(start<0)return null;const f=JSON.parse(text.slice(start));return f.kind==="input_check"&&f.stream_kind==="audio"&&typeof f.input==="string"?f:null;}catch{return null;}
}

function parseOutputPending(value){
 const text=String(value||"");try{const start=text.indexOf("{");if(start<0)return null;const d=JSON.parse(text.slice(start));return d?.kind==="output_pending"&&typeof d.path==="string"&&typeof d.message==="string"?d:null;}catch{return null;}
}

function parseMergeAudioCompatibility(value){
  const text=String(value||""),start=text.indexOf("{");
  if(start<0)return null;
  try{
    const error=JSON.parse(text.slice(start));
    return error?.kind==="merge_audio_compatibility" && ["audio_timing","audio_encoding_required"].includes(error.reason)?error:null;
  }catch{return null;}
}
