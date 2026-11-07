const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { open, save } = window.__TAURI__.dialog;
const isMac = /Mac/.test(navigator.platform);
const $ = (id) => document.getElementById(id);

const EMPTY_SLOTS = 15;
let files = [], sel = -1, busy = false, hwInfo = null, mediaImporting = 0;
let appInfo = {product:"OpenJoinCut",version:"",build:0,channel:""};
let presets = [], curPreset = "";
let currentPath = "", previewReady = false, previewDuration = 0, seekDragging = false;
/** 当前是否正在播放（卡片上的 ▶/❚❚ 用） */
let isPlaying = false;
let jobStart = 0, jobTotalDur = 0, outputPath = "";

/** 当前模式：'join' 拼接 | 'cut' 截取 */
let appMode = "join";
/** 截取模式的分段（相对当前文件）：[{start,end}] */
let segments = [];
let segSel = -1;
let markIn = null, markOut = null;

const fmtDur = (s) => {
  if (!isFinite(s) || s <= 0) return "00:00";
  const h = Math.floor(s/3600), m = Math.floor((s%3600)/60), sec = Math.floor(s%60);
  return h ? `${h}:${String(m).padStart(2,"0")}:${String(sec).padStart(2,"0")}` : `${String(m).padStart(2,"0")}:${String(sec).padStart(2,"0")}`;
};
const fmtTC = (s) => {
  if (!isFinite(s) || s < 0) s = 0;
  const h = Math.floor(s/3600), m = Math.floor((s%3600)/60), sec = s%60;
  return `${String(h).padStart(2,"0")}:${String(m).padStart(2,"0")}:${sec.toFixed(2).padStart(5,"0")}`;
};
const fmtSize = (b) => b > 1e9 ? (b/1e9).toFixed(2)+" GB" : b > 1e6 ? (b/1e6).toFixed(1)+" MB" : (b/1e3).toFixed(0)+" KB";
const numOrNull = (v) => { const n = Number(v); return v === "" || !isFinite(n) ? null : n; };
const setStatus = (m, c) => { $("status").textContent = m; $("status").style.color = c === "err" ? "var(--danger)" : c === "ok" ? "var(--ok)" : c === "warn" ? "var(--warn)" : ""; };
