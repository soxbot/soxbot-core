# feat(tui): DOC-1 文档模型 + 视口 + 备用屏自绘管线 + 退出 dump transcript（Epic #142）

> 父 Epic **#142**（渲染模型换代：备用屏 + 自绘文档）。业主 2026-10-08 明示「开始实现」。
> 本 Issue 是 DOC-1 期的**唯一交付口径**；ADR-024 记录本期决策与差异。

## 目标

把渲染从「**写出去就定稿**」换成「**文档 → 视口 → 帧**」：文档是唯一可变状态，帧是纯函数输出。
本期只要**能跑通闭环**：自绘文档上屏 + 可滚动视口 + 备用屏进/退 + **退出把 transcript dump 回主屏**
（⇒ #112-P6a 当初「怕丢原生 scrollback」的顾虑在 DOC-1 即被解除）。

## 范围（In / Out）

**In**：
1. `shell-tui/src/viewport.rs`——`Viewport`（纯逻辑：滚动 / 贴底跟随 / 锚定 / 夹紧）。
2. `shell-tui/src/screen.rs`——备用屏进出序列 + **同步输出**差分绘制 + **退出 dump**（全部走 `&mut impl Write`，可用 `Vec<u8>` 断言字节）。
3. `cli/src/tui_document.rs`——`TuiDocument` / `Block`：**存源文本与结构化工具数据**（不是存已渲染字符串）⇒ 可重渲染（主题 / 宽度 / 折叠变化时全部历史重排；AC-4 / AC-5 的地基）。
4. `Terminal::paint_document`——整屏自绘（文档窗口 + 活动区帧），光标仍锚插入位（保 IME）。
5. `TermBackend` 增 `paint_document` / `is_fullscreen`（Mock 同步实现，供集成断言）。
6. `run_tui` 接线：累积文档；`fullscreen` 走自绘 + 退出 dump transcript（照 pi `fullscreenExitOutput` 缺省）。
7. `ctrl+o`/`ctrl+t` 作用于**文档级**折叠态（本期已能让**历史块**随之重排——这是 D-14 的正面解）。

**Out（后置）**：滚动交互（PageUp/Down/滚轮/滚动条）= DOC-2；主题/resize 热重排的完整验收 = DOC-3；
鼠标选择与 `copyOnSelect` = DOC-4；`from_journal` 回放 + 性能红线 = DOC-5。

## 口径调整（**明示，业主可叫停**）

Epic 原计划把「`--tui-mode` 缺省改 `fullscreen`」放在 DOC-1。**本 Issue 后置到 DOC-5**：
备用屏**无原生 scrollback** ⇒ 滚动（DOC-2）/折叠（DOC-3）未落地前翻缺省，等于**主动制造能力回退**。
在 DOC-1～DOC-4 期间 `fullscreen` 仍是显式 opt-in，**缺省 `regular` 逐字节不变**（AC-11 的保真基线）。

## AC（本期）

| AC | 场景 | Then |
| --- | --- | --- |
| 1-1 | 备用屏进/退 | 进屏发 `?1049h` + `?7l`；退屏发 `?7h` + `?1049l`，**先 dump** |
| 1-2 | 退出 dump | `fullscreenExitOutput=transcript` ⇒ 主屏 scrollback 得到完整 transcript（逐行 `\r\n`+`\r ESC[2K`+行，末 `\r\n`）；超 `max_rows` 只 dump 尾部 + 一行省略提示 |
| 1-3 | 自绘整屏 | 文档 100 行、屏 30 行 ⇒ 只画窗口内行；同帧无变化**不重绘**（差分）；整屏写在 `?2026h/l` 之间 |
| 1-4 | 历史块折叠 | `ctrl+o` 后文档内**任意**工具块改形态并**整屏重排**（不再只影响活动区） |
| 1-5 | 文档可重渲染 | 同一 `TuiDocument` 换宽度/主题/折叠态各渲染一次 ⇒ 行数/色码随之变化（源文本未被冻结） |
| 1-6 | regular 保真 | `--tui-mode regular` 行为与 #141 提交**逐字节一致**（既有 tui_session 测试全绿即证据） |
| 1-7 | 降级 | `NO_COLOR` / 非 TTY：进屏/dump 不崩、无残留转义 |

## 测试计划

- `viewport` 纯单测：滚动夹紧、贴底跟随、离底不抢、锚定顶行。
- `screen` 字节级单测（`Vec<u8>` sink）：进/退屏序列、dump 序列、超长 dump 截断、差分只写变化行。
- `tui_document` 单测：折叠切换、隐藏 thinking 不产行、工具三态、换宽度重渲染、源文本保真。
- 集成（MockBackend + `run_tui`）：fullscreen 下帧含文档行、`ctrl+o` 影响历史块、退出 dump 行含历史。
- 门禁：`classify-change` 选出的门禁 + `gate.sh all`（Epic 期定期全量）。

## 风险

- 备用屏内**滚动未做**（DOC-2）⇒ 本期 fullscreen 只能看窗口尾部；已有 `--tui-mode regular` 逃生。
- 文档影子模型与 regular 落盘路径**并存**（双写期）⇒ 内存翻倍；DOC-3 / DOC-5 收敛为单源。
