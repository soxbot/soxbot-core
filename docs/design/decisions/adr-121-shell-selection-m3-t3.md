# ADR-121：#223 M3/T3 —— shell 选择判定层

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223 M3 / T3（shell 与路径语义）；AC-5

## 1. 背景

AC-5：「agent 跑 shell 工具时用 **Windows 的 shell**（PowerShell 或 cmd），不是 `sh`」。

移植前 `tools::proc::spawn_shell` 硬编码 `Command::new("sh").arg("-c")`：`sh` 在 Windows
上不存在 ⇒ shell 工具当场失败。

## 2. 裁定

### 2.1 把「该用哪个 shell」抽成**可注入平台参数**的纯判定

新增 `crates/core/src/tools/shell.rs`：

| 项 | 内容 |
| --- | --- |
| `ShellPlatform` | `Unix` / `Windows`（+`current()`、`label()`） |
| `WindowsShell` | `PowerShell`（**缺省**）/ `Cmd` |
| `ShellChoice` | `{program, args, platform}` + `argv(cmd)` |
| `choose_shell(platform, windows)` | **纯函数**：Unix ⇒ `sh -c`；Windows ⇒ `powershell -NoProfile -Command` 或 `cmd /C` |
| `current_shell()` | 生产入口 = `choose_shell(ShellPlatform::current(), PowerShell)` |
| `spawn_with_choice(&choice, cmd, cwd)` | 按给定选择 spawn（平台可注入 ⇒ 可测） |

**为什么注入平台**：Windows 分支若只靠 `#[cfg(windows)]`，就**永远等到有 Windows 主机
才第一次被执行**（本机是 macOS/Linux）。注入后 `choose_shell(Windows, …)` 在任何主机上
都能断言——AC-5 的判据变成一条**现在就能跑**的测试。

### 2.2 缺省 PowerShell，不是 cmd

`powershell -NoProfile -Command`：Win10+ 自带、语法接近 POSIX 管道（`|` / 变量）、
`-NoProfile` 让启动快且行为可预测（不加载用户 profile）。`cmd /C` 保留为显式备选
（最小镜像 / 只有 cmd 的环境）。

### 2.3 Unix 行为逐字不变

`proc::spawn_shell` 改为取 `current_shell()` 的 `program` + `args`，再 `.arg(cmd)`。
在 Unix 上 `current_shell()` 就是 `sh` + `["-c"]` —— 与改造前**逐字相同**（进程组
`process_group(0)`、`stdin(null)`、piped stdout/stderr 全部不动）。

## 3. 诚实边界

- **不做**：Windows 的进程组 / Job Object 回收（`proc::terminate_group` 在非 Unix 已返回
  `false`，属另一格）；Windows 的路径沙箱（M3 的另一半）；`powershell` 与 `sh` 的
  **引号/转义规则不等价**——本层只管「用对程序、用对参数」，不承诺跨 shell 的命令串可移植性。
- **不承诺**：`cargo check --target x86_64-pc-windows-msvc` 能过。仍会停在 `rusqlite`
  bundled C（需 MSVC 工具链/SDK）、`rustix` 的 unix 面等（属 M4）。
- `hooks.rs` 的 hook 命令是**用户配置给出的 argv**（不是硬编码 `sh -c`），故不改。

## 4. 测试（5 条，`tools::shell::tests`）

| 测试 | 钉住什么 |
| --- | --- |
| `t3_choose_shell_per_platform` | Unix ⇒ `sh -c`；Windows ⇒ PowerShell / `cmd /C`（含 `argv` 形状） |
| `t3_windows_never_uses_sh` | **AC-5 字面判据**：Windows 两个家族都不得选 `sh`、不得带 `-c` |
| `t3_current_shell_matches_host_platform` | 本机 Unix ⇒ `sh -c`（改造前后一致） |
| `t3_spawn_with_choice_runs_on_unix` | 真进程：`sh -c exit 0` 成功（spawn 路径可用） |
| `t3_labels_are_stable` | 诊断名稳定 |

回归：`cargo test -p soxbot-core` 全绿（1555 lib 条不变）。

## 5. 后果

- AC-5 的判定面**现在就有判据**（不依赖 Windows 主机）。
- `proc::spawn_shell` 在 Windows 上会选 PowerShell（不再硬编码 `sh`）。
- 下一步 #223 剩余：**M2**（Windows 传输，需 Windows 主机）、**M3 的路径沙箱半边**、
  **M4**（MSVC 构建 + 发布资产）、**M5**（`install.ps1`）。
