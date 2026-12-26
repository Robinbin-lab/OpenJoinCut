//! This client only sends requests to an already-running GUI application.
use openjoincut_engine::control::{self, Request, Response};
fn main() {
    let result = run();
    if result.code == 2 {
        let args: Vec<String> = std::env::args().collect();
        let config = args
            .windows(2)
            .find(|p| p[0] == "--config-dir")
            .map(|p| std::path::PathBuf::from(&p[1]))
            .unwrap_or_else(control::default_config);
        let request: Request = serde_json::from_value(
            serde_json::json!({"action":"report-error","client_message":result.message.clone()}),
        )
        .unwrap();
        let _ = control::call(&config, &request, std::time::Duration::from_secs(2));
    }
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    std::process::exit(result.code);
}
struct Parsed {
    request: Request,
    config: std::path::PathBuf,
    timeout: u64,
}
fn argument(message: impl Into<String>) -> Response {
    Response::error(2, "INVALID_ARGUMENT", message)
}
fn parse(args: &[String]) -> Result<Parsed, Response> {
    let action = args.first().ok_or_else(|| argument("缺少控制动作"))?;
    if ![
        "check",
        "submit",
        "status",
        "pause",
        "resume",
        "stop",
        "continue",
        "retry",
        "retry-save",
    ]
    .contains(&action.as_str())
    {
        return Err(argument("未知控制动作"));
    }
    let mut options = std::collections::BTreeMap::new();
    let mut i = 1;
    while i < args.len() {
        let key = &args[i];
        if ![
            "--file",
            "--request-id",
            "--task",
            "--indices",
            "--config-dir",
            "--timeout",
        ]
        .contains(&key.as_str())
        {
            return Err(argument(format!("未知选项 {key}")));
        }
        let value = args
            .get(i + 1)
            .filter(|v| !v.starts_with("--"))
            .ok_or_else(|| argument(format!("{key} 缺少参数")))?;
        if options.insert(key.as_str(), value.as_str()).is_some() {
            return Err(argument(format!("选项 {key} 重复")));
        }
        i += 2;
    }
    let mut payload: serde_json::Value = if let Some(file) = options.get("--file") {
        control::read_json(std::path::Path::new(file)).map_err(|e| argument(e.to_string()))?
    } else {
        serde_json::json!({})
    };
    let object = payload
        .as_object_mut()
        .ok_or_else(|| argument("任务文件必须为 JSON 对象"))?;
    object.insert("action".into(), action.clone().into());
    let mut request: Request =
        serde_json::from_value(payload).map_err(|e| argument(e.to_string()))?;
    if let Some(id) = options.get("--request-id") {
        request.request_id = (*id).into();
    }
    if let Some(id) = options.get("--task") {
        request.task_id = (*id).into();
    }
    if let Some(value) = options.get("--indices") {
        if !["continue", "retry", "retry-save"].contains(&action.as_str()) {
            return Err(argument("indices 只适用于继续或重试"));
        }
        request.indices = value
            .split(',')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| argument("indices 必须为逗号分隔的零起始序号"))?;
        let mut seen = std::collections::HashSet::new();
        if request.indices.iter().any(|i| !seen.insert(i)) {
            return Err(argument("indices 不得重复"));
        }
    }
    if action == "submit" && request.request_id.is_empty() {
        return Err(argument("submit 必须指定稳定的 --request-id 防止重复提交"));
    }
    if ["pause", "resume", "stop", "continue", "retry", "retry-save"].contains(&action.as_str())
        && request.task_id.is_empty()
    {
        return Err(argument("此动作必须指定 --task"));
    }
    let config = options
        .get("--config-dir")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(control::default_config);
    if !config.is_absolute() {
        return Err(argument("config-dir 必须为绝对路径"));
    }
    let timeout = options
        .get("--timeout")
        .map(|v| v.parse::<u64>())
        .transpose()
        .map_err(|_| argument("timeout 必须为整数秒"))?
        .unwrap_or(120);
    if !(1..=3600).contains(&timeout) {
        return Err(argument("timeout 范围为 1–3600 秒"));
    }
    Ok(Parsed {
        request,
        config,
        timeout,
    })
}
fn run() -> Response {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" {
        return Response::ok(
            serde_json::json!({"usage":"openjoincut-cli <check|submit|status|pause|resume|stop|continue|retry|retry-save> [--file task.json] [--request-id unique-id] [--task task-id] [--indices 0,2] [--config-dir absolute-path] [--timeout seconds]","task_file":{"inputs":[{"path":"/absolute/video.mp4"}],"settings":{"preset":"balanced-hevc","codec":"hevc","hw":"auto","folder":"/absolute/output","execution":{"mode":"direct"}}},"protocol":1,"exit_codes":{"0":"request accepted/read succeeded; inspect data.state and data.result_code for task outcome","2":"invalid arguments or task state","69":"app not running / instance changed","70":"processing failed (task result_code)","71":"execution preflight / frozen execution mode","73":"workspace or idempotency conflict","74":"I/O or journal failure","75":"busy / timeout","77":"control disabled / process-check permission denied"},"note":"Requires the running App and opt-in local control. Never launches or activates the App. check is read-only and never test-encodes. SSD staging is unavailable; explicit SSD requests are rejected without silently switching execution mode."}),
        );
    }
    match parse(&args) {
        Ok(p) => control::call(
            &p.config,
            &p.request,
            std::time::Duration::from_secs(p.timeout),
        ),
        Err(e) => e,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn rejects_missing_values_duplicates_and_unknown_options() {
        for a in [
            vec!["submit", "--request-id"],
            vec!["status", "--timeout", "0"],
            vec!["status", "--task", "a", "--task", "b"],
            vec!["status", "--unknown", "x"],
            vec!["pause"], vec!["resume"], vec!["stop"],
            vec!["status", "--indices", "0"],
        ] {
            assert!(parse(&args(&a)).is_err());
        }
    }
    #[test]
    fn options_are_order_independent_and_indices_are_unique() {
        let p = parse(&args(&[
            "retry",
            "--indices",
            "1,3",
            "--task",
            "task-1",
            "--timeout",
            "4",
        ]))
        .unwrap();
        assert_eq!(p.request.indices, vec![1, 3]);
        assert_eq!(p.timeout, 4);
        assert!(parse(&args(&["retry", "--task", "a", "--indices", "1,1"])).is_err());
    }
    #[test]
    fn malformed_task_shapes_return_json_errors_without_panicking() {
        let root = std::env::temp_dir().join(format!("ojc-cli-parser-{}", control::nonce()));
        std::fs::create_dir(&root).unwrap();
        let p = root.join("task.json");
        for body in ["[]", "null", "42", "\"text\"", "{bad json"] {
            std::fs::write(&p, body).unwrap();
            let a = args(&["check", "--file", p.to_str().unwrap()]);
            assert_eq!(parse(&a).err().unwrap().code, 2);
        }
        std::fs::remove_file(p).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
