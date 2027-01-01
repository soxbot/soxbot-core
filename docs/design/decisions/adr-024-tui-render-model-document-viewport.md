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

### 决策 5：缺省 = `fullscreen`（**2026-10-21 翻转，见 D-60**；翻转前后置 **DOC-5**）

- **原文（已废止）**：DOC-1～DOC-4 期间 fullscreen 为**显式 opt-in**（`--tui-mode fullscreen`），
  缺省保持 `regular`——理由：fullscreen 的滚动交互（DOC-2）/ 鼠标选择（DOC-4）链未齐备、
  且**无屏内搜索**（backlog#2 未落地）⇒ 翻缺省等于主动制造能力回退。
- **现状（D-60）**：两条否决理由**均已消解**（`ctrl+shift+f` 屏内搜索已落地；滚轮每事件
  0.5–2.5 ms，原 164 ms；选中即复制 OSC 52 已对齐）⇒ 缺省翻 `fullscreen`，与 pi / codex 一致；
  `regular`（inline 主屏 + 终端原生 scrollback）降为**显式 opt-in**。
- 这是对 Epic #142 DOC-1 行「含缺省切换」的**兑现**（曾以范围调整延后）。

### 决策 6：视口独立成模块（滚动交互 = DOC-2）

`Viewport` 提供 `clamp`/`scroll`/`to_top`/`to_bottom`/`shift`/`window`：**贴底跟随**、
**手动上滚即脱离跟随**（新内容不抢视口）、**重排后按位移锚定**（`shift`）。
DOC-1 只接「贴底 + 窗口裁剪」；键位/滚轮/滚动条 = DOC-2。

### 决策 7（DOC-2）：滚动交互**照 pi 键位表**，键位与滚轮都不自拟

| pi 绑定 | 键 | 本仓 |
| --- | --- | --- |
| `tui.altScreen.pageUp` / `pageDown` | `pageUp` / `pageDown` | ✅ 同 |
| `tui.altScreen.top` / `bottom` | `ctrl+home` / `ctrl+end` | ✅ 同 |
| `tui.altScreen.halfPageUp/Down`、`lineUp/Down` | **无缺省键** | ➖ 不绑定（同 pi 缺省：留空） |
| 滚轮 | 鼠标上报 + 加速器 | ✅ 同（见决策 8） |
| `tui.altScreen.previousPrompt` / `nextPrompt` | `ctrl+shift+up` / `ctrl+shift+down`（或 `ctrl+up/down`） | ❌ **D-32**（语义跳跃后置） |
| `tui.altScreen.search*` | `ctrl+shift+f` 等 | ❌ **D-31**（屏内搜索后置） |

整页步长 = `视口高 - PAGE_SCROLL_OVERLAP(4)`（pi 留 4 行重叠，**不是**整屏）。

### 决策 8（DOC-2）：鼠标上报 + 滚轮加速器 **1:1 移植**

- 上报序列**照 pi 分流**：`TMUX`/`ZELLIJ`/`STY` 或 `TERM` 以 `tmux`/`screen` 开头 ⇒
  `?1000h?1002h?1004h?1006h`（**不含** any-motion `1003`——多路复用层对它处理不一致）；
  其余 ⇒ `...+?1003h`。退屏 `?1006l?1004l?1003l?1002l?1000l`，**在 `?7h` 之前**。
- 滚轮行数 = pi `WheelScrollAccelerator`：`lines="auto"`（缺省）时，若平台是「终端自身会加速」
  （**macOS 本地、非 SSH**）⇒ **恒 1 行**；否则同手势（同向、间隔 ≤ 200 ms）内按平均间隔
  EWMA 提速：`clamp(1..6, 100/avg_gap) + 余量`，`< 5 ms` 视为抖动不计。数值档夹 `1..=100`。
- **Alt + 滚轮 ×5**（pi `ALT_WHEEL_SCROLL_MULTIPLIER`）。

### 决策 9（DOC-2）：滚动条 = pi 几何 + `auto` 可见窗口（**覆盖**右列，非预留）

- 可见性：`auto` = **内容溢出** 且 **近 1 s 内滚动过**（pi `scrollbarHideDelayMs = 1000`）。
- 几何：`track = 视口高`；`thumb = max(min(2, track), min(track, round(track² / content)))`；
  `thumb_top = round(scroll_top / max_scroll_top × (track - thumb))`。
- 字形/色：滑块 `┃`（活动 `█`）、轨道 `│`；滑块 `ESC[37m`、轨道 `ESC[90m`（pi 同款）。
- **覆盖**最后一列（`wrap_ansi` ANSI 感知裁剪 + 补位 + `ESC[39m` 收尾）⇒ **不改折行宽度**，
  不会因滚动条一出一没而整屏重折。
- **重排策略（#142 DOC-3 依 pi 源码实测修订）**：pi `ScrollView.updateLayout(contentHeight,
  viewportHeight)` 的口径是「**跟随尾部 ⇒ `currentScrollTop = maxScrollTop`；否则只
  `max(0, min(scrollTop, maxScrollTop))` 夹紧**」——
  ⚠️ **本 ADR 原写的「按位移锚定」（`Viewport::shift`）是自拟语义，已撤回并删除该 API**；
  现在本仓只用 `Viewport::clamp`（= 上述两者），宽度 / resize / 主题 / 折叠**全走这一条**。

### 决策 10（DOC-4，第一片）：文本选择锚在**文档坐标**，高亮用**反显**，复制用 **OSC 52**

| 口径 | pi 实测 | 本仓 |
| --- | --- | --- |
| 选区坐标 | `{scrollView,row,col}`（取文本读 `box.scrollContentLines`）⇒ 滚动/重排后跟**内容**走 | `Spot { line, col }`（文档行号 + **可见列**） |
| 手势 | `button&3`；左键 + 释放（SGR `m` ⇒ `button===3`）；`(button&32)!==0` = 拖动 | 同（接线片实现） |
| 点击 vs 拖动 | 拖动 = 按下期间收到 **motion**（无条件置位）；释放时 `!dragged && 同格` ⇒ **点击不复制** | 同（`Release::{Idle,Click,Selected}`） |
| 高亮 | **反显** `ESC[7m`，区间内**每个 SGR 后重申** `7m`，离开 `ESC[27m` | 同（`selection::highlight`，测试逐字节锚定） |
| 复制 | **OSC 52**：`ESC]52;c;{base64}BEL`；编码后 **> 100000 字符则拒绝** | 同（`MAX_OSC52_ENCODED_LENGTH`，拒绝 + 提示，不截断） |
| 触发 | 释放时且发生过拖动；`copyOnSelect` **缺省 true** | 同（缺省 true） |
| 滚动条按下 | 滑块上 `grab = y - thumbTop`；轨道上 `grab = thumbHeight/2` + **先跳转**（中心对齐指针） | 同（`scroll::scrollbar_press`） |
| 滚动条拖拽 | `thumbOffset = clamp(y - trackTop - grab, 0, maxThumbOffset)`；`scrollTop = round(ratio × maxScrollTop)`；`maxThumbOffset = 0 ⇒ 0` | 同（`scroll::scrollbar_drag_scroll_top`，四角边界逐值锚定） |

### 决策 11（DOC-5）：`resume` 时**从 journal 回放**重建文档（等价 pi 重建 transcript）

- 数据源 = **journal**（`~/.soxbot/sessions/<id>.jsonl`）：消息（`MessageRecord`）与事件
  （`EventRecord`）**共用会话内单调 `seq`** ⇒ 按 `seq` 归并即真实时序。
- 映射：`User` 消息 ⇒ `tui_style::bar`（**与实时提交同一渲染**）；`Assistant`/`System`/`Tool`
  消息 ⇒ 文本块（存源文本）；`tool.call.started` ⇒ 工具块（执行中）、`tool.call.finished` ⇒
  补全（TUI-1 起结果/耗时随事件落盘 ⇒ 回放能还原工具块形态）；其它事件忽略。
- 触发点：**启动即回放**（`--resume <id>` / `--continue`）与斜杠 `/resume <id>`；**regular 不动**
  （历史本就在 scrollback）。回放后**钉底**（看最近，与 pi 缺省 `followEnd` 一致）。
- journal 读不到 ⇒ **如实提示失败**（不冒充已回放）。

### 性能实测（ADR-024 **D-38** 的量化）

| 规模 | `render_lines(120)` |
| --- | --- |
| 500 块 | **2.49 ms** |
| 10 000 块 | **53.6 ms** |

≈ **5.4 µs/块、线性**（**无虚拟化**，且当前**每帧无条件重渲染**）⇒ 典型会话可接受；**万块级会卡**
⇒ **DOC-6 先做脏标记/行缓存再翻缺省**（否则给长会话制造能力回退）。

### 决策 12（DOC-6）：**帧级行缓存** + **缺省翻转到 `fullscreen`** + 全屏配置面（照 pi）

| 项 | 决策 |
| --- | --- |
| **行缓存**（消 **D-38** 的每帧成本） | `RowCache` 失效键 = `(文档版本, 宽度, home, 呈现态版本, 色觉开关)`；`TuiDocument` 每处改动 +1 版本，`tui_theme::revision()` 在主题/色彩模式变更时 +1 |
| **实测** | 万块**冷帧 47.4 ms → 命中帧 0.001 ms**；500 块命中帧亦 ≈ 0 |
| **缺省模式** | **`fullscreen`**（备用屏 + 自绘文档 + `leave_dump`；**ADR-024 D-60**，2026-10-21 业主裁定翻转 ⇒ 与 pi/codex 缺省对齐）。历史：DOC-6 照 pi 翻 `fullscreen` → 2026-10-08 业主改回 `regular`（自带滚动不跟手、且无法检索转录）→ 2026-10-18 再确认 → **2026-10-21 翻回 `fullscreen`**（两条理由均已消解：`ctrl+shift+f` 屏内搜索落地、滚轮 1.0–2.5 ms）。`regular` 为**显式 opt-in**（`--tui-mode regular` / `config.tuiMode`）。未知值**落缺省值**（D-60 裁定 A） |
| **归并优先级** | `--tui-mode` > `config.json: tuiMode` > 缺省（`fullscreen`）；逃生舱 `--tui-mode regular` = #141 行为 |
| **配置面**（照 pi 同名键） | `tuiMode`；`fullscreenScrollbar` = `auto`(缺省)/`always`/`hidden`；`fullscreenWheelScrollLines` = `auto`(缺省)/数值(夹 1..=100)；`fullscreenCopyOnSelect` = 缺省 **true** |
| **开终端前只窥视 `tuiMode`** | 模式决定终端进入方式，而 config 的**完整校验/报错路径**必须在终端之后（既有契约：无 tty ⇒ 「终端初始化失败」exit 1）⇒ `args::peek_tui_mode()` **只读不校验**，真校验仍归 `Config::load` |

⚠️ **D-38 只算「部分消解」**：缓存消掉的是**空闲帧**成本（47 ms → 0.001 ms）；**内容变化帧**仍需
全量 O(文档) ⇒ 流式期间每帧都变 ⇒ **万块级会话仍会卡**。**真解 = pi 的可视区虚拟化**（保留）。

### 决策 13（2026-10-20 P0/P1）：内联档渲染恢复 + 滚动条 hover + 终端感知加速

背景：业主实测「启动后输入任何东西都没反应」（P0）与「fullscreen 滚动条非常慢、根本无法使用」（P1）。
逐项结论与证据见总账 [`tui-alignment-pi-codex.md`](../product/tui-alignment-pi-codex.md)（含 pi 真源逐参数对账）。

| 项 | 决策 |
| --- | --- |
| **P0：缺省（`regular`）模式渲染整支恢复** | `#166-block`（66f599b）为消除「两个 stdout 写者」删掉了主循环里 regular 的 `draw` **与** `commit` 两支（当时缺省已翻 fullscreen）；`03b1b41` 又把缺省翻回 regular ⇒ 首帧之后活动区永不重绘、输出永不落 scrollback。**修法**：主线程写出口收为 `Sink`（直写/缓冲二态）+ `emit`，`draw`/`commit`/`on_resize` 产出自带行定位/清行的完整序列后**交给渲染线程写出**（补回 #166-render-thread「stdout 单一写者」不变量）；`RenderPayload.screen_lines` 改 `Option`（regular 载荷不得过 `paint_frame` 整屏差分）；渲染链抽 `render_regular_to_scrollback` 与 resize 回放**同源**。 |
| **P1-a：滚轮/翻页键的取数路径** | 该分支原先调 `doc.render_lines()`（**无缓存全量重渲染**，1763 blocks / 16075 行实测 **164 ms/次**），鼠标分支却用缓存版 `rows.lines()` ⇒ 每枚滚轮键付 164 ms（一次一格），且事件间隔被拉到 >100 ms ⇒ pi 的自适应加速（`REFERENCE_GAP_MS=100`）**永远起不来**（双重伤害）。改用缓存版（p50 18 µs）。 |
| **P1-b：滚动条 hover** | `auto` 档可见性补 **hover / 拖拽**（pi `scrollbarActive` 会取消隐藏定时器）、活动态（粗滑块）改为**只由 hover/拖拽**决定；新增 `Key::MouseMove`——此前 `MouseEventKind::Moved` 被丢成 `Key::Other`，开着 `?1003h` any-motion 却永远没有 hover ⇒ 指针还没到最右列滚动条已淡出（**收口 D-33/D-46**）。 |
| **P1-c：终端感知的加速判据（**有意偏离 pi**，见 D-54）** | pi 的 `terminalAcceleratesWheel()` 只判 `macOS && !SSH`，隐含「本地 macOS 终端会替应用加速」；kitty / Ghostty / VS Code / Alacritty / WezTerm / Hyper 在鼠标上报模式下每档只发一个事件 ⇒ `auto` 恒 1 行/事件。新增命知终端列表（`TERM`/`TERM_PROGRAM` + `KITTY_WINDOW_ID`/`GHOSTTY_RESOURCES_DIR`）⇒ 这些终端走 pi 的自适应加速器；**其余终端行为与 pi 完全一致**。 |
| **量化** | 每事件延迟 **164 ms → 0.5–2.5 ms**；位移 A/B：无终端信息 **1.0 行/事件（pi 一致）**、Ghostty/kitty **3.0 行/事件**；滚动条 hover 端到端（初始隐藏 → hover 出 `█` → 离开 1.6 s 淡出）。守卫均做**变异验证**（掐掉修复即红）。 |
| **缺省模式取值** | **已裁定：缺省 `fullscreen`（2026-10-21 翻转，见 D-60）**。依据：两条旧否决理由均已消解——① 备用屏档的 pi `ctrl+shift+f` 屏内搜索**已落地**（总账 §6 backlog #2 收口，D-31/D-56）⇒ 不再是「内联档能终端搜索而备用屏不能」的净损失；② 自绘滚动已跟手（滚轮每事件 1.0–2.5 ms，P1 前 164 ms）；③ 选中即复制（OSC 52）已对齐。`regular` 降为显式 opt-in（`--tui-mode regular` / `config.tuiMode`），终端原生 scrollback 能力仍在。**回退**：`TUI_MODE_DEFAULT` 改回一行 |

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
| **D-31**（DOC-2；**2026-10-20 backlog#2 第一片收口**） | 屏内搜索 | 已实现：`ctrl+shift+f` 开/关、`enter`/`ctrl+g` 下一个、`shift+enter`/`ctrl+shift+g` 上一个（回绕）、`esc` 关；跨行语料 + 空白折叠 + 大小写不敏感；主题 token `searchMatchBg`/`searchMatchText`（表里本来就有）。**剩余细节差异见 D-56** |
| **D-32**（DOC-2） | ~~**语义跳跃未做**（pi `ctrl+↑/↓` = 上/下一条用户消息）~~ → **已实现**：`doc.prompt_jump` + `Key::CtrlUp/CtrlDown/CtrlShiftUp/CtrlShiftDown`（`tui_session.rs:9150`），按渲染期快照的提问锚点跳 | 已做（2027-01-01 核对，ADR-209） |
| **D-33**（DOC-2；**2026-10-20 P1 收口**） | 滚动条**活动态字形**·**可见性**口径 | P1 前：活动态只在「近 1 s 滚动过」内、可见性无 hover ⇒ 指针够不到；P1 后：可见性 = `最近滚动 \|\| hover \|\| 拖拽`，活动态 = `hover \|\| 拖拽`（pi 同口径） |
| **D-34**（DOC-2；**DOC-4 已实现，本条过时**） | 滚动条**拖拽 / 点轨道跳转** | DOC-4 已落地（`scrollbar_press`/`scrollbar_drag_scroll_top` 1:1 移植 + 真机 PTY 实测：点轨道跳底、拖拽按比例跳）；2026-10-20 核对定为本条已过时 |
| **D-35**（DOC-2） | ~~`fullscreenScrollbar` / `fullscreenWheelScrollLines` / `tuiMode` 的**配置面**未做~~ → **已实现**：三键均在 `Config`（`config.rs:64-78`）+ `known_keys` + `json_schema`，TUI 真消费（`tui_session.rs:6735`） | 已做（ADR-209） |
| **D-36**（DOC-2） | `scrollbarHideDelayMs` 固定 1000 ms（不可配） | 仍成立（`scroll.rs:22` 常量；未做成配置键）——ADR-209 核对 |
| **D-37**（DOC-2） | 半页（`halfPage*`）/ 逐行（`lineUp/Down`）**不绑键**（pi 亦无缺省键） | 不为差异，仅登记：与 pi 缺省一致 |
| **D-38**（DOC-3；**DOC-6 部分消解**） | **每帧全量重渲染**（O(文档)），pi 为**可视区虚拟化**（O(视口)）。DOC-6 加**帧级行缓存** ⇒ 空闲帧 47.4 ms → **0.001 ms**（万块）；但**内容变化帧仍全量**（流式期间每帧都变） ⇒ **万块级会话仍卡** | **真解（视口窗口化）保留为后续项** |
| **D-39**（DOC-3） | pi 的 `followEnd` / `followSuppressedAtEnd` **配置面**未做（本仓固定「缺省跟随；滚回底部即恢复」） | 仍成立（无 followEnd 配置键；行为固定）——ADR-209 核对 |
| **D-40**（DOC-3） | pi 的**主题文件热加载 / 逐 token 覆盖**未做（本仓 `/theme` 只切内建/`themes/*.json` 整套）；另：**纯正文不带 SGR**（用终端缺省前景色）⇒ 换主题对纯正文无可见差异 | 后置（后者为设计取舍，非缺陷） |
| **D-41**（DOC-4） | ~~**双击/三击选词/选行**（pi `selectionGranularity`）未做~~ → **已实现**：`Granularity::{Character,Word,Line}` + 连击状态机（`selection.rs:65-121`，`DOUBLE_CLICK_INTERVAL_MS`） | 已做（ADR-209） |
| **D-42**（DOC-4） | 拖动到视口边缘的**自动滚动**（pi 50 ms 定时 `autoScrollSelection`）未做 | 后置 |
| **D-43**（DOC-4） | 复制**回退链**：pi 在 OSC 52 不可用/远程会话时回退 `pbcopy`/`xclip`/`wl-copy`/WSL 剪贴板；本仓已收口——`shell-tui::clipboard` 分层回退链（原生优先、OSC 52 兜底：远程 SSH/mosh、headless、WSL+Windows Terminal），pi `clipboard.js` 1:1 移植；同时修正「`write_clipboard` 恒真 ⇒ OSC 52 失败谎报成功」缺陷 | 已实现（2026-11-04 收口） |
| **D-44**（DOC-4） | ~~`copyOnSelect` / `fullscreenScrollbar` 等**配置面**未做~~ → **已实现**：`fullscreenCopyOnSelect`/`fullscreenScrollbar` 均在 `Config`（`config.rs:70-76`） | 已做（ADR-209） |
| **D-45**（DOC-4） | 选区跨行末列按**可见列**对齐（pi 用 grapheme cell 范围 ⇒ 组合字符可能差一格） | 后置 |
| **D-46**（DOC-4） | 滚动条 hover 态只按鼠标位置判定（pi 还有 overlay 命中 / `pressedUrl` 等交互） | 后置 |
| **D-47**（DOC-4） | 复制提示**落会话文本流**（`ⓘ 已复制 N 字符到剪贴板（OSC 52）`）；pi 是**浮层 + 超时**（`flash`） | 后置（浮层机制另立） |
| **D-48**（DOC-5） | 图像消息回放为**一行占位文本**（本仓不渲染位图） | 后置 |
| **D-49**（DOC-5） | **思考块不持久化** ⇒ 回放无思考块（pi 会话文件含 thinking） | 后置 |
| **D-50**（DOC-5） | 回放后钉底；pi 的 `followEnd` 配置面未做 | DOC-6 |
| **D-51**（DOC-5） | 回放**全量重建**（长会话首屏慢），无增量/分页 | 后置 |
| **D-52**（业主裁定） | **缺省渲染模式 = `regular`**（与 pi 缺省 `fullscreen` **不同**）：业主实机实测「自带滚动不跟鼠标滚轮/系统滚动、很慢」⇒ 高频刚需（原生滚动/搜索/复制）优先。**2026-10-20 追认**：依据改写为「备用屏档无屏内搜索（D-31 未落地）⇒ 切 fullscreen 是净损失」；**翻转触发点 = D-31（屏内搜索）落地并 PTY 验证通过** | **已被 **D-60** 取代（2026-10-21）**：触发点已满足 ⇒ 缺省翻 `fullscreen`。本条保留为历史依据 |
| ~~**D-53**~~（**已撤回**：非差异） | 全屏滚轮「每事件 1 行」= **pi 同口径**（pi 源码实测：`WheelScrollAccelerator` 构造 `accelerate=!terminalAcceleratesWheel()`，`terminalAcceleratesWheel()` = `darwin && 无 SSH_*` ⇒ **macOS 本地 `next()` 恒返回 1**；Linux/SSH 才按连滚间隔提速 ≤6 行）。本仓为 1:1 移植（`shell-tui/src/scroll.rs`）。**要更快不必偏离 pi**：`fullscreenWheelScrollLines`（`auto` 缺省／`1..=100`，pi 同名键同夹取）。⚠️ **2026-10-20 P1 追加**：该「pi 同口径」只在**终端确实替应用加速**时成立；对 kitty / Ghostty 等不成立的终端，本仓**有意偏离**（见 **D-54**） | **非差异（终端感知部分见 D-54）** |
| **D-54**（2026-10-20 P1，**有意偏离 pi**） | **滚轮加速判据「终端感知」**：pi 的 `terminalAcceleratesWheel()` 只判 `macOS && !SSH`，隐含「本地 macOS 终端会把系统加速过的增量逐行吐给应用」（Terminal.app / iTerm2 成立）；但 **kitty / Ghostty / VS Code / Alacritty / WezTerm / Hyper 在鼠标上报模式下每个档位只发一个事件** ⇒ `auto` 档恒 1 行/事件。本仓扩展为：命知上述终端（`TERM`/`TERM_PROGRAM` + `KITTY_WINDOW_ID`/`GHOSTTY_RESOURCES_DIR`）⇒ 视为**不加速** ⇒ 走 pi 的自适应加速器；**其余终端保持 pi 原判据与行为不变**。理由：pi 判据的语义是「终端已加速 ⇒ 不得再迭加」（双倍加速会发飘），只有在**确定不加速**时才启用；偏离面最小、可逐一列举、有单测钉住 | 恢复路径：只删 `terminal_is_known_non_accelerating()` 的命中列表即可回退到 pi 原判据 |

| **D-55**（2026-10-20 backlog#1，**超出 pi**） | **主动启用 kitty 键盘协议**（`DISAMBIGUATE_ESCAPE_CODES`，`CSI > 1 u` / 退屏 `CSI < 1 u`）：pi 只**被动解析** CSI-u、不推送标志 ⇒ 传统编码下 `shift+enter` 与 `enter` 同为 `\r`（不可区分）。本仓推送后 `shift+enter` = `CSI 13;2u` ⇒ `KeyCode::Enter` + SHIFT ⇒ **插换行**（pi `tui.input.newLine`）。不查询终端能力（避开 stdin 竞争）；逃生开关 `SOXBOT_NO_ENHANCED_KEYS=1` | 回退：不推送标志即回到旧行为（`shift+enter` 仍当提交）；解码回归由 `backlog1_shift_enter_is_newline_not_submit` 钉住 |

| **D-56**（2026-10-20 backlog#2；**同日 D-56 主体收口**；**残余 2026-10-22 M2 清零**） | 搜索框：框内硬件光标、`↑/↓` 键位提示、可点击/hover 上下按钮**均已实现**（按钮列区间与渲染同源）。~~**残余**：查询字段不是完整 Input~~（**2026-10-22 M2 已落地**：查询字段换 `LineEditor` 同源——按词删/撤销/kill ring/框内光标移动/空查询 placeholder）。另两处：**非 ASCII 段的列换算本仓优于 pi**（pi 高亮整段、本仓按宽度精确换算）；**匹配算法**用单调 span 游标（首版每匹配重扫 ⇒ 单字符查询 release 4.6s → 修正后 1.8ms） | ~~残余低优先~~**已清零**；另两处为**有意优于 pi** |

| **D-58**（2026-10-20 渲染对齐片） | **块 idiom —— 已对齐 pi（收口）**：`push_user_block` = pi `UserMessageComponent`（`Markdown(text, padX=1, padY=1, {fg:userMessageText, bg:userMessageBg})`：无 `❯` badge、左 1 列 padding、上下各 1 行**块体空行**、每行 bg 铺满）；`push_thinking_block` = pi `assistant-message.js`（`Markdown({color:thinkingText, italic:true})`：**无 badge、无块背景**——pi 主题表无 `thinkingBg`）；`open_block`（**流式未提交块**）同步去 badge，消除「流式带 badge、提交后消失」。工具块早在 #136 TUI-4 即为 pi 形态（`Box(1,1,bg)` + 1 列缩进 + `bold(toolTitle)`，**无 badge**）。**降级档**：`NO_COLOR`（`enabled()==false`）时 user/流式块回落 badge 形态——无色时 `❯`/`…` 是唯一的角色信号。**保留差异**：①思考**时长**（pi 无）只在 `ctrl+t` 折叠标签（`思考 (3.2s)`）里显示，可见时不占正文；②折叠标签文案本地化为 `思考`（pi 默认 `Thinking...`）；③pi 的 `paragraph` 也补段后空行，本仓逐行渲染**无法**区分「段落续行」与「新段落」⇒ 段后空行仍由源文本承担（结构块已按 pi 口径补，见 `pi_block_spacing_and_hr_cap`） | 块背景 token 与 pi 同表（`userMessageBg`/`customMessageBg`/`toolPendingBg`/`toolSuccessBg`/`toolErrorBg`）⇒ 形态对齐后**视觉同构**；变异验证见 `pi_block_idiom_user_thinking_and_degradation`（掐掉 pi 分支 ⇒ 守卫变红）；PTY 实测：`❯` 渲染件 0 处（2 处均为会话内容自述）、`userMessageBg` 行 5173 行且 5065 行 padX=1、工具块 bg 10081 行 |
| **D-57**（2026-10-20 item 3） | **按词移动/删除的「词」边界**：pi 用 `Intl.Segmenter`（word granularity，**中文按词典分词**）+ `PUNCTUATION_REGEX`；本仓用**字符类等价**（空白 / ASCII 标点 / 其余）⇒ **整个汉字串算一个「词」**（pi 会按词切）。ASCII 场景两者一致 | 登记的已知差异；若需中文按词切，后置（需词典/断词依赖） |
| **D-59**（2026-10-21 业主实测；Epic #112） | **commit 路径的折行义务（缺陷修复）**：`render_committed_block_colored` 的**兜底分支**（非 markdown 普通行）与**代码块行**原先**原样 push、不折行**；而 **regular 模式 autowrap 是开的**（只有 fullscreen 发 `?7l` 禁自动换行）⇒ 超宽行被**终端自己折行**：行尾多出换行 + 内容错位 + 块间幻影空行（业主口径：「前面有空格的输出 ⇒ 行尾多一个空格并换行 / 有背景显错位 / 行间有空行」）。判定根因：`is_markdown_line`/`has_inline_marker` 对「**前导空格 + 无标记的普通行**」均为 false ⇒ 必走兜底。修法：新增 `wrap_if_overwide`（行宽合规 ⇒ **逐字节原样**、超宽 ⇒ SGR-aware `wrap_ansi`），应用于上述两条**文本保真**分支；**已着色 / 预铺满 bg 的行不动**（`paint_bg_line` 行本就满宽，切开会破背景）。**教训**：regular 模式下「行宽由文档层保证」这条 D-3 要求，对**保真分支**也必须成立 | **已修**。守卫 `markdown::tests::committed_block_wraps_plain_and_code_lines`（含前提断言 + 合规行逐字节不变）；**变异验证**：掐掉修复 ⇒ 守卫红（报「普通行不得超宽」）。**PTY 同 harness 前后对照**（mock provider，canned 行 154 列 / 30×100）：修复前写段 **160 列**（超出 60 列 ⇒ 终端折行）→ 修复后 **0 条内容超宽写段** |
| **D-61**（2026-10-28 业主裁定「方案 A 开始迭代」） | **块间间距定案——「恰好一个空行」归一**：①文档路径（`tui_document` 两入口 `render_lines`/`render_lines_cached` 同口径）非首块且前块尾非空行 ⇒ 垫 1 空行、前块尾已空行 ⇒ 不垫（**不叠双**——「输出之间都有空行」历史缺陷的根因就是块边界各自补、叠成 2–3 行）；②sb 路径新增 `StreamBuffer::push_block_separator`（空缓冲不动 = 首块无顶部留白 #160 同口径；幂等），`flush_live` 工具块前统一调用（此前工具块前无间隔）；③缓存命中块同样垫行（垫行属「块间」不属块缓存行 ⇒ 首渲/命中/全量三路径行集合同构，守卫钉死）。**架构不变**：仍为「提交 + 活动区」regular / 全文档重渲 fullscreen 双档，未翻缺省 | **已实现**。守卫 `tui_document::block_spacing_exactly_one_blank_line_at_boundaries` + `render::block_separator_exactly_one_blank_line`；变异验证 ×2（掐文档垫行 ⇒ 红 / 掐 sb 幂等早退 ⇒ 红）。**登记**：D-14 在 regular 档长期保留（ADR-023 同日裁定），不做 pi 式全文档重渲缺省翻转 |
| **D-62**（2026-10-28 方案 A 第 4 条交付） | **fullscreen 自动化 E2E 缺口收口——虚拟终端断言**：fullscreen 走备用屏（`?1049h`），字节流混定位/清行序列 ⇒ **不可 grep**——此前 fullscreen 档只有 manual 走查 + `MockBackend` 单测，无真二进制自动化（regular 有 `case-tc-ac12-mock-hang.sh` 的 PTY 面，fullscreen 无）。**方案（借鉴 codex-rs dev-deps `vt100` 的虚拟终端断言，零依赖自写）**：`tests/e2e/vt100-replay.py` 最小 VT100/xterm 回放器（CSI CUP/ED/EL/光标/SGR 忽略/OSC 吞掉/alt-screen 双缓冲/DECAWM/东亚宽字符 2 列）把字节流回放成屏幕文本；`mock-provider.py` 新增 `canned` 正常 SSE 场景；`case-tui-fullscreen-vt100.sh` PTY 钉 24×80（`termios.TIOCSWINSZ` 符号名——macOS/Linux 裸值不通用）+ `LC_ALL` 钉 zh + 真实 soxbot 缺省 fullscreen，**8 断言**（协议面 `?1049h`/`?1049l` + 自绘屏用户回显/思考头行/思考正文/正文/交付契约/状态栏 + 退出 dump 转录） | **已实现**（`aba64f1`）。变异验证 ×2：EL 掐掉 ⇒ 真实流终帧不变（本仓重绘 =「CUP 定位 + 覆盖写」，EL 非敏感点，如实登记）；**CUP 掐掉 ⇒ 6 屏幕断言全红 rc=1**。同批顺手收口存量缺陷：`case-tc-ac12-mock-hang.sh` TUI 面未钉 locale（调用环境 en ⇒ TUI 英文渲染 ⇒ grep 中文必红），钉 `LC_ALL=zh_CN.UTF-8` 修复。调度：`e2e.sh --vt100` + self-check 登记 |
| **D-63**（2026-10-28 业主需求「测试套件：所有段落按 mock 数据渲染一遍供人眼验证」） | **渲染画廊 `--render-gallery`**：一条命令把文档管道全部段落类以内置 fixture 走**真实** `TuiDocument`/`render_block` 管道渲染（非快照回放）——18 节：markdown 全结构 / 普通文本 / 思考可见+折叠两态 / user / 12 类工具名（bash/fetch/fs_read/fs_write/fs_edit/fs_patch/fs_list/search_find/search_glob/search_grep/git/web/MCP 兑底）/ 三态×折叠展开矩阵；分节头中性 ASCII（工具输出非产品串，不进 i18n 棘轮）；fixture 样本（含 CJK）经 `include_str!` 数据文件装载（源码零 CJK，扫描面外）。**顺带修复（画廊首跑暴露的存量缺陷 ×2）**：① `syntax_colors()` 无视 `enabled()`/`NO_COLOR` ⇒ 生产 TUI 的 markdown 语法色在 NO_COLOR 下照发真彩码（触降级红线）——修为吃 `enabled()` 开关（`SyntaxColors::default()` 空码档），默认档输出 ≡ NO_COLOR 档逐字节；② D-61 尾空行判定 `visible_cols(last)==0` 把全空格 padY 行当非空 ⇒ user 块边界 3 连视觉空行（超 D-61 自家 ≤2 上限）——加 `tail_blank`（非 ESC 字符全空白即视觉空行）两入口同口径。`--color` 为**测试模式豁免**（业主拍板）：显式 `set_enabled(true)` 出真彩/背景档供人眼验色 | **已实现**。e2e `case-render-gallery.sh` 18 断言（结构/锚点/降级逐字节/宽度剥 ESC 计列 ≤82）+ `e2e.sh --gallery` + self-check 登记；**变异验证**：担 GALLERY 哨兵 ⇒ 13 断言红 rc=1。**兼容性（L2）**：`lib.rs` 新增公开模块 `render_gallery` + `Command::RenderGallery` 子命令——**纯增量**，不改既有命令/输出/退出码语义；`--render-gallery`/`--color` 为新旗标（AC-9 帮助面已登记三语键）；无 schema/协议面变化 |
| **D-60**（2026-10-21 业主裁定「开始 A」） | **缺省渲染模式翻转为 `fullscreen`**：`args.rs::TUI_MODE_DEFAULT` 由 `"regular"` → `"fullscreen"`；`regular` 降为显式 opt-in（`--tui-mode regular` / `config.tuiMode`）。**未知值口径（裁定 A）**：`config.tuiMode` 的未知值**落缺省值**——旧口径「未知值一律落 `regular`（安全方向：备用屏是退化方向）」的前提随翻转已不成立；`--tui-mode 乱写` 仍是**解析期 fail-loud**（走不到回退）。**依据**（总账 §5.1 预设的翻转触发点已满足）：① 屏内搜索 `ctrl+shift+f` 已落地（D-31/D-56）⇒ 当年「备用屏无法检索转录」不再是事实；② 滚轮每事件 **1.0–2.5 ms**（P1 后；PTY 8/8 有反应）⇒ 当年「自绘滚动不跟手（164 ms）」已消解；③ 选中即复制（OSC 52）已对齐 ⇒ 与 pi（`tuiMode` 缺省 `fullscreen`）/ codex（缺省备用屏）**缺省取值对齐** | **已实现**。守卫 `args::tests::cli7d_every_flag_parses_on_the_right_faces`（缺省名、`effective(None)`、config 显式回 `regular`、未知值落缺省）；**变异验证**：常量改回 `regular` ⇒ 守卫红（`left: "regular" right: "fullscreen"`）。**PTY 实测**（真二进制 / 30×100）：缺省启动即 `?1049h` + `?7l`、`ctrl+shift+f` 出搜索框、滚轮 8/8（1.0–2.5 ms）、`ctrl+c` 退出见 `?1049l` + dump transcript（853 B）、`--tui-mode regular` 全程无 `?1049h`（逃生通道完好）。**回退**：常量改回一行 |

| **D-64**（2026-11-09，**#177 T2**；总账 backlog #1 主体收口） | **键位可重绑定落地**：`$SOXBOT_HOME/keybindings.json`（单一根，工作区级不设）——**覆盖先行 + 默认表兜底**；键串 `[modifier+…+]<key>`（修饰符 ctrl/shift/alt + 单字符或命名键，大小写归一）→ **20 项 camelCase action**（搜索 3 / 折叠 2 / 换行 1 / 滚动 4 / 编辑器 10，`BindAction::to_key` 单点映射到主循环 `Key`）；匹配为**精确三元组**；**fail-closed**：文件存在但非法 ⇒ 逐条错误定位到键串或动作名后 exit 1（不静默回默认表），文件不存在 = 纯默认表。**登记差异**：action 命名收敛 camelCase（非 pi 点分 `tui.altScreen.pageUp` 形式）——**有意偏离**；`/hotkeys` 显示面未同步（仍静态文案），**残余留总账 backlog #1** | 机制真源：`shell-tui/src/keymap.rs`（`KeySpec`/`BindAction`/`Keymap::translate_event_with`）+ `cli/src/keybindings.rs`（读盘/解析）；可读镜像 `docs/schema/config/keybindings-json.md`；主循环接线 `main.rs`（`enter_mode_with(keymap)`） |

> D-14 在 fullscreen 下**已消解**（决策 4）；regular 下仍成立。D-20（流式不重排结构）仍在。

## 4. 依据（pi 源码实测，2026-10-08）

来源：`$PI/dist/bundle/chunks/chunk-64GOPQSC.js` / `chunk-H33F2TZD.js`
（`$PI=~/.pi/agent/install/releases/1.0.4/node_modules/@earendil-works/pi-coding-agent`）

| 事实 | pi 实现 |
| --- | --- |
| 备用屏 | `\x1b[?1049h` / `\x1b[?1049l`；进屏附带 `?7l` + 可选鼠标上报 + `2J`/`H` |
| 同步输出 | `?2026h` / `?2026l` 包裹整屏写 |
| 退出转写 | `afterTerminalStop({preserveScreen:false})` ⇒ 逐行 dump 行内容到主屏 |
| 退屏前切换 | `stopInteractiveTui()`：`switchTuiMode("regular")` + `renderNow()` 后停止 |
| 配置 | `tuiMode` 缺省 `fullscreen`；`fullscreenExitOutput` 缺省 `transcript`；`fullscreenScrollbar: auto/always/hidden`；`fullscreenCopyOnSelect`；`fullscreenWheelScrollLines` |
| 整页重叠 | `PAGE_SCROLL_OVERLAP = 4` |
| 滚轮加速 | `WheelScrollAccelerator`（`auto` / 数值 1..100；同手势 ≤ 200 ms；`clamp(1..6, 100/avg_gap)` + 余量；`< 5 ms` 不计）；`ALT_WHEEL_SCROLL_MULTIPLIER = 5`；`terminalAcceleratesWheel()` = darwin 且无 `SSH_*` |
| 鼠标上报 | `ENABLE_BUTTON_MOTION_MOUSE = ?1000h?1002h?1004h?1006h`；`ENABLE_ALL_MOTION_MOUSE = +?1003h`；`DISABLE_MOUSE = ?1006l?1004l?1003l?1002l?1000l`；分流条件 = `TMUX`/`ZELLIJ`/`STY` 或 `TERM` 前缀 |
| 滚动条 | `getScrollbarGeometry()`（thumb ≥ 2、比例缩放）；字形 `█`/`┃`/`│`；色 `ESC[37m`/`ESC[90m`；`scrollbarHideDelayMs ?? 1000` |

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

### DOC-2（[#144](https://github.com/soxbot/soxbot-core/issues/144)）

| AC | 证据 |
| --- | --- |
| AC-2-1 整页步长 | `scroll::tests::page_step_keeps_overlap`（`= 视口高 - 4`，下限 1） |
| AC-2-2 顶/底跳转 | `viewport::tests::to_top_and_bottom` + 集成 `doc2_page_scroll_and_scrollbar_in_document`（`ctrl+end` 回尾部） |
| AC-2-3 鼠标上报序列 | `screen::tests::mouse_sequence_multiplexer_split` / `enter_sequence_with_mouse_bytes` / `exit_sequence_bytes`（字节级 + 顺序） |
| AC-2-4 滚轮加速器 | `scroll::tests::wheel_auto_*`（恒 1 行 / 同手势提速 / 反向与超时中断 / carry）/ `wheel_fixed_lines_clamped_to_one_to_hundred` |
| AC-2-5 滚动条几何与字形 | `scroll::tests::scrollbar_geometry_*` / `scrollbar_cell_thumb_track_and_active` + 集成断言行尾字形 |
| AC-2-6 重排锚定 | `tui_session` 绘制点 `Viewport::shift`（位移锚定）+ `viewport::tests::shift_anchors_viewport_across_reflow` |
| AC-2-7 regular 零变化 | `doc2_regular_mode_ignores_scroll_keys`（不拦键、不画滚动条、不 dump） |
| AC-2-8 退出顺序 | `screen::tests::exit_sequence_bytes`（关鼠标 → `?7h` → `?1049l`）+ 真机 pty |
| AC-2-9 真机 | pty 取证（见 #144 评论） |

### DOC-3（[#145](https://github.com/soxbot/soxbot-core/issues/145)）

| AC | 证据 |
| --- | --- |
| AC-3-1 重排 = pi `updateLayout` | `viewport::tests::clamp_*` + `Viewport::shift` 已删除（撤回自拟语义）；集成测试断言「跟随 ⇒ 钉底」 |
| AC-3-2 宽度重折行 | `tui_document::tests::width_change_rerenders_source` + `doc3_resize_rewraps_document_and_keeps_following_tail`（40 列下每帧可见宽 ≤ 40 且内容不丢） |
| AC-3-3 resize 帧形状 | `doc3_resize_*`（`Key::Resize` 注入 ⇒ 尺寸切换后帧仍合法）+ `screen::tests::paint_frame_*`（形状变化全量重绘 + 清多余行） |
| AC-3-4 主题热切 | `tui_document::tests::doc3_theme_switch_recolors_same_source`（同文本、必换色、换回**逐字节**原样 = 渲染是主题的纯函数） |
| AC-3-5 折叠态跨重排 | 文档级状态（`tools_expanded`/`thinking_hidden`）与宽度/主题无关；`doc1_fullscreen_document_fold_and_dump` 守住 |
| AC-3-6 滚动条随 resize | `scroll::tests::scrollbar_geometry_*`（按新 `viewport_height` / 新内容行数）+ 集成帧断言 |
| AC-3-7 regular 零变化 | `doc3_regular_mode_unaffected_by_resize` |

### DOC-4 第一片（[#146](https://github.com/soxbot/soxbot-core/issues/146)）

| AC | 证据 |
| --- | --- |
| AC-4-1 区间归一化/越界 | `selection::tests::bounds_are_ordered` / `clear_resets_state` / 越界 `text()` ⇒ `None` |
| AC-4-2 取文本按可见列 | `selection::tests::text_slices_visible_columns_and_drops_sgr`（SGR 不入剪贴板）/ `text_keeps_wide_characters_whole` |
| AC-4-3 反显高亮 | `selection::tests::highlight_is_inverse_and_reapplied_after_sgr`（逐字节）/ `highlight_ranges_cover_start_and_end_lines` |
| AC-4-4 滚动条按下判定 | `scroll::tests::scrollbar_press_detects_thumb_and_centers_on_track` |
| AC-4-5 拖拽换算 | `scroll::tests::scrollbar_drag_maps_pointer_to_scroll_top`（含夹紧与 `max_thumb_offset = 0`） |
| AC-4-6 复制时机 | `doc4_drag_selects_and_copies_osc52`（释放一次 ⇒ 复制一次，载荷无 SGR）/ `doc4_click_does_not_copy`（未拖动 ⇒ 不复制） |
| AC-4-7 OSC 52 上限 | `screen::tests::osc52_sequence_and_length_cap`（编码 100000 接受、100002 拒绝）+ `base64_standard_vectors` |
| AC-4-8 regular 零变化 | regular 不开鼠标上报、鼠标/滚动键落「无动作」臂（`doc2/doc3_regular_*` 同族断言） |
| AC-4-9 滚动条拖拽 | `doc4_scrollbar_drag_scrolls_document`（拖滑块 ⇒ 窗口到更早内容 + 滑块字形出现） |
| AC-4-10 真机 | pty 取证（见 #146 评论） |

### DOC-6（[#148](https://github.com/soxbot/soxbot-core/issues/148)）

| AC | 证据 |
| --- | --- |
| AC-6-1/6-2 行缓存 | `tui_document::tests::doc6_row_cache_hits_and_invalidations`（`renders` 计数：同键不重渲染；文档/宽度/home/主题/折叠态各触发一次）+ `doc5_perf_full_reflow_of_10k_blocks` 内的冷/热两档实测 |
| AC-6-3 缺省与归并 | `args::tests`（`tui_mode_effective`：缺省 fullscreen / config regular / CLI 优先 / 未知值 ⇒ fullscreen）+ `peek_tui_mode` 边界（无文件/坏 JSON/无键/非字符串）；真机 pty ①②③ |
| AC-6-4 滚动条模式 | `doc6_scrollbar_hidden_config_draws_none` + 真机 pty ④（溢出+滚动后仍无滑块） |
| AC-6-5 复制开关 | `doc6_copy_on_select_off_config_does_not_copy`（不发 OSC 52；高亮仍在） |
| AC-6-6 滚轮行数 | `scroll::tests::wheel_fixed_lines_clamped_to_one_to_hundred`（构造路径 = 配置值，夹 1..=100） |
| AC-6-7/AC-11 逃生舱 | `doc6_regular_mode_touches_no_fullscreen_surface`（无文档管线/无转写/无 OSC 52）+ 真机 ②（无 `?1049h`、无鼠标上报） |
| AC-6-8 真机 | pty ①②③④（见 #148 评论） |

### DOC-5（[#147](https://github.com/soxbot/soxbot-core/issues/147)）

| AC | 证据 |
| --- | --- |
| AC-5-1/5-2 保序 + 完整 | `tui_document::tests::doc5_from_journal_replays_messages_and_tools`（真 journal IO 往返：用户条 → 工具块 → 文本/图/system；顺序断言） |
| AC-5-3/5-4 图占位 / 无思考块 | 同上（`ImageRef` ⇒ `ⓘ [图片] …（回放不渲染位图）`；`thinking_count() == 0`） |
| AC-5-5 启动即回放 | pty（`--tui-mode fullscreen --resume <id>`）：进屏即见 `ⓘ 已回放会话 … 的历史（4 块）` 且屏上出现该会话内容（回放的工具结果摘要片段） |
| AC-5-6 读不到 ⇒ 如实提示 | 代码路径 `replay_session() -> Option`，`None` ⇒ `⚠ 回放失败…` |
| AC-5-7 regular 零变化 | 回放仅在 `if fullscreen` 分支；regular 路径未动 |
| AC-5-8 性能 | `doc5_perf_full_reflow_of_10k_blocks`（实测数字见上表） |
