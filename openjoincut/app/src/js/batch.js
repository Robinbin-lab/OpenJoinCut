/* Independent transcoding. Queue documents contain references, never media bytes. */
const batchDefaults=()=>({preset:"balanced-hevc",codec:"hevc",hw:"auto",rate_control:"quality",quality:null,bitrate_kbps:null,width:null,height:null,fps:null,fit:"fit",speed:1,audio_mode:"auto",audio_bitrate_kbps:192,sample_rate:null,channels:null,format:"mp4",folder:"",collision:"rename",skip_target:true,continue_on_error:true,parallel_jobs:1,skip_unsupported:appPreferences?.batch_skip_unsupported??false,threads:null,keyframe_interval:null,repair_bframes:null,execution:{mode:"direct",work_dir:appPreferences?.ssd_work_dir||"",verification:appPreferences?.ssd_verification||"sha256"}});
let batchSettings=batchDefaults(),batchJobs=[],batchKey="",batchPlanning=false,batchGeneration=0,batchStarting=false,batchCancelling=false,batchStartedAt=0,batchOverall=0,batchTimer=0,batchShowingProgress=false,batchSaving=false;
const batchStatus=s=>batchJobView({status:s}).status;
const batchInputs=()=>files.map(f=>({path:f.path,source:{...sourceOptions(f),picture:effectivePicture(f)}}));
const batchFingerprint=()=>stableBatchKey({inputs:batchInputs(),settings:batchSettings});
function batchQueueProgress(){const total=batchJobs.reduce((n,j)=>n+j.duration,0);return total?batchJobs.reduce((n,j)=>n+j.duration*(["done","skipped","cleanup_pending","source_damaged","output_invalid","review_required"].includes(j.status)?1:j.progress/100),0)/total*100:0;}
function batchStamp(){const d=new Date(),p=n=>String(n).padStart(2,"0");return `${d.getFullYear()}${p(d.getMonth()+1)}${p(d.getDate())}_${p(d.getHours())}${p(d.getMinutes())}`;}
function restoreBatchDocument(doc,relocated=false,history=false){
  agentTaskId="";
  batchSettings={...batchDefaults(),...(doc?.settings||{})};delete batchSettings.verification;batchJobs=projectClone(doc?.jobs||[]);batchKey=doc?.key||"";
  // v6 queue signatures predate the repair setting. Normalize added defaults
  // before comparing, so an upgrade does not forget completed files.
  if(batchKey){try{const key=JSON.parse(batchKey);key.settings={...batchDefaults(),...key.settings};delete key.settings.verification;batchKey=stableBatchKey(key);}catch{batchKey="";}}
  for(const j of batchJobs){if(j.status==="verification_pending")j.status="review_required";if(j.status==="verification_failed")j.status="output_invalid";}
  if(!history)for(const j of batchJobs)if(j.status==="running"){if(["full_decode","output_check"].includes(j.stage)&&j.retained_output){j.status="review_required";j.error="上次检查中断，请查看生成文件。";}else if((["saving","returning","verifying","decode_verify","cleanup"].includes(j.stage))&&(j.retained_output||j.transfer_recovery)){j.status="save_error";j.error="上次保存中断，请重试保存。";}else{j.status="cancelled";j.progress=0;j.error="上次处理中断，继续时将重新处理当前文件。";}}
  if(relocated || batchKey!==batchFingerprint()){agentTaskId="";batchJobs=[];batchKey="";}
  batchShowingProgress=false;paintBatchSettings();
}
function paintBatchWorkspace(){
  if(appMode!=="transcode")return;
  if(batchKey && batchKey!==batchFingerprint()){agentTaskId="";batchJobs=[];batchKey="";}
  setStatus(`${batchSettings.preset==="balanced-hevc"?"均衡 · H.265 硬件":batchSettings.codec==="hevc"?"H.265":"H.264"} · ${files.length} 个文件，分别输出`);
  for(const el of document.querySelectorAll("[data-batch-index]"))el.textContent=batchStatus(batchJobs.find(j=>j.index===Number(el.dataset.batchIndex))?.status||"pending");
}
const batchFields={batchPreset:"preset",batchCodec:"codec",batchHw:"hw",batchRate:"rate_control",batchQuality:"quality",batchBitrate:"bitrate_kbps",batchFps:"fps",batchFit:"fit",batchSpeed:"speed",batchAudioMode:"audio_mode",batchAudioBitrate:"audio_bitrate_kbps",batchSampleRate:"sample_rate",batchChannels:"channels",batchFormat:"format",batchFolder:"folder",batchCollision:"collision",batchThreads:"threads",batchGop:"keyframe_interval",batchParallelJobs:"parallel_jobs"};
const batchNumeric=new Set(["quality","bitrate_kbps","fps","speed","audio_bitrate_kbps","sample_rate","channels","threads","keyframe_interval","parallel_jobs"]);
function paintBatchSettings(){
  for(const [id,key] of Object.entries(batchFields)){const el=$(id);if(el.tagName==="SELECT")setProjectSelect(id,batchSettings[key]);else el.value=batchSettings[key]??"";}
  const size=batchSettings.width?`${batchSettings.width}x${batchSettings.height}`:"";
  $("batchSize").value=[...$("batchSize").options].some(o=>o.value===size)?size:"custom";
  $("batchWidth").value=batchSettings.width??"";$("batchHeight").value=batchSettings.height??"";
  $("batchSkipTarget").checked=batchSettings.skip_target;$("batchContinue").checked=batchSettings.continue_on_error;$("batchSkipUnsupported").checked=batchSettings.skip_unsupported;
  paintBatchControls();paintBatchAudio();paintBatchSummary();paintBatchTiming();paintBatchLocation();paintExecution("batch");
}
function paintBatchControls(){
  const balanced=["balanced-hevc","x265-medium"].includes(batchSettings.preset);
  $("batchPreset").querySelector('[value="balanced-hevc"]').disabled=hwInfo?.hevc!=="hevc_videotoolbox";
  $("batchHw").options[0].textContent=hwInfo?.family==="videotoolbox"?"Apple 硬件编码":"硬件编码";
  $("batchQuality").disabled=balanced;
  $("batchQuality").placeholder=batchSettings.preset==="x265-medium"?"CRF 20":balanced?"自动（均衡）":"默认：H.264 21 / H.265 24";
  $("batchQualityHint").textContent=batchSettings.preset==="x265-medium"
    ?"x265 · medium · CRF 20，按原片保留 8 位或 10 位 SDR 和亮度范围。"
    :batchSettings.preset==="hevc-q73"?"Apple H.265 硬件编码 · 固定 q73。"
    :balanced?"Apple H.265 硬件编码，按原片保留 8 位或 10 位 SDR。"
    :"数值越小，质量越高、文件通常越大。保留 10 位请选择 H.265。";
  $("batchQualityLabel").classList.toggle("hide",batchSettings.rate_control!=="quality");$("batchBitrateLabel").classList.toggle("hide",batchSettings.rate_control!=="bitrate");
  for(const id of ["batchWidthLabel","batchHeightLabel"])$(id).classList.toggle("hide",$("batchSize").value!=="custom");
  $("batchFit").disabled=!batchSettings.width;
  $("batchThreads").disabled=batchSettings.hw!=="cpu"||batchSettings.preset==="x265-medium";
  $("batchGop").disabled=batchSettings.preset==="x265-medium";
  $("batchParallelJobs").disabled=batchJobs.length>0;
  const audioDisabled=["copy","none"].includes(batchSettings.audio_mode);
  for(const id of ["batchAudioBitrate","batchSampleRate","batchChannels"])$(id).disabled=audioDisabled;
  $("batchSubtitle").textContent=`${files.length} 个视频，分别保存`;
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
    if(batchSettings.preset!=="custom"){const p=batchSettings.preset;Object.assign(batchSettings,{codec:p==="h264"?"h264":"hevc",hw:p==="x265-medium"?"cpu":"auto",rate_control:"quality",quality:null,bitrate_kbps:null,...(p==="x265-medium"?{threads:null,keyframe_interval:null}:{})});}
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
  $("batchLocationHint").textContent=custom?"所有成片保存到所选文件夹。":"成片保存到各自原视频所在的文件夹。";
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
  $("batchPause").classList.add("hide");$("batchCancel").textContent="取消";$("batchSaveRetry").classList.add("hide");$("batchRetry").classList.add("hide");$("batchNewQueue").classList.toggle("hide",!batchJobs.length);
  if(!$("batchDialog").open)$("batchDialog").showModal();await syncPreviewVisible();await refreshBatchTiming(true);
}
async function prepareBatch(){
  const key=batchFingerprint();if(key===batchKey && batchJobs.length)return true;
  const version=++batchGeneration;batchPlanning=true;$("batchStart").disabled=true;
  try{const jobs=await invoke("plan_batch",{inputs:batchInputs(),settings:batchSettings,stamp:batchStamp()});if(version!==batchGeneration||key!==batchFingerprint())return false;batchJobs=jobs;batchKey=key;return true;}
  finally{batchPlanning=false;$("batchStart").disabled=false;}
}
function showBatchProgress(){const entering=!batchShowingProgress;batchShowingProgress=true;if(entering)$("batchProgress").scrollTop=0;$("batchSettings").classList.add("hide");$("batchProgress").classList.remove("hide");$("batchTitle").textContent="批量转码进度";$("batchStart").classList.add("hide");$("batchNewQueue").classList.add("hide");$("batchRetry").classList.add("hide");$("batchCancel").textContent="停止任务";setBatchProgressError("");paintBatchQueue();if(entering)$("batchJobTitle").focus();}
const batchRows=new Map();
// The app owns pause state, including for tasks submitted from the CLI.
let batchRunState="", batchCanPause=false, batchPausePending=false, batchFrozenMs=0;
function syncBatchRun(task){
  batchRunState=task.state;
  batchCanPause=!!task.can_pause;
  batchFrozenMs=task.elapsed_ms||0;
  batchStartedAt=performance.now()-batchFrozenMs;
}
$("batchPause").onclick=async()=>{
  if(!busy||!batchCanPause||batchPausePending||batchCancelling||!agentTaskId)return;
  const taskId=agentTaskId;
  batchPausePending=true;
  paintBatchQueue();
  try{
    await invoke("pause_batch",{taskId,paused:batchRunState!=="paused"});
  }catch(e){
    if(busy&&agentTaskId===taskId)setBatchProgressError(e);
  }finally{
    batchPausePending=false;
    if(batchShowingProgress)paintBatchQueue();
  }
};

function paintBatchQueue(){
  const counts={};for(const j of batchJobs)counts[j.status]=(counts[j.status]||0)+1;
  const view=batchQueueView(batchJobs,busy,batchSaving),running=batchJobs.filter(j=>j.status==="running"),active=running[0];
  const paused=busy&&batchRunState==="paused",pausing=busy&&batchRunState==="pausing";
  const pause=$("batchPause");
  pause.classList.toggle("hide",!busy||!batchCanPause||batchSaving||!agentTaskId);
  pause.textContent=paused?"继续":pausing?"正在暂停…":"暂停";
  pause.disabled=pausing||batchCancelling||batchPausePending;
  const elapsed=paused?batchFrozenMs/1000:batchStartedAt?(performance.now()-batchStartedAt)/1000:0;
  $("batchJobTitle").textContent=batchCancelling&&busy?"正在停止…":paused?"已暂停":pausing?"正在暂停…":view.title;
  $("batchJobCurrent").textContent=paused?"点击“继续”可从当前进度恢复转码。":running.length>1?`同时处理 ${running.length} 个文件`:active?`第 ${active.index+1} / ${batchJobs.length} 个 · ${active.input.split(/[\\/]/).pop()} · ${batchStageLabel(active.stage)} · ${Math.floor(active.progress)}%`:busy&&batchSaving?"正在保存视频。":view.pending?"继续时将重新处理未完成的文件。":"每个视频单独保存。";
  $("batchJobStats").textContent=view.summary+(batchStartedAt?` · 用时 ${fmtDur(elapsed)}`:"")+(busy?` · 总进度 ${Math.floor(batchOverall)}%`:"");
  $("batchMeter").classList.toggle("hide",!busy);$("batchMeter").firstElementChild.style.width=`${batchOverall}%`;$("batchMeter").setAttribute("aria-valuenow",batchOverall);
  const box=$("batchQueue"),keys=new Set();
  batchJobs.forEach((j,index)=>{
    const key=JSON.stringify([j.index,j.input,j.output]);keys.add(key);
    let item=batchRows.get(key);
    if(!item){
      const row=document.createElement("div");row.className="batch-queue-row";row.setAttribute("role","listitem");
      const name=document.createElement("span"),status=document.createElement("b"),message=document.createElement("small"),warning=document.createElement("small"),actions=document.createElement("div");
      name.className="batch-file-name";warning.className="batch-warning";actions.className="batch-file-actions";
      const details=document.createElement("details"),summary=document.createElement("summary"),body=document.createElement("div");details.className="batch-file-details";details.append(summary,body);
      details.addEventListener("toggle",()=>{if(details.open)updateBatchDetails(item);});
      row.append(name,status,message,warning,actions,details);item={row,name,status,message,warning,actions,details,summary,body,actionKey:"",detailKey:"",job:j};batchRows.set(key,item);
    }
    item.job=j;const v=batchJobView(j);item.row.dataset.status=j.status;item.row.dataset.warning=String(v.warnings.length>0);
    item.name.textContent=`${j.index+1}. ${j.input.split(/[\\/]/).pop()}`;item.name.title=j.input.split(/[\\/]/).pop();
    item.status.textContent=(paused&&j.status==="running"?"已暂停":v.status)+(j.status==="running"?` ${Math.floor(j.progress)}%`:"");
    item.message.textContent=v.message;item.message.classList.toggle("hide",!v.message);
    item.warning.textContent=v.warning;item.warning.classList.toggle("hide",!v.warning);
    item.summary.textContent="查看详情";
    const actionKey=JSON.stringify([j.status,busy,j.retained_output]);
    if(item.actionKey!==actionKey){
      item.actions.replaceChildren();const action=(label,fn)=>{const button=document.createElement("button");button.type="button";button.className="btn-mini";button.textContent=label;button.onclick=fn;item.actions.append(button);return button;};
      const reveal=path=>invoke("reveal_path",{path}).catch(setBatchProgressError);
      if(["done","cleanup_pending"].includes(j.status)){
        action("播放",()=>invoke("play_output",{path:j.output}).catch(setBatchProgressError));action("打开文件夹",()=>reveal(j.output));
      }
      if(["source_damaged","output_invalid","review_required","save_error"].includes(j.status)&&j.retained_output)action("查看生成文件",()=>reveal(j.retained_output));
      if(["save_error","cleanup_pending"].includes(j.status))action(j.status==="cleanup_pending"?"重试清理":"重试保存",()=>retryBatchSaves(j.index)).disabled=busy;
      item.actionKey=actionKey;
    }
    if(item.details.open)updateBatchDetails(item);
    if(box.children[index]!==item.row)box.insertBefore(item.row,box.children[index]||null);
  });
  for(const [key,item] of batchRows)if(!keys.has(key)){item.row.remove();batchRows.delete(key);}
  $("batchSaveRetry").classList.toggle("hide",busy||!(counts.save_error||counts.cleanup_pending));
  if(!busy){batchCancelling=false;$("batchCancel").disabled=false;$("batchNewQueue").disabled=!!(counts.save_error||counts.cleanup_pending);$("batchCancel").textContent="关闭";$("batchTitle").textContent="批量转码结果";$("batchRetry").classList.toggle("hide",!batchJobs.some(j=>["error","cancelled"].includes(j.status)));$("batchRetry").textContent=counts.error?"重试失败项":"继续未完成项";$("batchNewQueue").classList.remove("hide");$("batchStart").classList.toggle("hide",!batchJobs.some(j=>j.status==="pending"));$("batchStart").textContent="继续未完成项";$("batchStart").disabled=false;}
  for(const el of document.querySelectorAll("[data-batch-index]"))el.textContent=batchStatus(batchJobs.find(j=>j.index===Number(el.dataset.batchIndex))?.status||"pending");
}
function batchStageLabel(stage){return ({repairing:"正在修复时间轴",checking:"正在准备",saving:"正在保存视频",output_check:"正在检查文件",encoding:"正在转码",copying:"正在复制文件",returning:"正在保存视频",verifying:"正在检查保存结果",cleanup:"正在清理临时文件"})[stage]||"正在转码";}
function updateBatchDetails(item){
  const j=item.job,key=JSON.stringify([j.error,j.warnings,j.diagnostics,j.output,j.retained_output,j.repair_applied]);
  if(item.detailKey===key)return;item.detailKey=key;item.body.replaceChildren();
  const line=text=>{const p=document.createElement("p");p.textContent=text;item.body.append(p);};
  for(const w of j.warnings||[])line(warningText(w));
  if(j.repair_applied)line("已修复时间轴。");
  if(j.timing_status==="repairable"&&batchSettings.repair_bframes===false)line("未启用时间轴修复。");
  if(j.output_bytes>0){
    const size=document.createElement("p");size.textContent=`成片：${fmtSize(j.output_bytes)}`;item.body.append(size);
    // Read file size only when details are opened; never scan or decode media here.
    item.sourceBytes??=invoke("output_size",{path:j.input}).catch(()=>null);
    item.sourceBytes.then(bytes=>{if(Number.isFinite(bytes)&&bytes>=0)size.textContent=`原素材：${fmtSize(bytes)}　成片：${fmtSize(j.output_bytes)}`;});
  }
  const technical=document.createElement("details"),title=document.createElement("summary"),raw=document.createElement("pre");title.textContent="技术详情";raw.textContent=JSON.stringify({error:j.error,warnings:j.warnings,diagnostics:j.diagnostics},null,2);technical.append(title,raw);item.body.append(technical);
  if(j.retained_output)line(`生成文件：${j.retained_output}`);
  if(j.output)line(`输出位置：${j.output}`);
}
function setBatchProgressError(error){
 $("batchJobError").textContent=error?userFacingError(error,"操作失败，请查看错误详情。"):"";
 $("batchFailureDetails").classList.toggle("hide",!error);$("batchFailureRaw").textContent=error?String(error):"";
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
      showBatchProgress();$("batchJobError").textContent=batchJobs.some(j=>j.status==="error")?"部分视频无法处理，请查看对应文件的原因。":"所有视频均不支持处理，请更换文件或调整设置。";paintBatchQueue();updateProjectState();return;
    }
    const firstError=batchSettings.continue_on_error?-1:batchJobs.findIndex(j=>indices.includes(j.index)&&j.status==="error");
    const jobs=batchJobs.filter((j,i)=>indices.includes(j.index)&&["pending"].includes(j.status)&&(firstError<0||i<firstError)).map(projectClone);
    if(!jobs.length){showBatchProgress();batchOverall=batchJobs.some(j=>["pending"].includes(j.status))?0:100;paintBatchQueue();updateProjectState();return;}
    batchCanPause=false;batchRunState="running";busy=true;batchCancelling=false;batchStartedAt=performance.now();batchOverall=0;showBatchProgress();render();updateProjectState();
    const sources=projectClone(batchInputs()),settings=projectClone(batchSettings);
    clearInterval(batchTimer);batchTimer=setInterval(paintBatchQueue,500);
    try{const result=await invoke("start_batch",{inputs:sources,settings,jobs,allJobs:projectClone(batchJobs),taskId:agentTaskId||null});for(const job of result){const at=batchJobs.findIndex(j=>j.index===job.index);if(at>=0)batchJobs[at]=job;}}
    catch(e){setBatchProgressError(e);for(const j of batchJobs)if(j.status==="running"){j.status="error";j.error=String(e);}}
    finally{clearInterval(batchTimer);batchTimer=0;busy=false;batchCancelling=false;$("batchCancel").disabled=false;$("batchCancel").textContent="关闭";render();paintBatchQueue();updateProjectState();await flushRecovery();}
  }catch(e){batchShowingProgress?setBatchProgressError(e):$("batchError").textContent=String(e);}
  finally{batchStarting=false;$("batchSettings").inert=false;}
}
async function retryBatchSaves(index=null){
  if(busy||batchStarting||batchPlanning)return;
  const jobs=batchJobs.filter(j=>["save_error","cleanup_pending"].includes(j.status)&&(index===null||j.index===index));if(!jobs.length)return;
  busy=true;batchSaving=true;setBatchProgressError("");$("batchCancel").disabled=false;$("batchCancel").textContent="停止保存";render();paintBatchQueue();
  try{for(const job of jobs){
    try{const saved=await invoke("retry_batch_save",{inputs:batchInputs(),job:projectClone(job),settings:projectClone(batchSettings),allJobs:projectClone(batchJobs)});Object.assign(job,saved);}
    catch(error){job.error=`保存失败：${error}`;}
    updateProjectState();await flushRecovery();
  }}finally{busy=false;batchSaving=false;batchOverall=batchQueueProgress();$("batchCancel").disabled=false;render();paintBatchQueue();updateProjectState();await flushRecovery();}
}
$("batchSaveRetry").onclick=()=>retryBatchSaves();
listen("batch-progress",({payload:e})=>{if(!busy||appMode!=="transcode")return;const i=batchJobs.findIndex(j=>j.index===e.job.index);if(i>=0)batchJobs[i]=e.job;batchOverall=e.overall;paintBatchQueue();scheduleRecovery();});
async function closeBatch(){if(batchSaving){$("batchCancel").disabled=true;$("batchCancel").textContent="正在停止保存…";try{await invoke("cancel_merge");}catch(e){setBatchProgressError(e);}return;}if(busy){if(batchCancelling)return;batchCancelling=true;paintBatchQueue();$("batchCancel").disabled=true;$("batchCancel").textContent="正在停止…";try{await invoke("cancel_merge");}catch(e){setBatchProgressError(e);batchCancelling=false;$("batchCancel").disabled=false;}return;}if(batchStarting||batchPlanning)return;$("batchDialog").close();if(typeof refreshAgentSources==="function")await refreshAgentSources();await syncPreviewVisible();updateProjectState();}
$("batchStart").onclick=()=>startBatch();$("batchRetry").onclick=()=>startBatch(true);$("batchCancel").onclick=$("batchClose").onclick=closeBatch;
$("batchDialog").addEventListener("cancel",e=>{e.preventDefault();closeBatch();});$("batchDialog").addEventListener("close",()=>syncPreviewVisible());
$("batchNewQueue").onclick=()=>{if(batchJobs.some(j=>["save_error","cleanup_pending"].includes(j.status)))return;agentTaskId="";batchJobs=[];batchKey="";openBatchDialog();updateProjectState();};
function loadBatchPresets(){try{return JSON.parse(localStorage.getItem("openjoincut.batch-presets")||"[]").filter(p=>p&&typeof p.name==="string"&&p.settings).slice(0,30);}catch{return [];}}
$("batchSavePreset").onclick=async()=>{
  const pending=projectDialog("保存转码预设","输入预设名称，保存当前转码参数。",[{id:"cancel",label:"取消"},{id:"save",label:"保存",primary:true}]);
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
    try{const reports=await invoke("inspect_bframes",{paths,batch:true,sources:paths.map(()=>({audio_stream:-1}))});if(version===batchTimingVersion&&key===batchTimingSourceKey())batchTimingReports=reports;}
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
  $("batchTimingStatus").textContent=loading?"正在检测时间轴…":timingSummary(reports);
  $("batchRepairBframes").disabled=loading||!(repairable||unsafe);
  $("batchRepairBframes").checked=!!(repairable||unsafe)&&(batchSettings.repair_bframes??true);
  $("batchTimingRecheck").disabled=loading||busy;
  const chosen=batchSettings.repair_bframes!==false;
  $("batchTimingHint").textContent=loading?"正在检查视频时间轴。":repairable||unsafe
    ?chosen?"先修复时间轴，再按当前设置转码。"
      :"已关闭时间轴修复，异常时间戳将保留。"
    :unknown?"各文件的检测结果见详情。":"无需修复。";
  const box=$("batchTimingFiles");box.replaceChildren();
  for(const report of reports){const li=document.createElement("li");li.textContent=`${report.path.split(/[\\/]/).pop()}：${report.status==="error"?`检测失败（${report.reason}）`:timingReasons[report.reason]||"暂不支持检测"}`;box.append(li);}
}
$("batchRepairBframes").onchange=()=>{batchSettings.repair_bframes=$("batchRepairBframes").checked;invalidateBatch();paintBatchTiming();};
$("batchTimingRecheck").onclick=()=>refreshBatchTiming(true);
