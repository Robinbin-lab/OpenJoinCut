# OpenJoinCut 0.2.5 · Mac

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
