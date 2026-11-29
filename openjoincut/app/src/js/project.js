/* P4: a project stores edits and media references, never media bytes or executable paths. */
let projectPath = "", projectBaseline = "", projectNeedsSave = false, projectWorking = false;
let projectInitialized = false, projectDirtyPublished = null, projectDialogResolve = null;
let defaultProject = null;
let projectRevision = 0, projectPublishedSnapshot = "";
const projectFilters = [{name:"OpenJoinCut 工程",extensions:["obcut"]}];
const videoFilters = [{name:"视频",extensions:["mp4","mov","mkv","avi","webm","flv","ts","m4v","wmv"]}];
const projectClone = v => JSON.parse(JSON.stringify(v));
function projectSnapshot() {
  // A list changed in another workspace must not keep stale queue indices.
  if(batchKey && batchKey!==batchFingerprint()){agentTaskId="";batchJobs=[];batchKey="";}
  return {
    execution:projectClone(executionSettings),transfer_recovery:transferRecovery,
    format:"OpenJoinCut Project", version:9, mode:appMode, picture:projectClone(picture),
    files:files.map(f => ({path:f.path,relative_path:null,source:sourceOptions(f)})), selected:sel >= 0 && sel < files.length ? sel : null,
    segments:segments.map(s => ({start:s.start,end:s.end})), mark_in:markIn, mark_out:markOut,
    batch:{settings:projectClone(batchSettings),jobs:projectClone(batchJobs),key:batchKey},
    split:{by:$("splitBy").value,value:Number($("splitValue").value)},
    export:{encoding_profile:encodingScheme,baseline_index:baselinePath?files.findIndex(f=>f.path===baselinePath):null,exact_fast:$("exactFast").checked,mode:$("mode").value,format:outExt(),codec:$("qCodec").value,hw:$("hw").value,
      width:numOrNull($("tw").value),height:numOrNull($("th").value),fps:numOrNull($("tfps").value),
      quality:numOrNull($("quality").value),bitrate_kbps:numOrNull($("bitrate").value),
      audio_bitrate_kbps:numOrNull($("abitrate").value),threads:numOrNull($("threads").value),speed:currentSpeed(),
      tone_map:$("toneMap").checked,gpu_decode:$("gpuDecode").checked,repair_bframes:$("repairBframes").checked,
      repair_policy:$("repairPolicy").value,
      after_beep:$("afterBeep").checked,after_open:$("afterOpen").checked,
      output:{name:$("outName").value,folder:$("outDir").value,custom_name:outputNameState.customName,
        custom_folder:outputNameState.customDir,auto_stem:outputNameState.stem}}
  };
}
function projectFingerprint(value=projectSnapshot()) {
  const snapshot=projectClone(value);
  // Merely choosing a preview card or playing a video does not create unsaved edits.
  delete snapshot.selected;
  return JSON.stringify(snapshot);
}
function projectEditFingerprint(value=projectSnapshot()) {
  const snapshot=projectClone(value);
  // Queue status and diagnostics are persisted separately from user edits.
  delete snapshot.batch.jobs;
  delete snapshot.batch.key;
  // Navigating an empty window is not an edit. Settings changes still count.
  if (!snapshot.files.length) delete snapshot.mode;
  return projectFingerprint(snapshot);
}
function isProjectDirty(fingerprint=projectEditFingerprint()) {
  return projectInitialized && (projectNeedsSave || fingerprint !== projectBaseline);
}
function hasPendingProjectOperation() {
  return projectWorking || mediaImporting > 0 || preferencesSaving;
}
function workspaceSnapshot(fingerprint=projectEditFingerprint()) {
  return JSON.stringify([projectPath, fingerprint, projectNeedsSave, hasPendingProjectOperation()]);
}
function mayAdoptAgentWorkspace(task) {
  if(!projectInitialized || hasPendingProjectOperation()) return false;
  const fingerprint=projectEditFingerprint();
  return !isProjectDirty(fingerprint) ||
    (task.replace_revision === projectRevision && workspaceSnapshot(fingerprint) === projectPublishedSnapshot);
}
function updateProjectState() {
  if (!projectInitialized) return;
  historyCommit();paintPicture();paintHistory();
  const fingerprint=projectEditFingerprint();
  const dirty=isProjectDirty(fingerprint);
  const label=projectPath ? projectPath.split(/[\\/]/).pop() : "未命名工程";
  $("projectName").textContent = `${label}${dirty ? " · 未保存" : projectPath ? " · 已保存" : ""}`;
  $("projectName").title = projectPath || "工程仅保存编辑信息，不复制源视频";
  for (const id of ["projectNew","projectOpen","projectSave","projectSaveAs","projectRecent"]) $(id).disabled=busy || projectWorking || mediaImporting > 0;
  const snapshot=workspaceSnapshot(fingerprint);
  if (projectDirtyPublished !== snapshot) {
    if (projectPublishedSnapshot !== snapshot) {
      projectRevision++;
      projectPublishedSnapshot=snapshot;
    }
    const revision=projectRevision;
    projectDirtyPublished=snapshot;
    invoke("project_dirty", {dirty,working:hasPendingProjectOperation(),revision}).catch(() => {
      if (projectRevision === revision) projectDirtyPublished=null;
    });
  }
}
function closeProjectDialog(result="cancel") {
  const resolve=projectDialogResolve; projectDialogResolve=null;
  $("projectDialog").close(); syncPreviewVisible();
  resolve?.(result);
}
function projectDialog(title,message,actions) {
  $("projectDialogTitle").textContent=title;
  $("projectDialogText").textContent=message;
  $("projectDialogActions").replaceChildren();
  for (const {id,label,primary} of actions) {
    const button=document.createElement("button"); button.type="button";
    button.className=primary ? "btn-start" : "btn-mini"; button.textContent=label;
    button.dataset.action=id; button.onclick=() => closeProjectDialog(id);
    $("projectDialogActions").append(button);
  }
  if (!$("projectDialog").open) $("projectDialog").showModal();
  syncPreviewVisible();
  return new Promise(resolve => { projectDialogResolve=resolve; });
}
$("projectDialog").addEventListener("cancel", e => { e.preventDefault(); closeProjectDialog(); });
$("projectDialog").addEventListener("close", () => { if ($("projectDialog").open) return; const resolve=projectDialogResolve; projectDialogResolve=null; resolve?.("cancel"); syncPreviewVisible(); });
async function projectError(error) {
  const result=projectDialog("工程操作失败",userFacingError(error,"工程操作失败，请查看错误详情。"),[{id:"ok",label:"知道了",primary:true}]);
  const details=document.createElement("details"),title=document.createElement("summary"),raw=document.createElement("pre");title.textContent="错误详情";raw.textContent=String(error);details.append(title,raw);$("projectDialogText").append(details);await result;
}
async function runProjectAction(action) {
  if (!projectInitialized || busy || projectWorking || mediaImporting > 0 || document.querySelector("dialog[open]")) return false;
  projectWorking=true; updateProjectState();
  for (const selector of [".body",".titlebar",".bottombar"]) document.querySelector(selector).inert=true;
  try { return await action(); }
  catch (error) { await projectError(error); return false; }
  finally { projectWorking=false; for (const selector of [".body",".titlebar",".bottombar"]) document.querySelector(selector).inert=false; updateProjectState(); }
}
async function saveProjectCore(path=null,saveAs=false) {
  const deadline=performance.now()+10000;
  while((globalSeekRunning||seekBusy)&&performance.now()<deadline)await new Promise(r=>setTimeout(r,20));
  if (globalSeekRunning || seekBusy) { setStatus("请等待定位完成后保存工程", "warn"); return false; }
  if (!path) path = !saveAs && projectPath ? projectPath : await save({
    title:"保存 OpenJoinCut 工程",defaultPath:projectPath || `${files[0]?.name || "未命名工程"}.obcut`,filters:projectFilters
  });
  if (!path) return false;
  if (!/\.obcut$/i.test(path)) path += ".obcut";
  const snapshot=projectSnapshot();
  await invoke("save_project",{path,project:snapshot});
  projectPath=path; projectBaseline=projectEditFingerprint(snapshot); projectNeedsSave=false;
  await clearCurrentRecovery(); await rememberProject(path); historyLastTime=0;
  updateProjectState(); setStatus(`工程已保存：${path.split(/[\\/]/).pop()}`,"ok");
  return true;
}
async function confirmProjectReplacement() {
  if (!isProjectDirty()) return true;
  const choice=await projectDialog("保存当前工程的更改？","当前素材顺序、截取区间或导出设置有未保存的更改。",[
    {id:"cancel",label:"取消"},{id:"discard",label:"不保存"},{id:"save",label:"保存工程",primary:true}
  ]);
  if (choice === "save") return saveProjectCore();
  return choice === "discard";
}
function setProjectSelect(id,value,label) {
  const select=$(id); const text=String(value ?? "");
  select.querySelectorAll("option[data-project]").forEach(o=>o.remove());
  if (![...select.options].some(o=>o.value === text)) {
    const option=new Option(label || text,text); option.dataset.project="true"; select.add(option);
  }
  select.value=text;
}
function restoreExportSettings(e) {
  encodingScheme=e.encoding_profile || (e.codec||e.quality!==null||e.bitrate_kbps?"custom":"h264");
  baselinePath=e.baseline_index!==null && e.baseline_index!==undefined?files[e.baseline_index]?.path||"":"";
  baselineCustom=!!(e.width||e.height||e.fps);
  rebuildBaseline();
  const values={mode:e.mode,qFormat:e.format,qCodec:e.codec,hw:e.hw,tw:e.width,th:e.height,tfps:e.fps,
    quality:e.quality,bitrate:e.bitrate_kbps,abitrate:e.audio_bitrate_kbps,threads:e.threads};
  for (const [id,value] of Object.entries(values)) $(id).value=value ?? "";
  const size=e.width || e.height ? `${e.width ?? ""}x${e.height ?? ""}` : "";
  setProjectSelect("qSize",size,`${e.width || "原始"}×${e.height || "原始"}（工程设置）`);
  setProjectSelect("qFps",e.fps);
  const speed=String(e.speed), standard=[...$("qSpeed").options].some(o=>o.value===speed);
  $("qSpeed").value=standard ? speed : "custom"; $("speedCustom").value=speed;
  $("speedCustom").classList.toggle("hide",standard);
  $("speedHint").style.display=e.speed===1 ? "none" : "";
  $("speedHint").textContent=`输出时长将变为原来的 ${(1/e.speed).toFixed(2)} 倍（需重新编码）`;
  for (const [id,key] of [["toneMap","tone_map"],["gpuDecode","gpu_decode"],["afterBeep","after_beep"],["afterOpen","after_open"]]) $(id).checked=e[key];
  $("exactFast").checked=!!e.exact_fast;
  $("repairBframes").checked=false; // Recheck the actual media before enabling a saved repair request.
  $("repairPolicy").value=e.repair_policy||"lossless";
  $("outName").value=e.output.name; $("outDir").value=e.output.folder;
  Object.assign(outputNameState,{key:files.length ? `${appMode}:${files[0].path.replace(/\\/g,"/")}:${automaticNamingTask()}` : "",
    stem:e.output.custom_name?e.output.auto_stem:normalizedAutomaticStem(e.output.auto_stem,files[0]?.path,appMode,automaticNamingTask()),customName:e.output.custom_name,customDir:e.output.custom_folder,ext:e.format});
  setProjectSelect("preset","project","工程设置"); curPreset="";
  paintMode();paintEncodingScheme();syncOutputName();
}
async function applyProjectDocument(document,probed,path,relocated=false,fromHistory=false) {
  // Finish any old cross-file seek before changing the list it refers to.
  globalSeekPending=null;
  while (globalSeekRunning || seekBusy) await new Promise(r=>setTimeout(r,20));
  planGeneration++; bframeVersion++; bframeKey=""; bframeRequest=null; bframeReports=[];
  fastFallbackReason="";
  await invoke("preview_detach"); previewReady=false; currentPath="";
  agentWorkspaceTaskId="";
  files=[]; sel=-1; rangeZoom=1;rangeViewStart=0; switchMode(document.mode);
  files=probed.map((f,i)=>({...f,source:projectClone(document.files[i]?.source||{})})); sel=document.selected ?? (files.length ? 0 : -1);
  for(const id of ["markInInput","markOutInput"])$(id).removeAttribute("aria-invalid");
  segments=projectClone(document.segments); markIn=document.mark_in; markOut=document.mark_out;
  segSel=segments.length ? 0 : -1;
  $("splitBy").value=document.split.by; $("splitValue").value=document.split.value; $("splitValue").step="1"; $("splitUnit").textContent=splitUnitBy();
  executionSettings={...executionDefaults(),...(document.execution||{})};transferRecovery=document.transfer_recovery||"";paintExecution("export");
  picture=projectClone(document.picture||{rotation:0,flip_horizontal:false,flip_vertical:false});
  restoreExportSettings(document.export);
  restoreBatchDocument(document.batch,relocated,fromHistory);
  render(); renderSegments();
  if (files.length) await loadPreview(files[Math.max(0,sel)].path,files[Math.max(0,sel)].duration);
  const warnings=[];
  files.forEach((f,i)=>{const audio=sourceOptions(f).audio_stream;if(audio!==null&&audio!==-1&&!f.audio_tracks?.some(t=>t.index===audio))warnings.push(`素材 ${i+1} 的原音轨已不存在，请在音轨设置中重新选择后导出。`);});
  if (document.export.tone_map && (!hwInfo?.tone_map_available || appMode!=="join")) {
    $("toneMap").checked=false; warnings.push("当前模式或 FFmpeg 不支持色调映射，已关闭该项。");
  }
  if (document.export.gpu_decode && hwInfo?.is_cpu) { $("gpuDecode").checked=false; warnings.push("本机硬件解码不可用，已关闭该项。"); }
  await refreshPlan();
  if (!$("repairBframes").disabled && appMode==="join") {
    // Saved projects/history preserve both checked and explicitly unchecked
    // choices after validating the current media, rather than reapplying defaults.
    $("repairBframes").checked=!!document.export.repair_bframes;
    await refreshPlan();
  } else if (document.export.repair_bframes) warnings.push("重新检测后无法启用原先的 B 帧修复，已关闭该项；请查看输出设置中的检测结果。");
  if (document.export.mode==="copy" && $("mode").value!=="copy") warnings.push("当前素材或设置不支持高速模式，已切换为智能模式。");
  if(!fromHistory){projectPath=path; projectBaseline=projectEditFingerprint(); projectNeedsSave=relocated || warnings.length>0;resetHistory();}
  paintPicture();paintRange();
  files.forEach(loadThumb); updateProjectState();
  setStatus(path ? `已恢复工程：${path.split(/[\\/]/).pop()}${relocated ? " · 素材位置已更新，请保存" : ""}` : "已新建工程","ok");
  if (warnings.length) await projectDialog("工程已恢复，部分设置已调整",warnings.join("\n"),[{id:"ok",label:"知道了",primary:true}]);
}
async function openProjectCore(path,provided=null,recovered=false) {
  const opened=provided||await invoke("read_project",{path}), document=opened.project;
  const probed=[]; let relocated=opened.relocated;
  // Stage all media first. A corrupt document, a missing file or Cancel leaves edits untouched.
  for (let index=0;index<document.files.length;index++) {
    const media=document.files[index];
    for (;;) {
      setStatus(`正在检查工程素材 ${index+1}/${document.files.length}…`);
      try {
        const [file]=await invoke("probe_files",{paths:[media.path]});
        if (!file?.video || !Number.isFinite(file.duration) || file.duration<=0) throw new Error("视频时长无效");
        probed.push(file); break;
      } catch (error) {
        const choice=await projectDialog(`素材 ${index+1} 无法读取`,`${media.path}\n\n${error}\n\n重新定位此素材后继续打开；取消会保留当前工程。`,[
          {id:"cancel",label:"取消打开"},{id:"locate",label:"重新定位…",primary:true}
        ]);
        if (choice!=="locate") return false;
        const replacement=await open({title:`重新定位素材 ${index+1}`,multiple:false,filters:videoFilters});
        if (!replacement) return false;
        media.path=replacement; relocated=true;
      }
    }
  }
  if (!["join","transcode"].includes(document.mode) && probed.length) {
    const duration=probed[0].duration;
    if (document.segments.some(s=>s.end>duration+0.001) || [document.mark_in,document.mark_out].some(t=>t!==null && t>duration+0.001)) {
      throw new Error("素材时长小于工程中的截取区间，当前工程未被替换。请确认素材是否选错或已被修改。");
    }
  }
  await applyProjectDocument(document,probed,path,relocated);
  if(recovered){projectNeedsSave=true;updateProjectState();}
  else {await clearCurrentRecovery();await rememberProject(path);}
  return true;
}
async function openProject(path=null) {
  return runProjectAction(async()=>{
    if (!path) path=await open({title:"打开 OpenJoinCut 工程",multiple:false,filters:projectFilters});
    if (!path) return false;
    if (!await confirmProjectReplacement()) return false;
    return openProjectCore(path);
  });
}
async function newProject() {
  return runProjectAction(async()=>{
    if (!await confirmProjectReplacement()) return false;
    const document=projectClone(defaultProject);document.export=projectClone(appPreferences.export);
    await applyProjectDocument(document,[],"");await clearCurrentRecovery();setProjectSelect("preset","defaults","默认输出设置");return true;
  });
}
$("projectOpen").onclick=()=>openProject();
$("projectSave").onclick=()=>runProjectAction(()=>saveProjectCore());
$("projectSaveAs").onclick=()=>runProjectAction(()=>saveProjectCore(null,true));
$("projectNew").onclick=()=>newProject();
function requestProjectClose() {
  if (busy) { setStatus("请先完成或取消当前导出，再退出应用", "warn"); return; }
  if(preferencesSaving || $("projectDialog").open)return;
  for(const dialog of document.querySelectorAll("dialog[open]"))dialog.close();
  return runProjectAction(async()=>{
  if (!await confirmProjectReplacement()) return false;
  projectBaseline=projectEditFingerprint(); projectNeedsSave=false;
  await clearCurrentRecovery();
  await invoke("project_exit"); return true;
  });
}
listen("project-close-request",requestProjectClose);
function initializeProjects() {
  defaultProject=projectSnapshot(); projectBaseline=projectEditFingerprint(); projectInitialized=true;resetHistory();
  for (const event of ["input","change","click","keydown"]) document.addEventListener(event,()=>queueMicrotask(updateProjectState));
  setInterval(updateProjectState,400); updateProjectState();
}
