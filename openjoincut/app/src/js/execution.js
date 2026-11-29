/* Execution is optional and independent of codec/mode and final destination. */
const executionDefaults=()=>({mode:"direct",work_dir:appPreferences?.ssd_work_dir||"",verification:appPreferences?.ssd_verification||"sha256"});
let executionSettings=executionDefaults(),transferRecovery="",transferReady=false,transferForCurrent=false,activeTransferProgress=null,lastTransferOutcome=null;
const transferNames={copying:"复制素材到 SSD",verify_input:"校验素材副本",processing:"修复／处理",returning:"回传保存",verifying:"校验最终成片",decode_verify:"完整解码校验",cleanup:"校验清理"};
// Historical projects keep their original execution mode until the user explicitly changes it.
function paintExecution(prefix){
 const settings=prefix==="batch"?batchSettings.execution:executionSettings;
 const box=$(prefix+"ExecutionNotice");box.replaceChildren();box.classList.toggle("hide",settings?.mode!=="ssd");
 if(settings?.mode!=="ssd")return;
 const note=document.createElement("p");note.textContent="此工程原先使用 SSD 中转，本版本暂不提供该处理方式。原有结果和恢复记录仍保留。";
 const button=document.createElement("button");button.type="button";button.className="btn-mini";button.textContent="改用直接处理";
 button.onclick=()=>{if(busy)return;settings.mode="direct";paintExecution(prefix);if(prefix==="batch")invalidateBatch();else updateProjectState();};
 box.append(note,button);
}
function transferProgressText(p){const rate=p.rate>0?(p.unit==="bytes"?`${fmtSize(p.rate)}/s`:`${p.rate.toFixed(2)}×`):"计算中";return `${transferNames[p.stage]||p.stage} · ${Math.floor(p.percent)}% · ${rate} · 已用 ${fmtDur(p.elapsed_ms/1000)} · 剩余 ${p.remaining_seconds===null?"计算中":fmtDur(p.remaining_seconds)}`;}
function paintTransferProgress(p){$("jobStage").textContent=transferNames[p.stage]||p.stage;$("jobPercent").textContent=`${Math.floor(p.percent)}%`;$("jobMeter").firstElementChild.style.width=`${p.percent}%`;$("jobMeter").setAttribute("aria-valuenow",p.percent);$("jobElapsed").textContent=fmtDur(p.elapsed_ms/1000);$("jobRemaining").textContent=p.remaining_seconds===null?"计算中":fmtDur(p.remaining_seconds);$("jobRate").textContent=p.rate?(p.unit==="bytes"?`${fmtSize(p.rate)}/s`:`${p.rate.toFixed(2)}×`):"—";}
function paintTransferRecovery(){if($("transferResume"))$("transferResume").classList.toggle("hide",!transferRecovery);$("transferSaveRetry").classList.toggle("hide",!transferRecovery||!transferReady);$("transferSaveRetry").textContent=lastTransferOutcome?.cleanup_pending?"重试清理临时文件":"重试保存";}
function decorateTransferResult(){if(!transferForCurrent)return;if(lastTransferOutcome?.cleanup_pending){$("jobTitle").textContent="已完成";$("jobMessage").textContent+="\n成片已保存，临时文件清理失败。请重试清理。";}else if(transferRecovery&&transferReady&&jobPhase==="error"){$("jobTitle").textContent="转码完成，保存失败";$("jobMessage").textContent+="\nSSD 上的成片已保留。点击“重试保存”，不需要重新编码。";}paintTransferRecovery();}
listen("transfer-record",({payload})=>{transferRecovery=payload;transferForCurrent=true;paintTransferRecovery();scheduleRecovery();});
listen("transfer-progress",({payload:p})=>{transferForCurrent=true;if(p.stage==="processing"){activeTransferProgress=null;jobPercent=0;jobStart=performance.now();}else{activeTransferProgress=p;if(jobPhase==="running")paintTransferProgress(p);}});
listen("transfer-pending",({payload})=>{transferRecovery=payload.recovery;transferReady=true;paintTransferRecovery();scheduleRecovery();});
listen("transfer-outcome",({payload})=>{lastTransferOutcome=payload;transferRecovery=payload.recovery;transferReady=payload.cleanup_pending;activeTransferProgress=null;paintTransferRecovery();});
$("transferSaveRetry").onclick=async()=>{if(busy||!transferRecovery)return;busy=true;jobCancelling=false;jobPhase="running";$("jobClose").disabled=false;$("jobClose").textContent="停止保存";$("jobTitle").textContent="正在保存视频";$("transferSaveRetry").disabled=true;render();try{const r=await invoke("retry_transfer",{record:transferRecovery});finishJobDialog("done","已保存。",{...r,elapsed_ms:0});decorateTransferResult();}catch(e){finishJobDialog("error",String(e));decorateTransferResult();}finally{busy=false;$("transferSaveRetry").disabled=false;render();}};
if($("transferResume"))$("transferResume").onclick=async()=>{if(busy)return;const s=await invoke("transfer_state");transferRecovery=s.recovery||"";transferReady=!!s.ready;if(!s.available){transferRecovery="";paintTransferRecovery();return;}if(!transferReady){await openInformation("上次任务的保留文件",[["恢复记录",transferRecovery]],["本版本不再新建中转任务。这里的保留文件尚未确认完成，不会自动清理或重新处理。"]);return;}$("dlg").showModal();$("exportSettings").classList.add("hide");$("exportProgress").classList.remove("hide");$("settingsFoot").classList.add("hide");$("jobFoot").classList.remove("hide");jobPhase="error";transferForCurrent=true;finishJobDialog("error","发现待保存的视频，请重试保存。");decorateTransferResult();await syncPreviewVisible();};
async function loadTransferRecovery(){const s=await invoke("transfer_state");transferRecovery=s.available?s.recovery:"";transferReady=!!s.ready;paintTransferRecovery();}
