//! Bounded H.264 timing inspection. B pictures themselves are not an error.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimingReport {
    #[serde(default)]
    pub path: String,
    pub status: String,
    pub reason: String,
    pub sampled_frames: u32,
    pub b_frames: u32,
    pub reordered_frames: u32,
    pub pts_equals_dts: u32,
    pub anomaly: bool,
    #[serde(default)]
    pub head_boundary: bool,
}

/// Reads at most 128 video packets after stream discovery; does not decode pictures.
/// `no_issue` means only that this sample lacks the supported flattened-PTS pattern.
pub fn inspect(path: &str) -> Result<TimingReport, String> {
    inspect_audio(path, -2)
}
/// Independent transcodes also recognize a rotated first reference interval.
pub fn inspect_batch(path:&str)->Result<TimingReport,String>{inspect_audio(path,-3)}
/// -2 follows the first audio stream; -1 inspects video without audio.
pub fn inspect_audio(path: &str, audio_index: i32) -> Result<TimingReport, String> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::{c_char, c_int, CStr, CString};
        unsafe extern "C" {
            fn ob_inspect_bframes(path: *const c_char, audio_index:c_int, report: *mut c_char, report_size: usize,
                error: *mut c_char, error_size: usize) -> c_int;
        }
        let name = CString::new(path).map_err(|e| e.to_string())?;
        let mut report = [0i8; 2048];
        let mut error = [0i8; 1024];
        let ret = unsafe { ob_inspect_bframes(name.as_ptr(), audio_index, report.as_mut_ptr(), report.len(), error.as_mut_ptr(), error.len()) };
        if ret != 0 { return Err(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()); }
        let mut result: TimingReport = serde_json::from_str(unsafe { CStr::from_ptr(report.as_ptr()) }.to_str().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        result.path = path.into();
        Ok(result)
    }
    #[cfg(not(target_os = "macos"))]
    Ok(TimingReport { path: path.into(), status: "unsupported".into(), reason: "platform".into(),
        sampled_frames: 0, b_frames: 0, reordered_frames: 0, pts_equals_dts: 0, anomaly: false, head_boundary: false })
}
