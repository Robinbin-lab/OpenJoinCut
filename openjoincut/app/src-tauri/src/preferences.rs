//! Application defaults are separate from the current edit document.
use serde::{Deserialize, Serialize};
use std::{fs, io::{Read, Write}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};
use tauri::State;
use crate::{AppState, project::{ExportSettings, Output, Project, Split}};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preferences {
    pub version: u32,
    pub agent_control_enabled:bool,
    pub batch_skip_unsupported:bool,
    pub ssd_work_dir:String,
    #[serde(deserialize_with="legacy_copy_verification")] pub ssd_verification:String,
    pub confirm_overwrite: bool,
    pub hardware_decode: bool,
    pub deinterlace: bool,
    pub warn_fast_unavailable: bool,
    pub warn_keyframe_cut: bool,
    pub export: ExportSettings,
}
impl Default for Preferences {
    fn default() -> Self {
        Self { version:1,agent_control_enabled:false,batch_skip_unsupported:false,ssd_work_dir:String::new(),ssd_verification:"sha256".into(), confirm_overwrite:true, hardware_decode:true, deinterlace:false,
            warn_fast_unavailable:true, warn_keyframe_cut:true,
            export:ExportSettings { encoding_profile:String::new(),baseline_index:None,exact_fast:false, mode:"auto".into(),format:"mp4".into(),codec:String::new(),hw:"auto".into(),
                width:None,height:None,fps:None,quality:None,bitrate_kbps:None,audio_bitrate_kbps:Some(192),
                threads:None,speed:1.,tone_map:false,gpu_decode:false,repair_bframes:false,after_beep:true,after_open:true,
                repair_policy:Default::default(),output:Output{name:String::new(),folder:String::new(),custom_name:false,custom_folder:false,auto_stem:String::new()} }
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> Result<(), String> {
        if !["quick","sha256"].contains(&self.ssd_verification.as_str())||self.ssd_work_dir.contains('\0')||!self.ssd_work_dir.is_empty()&&!Path::new(&self.ssd_work_dir).is_absolute(){return Err("SSD 默认目录或校验设置无效".into())}
        #[cfg(not(unix))]if self.agent_control_enabled{return Err("本轮 Agent 接口仅支持 Mac 测试版，Windows 尚未验收".into())}
        if self.version!=1 { return Err("不支持的设置版本".into()); }
        Project{execution:Default::default(),transfer_recovery:String::new(),batch:Default::default(),picture:Default::default(),format:"OpenJoinCut Project".into(),version:1,mode:"join".into(),files:vec![],selected:None,
            segments:vec![],mark_in:None,mark_out:None,split:Split{by:"count".into(),value:2.},export:self.export.clone()}.validate()?;
        let out=&self.export.output;
        if self.export.repair_bframes || out.custom_name || !out.name.is_empty() || !out.auto_stem.is_empty() {
            return Err("默认设置不保存单次文件名或 B 帧修复选择".into());
        }
        if out.custom_folder && (out.folder.is_empty() || !Path::new(&out.folder).is_absolute()) {
            return Err("请选择有效的默认输出文件夹".into());
        }
        Ok(())
    }
}
fn path() -> PathBuf {
    #[cfg(feature="qa")]
    if let Some(root)=std::env::var_os("OPENJOINCUT_QA_DIR") { return PathBuf::from(root).join("preferences.json"); }
    crate::presets::config_dir().join("preferences.json")
}
fn read(path:&Path) -> Result<Preferences,String> {
    let file=match fs::File::open(path) { Ok(f)=>f,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(Preferences::default()),Err(e)=>return Err(e.to_string()) };
    let mut bytes=Vec::new();file.take(128*1024+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len()>128*1024 { return Err("设置文件过大".into()); }
    let prefs:Preferences=serde_json::from_slice(&bytes).map_err(|e|format!("设置文件无法读取：{e}"))?;
    prefs.validate()?;Ok(prefs)
}
fn write(path:&Path,prefs:&Preferences) -> Result<(),String> {
    prefs.validate()?;
    let parent=path.parent().ok_or("设置路径无效")?;fs::create_dir_all(parent).map_err(|e|e.to_string())?;
    static SERIAL:AtomicU64=AtomicU64::new(0);
    let tmp=parent.join(format!(".preferences-{}-{}.tmp",std::process::id(),SERIAL.fetch_add(1,Ordering::Relaxed)));
    let result=(|| {
        let mut file=fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|e|e.to_string())?;
        file.write_all(&serde_json::to_vec_pretty(prefs).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        file.sync_all().map_err(|e|e.to_string())?;drop(file);
        crate::project::replace(&tmp,path).map_err(|e|e.to_string())
    })();
    if result.is_err() { let _=fs::remove_file(tmp); }
    result
}
pub fn apply_player(p:&crate::mpv::Player,prefs:&Preferences) -> Result<(),String> {
    let picture_filters=p.get_string("vf").is_some_and(|s|s.contains("lavfi"));
    p.cmd(&["set","hwdec",if !prefs.hardware_decode {"no"} else if picture_filters {"auto-copy"} else {"auto-safe"}]).map_err(crate::preview_err)?;
    p.cmd(&["set","deinterlace",if prefs.deinterlace {"yes"} else {"no"}]).map_err(crate::preview_err)
}
#[tauri::command]
pub(crate) async fn load_preferences(app:tauri::AppHandle,state:State<'_,AppState>) -> Result<Preferences,String> {
    let prefs=read(&path())?;
    crate::agent::set_enabled(&app,prefs.agent_control_enabled)?;*state.preferences.lock().map_err(|_|"设置锁失效")?=prefs.clone();Ok(prefs)
}
#[tauri::command]
pub(crate) fn default_preferences() -> Preferences { Preferences::default() }
#[tauri::command]
pub(crate) async fn save_preferences(app:tauri::AppHandle,state:State<'_,AppState>,preferences:Preferences) -> Result<(),String> {
    preferences.validate()?;
    if preferences.export.output.custom_folder && !Path::new(&preferences.export.output.folder).is_dir() {
        return Err("默认输出文件夹不存在，请重新选择".into());
    }
    let mut current=state.preferences.lock().map_err(|_|"设置锁失效")?;
    let player=state.preview.lock().map_err(|_|"预览锁失效")?;
    if let Some(p)=player.as_ref() {
        if let Err(e)=apply_player(p,&preferences) { let _=apply_player(p,&current);return Err(e); }
    }
    if let Err(e)=write(&path(),&preferences) {
        if let Some(p)=player.as_ref() { let _=apply_player(p,&current); }return Err(e);
    }
    crate::agent::set_enabled(&app,preferences.agent_control_enabled)?;*current=preferences;Ok(())
}
#[tauri::command]
pub(crate) fn existing_outputs(paths:Vec<String>) -> Result<Vec<String>,String> {
    if paths.len()>10000 {return Err("输出文件数量过多".into());}
    Ok(paths.into_iter().filter(|p|Path::new(p).exists()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn preference_roundtrip_and_invalid_save_preserves_file() {
        let dir=std::env::temp_dir().join(format!("ob-preferences-test-{}",std::process::id()));fs::create_dir_all(&dir).unwrap();let p=dir.join("settings.json");
        let mut prefs=Preferences::default();prefs.hardware_decode=false;prefs.export.format="mkv".into();prefs.export.speed=1.5;
        write(&p,&prefs).unwrap();assert_eq!(read(&p).unwrap(),prefs);
        let before=fs::read(&p).unwrap();prefs.export.speed=0.;assert!(write(&p,&prefs).is_err());assert_eq!(fs::read(&p).unwrap(),before);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn rejects_job_specific_defaults_and_newer_versions() {
        let mut p=Preferences::default();p.export.repair_bframes=true;assert!(p.validate().is_err());
        p=Preferences::default();p.export.output.name="a.mp4".into();assert!(p.validate().is_err());
        p=Preferences::default();p.version=2;assert!(p.validate().is_err());
    }
}

fn legacy_copy_verification<'de,D:serde::Deserializer<'de>>(d:D)->Result<String,D::Error>{let s=<String as serde::Deserialize>::deserialize(d)?;Ok(if s=="decode"{"sha256".into()}else{s})}
