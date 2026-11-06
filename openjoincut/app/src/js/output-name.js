/* One naming rule shared by import, reorder, format changes and repeated exports. */
function mergedStem(firstPath, operation = "join", date = new Date()) {
  const name = firstPath.split(/[\\/]/).pop();
  const pad = (n, digits = 2) => String(n).padStart(digits, "0");
  const stamp = `${date.getFullYear()}${pad(date.getMonth()+1)}${pad(date.getDate())}_${pad(date.getHours())}${pad(date.getMinutes())}${pad(date.getSeconds())}${pad(date.getMilliseconds(),3)}`;
  return `${name}_${{join:"merged",cut:"cut",split:"split"}[operation] || "merged"}_${stamp}`;
}
function outputBasename(stem, ext) {
  // A dot inside the original full name is part of the stem, never an extension to discard.
  const ending = `.${ext}`;
  return stem.toLowerCase().endsWith(ending) ? stem : stem + ending;
}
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
  const key = `${appMode}:${source}`;
  if (key !== outputNameState.key || renew) {
    outputNameState.key = key;
    outputNameState.stem = mergedStem(source, appMode);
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
if (typeof module !== "undefined") module.exports = { mergedStem, outputBasename };
