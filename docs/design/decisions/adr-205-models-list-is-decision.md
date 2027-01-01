# ADR-205：`ModelsList.is_decision` 接真值（+ 核实 `ConfigValue.source` 的边界）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-134 §4（登记的两条边界）、`#232 M2`（协议补宽）

## 1. 问题

ADR-134 §4 登记了两条「协议补宽时的诚实边界」：

| 边界 | 原文 |
| --- | --- |
| `ModelsList.is_decision` 恒 `false` | 「`ModelDef` 有 `role` 字段（`Execution`/`Decision`），但 `ModelDef` 的 `role` 类型没暴露给本 crate 的比较路径；本轮留 false 并登记」 |
| `ConfigValue.source` 恒 `"config.json"` | 「`config_ops::get` 不返回来源（值来自文件还是缺省，该函数不分）……接受这里是个不精确的字段」 |

本轮逐条复核这两条：

**① `is_decision` 的「没暴露」不成立。** `ModelDef.role` 的类型是
`soxbot_core::provider::config::ModelRole`（`pub enum`，`pub` 字段），
`server.rs` 直接可比 —— 原登记说「没暴露给比较路径」是**错的**（当时没查）。
而 `proto` 的字段注释本来就写着「是否被 `role` 标成决策模型（`decision`）——只读展示，
不改语义」，即**规格早就定义了真值来源**。

**② `ConfigValue.source` 的边界表述不准确。** `config_ops::get` **只从文件读**
（`load` 读 `config.json`；点路径找不到就返回 `KeyNotFound`，**不回落缺省**）⇒
`source = "config.json"` 是**唯一真值**，不是「不精确的字段」。
（原登记暗示「值可能来自缺省」，实测不会。）

## 2. 改法

`crates/runtime/src/server.rs` 的 `ModelsList` 分支：

```rust
is_decision: m.role == soxbot_core::provider::config::ModelRole::Decision,
```

**判据** `tc_ac3_1_models_list_is_decision_reflects_model_role`（双向）：
写一份 `models.json`，含两个模型——`dec-test` 带 `role: "decision"`、`gpt-test` 不标 role；
断言 `dec-test.is_decision == true` **且** `gpt-test.is_decision == false`。
（只有正向会被「一律 true」蒙过；只有反向会被「一律 false」（改前行为）蒙过。）

## 3. 实测

```
$ cargo test -p soxbot-runtime --lib tc_ac3_1_models_list
test server::tests::tc_ac3_1_models_list_is_decision_reflects_model_role ... ok

$ cargo test -p soxbot-runtime --lib server::
test result: ok. 62 passed; 0 failed
```

**非恒真验证**：把 `is_decision` 改回 `false`（改前行为）⇒ 判据立刻 FAILED（`assertion failed: role=decision 的模型 is_decision 必须为 true`）；恢复 ⇒ ok。

## 4. 边界

- `ModelsList` 的其它字段（`name`/`reasoning`/`context_window`/`max_tokens`）已是真值；
  `default_id`/`default_provider` 取 `config.json`，`config.json` 缺失时为**空串**（既有行为，未动）。
- `ConfigValue.source` **不改**（它本来就是准确的）；ADR-134 §4 的表述已订正。
- 判据用 `ModelRole::Decision` 直接比 —— 若将来 `ModelRole` 新增变体（如 `Judge`），
  `is_decision` 的语义（是否 decision）是否需要扩，届时由 `proto` 注释的语义决定。
