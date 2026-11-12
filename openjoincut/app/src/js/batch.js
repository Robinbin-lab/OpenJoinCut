/* Independent transcoding. Queue documents contain references, never media bytes. */
const batchDefaults=()=>({preset:"balanced-hevc",codec:"hevc",hw:"auto",rate_control:"quality",quality:null,bitrate_kbps:null,width:null,height:null,fps:null,fit:"fit",speed:1,audio_mode:"auto",audio_bitrate_kbps:192,sample_rate:null,channels:null,format:"mp4",folder:"",collision:"rename",skip_target:true,continue_on_error:true,skip_unsupported:appPreferences?.batch_skip_unsupported??false,threads:null,keyframe_interval:null,repair_bframes:null,execution:{mode:"direct",work_dir:appPreferences?.ssd_work_dir||"",verification:appPreferences?.ssd_verification||"sha256"}});
let batchSettings=batchDefaults(),batchJobs=[],batchKey="",batchPlanning=false,batchGeneration=0,batchStarting=false,batchCancelling=false,batchStartedAt=0,batchOverall=0,batchTimer=0,batchShowingProgress=false,batchSaving=false;
const batchStatus=s=>({pending:"待转码",running:"正在转码",done:"已完成",error:"失败",save_error:"成片待保存",cleanup_pending:"成片完成 · 临时文件待清理",cancelled:"已取消",skipped:"已跳过",source_damaged:"源损坏 · 已隔离",output_invalid:"输出异常 · 已保留",review_required:"需复核 · 已隔离"}[s]||"待转码");
const batchInputs=()=>files.map(f=>({path:f.path,source:{...sourceOptions(f),picture:effectivePicture(f)}}));
const batchFingerprint=()=>JSON.stringify({inputs:batchInputs(),settings:batchSettings});
function batchQueueProgress(){const total=batchJobs.reduce((n,j)=>n+j.duration,0);return total?batchJobs.reduce((n,j)=>n+j.duration*(["done","skipped","cleanup_pending","source_damaged","output_invalid","review_required"].includes(j.status)?1:j.progress/100),0)/total*100:0;}
function batchStamp(){const d=new Date(),p=n=>String(n).padStart(2,"0");return `${d.getFullYear()}${p(d.getMonth()+1)}${p(d.getDate())}_${p(d.getHours())}${p(d.getMinutes())}`;}
function restoreBatchDocument(doc,relocated=false,history=false){
  agentTaskId="";
  batchSettings={...batchDefaults(),...(doc?.settings||{})};delete batchSettings.verification;batchJobs=projectClone(doc?.jobs||[]);batchKey=doc?.key||"";
  // v6 queue signatures predate the repair setting. Normalize added defaults
  // before comparing, so an upgrade does not forget completed files.
  if(batchKey){try{const key=JSON.parse(batchKey);key.settings={...batchDefaults(),...key.settings};delete key.settings.verification;batchKey=JSON.stringify(key);}catch{batchKey="";}}
  for(const j of batchJobs){if(j.status==="verification_pending")j.status="review_required";if(j.status==="verification_failed")j.status="output_invalid";}
  if(!history)for(const j of batchJobs)if(j.status==="running"){if(["full_decode","output_check"].includes(j.stage)&&j.retained_output){j.status="review_required";j.error="旧版中断的成片已保留，需人工复核；本版不再执行通用全片校验";}else if((["saving","returning","verifying","decode_verify","cleanup"].includes(j.stage))&&(j.retained_output||j.transfer_recovery)){j.status="save_error";j.error="上次保存中断，成片已保留，可仅重试保存";}else{j.status="cancelled";j.progress=0;j.error="上次处理中断，继续时从本文件开头重试";}}
  if(relocated || batchKey!==batchFingerprint()){agentTaskId="";batchJobs=[];batchKey="";}
  batchShowingProgress=false;paintBatchSettings();
}
function paintBatchWorkspace(){
  if(appMode!=="transcode")return;
  if(batchKey && batchKey!==batchFingerprint()){agentTaskId="";batchJobs=[];batchKey="";}
  setStatus(`${batchSettings.preset==="balanced-hevc"?"均衡 · H.265 硬件":batchSettings.codec==="hevc"?"H.265":"H.264"} · ${files.length} 个文件，分别输出`);
  for(const el of document.querySelectorAll("[data-batch-index]"))el.textContent=batchStatus(batchJobs.find(j=>j.index===Number(el.dataset.batchIndex))?.status||"pending");
}
const batchFields={batchPreset:"preset",batchCodec:"codec",batchHw:"hw",batchRate:"rate_control",batchQuality:"quality",batchBitrate:"bitrate_kbps",batchFps:"fps",batchFit:"fit",batchSpeed:"speed",batchAudioMode:"audio_mode",batchAudioBitrate:"audio_bitrate_kbps",batchSampleRate:"sample_rate",batchChannels:"channels",batchFormat:"format",batchFolder:"folder",batchCollision:"collision",batchThreads:"threads",batchGop:"keyframe_interval"};
const batchNumeric=new Set(["quality","bitrate_kbps","fps","speed","audio_bitrate_kbps","sample_rate","channels","threads","keyframe_interval"]);
function paintBatchSettings(){
  for(const [id,key] of Object.entries(batchFields)){const el=$(id);if(el.tagName==="SELECT")setProjectSelect(id,batchSettings[key]);else el.value=batchSettings[key]??"";}
  const size=batchSettings.width?`${batchSettings.width}x${batchSettings.height}`:"";
  $("batchSize").value=[...$("batchSize").options].some(o=>o.value===size)?size:"custom";
  $("batchWidth").value=batchSettings.width??"";$("batchHeight").value=batchSettings.height??"";
  $("batchSkipTarget").checked=batchSettings.skip_target;$("batchContinue").checked=batchSettings.continue_on_error;$("batchSkipUnsupported").checked=batchSettings.skip_unsupported;
  paintBatchControls();paintBatchAudio();paintBatchSummary();paintBatchTiming();paintBatchLocation();paintExecution("batch");
}
function paintBatchControls(){
  const balanced=batchSettings.preset==="balanced-hevc";
  $("batchPreset").querySelector('[value="balanced-hevc"]').disabled=hwInfo?.hevc!=="hevc_videotoolbox";
  $("batchHw").options[0].textContent=hwInfo?.family==="videotoolbox"?"Apple 硬件编码":"硬件编码（实际检测）";
  $("batchQuality").disabled=balanced;
  $("batchQuality").placeholder=balanced?"自动（均衡）":"默认：H.264 21 / H.265 24";
  $("batchQualityHint").textContent=balanced?"均衡使用已验证的 Apple H.265 硬件参数；支持 8 位 SDR。":"质量参数使用统一的 0–51 档位，数值越小质量越高；程序按编码器映射，不能直接比较不同编码器的数值。";
  $("batchQualityLabel").classList.toggle("hide",batchSettings.rate_control!=="quality");$("batchBitrateLabel").classList.toggle("hide",batchSettings.rate_control!=="bitrate");
  for(const id of ["batchWidthLabel","batchHeightLabel"])$(id).classList.toggle("hide",$("batchSize").value!=="custom");
  $("batchFit").disabled=!batchSettings.width;
  $("batchThreads").disabled=batchSettings.hw!=="cpu";
  const audioDisabled=["copy","none"].includes(batchSettings.audio_mode);
  for(const id of ["batchAudioBitrate","batchSampleRate","batchChannels"])$(id).disabled=audioDisabled;
  $("batchSubtitle").textContent=`${files.length} 个文件，分别输出 · 原文件保留`;
}
function paintBatchAudio(){
  const box=$("batchAudioChoices");box.replaceChildren();
  files.forEach((f,i)=>{const row=document.createElement("label");row.className="batch-queue-row";
    const name=document.createElement("span");name.textContent=f.name;row.append(name);
    const select=document.createElement("select");select.setAttribute("aria-label",`素材 ${i+1} 导出音轨`);
    select.add(new Option("默认首条音轨",""));select.add(new Option("不输出音频","-1"));
    for(const t of f.audio_tracks||[])select.add(new Option(`#${t.index} · ${t.info.codec} · ${t.info.channels}Ch · ${t.language||t.title||"未标记"}`,t.index));
    select.value=sourceOptions(f).audio_stream??"";select.disabled=!(f.audio_tracks?.length)||batchSettings.audio_mode==="none";
    select.onchange=()=>{f.source={...sourceOptions(f),audio_stream:select.value===""?null:Number(select.value)};invalidateBatch();if(i===sel)applyPreviewSource(f);};row.append(select);box.append(row);
  });
}
function paintBatchSummary(){
  const codec=batchSettings.codec==="hevc"?"H265":"H264",stamp=batchStamp(),first=files[0]?.name?.replace(/\.[^.]+$/,"")||"原文件名";
  $("batchSummary").textContent=`本次输出：${files.length} 个独立视频 · ${batchSettings.width?`${batchSettings.width}×${batchSettings.height}`:"各自原始尺寸"} · ${batchSettings.fps?`${batchSettings.fps} fps`:"各自原始帧率"}\n音频：${{auto:"兼容时保留所选音轨",copy:"原样保留所选音轨",aac:"AAC 编码所选音轨",none:"无音频"}[batchSettings.audio_mode]}\n位置：${batchSettings.folder||"各自源文件夹"}\n命名：${first}_${codec}_${stamp}.${batchSettings.format}`;
  const box=$("batchNames");box.replaceChildren();for(const f of files){const line=document.createElement("p");line.className="pref-note";line.textContent=`${f.name} → ${f.name.replace(/\.[^.]+$/,"")}_${codec}_${stamp}.${batchSettings.format}`;box.append(line);}
}
function invalidateBatch(){agentTaskId="";batchGeneration++;batchKey="";batchJobs=[];$("batchError").textContent="";paintBatchControls();paintBatchSummary();paintBatchWorkspace();updateProjectState();}
for(const [id,key] of Object.entries(batchFields))$(id).addEventListener("change",()=>{
  batchSettings[key]=batchNumeric.has(key)?numOrNull($(id).value):$(id).value;
  if(key==="preset"){
    if(batchSettings.preset!=="custom"){const p=batchSettings.preset;Object.assign(batchSettings,{codec:p==="balanced-hevc"?"hevc":"h264",hw:"auto",rate_control:"quality",quality:null,bitrate_kbps:null});}
    paintBatchSettings();
  } else if(["codec","hw","rate_control","quality","bitrate_kbps"].includes(key)){batchSettings.preset="custom";$("batchPreset").value="custom";}
  if(key==="audio_mode" && ["copy","none"].includes(batchSettings.audio_mode)){batchSettings.sample_rate=null;batchSettings.channels=null;$("batchSampleRate").value="";$("batchChannels").value="";}
  invalidateBatch();if(key==="audio_mode")paintBatchAudio();
});
$("batchSize").onchange=()=>{const value=$("batchSize").value;if(value==="custom"){batchSettings.width=numOrNull($("batchWidth").value);batchSettings.height=numOrNull($("batchHeight").value);}else{[batchSettings.width,batchSettings.height]=value?value.split("x").map(Number):[null,null];}invalidateBatch();};
for(const [id,key] of [["batchWidth","width"],["batchHeight","height"]])$(id).onchange=()=>{batchSettings[key]=numOrNull($(id).value);invalidateBatch();};
for(const [id,key] of [["batchSkipTarget","skip_target"],["batchContinue","continue_on_error"]])$(id).onchange=()=>{batchSettings[key]=$(id).checked;invalidateBatch();};
$("batchSkipUnsupported").onchange=async()=>{
  batchSettings.skip_unsupported=$("batchSkipUnsupported").checked;invalidateBatch();
  if(!appPreferences || preferencesLoadError){$("batchError").textContent="本次选项已生效；应用设置未正常载入，未保存默认选择。";return;}
  const next={...projectClone(appPreferences),batch_skip_unsupported:batchSettings.skip_unsupported};
  try{await invoke("save_preferences",{preferences:next});appPreferences=next;}catch(e){$("batchError").textContent=`本次选项已生效，但未能记住选择：${e}`;}
};
let batchLastCustomFolder="",batchFolderPicking=false;
function paintBatchLocation(){
  const custom=!!batchSettings.folder;
  $("batchOutputLocation").value=custom?"custom":"source";
  $("batchCustomFolderRow").classList.toggle("hide",!custom);
  $("batchFolder").value=batchSettings.folder;
  $("batchFolder").title=batchSettings.folder;
  if(custom)batchLastCustomFolder=batchSettings.folder;
  $("batchLocationHint").textContent=custom?"所有成片分别输出到这个文件夹；原文件保留。此选择会随工程保存。":"每个成片保存到对应原视频所在的文件夹，原文件保留。";
}
async function pickBatchOutputFolder(){
  if(busy||batchStarting||batchFolderPicking)return;
  batchFolderPicking=true;
  try{
    const path=await open({title:"选择批量转码输出文件夹",directory:true,multiple:false,defaultPath:batchSettings.folder||batchLastCustomFolder||undefined});
    if(path && path!==batchSettings.folder){batchSettings.folder=path;invalidateBatch();}
  }catch(error){$("batchError").textContent=`无法选择输出文件夹：${error}`;}
  finally{batchFolderPicking=false;paintBatchLocation();}
}
$("batchOutputLocation").onchange=()=>{
  if($("batchOutputLocation").value==="custom")return pickBatchOutputFolder();
  if(batchSettings.folder){batchLastCustomFolder=batchSettings.folder;batchSettings.folder="";invalidateBatch();}
  paintBatchLocation();
};
$("batchBrowse").onclick=pickBatchOutputFolder;
function batchTab(tab){for(const b of document.querySelectorAll("[data-batch-tab]")){const active=b.dataset.batchTab===tab;b.setAttribute("aria-selected",String(active));b.tabIndex=active?0:-1;$(b.getAttribute("aria-controls")).hidden=!active;}}
for(const b of document.querySelectorAll("[data-batch-tab]")){b.onclick=()=>batchTab(b.dataset.batchTab);b.onkeydown=e=>{const all=[...document.querySelectorAll("[data-batch-tab]")],i=all.indexOf(b);const n=e.key==="ArrowRight"?(i+1)%3:e.key==="ArrowLeft"?(i+2)%3:e.key==="Home"?0:e.key==="End"?2:null;if(n!==null){e.preventDefault();all[n].click();all[n].focus();}};}
async function openBatchDialog(){
  if(busy||mediaImporting||projectWorking||!files.length)return;
  paintBatchWorkspace();paintBatchSettings();batchShowingProgress=false;
  if(batchJobs.some(j=>["save_error","cleanup_pending","source_damaged","output_invalid","review_required"].includes(j.status))){batchOverall=batchQueueProgress();if(!$("batchDialog").open)$("batchDialog").showModal();showBatchProgress();await syncPreviewVisible();return;}
  $("batchSettings").classList.remove("hide");$("batchProgress").classList.add("hide");$("batchTitle").textContent="批量转码设置";$("batchError").textContent="";
  $("batchStart").classList.remove("hide");$("batchStart").disabled=false;$("batchStart").textContent=batchJobs.length?(batchJobs.some(j=>["pending","cancelled","error"].includes(j.status))?"继续未完成项":"查看队列结果"):"开始转码";
  $("batchCancel").textContent="取消";$("batchSaveRetry").classList.add("hide");$("batchRetry").classList.add("hide");$("batchNewQueue").classList.toggle("hide",!batchJobs.length);
  if(!$("batchDialog").open)$("batchDialog").showModal();await syncPreviewVisible();await refreshBatchTiming(true);
}
async function prepareBatch(){
  const key=batchFingerprint();if(key===batchKey && batchJobs.length)return true;
  const version=++batchGeneration;batchPlanning=true;$("batchStart").disabled=true;
  try{const jobs=await invoke("plan_batch",{inputs:batchInputs(),settings:batchSettings,stamp:batchStamp()});if(version!==batchGeneration||key!==batchFingerprint())return false;batchJobs=jobs;batchKey=key;return true;}
  finally{batchPlanning=false;$("batchStart").disabled=false;}
}
function showBatchProgress(){batchShowingProgress=true;$("batchSettings").classList.add("hide");$("batchProgress").classList.remove("hide");$("batchTitle").textContent="批量转码进度";$("batchStart").classList.add("hide");$("batchNewQueue").classList.add("hide");$("batchRetry").classList.add("hide");$("batchCancel").textContent="取消任务";$("batchJobError").textContent="";paintBatchQueue();}
function paintBatchQueue(){
  const counts={};for(const j of batchJobs)counts[j.status]=(counts[j.status]||0)+1;
  const isolated=(counts.source_damaged||0)+(counts.output_invalid||0)+(counts.review_required||0);
  const warned=batchJobs.filter(j=>j.warnings?.length).length;
  const active=batchJobs.find(j=>j.status==="running"),elapsed=batchStartedAt?(performance.now()-batchStartedAt)/1000:0;
  $("batchJobTitle").textContent=busy?(batchSaving?"正在保存成片（无需重新转码）":"正在批量转码"):isolated?"队列存在异常成片，已隔离":counts.error||counts.save_error?"队列已结束，部分失败":counts.cancelled||counts.pending?"队列已停止": warned?"队列处理完成，存在警告":"队列处理完成";
  $("batchJobCurrent").textContent=active?`第 ${active.index+1} / ${files.length} 个 · ${active.input.split(/[\\/]/).pop()} · ${(active.stage==="output_check"?"成片基础检查":transferNames[active.stage])|| (active.stage==="repairing"?"无损修复时间戳":active.stage==="checking"?"检查输出目录与素材":active.stage==="saving"?"保存成片":"转码")} · ${Math.floor(active.progress)}%`:"每个文件独立输出";
  $("batchJobStats").textContent=`完成 ${(counts.done||0)+(counts.cleanup_pending||0)} · 失败 ${counts.error||0} · 待保存 ${counts.save_error||0} · 隔离 ${isolated} · 跳过 ${counts.skipped||0} · 待处理 ${(counts.pending||0)+(counts.cancelled||0)} · 已用 ${fmtDur(elapsed)} · 本轮 ${Math.floor(batchOverall)}%`;
  if(warned)$("batchJobStats").textContent+=` · 有警告 ${warned}`;
  $("batchMeter").firstElementChild.style.width=`${batchOverall}%`;$("batchMeter").setAttribute("aria-valuenow",batchOverall);
  const box=$("batchQueue");box.replaceChildren();
  for(const j of batchJobs){const row=document.createElement("div");row.className="batch-queue-row";row.dataset.status=j.status;
    const label=document.createElement("span");label.textContent=`${j.index+1}. ${j.input.split(/[\\/]/).pop()}`;row.append(label);
    const status=document.createElement("b");status.textContent=batchStatus(j.status)+(j.status==="running"?` ${Math.floor(j.progress)}%`:"")+(j.warnings?.length?" · 有警告":"");row.append(status);
    const detail=document.createElement("small");detail.textContent=(j.error||j.output.split(/[\\/]/).pop())+(j.repair_applied?"\nB 帧时间戳已无损修复 · 再按所选方案转码":j.timing_status==="repairable"&&batchSettings.repair_bframes===false?"\n未启用 B 帧修复，转码不保证恢复异常画面顺序":"");row.append(detail);
    if(j.diagnostics){const outcome=document.createElement("small");outcome.textContent=`执行：${j.diagnostics.execution_result==="completed"?"已完成":"未确认"} · 保存：${({saved:"已保存",pending:"待重试",withheld:"异常保留",not_attempted:"尚未保存"})[j.diagnostics.save_result]||"未确认"}`;row.append(outcome);}
    const check=document.createElement("small");check.textContent=j.status==="skipped"?"未执行转码，不计入成片完成":j.diagnostics?.basic_checks_passed?"基础输出检查：通过（非全片完整性认证）":j.diagnostics?.basic_check?.issues?.join("；")||"基础输出检查：未完成";row.append(check);
    if(["source_damaged","output_invalid","review_required"].includes(j.status)){const note=document.createElement("small");note.textContent=`隔离位置：${j.retained_output}\n原素材保留；此文件不计入正常完成，不会通过仅重试保存自动提交。`;row.append(note);const b=document.createElement("button");b.className="btn-mini";b.textContent="查看隔离文件";b.onclick=()=>invoke("reveal_path",{path:j.retained_output}).catch(e=>$("batchJobError").textContent=String(e));row.append(b);}
    for(const warning of j.warnings||[]){const note=document.createElement("small");note.textContent=`诊断提示：${warning.message}`;row.append(note);}
    if(["save_error","cleanup_pending"].includes(j.status)){const retained=document.createElement("small");retained.textContent=j.status==="cleanup_pending"?"成片已保存并校验，只有本任务临时文件待清理。":`已保留完成编码的成片；仅重试保存不会重新转码。\n暂存位置：${j.retained_output}`;row.append(retained);const b=document.createElement("button");b.className="btn-mini";b.textContent=j.status==="cleanup_pending"?"重试清理临时文件":"仅重试保存";b.disabled=busy;b.onclick=()=>retryBatchSaves(j.index);row.append(b);}
    if(["done","cleanup_pending"].includes(j.status)){const actions=document.createElement("div");actions.className="batch-file-actions";for(const [label,cmd] of [["播放","play_output"],["打开文件夹","reveal_path"]]){const b=document.createElement("button");b.className="btn-mini";b.textContent=label;b.onclick=()=>invoke(cmd,{path:j.output}).catch(e=>$("batchJobError").textContent=String(e));actions.append(b);}row.append(actions);}
    if(j.status==="running"&&j.transfer&&["copying","verify_input","returning","verifying","decode_verify","cleanup","encoding","repairing"].includes(j.stage)){const p=document.createElement("small");p.textContent=transferProgressText(j.transfer);row.append(p);}
    box.append(row);
  }
  $("batchSaveRetry").classList.toggle("hide",busy||!(counts.save_error||counts.cleanup_pending));
  if(!busy){batchCancelling=false;$("batchCancel").disabled=false;$("batchNewQueue").disabled=!!(counts.save_error||counts.cleanup_pending);$("batchCancel").textContent="关闭";$("batchTitle").textContent="批量转码结果";$("batchRetry").classList.toggle("hide",!batchJobs.some(j=>["error","cancelled"].includes(j.status)));$("batchNewQueue").classList.remove("hide");$("batchStart").classList.toggle("hide",!batchJobs.some(j=>["pending"].includes(j.status)));$("batchStart").textContent="继续待处理项";$("batchStart").disabled=false;}
  for(const el of document.querySelectorAll("[data-batch-index]"))el.textContent=batchStatus(batchJobs.find(j=>j.index===Number(el.dataset.batchIndex))?.status||"pending");
}
async function startBatch(retry=false){
  if(busy||mediaImporting||projectWorking||batchStarting||batchPlanning)return;batchStarting=true;$("batchSettings").inert=true;$("batchError").textContent="";
  try{
    await refreshBatchTiming();
    if(!await prepareBatch())return;
    const wanted=retry?["error","cancelled"]:["pending","cancelled","error"];
    // Probe again before retry, recovering missing source files without rerunning completed outputs.
    const indices=batchJobs.filter(j=>wanted.includes(j.status)).map(j=>j.index);
    if(indices.length){const checked=await invoke("plan_batch",{inputs:batchInputs(),settings:batchSettings,stamp:batchStamp()});for(const index of indices){const old=batchJobs.find(j=>j.index===index);const fresh=checked[index];Object.assign(old,fresh);}}
    if(batchJobs.some(j=>j.status==="error") || batchJobs.every(j=>j.status==="skipped"&&j.stage==="preflight_unsupported")){
      showBatchProgress();$("batchJobError").textContent=batchJobs.some(j=>j.status==="error")?"部分素材未通过预检，未启动任务；可启用跳过不支持文件，其他错误仍须处理。":"全部素材均不支持，未启动空任务。";paintBatchQueue();updateProjectState();return;
    }
    const firstError=batchSettings.continue_on_error?-1:batchJobs.findIndex(j=>indices.includes(j.index)&&j.status==="error");
    const jobs=batchJobs.filter((j,i)=>indices.includes(j.index)&&["pending"].includes(j.status)&&(firstError<0||i<firstError)).map(projectClone);
    if(!jobs.length){showBatchProgress();batchOverall=batchJobs.some(j=>["pending"].includes(j.status))?0:100;paintBatchQueue();updateProjectState();return;}
    busy=true;batchCancelling=false;batchStartedAt=performance.now();batchOverall=0;showBatchProgress();render();updateProjectState();
    const sources=projectClone(batchInputs()),settings=projectClone(batchSettings);
    clearInterval(batchTimer);batchTimer=setInterval(paintBatchQueue,500);
    try{const result=await invoke("start_batch",{inputs:sources,settings,jobs,allJobs:projectClone(batchJobs),taskId:agentTaskId||null});for(const job of result){const at=batchJobs.findIndex(j=>j.index===job.index);if(at>=0)batchJobs[at]=job;}}
    catch(e){$("batchJobError").textContent=String(e);for(const j of batchJobs)if(j.status==="running"){j.status="error";j.error=String(e);}}
    finally{clearInterval(batchTimer);busy=false;batchCancelling=false;$("batchCancel").disabled=false;$("batchCancel").textContent="关闭";render();paintBatchQueue();updateProjectState();await flushRecovery();}
  }catch(e){$(batchShowingProgress?"batchJobError":"batchError").textContent=String(e);}
  finally{batchStarting=false;$("batchSettings").inert=false;}
}
async function retryBatchSaves(index=null){
  if(busy||batchStarting||batchPlanning)return;
  const jobs=batchJobs.filter(j=>["save_error","cleanup_pending"].includes(j.status)&&(index===null||j.index===index));if(!jobs.length)return;
  busy=true;batchSaving=true;$("batchJobError").textContent="";$("batchCancel").disabled=false;$("batchCancel").textContent="取消回传";render();paintBatchQueue();
  try{for(const job of jobs){
    try{const saved=await invoke("retry_batch_save",{inputs:batchInputs(),job:projectClone(job),settings:projectClone(batchSettings),allJobs:projectClone(batchJobs)});Object.assign(job,saved);}
    catch(error){job.error=`保存未完成：${error}；保留的成片不会重新转码。`;}
    updateProjectState();await flushRecovery();
  }}finally{busy=false;batchSaving=false;batchOverall=batchQueueProgress();$("batchCancel").disabled=false;render();paintBatchQueue();updateProjectState();await flushRecovery();}
}
$("batchSaveRetry").onclick=()=>retryBatchSaves();
listen("batch-progress",({payload:e})=>{if(!busy||appMode!=="transcode")return;const i=batchJobs.findIndex(j=>j.index===e.job.index);if(i>=0)batchJobs[i]=e.job;batchOverall=e.overall;paintBatchQueue();scheduleRecovery();});
async function closeBatch(){if(batchSaving){$("batchCancel").disabled=true;$("batchCancel").textContent="正在停止回传…";try{await invoke("cancel_merge");}catch(e){$("batchJobError").textContent=String(e);}return;}if(busy){if(batchCancelling)return;batchCancelling=true;$("batchCancel").disabled=true;$("batchCancel").textContent="正在取消…";try{await invoke("cancel_merge");}catch(e){$("batchJobError").textContent=String(e);batchCancelling=false;$("batchCancel").disabled=false;}return;}if(batchStarting||batchPlanning)return;$("batchDialog").close();if(typeof refreshAgentSources==="function")await refreshAgentSources();await syncPreviewVisible();updateProjectState();}
$("batchStart").onclick=()=>startBatch();$("batchRetry").onclick=()=>startBatch(true);$("batchCancel").onclick=$("batchClose").onclick=closeBatch;
$("batchDialog").addEventListener("cancel",e=>{e.preventDefault();closeBatch();});$("batchDialog").addEventListener("close",()=>syncPreviewVisible());
$("batchNewQueue").onclick=()=>{if(batchJobs.some(j=>["save_error","cleanup_pending"].includes(j.status)))return;agentTaskId="";batchJobs=[];batchKey="";openBatchDialog();updateProjectState();};
function loadBatchPresets(){try{return JSON.parse(localStorage.getItem("openjoincut.batch-presets")||"[]").filter(p=>p&&typeof p.name==="string"&&p.settings).slice(0,30);}catch{return [];}}
$("batchSavePreset").onclick=async()=>{
  const pending=projectDialog("保存转码预设","填写名称。预设保存编码参数与任务规则，不保存素材、输出目录或执行状态。",[{id:"cancel",label:"取消"},{id:"save",label:"保存",primary:true}]);
  const input=document.createElement("input");input.id="batchPresetName";input.placeholder="例如：我的 H.265 均衡";input.maxLength=60;$("projectDialogText").after(input);input.focus();
  const result=await pending;const name=input.value.trim();input.remove();if(result!=="save"||!name)return;
  const settings=projectClone(batchSettings);settings.folder="";const list=loadBatchPresets().filter(p=>p.name!==name);list.unshift({name,settings});
  try{localStorage.setItem("openjoincut.batch-presets",JSON.stringify(list.slice(0,30)));$("batchError").textContent=`已保存预设：${name}`;}catch(e){$("batchError").textContent=`预设保存失败：${e}`;}
};
$("batchLoadPreset").onclick=async()=>{
  const list=loadBatchPresets();if(!list.length){$("batchError").textContent="尚无自定义预设，请先保存预设。";return;}
  const pending=projectDialog("我的转码预设","载入后应用于当前队列，素材和已选音轨保持原样。",[{id:"cancel",label:"取消"},{id:"delete",label:"删除预设"},{id:"load",label:"载入",primary:true}]);
  const select=document.createElement("select");list.forEach((p,i)=>select.add(new Option(p.name,i)));$("projectDialogText").after(select);const result=await pending;const item=list[Number(select.value)];select.remove();
  if(result==="load"){const folder=batchSettings.folder;batchSettings={...batchDefaults(),...projectClone(item.settings),folder};paintBatchSettings();invalidateBatch();}
  if(result==="delete"){try{localStorage.setItem("openjoincut.batch-presets",JSON.stringify(list.filter(p=>p!==item)));}catch(e){$("batchError").textContent=String(e);}}
};

/* Reuse the merge detector, but inspect video independently of source audio. */
let batchTimingKey="",batchTimingReports=[],batchTimingRequest=null,batchTimingVersion=0,batchTimingLoading=false;
function batchTimingSourceKey(){return JSON.stringify(files.map(f=>f.path));}
async function refreshBatchTiming(force=false){
  const key=batchTimingSourceKey();
  if(key!==batchTimingKey){batchTimingKey=key;batchTimingReports=[];batchTimingRequest=null;batchTimingVersion++;}
  if(batchTimingRequest)return batchTimingRequest;
  if(!force && batchTimingReports.length===files.length && files.length){paintBatchTiming();return;}
  const paths=files.map(f=>f.path),version=++batchTimingVersion;
  batchTimingLoading=true;paintBatchTiming();
  const request=(async()=>{
    try{const reports=await invoke("inspect_bframes",{paths,sources:paths.map(()=>({audio_stream:-1}))});if(version===batchTimingVersion&&key===batchTimingSourceKey())batchTimingReports=reports;}
    catch(error){if(version===batchTimingVersion)batchTimingReports=paths.map(path=>({path,status:"error",reason:String(error),anomaly:false}));}
    finally{if(version===batchTimingVersion){batchTimingLoading=false;batchTimingRequest=null;paintBatchTiming();}}
  })();batchTimingRequest=request;return request;
}
function paintBatchTiming(){
  if(!$("batchTimingPanel"))return;
  const current=batchTimingKey===batchTimingSourceKey(),reports=current?batchTimingReports:[];
  const repairable=reports.filter(r=>r.status==="repairable").length,unsafe=reports.filter(r=>r.anomaly&&r.status!=="repairable").length;
  const unknown=reports.filter(r=>["unsupported","error"].includes(r.status)&&!r.anomaly).length;
  const loading=batchTimingLoading||!current||reports.length!==files.length;
  $("batchTimingPanel").dataset.state=repairable||unsafe?"repairable":unknown?"unsupported":"clear";
  $("batchTimingStatus").textContent=loading?"正在检测…":repairable||unsafe?`${repairable} 个可无损修复${unsafe?` · ${unsafe} 个超出范围`:""}${unknown?` · ${unknown} 个未确认`:""}`:unknown?`${unknown} 个暂不支持判断或检测失败`:"抽检未发现已支持的异常";
  $("batchRepairBframes").disabled=loading||!(repairable||unsafe);
  $("batchRepairBframes").checked=!!(repairable||unsafe)&&(batchSettings.repair_bframes??true);
  $("batchTimingRecheck").disabled=loading||busy;
  const chosen=batchSettings.repair_bframes!==false;
  $("batchTimingHint").textContent=loading?"正在检查 B 帧显示顺序与时间戳，原片保持不变。":repairable||unsafe
    ?chosen?"先无损修复已覆盖的 H.264 时间戳异常，再按所选方案转码。修复步骤不重编码；转码步骤仍会编码。预检明确不支持时，仅在启用“跳过预检不支持文件”后跳过；其他预检错误仍阻止提交。"
      :"已取消修复：仍会按设置转码，但不保证恢复异常画面顺序或解决卡顿。此选择会随工程保存。"
    :unknown?"未能确认不等于正常；目前只修复已验证的 H.264 异常，不会把正常 B 帧当成错误。":"正常 B 帧无需修复。当前抽检未发现已支持的时间戳异常。";
  const box=$("batchTimingFiles");box.replaceChildren();
  for(const report of reports){const li=document.createElement("li");li.textContent=`${report.path.split(/[\\/]/).pop()}：${report.status==="error"?`检测失败（${report.reason}）`:timingReasons[report.reason]||"暂不支持判断"}${report.head_boundary?"；已覆盖片头边界":""}`;box.append(li);}
}
$("batchRepairBframes").onchange=()=>{batchSettings.repair_bframes=$("batchRepairBframes").checked;invalidateBatch();paintBatchTiming();};
$("batchTimingRecheck").onclick=()=>refreshBatchTiming(true);
