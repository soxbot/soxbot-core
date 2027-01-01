# ADR-209：回填 ADR-023 / ADR-024 的「未做」表（多条已实现）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-208（同族的上一批）、ADR-162 §5（该族的记录）

## 1. 问题

ADR-208 §3 自立边界：「本轮只扫了 `adr-19*/20*`，更早的 ADR 边界段未做全量复核」。
本轮扫 `adr-0*` / `adr-1*`（208 份里的 81 份含「未做/尚未/未实现」字样），
在 **ADR-023 / ADR-024 的差异表**里查到 **6 条已实现却仍标「未做」**：

| 条 | 原文 | 实测 |
| --- | --- | --- |
| ADR-024 **D-32** | 「语义跳跃未做（pi `ctrl+↑/↓`）」 | **已实现**：`doc.prompt_jump` + `Key::CtrlUp/CtrlDown/CtrlShiftUp/CtrlShiftDown`（`tui_session.rs:9150`），按渲染期快照的提问锚点跳 |
| ADR-024 **D-35** | 「`fullscreenScrollbar` / `fullscreenWheelScrollLines` / `tuiMode` 的配置面未做」 | **已实现**：三键在 `Config`（`config.rs:64-78`）+ `known_keys` + `json_schema`，TUI 真消费（`tui_session.rs:6735`） |
| ADR-024 **D-41** | 「双击/三击选词/选行未做」 | **已实现**：`Granularity::{Character,Word,Line}` + 连击状态机（`selection.rs:65-121`，`DOUBLE_CLICK_INTERVAL_MS`） |
| ADR-024 **D-44** | 「`copyOnSelect` / `fullscreenScrollbar` 等配置面未做」 | **已实现**：`fullscreenCopyOnSelect` / `fullscreenScrollbar` 在 `Config`（`config.rs:70-76`） |
| ADR-023 **D-13** | 「输入仍是单行 ⇒ 无 `shift+enter`/`ctrl+j` 换行」 | **已实现**：`Key::CtrlJ` + `(Enter, SHIFT) => Key::CtrlJ`（`backend.rs:80-294`，#156） |
| ADR-023 **D-23** | 「无 `mdCodeBlock` 的行内高亮」 | **已实现**：`highlight_line` + `syntax*` 配色（`highlight.rs:13-51`） |

**核实后仍成立（不动）**：D-36（`scrollbarHideDelayMs` 是常量、不可配）·
D-39/D-50（无 `followEnd` 配置键，行为固定）—— 已在该行补「仍成立」标注，
避免下次核对又重查一遍。

## 2. 改法

只改表述、**不动决策内容**：已实现的条目划掉并写明「已实现 + 代码位置」，
仍成立的补「仍成立（ADR-209 核对）」。

## 3. 边界

- 仍是**人工核对**，无机械守卫（ADR-162 §5 试过：140 处命中、87 处误报 ⇒ 不能做门禁）。
- 本轮扫的是 `adr-0*/adr-1*` 里含关键字样的 81 份；**`adr-2*` 只看了 19*/20*（ADR-208）**，
  更早的 `adr-001…adr-022` 未逐条对照（它们多为「已定方案」而非「差异表」）。
- 「差异表」这种形态（表里逐条写差异/状态）是本族最容易过期的，因为它密集记录了
  大量「当时未做」的条目；ADR-023/024 是最典型的两份。
