# OpenJoinCut 0.3.8 · Build 30

## 截取操作更直接，改善 Finder 快速查看兼容性

- **截取一段**　拖动时间轴两端，或用 `[` 和 `]` 设置入点和出点，点击「导出选区」。截取区只保留一组播放控件。
- **截取多段**　每选好一段，点击预览区下方的「＋ 加入片段」。左侧列表显示已选片段，选完后一起导出。
- **智能拼接**　修复部分 H.265 成片在 Finder 中无法预览或跨过接缝后无法播放的问题。兼容的视频仍优先直接复制。混合 H.265 与 H.264 等素材时，如果需要统一编码以兼容快速查看，应用会先说明原因，点击「继续导出」后再处理。重新编码会增加耗时，也可能影响画质。
- **保存前检查**　将多段视频拼接为 H.265 的 MP4 或 MOV 时，应用会调用 macOS 解码器抽查开头、各接缝两侧和结尾。检查失败会保留暂存文件并提示原因。

旧成片不会自动更新。遇到上述预览问题，请用原片重新智能拼接。

适用于 Apple Silicon Mac，macOS 27.0 或更高版本。DMG 和 ZIP 内含相同的应用，任选其一。应用使用本地签名，未经 Apple 公证。详见[安装指南](https://github.com/Robinbin-lab/OpenJoinCut/blob/v0.3.8/docs/INSTALL.md)。

## Simpler trimming and better Finder Quick Look compatibility

- **One range** — Drag the handles or use `[` and `]` to set the in and out points, then click **Export Selection (导出选区)**. The trim view now has a single set of playback controls.
- **Multiple ranges** — Click **Add Clip (＋ 加入片段)** below the preview for each range. Review the list on the left, then export the selected clips together.
- **Smart Join** — Fixed an issue that prevented Finder from previewing some HEVC exports or playing past a join. Compatible video still copies without recompression. When mixed formats such as HEVC and H.264 require a full re-encode for Quick Look, review the explanation and choose **Continue Export (继续导出)**. Re-encoding takes longer and can affect picture quality.
- **Before saving** — For multi-clip HEVC exports to MP4 or MOV, OpenJoinCut uses the macOS decoder to sample the beginning, both sides of each join and the end. If a check fails, the app keeps the temporary file and reports the problem.

To fix an affected export, run Smart Join again with the original clips. Existing files stay unchanged.

Requires Apple Silicon and macOS 27.0 or later. The DMG and ZIP contain the same app. It is ad-hoc signed and has not been notarized by Apple. See the [installation guide](https://github.com/Robinbin-lab/OpenJoinCut/blob/v0.3.8/docs/INSTALL.md).

# OpenJoinCut 0.3.7 · Build 29

## 批量转码支持暂停和继续

- 在进度窗口点击「暂停」，同时暂停当前批次的 1～4 路转码。点击「继续」从原进度恢复。暂停期间不启动新文件，用时也暂停累计。
- 正在保存的文件会先保存完毕。暂停时请保持应用运行。若选择「停止任务」，已完成的文件会保留，中断的文件下次从头转码。
- Agent 和脚本可使用 `pause --task <ID>`、`resume --task <ID>`。查询 `status --task <ID>` 时，`pausing` 表示正在暂停，`paused` 表示已暂停，两者都属于未结束状态。

适用于 Apple Silicon Mac，macOS 27.0 或更高版本。下载 DMG 或 ZIP 之一。应用使用本地签名，未经 Apple 公证。详见[安装指南](https://github.com/Robinbin-lab/OpenJoinCut/blob/main/docs/INSTALL.md)。

## Pause and resume batch conversion

- Pause all active conversions in a batch (1–4 at a time) and resume from the same position. Elapsed time and queued files wait while paused.
- Saves already in progress finish first. Keep the app open while paused. Stopping a batch keeps completed files and restarts interrupted files from the beginning when continued.
- Use `pause --task <ID>` and `resume --task <ID>` from the CLI. When polling `status --task <ID>`, treat both `pausing` and `paused` as nonterminal states.

Requires Apple Silicon and macOS 27.0 or later. Choose the DMG or ZIP. The app is ad-hoc signed and has not been notarized by Apple. See the [installation guide](https://github.com/Robinbin-lab/OpenJoinCut/blob/main/docs/INSTALL.md).

# OpenJoinCut 0.3.6 · Build 28

- **批量转码**　修复保留 16 条未完成或异常记录后无法提交新任务的问题。旧记录继续保留，新任务分别保存进度。重启后可按原任务编号继续。
- **片头时间轴**　修复部分 H.264 视频片头参考帧与显示时间错配的问题。自动修复只调整可以确认顺序的时间戳。此前受影响的成片需要从原片重新转码。
- **异常提示**　检测到 H.264 参考帧异常时，保留成片供检查，并在详情中标明解码阶段。
- **Agent / CLI**　大型任务列表可返回摘要。若 `summary_only` 为 `true`，用 `status --task <ID>` 查看单项详情。

适用于 Apple Silicon Mac，macOS 27.0 或更高版本。下载 DMG 或 ZIP 之一。应用使用本地签名，未经 Apple 公证。详见[安装指南](https://github.com/Robinbin-lab/OpenJoinCut/blob/main/docs/INSTALL.md)。

## English

- **Batch conversion** now accepts new jobs even when 16 or more previous tasks need attention. Existing records are preserved. Each new task saves its own progress and can be resumed by ID after a restart.
- **Playback timing** now corrects a misplaced reference frame timestamp at the start of certain H.264 videos when the picture order can be confirmed. Re-encode affected exports from the original files.
- **Diagnostics** flag H.264 reference frame issues and retain the output for review. Details identify the decoding stage.
- **Agent / CLI** may return a compact index for large histories. When `summary_only` is `true`, use `status --task <ID>` for details.

Requires Apple Silicon and macOS 27.0 or later. Choose the DMG or ZIP. The app is ad-hoc signed and has not been notarized by Apple. See the [installation guide](https://github.com/Robinbin-lab/OpenJoinCut/blob/main/docs/INSTALL.md).

# OpenJoinCut 0.3.5 · Build 27

- **软件转码**　新增 H.265 预设，采用 x265 medium、CRF 20。也可以自定义编码参数。
- **位深和亮度范围**　单文件和批量转码可将 10 位 SDR 4:2:0 素材保留为 10 位 H.265，并正确处理全范围亮度。10 位全范围请选择 x265 软件编码。硬件支持取决于设备。暂不支持 HDR 转码。
- **播放流畅度**　修复部分视频在软件转码后出现重复显示时间戳的问题。保持原速和原始帧率时，编码沿用输入时间基。检测到异常时会保留暂存文件并提示检查。已有成片如受影响，请从原片重新转码。
- **Finder 快速查看**　兼容的 H.265 素材均使用 hvc1 标记时，直接拼接到 MP4 或 MOV 会保留该标记。

**安装**　适用于 Apple Silicon Mac，macOS 27.0 或更高版本。下载 DMG 或 ZIP 之一。应用使用本地签名，未经 Apple 公证。首次打开请参阅[安装指南](https://github.com/Robinbin-lab/OpenJoinCut/blob/main/docs/INSTALL.md)。

## English

- **Software encoding.** Use the new x265 medium preset at CRF 20 for H.265 output, or choose custom settings.
- **Bit depth and range.** Single and batch conversion can preserve 10-bit SDR 4:2:0 in HEVC and retain full-range levels. Use software x265 for full-range 10-bit input. Hardware support varies. HDR transcoding is unsupported.
- **Playback.** Software encoding preserves the input time base at original speed and frame rate to prevent duplicate presentation timestamps on mixed-cadence footage. Detected timing problems flag the output for review. Re-encode affected older exports from their originals.
- **Finder Quick Look.** Direct joins of compatible hvc1 clips to MP4 or MOV preserve the hvc1 tag.

**Installation.** Apple Silicon, macOS 27.0 or later. Choose the DMG or ZIP. The app is ad-hoc signed and has not been notarized by Apple. See the [installation guide](https://github.com/Robinbin-lab/OpenJoinCut/blob/main/docs/INSTALL.md). The corresponding-sources archive includes dependency sources. SHA-256 checksums cover all three downloads.

# OpenJoinCut 0.3.2 · Build24

- **批量转码**的进度和结果页只保留一个滚动条。打开「输出与任务 → 同时处理」可选择 2、3 或 4 路，默认逐个处理。
- **合并失败**时，明确的音轨兼容问题可从结果页点击「仅转码音频并重试」。沿用原任务的素材、音轨和输出位置，视频保持原样。若输出文件名已被占用，可返回设置改名。
- 同步合入已验收的章节封装修复，以及 CLI 在前序任务完成后的工作区接管修复。

- **Batch transcoding** uses a single scrollbar for progress and results. In **Output and Tasks**, choose to process 2, 3, or 4 files at once. Sequential processing is the default.
- When a **join** fails for an eligible audio compatibility issue, select **Retry with audio transcoding** on the results screen. The retry uses the original inputs, audio selections, and output location, and copies the video stream. Choose a different output name if the original destination is occupied.
- Includes fixes for chapter handling and CLI submission after a previous task has finished.

# OpenJoinCut 0.3.1 · Build23 修订版

- 移除误带入正式版的普通输出 APFS 白名单，恢复 NTFS 等文件系统的正常直接输出入口；仍检查目录权限、空间、同名保护和实际保存错误。
- 保留显式有限清理、输出所有权、异常成片保留和仅重试保存；未恢复隐式递归删除。
- SSD 中转未验收，保留非 APFS 工作、回传和清理限制；CLI 中转仍冻结。
- 本轮仅用 APFS 合成短片回归，NTFS 实盘写入未复测，不宣称驱动风险已修复。Mac 包仍为 ad-hoc 签名，未公证。

- Remove the accidental APFS-only restriction from ordinary direct output, including NTFS. Permission, space, collision and actual save errors remain enforced.
- Preserve explicit bounded cleanup, ownership checks, retained outputs and save-only retry; no implicit recursive deletion.
- SSD staging remains unaccepted: non-APFS staging/return/cleanup restrictions and CLI staging freeze remain.
- Regression uses synthetic APFS media only; live NTFS writes and driver safety are not newly certified. Ad-hoc signed, not notarized.

# OpenJoinCut 0.3.0 · Build23

- 增加可选的批量预检不支持文件跳过；默认关闭，GUI 记住选择，工程与 CLI JSON 使用 `skip_unsupported`。
- GUI/CLI 使用共同规划边界；所有输入不支持时不创建空任务。读取、权限、空间、参数和文件系统错误不跳过。
- 保留运行中源损坏隔离、保存失败保留成片与仅重试保存、任务停止/继续和重复请求保护。
- 正式应用与 CLI 使用相同的 OpenJoinCut 配置目录；旧工程兼容。
- 合并已验证的安全清理、轻量输出检查、诊断和章节时钟修复。正常流程不执行通用成品全片严格解码。
- 重要限制：Mac 只允许 APFS 输出；NTFS 和其他文件系统输出安全阻断。SSD 中转未验收，不作为可用能力承诺。Apple Silicon、macOS 27.0+；ad-hoc 签名，未公证；Windows 未实测。

- Optional preflight skipping for explicitly unsupported inputs; default off. GUI remembers the choice; projects and CLI use `skip_unsupported`.
- Shared GUI/CLI planning; no empty all-unsupported tasks. Operational and global errors remain fatal to submission.
- Runtime source-damage isolation, retained completed outputs, save-only retry, cancellation/resume and idempotency are preserved.
- Production app and CLI share the OpenJoinCut configuration directory; older projects remain readable.
- Includes safe scratch cleanup, lightweight output checks, retained diagnostics and chapter-clock fixes. No generic full-file decode in normal tasks.
- Limitations: APFS-only Mac output; other filesystems are blocked. SSD staging is not accepted. Apple Silicon/macOS 27.0+, ad-hoc signed, not notarized; Windows untested.

# OpenJoinCut 0.2.9

- 修复 macOS 批量转码输出到 NTFS 时，编码完成后保存失败的问题；保持同名文件不覆盖保护。
- 开始前检查全部输出目录的实际保存能力；不支持独占重命名时使用兼容保存方式。
- 最后保存失败时保留已完成编码的成片，提供“仅重试保存”，无需再次转码。工程格式 v8 保存恢复该状态，并兼容旧工程。

- Fix completed batch transcodes failing to save on NTFS volumes on macOS, while preserving existing files.
- Check each output directory before encoding and use a compatible exclusive save method when needed.
- Retain completed media after save failures and retry saving without re-encoding. Project format v8 restores this state and reads older projects.

# OpenJoinCut 0.2.5 · Mac

## 0.2.8 — 本机 Mac 更新 / Local Mac update

- 批量转码弹窗常用区域新增明确的“输出位置”选择：各文件各自的原目录，或自定义输出文件夹。
- 自定义目录下所有视频仍分别输出；选择器取消时保留原设置，目录选择随工程保存恢复。
- 原片保留，统一目录中的同名输出继续自动编号或按所选规则跳过。

Batch transcoding now exposes a common Output Location control: each source folder or one custom output folder. Files remain separate, cancelling the folder picker preserves the previous destination, and projects restore the chosen folder. Existing source-protection and filename-collision rules continue to apply.


## 0.2.7 — 本机 Mac 更新 / Local Mac update

- 批量转码接入已有的 H.264 B 帧时间戳检测与无损兼容修复，先恢复已覆盖的画面顺序，再按所选方案转码。
- 检测位于视频页“高级视频选项”之后，发现异常默认启用；手动关闭会随工程保存。正常 B 帧不会被当作错误。
- 超出安全修复范围的文件单独报错，遵循队列的继续／停止设置；结果页说明是否实际执行修复。
- 工程格式 v7 记录修复选择和结果，兼容读取 v1–v6，并保留旧批量工程的已完成状态。
- 拼接改为多段汇入图标，批量转码改为叠层图标。

Batch transcoding now detects covered H.264 timestamp anomalies and performs the existing lossless repair before the selected encode. The option appears after Advanced Video Options, defaults on for detected anomalies, and preserves an explicit opt-out in projects. Unsafe cases fail per file according to queue policy. Project v7 reads v1–v6 and retains completed legacy queue items. Join and batch-transcode navigation now use distinct merge and stacked-layer icons.


## 0.2.6 — 本机 Mac 更新 / Local Mac update

- 新增独立转码入口：单文件或批量分别输出，保持原片。
- 视频、音频、输出与任务三页设置，支持 H.265 硬件均衡、H.264、自定义参数及用户预设。
- 顺序队列、逐文件进度、取消、继续未完成项、失败重试与重名保护。
- 工程格式 v6 保存转码设置、素材音轨和任务状态，兼容读取 v1–v5；中断项从该文件开头重试，已完成项不自动重跑。
- 批量视频输出目前支持 8 位 SDR；HDR / 高位深素材明确报告，不静默降级。

Independent single/batch transcodes now have a dedicated workspace, video/audio/output settings, reusable presets, a sequential queue, cancellation, retry and collision protection. Project v6 preserves settings, selected source audio and queue states while reading v1–v5. Interrupted files restart from the beginning; completed files are not automatically repeated. Batch video output currently supports 8-bit SDR; HDR/high-bit-depth inputs are reported instead of silently converted.


- 精简导出弹窗：编码方案仅在编码模式显示，输出基准、质量与音轨收进“更多设置”。
- 编码模式默认 H.264，新增主动选择的“均衡 · H.265 硬件”，支持已验证的 Apple VideoToolbox 8 位 SDR 路径；不静默降级 CPU，也不影响高速／智能的无损优先。
- 智能模式默认跟随首视频，可另选素材或自定义规格；保留匹配的视频，不再按多数规格或素材数量占比整批重编码。
- 普通合并命名保持不变；主动单视频转 HEVC 使用 `name_H265_YYYYMMDD_HHMM`，HEVC 编码合并使用 `name_H265merge_YYYYMMDD_HHMM`。
- 工程 v5 保存方案和输出基准，兼容读取 v1–v4；支持恢复窗口位置和大小。
- 延续并扩展 H.264 时间戳兼容处理：覆盖已验证的片头边界和 AAC 包时长情况，保留音频原始时间关系；需要编码时遵循所选兼容策略。
- 修复混合分段的进度输出；H.265 单视频转换在兼容条件下保留所选 AAC 音轨。

- Simpler export dialog with encoding profiles shown only in Encoding mode; advanced controls and the output baseline stay under More settings.
- H.264 remains the encoding default. Explicitly choose Balanced H.265 hardware for the verified Apple VideoToolbox 8-bit SDR path; no silent CPU fallback and no forced HEVC conversion in High-speed or Smart mode.
- Smart mode follows the first clip by default, supports another baseline/custom settings, and preserves compatible video rather than using majority format or clip-count thresholds.
- Separate automatic names for regular joins, single-file H.265 conversions, and H.265 encoding joins; date stamps use minute precision.
- Project v5 saves profiles and baselines, reads v1–v4, and the app restores window position/size.
- Expanded covered H.264 head-boundary and AAC timing compatibility; original audio timing is prioritized and encoding follows the selected policy.
- Restored per-segment progress reporting and compatible AAC copying for single-file HEVC conversion.

**Validation / 验证：** 189 Rust tests and 62 Mac UI checks passed, with real mouse verification and full decoding of balanced outputs. Detailed development records and test media are not included.

**Apple Silicon / macOS 27.0+. Ad-hoc signed, not Developer ID signed or notarized. No separate clean-Mac validation.** See [installation notes](INSTALL.md).

---

# OpenJoinCut 0.2.0

- 修复 B 帧处理在中途连续短 AAC 包处误报 audio clock changed 的问题。导出前验证整条音轨，保留短包实际时长、压缩数据与音频选择；真实不连续、累计漂移和超出范围的时钟仍会停止。
- 检测文案明确“可尝试”，避免将抽检结果当成全片修复保证。
- 统一版本和构建号；使用新的构建、打包与源码生成目录。生产包检查拒绝 QA RPC，验证依赖、最低系统、许可证、ZIP/DMG 内容与签名完整性。

- Fixed B-frame repair rejecting a continuous, shortened interior AAC packet. Preflight validates the complete audio clock and retains compressed packets and selected audio. True discontinuities and excessive clock differences remain errors.
- Clarified sampled detection versus whole-file validation. Centralized release metadata; fresh staging and production/QA checks; ZIP/DMG contents verified against the validated app.

**Apple Silicon / macOS 27.0+. Ad-hoc signed, not notarized. No cross-machine Mac validation.**

---

# OpenJoinCut 0.2.0 Beta 4

- 音轨选择实际用于预览和所有导出路径，包括 B 帧修复；每个素材可选一条音轨或不导出音频。工程 v3 保存选择，兼容读取 v1/v2。
- 修复混合拼接中首段静音导致后续声音丢失的问题；全部静音时不生成音频流。
- 支持逐素材旋转、翻转，同一源文件重复添加后独立设置，支持撤销与工程恢复。
- 时间轴增加选区拖柄、逐帧键盘微调和 1–32 倍缩放。
- 可选精确高速截取：已验证范围为 H.264 Baseline、固定帧率、无 B 帧；只编码边界 GOP 和所选音轨，复制中间完整 GOP。超出范围或验证失败会明确提示并回退到完整编码。
- 工程保存等待定位结束；构建脚本要求正常退出应用后再替换，避免强制结束未保存工程。

- Audio selections now control preview and all export routes, including timestamp repair. Each material can choose one track or omit audio. Project v3 saves those choices and reads v1/v2 projects.
- Fixed missing audio after a leading muted clip in hybrid joins. Fully muted exports contain no audio stream.
- Per-material rotation/flips, duplicate-source choices, undo and recovery.
- Timeline range handles, frame-step keyboard adjustment and 1–32× zoom.
- Optional precise smart cutting for verified Baseline H.264/CFR/no-B-frame inputs. Boundary GOPs and selected audio are encoded; complete interior GOPs are copied. Unsupported or failed validation falls back to full encoding and is reported explicitly.
- Project saving waits for pending seeks; build scripts require a normal app exit before replacing the bundle.

**Installation:** Apple Silicon / macOS 27.0+. Ad-hoc signed, not notarized.
See [installation](INSTALL.md).

---

# OpenJoinCut 0.2.0 Beta 3

- 检测到支持修复的 B 帧异常后默认勾选修复；可手动取消，输出设置刷新、重开弹窗及工程保存恢复保留用户选择。正常或超出支持范围的素材不会自动启用修复。

- 修复 H.264 异常素材搭配 HE-AAC / HE-AAC v2 音轨时被错误判定为无法修复的问题。按实际音频帧长度重建时钟，保留压缩数据；未知帧长度和不连续音频时钟会安全停止。
- 修正清空素材、单个素材垃圾桶和删除预设的确认流程。确认前不修改列表；取消或 Esc 保留内容；移除素材可撤销，原始媒体文件不删除。
- 默认输出目录显示“源文件夹”，悬停可查看完整目录；自定义目录仍正常显示。
- 中英文 README 增加主界面、合并弹窗和真实导出进度截图，只使用生成的演示素材。
- 修正本地 debug 构建没有启用内置页面协议而出现空白窗口的问题。

**Installation:** Apple Silicon / macOS 27.0+. Ad-hoc signed, not notarized.

This release fixes lossless H.264 timestamp repair for HE-AAC and HE-AAC v2 audio,
waits for confirmation before removing media or presets, preserves original source
files, and adds actual app screenshots to the Chinese and English READMEs.
Repair remains limited to the documented H.264 anomaly; it is not a general decoder repair tool.

---

# OpenJoinCut 0.2.0 Beta 2

- 修正 Mac 应用图标：紫红渐变背景满幅显示，去掉旧图标的透明外边距，避免系统添加灰色外围容器。
- 提供完整中文 README 与 English README，覆盖产品定位、功能、三种导出模式、B 帧检测边界、工程恢复、安装、开发与许可证。
- 更新本机应用与 GitHub 简介；保持 Apple Silicon、macOS 27.0+ 的未公证测试版定位。
- 本次不修改媒体处理逻辑。完成构建、签名完整性、Finder 实际显示和发行包校验。

**Installation:** Apple Silicon / macOS 27.0+. Ad-hoc signed and not notarized.
This update fixes the app icon padding and adds complete Chinese/English project documentation.
See [English README](../README.en.md) or [安装说明](INSTALL.md).

---

# OpenJoinCut 0.2.0 Beta 1

首个以 OpenJoinCut 名称发布的 Mac 测试版。

- 更换产品名称、应用标识和图标；保留旧工程与设置迁移兼容性。
- 整合截取、分割、拼接、画面调整、B 帧检测与可选修复。
- 提供工程保存、恢复、缺失素材重新定位、撤销/重做和最近工程。
- 保留可拖动分栏、素材拖动排序、完整设置与主菜单、同弹窗导出进度。
- 随包携带 FFmpeg、libmpv 和完整原生依赖，无需用户安装 Homebrew。
- 附第三方许可证、对应源码和下载校验和。

**安装限制：Apple Silicon、macOS 27.0+；ad-hoc 签名，未公证。**
首次打开可能被系统拦截，请按 [安装说明](INSTALL.md) 操作。
尚未在 Intel Mac、旧版 macOS 或另一台全新 Mac 上验证。
