//! 预设：内置预设 + 用户预设（JSON 持久化）
//!
//! 对应 Bandicut 的 `.bdp` XML 预设（见 `analysis/bandicut/`），
//! 但用 JSON 而不是 UTF-16 XML —— 更易读、易 diff、易手改。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub encoding_profile:String,
    pub codec:Option<String>,
    /// auto | copy | hybrid | encode
    pub mode: String,
    pub quality: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    pub audio_bitrate_kbps: Option<u32>,
    /// 目标尺寸（None = 保持原始）
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub tone_map: bool,
    /// 内置预设不可删除/覆盖
    pub builtin: bool,
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            name: String::new(),
            encoding_profile:String::new(),codec:None,
            mode: "auto".into(),
            quality: None,
            bitrate_kbps: None,
            audio_bitrate_kbps: Some(192),
            width: None,
            height: None,
            fps: None,
            tone_map: false,
            builtin: false,
        }
    }
}

fn p(name: &str, mode: &str, w: Option<u32>, h: Option<u32>, fps: Option<f64>, q: Option<u32>) -> Preset {
    Preset {
        name: name.into(),
        mode: mode.into(),
        width: w,
        height: h,
        fps,
        quality: q,
        builtin: true,
        ..Default::default()
    }
}

/// 内置预设（对照 Bandicut 的 TEXT_*_PRESET 集合）
pub fn builtins() -> Vec<Preset> {
    vec![
        p("原始规格（无损优先）", "auto", None, None, None, None),
        p("适配宽度 1920", "auto", Some(1920), None, None, Some(21)),
        p("适配高度 1080", "auto", None, Some(1080), None, Some(21)),
        p("智能手机 720p", "auto", Some(1280), Some(720), Some(30.0), Some(23)),
        p("PowerPoint 1080p", "auto", Some(1920), Some(1080), Some(30.0), Some(26)),
        Preset {
            name: "网页分享 1080p".into(),
            mode: "auto".into(),
            width: Some(1920),
            height: Some(1080),
            fps: Some(30.0),
            bitrate_kbps: Some(8000),
            quality: None,
            builtin: true,
            ..Default::default()
        },
    ]
}

/// 用户预设文件路径
pub fn user_presets_path() -> PathBuf {
    config_dir().join("presets.json")
}

pub(crate) fn config_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("OPENJOINCUT_CONFIG_DIR").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return path;
    }
    let path = platform_config_dir();
    // Copy only settings and recovery records on the first renamed launch. Never move
    // the user's old data or overwrite an existing OpenJoinCut installation.
    static MIGRATE: std::sync::Once = std::sync::Once::new();
    MIGRATE.call_once(|| {
        if false && !path.exists() {
            if let Some(parent) = path.parent() { migrate_legacy(&parent.join("OpenBandicut"), &path); }
        }
    });
    path
}

fn migrate_legacy(old: &std::path::Path, new: &std::path::Path) {
    for name in ["preferences.json", "presets.json", "project-state/recent.json"] {
        copy_legacy_file(&old.join(name), &new.join(name));
    }
    if let Ok(entries) = std::fs::read_dir(old.join("project-state")) {
        for entry in entries.flatten() {
            let name = entry.file_name(); let text = name.to_string_lossy();
            if text.starts_with("session-") && text.ends_with(".json") {
                copy_legacy_file(&entry.path(), &new.join("project-state").join(name));
            }
        }
    }
}
fn copy_legacy_file(from: &std::path::Path, to: &std::path::Path) {
    use std::io::Write;
    if !std::fs::symlink_metadata(from).is_ok_and(|m| m.is_file() && m.len() <= 17*1024*1024) { return; }
    if let (Ok(bytes), Some(parent)) = (std::fs::read(from), to.parent()) {
        if std::fs::create_dir_all(parent).is_ok() {
            if let Ok(mut output) = std::fs::OpenOptions::new().write(true).create_new(true).open(to) {
                if output.write_all(&bytes).and_then(|_| output.sync_all()).is_err() {
                    drop(output);
                    let _ = std::fs::remove_file(to);
                }
            }
        }
    }
}

fn platform_config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("OpenJoinCut")
    }
    #[cfg(target_os = "macos")]
    {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join("Library")
            .join("Application Support")
            .join("OpenJoinCut")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(std::env::temp_dir)
            .join("OpenJoinCut")
    }
}

pub fn load_user_presets() -> Vec<Preset> {
    let path = user_presets_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<Preset>>(&text).unwrap_or_default()
}

pub fn save_user_presets(list: &[Preset]) -> Result<(), String> {
    let path = user_presets_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let text = serde_json::to_string_pretty(list).map_err(|e| format!("序列化失败: {e}"))?;
    std::fs::write(&path, text).map_err(|e| format!("写入失败: {e}"))
}

/// 内置 + 用户（同名时用户覆盖内置）
pub fn all_presets() -> Vec<Preset> {
    let mut list = builtins();
    for u in load_user_presets() {
        match list.iter_mut().find(|p| p.name == u.name) {
            Some(slot) => *slot = Preset { builtin: false, ..u },
            None => list.push(Preset { builtin: false, ..u }),
        }
    }
    list
}

/// 新增或更新用户预设（内置预设允许被"另存"覆盖为新版本，但保留名字）
pub fn upsert_user_preset(preset: Preset) -> Result<(), String> {
    if preset.name.trim().is_empty() {
        return Err("预设名不能为空".into());
    }
    let mut users = load_user_presets();
    let clean = Preset { builtin: false, ..preset };
    match users.iter_mut().find(|p| p.name == clean.name) {
        Some(slot) => *slot = clean,
        None => users.push(clean),
    }
    save_user_presets(&users)
}

pub fn delete_user_preset(name: &str) -> Result<(), String> {
    if builtins().iter().any(|b| b.name == name) {
        return Err("内置预设不可删除".into());
    }
    let mut users = load_user_presets();
    users.retain(|p| p.name != name);
    save_user_presets(&users)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_copies_only_settings_and_never_overwrites_or_moves() {
        let root=std::env::temp_dir().join(format!("ojc-migration-{}",std::process::id()));
        let old=root.join("old"); let new=root.join("new");
        std::fs::create_dir_all(old.join("project-state")).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("preferences.json"),b"old").unwrap();
        std::fs::write(new.join("preferences.json"),b"new").unwrap();
        std::fs::write(old.join("presets.json"),b"presets").unwrap();
        std::fs::write(old.join("private.txt"),b"private").unwrap();
        std::fs::write(old.join("project-state/session-1.json"),b"recovery").unwrap();
        #[cfg(unix)] std::os::unix::fs::symlink(old.join("presets.json"),old.join("project-state/recent.json")).unwrap();
        migrate_legacy(&old,&new);
        assert_eq!(std::fs::read(new.join("preferences.json")).unwrap(),b"new");
        assert_eq!(std::fs::read(new.join("presets.json")).unwrap(),b"presets");
        assert_eq!(std::fs::read(new.join("project-state/session-1.json")).unwrap(),b"recovery");
        assert!(old.join("presets.json").exists());
        assert!(!new.join("private.txt").exists());
        assert!(!new.join("project-state/recent.json").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn builtins_have_unique_names() {
        let list = builtins();
        let mut names: Vec<_> = list.iter().map(|p| p.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), list.len(), "内置预设名不能重复");
    }

    #[test]
    fn builtins_are_marked_and_valid_mode() {
        for p in builtins() {
            assert!(p.builtin);
            assert!(
                matches!(p.mode.as_str(), "auto" | "copy" | "hybrid" | "encode"),
                "非法模式: {}",
                p.mode
            );
        }
    }

    #[test]
    fn preset_roundtrips_through_json() {
        let p = Preset {
            name: "测试".into(),
            mode: "hybrid".into(),
            width: Some(1280),
            height: Some(720),
            fps: Some(29.97),
            quality: Some(23),
            ..Default::default()
        };
        let text = serde_json::to_string(&p).unwrap();
        let back: Preset = serde_json::from_str(&text).unwrap();
        assert_eq!(p, back);
    }

    #[test]
    fn missing_fields_fall_back_to_default() {
        // 手写的不完整 JSON 应能加载（serde default）
        let back: Preset = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
        assert_eq!(back.mode, "auto");
        assert_eq!(back.audio_bitrate_kbps, Some(192));
        assert!(!back.builtin);
    }

    #[test]
    fn empty_name_rejected() {
        assert!(upsert_user_preset(Preset { name: "  ".into(), ..Default::default() }).is_err());
    }
}
