# ADR-187：ADR-017 外部依赖台账漏登 2 个直接依赖（`getrandom` / `unicode-segmentation`）

- **状态**：已采纳（轻轨，`contract_check=0`）
- **日期**：2027-01-01
- **关联**：ADR-017（外部依赖引入与检索 provider 抽象）· ADR-123（Windows 移植，`getrandom`）· ADR-161 §2.2

## 1. 问题

ADR-017 第 7 条写明：

> **依赖登记义务**：此后每引入一个外部 crate，须在本 ADR 的「外部依赖台账」追加一行（名称 / 版本 / 用途 / 替代方案评估）。

`scripts/check-deps.sh` 只断言 workspace 内部边，**外部 crate 没有机械闸门** ⇒ 这条义务全靠人工。实测（`crates/*/Cargo.toml` 的 24 个直接依赖 × ADR-017 台账比对）：**2 个 ADR-017（2026-10-04）之后引入的直接依赖没有登记**：

| crate | 版本 | 引入时间 / commit | 用途 |
| --- | --- | --- | --- |
| `getrandom` | `=0.4.3`（crates/core） | 2026-12-30，`13e2adcf`（#223 Windows 移植） | OAuth PKCE verifier 的跨平台随机源（Unix 走 `/dev/urandom`；Windows 走 `getrandom::fill`） |
| `unicode-segmentation` | `=1.13.3`（crates/shell-tui） | 2026-11-30，`b992bf25`（backlog#8/#9） | UAX#29 词边界（编辑器按词移动 / 删词） |

（另有 `rquickjs`（ADR-045 专篇）与 `crossterm_winapi`（ADR-123 内已说明 = crossterm 传递依赖显式化）—— 各有归属，不补。）

## 2. 改法

ADR-017 台账各补一行（含替代方案评估）。`getrandom` 一行同时注明「已由 `uuid` 传递引入，**非新 crate**」。

## 3. 机械核对（一次性）

脚本对照 `crates/*/Cargo.toml` 的直接依赖集合与 ADR-017 文本 ⇒ 24 个直接依赖里：
- 在 ADR-017 之后引入且未登记的：2（本轮补齐）
- 更早引入的（`tokio`/`crossterm`/`prost`/`rustix`/`unicode-width` 等）：属 ADR-017 之前的历史基线，不追补
- 内部 crate（`soxbot-*`）：不是外部依赖

## 4. 边界

- 这条登记义务**没有机械守卫**（要判「某依赖是否 ADR-017 之后引入」需 git 历史；成本高于收益）。本轮是一次性人工核对。
- 说明：`check-deps.sh` 只查 workspace 内部边，外部依赖的机械闸门仍是空缺（ADR-017 第 15 行自己写着这一点）。
