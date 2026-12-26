//! Optional local control attached to the same GUI job ownership and batch engine.
use openjoincut_engine::{
    batch::{self, Input, Job, Settings},
    control::{self, Request, Response},
    CancelToken,
};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub request_id: String,
    pub fingerprint: String,
    pub origin: String,
    pub inputs: Vec<Input>,
    pub settings: Settings,
    pub jobs: Vec<Job>,
    pub state: String,
    pub overall: f64,
    pub error: String,
    pub result_code: i32,
    #[serde(default)]
    pub started_at_ms: u64,
    #[serde(default)]
    pub elapsed_ms: u64,
    #[serde(skip)]
    live: Option<CancelToken>,
    #[serde(default, skip_deserializing)]
    pub can_pause: bool,
    // Window replacement permission belongs to this webview session only.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    replace_revision: Option<u64>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Receipt {
    id: String,
    fingerprint: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Store {
    tasks: Vec<Task>,
    #[serde(default)]
    receipts: std::collections::BTreeMap<String, Receipt>,
    #[serde(default)]
    last_error: String,
}
#[derive(Default)]
pub struct Control {
    store: Mutex<Store>,
    pub enabled: AtomicBool,
    operation: Mutex<()>,
    persistence: Mutex<()>,
    ready: AtomicBool,
    load_error: Mutex<Option<String>>,
    persistence_error: Mutex<Option<String>>,
    instance: Mutex<String>,
}
fn journal() -> std::path::PathBuf {
    crate::presets::config_dir().join("agent-tasks.json")
}
// The original monolithic journal remains read-only. A task checkpoint
// replaces only the same task ID, never a different recovery or receipt.
fn checkpoint_name(id: &str) -> String {
    format!("{}.json", control::fingerprint(&id))
}
fn load_store(path: &std::path::Path) -> std::io::Result<Store> {
    use std::io::{Error, ErrorKind};
    let mut store = match control::read_record::<Store>(path) {
        Ok(s) => s,
        Err(e) if e.kind() == ErrorKind::NotFound => Store::default(),
        Err(e) => return Err(e),
    };
    let dir = path.with_file_name("agent-checkpoints");
    if dir.is_symlink() { return Err(Error::other("任务目录不能是符号链接")); }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(store),
        Err(e) => return Err(e),
    };
    let mut records = Vec::new();
    for entry in entries {
        let entry = entry?;
        let p = entry.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") { continue; }
        let t: Task = control::read_record(&p)?;
        if t.id.is_empty() || entry.file_name() != std::ffi::OsStr::new(&checkpoint_name(&t.id)) {
            return Err(Error::other("任务编号与记录文件不符"));
        }
        records.push(t);
    }
    records.sort_by_key(|t| t.started_at_ms);
    let mut by_id = std::collections::HashMap::new();
    for (n, t) in store.tasks.iter().enumerate() {
        if by_id.insert(t.id.clone(), n).is_some() {return Err(Error::other("历史任务编号重复"));}
    }
    for t in records {
        if let Some(&n) = by_id.get(&t.id) {
            let old = &store.tasks[n];
            if old.request_id != t.request_id || fingerprint(&old.inputs,&old.settings) != fingerprint(&t.inputs,&t.settings) {
                return Err(Error::other("任务快照与历史记录冲突"));
            }
            store.tasks[n] = t;
        } else {
            store.tasks.push(t);
        }
    }
    for t in &store.tasks {
        if !t.request_id.is_empty() {
            let r = store.receipts.entry(t.request_id.clone()).or_insert_with(|| Receipt {
                id:t.id.clone(),fingerprint:fingerprint(&t.inputs,&t.settings)
            });
            if r.id != t.id {return Err(Error::other("请求编号对应多个任务"));}
        }
    }
    Ok(store)
}
fn save(c: &Control, id: &str) -> Result<(), String> {
    let _write = c.persistence.lock().unwrap();
    if let Some(e) = c.load_error.lock().unwrap().as_ref() {
        return Err(e.clone());
    }
    let snapshot = c.store.lock().map_err(|_| "任务记录锁失效")?.tasks.iter()
        .find(|t| t.id == id).cloned().ok_or("找不到待保存任务")?;
    control::private_dir(journal().parent().unwrap()).map_err(|e| e.to_string())?;
    let dir = journal().with_file_name("agent-checkpoints");
    control::private_dir(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(checkpoint_name(id));
    if path.is_symlink() { return Err("任务记录不能是符号链接".into()); }
    control::write_json(&path, &snapshot).map_err(|e| e.to_string())
}
fn save_or_stop(app: &AppHandle, c: &Control, id: &str) {
    if let Err(e) = save(c, id) {
        *c.persistence_error.lock().unwrap() = Some(e.clone());
        let message = format!("任务恢复记录保存失败，已请求停止；现有成片仍保留：{e}");
        {
            let mut store = c.store.lock().unwrap();
            for t in &mut store.tasks {
                if t.active() {
                    t.error = message.clone();
                    t.result_code = 74;
                }
            }
        }
        if let Some(token) = app
            .state::<crate::AppState>()
            .cancel
            .lock()
            .unwrap()
            .as_ref()
        {
            token.cancel();
        }
        let _ = error(app, 74, "JOURNAL_IO", message);
    } else {
        *c.persistence_error.lock().unwrap() = None;
    }
}
#[derive(Debug)]
struct LaunchError {
    code: i32,
    kind: &'static str,
    message: String,
    data: serde_json::Value,
}
impl From<String> for LaunchError {
    fn from(message: String) -> Self {
        Self {
            code: 2,
            kind: "CANNOT_RESUME",
            message,
            data: serde_json::Value::Null,
        }
    }
}
impl From<&str> for LaunchError {
    fn from(s: &str) -> Self {
        s.to_string().into()
    }
}
fn launch_error(app: &AppHandle, e: LaunchError) -> Response {
    let mut r = error(app, e.code, e.kind, e.message);
    r.data = e.data;
    r
}
fn busy_error() -> LaunchError {
    LaunchError {
        code: 75,
        kind: "BUSY",
        message: "已有任务在执行，未重复启动".into(),
        data: serde_json::Value::Null,
    }
}
fn emit(app: &AppHandle, t: &Task) {
    let _ = app.emit("control-task", t);
}
fn error(app: &AppHandle, code: i32, kind: &str, msg: impl Into<String>) -> Response {
    let response = Response::error(code, kind, msg);
    if let Ok(mut store) = app.state::<crate::AppState>().agent.store.try_lock() {
        store.last_error = response.message.clone();
    }
    let _ = app.emit("control-error", &response);
    response
}
pub fn set_enabled(app: &AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(not(unix))]
    if enabled {
        return Err("本轮本机 Agent 接口仅支持 Mac 测试版；Windows 尚未验收".into());
    }
    let c = &app.state::<crate::AppState>().agent;
    if c.enabled.swap(enabled, Ordering::SeqCst) != enabled {
        *c.instance.lock().unwrap() = format!("instance-{}", control::nonce());
    }
    let root = crate::presets::config_dir().join("agent-control");
    if !enabled && !root.exists() {
        return Ok(());
    }
    control::private_dir(&root).map_err(|e| e.to_string())?;
    control::write_json(&root.join("instance.json"),&serde_json::json!({"protocol":1,"pid":std::process::id(),"enabled":enabled,"identifier":app.config().identifier,"heartbeat_ms":(control::nonce()/1000000) as u64,"instance_id":c.instance.lock().unwrap().clone()})).map_err(|e|e.to_string())
}
pub fn install(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<crate::AppState>();
    if state.agent.instance.lock().unwrap().is_empty() {
        *state.agent.instance.lock().unwrap() = format!("instance-{}", control::nonce());
    }
    let restored = match load_store(&journal()) {
        Ok(s) => Some(s),
        Err(e) => {
            *state.agent.load_error.lock().unwrap() =
                Some(format!("恢复记录无法读取，未覆盖原记录：{e}"));
            None
        }
    };
    if let Some(mut s) = restored {
        for t in &mut s.tasks {
            t.fingerprint = fingerprint(&t.inputs, &t.settings);
            if t.active() {
                t.state = "stopped".into();
                for j in &mut t.jobs {
                    if j.status == "running" {
                        batch::recover_after_interruption(j);
                    }
                }
                if t.jobs.iter().any(|j|batch::isolated(j)){t.state="attention_required".into();t.result_code=72;} else if t.jobs.iter().any(|j| j.status == "save_error") {
                    t.state = "save_pending".into();
                    t.result_code = 74;
                } else if t.jobs.iter().any(|j| j.status == "cleanup_pending") {
                    t.state = "cleanup_pending".into();
                }
            }
        }
        let mut store = state.agent.store.lock().unwrap();
        store.last_error = s.last_error;
        store.receipts.extend(s.receipts);
        for t in s.tasks {
            if !t.request_id.is_empty() {
                store.receipts.insert(
                    t.request_id.clone(),
                    Receipt {
                        id: t.id.clone(),
                        fingerprint: t.fingerprint.clone(),
                    },
                );
            }
            if !store.tasks.iter().any(|existing| existing.id == t.id) {
                store.tasks.push(t);
            }
        }
    }
    state.agent.ready.store(true, Ordering::SeqCst);
    set_enabled(app, state.agent.enabled.load(Ordering::SeqCst))?;
    let app = app.clone();
    std::thread::spawn(move || {
        let root = crate::presets::config_dir().join("agent-control");
        let mut heartbeat = std::time::Instant::now();
        loop {
            if !app
                .state::<crate::AppState>()
                .agent
                .enabled
                .load(Ordering::SeqCst)
            {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            if heartbeat.elapsed() > Duration::from_secs(1) {
                let enabled = app
                    .state::<crate::AppState>()
                    .agent
                    .enabled
                    .load(Ordering::SeqCst);
                let _ = set_enabled(&app, enabled);
                heartbeat = std::time::Instant::now();
            }
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !name.starts_with("request-") || !name.ends_with(".json") || name.len() > 100
                    {
                        continue;
                    }
                    let path = entry.path();
                    let response = root.join(name.replacen("request-", "response-", 1));
                    let request = if std::fs::symlink_metadata(&path)
                        .is_ok_and(|m| m.len() > 2 * 1024 * 1024)
                    {
                        Err(std::io::Error::other("请求超过 2 MiB"))
                    } else {
                        control::read_json::<Request>(&path)
                    };
                    let _ = std::fs::remove_file(&path);
                    let app = app.clone();
                    std::thread::spawn(move || {
                        let result = match request {
                            Ok(r) => dispatch(&app, r),
                            Err(e) => error(&app, 2, "INVALID_ARGUMENT", e.to_string()),
                        };
                        let _ = control::write_json(&response, &result);
                    });
                }
            }
            std::thread::sleep(Duration::from_millis(60));
        }
    });
    Ok(())
}
fn fingerprint(inputs: &[Input], settings: &Settings) -> String {
    let inputs: Vec<_> = inputs
        .iter()
        .cloned()
        .map(|mut i| {
            i.source.picture.get_or_insert_with(Default::default);
            i
        })
        .collect();
    control::fingerprint(&(inputs, settings))
}
fn stamp() -> String {
    // UTC stamp is stable and locale-independent; GUI may supply its local stamp.
    #[cfg(unix)]
    {
        let now = unsafe { libc_time() };
        return now;
    }
    #[cfg(not(unix))]
    "20261111_0000".into()
}
#[cfg(unix)]
unsafe fn libc_time() -> String {
    // Use the OS date formatter without spawning a shell or a command.
    use std::ffi::c_char;
    unsafe extern "C" {
        fn time(t: *mut i64) -> i64;
        fn localtime_r(t: *const i64, result: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
        fn strftime(
            s: *mut c_char,
            max: usize,
            fmt: *const c_char,
            tm: *const std::ffi::c_void,
        ) -> usize;
    }
    let now = time(std::ptr::null_mut());
    let mut tm = [0u64; 16];
    localtime_r(&now, tm.as_mut_ptr().cast());
    let mut out = [0u8; 32];
    let n = strftime(
        out.as_mut_ptr().cast(),
        32,
        b"%Y%m%d_%H%M\0".as_ptr().cast(),
        tm.as_ptr().cast(),
    );
    String::from_utf8_lossy(&out[..n]).into_owned()
}
fn workspace_admission(app: &AppHandle, replace: bool) -> Result<Option<u64>, Response> {
    let state = app.state::<crate::AppState>();
    let workspace = state.workspace.lock().unwrap();
    if workspace.revision.is_none() || workspace.working {
        return Err(error(app, 75, "WORKSPACE_BUSY", "窗口正在初始化或处理工程，请稍后提交"));
    }
    if workspace.dirty && !replace {
        return Err(error(app, 73, "WORKSPACE_DIRTY",
            "当前窗口有未保存更改。请先保存；若确认放弃更改，请设置 replace_workspace:true 后提交"));
    }
    Ok(workspace.revision.filter(|_| replace && workspace.dirty))
}

impl Task {
    fn active(&self) -> bool {
        matches!(self.state.as_str(), "running" | "pausing" | "paused")
    }
}

// Emit from the current record, never from a snapshot taken before a journal write.
fn emit_current(app: &AppHandle, c: &Control, id: &str) {
    let store = c.store.lock().unwrap();
    if let Some(t) = store.tasks.iter().find(|t| t.id == id) { emit(app, t); }
}

#[tauri::command]
pub fn pause_batch(app: AppHandle, task_id: String, paused: bool) -> Result<serde_json::Value, String> {
    let state = app.state::<crate::AppState>();
    let mut store = state.agent.store.lock().unwrap();
    let t = store.tasks.iter_mut().find(|t| t.id == task_id && t.active())
        .ok_or("指定任务未在运行")?;
    let token = t.live.as_ref().filter(|_| t.can_pause).ok_or("当前操作不支持暂停")?;
    if !token.request_pause(paused) { return Err("任务正在停止".into()); }
    if paused && t.state == "running" {
        t.state = "pausing".into();
        let handle = app.clone();
        let id = task_id.clone();
        let started = t.started_at_ms;
        // No event polling while paused. Wait only for active workers to park
        // or finish a non-interruptible save, never on the window thread.
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(20));
            let state = handle.state::<crate::AppState>();
            let mut store = state.agent.store.lock().unwrap();
            let Some(t) = store.tasks.iter_mut().find(|t| t.id == id && t.started_at_ms == started && t.state == "pausing") else { break };
            let Some(token) = t.live.as_ref() else { break };
            if !token.pause_requested() { break; }
            if token.is_paused() {
                t.elapsed_ms = token.active_time().as_millis() as u64;
                t.state = "paused".into();
                emit(&handle, t);
                break;
            }
        });
    } else if !paused {
        t.state = "running".into();
    }
    t.elapsed_ms = token.active_time().as_millis() as u64;
    emit(&app, t);
    Ok(serde_json::json!({"task_id":task_id,"state":t.state,"elapsed_ms":t.elapsed_ms}))
}

pub fn dispatch(app: &AppHandle, r: Request) -> Response {
    let state = app.state::<crate::AppState>();
    let c = &state.agent;
    if r.instance_id != *c.instance.lock().unwrap() {
        return error(
            app,
            69,
            "APP_INSTANCE_CHANGED",
            "应用已重新启动；旧请求不会自动执行，请重新查询任务状态",
        );
    }
    if !c.enabled.load(Ordering::SeqCst) {
        return error(app, 77, "CONTROL_DISABLED", "本机 Agent 控制未启用");
    }
    if !["status", "check", "report-error"].contains(&r.action.as_str()) {
        if !c.ready.load(Ordering::SeqCst) {
            return error(app, 75, "INITIALIZING", "正在读取任务恢复记录，请稍后查询");
        }
        if let Some(e) = c.load_error.lock().unwrap().clone() {
            return error(app, 74, "JOURNAL_UNAVAILABLE", e);
        }
    }
    if ["check", "submit"].contains(&r.action.as_str()) && r.settings.execution.enabled() {
        return error(
            app,
            71,
            "SSD_STAGING_FROZEN",
            "SSD 中转暂不提供；未读取工作目录或复制素材。请明确选择直接处理后重新提交。",
        );
    }
    match r.action.as_str() {
        "report-error" => error(
            app,
            2,
            "CLIENT_ARGUMENT",
            r.client_message.chars().take(2000).collect::<String>(),
        ),
        "status" => {
            let s = c.store.lock().unwrap();
            if r.task_id.is_empty() {
                // Large histories return a complete index. status --task retains all details.
                let indexed = s.tasks.len() > 32 || s.tasks.iter().map(|t| t.jobs.len()).sum::<usize>() > 2048;
                let tasks: Vec<_> = s.tasks.iter().map(|t| if indexed {
                    serde_json::json!({"id":t.id,"state":t.state,"request_id":t.request_id,
                        "overall":t.overall,"result_code":t.result_code,"job_count":t.jobs.len(),"origin":t.origin})
                } else { serde_json::json!(t) }).collect();
                Response::ok(
                    serde_json::json!({"enabled":true,"summary_only":indexed,"initialized":c.ready.load(Ordering::SeqCst),"journal_error":c.load_error.lock().unwrap().clone().or_else(||c.persistence_error.lock().unwrap().clone()),"tasks":tasks,"last_error":s.last_error}),
                )
            } else {
                match s.tasks.iter().find(|t| t.id == r.task_id) {
                    Some(t) => {
                        let mut v = serde_json::to_value(t).unwrap();
                        v["journal_error"] = c.persistence_error.lock().unwrap().clone().into();
                        Response::ok(v)
                    }
                    None => error(app, 2, "UNKNOWN_TASK", "任务编号不存在"),
                }
            }
        }
        "pause" | "resume" => match pause_batch(app.clone(), r.task_id, r.action == "pause") {
            Ok(v) => Response::ok(v),
            Err(e) => error(app, 2, "NOT_PAUSABLE", e),
        },
        "stop" => {
            let slot = state.cancel.lock().unwrap();
            let s = c.store.lock().unwrap();
            if !s.tasks.iter().any(|t| t.id == r.task_id && t.active()) {
                return error(app, 2, "NOT_RUNNING", "指定任务未在运行");
            }
            if let Some(token) = slot.as_ref() { token.cancel(); }
            Response::ok(serde_json::json!({"task_id":r.task_id,"state":"stopping"}))
        }
        "check" | "submit" => {
            let _op = match c.operation.try_lock() {
                Ok(g) => g,
                Err(_) => return error(app, 75, "BUSY", "正在接受另一项任务，请稍后重试"),
            };
            if let Err(e) = r.settings.validate() {
                return error(app, 2, "INVALID_ARGUMENT", e);
            }
            if r.action == "check" {
                return match batch::check_read_only(
                    &crate::ffmpeg_bin(),
                    &r.inputs,
                    &r.settings,
                    &stamp(),
                    state.hw.get(),
                ) {
                    Ok(result) => Response::ok(result),
                    Err(e) => {
                        let mut response = error(app, e.code, e.kind, e.message);
                        if !e.jobs.is_empty() {
                            response.data = serde_json::json!({"jobs":e.jobs});
                        }
                        response
                    }
                };
            }
            let fp = fingerprint(&r.inputs, &r.settings);
            if r.action == "submit" {
                if r.request_id.is_empty()
                    || r.request_id.len() > 128
                    || !r
                        .request_id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
                {
                    return error(
                        app,
                        2,
                        "INVALID_REQUEST_ID",
                        "请提供 1–128 字符的稳定 request_id（字母、数字、-_.）",
                    );
                }
                let existing = {
                    c.store
                        .lock()
                        .unwrap()
                        .tasks
                        .iter()
                        .find(|t| t.request_id == r.request_id)
                        .cloned()
                };
                if let Some(t) = existing {
                    if t.fingerprint != fp {
                        return error(
                            app,
                            73,
                            "IDEMPOTENCY_CONFLICT",
                            "相同 request_id 的参数不同，未创建新任务",
                        );
                    }
                    return if t.state == "planned" {
                        match launch(app, &t.id, None, "cli") {
                            Ok(t) => Response::ok(t),
                            Err(e) => launch_error(app, e),
                        }
                    } else {
                        Response::ok(t)
                    };
                }
                if let Some(receipt) = c.store.lock().unwrap().receipts.get(&r.request_id).cloned()
                {
                    return if receipt.fingerprint == fp {
                        Response::ok(
                            serde_json::json!({"id":receipt.id,"state":"archived","message":"此请求已经执行过，历史详情已归档；未创建重复任务"}),
                        )
                    } else {
                        error(
                            app,
                            73,
                            "IDEMPOTENCY_CONFLICT",
                            "此 request_id 已使用，参数不同，未执行",
                        )
                    };
                }
                if state.cancel.lock().unwrap().is_some() {
                    return error(app, 75, "BUSY", "界面或接口已有任务在执行");
                }
            }
            let initial_replace_revision = match workspace_admission(app, r.replace_workspace) {
                Ok(revision) => revision,
                Err(response) => return response,
            };
            let jobs = match batch::plan(
                &openjoincut_engine::probe::ffprobe_from_ffmpeg(&crate::ffmpeg_bin()),
                &r.inputs,
                &r.settings,
                &stamp(),
            ) {
                Ok(j) => j,
                Err(e) => return error(app, 2, "PLAN_FAILED", e),
            };
            if let Err(message)=batch::validate_plan(&jobs) {
                let mut e = error(
                    app,
                    2,
                    "PLAN_FAILED",
                    message,
                );
                e.data = serde_json::json!({"jobs":jobs});
                return e;
            }
            for job in jobs.iter().filter(|j|j.status=="pending") {
                let parent=std::path::Path::new(&job.output).parent().unwrap();
                if let Err(e)=openjoincut_engine::fs_policy::ensure_mutation_allowed(parent){return error(app,71,"EXECUTION_PREFLIGHT",e)}
            }
            let hardware =
                crate::hardware_cached(&state, &crate::ffmpeg_bin(), Some(&r.settings.hw));
            if let Err(e) = batch::validate_commands(
                &crate::ffmpeg_bin(),
                &r.inputs,
                &r.settings,
                &hardware,
                &jobs,
            ) {
                return error(app, 2, "ENCODING_PARAMETERS", e);
            }
            let budget = match batch::execution_check(&r.inputs, &r.settings, &jobs) {
                Ok(b) => b,
                Err(e) => return error(app, 71, "EXECUTION_PREFLIGHT", e),
            };
            let _ = budget;
            let replace_revision = match workspace_admission(app, r.replace_workspace) {
                Ok(revision) => revision,
                Err(response) => return response,
            };
            // Authorization from the request must not silently apply to edits made
            // during preflight. The webview also checks the revision before adoption.
            if replace_revision.is_some() && replace_revision != initial_replace_revision {
                return error(app, 73, "WORKSPACE_DIRTY", "提交期间窗口内容已更改，请重新确认是否替换");
            }
            let id = format!("task-{}", control::nonce());
            let task = Task {
                id: id.clone(),
                request_id: r.request_id,
                fingerprint: fp,
                origin: "cli".into(),
                inputs: r.inputs,
                settings: r.settings,
                jobs,
                state: "planned".into(),
                overall: 0.,
                error: String::new(),
                result_code: 0,
                started_at_ms: 0,
                elapsed_ms: 0,
                live: None, can_pause: false, replace_revision,
            };
            {
                let mut s = c.store.lock().unwrap();
                s.receipts.insert(
                    task.request_id.clone(),
                    Receipt {
                        id: task.id.clone(),
                        fingerprint: task.fingerprint.clone(),
                    },
                );
                s.tasks.push(task);
            }
            match launch(app, &id, None, "cli") {
                Ok(t) => Response::ok(t),
                Err(e) => launch_error(app, e),
            }
        }
        "continue" | "retry" | "retry-save" => {
            let _op = match c.operation.try_lock() {
                Ok(g) => g,
                Err(_) => return error(app, 75, "BUSY", "控制请求正在处理"),
            };
            match launch(app, &r.task_id, Some((&r.action, &r.indices)), "cli") {
                Ok(t) => Response::ok(t),
                Err(e) => launch_error(app, e),
            }
        }
        _ => error(app, 2, "INVALID_ACTION", "不支持的控制动作"),
    }
}
fn launch(
    app: &AppHandle,
    id: &str,
    action: Option<(&str, &[usize])>,
    origin: &str,
) -> Result<Task, LaunchError> {
    let state = app.state::<crate::AppState>();
    let c = &state.agent;
    let mut slot = state.cancel.lock().map_err(|_| "任务锁失效")?;
    if slot.is_some() {
        return Err(busy_error());
    }
    let mut store = c.store.lock().unwrap();
    let task = store
        .tasks
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or("任务编号不存在")?;
    if task.settings.execution.enabled() && action.map(|a|a.0)!=Some("retry-save") {
        return Err(LaunchError {
            code: 71,
            kind: "SSD_STAGING_FROZEN",
            message: "SSD 中转暂不提供，不能继续或重试转码；原恢复记录与成片保留。已完成转码的文件可仅重试保存。".into(),
            data: serde_json::json!({"id":id,"state":task.state}),
        });
    }
    let (operation, indices) = action.unwrap_or(("continue", &[]));
    if indices
        .iter()
        .any(|i| !task.jobs.iter().any(|j| j.index == *i))
    {
        return Err("指定的文件序号不存在".into());
    }
    let wanted: Vec<usize> = task
        .jobs
        .iter()
        .filter(|j| {
            (indices.is_empty() || indices.contains(&j.index))
                && match operation {
                    "retry-save" => ["save_error", "cleanup_pending"].contains(&j.status.as_str()),
                    "retry" => ["error", "cancelled"].contains(&j.status.as_str()),
                    _ => ["pending", "cancelled"].contains(&j.status.as_str()),
                }
        })
        .map(|j| j.index)
        .collect();
    if wanted.is_empty() {
        if operation == "continue"
            && task
                .jobs
                .iter()
                .all(|j| ["done", "skipped"].contains(&j.status.as_str()))
        {
            task.state = "done".into();
            task.overall = 100.;
            task.origin = origin.into();
            let snapshot = task.clone();
            drop(store);
            drop(slot);
            save_or_stop(app, c, id);
            emit(app, &snapshot);
            return Ok(snapshot);
        }
        return Err("没有符合此操作的项目；保存失败请使用 retry-save，不会重新编码".into());
    }
    if operation != "retry-save" {
        for j in task.jobs.iter().filter(|j| wanted.contains(&j.index)) {
            batch::cleanup_interrupted(j)?;
        }
        if task.jobs.iter().any(|j|wanted.contains(&j.index)){
        let fresh = batch::plan(
            &openjoincut_engine::probe::ffprobe_from_ffmpeg(&crate::ffmpeg_bin()),
            &task.inputs,
            &task.settings,
            &stamp(),
        )?;
        for i in &wanted {
            let j = task.jobs.iter_mut().find(|j| j.index == *i).unwrap();
            *j = fresh[*i].clone();
        }
        }
        if task
            .jobs
            .iter()
            .any(|j| wanted.contains(&j.index) && j.status == "error")
        {
            return Err("重查素材或参数失败，未开始执行".into());
        }
    }
    let token = CancelToken::new();
    *slot = Some(token.clone());
    task.started_at_ms = (control::nonce() / 1000000) as u64;
    task.elapsed_ms = 0;
    task.live = Some(token.clone());
    task.can_pause = cfg!(target_os="macos") && operation != "retry-save";
    task.state = "running".into();
    task.origin = origin.into();
    task.error.clear();
    task.result_code = 0;
    let snapshot = task.clone();
    let op = operation.to_string();
    drop(store);
    drop(slot);
    if let Err(e) = save(c, id) {
        *c.persistence_error.lock().unwrap() = Some(e.clone());
        {
            let mut store = c.store.lock().unwrap();
            let t = store.tasks.iter_mut().find(|t| t.id == id).unwrap();
            t.live = None; t.can_pause = false;
            t.state = "planned".into();
            t.error = format!("任务记录保存失败，未启动编码：{e}");
            t.result_code = 74;
        }
        *state.cancel.lock().unwrap() = None;
        return Err(LaunchError {
            code: 74,
            kind: "JOURNAL_IO",
            message: format!("任务记录保存失败，未启动；修复目录后可使用同一 request_id 重试：{e}"),
            data: serde_json::json!({"id":id,"state":"planned"}),
        });
    }
    emit_current(app, c, id);
    let app = app.clone();
    let id = id.to_string();
    let inputs = snapshot.inputs.clone();
    let settings = snapshot.settings.clone();
    let jobs = snapshot
        .jobs
        .iter()
        .filter(|j| wanted.contains(&j.index) && ["pending"].contains(&j.status.as_str()))
        .cloned()
        .collect();
    let retry_jobs = snapshot.jobs.clone();
    std::thread::spawn(move || {
        let state = app.state::<crate::AppState>();
        let _guard = crate::JobGuard(&state.cancel);
        let result = if op == "retry-save" {
            let mut result = Vec::new();
            let mut failure = None;
            for j in retry_jobs.into_iter().filter(|j| wanted.contains(&j.index)) {
                match batch::retry_save_controlled(&crate::ffmpeg_bin(), j, &inputs, &token, |j| {
                    update_job(&app, &id, j.clone(), None)
                }) {
                    Ok(j) => {
                        update_job(&app, &id, j.clone(), None);
                        result.push(j)
                    }
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
            }
            if let Some(e) = failure {
                Err(e)
            } else {
                Ok(result)
            }
        } else {
            let hardware = crate::hardware_cached(&state, &crate::ffmpeg_bin(), Some(&settings.hw));
            batch::run(
                &crate::ffmpeg_bin(),
                &inputs,
                &settings,
                &hardware,
                jobs,
                &token,
                |e| {
                    let _ = app.emit("batch-progress", &e);
                    update_job(&app, &id, e.job, Some(e.overall));
                },
            )
        };
        let _finish = state.agent.operation.lock().unwrap();
        drop(_guard);
        let mut s = state.agent.store.lock().unwrap();
        let t = s.tasks.iter_mut().find(|t| t.id == id).unwrap();
        match result {
            Ok(jobs) => {
                for j in jobs {
                    if let Some(old) = t.jobs.iter_mut().find(|old| old.index == j.index) {
                        *old = j;
                    }
                }
            }
            Err(e) => t.error = e,
        }
        t.state = if !t.error.is_empty() || t.jobs.iter().any(|j| j.status == "error") {
            "failed"
        } else if t.jobs.iter().any(|j| batch::isolated(j)) {
            "attention_required"
        } else if t.jobs.iter().any(|j| j.status == "save_error") {
            "save_pending"
        } else if t.jobs.iter().any(|j| j.status == "cleanup_pending") {
            "cleanup_pending"
        } else if t
            .jobs
            .iter()
            .any(|j| ["pending", "cancelled"].contains(&j.status.as_str()))
        {
            "stopped"
        } else {
            "done"
        }
        .into();
        t.elapsed_ms = token.active_time().as_millis() as u64;
        t.live = None;
        t.can_pause = false;
        t.result_code = if t.result_code == 74 && !t.error.is_empty() {
            74
        } else {
            match t.state.as_str() {
                "failed" => 70,
                "save_pending" => 74,
                "attention_required" => 72,
                _ => 0,
            }
        };
        if t.state == "done" {
            t.overall = 100.;
        }
        let snap = t.clone();
        drop(s);
        save_or_stop(&app, &state.agent, &id);
        emit(&app, &snap);
    });
    Ok(snapshot)
}
fn update_job(app: &AppHandle, id: &str, job: Job, overall: Option<f64>) {
    let state = app.state::<crate::AppState>();
    let mut s = state.agent.store.lock().unwrap();
    if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
        if let Some(old) = t.jobs.iter_mut().find(|j| j.index == job.index) {
            *old = job;
        }
        if let Some(v) = overall {
            t.overall = v;
        }
        if let Some(token) = &t.live { t.elapsed_ms = token.active_time().as_millis() as u64; }
        drop(s);
        save_or_stop(app, &state.agent, id);
        emit_current(app, &state.agent, id);
    }
}
pub async fn gui_run(
    app: AppHandle,
    inputs: Vec<Input>,
    settings: Settings,
    jobs: Vec<Job>,
    all_jobs: Option<Vec<Job>>,
    task_id: Option<String>,
) -> Result<Vec<Job>, String> {
    let fresh=batch::plan(&openjoincut_engine::probe::ffprobe_from_ffmpeg(&crate::ffmpeg_bin()),&inputs,&settings,&stamp())?;
    batch::validate_plan(&fresh)?;
    let id = task_id
        .filter(|id| {
            app.state::<crate::AppState>()
                .agent
                .store
                .lock()
                .unwrap()
                .tasks
                .iter()
                .any(|t| &t.id == id)
        })
        .unwrap_or_else(|| format!("gui-{}", control::nonce()));
    let fp = fingerprint(&inputs, &settings);
    let indices: Vec<_> = jobs.iter().map(|j| j.index).collect();
    {
        let state = app.state::<crate::AppState>();
        let _op = state
            .agent
            .operation
            .try_lock()
            .map_err(|_| "另一项控制请求正在接受，未重复执行")?;
        if state.cancel.lock().unwrap().is_some() {
            return Err("已有任务正在运行，未改变当前队列".into());
        }
        {
            let mut s = state.agent.store.lock().unwrap();
            if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
                if t.fingerprint != fp {
                    return Err("执行参数已改变，请建立新队列".into());
                }
                t.jobs = all_jobs.unwrap_or(jobs);
            } else {
                s.tasks.push(Task {
                    id: id.clone(),
                    request_id: String::new(),
                    fingerprint: fp,
                    origin: "gui".into(),
                    inputs,
                    settings,
                    jobs: all_jobs.unwrap_or(jobs),
                    state: "planned".into(),
                    overall: 0.,
                    error: String::new(),
                    result_code: 0,
                    started_at_ms: 0,
                    elapsed_ms: 0,
                    live: None, can_pause: false, replace_revision: None,
                });
            }
        }
        launch(&app, &id, Some(("continue", &indices)), "gui").map_err(|e| e.message)?;
    }
    tauri::async_runtime::spawn_blocking(move || loop {
        let state = app.state::<crate::AppState>();
        let t = state
            .agent
            .store
            .lock()
            .unwrap()
            .tasks
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or("任务记录不存在")?;
        if !t.active() {
            return if t.error.is_empty() {
                Ok(t.jobs)
            } else {
                Err(t.error)
            };
        }
        std::thread::sleep(Duration::from_millis(50));
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn control_status(state: tauri::State<'_, crate::AppState>) -> serde_json::Value {
    let s = state.agent.store.lock().unwrap();
    serde_json::json!({"enabled":state.agent.enabled.load(Ordering::SeqCst),"tasks":s.tasks})
}

pub fn gui_saved(app: &AppHandle, old: &Job, updated: Job, finished: bool) {
    let state = app.state::<crate::AppState>();
    let ids: Vec<_> = state
        .agent
        .store
        .lock()
        .unwrap()
        .tasks
        .iter()
        .filter(|t| {
            t.jobs
                .iter()
                .any(|j| j.index == old.index && j.input == old.input && j.output == old.output)
        })
        .map(|t| t.id.clone())
        .collect();
    for id in ids {
        update_job(app, &id, updated.clone(), None);
        let mut s = state.agent.store.lock().unwrap();
        let t = s.tasks.iter_mut().find(|t| t.id == id).unwrap();
        if !finished {
            t.state = "running".into();
        } else if t
            .jobs
            .iter()
            .all(|j| ["done", "skipped"].contains(&j.status.as_str()))
        {
            t.state = "done".into();
            t.overall = 100.;
            t.result_code = 0;
        } else {
            t.state = if t.jobs.iter().any(|j|batch::isolated(j)){t.result_code=72;"attention_required"} else if t.jobs.iter().any(|j| j.status == "save_error") {
                "save_pending"
            } else {
                "cleanup_pending"
            }
            .into();
        }
        let snap = t.clone();
        drop(s);
        save_or_stop(&app, &state.agent, &id);
        emit(app, &snap);
    }
}

pub fn gui_save_session(
    app: &AppHandle,
    inputs: &[Input],
    settings: &Settings,
    jobs: Vec<Job>,
    old: &Job,
) {
    let state = app.state::<crate::AppState>();
    let mut s = state.agent.store.lock().unwrap();
    if s.tasks.iter().any(|t| {
        t.jobs
            .iter()
            .any(|j| j.index == old.index && j.input == old.input && j.output == old.output)
    }) {
        return;
    }
    let task = Task {
        id: format!("gui-save-{}", control::nonce()),
        request_id: String::new(),
        fingerprint: fingerprint(inputs, settings),
        origin: "gui".into(),
        inputs: inputs.to_vec(),
        settings: settings.clone(),
        jobs,
        state: "running".into(),
        overall: 0.,
        error: String::new(),
        result_code: 0,
        started_at_ms: (control::nonce() / 1000000) as u64,
        elapsed_ms: 0,
        live: None, can_pause: false, replace_revision: None,
    };
    s.tasks.push(task.clone());
    drop(s);
    save_or_stop(app, &state.agent, &task.id);
    emit(app, &task);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_defaults_share_a_single_execution_fingerprint() {
        let i = Input {
            path: "/synthetic.mp4".into(),
            source: Default::default(),
        };
        let mut explicit = i.clone();
        explicit.source.picture = Some(Default::default());
        assert_eq!(
            fingerprint(&[i], &Settings::default()),
            fingerprint(&[explicit], &Settings::default())
        );
    }
    #[test]
    fn journal_retains_deduplication_receipts_without_old_task_details() {
        let mut store = Store::default();
        store.receipts.insert(
            "stable-request".into(),
            Receipt {
                id: "task-one".into(),
                fingerprint: "frozen".into(),
            },
        );
        let restored: Store = serde_json::from_slice(&serde_json::to_vec(&store).unwrap()).unwrap();
        assert!(restored.tasks.is_empty());
        assert_eq!(restored.receipts["stable-request"].id, "task-one");
        let legacy: Store = serde_json::from_str("{\"tasks\":[]}").unwrap();
        assert!(legacy.receipts.is_empty());
    }
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;
    #[test]
    fn legacy_history_plus_checkpoints_round_trip_and_fail_closed() {
        let root=std::env::temp_dir().join(format!("ojc-journal-{}",control::nonce()));
        let path=root.join("agent-tasks.json");
        let dir=root.join("agent-checkpoints");
        control::private_dir(&dir).unwrap();
        let mut s=Store::default();
        for i in 0..16 {
            s.tasks.push(Task{id:format!("old-{i}"),request_id:format!("req-{i}"),fingerprint:String::new(),
                inputs:vec![],jobs:vec![],settings:Settings::default(),overall:0.,error:"x".repeat(2*1024*1024),
                origin:"cli".into(),state:["failed","attention_required","stopped","cleanup_pending"][i%4].into(),
                started_at_ms:0,elapsed_ms:0,result_code:0,live:None,can_pause:false,replace_revision:None});
        }
        control::write_json(&path,&s).unwrap();
        assert!(control::read_json::<Store>(&path).is_err());
        let mut t=s.tasks[1].clone();
        t.error.clear();
        let updated=dir.join(checkpoint_name(&t.id));
        control::write_json(&updated,&t).unwrap();
        t.id="new".into();t.request_id="new-req".into();
        let new=dir.join(checkpoint_name(&t.id));
        control::write_json(&new,&t).unwrap();
        drop(s);
        let loaded=load_store(&path).unwrap();
        assert_eq!(loaded.tasks.len(),17);
        assert_eq!(loaded.tasks[1].error,"");
        assert_eq!(loaded.receipts["new-req"].id,"new");
        assert_eq!(loaded.receipts["req-1"].id,"old-1");
        drop(loaded);
        t.request_id="req-1".into();
        control::write_json(&new,&t).unwrap();
        assert!(load_store(&path).is_err());
        std::fs::write(&new,b"{").unwrap();
        assert!(load_store(&path).is_err());
        for p in [path,updated,new] {std::fs::remove_file(p).unwrap();}
        std::fs::remove_dir(dir).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
