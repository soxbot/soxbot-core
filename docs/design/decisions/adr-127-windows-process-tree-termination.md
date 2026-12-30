# ADR-127：#223 M3 收尾——Windows 整组终止走 `taskkill /T /F`

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223（native Windows port）；ADR-121（shell 选择）、ADR-126（TUI `!` 前缀）

## 1. 背景

`crates/core/src/tools/proc.rs` 的 `signal_group` / `group_alive` 在非 Unix 上原本是
**恒返回 false 的占位**（注释写「Windows 需 Job Object，属 M1b」）⇒ 后果：

- `terminate_group(pgid, grace)` 在 Windows 上**第一次 `signal_group` 就返回 false ⇒ 直接 return**，
  **什么也没杀**；
- 调用方（`bash_tool` 超时/取消、`git_tool`、`bg_registry` 的取消与资源上限）全部失效 ⇒
  Windows 上 shell 工具**超时后子进程不会被回收**（正是 #174 P0-1 在 Unix 上修掉的那个 bug
  的 Windows 版）。

## 2. 裁定：用 `taskkill /T /F /PID <pid>`

**为什么不是 Job Object**：workspace 是 `unsafe_code = "forbid"`（`Cargo.toml` 的
`[workspace.lints]`），Job Object 需要 `unsafe` 的 Win32 调用，或新增 `windows-sys` 依赖
（依赖台账要另开 ADR）。`taskkill` 是 **Windows 自带**的进程树终止命令（`/T` = 连同子进程树，
`/F` = 强杀）⇒ **零依赖、零 unsafe**。

改法（全部在 `proc.rs` 内部，**调用方一行未改**）：

| 函数 | Unix | Windows（新） |
| --- | --- | --- |
| `signal_group(pgid, sig)` | `kill -s <sig> -- -<pgid>` | `taskkill /T /F /PID <pgid>`（`sig` 被忽略） |
| `group_alive(pgid)` | `kill -0 -- -<pgid>` | `tasklist /FI "PID eq <pgid>" /NH`（按字段精确匹配 pid，防 `12` 命中 `123`） |
| `terminate_group(pgid, grace)` | TERM → 宽限轮询 → KILL | **一次强杀**（无两段式；`grace` 被忽略，直接返回） |

**语义差异（诚实边界）**：Windows 没有「先礼后兵」的信号两段式 ⇒ **一律强杀**
（`grace` 不生效）。这是平台能力差异，不是判据放宽——目的（回收整棵进程树、不留残余）
在两边都达成。

## 3. 判据（Windows 真机实测）

Windows 11 x64 上 `cargo test -p soxbot-core tools::proc` ⇒ **4 passed / 0 failed**：

| 测试 | 判据 |
| --- | --- |
| `non_unix_signal_group_uses_taskkill_and_fails_on_missing_pid` | 不存在的 pid ⇒ 返回 **false**（不伪装成功） |
| `non_unix_group_alive_false_for_missing_pid` | 不存在的 pid ⇒ 判「不存活」 |
| **`non_unix_terminate_group_kills_child_tree`** | PowerShell 派生子进程（pid 落盘）→ `terminate_group` ⇒ **子进程也消失**（`taskkill /T` 的语义）——真杀得掉的证据，不是只证明「不假阳性」 |
| `recv_with_deadline_bounds_wait` | 既有（平台无关） |

Unix 侧 5 条既有测试全绿（`scoped` 局部测试 `cargo test -p soxbot-core tools::proc` ⇒ 5 passed / 0.06s）。

## 4. 不做 / 边界

- **`setsid` 逃逸**：Unix 侧的已知边界照旧（模块级声明）；Windows 侧 `taskkill /T` 按父子
  关系走，**脱离父子关系的进程**（如以服务/独立会话启动的）杀不到——同样属已知边界。
- **Job Object 语义**（更强的「进程树容器」）**未做**：需要 `unsafe` 或新依赖，与
  `unsafe_code = "forbid"` 冲突；当前实现已覆盖「超时/取消后回收整棵树」这个实际需求。
- Windows 上的 **`grace` 宽限期**不生效（强杀）。
- 未在 Windows 上跑 `bash_tool` / `bg_registry` 的端到端超时用例（判定面已验）。
