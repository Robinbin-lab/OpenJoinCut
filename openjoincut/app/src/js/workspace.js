/* ================= 模式 ================= */
const MODE_TEXT = {
  transcode: { list:"转码列表", onboard:"转码", step2:"分别转换编码" },
  join:  { list: "拼接列表", onboard: "拼接", step2: "添加文件" },
  cut:   { list: "剪切素材", onboard: "截取", step2: "选择截取区段" },
  split: { list: "剪切素材", onboard: "分割", step2: "设置分割方式" },
};

function switchMode(m, {reflectTask=false}={}) {
  if (busy&&!reflectTask) return;
  // Cut and split share one source. Switching the method must not discard its edits.
  const changed = m !== appMode;
  const changingWorkspace = ["join","transcode"].includes(m) || ["join","transcode"].includes(appMode);
  if (!["join","transcode"].includes(m) && files.length > 1) {
    const chosen = files[Math.max(0, sel)] || files[0];
    files = [chosen]; sel = 0;
    loadPreview(chosen.path, chosen.duration);
  }
  appMode = m;
  if (changed && changingWorkspace) {
    segments = []; segSel = -1; markIn = markOut = null;
  }
  $("railHome").classList.remove("on");
  $("home").classList.add("hide");
  // 离开首页：预览窗口此时才允许显示（若 stage 尚未就绪，这里同时负责重新定位）
  previewAttach();
  const t = MODE_TEXT[m] || MODE_TEXT.join;
  $("railCut").classList.toggle("on", ["cut","split"].includes(m));
  $("railTranscode").classList.toggle("on",m==="transcode");
  document.body.classList.toggle("transcode-workspace",m==="transcode");
  $("railJoin").classList.toggle("on", m === "join");
  $("editMethod").classList.toggle("hide", !["cut","split"].includes(m));
  $("editCut").setAttribute("aria-pressed", String(m === "cut"));
  $("editSplit").setAttribute("aria-pressed", String(m === "split"));
  $("editMethodHint").textContent = m === "split"
    ? "按段数、时长或大小拆分，导出多个文件"
    : "选取需要的区间，导出一个视频";
  for (const id of ["btnAddSeg", "btnSegWhole", "btnSegClear"]) {
    $(id).classList.toggle("hide", m !== "cut");
  }
  // 分割模式下显示分割控制条，隐藏标记入/出点（那属于截取）
  $("splitbar").classList.toggle("hide", m !== "split");
  for (const id of ["btnMarkIn", "btnMarkOut"]) $(id).classList.toggle("hide", m !== "cut");
  $("listTitle").textContent = t.list;
  $("onboardMode").textContent = t.onboard;
  $("onboardStep2").textContent = t.step2;
  render(); renderSegments(); refreshPlan();
}
async function requestMode(m) {
  if(busy||projectWorking||mediaImporting||document.querySelector("dialog[open]"))return;
  if(m!==appMode&&(["cut","split"].includes(m)!==["cut","split"].includes(appMode))&&(files.length>1||segments.length)){
    const answer=await projectDialog("切换编辑模式？",["join","transcode"].includes(m)?"此模式会使用完整素材，当前截取区间可通过撤销恢复。":"剪切只保留当前选中的一个素材。切换后可通过撤销恢复原素材列表。",[{id:"cancel",label:"取消"},{id:"switch",label:"切换模式",primary:true}]);
    if(answer!=="switch")return;
  }
  switchMode(m);historyCommit();
}
function enterEditMode() {
  // New editing sessions start with cut; returning to an existing split keeps its method.
  requestMode(["join","transcode"].includes(appMode) ? "cut" : appMode);
}
function goHome() {
  if (busy) return;
  $("railHome").classList.add("on");
  $("home").classList.remove("hide");
  $("railCut").classList.remove("on");
  $("railJoin").classList.remove("on");
  $("railTranscode").classList.remove("on");
  render();
  // 回首页：原生预览窗口必须先藏起来，否则它压住模式卡片、吃掉点击
  syncPreviewVisible();
}
$("modeJoin").onclick = () => requestMode("join");
$("modeCut").onclick = enterEditMode;
$("editCut").onclick = () => requestMode("cut");
$("editSplit").onclick = () => requestMode("split");
$("railHome").onclick = goHome;
$("railCut").onclick = enterEditMode;
$("railJoin").onclick = () => requestMode("join");
$("railTranscode").onclick = $("modeTranscode").onclick = () => requestMode("transcode");

/* ---------- 分割控制条 ---------- */
function splitUnitBy() {
  const v = $("splitBy").value;
  return v === "duration" ? "秒" : v === "size" ? "MB" : "段";
}
function splitValueNum() {
  const n = Number($("splitValue").value);
  if (!isFinite(n) || n <= 0) return 1;
  // 大小按 MB 输入，转成字节
  return $("splitBy").value === "size" ? Math.round(n * 1024 * 1024) : n;
}
$("splitBy").onchange = () => {
  const v = $("splitBy").value;
  $("splitUnit").textContent = splitUnitBy();
  // 切换方式时给个合理默认值
  if (v === "count") { $("splitValue").value = "2"; $("splitValue").step = "1"; }
  else if (v === "duration") { $("splitValue").value = "10"; $("splitValue").step = "1"; }
  else { $("splitValue").value = "50"; $("splitValue").step = "1"; }
  refreshSplitPreview();
};
$("splitValue").oninput = () => refreshSplitPreview();

let splitParts = [];
async function refreshSplitPreview() {
  if (appMode !== "split" || !files.length) { splitParts = []; $("splitInfo").textContent = "—"; return; }
  try {
    const parts = await invoke("preview_split", {
      file: files[0].path,
      by: $("splitBy").value,
      value: splitValueNum(),
      ext: outExt(),
    });
    splitParts = parts;
    const total = parts.reduce((a, p) => a + (p.end - p.start), 0);
    $("splitInfo").textContent = parts.length
      ? `共 ${parts.length} 个文件 · 总计 ${fmtTC(total)} · 首个 ${parts[0].name}`
      : "无法分割（时长太短）";
  } catch (e) {
    $("splitInfo").textContent = `预览失败: ${e}`;
  }
}

/* ================= 列表 ================= */
function render() {
  if (deferCardDragRender()) return;
  syncOutputName();
  if(appMode==="transcode")paintBatchWorkspace();
  const atHome = !$("home").classList.contains("hide");
  $("listpane").inert = atHome; document.querySelector(".previewpane").inert = atHome;
  $("paneDivider").inert = atHome;
  $("railHome").setAttribute("aria-pressed", String(atHome));
  const previewFile = files.find(f => f.path === currentPath);
  if (previewFile) {
    $("curName").textContent = `文件 ${files.indexOf(previewFile)+1} - ${previewFile.name}`;
    $("curName").title = previewFile.path;
  }

  $("railHome").classList.toggle("on", atHome);
  for (const [id,active] of [["railCut",["cut","split"].includes(appMode)],["railJoin",appMode === "join"],["railTranscode",appMode === "transcode"]]) {
    $(id).classList.toggle("on", !atHome && active);
    $(id).setAttribute("aria-pressed", String(!atHome && active));
  }
  for (const id of ["editCut", "editSplit"]) $(id).disabled = busy || mediaImporting > 0;
  $("btnOpen").lastChild.textContent=!["join","transcode"].includes(appMode)&&files.length?" 更换视频":" 打开视频";
  $("btnAddMore").classList.toggle("hide", !["join","transcode"].includes(appMode) || !files.length || atHome);
  $("movePrev").disabled = busy || appMode !== "join" || sel <= 0;
  $("moveNext").disabled = busy || appMode !== "join" || sel < 0 || sel >= files.length - 1;
  for (const id of ["movePrev", "moveNext"]) $(id).classList.toggle("hide", appMode !== "join");
  $("btnSelAll").disabled = $("btnClearAll").disabled = busy || !files.length;
  for (const id of ["btnFrameBack","btnFrameNext","btnSnap","btnPlay","btnStop","btnFirst","btnLast","segPlay","segStop","btnMute"]) $(id).disabled = busy || !files.length;

  $("segPrev").disabled=$("segNext").disabled=busy||files.length<2;
  if (!files.length) {
    $("curName").textContent = "未选择文件"; $("segName").textContent = "";
    previewDuration = 0; isPlaying = false;currentPath="";
    $("timecode").textContent=$("segTime").textContent="00:00:00.00 / 00:00:00.00";
    $("seekHead").style.left = "0%";
    $("seekSegs").replaceChildren();
    splitParts = []; $("splitInfo").textContent = "—";
      setStatus("请添加视频");
  }
  const grid = $("grid");
  const total = files.reduce((a,f) => a + (f.duration||0), 0);
  $("listTitle").textContent = `${MODE_TEXT[appMode]?.list || "拼接列表"}${files.length ? ` (${files.length})` : ""}`;
  $("listTotal").textContent = files.length ? appMode==="transcode"?`分别输出 ${files.length} 个视频`:`总长度 ${fmtDur(total)}` : "";
  $("btnStart").disabled = busy || mediaImporting > 0 || files.length === 0 || (appMode === "cut" && segments.length===0);
  $("btnStart").hidden = busy;
  $("btnCancel").hidden = !busy;
  $("onboard").style.display = files.length ? "none" : "";

  grid.innerHTML = "";
  files.forEach((f, i) => {
    const el = document.createElement("div");
    el.className = "card" + (i === sel ? " sel" : "");
    el.draggable = false;
    el.classList.toggle("reorderable", appMode === "join" && !busy);
    el.dataset.i = String(i);
    el.tabIndex = 0;
    el.setAttribute("role", "group");
    el.setAttribute("aria-label", `${i+1}. ${f.path.split(/[\\/]/).pop()}${i === sel ? "，已选中" : ""}`);
    el.title = f.path + (appMode === "join" ? "\n拖动调整顺序 · Option + 左右方向键移动" : "");

    el.innerHTML = `
      <div class="thumb" ${f.thumb ? `style="background-image:url('${f.thumb}')"` : ""}>${f.thumb ? "" : iconSvg("film")}</div>
      <div class="num">${i+1}</div>
      <div class="bar">
        <button type="button" class="ply" data-ply="${i}" title="播放/暂停" aria-label="播放或暂停文件 ${i+1}">${iconSvg(i === sel && isPlaying ? "pause" : "play")}</button>
        <span class="dur">${fmtDur(f.duration)}</span>
        ${busy ? "" : `<button class="del" data-del="${i}" title="移除" aria-label="移除文件 ${i+1}">${iconSvg("trash")}</button>`}
      </div>`;
    const caption = document.createElement("div"); caption.className = "card-name";
    caption.textContent = f.path.split(/[\\/]/).pop(); el.append(caption);
    el.onkeydown = ev => {
      if (ev.target !== el) return;
      if (ev.altKey && ["ArrowLeft","ArrowRight"].includes(ev.key) && appMode === "join") {
        ev.preventDefault(); ev.stopPropagation();
        const target=i+(ev.key === "ArrowLeft" ? -1 : 1);
        if (target>=0 && target<files.length && reorderFile(i,target)) $("grid").querySelector(`[data-i="${target}"]`)?.focus();
      } else if (["Enter"," "].includes(ev.key)) { ev.preventDefault(); ev.stopPropagation(); el.click(); }
    };
    el.onclick = (ev) => {
      if (ev.target.closest("[data-del], [data-ply]")) return;
      sel = i; render(); loadPreview(f.path, f.duration);
    };
    if(appMode==="transcode"){
      const meta=document.createElement("div");meta.className="batch-card-meta";meta.textContent=`${f.video.codec.toUpperCase()} · ${f.video.width}×${f.video.height}`;
      const status=document.createElement("span");status.className="batch-card-status";status.dataset.batchIndex=i;status.textContent=batchStatus(batchJobs.find(j=>j.index===i)?.status||"pending");el.append(meta,status);
    }
    grid.appendChild(el);
  });

  const need = ["join","transcode"].includes(appMode) ? Math.max(EMPTY_SLOTS - files.length, 3) : files.length ? 0 : 1;
  for (let k = 0; k < need; k++) {
    const s = document.createElement(k === 0 ? "button" : "div");
    if (k === 0) s.type = "button";
    s.className = "slot" + (k === 0 ? " add" : "");
    s.textContent = k === 0 ? "＋" : "";
    if (k === 0) { s.title = isMac ? "打开文件 (⌘O)" : "打开文件 (Ctrl+O)"; s.setAttribute("aria-label", "添加视频"); s.onclick = pickFiles; }
    grid.appendChild(s);
  }

  grid.querySelectorAll("[data-del]").forEach((b) => {
    b.onclick = (ev) => { ev.stopPropagation(); requestRemoveAt(Number(b.dataset.del)); };
  });
  grid.querySelectorAll("[data-ply]").forEach((b) => {
    b.onclick = async (ev) => {
      ev.stopPropagation();
      const i = Number(b.dataset.ply);
      if (files[i] && files[i].path !== currentPath) { sel = i; render(); await loadPreview(files[i].path, files[i].duration); }
      $("btnPlay").click();
    };
  });
  paintPicture();paintSourceAudio();paintRange();queueMicrotask(historyCommit);
  // 文件增删/时长变化 → 分段进度条要跟着重画
  renderSeekSegments();


}

async function requestRemoveAt(i) {
  const target = files[i];
  if (!target) return false;
  return runProjectAction(async () => {
    const choice = await projectDialog("移除这个素材？",
      `将「${target.path.split(/[\\/]/).pop()}」从当前工程的素材列表中移除。原始视频文件不会被删除。`,
      [{id:"cancel",label:"取消"},{id:"remove",label:"移除素材",primary:true}]);
    if (choice !== "remove") return false;
    const index = files.indexOf(target);
    if (index < 0) return false;
    removeAt(index);
    return true;
  });
}

// Internal mutation; user-facing controls must go through requestRemoveAt.
function removeAt(i) {
  if (busy) return;
  if (i < 0 || i >= files.length) return;
  const wasCur = files[i].path === currentPath;
  files.splice(i, 1);
  if (i < sel) sel--;
  if (sel >= files.length) sel = files.length - 1;
  if (wasCur) {
    currentPath = "";
    segments = []; markIn = markOut = null; renderSegments();
    if (files.length) { const j = Math.max(0, sel); loadPreview(files[j].path, files[j].duration); }
    else {
      previewReady = false;
      invoke("preview_detach").catch(()=>{});
      $("onboard").style.display = "";
      $("timecode").textContent = "00:00:00.00 / 00:00:00.00";
      $("segTime").textContent = "00:00:00.00 / 00:00:00.00";
      $("segName").textContent = "";
    }
  }
  render(); refreshPlan();
}

async function loadThumb(f) {
  if (f.thumb) return;
  try {
    const t = Math.min(Math.max((f.duration||0) * 0.1, 0.5), 30);
    f.thumb = await invoke("thumbnail", { path: f.path, time: t, width: 320 });
    render();
  } catch { /* ignore */ }
}

/* ================= 添加 ================= */
async function pickFiles() {
  if (projectWorking) return;
  const p = await open({ multiple: ["join","transcode"].includes(appMode), filters: [{ name: "视频", extensions: ["mp4","mov","mkv","avi","webm","flv","ts","m4v","wmv"] }] });
  if (p) await addPaths(Array.isArray(p) ? p : [p]);
}
async function addPaths(paths) {
  if (!paths?.length || busy || projectWorking) return;
  // 在首页点 ＋ / 拖入文件：用户的意图就是开始工作，直接离开首页进入当前模式。
  // 只收起首页、不重置模式状态（回首页再点 ＋ 时，已有的文件/分段不能丢）。
  if (!$("home").classList.contains("hide")) {
    $("home").classList.add("hide");
    previewAttach();
  }
  if (!["join","transcode"].includes(appMode)) {
    paths = [paths[0]];

  }
  const known = new Set(files.map(f => f.path));
  // A repeated source in a join is an independent clip with its own options.
  const fresh = ["join","transcode"].includes(appMode) ? paths : paths.filter(p => !known.has(p));
  if (!fresh.length) return;
  mediaImporting++; updateProjectState();
  setStatus(`正在读取 ${fresh.length} 个文件…`);
  try {
    const probed = await invoke("probe_files", { paths: fresh });
    if(!["join","transcode"].includes(appMode)&&files.length){await invoke("preview_detach");previewReady=false;currentPath="";files=[];sel=-1;segments=[];markIn=markOut=null;renderSegments();}
    files.push(...probed);
    setStatus(`已添加 ${probed.length} 个文件`, "ok");
    render();
    probed.forEach(loadThumb);
    if (sel < 0 && files.length) { sel = 0; render(); }
    if (!currentPath && files.length) loadPreview(files[0].path, files[0].duration);
    refreshPlan();
  } catch (e) { setStatus(`添加失败: ${e}`, "err"); }
  finally { mediaImporting--; render(); updateProjectState(); }
}

function moveSelected(delta) {
  if (busy || appMode !== "join" || sel < 0) return;
  const to = sel + delta;
  if (to < 0 || to >= files.length) return;
  reorderFile(sel, to);
}
$("movePrev").onclick = () => moveSelected(-1);
$("moveNext").onclick = () => moveSelected(1);
$("btnFrameBack").onclick = () => stepFrames(-1);
$("btnFrameNext").onclick = () => stepFrames(1);
