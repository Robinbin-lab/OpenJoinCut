# OpenJoinCut

<img src="openjoincut/app/src-tauri/icons/icon.png" alt="OpenJoinCut icon" width="128">

本地视频截取、分割和拼接工具。使用 Rust、Tauri、FFmpeg 和 libmpv，支持中文界面。
An independent desktop video cutter and joiner. Media stays on your computer.

**当前发行：0.2.0 Beta 1 · macOS 27.0+ · Apple Silicon (arm64)。**
这是采用本地 ad-hoc 签名的未公证测试版，没有 Apple Developer ID 签名。
Intel Mac、macOS 26 及更早版本尚无本次发行包。Windows 代码尚未作为本次发布版本验证。

[下载测试版](https://github.com/Robinbin-lab/OpenJoinCut/releases/tag/v0.2.0-beta.1)
· [安装说明](docs/INSTALL.md) · [构建说明](docs/BUILD.md)
·  · [发行说明](docs/RELEASE_NOTES.md)

## 功能

- 编辑：默认截取，可切换按数量或时长分割；区间标记、多片段、撤销与重做。
- 拼接：拖动素材调整顺序；同规格直接拼接、混合处理或统一编码。
- 预览：libmpv 原生画面、定位、逐帧、轨道选择、音量与截图。
- 导出：高速、编码和智能模式；智能模式显示实际策略；进度和结果在原弹窗内展示。
- 画面：旋转、翻转、尺寸、帧率与速度设置；支持 VideoToolbox 编码。
- H.264 检测：针对已覆盖的 B 帧显示顺序与时间戳异常检测，支持时可无损修复；
  无法无损修复时明确提示编码。此检测不代表对所有编码格式或损坏文件的诊断。
- 工程：保存素材顺序、截取区间、画面调整和导出设置；相对路径恢复、缺失素材重新定位、
  最近工程和会话恢复。兼容原 OpenBandicut `.obcut` 工程。
- UI：可拖动左右区域比例、设置窗口与主菜单、键盘快捷键。

高速模式以关键帧和源文件时间戳为约束；需要严格边界时使用编码模式。
测试版不包含云上传、账户或付费注册功能。

## 开发

源代码位于 `openjoincut/`，媒体引擎在 `engine-rs/`，界面和原生宿主在 `app/`。
构建与测试脚本位于 `script/`。先阅读 [构建说明](docs/BUILD.md)。

## 许可证

项目自身源代码采用 [MIT](LICENSE)。随包分发的应用链接 GPL 组件，组合二进制按
[GPL-3.0-or-later](COPYING.GPL-3.0) 分发。第三方声明见
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。同一 Release 提供对应依赖源码包。

OpenJoinCut 是独立项目，与 Bandicut/Bandicam 无隶属关系。
