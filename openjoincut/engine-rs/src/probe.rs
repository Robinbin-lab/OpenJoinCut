//! 媒体探测：ffprobe → [`MediaInfo`]
//!
//! 用 `serde_json::Value` 手工提取字段（不依赖 derive 宏），
//! 这样整个 crate 没有 proc-macro 依赖，`cargo check` 无需链接宿主 dylib。
//! 字段语义与 JS 参考实现（`engine/engine.mjs` 的 `probe()`）保持一致。

use serde_json::Value;
use std::path::Path;
use serde::{Deserialize, Serialize};


#[derive(Debug, Clone, PartialEq)]
pub struct VideoInfo {
    pub codec: String,
    pub profile: String,
    pub level: i64,
    pub width: u32,
    pub height: u32,
    pub pix_fmt: String,
    pub color_range: String,
    pub color_space: String,
    pub color_transfer: String,
    pub color_primaries: String,
    pub fps: f64,
    pub time_base: String,
    pub sar: String,
    pub codec_tag: String,
    pub config_hash: Option<String>,
    pub extradata_size: i64,
    pub rotate: i32,
}

impl VideoInfo {
    pub fn is_hdr(&self) -> bool {
        matches!(
            self.color_transfer.to_ascii_lowercase().as_str(),
            "smpte2084" | "arib-std-b67"
        )
    }

    /// Dimensions after FFmpeg applies the source display matrix.
    pub fn display_dimensions(&self) -> (u32,u32) {
        if self.rotate.rem_euclid(180)==90 {(self.height,self.width)}else{(self.width,self.height)}
    }

    pub fn pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioInfo {
    pub codec: String,
    pub profile: String,
    pub channels: u32,
    pub layout: String,
    pub sample_rate: u32,
    pub codec_tag: String,
    pub extradata_size: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AudioTrack {
    pub index: u32,
    pub title: String,
    pub language: String,
    pub info: AudioInfo,
}

/// None follows the first source audio stream; -1 explicitly omits audio.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SourceOptions {
    pub audio_stream: Option<i32>,
    pub picture: Option<crate::picture::Picture>,
}
impl SourceOptions {
    pub fn validate(&self) -> Result<(), String> {
        if self.audio_stream.is_some_and(|i| !(-1..=65535).contains(&i)) {
            return Err("输出音轨序号无效".into());
        }
        if let Some(p) = &self.picture { p.validate()?; }
        Ok(())
    }
    pub fn apply(&self, info: &mut MediaInfo) -> Result<(), String> {
        self.validate()?;
        if let Some(index) = self.audio_stream {
            if index == -1 { info.audio = None; info.audio_index = None; }
            else {
                let track = info.audio_tracks.iter().find(|t| t.index == index as u32)
                    .ok_or_else(|| format!("所选输出音轨 #{index} 已不存在，请重新选择音轨"))?;
                info.audio = Some(track.info.clone()); info.audio_index = Some(track.index);
            }
        }
        info.picture_override = self.picture.clone();
        Ok(())
    }
}

#[derive(Debug,Clone,Default,PartialEq)]
pub struct Timing {pub start:Option<f64>,pub duration:Option<f64>}
#[derive(Debug,Clone,Default,PartialEq)]
pub struct Timings {pub nominal_fps:Option<f64>,pub video:Timing,pub audio:std::collections::BTreeMap<u32,Timing>}
fn timing(v:&Value)->Timing {let number=|k:&str|jstr(v,k).and_then(|s|s.parse::<f64>().ok()).filter(|n|n.is_finite());Timing{start:number("start_time"),duration:number("duration").filter(|n|*n>0.)}}
#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    pub timing:Timings,
    /// Container sample count only; not a complete-decode frame count or a format fingerprint.
    pub container_video_frames: Option<u64>,
    pub audio_tracks: Vec<AudioTrack>,
    pub audio_index: Option<u32>,
    pub picture_override: Option<crate::picture::Picture>,
    pub file: String,
    pub duration: f64,
    pub container: String,
    pub video: VideoInfo,
    pub audio: Option<AudioInfo>,
}
impl MediaInfo {
    pub fn audio_spec(&self) -> String {
        self.audio_index.map(|i| i.to_string()).unwrap_or_else(|| "a:0".into())
    }
    pub fn audio_native_index(&self) -> i32 {
        if self.audio.is_none() { -1 } else { self.audio_index.map(|i| i as i32).unwrap_or(-2) }
    }
    pub fn map_audio(&self, args: &mut Vec<String>, input: usize) {
        if self.audio.is_some() { args.extend(["-map".into(), format!("{input}:{}",self.audio_spec())]); }
    }
}

#[derive(Debug)]
pub enum ProbeError {
    Spawn(String),
    Exit { code: Option<i32>, stderr: String },
    Json(String),
    NoVideoStream(String),
}

impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProbeError::Spawn(e) => write!(f, "ffprobe 启动失败: {e}"),
            ProbeError::Exit { code, stderr } => {
                let s = stderr.trim();
                // 常见原因直接翻译成人话，原始信息附在后面便于排查
                let hint = if s.contains("moov atom not found") || s.contains("Invalid data found") {
                    "文件不是有效视频或已损坏"
                } else {
                    "无法读取文件"
                };
                match code {
                    Some(c) => write!(f, "{hint}（ffprobe 退出码 {c}）: {s}"),
                    None => write!(f, "{hint}（ffprobe 被终止）: {s}"),
                }
            }
            ProbeError::Json(e) => write!(f, "ffprobe JSON 解析失败: {e}"),
            ProbeError::NoVideoStream(p) => write!(f, "没有视频流: {p}"),
        }
    }
}

impl std::error::Error for ProbeError {}

/// 由 ffmpeg 路径推导 ffprobe 路径（同目录同名替换）。
pub fn ffprobe_from_ffmpeg(ffmpeg: &str) -> String {
    let p = Path::new(ffmpeg);
    let name = p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("ffmpeg")
        .to_ascii_lowercase();
    let replacement = if name.ends_with(".exe") { "ffprobe.exe" } else { "ffprobe" };
    match p.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => {
            dir.join(replacement).to_string_lossy().into_owned()
        }
        _ => replacement.to_string(),
    }
}

/* ------------------------- JSON 取值助手 ------------------------- */

fn jstr(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn ji64(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

fn ju32(v: &Value, key: &str) -> Option<u32> {
    v.get(key)
        .and_then(Value::as_u64)
        .map(|x| x.min(u64::from(u32::MAX)) as u32)
}

/// 解析 "30000/1001" 形式的有理数；"N/A"/空 → fallback。
fn parse_ratio(v: Option<&str>, fallback: f64) -> f64 {
    let Some(s) = v else { return fallback };
    let s = s.trim();
    if s.is_empty() || s == "N/A" {
        return fallback;
    }
    if let Some((a, b)) = s.split_once('/') {
        let (Ok(a), Ok(b)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) else {
            return fallback;
        };
        if b == 0.0 {
            return fallback;
        }
        return a / b;
    }
    s.parse::<f64>().unwrap_or(fallback)
}

fn unknown(v: Option<String>) -> String {
    match v {
        Some(x) if !x.is_empty() && x != "unknown" => x,
        _ => "unknown".to_string(),
    }
}

fn stream_tags_rotate(v: &Value) -> i32 {
    // ffprobe's display matrix angle is counterclockwise; normalize to clockwise.
    if let Some(angle)=v.get("side_data_list").and_then(Value::as_array)
        .and_then(|a|a.iter().find_map(|s|s.get("rotation").and_then(Value::as_i64))) {
        return (-angle).rem_euclid(360) as i32;
    }
    v.get("tags")
        .and_then(|t| t.get("rotate"))
        .and_then(Value::as_str)
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0)
}

fn build_video(v: &Value) -> VideoInfo {
    let fps = {
        let avg = parse_ratio(jstr(v, "avg_frame_rate").as_deref(), 0.0);
        if avg > 0.0 {
            avg
        } else {
            parse_ratio(jstr(v, "r_frame_rate").as_deref(), 0.0)
        }
    };

    let sar = jstr(v, "sample_aspect_ratio")
        .filter(|x| !x.is_empty() && x != "0:1")
        .unwrap_or_else(|| "1:1".to_string());

    VideoInfo {
        codec: jstr(v, "codec_name").unwrap_or_default(),
        profile: jstr(v, "profile").unwrap_or_default(),
        level: ji64(v, "level").unwrap_or(-99),
        width: ju32(v, "width").unwrap_or(0),
        height: ju32(v, "height").unwrap_or(0),
        pix_fmt: jstr(v, "pix_fmt").unwrap_or_default(),
        color_range: unknown(jstr(v, "color_range")),
        color_space: unknown(jstr(v, "color_space")),
        color_transfer: unknown(jstr(v, "color_transfer")),
        color_primaries: unknown(jstr(v, "color_primaries")),
        fps,
        time_base: jstr(v, "time_base").unwrap_or_default(),
        sar,
        codec_tag: jstr(v, "codec_tag_string").unwrap_or_default(),
        config_hash: jstr(v, "extradata_hash").filter(|s| !s.is_empty()),
        extradata_size: ji64(v, "extradata_size").unwrap_or(0),
        rotate: stream_tags_rotate(v).rem_euclid(360),
    }
}

fn build_audio(v: &Value) -> AudioInfo {
    AudioInfo {
        codec: jstr(v, "codec_name").unwrap_or_default(),
        profile: jstr(v, "profile").unwrap_or_default(),
        channels: ju32(v, "channels").unwrap_or(0),
        layout: jstr(v, "channel_layout").unwrap_or_default(),
        sample_rate: jstr(v, "sample_rate")
            .and_then(|x| x.trim().parse::<u32>().ok())
            .unwrap_or(0),
        codec_tag: jstr(v, "codec_tag_string").unwrap_or_default(),
        extradata_size: ji64(v, "extradata_size").unwrap_or(0),
    }
}

/// 从 ffprobe 的 JSON 文本构造 [`MediaInfo`]（与进程调用解耦，便于单测）。
pub fn parse_probe_json(json: &str, file: &str) -> Result<MediaInfo, ProbeError> {
    let root: Value = serde_json::from_str(json).map_err(|e| ProbeError::Json(e.to_string()))?;

    let streams = root
        .get("streams")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let kind = |v: &Value| jstr(v, "codec_type").unwrap_or_default();
    let video = streams
        .iter()
        .find(|s| kind(s) == "video")
        .ok_or_else(|| ProbeError::NoVideoStream(file.to_string()))?;
    let audio = streams.iter().find(|s| kind(s) == "audio");
    let audio_tracks:Vec<AudioTrack> = streams.iter().enumerate().filter(|(_,s)|kind(s)=="audio")
        .map(|(i,s)|AudioTrack {index:ju32(s,"index").unwrap_or(i as u32),
            title:s["tags"]["title"].as_str().unwrap_or("").into(),
            language:s["tags"]["language"].as_str().unwrap_or("").into(),info:build_audio(s)}).collect();

    let format = root.get("format");
    let duration = format
        .and_then(|f| jstr(f, "duration"))
        .and_then(|x| x.trim().parse::<f64>().ok())
        .or_else(|| {
            jstr(video, "duration")
                .and_then(|x| x.trim().parse::<f64>().ok())
        })
        .unwrap_or(0.0);

    Ok(MediaInfo {
        timing:Timings{nominal_fps:Some(parse_ratio(video["r_frame_rate"].as_str(),0.)).filter(|f|*f>0.),video:timing(video),audio:streams.iter().enumerate().filter(|(_,s)|kind(s)=="audio").map(|(i,s)|(ju32(s,"index").unwrap_or(i as u32),timing(s))).collect()},
        container_video_frames: jstr(video, "nb_frames").and_then(|s| s.parse::<u64>().ok()).filter(|n| *n > 0),
        audio_index: audio_tracks.first().map(|t|t.index), audio_tracks, picture_override:None,
        file: file.to_string(),
        duration,
        container: format
            .and_then(|f| jstr(f, "format_name"))
            .unwrap_or_default(),
        video: build_video(video),
        audio: audio.map(build_audio),
    })
}

/// 探测单个文件的完整规格。
pub fn probe(ffprobe: &str, file: &str) -> Result<MediaInfo, ProbeError> {
    probe_with_diagnostics(ffprobe, file).map(|(info, log)| {crate::diagnostics::observe_probe(file,log);info})
}

/// Reuses the normal metadata probe while retaining bounded stderr on exit0.
pub fn probe_with_diagnostics(ffprobe: &str, file: &str) -> Result<(MediaInfo, crate::diagnostics::LogSummary), ProbeError> {
    let out = crate::proc::command(ffprobe)
        .args([
            "-v", "error",
            "-print_format", "json",
            "-show_format",
            "-show_streams", "-show_data_hash", "sha256",
            "-show_entries",
            "stream=index,codec_type,codec_name,profile,level,width,height,pix_fmt,color_range,color_space,color_transfer,color_primaries,r_frame_rate,avg_frame_rate,time_base,sample_aspect_ratio,channels,channel_layout,sample_rate,codec_tag_string,extradata_size,extradata_hash,start_time,duration,nb_frames:stream_tags=rotate,language,title:stream_side_data=rotation:format=duration,format_name",
            file,
        ])
        .output()
        .map_err(|e| ProbeError::Spawn(e.to_string()))?;

    if !out.status.success() {
        return Err(ProbeError::Exit {
            code: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        });
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let info = parse_probe_json(&text, file)?;
    let mut log = crate::diagnostics::LogSummary::default();
    log.capture_complete = true;
    for line in String::from_utf8_lossy(&out.stderr).lines() { log.observe_probe_error(line); }
    Ok((info, log))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn mock_probe_retains_exit_zero_chapter_error_without_invoking_ffprobe() {
        use std::os::unix::fs::PermissionsExt;
        let folder=crate::workdir::create(None,"mock-probe-diagnostic").unwrap();let fake=folder.join("probe-fixture.sh");
        std::fs::write(&fake,b"#!/bin/sh\nprintf '%s\\n' '{\"streams\":[{\"codec_type\":\"video\",\"codec_name\":\"hevc\",\"width\":1280,\"height\":720,\"nb_frames\":\"70314\"}],\"format\":{\"duration\":\"330\",\"format_name\":\"mp4\"}}'\nprintf '%s\\n' '[mov @ mock] Referenced QT chapter track not found' >&2\n").unwrap();
        std::fs::set_permissions(&fake,std::fs::Permissions::from_mode(0o700)).unwrap();
        let (info,log)=probe_with_diagnostics(fake.to_str().unwrap(),"/mock/no-media-read.mp4").unwrap();
        assert_eq!(info.container_video_frames,Some(70314));assert!(log.capture_complete);assert_eq!(log.chapter_reference_error_lines,1);
        std::fs::remove_file(fake).unwrap();std::fs::remove_dir(folder).unwrap();
    }

    const SAMPLE: &str = r#"{
      "streams": [
        {"codec_type":"video","codec_name":"h264","profile":"High","level":41,
         "width":1920,"height":1080,"pix_fmt":"yuv420p","color_range":"tv",
         "color_space":"bt709","color_transfer":"bt709","color_primaries":"bt709",
         "avg_frame_rate":"30/1","r_frame_rate":"30/1","time_base":"1/15360",
         "sample_aspect_ratio":"1:1","codec_tag_string":"avc1","extradata_size":41,
         "tags":{"rotate":"90"}},
        {"codec_type":"audio","codec_name":"aac","profile":"LC","channels":2,
         "channel_layout":"stereo","sample_rate":"48000","codec_tag_string":"mp4a",
         "extradata_size":2}
      ],
      "format": {"duration":"5.000000","format_name":"mov,mp4,m4a,3gp,3g2,mj2"}
    }"#;

    #[test]
    fn parses_video_and_audio() {
        let m = parse_probe_json(SAMPLE, "a.mp4").unwrap();
        assert_eq!(m.video.codec, "h264");
        assert_eq!(m.video.width, 1920);
        assert_eq!(m.video.height, 1080);
        assert!((m.video.fps - 30.0).abs() < 1e-9);
        assert_eq!(m.video.rotate, 90);
        assert_eq!(m.video.extradata_size, 41);
        assert_eq!(m.audio.as_ref().unwrap().sample_rate, 48000);
        assert!((m.duration - 5.0).abs() < 1e-9);
    }

    #[test]
    fn container_frame_count_is_optional_metadata_not_a_decoded_count() {
        let mut value:Value=serde_json::from_str(SAMPLE).unwrap();
        assert_eq!(parse_probe_json(SAMPLE,"input.mp4").unwrap().container_video_frames,None);
        value["streams"][0]["nb_frames"]="70328".into();
        assert_eq!(parse_probe_json(&value.to_string(),"input.mp4").unwrap().container_video_frames,Some(70328));
        for unknown in ["N/A","0","-1",""] {
            value["streams"][0]["nb_frames"]=unknown.into();
            assert_eq!(parse_probe_json(&value.to_string(),"input.mp4").unwrap().container_video_frames,None);
        }
    }

    #[test]
    fn missing_audio_is_none() {
        let json = r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":640,
            "height":480,"avg_frame_rate":"25/1"}],"format":{"duration":"3.0"}}"#;
        let m = parse_probe_json(json, "b.mp4").unwrap();
        assert!(m.audio.is_none());
        assert!((m.video.fps - 25.0).abs() < 1e-9);
    }

    #[test]
    fn no_video_stream_is_error() {
        let json = r#"{"streams":[{"codec_type":"audio","codec_name":"aac"}],"format":{}}"#;
        assert!(matches!(
            parse_probe_json(json, "c.m4a"),
            Err(ProbeError::NoVideoStream(_))
        ));
    }

    #[test]
    fn ratio_parsing_handles_na_and_zero_denominator() {
        assert_eq!(parse_ratio(Some("30000/1001"), 0.0).round(), 30.0);
        assert!((parse_ratio(Some("30000/1001"), 0.0) - 29.97002997).abs() < 1e-6);
        assert_eq!(parse_ratio(Some("N/A"), 12.5), 12.5);
        assert_eq!(parse_ratio(Some("30/0"), 7.0), 7.0);
        assert_eq!(parse_ratio(None, 3.0), 3.0);
        assert_eq!(parse_ratio(Some("24"), 0.0), 24.0);
    }

    #[test]
    fn hdr_detection() {
        let mut m = parse_probe_json(SAMPLE, "x.mp4").unwrap();
        assert!(!m.video.is_hdr());
        m.video.color_transfer = "smpte2084".into();
        assert!(m.video.is_hdr());
        m.video.color_transfer = "arib-std-b67".into();
        assert!(m.video.is_hdr());
    }
}
