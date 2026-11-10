/* ================= 提示音 ================= */
let ac = null;
function beep(ok = true) {
  try {
    ac = ac || new (window.AudioContext || window.webkitAudioContext)();
    const t = ac.currentTime;
    (ok ? [880, 1320] : [440, 330]).forEach((f, i) => {
      const o = ac.createOscillator(), g = ac.createGain();
      o.type = "sine"; o.frequency.value = f;
      g.gain.setValueAtTime(0.0001, t + i*0.12);
      g.gain.exponentialRampToValueAtTime(0.15, t + i*0.12 + 0.02);
      g.gain.exponentialRampToValueAtTime(0.0001, t + i*0.12 + 0.1);
      o.connect(g).connect(ac.destination);
      o.start(t + i*0.12); o.stop(t + i*0.12 + 0.12);
    });
  } catch { /* ignore */ }
}

/* ================= 设置 ================= */
$("btnSettings").onclick = async () => {
  await openPreferences();
};

function setMode(m) {
  if (busy || (m === "copy" && $("mFast").disabled)) return;
  fastFallbackReason="";
  $("mode").value = m; paintMode();paintEncodingScheme();syncOutputName();
  return refreshPlan();
}
$("mFast").onclick = () => setMode("copy");
$("mEnc").onclick = () => setMode("encode");
$("mAuto").onclick = () => setMode("auto");
$("toneMap").onchange = () => refreshPlan();

$("qSize").onchange = () => {
  const v = $("qSize").value;
  if (!v) { $("tw").value = ""; $("th").value = ""; }
  else { const [w,h] = v.split("x"); $("tw").value = w; $("th").value = h; }
  refreshPlan();
};
$("qFps").onchange = () => { $("tfps").value = $("qFps").value || ""; refreshPlan(); };
$("qCodec").onchange = () => refreshPlan();

/* ---------- 播放速度 ---------- */
function currentSpeed() {
  const v = $("qSpeed").value;
  if (v === "custom") {
    const n = Number($("speedCustom").value);
    return isFinite(n) && n > 0 ? Math.min(100, Math.max(0.1, n)) : 1;
  }
  return Number(v) || 1;
}
$("qSpeed").onchange = () => {
  const custom = $("qSpeed").value === "custom";
  $("speedCustom").classList.toggle("hide", !custom);
  if (custom) $("speedCustom").focus();
  const s = currentSpeed();
  $("speedHint").style.display = Math.abs(s - 1) < 1e-9 ? "none" : "";
  if (Math.abs(s - 1) > 1e-9) {
    $("speedHint").textContent = `输出时长将变为原来的 ${(1 / s).toFixed(2)} 倍（需重新编码）`;
  }
  refreshPlan();
};
$("speedCustom").oninput = () => $("qSpeed").onchange();

/* ---------- 输出格式 ---------- */
/** 当前选择的输出扩展名 */
const outExt = () => ($("qFormat").value || "mp4").toLowerCase();

/** 把路径的扩展名换成当前格式 */
function withExt(p, ext = outExt()) {
  if (!p) return p;
  return /\.[^\\/.]+$/.test(p) ? p.replace(/\.[^\\/.]+$/, "." + ext) : `${p}.${ext}`;
}

$("qFormat").onchange = () => {
  syncOutputName();
  setStatus(`输出格式：${outExt().toUpperCase()}`);
  refreshPlan();
};
$("outName").oninput = () => {
  outputNameState.customName = !!$("outName").value.trim();
  syncOutputName();
};
$("outDir").oninput = () => {
  outputNameState.customDir = !!$("outDir").value.trim();
  syncOutputName();
};
$("btnPickOut").onclick = async () => {
  const ext = outExt();
  const p = await save({ defaultPath: outputPath || `merged.${ext}`, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
  if (p) {
    outputPath = withExt(p, ext);
    $("outDir").value = outputPath.replace(/[\\/][^\\/]*$/, "");
    $("outName").value = outputPath.split(/[\\/]/).pop().slice(0, -(ext.length + 1));
    outputNameState.customName = outputNameState.customDir = true;
    setStatus(`输出：${outputPath}`);
  }
};
$("btnOpenOut").onclick = () => { const d = effectiveOutputDir(); if (d) invoke("reveal_path", { path: d }).catch(() => {}); };
$("dlg").addEventListener("close", async () => {
  try { await invoke("set_ffmpeg_path", { path: $("ffmpegPath").value.trim() || null }); } catch { /* ignore */ }
  // previewAttach 内部会按当前界面状态（首页/弹窗）决定显示还是隐藏
  previewAttach();
});

function applyPreset(p) {
  curPreset = p.name;
  encodingScheme=p.encoding_profile || "custom";
  $("qCodec").value=p.codec||"";
  $("quality").value = p.quality ?? "";
  $("bitrate").value = p.bitrate_kbps ?? "";
  $("abitrate").value = p.audio_bitrate_kbps ?? "";
  $("tw").value = p.width ?? "";
  $("th").value = p.height ?? "";
  $("tfps").value = p.fps ?? "";
  $("toneMap").checked = !!p.tone_map && !$("toneMap").disabled;
  const size = p.width && p.height ? `${p.width}x${p.height}` : "";
  $("qSize").value = [...$("qSize").options].some(o => o.value === size) ? size : "";
  const fps = p.fps ? String(p.fps) : "";
  $("qFps").value = [...$("qFps").options].some(o => o.value === fps) ? fps : "";
  return setMode(p.mode || "auto");
}
function asPreset(name) {
  return { name,encoding_profile:encodingScheme,codec:$("qCodec").value||null, mode: $("mode").value, quality: numOrNull($("quality").value),
    bitrate_kbps: numOrNull($("bitrate").value), audio_bitrate_kbps: numOrNull($("abitrate").value),
    width: numOrNull($("tw").value), height: numOrNull($("th").value),
    fps: numOrNull($("tfps").value), tone_map: $("toneMap").checked, builtin: false };
}
/**
 * 重建预设下拉框。
 * @param {string} [selectName] 重建后选中的预设。传入时**只改选中项、不套用参数**——
 *   保存预设时参数本来就是当前值，再套用第一个预设会把用户刚调好的参数冲掉。
 *   不传时选中并套用第一个预设（启动、删除后用）。
 */
async function loadPresets(selectName) {
  presets = await invoke("list_presets");
  const el = $("preset");
  el.innerHTML = "";
  for (const p of presets) {
    const o = document.createElement("option");
    o.value = p.name;
    o.textContent = p.builtin ? p.name : `${p.name}（自定义）`;
    el.appendChild(o);
  }
  const keep = selectName && presets.find(p => p.name === selectName);
  if (keep) { el.value = keep.name; curPreset = keep.name; return; }
  if (presets[0]) { el.value = presets[0].name; await applyPreset(presets[0]); }
}
$("preset").onchange = () => { const p = presets.find(x => x.name === $("preset").value); if (p) applyPreset(p); };
$("btnPresetSave").onclick = async () => {
  const n = prompt("预设名：", curPreset || "我的预设");
  if (!n) return;
  try { await invoke("save_preset", { preset: asPreset(n) }); await loadPresets(n); setStatus(`预设已保存：${n}`, "ok"); }
  catch (e) { setStatus(`保存失败: ${e}`, "err"); }
};
$("btnPresetDel").onclick = async () => {
  const p = presets.find(x => x.name === $("preset").value);
  if (!p) return;
  if (p.builtin) { setStatus("内置预设不可删除", "warn"); return; }
  if (await projectDialog("删除这个预设？", `删除预设「${p.name}」？`,
    [{id:"cancel",label:"取消"},{id:"remove",label:"删除预设",primary:true}]) !== "remove") return;
  // 删掉的正是当前选中项，回落到第一个预设；等它的规划写完再提示，否则提示会被覆盖
  try { await invoke("delete_preset", { name: p.name }); await loadPresets(); setStatus(`已删除预设：${p.name}`, "ok"); }
  catch (e) { setStatus(`删除失败: ${e}`, "err"); }
};
