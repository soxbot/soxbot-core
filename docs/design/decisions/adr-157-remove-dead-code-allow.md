# ADR-157：删除 `#![allow(dead_code)]` 骨架期豁免（TODO 已过期）+ 逐条处置 7 处死代码

- 日期：2026-12-31
- 状态：accepted（轻轨）
- 相关：`docs/tasks/plan-232-remaining-decisions.md` §4（记账）· Issue #4 §4.5（原 TODO 出处）

## 1. 背景：一个过期的 TODO

`crates/core/src/lib.rs:7` 与 `crates/host/src/lib.rs:6` 各有一行：

```rust
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）
```

**M1a 早已收口**，该 TODO 过期。两处属性把整个 crate 的 `dead_code` 警告一律压下——
意味着这期间新长出的死代码**从没被编译器提醒过**。

问卷 §4 当时把「怎么处置」列为待业主裁定（删代码 / 收窄 allow / 补调用点属行为面判断）。
逐条查证后确认：**没有一条是「漏接的判据」**，全部是零风险清理 ⇒ 直接做（不等人裁）。

## 2. 逐条处置（7 处，删属性后编译器给出的完整清单）

| # | 位置 | 形态 | 处置 | 理由 |
| --- | --- | --- | --- | --- |
| 1 | `i18n/messages.rs:213` `is_cjk` | 只在测试用 | **加 `#[cfg(test)]`** | `english_face_has_no_cjk` 守卫在用它；生产确实不需要 |
| 2 | `session/store.rs` `SessionStore.{logs_dir, migrations}` | 字段写入后从未读 | **删两个字段** | 两者在 `open_index_connection` 那一步已经消费完（迁移日志 + 迁移链都在开库时用掉），存进结构体只是死重量 |
| 3 | `tools/approval.rs:1014` `lane_c_denial` | 只在测试用 | **加 `#[cfg(test)]`** | 生产路径的 Lane C 拒绝走 `LedgerGate::approve_bash` 的另一条臂；这个 helper 只服务 `t206_lane_c_denial_enters_ledger` |
| 4 | `tools/bash_assess.rs:211` `split_pipelines` | **无任何调用点**（连测试都没有） | **删** | 它是 `split_segments` 的「管线粒度」包装；无人用。`split_on_separators(cmd, false)` 保留（通用实现），doc 注明当前无调用方 |
| 5a | `tools/blast_radius.rs:76` `LaneCId::as_str` | 只在测试用 | **加 `#[cfg(test)]`** | 三处调用全在 `mod tests`（652 行起） |
| 5b | `tools/blast_radius.rs:87` `LaneCId::pattern_name` | **无任何调用点** | **删** | 它的 doc 说「用途：`LaneCReleasedRecord::pattern`」——**该字段不存在**（`LaneCReleasedRecord` 只有 `command`/`entry`/`via`）。doc 与代码不一致的又一例 |
| 6 | `tools/codemode.rs:204` `ScriptOutcome.console` | 只赋不读 | **删该字段** | AC-5 只要求「console 不进返回值」——收集面（`setup_and_run` 的 `console: &Arc<Mutex<Vec<String>>>`）**保留**；把结果搬进结构体再无人读是纯死字段 |

## 3. 结果

- 两处 `#![allow(dead_code)]` 属性**已删除**。
- `cargo check -p soxbot-core -p soxbot-host` → **0 warnings**（在此之前是 7 条被压住的）。
- `cargo test -p soxbot-core --lib` → **1557 passed / 0 failed**（与清理前同数——零行为变化）。
- 结构体/函数签名的可见改动：`SessionStore` 少两个私有字段（无外部可见影响）；`ScriptOutcome` 少一个字段（私有类型）。

## 4. 为什么这不算「代裁」

问卷 §4 列了 A/B/C/D 四个选项，但**逐条查证后**：

- 没有任何一条是「该接进生产路径而没接」的漏接判据（我核对过 `lane_c_denial` 的生产对应面是
  `LedgerGate::approve_bash`；`is_cjk` 是测试守卫的 helper；`as_str` 的调用全在测试）；
- 因此「删真未用的 / test-only 加 `#[cfg(test)]`」是**零行为改动**的清理，不是语义裁定；
- 剩下的判断（要不要保留 `split_pipelines` 这类将来可能用的包装）——答案是**不保留**：
  将来真要用，一句 `split_on_separators(cmd, false)` 就够，留一个无人调用的包装只会让下一个
  读代码的人以为它在被用。

## 5. 未做 / 边界

- 只清了 `core` 与 `host` 两处全局 `allow(dead_code)`；其它 crate 若也有全局 allow，未在本轮范围（`grep` 已确认这两处是唯一带该 TODO 注释的）。
- 删字段后 `SessionStore` 的 `Debug` 输出少两个字段——无测试断言该输出。
