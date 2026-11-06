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
