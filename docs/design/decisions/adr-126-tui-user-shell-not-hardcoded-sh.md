# ADR-126：#223 M3 收尾——TUI `!` 前缀用户 shell 不再硬编码 `sh`

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223（native Windows port）；ADR-121（shell 选择判定层）

## 1. 背景

ADR-123 §4 把「hooks 仍是 Unix 形态（`/bin/sh -c`）」登记为未覆盖项。本轮去核实，
结论是**那句话本身不准确**，但查出一处**真的**硬编码：

| 位置 | 事实 |
| --- | --- |
| `crates/core/src/hooks.rs` | **生产路径是 argv 形**（`Command::new(prog).args(args)`，**不经 shell**；`hooks.json` 的 `command` 是 string[]）⇒ 没有 `/bin/sh -c` 硬编码。`/bin/sh` 只出现在**测试夹具**里（已 `#[cfg(unix)]`） |
| `crates/cli/src/tui_session.rs:6560` | **真硬编码**：`execute_user_shell`（`!` 前缀——用户直接跑 shell 命令）写死 `Command::new("sh").arg("-c")` ⇒ **Windows 上 `!` 命令当场失败** |

即：不是「hooks 需要改」，而是「TUI 的 `!` 前缀漏改」——ADR-121 的 `shell::current_shell()`
只接进了 `tools::proc::spawn_shell`，没接进 TUI 这条用户面。

## 2. 裁定

`execute_user_shell` 改用 `soxbot_core::tools::shell::current_shell()`：

```rust
let choice = soxbot_core::tools::shell::current_shell();
match std::process::Command::new(&choice.program)
    .args(&choice.args)
    .arg(cmd)
    .current_dir(workspace)
    .output()
```

- **Unix 行为逐字不变**（`current_shell()` 在 Unix 上就是 `sh` + `["-c"]`，与改造前同一 argv）。
- **Windows**：`powershell -NoProfile -Command`（缺省）或 `cmd /C`。
- **同一事实只算一处**：不再有第二份「该用哪个 shell」的判断（判据在 `shell::choose_shell`）。

## 3. 判据（防回归）

新增测试 `execute_user_shell_uses_current_shell_not_hardcoded_sh`：

- 取 `execute_user_shell` 的函数体（`include_str!` + 定位 `fn execute_user_shell(` 起 3000 字节窗口），
- 断言**不含** `Command::new("sh")`、**必须含** `current_shell()`。

行为面另有既有的 4 条（`echo` 渲染 / 非零 rc / stderr / cwd = workspace）在 Unix 上照跑
（证明改造没改坏 Unix 行为）。

## 4. 顺带核实（结论：不需要改）

- **hooks**：`hooks.json` 的 `command` 是 argv 形态（`["/usr/local/bin/notify", "--chan", "dev"]`），
  `run_hook_process` 直接 `Command::new(prog).args(args)`，**不经 shell** ⇒ Windows 上可用
  （用户自己写 `["powershell", "-NoProfile", "-Command", "..."]` 即可）。
  所以 ADR-123 §4 那句「hooks 仍是 Unix 形态」**措辞不准**，本轮在 ADR-125/文档里更正。
- **生产路径 `Command::new("sh")` 已清零**（`grep` 只剩注释与测试文本）。
- **剩余 `#[cfg(unix)]` 生产分支**（53 处）逐条看过：都是**平台分支**（Windows 有对应实现或
  显式降级），不是「Windows 上功能缺失」。其中两处是**已知未做**（已在 ADR-125 登记）：
  进程组回收（Windows 需 Job Object，`signal_group` 返回 `false` 回落 `Child::kill`）、
  `tui_signal` 的 SIGTERM/HUP 监听（Windows 只有 ctrl_c）。

## 5. 不做 / 边界

- **Windows 真机上跑 `!` 前缀**未实测（需 TUI 交互会话；`--version`/`-p` 路径不经过它）。
  判定面有单测 + 源码守卫；行为面在 Unix 上实测。
- 进程组 / Job Object 回收未做（ADR-123 已登记）。
