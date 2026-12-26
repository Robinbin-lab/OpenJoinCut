let picture={rotation:0,flip_horizontal:false,flip_vertical:false}, pictureApplying=false, segmentEditing=-1;
function pictureActive(p=effectivePicture()){return p.rotation!==0 || p.flip_horizontal || p.flip_vertical;}
function pictureLabel(p=effectivePicture()){return [p.rotation?`顺时针 ${p.rotation}°`:null,p.flip_horizontal?"水平翻转":null,p.flip_vertical?"垂直翻转":null].filter(Boolean).join(" · ")||"原画面";}
function paintPicture(){
  $("pictureOpen").textContent=pictureActive()?`画面调整 · ${pictureLabel()}`:"画面调整";
  $("pictureOpen").classList.toggle("active",pictureActive());$("pictureOpen").disabled=!files.length||busy||projectWorking;
}
async function applyPreviewPicture(){if(currentPath)await invoke("preview_picture",{picture:effectivePicture()});}
function openPicture(){
  if(!files.length||busy||projectWorking||document.querySelector("dialog[open]"))return;
  const p=effectivePicture();$("pictureScope").value="current";
  $("pictureRotation").value=String(p.rotation);$("pictureHorizontal").checked=p.flip_horizontal;$("pictureVertical").checked=p.flip_vertical;
  $("pictureError").textContent="";$("pictureDialog").showModal();syncPreviewVisible();
}
$("pictureOpen").onclick=openPicture;
$("pictureReset").onclick=()=>{$("pictureRotation").value="0";$("pictureHorizontal").checked=$("pictureVertical").checked=false;};
$("pictureCancel").onclick=()=>{if(!pictureApplying)$("pictureDialog").close();};
$("pictureDialog").addEventListener("cancel",e=>{if(pictureApplying)e.preventDefault();});
$("pictureApply").onclick=async()=>{
  if(pictureApplying)return;pictureApplying=true;$("pictureApply").disabled=true;
  const previous=projectClone(picture), sources=files.map(sourceOptions);
  try{
    const next={rotation:Number($("pictureRotation").value),flip_horizontal:$("pictureHorizontal").checked,flip_vertical:$("pictureVertical").checked};
    if($("pictureScope").value==="all"){picture=next;files.forEach(f=>{f.source={...sourceOptions(f),picture:null};});}
    else {const f=files[Math.max(0,sel)];f.source={...sourceOptions(f),picture:next};}
    await applyPreviewPicture();await refreshPlan();paintPicture();historyCommit();updateProjectState();
    $("pictureDialog").close();setStatus(pictureActive()?"画面调整已应用，导出将重新编码":"已恢复原画面","ok");
  }catch(e){picture=previous;files.forEach((f,i)=>f.source=sources[i]);await applyPreviewPicture().catch(()=>{});$("pictureError").textContent=`画面调整未应用：${e}`;}
  finally{pictureApplying=false;$("pictureApply").disabled=false;}
};
function parseTime(text){
  const parts=text.trim().split(":");if(!parts.length||parts.length>3||parts.some(p=>!/^\d+(\.\d+)?$/.test(p)))return NaN;
  if(parts.length>1 && parts.slice(1).some(p=>Number(p)>=60))return NaN;
  return parts.reduce((total,p)=>total*60+Number(p),0);
}
// Keep the original timestamp until the user actually edits a field.
function editTime(t) {
  if(t==null)return "";
  const ms=Math.round(t*1000),pad=n=>String(n).padStart(2,"0");
  return [pad(Math.floor(ms/3600000)),pad(Math.floor(ms/60000)%60),pad(Math.floor(ms/1000)%60)].join(":")+"."+String(ms%1000).padStart(3,"0");
}
function validRange(a,b){return Number.isFinite(a)&&Number.isFinite(b)&&a>=0&&b>a&&b<=((files[0]?.duration||0)+0.000001);}
function hasCutMarks(){return markIn!=null||markOut!=null;}
function invalidCutField(){return !!document.querySelector('#cutRange [aria-invalid="true"]');}
function cutDraft(){
  if(!hasCutMarks()||invalidCutField())return null;
  const start=markIn??0,end=markOut??files[0]?.duration;
  return validRange(start,end)&&end-start>=0.05-1e-9?{start,end}:null;
}
// A single selection is exportable as-is. Never silently include or drop an
// uncommitted selection alongside saved clips (including restored projects).
function cutExportRanges(){
  if(invalidCutField())return [];
  if(!hasCutMarks())return segments;
  const draft=cutDraft();
  return draft&&!segments.length?[draft]:[];
}
function updateExportButton(){
  const cut=appMode==="cut",button=$("btnStart");
  button.disabled=busy||mediaImporting>0||!files.length||(cut&&!cutExportRanges().length);
  button.textContent=!cut?"开始":segments.length?"导出 "+segments.length+" 段":"导出选区";
}
function paintRange(){
  paintRangeHandles();
  const active=appMode==="cut"&&files.length>0;
  $("cutRange").classList.toggle("hide",!active);
  $("editMethodHint").classList.toggle("hide",active);
  updateExportButton();
  if(!active){
    if(!files.length||!["cut","split"].includes(appMode)){
      for(const id of ["markInInput","markOutInput"])$(id).removeAttribute("aria-invalid");
    }
    return;
  }
  const locked=busy||mediaImporting>0,draft=cutDraft(),pending=hasCutMarks()||invalidCutField();
  for(const [id,value,boundary] of [["markInInput",markIn,0],["markOutInput",markOut,files[0].duration]]){
    const field=$(id);
    field.placeholder=editTime(boundary);
    if(document.activeElement!==field&&!field.hasAttribute("aria-invalid"))field.value=editTime(value);
    field.disabled=locked;
  }
  syncCutPlayback();
  for(const id of ["btnSegWhole","btnResetRange","btnSegClear"])$(id).disabled=locked;
  $("btnAddSeg").disabled=locked||!draft;
  $("btnSegClear").classList.toggle("hide",!segments.length||pending);
  $("btnSegWhole").classList.toggle("hide",!!segments.length||pending);
  $("btnResetRange").classList.toggle("hide",!pending);
  $("rangeBand").classList.toggle("idle",!draft);
  $("rangeView").textContent=draft?"时长 "+editTime(draft.end-draft.start):"";
  const hint=$("rangeHint");
  hint.classList.toggle("invalid",pending&&!draft);
  if(invalidCutField())hint.textContent="时间格式错误或超出视频时长";
  else if(pending&&!draft)hint.textContent=(markIn??0)>=(markOut??files[0].duration)?"出点须晚于入点":"选区至少 0.05 秒";
  else if(segments.length&&draft)hint.textContent="请加入片段或取消选区";
  else if(segments.length)hint.textContent=segments.length+" 段 · 共 "+editTime(segments.reduce((n,s)=>n+s.end-s.start,0));
  else hint.textContent=draft?"多段截取请先加入片段":"拖动两端标记选择范围";
}
function readCutTime(text,original){
  if(text===editTime(original))return original;
  if(text===editTime(files[0]?.duration))return files[0]?.duration;
  return parseTime(text);
}
for(const [id,key] of [["markInInput","in"],["markOutInput","out"]]){
  const field=$(id);
  field.onkeydown=e=>{if(e.key==="Enter"){e.preventDefault();field.blur();}};
  field.oninput=()=>{
    const text=field.value.trim(),value=text?readCutTime(text,key==="in"?markIn:markOut):null;
    if(value!==null&&(!Number.isFinite(value)||value<0||value>(files[0]?.duration||0))){
      field.setAttribute("aria-invalid","true");
    }else{
      field.removeAttribute("aria-invalid");
      if(key==="in")markIn=value;else markOut=value;
    }
    paintRange();
  };
  field.onchange=()=>{field.oninput();if(!field.hasAttribute("aria-invalid")){historyCommit();updateProjectState();}};
  field.onblur=()=>{if(!field.hasAttribute("aria-invalid"))field.value=editTime(key==="in"?markIn:markOut);};
}
function editSegment(index){
  if(busy||!segments[index])return;segmentEditing=index;
  $("segmentStart").value=editTime(segments[index].start);$("segmentEnd").value=editTime(segments[index].end);$("segmentError").textContent="";
  $("segmentDialog").showModal();syncPreviewVisible();$("segmentStart").focus();
}
$("segmentCancel").onclick=()=>$("segmentDialog").close();
$("segmentApply").onclick=()=>{
  const previous=segments[segmentEditing];
  const start=readCutTime($("segmentStart").value,previous.start),end=readCutTime($("segmentEnd").value,previous.end);
  if(!validRange(start,end)){$("segmentError").textContent="结束时间必须晚于开始时间，且不能超过视频时长。";return;}
  const segment={start,end};segments[segmentEditing]=segment;segments.sort((a,b)=>a.start-b.start);segSel=segments.indexOf(segment);
  renderSegments();render();historyCommit();updateProjectState();$("segmentDialog").close();setStatus(`已修改区间 ${fmtTC(start)} → ${fmtTC(end)}`,"ok");
};
for(const id of ["pictureDialog","segmentDialog","recentDialog"])$(id).addEventListener("close",()=>syncPreviewVisible());
