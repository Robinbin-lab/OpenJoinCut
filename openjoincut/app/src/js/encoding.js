/* An encoding scheme is scoped to Encode mode. It never mutates Smart's codec. */
let encodingScheme="h264", baselinePath="", baselineCustom=false;
function activeEncodingProfile(){return $("mode").value==="encode"?encodingScheme:"";}
function activeHardware(){return activeEncodingProfile()==="balanced-hevc"?"auto":$("hw").value;}
function effectiveCodec(){const p=activeEncodingProfile();return p==="balanced-hevc"?"hevc":p==="h264"?"h264":$("qCodec").value;}
function rebuildBaseline(){
  if(baselinePath && !files.some(f=>f.path===baselinePath))baselinePath="";
  const el=$("outputBaseline");el.replaceChildren(new Option("首个视频（默认）",""));
  files.forEach((f,i)=>el.add(new Option(`视频 ${i+1} · ${f.name}`,f.path)));
  el.add(new Option("自定义规格","custom"));
  el.value=baselineCustom?"custom":baselinePath;
}
function markEncodingCustom(keepCodec=false){
  const previous=activeEncodingProfile();
  if($("mode").value==="encode" && previous!=="custom"){
    if(!keepCodec)$("qCodec").value=previous==="balanced-hevc"?"hevc":"h264";
    encodingScheme="custom";$("encodingScheme").value=encodingScheme;
  }
}
function paintEncodingScheme(){
  const profile=activeEncodingProfile();
  $("encodingSchemeRow").classList.toggle("hide",$("mode").value!=="encode");
  $("encodingScheme").value=encodingScheme;
  const available=hwInfo?.hevc==="hevc_videotoolbox";
  $("encodingScheme").querySelector('[value="balanced-hevc"]').disabled=!available;
  $("encodingScheme").title=available?"均衡使用 H.265 硬件编码":"均衡方案需要可用的 Apple H.265 硬件编码器";
  if(profile==="balanced-hevc")$("quality").disabled=true;
  $("quality").placeholder=profile==="balanced-hevc"?"自动（均衡）":"留空 = 编码器默认";
}
$("encodingScheme").onchange=()=>{
  if($("encodingScheme").value==="custom" && encodingScheme!=="custom")$("qCodec").value=encodingScheme==="balanced-hevc"?"hevc":"h264";
  encodingScheme=$("encodingScheme").value;
  if(encodingScheme==="balanced-hevc")$("qFormat").value="mp4";
  paintEncodingScheme();syncOutputName();refreshPlan();
};
$("outputBaseline").onchange=()=>{
  baselineCustom=$("outputBaseline").value==="custom";
  baselinePath=baselineCustom?"":$("outputBaseline").value;
  if(!baselineCustom){for(const id of ["tw","th","tfps","qSize","qFps"])$(id).value="";}
  if(baselineCustom)$("encodingSettings").open=true;
  refreshPlan();
};
for(const id of ["quality","bitrate","qCodec"]){$(id).addEventListener("change",()=>{markEncodingCustom(id==="qCodec");refreshPlan();});}
for(const id of ["qSize","qFps"]){$(id).addEventListener("change",()=>{baselineCustom=true;rebuildBaseline();refreshPlan();});}
$("showProcessing").onclick=()=>{
  $("moreSettings").open=true;$("processingDetails").open=true;
  $("processingDetails").scrollIntoView({block:"nearest",behavior:"smooth"});
};
function paintProcessingPlan(plan){
  const count=plan.files.filter(f=>f.action==="transcode").length;
  const audioOnly=plan.files.filter(f=>f.action==="remux").length;
  const copied=plan.files.length-count;
  const label=plan.strategy==="encode-concat"?`本次将重新编码全部 ${files.length} 个视频`
    :plan.strategy==="smart-cut"?"精确高速 · 验证后执行"
    :count?`视频原样保留 ${copied} 个 · 重新编码 ${count} 个`
    :audioOnly||plan.audio_compatibility?"视频原样保留 · 音频兼容处理":"原样合并，无需重新编码";
  $("processingSummary").textContent=label;$("processingSummary").dataset.copy=String(count===0&&plan.strategy!=="encode-concat");
  $("showProcessing").classList.toggle("hide",plan.strategy!=="hybrid"&&!plan.audio_compatibility);
  const index=baselinePath?files.findIndex(f=>f.path===baselinePath):0;
  const base=baselineCustom?"自定义规格":`以第 ${Math.max(0,index)+1} 个视频为准`;
  const codec=effectiveCodec() || files[Math.max(0,index)]?.video.codec || "";
  $("outputSpec").textContent=`${base} · ${codec.toUpperCase().replace("HEVC","H.265").replace("H264","H.264")} · ${plan.width}×${plan.height} · ${plan.fps.toFixed(2)} fps`;
  $("processingFiles").replaceChildren();
  plan.files.forEach(f=>{const li=document.createElement("li");li.textContent=`${f.name}：${{copy:"原样保留",remux:"视频保留，音频兼容处理",transcode:"按输出基准重新编码"}[f.action]||"待分析"}`;$("processingFiles").append(li);});
  if(activeEncodingProfile()==="balanced-hevc"&&files.length===1&&currentSpeed()===1&&files[0].audio?.codec==="aac"){
    $("audInfo").textContent="已选 AAC 音轨 · 原样保留";
  }
}
