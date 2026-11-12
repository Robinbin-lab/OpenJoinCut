/* Application settings edit a draft; only OK persists or applies preview changes. */
let appPreferences=null, preferencesDraft=null, preferencesSaving=false, preferencesLoadError="";
let fastFallbackReason="";
const preferenceExportFields={prefEncodingScheme:"encoding_profile",prefMode:"mode",prefFormat:"format",prefRepairPolicy:"repair_policy",prefCodec:"codec",prefEncoder:"hw",
  prefWidth:"width",prefHeight:"height",prefFps:"fps",prefSpeed:"speed",prefQuality:"quality",
  prefBitrate:"bitrate_kbps",prefAudio:"audio_bitrate_kbps",prefThreads:"threads"};
const numericPreferenceFields=new Set(["width","height","fps","speed","quality","bitrate_kbps","audio_bitrate_kbps","threads"]);
function defaultExportSettings(settings) {
  const e=projectClone(settings);
  e.repair_bframes=false;e.baseline_index=null;
  if(e.mode==="hybrid")e.mode="auto";
  Object.assign(e.output,{name:"",custom_name:false,auto_stem:""});
  return e;
}
async function initializePreferences() {
  try { appPreferences=await invoke("load_preferences"); }
  catch(error) { appPreferences=await invoke("default_preferences");preferencesLoadError=`应用设置未载入，暂用默认值：${error}`; }
  batchSettings.skip_unsupported=appPreferences.batch_skip_unsupported??false;
  restoreExportSettings(projectClone(appPreferences.export));
  executionSettings={mode:"direct",work_dir:appPreferences.ssd_work_dir||"",verification:appPreferences.ssd_verification||"sha256"};paintExecution("export");
  const unavailable=[];
  for(const [id,label] of [["toneMap","HDR 色调映射"],["gpuDecode","GPU 解码"]]) {
    if($(id).disabled && $(id).checked){$(id).checked=false;unavailable.push(label);}
  }
  if(unavailable.length)preferencesLoadError=`已载入默认输出设置；本机不支持 ${unavailable.join("、")}，本次已关闭。`;
  setProjectSelect("preset","defaults","默认输出设置");
}
function selectPreferencesTab(name,focus=false) {
  for(const tab of document.querySelectorAll("[data-pref-tab]")) {
    const active=tab.dataset.prefTab===name;
    tab.setAttribute("aria-selected",String(active));tab.tabIndex=active?0:-1;
    if(active && focus)tab.focus();
  }
  for(const panel of document.querySelectorAll("[data-pref-panel]"))panel.hidden=panel.dataset.prefPanel!==name;
  $("preferencesDialog").querySelector(".preferences-content").scrollTop=0;
}
function paintPreferencesDraft() {
  const p=preferencesDraft,e=p.export;
  for(const [id,key] of Object.entries(preferenceExportFields))$(id).value=key==="encoding_profile"?(e[key]||"h264"):(e[key]??"");
  for(const [id,value] of Object.entries({prefAgent:p.agent_control_enabled,prefOverwrite:p.confirm_overwrite,prefHardware:p.hardware_decode,
    prefDeinterlace:p.deinterlace,prefFastUnavailable:p.warn_fast_unavailable,prefKeyframe:p.warn_keyframe_cut,
    prefBeep:e.after_beep,prefOpenFolder:e.after_open,prefSourceFolder:!e.output.custom_folder,
    prefToneMap:e.tone_map,prefGpuDecode:e.gpu_decode}))$(id).checked=value;
  for(const [id,source] of [["prefToneMap","toneMap"],["prefGpuDecode","gpuDecode"]]) {
    $(id).disabled=$(source).disabled;
    $(id).closest("label").title=$(source).closest("label").title;
    if($(id).disabled)$(id).checked=false;
  }
  $("prefSSDWorkDir").value=p.ssd_work_dir||"";$("prefSSDVerify").value=p.ssd_verification||"sha256";
  $("prefFolder").value=e.output.folder;
  paintPreferenceFolder();
}
function paintPreferenceFolder() {
  const source=$("prefSourceFolder").checked;
  $("prefFolder").disabled=source;$("prefBrowse").disabled=source;
  $("prefOpen").disabled=source || !$("prefFolder").value.trim();
}
function readPreferencesDraft() {
  const p=projectClone(preferencesDraft),e=p.export;
  for(const [id,key] of Object.entries(preferenceExportFields)) e[key]=numericPreferenceFields.has(key)?numOrNull($(id).value):$(id).value;
  Object.assign(p,{ssd_work_dir:$("prefSSDWorkDir").value,ssd_verification:$("prefSSDVerify").value,agent_control_enabled:$("prefAgent").checked,confirm_overwrite:$("prefOverwrite").checked,hardware_decode:$("prefHardware").checked,
    deinterlace:$("prefDeinterlace").checked,warn_fast_unavailable:$("prefFastUnavailable").checked,warn_keyframe_cut:$("prefKeyframe").checked});
  Object.assign(e,{after_beep:$("prefBeep").checked,after_open:$("prefOpenFolder").checked,
    tone_map:$("prefToneMap").checked,gpu_decode:$("prefGpuDecode").checked});
  Object.assign(e.output,{folder:$("prefFolder").value.trim(),custom_folder:!$("prefSourceFolder").checked});
  return p;
}
async function openPreferences(tab="general") {
  if(busy || projectWorking || !appPreferences || document.querySelector("dialog[open]"))return;
  preferencesDraft=projectClone(appPreferences);$("preferencesError").textContent="";
  paintPreferencesDraft();selectPreferencesTab(tab);
  $("preferencesDialog").showModal();await syncPreviewVisible();
}
function closePreferences() { if(!preferencesSaving)$("preferencesDialog").close(); }
$("preferencesForm").noValidate=true;
$("preferencesForm").onsubmit=async e=>{
  e.preventDefault();if(preferencesSaving)return;
  const invalid=$("preferencesForm").querySelector(":invalid");
  if(invalid) {
    selectPreferencesTab(invalid.closest("[data-pref-panel]")?.dataset.prefPanel||"output");
    const details=invalid.closest("details");if(details)details.open=true;
    invalid.reportValidity();return;
  }
  const next=readPreferencesDraft();preferencesSaving=true;$("preferencesSave").disabled=true;
  $("preferencesError").textContent="";
  try {
    await invoke("save_preferences",{preferences:next});appPreferences=next;
    $("preferencesDialog").close();setStatus("设置已保存；默认输出参数将在新建工程时使用","ok");
  } catch(error) { $("preferencesError").textContent=String(error); }
  finally {preferencesSaving=false;$("preferencesSave").disabled=false;}
};
$("preferencesReset").onclick=async()=>{
  if(preferencesSaving)return;
  preferencesDraft=await invoke("default_preferences");paintPreferencesDraft();
  $("preferencesError").textContent="已恢复默认值，点击“确定”后保存。";
};
$("prefFromCurrent").onclick=()=>{
  preferencesDraft=readPreferencesDraft();
  const folder=preferencesDraft.export.output;
  preferencesDraft.export=defaultExportSettings(projectSnapshot().export);
  preferencesDraft.export.output=folder;
  paintPreferencesDraft();$("preferencesError").textContent="已读取当前导出参数，点击“确定”后保存为默认值。";
};
$("prefSourceFolder").onchange=paintPreferenceFolder;$("prefFolder").oninput=paintPreferenceFolder;
$("prefBrowse").onclick=async()=>{
  const folder=await open({title:"选择默认输出文件夹",directory:true,multiple:false,defaultPath:$("prefFolder").value||undefined});
  if(folder){$("prefFolder").value=folder;paintPreferenceFolder();}
};
$("prefOpen").onclick=()=>invoke("reveal_path",{path:$("prefFolder").value.trim()}).catch(e=>$("preferencesError").textContent=String(e));
for(const id of ["preferencesClose","preferencesCancel"])$(id).onclick=closePreferences;
$("preferencesDialog").addEventListener("cancel",e=>{if(preferencesSaving)e.preventDefault();});
$("preferencesDialog").addEventListener("close",()=>{preferencesDraft=null;syncPreviewVisible();});
for(const tab of document.querySelectorAll("[data-pref-tab]")) {
  tab.onclick=()=>selectPreferencesTab(tab.dataset.prefTab);
  tab.onkeydown=e=>{
    if(!["ArrowLeft","ArrowRight","Home","End"].includes(e.key))return;
    e.preventDefault();const tabs=[...document.querySelectorAll("[data-pref-tab]")],i=tabs.indexOf(tab);
    const n=e.key==="Home"?0:e.key==="End"?tabs.length-1:(i+(e.key==="ArrowLeft"?-1:1)+tabs.length)%tabs.length;
    selectPreferencesTab(tabs[n].dataset.prefTab,true);
  };
}
function plannedOutputPaths(out) {
  if(appMode!=="split")return [out];
  const stem=out.slice(0,-(outExt().length+1));
  return splitParts.map((_,i)=>`${stem}_part${String(i+1).padStart(2,"0")}.${outExt()}`);
}
async function confirmExportWarnings(out) {
  const warnings=[];
  if(appPreferences?.confirm_overwrite) {
    const existing=await invoke("existing_outputs",{paths:plannedOutputPaths(out)});
    if(existing.length)warnings.push(`以下 ${existing.length} 个输出文件已存在，继续将替换同名文件：\n${existing.slice(0,6).map(p=>p.split(/[\\/]/).pop()).join("\n")}${existing.length>6?"\n…":""}`);
  }
  if(fastFallbackReason && appPreferences?.warn_fast_unavailable)warnings.push(`高速模式不可用，已改用智能模式。原因：${fastFallbackReason}`);
  if(appMode!=="join" && $("mode").value==="copy" && appPreferences?.warn_keyframe_cut)
    warnings.push("高速截取或分割按关键帧拷贝，起点可能提前，结束点可能保留参考帧。需要精确边界时，请取消并选择编码模式。");
  if(!warnings.length)return true;
  const result=await projectDialog("确认导出",warnings.join("\n\n"),[{id:"cancel",label:"取消"},{id:"continue",label:"继续导出",primary:true}]);
  return result==="continue";
}

$("prefSSDBrowse").onclick=async()=>{const p=await open({directory:true,multiple:false,title:"默认 SSD 工作目录 A"});if(p)$("prefSSDWorkDir").value=p;};
