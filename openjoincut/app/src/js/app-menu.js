/* The hamburger is a real app menu. Home remains the sidebar house button. */
let appMenuOpening=false;
async function openAppMenu() {
  if(busy || projectWorking || appMenuOpening || document.querySelector("dialog[open]"))return;
  appMenuOpening=true;$("btnHome").setAttribute("aria-expanded","true");
  const rect=$("btnHome").getBoundingClientRect();
  try { await invoke("show_app_menu",{hasMedia:!!files.length,canExport:files.length>0 && (appMode!=="cut"||cutExportRanges().length>0),
    canUndo:historyIndex>0,canRedo:historyIndex<editHistory.length-1,
    hasOutput:!!(effectiveOutputDir()||appPreferences?.export.output.folder),x:rect.left,y:rect.bottom+4}); }
  catch(error){setStatus(`菜单无法打开：${error}`,"err");}
  finally{appMenuOpening=false;$("btnHome").setAttribute("aria-expanded","false");}
}
$("btnHome").onclick=openAppMenu;
async function openInformation(title,rows,paragraphs=[]) {
  $("informationTitle").textContent=title;const body=$("informationBody");body.replaceChildren();
  if(rows.length) {
    const list=document.createElement("dl");
    for(const [name,value] of rows){const dt=document.createElement("dt"),dd=document.createElement("dd");dt.textContent=name;dd.textContent=String(value);list.append(dt,dd);}
    body.append(list);
  }
  for(const text of paragraphs){const p=document.createElement("p");p.textContent=text;body.append(p);}
  $("informationDialog").showModal();await syncPreviewVisible();
}
async function showFileInformation() {
  const f=files.find(f=>f.path===currentPath)||files[sel];if(!f)return;
  let size="—",tracks=[];
  try {size=fmtSize(await invoke("output_size",{path:f.path}));tracks=await invoke("preview_tracks");}catch{}
  const v=f.video,a=f.audio;
  return openInformation("文件信息",[["文件名",f.name],["路径",f.path],["时长",fmtTC(f.duration)],["大小",size],
    ["视频",`${v.codec} · ${v.profile} · ${v.width}×${v.height} · ${v.fps.toFixed(3)} fps · ${v.pix_fmt}`],
    ["音频",a?`${a.codec} · ${a.channels} 声道 · ${a.sample_rate} Hz`:"无音轨"],
    ...tracks.map(t=>[`${t.kind==="audio"?"音频":"视频"}轨道 #${t.id}`,[t.language,t.title,t.codec,t.selected?"当前预览":""].filter(Boolean).join(" · ")])],
    ["音频轨道选择用于预览和导出，并随工程保存。视频轨道菜单仅切换预览，导出使用第一条视频轨道。"]);
}
async function skipSeconds(seconds) {
  if(!needPreview())return;
  const st=await refreshState();await seekGlobal(Math.max(0,Math.min(Math.max(0,totalDuration()-0.05),fileOffset(Math.max(0,currentIndex()))+(st?.time_pos||0)+seconds)),true);
}
async function skipKeyframe(direction) {
  if(!needPreview())return;
  const path=currentPath;setStatus("正在读取关键帧…");
  const frames=await invoke("probe_keyframes",{path});if(currentPath!==path)return;
  const st=await refreshState(),pos=st?.time_pos||0;
  const target=direction>0?frames.find(t=>t>pos+0.001):[...frames].reverse().find(t=>t<pos-0.001);
  if(target===undefined){setStatus(direction>0?"已经是最后一个关键帧":"已经是第一个关键帧");return;}
  await seekGlobal(fileOffset(Math.max(0,currentIndex()))+target,true);setStatus(`关键帧 ${fmtTC(target)}`,"ok");
}
async function handleAppMenuAction(payload) {
  if(["ob.undo","ob.redo"].includes(payload)){
    if(document.activeElement?.closest("input,textarea,[contenteditable=true]")){document.execCommand(payload==="ob.undo"?"undo":"redo");return;}
    return moveHistory(payload==="ob.undo"?-1:1);
  }
  if(busy || projectWorking || document.querySelector("dialog[open]"))return;
  const actions={
    "ob.project.new":newProject,"ob.project.open":()=>openProject(),"ob.project.save":()=>runProjectAction(()=>saveProjectCore()),"ob.project.saveas":()=>runProjectAction(()=>saveProjectCore(null,true)),
    "ob.project.recent":openRecentProjects,"ob.picture":openPicture,
    "ob.home":goHome,"ob.cut":()=>requestMode("cut"),"ob.split":()=>requestMode("split"),"ob.join":()=>requestMode("join"),"ob.transcode":()=>requestMode("transcode"),
    "ob.settings":()=>openPreferences(),"ob.output.defaults":()=>openPreferences("output"),
    "ob.close.current":()=>{if(sel>=0)removeAt(sel);},"ob.info":showFileInformation,
    "ob.forward5":()=>skipSeconds(5),"ob.back5":()=>skipSeconds(-5),"ob.forward10":()=>skipSeconds(10),"ob.back10":()=>skipSeconds(-10),
    "ob.keyframe.next":()=>skipKeyframe(1),"ob.keyframe.previous":()=>skipKeyframe(-1),
    "ob.help":()=>openInformation("使用说明与快捷键",[["撤销 / 重做","⌘Z / ⌘⇧Z（文本框内保留文字撤销）"],["打开视频","⌘O"],["工程","⌘N 新建 · ⌘⇧O 打开 · ⌘S 保存"],["编辑方式","⌘1 截取 · ⌘2 分割 · ⌘3 拼接 · ⌘4 转码 · ⌘0 首页"],
      ["播放定位","空格 播放/暂停 · Option + 左右键 前后 5 秒 · Control + Option + 左右键 前后 10 秒"],["逐帧","逗号 / 句号 · Shift + 左右键"],["关键帧","Control + 左右键"],["截取标记","[ 设为入点 · ] 设为出点"],["设置 / 导出","⌘, 设置 · ⌘Return 输出设置"]],
      ["剪切：截取所需区间为一个视频，或切换分割生成多个文件。拼接：拖动素材卡片调整合并顺序。", "工程只记录编辑和素材路径。默认输出参数在设置中管理，单次参数在“开始”中调整。"]),
    "ob.about":()=>openInformation("关于 OpenJoinCut",[["版本",`${appInfo.product} ${appInfo.version}（build ${appInfo.build}）`],["许可","项目源码 MIT；含 GPL 组件的发行组合遵循 GPL-3.0-or-later"],["组件","Rust · Tauri · FFmpeg · libmpv · Feather Icons"]],
      ["本地视频截取、分割、拼接与批量转码工具。所有视频处理在本机完成。","OpenJoinCut 是独立开源项目，与 Bandicut / Bandicam 官方无关联。Mac 发行包内置 FFmpeg 与 libmpv。","Mac 发行包采用免费 ad-hoc 签名，未经过 Apple 公证；完整许可证与组件源码信息见应用包 Resources/Licenses 和 GitHub Release。"]),
    "ob.exit":requestProjectClose,
  };
  try {
    if(actions[payload])return await actions[payload]();
    const track=/^ob\.track\.(video|audio)\.(\d+)$/.exec(payload);
    if(track){
      if(track[1]==="audio"){
        const tracks=await invoke("preview_tracks"),selected=tracks.find(t=>t.kind==="audio"&&t.id===Number(track[2]));
        if(selected?.ff_index==null)throw new Error("无法识别该音轨的导出序号，请使用导出音轨设置");
        await selectSourceAudio(currentIndex(),selected.ff_index);
      } else {await invoke("preview_select_track",{kind:track[1],id:Number(track[2])});setStatus("视频预览轨道已切换，导出使用第一条视频轨","ok");}
      return;
    }
    const buttons={"ob.open":"btnOpen","ob.export":"btnStart","ob.snapshot":"btnSnap","ob.clear":"btnClearAll","ob.output.folder":"tbFolder",
      "ob.play":"btnPlay","ob.stop":"btnStop","ob.mute":"btnMute","ob.frame.next":"btnFrameNext","ob.frame.previous":"btnFrameBack"};
    if(buttons[payload])$(buttons[payload]).click();
  }catch(error){setStatus(`操作未完成：${error}`,"err");}
}
for(const id of ["informationClose","informationDone"])$(id).onclick=()=>$("informationDialog").close();
$("informationDialog").addEventListener("close",()=>syncPreviewVisible());
