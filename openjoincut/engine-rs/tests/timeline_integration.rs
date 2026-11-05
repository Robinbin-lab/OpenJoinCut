//! 统一时间轴的集成测试：真起 ffmpeg，验证混合时间轴（不同规格 + 片段裁切）。
//!
//! 依赖系统 PATH 里的 ffmpeg/ffprobe；缺失时自动跳过。

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

use openjoincut_engine::probe::probe;
use openjoincut_engine::timeline::{
    plan_items, render_timeline, ItemAction, TimelineItem, TimelineOptions,
};

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn workdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ob_tl_{}_{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn make_clip(path: &PathBuf, size: &str, fps: u32, dur: u32) {
    let st = Command::new("ffmpeg")
        .args([
            "-hide_banner", "-v", "error", "-y",
            "-f", "lavfi", "-i", &format!("testsrc2=s={size}:r={fps}:d={dur}"),
            "-f", "lavfi", "-i", &format!("sine=f=440:r=48000:d={dur}"),
            "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
            "-g", "30", "-keyint_min", "30", "-sc_threshold", "0",
            "-c:a", "aac", "-ac", "2",
        ])
        .arg(path)
        .status()
        .expect("ffmpeg");
    assert!(st.success(), "生成素材失败: {path:?}");
}

fn duration_of(path: &PathBuf) -> f64 {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0.0)
}

fn load_infos(files: &[&PathBuf]) -> HashMap<String, openjoincut_engine::MediaInfo> {
    let mut m = HashMap::new();
    for f in files {
        let s = f.to_string_lossy().into_owned();
        let info = probe("ffprobe", &s).expect("probe");
        m.insert(s, info);
    }
    m
}

#[test]
fn same_spec_full_files_are_all_copy() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("same");
    let a = dir.join("a.mp4");
    let b = dir.join("b.mp4");
    make_clip(&a, "1280x720", 30, 4);
    make_clip(&b, "1280x720", 30, 3);

    let infos = load_infos(&[&a, &b]);
    let items = vec![
        TimelineItem::new(a.to_string_lossy(), 0.0, 4.0),
        TimelineItem::new(b.to_string_lossy(), 0.0, 3.0),
    ];
    let base = infos.values().next().unwrap().clone();
    assert!(
        plan_items(&items, &infos, &base)
            .iter()
            .all(|x| *x == ItemAction::Copy),
        "同规格整文件应全部 copy"
    );

    let out = dir.join("out.mp4");
    let opts = TimelineOptions::default();
    let r = render_timeline(
        "ffmpeg",
        &items,
        &infos,
        &out.to_string_lossy(),
        &opts,
        |_| {},
    )
    .expect("渲染失败");

    assert_eq!(r.actions, vec![ItemAction::Copy, ItemAction::Copy]);
    let d = duration_of(&out);
    assert!((d - 7.0).abs() < 0.6, "输出应约 7s，实际 {d}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mixed_timeline_with_trim_and_transcode() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("mixed");
    let a = dir.join("a.mp4");
    let b = dir.join("b.mp4");
    make_clip(&a, "1280x720", 30, 5);   // 基准
    make_clip(&b, "640x360", 25, 4);    // 规格不同 → 转码

    let infos = load_infos(&[&a, &b]);
    let a_key = a.to_string_lossy().into_owned();
    let base = infos.get(&a_key).unwrap().clone();

    // A 全片(5s) + B 全片(4s, 需转码) + A 的 1-3s(裁切拷贝)
    let items = vec![
        TimelineItem::new(a.to_string_lossy(), 0.0, 5.0),
        TimelineItem::new(b.to_string_lossy(), 0.0, 4.0),
        TimelineItem::new(a.to_string_lossy(), 1.0, 3.0),
    ];
    let actions = plan_items(&items, &infos, &base);
    assert_eq!(
        actions,
        vec![ItemAction::Copy, ItemAction::Transcode, ItemAction::TrimCopy],
        "动作判定不符合预期"
    );

    let out = dir.join("out.mp4");
    let opts = TimelineOptions {
        snap_keyframes: true,
        ..Default::default()
    };
    let r = render_timeline(
        "ffmpeg",
        &items,
        &infos,
        &out.to_string_lossy(),
        &opts,
        |_| {},
    )
    .expect("渲染失败");

    // 渲染时必须在 opts 里看到 force_encode=false，动作序列应与规划阶段一致
    assert_eq!(r.actions, actions, "渲染动作序列应与规划一致");

    // 期望 5 + 4 + 2 = 11s
    let d = duration_of(&out);
    assert!((d - 11.0).abs() < 0.8, "输出应约 11s，实际 {d}");

    // 输出规格应统一到基准 1280x720
    let info = probe("ffprobe", &out.to_string_lossy()).unwrap();
    assert_eq!((info.video.width, info.video.height), (1280, 720));
    assert!(info.audio.is_some(), "应保留音频");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reordered_timeline_respects_order() {
    if !has_ffmpeg() {
        eprintln!("跳过：没有 ffmpeg");
        return;
    }
    let dir = workdir("order");
    let a = dir.join("a.mp4");
    let b = dir.join("b.mp4");
    make_clip(&a, "640x360", 30, 2);
    make_clip(&b, "640x360", 30, 2);
    let infos = load_infos(&[&a, &b]);

    // 反向顺序：B 然后 A
    let items = vec![
        TimelineItem::new(b.to_string_lossy(), 0.0, 2.0),
        TimelineItem::new(a.to_string_lossy(), 0.0, 2.0),
    ];
    let out = dir.join("out.mp4");
    let r = render_timeline(
        "ffmpeg",
        &items,
        &infos,
        &out.to_string_lossy(),
        &TimelineOptions::default(),
        |_| {},
    )
    .expect("渲染失败");

    assert_eq!(r.items.len(), 2);
    assert!(r.items[0].file.ends_with("b.mp4"), "第一段应是 b.mp4");
    let d = duration_of(&out);
    assert!((d - 4.0).abs() < 0.5, "输出应约 4s，实际 {d}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn encoded_ranges_with_speed_and_fps_have_exact_frames_and_monotonic_timestamps() {
    assert!(has_ffmpeg(), "ffmpeg required for timing regression");
    let dir=workdir("speed_fps_ranges");let source=dir.join("a.mp4");make_clip(&source,"640x360",30,4);
    let infos=load_infos(&[&source]);
    let items=vec![TimelineItem::new(source.to_string_lossy(),0.5,1.5),TimelineItem::new(source.to_string_lossy(),2.5,3.5)];
    let opts=TimelineOptions{force_encode:true,
        encode:openjoincut_engine::command::EncodeOptions{speed:Some(1.25),..Default::default()},
        target:Some(openjoincut_engine::plan::TargetOverride{width:Some(320),height:Some(180),fps:Some(25.),codec:Some("h264".into()),..Default::default()}),..Default::default()};
    let output=dir.join("out.mov");
    render_timeline("ffmpeg",&items,&infos,&output.to_string_lossy(),&opts,|_|{}).unwrap();
    let decoded=Command::new("ffmpeg").args(["-v","error","-i"]).arg(&output).args(["-f","null","-"]).output().unwrap();
    assert!(decoded.status.success() && decoded.stderr.is_empty(),"{}",String::from_utf8_lossy(&decoded.stderr));
    let frames=Command::new("ffprobe").args(["-v","error","-select_streams","v:0","-count_frames","-show_entries","stream=nb_read_frames","-of","csv=p=0"]).arg(&output).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&frames.stdout).trim(),"40");
    assert!((duration_of(&output)-1.6).abs()<0.05);
    let _=std::fs::remove_dir_all(dir);
}
