//! 规格指纹：判断能否走 `-c copy` 直接拼接。
//!
//! `extradata_size` 是 SPS/PPS 长度的强指纹 —— 这是同类工具最容易漏的一项。

use crate::probe::MediaInfo;

/// 视频"可拷贝拼接"指纹：任一项不同都不能直接拼。
pub fn video_key(i: &MediaInfo) -> String {
    let v = &i.video;
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{:.3}|{}",
        v.codec,
        v.profile,
        v.level,
        v.width,
        v.height,
        v.pix_fmt,
        v.color_range,
        v.color_space,
        v.color_transfer,
        v.color_primaries,
        v.sar,
        v.rotate,
        v.fps,
        v.extradata_size,
    )
}

pub fn audio_key(i: &MediaInfo) -> String {
    match &i.audio {
        Some(a) => format!(
            "{}|{}|{}|{}",
            a.codec, a.channels, a.sample_rate, a.extradata_size
        ),
        None => "NONE".to_string(),
    }
}

pub fn full_key(i: &MediaInfo) -> String {
    format!("{}::{}", video_key(i), audio_key(i))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::{AudioInfo, MediaInfo, VideoInfo};

    fn mk(w: u32, h: u32, fps: f64, extra: i64) -> MediaInfo {
        MediaInfo {
            timing:Default::default(),
            container_video_frames: None,
            audio_tracks:vec![], audio_index:None, picture_override:None,
            file: "x.mp4".into(),
            duration: 1.0,
            container: "mp4".into(),
            video: VideoInfo {
                codec: "h264".into(),
                profile: "High".into(),
                level: 41,
                width: w,
                height: h,
                pix_fmt: "yuv420p".into(),
                color_range: "tv".into(),
                color_space: "bt709".into(),
                color_transfer: "bt709".into(),
                color_primaries: "bt709".into(),
                fps,
                time_base: "1/15360".into(),
                sar: "1:1".into(),
                codec_tag: "avc1".into(), config_hash: None,
                extradata_size: extra,
                rotate: 0,
            },
            audio: Some(AudioInfo {
                codec: "aac".into(),
                profile: "LC".into(),
                channels: 2,
                layout: "stereo".into(),
                sample_rate: 48000,
                codec_tag: "mp4a".into(),
                extradata_size: 2,
            }),
        }
    }

    #[test]
    fn identical_inputs_share_key() {
        assert_eq!(video_key(&mk(1920, 1080, 30.0, 41)), video_key(&mk(1920, 1080, 30.0, 41)));
        assert_eq!(full_key(&mk(1920, 1080, 30.0, 41)), full_key(&mk(1920, 1080, 30.0, 41)));
    }

    #[test]
    fn resolution_fps_extradata_change_key() {
        let base = video_key(&mk(1920, 1080, 30.0, 41));
        assert_ne!(base, video_key(&mk(1280, 720, 30.0, 41)), "分辨率应影响指纹");
        assert_ne!(base, video_key(&mk(1920, 1080, 25.0, 41)), "帧率应影响指纹");
        assert_ne!(base, video_key(&mk(1920, 1080, 30.0, 99)), "SPS/PPS 长度应影响指纹");
    }

    #[test]
    fn missing_audio_differs_from_present() {
        let mut m = mk(1920, 1080, 30.0, 41);
        let with = audio_key(&m);
        m.audio = None;
        assert_eq!(with, "aac|2|48000|2");
        assert_eq!(audio_key(&m), "NONE");
        assert_ne!(with, audio_key(&m));
    }
}
