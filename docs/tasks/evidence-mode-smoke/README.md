# ADR-043 M1 真机 PTY 冒烟证据（#186 收尾）

日期：2025-11-20　执行：Soxbot　方式：PTY 子进程（winsize 24×80 + `TIOCSWINSZ`，#150 T5 同式）

## 结果：6/6 PASS（`smoke.log`）

| # | 检查 | 证据 |
| --- | --- | --- |
| 1 | `/plan` 回显 `会话模式：normal → plan（下一回合生效）` | 回显原文 |
| 2 | `/status` 含 `模式：plan` 行 | 回显原文 |
| 3 | `/plan abc` fail-loud：`未知模式「abc」（合法值：plan / off）`，不猜测 | 回显原文 |
| 4 | 非法值后 `/status` 仍 `模式：plan`（状态未被污染） | 回显原文 |
| 5 | `/plan off` 回显 `会话模式：plan → normal（下一回合生效）` | 回显原文 |
| 6 | `/pl` 补全出现 `/plan`（模式命令面可达） | 回显原文 |

## 口径说明（重要）

- **journal 持久化 / resume 恢复不在本冒烟口径内**：冒烟环境无 API key，无活动会话时 `SA::Plan` 只切内存 cell、不落 journal（journal 属会话，无会话无可落盘——设计如此）。该链路由单测覆盖：#183（`append_mode`/`last_mode`/v3 兼容/`SchemaTooNew`）与 #186（`SA::Plan` 分支、resume 恢复、runner 重放）。
- 环境复用 `/tmp/soxbot-alias-smoke`（里程碑 A 已初始化的 `SOXBOT_HOME`）。
- 启动形态：`soxbot --tui-mode regular`（无 `tui` 子命令；`--home` 不是 CLI flag，HOME 走 `SOXBOT_HOME` 环境变量）。

## 附带修正

`crates/runtime/src/run.rs:3823`：`with_mode` 链式注入后首绑不再需要 `mut`（#186 接线遗留的 `unused_mut` 警告），本证据轮内修正，runtime 构建 0 警告。
