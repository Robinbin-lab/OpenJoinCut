//! Atomically reserve one temporary directory per job, including concurrent jobs.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn create(base: Option<&Path>, prefix: &str) -> Result<PathBuf, crate::MergeError> {
    let base = base.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    crate::fs_policy::ensure_mutation_allowed(&base).map_err(crate::MergeError::Io)?;
    std::fs::create_dir_all(&base).map_err(|e| crate::MergeError::Io(e.to_string()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos()).unwrap_or(0);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("{prefix}_{}_{stamp}_{id}", std::process::id()));
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(crate::MergeError::Io(e.to_string())),
        }
    }
}

// Owned scratch directories are flat, explicitly reserved, and never removed in Drop.
// Unknown/replaced entries are retained; independent owned files can be reclaimed.
#[derive(Debug)]
pub(crate) struct OwnedWork {
    path: PathBuf,
    directory: (u64,u64),
    files: std::cell::RefCell<std::collections::BTreeMap<PathBuf,(u64,u64)>>,
}
fn id(p:&Path)->Result<(u64,u64),crate::MergeError>{
    let m=std::fs::symlink_metadata(p).map_err(|e|crate::MergeError::Io(e.to_string()))?;
    if m.file_type().is_symlink(){return Err(crate::MergeError::Io("临时路径为符号链接，已保留".into()));}
    #[cfg(unix)] {use std::os::unix::fs::MetadataExt;Ok((m.dev(),m.ino()))}
    #[cfg(windows)] {
        use std::os::windows::{fs::OpenOptionsExt,io::AsRawHandle};
        #[repr(C)]struct Info{attributes:u32,created:[u32;2],accessed:[u32;2],written:[u32;2],volume:u32,size_high:u32,size_low:u32,links:u32,index_high:u32,index_low:u32}
        #[link(name="kernel32")]unsafe extern "system"{fn GetFileInformationByHandle(h:*mut std::ffi::c_void,info:*mut Info)->i32;}
        let f=std::fs::OpenOptions::new().read(true).custom_flags(0x02000000|0x00200000).open(p).map_err(|e|crate::MergeError::Io(e.to_string()))?;
        let mut info:Info=unsafe{std::mem::zeroed()};if unsafe{GetFileInformationByHandle(f.as_raw_handle(),&mut info)}==0{return Err(crate::MergeError::Io(std::io::Error::last_os_error().to_string()));}Ok((info.volume.into(),((info.index_high as u64)<<32)|info.index_low as u64))
    }
    #[cfg(not(any(unix,windows)))] {let _=m;Err(crate::MergeError::Io("当前平台未验证临时文件身份，已保留".into()))}
}
impl std::ops::Deref for OwnedWork {type Target=Path;fn deref(&self)->&Path{&self.path}}
impl OwnedWork {
    pub fn create(base:Option<&Path>,prefix:&str)->Result<Self,crate::MergeError>{
        let path=create(base,prefix)?;
        #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;std::fs::set_permissions(&path,std::fs::Permissions::from_mode(0o700)).map_err(|e|crate::MergeError::Io(e.to_string()))?;}
        let directory=id(&path)?;
        Ok(Self{path,directory,files:Default::default()})
    }
    pub fn join(&self,name:impl AsRef<Path>)->Result<PathBuf,crate::MergeError>{
        let name=name.as_ref();
        if name.components().count()!=1||!matches!(name.components().next(),Some(std::path::Component::Normal(_))){return Err(crate::MergeError::Io("拒绝登记非平面临时路径".into()));}
        if id(&self.path)?!=self.directory{return Err(crate::MergeError::Io("任务目录已被替换，拒绝写入".into()));}
        let p=self.path.join(name);
        if let Some(expected)=self.files.borrow().get(&p){if id(&p)?!=*expected{return Err(crate::MergeError::Io("临时文件身份已变化，拒绝覆盖".into()));}return Ok(p);}
        let f=std::fs::OpenOptions::new().write(true).create_new(true).open(&p).map_err(|e|crate::MergeError::Io(format!("未能独占临时文件，拒绝覆盖：{e}")))?;
        #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;f.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|e|crate::MergeError::Io(e.to_string()))?;}
        self.files.borrow_mut().insert(p.clone(),id(&p)?);Ok(p)
    }
    pub fn accept_written_file(&self,path:&Path)->Result<(),crate::MergeError>{
        if id(&self.path)?!=self.directory||!self.files.borrow().contains_key(path)||!std::fs::symlink_metadata(path).map_err(|e|crate::MergeError::Io(e.to_string()))?.is_file(){return Err(crate::MergeError::Io("未登记的生成文件，未接管".into()));}
        self.files.borrow_mut().insert(path.into(),id(path)?);Ok(())
    }
    pub fn cleanup(&self)->Result<(),crate::MergeError>{
        let fail=|s:String|crate::MergeError::Io(format!("临时文件待清理 {}：{s}",self.path.display()));
        crate::fs_policy::ensure_mutation_allowed(&self.path).map_err(fail)?;
        if id(&self.path)?!=self.directory{return Err(fail("任务目录身份已变化".into()));}
        let files=self.files.borrow();
        let mut pending=Vec::new();
        for entry in std::fs::read_dir(&self.path).map_err(|e|fail(e.to_string()))?{
            let entry=entry.map_err(|e|fail(e.to_string()))?;
            if !files.contains_key(&entry.path()){pending.push(format!("未登记条目 {}",entry.file_name().to_string_lossy()));}
        }
        for (p,expected) in files.iter(){
            if id(&self.path)?!=self.directory{return Err(fail("任务目录身份已变化".into()));}
            match std::fs::symlink_metadata(p){
                Ok(m)=>{if !m.is_file()||id(p).map_or(true,|actual|actual!=*expected){pending.push(format!("文件身份或类型变化 {}",p.display()));continue;}
                    if let Err(e)=std::fs::remove_file(p){pending.push(format!("无法删除 {}：{e}",p.display()));}},
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>pending.push(e.to_string()),
            }
        }
        if !pending.is_empty(){return Err(fail(format!("已回收可确认的登记文件；保留{}",pending.join("；"))));}
        std::fs::remove_dir(&self.path).map_err(|e|fail(e.to_string()))
    }
    pub fn cleanup_notice(&self){if let Err(e)=self.cleanup(){crate::diagnostics::notice("TEMP_CLEANUP_PENDING",e.to_string());}}
}
pub(crate) fn with_owned<T>(base:Option<&Path>,prefix:&str,body:impl FnOnce(&OwnedWork)->Result<T,crate::MergeError>)->Result<T,crate::MergeError>{
    let work=OwnedWork::create(base,prefix)?;let result=body(&work);let cleanup=work.cleanup();
    match (result,cleanup){(Err(e),Err(c))=>Err(crate::MergeError::Io(format!("{e}；{c}"))),(Ok(v),Err(c))=>{crate::diagnostics::notice("TEMP_CLEANUP_PENDING",c.to_string());Ok(v)},(v,_)=>v}
}
#[cfg(test)] mod safety_tests {
 use super::*;
 #[test] fn owned_only_and_no_drop_io(){let w=OwnedWork::create(None,"owned-test").unwrap();let p=w.join("ours").unwrap();std::fs::write(&p,b"ok").unwrap();let path=w.path.clone();drop(w);assert!(p.exists());std::fs::remove_file(p).unwrap();std::fs::remove_dir(path).unwrap();}
 #[test] fn unknown_entry_is_preserved_while_owned_files_are_reclaimed(){let w=OwnedWork::create(None,"owned-test").unwrap();let p=w.join("ours").unwrap();let user=w.path.join("user");std::fs::write(&user,b"keep").unwrap();assert!(w.cleanup().is_err());assert!(!p.exists());std::fs::remove_file(user).unwrap();w.cleanup().unwrap();}
 #[test] fn nested_directory_is_never_walked(){let w=OwnedWork::create(None,"owned-test").unwrap();let p=w.join("ours").unwrap();let user=w.path.join("other-job");std::fs::create_dir(&user).unwrap();assert!(w.cleanup().is_err());assert!(!p.exists());std::fs::remove_dir(user).unwrap();w.cleanup().unwrap();}
 #[test] fn replaced_file_preserved(){let w=OwnedWork::create(None,"owned-test").unwrap();let p=w.join("ours").unwrap();let old=w.path.with_extension("hold");std::fs::rename(&p,&old).unwrap();std::fs::write(&p,b"not ours").unwrap();assert!(w.cleanup().is_err());std::fs::remove_file(&p).unwrap();std::fs::rename(old,p).unwrap();w.cleanup().unwrap();}
 #[cfg(unix)] #[test] fn symlink_preserved(){let w=OwnedWork::create(None,"owned-test").unwrap();let p=w.join("ours").unwrap();std::fs::remove_file(&p).unwrap();std::os::unix::fs::symlink("/",&p).unwrap();assert!(w.cleanup().is_err());std::fs::remove_file(p).unwrap();w.cleanup().unwrap();}
}
#[cfg(test)]mod reservation_tests{
 use super::*;
 #[test]fn collision_is_not_overwritten_or_adopted(){let w=OwnedWork::create(None,"reservation-test").unwrap();let user=w.path.join("collision");std::fs::write(&user,b"user").unwrap();assert!(w.join("collision").is_err());assert_eq!(std::fs::read(&user).unwrap(),b"user");assert!(w.cleanup().is_err());std::fs::remove_file(user).unwrap();w.cleanup().unwrap();}
 #[test]fn traversal_is_rejected_before_any_file_is_created(){let w=OwnedWork::create(None,"reservation-test").unwrap();assert!(w.join("../outside").is_err());assert_eq!(std::fs::read_dir(&w.path).unwrap().count(),0);w.cleanup().unwrap();}
}
