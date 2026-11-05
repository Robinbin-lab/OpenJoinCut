// The ratio is between the two content panes, excluding the rail and divider.
const PANE_RATIO_KEY = "openjoincut.paneRatio";
const DEFAULT_PANE_RATIO = 0.4;
let paneRatio = DEFAULT_PANE_RATIO, paneDrag = null;
try {
  const saved = Number(localStorage.getItem(PANE_RATIO_KEY));
  if (Number.isFinite(saved) && saved >= 0.2 && saved <= 0.8) paneRatio = saved;
} catch { /* A blocked preference store must not prevent resizing. */ }

function paneMetrics() {
  const width = document.querySelector(".body").clientWidth - document.querySelector(".rail").offsetWidth - $("paneDivider").offsetWidth;
  // Keep controls usable at the minimum window size without discarding the saved preference.
  return { width, min: Math.min(300 / width, 0.4), max: Math.max(1 - 380 / width, 0.4) };
}
function applyPaneRatio() {
  const {width, min, max} = paneMetrics();
  if (width <= 0) return;
  const actual = Math.max(min, Math.min(max, paneRatio));
  $("listpane").style.width = `${width * actual}px`;
  $("paneDivider").setAttribute("aria-valuemin", Math.ceil(min * 100));
  $("paneDivider").setAttribute("aria-valuemax", Math.floor(max * 100));
  $("paneDivider").setAttribute("aria-valuenow", Math.round(actual * 100));
  $("paneDivider").setAttribute("aria-valuetext", `文件区 ${Math.round(actual * 100)}%，画面区 ${100 - Math.round(actual * 100)}%`);
}
function setPaneRatio(value, persist = false) {
  paneRatio = Math.max(0.2, Math.min(0.8, value));
  applyPaneRatio();
  if (persist) { try { localStorage.setItem(PANE_RATIO_KEY, String(paneRatio)); } catch {} }
}
function endPaneDrag(cancel = false) {
  if (!paneDrag) return;
  const {pointerId, ratio} = paneDrag;
  paneDrag = null;
  document.body.classList.remove("resizing-panes");
  if ($("paneDivider").hasPointerCapture(pointerId)) $("paneDivider").releasePointerCapture(pointerId);
  setPaneRatio(cancel ? ratio : paneRatio, true);
}
$("paneDivider").addEventListener("pointerdown", e => {
  if (e.button !== 0 || busy || paneDrag) return;
  e.preventDefault();
  const {width} = paneMetrics();
  paneDrag = {pointerId:e.pointerId, x:e.clientX, width, start:$("listpane").getBoundingClientRect().width / width, ratio:paneRatio};
  $("paneDivider").setPointerCapture(e.pointerId);
  $("paneDivider").focus();
  document.body.classList.add("resizing-panes");
});
$("paneDivider").addEventListener("pointermove", e => {
  if (!paneDrag || e.pointerId !== paneDrag.pointerId) return;
  const {min,max} = paneMetrics();
  setPaneRatio(Math.max(min, Math.min(max, paneDrag.start + (e.clientX - paneDrag.x) / paneDrag.width)));
});
$("paneDivider").addEventListener("pointerup", () => endPaneDrag());
$("paneDivider").addEventListener("pointercancel", () => endPaneDrag(true));
$("paneDivider").addEventListener("lostpointercapture", () => endPaneDrag());
$("paneDivider").addEventListener("dblclick", () => setPaneRatio(DEFAULT_PANE_RATIO, true));
$("paneDivider").addEventListener("keydown", e => {
  if (!["ArrowLeft","ArrowRight","Home","Enter","Escape"].includes(e.key)) return;
  e.preventDefault(); e.stopPropagation();
  if (e.key === "Escape") { endPaneDrag(true); return; }
  if (e.key === "Home" || e.key === "Enter") setPaneRatio(DEFAULT_PANE_RATIO, true);
  else {
    const {width,min,max} = paneMetrics();
    const current = $("listpane").getBoundingClientRect().width / width;
    setPaneRatio(Math.max(min, Math.min(max, current + (e.key === "ArrowRight" ? 1 : -1) * (e.shiftKey ? 0.1 : 0.02))), true);
  }
});
new ResizeObserver(applyPaneRatio).observe(document.querySelector(".body"));
applyPaneRatio();
