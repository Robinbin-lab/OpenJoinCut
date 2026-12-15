//! Pixel decisions for independent transcodes. Container/queue policy lives elsewhere.
use crate::probe::VideoInfo;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Signal {
    ten: bool,
    full: bool,
}

impl Signal {
    pub fn source(v: &VideoInfo, codec: &str, hardware: bool) -> Result<Self, String> {
        if v.is_hdr() {
            return Err("暂不支持 HDR 转码，请使用 SDR 素材。".into());
        }
        let fmt = v.pix_fmt.as_str();
        let ten = match fmt {
            "yuv420p10le" | "yuv420p10be" | "p010le" | "p010be" => true,
            "yuv420p" | "yuvj420p" | "nv12" | "nv21" | "yuv422p" | "yuvj422p" | "yuv444p"
            | "yuvj444p" | "yuv440p" | "yuvj440p" | "yuv411p" | "yuv410p" | "uyvy422"
            | "yuyv422" | "yuvj411p" | "gray" | "yuva420p" | "yuva422p" | "yuva444p" => false,
            // Preserve the existing RGB -> video conversion, not a YUV range reinterpretation.
            "rgb24" | "bgr24" | "bgra" | "rgba" | "argb" | "abgr" | "gbrp" | "gbrap" | "bgr0"
            | "rgb0" | "0rgb" | "0bgr" | "pal8" => {
                return Ok(Self {
                    ten: false,
                    full: false,
                })
            }
            _ => {
                return Err(format!(
                    "暂不支持像素格式 {fmt}。10 位转码支持 SDR 4:2:0 素材。"
                ))
            }
        };
        let full = match v.color_range.as_str() {
            "pc" | "full" | "jpeg" => true,
            "tv" | "limited" | "mpeg" if fmt.starts_with("yuvj") => {
                return Err("素材的亮度范围标记冲突，请检查原片。".into())
            }
            "unknown" | "" | "unspecified" => fmt.starts_with("yuvj"),
            "tv" | "limited" | "mpeg" => false,
            other => return Err(format!("无法识别亮度范围 {other}，请检查原片。")),
        };
        if ten && codec != "hevc" {
            return Err("保留 10 位需选择 H.265，建议使用 x265 软件编码。".into());
        }
        if full && hardware && (ten || codec != "hevc") {
            return Err("此组合暂不支持全范围硬件转码，请选择 x265 软件编码。".into());
        }
        Ok(Self { ten, full })
    }

    pub fn encoder_format(self, hardware: bool) -> &'static str {
        match (self.ten, hardware) {
            (true, true) => "p010le",
            (true, false) => "yuv420p10le",
            _ => "yuv420p",
        }
    }

    pub fn validate_encoder(self, encoder: &str) -> Result<(), String> {
        if (self.full || self.ten)
            && !matches!(encoder, "libx265" | "libx264" | "hevc_videotoolbox")
        {
            return Err("此编码器尚未验证位深和亮度范围，请选择 x265 软件编码。".into());
        }
        Ok(())
    }

    pub fn filters(self, filters: &mut Vec<String>, fmt: &str) {
        if self.full {
            // yuvj420p -> yuv420p must preserve code values, including when resizing.
            if let Some(scale) = filters.iter_mut().find(|s| s.starts_with("scale=")) {
                let end = scale.find(',').unwrap_or(scale.len());
                scale.insert_str(end, ":in_range=pc:out_range=pc");
            } else {
                filters.push("scale=in_range=pc:out_range=pc".into());
            }
            filters.push(format!("format={fmt}"));
            filters.push("setparams=range=full".into());
        }
    }

    pub fn extended_sdr(self) -> bool { self.ten || self.full }

    pub fn options(self, a: &mut Vec<String>, source: &VideoInfo) {
        if self.ten {
            a.extend(["-profile:v".into(), "main10".into()]);
        }
        if self.full {
            a.extend(["-color_range:v".into(), "pc".into()]);
        }
        if self.extended_sdr() {
            for (flag, value) in [
                ("-colorspace:v", &source.color_space),
                ("-color_primaries:v", &source.color_primaries),
                ("-color_trc:v", &source.color_transfer),
            ] {
                if !matches!(value.as_str(), "" | "unknown" | "unspecified" | "reserved") {
                    a.extend([flag.into(), value.clone()]);
                }
            }
        }
    }

    pub fn verify(self, actual: &VideoInfo) -> Result<(), String> {
        let fmt = actual.pix_fmt.as_str();
        if (self.ten && fmt != "yuv420p10le" && fmt != "yuv420p10be")
            || (!self.ten && !matches!(fmt, "yuv420p" | "yuvj420p"))
        {
            return Err(format!(
                "输出像素格式 {fmt} 与预期的 {} 位 4:2:0 不符",
                if self.ten { 10 } else { 8 }
            ));
        }
        if self.full != matches!(actual.color_range.as_str(), "pc" | "full" | "jpeg")
            || (!self.full && fmt.starts_with("yuvj"))
        {
            return Err(format!(
                "输出亮度范围与预期不符，应为{}，实际为 {}",
                if self.full {
                    "全范围"
                } else {
                    "视频范围"
                },
                actual.color_range
            ));
        }
        if actual.is_hdr() {
            return Err("SDR 成片被标记为 HDR".into());
        }
        Ok(())
    }
}
