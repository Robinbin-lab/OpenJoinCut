//! Never overwrite an input, including symlink and hard-link aliases.
use std::path::{Path,PathBuf};

/// Every route commits a completed export atomically; cancellation/fallback must
/// never replace a previous result with a partial encoder output.
pub(crate) struct StagedOutput { folder:PathBuf, path:PathBuf, destination:PathBuf }
impl StagedOutput {
    pub fn new(destination:&str)->Result<Self,crate::MergeError>{
        let destination=PathBuf::from(destination);
        let parent=destination.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let folder=crate::workdir::create(Some(parent),".openjoincut-export-job")?;
        let path=folder.join(format!("result.{}",destination.extension().and_then(|e|e.to_str()).unwrap_or("mp4")));
        Ok(Self{folder,path,destination})
    }
    pub fn path(&self)->String{self.path.to_string_lossy().into_owned()}
    pub fn commit(&self)->Result<(),crate::MergeError>{
        std::fs::File::open(&self.path).and_then(|f|f.sync_all()).map_err(|e|crate::MergeError::Io(e.to_string()))?;
        replace(&self.path,&self.destination).map_err(|e|crate::MergeError::Io(e.to_string()))
    }
}
impl Drop for StagedOutput{fn drop(&mut self){let _=std::fs::remove_dir_all(&self.folder);}}
#[cfg(not(target_os="windows"))]
fn replace(from:&Path,to:&Path)->std::io::Result<()>{std::fs::rename(from,to)}
#[cfg(target_os="windows")]
fn replace(from:&Path,to:&Path)->std::io::Result<()>{
    use std::os::windows::ffi::OsStrExt;
    #[link(name="kernel32")] extern "system"{fn MoveFileExW(a:*const u16,b:*const u16,flags:u32)->i32;}
    let a:Vec<u16>=from.as_os_str().encode_wide().chain(Some(0)).collect();let b:Vec<u16>=to.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe{MoveFileExW(a.as_ptr(),b.as_ptr(),9)}==0{Err(std::io::Error::last_os_error())}else{Ok(())}
}

pub(crate) fn protect_inputs<'a>(output: &str, inputs: impl IntoIterator<Item = &'a str>) -> Result<(), crate::MergeError> {
    let Ok(destination) = std::fs::canonicalize(output) else { return Ok(()) };
    for input in inputs {
        let same_path = std::fs::canonicalize(input).is_ok_and(|p| p == destination);
        #[cfg(unix)]
        let same_file = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(input).ok().zip(std::fs::metadata(output).ok())
                .is_some_and(|(a, b)| a.dev() == b.dev() && a.ino() == b.ino())
        };
        #[cfg(not(unix))]
        let same_file = false;
        if same_path || same_file {
            return Err(crate::MergeError::Io("输出不能覆盖源文件，请选择新的文件名".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
