//! Small local, current-user file IPC. No listener port and no process launching.
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub action: String,
    #[serde(default)]
    pub client_message: String,
    #[serde(default)]
    pub instance_id: String,
    #[serde(default)]
    pub request_id: String,
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub inputs: Vec<crate::batch::Input>,
    #[serde(default)]
    pub settings: crate::batch::Settings,
    #[serde(default)]
    pub indices: Vec<usize>,
    #[serde(default)]
    pub replace_workspace: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub protocol: u32,
    pub ok: bool,
    pub code: i32,
    pub kind: String,
    pub message: String,
    pub data: serde_json::Value,
}
impl Response {
    pub fn ok(data: impl Serialize) -> Self {
        Self {
            protocol: 1,
            ok: true,
            code: 0,
            kind: "OK".into(),
            message: String::new(),
            data: serde_json::to_value(data).unwrap_or_default(),
        }
    }
    pub fn error(code: i32, kind: &str, message: impl Into<String>) -> Self {
        Self {
            protocol: 1,
            ok: false,
            code,
            kind: kind.into(),
            message: message.into(),
            data: serde_json::Value::Null,
        }
    }
}
pub fn default_config() -> PathBuf {
    if let Some(p) = std::env::var_os("OPENJOINCUT_CONFIG_DIR") {
        return p.into();
    }
    #[cfg(target_os = "macos")]
    return PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join("Library/Application Support/OpenJoinCut");
    #[cfg(target_os = "windows")]
    return PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
        .join("OpenJoinCut");
    #[cfg(all(unix, not(target_os = "macos")))]
    return std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h|PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir).join("OpenJoinCut");
}
pub fn private_dir(path: &Path) -> std::io::Result<()> {
    crate::fs_policy::ensure_mutation_allowed(path).map_err(std::io::Error::other)?;
    if path.is_symlink() {
        return Err(std::io::Error::other("控制目录不可为符号链接"));
    }
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let m = std::fs::metadata(path)?;
        if m.uid() != unsafe { libc::getuid() } {
            return Err(std::io::Error::other("控制目录不属于当前用户"));
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
pub fn write_json(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    crate::fs_policy::ensure_mutation_allowed(path.parent().unwrap_or(Path::new(".")))
        .map_err(std::io::Error::other)?;
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), nonce()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(&serde_json::to_vec(value)?)?;
    f.sync_all()?;
    drop(f);
    let result = std::fs::rename(&tmp, path);
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}
pub fn fingerprint(value: &impl Serialize) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(serde_json::to_vec(value).unwrap_or_default());
    format!("{:x}", h.finalize())
}
pub fn nonce() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}
/// Private app-generated files can contain many independent job diagnostics.
/// Stream from disk. The untrusted request channel keeps its size limits.
pub fn read_record<T: serde::de::DeserializeOwned>(path: &Path) -> std::io::Result<T> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(std::io::Error::other("任务记录必须是普通文件"));
    }
    let reader = std::io::BufReader::new(std::fs::File::open(path)?);
    Ok(serde_json::from_reader(reader)?)
}
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> std::io::Result<T> {
    if path.is_symlink() {
        return Err(std::io::Error::other("拒绝符号链接请求"));
    }
    let mut data = Vec::new();
    std::fs::File::open(path)?
        .take(32 * 1024 * 1024 + 1)
        .read_to_end(&mut data)?;
    if data.len() > 32 * 1024 * 1024 {
        return Err(std::io::Error::other("本地记录超过 32 MiB"));
    }
    Ok(serde_json::from_slice(&data)?)
}
#[cfg(unix)]
fn process_probe_error(error: std::io::Error) -> Response {
    match error.raw_os_error() {
        Some(libc::ESRCH) => Response::error(
            69,
            "APP_NOT_RUNNING",
            "OpenJoinCut 进程不存在；请先手动打开OpenJoinCut",
        ),
        Some(libc::EPERM | libc::EACCES) => Response::error(
            77,
            "PROCESS_CHECK_DENIED",
            "当前执行环境无权探测 OpenJoinCut 进程，无法确认运行状态；未发送请求。请在有权限的本机终端重试，或由 Agent 按权限流程申请授权；无需据此重启应用",
        ),
        _ => Response::error(
            74,
            "PROCESS_CHECK_FAILED",
            format!("无法检查 OpenJoinCut 进程，未发送请求：{error}"),
        ),
    }
}
pub fn call(config: &Path, req: &Request, timeout: std::time::Duration) -> Response {
    let root = config.join("agent-control");
    let discovery:serde_json::Value=match read_json(&root.join("instance.json")){Ok(v)=>v,Err(_)=>return Response::error(69,"APP_NOT_RUNNING","OpenJoinCut未运行或尚未启用本机 Agent 控制；请手动打开OpenJoinCut并检查设置，CLI 不会自动启动应用")};
    let pid = discovery["pid"].as_u64().unwrap_or(0) as i32;
    #[cfg(unix)]
    {
        if pid <= 0 {
            return Response::error(69, "APP_NOT_RUNNING", "应用控制记录没有有效进程编号");
        }
        if unsafe { libc::kill(pid, 0) } != 0 {
            return process_probe_error(std::io::Error::last_os_error());
        }
    }
    if discovery["enabled"] != true {
        return Response::error(
            77,
            "CONTROL_DISABLED",
            "请在OpenJoinCut的设置中启用“本机 Agent 控制”；普通界面功能不受影响",
        );
    }
    let heartbeat = discovery["heartbeat_ms"].as_u64().unwrap_or(0);
    if (nonce() / 1000000) as u64 > heartbeat.saturating_add(10000) {
        return Response::error(
            69,
            "APP_NOT_RUNNING",
            "应用控制通道已离线，请先手动打开OpenJoinCut",
        );
    }
    let id = format!("{}-{}", std::process::id(), nonce());
    let input = root.join(format!("request-{id}.json"));
    let output = root.join(format!("response-{id}.json"));
    if serde_json::to_vec(req)
        .map(|v| v.len() > 2 * 1024 * 1024)
        .unwrap_or(true)
    {
        return Response::error(2, "REQUEST_TOO_LARGE", "控制请求不得超过 2 MiB");
    }
    let mut envelope = req.clone();
    envelope.instance_id = discovery["instance_id"].as_str().unwrap_or("").into();
    if let Err(e) = write_json(&input, &envelope) {
        return Response::error(74, "IPC_IO", e.to_string());
    }
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if output.is_file() {
            let result =
                read_record(&output).unwrap_or_else(|e| Response::error(74, "IPC_IO", e.to_string()));
            let _ = std::fs::remove_file(output);
            return result;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    Response::error(
        75,
        "TIMEOUT",
        "请求等待超时；任务可能已接受，请使用相同 request_id 或 status 查询，不要换新编号重复提交",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn process_probe_distinguishes_missing_permission_and_other_errors() {
        for (errno, code, kind) in [
            (libc::ESRCH, 69, "APP_NOT_RUNNING"),
            (libc::EPERM, 77, "PROCESS_CHECK_DENIED"),
            (libc::EACCES, 77, "PROCESS_CHECK_DENIED"),
            (libc::EIO, 74, "PROCESS_CHECK_FAILED"),
        ] {
            let response = process_probe_error(std::io::Error::from_raw_os_error(errno));
            assert!(!response.ok);
            assert_eq!(response.code, code);
            assert_eq!(response.kind, kind);
            assert!(response.data.is_null());
        }
    }
    #[test]
    fn defaults_and_unknown_fields_are_strict() {
        let r: Request = serde_json::from_value(serde_json::json!({"action":"status"})).unwrap();
        assert_eq!(r.settings.execution.mode, "direct");
        assert!(serde_json::from_value::<Request>(
            serde_json::json!({"action":"submit","shell":"rm"})
        )
        .is_err());
        assert!(serde_json::from_value::<Request>(
            serde_json::json!({"action":"submit","settings":{"unexpected":true}})
        )
        .is_err());
    }
    #[test]
    fn private_atomic_messages_reject_symlinks_and_do_not_launch_apps() {
        let root = std::env::temp_dir().join(format!("ojc-control-unit-{}", nonce()));
        private_dir(&root).unwrap();
        let file = root.join("message.json");
        write_json(&file, &serde_json::json!({"ok":true})).unwrap();
        assert_eq!(read_json::<serde_json::Value>(&file).unwrap()["ok"], true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&root).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
            let alias = root.join("alias");
            std::os::unix::fs::symlink(&file, &alias).unwrap();
            assert!(read_json::<serde_json::Value>(&alias).is_err());
        }
        let request: Request =
            serde_json::from_value(serde_json::json!({"action":"status"})).unwrap();
        assert_eq!(
            call(&root, &request, std::time::Duration::from_millis(1)).code,
            69
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
