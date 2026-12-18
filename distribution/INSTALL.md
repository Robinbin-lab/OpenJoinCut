# 安装 OpenJoinCut Mac 版

## 系统要求

- Apple Silicon Mac（M 系列），macOS 27.0 或更新版本。
- 不需要安装 Homebrew、FFmpeg、mpv、Rust 或开发工具。
- 本次构建没有验证 Intel Mac，也不支持低于 macOS 27 的系统。

## 安装

1. 从本项目 GitHub Release 下载 `OpenJoinCut-0.3.6-macos-arm64.dmg`。
2. 可使用 `shasum -a 256 文件名` 与同一 Release 的 `OpenJoinCut-0.3.6-SHA256SUMS.txt` 核对完整性。
   校验和用于核对下载完整性，不能替代 Apple 开发者身份签名。
3. 打开 DMG，把 `OpenJoinCut.app` 拖入 Applications。
   也可下载 ZIP，解压后把应用移入 Applications。
4. 首次启动可能被 macOS 拦截：此发行版仅做 ad-hoc 签名，**未做 Apple 公证**。
   确认下载来自本项目后，在“系统设置 → 隐私与安全性”找到此次拦截，选择“仍要打开”，
   再按系统提示确认。不同系统版本的提示文字可能略有差异。
5. 如受组织设备策略限制而没有允许打开的选项，需要管理员许可或等待正式签名版。

不需要关闭全局 Gatekeeper，也不需要运行递归移除隔离属性的命令。

## 升级与数据

既有 OpenJoinCut 配置和工程继续使用；升级前请保留应用与配置备份。原素材不会被复制或删除。
新设置保存在当前用户的 `~/Library/Application Support/OpenJoinCut` 中。
旧 `.obcut` 工程仍可打开；工程文件引用素材，不会把视频嵌入工程。

卸载时删除应用即可。若需保留设置和最近工程，不要删除上述用户数据目录。

## 保存位置与兼容性

导出到外置磁盘前，请确认目标目录可写且空间充足。NTFS 写入取决于系统驱动和挂载权限。此版本在 APFS 上验证。

测试环境为 Apple Silicon 设备和 macOS 27.2。反馈问题时，请附上操作步骤和脱敏后的媒体参数。

## Installation on Mac

1. On an Apple Silicon Mac running macOS 27.0 or later, download the DMG or ZIP from the [latest release](https://github.com/Robinbin-lab/OpenJoinCut/releases/latest). Compare its SHA-256 digest with the published checksums.
2. Open the DMG or extract the ZIP. Drag OpenJoinCut into Applications. FFmpeg and mpv are included.
3. The app is ad-hoc signed and not notarized. If macOS blocks it, verify the source and checksum before choosing Open Anyway in System Settings → Privacy & Security.

The interface is in Simplified Chinese. Project files reference the original videos. Keep the media with your project when moving it to another computer.
