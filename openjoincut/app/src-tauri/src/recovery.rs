//! Independent recovery copies never overwrite a manually saved project.
use serde::{Serialize,Deserialize};
use std::{fs,io::{Read,Write},path::{Path,PathBuf},sync::{Mutex,OnceLock},time::{SystemTime,UNIX_EPOCH}};
use crate::project::Project;
static LOCK:Mutex<()>=Mutex::new(());
fn now()->u64 {SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64}
fn root()->PathBuf {
    #[cfg(feature="qa")]
    if let Some(root)=std::env::var_os("OPENJOINCUT_QA_DIR") {return PathBuf::from(root).join("project-state");}
    crate::presets::config_dir().join("project-state")
}
fn session()->&'static str {static ID:OnceLock<String>=OnceLock::new();ID.get_or_init(||format!("session-{}-{}.json",std::process::id(),now()))}
fn atomic(path:&Path,bytes:&[u8])->Result<(),String>{
    let parent=path.parent().ok_or("恢复目录无效")?;fs::create_dir_all(parent).map_err(|e|e.to_string())?;
    let temp=parent.join(format!(".{}.tmp",session()));
    let result=(||{let mut f=fs::File::create(&temp).map_err(|e|e.to_string())?;f.write_all(bytes).and_then(|_|f.sync_all()).map_err(|e|e.to_string())?;drop(f);crate::project::replace(&temp,path).map_err(|e|e.to_string())})();
    if result.is_err(){let _=fs::remove_file(temp);}result
}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recovery { pub version:u32,pub saved_at:u64,pub original_path:String,pub project:Project }
impl Recovery {
    fn validate(&self)->Result<(),String>{
        if self.version!=1 || self.original_path.len()>8192 || self.original_path.contains('\0') || (!self.original_path.is_empty() && !Path::new(&self.original_path).is_absolute()) {return Err("恢复副本信息无效".into());}
        self.project.validate()
    }
}
fn read(path:&Path)->Result<Recovery,String>{
    let mut bytes=Vec::new();fs::File::open(path).map_err(|e|e.to_string())?.take(17*1024*1024+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len()>17*1024*1024 {return Err("恢复副本过大".into());}
    let r:Recovery=serde_json::from_slice(&bytes).map_err(|e|format!("恢复副本无法读取：{e}"))?;r.validate()?;Ok(r)
}
fn recovery_path(id:&str)->Result<PathBuf,String>{
    if !id.starts_with("session-") || !id.ends_with(".json") || id.contains(['/', '\\']) || id.len()>100 {return Err("恢复副本编号无效".into());}
    Ok(root().join(id))
}
#[derive(Serialize)]
pub struct RecoveryEntry {id:String,saved_at:u64,original_path:String,files:usize}
#[tauri::command]
pub fn recovery_list()->Result<Vec<RecoveryEntry>,String>{
    let _lock=LOCK.lock().map_err(|_|"恢复锁失效")?;
    let mut entries=vec![];let dir=root();if !dir.exists(){return Ok(entries);}
    for item in fs::read_dir(dir).map_err(|e|e.to_string())?.flatten(){
        let id=item.file_name().to_string_lossy().into_owned();if id==session() || recovery_path(&id).is_err(){continue;}
        if let Ok(r)=read(&item.path()){entries.push(RecoveryEntry{id,saved_at:r.saved_at,original_path:r.original_path,files:r.project.files.len()});}
    }
    entries.sort_by_key(|e|std::cmp::Reverse(e.saved_at));Ok(entries)
}
#[tauri::command]
pub fn recovery_save(project:Project,original_path:String)->Result<u64,String>{
    let _lock=LOCK.lock().map_err(|_|"恢复锁失效")?;
    let r=Recovery{version:1,saved_at:now(),original_path,project};r.validate()?;
    let bytes=serde_json::to_vec(&r).map_err(|e|e.to_string())?;if bytes.len()>17*1024*1024{return Err("恢复副本过大".into());}
    atomic(&root().join(session()),&bytes)?;Ok(r.saved_at)
}
#[tauri::command]
pub fn recovery_read(id:String)->Result<Recovery,String>{read(&recovery_path(&id)?)}
#[tauri::command]
pub fn recovery_clear(id:Option<String>)->Result<(),String>{
    let _lock=LOCK.lock().map_err(|_|"恢复锁失效")?;
    let path=recovery_path(id.as_deref().unwrap_or(session()))?;
    match fs::remove_file(path){Ok(())=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),Err(e)=>Err(e.to_string())}
}
#[derive(Clone,Serialize,Deserialize)]
pub struct Recent {pub path:String,pub opened_at:u64,pub available:bool}
fn recents()->Vec<Recent>{
    fs::read(root().join("recent.json")).ok().filter(|b|b.len()<128*1024)
        .and_then(|b|serde_json::from_slice::<Vec<Recent>>(&b).ok()).unwrap_or_default().into_iter().take(10)
        .filter(|r|Path::new(&r.path).is_absolute() && r.path.len()<=8192).map(|mut r|{r.available=Path::new(&r.path).is_file();r}).collect()
}
#[tauri::command]
pub fn recent_projects()->Vec<Recent>{recents()}
#[tauri::command]
pub fn remember_project(path:String)->Result<(),String>{
    let _lock=LOCK.lock().map_err(|_|"最近工程锁失效")?;
    if !Path::new(&path).is_absolute() || path.len()>8192 || !path.ends_with(".obcut") {return Err("工程路径无效".into());}
    let mut entries=recents();entries.retain(|r|r.path!=path);entries.insert(0,Recent{path,opened_at:now(),available:true});entries.truncate(10);
    atomic(&root().join("recent.json"),&serde_json::to_vec(&entries).map_err(|e|e.to_string())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn document()->Project{Project{execution:Default::default(),transfer_recovery:String::new(),batch:Default::default(),picture:Default::default(),format:"OpenJoinCut Project".into(),version:2,mode:"cut".into(),files:vec![],selected:None,segments:vec![],mark_in:None,mark_out:None,split:crate::project::Split{by:"count".into(),value:2.},export:crate::preferences::Preferences::default().export}}
    #[test] fn recovery_roundtrip_is_independent_and_bounded(){
        let dir=std::env::temp_dir().join(format!("ob-recovery-test-{}",now()));fs::create_dir_all(&dir).unwrap();
        let original=dir.join("saved.obcut");let mut project=document();crate::project::write(&original,project.clone()).unwrap();let bytes=fs::read(&original).unwrap();
        project.picture.rotation=90;let r=Recovery{version:1,saved_at:now(),original_path:original.to_string_lossy().into(),project};
        let path=dir.join("copy.json");atomic(&path,&serde_json::to_vec(&r).unwrap()).unwrap();assert_eq!(read(&path).unwrap().project.picture.rotation,90);assert_eq!(fs::read(&original).unwrap(),bytes);
        let mut bad=r.clone();bad.project.picture.rotation=45;assert!(bad.validate().is_err());
        fs::File::create(&path).unwrap().set_len(18*1024*1024).unwrap();assert!(read(&path).unwrap_err().contains("过大"));fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn recovery_ids_cannot_escape_storage(){
        for id in ["../../a.obcut","session-../a.json","session-x\\a.json","recent.json"]{assert!(recovery_path(id).is_err());}
        assert!(recovery_path("session-123-456.json").is_ok());
    }
}
