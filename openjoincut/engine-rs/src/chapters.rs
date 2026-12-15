//! Explicit merge chapter mapping and a bounded MP4 reference check.
//! Never edits the input or ignores the final output check.
use crate::{MediaInfo, MergeError};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};
fn io(e: impl ToString) -> MergeError {
    MergeError::Io(e.to_string())
}
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('=', "\\=")
        .replace(';', "\\;")
        .replace('#', "\\#")
        .replace('\n', "\\\n")
}

fn read_chapters(ffprobe: &str, path: &str, final_output: bool) -> Result<Vec<serde_json::Value>, MergeError> {
    let p = crate::proc::command(ffprobe)
        .args(["-v", "error", "-show_chapters", "-of", "json", path])
        .output()
        .map_err(io)?;
    if !p.status.success() || (final_output && !p.stderr.is_empty()) {
        return Err(io(String::from_utf8_lossy(&p.stderr)));
    }
    let root: serde_json::Value = serde_json::from_slice(&p.stdout).map_err(io)?;
    root["chapters"].as_array().cloned().ok_or_else(|| io("无法读取章节列表"))
}

fn chapter_range(c: &serde_json::Value) -> Option<(f64, f64)> {
    let value = |key: &str| c[key].as_str()?.parse::<f64>().ok().filter(|v| v.is_finite());
    Some((value("start_time")?, value("end_time")?))
}

pub(crate) fn verify_after_intermediate_error(
    ffprobe: &str,
    inputs: &[MediaInfo],
    output: &str,
) -> Result<usize, MergeError> {
    let mut expected = 0;
    for input in inputs {
        for chapter in read_chapters(ffprobe, &input.file, false)? {
            let (start, end) = chapter_range(&chapter).ok_or_else(|| io("源章节时间无效"))?;
            expected += usize::from(start.max(0.) < end.min(input.duration));
        }
    }
    let chapters = read_chapters(ffprobe, output, true)?;
    if chapters.len() != expected
        || chapters.iter().any(|chapter| !chapter_range(chapter).is_some_and(|(start, end)| start >= 0. && end > start))
    {
        return Err(io(format!("成片章节数量或时间无效（应有 {expected} 个，实际 {} 个）", chapters.len())));
    }
    Ok(chapters.len())
}

pub(crate) fn metadata(
    ffmpeg: &str,
    inputs: &[MediaInfo],
    speed: f64,
    path: &Path,
) -> Result<usize, MergeError> {
    let mut text = String::from(";FFMETADATA1\n");
    let mut offset = 0.;
    let mut count = 0;
    let ffprobe = crate::probe::ffprobe_from_ffmpeg(ffmpeg);
    for input in inputs {
        for c in read_chapters(&ffprobe, &input.file, false)? {
            let Some((start, end)) = chapter_range(&c) else {
                return Err(io("源章节时间无效，未开始导出"));
            };
            let start = start.max(0.);
            let end = end.min(input.duration);
            if end <= start {
                continue;
            }
            text.push_str(&format!(
                "[CHAPTER]\nTIMEBASE=1/1000000\nSTART={}\nEND={}\n",
                ((offset + start) / speed * 1e6).round() as i64,
                ((offset + end) / speed * 1e6).round() as i64
            ));
            if c["tags"]["title"].as_str().is_none(){text.push_str("title=\n");}
            for (k, v) in c["tags"].as_object().into_iter().flatten() {
                if let Some(v) = v.as_str() {
                    text.push_str(&format!("{}={}\n", escape(k), escape(v)));
                }
            }
            count += 1;
        }
        offset += input.duration;
    }
    std::fs::write(path, text).map_err(io)?;
    Ok(count)
}
pub(crate) fn attach(args: &mut Vec<String>, input_count: usize, path: &Path, count: usize) {
    let at = args
        .iter()
        .position(|a| a == "-filter_complex")
        .unwrap_or_else(|| {
            args.iter()
                .rposition(|a| a == "-i")
                .map(|i| i + 2)
                .unwrap_or(0)
        });
    args.splice(
        at..at,
        [
            "-f".into(),
            "ffmetadata".into(),
            "-i".into(),
            path.to_string_lossy().into_owned(),
        ],
    );
    let last = args.len() - 1;
    args.splice(
        last..last,
        [
            "-map_chapters".into(),
            if count == 0 {
                "-1".into()
            } else {
                input_count.to_string()
            },
            "-map_metadata".into(),
            "0".into(),
        ],
    );
}
fn u32be(b: &[u8]) -> u32 {
    u32::from_be_bytes(b[..4].try_into().unwrap())
}
fn boxes(data: &[u8]) -> Result<Vec<(&[u8], &[u8])>, MergeError> {
    let mut result = vec![];
    let mut at = 0;
    while at < data.len() {
        if data.len() - at < 8 {
            return Err(io("MP4 原子头截断"));
        }
        let size = u32be(&data[at..]) as usize;
        let (size, head) = if size == 1 {
            if data.len() - at < 16 {
                return Err(io("MP4 扩展原子头截断"));
            }
            (
                usize::try_from(u64::from_be_bytes(
                    data[at + 8..at + 16].try_into().unwrap(),
                ))
                .map_err(io)?,
                16,
            )
        } else if size == 0 {
            (data.len() - at, 8)
        } else {
            (size, 8)
        };
        if size < head || size > data.len() - at {
            return Err(io("MP4 原子大小无效"));
        }
        result.push((&data[at + 4..at + 8], &data[at + head..at + size]));
        at += size;
    }
    Ok(result)
}
/// Reads only top-level headers and a bounded moov. Does not walk mdat.
pub fn invalid_references(path: &str) -> Result<Vec<u32>, MergeError> {
    if !matches!(
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "mp4" | "mov"
    ) {
        return Ok(vec![]);
    }
    let mut f = std::fs::File::open(path).map_err(io)?;
    let length = f.metadata().map_err(io)?.len();
    let mut at = 0u64;
    let mut moov = None;
    while at < length {
        if length - at < 8 {
            return Err(io("MP4 顶层原子头截断"));
        }
        f.seek(SeekFrom::Start(at)).map_err(io)?;
        let mut head = [0u8; 16];
        f.read_exact(&mut head[..8]).map_err(io)?;
        let mut size = u64::from(u32be(&head));
        let mut header = 8;
        if size == 1 {
            f.read_exact(&mut head[8..]).map_err(io)?;
            size = u64::from_be_bytes(head[8..].try_into().unwrap());
            header = 16;
        } else if size == 0 {
            size = length - at;
        }
        if size < header || size > length - at {
            return Err(io("MP4 顶层原子大小无效"));
        }
        if &head[4..8] == b"moov" {
            if size - header > 64 * 1024 * 1024 {
                return Err(io("MP4 索引超过章节检查大小限制"));
            }
            let mut bytes = vec![0; (size - header) as usize];
            f.read_exact(&mut bytes).map_err(io)?;
            moov = Some(bytes);
            break;
        }
        at += size;
    }
    let data = moov.ok_or_else(|| io("MP4 缺少 moov 索引"))?;
    let mut ids = std::collections::HashSet::new();
    let mut refs = vec![];
    for (kind, track) in boxes(&data)? {
        if kind != b"trak" {
            continue;
        }
        for (kind, body) in boxes(track)? {
            if kind == b"tkhd" {
                let offset = if body.first() == Some(&1) { 20 } else { 12 };
                if body.len() < offset + 4 {
                    return Err(io("MP4 轨道头截断"));
                }
                ids.insert(u32be(&body[offset..]));
            }
            if kind == b"tref" {
                for (kind, body) in boxes(body)? {
                    if kind == b"chap" {
                        if body.len() % 4 != 0 {
                            return Err(io("MP4 章节引用截断"));
                        }
                        refs.extend(body.chunks_exact(4).map(u32be));
                    }
                }
            }
        }
    }
    Ok(refs
        .into_iter()
        .filter(|id| *id == 0 || !ids.contains(id))
        .collect())
}
pub(crate) fn rebuild_if_needed(
    ffmpeg: &str,
    inputs: &[MediaInfo],
    output: &str,
    work: &crate::workdir::OwnedWork,
    opts: &crate::MergeOptions,
    staged: &mut crate::output::StagedOutput,
    expected: &crate::output_check::Expected,
    sources: &[String],
) -> Result<(), MergeError> {
    let bad = invalid_references(output)?;
    if bad.is_empty() {
        return Ok(());
    }
    crate::stage(opts, "chapter_repair");
    let ext = Path::new(output)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4");
    let candidate_name=format!("chapter-rebuilt.{ext}");
    let fixed = std::path::PathBuf::from(staged.register_file(&candidate_name)?);
    let meta = work.join("chapter-rebuild.ffmetadata")?;
    metadata(
        ffmpeg,
        inputs,
        crate::command::normalize_speed(opts.encode.speed),
        &meta,
    )?;
    let (info, log) =
        crate::probe::probe_with_diagnostics(&crate::probe::ffprobe_from_ffmpeg(ffmpeg), output)
            .map_err(MergeError::Probe)?;
    if log.error_lines > log.chapter_reference_error_lines || log.input_decode_error_lines > 0 {
        return Err(io("章节异常之外还发现媒体错误，停止重封装"));
    }
    let original = crate::diagnostics::RunDiagnostics {
        exit_code: Some(0),
        log,
        ..Default::default()
    };
    let mut args: Vec<String> = [
        "-v",
        "warning",
        "-y",
        "-copyts",
        "-i",
        output,
        "-f",
        "ffmetadata",
        "-i",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend([
        meta.to_string_lossy().into_owned(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "0:a?".into(),
        "-map_chapters".into(),
        "1".into(),
        "-map_metadata".into(),
        "0".into(),
        "-c".into(),
        "copy".into(),
    ]);
    if let Some(den) = info
        .video
        .time_base
        .strip_prefix("1/")
        .and_then(|n| n.parse::<u32>().ok())
    {
        args.extend(["-video_track_timescale".into(), den.to_string()]);
    }
    crate::direct_concat::preserve_video_tag(&mut args, &info.video, output);
    crate::container::push_muxer(&mut args, output);
    args.extend([
        "-movie_timescale".into(),
        info.audio
            .as_ref()
            .map(|a| a.sample_rate)
            .unwrap_or(1000)
            .to_string(),
    ]);
    args.extend([
        "-avoid_negative_ts".into(),
        "disabled".into(),
        fixed.to_string_lossy().into_owned(),
    ]);
    let run = crate::run_ffmpeg_diagnostics(
        ffmpeg,
        &args,
        "重建章节引用",
        info.duration,
        opts.cancel.as_ref(),
        |_| {},
    )?;
    if run.log.error_lines > run.log.chapter_reference_error_lines
        || run.log.input_decode_error_lines > 0
        || run.log.suspected_corruption_lines > 0
    {
        return Err(io(format!(
            "章节重封装包含媒体错误：{}",
            run.log.stderr_tail
        )));
    }
    if !invalid_references(&fixed.to_string_lossy())?.is_empty() {
        return Err(io("章节引用重建失败，成片未发布"));
    }
    crate::diagnostics::recovered_chapter_stage("chapter_reference_probe", original);
    crate::diagnostics::recovered_chapter_stage("chapter_reference_remux", run);
    crate::diagnostics::notice(
        "CHAPTER_REFERENCES_REBUILT",
        "章节引用已重建，音视频未重新编码".into(),
    );
    staged.accept_written_file(&candidate_name)?;
    staged.save_recovery(&candidate_name,expected,sources,&crate::diagnostics::current_report())?;
    staged.promote_registered(&candidate_name)?;
    Ok(())
}
