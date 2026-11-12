//! Ordinary output follows actual permissions and exclusive-save capabilities.
//! APFS-only policy applies to unaccepted SSD staging, not normal product output.
//! Filesystem discovery never writes a probe file or attempts a mount change.
use std::path::{Path, PathBuf};

pub(crate) fn existing_parent(path: &Path) -> Result<PathBuf, String> {
    let mut p = path.to_path_buf();
    loop {
        match std::fs::metadata(&p) {
            Ok(m) if m.is_dir() => return Ok(p),
            Ok(_) => return Err(format!("目录路径包含普通文件：{}", p.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !p.pop() {
                    return Err("找不到现有父目录".into());
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

pub(crate) fn filesystem(path: &Path) -> Result<String, String> {
    let parent = existing_parent(path)?;
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let path =
            std::ffi::CString::new(parent.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let mut value = std::mem::MaybeUninit::<libc::statfs>::uninit();
        if unsafe { libc::statfs(path.as_ptr(), value.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let value = unsafe { value.assume_init() };
        return Ok(
            unsafe { std::ffi::CStr::from_ptr(value.f_fstypename.as_ptr()) }
                .to_string_lossy()
                .into_owned(),
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = parent;
        Ok("platform-native-unverified".into())
    }
}

/// Resolve the path without performing a write probe. Filesystem names are not
/// an ordinary-output denylist; actual permission/save errors remain authoritative.
pub fn ensure_mutation_allowed(path: &Path) -> Result<(), String> {
    existing_parent(path)?;
    Ok(())
}

pub(crate) fn execution_allowed(_filesystem: &str) -> bool { true }

pub(crate) fn staging_filesystem_allowed(filesystem: &str) -> bool {
    !cfg!(target_os="macos") || filesystem=="apfs"
}
/// Retain the old staging restriction without blocking ordinary direct output.
pub(crate) fn ensure_staging_allowed(path:&Path)->Result<(),String>{
    if !staging_filesystem_allowed(&filesystem(path)?) {
        return Err("SSD 中转的非 APFS 工作、回传和清理尚未验收，保持暂停；普通直接输出不受此中转限制".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn ordinary_output_is_not_denied_by_filesystem_name() {
        for name in ["apfs","ntfs","ufsd_NTFS","fskit","exfat","unknown"] {
            assert!(super::execution_allowed(name));
        }
    }
    #[test]
    fn staging_keeps_its_previous_scope() {
        assert!(super::staging_filesystem_allowed("apfs"));
        if cfg!(target_os="macos") {
            for name in ["ntfs","ufsd_NTFS","fskit","exfat","unknown"] {
                assert!(!super::staging_filesystem_allowed(name));
            }
        }
    }
}
