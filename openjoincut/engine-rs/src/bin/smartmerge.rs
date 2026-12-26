//! smartmerge — 智能视频合并 CLI（Rust 版，与 `smartmerge.mjs` 行为对齐）

use std::process::ExitCode;

use openjoincut_engine::{
    command::EncodeOptions,
    hw::Hardware,
    plan::Mode,
    probe,
    smart_merge,
    MergeOptions,
};

const HELP: &str = r#"smartmerge — 智能视频合并（copy / hybrid / encode 三级策略）

  -o, --output <file>     输出文件（必填）
      --mode <m>          auto | copy | hybrid | encode   （默认 auto）
      --hw <family>       auto | nvenc | qsv | amf | videotoolbox | cpu
  -q, --quality <n>       质量，x264 CRF 语义 0-51（默认 h264=21 / hevc=24）
      --bitrate <kbps>   改用固定码率
      --audio-bitrate <kbps>
      --gpu-decode       解码也走 GPU
      --tonemap          HDR→SDR 色调映射
      --check-bframes    检测 H.264 B 帧与时间戳（JSON，不导出）
      --repair-bframes   修复已支持的 H.264 时间戳异常（默认关闭）
      --repair-policy <p> lossless（默认）| audio | full；转码仍需确定正确显示顺序
      --plan             只输出计划，不执行
      --hw-info          打印本机硬件编码能力
  -h, --help

示例:
  smartmerge -o out.mp4 a.mp4 b.mp4 c.mp4
  smartmerge -o out.mp4 --mode encode --hw nvenc -q 20 a.mp4 b.mp4
"#;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut mode = Mode::Auto;
    let mut hw_override: Option<String> = None;
    let mut encode = EncodeOptions::default();
    let mut output: Option<String> = None;
    let mut files: Vec<String> = Vec::new();
    let mut show_plan = false;
    let mut hw_info = false;
    let mut repair_bframes = false;
    let mut repair_policy=openjoincut_engine::RepairPolicy::default();
    let mut check_bframes = false;

    let mut i = 0;
    while i < argv.len() {
        let a = argv[i].as_str();
        let next = |i: &mut usize| -> Option<String> {
            *i += 1;
            argv.get(*i).cloned()
        };
        match a {
            "-o" | "--output" => output = next(&mut i),
            "--mode" => match next(&mut i).as_deref().and_then(Mode::parse) {
                Some(m) => mode = m,
                None => return usage_err("--mode 需要 auto|copy|hybrid|encode"),
            },
            "--hw" => hw_override = next(&mut i),
            "-q" | "--quality" => match next(&mut i).and_then(|v| v.parse::<u32>().ok()) {
                Some(q) => encode.quality = Some(q),
                None => return usage_err("--quality 需要一个 0-51 的整数"),
            },
            "--bitrate" => match next(&mut i).and_then(|v| v.parse::<u32>().ok()) {
                Some(b) => encode.bitrate_kbps = Some(b),
                None => return usage_err("--bitrate 需要整数 kbps"),
            },
            "--audio-bitrate" => match next(&mut i).and_then(|v| v.parse::<u32>().ok()) {
                Some(b) => encode.audio_bitrate_kbps = Some(b),
                None => return usage_err("--audio-bitrate 需要整数 kbps"),
            },
            "--gpu-decode" => encode.gpu_decode = true,
            "--tonemap" => encode.tone_map = true,
            "--repair-bframes" => repair_bframes = true,
            "--repair-policy"=>repair_policy=match next(&mut i).as_deref(){Some("lossless")=>openjoincut_engine::RepairPolicy::Lossless,Some("audio")=>openjoincut_engine::RepairPolicy::Audio,Some("full")=>openjoincut_engine::RepairPolicy::Full,_=>return usage_err("--repair-policy 需要 lossless|audio|full")},
            "--check-bframes" => check_bframes = true,
            "--plan" => show_plan = true,
            "--hw-info" => hw_info = true,
            "-h" | "--help" => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            other if other.starts_with('-') => {
                eprintln!("未知参数: {other}");
                return ExitCode::from(2);
            }
            other => files.push(other.to_string()),
        }
        i += 1;
    }

    let ffmpeg = std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".to_string());

    let hardware = match hw_override.as_deref() {
        None | Some("auto") => None,
        Some("cpu") => Some(Hardware::cpu()),
        Some(f) => Some(Hardware::forced(f)),
    };

    if hw_info {
        let hw = hardware.clone().unwrap_or_else(|| openjoincut_engine::hw::detect(&ffmpeg));
        println!("硬件编码能力:");
        println!("  h264 encoder : {}", hw.h264.as_deref().unwrap_or("(无，使用 libx264)"));
        println!("  hevc encoder : {}", hw.hevc.as_deref().unwrap_or("(无，使用 libx265)"));
        println!("  family       : {}", hw.family.as_deref().unwrap_or("cpu"));
        println!("  gpu decode   : {}", hw.gpu_decode.as_deref().unwrap_or("-"));
        return ExitCode::SUCCESS;
    }

    if files.is_empty() {
        eprintln!("需要至少一个输入文件。用 --help 查看用法。");
        return ExitCode::from(2);
    }

    if check_bframes {
        let reports: Result<Vec<_>, _> = files.iter().map(|p| openjoincut_engine::bframes::inspect(p)).collect();
        return match reports {
            Ok(reports) => { println!("{}", serde_json::to_string_pretty(&reports).unwrap()); ExitCode::SUCCESS },
            Err(e) => { eprintln!("检测失败：{e}"); ExitCode::FAILURE }
        };
    }
    let hw = hardware.unwrap_or_else(|| openjoincut_engine::hw::detect(&ffmpeg));

    if show_plan {
        let ffprobe = probe::ffprobe_from_ffmpeg(&ffmpeg);
        let mut inputs = Vec::new();
        for f in &files {
            match probe::probe(&ffprobe, f) {
                Ok(m) => inputs.push(m),
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        let ext = output.as_deref().and_then(|p| std::path::Path::new(p).extension()?.to_str()).unwrap_or("mp4");
        let p = match openjoincut_engine::picture::compatibility_plan(&inputs, mode, &hw, None,
            encode.speed,encode.tone_map,ext,&encode.picture,repair_bframes,repair_policy) {
            Ok(p) => p, Err(e) => {eprintln!("{e}");return ExitCode::FAILURE;}
        };
        if let Some(reason)=&p.playback_reason { println!("{reason}"); }
        println!("strategy : {}", p.strategy.as_str());
        println!("encoder  : {}", p.target.encoder);
        println!(
            "target   : {}x{} @{:.3}fps {}",
            p.target.video.width, p.target.video.height, p.target.video.fps, p.target.video.pix_fmt
        );
        for (idx, input) in inputs.iter().enumerate() {
            println!("  [{}] {:9} {}", idx, p.actions[idx].as_str(), input.file);
        }
        return ExitCode::SUCCESS;
    }

    let Some(output) = output else {
        eprintln!("缺少 -o/--output");
        return ExitCode::from(2);
    };

    let opts = MergeOptions {
        repair_bframes,
        repair_policy,
        mode,
        encode,
        hardware: Some(hw),
        ..Default::default()
    };

    let mut last_pct = -1i32;
    let res = smart_merge(&ffmpeg, &files, &output, &opts, |p| {
        let pct = (p * 100.0) as i32;
        if pct != last_pct {
            last_pct = pct;
            eprint!("\r进度 {pct:3}%");
        }
    });

    match res {
        Ok(r) => {
            eprintln!();
            let size = std::fs::metadata(&r.output).map(|m| m.len()).unwrap_or(0);
            println!("策略: {}", r.strategy.as_str());
            println!("输出: {} ({:.1} MB)", r.output, size as f64 / 1024.0 / 1024.0);
            println!("耗时: {:.2}s", r.elapsed_ms as f64 / 1000.0);
            if let Some(d) = &r.diagnostics { println!("诊断: {d}"); }
            if !r.transcoded.is_empty() {
                println!("转码/重封装: {} 个文件", r.transcoded.len());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("\n{e}");
            ExitCode::FAILURE
        }
    }
}

fn usage_err(msg: &str) -> ExitCode {
    eprintln!("{msg}");
    ExitCode::from(2)
}
