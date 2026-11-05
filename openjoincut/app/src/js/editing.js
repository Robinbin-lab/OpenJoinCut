let picture={rotation:0,flip_horizontal:false,flip_vertical:false}, pictureApplying=false, segmentEditing=-1;
function pictureActive(){return picture.rotation!==0 || picture.flip_horizontal || picture.flip_vertical;}
function pictureLabel(){return [picture.rotation?`顺时针 ${picture.rotation}°`:null,picture.flip_horizontal?"水平翻转":null,picture.flip_vertical?"垂直翻转":null].filter(Boolean).join(" · ")||"原画面";}
function paintPicture(){
  $("pictureOpen").textContent=pictureActive()?`画面调整 · ${pictureLabel()}`:"画面调整";
  $("pictureOpen").classList.toggle("active",pictureActive());$("pictureOpen").disabled=!files.length||busy||projectWorking;
}
async function applyPreviewPicture(){if(currentPath)await invoke("preview_picture",{picture});}
function openPicture(){
  if(!files.length||busy||projectWorking||document.querySelector("dialog[open]"))return;
  $("pictureRotation").value=String(picture.rotation);$("pictureHorizontal").checked=picture.flip_horizontal;$("pictureVertical").checked=picture.flip_vertical;
  $("pictureError").textContent="";$("pictureDialog").showModal();syncPreviewVisible();
}
$("pictureOpen").onclick=openPicture;
$("pictureReset").onclick=()=>{$("pictureRotation").value="0";$("pictureHorizontal").checked=$("pictureVertical").checked=false;};
$("pictureCancel").onclick=()=>{if(!pictureApplying)$("pictureDialog").close();};
$("pictureDialog").addEventListener("cancel",e=>{if(pictureApplying)e.preventDefault();});
$("pictureApply").onclick=async()=>{
  if(pictureApplying)return;pictureApplying=true;$("pictureApply").disabled=true;
  const previous=picture;
  try{
    picture={rotation:Number($("pictureRotation").value),flip_horizontal:$("pictureHorizontal").checked,flip_vertical:$("pictureVertical").checked};
    await applyPreviewPicture();await refreshPlan();paintPicture();historyCommit();updateProjectState();
    $("pictureDialog").close();setStatus(pictureActive()?"画面调整已应用，导出将重新编码":"已恢复原画面","ok");
  }catch(e){picture=previous;$("pictureError").textContent=`画面调整未应用：${e}`;}
  finally{pictureApplying=false;$("pictureApply").disabled=false;}
};
function parseTime(text){
  const parts=text.trim().split(":");if(!parts.length||parts.length>3||parts.some(p=>!/^\d+(\.\d+)?$/.test(p)))return NaN;
  if(parts.length>1 && parts.slice(1).some(p=>Number(p)>=60))return NaN;
  return parts.reduce((total,p)=>total*60+Number(p),0);
}
const editTime=t=>t==null?"":Number(t.toFixed(6)).toString();
function validRange(a,b){return Number.isFinite(a)&&Number.isFinite(b)&&a>=0&&b>a&&b<=((files[0]?.duration||0)+0.000001);}
function paintRange(){
  $("cutRange").classList.toggle("hide",appMode!=="cut");
  if(document.activeElement!==$("markInInput")&&!$("markInInput").hasAttribute("aria-invalid"))$("markInInput").value=editTime(markIn);
  if(document.activeElement!==$("markOutInput")&&!$("markOutInput").hasAttribute("aria-invalid"))$("markOutInput").value=editTime(markOut);
  for(const id of ["markInInput","markOutInput","btnMarkIn","btnMarkOut","btnAddSeg","btnSegWhole"])$(id).disabled=!files.length||busy;
  $("btnSegClear").disabled=busy||!segments.length;
  if(document.querySelector('#cutRange [aria-invalid="true"]')){$("btnAddSeg").disabled=true;$("rangeHint").textContent="请修正时间：输入视频范围内的秒数或时分秒";return;}
  $("rangeHint").textContent=segments.length?`${segments.length} 个区间 · 输出 ${fmtTC(segments.reduce((n,s)=>n+s.end-s.start,0)/currentSpeed())}`:"设置入／出点后添加区间，或选择整段";
}
for(const [id,key] of [["markInInput","in"],["markOutInput","out"]])$(id).onchange=()=>{
  const text=$(id).value.trim(),value=text?parseTime(text):null;
  if(value!==null&&(!Number.isFinite(value)||value<0||value>(files[0]?.duration||0))){$(id).setAttribute("aria-invalid","true");paintRange();return;}
  $(id).removeAttribute("aria-invalid");if(key==="in")markIn=value;else markOut=value;historyCommit();paintRange();updateProjectState();
};
function editSegment(index){
  if(busy||!segments[index])return;segmentEditing=index;
  $("segmentStart").value=editTime(segments[index].start);$("segmentEnd").value=editTime(segments[index].end);$("segmentError").textContent="";
  $("segmentDialog").showModal();syncPreviewVisible();$("segmentStart").focus();
}
$("segmentCancel").onclick=()=>$("segmentDialog").close();
$("segmentApply").onclick=()=>{
  const start=parseTime($("segmentStart").value),end=parseTime($("segmentEnd").value);
  if(!validRange(start,end)){$("segmentError").textContent="结束时间必须晚于开始时间，且不能超过视频时长。";return;}
  const segment={start,end};segments[segmentEditing]=segment;segments.sort((a,b)=>a.start-b.start);segSel=segments.indexOf(segment);
  renderSegments();render();historyCommit();updateProjectState();$("segmentDialog").close();setStatus(`已修改区间 ${fmtTC(start)} → ${fmtTC(end)}`,"ok");
};
for(const id of ["pictureDialog","segmentDialog","recentDialog"])$(id).addEventListener("close",()=>syncPreviewVisible());
