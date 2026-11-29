// History stores edit documents and shares immutable probe/thumbnail data. It never touches media.
let editHistory=[],historyIndex=-1,historyRestoring=false,historyLastTime=0;
function historyState(){return {document:projectSnapshot(),media:files.slice(),segSel};}
function historyLabel(a,b){
  if(a.mode!==b.mode)return "切换编辑模式";
  if(JSON.stringify(a.files)!==JSON.stringify(b.files)){
    if(JSON.stringify(a.files.map(f=>f.path))===JSON.stringify(b.files.map(f=>f.path)))return "调整素材音轨或画面";
    return a.files.length===b.files.length?"调整素材顺序":"更改素材列表";
  }
  if(JSON.stringify(a.picture)!==JSON.stringify(b.picture))return "调整画面";
  if(JSON.stringify(a.segments)!==JSON.stringify(b.segments))return "修改截取区间";
  if(a.mark_in!==b.mark_in||a.mark_out!==b.mark_out)return "修改入点／出点";
  if(JSON.stringify(a.split)!==JSON.stringify(b.split))return "调整分割参数";
  return "调整导出设置";
}
function resetHistory(){editHistory=[{...historyState(),label:"初始状态"}];historyIndex=0;historyLastTime=0;paintHistory();}
function historyCommit(){
  if(!projectInitialized||busy||historyRestoring||projectWorking||mediaImporting||!editHistory.length)return;
  const state=historyState(),previous=editHistory[historyIndex];
  if(projectEditFingerprint(state.document)===projectEditFingerprint(previous.document)){paintHistory();return;}
  const label=historyLabel(previous.document,state.document),now=Date.now();
  const coalesce=historyIndex===editHistory.length-1&&historyIndex>0&&previous.label===label&&now-historyLastTime<750&&["调整导出设置","调整分割参数"].includes(label);
  editHistory.splice(historyIndex+1);
  if(coalesce)editHistory[historyIndex]={...state,label};
  else {editHistory.push({...state,label});historyIndex++;}
  while(editHistory.length>80){editHistory.shift();historyIndex--;}
  historyLastTime=now;paintHistory();scheduleRecovery();
}
function paintHistory(){
  if(!$("editUndo"))return;
  $("editUndo").disabled=busy||projectWorking||mediaImporting>0||historyIndex<=0;
  $("editRedo").disabled=busy||projectWorking||mediaImporting>0||historyIndex>=editHistory.length-1;
  $("editUndo").title=`撤销${historyIndex>0?"："+editHistory[historyIndex].label:""} (⌘Z)`;
  $("editRedo").title=`重做${editHistory[historyIndex+1]?"："+editHistory[historyIndex+1].label:""} (⌘⇧Z)`;
}
async function moveHistory(direction){
  if(busy||projectWorking||mediaImporting||document.querySelector("dialog[open]"))return;
  historyCommit();const to=historyIndex+direction;if(to<0||to>=editHistory.length)return;
  historyRestoring=true;
  try {await runProjectAction(async()=>{
    const state=editHistory[to];await applyProjectDocument(projectClone(state.document),state.media.slice(),projectPath,false,true);
    segSel=state.segSel;renderSegments();historyIndex=to;setStatus(`${direction<0?"已撤销":"已重做"}：${editHistory[direction<0?to+1:to].label}`,"ok");return true;
  });}finally{historyRestoring=false;paintHistory();updateProjectState();scheduleRecovery();}
}
$("editUndo").onclick=()=>moveHistory(-1);$("editRedo").onclick=()=>moveHistory(1);
// Native text editing keeps its own undo stack; project undo only handles the workspace.
document.addEventListener("keydown",e=>{
  if(!(isMac?e.metaKey:e.ctrlKey)||e.key.toLowerCase()!=="z"||e.target.closest("input,textarea,[contenteditable=true]"))return;
  e.preventDefault();e.stopImmediatePropagation();moveHistory(e.shiftKey?1:-1);
},true);
