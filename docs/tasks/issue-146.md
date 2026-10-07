# #146 DOC-4：鼠标选择 + `copyOnSelect`(OSC 52) + 滚动条拖拽（Epic #142）

> 期次 **DOC-4**；上游 DOC-1 [#143]（文档模型）、DOC-2 [#144]（滚动）、DOC-3 [#145]（热重排）。
> 口径来源：**pi 源码实测**（`dist/bundle/chunks/chunk-64GOPQSC.js` 的 `handleSelectionMouseEvent` /
> `applySelection` / `getActiveSelectionText` / `handleScrollbarMouseEvent` / `scrollScrollbarToPointer`；
> `chunk-H33F2TZD.js` 的 `emitOsc52` / `getFullscreenCopyOnSelect`）。业主指示「参考 pi」，不自拟。

## 1. pi 源码实测（本期依据）

| # | 事实 | 出处 |
| --- | --- | --- |
| F1 | 选择锚在**文档坐标** `{scrollView,row,col}`；取文本时从 `box.scrollContentLines` 取 ⇒ **滚动/重排后选区跟内容走** | `getSelectionPoint` / `getActiveSelectionText` |
| F2 | 鼠标：`button = event.button & 3`；只接受左键（`0`）与**释放**（SGR `m` ⇒ `button===3`）；`(button & 32) !== 0` = 拖动 | `handleSelectionMouseEvent` |
| F3 | 拖动 = **按下期间收到 motion**（无条件置 `selectionDragged`）；释放时若 `!dragged && 同行同列` ⇒ 视为**点击**（不复制） | 同上 |
| F4 | **复制时机 = 释放时**（且发生过拖动），开关 `copyOnSelect` **缺省 true** | `copyOnSelect??!0` / `getFullscreenCopyOnSelect` |
| F5 | 高亮 = **反显**：选中区间前插 `ESC[7m`，区间内**每个 SGR 之后重新插** `ESC[7m`，区间末 `ESC[27m` | `applySelection` |
| F6 | 复制 = **OSC 52**：`ESC]52;c;{base64}BEL`；**编码后 > 100000 字符则拒绝**（返回 false） | `emitOsc52`、`MAX_OSC52_ENCODED_LENGTH=1e5` |
| F7 | 复制后**闪一条消息**：成功 `Copied!`，失败给原因（`COPY_ERROR_FLASH_DURATION_MS`） | `copyTextToClipboard` |
| F8 | 滚动条按下：`onThumb = thumbTop ≤ y < thumbTop+thumbHeight`；`grabOffset = onThumb ? y-thumbTop : floor(thumbHeight/2)`；**不在滑块上 ⇒ 先跳转（滑块中心对齐指针）**，随后进入拖拽 | `handleScrollbarMouseEvent` |
| F9 | 拖拽换算：`thumbOffset = clamp(y - trackTop - grabOffset, 0, maxThumbOffset)`；`scrollTop = maxThumbOffset===0 ? 0 : round(thumbOffset/maxThumbOffset*maxScrollTop)` | `scrollScrollbarToPointer` |
| F10 | 滚动条 `auto` 的「活动态」= **hover 或拖拽**（不是仅时间窗） | `setScrollbarHover` / `setScrollbarActive` |
| F11 | 拖动到视口上下边 ⇒ **自动滚动**（50 ms 定时，方向 = 指针越界侧） | `updateSelectionAutoScroll` / `autoScrollSelection` |

## 2. 范围与分期（**本期 = 第一片**）

| 片 | 内容 | 状态 |
| --- | --- | --- |
| 4-1 | **选择模型（纯逻辑）**：`selection.rs`——锚/焦点、拖动标志、区间排序、可视列切片取文本（去 SGR）、反显高亮（F5） | 本片 |
| 4-2 | **滚动条拖拽换算（纯逻辑）**：`scroll.rs` 增 `scrollbar_press` / `scrollbar_drag_scroll_top`（F8/F9） | 本片 |
| 4-3 | 鼠标事件接线：`Key::MouseDown/Up/Drag{x,y}`、屏→文档坐标映射、释放即复制（F1–F4、F6、F7） | 待续 |
| 4-4 | 滚动条 hover/拖拽态接线（F10） | 待续 |
| 4-5 | 真机 pty 证据（拖动 → OSC 52 字节；拖滚动条） | 待续 |

## 3. 验收（AC）

| AC | 判据 |
| --- | --- |
| AC-4-1 | 区间排序与越界裁剪：反向拖动得到同一区间；空行/短行不 panic |
| AC-4-2 | 取文本：按**可见列**切（含 SGR 的行不得把转义写进剪贴板；宽字符不撕裂） |
| AC-4-3 | 反显高亮：区间内每个 SGR 后**重申** `7m`；区间末 `27m`；未选中行不改动 |
| AC-4-4 | 滚动条按下：滑块上取 `grabOffset=y-thumbTop`，轨道上取 `thumbHeight/2`（并跳转） |
| AC-4-5 | 拖拽换算：`thumbOffset` 夹紧；`maxThumbOffset=0` ⇒ `0`；四角边界逐值锚定 |
| AC-4-6 | 复制时机 = **释放且发生过拖动**；`copyOnSelect=false` ⇒ 不复制（4-3 实装时） |
| AC-4-7 | OSC 52 编码超过 100000 字符 ⇒ **拒绝**（不截断、不猜） |
| AC-4-8 | regular 模式零改动 |

## 4. 已知差异（登记）

| 编号 | 差异 | 归属 |
| --- | --- | --- |
| D-41 | **双击/三击选词/选行**（pi `selectionGranularity`：character/word/line）未做 | 后置 |
| D-42 | 拖动到边缘的**自动滚动**（F11，50 ms 定时）未做 | 后置 |
| D-43 | 复制**回退链**未做：pi 在 OSC 52 不可用/远程时回退 `pbcopy`/`xclip`/`wl-copy`/WSL 剪贴板；本仓只发 OSC 52（超长拒绝 + 提示） | 后置（业主可裁） |
| D-44 | `copyOnSelect` / `fullscreenScrollbar` 等**配置面**未做（缺省行为 = pi 缺省：复制开、滚动条 auto） | DOC-5 |
| D-45 | 选区**跨行末列**按「可见列」而非 pi 的 grapheme cell 范围对齐（组合字符可能差一格） | 后置 |
| D-46 | 滚动条 hover 态只按鼠标位置判定（pi 还有 overlay 命中与 `pressedUrl` 等交互） | 后置 |
