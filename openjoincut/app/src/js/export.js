let pendingOutputSave=null, pendingAudioRetry=null;
/* ================= 规划 ================= */
let exportPlan = null, planGeneration = 0, planPending = false;
let jobPhase = "settings", jobPercent = 0, jobTimer = null, jobCancelling = false;
let jobStageKey="";
const jobStages={apple_preview:"正在检查 Mac 快速预览…",preflight:"正在准备…",timeline_check:"正在检查时间轴…",audio_check:"正在检查原音轨…",chapter_repair:"正在修复章节信息…",
  lossless_compatibility:"正在修复时间轴…",video_order:"正在修复画面顺序…",
  audio_encode:"正在转码音频…",video_encode:"正在转码视频…",segment:"正在处理片段…",
  joining:"正在合并…",finalize:"正在保存视频…"};
const strategyLabel = s => ({"smart-cut":"精确高速截取", "copy-concat":"高速模式", "hybrid":"混合处理", "encode-concat":"编码模式"}[s] || "分析中");
const videoDescription = (plan, encoder = plan.encoder) => `${encoder} · ${plan.width}×${plan.height} · ${plan.fps.toFixed(3)}fps · ${plan.pix_fmt}`;
function paintMode() {
  const m = $("mode").value;
  $("exactFastPanel").classList.toggle("hide",appMode==="join");
  $("exactFast").disabled=busy || m!=="auto";
  $("mFast").classList.toggle("on", m === "copy");
  $("mEnc").classList.toggle("on", m === "encode");
  $("mAuto").classList.toggle("on", m === "auto" || m === "hybrid");
  for (const [id, selected] of [["mFast",m === "copy"],["mEnc",m === "encode"],["mAuto",m === "auto" || m === "hybrid"]]) $(id).setAttribute("aria-pressed", String(selected));
}
function targetReq() {
  const w = numOrNull($("tw").value), h = numOrNull($("th").value), f = numOrNull($("tfps").value);
  const codec = effectiveCodec() || null;
  const base_index=baselinePath?files.findIndex(f=>f.path===baselinePath):null;
  if (w === null && h === null && f === null && !codec && base_index===null) return null;
  return { width: w, height: h, fps: f, codec,base_index:base_index>=0?base_index:null };
}
async function refreshPlan() {
  if(appMode==="transcode"){paintBatchWorkspace();return null;}
  if (busy) return exportPlan;
  rebuildBaseline();paintEncodingScheme();
  $("schemeError").classList.add("hide");
  const generation = ++planGeneration;
  exportPlan = null;
  planPending = true;
  $("dlgOk").disabled = true;
  $("mFast").disabled = true;
  $("mFast").classList.remove("available");
  $("fastState").textContent = files.length ? "分析中…" : "请先选择视频";
  $("smartState").textContent = files.length ? "分析中…" : "等待分析";
  const timing = refreshBframes();
  if (!files.length) {
    $("vidInfo").textContent = $("audInfo").textContent = "—";
    $("modeHint").textContent = "选择视频后将自动分析高速模式的可用性";
    planPending = false;
    return null;
  }
  try {
    await timing;
    if (generation !== planGeneration || busy) return null;
    const plan = await invoke("plan_preview", {
      paths: files.map(f => f.path), sources:files.map(sourceOptions), mode: $("mode").value, target: targetReq(),
      operation: appMode, picture, speed: currentSpeed(), toneMap: appMode === "join" && $("toneMap").checked,
      ext: outExt(), hw: activeHardware(),encodingProfile:activeEncodingProfile(),
      repairBframes:$("repairBframes").checked,repairPolicy:$("repairPolicy").value,
    });
    if (generation !== planGeneration || busy) return null;
    if (!plan.fast_available && $("mode").value === "copy") {fastFallbackReason=plan.fast_reason || "素材或输出设置不兼容";$("mode").value = "auto";}
    if(plan.fast_available)fastFallbackReason="";
    if(wantsExactFast()){plan.strategy="smart-cut";plan.smart_strategy="smart-cut";}
    exportPlan = plan;
    paintBframes(plan);
    paintMode();
    $("mFast").disabled = !plan.fast_available;
    $("mFast").classList.toggle("available", plan.fast_available);
    $("mFast").title = plan.fast_reason || "可直接拷贝视频和音频，无需重新编码";
    $("fastState").textContent = plan.fast_available ? "可用 · 无损拷贝" : "不可用";
    $("smartState").textContent = plan.audio_compatibility ? "使用视频高速 / 音频兼容" : `使用${strategyLabel(plan.smart_strategy)}`;
    const m = $("mode").value;
    const precise = appMode !== "join";
    let hint = m === "copy"
      ? (precise ? "高速拷贝：起点吸附到前一关键帧，结束点可能保留参考帧；精确边界请用编码模式。" : "高速拷贝：视频与音频保持原始质量，无需重新编码。")
      : m === "encode" ? "编码模式：全部重新编码，应用输出参数并保留精确切点。"
      : `智能模式 → ${strategyLabel(plan.strategy)}。` + (precise ? "为保留精确切点，截取与分割使用编码模式。" : plan.strategy === "hybrid" ? "仅处理不一致的素材，其余素材直接拷贝。" : plan.strategy === "copy-concat" ? "规格一致，直接无损拷贝。" : "按输出设置重新编码。");
    if(wantsExactFast())hint="精确高速：先验证素材，首尾 GOP 编码、中间 GOP 原样拷贝。未通过验证时自动使用帧精确编码。";
    if(plan.audio_compatibility)hint="智能兼容：视频优先原样保留；已允许在需要时编码音轨。最终处理方式会在结果页说明。";
    if(plan.playback_reason)hint=plan.playback_reason;
    else if (!plan.fast_available) hint += ` 高速不可用：${plan.fast_reason}`;
    $("modeHint").textContent = hint;
    plan.files.forEach((pf, i) => { if (files[i]) files[i].action = pf.action; });
    $("vidInfo").textContent = videoDescription(plan, wantsExactFast() ? "H.264 · 中间拷贝 / 边界 libx264（待验证）" : plan.encoder);
    $("audInfo").textContent = plan.audio;
    $("encodingSummary").title=pictureLabel();
    const compatibleAllowed=appMode==="join"&&$("repairBframes").checked&&$("repairPolicy").value!=="lossless";
    $("encodingSummary").textContent = plan.audio_compatibility ? "视频原样保留 · 音频按需兼容" : plan.strategy === "copy-concat" ? compatibleAllowed ? "优先无损 · 已允许兼容编码" : "原样拷贝 · 无需重编码" : `${plan.width}×${plan.height} · ${plan.fps.toFixed(2)} fps · ${currentSpeed()}×`;

    $("quality").disabled = plan.strategy === "copy-concat"&&!(compatibleAllowed&&$("repairPolicy").value==="full");
    $("abitrate").disabled = plan.strategy === "copy-concat"&&!compatibleAllowed;
    $("toneMap").disabled = !hwInfo?.tone_map_available || appMode !== "join";
    paintEncodingScheme();paintProcessingPlan(plan);
    if (appMode === "split") await refreshSplitPreview();
    if (generation !== planGeneration) return null;
    setStatus(`${strategyLabel(plan.strategy)} · ${files.length} 个素材 · ${plan.width}×${plan.height}@${plan.fps.toFixed(2)}fps`);
    return plan;
  } catch (e) {
    if (generation === planGeneration) {
      $("fastState").textContent = "分析失败";
      $("smartState").textContent = "分析失败";
      $("modeHint").textContent = `无法分析视频：${e}`;
      $("schemeError").textContent=String(e);$("schemeError").classList.remove("hide");
      $("processingSummary").textContent="请调整设置后再开始";
      setStatus(`无法开始导出：${e}`, "err");
    }
    return null;
  } finally {
    if (generation === planGeneration) {
      planPending = false;
      $("dlgOk").disabled = !exportPlan || (appMode === "cut" && !cutExportRanges().length);
    }
  }
}

function showExportSettings() {
  if (busy) return;
  if (jobPhase === "done" && !outputNameState.customName) syncOutputName(true);
  jobPhase = "settings";
  $("dialogTitle").textContent = `${MODE_TEXT[appMode]?.onboard || "视频"} · 输出设置`;
  $("settingsStep").classList.add("current"); $("progressStep").classList.remove("current");
  $("exportSettings").scrollTop = 0;

  $("exportSettings").classList.remove("hide");
  $("settingsFoot").classList.remove("hide");
  $("exportProgress").classList.add("hide");
  $("jobFoot").classList.add("hide");
  $("dlgClose").title = "关闭"; $("dlgClose").setAttribute("aria-label", "关闭");
}
async function openExportDialog() {
  const ranges = appMode === "cut" ? cutExportRanges() : [];
  $("cutSummary").classList.toggle("hide", !ranges.length);
  if (ranges.length) {
    const selection = ranges.length === 1
      ? editTime(ranges[0].start) + " → " + editTime(ranges[0].end)
      : ranges.length + " 个片段，按时间顺序合为一个视频";
    $("cutSummary").textContent = "截取  " + selection + "。精确截取请选编码模式。";
  }
  if(appMode==="transcode")return openBatchDialog();
  if (busy) return;
  showExportSettings();
  $("dlg").showModal();
  const planning = refreshPlan();
  await syncPreviewVisible();
  return planning;
}

/* ================= 开始 ================= */
$("btnStart").onclick = async () => {
  if (!files.length) return;
  if (appMode === "cut" && !cutExportRanges().length) { setStatus("请先确认截取选区", "warn"); return; }
  await openExportDialog();
};

let exportStarting=false;
async function runExportRequest(retry=null){
  if(exportStarting)return;
  exportStarting=true;
  try{await startExport(retry);}catch(error){setStatus(`无法开始导出：${error}`,"err");}
  finally{exportStarting=false;}
}
$("dlgOk").onclick=()=>runExportRequest();
$("jobAudioRetry").onclick=()=>{
  if(!busy && jobPhase==="error" && pendingAudioRetry)return runExportRequest(pendingAudioRetry);
};
async function startExport(retry=null) {
  if (busy || planPending || !files.length) return;
  // Compatibility retry is bound to the failed job. The backend re-probes the inputs.
  const plan = retry ? {...retry.plan, strategy:"copy-concat", audio_compatibility:true} : await refreshPlan();
  if (!plan || busy || planPending || !$("dlg").open || (appMode === "cut" && !cutExportRanges().length)) return;
  const out = retry?.request.output ?? outputPath.trim();
  if (!out) { setStatus("请先在设置里指定输出文件", "warn"); return; }
  const configuration=projectFingerprint();
  if(!retry && !await confirmExportWarnings(out))return;
  if(configuration!==projectFingerprint() || !$("dlg").open || busy)return;
  fastFallbackReason="";

  busy = true;
  jobStart = performance.now();
  jobTotalDur = (appMode === "cut" ? cutExportRanges().reduce((n, s) => n + s.end - s.start, 0) : files.reduce((n, f) => n + f.duration, 0)) / currentSpeed();
  beginJobDialog(plan, out);
  if(retry)$("jobAudio").textContent="AAC · 必要时兼容转码";
  render();
  setStatus("开始处理…");

  let mergeRequest=null;
  try {
    let res;
    if (appMode === "split") {
      const f = files[0];
      jobTotalDur = (f.duration || 0) / currentSpeed();
      res = await invoke("split_file", { req: {execution:projectClone(executionSettings),
        file: f.path, source:sourceOptions(f), exact_fast:wantsExactFast(),
        by: $("splitBy").value,
        value: splitValueNum(),
        ext: outExt(), output: out,
        hw: activeHardware(),encoding_profile:activeEncodingProfile(),
        quality: numOrNull($("quality").value), bitrate_kbps: numOrNull($("bitrate").value),
        audio_bitrate_kbps: numOrNull($("abitrate").value), threads: numOrNull($("threads").value),
        mode: $("mode").value, force_encode: plan.strategy !== "copy-concat",
        speed: currentSpeed(), picture,
        target: targetReq(),
      }});
    } else if (appMode === "cut") {
      const f = files[0];
      const items = cutExportRanges().map(s => ({ file: f.path, start: s.start, end: s.end }));
      jobTotalDur = items.reduce((a, it) => a + (it.end - it.start), 0) / currentSpeed();
      res = await invoke("render_timeline", { req: {execution:projectClone(executionSettings),
        items, source:sourceOptions(f), exact_fast:wantsExactFast(), output: out, hw: activeHardware(),encoding_profile:activeEncodingProfile(),
        quality: numOrNull($("quality").value), bitrate_kbps: numOrNull($("bitrate").value),
        audio_bitrate_kbps: numOrNull($("abitrate").value), threads: numOrNull($("threads").value),
        // 高速模式 = 关键帧对齐拷贝（快，但边界会吸附）；编码模式 = 帧精确（慢）
        snap: true, mode: $("mode").value, force_encode: plan.strategy !== "copy-concat",
        speed: currentSpeed(), picture, target: targetReq(),
      }});
    } else {
      jobTotalDur = files.reduce((a, f) => a + (f.duration||0), 0) / currentSpeed();
      mergeRequest = retry ? {...retry.request, retry_audio_compatibility:true} : projectClone({execution:projectClone(executionSettings),
        repair_bframes: $("repairBframes").checked,
        repair_policy: $("repairPolicy").value,
        paths: files.map(f => f.path), sources:files.map(sourceOptions), output: out, mode: $("mode").value,
        quality: numOrNull($("quality").value), bitrate_kbps: numOrNull($("bitrate").value),
        audio_bitrate_kbps: numOrNull($("abitrate").value),
        gpu_decode: $("gpuDecode").checked, tone_map: $("toneMap").checked,
        hw: activeHardware(),encoding_profile:activeEncodingProfile(), threads: numOrNull($("threads").value),
        speed: currentSpeed(), picture, target: targetReq(),
      });
      res = await invoke("start_merge", { req: mergeRequest });
    }

    if (res.cancelled) {
      setStatus("已取消", "warn");
      finishJobDialog("cancelled", "任务已取消。已写入的部分文件可能仍在输出文件夹中，可检查后重新导出。");
    }
    else {
      if (appMode === "split") {
        setStatus(`完成 · 已生成 ${res.part_count} 个文件 · ${(res.elapsed_ms/1000).toFixed(2)}s · ${fmtSize(res.output_bytes)}`, "ok");
      } else if (res.snapped?.length) {
        // 高速模式（码流拷贝）只能从关键帧开始，引擎把起点往前挪了——必须告诉用户，
        // 否则输出比选的区间长，用户会以为是 bug
        const maxShift = Math.max(...res.snapped.map(s => Math.abs(s.from - s.to)));
        const first = res.snapped[0];
        setStatus(
          `完成 · ${(res.elapsed_ms/1000).toFixed(2)}s · ${fmtSize(res.output_bytes)} · ` +
          `高速模式：${res.snapped.length} 段起点吸附到关键帧（如 ${fmtTC(first.from)} → ${fmtTC(first.to)}，最大提前 ${maxShift.toFixed(2)}s），需要精确切点请用编码模式`,
          "warn",
        );
      } else {
        setStatus(`完成 · ${(res.elapsed_ms/1000).toFixed(2)}s · ${fmtSize(res.output_bytes)}`, "ok");
      }
      const reports=res.exact_cuts||(res.exact_cut?[res.exact_cut]:[]);
      if(reports.length){
        const copied=reports.reduce((n,r)=>n+r.copied_frames,0),encoded=reports.reduce((n,r)=>n+r.encoded_frames,0),fallback=reports.filter(r=>r.fallback_reason);
        const method=copied?`精确高速 · 复制 ${copied} 帧，边界编码 ${encoded} 帧${fallback.length?` · ${fallback.length} 段完整编码`:""}`:"帧精确编码";
        $("jobMode").textContent=method;
        const actualEncoder=copied ? `H.264 · 中间拷贝${encoded ? " / 边界 libx264" : ""}${fallback.length ? ` / 完整编码 ${plan.encoder}` : ""}` : plan.encoder;
        $("jobVideo").textContent=videoDescription(plan,actualEncoder);
        setStatus(`${$("status").textContent} · ${method}${fallback.length?`；${[...new Set(fallback.map(r=>r.fallback_reason))].join('；')}`:""}`,"ok");
      }
      finishJobDialog("done", $("status").textContent, res);decorateTransferResult();
      if ($("afterBeep").checked) beep(true);
      // 分割的返回是 outputs 数组，合并/截取是单个 output
      const revealTarget = res.output || res.outputs?.[0];
      if ($("afterOpen").checked && revealTarget) {
        try { await invoke("reveal_path", { path: revealTarget }); } catch { /* ignore */ }
      }
    }
  } catch (e) {
    if(!retry && mergeRequest && parseMergeAudioCompatibility(e))pendingAudioRetry={request:mergeRequest,plan};
    setStatus(userFacingError(e,"导出失败，请查看错误详情。"), "err");
    finishJobDialog("error", `导出失败：${e}`);decorateTransferResult();
    if ($("afterBeep").checked) beep(false);
  } finally { busy = false; render(); }
};

$("dlgCancel").onclick = () => $("dlg").close("cancel");
$("dlgClose").onclick = () => busy ? cancelExport() : $("dlg").close();
$("jobClose").onclick = () => busy ? cancelExport() : $("dlg").close();
$("jobBack").onclick = () => { showExportSettings(); refreshPlan(); };
$("btnCancel").onclick = cancelExport;
$("dlg").addEventListener("cancel", e => { if (busy) { e.preventDefault(); cancelExport(); } });
$("dlg").querySelector("form").addEventListener("submit", e => e.preventDefault());
async function cancelExport() {
  if(appMode==="transcode")return closeBatch();
  if (!busy || jobCancelling) return;
  jobCancelling = true;
  $("jobClose").disabled = true;
  $("jobClose").textContent = "取消中…";
  $("jobStage").textContent = "正在停止处理…";
  try { await invoke("cancel_merge"); setStatus("正在停止…", "warn"); }
  catch (e) {
    jobCancelling = false; $("jobClose").disabled = false; $("jobClose").textContent = "取消";
    $("jobMessage").textContent = `取消失败：${e}`;
  }
}
function beginJobDialog(plan, out) {
  pendingOutputSave=null;pendingAudioRetry=null;$("jobSaveRetry").classList.add("hide");$("jobAudioRetry").classList.add("hide");
  activeTransferProgress=null;transferForCurrent=false;
  jobPhase = "running"; jobPercent = 0; jobCancelling = false;jobStageKey="";
  $("dialogTitle").textContent = "处理进度";
  $("settingsStep").classList.remove("current"); $("progressStep").classList.add("current");
  $("exportProgress").dataset.phase = "running";
  setIcon($("jobIcon"), "running");

  $("exportSettings").classList.add("hide"); $("settingsFoot").classList.add("hide");
  $("exportProgress").classList.remove("hide"); $("jobFoot").classList.remove("hide");
  $("jobTitle").textContent = "正在处理视频";
  $("jobMode").textContent = ($("mode").value === "auto" ? "智能 → " : "") + (plan.audio_compatibility?"视频高速 / 音频兼容":strategyLabel(plan.strategy));
  $("jobTask").textContent = `${{join:"视频拼接",cut:"视频截取",split:"视频分割"}[appMode]} · ${files.length} 个素材` + (appMode === "cut" ? ` · ${cutExportRanges().length} 个片段` : appMode === "split" ? ` · ${splitParts.length} 个输出文件` : "") + ` · ${currentSpeed()}×`;
  $("jobVideo").textContent = $("vidInfo").textContent;
  if(activeEncodingProfile()==="balanced-hevc")$("jobTask").textContent+=" · 均衡 H.265 硬件";
  $("jobAudio").textContent = $("audInfo").textContent;
  if (appMode === "join" && $("repairBframes").checked) $("jobTask").textContent += " · 修复 B 帧时间戳";
  $("jobOutput").textContent = out.split(/[\\/]/).pop(); $("jobOutput").title = out;
  const folder = out.replace(/[\\/][^\\/]*$/, "");
  const sourceFolder = files[0]?.path.replace(/[\\/][^\\/]*$/, "");
  $("jobFolder").textContent = folder === sourceFolder ? "源文件夹" : folder;
  $("jobFolder").title = folder;
  $("jobMeter").className = "job-meter";
  $("jobMessage").textContent = ""; $("jobFiles").replaceChildren(); $("jobTechnical").classList.add("hide"); $("jobTechnical").open=false;
  $("jobBack").classList.add("hide");
  $("jobClose").disabled = false; $("jobClose").textContent = "取消";
  $("dlgClose").title = "取消当前任务"; $("dlgClose").setAttribute("aria-label", "取消当前任务");
  $("exportProgress").scrollTop = 0;
  updateJobProgress(0);
  clearInterval(jobTimer);
  jobTimer = setInterval(() => updateJobProgress(jobPercent), 400);
}
function updateJobProgress(value) {
  if (jobPhase !== "running") return;
  if(activeTransferProgress){paintTransferProgress(activeTransferProgress);return;}
  jobPercent = Math.max(jobPercent, Math.min(99, Math.max(0, Number(value) || 0)));
  const elapsed = (performance.now() - jobStart) / 1000;
  const remaining = elapsed >= 2 && jobPercent > 0 ? elapsed * (100 - jobPercent) / jobPercent : null;
  const speed = elapsed >= 2 ? jobTotalDur * jobPercent / 100 / elapsed : 0;
  $("jobMeter").firstElementChild.style.width = `${jobPercent}%`;
  $("jobMeter").setAttribute("aria-valuenow", jobPercent);
  $("jobPercent").textContent = `${jobPercent}%`;
  if (!jobCancelling) $("jobStage").textContent = jobStages[jobStageKey] || (Number(value) >= 100 ? "正在保存视频…" : jobPercent ? "正在处理视频…" : "正在准备…");
  $("jobElapsed").textContent = fmtDur(elapsed);
  $("jobRemaining").textContent = remaining === null || ["preflight","timeline_check","audio_check","joining","finalize","apple_preview"].includes(jobStageKey) ? "计算中…" : fmtDur(remaining);
  $("jobRate").textContent = speed ? `${speed.toFixed(2)}×` : "—";
}
function finishJobDialog(phase, message, res = null) {
  clearInterval(jobTimer); jobTimer = null; jobPhase = phase;
  if(phase==="done")pendingOutputSave=null;else pendingOutputSave=parseOutputPending(message)||pendingOutputSave;
  $("jobSaveRetry").classList.toggle("hide",!["error","cancelled"].includes(phase)||!pendingOutputSave||appMode==="split");
  $("jobAudioRetry").classList.toggle("hide",phase!=="error"||!pendingAudioRetry||!!pendingOutputSave);
  if(res?.output){$("jobOutput").textContent=res.output.split(/[\\/]/).pop();$("jobOutput").title=res.output;}
  $("exportProgress").dataset.phase = phase;
  setIcon($("jobIcon"), {done:"success",error:"error",cancelled:"cancelled"}[phase]);
  $("dialogTitle").textContent = "处理结果";
  $("jobTitle").textContent = {done:"已完成",cancelled:"已停止",error:"处理失败"}[phase];
  $("jobStage").textContent = phase === "done" ? `已生成 ${res.outputs?.length || 1} 个文件 · ${fmtSize(res.output_bytes)}` : phase === "cancelled" ? "任务已停止" : "请检查原因后重试";
  const d = res?.diagnostics;
  const warnings=[...(d?.operation?.warnings||[]),...(d?.parts||[]).flatMap(p=>p.warnings||[])];
  const originalMessage=message;
  message=phase==="done"?[...new Set(warnings.map(warningText))].join("\n")
    :phase==="error"?userFacingError(message,"导出失败，原因见错误详情。")
    :pendingOutputSave?"保存已停止，成片已保留，可重试保存。":"已停止。重新导出将从头处理当前文件。";
  if(phase==="done"&&d?.output_cleanup)message+="\n成片已保存，临时文件清理失败。";
  if(phase==="done"&&(d?.audio_encoded||d?.audio_encoded_files)&&!d.video_encoded){
    $("jobMode").textContent="视频拷贝 / 音频转码";
    $("jobAudio").textContent=`AAC · 2Ch · 48 KHz · ${Number($("abitrate").value)||192} Kbps`;
  }
  $("jobTechnical").classList.remove("hide");$("jobTechnical").open=false;
  $("jobTechnicalRaw").textContent=JSON.stringify({message:originalMessage,failure:parseInputFailure(originalMessage)||parseOutputPending(originalMessage)||parseMergeAudioCompatibility(originalMessage),diagnostics:d},null,2);
  $("jobMessage").textContent = message;
  $("jobMessage").style.color = phase === "error" ? "#f0a7a7" : "";
  const seconds = res?.elapsed_ms ? res.elapsed_ms / 1000 : (performance.now() - jobStart) / 1000;
  $("jobElapsed").textContent = `${seconds.toFixed(2)} 秒`;
  if (phase === "done") $("jobRate").textContent = seconds ? `${(jobTotalDur / seconds).toFixed(2)}×` : "—";
  try {
    const recent = JSON.parse(localStorage.getItem("openjoincut.jobs") || "[]");
    recent.unshift({ time: new Date().toISOString(), operation: appMode, phase, elapsed_ms: Math.round(seconds * 1000), output_bytes: res?.output_bytes, strategy: res?.strategy, diagnostics: d, outputs: res?.outputs || (res?.output ? [res.output] : []), message });
    localStorage.setItem("openjoincut.jobs", JSON.stringify(recent.slice(0, 30)));
  } catch { /* Storage may be unavailable; exporting must still succeed. */ }
  $("jobRemaining").textContent = phase === "done" ? "00:00" : "—";
  $("jobMeter").className = `job-meter ${phase === "done" ? "done" : phase === "error" ? "error" : ""}`;
  if (phase === "done") {
    $("jobMeter").firstElementChild.style.width = "100%";
    $("jobMeter").setAttribute("aria-valuenow", "100"); $("jobPercent").textContent = "100%";
    for (const path of (res.outputs || [res.output]).filter(Boolean)) {
      const row = document.createElement("div"); row.className = "job-file";
      const label = document.createElement("span"); label.textContent = path.split(/[\\/]/).pop(); label.title = path; row.append(label);
      for (const [text, command] of [["播放", "play_output"], ["打开文件夹", "reveal_path"]]) {
        const btn = document.createElement("button"); btn.type = "button"; btn.className = "btn-mini"; btn.textContent = text;
        btn.onclick = () => invoke(command, {path}).catch(e => { $("jobMessage").textContent = `无法打开文件：${e}`; }); row.append(btn);
      }
      $("jobFiles").append(row);
    }
  }
  $("jobBack").classList.remove("hide");
  $("jobClose").textContent = "关闭"; $("jobClose").disabled = false;
  $("dlgClose").title = "关闭"; $("dlgClose").setAttribute("aria-label", "关闭");
}
listen("merge-progress", (e) => {
  if (!busy || jobPhase !== "running") return;
  updateJobProgress(e.payload);
});
listen("merge-stage",e=>{if(busy&&jobPhase==="running"&&appMode==="join"){jobStageKey=e.payload;updateJobProgress(jobPercent);}});
function wantsExactFast(){return appMode!=="join" && $("mode").value==="auto" && $("exactFast").checked;}
$("exactFast").onchange=()=>{refreshPlan();updateProjectState();};

$("jobSaveRetry").onclick=async()=>{
 if(busy||!pendingOutputSave)return;const pending=pendingOutputSave;busy=true;jobCancelling=false;$("jobSaveRetry").disabled=true;$("jobStage").textContent="正在检查并保存…";
 try{const res=await invoke("retry_output_save",{path:pending.path});setStatus("已完成","ok");finishJobDialog("done","已完成",res);}
 catch(e){setStatus(userFacingError(e),"err");finishJobDialog(parseOutputPending(e)?.cancelled?"cancelled":"error",String(e));}
 finally{busy=false;$("jobSaveRetry").disabled=false;render();}
};
