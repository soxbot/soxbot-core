# ADR-148：#232 AC-2 终态——`run_once_dispatch` 唯一分派入口（调用点 5 → 1）

- **状态**：accepted（轻轨，`contract_check=0`）
- **日期**：2026-12-31
- **关联**：Epic #232 · AC-2 · ADR-138（棘轮形态）· ADR-137 §4（「合并两份平行实现」登记）

## 1. 背景

**AC-2 判据原文**（Issue #232）：

| AC | 判据 | 取景 | 判据文本 |
| --- | --- | --- | --- |
| AC-2 | 装配函数唯一 | 全仓 | `rg 'run_once_in_session\('` 调用点只有 1 处（在共享装配函数内）；TUI 与 daemon 都从它进 |

**ADR-138** 当时把这条落成**棘轮**（`≤ 5`，逐文件钉住 5 处：`run.rs` 2 + `run_driver.rs` 1 +
`cli/main.rs` 2），理由是终态要求合并 `run_once`（593 行）与 `run_once_in_session`（574 行）这两份
**平行实现**（相似度 0.435），属高风险重构。

## 2. 裁定：不需要合并两份实现，只需**一个分派入口**

复核后发现：**合并 600 行平行实现不是 AC-2 的必要条件**。AC-2 的判据是「`run_once_in_session(`
的调用点只有 1 处」，而五个调用点的**形参表除 `session_id` 的位置外逐参数相同**：

| 调用点 | 语义 |
| --- | --- |
| `run.rs` ×2（delegate 子会话 / 子会话 resume） | 续跑既有子会话 |
| `run_driver.rs` ×1（daemon 每轮） | 续跑 daemon 侧会话 |
| `cli/main.rs` ×2（`-p` 面 / TUI 每轮面） | `Some(id)` 续跑 / `None` 新会话 |

所以**新增一个薄分派函数**即可把调用点收敛到 1：

```rust
pub fn run_once_dispatch(..., session_id: Option<&str>, ...) -> Result<RunOnceOutcome, String> {
    match session_id {
        Some(id) => run_once_in_session(/* 唯一调用点 */),
        None => run_once(/* 新会话 */),
    }
}
```

**两条纪律**：
- **不合并两份实现**（那 593/574 行的差异是「建会话 + journal 接线」与「用既有会话 + 装载历史」，
  合并风险高收益低，且 AC-2 的判据是**调用点数**而非「函数个数」）；
- **新调用方一律走 `run_once_dispatch`**，不得各写一份 `match`。

## 3. 改法（5 → 1）

| 位置 | 改前 | 改后 |
| --- | --- | --- |
| `run.rs:2060`（delegate 子会话 resume） | `run_once_in_session(...)` | `run_once_dispatch(..., Some(child_session_id), ...)` |
| `run.rs:2087`（delegate 子会话） | `run_once_in_session(...)` | 同上 |
| `run_driver.rs:481`（daemon 每轮） | `crate::run::run_once_in_session(...)` | `crate::run::run_once_dispatch(..., Some(&session_ev), ...)` |
| `cli/main.rs:1246`（`-p` 面 `match &resume_id`） | 两个分支各调一个 | 一次 `run_once_dispatch(..., resume_id.as_deref(), ...)` |
| `cli/main.rs:1956`（TUI 每轮面 `match cur`） | 两个分支各调一个 | 一次 `run_once_dispatch(..., cur.as_deref(), ...)` |

**行为零变化**：`match session_id { Some(id) => 原 in_session 调用, None => 原 run_once 调用 }`
—— 两臂的实参逐一对应原调用（含 `role_name`、`overrides`、`skills`、`mcp` 等），只是把
「分支选择」从 5 个调用方上移到一个函数里。

## 4. 判据：棘轮 → **终态断言**

`run_driver.rs::m1_assembly_tests::tc_ac2_1_run_once_in_session_call_sites_ratchet`：

- `CURRENT_MAX`（≤5）→ **`assert_eq!(total, 1)`**（恰好 1 处）；
- 逐文件钉住**终态**：`run.rs` **1** / `run_driver.rs` **0** / `cli/main.rs` **0**
  （防「换个文件写」绕过总数断言）；
- **非恒真**：仍保留 `total > 0` 的反向对照（取景失效把文件剥空时计数会变 0，
  单靠 `assert_eq!(total, 1)` 已能红，但两条一起写更直白）。
- **取景口径不变**（ADR-138 §2.2 两个坑）：按括号配对剥 `#[cfg(test)]` 模块；
  排除 `fn run_once_in_session(` 定义处。

**一个实测踩到的取景细节**：分派函数的**文档注释**里若写 `run_once_in_session(`
（带左括号），会被 `count_calls` 计进去（实测 `run.rs` 数出 2）。⇒ 注释里提该函数名时
**不写左括号**（写成「这个函数」），或按行剥注释。本轮采用前者。

## 5. 未做（如实登记）

- **两份平行实现仍未合并**（`run_once` 593 行 / `run_once_in_session` 574 行，相似度 0.435）——
  AC-2 不要求；合并属独立重构（若做，需重排 `no_session` 语义与建会话时机）；
- `run_once_dispatch` 的 15 个形参仍是「位置参数长表」——没有抽 `struct`（那会改动 5 个
  调用方的实参形态，超出 AC-2 范围）；
- `run_once_with_selected` / `run_once_with_prompt` 两个更底层的入口不在 AC-2 判据内
  （它们是 `run_once*` 的下层，不是 `run_once_in_session` 的调用点）。
