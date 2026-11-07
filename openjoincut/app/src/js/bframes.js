/* Parser-only sample inspection; stale results must not select or repair new inputs. */
let bframeKey = "", bframeReports = [], bframeRequest = null, bframeVersion = 0;
let bframeDefaultApplied = false;
const timingReasons = {
  codec: "暂不支持判断：首版仅覆盖 H.264", platform: "当前平台暂不支持检测",
  short_sample: "样本不足，暂不支持判断", picture_order: "发现异常，但画面顺序超出安全修复范围",
  clock: "发现异常，但帧率或时间轴超出安全修复范围", audio: "发现异常，但音轨超出安全修复范围",
  duration: "发现异常，但音视频时长差超过安全修复范围",
  flattened_pts: "显示时间戳异常，可尝试无损修复；导出时校验全片", sample_clear: "抽检未发现已支持的异常",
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
  $("bframePanel").classList.toggle("hide", appMode !== "join" || !paths.length);
  if (appMode !== "join" || !paths.length) return;
  const version = bframeVersion;
  $("repairBframes").disabled = true;
  $("bframeStatus").textContent = "正在检测…";
  $("bframeHint").textContent = "正在检查 B 帧显示顺序与时间戳，不会改动源文件。";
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
    bframeDefaultApplied = true;
  }
  $("bframePanel").dataset.state = repairable ? "repairable" : unknown ? "unsupported" : "clear";
  $("bframeStatus").textContent = repairable ? `${repairable} 个可尝试无损修复${unknown ? ` · ${unknown} 个未能确认` : ""}`
    : unknown ? `${unknown} 个暂不支持判断或检测失败` : "抽检未发现此类异常";
  const encoding = !!plan && plan.strategy !== "copy-concat";
  $("bframePanel").dataset.encoding = String(encoding && repairable > 0);
  let hint = unsafe ? "部分素材已发现异常，但超出安全修复范围。请移除这些素材后再修复其余文件；本版不提供未经验证的转码修复。"
    : repairable ? $("repairBframes").checked
      ? encoding ? "时间戳修复本身无需重编码；当前输出设置或素材规格需要重新编码，将先修复再按所选模式处理，耗时与画质可能变化。"
        : "尝试无损修复：重建显示时间戳，保留视频与音频压缩数据，无需重新编码。导出前校验整条音频时间轴；若有不连续或超出范围，将说明原因并停止。"
      : "可勾选进行无损修复，无需重新编码。未勾选将保留原始时间戳关系，卡顿可能仍然存在。"
    : unknown ? "未能确认的文件不等于正常；本版仅修复已验证的 H.264 异常。"
    : "B 帧是正常的编码方式。当前抽检未发现已支持的时间戳异常，无需勾选修复。";
  if (repairable && !$("repairBframes").checked && encoding) hint += " 当前输出需要重新编码；仅转码不保证修复异常画面顺序。";
  $("bframeHint").textContent = hint;
  $("bframeFiles").replaceChildren();
  for (const r of bframeReports) {
    const li = document.createElement("li");
    li.textContent = `${r.path.split(/[\\/]/).pop()}：${r.status === "error" ? `检测失败（${r.reason}）` : timingReasons[r.reason] || "暂不支持判断"}`
      + (r.sampled_frames ? `；抽检 ${r.sampled_frames} 帧，含 ${r.b_frames} 个 B 帧` : "");
    $("bframeFiles").append(li);
  }
}
$("repairBframes").onchange = () => { paintBframes(exportPlan); refreshPlan(); };
