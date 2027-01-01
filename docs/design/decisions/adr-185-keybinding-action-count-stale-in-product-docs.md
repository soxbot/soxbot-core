# ADR-185：`keybindings` 动作数在 3 处文档仍写 20 项（ADR-180 只改了 schema 那份）

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-180（`keybindings-json.md` 补 10 个动作）· ADR-161 §2.2（同型复发：同一事实写两处只改一处）

## 1. 问题

ADR-180 把 `docs/schema/config/keybindings-json.md` 的动作表从 20 补到 **30**（与 `BindAction::parse` 的 match 臂数一致）。但**同一事实还在三处文档里**，仍是旧数 **20**：

| 位置 | 原文 |
| --- | --- |
| `docs/design/product/tui-alignment-pi-codex.md:58` | 「camelCase action **20 项**（转录/编辑器/滚动族）」+「action 面 **20/90**」 |
| `docs/design/product/tui-alignment-pi-codex.md:154` | 「**20 项** action、fail-closed」+「本仓 **20 项**聚焦转录/编辑器/滚动族」 |
| `docs/design/product/cli-surface.md:395` | 「**20 项** action、fail-closed」 |

实测：`BindAction::parse` 接受 **30** 个动作名（`keymap.rs:155`）。

## 2. 改法

三处数字改 30，并把族描述从「转录/编辑器/滚动族」补为「转录/编辑器/滚动/模型/选择器族」（本轮新增的 10 个里含 `modelSelect/modelNext/modelPrevious/thinkingCycle/promptPrevious/promptNext` 与 4 个滚动动作）。

保留不动：`docs/tasks/**` 里的两处（`fastlane.md:623`、`release-0.8.1.md:30`）—— 台账是**当时事实的历史记录**（2026-11-25 那次确为 20），按既有口径不回填。

## 3. 同型复发

这是 ADR-161 §2.2 记过的形态再来一次：**同一事实写多份文档，改一处不改其余**。本轮是 ADR-180 只动了 schema 那份，没扫 product 两份。

缓解手段仍只有「改这类事实时 grep 全仓同型表述」这一条**纪律**，没有机械守卫（数字类事实无统一真源，ADR-166 §5 已说明）。

## 4. 边界

只核了「keybindings action 数」这一条事实的其余出现处；其它 ADR-180/181 改过的数字（`midThreshold`、`imageAutoResize`）未做同口径全仓 grep（`imageAutoResize` 已查过 = 全仓只剩正确的 `images.autoResize`；`midThreshold` 在 `decision.md` 与 `docs/user/config.md` 两处都提到了）。
