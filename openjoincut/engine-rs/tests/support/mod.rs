//! Development-only filesystem guard. Never part of normal App output policy.
pub fn require_apfs(path:&std::path::Path)->Result<(),String>{
    #[cfg(target_os="macos")]{
        use std::os::unix::ffi::OsStrExt;
        let mut parent=path.to_path_buf();
        while !parent.exists(){if !parent.pop(){return Err("No existing test parent".into());}}
        let name=std::ffi::CString::new(parent.as_os_str().as_bytes()).map_err(|e|e.to_string())?;
        let mut fs=std::mem::MaybeUninit::<libc::statfs>::uninit();
        if unsafe{libc::statfs(name.as_ptr(),fs.as_mut_ptr())}!=0{return Err(std::io::Error::last_os_error().to_string());}
        let fs=unsafe{fs.assume_init()};let kind=unsafe{std::ffi::CStr::from_ptr(fs.f_fstypename.as_ptr())};
        if kind.to_bytes()!=b"apfs"{return Err("Refusing development test writes or cleanup outside APFS".into());}
    }
    #[cfg(not(target_os="macos"))]let _=path;
    Ok(())
}
