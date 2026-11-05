# 构建与发行

## 开发构建

需要 macOS、Xcode Command Line Tools、稳定版 Rust、Python 3，以及 FFmpeg 和 mpv 开发库。
当前发行工具链为 arm64 macOS 27；本次依赖版本见应用内 `Resources/dependencies.json`。

```sh
brew install ffmpeg mpv cmake pkg-config
bash script/build_and_run.sh
bash script/test_macos.sh
bash script/validate_macos.sh
```

运行 `source script/env.sh` 可以使用仓库内已安装的 Rust 工具链，否则使用系统工具链。
可通过 `FFMPEG_PREFIX`、`MPV_PREFIX` 指定开发库位置。
`OPENJOINCUT_CONFIG_DIR` 允许为测试指定独立的绝对配置目录。

## 独立发行包

```sh
source script/release_env.sh
python3 script/collect_distribution_sources.py
python3 script/collect_rust_notices.py
cargo vendor --locked --manifest-path openjoincut/Cargo.toml release/rust-vendor
bash script/rebuild_compat_deps.sh
OB_QA=1 OJC_DISTRIBUTION_QA=1 bash script/validate_macos.sh
bash script/build_and_run.sh --build-only
python3 script/bundle_macos.py dist/OpenJoinCut.app --overrides release/overrides
bash script/sign_macos.sh dist/OpenJoinCut.app
bash script/package_macos.sh
python3 script/archive_sources.py
```

`release_env.sh` 启用优化编译、生产资源协议以及编译路径重映射。
发布前的最后一次构建不设置 `OB_QA=1`，因此不会包含测试 RPC 或自动操作脚本。
`bundle_macos.py` 递归复制依赖，重写 Mach-O 加载路径并验证私人编译路径没有残留。
`sign_macos.sh` 仅执行 ad-hoc 签名，不提供 Developer ID 身份，也不执行公证。

源码包包含第三方上游源文件、校验和、Homebrew 配方和补丁，及固定 Cargo.lock 的 Rust 源码。
对应源码包内的 `cargo-vendor-config.toml` 可作为 `.cargo/config.toml` 使用，
将其中目录改为解压后的 `rust-vendor` 相对路径后，可以离线解析 Rust 依赖。
开发机仍需 macOS SDK、编译器和原生依赖开发文件；源码包不包含 Apple SDK。

当前 Homebrew 库中 libarchive 与 SVT-AV1 的瓶装版本要求 macOS 27.2，
`rebuild_compat_deps.sh` 使用相同上游源码重新编译为 27.0。其他本次打包库的最低版本为 27.0。
换用另一套依赖时，必须重新检查实际最低系统版本，不能只修改应用 Info.plist。

## 验证原则

`test_macos.sh` 运行 Rust 单元测试和真实媒体集成测试；跳过媒体测试会被视为未完成。
`validate_macos.sh` 在真实 WKWebView 中运行界面与导出测试，并解码校验成片。
设置 `OJC_DISTRIBUTION_QA=1` 后，在禁止读取 `/opt/homebrew` 和 `/usr/local` 的进程内验证随包库。
公开验证摘要不含本机路径或私人媒体；原始测试报告应留在本机。
