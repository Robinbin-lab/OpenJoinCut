//! Output publication and explicit, non-recursive cleanup of registered files.
//! Dropping a StagedOutput performs NO filesystem operation.
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Identity {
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
#[derive(Serialize, Deserialize)]
struct Retained {
    destination: PathBuf,
    bytes: u64,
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
}
impl StagedOutput {
    pub fn new(destination: &str) -> Result<Self, crate::MergeError> {
        preflight(destination)?;
        let destination = PathBuf::from(destination);
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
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
        replace(&self.path, &self.destination).map_err(io)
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
        self.retain()?;
        rename_new(&self.path, &self.destination)
            .map_err(|e| io(format!("无法保存成片（不会覆盖已有文件）：{e}")))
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
            || identity(&out.destination).map_err(io)? != expected.identity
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
    pub fn set_destination(&mut self, path: &str) {
        self.destination = path.into();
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
        // Validate the complete flat directory before deleting a single file.
        for entry in std::fs::read_dir(&self.folder).map_err(io)? {
            let entry = entry.map_err(io)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !o.files.iter().any(|f| f.name == name) {
                return Err(io(format!(
                    "发现未登记文件或目录 {name}，已保留，未递归删除"
                )));
            }
            self.check_entry(&name)?;
            if !entry.file_type().map_err(io)?.is_file() {
                return Err(io("登记路径已变成目录或链接，未清理"));
            }
        }
        for f in o.files.iter().filter(|f| f.name != "cleanup.json") {
            let p = self.folder.join(&f.name);
            match std::fs::symlink_metadata(&p) {
                Ok(_) => {
                    self.check_entry(&f.name)?;
                    std::fs::remove_file(p).map_err(io)?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io(e)),
            }
        }
        // rmdir is deliberately non-recursive. A new/unknown file makes cleanup fail.
        let manifest = self.folder.join("cleanup.json");
        self.check_entry("cleanup.json")?;
        std::fs::remove_file(&manifest).map_err(io)?;
        if let Err(e) = std::fs::remove_dir(&self.folder) {
            // Restore the ownership record only if its reserved name is still absent.
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&manifest)
            {
                let mut o = o.clone();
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
#[cfg(not(target_os = "windows"))]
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
