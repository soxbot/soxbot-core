# Issue #157：`!` 前缀直接执行系统命令

> **状态**：实现完成（T1-T5 ✅ + 6 单测 + 门禁全绿 + 真机冒烟 3/3）。
> **Issue**：[#157](https://github.com/soxbot/soxbot-core/issues/157)
> **方案**：业主批准（2026-10-13）——对齐 Claude Code `!` 前缀惯例：输出不进 LLM 上下文 / 不走审批 / 记 journal。

## 1. 方案裁决

| 项 | 裁决 |
| --- | --- |
| 输出是否进 LLM 上下文 | **不进**（A 方案——Claude Code 惯例，不烧 token） |
| 是否走审批 | **不走**（用户主动输入 = 已授权，等同终端） |
| journal 记录 | **记**（append_event "shell_command"：command + stdout + stderr + exit，可追溯） |
| 执行目录 | workspace（与 agent bash 工具同口径） |

## 2. 实现链

| Task | 内容 | 提交 |
| --- | --- | --- |
| T1 | `ParsedInput::Shell(String)` 新变体 + `slash::parse` 增 `!` 前缀分支（`!` 后余串 trim，空 ⇒ Empty）+ 测试 `bang_prefix_parses_to_shell` | `c478faa` |
| T2 | 会话层 `execute_user_shell` helper（spawn `sh -c` + stdout/stderr 分离渲染 + rc + 截断 10KB）+ match `Shell` 分支消费 | `c478faa` |
| T3 | journal 记录（store + session_id 均 Some ⇒ `append_event("shell_command", {command, stdout, stderr, exit})`） | `c478faa` |
| T4 | 边界处理：空 `!` ⇒ Empty（parse 层）/ spawn 失败 ⇒ ⚠ 渲染 / 输出 >10KB ⇒ 截断 | `c478faa` |
| T5 | 真机冒烟 | ✅ 3/3 PASS（`! echo hello_157` + Enter ⇒ 执行输出 + [exit 0]） | `c7e95fb` |

**合并**：`c478faa` → merge `c7e95fb`。

## 3. 代码面

- `crates/shell-tui/src/slash.rs`：`ParsedInput::Shell(String)`（L104-106）；`parse` 增 `!` 前缀分支（L277-284）；测试 `bang_prefix_parses_to_shell`。
- `crates/cli/src/tui_session.rs`：`execute_user_shell` helper（L1660-1720）；主循环 match `Shell` 分支（L2523-2526）；`/hotkeys` 补 `!` 提示（L2718）；6 单测。

## 4. 测试

| 测试 | 覆盖 |
| --- | --- |
| `bang_prefix_parses_to_shell` | parse：`! ls` / 多空格 / 空 `!` / 非 `!` / 管道 |
| `execute_user_shell_renders_output_and_exit_code` | stdout 渲染 + rc=0 |
| `execute_user_shell_renders_nonzero_exit` | 非零 rc（exit 42） |
| `execute_user_shell_renders_stderr` | stderr 〔stderr〕标记 |
| `execute_user_shell_runs_in_workspace` | cwd = workspace（ls marker） |
| `execute_user_shell_records_journal_when_store_present` | journal `Some` 分支（append_event 落盘） |
| `execute_user_shell_handles_spawn_failure` | spawn `Err` 分支（bogus cwd ⇒ ⚠） |

## 5. 门禁

| 门禁 | 结果 |
| --- | --- |
| unit | 全绿（shell-tui 139+1 / cli 235+6） |
| coverage | 95.04% ≥ 95% ✓ |
| ci-check | PASS |

## 6. AC 核对

1. ✅ `!` 开头解析为 `ParsedInput::Shell(cmd)`（`!` 后余串 trim）
2. ✅ 会话层消费 `Shell` → `execute_user_shell` 执行 → 输出渲染到 TUI
3. ✅ 输出不进 `ChatRequest`（match `Shell` 分支不进 agent loop）
4. ✅ 不走 `AllowAllGate`（直接 `std::process::Command`，不经 bash_tool::execute）
5. ✅ 记 journal（`append_event("shell_command", ...)`）
6. ✅ `!` 开头无补全（slash 补全只识别 `/` 开头）
7. ✅ 空 `!` ⇒ Empty（parse 层优雅降级）
8. ✅ 既有 `/` 命令 + 对话文本零回归（parse 只在 `/` 之前加 `!` 分支）

## 7. 变更日志

- 2026-10-13：T1-T4 实现 + 6 单测 + 门禁全绿（merge `c7e95fb`）。
