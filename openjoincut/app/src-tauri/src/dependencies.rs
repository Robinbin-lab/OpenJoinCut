//! Resolve dependencies for Finder-launched apps (which have a minimal PATH).
use std::path::PathBuf;

pub fn bundle_root() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent()?.parent().map(|p| p.to_path_buf())
}

pub fn ffmpeg() -> String {
    if let Ok(p) = std::env::var("FFMPEG") {
        if !p.trim().is_empty() { return p; }
    }
    let mut candidates = Vec::new();
    if let Some(contents) = bundle_root() {
        candidates.push(contents.join("Resources/bin/ffmpeg"));
    }
    #[cfg(target_os = "macos")]
    candidates.extend([PathBuf::from("/opt/homebrew/bin/ffmpeg"), PathBuf::from("/usr/local/bin/ffmpeg")]);
    candidates.into_iter().find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "ffmpeg".into())
}

pub fn mpv_candidates() -> Vec<String> {
    let mut paths = Vec::new();
    if let Ok(p) = std::env::var("OPENJOINCUT_MPV_DLL") { paths.push(p); }
    #[cfg(target_os = "macos")]
    {
        if let Some(contents) = bundle_root() {
            paths.push(contents.join("Frameworks/libmpv.dylib").to_string_lossy().into_owned());
        }
        paths.extend(["/opt/homebrew/lib/libmpv.dylib".into(), "/usr/local/lib/libmpv.dylib".into(), "libmpv.dylib".into()]);
    }
    #[cfg(target_os = "windows")]
    paths.push("libmpv-2.dll".into());
    #[cfg(all(unix, not(target_os = "macos")))]
    paths.push("libmpv.so.2".into());
    paths
}
