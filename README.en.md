<p align="center"><img src="openjoincut/app/src-tauri/icons/icon.png" width="88" alt="OpenJoinCut"></p>

# OpenJoinCut

**Cut, split, join and batch-convert videos on your Mac.**

[Download for Mac](https://github.com/Robinbin-lab/OpenJoinCut/releases/latest) · [Installation](docs/INSTALL.md) · [Release notes](docs/RELEASE_NOTES.md) · [简体中文](README.md)

Choose **Join (拼接)** to combine three recordings into one video. Choose **Transcode (转码)** to export three separate files using a preset or your own settings.

All processing happens on your Mac. No uploads required.

## Choose the result you want

| Goal | Choose | What you get |
| --- | --- | --- |
| Keep a few answers from an interview | Cut → Trim (剪切 → 截取) | One video with the selected ranges in their original order |
| Divide a two-hour class into roughly 20-minute lessons | Cut → Split (剪切 → 分割) | Separate files by duration, part count or estimated size |
| Reassemble a recording your camera saved in parts | Join (拼接) | One video in list order |
| Convert a batch of recordings | Transcode (转码) | One output per video |

## Cut and join

**Trim one range.** Drag the timeline handles or press `[` and `]` to mark the in and out points during playback. Click **Export Selection (导出选区)** and choose where to save the result.

**Keep several ranges.** Click **Add Clip (＋ 加入片段)** below the preview for each range. Review the list on the left, then click **Export N Clips (导出 N 段)**. The number shows how many clips you added.

**Join files.** Drag clips into order on the left and preview the joins on the timeline. Click **Start (开始)** to choose the export mode and destination.

| Mode | When to use it | How it handles video |
| --- | --- | --- |
| Smart (智能) | Clips have different specifications | Uses the first clip as the reference and copies compatible video where possible. Choose another reference or custom settings under 更多设置 → 输出基准 |
| High speed (高速) | Compatible clips, original quality preferred | Copies compatible video streams without recompression. Keyframes can limit where a cut starts |
| Encode (编码) | Frame-accurate cuts, resizing, rotation or speed changes | Re-encodes video using the selected H.264 or H.265 settings |

**For an exact cut**, choose Encode. With eligible H.264 files, Smart mode also offers 尝试精确高速截取. It re-encodes the edges and copies eligible sections in between. If the clip does not qualify, the app re-encodes the full selection.

### Previewing joined videos in Finder

Clips that play individually in Quick Look can still freeze at a join, for example when an HEVC clip is followed by an H.264 clip. If you have an affected export, run **Smart Join (智能拼接)** again with the original clips.

- Compatible HEVC clips keep their original video and `hvc1` tag. If only the audio needs conversion, the video can still be copied.
- If the clips cannot share one HEVC decoder configuration, the app explains why. Choose **Continue Export (继续导出)** to re-encode the entire video. This takes longer and may affect picture quality.
- For multi-clip HEVC exports to MP4 or MOV, the app uses the macOS decoder to sample the start, both sides of each join and the end before saving. If a check fails, it keeps the temporary file and suggests a next step.

## Batch conversion

Convert a single video or apply the same settings to several files and save each one separately. Save your settings as a preset for future batches.

1. Choose **Transcode (转码)**, add videos and click **Start (开始)**.
2. Select a preset or choose Custom (自定义) to set the codec, quality, resolution and frame rate.
3. Save each output next to its original or choose one folder for all outputs.
4. Under 输出与任务, choose how many files to process at once and click **开始转码**.

**Video.** Keep each video’s original dimensions and frame rate or set a common output format. Choose H.264 or H.265 and adjust quality or target average bitrate, scaling and playback speed.

**Audio.** Select a track for each video. Auto (自动) copies compatible audio and adjusts it for speed changes. You can also encode to AAC or omit audio.

**Files.** Choose MP4, MOV or MKV. Conflicting names are numbered by default. You can skip conflicts and files that already match the target settings.

**Parallel conversion.** The queue processes one file at a time by default. You can run 2, 3 or 4 at once.

**Software encoding.** The H.265 · x265 软件 · CRF 20 preset uses x265 medium. At original speed and frame rate, software encoding follows the input time base, including recordings where the frame cadence changes after the intro.

**10-bit and full-range video.** Single-file and batch conversion can keep 10-bit SDR 4:2:0 footage at 10 bits when encoding to H.265. Full-range footage keeps its luminance range. Choose software x265 for full-range 10-bit input. Hardware support varies by device. HDR conversion is currently unsupported.

## When a job stops or needs attention

| Situation | What to do |
| --- | --- |
| You need a break | Pause all active conversions in the batch. Keep the app open and resume from the same position |
| You stopped a batch | Completed files stay in place. Continue the queue to restart unfinished files from the beginning |
| Some inputs are unsupported | Enable 跳过不支持的文件 to skip those files and review the reasons. Resolve permission or disk space problems before starting |
| Encoding finished but saving failed | If the encoded file is still available, choose 重试保存 to save it without encoding again |
| An audio track prevents a join | When offered, choose 仅转码音频并重试 to re-encode just the audio and copy the video |
| The app detects an H.264 timing issue | Review the detection details. Repair is selected by default for supported issues. Ordinary B-frames need no repair |

If the app detects an output video timestamp anomaly during software encoding, it flags the file for review and retains the temporary output.

## Save a project

Use **Save Project (保存工程)** to keep the clip order, selected ranges, audio tracks, picture adjustments and export settings in an `.obcut` file. Projects reference the original videos. You can relink moved files. When moving a project to another computer, bring the source videos too.

## Installation

Requires **Apple Silicon and macOS 27.0 or later**. The interface is in Simplified Chinese. Open the DMG or extract the ZIP, then drag OpenJoinCut into Applications. The app includes FFmpeg and libmpv.

Version **0.3.8** is ad-hoc signed and has not been notarized by Apple. If macOS blocks the first launch, check the source and checksum, then follow the [installation guide](docs/INSTALL.md).

## Run batches with an agent or script

An agent or script can submit batch conversions through the built-in command-line interface (CLI). Follow the same queue in the app to see progress and results.

Enable 启用本机 Agent 控制 under 设置 → 常规. Leave the app running, even if the window is minimized. These commands show help and task status.

```sh
CLI="/Applications/OpenJoinCut.app/Contents/MacOS/openjoincut-cli"
"$CLI" --help
"$CLI" status
```

- **Submit and track.** Use `check` to review the plan, `submit` to start a batch and `status` with the task ID to check progress and results. Reuse the request ID if you resend the same request.
- **Pause and resume.** Use `pause --task <ID>` and `resume --task <ID>`. When polling `status --task <ID>`, treat `pausing` and `paused` as nonterminal states.
- **Stop and continue.** Use `stop` to stop a batch and `continue` to process unfinished files.
- **Retry.** Use `retry` for failed items. If encoding finished but saving failed, use `retry-save` to save the existing output.

## Development and licensing

OpenJoinCut uses Tauri and Rust, FFmpeg for media processing and libmpv for preview. See the [build guide](docs/BUILD.md). When reporting a problem, include your macOS version, steps to reproduce and anonymized media details.

OpenJoinCut’s own source is licensed under [MIT](LICENSE). The combined binary containing GPL components is distributed under [GPL-3.0-or-later](COPYING.GPL-3.0). [Third-party notices](THIRD_PARTY_NOTICES.md) · [Latest release and corresponding sources](https://github.com/Robinbin-lab/OpenJoinCut/releases/latest)
