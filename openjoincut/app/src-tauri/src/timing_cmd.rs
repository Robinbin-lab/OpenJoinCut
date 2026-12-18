use openjoincut_engine::bframes::{self, TimingReport};
use std::{collections::VecDeque, sync::{Mutex, OnceLock}, time::SystemTime};

#[derive(PartialEq)]
struct Key { audio:i32, path: String, bytes: u64, modified: SystemTime }
static CACHE: OnceLock<Mutex<VecDeque<(Key, TimingReport)>>> = OnceLock::new();

#[tauri::command]
pub async fn inspect_bframes(paths: Vec<String>, batch: Option<bool>, sources:Option<Vec<openjoincut_engine::probe::SourceOptions>>) -> Result<Vec<TimingReport>, String> {
    let sources=sources.unwrap_or_default();
    if !sources.is_empty() && sources.len()!=paths.len() {return Err("素材设置数量不匹配".into());}
    for source in &sources {source.validate()?;}
    tauri::async_runtime::spawn_blocking(move || {
        let mut cache = CACHE.get_or_init(Default::default).lock().map_err(|_| "检测缓存不可用")?;
        let mut reports = Vec::with_capacity(paths.len());
        for (index,path) in paths.into_iter().enumerate() {
            let audio=if batch==Some(true){-3}else{sources.get(index).and_then(|s|s.audio_stream).unwrap_or(-2)};
            let result = (|| -> Result<TimingReport, String> {
                let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
                let key = Key { audio, path: path.clone(), bytes: metadata.len(), modified: metadata.modified().map_err(|e| e.to_string())? };
                if let Some((_, report)) = cache.iter().find(|(k, _)| *k == key) { return Ok(report.clone()); }
                let report = bframes::inspect_audio(&path,audio)?;
                cache.retain(|(k, _)| k.path != path);
                if cache.len() >= 128 { cache.pop_front(); }
                cache.push_back((key, report.clone()));
                Ok(report)
            })();
            reports.push(result.unwrap_or_else(|reason| TimingReport { path, status: "error".into(), reason,
                sampled_frames: 0, b_frames: 0, reordered_frames: 0, pts_equals_dts: 0, anomaly: false, head_boundary: false }));
        }
        Ok(reports)
    }).await.map_err(|e| format!("检测任务失败：{e}"))?
}
