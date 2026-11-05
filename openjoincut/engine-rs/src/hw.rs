//! 硬件编码器探测：**真跑一帧**验证，而不是只看 `-encoders` 列表。
//!
//! 血泪教训：RTX 3050 + 驱动 596.36 时，ffmpeg 8.1.2 报
//! `Driver does not support the required nvenc API version. Required: 13.1 Found: 13.0`，
//! 但 `ffmpeg -encoders` 里 `h264_nvenc` 照样列出来。必须实测。
//!
//! 性能：早期实现会串行试跑 8 个编码器（每个 ~100ms 的进程启动开销），
//! 启动期要 ~1s 且会阻塞后面的命令。现在先**枚举一次**（1 个进程），
//! 只对编入二进制且平台匹配的候选试跑，命中即停 —— 通常 2~3 次。

use std::process::Stdio;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hardware {
    pub h264: Option<String>,
    pub hevc: Option<String>,
    pub family: Option<String>,
    pub gpu_decode: Option<String>,
}

impl Hardware {
    pub fn cpu() -> Self {
        Self::default()
    }

    pub fn is_cpu(&self) -> bool {
        self.family.is_none()
    }

    /// 为指定编码器族构造（用于 `--hw nvenc` 这类强制指定）。
    pub fn forced(family: &str) -> Self {
        let (h264, hevc, gpu) = match family {
            "nvenc" => ("h264_nvenc", "hevc_nvenc", "cuda"),
            "qsv" => ("h264_qsv", "hevc_qsv", "qsv"),
            "amf" => ("h264_amf", "hevc_amf", "amf"),
            "videotoolbox" => ("h264_videotoolbox", "hevc_videotoolbox", "videotoolbox"),
            _ => return Self::cpu(),
        };
        Self {
            h264: Some(h264.into()),
            hevc: Some(hevc.into()),
            family: Some(family.into()),
            gpu_decode: Some(gpu.into()),
        }
    }
}

const CANDIDATES: &[(&str, &str, &[&str])] = &[
    ("nvenc", "h264_nvenc", &["windows", "linux"]),
    ("nvenc", "hevc_nvenc", &["windows", "linux"]),
    ("qsv", "h264_qsv", &["windows", "linux"]),
    ("qsv", "hevc_qsv", &["windows", "linux"]),
    ("amf", "h264_amf", &["windows"]),
    ("amf", "hevc_amf", &["windows"]),
    ("videotoolbox", "h264_videotoolbox", &["macos"]),
    ("videotoolbox", "hevc_videotoolbox", &["macos"]),
];

fn platform_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// 一次拿到 ffmpeg 的视频编码器清单（单个进程，~100ms）。
pub fn list_encoders(ffmpeg: &str) -> Vec<String> {
    let Ok(out) = crate::proc::command(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let flags = it.next()?;
            if !flags.starts_with('V') {
                return None;
            }
            it.next().map(|s| s.to_string())
        })
        .collect()
}

/// 真跑 0.2 秒空帧，编码器能开即视为可用。
pub fn encoder_works(ffmpeg: &str, encoder: &str) -> bool {
    crate::proc::command(ffmpeg)
        .args([
            "-hide_banner",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "nullsrc=s=256x144:r=30:d=0.2",
            "-c:v",
            encoder,
            "-f",
            "null",
            "-",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 探测本机可用的硬件编码器。
pub fn detect(ffmpeg: &str) -> Hardware {
    let plat = platform_name();
    let available = list_encoders(ffmpeg);
    let has = |name: &str| available.iter().any(|e| e == name);

    let mut hw = Hardware::default();
    for (family, encoder, plats) in CANDIDATES {
        if !plats.contains(&plat) || !has(encoder) {
            continue;
        }
        let is_hevc = encoder.contains("hevc");
        // 同一编解码器的编码器族已命中就跳过（nvenc 优先于 qsv/amf）
        if (is_hevc && hw.hevc.is_some()) || (!is_hevc && hw.h264.is_some()) {
            continue;
        }
        if encoder_works(ffmpeg, encoder) {
            if is_hevc {
                hw.hevc = Some((*encoder).to_string());
            } else {
                hw.h264 = Some((*encoder).to_string());
            }
            if hw.family.is_none() {
                hw.family = Some((*family).to_string());
                hw.gpu_decode = Some(
                    match *family {
                        "nvenc" => "cuda",
                        "qsv" => "qsv",
                        "videotoolbox" => "videotoolbox",
                        _ => "amf",
                    }
                    .to_string(),
                );
            }
        }
    }
    hw
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forced_families_map_to_encoders() {
        assert_eq!(Hardware::forced("nvenc").h264.as_deref(), Some("h264_nvenc"));
        assert_eq!(Hardware::forced("qsv").hevc.as_deref(), Some("hevc_qsv"));
        assert_eq!(
            Hardware::forced("videotoolbox").family.as_deref(),
            Some("videotoolbox")
        );
        assert!(Hardware::forced("cpu").is_cpu());
        assert!(Hardware::forced("unknown").is_cpu());
    }

    #[test]
    fn encoder_list_missing_binary_is_empty() {
        // 不依赖真 ffmpeg：拿不到输出时应优雅返回空
        assert!(list_encoders("__definitely_not_ffmpeg__").is_empty());
    }
}
