//! Versioned edit documents. Media bytes and machine-specific executable paths are never stored.
use serde::{Deserialize, Serialize};
use std::{fs, io::{Read, Write}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

const MAX_BYTES: u64 = 16 * 1024 * 1024;
static SERIAL: AtomicU64 = AtomicU64::new(0);
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MediaRef {
    #[serde(default)]
    pub source: openjoincut_engine::probe::SourceOptions,
    pub path: String,
    #[serde(default)]
    pub relative_path: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Interval { pub start: f64, pub end: f64 }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Split { pub by: String, pub value: f64 }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub name: String, pub folder: String, pub custom_name: bool, pub custom_folder: bool,
    pub auto_stem: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExportSettings {
    #[serde(default)]
    pub encoding_profile:String,
    #[serde(default)]
    pub baseline_index:Option<usize>,
    #[serde(default)]
    pub exact_fast:bool,
    pub mode: String, pub format: String, pub codec: String, pub hw: String,
    pub width: Option<u32>, pub height: Option<u32>, pub fps: Option<f64>,
    pub quality: Option<u32>, pub bitrate_kbps: Option<u32>, pub audio_bitrate_kbps: Option<u32>,
    pub threads: Option<u32>, pub speed: f64, pub tone_map: bool, pub gpu_decode: bool,
    pub repair_bframes: bool, pub after_beep: bool, pub after_open: bool, pub output: Output,
    #[serde(default)]
    pub repair_policy: openjoincut_engine::RepairPolicy,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Project {
    #[serde(default)]pub execution:openjoincut_engine::staging::Execution,
    #[serde(default)]pub transfer_recovery:String,
    #[serde(default)]
    pub batch: BatchDocument,
    #[serde(default)]
    pub picture: openjoincut_engine::picture::Picture,
    pub format: String, pub version: u32, pub mode: String, pub files: Vec<MediaRef>,
    pub selected: Option<usize>, pub segments: Vec<Interval>,
    pub mark_in: Option<f64>, pub mark_out: Option<f64>, pub split: Split,
    pub export: ExportSettings,
}
#[derive(Debug,Clone,Default,Serialize,Deserialize,PartialEq)]
#[serde(default,deny_unknown_fields)]
pub struct BatchDocument {
    pub settings:openjoincut_engine::batch::Settings,
    pub jobs:Vec<openjoincut_engine::batch::Job>,
    pub key:String,
}
fn one_of(value: &str, values: &[&str]) -> bool { values.contains(&value) }
fn bounded(value: f64, min: f64, max: f64) -> bool { value.is_finite() && value >= min && value <= max }
fn local_absolute(path: &str) -> bool {
    Path::new(path).is_absolute() || (path.len() > 2 && path.as_bytes()[1] == b':' && path.as_bytes()[0].is_ascii_alphabetic()) || path.starts_with("\\\\")
}
impl Project {
    pub fn validate(&self) -> Result<(), String> {
        if !one_of(&self.format, &["OpenJoinCut Project", "OpenBandicut Project"]) { return Err("不是 OpenJoinCut 工程文件".into()); }
        if !matches!(self.version,1|2|3|4|5|6|7|8|9) { return Err(format!("不支持的工程版本 {}，请使用匹配的 OpenJoinCut 版本", self.version)); }
        self.execution.validate()?;if self.transfer_recovery.len()>8192||self.transfer_recovery.contains('\0'){return Err("工程中转恢复路径无效".into())}
        self.picture.validate()?;
        self.batch.settings.validate()?;
        if self.batch.key.len()>1024*1024 || self.batch.jobs.len()>self.files.len() {return Err("工程转码队列无效".into());}
        let mut seen=std::collections::HashSet::new();
        for j in &self.batch.jobs {
            if j.index>=self.files.len() || !seen.insert(j.index) || self.files[j.index].path!=j.input || !local_absolute(&j.output) || j.output.len()>8192 || j.output.contains('\0') || !["pending","running","done","error","cancelled","skipped","save_error","cleanup_pending","source_damaged","output_invalid","review_required"].contains(&j.status.as_str()) || !bounded(j.duration,0.,8640000.) || !bounded(j.progress,0.,100.) || j.error.len()>65536 || j.timing_status.len()>64 || j.timing_reason.len()>1024 || j.transfer_recovery.len()>8192 || j.transfer_recovery.contains('\0') || j.stage.len()>64 || j.retained_output.len()>8192 || j.retained_output.contains('\0') || (!j.retained_output.is_empty() && !local_absolute(&j.retained_output)) {
                return Err("工程转码任务或状态无效".into());
            }
        }
        if !one_of(&self.mode, &["join","cut","split","transcode"]) || self.files.len() > 1000 || (!matches!(self.mode.as_str(),"join"|"transcode") && self.files.len() > 1) {
            return Err("工程模式或素材数量无效".into());
        }
        if self.selected.is_some_and(|i| i >= self.files.len()) { return Err("工程选中素材序号无效".into()); }
        for f in &self.files {
            f.source.validate()?;
            if !local_absolute(&f.path) || f.path.len() > 8192 || f.path.contains('\0') { return Err("工程素材路径无效".into()); }
            if f.relative_path.as_ref().is_some_and(|p| p.len() > 8192 || p.contains('\0') || local_absolute(p)) { return Err("工程相对路径无效".into()); }
        }
        if self.segments.len() > 10000 || self.segments.iter().any(|s| !bounded(s.start,0.,8640000.) || !bounded(s.end,s.start+0.000001,8640000.))
            || [self.mark_in,self.mark_out].iter().flatten().any(|v| !bounded(*v,0.,8640000.)) {
            return Err("工程截取区间无效".into());
        }
        if !one_of(&self.split.by,&["count","duration","size"]) || !bounded(self.split.value,0.001,1e9) { return Err("工程分割参数无效".into()); }
        let e = &self.export;
        if !one_of(&e.encoding_profile,&["","h264","balanced-hevc","custom"]) || e.baseline_index.is_some_and(|i|i>=self.files.len()) {
            return Err("工程编码方案或输出基准无效".into());
        }
        if !one_of(&e.mode,&["auto","copy","encode","hybrid"]) || !one_of(&e.format,&["mp4","mov","mkv"])
            || !one_of(&e.codec,&["","h264","hevc"]) || !one_of(&e.hw,&["auto","cpu"])
            || !bounded(e.speed,0.1,100.) || e.fps.is_some_and(|v| !bounded(v,0.01,1000.))
            || [e.width,e.height].iter().flatten().any(|v| !(1..=32768).contains(v))
            || e.quality.is_some_and(|v| v > 51) || e.threads.is_some_and(|v| !(1..=64).contains(&v))
            || [e.bitrate_kbps,e.audio_bitrate_kbps].iter().flatten().any(|v| !(1..=1000000).contains(v)) {
            return Err("工程导出参数无效".into());
        }
        for s in [&e.output.name, &e.output.folder, &e.output.auto_stem] {
            if s.len() > 8192 || s.contains('\0') { return Err("工程输出路径无效".into()); }
        }
        Ok(())
    }
}
pub fn read(path: &Path) -> Result<Project, String> {
    let file = fs::File::open(path).map_err(|e| format!("无法打开工程：{e}"))?;
    let mut text = Vec::new();
    file.take(MAX_BYTES+1).read_to_end(&mut text).map_err(|e| format!("读取工程失败：{e}"))?;
    if text.len() as u64 > MAX_BYTES { return Err("工程超过 16 MB 限制".into()); }
    // Check the version before decoding fields, so a newer schema has a useful error.
    let header: serde_json::Value = serde_json::from_slice(&text).map_err(|e| format!("工程文件损坏或 JSON 格式错误：{e}"))?;
    if !header.get("format").and_then(|v| v.as_str()).is_some_and(|s| one_of(s, &["OpenJoinCut Project", "OpenBandicut Project"])) { return Err("不是 OpenJoinCut 工程文件".into()); }
    if !matches!(header.get("version").and_then(|v| v.as_u64()), Some(1|2|3|4|5|6|7|8|9)) { return Err("不支持的工程版本，请使用匹配的 OpenJoinCut 版本".into()); }
    let project: Project = serde_json::from_value(header).map_err(|e| format!("工程数据不完整或字段无效：{e}"))?;
    project.validate()?;
    Ok(project)
}
// Relative references allow an entire project folder to be moved with its media.
fn relative_to(path: &Path, base: &Path) -> Option<PathBuf> {
    let path = fs::canonicalize(path).ok()?;
    let mut ancestor = base.to_path_buf();
    let mut prefix = PathBuf::new();
    loop {
        if let Ok(rest) = path.strip_prefix(&ancestor) { return Some(prefix.join(rest)); }
        if !ancestor.pop() { return None; }
        prefix.push("..");
    }
}
fn same_file(a: &Path, b: &Path) -> bool {
    if fs::canonicalize(a).ok().zip(fs::canonicalize(b).ok()).is_some_and(|(a,b)| a==b) { return true; }
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        if fs::metadata(a).ok().zip(fs::metadata(b).ok()).is_some_and(|(a,b)| a.dev()==b.dev() && a.ino()==b.ino()) { return true; }
    }
    false
}
#[cfg(not(target_os="windows"))]
pub(crate) fn replace(from: &Path, to: &Path) -> std::io::Result<()> { fs::rename(from,to) }
#[cfg(target_os="windows")]
pub(crate) fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name="kernel32")]
    extern "system" { fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32; }
    let a:Vec<u16>=from.as_os_str().encode_wide().chain(Some(0)).collect();
    let b:Vec<u16>=to.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe{MoveFileExW(a.as_ptr(),b.as_ptr(),0x1|0x8)} == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}
pub fn write(path: &Path, mut project: Project) -> Result<Project, String> {
    project.validate()?;
    if !path.is_absolute() || !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("obcut")) { return Err("工程文件必须使用 .obcut 扩展名".into()); }
    if project.files.iter().any(|f| same_file(path,Path::new(&f.path))) { return Err("工程不能覆盖源素材".into()); }
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) { return Err("工程不能写入符号链接，请选择其他位置".into()); }
    if path.exists() && read(path).is_err() { return Err("目标已存在且不是有效工程，请另存为其他文件".into()); }
    let parent = path.parent().ok_or("工程目录无效")?;
    let base = fs::canonicalize(parent).map_err(|e| format!("工程目录不可用：{e}"))?;
    for media in &mut project.files {
        media.relative_path = relative_to(Path::new(&media.path), &base).map(|p| p.to_string_lossy().into_owned());
    }
    let bytes=serde_json::to_vec_pretty(&project).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES { return Err("工程超过 16 MB 限制".into()); }
    let temp = base.join(format!(".openjoincut-{}-{}.tmp", std::process::id(), SERIAL.fetch_add(1,Ordering::Relaxed)));
    let mut created=false;
    let result=(|| {
        let mut file=fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        created=true;
        file.write_all(&bytes)?; file.sync_all()?; drop(file);
        replace(&temp,path)?;
        #[cfg(unix)] if let Ok(dir)=fs::File::open(&base) { let _=dir.sync_all(); }
        Ok::<(),std::io::Error>(())
    })();
    if result.is_err() && created { let _=fs::remove_file(&temp); }
    result.map_err(|e| format!("保存工程失败，原工程未替换：{e}"))?;
    Ok(project)
}
#[derive(Serialize)]
pub struct Opened { pub project: Project, pub relocated: bool }
#[tauri::command]
pub async fn read_project(path: String) -> Result<Opened,String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path=PathBuf::from(path);
        let mut project=read(&path)?;
        let base=path.parent().ok_or("工程目录无效")?;
        let mut relocated=false;
        for media in &mut project.files {
            let relative=media.relative_path.as_ref().map(|p| base.join(p));
            let candidate=relative.filter(|p| p.is_file()).or_else(|| Path::new(&media.path).is_file().then(|| PathBuf::from(&media.path)));
            if let Some(candidate)=candidate {
                let candidate=fs::canonicalize(candidate).map_err(|e| e.to_string())?.to_string_lossy().into_owned();
                relocated |= candidate!=media.path; media.path=candidate;
            }
        }
        Ok(Opened{project,relocated})
    }).await.map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn save_project(path:String, project:Project) -> Result<Project,String> {
    tauri::async_runtime::spawn_blocking(move || write(Path::new(&path),project)).await.map_err(|e| e.to_string())?
}
/// The webview publishes editable state independently of job progress.
#[derive(Default)]
pub(crate) struct WorkspaceState {
    pub revision: Option<u64>,
    pub dirty: bool,
    pub working: bool,
}

#[tauri::command]
pub fn project_dirty(state:tauri::State<'_,crate::AppState>, dirty:bool, working:bool, revision:u64) {
    let mut workspace = state.workspace.lock().unwrap();
    if workspace.revision.is_none_or(|previous| revision >= previous) {
        *workspace = WorkspaceState { revision: Some(revision), dirty, working };
    }
    state.project_guard.store(true,Ordering::SeqCst);
}

#[tauri::command]
pub fn project_exit(app:tauri::AppHandle,state:tauri::State<'_,crate::AppState>) {
    state.project_exit_confirmed.store(true,Ordering::SeqCst); app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf);
    impl Fixture {
        fn new()->Self {
            let p=std::env::temp_dir().join(format!("ob-project-test-{}-{}",std::process::id(),SERIAL.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir_all(&p).unwrap(); Self(p)
        }
        fn project(&self)->Project {
            let media=self.0.join("素材 A.mp4"); fs::write(&media,b"original media").unwrap();
            serde_json::from_value(serde_json::json!({
                "format":"OpenJoinCut Project","version":1,"mode":"cut",
                "files":[{"path":media,"relative_path":null}],"selected":0,"segments":[{"start":0.125,"end":3.75}],
                "mark_in":0.5,"mark_out":2.5,"split":{"by":"duration","value":12.5},
                "export":{"mode":"encode","format":"mov","codec":"hevc","hw":"cpu","width":1280,"height":720,"fps":29.97,
                "quality":23,"bitrate_kbps":8000,"audio_bitrate_kbps":160,"threads":4,"speed":1.25,
                "tone_map":false,"gpu_decode":false,"repair_bframes":false,"after_beep":false,"after_open":true,
                "output":{"name":"我的成片","folder":self.0,"custom_name":true,"custom_folder":true,"auto_stem":"原始文件名.mp4_cut_123"}}
            })).unwrap()
        }
    }
    impl Drop for Fixture {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    #[test]
    fn batch_queue_roundtrip_and_old_schemas_default_safely(){
        let f=Fixture::new();let mut doc=f.project();doc.version=6;doc.mode="transcode".into();doc.files.push(doc.files[0].clone());
        doc.batch.settings.folder=f.0.to_string_lossy().into_owned();
        doc.batch.settings.audio_mode="aac".into();doc.batch.settings.sample_rate=Some(44100);
        doc.batch.jobs=vec![openjoincut_engine::batch::Job{warnings:vec![],diagnostics:None,index:0,input:doc.files[0].path.clone(),output:f.0.join("done.mp4").to_string_lossy().into_owned(),status:"done".into(),error:String::new(),duration:10.,progress:100.,output_bytes:4000,timing_status:String::new(),timing_reason:String::new(),repair_applied:false,stage:String::new(),retained_output:String::new(),transfer_recovery:String::new(),transfer:None,timings_ms:Default::default()}];
        doc.batch.jobs[0].warnings.push(openjoincut_engine::diagnostics::Warning{code:"INPUT_DECODE_ERROR".into(),message:"输入码流解析报告错误，需复核".into()});
        doc.batch.jobs[0].diagnostics=Some(Default::default());
        let p=f.0.join("batch.obcut");let saved=write(&p,doc.clone()).unwrap();assert_eq!(read(&p).unwrap(),saved);
        doc.batch.jobs[0].index=99;assert!(doc.validate().is_err());
        let mut value=serde_json::to_value(f.project()).unwrap();value.as_object_mut().unwrap().remove("batch");
        for v in 1..=5 {value["version"]=v.into();std::fs::write(&p,serde_json::to_vec(&value).unwrap()).unwrap();assert_eq!(read(&p).unwrap().batch,BatchDocument::default());}
    }
    #[test]
    fn source_audio_and_picture_roundtrip_and_invalid_choice_rejected() {
        let f=Fixture::new();let p=f.0.join("audio.obcut");let mut doc=f.project();doc.version=3;
        doc.files[0].source.audio_stream=Some(3);
        doc.files[0].source.picture=Some(openjoincut_engine::picture::Picture{rotation:90,..Default::default()});
        let saved=write(&p,doc.clone()).unwrap();assert_eq!(read(&p).unwrap(),saved);
        doc.files[0].source.audio_stream=Some(-1);write(&p,doc.clone()).unwrap();assert_eq!(read(&p).unwrap().files[0].source.audio_stream,Some(-1));
        let before=fs::read(&p).unwrap();doc.files[0].source.audio_stream=Some(-3);assert!(write(&p,doc).is_err());assert_eq!(fs::read(p).unwrap(),before);
        let legacy=f.project();assert_eq!(legacy.files[0].source,Default::default());
    }
    #[test]
    fn legacy_brand_projects_remain_readable() {
        let f=Fixture::new();let p=f.0.join("legacy.obcut");
        let mut value=serde_json::to_value(f.project()).unwrap();
        value["format"]="OpenBandicut Project".into();
        fs::write(&p,serde_json::to_vec(&value).unwrap()).unwrap();
        let restored=read(&p).unwrap();
        assert_eq!(restored.segments[0].start,0.125);
        assert_eq!(restored.export.speed,1.25);
        write(&p,restored).unwrap();
        assert_eq!(read(&p).unwrap().files.len(),1);
    }
    #[test]
    fn unicode_roundtrip_and_atomic_overwrite_preserve_all_settings() {
        let f=Fixture::new(); let p=f.0.join("剪辑工程.obcut"); let mut doc=f.project();
        let saved=write(&p,doc.clone()).unwrap(); assert_eq!(read(&p).unwrap(),saved);
        assert_eq!(saved.files[0].relative_path.as_deref(),Some("素材 A.mp4"));
        doc.export.speed=2.; doc.segments.push(Interval{start:4.,end:5.});
        let saved=write(&p,doc).unwrap(); assert_eq!(read(&p).unwrap(),saved);
        assert!(!fs::read_dir(&f.0).unwrap().any(|e| e.unwrap().path().extension().is_some_and(|s|s=="tmp")));
        assert_eq!(fs::read(&saved.files[0].path).unwrap(),b"original media");
    }
    #[test]
    fn invalid_save_leaves_previous_project_intact() {
        let f=Fixture::new(); let p=f.0.join("safe.obcut"); let mut doc=f.project();
        write(&p,doc.clone()).unwrap(); let before=fs::read(&p).unwrap();
        doc.segments[0].end=-1.; assert!(write(&p,doc).is_err()); assert_eq!(fs::read(&p).unwrap(),before);
    }
    #[test]
    fn malformed_and_future_documents_fail_with_specific_errors() {
        let f=Fixture::new(); let p=f.0.join("bad.obcut");
        fs::write(&p,b"{broken").unwrap(); assert!(read(&p).unwrap_err().contains("损坏"));
        fs::write(&p,br#"{"format":"OpenJoinCut Project","version":99,"new_schema":{}}"#).unwrap();
        assert!(read(&p).unwrap_err().contains("版本"));
        fs::write(&p,b"{}").unwrap(); assert!(read(&p).is_err());
    }
    #[test]
    fn unknown_fields_cannot_import_executable_settings() {
        let f=Fixture::new(); let p=f.0.join("unknown.obcut");
        let mut v=serde_json::to_value(f.project()).unwrap(); v["export"]["ffmpeg_path"]="/tmp/executable".into();
        fs::write(&p,serde_json::to_vec(&v).unwrap()).unwrap(); assert!(read(&p).is_err());
    }
    #[test]
    fn bounds_and_order_validation() {
        let f=Fixture::new(); let doc=f.project();
        let mut bad=doc.clone();bad.selected=Some(1);assert!(bad.validate().is_err());
        let mut bad=doc.clone();bad.export.speed=f64::NAN;assert!(bad.validate().is_err());
        let mut bad=doc.clone();bad.export.width=Some(0);assert!(bad.validate().is_err());
        let mut bad=doc.clone();bad.files[0].path="https://example.invalid/media".into();assert!(bad.validate().is_err());
        let mut bad=doc.clone();bad.files.push(doc.files[0].clone());assert!(bad.validate().is_err());
        bad.mode="join".into();assert!(bad.validate().is_ok());
    }
    #[test]
    fn failed_destination_and_nonproject_never_clobber_files() {
        let f=Fixture::new();let doc=f.project();
        assert!(write(&f.0.join("missing/工程.obcut"),doc.clone()).is_err());
        let p=f.0.join("not-a-project.obcut");fs::write(&p,b"keep me").unwrap();
        assert!(write(&p,doc.clone()).is_err());assert_eq!(fs::read(&p).unwrap(),b"keep me");
        assert!(write(Path::new(&doc.files[0].path),doc.clone()).is_err());
        assert_eq!(fs::read(&doc.files[0].path).unwrap(),b"original media");
    }
    #[test]
    fn source_aliases_are_protected() {
        let f=Fixture::new();let doc=f.project();let alias=f.0.join("alias.obcut");
        fs::hard_link(&doc.files[0].path,&alias).unwrap(); assert!(write(&alias,doc.clone()).is_err());
        #[cfg(unix)] {
            let link=f.0.join("link.obcut");std::os::unix::fs::symlink(&doc.files[0].path,&link).unwrap();assert!(write(&link,doc.clone()).is_err());
        }
        assert_eq!(fs::read(&doc.files[0].path).unwrap(),b"original media");
    }
    #[test]
    fn relative_reference_survives_project_folder_move() {
        let f=Fixture::new();let original=f.0.join("original");fs::create_dir(&original).unwrap();
        let media=original.join("素材.mp4");fs::write(&media,b"media").unwrap();
        let mut doc=f.project();doc.files[0].path=media.to_string_lossy().into_owned();
        write(&original.join("工程.obcut"),doc).unwrap();
        let moved=f.0.join("moved");fs::rename(&original,&moved).unwrap();
        let saved=read(&moved.join("工程.obcut")).unwrap();
        assert!(moved.join(saved.files[0].relative_path.as_ref().unwrap()).is_file());
        assert!(!Path::new(&saved.files[0].path).exists());
    }
    #[test]
    fn oversized_input_is_bounded() {
        let f=Fixture::new();let p=f.0.join("large.obcut");
        let file=fs::File::create(&p).unwrap();file.set_len(MAX_BYTES+1).unwrap();
        assert!(read(&p).unwrap_err().contains("16 MB"));
    }
}
