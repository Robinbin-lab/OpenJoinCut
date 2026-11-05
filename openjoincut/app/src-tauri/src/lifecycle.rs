//! Keep AppKit termination on the same project-save and renderer-cleanup path.
#[cfg(target_os = "macos")]
pub fn install(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::OnceLock;
    static APP: OnceLock<tauri::AppHandle> = OnceLock::new();
    extern "C" fn request_exit() {
        if let Some(app) = APP.get() { app.exit(0); }
    }
    extern "C" { fn ob_install_exit_guard(callback: extern "C" fn()) -> i32; }
    APP.set(app.handle().clone()).map_err(|_| "退出保护重复初始化")?;
    if unsafe { ob_install_exit_guard(request_exit) } == 0 {
        return Err("无法安装 macOS 工程退出保护".into());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn install(_: &tauri::App) -> Result<(), Box<dyn std::error::Error>> { Ok(()) }
