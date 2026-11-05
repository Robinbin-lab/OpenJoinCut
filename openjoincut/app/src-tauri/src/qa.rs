//! Opt-in local validation hooks. File access is confined to OPENJOINCUT_QA_DIR.
//! Normal builds do not compile the hook implementation or injected test script.
use serde_json::{json, Value};
use tauri::{Manager, State};
use crate::AppState;

fn root() -> Result<std::path::PathBuf, String> {
    let path = std::env::var_os("OPENJOINCUT_QA_DIR").ok_or("QA directory not configured")?;
    std::fs::canonicalize(path).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn qa_config() -> Result<Value, String> {
    let root = root()?;
    Ok(json!({"root": root, "ffmpeg": crate::ffmpeg_bin(), "version": env!("CARGO_PKG_VERSION")}))
}

fn output(name: &str) -> Result<std::path::PathBuf, String> {
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        return Err("QA output must be a basename".into());
    }
    Ok(root()?.join(name))
}

#[tauri::command]
pub(crate) async fn qa_save_report(report: Value) -> Result<(), String> {
    std::fs::write(output("report.json")?, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn qa_native_snapshot(state: State<'_, AppState>, name: String) -> Result<Value, String> {
    let path = output(&name)?;
    let slot = state.preview_window.lock().map_err(|_| "state lock")?;
    let view = slot.as_ref().ok_or("preview not created")?;
    #[cfg(target_os = "macos")]
    {
        let (frames, visible) = view.snapshot(&path.to_string_lossy())?;
        Ok(json!({"path": path, "rendered_frames": frames, "visible": visible}))
    }
    #[cfg(not(target_os = "macos"))]
    Err("Mac QA only".into())
}

#[tauri::command]
pub(crate) async fn qa_resize(app: tauri::AppHandle, width: f64, height: f64) -> Result<(), String> {
    app.get_webview_window("main").ok_or("window missing")?
        .set_size(tauri::LogicalSize::new(width, height)).map_err(|e| e.to_string())
}

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    // Register before navigation, then wait for the page scripts and __obReady.
    let script = if root().is_ok() {
        format!("window.addEventListener('DOMContentLoaded', () => {{ {} }}, {{once:true}});", include_str!("../../../tools/macos-smoke.js"))
    } else { String::new() };
    tauri::plugin::Builder::new("qa").js_init_script(script).build()
}
