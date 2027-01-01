# ADR-210：回填 ADR-015 / ADR-021 的「未做」条目（adr-001…022 全量对照收尾）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-208、ADR-209（同族前两批）、ADR-162 §5（该族记录）

## 1. 问题

ADR-209 §3 自立边界：「`adr-001…022` 未逐条对照」。本轮把它补完：扫 `adr-0[0-2]*`
（23 份）里含「未做/尚未/未实现」的 **6 份**（含上一轮已处理的 023/024），
逐条核实结果：

| 文件 | 条目 | 实测 |
| --- | --- | --- |
| `adr-015` | 「**`interrupted` 状态的全链恢复（AC-5 子要求）**：ADR 与两原型均未实现……AC-5 因此为「部分满足」」 | **已实现**：`SessionStore::recover_unfinished`（open 时自动调，`queued\|running ⇒ interrupted` + `mark_run` + journal 回写，幂等；`store.rs:977`）+ 测试 `run_lifecycle_and_recover_marks_interrupted` ⇒ 「AC-5 部分满足」的判定已不成立 |
| `adr-021` | 「Epic 指的那层：`SessionMessageDelta{ string text = 4 }` —— 是 daemon ↔ shell 的线协议，且 **daemon 侧自述未实现**」 | **已实现**：`run.rs:5838` 生产 `SessionMessageDelta`；且 proto 里那句「自述未实现」的注释**已随实现删除**（`grep 未实现 proto/*.proto` 零命中） |

**核实后仍成立（不动）**：

- `adr-026` / `adr-027` 的「TUI 内 `/approval <auto|ask|deny-bash>` 热切——未实现，按需另立」：
  实测 `/approval` **不在** `shell-tui/src/slash.rs::COMMANDS`（53 条），TUI 里也 grep 不到
  `/approval` 分派 ⇒ 表述准确。
- `adr-023`/`adr-024` 已在 ADR-209 处理（D-36/D-39/D-50 仍成立并已标注）。

## 2. 改法

只改表述、不动决策内容：已实现的条目划掉并写明「已实现 + 代码位置」；
`adr-021` 那句把「proto 注释自述未实现」改成「该注已随实现删除，现由 `run.rs:5838` 生产」。

## 3. 边界

- 仍是**人工核对**，无机械守卫（ADR-162 §5 试过：140 处命中、87 处误报）。
- **这一族到此扫完**：`adr-001…024`（23 份含关键字的已逐条对照）、
  `adr-025…209` 在 ADR-208/209 扫过 `adr-19*/20*`；中间 `adr-025…189` 的「未做」段
  在 ADR-162 那批扫过一轮。**不保证零剩余**（新 ADR 仍会写出新的「未做」段）。
