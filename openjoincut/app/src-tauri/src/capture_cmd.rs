
/* ---------------------- 截图 ---------------------- */

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use openjoincut_engine::capture::{
    capture_frame as engine_capture, default_capture_path, CaptureOptions,
};

use crate::ffmpeg_bin;

#[derive(Deserialize)]
pub(crate) struct CaptureRequest {
    #[serde(default)]
    picture: openjoincut_engine::picture::Picture,
    /// 源视频
    file: String,
    /// 时间点（秒）
    time: f64,
    /// 输出图片路径；留空则自动生成在源文件旁边
    output: Option<String>,
    /// 缩放宽度；None = 原始尺寸
    width: Option<u32>,
    /// 质量 1-100
    quality: Option<u32>,
}

#[derive(Serialize)]
pub(crate) struct CaptureResultDto {
    output: String,
    bytes: u64,
    time: f64,
    elapsed_ms: u64,
}

#[tauri::command]
pub(crate) async fn capture_frame(
    app: AppHandle,
    req: CaptureRequest,
) -> Result<CaptureResultDto, String> {
    req.picture.validate()?;
    let started = std::time::Instant::now();
    let ffmpeg = ffmpeg_bin();

    let out = req.output.filter(|p| !p.trim().is_empty()).unwrap_or_else(|| {
        let ext = "png";
        default_capture_path(&req.file, req.time, ext)
    });

    // 确保父目录存在
    if let Some(parent) = std::path::Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }

    let opts = CaptureOptions {
        picture:req.picture,
        time: req.time.max(0.0),
        quality: req.quality.unwrap_or(95),
        width: req.width.filter(|w| *w > 0),
    };

    let file = req.file.clone();
    let out_p = out.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        engine_capture(&ffmpeg, &file, &out_p, &opts)
    })
    .await
    .map_err(|e| format!("任务调度失败: {e}"))?;

    match result {
        Ok(bytes) => {
            let _ = app.emit("capture-done", &out);
            Ok(CaptureResultDto {
                output: out,
                bytes,
                time: req.time,
                elapsed_ms: started.elapsed().as_millis() as u64,
            })
        }
        Err(e) => {
            let msg = format!("{e}");
            let _ = app.emit("capture-error", &msg);
            Err(msg)
        }
    }
}

/// 只算默认输出路径，不落盘（用于界面上先显示将保存到哪）
#[tauri::command]
pub(crate) fn capture_default_path(file: String, time: f64, ext: Option<String>) -> String {
    let ext = ext.unwrap_or_else(|| "png".into());
    default_capture_path(&file, time, &ext)
}
