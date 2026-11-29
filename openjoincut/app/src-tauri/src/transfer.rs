//! GUI merge/cut/split wrapper using the same optional staging implementation as batch.
use openjoincut_engine::{
    staging::{Execution, Outcome, Task},
    CancelToken, MergeError,
};
use tauri::{AppHandle, Emitter, State};
fn remember(app: &AppHandle, record: &str) {
    let _ = openjoincut_engine::control::write_json(
        &crate::presets::config_dir().join("transfer-active.json"),
        &serde_json::json!({"recovery":record}),
    );
    let _ = app.emit("transfer-record", record);
}
pub fn prepare(
    app: &AppHandle,
    execution: &Execution,
    inputs: &[String],
    output: &str,
    token: &CancelToken,
) -> Result<Option<Task>, MergeError> {
    execution.validate_new_task().map_err(MergeError::Io)?;
    if !execution.enabled() {
        return Ok(None);
    }
    let prior = transfer_state();
    if prior["available"] == true && prior["ready"] == true {
        return Err(MergeError::Io(
            "还有已完成的 SSD 成片待回传或清理，请先处理现有恢复任务，不会覆盖恢复记录".into(),
        ));
    }
    Task::prepare(execution, inputs, output, token, |p| {
        remember(app, &p.recovery);
        let _ = app.emit("transfer-progress", p);
    })
    .map(Some)
}
pub fn finish(
    app: &AppHandle,
    task: &mut Task,
    ffmpeg: &str,
    token: &CancelToken,
) -> Result<Outcome, MergeError> {
    remember(app, &task.record_path());
    match task.publish(ffmpeg, token, |p| {
        let _ = app.emit("transfer-progress", p);
    }) {
        Ok(out) => {
            remember(app, &out.recovery);
            let _ = app.emit("transfer-outcome", &out);
            Ok(out)
        }
        Err(e) => {
            let _=app.emit("transfer-pending",serde_json::json!({"recovery":task.record_path(),"message":format!("{e}；SSD 成片已保留，可仅重试回传保存")}));
            Err(e)
        }
    }
}
#[tauri::command]
pub async fn retry_transfer(
    app: AppHandle,
    state: State<'_, crate::AppState>,
    record: String,
) -> Result<Outcome, String> {
    let (token, _guard) = state.begin_job()?;
    let ffmpeg = crate::ffmpeg_bin();
    tauri::async_runtime::spawn_blocking(move || {
        let mut task = Task::resume(&record).map_err(|e| e.to_string())?;
        finish(&app, &mut task, &ffmpeg, &token).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn transfer_state() -> serde_json::Value {
    let p = crate::presets::config_dir().join("transfer-active.json");
    {
        let mut value: serde_json::Value = openjoincut_engine::control::read_json(&p)
            .unwrap_or_else(|_| serde_json::json!({"recovery":""}));
        let record = value["recovery"].as_str().unwrap_or("").to_string();
        value["available"] = std::path::Path::new(&record).is_file().into();
        value["ready"] = openjoincut_engine::staging::is_ready(&record).into();
        value
    }
}

#[tauri::command]
pub fn cleanup_transfer(record: String) -> Result<String, String> {
    let mut task = Task::resume(&record).map_err(|e| e.to_string())?;
    if openjoincut_engine::staging::is_ready(&record)
        && task.record.outputs.iter().any(|o| !o.verified)
    {
        return Err("SSD 上有待保存成片，请先仅重试回传保存，不能清理".into());
    }
    task.cleanup().map_err(|e| e.to_string())?;
    Ok("已清理本任务的未完成中转副本；原片未改变。".into())
}
