/* ================= 快捷键 / 初始化 ================= */
/**
 * 与 Bandicut 对齐：
 *   Space      播放/暂停
 *   ← / →      上一个 / 下一个文件
 *   Shift+←/→  逐帧后退 / 前进（Bandicut 没有，剪辑时很需要，放这里不冲突）
 *   , / .      同上（备用）
 *   [ / ]      标记入点 / 出点
 *   Delete     从列表移除
 *   F2 / Ctrl+O 打开文件
 */
async function stepFrames(n) {
  if (!needPreview()) return;
  try { await invoke("preview_step", { frames: n }); await refreshState(); } catch { /* ignore */ }
}
document.addEventListener("keydown", (e) => {
  if (document.querySelector("dialog[open]") || projectWorking) return;
  const t = (e.target?.tagName || "").toLowerCase();
  if (t === "input" || t === "select" || t === "textarea") return;
  if (t === "button" && (e.code === "Space" || e.code === "Enter")) return;
  if (!isMac && e.ctrlKey) {
    const action=e.key.toLowerCase()==="s" ? ()=>runProjectAction(()=>saveProjectCore(null,e.altKey))
      : e.key.toLowerCase()==="o" && e.shiftKey ? ()=>openProject() : e.key.toLowerCase()==="n" ? ()=>newProject() : null;
    if (action) { e.preventDefault(); action(); return; }
  }
  if (isMac && e.metaKey) return;
  if (e.code === "Space") { e.preventDefault(); $("btnPlay").click(); }
  else if (["ArrowRight","ArrowLeft"].includes(e.code)) {
    e.preventDefault();const direction=e.code==="ArrowRight"?1:-1;
    if(e.altKey)skipSeconds(direction*(e.ctrlKey?10:5));
    else if(e.ctrlKey)skipKeyframe(direction).catch(error=>setStatus(String(error),"warn"));
    else if(e.shiftKey)stepFrames(direction);
    else $(direction>0?"navNext":"navPrev").click();
  }
  else if (e.key === ".") { e.preventDefault(); stepFrames(1); }
  else if (e.key === "," && !e.metaKey && !e.ctrlKey) { e.preventDefault(); stepFrames(-1); }
  else if ((e.code === "Delete" || (isMac && e.code === "Backspace")) && sel >= 0) { e.preventDefault(); removeAt(sel); }
  else if (e.code === "F2" || ((e.ctrlKey || e.metaKey) && e.code === "KeyO")) { e.preventDefault(); pickFiles(); }
  else if (e.code === "F4") { e.preventDefault(); $("btnClearAll").click(); }
  else if ((e.metaKey && e.code === "Comma") || e.code === "F5") { e.preventDefault(); $("btnSettings").click(); }
  else if ((e.metaKey || e.ctrlKey) && e.code === "Enter") { e.preventDefault(); $("btnStart").click(); }
  else if (e.key === "[") { e.preventDefault(); $("btnMarkIn").click(); }
  else if (e.key === "]") { e.preventDefault(); $("btnMarkOut").click(); }
});

listen("menu-action", ({payload}) => handleAppMenuAction(payload));
initIcons();
listen("tauri://drag-drop", (e) => {
  const paths=e.payload?.paths ?? [];
  if (paths.length===1 && /\.obcut$/i.test(paths[0])) openProject(paths[0]);
  else if (!projectWorking && !document.querySelector("dialog[open]")) addPaths(paths);
});
// Coalesce native surface updates to animation frames, retaining the final size.
// Debouncing until the drag stops leaves the mpv surface over the new divider.
let previewResizeFrame = 0, previewResizeRunning = false, previewResizeDirty = false;
function schedulePreviewResize() {
  previewResizeDirty = true;
  if (previewResizeFrame || previewResizeRunning) return;
  previewResizeFrame = requestAnimationFrame(async () => {
    previewResizeFrame = 0; previewResizeRunning = true; previewResizeDirty = false;
    try { await previewAttach(); }
    finally { previewResizeRunning = false; if (previewResizeDirty) schedulePreviewResize(); }
  });
}
new ResizeObserver(schedulePreviewResize).observe($("stage"));

(async () => {
  appInfo=await invoke("app_info");
  $("appVersion").textContent=`${appInfo.version} · ${isMac?"Mac":"Windows"}`;
  try {
    const hw = await invoke("hw_info");
    hwInfo = hw;
    if (!hw.tone_map_available) {
      $("toneMap").checked = false;
      $("toneMap").disabled = true;
      $("toneMap").closest("label").title = "当前 FFmpeg 缺少 zscale / tonemap 滤镜";
    }
    const el = $("hwBadge");
    el.textContent = hw.is_cpu ? "CPU" : String(hw.family || "GPU").toUpperCase();
    el.style.background = hw.is_cpu ? "#8a6d1f" : "#2f7d4f";
    if (hw.is_cpu) { $("gpuDecode").disabled = true; $("gpuDecode").closest("label").title = "本机没有可用的硬件编码器"; }
  } catch { $("hwBadge").textContent = "?"; }

  await loadPresets();
  await initializePreferences();
  render();
  renderSegments();
  await previewAttach();
  try { const a = await invoke("debug_autoload"); if (a && a.length) { switchMode("join"); await addPaths(a); } } catch { /* ignore */ }
  initializeProjects();
  await initializeRecovery();
  if(preferencesLoadError)setStatus(preferencesLoadError,"warn");
  await loadTransferRecovery();
  window.__obReady = true;
  setInterval(() => { if (!seekBusy && !seekDragging) refreshState(); }, 400);
})();
