// Zoom is view state. Dragging only edits the pending in/out range; Add commits it.
let rangeZoom=1,rangeViewStart=0,rangeDrag=null;
function paintRangeHandles(){
  const active=appMode==='cut'&&files.length>0,total=files[0]?.duration||0,part=timelineParts[0];
  $('rangeTools').classList.toggle('hide',!active);
  for(const id of ['rangeIn','rangeOut','rangeBand'])$(id).classList.toggle('hide',!active||!part);
  if(!active||!part)return;
  const start=markIn??0,end=markOut??total,low=part.start,high=low+part.duration;
  const a=timelineXAt(start),b=timelineXAt(end);
  for(const [id,t,x] of [['rangeIn',start,a],['rangeOut',end,b]]){
    $(id).style.left=`${x}px`;$(id).disabled=busy||projectWorking;
    $(id).classList.toggle('offscreen',t<low||t>high);
    $(id).setAttribute('aria-label',`${id==='rangeIn'?'截取入点':'截取出点'} ${fmtTC(t)}，左右键逐帧调整`);
  }
  $('rangeBand').style.left=`${a}px`;$('rangeBand').style.width=`${Math.max(0,b-a)}px`;
  $('rangeZoomLabel').textContent=`${rangeZoom}×`;
  $('rangeZoomOut').disabled=busy||rangeZoom<=1;$('rangeZoomIn').disabled=busy||rangeZoom>=32;$('rangeShowAll').disabled=busy;
  $('rangeView').textContent=rangeZoom===1?'拖动两端标记，再添加区间':`${fmtTC(low)} — ${fmtTC(high)} · 拖动后添加区间`;
}
function setRangeBoundary(which,time){
  const total=files[0]?.duration||0,frame=1/(files[0]?.video?.fps||30);
  const t=Math.max(0,Math.min(total,Math.round(time/frame)*frame));
  if(which==='rangeIn'){markIn=Math.min(t,(markOut??total)-frame);markIn=Math.max(0,markIn);}else{markOut=Math.max(t,(markIn??0)+frame);markOut=Math.min(total,markOut);}
  for(const id of ['markInInput','markOutInput'])$(id).removeAttribute('aria-invalid');
  paintRange();requestSeek(which==='rangeIn'?markIn:Math.max(0,markOut-frame),true);
}
for(const id of ['rangeIn','rangeOut']){
  const el=$(id);
  el.addEventListener('pointerdown',e=>{if(busy||projectWorking||e.button!==0)return;e.stopPropagation();e.preventDefault();rangeDrag={id,pointer:e.pointerId,before:[markIn,markOut]};el.focus();el.setPointerCapture(e.pointerId);});
  el.addEventListener('pointermove',e=>{if(rangeDrag?.id!==id||rangeDrag.pointer!==e.pointerId)return;e.stopPropagation();setRangeBoundary(id,seekTimeAt(e.clientX));});
  const end=e=>{if(rangeDrag?.id!==id)return;const old=rangeDrag;rangeDrag=null;if(el.hasPointerCapture(old.pointer))el.releasePointerCapture(old.pointer);if(e.type==='pointercancel'){[markIn,markOut]=old.before;paintRange();}else{historyCommit();updateProjectState();}};
  el.addEventListener('pointerup',end);el.addEventListener('pointercancel',end);el.addEventListener('lostpointercapture',end);
  el.addEventListener('keydown',e=>{if(busy||!['ArrowLeft','ArrowRight'].includes(e.key))return;e.stopPropagation();e.preventDefault();const current=id==='rangeIn'?(markIn??0):(markOut??files[0].duration);setRangeBoundary(id,current+(e.key==='ArrowRight'?1:-1)*(e.shiftKey?10:1)/(files[0]?.video?.fps||30));historyCommit();updateProjectState();});
}
function zoomRange(factor){
  if(busy||appMode!=='cut'||!files.length)return;
  const total=files[0].duration,center=Math.max(0,Math.min(total,timelinePosition));rangeZoom=Math.max(1,Math.min(32,factor));
  rangeViewStart=Math.max(0,Math.min(total-total/rangeZoom,center-total/rangeZoom/2));renderSeekSegments();paintRangeHandles();
}
$('rangeZoomIn').onclick=()=>zoomRange(rangeZoom*2);$('rangeZoomOut').onclick=()=>zoomRange(rangeZoom/2);$('rangeShowAll').onclick=()=>zoomRange(1);
