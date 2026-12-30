# ADR-128：#223 M3 收尾——Windows 上 TUI 也监听 Ctrl-C

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223；ADR-127（进程树终止）

## 1. 背景

`crates/cli/src/tui_signal.rs` 的 `install()` 在非 Unix 上是**返回 `false` 的桩**
（注释：「本模块只处理 UNIX 信号，非 Unix 不装信号线程」）。后果：

TUI 的 socket 清理与注册条目注销都挂在 `Drop` 上——进程被信号终止时 `Drop` 不运行
⇒ `tui-<pid>.sock` 与 `sessions/active/<id>.json` **永久残留**。Unix 上这条路径
（SIGTERM / SIGHUP / SIGINT → 置旗标 → 主循环正常收尾）早就修了（#174 那一族），
**Windows 上完全没有**（桩）。

## 2. 裁定

Windows 没有 SIGHUP / SIGTERM 语义，但**有 Ctrl-C**（`tokio::signal::ctrl_c` 跨平台）⇒
非 Unix 的 `install()` 不再返回 false，而是：

- 起一个信号线程（与 Unix 同一形态：`install_with` + `INSTALLED` 幂等位）；
- 等 `tokio::signal::ctrl_c()` ⇒ 给 `GLOBAL` 置位（**同一旗标、同一条收尾路径**，
  与 Unix 一致：置旗标而不是在信号线程里 `exit`）。

`await_exit_signal`（Unix 的三臂 select）标 `#[cfg(unix)]`——Windows 只用 `ctrl_c`
一臂，不需要它；其单测同样标 `#[cfg(unix)]`（Windows 上该函数不存在，实测编译报
`cannot find function await_exit_signal` ⇒ 已加 cfg）。

## 3. 实测

| 平台 | 命令 | 结果 |
| --- | --- | --- |
| Unix（macOS） | `cargo test -p soxbot-cli tui_signal` | **6 passed / 0 failed** |
| Windows 11 x64 | `cargo test -p soxbot-cli tui_signal` | **4 passed / 0 failed**（`await_exit_signal` 那条按 cfg 不编译） |

## 4. 不做 / 边界

- **Windows 上的 Ctrl-C 收尾**未做端到端实测（需要交互式 TUI 会话 + 真发 Ctrl-C）；
  判定面（`install()` 不再返回 false、旗标语义）已测。
- **关窗口**（`CTRL_CLOSE_EVENT`）未处理：需要 `unsafe` 的 `SetConsoleCtrlHandler`
  （workspace `unsafe_code = "forbid"`）⇒ 未做；那条路径仍由启动清扫兜底。
- Windows 没有 SIGHUP / SIGTERM ⇒ 只有 Ctrl-C 一条信号路径。
