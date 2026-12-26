/* ================= 截取：分段 ================= */
function renderSegments() {
  const box = $("seglist");
  box.classList.toggle("hide", appMode !== "cut");
  box.innerHTML = "";
  segments.forEach((s, i) => {
    const el = document.createElement("div");
    el.className = "segchip" + (i === segSel ? " on" : "");
    const select=document.createElement("button");select.type="button";select.textContent=`${fmtTC(s.start)} → ${fmtTC(s.end)}`;
    select.title="定位到区间开始";select.setAttribute("aria-pressed",String(i===segSel));
    select.onclick=()=>{segSel=i;renderSegments();seekGlobal(s.start,true);};
    const edit=document.createElement("button");edit.type="button";edit.className="seg-edit";edit.textContent="修改";edit.setAttribute("aria-label",`修改区间 ${i+1}`);edit.onclick=()=>editSegment(i);
    const remove=document.createElement("button");remove.type="button";remove.className="seg-delete";remove.textContent="×";remove.setAttribute("aria-label",`删除区间 ${i+1}`);
    remove.onclick=()=>{if(busy)return;segments.splice(i,1);segSel=-1;renderSegments();render();historyCommit();};
    for(const button of [select,edit,remove])button.disabled=busy;
    el.append(select,edit,remove);
    box.appendChild(el);
  });
  paintRange();
}

async function markAtPlayhead(isIn){
  if(busy||appMode!=="cut"||!files.length)return;
  const file=files[0],st=await refreshState();
  if(busy||appMode!=="cut"||files[0]!==file)return;
  if(!Number.isFinite(st?.time_pos)||currentPath!==file.path){
    setStatus("预览尚未就绪，请拖动标记或输入时间","warn");return;
  }
  const time=Math.max(0,Math.min(file.duration,st.time_pos));
  if(isIn)markIn=time;else markOut=time;
  $(isIn?"markInInput":"markOutInput").removeAttribute("aria-invalid");
  paintRange();historyCommit();updateProjectState();
}
$("btnMarkIn").onclick=()=>markAtPlayhead(true);
$("btnMarkOut").onclick=()=>markAtPlayhead(false);
function replaceCutMarks(start,end){
  markIn=start;markOut=end;
  for(const id of ["markInInput","markOutInput"])$(id).removeAttribute("aria-invalid");
  paintRange();historyCommit();updateProjectState();
}
$("btnAddSeg").onclick=()=>{
  const draft=cutDraft();
  if(busy||appMode!=="cut"||!draft)return;
  segments.push(draft);
  segments.sort((a,b)=>a.start-b.start);
  segSel=segments.indexOf(draft);
  replaceCutMarks(null,null);
  renderSegments();
  $("seglist").children[segSel]?.scrollIntoView({block:"nearest",inline:"nearest"});
};
$("btnSegWhole").onclick=()=>{
  if(!busy&&appMode==="cut"&&files.length&&!segments.length)replaceCutMarks(0,files[0].duration);
};
$("btnResetRange").onclick=()=>{
  if(!busy&&appMode==="cut")replaceCutMarks(null,null);
};
$("btnSegClear").onclick=()=>{
  if(busy||appMode!=="cut"||!segments.length)return;
  segments=[];segSel=-1;renderSegments();historyCommit();updateProjectState();
};
