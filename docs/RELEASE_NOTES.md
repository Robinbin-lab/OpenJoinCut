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
