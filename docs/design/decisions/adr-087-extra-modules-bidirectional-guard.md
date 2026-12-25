# ADR-087：`EXTRA_MODULES` 补登 10 个模块 + 双向机械守卫

- 状态：Accepted（2026-12-24）
- 关联：ADR-086（上一轮把 `EXTRA_MODULES` 从 2 项改成 3 项，顺带暴露了这份清单无消费者）

## 背景

清点 `EXTRA_MODULES` 的引用点时实测（`git grep EXTRA_MODULES`）：

- **定义 1 处**：`crates/core/src/lib.rs:59`；
- **文档注释 3 处**（`lib.rs`、`price.rs`、`io_transient.rs` 的「同款惯例」那句话）；
- **ADR 记述 2 行**（ADR-086）。

⇒ 这份清单**没有任何读取者**：没有测试、没有脚本、没有生产代码读它。加一项不会红，
删一项也不会红。它是一份「写了但没人核」的清单。

同时实测出一个更硬的事实：`crates/core/src/lib.rs` 里 `pub mod` 有 **18 个**，
有 `NAME` 常量并被登记进 `MODULES ∪ EXTRA_MODULES` 的只有 **8 个**
（5 个骨架模块 + `i18n` / `price` / `io_transient`）。**10 个模块自 #173 起从未登记**：

| 未登记模块 | 文件 | 行数 |
|---|---|---|
| `capabilities` | `crates/core/src/capabilities.rs` | 699 |
| `custom_commands` | `crates/core/src/custom_commands.rs` | 308 |
| `encoding` | `crates/core/src/encoding.rs` | 298 |
| `eval` | `crates/core/src/eval.rs` | 461 |
| `exposure` | `crates/core/src/exposure.rs` | 380 |
| `hooks` | `crates/core/src/hooks.rs` | 563 |
| `mcp` | `crates/core/src/mcp.rs` | 1478 |
| `mcp_config` | `crates/core/src/mcp_config.rs` | 318 |
| `tasks` | `crates/core/src/tasks/mod.rs` | 293 |
| `templates` | `crates/core/src/templates.rs` | 257 |

这 10 个模块里连 `pub const NAME` 都没有。⇒ 惯例（「每个模块有 `NAME` 并登记进
清单」）从 #173 起就没有被持续遵守，因为没有断言核它。

## 决策

业主三选一（① 删掉 `EXTRA_MODULES` / ② 只加薄断言 / ③ 补齐缺口加双向断言）判 **③**。

### 1. 补 10 个 `NAME` 常量

每个模块在文档注释之后、首个 `use` / 首个类型定义之前插入：

```rust
/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "<模块名>";
```

常量值与模块标识同名（`capabilities::NAME == "capabilities"` 等），与既有 8 个一致。

### 2. `EXTRA_MODULES` 从 3 项扩到 13 项

按 `lib.rs` 中 `pub mod` 的出现顺序登记（`capabilities`、`custom_commands`、`encoding`、
`eval`、`exposure`、`hooks`、`i18n`、`io_transient`、`mcp`、`mcp_config`、`price`、
`tasks`、`templates`），`MODULES` 保持 5 项不变（骨架期五模块，`tc_ac1_2_core_module_layout`
仍断言它逐字等于 `["session","prompt","provider","tools","agent"]`）。

### 3. 加双向机械守卫 `tests::every_pub_mod_is_listed_and_no_ghost_entries`

用 `include_str!("lib.rs")` 解析本文件的 `pub mod` 行，断言三件事：

1. **每个 `pub mod` 都被登记**（漏登记新模块 ⇒ 红）；
2. **清单里不得有幽灵条目**（登记了 `lib.rs` 里不存在的名字 ⇒ 红）；
3. **清单内部无重复**，且每个名字在 `pub mod` 中恰好出现 1 次。

这是给 `EXTRA_MODULES` 装上的**第一个消费者**——从此它不再是无人读的清单。

## 验证

**正向**：`cargo test -p soxbot-core --lib tests::every_pub_mod_is_listed` → **1 passed**；
`cargo test -p soxbot-core --lib` → **1293 passed / 0 failed / 3 ignored**（原 1292，新增 1 条）。

**非恒真（逐条反向，都实测转红后恢复）**：

| 反向改动 | 结果 |
|---|---|
| 从 `EXTRA_MODULES` 删掉 `templates::NAME`（同时把长度 13→12 以过类型检查） | **FAILED**：`模块 `templates` 出现在 lib.rs 的 `pub mod` 中但未登记进 MODULES/EXTRA_MODULES` |
| 临时加一个幽灵条目 `"nonexistent_mod"` 并纳入断言链 | **FAILED**：`MODULES/EXTRA_MODULES 登记了 `nonexistent_mod`，但 lib.rs 里没有对应的 `pub mod`` |

## 边界（不得读作已穷尽）

1. **只核 `NAME` 清单与 `pub mod` 的一致性**，不核「模块是否该有 `NAME`」这一惯例本身
   （没有断言要求「每个 `pub mod` 必须有 `NAME` 常量」——那会是另一条断言，本轮没加）。
2. **解析靠 `strip_prefix("pub mod ")`**：若将来某行写成 `pub mod  foo;`（两个空格）或
   跨行/带属性形态，解析会漏。当前 `lib.rs` 18 行全部是 `pub mod <ident>;` 单行形态。
3. **不涉及子模块**：`tasks/mod.rs` 内部还有 `pub mod cmd/handoff/model/store`，
   这些**不是** `core` 顶层模块，本清单不登记它们（与既有 8 个的口径一致）。

## 代价

`crates/core/src/lib.rs` +78 −3 行；10 个模块文件各 +3 行（共 +105 −3，11 个文件）。
`EXTRA_MODULES` 的数组长度 2→13，是 `pub` 常量签名变化——按既有判例（ADR-071/072）
走本 ADR 显式登记。（**勘误**：原写 `3→13` 有误；基线 `ee0ed5a` 是 `[&str; 2]`，
见 `git show ee0ed5a:crates/core/src/lib.rs` 第 52 行。同错在 ADR-091 与 Release Note 已改，
本条由 0.12.4 第二轮评审 R2-F1 指出。）
