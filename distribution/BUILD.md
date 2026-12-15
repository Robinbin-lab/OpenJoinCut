# 构建与发行

## 开发构建

需要 macOS、Xcode Command Line Tools、稳定版 Rust、Node.js 20+、ripgrep、Python 3，以及 FFmpeg 和 mpv 开发库。
当前发行工具链为 arm64 macOS 27；本次依赖版本见应用内 `Resources/dependencies.json`。

```sh
brew install ffmpeg mpv cmake pkg-config node ripgrep
bash script/build_and_run.sh
bash script/test_macos.sh
bash script/validate_macos.sh
```

运行 `source script/env.sh` 可以使用仓库内已安装的 Rust 工具链，否则使用系统工具链。
可通过 `FFMPEG_PREFIX`、`MPV_PREFIX` 指定开发库位置。
`OPENJOINCUT_CONFIG_DIR` 允许为测试指定独立的绝对配置目录。

媒体回归测试使用合成素材，默认写入项目下的 `artifacts/macos-tests/media`。请使用 APFS 工作目录，也可用 `OPENJOINCUT_TEST_DIR` 指定独立的 APFS 测试目录。

## 独立发行包

版本、构建号和支持范围统一来自根目录 `release.json`。先按下方步骤备齐依赖源码和 Rust vendor，再运行 `bash script/release_macos.sh` 可串行完成测试、隔离 UI 验收、生产构建、打包、包内容比对与源码归档。该脚本不发布 GitHub，也不使用 Apple 付费凭据。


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
`package_macos.sh` 每次使用新的生成目录，并拒绝包含 QA RPC 的构建；DMG 只读挂载、ZIP 解包后均与生产应用逐文件比对。公开源码导出也重建受管理目录，避免残留已经移除的文件；已有 Git 工作区不干净时会停止。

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

## Local CLI / 本机控制接口

The App must already be running. Enable 本机 Agent 控制 in Settings. The optional client is inside `OpenJoinCut.app/Contents/MacOS/openjoincut-cli`; no global command is installed. It controls independent/batch transcoding only.

```json
{"inputs":[{"path":"/absolute/path/input.mp4"}],"settings":{"preset":"balanced-hevc","codec":"hevc","hw":"auto","folder":"/absolute/path/output","skip_unsupported":false},"replace_workspace":false}
```

```sh
CLI="/Applications/OpenJoinCut.app/Contents/MacOS/openjoincut-cli"
"$CLI" check --file task.json
"$CLI" submit --file task.json --request-id my-stable-request-001
"$CLI" status --task TASK_ID
"$CLI" stop --task TASK_ID
"$CLI" continue --task TASK_ID
"$CLI" retry --task TASK_ID --indices 0
"$CLI" retry-save --task TASK_ID --indices 0
```

`check` does not write to media/output directories or test an encoder. Success means a metadata-only plan, not guaranteed runtime success. A successful submit/status response does not certify task success; inspect `state`, `result_code` and every `jobs[].status/error/warnings`. Explicit unsupported preflight skips use `skipped` with `stage: preflight_unsupported`; they are not completed media. `continue_on_error` governs runtime per-file failures, not preflight acceptance. `skip_unsupported` never skips operational errors. `source_damaged`, `output_invalid` and `review_required` outputs are withheld and cannot be promoted with save-only retry. All-unsupported plans return `PLAN_FAILED` without a task. Paths are explicit; no chooser is opened. Same request ID with identical parameters is idempotent. Use `--config-dir /absolute/isolated/config` only for a matching explicitly isolated App instance. No remote port or automatic App launch is provided.

Since 0.3.1, ordinary direct output has no filesystem-name whitelist. Permissions, free space and actual exclusive-save capabilities still apply. Development tests remain APFS-only; SSD staging retains its previous restrictions. Live NTFS writes were not retested for this revision.

### Batch concurrency

Set `settings.parallel_jobs` to an integer from 1 to 4 in a CLI job file. Omitting the field keeps sequential execution. The setting caps concurrent files in one batch and applies the batch’s existing encoding settings to each file.
