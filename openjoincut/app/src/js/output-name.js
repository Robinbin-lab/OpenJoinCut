/* One naming rule shared by import, reorder, format changes and repeated exports. */
function mergedStem(firstPath, operation = "join", date = new Date(), hevcTask = "") {
  const filename = firstPath.split(/[\\/]/).pop();
  const name = filename.replace(/\.[^.]+$/, "") || filename;
  const pad = (n, digits = 2) => String(n).padStart(digits, "0");
  const stamp = `${date.getFullYear()}${pad(date.getMonth()+1)}${pad(date.getDate())}_${pad(date.getHours())}${pad(date.getMinutes())}`;
  if(hevcTask)return `${name}_${hevcTask}_${stamp}`;
  return `${name}${operation==="join"?" ":""}_${{join:"merged",cut:"cut",split:"split"}[operation] || "merged"}_${stamp}`;
}
function outputBasename(stem, ext) {
  // Preserve dots inside the user's name; append the selected output extension once.
  const ending = `.${ext}`;
  return stem.toLowerCase().endsWith(ending) ? stem : stem + ending;
}
function normalizedAutomaticStem(saved,source,operation,hevcTask=""){
  if(!source)return "";
  const stamp=String(saved||"").match(/_(?:merged|cut|split|H265|H265merge)_(\d{8})_(\d{4})(?:\d{2}\d{3})?$/);
  if(!stamp)return mergedStem(source,operation,new Date(),hevcTask);
  const name=source.split(/[\\/]/).pop();
  if(hevcTask)return `${name.replace(/\.[^.]+$/,"")||name}_${hevcTask}_${stamp[1]}_${stamp[2]}`;
  return `${name.replace(/\.[^.]+$/,"")||name}${operation==="join"?" ":""}_${{join:"merged",cut:"cut",split:"split"}[operation]||"merged"}_${stamp[1]}_${stamp[2]}`;
}
function automaticNamingTask(){return appMode==="join" && $("mode").value==="encode" && effectiveCodec()==="hevc" ? (files.length===1?"H265":"H265merge") : "";}
const outputNameState = { key: "", stem: "", customName: false, customDir: false, ext: "mp4" };
function effectiveOutputDir() {
  const source = files[0]?.path.replace(/\\/g, "/") || "";
  return $("outDir").value.trim().replace(/[\\/]$/, "") || source.slice(0, source.lastIndexOf("/"));
}
function syncOutputName(renew = false) {
  if (!files.length) {
    outputNameState.key = outputNameState.stem = outputPath = "";
    outputNameState.customName = false;
    $("outName").value = "";
    if (!outputNameState.customDir) $("outDir").value = "";
    return;
  }
  const source = files[0].path.replace(/\\/g, "/");
  const hevcTask=automaticNamingTask();
  const key = `${appMode}:${source}:${hevcTask}`;
  if (key !== outputNameState.key || renew) {
    outputNameState.key = key;
    outputNameState.stem = mergedStem(source, appMode,new Date(),hevcTask);
  }
  if (!outputNameState.customName) $("outName").value = outputNameState.stem;
  if (!outputNameState.customDir) $("outDir").value = "";
  // Automatic output uses the existing source-folder placeholder; a hover
  // still exposes the resolved directory without filling the editable field.
  $("outDir").title = effectiveOutputDir();
  if (outputNameState.customName && outputNameState.ext !== outExt()) {
    const suffix = `.${outputNameState.ext}`;
    if ($("outName").value.toLowerCase().endsWith(suffix)) $("outName").value = $("outName").value.slice(0, -suffix.length);
  }
  outputNameState.ext = outExt();
  const name = $("outName").value.trim() || outputNameState.stem;
  const dir = effectiveOutputDir();
  outputPath = `${dir}/${outputBasename(name, outExt())}`;
}
if (typeof module !== "undefined") module.exports = { mergedStem, outputBasename, normalizedAutomaticStem };
