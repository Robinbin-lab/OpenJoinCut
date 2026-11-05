/* Pointer-based reordering works alongside Tauri's native Finder file drops. */
let cardDrag=null, cardDragFrame=0, cardDragClickUntil=0;
function canReorderFiles() {
  return appMode === "join" && !busy && !projectWorking && !mediaImporting && !globalSeekRunning && !seekBusy && !document.querySelector("dialog[open]");
}
function reorderFile(from,to) {
  if (!canReorderFiles() || from===to || from<0 || to<0 || from>=files.length || to>=files.length) return false;
  const selected=files[sel], [file]=files.splice(from,1);
  files.splice(to,0,file); sel=files.indexOf(selected);
  render(); refreshState(); refreshPlan(); updateProjectState();
  setStatus(`已将「${file.name}」移动到第 ${to+1} 位`,"ok");
  return true;
}
function sameDragFiles(d) { return files.length===d.files.length && files.every((f,i)=>f===d.files[i]); }
function deferCardDragRender() {
  if (!cardDrag) return false;
  if (cardDrag.active && canReorderFiles() && sameDragFiles(cardDrag)) { cardDrag.pendingRender=true; return true; }
  finishCardDrag(false); return false;
}
// Work in visible grid coordinates, including the gaps and the empty slots.
// Each boundary means insert BEFORE this index; files.length means append.
function cardInsertionAt(x,y) {
  const grid=$("grid"), bounds=grid.getBoundingClientRect();
  if (x<bounds.left || x>bounds.right || y<bounds.top || y>bounds.bottom) return null;
  const rows=[];
  grid.querySelectorAll(".card").forEach(el=>{
    const rect=el.getBoundingClientRect(), index=Number(el.dataset.i);
    let row=rows[rows.length-1];
    if (!row || Math.abs(row.top-rect.top)>2) { row={top:rect.top,bottom:rect.bottom,cards:[]}; rows.push(row); }
    row.cards.push({rect,index});
  });
  if (!rows.length) return null;
  let row=rows[rows.length-1];
  for (let i=0;i<rows.length-1;i++) {
    if (y<(rows[i].bottom+rows[i+1].top)/2) { row=rows[i]; break; }
  }
  const before=y>row.bottom ? null : row.cards.find(c=>x<(c.rect.left+c.rect.right)/2);
  const last=row.cards[row.cards.length-1];
  const top=Math.max(bounds.top+2,row.top), bottom=Math.min(bounds.bottom-2,row.bottom);
  if (bottom<=top) return null;
  return {slot:before ? before.index : last.index+1, left:before ? before.rect.left-6 : last.rect.right+4, top, height:bottom-top};
}
function paintCardDrag() {
  const d=cardDrag; if (!d?.active) return;
  d.target=cardInsertionAt(d.x,d.y);
  d.marker.hidden=!d.target; d.ghost.hidden=!d.target;
  if (!d.target) return;
  Object.assign(d.marker.style,{left:`${d.target.left}px`,top:`${d.target.top}px`,height:`${d.target.height}px`});
  const bounds=$("grid").getBoundingClientRect();
  Object.assign(d.ghost.style,{left:`${Math.min(bounds.right-146,Math.max(bounds.left+6,d.x+14))}px`,top:`${Math.min(bounds.bottom-120,Math.max(bounds.top+6,d.y+14))}px`});
}
function scrollCardDrag(now) {
  const d=cardDrag; if (!d?.active) return;
  if (!canReorderFiles() || !sameDragFiles(d)) { finishCardDrag(false); return; }
  const bounds=$("grid").getBoundingClientRect();
  const dt=Math.min(32,now-(d.lastFrame||now)); d.lastFrame=now;
  if (d.x>=bounds.left && d.x<=bounds.right && d.y>=bounds.top && d.y<=bounds.bottom) {
    const edge=42;
    const speed=d.y<bounds.top+edge ? -Math.min(1,(bounds.top+edge-d.y)/edge) : d.y>bounds.bottom-edge ? Math.min(1,(d.y-bounds.bottom+edge)/edge) : 0;
    $("grid").scrollTop+=speed*dt*0.65;
  }
  paintCardDrag(); cardDragFrame=requestAnimationFrame(scrollCardDrag);
}
function finishCardDrag(commit) {
  const d=cardDrag; if (!d) return;
  cardDrag=null; cancelAnimationFrame(cardDragFrame);
  if ($("grid").hasPointerCapture(d.id)) $("grid").releasePointerCapture(d.id);
  d.source.classList.remove("dragging"); d.marker?.remove(); d.ghost?.remove();
  document.body.classList.remove("reordering-files");
  if (!d.active) return;
  cardDragClickUntil=performance.now()+350;
  const slot=d.target?.slot, to=slot>d.from ? slot-1 : slot;
  const moved=commit && slot!==undefined && sameDragFiles(d) && reorderFile(d.from,to);
  if (moved) $("grid").querySelector(`[data-i="${to}"]`)?.focus({preventScroll:true});
  else if (d.pendingRender) render();
}
$("grid").addEventListener("pointerdown",e=>{
  if (e.button!==0 || !e.isPrimary || !canReorderFiles() || files.length<2 || e.target.closest("button")) return;
  const source=e.target.closest(".card"); if (!source) return;
  cardDrag={id:e.pointerId,source,from:Number(source.dataset.i),files:[...files],startX:e.clientX,startY:e.clientY,x:e.clientX,y:e.clientY,active:false};
});
document.addEventListener("pointermove",e=>{
  const d=cardDrag; if (!d || e.pointerId!==d.id) return;
  d.x=e.clientX; d.y=e.clientY;
  if (!d.active) {
    if (Math.hypot(d.x-d.startX,d.y-d.startY)<6) return;
    if (!canReorderFiles() || !sameDragFiles(d)) { finishCardDrag(false); return; }
    d.active=true;
    try { $("grid").setPointerCapture(d.id); } catch { /* Window focus may have changed; document listeners still handle cancellation. */ }
    d.source.classList.add("dragging");
    d.marker=document.createElement("div"); d.marker.className="card-drop-marker"; d.marker.setAttribute("aria-hidden","true");
    d.ghost=d.source.cloneNode(true); d.ghost.className="card card-drag-ghost"; d.ghost.removeAttribute("data-i"); d.ghost.removeAttribute("tabindex");
    d.ghost.inert=true; d.ghost.setAttribute("aria-hidden","true");
    document.body.append(d.marker,d.ghost); document.body.classList.add("reordering-files");
    cardDragFrame=requestAnimationFrame(scrollCardDrag);
  }
  e.preventDefault(); paintCardDrag();
},{passive:false});
document.addEventListener("pointerup",e=>{
  if (cardDrag?.id!==e.pointerId) return;
  cardDrag.x=e.clientX; cardDrag.y=e.clientY; paintCardDrag(); finishCardDrag(true);
});
document.addEventListener("pointercancel",()=>finishCardDrag(false));
$("grid").addEventListener("lostpointercapture",()=>finishCardDrag(false));
$("grid").addEventListener("dragstart",e=>e.preventDefault());
$("grid").addEventListener("click",e=>{
  if (performance.now()<cardDragClickUntil) { e.preventDefault(); e.stopImmediatePropagation(); }
},true);
document.addEventListener("keydown",e=>{
  if (!cardDrag?.active) return;
  e.preventDefault(); e.stopImmediatePropagation();
  if (e.key==="Escape") finishCardDrag(false);
},true);
window.addEventListener("blur",()=>finishCardDrag(false));
window.addEventListener("resize",()=>finishCardDrag(false));
