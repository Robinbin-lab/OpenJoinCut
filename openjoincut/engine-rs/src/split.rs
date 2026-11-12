//! 分割模式：把一个视频按「段数 / 每段时长 / 每段大小」切成多个文件。
//!
//! 与截取（`timeline.rs`）共用同一套渲染逻辑：每个分段都是一条只含一项的时间轴，
//! 因此关键帧吸附、帧精确、容器选择等行为完全一致，不会出现两套代码各自漂移。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::cancel::CancelToken;
use crate::command::EncodeOptions;
use crate::plan::TargetOverride;
use crate::probe::MediaInfo;
use crate::timeline::{render_timeline, TimelineItem, TimelineOptions};
use crate::MergeError;

/// 分割方式
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SplitBy {
    /// 均分成 N 段
    Count(u32),
    /// 每段固定时长（秒），最后一段可能更短
    Duration(f64),
    /// 每段不超过 N 字节（按文件总大小/总时长估算码率）
    Size(u64),
}

/// 一个待输出的分段（秒）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    pub index: usize,
    pub start: f64,
    pub end: f64,
}

impl Part {
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
}

/// 最小分段时长。短于此值容易切出 0 帧的碎片，直接丢弃。
const MIN_PART: f64 = 0.05;

/// 根据总时长与分割方式算出所有分段（纯函数，便于单测）。
///
/// `total_bytes` 只在 [`SplitBy::Size`] 下用于估算码率。
pub fn compute_parts(duration: f64, by: SplitBy, total_bytes: u64) -> Vec<Part> {
    if !(duration.is_finite()) || duration <= MIN_PART {
        return Vec::new();
    }

    let bounds: Vec<f64> = match by {
        SplitBy::Count(n) => {
            let n = n.max(1) as f64;
            // 段数多于可用时长时，退化成「每帧一段」没有意义，按 0.1s 兜底
            let step = duration / n;
            if step <= MIN_PART {
                return vec![Part { index: 0, start: 0.0, end: duration }];
            }
            (0..=n as usize).map(|i| (i as f64 * step).min(duration)).collect()
        }
        SplitBy::Duration(d) => {
            if d <= MIN_PART {
                return vec![Part { index: 0, start: 0.0, end: duration }];
            }
            let mut v = vec![0.0];
            let mut t = d;
            while t < duration - MIN_PART {
                v.push(t);
                t += d;
            }
            v.push(duration);
            v
        }
        SplitBy::Size(bytes) => {
            if bytes == 0 || total_bytes == 0 {
                return vec![Part { index: 0, start: 0.0, end: duration }];
            }
            // 估算：每字节对应多少秒
            let secs_per_byte = duration / total_bytes as f64;
            let seg_secs = (bytes as f64 * secs_per_byte).max(MIN_PART * 2.0);
            let mut v = vec![0.0];
            let mut t = seg_secs;
            while t < duration - MIN_PART {
                v.push(t);
                t += seg_secs;
            }
            v.push(duration);
            v
        }
    };

    // 相邻边界 → 分段，丢掉过短碎片
    let mut parts = Vec::new();
    for w in bounds.windows(2) {
        let (s, e) = (w[0], w[1]);
        if e - s >= MIN_PART {
            parts.push(Part { index: parts.len(), start: s, end: e });
        }
    }
    parts
}

/// 输出文件名：`<stem>_part01.<ext>`
pub fn part_path(src: &str, index: usize, ext: &str) -> String {
    let p = Path::new(src);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    dir.join(format!("{stem}_part{:02}.{ext}", index + 1))
        .to_string_lossy()
        .into_owned()
}

#[derive(Debug, Clone)]
pub struct SplitOptions {
    pub work_dir:Option<PathBuf>,
    pub exact_fast: bool,
    pub target: Option<TargetOverride>,
    pub encode: EncodeOptions,
    pub hw_family: Option<String>,
    /// true = 帧精确重编码；false = 关键帧对齐拷贝（快）
    pub force_encode: bool,
    pub cancel: Option<CancelToken>,
}

impl Default for SplitOptions {
    fn default() -> Self {
        Self {
            work_dir:None,exact_fast:false,
            target: None,
            encode: EncodeOptions::default(),
            hw_family: None,
            force_encode: false,
            cancel: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SplitResult {
    pub diagnostics:Vec<crate::diagnostics::OperationReport>,
    pub exact_cuts:Vec<crate::exact_cut::Report>,
    pub outputs: Vec<String>,
    pub parts: Vec<Part>,
    pub elapsed_ms: u128,
}

/// 执行分割。`ext` 决定输出容器（mp4/mkv/mov），默认跟随源文件扩展名。
#[allow(clippy::too_many_arguments)]
pub fn split_file(
    ffmpeg: &str,
    src: &str,
    info: &MediaInfo,
    by: SplitBy,
    ext: &str,
    opts: &SplitOptions,
    on_progress: impl FnMut(f64),
) -> Result<SplitResult, MergeError> {
    split_file_to(ffmpeg, src, info, by, ext, opts, None, on_progress)
}

/// Like split_file, with an explicit output basename/directory selected by the UI.
#[allow(clippy::too_many_arguments)]
pub fn split_file_to(
    ffmpeg: &str,
    src: &str,
    info: &MediaInfo,
    by: SplitBy,
    ext: &str,
    opts: &SplitOptions,
    output_base: Option<&str>,
    mut on_progress: impl FnMut(f64),
) -> Result<SplitResult, MergeError> {
    let started = std::time::Instant::now();

    let total_bytes = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    let parts = compute_parts(info.duration, by, total_bytes);
    if parts.is_empty() {
        return Err(MergeError::NoInputs);
    }

    // 只探测一次，所有分段共用
    let mut infos: HashMap<String, MediaInfo> = HashMap::new();
    infos.insert(src.to_string(), info.clone());

    let total_dur: f64 = parts.iter().map(Part::duration).sum();
    let mut outputs = Vec::with_capacity(parts.len());
    let n = parts.len();

    let mut exact_cuts=vec![];let mut diagnostics=vec![];
    for (i, part) in parts.iter().enumerate() {
        if opts.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            return Err(MergeError::Cancelled);
        }
        let out = part_path(output_base.unwrap_or(src), part.index, ext);
        let items = vec![TimelineItem::new(src, part.start, part.end)];
        let top = TimelineOptions {
            work_dir:opts.work_dir.clone(),
            exact_fast:opts.exact_fast,
            target: opts.target.clone(),
            encode: opts.encode.clone(),
            hw_family: opts.hw_family.clone(),
            snap_keyframes: true,
            // 变速必须重编码
            force_encode: opts.force_encode
                || crate::command::normalize_speed(opts.encode.speed) != 1.0,
            cancel: opts.cancel.clone(),
        };

        // 把「第 i 段内部的进度」换算成总进度
        let done_before: f64 = parts[..i].iter().map(Part::duration).sum();
        let result=render_timeline(ffmpeg, &items, &infos, &out, &top, |p| {
            let overall = if total_dur > 0.0 {
                (done_before + p * part.duration()) / total_dur
            } else {
                p
            };
            on_progress(overall.clamp(0.0, 1.0));
        })?;
        diagnostics.push(result.diagnostics);
        if let Some(report)=result.exact_cut {exact_cuts.push(report);}
        outputs.push(out);
    }

    debug_assert_eq!(outputs.len(), n);
    on_progress(1.0);
    Ok(SplitResult {
        diagnostics,
        exact_cuts,
        outputs,
        parts,
        elapsed_ms: started.elapsed().as_millis(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn count_splits_evenly() {
        let p = compute_parts(10.0, SplitBy::Count(4), 0);
        assert_eq!(p.len(), 4);
        assert!(approx(p[0].start, 0.0) && approx(p[0].end, 2.5));
        assert!(approx(p[3].start, 7.5) && approx(p[3].end, 10.0));
    }

    #[test]
    fn count_one_is_whole_file() {
        let p = compute_parts(7.5, SplitBy::Count(1), 0);
        assert_eq!(p.len(), 1);
        assert!(approx(p[0].start, 0.0) && approx(p[0].end, 7.5));
    }

    #[test]
    fn duration_splits_with_short_tail() {
        // 10s 每 3s 一段 → 3 + 3 + 3 + 1
        let p = compute_parts(10.0, SplitBy::Duration(3.0), 0);
        assert_eq!(p.len(), 4);
        assert!(approx(p[3].start, 9.0) && approx(p[3].end, 10.0));
    }

    #[test]
    fn duration_exact_multiple_has_no_tiny_tail() {
        // 9s 每 3s → 正好 3 段，不应出现 0 长度碎片
        let p = compute_parts(9.0, SplitBy::Duration(3.0), 0);
        assert_eq!(p.len(), 3);
        assert!(approx(p[2].start, 6.0) && approx(p[2].end, 9.0));
    }

    #[test]
    fn size_split_uses_bitrate_estimate() {
        // 100MB / 10s，每段 25MB → 约 2.5s 一段 → 4 段
        let p = compute_parts(10.0, SplitBy::Size(25 * 1024 * 1024), 100 * 1024 * 1024);
        assert_eq!(p.len(), 4);
    }

    #[test]
    fn degenerate_inputs_collapse_to_single_part() {
        for by in [SplitBy::Count(0), SplitBy::Duration(0.0), SplitBy::Size(0)] {
            let p = compute_parts(10.0, by, 1000);
            assert_eq!(p.len(), 1, "{by:?} 应退化成整段");
        }
    }

    #[test]
    fn zero_duration_yields_nothing() {
        assert!(compute_parts(0.0, SplitBy::Count(3), 0).is_empty());
        assert!(compute_parts(-1.0, SplitBy::Count(3), 0).is_empty());
        assert!(compute_parts(f64::NAN, SplitBy::Count(3), 0).is_empty());
    }

    #[test]
    fn too_many_parts_collapses_to_single() {
        // 1 秒要切 1000 段，每段 1ms，无意义 → 整段
        let p = compute_parts(1.0, SplitBy::Count(1000), 0);
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn part_path_numbers_from_one() {
        let p0 = part_path("C:/v/movie.mp4", 0, "mkv");
        assert!(p0.ends_with("movie_part01.mkv"), "{p0}");
        let p9 = part_path("C:/v/movie.mp4", 9, "mp4");
        assert!(p9.ends_with("movie_part10.mp4"), "{p9}");
    }

    #[test]
    fn parts_are_contiguous() {
        let p = compute_parts(10.0, SplitBy::Duration(3.0), 0);
        for w in p.windows(2) {
            assert!(approx(w[0].end, w[1].start), "分段应连续: {:?} {:?}", w[0], w[1]);
        }
    }
}
