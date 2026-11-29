/* Parser-only sample inspection; stale results must not select or repair new inputs. */
let bframeKey = "", bframeReports = [], bframeRequest = null, bframeVersion = 0;
let bframeDefaultApplied = false;
const timingReasons = {
  codec:"暂不支持检测此编码，目前支持 H.264",platform:"当前平台暂不支持检测",
  short_sample:"视频过短，无法检测",picture_order:"画面顺序异常，暂时无法修复",
  clock:"时间轴异常，暂时无法修复",audio:"音轨时间轴异常，暂时无法修复",
  duration:"音视频时长差异过大，暂时无法修复",
  flattened_pts:"时间轴异常，可无损修复",sample_clear:"开头抽查未发现时间轴异常",
};
async function refreshBframes() {
  const paths = files.map(f => f.path);
  const sources=files.map(sourceOptions);
  const key = JSON.stringify([appMode, paths,sources.map(s=>s.audio_stream)]);
  if (key !== bframeKey) {
    bframeKey = key; bframeVersion++; bframeReports = []; bframeRequest = null;
    bframeDefaultApplied = false;
    $("repairBframes").checked = false;
  }
  $("bframeDetails").classList.toggle("hide", appMode !== "join" || !paths.length);
  $("bframePanel").classList.toggle("hide", appMode !== "join" || !paths.length);
  if (appMode !== "join" || !paths.length) return;
  const version = bframeVersion;
  $("repairBframes").disabled = true;
  $("bframeStatus").textContent = "正在检测时间轴…";
  $("bframeHint").textContent = "正在检查视频时间轴。";
  if (!bframeRequest) bframeRequest = invoke("inspect_bframes", {paths,sources});
  const request = bframeRequest;
  try {
    const reports = await request;
    if (version !== bframeVersion) return;
    bframeReports = reports;
  } catch (error) {
    if (version !== bframeVersion) return;
    bframeReports = paths.map(path => ({path, status:"error", reason:String(error)}));
  } finally {
    if (version === bframeVersion) { bframeRequest = null; paintBframes(null); }
  }
}
function paintBframes(plan) {
  const repairable = bframeReports.filter(r => r.status === "repairable").length;
  const unknown = bframeReports.filter(r => r.status === "unsupported" || r.status === "error").length;
  const unsafe = bframeReports.some(r => r.anomaly && r.status !== "repairable");
  const enabled = repairable > 0 && !unsafe;
  $("repairBframes").disabled = !enabled;
  if (!enabled) $("repairBframes").checked = false;
  else if (!bframeDefaultApplied) {
    // Apply the detected default once per input set. Subsequent planning and
    // reopening the dialog must preserve an explicit user opt-out.
    $("repairBframes").checked = true;
    bframeDefaultApplied = true;$("bframeDetails").open=true;
  }
  $("repairPolicy").disabled=!enabled||!$("repairBframes").checked;
  $("bframePanel").dataset.state = repairable ? "repairable" : unknown ? "unsupported" : "clear";
  $("bframeStatus").textContent = timingSummary(bframeReports);
  $("bframeCompact").textContent=$("bframeStatus").textContent;
  if((repairable || unsafe) && !bframeDefaultApplied)$("bframeDetails").open=true;
  const encoding = !!plan && plan.strategy !== "copy-concat";
  $("bframePanel").dataset.encoding = String(encoding && repairable > 0);
  let hint=unsafe?"部分视频暂时无法修复，请查看检测详情。"
    :repairable?$("repairBframes").checked
      ?encoding?"先修复时间轴，再按当前设置转码。":"无损修复，无需重新编码。"
      :"已关闭时间轴修复，异常时间戳将保留。"
    :unknown?"各文件的检测结果见详情。":"无需修复。";
  if(enabled&&$("repairBframes").checked){
    if($("repairPolicy").value==="audio")hint+=" 必要时对音频转码。";
    if($("repairPolicy").value==="full")hint+=" 必要时对视频和音频转码。";
  }
  $("bframeHint").textContent = hint;
  $("bframeFiles").replaceChildren();
  for (const r of bframeReports) {
    const li = document.createElement("li");
    li.textContent = `${r.path.split(/[\\/]/).pop()}：${r.status === "error" ? `检测失败（${r.reason}）` : timingReasons[r.reason] || "暂不支持检测"}`
      + (r.sampled_frames ? `；抽检 ${r.sampled_frames} 帧，含 ${r.b_frames} 个 B 帧` : "");
    if (r.head_boundary) li.textContent += "；包含片头编辑边界";
    $("bframeFiles").append(li);
  }
}
$("repairBframes").onchange = () => { paintBframes(exportPlan); refreshPlan(); };
$("repairPolicy").onchange=()=>{paintBframes(exportPlan);refreshPlan();};
