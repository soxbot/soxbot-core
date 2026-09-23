# Issue #94 — TUI 输入回路接通（真机走查发现）

> 根因/修法/AC 见 Issue 正文。发现：#91 R3 走查第一态（业主实机：仅待命行+光标，无法输入）。

## 落地（feat/94-tui-conversation-loop，`f5c225c`）
- backend：`read_input/InputOutcome`（永不产出 Submitted 的死设计）→ `poll_key`（poll 化非阻塞）+ `Key` 单键枚举；draw 增输入行渲染（缓冲+块光标）。
- main 循环：行编辑（Char 入缓冲/Backspace/Enter 提交）+ run_once 对话驱动（后台线程 + mpsc 事件通道 + Esc 级联取消）+ 审批桥（y/a/n 经 PromptHook）+ done 展示 1.2s 后 AckReturn 回 idle。
- runtime：`run_once`/`run_once_with_selected` 增 `on_ask: Option<PromptHook>` 审批钩子（-p 传 None，DenyBash 语义不变；TUI 传桥接闭包走 Interactive 模式）。
- PTY 真机冒烟（真云）：键入回显 ✅、7 态迁移（diag 实证 ReasoningDelta/TextDelta/Finished(Succeeded) 于 Thinking 态流转）✅、usage 旁路 ✅、Esc 清缓冲 ✅。

## 门禁
cargo test workspace 0 FAILED、clippy 0 告警、build 干净。tui_without_tty_fails_closed 语义保留（config 校验移至 Terminal::enter 之后）。

## 验收记录
（TC-3 = 业主重跑 7 态走查，即本 Issue 与 #91 R3 的联合验收）
