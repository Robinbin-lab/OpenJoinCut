<div align="center">
  <img src="openjoincut/app/src-tauri/icons/icon.png" alt="OpenJoinCut" width="112">
  <h1>OpenJoinCut</h1>
  <p><strong>Cut, split, and join videos on your own computer.</strong></p>
  <p>Copy compatible streams without re-encoding. Encode when needed. Save your work as a project.</p>
  <p><a href="README.md">简体中文</a> · <strong>English</strong></p>
  <p><a href="https://github.com/Robinbin-lab/OpenJoinCut/releases/tag/v0.2.0-beta.2">Download the Mac beta</a> · <a href="#getting-started">Getting started</a> · <a href="#development">Development</a></p>
</div>

## What is OpenJoinCut?

OpenJoinCut is an open-source desktop tool for three everyday tasks: **keeping selected sections of a video, splitting a long recording into separate files, and joining multiple clips in a chosen order**. It is useful for organizing screen recordings, lectures, interviews, event footage, and other local media.

The workflow centers on files and segments: organize clips on the left, preview and seek on the right, then use one export dialog for settings, progress, errors, and results. Save a project to continue editing later. Media processing happens locally and requires no cloud upload. The current application has no account requirement, paid registration, added watermark, or artificial duration limit.

It focuses on cutting and joining rather than providing a full compositing, transition, subtitle-editing, or color-grading workflow.

## Current release

| Item | Status |
| --- | --- |
| Version | **0.2.0 Beta 2** — corrected full-bleed app icon and expanded bilingual documentation |
| Supported package | **Apple Silicon Macs, macOS 27.0 or later** |
| Downloads | DMG and ZIP, including FFmpeg, libmpv, and required native dependencies |
| End-user dependencies | No Homebrew, Rust, or developer tools required |
| Signing | **Ad-hoc signed; no Apple Developer ID signature or notarization** |
| Language | The application UI is currently Simplified Chinese; project documentation is available in Chinese and English |
| Other platforms | No validated Intel Mac, older macOS, or Windows package is included in this release |

Download a package from [Releases](https://github.com/Robinbin-lab/OpenJoinCut/releases/tag/v0.2.0-beta.2). Open the DMG and drag `OpenJoinCut.app` into Applications, or extract the ZIP and move the app there.

Because this beta is **not notarized**, macOS may block its first launch. After verifying that the download came from this project, open **System Settings → Privacy & Security** and use **Open Anyway** for the blocked application. Managed devices may prevent this override. Do not disable Gatekeeper globally. Additional [installation notes](docs/INSTALL.md) are currently in Chinese.

The release also includes `SHA256SUMS.txt` and a corresponding-source archive. Checksums verify download integrity; they do not replace an Apple developer identity signature.

## Features

| Feature | What it provides |
| --- | --- |
| Cutting | Set start/end times and keep one or more segments, with seeking, frame stepping, and editable intervals |
| Splitting | Switch from Cut to Split and divide a video by segment count or target duration |
| Joining | Drag clips to reorder them, preview boundaries, and use direct stream copying, mixed processing, or unified encoding as appropriate |
| Native preview | libmpv playback, pause, seeking, frame stepping, volume control, and frame capture |
| Picture and export controls | Rotation, flipping, dimensions, frame rate, encoding quality, playback speed, and available VideoToolbox hardware encoding |
| Projects | Save clip references, order, intervals, picture adjustments, and export settings; reopen recent projects, recover sessions, and relink missing media |
| Editing convenience | Undo/redo, keyboard shortcuts, a resizable file/preview split, and a settings window with export defaults |
| Export results | Configuration, progress, cancellation, errors, and completion in the same dialog, with actions to play the output or open its folder |

The export UI currently offers **MP4, MKV, and MOV** containers. Available processing strategies depend on source codecs, stream properties, and compatibility with the selected container.

### High-speed, encoding, and smart modes

| Mode | How it works | When to use it |
| --- | --- | --- |
| **High-speed** | Copies compatible video/audio streams without recompressing those streams | Compatible joins, or cuts where keyframe-related boundary constraints are acceptable |
| **Encoding** | Re-encodes according to the output settings | Strict cut boundaries, rotation, speed changes, resizing, frame-rate conversion, and similar processing |
| **Smart** | Chooses stream copying, mixed processing, or encoding and displays the selected strategy | Letting the application determine an appropriate export path |

The dialog shows whether high-speed mode is available. **Lossless stream copying does not guarantee frame-accurate cuts at arbitrary positions.** A start point may snap to a keyframe, and an end point may retain reference frames needed for decoding. Use encoding when exact boundaries matter.

The direct-join path also handles chapter offsets, timestamps at clip boundaries, and display aspect ratio. Performance depends on the media, storage device, and settings; no fixed speed multiplier is promised.

### H.264 B-frame timestamp checks

The join dialog can detect supported cases where **H.264 B-frame presentation order does not agree with container timestamps**, with an optional repair:

- When lossless repair is supported, the dialog states that no re-encoding is needed.
- When encoding is required, it explains the processing choice and quality trade-off before you proceed.
- Normal B-frames are not treated as errors. Unsupported inputs and scans that find no covered issue are identified separately.

This is a sampled check for a specific class of H.264 problems. It is not a complete media diagnostic and cannot fix every playback stutter, codec issue, or damaged file.

### Projects and recovery

An `.obcut` project stores editing state and references the original media; it does not embed the video files. Relative references help when moving a project together with its media. Missing files can be relinked, and recent-project/session-recovery entries let you resume work.

Projects created under the earlier OpenBandicut name remain supported. On first launch, OpenJoinCut copies compatible legacy settings and recovery records while preserving the original data.

## Getting started

1. **Choose a workflow.** Select Cut (`剪切`) or Join (`拼接`) on the home screen. To split a file, switch to Split (`分割`) within the cutting workspace.
2. **Add and arrange media.** Set cut intervals, choose a split method, or drag clips into the required join order. Drag the center divider to resize the file and preview areas.
3. **Click Start (`开始`).** Check the output filename, folder, container, and export mode. Review the strategy selected by Smart mode and any B-frame diagnostic message.
4. **Export and inspect the result.** Follow progress in the same dialog, then play the file or open its folder. Save a project if you want to continue editing later.

Default join filenames use the first clip's full name, for example `clip01.mp4_merged_timestamp.mp4`. Reordering clips updates an automatically generated filename; a manually entered name is preserved.

## Development

OpenJoinCut uses **Rust and Tauri** for the desktop application, **FFmpeg** for media processing, and **libmpv** for native preview. The Mac build uses available VideoToolbox hardware encoding.

```text
openjoincut/
├── app/src/              # HTML, CSS, JavaScript UI
├── app/src-tauri/        # Rust commands, projects/settings, native macOS host
├── engine-rs/           # Probing, cutting, joining, splitting, and repair
└── tools/               # Real WKWebView validation script
script/                  # Builds, tests, bundling, signing, and source archives
```

Building from source requires Xcode Command Line Tools, Rust, Python 3, and FFmpeg/mpv development libraries. End users of the packaged application do not need these tools.

```sh
brew install ffmpeg mpv cmake pkg-config
bash script/build_and_run.sh
bash script/test_macos.sh
bash script/validate_macos.sh
```

See [BUILD.md](docs/BUILD.md) for the release workflow (currently in Chinese). Packaging scripts collect native dependencies, rewrite library loading paths, gather notices and corresponding sources, and check for embedded personal build paths.

## Validation and limitations

The Beta 1 functional baseline passed **153 Rust tests, 52 UI/interaction checks, and 12 exported-file/capture checks**, plus actual mouse-driven import and joining. Runtime isolation denied Homebrew reads to validate the bundled dependencies. Beta 2's icon/documentation changes receive build, signature, system-rendering, and packaging checks; see the .

- A separate, freshly configured Mac has not yet been tested. Intel Macs, older macOS versions, and Windows releases still need adaptation and validation.
- Video/audio track selection currently affects preview; export defaults to the first corresponding source track.
- High-speed cutting, mixed joining, and B-frame repair have input/format restrictions. Lossless processing is not available for every input.
- This is a beta distribution without Developer ID signing or Apple notarization.

Issue reports are welcome. Include reproduction steps, the OS version, sanitized media properties, and the error message. Do not post private videos, secrets, or full project/log files containing personal paths.

## License and project relationship

OpenJoinCut's own source is [MIT licensed](LICENSE). The distributed application links GPL components, so **the combined binary is distributed under [GPL-3.0-or-later](COPYING.GPL-3.0)**. Dependencies retain their own license terms and copyright notices. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md); corresponding sources are available alongside the release.

OpenJoinCut is an independent project previously developed as OpenBandicut. Its workflow was informed by tools such as Bandicut, but it is not affiliated with, authorized by, or endorsed by Bandicut/Bandicam. No proprietary Bandicut program or assets are included in the repository or release.
