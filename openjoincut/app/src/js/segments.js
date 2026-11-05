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

$("btnMarkIn").onclick = async () => {
  if (busy || appMode !== "cut") return;
  const st = await refreshState();
  markIn = st?.time_pos ?? 0;$("markInInput").removeAttribute("aria-invalid");paintRange();historyCommit();
  setStatus(`入点 ${fmtTC(markIn)}`, "ok");
};
$("btnMarkOut").onclick = async () => {
  if (busy || appMode !== "cut") return;
  const st = await refreshState();
  markOut = st?.time_pos ?? 0;$("markOutInput").removeAttribute("aria-invalid");paintRange();historyCommit();
  setStatus(`出点 ${fmtTC(markOut)}`, "ok");
};
$("btnAddSeg").onclick = async () => {
  if (busy || appMode !== "cut") return;
  if (document.querySelector('#cutRange [aria-invalid="true"]')) { setStatus("请先修正入点／出点时间", "warn"); return; }
  let a = markIn ?? 0;
  let b = markOut ?? (files[0]?.duration || 0);
  if (!validRange(a,b)) { setStatus("结束时间必须晚于开始时间，且在视频范围内", "warn");return; }
  if (b - a < 0.05) { setStatus("片段太短", "warn"); return; }
  const added={start:a,end:b};segments.push(added);
  segments.sort((x, y) => x.start - y.start);
  segSel = segments.indexOf(added);
  markIn = markOut = null;
  for(const id of ["markInInput","markOutInput"])$(id).removeAttribute("aria-invalid");
  renderSegments();
  render();
  setStatus(`已添加分段 ${fmtTC(a)} → ${fmtTC(b)}`, "ok");
};

$("btnSegWhole").onclick = () => {
  if (busy || appMode !== "cut") return;
  const d = previewDuration || files[0]?.duration || 0;
  if (d <= 0) { setStatus("先选择一个文件", "warn"); return; }
  segments = [{ start: 0, end: d }];
  segSel = 0;
  markIn = markOut = null;
  for(const id of ["markInInput","markOutInput"])$(id).removeAttribute("aria-invalid");
  renderSegments();
  render();
  setStatus(`整段 ${fmtTC(0)} → ${fmtTC(d)}`, "ok");
};

$("btnSegClear").onclick = () => {
  if (busy || appMode !== "cut") return;
  if (!segments.length) { setStatus("没有分段可清空"); return; }
  segments = [];
  segSel = -1;
  markIn = markOut = null;
  for(const id of ["markInInput","markOutInput"])$(id).removeAttribute("aria-invalid");
  renderSegments();
  render();
  setStatus("已清空分段");
};
