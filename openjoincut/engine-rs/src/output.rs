//! Output publication and explicit, non-recursive cleanup of registered files.
//! Dropping a StagedOutput performs NO filesystem operation.
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct Identity {
    device: u64,
    inode: u64,
    created: Option<u128>,
}
fn identity(path: &Path) -> std::io::Result<Identity> {
    let m = std::fs::symlink_metadata(path)?;
    if m.file_type().is_symlink() {
        return Err(std::io::Error::other("不接受符号链接"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(Identity {
            device: m.dev(),
            inode: m.ino(),
            created: None,
        })
    }
    #[cfg(not(unix))]
    {
        Ok(Identity {
            device: 0,
            inode: 0,
            created: m
                .created()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|t| t.as_nanos()),
        })
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct OwnedFile {
    name: String,
    identity: Identity,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Ownership {
    format: String,
    directory: Identity,
    files: Vec<OwnedFile>,
}
#[derive(Debug,Clone,Serialize,Deserialize)]
struct DestinationSnapshot {identity:Identity,bytes:u64,modified:Option<u128>}
fn destination_snapshot(path:&Path)->std::io::Result<DestinationSnapshot>{let m=std::fs::symlink_metadata(path)?;if !m.is_file(){return Err(std::io::Error::other("目标不是普通文件"));}Ok(DestinationSnapshot{identity:identity(path)?,bytes:m.len(),modified:m.modified().ok().and_then(|t|t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d|d.as_nanos())})}
impl PartialEq for DestinationSnapshot{fn eq(&self,other:&Self)->bool{self.identity==other.identity&&self.bytes==other.bytes&&self.modified==other.modified}}
#[derive(Debug,Clone,Serialize,Deserialize)]
struct Retained {
    destination: PathBuf,
    bytes: u64,
    #[serde(default)] published:Option<Identity>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupNotice {
    pub directory: String,
    pub message: String,
}
fn io(e: impl ToString) -> crate::MergeError {
    crate::MergeError::Io(e.to_string())
}
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && Path::new(name).components().count() == 1
        && Path::new(name)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        && !name.contains(['/', '\\'])
}

pub(crate) struct StagedOutput {
    folder: PathBuf,
    path: PathBuf,
    destination: PathBuf,
    ownership: Option<Ownership>,
    keep: bool,
    original_destination:Option<DestinationSnapshot>,
    publication_warning:Option<String>,
}

#[cfg(all(test,target_os="macos"))]
mod partial_cleanup_regression {
    use super::*;
    fn root()->PathBuf{let p=std::env::temp_dir().join(format!("cleanup-partial-{}",crate::control::nonce()));std::fs::create_dir(&p).unwrap();assert_eq!(crate::fs_policy::filesystem(&p).unwrap(),"apfs");p}
    #[test]#[cfg(unix)]
    fn metadata_name_directory_symlink_and_replaced_files_never_expand_cleanup_scope(){
        for kind in ["metadata","directory","symlink","replaced"]{
            let r=root();let dest=r.join("final.mp4");let mut s=StagedOutput::new(dest.to_str().unwrap()).unwrap();std::fs::write(s.path(),b"finished output").unwrap();let large=PathBuf::from(s.register_file("timing.mov").unwrap());std::fs::OpenOptions::new().write(true).open(&large).unwrap().set_len(1024*1024).unwrap();
            let replace=PathBuf::from(s.register_file("replace.tmp").unwrap());let hold=r.join("original-hold");let outside=r.join("outside");std::fs::write(&outside,b"outside must survive").unwrap();let unknown=s.directory().join(".DS_Store");
            match kind{"metadata"=>std::fs::write(&unknown,b"controlled metadata").unwrap(),"directory"=>{std::fs::create_dir(&unknown).unwrap();std::fs::write(unknown.join("keep"),b"unknown child").unwrap();},"symlink"=>std::os::unix::fs::symlink(&outside,&unknown).unwrap(),_=>{std::fs::rename(&replace,&hold).unwrap();std::fs::write(&replace,b"replacement must survive").unwrap();}}
            s.commit_new().unwrap();s.release();let final_id=identity(&dest).unwrap();let saved=s.path();let folder=s.directory().to_path_buf();assert!(s.cleanup().is_err());assert!(!large.exists());assert_eq!(std::fs::read(&dest).unwrap(),b"finished output");assert_eq!(identity(&dest).unwrap(),final_id);assert_eq!(std::fs::read(&outside).unwrap(),b"outside must survive");assert!(folder.join("completed.json").exists());assert!(folder.join("cleanup.json").exists());
            if kind=="metadata"{let remaining=std::fs::read_dir(&folder).unwrap().map(|e|e.unwrap().metadata().unwrap().len()).sum::<u64>();assert!(remaining<8192,"large registered intermediate still retained");eprintln!("APFS metadata cleanup: registered intermediate=1048576 bytes; remaining={remaining} bytes; output identity unchanged");}
            drop(s);let restored=StagedOutput::resume_cleanup(&saved,dest.to_str().unwrap()).unwrap();assert!(restored.cleanup().is_err());
            match kind{"directory"=>{assert_eq!(std::fs::read(unknown.join("keep")).unwrap(),b"unknown child");std::fs::remove_file(unknown.join("keep")).unwrap();std::fs::remove_dir(&unknown).unwrap();},"replaced"=>{assert_eq!(std::fs::read(&replace).unwrap(),b"replacement must survive");std::fs::remove_file(&replace).unwrap();std::fs::rename(&hold,&replace).unwrap();},_=>{std::fs::remove_file(&unknown).unwrap();}}
            restored.cleanup().unwrap();assert!(!folder.exists());std::fs::remove_file(dest).unwrap();std::fs::remove_file(outside).unwrap();std::fs::remove_dir(r).unwrap();
        }
    }
    #[test]#[cfg(unix)]
    fn replaced_task_directory_never_writes_or_deletes_outside(){
        let r=root();let dest=r.join("final.mp4");let mut s=StagedOutput::new(dest.to_str().unwrap()).unwrap();std::fs::write(s.path(),b"saved").unwrap();s.commit_new().unwrap();s.release();let old=r.join("original-task");let foreign=r.join("foreign");std::fs::create_dir(&foreign).unwrap();std::fs::write(foreign.join("keep"),b"outside").unwrap();std::fs::rename(s.directory(),&old).unwrap();std::os::unix::fs::symlink(&foreign,s.directory()).unwrap();assert!(s.cleanup().is_err());assert_eq!(std::fs::read(foreign.join("keep")).unwrap(),b"outside");assert_eq!(std::fs::read_dir(&foreign).unwrap().count(),1);assert_eq!(std::fs::read(&dest).unwrap(),b"saved");std::fs::remove_file(s.directory()).unwrap();std::fs::rename(old,s.directory()).unwrap();s.cleanup().unwrap();std::fs::remove_file(foreign.join("keep")).unwrap();std::fs::remove_dir(foreign).unwrap();std::fs::remove_file(dest).unwrap();std::fs::remove_dir(r).unwrap();
    }
    #[test]#[cfg(unix)]
    fn permission_failure_keeps_recovery_records_and_saved_output(){
        use std::os::unix::fs::PermissionsExt;
        let r=root();let dest=r.join("final.mp4");let mut s=StagedOutput::new(dest.to_str().unwrap()).unwrap();std::fs::write(s.path(),b"saved").unwrap();let intermediate=s.register_file("timing.mov").unwrap();s.commit_new().unwrap();s.release();std::fs::set_permissions(s.directory(),std::fs::Permissions::from_mode(0o500)).unwrap();assert!(s.cleanup().is_err());assert!(Path::new(&intermediate).exists());assert!(s.directory().join("completed.json").exists());std::fs::set_permissions(s.directory(),std::fs::Permissions::from_mode(0o700)).unwrap();s.cleanup().unwrap();assert_eq!(std::fs::read(&dest).unwrap(),b"saved");std::fs::remove_file(dest).unwrap();std::fs::remove_dir(r).unwrap();
    }
}
impl StagedOutput {
    pub fn new(destination: &str) -> Result<Self, crate::MergeError> {
        preflight(destination)?;
        let destination = PathBuf::from(destination);
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let original_destination=match std::fs::symlink_metadata(&destination){Ok(_)=>Some(destination_snapshot(&destination).map_err(io)?),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>None,Err(e)=>return Err(io(e))};
        let folder = crate::workdir::create(Some(parent), ".openjoincut-export-job")?;
        let name = format!(
            "result.{}",
            destination
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("mp4")
        );
        let path = folder.join(&name);
        let mut out = Self {
            folder: folder.clone(),
            path,
            original_destination,
            publication_warning:None,
            destination,
            ownership: Some(Ownership {
                format: "OpenJoinCut output ownership v1".into(),
                directory: identity(&folder).map_err(io)?,
                files: vec![],
            }),
            keep: false,
        };
        out.create_owned("cleanup.json")?;
        out.create_owned(&name)?;
        out.persist_ownership()?;
        Ok(out)
    }
    fn create_owned(&mut self, name: &str) -> Result<PathBuf, crate::MergeError> {
        if !safe_name(name) {
            return Err(io("暂存文件名称无效"));
        }
        let p = self.folder.join(name);
        let f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
            .map_err(io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(io)?;
        }
        self.ownership
            .as_mut()
            .ok_or_else(|| io("旧暂存目录缺少所有权记录"))?
            .files
            .push(OwnedFile {
                name: name.into(),
                identity: identity(&p).map_err(io)?,
            });
        Ok(p)
    }
    fn persist_ownership(&self) -> Result<(), crate::MergeError> {
        let o = self
            .ownership
            .as_ref()
            .ok_or_else(|| io("缺少暂存所有权记录"))?;
        let p = self.folder.join("cleanup.json");
        self.check_entry("cleanup.json")?;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(p)
            .map_err(io)?;
        f.write_all(&serde_json::to_vec(o).map_err(io)?)
            .and_then(|_| f.sync_all())
            .map_err(io)
    }
    fn check_entry(&self, name: &str) -> Result<(), crate::MergeError> {
        let entry = self
            .ownership
            .as_ref()
            .and_then(|o| o.files.iter().find(|f| f.name == name))
            .ok_or_else(|| io("文件未登记，未操作"))?;
        if identity(&self.folder.join(name)).map_err(io)? != entry.identity {
            return Err(io("已登记文件被替换，未删除或覆盖"));
        }
        Ok(())
    }
    pub fn register_file(&mut self, name: &str) -> Result<String, crate::MergeError> {
        let p = self.create_owned(name)?;
        self.persist_ownership()?;
        Ok(p.to_string_lossy().into_owned())
    }
    /// Called explicitly after our producer atomically replaces a reserved output.
    /// Never adopts a new/unregistered name or runs during cleanup/recovery.
    pub fn accept_written_file(&mut self, name: &str) -> Result<(), crate::MergeError> {
        let o = self
            .ownership
            .as_mut()
            .ok_or_else(|| io("缺少输出所有权记录"))?;
        if identity(&self.folder).map_err(io)? != o.directory {
            return Err(io("暂存目录已被替换"));
        }
        let f = o
            .files
            .iter_mut()
            .find(|f| f.name == name && name != "cleanup.json" && name != "completed.json")
            .ok_or_else(|| io("不能接管未登记文件"))?;
        let path = self.folder.join(name);
        if !std::fs::symlink_metadata(&path).map_err(io)?.is_file() {
            return Err(io("引擎输出不是普通文件"));
        }
        f.identity = identity(&path).map_err(io)?;
        self.persist_ownership()
    }
    pub fn directory(&self) -> &Path {
        &self.folder
    }
    pub fn path(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
    pub fn is_retained(&self) -> bool {
        self.keep
    }
    pub fn open_reserved_output(&self) -> Result<std::fs::File, crate::MergeError> {
        crate::fs_policy::ensure_mutation_allowed(&self.folder).map_err(io)?;
        self.check_entry(
            self.path
                .file_name()
                .unwrap()
                .to_str()
                .ok_or_else(|| io("暂存文件名无效"))?,
        )?;
        std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&self.path)
            .map_err(io)
    }
    pub fn commit(&mut self) -> Result<(), crate::MergeError> {
        crate::fs_policy::ensure_mutation_allowed(&self.folder).map_err(io)?;
        self.retain()?;
        let Some(expected)=self.original_destination.as_ref() else {return self.commit_new();};
        if destination_snapshot(&self.destination).map_err(io)?!=*expected{return Err(io("输出文件已变化，未替换；已完成成片保留，请选择新文件名"));}
        let bytes=std::fs::metadata(&self.path).map_err(io)?.len();
        #[cfg(target_os="macos")]{
            let generated=identity(&self.path).map_err(io)?;
            swap(&self.path,&self.destination).map_err(|e|io(format!("无法安全替换输出，请使用新文件名；成片已保留：{e}")))?;
            if destination_snapshot(&self.path).map_err(io)?!=*expected {
                if identity(&self.destination).ok()==Some(generated){let _=swap(&self.path,&self.destination);}
                return Err(io(format!("输出文件在提交时变化，未删除任何文件；保留位置：{}",self.folder.display())));
            }
            let name=self.path.file_name().unwrap().to_string_lossy().into_owned();
            if let Err(e)=self.accept_written_file(&name){self.publication_warning=Some(format!("成片已保存，替换记录待核对：{e}"));}
        }
        #[cfg(not(target_os="macos"))] replace(&self.path,&self.destination).map_err(io)?;
        self.record_published(bytes);Ok(())
    }
    fn record_published(&mut self,bytes:u64){
        let result=(||{let record=Retained{destination:self.destination.clone(),bytes,published:Some(identity(&self.destination).map_err(io)?)};self.write_record(&record)})();
        if let Err(e)=result{self.publication_warning=Some(format!("成片已保存，保存记录更新失败，临时文件保留：{e}"));}
    }
    fn write_record(&self,record:&Retained)->Result<(),crate::MergeError>{
        self.check_entry("completed.json")?;
        let mut f=std::fs::OpenOptions::new().write(true).truncate(true).open(self.folder.join("completed.json")).map_err(io)?;
        f.write_all(&serde_json::to_vec(record).map_err(io)?).and_then(|_|f.sync_all()).map_err(io)
    }
    pub fn retain(&mut self) -> Result<(), crate::MergeError> {
        crate::fs_policy::ensure_mutation_allowed(&self.folder).map_err(io)?;
        std::fs::File::open(&self.path)
            .and_then(|f| f.sync_all())
            .map_err(io)?;
        let bytes = std::fs::metadata(&self.path).map_err(io)?.len();
        if bytes == 0 {
            return Err(io("暂存成片为空，未提交"));
        }
        self.keep = true;
        let marker = self.folder.join("completed.json");
        if self.ownership.is_some() {
            if !self
                .ownership
                .as_ref()
                .unwrap()
                .files
                .iter()
                .any(|f| f.name == "completed.json")
            {
                self.create_owned("completed.json")?;
                self.persist_ownership()?;
            }
            self.check_entry("completed.json")?;
        } else if marker.is_symlink() {
            return Err(io("旧成片记录不可为符号链接"));
        }
        let record = Retained {
            destination: self.destination.clone(),
            bytes,
            published:None,
        };
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(marker)
            .map_err(io)?;
        f.write_all(&serde_json::to_vec(&record).map_err(io)?)
            .and_then(|_| f.sync_all())
            .map_err(io)
    }
    pub fn release(&mut self) {
        self.keep = false;
    }
    pub fn commit_new(&mut self) -> Result<(), crate::MergeError> {
        crate::fs_policy::ensure_mutation_allowed(&self.folder).map_err(io)?;
        let destination=self.destination.to_string_lossy().into_owned();
        self.commit_new_to(&destination)
    }
    pub fn commit_new_to(&mut self,destination:&str)->Result<(),crate::MergeError>{
        read_only_preflight(destination)?;
        if Path::new(destination).parent()!=self.destination.parent(){return Err(io("仅保存重试不能改变输出卷或目录"));}
        self.retain()?; // Until a save succeeds, persist the old stable destination.
        let bytes=std::fs::metadata(&self.path).map_err(io)?.len();
        rename_new(&self.path,Path::new(destination)).map_err(|e|io(format!("无法保存成片（不会覆盖已有文件）：{e}")))?;
        self.destination=destination.into();self.record_published(bytes);Ok(())
    }
    fn open_existing(path: &str, destination: &str) -> Result<Self, crate::MergeError> {
        let path = PathBuf::from(path);
        let destination = PathBuf::from(destination);
        let folder = path
            .parent()
            .ok_or_else(|| io("成片暂存路径无效"))?
            .to_path_buf();
        let valid = folder
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(".openjoincut-export-job_"))
            && path.file_stem().is_some_and(|n| n == "result")
            && path.extension() == destination.extension()
            && folder.parent() == destination.parent()
            && !folder.is_symlink()
            && !path.is_symlink();
        if !valid {
            return Err(io("成片暂存路径无效，未操作任何文件"));
        }
        let marker = folder.join("cleanup.json");
        let ownership = match std::fs::symlink_metadata(&marker) {
            Ok(_) => Some(crate::control::read_json::<Ownership>(&marker).map_err(io)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(io(e)),
        };
        let out = Self {
            folder,
            path,
            destination,
            ownership,
            keep: true,
            original_destination:None,
            publication_warning:None,
        };
        if let Some(o) = &out.ownership {
            let mut names = std::collections::HashSet::new();
            if o.format != "OpenJoinCut output ownership v1"
                || identity(&out.folder).map_err(io)? != o.directory
                || o.files
                    .iter()
                    .any(|f| !safe_name(&f.name) || !names.insert(&f.name))
                || !o.files.iter().any(|f| f.name == "cleanup.json")
            {
                return Err(io("输出清理记录无效，未删除文件"));
            }
            out.check_entry("cleanup.json")?;
        }
        Ok(out)
    }
    pub fn resume(path: &str, destination: &str) -> Result<Self, crate::MergeError> {
        let out = Self::open_existing(path, destination)?;
        let record: Retained = crate::control::read_json(&out.folder.join("completed.json"))
            .map_err(|e| io(format!("无法读取成片记录：{e}")))?;
        if record.destination != out.destination
            || std::fs::metadata(&out.path)
                .map_err(|e| io(format!("保留的成片不可用：{e}")))?
                .len()
                != record.bytes
            || record.bytes == 0
        {
            return Err(io("保留成片与记录不符，未重新转码"));
        }
        if out.ownership.is_some() {
            out.check_entry(
                out.path
                    .file_name()
                    .unwrap()
                    .to_str()
                    .ok_or_else(|| io("暂存文件名无效"))?,
            )?;
        }
        Ok(out)
    }
    /// Used only after this job's final output has already been verified.
    pub fn resume_cleanup(path: &str, destination: &str) -> Result<Self, crate::MergeError> {
        let mut out = Self::open_existing(path, destination)?;
        let record: Retained =
            crate::control::read_json(&out.folder.join("completed.json")).map_err(io)?;
        let expected = out
            .ownership
            .as_ref()
            .and_then(|o| {
                o.files
                    .iter()
                    .find(|f| f.name == out.path.file_name().unwrap().to_string_lossy())
            })
            .ok_or_else(|| io("旧暂存目录缺少所有权记录，需人工核对清理"))?;
        if std::fs::metadata(&out.destination).map_err(io)?.len() != record.bytes
            || identity(&out.destination).map_err(io)? != record.published.as_ref().unwrap_or(&expected.identity).clone()
        {
            return Err(io("最终成片身份不符，未清理暂存文件"));
        }
        out.keep = false;
        Ok(out)
    }
    /// SSD still owns its completed source; return attempts can be explicitly discarded.
    pub fn resume_return_cleanup(path: &str, destination: &str) -> Result<Self, crate::MergeError> {
        let mut out = Self::open_existing(path, destination)?;
        out.keep = false;
        Ok(out)
    }
    pub fn cleanup(&self) -> Result<(), crate::MergeError> {
        crate::fs_policy::ensure_mutation_allowed(&self.folder).map_err(io)?;
        if self.keep {
            return Err(io("已完成但尚未确认保存的成片必须保留"));
        }
        let o = self
            .ownership
            .as_ref()
            .ok_or_else(|| io("旧暂存目录缺少所有权清单，需人工核对清理"))?;
        if identity(&self.folder).map_err(io)? != o.directory {
            return Err(io("暂存目录身份已变化，未清理"));
        }
        self.check_entry("cleanup.json")?;
        // Unknown entries never become ours, including files named .DS_Store.
        // Reclaim independent registered media first, leaving recovery markers
        // intact whenever anything remains. No directory traversal or Drop I/O.
        let mut pending=Vec::new();
        for entry in std::fs::read_dir(&self.folder).map_err(io)? {
            let entry=entry.map_err(io)?;
            let name=entry.file_name();
            if !o.files.iter().any(|f| name.as_os_str()==std::ffi::OsStr::new(&f.name)) {
                pending.push(format!("未登记条目 {}",entry.file_name().to_string_lossy()));
            }
        }
        let mut reclaimed=0u64;
        for f in o.files.iter().filter(|f| f.name!="cleanup.json"&&f.name!="completed.json") {
            // Recheck the directory and each file immediately before unlinking.
            if identity(&self.folder).map_err(io)?!=o.directory {return Err(io("暂存目录身份已变化，停止清理"));}
            let p=self.folder.join(&f.name);
            match std::fs::symlink_metadata(&p) {
                Ok(m)=>{
                    if !m.is_file()||identity(&p).map_or(true,|id|id!=f.identity) {
                        pending.push(format!("登记文件身份或类型已变化 {}",f.name));continue;
                    }
                    match std::fs::remove_file(&p) {Ok(())=>reclaimed+=m.len(),Err(e)=>pending.push(format!("无法删除 {}：{e}",f.name))}
                }
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
                Err(e)=>pending.push(format!("无法检查 {}：{e}",f.name)),
            }
        }
        if !pending.is_empty(){return Err(io(format!("已回收 {reclaimed} 字节临时文件；保留{}。恢复记录保留，可重试清理",pending.join("；"))));}
        // The completed-output record is needed for restart/retry until all
        // other entries have gone. Never remove it on a partial cleanup.
        if identity(&self.folder).map_err(io)?!=o.directory{return Err(io("暂存目录身份已变化，停止清理"));}
        let mut completed_bytes=None;
        if o.files.iter().any(|f|f.name=="completed.json") {
            match std::fs::symlink_metadata(self.folder.join("completed.json")) {
                Ok(m)=>{self.check_entry("completed.json")?;if !m.is_file(){return Err(io("成片记录类型变化，未删除"));}completed_bytes=Some(std::fs::read(self.folder.join("completed.json")).map_err(io)?);std::fs::remove_file(self.folder.join("completed.json")).map_err(io)?;},
                Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(io(e)),
            }
        }
        // rmdir is deliberately non-recursive. A new/unknown file makes cleanup fail.
        if identity(&self.folder).map_err(io)?!=o.directory{return Err(io("暂存目录身份已变化，停止清理"));}
        let manifest = self.folder.join("cleanup.json");
        self.check_entry("cleanup.json")?;
        std::fs::remove_file(&manifest).map_err(io)?;
        if let Err(e) = std::fs::remove_dir(&self.folder) {
            if identity(&self.folder).map_or(true,|id|id!=o.directory){return Err(io("清理时任务目录身份发生变化，未重建任何记录"));}
            // Restore the ownership record only if its reserved name is still absent.
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&manifest)
            {
                let mut o = o.clone();
                if let Some(bytes)=completed_bytes.as_ref(){
                    if let Ok(mut marker)=std::fs::OpenOptions::new().write(true).create_new(true).open(self.folder.join("completed.json")){
                        if marker.write_all(bytes).and_then(|_|marker.sync_all()).is_ok(){
                            if let Ok(id)=identity(&self.folder.join("completed.json")){if let Some(entry)=o.files.iter_mut().find(|e|e.name=="completed.json"){entry.identity=id;}}
                        }
                    }
                }
                if let Ok(id) = identity(&manifest) {
                    if let Some(x) = o.files.iter_mut().find(|x| x.name == "cleanup.json") {
                        x.identity = id;
                    }
                    let _ = serde_json::to_writer(&mut f, &o);
                    let _ = f.sync_all();
                }
            }
            return Err(io(e));
        }
        Ok(())
    }
    pub fn cleanup_after_save(&self) -> Option<CleanupNotice> {
        if let Some(message)=self.publication_warning.as_ref(){return Some(CleanupNotice{directory:self.folder.to_string_lossy().into_owned(),message:message.clone()});}
        self.cleanup().err().map(|e| CleanupNotice {
            directory: self.folder.to_string_lossy().into_owned(),
            message: format!("成片已完成，临时文件待清理：{e}"),
        })
    }
}

#[derive(Debug, Serialize)]
pub struct ReadOnlyCheck {
    pub parent_exists: bool,
    pub filesystem: String,
    pub write_probe_performed: bool,
    pub execution_allowed: bool,
}
/// Metadata/permission checks only. Never creates a directory or writes a probe.
pub(crate) fn read_only_preflight(destination: &str) -> Result<ReadOnlyCheck, crate::MergeError> {
    let p = Path::new(destination);
    crate::names::validate(p).map_err(io)?;
    let parent = p
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let existing = crate::fs_policy::existing_parent(parent).map_err(io)?;
    if std::fs::metadata(&existing)
        .map_err(io)?
        .permissions()
        .readonly()
    {
        return Err(io("输出目录只读；未执行写入探测"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(existing.as_os_str().as_bytes()).map_err(io)?;
        if unsafe { libc::access(c.as_ptr(), libc::W_OK | libc::X_OK) } != 0 {
            return Err(io(format!(
                "输出目录权限检查失败：{}；未执行写入探测",
                std::io::Error::last_os_error()
            )));
        }
    }
    let filesystem = crate::fs_policy::filesystem(&existing).map_err(io)?;
    Ok(ReadOnlyCheck {
        parent_exists: parent.is_dir(),
        execution_allowed: crate::fs_policy::execution_allowed(&filesystem),
        filesystem,
        write_probe_performed: false,
    })
}
pub(crate) fn preflight(destination: &str) -> Result<(), crate::MergeError> {
    let check = read_only_preflight(destination)?;
    let _ = check;
    crate::fs_policy::ensure_mutation_allowed(
        Path::new(destination).parent().unwrap_or(Path::new(".")),
    )
    .map_err(io)
}
#[cfg(target_os="macos")]
fn swap(a:&Path,b:&Path)->std::io::Result<()>{
 use std::os::unix::ffi::OsStrExt;let a=std::ffi::CString::new(a.as_os_str().as_bytes())?;let b=std::ffi::CString::new(b.as_os_str().as_bytes())?;
 unsafe extern "C"{fn renamex_np(a:*const std::ffi::c_char,b:*const std::ffi::c_char,flags:u32)->i32;}
 if unsafe{renamex_np(a.as_ptr(),b.as_ptr(),2)}==0{Ok(())}else{Err(std::io::Error::last_os_error())}
}
#[cfg(target_os = "macos")]
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let a = std::ffi::CString::new(from.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(to.as_os_str().as_bytes())?;
    unsafe extern "C" {
        fn renamex_np(a: *const std::ffi::c_char, b: *const std::ffi::c_char, flags: u32) -> i32;
    }
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 4) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.kind() != std::io::ErrorKind::Unsupported && error.raw_os_error() != Some(45) {
        return Err(error);
    }
    // Third-party NTFS and some removable filesystems lack RENAME_EXCL.
    // A hard link is fast and exclusive when supported. Otherwise create_new
    // reserves the final name atomically and copies bytes without overwriting.
    match std::fs::hard_link(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => copy_new(from, to),
    }
}
fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let mut source = std::fs::File::open(from)?;
    let mut dest = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    let result = std::io::copy(&mut source, &mut dest)
        .and_then(|_| dest.flush())
        .and_then(|_| dest.sync_all());
    if result.is_err() {
        // Only remove the partial file we created; never delete a replacement.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if dest
                .metadata()
                .ok()
                .zip(std::fs::symlink_metadata(to).ok())
                .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino())
            {
                let _ = std::fs::remove_file(to);
            }
        }
    }
    result
}
#[cfg(target_os = "windows")]
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    // Windows rename fails when the destination exists.
    std::fs::rename(from, to)
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::hard_link(from, to)
}
#[cfg(not(any(target_os = "windows",target_os="macos")))]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}
#[cfg(target_os = "windows")]
fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(a: *const u16, b: *const u16, flags: u32) -> i32;
    }
    let a: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let b: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 9) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(crate) fn protect_inputs<'a>(
    output: &str,
    inputs: impl IntoIterator<Item = &'a str>,
) -> Result<(), crate::MergeError> {
    let Ok(destination) = std::fs::canonicalize(output) else {
        return Ok(());
    };
    for input in inputs {
        let same_path = std::fs::canonicalize(input).is_ok_and(|p| p == destination);
        #[cfg(unix)]
        let same_file = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(input)
                .ok()
                .zip(std::fs::metadata(output).ok())
                .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino())
        };
        #[cfg(not(unix))]
        let same_file = false;
        if same_path || same_file {
            return Err(crate::MergeError::Io(
                "输出不能覆盖源文件，请选择新的文件名".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn exclusive_copy_never_replaces_a_file_or_symlink() {
        let root = crate::workdir::create(None, "exclusive-copy-test").unwrap();
        let a = root.join("a");
        let b = root.join("b");
        std::fs::write(&a, b"complete output").unwrap();
        super::copy_new(&a, &b).unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        std::fs::write(&a, b"different").unwrap();
        assert!(super::copy_new(&a, &b).is_err());
        assert_eq!(std::fs::read(&b).unwrap(), b"complete output");
        #[cfg(unix)]
        {
            let link = root.join("link");
            std::os::unix::fs::symlink(&b, &link).unwrap();
            assert!(super::copy_new(&a, &link).is_err());
            assert_eq!(std::fs::read(&b).unwrap(), b"complete output");
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn retained_output_requires_matching_marker_and_preserves_bytes() {
        let root = crate::workdir::create(None, "retained-marker-test").unwrap();
        let target = root.join("out.mp4");
        let mut stage = super::StagedOutput::new(target.to_str().unwrap()).unwrap();
        std::fs::write(stage.path(), b"complete media").unwrap();
        stage.retain().unwrap();
        let path = stage.path();
        drop(stage);
        assert!(
            super::StagedOutput::resume(&path, root.join("other.mp4").to_str().unwrap()).is_err()
        );
        let mut resumed = super::StagedOutput::resume(&path, target.to_str().unwrap()).unwrap();
        resumed.commit_new().unwrap();
        resumed.release();
        resumed.cleanup().unwrap();
        drop(resumed);
        assert_eq!(std::fs::read(target).unwrap(), b"complete media");
        assert!(!std::path::Path::new(&path).exists());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rejects_source_and_hard_link_without_changing_bytes() {
        let root = crate::workdir::create(None, "ob_source_guard").unwrap();
        let input = root.join("source.mp4");
        let alias = root.join("alias.mp4");
        std::fs::write(&input, b"original media").unwrap();
        std::fs::hard_link(&input, &alias).unwrap();
        let input = input.to_string_lossy();
        assert!(super::protect_inputs(&input, [input.as_ref()]).is_err());
        #[cfg(unix)]
        assert!(super::protect_inputs(&alias.to_string_lossy(), [input.as_ref()]).is_err());
        assert_eq!(std::fs::read(input.as_ref()).unwrap(), b"original media");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod explicit_cleanup_tests {
    use super::*;
    fn root() -> PathBuf {
        crate::workdir::create(None, "output-safety-unit").unwrap()
    }
    #[test]
    fn scope_exit_and_unwind_never_remove_files() {
        let root = root();
        let dest = root.join("final.mp4");
        let path;
        {
            let stage = StagedOutput::new(dest.to_str().unwrap()).unwrap();
            path = stage.path();
            std::fs::write(&path, b"partial").unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), b"partial");
        let mut cleanup =
            StagedOutput::resume_return_cleanup(&path, dest.to_str().unwrap()).unwrap();
        cleanup.release();
        cleanup.cleanup().unwrap();
        let marker = root.join("unwind-path.txt");
        let _ = std::panic::catch_unwind(|| {
            let stage = StagedOutput::new(dest.to_str().unwrap()).unwrap();
            std::fs::write(&marker, stage.path()).unwrap();
            panic!("synthetic unwind");
        });
        let path = std::fs::read_to_string(&marker).unwrap();
        assert!(Path::new(&path).exists());
        StagedOutput::resume_return_cleanup(&path, dest.to_str().unwrap())
            .unwrap()
            .cleanup()
            .unwrap();
        std::fs::remove_file(marker).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn successful_publication_keeps_unknown_files_and_supports_cleanup_only() {
        let root = root();
        let dest = root.join("final.mp4");
        let mut stage = StagedOutput::new(dest.to_str().unwrap()).unwrap();
        let path = stage.path();
        std::fs::write(&path, b"complete media").unwrap();
        let user = stage.directory().join("user-data.txt");
        std::fs::write(&user, b"must keep").unwrap();
        stage.commit_new().unwrap();
        stage.release();
        let notice = stage.cleanup_after_save().unwrap();
        assert!(notice.message.contains("待清理"));
        assert_eq!(std::fs::read(&dest).unwrap(), b"complete media");
        assert_eq!(std::fs::read(&user).unwrap(), b"must keep");
        drop(stage);
        std::fs::remove_file(user).unwrap();
        StagedOutput::resume_cleanup(&path, dest.to_str().unwrap())
            .unwrap()
            .cleanup()
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"complete media");
        std::fs::remove_file(dest).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn replaced_file_and_unlisted_directory_are_never_removed() {
        let root = root();
        let dest = root.join("final.mp4");
        let mut stage = StagedOutput::new(dest.to_str().unwrap()).unwrap();
        let extra = PathBuf::from(stage.register_file("extra.tmp").unwrap());
        let old = root.join("original-extra");
        std::fs::rename(&extra, &old).unwrap();
        std::fs::write(&extra, b"replacement from user").unwrap();
        assert!(stage.cleanup().is_err());
        assert_eq!(std::fs::read(&extra).unwrap(), b"replacement from user");
        std::fs::remove_file(&extra).unwrap();
        std::fs::rename(&old, &extra).unwrap();
        let dir = stage.directory().join("unknown");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("keep"), b"user data").unwrap();
        assert!(stage.cleanup().is_err());
        assert_eq!(std::fs::read(dir.join("keep")).unwrap(), b"user data");
        std::fs::remove_file(dir.join("keep")).unwrap();
        std::fs::remove_dir(dir).unwrap();
        stage.cleanup().unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn forged_manifest_cannot_expand_cleanup_scope() {
        let root = root();
        let dest = root.join("final.mp4");
        let stage = StagedOutput::new(dest.to_str().unwrap()).unwrap();
        let outside = root.join("outside");
        std::fs::write(&outside, b"keep").unwrap();
        let p = stage.directory().join("cleanup.json");
        let mut record: Ownership = crate::control::read_json(&p).unwrap();
        record.files.push(OwnedFile {
            name: "../outside".into(),
            identity: identity(&outside).unwrap(),
        });
        std::fs::write(&p, serde_json::to_vec(&record).unwrap()).unwrap();
        assert!(
            StagedOutput::resume_return_cleanup(&stage.path(), dest.to_str().unwrap()).is_err()
        );
        assert_eq!(std::fs::read(&outside).unwrap(), b"keep");
        stage.persist_ownership().unwrap();
        stage.cleanup().unwrap();
        std::fs::remove_file(outside).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn legacy_completed_file_can_save_but_is_not_automatically_adopted_for_cleanup() {
        let root = root();
        let dest = root.join("final.mp4");
        let folder = crate::workdir::create(Some(&root), ".openjoincut-export-job").unwrap();
        let file = folder.join("result.mp4");
        std::fs::write(&file, b"legacy complete").unwrap();
        std::fs::write(
            folder.join("completed.json"),
            serde_json::to_vec(&Retained {
                destination: dest.clone(),
                bytes: 15,
                published:None,
            })
            .unwrap(),
        )
        .unwrap();
        let mut stage =
            StagedOutput::resume(file.to_str().unwrap(), dest.to_str().unwrap()).unwrap();
        stage.commit_new().unwrap();
        stage.release();
        assert!(stage.cleanup_after_save().is_some());
        assert_eq!(std::fs::read(&dest).unwrap(), b"legacy complete");
        assert!(folder.join("completed.json").exists());
        std::fs::remove_file(folder.join("completed.json")).unwrap();
        std::fs::remove_dir(folder).unwrap();
        std::fs::remove_file(dest).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn read_only_preflight_does_not_create_output_tree() {
        let root = root();
        let dest = root.join("absent/nested/result.mp4");
        let before = std::fs::metadata(&root).unwrap().modified().unwrap();
        let check = read_only_preflight(dest.to_str().unwrap()).unwrap();
        assert!(!check.parent_exists && !check.write_probe_performed);
        assert!(!root.join("absent").exists());
        assert_eq!(
            std::fs::metadata(&root).unwrap().modified().unwrap(),
            before
        );
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn producer_replacement_requires_explicit_registration_and_later_replacement_is_rejected() {
        let root = root();
        let dest = root.join("final.mp4");
        let mut stage = StagedOutput::new(dest.to_str().unwrap()).unwrap();
        let producer = root.join("produced.mp4");
        std::fs::write(&producer, b"completed producer output").unwrap();
        std::fs::rename(&producer, stage.path()).unwrap();
        stage.accept_written_file("result.mp4").unwrap();
        let original = root.join("original-produced.mp4");
        std::fs::rename(stage.path(), &original).unwrap();
        std::fs::write(stage.path(), b"user replacement").unwrap();
        assert!(stage.cleanup().is_err());
        assert_eq!(std::fs::read(stage.path()).unwrap(), b"user replacement");
        std::fs::remove_file(stage.path()).unwrap();
        std::fs::rename(original, stage.path()).unwrap();
        stage.cleanup().unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}

pub(crate) fn available_destination(path:&str)->String {
 let p=Path::new(path);let stem=p.file_stem().unwrap_or_default().to_string_lossy();let ext=p.extension().unwrap_or_default().to_string_lossy();
 let mut candidate=p.to_path_buf();let mut n=2;
 while std::fs::symlink_metadata(&candidate).is_ok(){candidate=p.with_file_name(crate::names::fit(&stem,&format!(" ({n}).{ext}")));n+=1;}
 candidate.to_string_lossy().into_owned()
}
impl StagedOutput {
 pub fn destination(&self)->&str{self.destination.to_str().unwrap_or("")}
 pub fn promote_registered(&mut self,name:&str)->Result<(),crate::MergeError>{
  if !safe_name(name)||name=="cleanup.json"||name=="completed.json"||name=="save-recovery.json"{return Err(io("无效修复候选名称"));}
  self.check_entry(name)?;self.check_entry(self.path.file_name().unwrap().to_str().unwrap())?;
  let directory=self.ownership.as_ref().ok_or_else(||io("缺少所有权记录"))?.directory.clone();
  if identity(&self.folder).map_err(io)?!=directory{return Err(io("任务目录身份变化，修复文件已保留"));}
  std::fs::rename(self.folder.join(name),&self.path).map_err(io)?;
  self.accept_written_file(&self.path.file_name().unwrap().to_string_lossy().into_owned())?;
  Ok(())
 }
 pub fn save_recovery(&mut self,name:&str,expected:&crate::output_check::Expected,inputs:&[String],report:&crate::diagnostics::OperationReport)->Result<(),crate::MergeError>{
  self.check_entry(name)?;self.retain()?;
  let record=crate::save_recovery::Recovery{candidate:name.into(),expected:expected.clone(),inputs:inputs.into(),report:report.clone(),identity:identity(&self.folder.join(name)).map_err(io)?,bytes:std::fs::metadata(self.folder.join(name)).map_err(io)?.len()};
  let bytes=serde_json::to_vec(&record).map_err(io)?;
  if bytes.len()>2*1024*1024{return Err(io("保存恢复记录过大，成片已保留"));}
  let p=if self.ownership.as_ref().is_some_and(|o|o.files.iter().any(|f|f.name=="save-recovery.json")){self.check_entry("save-recovery.json")?;self.folder.join("save-recovery.json")}else{PathBuf::from(self.register_file("save-recovery.json")?)};
  let mut f=std::fs::OpenOptions::new().write(true).truncate(true).open(p).map_err(io)?;f.write_all(&bytes).and_then(|_|f.sync_all()).map_err(io)
 }
 pub fn resume_save(path:&str)->Result<(Self,crate::save_recovery::Recovery),crate::MergeError>{
  let folder=Path::new(path).parent().ok_or_else(||io("无效保存恢复路径"))?;
  let marker:Retained=crate::control::read_json(&folder.join("completed.json")).map_err(io)?;
  let mut out=Self::open_existing(path,marker.destination.to_str().ok_or_else(||io("输出路径无效"))?)?;
  out.check_entry("completed.json")?;out.check_entry("save-recovery.json")?;
  let p=folder.join("save-recovery.json");if std::fs::metadata(&p).map_err(io)?.len()>2*1024*1024{return Err(io("保存恢复记录过大"));}
  let record:crate::save_recovery::Recovery=crate::control::read_json(&p).map_err(io)?;
  if record.inputs.is_empty()||record.inputs.len()>1000||!safe_name(&record.candidate){return Err(io("保存恢复记录无效"));}
  // A published result may remain after a crash before the queue journal update.
  if let Some(published)=marker.published {if identity(&out.destination).map_err(io)?==published&&std::fs::metadata(&out.destination).map_err(io)?.len()==marker.bytes{out.keep=false;return Err(io("成片已保存；请使用清理恢复入口，未重复发布"));}}
  Ok((out,record))
 }
 pub fn recovery_candidate(&self,r:&crate::save_recovery::Recovery)->Result<String,crate::MergeError>{
  for name in [&r.candidate,self.path.file_name().unwrap().to_str().unwrap()]{
   let p=self.folder.join(name);if self.check_entry(name).is_ok()&&identity(&p).ok()==Some(r.identity.clone())&&std::fs::metadata(&p).map(|m|m.len()).ok()==Some(r.bytes){return Ok(p.to_string_lossy().into_owned());}
  }
  Err(io("修复候选身份或大小变化，未重新编码或删除"))
 }
}
#[cfg(all(test,target_os="macos"))]mod publication_regression {
 use super::*;
 fn root()->PathBuf{let r=crate::workdir::create(None,"publication-regression").unwrap();assert_eq!(crate::fs_policy::filesystem(&r).unwrap(),"apfs");r}
 #[test]fn a_late_destination_or_changed_approved_target_is_never_deleted(){
  for existing in [false,true]{let r=root();let dst=r.join("final.mp4");if existing{std::fs::write(&dst,b"approved earlier").unwrap();}let mut stage=StagedOutput::new(dst.to_str().unwrap()).unwrap();std::fs::write(stage.path(),b"new output").unwrap();std::fs::write(&dst,b"foreign file changed during encode").unwrap();assert!(stage.commit().is_err());assert_eq!(std::fs::read(&dst).unwrap(),b"foreign file changed during encode");assert_eq!(std::fs::read(stage.path()).unwrap(),b"new output");stage.release();stage.cleanup().unwrap();std::fs::remove_file(dst).unwrap();std::fs::remove_dir(r).unwrap();}
 }
 #[test]fn cleanup_uses_published_identity_after_copy_and_approved_exchange(){
  for copy in [true,false]{let r=root();let dst=r.join("final.mp4");if !copy{std::fs::write(&dst,b"approved old output").unwrap();}let mut stage=StagedOutput::new(dst.to_str().unwrap()).unwrap();std::fs::write(stage.path(),b"complete new output").unwrap();let saved=stage.path();
   if copy{stage.retain().unwrap();copy_new(Path::new(&saved),&dst).unwrap();stage.record_published(19);}else{stage.commit().unwrap();}
   let final_id=identity(&dst).unwrap();let unknown=stage.folder.join(".DS_Store");std::fs::write(&unknown,b"fixture").unwrap();stage.release();assert!(stage.cleanup().is_err());drop(stage);
   let recovered=StagedOutput::resume_cleanup(&saved,dst.to_str().unwrap()).unwrap();assert!(recovered.cleanup().is_err());std::fs::remove_file(unknown).unwrap();recovered.cleanup().unwrap();assert_eq!(identity(&dst).unwrap(),final_id);assert_eq!(std::fs::read(&dst).unwrap(),b"complete new output");std::fs::remove_file(dst).unwrap();std::fs::remove_dir(r).unwrap();
  }
 }
}
