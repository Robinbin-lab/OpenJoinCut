//! Optional serial SSD execution. Original media identities and final names stay outside this module.
use crate::{CancelToken, MergeError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Execution {
    pub mode: String,
    pub work_dir: String,
    #[serde(deserialize_with="read_legacy_verification")]
    pub verification: String,
}
fn read_legacy_verification<'de,D:serde::Deserializer<'de>>(d:D)->Result<String,D::Error>{let s=String::deserialize(d)?;Ok(if s=="decode"{"sha256".into()}else{s})}
impl Default for Execution {
    fn default() -> Self {
        Self {
            mode: "direct".into(),
            work_dir: String::new(),
            verification: "sha256".into(),
        }
    }
}
impl Execution {
    /// Product entry points no longer offer staging. Historical records remain
    /// readable so a completed output can still be saved without re-encoding.
    pub fn validate_new_task(&self) -> Result<(), String> {
        if self.enabled() {
            return Err("SSD 中转暂不提供；未复制或处理素材。请明确选择直接处理后重试，原有成片和恢复记录保留。".into());
        }
        self.validate()
    }
    pub fn enabled(&self) -> bool {
        self.mode == "ssd"
    }
    pub fn validate(&self) -> Result<(), String> {
        if !["direct", "ssd"].contains(&self.mode.as_str())
            || !["quick", "sha256"].contains(&self.verification.as_str())
        {
            return Err("执行方式或校验强度不受支持".into());
        }
        if self.work_dir.contains('\0')
            || self.work_dir.len() > 8192
            || self.enabled() && (!Path::new(&self.work_dir).is_absolute())
        {
            return Err("SSD 中转需要有效的绝对工作目录；不会自动切换为直接处理".into());
        }
        Ok(())
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Budget {
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub intermediate_bytes: u64,
    pub margin_bytes: u64,
    pub required_bytes: u64,
    pub available_bytes: u64,
    #[serde(default)]
    pub final_output_required: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Progress {
    pub stage: String,
    pub percent: f64,
    pub done: f64,
    pub total: f64,
    pub rate: f64,
    pub remaining_seconds: Option<f64>,
    pub elapsed_ms: u64,
    pub unit: String,
    pub recovery: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Output {
    pub local: String,
    pub destination: String,
    pub bytes: u64,
    pub sha256: String,
    pub saved: bool,
    pub verified: bool,
    #[serde(default)]
    pub return_cleanup: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub format: String,
    pub id: String,
    pub root: String,
    pub originals: Vec<String>,
    pub copies: Vec<String>,
    pub outputs: Vec<Output>,
    pub owned: Vec<String>,
    #[serde(default)]
    pub owned_dirs: Vec<String>,
    pub phase: String,
    #[serde(deserialize_with="read_legacy_verification")]
    pub verification: String,
    pub timings_ms: BTreeMap<String, u64>,
    pub error: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Outcome {
    pub outputs: Vec<String>,
    pub output_bytes: u64,
    pub cleanup_pending: bool,
    pub recovery: String,
    pub timings_ms: BTreeMap<String, u64>,
}
static REGISTRY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
pub fn set_registry_dir(path: PathBuf) -> Result<(), String> {
    REGISTRY.set(path).map_err(|_| "中转注册目录已固定".into())
}
fn registry() -> PathBuf {
    REGISTRY
        .get_or_init(|| {
            #[cfg(unix)]
            let uid = unsafe { libc::getuid() };
            #[cfg(not(unix))]
            let uid = std::process::id();
            std::env::temp_dir().join(format!("openjoincut-stage-registry-{uid}"))
        })
        .clone()
}
fn registry_file(root: &str) -> PathBuf {
    let mut h = Sha256::new();
    h.update(root.as_bytes());
    registry().join(format!("{:x}.json", h.finalize()))
}
fn register(root: &str, id: &str) -> Result<(), MergeError> {
    crate::control::private_dir(&registry()).map_err(|e| io(e.to_string()))?;
    crate::control::write_json(
        &registry_file(root),
        &serde_json::json!({"format":"OpenJoinCut-owned-stage-v1","root":root,"id":id}),
    )
    .map_err(|e| io(e.to_string()))
}
fn registered(root: &str, id: &str) -> bool {
    crate::control::read_json::<serde_json::Value>(&registry_file(root)).is_ok_and(|r| {
        r["format"] == "OpenJoinCut-owned-stage-v1" && r["root"] == root && r["id"] == id
    })
}
pub struct Task {
    pub record: Record,
    record_path: PathBuf,
    phase_started: Instant,
}
fn io(s: impl Into<String>) -> MergeError {
    MergeError::Io(s.into())
}
fn cancelled(token: &CancelToken) -> Result<(), MergeError> {
    if token.is_cancelled() {
        Err(MergeError::Cancelled)
    } else {
        Ok(())
    }
}
pub fn free_space(path: &Path) -> Result<u64, String> {
    let mut existing = path.to_path_buf();
    while !existing.exists() {
        if !existing.pop() {
            return Err("找不到输出目录所在磁盘".into());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let p =
            std::ffi::CString::new(existing.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe { libc::statvfs(p.as_ptr(), s.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let s = unsafe { s.assume_init() };
        Ok((s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(p: *const u16, a: *mut u64, b: *mut u64, c: *mut u64) -> i32;
        }
        let p: Vec<_> = existing.as_os_str().encode_wide().chain(Some(0)).collect();
        let (mut a, mut b, mut c) = (0, 0, 0);
        if unsafe { GetDiskFreeSpaceExW(p.as_ptr(), &mut a, &mut b, &mut c) } == 0 {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(a)
        }
    }
}
pub fn volume_budget(outputs: &[(String, u64)]) -> Result<u64, String> {
    let mut volumes: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for (path, estimated) in outputs {
        let mut parent = Path::new(path)
            .parent()
            .ok_or("输出目录无效")?
            .to_path_buf();
        while !parent.exists() {
            if !parent.pop() {
                return Err("输出磁盘不可用".into());
            }
        }
        let available = free_space(&parent)?;
        #[cfg(unix)]
        let key = {
            use std::os::unix::fs::MetadataExt;
            std::fs::metadata(&parent)
                .map_err(|e| e.to_string())?
                .dev()
                .to_string()
        };
        #[cfg(not(unix))]
        let key = parent
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_default();
        let item = volumes.entry(key).or_insert((available, 0));
        item.1 = item.1.saturating_add(*estimated);
    }
    let mut total = 0u64;
    for (_, (available, estimated)) in volumes {
        let required = estimated.saturating_add((64 * 1024 * 1024).max(estimated / 10));
        if required > available {
            return Err(format!("最终输出磁盘空间不足：保守成片预算与余量需要 {required} 字节，当前可用 {available}；尚未开始复制或编码"));
        }
        total = total.saturating_add(required);
    }
    Ok(total)
}
fn absolute_future(path: &Path) -> Result<PathBuf, String> {
    let mut p = path.to_path_buf();
    let mut rest = Vec::new();
    while !p.exists() {
        rest.push(p.file_name().ok_or("目录关系无效")?.to_os_string());
        if !p.pop() {
            return Err("目录关系无效".into());
        }
    }
    let mut p = std::fs::canonicalize(p).map_err(|e| e.to_string())?;
    for name in rest.into_iter().rev() {
        if name == ".." || name == "." {
            return Err("目录不能包含未解析的 .. 或 .".into());
        }
        p.push(name);
    }
    Ok(p)
}
fn reserved(path: &Path) -> bool {
    path.components().any(|c| {
        c.as_os_str()
            .to_string_lossy()
            .starts_with(".openjoincut-stage_")
    })
}
pub fn budget(
    execution: &Execution,
    inputs: &[String],
    destinations: &[String],
    output_estimate: Option<u64>,
    serial: bool,
) -> Result<Budget, String> {
    execution.validate()?;
    if !execution.enabled() {
        return Ok(Budget::default());
    }
    crate::fs_policy::ensure_staging_allowed(Path::new(&execution.work_dir))?;
    let a = std::fs::canonicalize(&execution.work_dir).map_err(|e| e.to_string())?;
    if !a.is_dir() || reserved(&a) {
        return Err("工作目录 A 必须是现有目录，且不能位于其他中转任务内".into());
    }
    let mut sizes = Vec::new();
    for p in inputs {
        let file = std::fs::canonicalize(p).map_err(|e| format!("素材不可用：{e}"))?;
        if reserved(&file) {
            return Err("不能把中转任务内的临时副本当作原素材".into());
        }
        let meta = std::fs::metadata(&file).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("素材必须是普通文件".into());
        }
        sizes.push(meta.len());
    }
    for p in destinations {
        crate::fs_policy::ensure_staging_allowed(Path::new(p).parent().unwrap_or(Path::new(".")))?;
        let b = absolute_future(Path::new(p))?;
        if reserved(&b) {
            return Err("最终成片不能输出到会被清理的中转任务子目录".into());
        }
        crate::output::protect_inputs(p, inputs.iter().map(String::as_str))
            .map_err(|e| e.to_string())?;
    }
    let input = if serial {
        sizes.into_iter().max().unwrap_or(0)
    } else {
        sizes.into_iter().sum()
    };
    let output = output_estimate
        .unwrap_or(input.saturating_mul(2))
        .max(input.saturating_mul(2));
    let intermediate = input.saturating_mul(3);
    let subtotal = input.saturating_add(output).saturating_add(intermediate);
    let margin = (256 * 1024 * 1024).max(subtotal / 10);
    let required = subtotal.saturating_add(margin);
    let available = free_space(&a)?;
    if required > available {
        return Err(format!("SSD 可用空间不足：预计至少需要 {required} 字节（输入 {input}、成片预算 {output}、修复及处理中间文件 {intermediate}、余量 {margin}），当前 {available}；未复制素材，不会切换执行方式"));
    }
    for p in destinations {
        let available = free_space(Path::new(p).parent().ok_or("最终目录无效")?)?;
        if output.saturating_add(64 * 1024 * 1024) > available {
            return Err(format!(
                "最终输出磁盘空间不足：成片预算 {output} 字节，当前 {available}；未开始处理"
            ));
        }
    }
    Ok(Budget {
        input_bytes: input,
        output_bytes: output,
        intermediate_bytes: intermediate,
        margin_bytes: margin,
        required_bytes: required,
        available_bytes: available,
        final_output_required: output,
    })
}
fn hash(
    path: &Path,
    token: &CancelToken,
    mut progress: impl FnMut(u64, u64, f64, u64),
) -> Result<String, MergeError> {
    let total = std::fs::metadata(path)
        .map_err(|e| io(e.to_string()))?
        .len();
    let mut f = std::fs::File::open(path).map_err(|e| io(e.to_string()))?;
    let mut buf = vec![0; 4 * 1024 * 1024];
    let mut h = Sha256::new();
    let (mut done, start) = (0, Instant::now());
    loop {
        cancelled(token)?;
        let n = f.read(&mut buf).map_err(|e| io(e.to_string()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        done += n as u64;
        progress(
            done,
            total,
            done as f64 / start.elapsed().as_secs_f64().max(0.001),
            start.elapsed().as_millis() as u64,
        );
    }
    Ok(format!("{:x}", h.finalize()))
}
fn copy(
    from: &Path,
    to: &Path,
    token: &CancelToken,
    progress: impl FnMut(u64, u64, f64, u64),
) -> Result<String, MergeError> {
    copy_to(from, to, None, token, progress)
}
fn copy_to(
    from: &Path,
    to: &Path,
    reserved: Option<std::fs::File>,
    token: &CancelToken,
    mut progress: impl FnMut(u64, u64, f64, u64),
) -> Result<String, MergeError> {
    let before = std::fs::metadata(from).map_err(|e| io(e.to_string()))?;
    let total = before.len();
    let mut src = std::fs::File::open(from).map_err(|e| io(e.to_string()))?;
    let mut dst = if let Some(file) = reserved {
        file
    } else {
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(to)
            .map_err(|e| io(e.to_string()))?
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        dst.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|e| io(e.to_string()))?;
    }
    let mut h = Sha256::new();
    let mut buf = vec![0; 4 * 1024 * 1024];
    let start = Instant::now();
    let mut done = 0;
    loop {
        cancelled(token)?;
        let n = src.read(&mut buf).map_err(|e| io(e.to_string()))?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n]).map_err(|e| io(e.to_string()))?;
        h.update(&buf[..n]);
        done += n as u64;
        progress(
            done,
            total,
            done as f64 / start.elapsed().as_secs_f64().max(0.001),
            start.elapsed().as_millis() as u64,
        );
    }
    dst.sync_all().map_err(|e| io(e.to_string()))?;
    let after = std::fs::metadata(from).map_err(|e| io(e.to_string()))?;
    if done != total || after.len() != total || before.modified().ok() != after.modified().ok() {
        return Err(io("复制期间源文件发生变化，未开始处理"));
    }
    Ok(format!("{:x}", h.finalize()))
}
impl Task {
    pub fn record_path(&self) -> String {
        self.record_path.to_string_lossy().into_owned()
    }
    fn persist(&self) -> Result<(), MergeError> {
        crate::control::write_json(&self.record_path, &self.record).map_err(|e| io(e.to_string()))
    }
    fn owned(&mut self, p: &Path) -> Result<(), MergeError> {
        let root = Path::new(&self.record.root);
        let name = p
            .strip_prefix(root)
            .map_err(|_| io("任务文件越出工作子目录"))?;
        if name == Path::new("task.json")
            || name.components().count() > 2
            || name
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(io("任务文件路径无效"));
        }
        let name = name.to_string_lossy().into_owned();
        if !self.record.owned.contains(&name) {
            self.record.owned.push(name);
        }
        self.persist()
    }
    fn event(
        &self,
        key: &str,
        done: f64,
        total: f64,
        rate: f64,
        elapsed: u64,
        emit: &mut impl FnMut(Progress),
    ) {
        emit(Progress {
            stage: key.into(),
            percent: if total > 0. {
                (done / total * 100.).clamp(0., 100.)
            } else {
                0.
            },
            done,
            total,
            rate,
            remaining_seconds: if rate > 0. {
                Some((total - done).max(0.) / rate)
            } else {
                None
            },
            elapsed_ms: elapsed,
            unit: "bytes".into(),
            recovery: self.record_path(),
        });
    }
    pub fn prepare(
        execution: &Execution,
        inputs: &[String],
        output: &str,
        token: &CancelToken,
        mut emit: impl FnMut(Progress),
    ) -> Result<Self, MergeError> {
        budget(execution, inputs, &[output.into()], None, false).map_err(io)?;
        crate::output::preflight(output)?;
        let root =
            crate::workdir::create(Some(Path::new(&execution.work_dir)), ".openjoincut-stage")?;
        crate::control::private_dir(&root).map_err(|e| io(e.to_string()))?;
        let canonical = std::fs::canonicalize(&root).map_err(|e| io(e.to_string()))?;
        let record_path = canonical.join("task.json");
        let id = canonical
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut task = Self {
            record: Record {
                format: "OpenJoinCut SSD task v1".into(),
                id,
                root: canonical.to_string_lossy().into_owned(),
                originals: inputs.to_vec(),
                copies: vec![],
                outputs: vec![],
                owned: vec![],
                owned_dirs: vec![],
                phase: "copying".into(),
                verification: execution.verification.clone(),
                timings_ms: BTreeMap::new(),
                error: String::new(),
            },
            record_path,
            phase_started: Instant::now(),
        };
        register(&task.record.root, &task.record.id)?;
        task.persist()?;
        let started = Instant::now();
        let total: u64 = inputs
            .iter()
            .filter_map(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .sum();
        let mut copied = 0;
        let mut copy_ms = 0u64;
        let mut verify_ms = 0u64;
        for (i, original) in inputs.iter().enumerate() {
            let directory = format!("input-{i:04}");
            task.record.owned_dirs.push(directory.clone());
            task.persist()?;
            let source_dir = canonical.join(directory);
            std::fs::create_dir(&source_dir).map_err(|e| io(e.to_string()))?;
            crate::control::private_dir(&source_dir).map_err(|e| io(e.to_string()))?;
            let target = source_dir.join(
                Path::new(original)
                    .file_name()
                    .ok_or_else(|| io("源文件名无效"))?,
            );
            task.owned(&target)?;
            let copy_start = Instant::now();
            let expected = copy(Path::new(original), &target, token, |d, _t, _r, _ms| {
                let done = copied + d;
                let elapsed_ms = copy_ms + copy_start.elapsed().as_millis() as u64;
                task.event(
                    "copying",
                    done as f64,
                    total as f64,
                    done as f64 / (elapsed_ms as f64 / 1000.).max(0.001),
                    elapsed_ms,
                    &mut emit,
                );
            })?;
            copy_ms += copy_start.elapsed().as_millis() as u64;
            let verify_start = Instant::now();
            if execution.verification != "quick" {
                let actual = hash(&target, token, |d, t, r, ms| {
                    task.event("verify_input", d as f64, t as f64, r, ms, &mut emit)
                })?;
                if actual != expected {
                    return Err(io("SSD 素材副本摘要不一致，未开始处理"));
                }
            }
            verify_ms += verify_start.elapsed().as_millis() as u64;
            copied += std::fs::metadata(&target)
                .map_err(|e| io(e.to_string()))?
                .len();
            task.record
                .copies
                .push(target.to_string_lossy().into_owned());
            task.persist()?;
        }
        task.record.timings_ms.insert("copying".into(), copy_ms);
        task.record
            .timings_ms
            .insert("verify_input".into(), verify_ms);
        task.record.timings_ms.insert(
            "copying_and_input_verification".into(),
            started.elapsed().as_millis() as u64,
        );
        task.record.phase = "processing".into();
        task.persist()?;
        task.phase_started = Instant::now();
        task.event("processing", 0., 0., 0., 0, &mut emit);
        Ok(task)
    }
    pub fn local_output(&mut self, destination: &str) -> Result<String, MergeError> {
        let name = Path::new(destination)
            .file_name()
            .ok_or_else(|| io("输出名称无效"))?;
        let p = Path::new(&self.record.root).join(name);
        self.owned(&p)?;
        Ok(p.to_string_lossy().into_owned())
    }
    pub fn ready(&mut self, outputs: &[String], destination: &str) -> Result<(), MergeError> {
        self.record.timings_ms.insert(
            "processing".into(),
            self.phase_started.elapsed().as_millis() as u64,
        );
        self.record.outputs.clear();
        let parent = Path::new(destination)
            .parent()
            .ok_or_else(|| io("最终输出目录无效"))?;
        for out in outputs {
            let local = Path::new(out);
            self.owned(local)?;
            let bytes = std::fs::metadata(local)
                .map_err(|e| io(e.to_string()))?
                .len();
            if bytes == 0 {
                return Err(io("处理中未生成完整成片"));
            }
            let dest = parent.join(local.file_name().ok_or_else(|| io("成片名称无效"))?);
            self.record.outputs.push(Output {
                local: out.clone(),
                destination: dest.to_string_lossy().into_owned(),
                bytes,
                sha256: String::new(),
                saved: false,
                verified: false,
                return_cleanup: vec![],
            });
        }
        self.record.phase = "ready".into();
        self.persist()
    }
    pub fn resume(record_path: &str) -> Result<Self, MergeError> {
        let p = Path::new(record_path);
        if p.file_name().is_none_or(|n| n != "task.json") || p.is_symlink() {
            return Err(io("中转恢复记录无效"));
        }
        let record: Record =
            crate::control::read_json(p).map_err(|e| io(format!("中转记录不可用：{e}")))?;
        let root = std::fs::canonicalize(p.parent().ok_or_else(|| io("中转目录无效"))?)
            .map_err(|e| io(e.to_string()))?;
        if record.format != "OpenJoinCut SSD task v1"
            || root.to_string_lossy() != record.root
            || !record.id.starts_with(".openjoincut-stage_")
            || root.file_name().unwrap().to_string_lossy() != record.id
            || p.parent().unwrap().is_symlink()
        {
            return Err(io("中转任务身份不匹配，未操作文件"));
        }
        if !registered(&record.root, &record.id) {
            return Err(io("此目录未登记为本程序创建的中转任务，未操作文件"));
        }
        for dir in &record.owned_dirs {
            if Path::new(dir).components().count() != 1
                || dir == "."
                || dir == ".."
                || !dir.starts_with("input-")
            {
                return Err(io("任务目录清单无效"));
            }
            if root.join(dir).is_symlink() {
                return Err(io("任务输入目录被替换为符号链接，未操作文件"));
            }
        }
        for name in &record.owned {
            let n = Path::new(name);
            if n == Path::new("task.json")
                || n.components().count() > 2
                || n.components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
                || n.components().count() == 2
                    && !record.owned_dirs.iter().any(|d| n.starts_with(d))
            {
                return Err(io("中转文件清单无效"));
            }
        }
        for out in &record.outputs {
            for pending in &out.return_cleanup {
                let p = Path::new(pending);
                let folder = p.parent().ok_or_else(|| io("回传清理路径无效"))?;
                if folder.parent() != Path::new(&out.destination).parent()
                    || !folder.file_name().is_some_and(|n| {
                        n.to_string_lossy().starts_with(".openjoincut-export-job_")
                    })
                    || p.file_stem().is_none_or(|n| n != "result")
                    || p.extension() != Path::new(&out.destination).extension()
                {
                    return Err(io("回传清理路径越界，未操作文件"));
                }
            }
            if Path::new(&out.local).parent() != Some(root.as_path())
                || !record.owned.contains(
                    &Path::new(&out.local)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                )
                || absolute_future(Path::new(&out.destination))
                    .map_err(io)?
                    .starts_with(&root)
            {
                return Err(io("成片或最终目录不符合中转记录"));
            }
        }
        Ok(Self {
            record,
            record_path: p.into(),
            phase_started: Instant::now(),
        })
    }
    pub fn publish(
        &mut self,
        ffmpeg: &str,
        token: &CancelToken,
        mut emit: impl FnMut(Progress),
    ) -> Result<Outcome, MergeError> {
        if !["ready", "returning", "verifying", "cleanup_pending", "done"]
            .contains(&self.record.phase.as_str())
        {
            return Err(io(
                "中转尚未完成编码；可清理未完成副本后重新处理，不能将部分文件当作成片",
            ));
        }
        crate::fs_policy::ensure_staging_allowed(Path::new(&self.record.root)).map_err(io)?;
        for out in &self.record.outputs { crate::fs_policy::ensure_staging_allowed(Path::new(&out.destination).parent().unwrap_or(Path::new("."))).map_err(io)?; }
        let start = Instant::now();
        let mut copy_ms = 0;
        let mut verify_ms = 0;
        for i in 0..self.record.outputs.len() {
            cancelled(token)?;
            let out = self.record.outputs[i].clone();
            if !out.saved {
                self.record.phase = "returning".into();
                self.persist()?;
                let mut dest = PathBuf::from(&out.destination);
                let stem = dest
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let ext = dest
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let mut n = 2;
                while std::fs::symlink_metadata(&dest).is_ok() {
                    dest = dest.with_file_name(format!("{stem} ({n}).{ext}"));
                    n += 1;
                }
                let mut stage = crate::output::StagedOutput::new(&dest.to_string_lossy())?;
                self.record.outputs[i].return_cleanup.push(stage.path());
                self.persist()?;
                let t = Instant::now();
                let digest = copy_to(
                    Path::new(&out.local),
                    Path::new(&stage.path()),
                    Some(stage.open_reserved_output()?),
                    token,
                    |d, t, r, ms| self.event("returning", d as f64, t as f64, r, ms, &mut emit),
                )?;
                copy_ms += t.elapsed().as_millis() as u64;
                if std::fs::metadata(stage.path())
                    .map_err(|e| io(e.to_string()))?
                    .len()
                    != out.bytes
                {
                    return Err(io("回传字节数不一致，SSD 成片已保留"));
                }
                let t = Instant::now();
                if self.record.verification != "quick" {
                    let actual = hash(Path::new(&stage.path()), token, |d, t, r, ms| {
                        self.event("verifying", d as f64, t as f64, r, ms, &mut emit)
                    })?;
                    if actual != digest {
                        return Err(io("回传副本 SHA-256 不一致，SSD 成片已保留"));
                    }
                }
                verify_ms += t.elapsed().as_millis() as u64;
                stage.commit_new()?;
                self.record.outputs[i].destination = dest.to_string_lossy().into_owned();
                self.record.outputs[i].sha256 = digest;
                self.record.outputs[i].saved = true;
                self.persist()?;
                stage.release();
            }
            let out = self.record.outputs[i].clone();
            if !out.verified {
                self.record.phase = "verifying".into();
                self.persist()?;
                let t = Instant::now();
                let _info = crate::probe::probe(
                    &crate::probe::ffprobe_from_ffmpeg(ffmpeg),
                    &out.destination,
                )
                .map_err(MergeError::Probe)?;
                if std::fs::metadata(&out.destination)
                    .map_err(|e| io(e.to_string()))?
                    .len()
                    != out.bytes
                {
                    return Err(io("最终成片字节数不一致，SSD 成片已保留"));
                }
                if self.record.verification != "quick" {
                    let actual = hash(Path::new(&out.destination), token, |d, t, r, ms| {
                        self.event("verifying", d as f64, t as f64, r, ms, &mut emit)
                    })?;
                    if actual != out.sha256 {
                        return Err(io("最终成片摘要不符，SSD 成片已保留，请检查目标磁盘"));
                    }
                }
                verify_ms += t.elapsed().as_millis() as u64;
                self.record.outputs[i].verified = true;
                self.persist()?;
            }
        }
        *self
            .record
            .timings_ms
            .entry("returning".into())
            .or_default() += copy_ms;
        *self
            .record
            .timings_ms
            .entry("verifying".into())
            .or_default() += verify_ms;
        self.record.phase = "cleanup_pending".into();
        self.persist()?;
        self.event("cleanup", 0., 1., 0., 0, &mut emit);
        let mut return_cleanup_pending = false;
        for i in 0..self.record.outputs.len() {
            let output = self.record.outputs[i].clone();
            let mut remaining = Vec::new();
            for path in output.return_cleanup {
                let folder = Path::new(&path)
                    .parent()
                    .ok_or_else(|| io("回传清理记录路径无效"))?;
                if !folder.exists() {
                    continue;
                }
                let result =
                    crate::output::StagedOutput::resume_return_cleanup(&path, &output.destination)
                        .and_then(|stage| stage.cleanup());
                if let Err(e) = result {
                    self.record.error = format!("成片已完成，回传暂存目录待清理：{e}");
                    return_cleanup_pending = true;
                    remaining.push(path);
                }
            }
            self.record.outputs[i].return_cleanup = remaining;
        }
        self.persist()?;
        let pending = if return_cleanup_pending {
            true
        } else {
            self.cleanup().is_err()
        };
        self.record.timings_ms.insert(
            "return_verify_cleanup".into(),
            start.elapsed().as_millis() as u64,
        );
        Ok(Outcome {
            outputs: self
                .record
                .outputs
                .iter()
                .map(|o| o.destination.clone())
                .collect(),
            output_bytes: self.record.outputs.iter().map(|o| o.bytes).sum(),
            cleanup_pending: pending,
            recovery: if pending {
                self.record_path()
            } else {
                String::new()
            },
            timings_ms: self.record.timings_ms.clone(),
        })
    }
    pub fn cleanup(&mut self) -> Result<(), MergeError> {
        let root = Path::new(&self.record.root);
        crate::fs_policy::ensure_staging_allowed(root).map_err(io)?;
        let validated = Self::resume(&self.record_path())?;
        if validated.record.id != self.record.id {
            return Err(io("中转身份不符，未清理"));
        }
        drop(validated);
        for name in &self.record.owned {
            let p = root.join(name);
            if let Ok(m) = std::fs::symlink_metadata(&p) {
                if !m.is_file() && !m.file_type().is_symlink() {
                    return Err(io("中转目录包含未知目录，已保留，未清空工作目录"));
                }
                std::fs::remove_file(p)
                    .map_err(|e| io(format!("成片已完成，临时文件待清理：{e}")))?;
            }
        }
        for dir in &self.record.owned_dirs {
            let p = root.join(dir);
            if p.exists() {
                std::fs::remove_dir(&p).map_err(|e| {
                    io(format!(
                        "临时文件待清理：任务输入目录含未登记文件，未清空：{e}"
                    ))
                })?;
            }
        }
        let unknown = std::fs::read_dir(root)
            .map_err(|e| io(e.to_string()))?
            .flatten()
            .any(|e| e.file_name() != "task.json");
        if unknown {
            return Err(io(
                "成片已完成，临时文件待清理：任务子目录中存在不属于清单的文件，未删除",
            ));
        }
        std::fs::remove_file(&self.record_path).map_err(|e| io(e.to_string()))?;
        std::fs::remove_dir(root).map_err(|e| io(e.to_string()))?;
        let _ = std::fs::remove_file(registry_file(&self.record.root));
        self.record.phase = "done".into();
        Ok(())
    }
}
// No filesystem I/O from destructors. Interrupted frozen SSD tasks remain
// registered for explicit recovery/cleanup; never delete as a scope side effect.
/// Only retries return/verification/cleanup; it never decodes source media for processing.
pub fn retry(
    record: &str,
    ffmpeg: &str,
    token: &CancelToken,
    emit: impl FnMut(Progress),
) -> Result<Outcome, MergeError> {
    let mut task = Task::resume(record)?;
    task.publish(ffmpeg, token, emit)
}
pub fn is_ready(record: &str) -> bool {
    Task::resume(record).is_ok_and(|t| {
        ["ready", "returning", "verifying", "cleanup_pending"].contains(&t.record.phase.as_str())
    })
}
