/* Optional control reflects backend-owned jobs without activating the window. */
let agentTaskId="",agentAdopting=false,agentLatest=null,agentDisplayedTaskId="";
async function reflectAgentTask(task){
  agentTaskId=task.id;
  if(task.origin!=="cli")return;
  agentLatest=task;if(agentAdopting)return;agentAdopting=true;
  try{while(agentLatest){const t=agentLatest;agentLatest=null;
    if(agentDisplayedTaskId!==t.id || appMode!=="transcode" || files.length!==t.inputs.length || files.some((f,i)=>f.path!==t.inputs[i].path)){
      const probed=await Promise.all(t.inputs.map(async(i,index)=>{try{return (await invoke("probe_files",{paths:[i.path]}))[0];}catch{return files.find(f=>f.path===i.path)||{path:i.path,name:i.path.split(/[\\/]/).pop(),_agentUnavailable:true,duration:t.jobs.find(j=>j.index===index)?.duration||0,video:{codec:"不可用",width:0,height:0,fps:0},audio:null,audio_tracks:[]};}}));
      agentDisplayedTaskId=t.id;files=probed.map((f,i)=>({...f,source:t.inputs[i].source}));sel=files.length?0:-1;currentPath="";switchMode("transcode",{reflectTask:true});$("home").classList.add("hide");segments=[];markIn=markOut=null;files.forEach(loadThumb);
    }
    files=files.map((f,i)=>({...f,source:t.inputs[i].source}));
    batchSettings={...batchDefaults(),...t.settings};batchJobs=projectClone(t.jobs);batchKey=batchFingerprint();batchOverall=t.overall;batchStartedAt=performance.now()-(t.elapsed_ms||0);busy=t.state==="running";batchStarting=false;
    if(busy&&!batchTimer)batchTimer=setInterval(paintBatchQueue,500);if(!busy){clearInterval(batchTimer);batchTimer=0;}
    render();paintBatchSettings();if(!$("batchDialog").open)$("batchDialog").showModal();showBatchProgress();$("batchJobError").textContent=t.error||"";if(files.length&&!currentPath)await loadPreview(files[0].path,files[0].duration);paintBatchQueue();await syncPreviewVisible();updateProjectState();scheduleRecovery();
  }}catch(error){setStatus(`接口任务显示失败：${error}`,"err");}finally{agentAdopting=false;}
}
listen("control-task",({payload})=>reflectAgentTask(payload));
listen("control-error",({payload})=>{setStatus(`Agent：${payload.message}`,"err");if($("batchDialog").open)$(batchShowingProgress?"batchJobError":"batchError").textContent=payload.message;});

// A save-only retry may complete while its original source is temporarily absent.
async function refreshAgentSources(){
  let changed=false;for(let i=0;i<files.length;i++){if(!files[i]._agentUnavailable)continue;try{const [info]=await invoke("probe_files",{paths:[files[i].path]});files[i]={...info,source:files[i].source};loadThumb(files[i]);changed=true;}catch{}}
  if(changed){render();if(sel>=0&&!currentPath)await loadPreview(files[sel].path,files[sel].duration);}
}
