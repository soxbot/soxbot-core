# ADR-191：`delegate.maxConcurrent` / `delegate.timeoutSecs` 缺省值文档过期（1→4、600→3600）

- **状态**：已采纳（轻轨，`contract_check=0`）
- **日期**：2027-01-01
- **关联**：ADR-033（subagent orchestration）· ADR-166（数字类事实对账）

## 1. 问题

用户手册 `docs/user/config.md:129` 写：

> `maxConcurrent`（缺省 **1**）、`timeoutSecs`（缺省 **600**）

代码实际（`crates/runtime/src/config.rs`）：

| 键 | 文档 | 代码 | 改动提交 |
| --- | --- | --- | --- |
| `delegate.maxConcurrent` | 1 | **4**（`delegate_default_max_concurrent`） | T2 起缺省 4（ADR-033 已注「旧缺省 1 使 fanout 实际串行」） |
| `delegate.timeoutSecs` | 600 | **3600**（`delegate_default_timeout_secs`） | `9fb8e8ad`（2026-12-18）：原 600s 对长任务是假护栏，卡住改由 `idleTimeoutSecs` 300s 判死 |

`docs/design/decisions/adr-033-subagent-orchestration.md:135` 的配置面表里 `timeoutSecs` 也仍写 600（`maxConcurrent` 那行已是 4 并注明来源）。

## 2. 改法

- `docs/user/config.md:129`：`maxConcurrent` 1 → **4**，`timeoutSecs` 600 → **3600**。
- `adr-033:135`：缺省 600 → **3600**，并注明「2026-12-18 起缺省 3600（`9fb8e8ad`：原 600s 对长任务是假护栏，卡住改由 `idleTimeoutSecs` 300s 判死）」。

## 3. 顺带核对（一致，未动）

`config.rs` 的 11 个 `*default*()` 常量逐个与文档对照：`decision.threshold 0.7` / `decision.midThreshold 0.85` / `decision.timeoutMs 800` / `delegate.chainMaxSteps 16` / `delegate.maxSubagents 8` / `delegate.maxConcurrent 4`(修) / `delegate.timeoutSecs 3600`(修) / `delegate.councilMembers 3` / `compact.threshold 0.8` / `compact.keepRatio 0.25` / `compact.maxSummaryTokens 4096` —— 其余全部一致。`useKeychain`（bool, 缺省 false）与 `tuiMode`（`Option`, `fullscreen`）也与文档一致。

## 4. 边界

- 数字类事实**无机械守卫**（ADR-166 §5 已说明）：本轮是人工对账。
- `councilMembers` / `chainMaxSteps` 在 `docs/user/config.md` 里**未标缺省值**（只说可用键）——不构成冲突，未补。
