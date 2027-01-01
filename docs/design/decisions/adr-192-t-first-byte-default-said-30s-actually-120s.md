# ADR-192：`T_first_byte` 缺省值文档写 30s、代码是 120s

- **状态**：已采纳（轻轨，`contract_check=0`）
- **日期**：2027-01-01
- **关联**：ADR-029（interrupt-blocking-read，三级看门狗）· ADR-191（数字对账）

## 1. 问题

两处 product 文档写 `T_first_byte`（首字节看门狗）缺省 **30s**，代码是 **120s**：

| 位置 | 文档 | 代码 |
| --- | --- | --- |
| `docs/design/product/cli-surface.md:502` | `T_first_byte` **30s** / `T_idle` 60s | `TimeoutBudget::FIRST_BYTE = Duration::from_secs(120)`（`crates/core/src/provider/client.rs:597`） |
| `docs/design/product/core-usage.md:58` | `T_first_byte` **30s**（首字节） | 同上 |

顺带核对一致（未动）：`T_idle` 60s（`IDLE`）· `T_total` 300s（`TOTAL`，同时是 `config.timeoutTotalSecs` 缺省）· `retryMaxAttempts` 缺省 10（`provider/retry.rs::DEFAULT_MAX_ATTEMPTS`）· `docs/user/config.md:74` 的 `timeoutFirstByteSecs` 缺省 **120**（本来就对，可作反证）。

## 2. 改法

两处 `30s` → `120s`；`cli-surface.md` 那段顺带补上常量出处（`TimeoutBudget::{FIRST_BYTE,IDLE}`）便于核对。

## 3. 边界

- 仍是**人工对账**（数字类事实无机械守卫，ADR-166 §5）。本轮是从 `cli-surface.md` 的「缺省」表述逐条去代码里核出来的。
- 只核了超时三件套与 `retryMaxAttempts`；`cli-surface.md` 的其余数字（如「滚轮 1.0–2.5 ms」「500 块 2.49 ms」等性能实测值）**未核**（它们是实测记录，无代码真源）。
