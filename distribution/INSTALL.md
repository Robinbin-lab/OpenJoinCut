# 安装 OpenJoinCut Mac 版

## 系统要求

- Apple Silicon Mac（M 系列），macOS 27.0 或更新版本。
- 不需要安装 Homebrew、FFmpeg、mpv、Rust 或开发工具。
- 本次构建没有验证 Intel Mac，也不支持低于 macOS 27 的系统。

## 安装

1. 从本项目 GitHub Release 下载 `OpenJoinCut-0.3.0-macos-arm64.dmg`。
2. 可使用 `shasum -a 256 文件名` 与同一 Release 的 `SHA256SUMS.txt` 核对完整性。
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

## 已知限制

当前 Mac 版仅允许 APFS 输出；NTFS 和其他文件系统输出被安全阻断，SSD 中转尚未验收。
通用成品全片解码不是正常产品流程；基础检查通过不代表已发现全部潜在码流或画质缺陷。

本次是在 macOS 27.2 上完成测试，并通过禁止 Homebrew 读取的运行隔离验证；
尚未在另一台全新 Mac 上验证。精确高速剪切、其他编码异常修复和跨平台发行仍有支持边界。
发现问题时，请提供操作步骤、脱敏后的编码参数及日志，避免上传私人视频或完整个人路径。
