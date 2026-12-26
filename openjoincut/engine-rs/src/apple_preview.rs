//! Sparse, real native playback checks only for multi-source HEVC in MP4/MOV.
use crate::{probe::MediaInfo, CancelToken, MergeError};
use std::ffi::CString;

extern "C" {
    fn ojc_preview_sample(file: *const std::os::raw::c_char, position: f64, tolerance: f64) -> i32;
}

fn points(inputs: &[MediaInfo], duration: f64, speed: f64) -> Vec<f64> {
    let mut pts = vec![0.2_f64.min(duration/2.)];
    let mut seam = 0.;
    for pair in inputs.windows(2) {
        seam += pair[0].duration/speed;
        pts.push(seam - 0.65_f64.min(pair[0].duration/speed/2.));
        pts.push(seam + 0.65_f64.min(pair[1].duration/speed/2.));
    }
    pts.push(duration - 0.4_f64.min(duration/2.));
    pts.retain(|v| *v >= 0. && *v < duration);
    pts.sort_by(f64::total_cmp);
    pts.dedup_by(|a,b| (*a-*b).abs() < 0.001);
    pts
}

pub(crate) fn verify(path: &str, inputs: &[MediaInfo], out: &MediaInfo, speed: f64,
                     cancel: Option<&CancelToken>) -> Result<Vec<f64>, MergeError> {
    if out.video.codec_tag != "hvc1" {
        return Err(MergeError::Io(format!("成片缺少 Mac 快速预览所需的 hvc1 标记。请选编码模式重新导出。暂存位置：{path}")));
    }
    let file = CString::new(path).map_err(|_| MergeError::Io("暂存路径无效".into()))?;
    let duration = out.timing.video.duration.unwrap_or(out.duration).min(out.duration);
    let points = points(inputs, duration, speed);
    if points.is_empty() { return Err(MergeError::Io(format!("无法确定成片的预览位置。暂存位置：{path}"))); }
    let tolerance = (2.0/out.video.fps.max(1.)).clamp(0.12, 0.5);
    for &time in &points {
        crate::compatibility::cancelled(cancel)?;
        // The function copies the path into an NSString and bounds its wait.
        let code = unsafe { ojc_preview_sample(file.as_ptr(), time, tolerance) };
        crate::compatibility::cancelled(cancel)?;
        if code != 0 {
            return Err(MergeError::Io(format!("Mac 无法预览成片的第 {time:.2} 秒（{code}）。请检查该处画面或改用 H.264 编码。暂存位置：{path}")));
        }
    }
    Ok(points)
}
