use serde::Serialize;
use tauri::State;
use crate::AppState;

#[derive(Serialize)]
pub(crate) struct Track {pub id:i64,pub ff_index:Option<i64>,pub kind:String,pub title:String,pub language:String,pub codec:String,pub selected:bool}
pub(crate) fn tracks(p:&crate::mpv::Player) -> Vec<Track> {
    (0..p.get_i64("track-list/count").unwrap_or(0).clamp(0,1024)).filter_map(|i| {
        let base=format!("track-list/{i}");let kind=p.get_string(&format!("{base}/type"))?;
        if !matches!(kind.as_str(),"video"|"audio") {return None;}
        Some(Track{id:p.get_i64(&format!("{base}/id"))?,ff_index:p.get_i64(&format!("{base}/ff-index")),kind,
            title:p.get_string(&format!("{base}/title")).unwrap_or_default(),language:p.get_string(&format!("{base}/lang")).unwrap_or_default(),
            codec:p.get_string(&format!("{base}/codec")).unwrap_or_default(),selected:p.get_flag(&format!("{base}/selected")).unwrap_or(false)})
    }).collect()
}
#[tauri::command]
pub(crate) async fn preview_tracks(state:State<'_,AppState>) -> Result<Vec<Track>,String> {
    Ok(state.preview.lock().map_err(|_|"预览锁失效")?.as_ref().map(tracks).unwrap_or_default())
}
#[tauri::command]
pub(crate) async fn preview_select_track(state:State<'_,AppState>,kind:String,id:i64) -> Result<(),String> {
    let slot=state.preview.lock().map_err(|_|"预览锁失效")?;let p=slot.as_ref().ok_or("请先打开视频")?;
    let property=match kind.as_str(){"video"=>"vid","audio"=>"aid",_=>return Err("轨道类型无效".into())};
    if !tracks(p).iter().any(|t|t.kind==kind && t.id==id) {return Err("轨道已不存在，请重新打开菜单".into());}
    p.cmd(&["set",property,&id.to_string()]).map_err(crate::preview_err)
}
#[tauri::command]
pub(crate) async fn preview_stop(state:State<'_,AppState>) -> Result<(),String> {
    let slot=state.preview.lock().map_err(|_|"预览锁失效")?;let p=slot.as_ref().ok_or("请先打开视频")?;
    p.set_paused(true).map_err(crate::preview_err)?;p.seek(0.,true).map_err(crate::preview_err)
}
#[tauri::command]
pub(crate) async fn preview_options(state:State<'_,AppState>) -> Result<serde_json::Value,String> {
    let slot=state.preview.lock().map_err(|_|"预览锁失效")?;let p=slot.as_ref().ok_or("请先打开视频")?;
    Ok(serde_json::json!({"hwdec":p.get_string("hwdec"),"deinterlace":p.get_flag("deinterlace"),
        "vf":p.get_string("vf"),"rotation":p.get_string("video-rotate"),"width":p.get_i64("video-out-params/w"),"height":p.get_i64("video-out-params/h")}))
}

#[tauri::command]
pub(crate) async fn preview_picture(state:State<'_,AppState>,picture:openjoincut_engine::picture::Picture) -> Result<(),String> {
    picture.validate()?;
    let hardware_decode=state.preferences.lock().map_err(|_|"设置锁失效")?.hardware_decode;
    let slot=state.preview.lock().map_err(|_|"预览锁失效")?;let p=slot.as_ref().ok_or("请先打开视频")?;
    // Apply the file's orientation first, then the same user filters as export.
    // Suppress VO rotation only while this explicit filter chain is in use.
    let rotation=p.get_i64("video-dec-params/rotate").unwrap_or(0).rem_euclid(360) as u16;
    let mut filters=if picture.active() {openjoincut_engine::picture::Picture{rotation,..Default::default()}.filters()}else{vec![]};
    filters.extend(picture.filters());
    let vf=if filters.is_empty(){String::new()}else{format!("lavfi=[{}]",filters.join(","))};
    let old_vf=p.get_string("vf").unwrap_or_default();let old_rotation=p.get_string("video-rotate").unwrap_or_else(||"0".into());
    // CPU picture filters cannot consume zero-copy VideoToolbox surfaces.
    let old_hw=p.get_string("hwdec").unwrap_or_else(||"auto-safe".into());
    let result=p.cmd(&["set","hwdec",if !hardware_decode{"no"}else if picture.active(){"auto-copy"}else{"auto-safe"}])
        .and_then(|_|p.cmd(&["set","video-rotate",if picture.active(){"no"}else{"0"}]))
        .and_then(|_|p.cmd(&["vf","set",&vf]));
    if let Err(error)=result {let _=p.cmd(&["set","hwdec",&old_hw]);let _=p.cmd(&["set","video-rotate",&old_rotation]);let _=p.cmd(&["vf","set",&old_vf]);return Err(crate::preview_err(error));}
    Ok(())
}

/// Select by the container stream index used by FFmpeg and project documents.
#[tauri::command]
pub(crate) async fn preview_audio_stream(state:State<'_,AppState>,index:i32) -> Result<(),String> {
    let slot=state.preview.lock().map_err(|_|"预览锁失效")?;
    let p=slot.as_ref().ok_or("请先打开视频")?;
    let id=if index == -1 {"no".to_string()} else {
        tracks(p).into_iter().find(|t|t.kind=="audio" && t.ff_index==Some(index as i64))
            .ok_or("所选音轨不在当前预览中")?.id.to_string()
    };
    p.cmd(&["set","aid",&id]).map_err(crate::preview_err)
}
