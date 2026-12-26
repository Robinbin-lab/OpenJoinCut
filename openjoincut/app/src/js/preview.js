/* ================= 预览 ================= */
/**
 * 原生预览窗口（mpv 的子 HWND）永远盖在网页内容之上、并且**吃掉自己范围内的鼠标事件**。
 * 所以任何会盖住 #stage 的网页内容（首页、模态弹窗）出现时，必须把它整个隐藏，否则：
 *   - 首页的「拼接」卡片被它压住，点击落在它上面，完全没反应；
 *   - 加载视频后画面会叠在首页/弹窗上。
 * 这里是**唯一**的显示开关：首页可见 或 弹窗打开 → 隐藏，否则显示。
 * 其他地方一律调用 syncPreviewVisible()，不要再直接 invoke("preview_set_visible")。
 */
function previewShouldShow() {
  if (document.querySelector("dialog[open]")) return false;                       // 模态弹窗盖在上面
  if (!$("home").classList.contains("hide")) return false; // 首页盖在上面
  return !!currentPath;
}
async function syncPreviewVisible() {
  try { await invoke("preview_set_visible", { visible: previewShouldShow() }); } catch { /* ignore */ }
}
function stageRect() { const r = $("stage").getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; }
async function previewAttach() {
  const { x, y, w, h } = stageRect();
  if (w < 8 || h < 8) return;
  try { await invoke("preview_attach", { x, y, w, h }); previewReady = true; clearPreviewIssue(); }
  catch (e) { previewReady = false; showPreviewIssue(e); }
  // 创建/重定位后窗口默认是显示的：按当前界面状态立刻纠正
  await syncPreviewVisible();
}
function syncCutPlayback(){
  if(!["cut","split"].includes(appMode))return;
  const disabled=busy||mediaImporting>0||!previewReady||!currentPath||currentPath!==files[0]?.path||!previewDuration;
  for(const id of ["btnPlay","btnStop","btnFirst","btnLast","btnFrameBack","btnFrameNext","btnMarkIn","btnMarkOut"]){
    if($(id).disabled!==disabled)$(id).disabled=disabled;
  }
}
async function loadPreview(path, duration) {
  if (!path) return;
  if (!previewReady) await previewAttach();
  const f = files[sel]?.path===path ? files[sel] : files.find(x => x.path === path);
  $("curName").textContent = f ? `文件 ${files.indexOf(f)+1} - ${f.name}` : path;
  $("curName").title = path;
  $("segName").textContent = f ? f.name : "";
  if (currentPath === path) { await applyPreviewSource(f); return; }
  try {
    await invoke("preview_load", { path });
    clearPreviewIssue();
    currentPath = path;
    previewDuration=0;syncCutPlayback();
    await syncPreviewVisible();
    $("onboard").style.display = "none";
    for (let i = 0; i < 30; i++) { await refreshState(); if (previewDuration > 0) break; await new Promise(r => setTimeout(r, 100)); }
    await applyPreviewSource(f);
  } catch (e) { showPreviewIssue(e); }
}

function totalDuration() { if(appMode==="transcode")return files[Math.max(0,sel)]?.duration||0;return files.reduce((a, f) => a + (f.duration || 0), 0); }
function fileOffset(index) { if(appMode==="transcode")return 0;let a = 0; for (let i = 0; i < index && i < files.length; i++) a += files[i].duration || 0; return a; }
function currentIndex() { return files[sel]?.path===currentPath ? sel : files.findIndex(f => f.path === currentPath); }
function globalToLocal(t) {
  if(appMode==="transcode")return {index:Math.max(0,sel),local:t};
  let acc = 0;
  for (let i = 0; i < files.length; i++) {
    const d = files[i].duration || 0;
    if (t < acc + d - 1e-6) return { index: i, local: Math.max(0, t - acc) };
    acc += d;
  }
  const i = Math.max(0, files.length - 1);
  return { index: i, local: files[i]?.duration || 0 };
}

// Gaps are visual only: every pixel in a gap maps to the same splice time.
let timelineParts = [], timelinePosition = 0;
function renderSeekSegments() {
  const box = $("seekSegs"), markers = $("seekMarkers");
  const total = totalDuration(), width = $("seek").getBoundingClientRect().width;
  box.replaceChildren(); markers.replaceChildren(); timelineParts = [];
  if (!files.length || total <= 0) { paintSeekHead(0, 0); return; }
  if(appMode==="cut")rangeViewStart=Math.max(0,Math.min(total-total/rangeZoom,rangeViewStart));
  const gap = appMode!=="transcode" && files.length > 1 ? Math.min(3, width / (files.length * 6)) : 0;
  const available = Math.max(0, width - gap * ((appMode==="transcode"?0:files.length - 1)));
  let left = 0, start = 0;
  (appMode==="transcode"?[files[Math.max(0,sel)]]:files).filter(Boolean).forEach((f, index) => {
    const zoomed=appMode==="cut" && rangeZoom>1;
    const duration = zoomed ? total/rangeZoom : f.duration || 0, size = zoomed ? available : available * duration / total;
    if(zoomed)start=rangeViewStart;
    const part = {index, start, duration, left, width:size, right:left + size};
    timelineParts.push(part);
    const el = document.createElement("i");
    el.style.left = `${left}px`; el.style.width = `${size}px`;
    box.appendChild(el);
    if (index > 0) {
      const marker = document.createElement("button");
      marker.type = "button"; marker.className = "seek-marker";
      marker.style.left = `${left - gap / 2}px`;
      marker.title = `文件 ${index + 1} · ${f.name} · ${fmtTC(start)}`;
      marker.setAttribute("aria-label", `跳到文件 ${index + 1} 开头，${fmtTC(start)}`);
      marker.onclick = () => { if (!busy) seekGlobal(fileOffset(index), true); };
      markers.appendChild(marker);
    }
    left += size + gap; start += duration;
  });
  paintSeekHead(timelinePosition, total);paintRangeHandles();
}
function timelineXAt(time) {
  if (!timelineParts.length) return 0;
  if(appMode==="transcode")return Math.max(0,Math.min(timelineParts[0].width,time/Math.max(0.001,totalDuration())*timelineParts[0].width));
  if(appMode==="cut" && timelineParts.length===1){const p=timelineParts[0];return Math.max(0,Math.min(p.width,(time-p.start)/p.duration*p.width));}
  const {index,local} = globalToLocal(time);
  const part = timelineParts[index];
  if (index > 0 && local < 1e-6) return (timelineParts[index - 1].right + part.left) / 2;
  return part.left + (part.duration > 0 ? Math.min(1, local / part.duration) * part.width : 0);
}
function paintSeekHead(pos, total) {
  timelinePosition = Math.max(0, Math.min(total, pos));
  $("seekHead").classList.toggle("hide",appMode==="cut"&&rangeZoom>1&&(pos<rangeViewStart||pos>rangeViewStart+total/rangeZoom));
  $("seekHead").style.left = `${timelineXAt(timelinePosition)}px`;
  const cur = currentIndex();
  timelineParts.forEach((part, index) => {
    const el = $("seekSegs").children[index];
    el.classList.toggle("cur", appMode==="transcode" || index === cur);
    el.style.setProperty("--played", `${part.duration > 0 ? Math.max(0, Math.min(1, (timelinePosition - part.start) / part.duration)) * 100 : 0}%`);
  });
  $("seek").setAttribute("aria-valuemax", total);
  $("seek").setAttribute("aria-valuenow", timelinePosition);
  $("seek").setAttribute("aria-valuetext", `${fmtTC(timelinePosition)} / ${fmtTC(total)}`);
  $("seek").setAttribute("aria-disabled", total <= 0);
}
function seekTimeAt(clientX) {
  const r = $("seek").getBoundingClientRect();
  const x = Math.max(0, Math.min(r.width, clientX - r.left));
  for (const part of timelineParts) {
    if (x < part.left) return part.start;
    if (x <= part.right && part.width > 0) return part.start + (x - part.left) / part.width * part.duration;
  }
  return totalDuration();
}
function showSeekTip(clientX) {
  const time = seekTimeAt(clientX), {index,local} = globalToLocal(time);
  $("seekTip").textContent = appMode==="cut"?editTime(time):`${fmtTC(time)} · 文件 ${index + 1} · ${fmtTC(local)}`;
  $("seekTip").classList.toggle("hide", !files.length);
  const x = clientX - $("seek").getBoundingClientRect().left;
  $("seekTip").style.left = `${12 + Math.max(0, Math.min($("seek").clientWidth - $("seekTip").offsetWidth, x - $("seekTip").offsetWidth / 2))}px`;
}
new ResizeObserver(renderSeekSegments).observe($("seek"));

async function refreshState() {
  if (!previewReady || !currentPath || !files.length) return;
  try {
    const st = await invoke("preview_state");
    if (!st.attached) return;
    previewDuration = st.duration || 0;
    syncCutPlayback();
    const total = totalDuration();
    const idx = currentIndex();
    const globalPos = fileOffset(idx < 0 ? 0 : idx) + (st.time_pos || 0);

    if (!seekDragging) paintSeekHead(globalPos, total);
    $("timecode").textContent = `${fmtTC(globalPos)} / ${fmtTC(total)}`;
    $("segTime").textContent = `${fmtTC(st.time_pos)} / ${fmtTC(previewDuration)}`;
    setIcon($("btnPlay"), st.paused ? "play" : "pause");
    if (isPlaying === !!st.paused) { isPlaying = !st.paused; render(); }
    return st;
  } catch { /* ignore */ }
}

// Serialize cross-file loads; keep only the latest queued drag position.
let globalSeekRunning = false, globalSeekPending = null;
async function seekGlobal(t, exact) {
  if (!files.length) return;
  globalSeekPending = {time:t, exact};
  if (globalSeekRunning) return;
  globalSeekRunning = true;
  try {
    while (globalSeekPending && files.length) {
      const job = globalSeekPending; globalSeekPending = null;
      const {index,local} = globalToLocal(Math.max(0, Math.min(totalDuration(), job.time)));
      const file = files[index];
      if (!file) continue;
      const changed=sel!==index || file.path!==currentPath;
      sel=index;
      if (changed) { render(); await loadPreview(file.path, file.duration); }
      if (globalSeekPending || !files.includes(file) || currentPath !== file.path) continue;
      if (sel !== index) { sel = index; render(); }
      await requestSeek(local, job.exact);
    }
  } finally { globalSeekRunning = false; }
}

let seekBusy = false, seekPending = null;
async function requestSeek(sec, exact) {
  seekPending = { sec, exact };
  if (seekBusy) return;
  seekBusy = true;
  try { while (seekPending) { const j = seekPending; seekPending = null; await invoke("preview_seek", { seconds: j.sec, exact: j.exact }); } }
  catch { /* ignore */ } finally { seekBusy = false; refreshState(); }
}

/** 预览相关按钮在没有文件时给出可读提示，而不是把后端的「预览未初始化」抛给用户 */
function needPreview() {
  if (currentPath) return true;
  setStatus(files.length?"预览尚未就绪":"先添加视频文件", "warn");
  return false;
}
$("btnPlay").onclick = async () => { if (!needPreview()) return; try { await invoke("preview_toggle_pause"); await refreshState(); } catch (e) { setStatus(`播放失败: ${e}`, "err"); } };
$("btnStop").onclick = async () => { if(!needPreview())return;try { await invoke("preview_stop"); await refreshState(); } catch(e) {setStatus(`停止失败：${e}`,"warn");} };
$("btnFirst").onclick = () => seekGlobal(0, true);
$("btnLast").onclick = () => seekGlobal(Math.max(0, totalDuration() - 0.05), true);

// A captured pointer can scrub across every clip and commits an exact seek on release.
let seekPointer = null;
$("seek").addEventListener("pointerdown", e => {
  if (e.target.closest(".range-handle") || !files.length || busy || e.button !== 0 || seekPointer !== null) return;
  e.preventDefault(); $("seek").focus();
  seekPointer = e.pointerId; seekDragging = true;
  $("seek").setPointerCapture(e.pointerId);
  const t = seekTimeAt(e.clientX);
  paintSeekHead(t, totalDuration()); showSeekTip(e.clientX);
  seekGlobal(t, false);
});
$("seek").addEventListener("pointermove", e => {
  if (!files.length) return;
  showSeekTip(e.clientX);
  if (!seekDragging || e.pointerId !== seekPointer) return;
  const t = seekTimeAt(e.clientX);
  paintSeekHead(t, totalDuration());
  $("timecode").textContent = `${fmtTC(t)} / ${fmtTC(totalDuration())}`;
  seekGlobal(t, false);
});
function endSeekDrag(e) {
  if (e.pointerId !== seekPointer) return;
  const t = e.type === "pointerup" ? seekTimeAt(e.clientX) : timelinePosition;
  seekPointer = null; seekDragging = false;
  if ($("seek").hasPointerCapture(e.pointerId)) $("seek").releasePointerCapture(e.pointerId);
  $("seekTip").classList.add("hide");
  seekGlobal(t, true);
}
for (const event of ["pointerup", "pointercancel", "lostpointercapture"]) $("seek").addEventListener(event, endSeekDrag);
$("seek").addEventListener("pointerleave", () => { if (!seekDragging) $("seekTip").classList.add("hide"); });
$("seek").addEventListener("keydown", e => {
  if (!["ArrowLeft","ArrowRight","Home","End"].includes(e.key)) return;
  e.preventDefault(); e.stopPropagation();
  if (!files.length || busy) return;
  const t = e.key === "Home" ? 0 : e.key === "End" ? Math.max(0,totalDuration() - 0.05) : timelinePosition + (e.key === "ArrowRight" ? 1 : -1) * (e.shiftKey ? 5 : 1);
  seekGlobal(t, true);
});

let lastVol = 100;
/** 音量条：点/拖都行，宽度即音量 */
function paintVolume(v) {
  $("volfill").style.width = `${Math.max(0, Math.min(100, v))}%`;
  setIcon($("btnMute"), v <= 0 ? "muted" : "volume");
}
async function setVolumeFromEvent(e) {
  const r = $("volbar").getBoundingClientRect();
  const v = Math.round(Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * 100);
  if (v > 0) lastVol = v;
  paintVolume(v);
  try { await invoke("preview_set_volume", { volume: v }); } catch { /* ignore */ }
}
$("volbar").addEventListener("pointerdown", (e) => { $("volbar").setPointerCapture(e.pointerId); $("volbar").__drag = true; setVolumeFromEvent(e); });
$("volbar").addEventListener("pointermove", (e) => { if ($("volbar").__drag) setVolumeFromEvent(e); });
$("volbar").addEventListener("pointerup", (e) => { $("volbar").__drag = false; setVolumeFromEvent(e); });
$("btnMute").onclick = async () => {
  const cur = parseFloat($("volfill").style.width) || 0;
  const n = cur > 0 ? 0 : (lastVol || 100);
  paintVolume(n);
  try { await invoke("preview_set_volume", { volume: n }); } catch { /* ignore */ }
};
$("navPrev").onclick = () => { if (files.length) { sel = (sel-1+files.length)%files.length; render(); loadPreview(files[sel].path, files[sel].duration); } };
$("navNext").onclick = () => { if (files.length) { sel = (sel+1)%files.length; render(); loadPreview(files[sel].path, files[sel].duration); } };
$("segPrev").onclick = () => $("navPrev").click();
$("segNext").onclick = () => $("navNext").click();
$("btnSelAll").onclick = () => { if (files.length) { sel = 0; render(); loadPreview(files[0].path, files[0].duration); } };
$("btnClearAll").onclick = () => runProjectAction(async () => {
  if (!files.length) return;
  const choice = await projectDialog("移除全部素材？",
    `将当前工程中的 ${files.length} 个素材及截取区间从列表中移除。原始视频文件不会被删除。`,
    [{id:"cancel",label:"取消"},{id:"remove",label:"移除全部",primary:true}]);
  if (choice !== "remove") return false;
  files.length = 0; sel = -1; currentPath = ""; segments = []; segSel = -1; markIn = markOut = null;
  previewReady = false;
  invoke("preview_detach").catch(() => {});
  $("onboard").style.display = "";
  $("timecode").textContent = "00:00:00.00 / 00:00:00.00";
  $("segTime").textContent = "00:00:00.00 / 00:00:00.00";
  render(); renderSegments(); refreshPlan();
  return true;
});
$("btnSnap").onclick = async () => {
  if (!currentPath) { setStatus("先选一个文件再截图", "warn"); return; }
  if (busy) return;
  try {
    const st = await invoke("preview_state");
    const t = st?.time_pos ?? 0;
    setStatus(`正在截图 ${fmtTC(t)}…`);
    const res = await invoke("capture_frame", {
      req: { file: currentPath, time: t, output: null, width: null, quality: 95, picture:effectivePicture(files[currentIndex()]) },
    });
    setStatus(`已保存截图 ${res.output.split(/[\\/]/).pop()} · ${fmtSize(res.bytes)}`, "ok");
    if ($("afterBeep").checked) beep(true);
    invoke("reveal_path", { path: res.output }).catch(() => {});
  } catch (e) {
    setStatus(`截图失败: ${e}`, "err");
  }
};
$("btnOpen").onclick = pickFiles;
$("btnAddMore").onclick = pickFiles;
$("tbFolder").onclick = () => {
  const path=effectiveOutputDir() || appPreferences?.export.output.folder;
  if(path)invoke("reveal_path",{path}).catch(e=>setStatus(String(e),"warn"));
};

function showPreviewIssue(error){
 $("previewIssueDetails").textContent=String(error);$("previewIssue").classList.remove("hide");
 setStatus("无法预览，请点击“重试预览”。","warn");
}
function clearPreviewIssue(){ $("previewIssue").classList.add("hide");$("previewIssueDetails").textContent=""; }
$("previewRetry").onclick=async()=>{
 if(busy)return;$("previewRetry").disabled=true;
 try{await previewAttach();if(previewReady&&sel>=0){const f=files[sel];currentPath="";await loadPreview(f.path,f.duration);}}
 finally{$("previewRetry").disabled=false;}
};
