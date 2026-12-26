/* Optional control reflects backend-owned jobs without activating the window. */
let agentTaskId="",agentAdopting=false,agentLatest=null,agentWorkspaceTaskId="";

function canShowAgentTask(task) {
  const dialog=document.querySelector("dialog[open]");
  if(hasPendingProjectOperation() || batchSaving || batchStarting) return false;
  if(dialog && (dialog!==$("batchDialog") || !batchShowingProgress)) return false;
  if(agentWorkspaceTaskId===task.id && appMode==="transcode") {
    return !isProjectDirty() && (!busy || agentTaskId===task.id);
  }
  return !busy && mayAdoptAgentWorkspace(task);
}

async function reflectAgentTask(task) {
  if(task.origin!=="cli") {
    agentTaskId=task.id;
    if(busy && batchShowingProgress && !batchSaving){
      syncBatchRun(task);
      paintBatchQueue();
    }
    return;
  }
  if(!canShowAgentTask(task)) return;
  agentLatest=task;
  if(agentAdopting) return;
  agentAdopting=true;
  try {
    while(agentLatest) {
      let t=agentLatest;
      agentLatest=null;
      if(!canShowAgentTask(t)) continue;
      const adopting=agentWorkspaceTaskId!==t.id || appMode!=="transcode";
      if(adopting) {
        const before=workspaceSnapshot();
        const probed=await Promise.all(t.inputs.map(async(input,index)=>{
          try { return (await invoke("probe_files",{paths:[input.path]}))[0]; }
          catch {
            return files.find(f=>f.path===input.path) || {
              path:input.path,name:input.path.split(/[\\/]/).pop(),_agentUnavailable:true,
              duration:t.jobs.find(j=>j.index===index)?.duration||0,
              video:{codec:"不可用",width:0,height:0,fps:0},audio:null,audio_tracks:[]
            };
          }
        }));
        // Probes are asynchronous. An edit made in the meantime stays in the window.
        if((agentLatest && agentLatest.id!==t.id) || before!==workspaceSnapshot() || !canShowAgentTask(t)) continue;
        if(agentLatest?.id===t.id) {
          t=agentLatest;
          agentLatest=null;
        }
        files=probed.map((f,i)=>({...f,source:t.inputs[i].source}));
        sel=files.length?0:-1;
        currentPath="";
        baselinePath="";
        segments=[];
        segSel=-1;
        markIn=markOut=null;
        planGeneration++;
        switchMode("transcode",{reflectTask:true});
        batchSettings={...batchDefaults(),...t.settings};
        agentWorkspaceTaskId=t.id;
        files.forEach(loadThumb);
      }
      agentTaskId=t.id;
      batchJobs=projectClone(t.jobs);
      batchKey=batchFingerprint();
      batchOverall=t.overall;
      syncBatchRun(t);
      busy=["running","pausing","paused"].includes(t.state);
      if(busy && !batchTimer) batchTimer=setInterval(paintBatchQueue,500);
      if(!busy){clearInterval(batchTimer);batchTimer=0;}
      render();
      if(adopting) {
        paintBatchSettings();
        projectPath="";
        projectNeedsSave=false;
        projectBaseline=projectEditFingerprint();
        resetHistory();
      }
      updateProjectState();
      if(!$("batchDialog").open) $("batchDialog").showModal();
      showBatchProgress();
      setBatchProgressError(t.error||"");
      if(adopting && files.length) await loadPreview(files[0].path,files[0].duration);
      paintBatchQueue();
      await syncPreviewVisible();
      scheduleRecovery();
    }
  } catch(error) {
    setStatus(`接口任务显示失败：${error}`,"err");
  } finally {
    agentAdopting=false;
  }
}
listen("control-task",({payload})=>reflectAgentTask(payload));
listen("control-error",({payload})=>{setStatus(`Agent：${payload.message}`,"err");if($("batchDialog").open)batchShowingProgress?setBatchProgressError(payload.message):$("batchError").textContent=payload.message;});

// A save-only retry may complete while its original source is temporarily absent.
async function refreshAgentSources(){
  let changed=false;for(let i=0;i<files.length;i++){if(!files[i]._agentUnavailable)continue;try{const [info]=await invoke("probe_files",{paths:[files[i].path]});files[i]={...info,source:files[i].source};loadThumb(files[i]);changed=true;}catch{}}
  if(changed){render();if(sel>=0&&!currentPath)await loadPreview(files[sel].path,files[sel].duration);}
}
