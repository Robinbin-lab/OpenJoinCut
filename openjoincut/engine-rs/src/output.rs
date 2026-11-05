//! Never overwrite an input, including symlink and hard-link aliases.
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
