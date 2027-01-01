# ADR-023：TUI 呈现层 1:1 对齐 pi（主题全表 / 两行 footer / 工具 summary）

- **状态**：accepted（业主 2026-10-05 确认：「**TUI 要完全 1:1 复刻 pi**」，并明确
  「这是 **harness**，不是完全的 automation —— 工具输出要**够用户据以决策**」）
- **归属**：Epic [#136](https://github.com/soxbot/soxbot-core/issues/136)
  （子：[#137](https://github.com/soxbot/soxbot-core/issues/137) 数据面 /
  [#138](https://github.com/soxbot/soxbot-core/issues/138) 主题+footer /
  [#139](https://github.com/soxbot/soxbot-core/issues/139) 输入框状态线 /
  [#140](https://github.com/soxbot/soxbot-core/issues/140) 工具 summary /
  [#141](https://github.com/soxbot/soxbot-core/issues/141) 缩进与 markdown 色彩）
- **前置**：`#112`（TUI 呈现层补全）——本 ADR 修订其「按 pi 配色」的自拟裁量部分。

## 1. 问题（判定的事实）

业主对 `#112` 结果的实测反馈（原话要点）：**「我想要 TUI 完全 1:1 复刻 pi」**。逐项对照
pi 源码（`dist/modes/interactive/**`）后，本仓现状与 pi 有**五类**差距，且其中一类是**数据面缺数据**：

| # | pi 形态（出处） | 本仓改前现状 | 差距性质 |
| --- | --- | --- | --- |
| 1 | footer **两行**：① `~/cwd (分支) • 会话名` dim；② 左 `↑in ↓out R W CH% $ 58.3%/200k (auto)`、右对齐 `模型 • 档位`（`components/footer.js`） | `render.rs` 自拟三行（`● 待命 · skill` / `📁 cwd · model` / `上下文 …`） | 呈现层 |
| 2 | 输入框**上边框内嵌**动态状态 `── ⠋ working ──`（`components/custom-editor.js` + `components/status-indicator.js` + `pi-tui/loader.js`） | 状态行独立成行 | 呈现层（TUI-3） |
| 3 | 输出**左缩进 1 格** + markdown 分区配色（`components/assistant-message.js`：`paddingX=1`） | 无缩进 | 呈现层（TUI-5） |
| 4 | 工具块：标题 + `key=value` 参数摘要、**结果预览**（read/write 10 行、grep 15、ls/find 20）+ `... (N more lines, … to expand)`、按状态换背景（`core/tools/renderers/*`、`components/tool-execution.js`） | `✔ 工具 x 成功`（**无参数、无结果**） | 呈现层 **+ 数据面** |
| 5 | 主题色照 pi `theme/dark.json` 全表 56 token（`okhsl`/hex/变量引用） | 只烘焙 **9 个手挑 token** | 呈现层（本 ADR 的判定口） |

**根因（第 4 类）**：`RunEvent::ToolStarted { name }` / `ToolFinished { name, ok }` **不带
入参/结果/耗时** ⇒ 呈现层**拿不到**「列了哪些文件」；这不是画得不好，是**没米下锅**（TUI-1 已补）。

## 2. 决策

1. **主题 = pi 全表逐字照抄**：`crates/cli/src/pi_theme.rs` 以**文本原样**搬 pi `dark.json` /
   `light.json` 的 `vars` + `colors`（各 **56 token**），值形态与 pi 同（`okhsl(h s% l%)` /
   `#rgb` / `#rrggbb` / 变量名引用 / `""`=终端默认），由 `crate::okhsl`（pi `pi-tui/oklab.js`
   同源移植）**现算** sRGB。既有 9 个兼容字段（`user`/`assistant`/`thinking`/…）改为
   **由全表派生**（取值逐位不变，既有测试锚定）。
   - 判定证据：**位级金标测试**——56×2 token 的 RGB 由 **pi 自身的 `parseColor` + `colorToHex`**
     现算得出并写进测试（`pi_theme::tests::{dark,light}_table_matches_pi_bitwise`）。
2. **footer = pi 两行**（`render::footer_pwd_line` / `render::footer_stats_line`）：
   ① `cwd (分支) • 会话名`；② 左=计数段 + 上下文 `pct%/window`、右对齐 `模型 • 档位`。
   `~` 缩写、`formatTokens` 阶跃、右对齐 padding、`>70%` 黄 / `>90%` 红**逐条照抄 pi**。
3. **计数段的数据源**（第 4 类的前置）：`RunEvent::Usage` 增 `input`/`output` 累计真实 token，
   协议 `BudgetUpdated` 增 `input_tokens=5` / `output_tokens=6`（原 `reserved 5..15` ⇒ `7..15`；
   **纯增量**）。`0` = 无真值 ⇒ **不显示该段**。
4. **工具体验的数据源**（TUI-1 已落地，此处登记口径）：`ToolStarted{name, args}`、
   `ToolFinished{name, ok, summary, duration_ms}`；`summary` 上限 1 MiB、超限**显式标注**。
5. **输入框上边框 = pi `CustomEditor.renderTopBorder` 逐字移植**（TUI-3 `#139`）：
   运行态把 `── {spinner} {状态段} ────` 嵌进上边框（`embedWorkingStatus`），**空闲态回落
   纯横线**（pi 只在 working 时挂指示）；`↑ N more` 居中嵌线 + 四级降级（状态段放不下 ⇒
   先降级为「只用 spinner」，再退纯横线）——**分支顺序与判定式逐条照抄**。
   下边框 = 纯横线。⇒ 底部由 6 行变 **5 行**（旧的第 4 行状态行退役）。
6. **边框色 = 思考档位色**（pi `theme.getThinkingBorderColor`）：`thinkingOff/Minimal/Low/
   Medium/High/Xhigh/Max`；无档位信息 ⇒ `thinkingOff`（pi 用 `level || "off"` + default 臂）。

7. **工具块 = 逐工具调用行 + 结果预览 + 三态背景**（TUI-4 `#140`）：口径逐条照 pi
   `core/tools/renderers/*.js`（`$ cmd` / `fs_read <path>:a-b` / `grep /pat/ in <path>` …）、
   `render-utils.js::formatToolCallWithArgs`（通用兜底 `key=value` 折 100 字符）、
   `tool-execution.js`（预览行数 `ls/find 20`、`grep 15`、`read/write 10`、shell **5 保留末尾**、
   兜底 10；`... (N more lines, ctrl+o to expand)`；三态背景 `toolPendingBg/toolSuccessBg/
   toolErrorBg`，`Box(1,1)` 左侧 1 空格缩进 + 整行铺背景）。`read` 折叠态不显示结果（pi
   `formatReadResult` 早退），**但失败必须显示错误正文**（本仓验收口径，强于 pi 默认）。
8. **活动区「活块」机制**：正在跑/刚跑完的块（思考块、工具块）**留在活动区不落盘**，
   下一块内容到来时才 commit。这样才能做到：① 执行中显 `toolPendingBg`、结束后换成功/失败底色；
   ② `ctrl+o`（pi `app.tools.expand`）/ `ctrl+t`（pi `app.thinking.toggle`）**当场**改变这一块。
   键位照 pi 缺省；`/hotkeys` 已列出。

9. **输出左缩进 1 格**（TUI-5 `#141`）：正文/思考/工具输出内容左缩进 1（pi
   `Markdown(text, paddingX=1)`、工具块 `Box(1,1)`）。工具块已把缩进含在**背景内**
   （`TOOL_MARK` 标记行由缩进层识别后**不重复缩进**）；用户提示的满宽色条自行管宽度，
   也不缩进。
10. **markdown 角色 = pi `getMarkdownTheme()` 十个 `md*` 直映射**（TUI-5）：`mdHeading`/
    `mdLink`/`mdLinkUrl`/`mdCode`/`mdCodeBlock`/`mdCodeBlockBorder`/`mdQuote`/`mdQuoteBorder`/
    `mdHr`/`mdListBullet`——**删掉「代码块当引用上色」的旧近似**（pi 里 `mdCodeBlock` 是绿、
    `mdQuote` 是 muted）。流式（活动区）与落盘（scrollback）两条路径**同取 `tui_theme`**，
    不再有第二处硬编码色。
11. **收尾三态提示行**（TUI-5）：截断（核心把 `finish_reason == "length"` 折成
    `RunOutcome::Failed("…被截断…")`）/ 运行失败 / 已中止，各在消息流出**一行 err 色**文本
    （pi `assistant-message.js` 的 truncated/aborted/error 语义）。

## 3. 理由

- **「1:1」只能靠抄，不能靠调**：色值/间距/阈值这类东西「看着差不多」不能验收 ⇒ 用
  **全表 + 位级金标**把「像」变成「等」。
- **数据面先于呈现面**：`✔ 工具 x 成功` 的根因是事件面缺字段（TUI-1 已补）——先补数据再画，
  否则呈现层只能编。
- **不造数优先于「看起来满」**：pi 的 `R/W/CH/$/(auto)` 需要 provider 的缓存/计费数据，
  本仓**没有**这些数据源 ⇒ **不显示**（宁可少一段，不可编一个数）。

## 4. 差异登记（**诚实边界**，不得读作「已完全等同 pi」）

| # | 差异 | 原因 / 处置 |
| --- | --- | --- |
| D-1 | footer 计数段**无** `R缓存读 / W缓存写 / CH命中% / $成本` | 本仓无这些数据源（provider 只给 input/output/context）⇒ **不显示、不造数**（将来接入计费面再补） |
| D-2 | footer **无** `(auto)` 标记 | 本仓**无自动压缩**功能（压缩 → M1b）⇒ 不显示 |
| D-3 | 终端**无法局部缩小字号**（pi 的「小字」用 `dim` 实现） | 用 pi 同款 `dim` 呈现；physically 不可为者不承诺 |
| D-4 | 行内码 `code_bg`（背景色块）保留 | pi 的 md 主题只有前景色；本仓既有的行内码底色是业主既有观感 ⇒ 保留并登记（TUI-5 复核） |
| D-5 | `**粗体**` 取 mdHeading 色 | pi 的 `bold` 只加属性不加色；本仓现有实现带色 ⇒ 保持，TUI-5 一并按 pi 复核 |
| D-6 | footer 档位段 = **启动时**解析的生效值 | `/role` 运行中切换导致的角色档位变化**不刷新** footer（后续批次把状态搬进输入框上边框时一并解决） |
| D-7 | git 分支 = 每帧重读 `.git/HEAD` | pi 用 fs watcher + 缓存；本仓先取最简形态（几十字节读，成本与一次 markdown 渲染同量级）。**worktree 已支持**（`.git` 为文件时顺 `gitdir:` 指针） |
| D-8 | 主题表**不支持** `oklch(...)` 与 256 色索引整数 | pi 允许这两种形态；本仓 `dark`/`light` 未用，遇自定义主题给出这两种形态 ⇒ **fail-loud**（不静默换色）。**2026-10-22 M3 补齐**：自定义主题支持 `vars` 别名层（与内建表同走 `resolve_var`：链式引用 + 环检测 + 未定义 fail-loud）；**分层口径**——pi 全表 token 值域宽（okhsl/hex/变量引用，未定义引用报 `VarUndefined` 原样载荷），短名路径值域**严格 6 位 hex**（未定义变量/非 hex 值统一报 `BadColorValue`，报文与用户错误类别对齐） |
| D-9（TUI-3） | `↑ N more` 的**数据源** = 活动区被裁掉的行数 | pi 该标签用于**输入框自身滚动**（多行输入）；本仓输入是**单行** ⇒ 借用同一视觉语言报「活动区上方还有 N 行」。语义相近、来源不同，故登记 |
| D-10（TUI-3） | **空闲/完成/失败态不嵌状态段**（纯横线边框，pi 同款） | ⇒ `● 待命` / `skill: N` 只在**运行态**可见（`/skills`、`/status` 随时可查）。pi 的 idle 也是空状态 |
| D-11（TUI-3） | 状态段长**且**有裁剪时，状态**降级为只用 spinner**（工具名被挤掉） | pi 同款优先级：`↑ N more` 优先于状态文案。本仓状态段比 pi 的长（含工具名/skill/nodes），故该降级更常触发 |
| D-12（TUI-3） | **无** `bashMode` 边框色 | pi 在输入 `!` 前缀（bash 模式）时把边框换成 `bashMode` 色；本仓无该输入模式 |
| D-13（TUI-3） | ~~输入仍是**单行** ⇒ 无 `shift+enter`/`ctrl+j` 换行~~ → **已实现**：`Key::CtrlJ` + `(Enter, SHIFT) => Key::CtrlJ`（`backend.rs:80-294`，#156） | 已做（ADR-209） |

| D-14（TUI-4） | **已落盘（进终端原生 scrollback）的块不可回溯重排** | pi 用备用屏 + 自绘文档 ⇒ 展开/折叠对**历史块**同样生效；本仓 regular 模式为拿到原生 scrollback（#112-P6a 业主裁定），落盘即定稿。⇒ `ctrl+o/ctrl+t` 只对**活动区内的块**与**后续块**生效；已滚动上去的保持当时形态。这是本批与 pi 唯一的**结构级**差异。**⇒ 已由 Epic #142（渲染模型换代：备用屏 + 自绘文档）承接修订，业主 2026-10-08 明示「要改」；fullscreen 档下已消解（ADR-024 决策 4）。2026-10-28 业主裁定（方案 A）：**D-14 在 regular 档长期保留**——行业头部 GLM（Static 提交）与 codex（HistoryCell 提交）同付此代价，属主流选择；regular 保持显式 opt-in、缺省仍 `fullscreen`（ADR-024 D-60），**本差异不再列为「待消解项」，防止未来反复** |
| D-15（TUI-4） | 折叠态**不显示**结果的工具：`fs_read`（pi 同款）。其余工具折叠显示前 N 行 | 失败态一律显示错误正文（本仓强于 pi 默认；Issue 验收要求） |
| D-16（TUI-4） | 编辑类工具（`fs_edit`/`fs_patch`）用 `-旧`/`+新` **逐行对照** | pi 有独立 diff 组件（带行号、上下文折叠、`toolDiffContext`）；本仓用 `toolDiffAdded/Removed` 二色 + 预览行数上限，不做行号/上下文 |
| D-17（TUI-4） | 调用行显示**本仓工具名**（`fs_list`/`fs_read`/`search_grep`…） | pi 显示 `ls`/`read`/`grep`（其工具名即如此）。参数摘要形态照 pi（`$ cmd`、`in <path>`、`/pat/`、`path:a-b`） |
| D-18（TUI-4） | **无**结构化截断警告（`[Truncated: …]`） | pi 从 `result.details.truncation` 取；本仓事件面只有文本摘要（工具自身说明已含截断信息） |
| D-19（TUI-4） | 工具块**无鼠标点击展开**（`MouseRegion`） | pi 左键点结果区即展开；本仓 backend 无鼠标事件面（加分项，需先扩 backend，另立 Issue） |

| D-20（TUI-5） | **流式阶段不做 markdown 结构渲染**（标题/列表/代码块在**落盘时**才重排）；角色色两路同源，但结构重排仍会造成「落盘瞬间字号/前缀变化」 | 既有设计（#112-P6c：普通 prose 不重排，防与流式尾随语义打架）。Issue 要求的「提交前后**着色**一致」已满足（同 token 源）；**结构**变化仍在，登记在案 |
| D-21（TUI-5） | 链接解析只处理**成对** `[文字](地址)`；被链接切开的粗体/行内码在该段不再二次解析 | 本仓是轻量渲染器，pi 用完整 markdown 解析器。链接拼接形态取 `文字(地址)`（pi 的确切拼接未逐字复刻 —— **未复现项**，如需逐字对齐再核） |
| D-22（TUI-5） | 用户消息用**满宽色条**（既有的 `BAR_MARK` 机制）而非 pi 的 `userMessageBg` 背景块 | 两者都是「整行底色 + 专属前景」；色条是本仓既有观感（#112-P6j 业主拍板），不改为 pi 的背景块形态 |
| D-23（TUI-5） | ~~**无** `mdCodeBlock` 的行内高亮（语法着色）~~ → **已实现**：`highlight_line` + `syntax*` 配色（`highlight.rs:13-51`） | 已做（ADR-209） |
| D-24（#173 修正） | footer 的 `pct%/窗口` 分子口径 = **最近一次请求的上下文占用**（input+output；provider 真值优先，无真值 ⇒ 轮首估算） | **曾是缺陷，已修**：旧实现把「跨轮累计计费量」当分子、窗口当分母 ⇒ 必然 >100%（业主实测 `125.9%/1.0M`），且 80%/95% 阈值告警恒亮。口径改为与 pi `getContextUsage` 一致（**不跨轮累加**）；累计量只喂 `↑in ↓out`。⇒ 两者量纲不同，**不得**互换 |

## 5. 后果

- **正面**：主题/状态栏有了**可机械验证**的 1:1 依据（金标测试对照 pi 现算值）；footer 的
  关键数字（上下文占用）有了 pi 同款阈值着色；工具调用的「据以决策」能力由数据面支撑。
- **负面 / 代价**：多了一层「表 ↔ 兼容字段」派生（新增 token 必须同时登记 `TOKEN_NAMES`，
  有断言守卫）；`#136` 之后 pi 若改主题表，本仓需人工同步（无自动同步机制——**未做**）。
- **待验证**：业主真机走查（唯一裁判）；`#139`/`#140`/`#141` 三个批次仍待落地。

## 6. 替代方案

| 方案 | 否决理由 |
| --- | --- |
| 继续手挑 token（当前 9 个） | 无法 1:1；每加一处呈现就要再挑一次色 ⇒ 漂移源 |
| 读 pi 安装目录的 `dark.json` 现算（运行时依赖 pi 安装） | 引入**运行时外部依赖**（用户机器未必装 pi）；且与「本仓独立可复现」冲突 ⇒ 改为**表内烘焙 + 金标测试** |
| footer 直接显示 `R/W/CH/$` 位并留空/显示 `0` | **造数**（会被读成「缓存命中 0%」）⇒ 本仓红线：不造数 |
