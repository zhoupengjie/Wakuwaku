# GPUI 灵动岛回放

她在主屏顶部循环显示仓库里的 [Codex 会话样本](../../test/fixtures/replay/codex.json)。每步停留约 2.3 秒，状态计算沿用录制时间。鼠标移入展开，移出收起。展开后可以固定、暂停、继续、单步或关闭。单步会暂停自动回放。

这是独立的 Cargo 工作区，有自己的锁文件。只读内置样本，复用 `waku-agents`、`waku-runtime` 和 `waku-desktop`，不会启动接收服务、安装钩子、发送审批、读写用户配置或接管任务栏。正式应用仍使用原来的构建和发布流程。

## Windows x64

使用 PowerShell 7、MSVC、Windows SDK 和 Rust MSVC 工具链。以下命令从仓库根目录执行。验证使用 Rust 1.101.0，GPUI 和 gpui_platform 都固定为 0.3.0。

```powershell
pwsh -NoProfile -File tools/gpui-island/build-windows.ps1
```

脚本静态链接 MSVC 运行库，打印 SHA-256 和文件位置。默认输出在 `tools/gpui-island/target/x86_64-pc-windows-msvc/release/`，设置 `CARGO_TARGET_DIR` 可以更换目标目录。运行文件是 `waku-gpui-island.exe`，无需 WebView2。

窗口以圆角区域限制鼠标命中，不激活前台。全屏避让复用 `waku-shell` 的监视逻辑。用隔离的 Windows 桌面验证边缘点击、焦点、全屏窗口关闭或最小化后的恢复，退出时检查进程已结束且原生任务栏正常。避免和正式版同时占用主屏顶部。

## macOS

在安装了 Xcode、Metal 工具链和 Rust 的 Mac 上，从仓库根目录构建。

```sh
cargo build --manifest-path tools/gpui-island/Cargo.toml --locked --release
```

AppKit 版本使用主屏的可见区域，在圆角外忽略鼠标事件。尚未实现 macOS 全屏切换策略，也未在 Mac 上验证运行效果。这里不生成签名的应用包。

## 回放核对

在隔离的测试环境中运行 `cargo test --manifest-path tools/gpui-island/Cargo.toml --locked`。测试按仓库的预期输出核对两轮回放、暂停和恢复、圆角命中。Windows 另测不同缩放比例下区域的尺寸与居中。它们不覆盖正式桌面应用的任务栏和真实游戏。
