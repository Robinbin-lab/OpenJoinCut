//! Temporary restriction for this review branch: macOS mutations are APFS-only.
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

pub fn ensure_mutation_allowed(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if filesystem(path)? != "apfs" {
        return Err("本测试分支仅允许在 APFS 上写入和清理；NTFS 及其他文件系统的输出暂时阻断，未执行写入探测".into());
    }
    Ok(())
}

pub(crate) fn execution_allowed(filesystem: &str) -> bool {
    !cfg!(target_os = "macos") || filesystem == "apfs"
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn policy_checks_names_without_probing_other_volumes() {
        assert!(super::execution_allowed("apfs"));
        for name in ["ntfs", "ufsd_NTFS", "fskit", "exfat", "unknown"] {
            assert!(!super::execution_allowed(name));
        }
    }
}
