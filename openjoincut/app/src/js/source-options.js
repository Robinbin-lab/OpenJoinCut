// Each material owns its source choices, even when the same path occurs twice.
function sourceOptions(f){return projectClone({audio_stream:f?.source?.audio_stream??null,picture:f?.source?.picture??null});}
function effectivePicture(f=files[Math.max(0,sel)]){return f?.source?.picture||picture;}
function audioStream(f){return sourceOptions(f).audio_stream??f?.audio_tracks?.[0]?.index??-1;}
function audioTrackLabel(track,index){return `音轨 ${index+1} · ${[track.language,track.title,track.info.codec,`${track.info.channels} 声道`].filter(Boolean).join(' · ')}`;}
function paintSourceAudio(){
  $('audioOpen').disabled=!files.length||busy||projectWorking;
  const f=files[Math.max(0,sel)],index=audioStream(f),track=f?.audio_tracks?.findIndex(t=>t.index===index)??-1;
  $('audioOpen').textContent=index===-1?'音轨 · 无音频':track>=0?`音轨 · ${track+1}`:'音轨 · 已缺失';
  $('audioOpen').classList.toggle('active',sourceOptions(f).audio_stream!==null);
}
async function applyPreviewSource(f=files[currentIndex()]){
  if(!currentPath||!f)return;
  await invoke('preview_audio_stream',{index:audioStream(f)});
  await invoke('preview_picture',{picture:effectivePicture(f)});
}
async function selectSourceAudio(index,value){
  if(busy||projectWorking||!files[index])return;
  const f=files[index],previous=sourceOptions(f);
  if(value!==-1&&!f.audio_tracks?.some(t=>t.index===value))throw new Error('所选音轨已不存在，请重新选择');
  f.source={...previous,audio_stream:value};
  try{
    if(currentIndex()===index)await invoke('preview_audio_stream',{index:value});
    historyCommit();updateProjectState();paintSourceAudio();await refreshPlan();
    setStatus(value===-1?'该素材不导出音频；如与有声素材拼接，此段补静音':'音轨选择已用于预览和导出，并随工程保存','ok');
  }catch(e){f.source=previous;paintSourceAudio();throw e;}
}
function paintAudioChoices(){
  const box=$('audioChoices');box.replaceChildren();
  files.forEach((f,index)=>{
    const row=document.createElement('div');row.className='source-audio-row';
    const label=document.createElement('label'),select=document.createElement('select');select.id=`sourceAudio${index}`;
    label.htmlFor=select.id;label.textContent=`${index+1}. ${f.name}`;label.title=f.name;
    const add=(value,text)=>{const o=document.createElement('option');o.value=value;o.textContent=text;select.append(o);};
    add(-1,'不导出音频');(f.audio_tracks||[]).forEach((t,i)=>add(t.index,audioTrackLabel(t,i)));
    const selected=audioStream(f);if(selected!==-1&&!f.audio_tracks?.some(t=>t.index===selected))add(selected,'原音轨已缺失 · 请选择');
    select.value=String(selected);select.disabled=busy||projectWorking||!(f.audio_tracks?.length);
    select.onchange=async()=>{select.disabled=true;$('audioError').textContent='';try{await selectSourceAudio(index,Number(select.value));}catch(e){$('audioError').textContent=String(e);}finally{paintAudioChoices();}};
    row.append(label,select);box.append(row);
  });
}
function openAudioChoices(){if(busy||projectWorking||!files.length)return;paintAudioChoices();$('audioError').textContent='';$('audioDialog').showModal();syncPreviewVisible();}
$('audioOpen').onclick=openAudioChoices;$('exportAudio').onclick=openAudioChoices;
$('audioClose').onclick=$('audioDone').onclick=()=>$('audioDialog').close();
$('audioDialog').addEventListener('close',()=>syncPreviewVisible());
