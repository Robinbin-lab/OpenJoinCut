let recentProjects=[],recoveryEntries=[],recoveryTimer=0,recoveryFirstChange=0,recoveryLastFingerprint="",recoveryQueue=Promise.resolve(),recoveryInitialized=false;
function recoveryMessage(text,error=false){$("recoveryStatus").textContent=text;$("recoveryStatus").title=text;$("recoveryStatus").style.color=error?"#ffc086":"";}
function hasRecoverableWork(){return files.length||projectPath||editHistory.some(s=>s.media.length);}
function scheduleRecovery(){
  if(!recoveryInitialized||historyRestoring)return;
  clearTimeout(recoveryTimer);
  if(!isProjectDirty()){
    if(recoveryLastFingerprint)recoveryQueue=recoveryQueue.catch(()=>{}).then(async()=>{
      if(isProjectDirty())return;
      try{await invoke("recovery_clear",{id:null});recoveryLastFingerprint="";recoveryMessage("");}catch(error){recoveryMessage(`恢复副本未清理：${error}`,true);}
    });
    else recoveryMessage("");
    return;
  }
  if(!hasRecoverableWork())return;
  if(!recoveryFirstChange)recoveryFirstChange=Date.now();
  recoveryMessage("更改待自动备份");
  recoveryTimer=setTimeout(()=>flushRecovery(),Math.min(4000,Math.max(0,30000-(Date.now()-recoveryFirstChange))));
}
function flushRecovery(){
  clearTimeout(recoveryTimer);recoveryFirstChange=0;
  if(!recoveryInitialized||projectWorking||mediaImporting||historyRestoring){scheduleRecovery();return recoveryQueue;}
  if(!isProjectDirty()||!hasRecoverableWork())return recoveryQueue;
  const document=projectSnapshot(),fingerprint=projectFingerprint(document),path=projectPath;
  if(fingerprint===recoveryLastFingerprint)return recoveryQueue;
  recoveryQueue=recoveryQueue.catch(()=>{}).then(async()=>{
    try{const time=await invoke("recovery_save",{project:document,originalPath:path});recoveryLastFingerprint=fingerprint;
      recoveryMessage(`已自动备份 ${new Date(time).toLocaleTimeString("zh-CN",{hour12:false})}`);
    }catch(error){recoveryMessage(`自动备份失败：${error}`,true);}
  });return recoveryQueue;
}
async function clearCurrentRecovery(){
  clearTimeout(recoveryTimer);recoveryFirstChange=0;await recoveryQueue;
  try{await invoke("recovery_clear",{id:null});recoveryLastFingerprint="";recoveryMessage("");}catch(error){recoveryMessage(`旧恢复副本未清理：${error}`,true);}
}
async function rememberProject(path){
  try{await invoke("remember_project",{path});await refreshRecents();}catch(error){setStatus(`工程操作已完成，最近记录未更新：${error}`,"warn");}
}
async function refreshRecents(){
  recentProjects=await invoke("recent_projects");recoveryEntries=await invoke("recovery_list");paintHomeRecents();
}
function recentButton(label,detail,onClick,disabled=false){
  const button=document.createElement("button");button.type="button";button.className="btn-mini recent-main";button.disabled=disabled;
  const text=document.createElement("span");text.textContent=label;const small=document.createElement("small");small.textContent=detail;button.append(text,small);button.onclick=onClick;return button;
}
function paintHomeRecents(){
  const box=$("homeRecent");box.replaceChildren();
  if(recoveryEntries.length)box.append(recentButton(`发现 ${recoveryEntries.length} 个未完成工程的恢复副本`,"点击查看，可稍后恢复",()=>openRecentProjects()));
  for(const r of recentProjects.slice(0,3)){const b=recentButton(r.path.split(/[\\/]/).pop(),r.available?"继续编辑":"文件暂时不可用",()=>openProject(r.path),!r.available);b.title=r.path;box.append(b);}
}
async function restoreRecovery(id){
  $("recentDialog").close();
  return runProjectAction(async()=>{
    if(!await confirmProjectReplacement())return false;
    const saved=await invoke("recovery_read",{id});
    if(!await openProjectCore(saved.original_path,{project:saved.project,relocated:false},true))return false;
    // Keep the old recovery until an equivalent new recovery is durably written.
    await invoke("recovery_save",{project:projectSnapshot(),originalPath:projectPath});
    await invoke("recovery_clear",{id});recoveryLastFingerprint=projectFingerprint();
    recoveryMessage("已恢复 · 请保存工程");await refreshRecents();setStatus("已恢复自动备份，手动工程文件未被覆盖，请核对后保存","ok");return true;
  });
}
async function openRecentProjects(){
  if(busy||projectWorking||document.querySelector("dialog[open]"))return;
  await refreshRecents();const body=$("recentBody");body.replaceChildren();
  if(recoveryEntries.length){
    const h=document.createElement("h3");h.textContent="未完成工程的恢复副本";body.append(h);
    for(const r of recoveryEntries){
      const row=document.createElement("div");row.className="recent-entry";
      row.append(recentButton(r.original_path.split(/[\\/]/).pop()||"未命名工程",`${new Date(r.saved_at).toLocaleString("zh-CN")} · ${r.files} 个素材`,()=>restoreRecovery(r.id)));
      const discard=document.createElement("button");discard.type="button";discard.className="btn-mini";discard.textContent="丢弃副本";
      discard.onclick=async()=>{
        const choice=await projectDialog("丢弃这个恢复副本？","只移除自动备份，手动保存的工程与源视频保持原样。",[{id:"cancel",label:"取消"},{id:"discard",label:"丢弃副本"}]);
        if(choice==="discard"){await invoke("recovery_clear",{id:r.id});$("recentDialog").close();await openRecentProjects();}
      };row.append(discard);body.append(row);
    }
  }
  const h=document.createElement("h3");h.textContent="最近工程";body.append(h);
  if(!recentProjects.length){const p=document.createElement("p");p.textContent="保存或打开工程后，会在这里显示。";body.append(p);}
  for(const r of recentProjects){const row=document.createElement("div");row.className="recent-entry";
    row.append(recentButton(r.path.split(/[\\/]/).pop(),`${r.available?"":"文件暂时不可用 · "}${r.path}`,()=>{$("recentDialog").close();openProject(r.path);},!r.available));body.append(row);}
  $("recentDialog").showModal();await syncPreviewVisible();
}
$("projectRecent").onclick=()=>openRecentProjects();$("recentClose").onclick=()=>$("recentDialog").close();
async function initializeRecovery(){
  try{await refreshRecents();recoveryInitialized=true;if(recoveryEntries.length)await openRecentProjects();}
  catch(error){recoveryMessage(`恢复记录无法读取：${error}`,true);}
}
