# ADR-024：TUI 渲染模型换代（备用屏 + 自绘文档：**文档 → 视口 → 帧**）

- **状态**：accepted（业主 2026-10-08 明示「要改」+「开始实现」）
- **归属**：Epic [#142](https://github.com/soxbot/soxbot-core/issues/142)；本 ADR 记录 **DOC-1** 期
  （[#143](https://github.com/soxbot/soxbot-core/issues/143)）的决策与差异
- **修订**：
  - ADR-023 差异 **D-14**（历史块不可回溯重排）——**在 fullscreen 模式下已消解**（见决策 4）；
    regular 模式下仍成立（并保留登记）；
  - `#112` **P6a**（弃备用屏换原生 scrollback）——**不再作为唯一形态**：regular 保留该形态，
    fullscreen 回到备用屏 + 自绘（见决策 5）。

## 1. 问题（判定的事实）

1. regular 模式把渲染结果**写出去就定稿**（进终端原生 scrollback）：`ctrl+o`/`ctrl+t` 只能影响
   活动区与后续块，**已滚动上去的块永远不变**（ADR-023 D-14）；主题/宽度变化同理只影响新块。
2. 根因不是「没写代码」，而是**模型**：本仓没有「文档」这个可变状态，终端里的字节就是唯一真相。
3. pi 的做法（实测）：备用屏 + **自绘整屏** + 退出把 transcript dump 回主屏（来源见 §4）。
4. 自绘的代价：#112-P6a 当初怕「备用屏无 scrollback ⇒ 历史丢失」。**该顾虑已被 pi 的退出转写解掉**
   （决策 3）⇒ 二者不必二选一。

## 2. 决策

### 决策 1：渲染模型 = 文档 → 视口 → 帧（单向数据流）

- **文档**（`soxbot-cli::tui_document::TuiDocument`）是**唯一可变状态**；帧是纯函数输出；
  视口（`soxbot-shell-tui::viewport::Viewport`）只描述「看哪一段」。
- 重排（折叠 / 换宽度 / 换主题）**= 重算帧**，因此对**整份文档**生效，不分历史与当下。

### 决策 2：块的两类存法

| 块 | 存法 | 理由 |
| --- | --- | --- |
| `Tool` | **结构化**（name / args / ok / summary / duration_ms） | 折展与配色都要**重新渲染**本块 ⇒ 历史块也能变形态（D-14 正面解） |
| `Text` / `Thinking` | **源文本**（不是已渲染字符串） | 主题 / 宽度变化时重走 markdown 管线（AC-1-5） |

渲染**复用**既有的 `markdown::render_committed_block_colored` / `render::indent_output` /
`tui_style::barify` / `tool_render::render_block` ⇒ 同内容在两种模式下观感一致。

### 决策 3：备用屏 + 退出转写（`preserveScreen:false` 语义）

- 进屏：`?1049h` + **`?7l`（禁自动换行）** + `2J`/`H`。禁自动换行是**硬要求**：行宽由
  文档层保证（否则终端换行会让绝对行定位错位）。
- 整屏刷新：`?2026h` … `?2026l`（同步输出）包裹；**逐行差分**（只写变化行 + 清多余行）。
- 退出：先退屏（`?7h` + `?1049l`），再**逐行 dump transcript 回主屏**（`\r\n` + `\r ESC[2K` + 行，
  末尾 `\r\n`）⇒ 终端原生搜索 / 复制 / 回看在退出后照常可用。
- **dump 上限 = 屏高 × 200**（策略值，非实测值；24 行终端 ⇒ 4800 行），超出只 dump 尾部并打一行
  `… 前 N 行未打印（完整转写见 <journal>）`——转写不可能无限长，必须给个界。

### 决策 4：`ctrl+o` / `ctrl+t` = **文档级**折叠态

开关存在**文档**上（`TuiDocument::tools_expanded` / `thinking_hidden`），不是活动区上 ⇒
按一次键，**已归档的历史工具块也随重排**（fullscreen 下 D-14 消解）。
regular 模式沿用旧语义（并保留原文回显，注明「已滚动上去的块不再变化」）。

### 决策 5：缺省仍是 `regular`（缺省切换后置 **DOC-5**）

- fullscreen 的**滚动交互**在 DOC-2、**鼠标选择**在 DOC-4 ⇒ 链未齐备前翻缺省等于**主动制造能力回退**。
- 因此 DOC-1～DOC-4 期间 fullscreen 为**显式 opt-in**（`--tui-mode fullscreen`）；
  **regular 路径零改动**（`fullscreen` 判定一次，文档管线完全不参与）⇒ #141 行为逐字节保真。
- 这是对 Epic #142 DOC-1 行「含缺省切换」的**范围调整**，已在该 Issue 正文与收口评论中明示（业主可叫停）。

### 决策 6：视口独立成模块（滚动交互 = DOC-2）

`Viewport` 提供 `clamp`/`scroll`/`to_top`/`to_bottom`/`shift`/`window`：**贴底跟随**、
**手动上滚即脱离跟随**（新内容不抢视口）、**重排后按位移锚定**（`shift`）。
DOC-1 只接「贴底 + 窗口裁剪」；键位/滚轮/滚动条 = DOC-2。

## 3. 与 pi 的差异（登记）

| 编号 | 差异 | 说明 |
| --- | --- | --- |
| **D-24**（DOC-1） | **无滚动交互**（PageUp/Down / 滚轮 / 滚动条） | DOC-1 只贴底；键位与滚轮 = **DOC-2**；本轮不进产品承诺 |
| **D-25**（DOC-1） | 退出转写**封顶屏高 × 200**（pi 全量 dump） | 转写需有界；超出给一行提示（指向 journal） |
| **D-26**（DOC-1） | **无鼠标上报 / 选择 / `copyOnSelect`** | DOC-4；本轮不启用鼠标（不干扰终端原生选择） |
| **D-27**（DOC-1） | 只有 `Tool`/`Text`/`Thinking` 三类块；**notice 未单独结构化** | 斜杠/系统提示仍以文本块承载（它们在 fullscreen 里同样可重排，只是不能单独折叠） |
| **D-28**（DOC-1） | 无 OSC 133 zone 标记 | pi 用于终端集成（提示符区段）；本仓无该需求 |
| **D-29**（DOC-1） | 未做流式期间的**结构即时化**（仍「落盘时成结构」） | 与 regular 行为一致；流式结构重排待 DOC-3 评估 |
| **D-30**（DOC-1） | fullscreen 下活动区仍在**屏底**（文档窗口在上） | 与 regular 的「活动区跟随内容」不同；DOC-2 滚动落地后一并评估 |

> D-14 在 fullscreen 下**已消解**（决策 4）；regular 下仍成立。D-20（流式不重排结构）仍在。

## 4. 依据（pi 源码实测，2026-10-08）

来源：`$PI/dist/bundle/chunks/chunk-64GOPQSC.js` / `chunk-H33F2TZD.js`
（`$PI=/Users/liangbo/.pi/agent/install/releases/1.0.4/node_modules/@earendil-works/pi-coding-agent`）

| 事实 | pi 实现 |
| --- | --- |
| 备用屏 | `\x1b[?1049h` / `\x1b[?1049l`；进屏附带 `?7l` + 可选鼠标上报 + `2J`/`H` |
| 同步输出 | `?2026h` / `?2026l` 包裹整屏写 |
| 退出转写 | `afterTerminalStop({preserveScreen:false})` ⇒ 逐行 dump 行内容到主屏 |
| 退屏前切换 | `stopInteractiveTui()`：`switchTuiMode("regular")` + `renderNow()` 后停止 |
| 配置 | `tuiMode` 缺省 `fullscreen`；`fullscreenExitOutput` 缺省 `transcript`；`fullscreenScrollbar: auto/always/hidden`；`fullscreenCopyOnSelect`；`fullscreenWheelScrollLines` |

## 5. 影响与回滚

- **影响面**：仅 `shell-tui`（`screen`/`viewport`/`backend`）与 `cli`（`tui_document`/`tui_session`）；
  协议、核心、运行时**零改动**（纯呈现层）。
- **回滚**：不使用 `--tui-mode fullscreen` 即回到 #141 行为（regular 路径本轮未改一行）；
  如需彻底回退，删两个模块 + 摘掉 `paint_document` 分支即可（编译期自洽，无数据迁移）。
- **内存**：fullscreen 下文档持有会话全文（源文本 + 结构化工具块）⇒ 长会话内存随内容增长
  （与 journal 同量级）。DOC-5 评估是否需要按块流式丢弃。

## 6. 验证（DOC-1 已覆盖）

| AC | 证据 |
| --- | --- |
| AC-1-1 进/退屏序列 | `screen::tests::enter_sequence_bytes` / `exit_sequence_bytes`（字节级） |
| AC-1-2 退出 dump | `dump_transcript_bytes_and_sanitize` / `dump_transcript_truncates_with_notice` + 集成 `doc1_fullscreen_document_fold_and_dump` |
| AC-1-3 差分整屏 | `paint_frame_is_differential` / `paint_frame_places_cursor` |
| AC-1-4 历史块折叠 | `tui_document::tests::toggle_tools_refolds_historical_blocks` + 集成测试（展开态持续到结束） |
| AC-1-5 源文本可重渲染 | `width_change_rerenders_source`（同一文档换宽度 ⇒ 行数与断行变化） |
| AC-1-6 regular 保真 | `doc1_regular_mode_does_not_use_document_pipeline`（不碰文档管线）+ 既有 tui_session 全量测试 |
| AC-1-7 降级 | `strip_marks` 保守清洗 + `NO_COLOR` 下上游不产 SGR；非 TTY 仍走纯文本路径（未变） |
