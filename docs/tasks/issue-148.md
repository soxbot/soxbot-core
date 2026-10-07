# #148 DOC-6（Epic #142 收口期）：行缓存（消 D-38）+ `--tui-mode` 缺省翻转 + 全屏配置面

> 期次 **DOC-6**；上游 DOC-1..DOC-5 已收口。口径全部**照 pi 源码实测**（本页 §1）。

## 1. pi 实测（本期依据）

| # | 事实 | 出处 |
| --- | --- | --- |
| F1 | `getTuiMode() { return settings.tuiMode === "regular" ? "regular" : "fullscreen" }` ⇒ **缺省即 `fullscreen`**，且**非 `regular` 一律 fullscreen**（未知值**不** fail-loud） | `chunk-H33F2TZD.js` |
| F2 | `fullscreenScrollbar`：`auto`（缺省）\| `always` \| `hidden`；活动态 = hover/drag | 同上 + `chunk-64GOPQSC.js` |
| F3 | `fullscreenWheelScrollLines`：`"auto"`（缺省）或数值（夹 1..=100） | 同上 |
| F4 | `fullscreenCopyOnSelect`：**缺省 true** | `??!0` |
| F5 | `tuiMode` 语义值只有 `regular` / `fullscreen`（**无 `inline`**） | 同上 |

## 2. 范围

| # | 内容 |
| --- | --- |
| 1 | **行缓存** `tui_document::RowCache`：失效键 = `(文档版本, 宽度, home, 呈现态版本, 色觉开关)`；`TuiDocument` 增 `version`（每处改动 +1）、`tui_theme::revision()`（主题/色彩模式变更 +1） |
| 2 | **`--tui-mode` 缺省翻转**：归并 = `--tui-mode` > `config.tuiMode` > **`fullscreen`**（照 F1）；`regular` = 逃生舱（保 #141 行为） |
| 3 | **配置面**：`tuiMode` / `fullscreenScrollbar` / `fullscreenWheelScrollLines` / `fullscreenCopyOnSelect` 落入 `config.json`（`#[serde(default)]`，未知键容忍） |
| 4 | 消费点：滚动条可见性（`auto`/`always`/`hidden` + 活动态含拖拽）、滚轮行数、复制开关 |

## 3. 验收（AC）

| AC | 判据 |
| --- | --- |
| AC-6-1 | 行缓存**命中不重渲染**（`renders` 计数可判）；文档/宽度/home/主题/折叠态变化**必重渲染** |
| AC-6-2 | 稳态每帧成本：**万块命中帧 ≤ 1 ms**（实测 0.001 ms；冷帧 47 ms） |
| AC-6-3 | 缺省 = `fullscreen`（`ui.tui_mode_effective(None)`）；`config.tuiMode=regular` ⇒ `regular`；CLI 优先于 config；未知值 ⇒ `fullscreen`（照 F1） |
| AC-6-4 | `fullscreenScrollbar=hidden` ⇒ 永不画滚动条；`always` ⇒ 溢出即画 |
| AC-6-5 | `fullscreenCopyOnSelect=false` ⇒ 拖动**不复制**（高亮仍在） |
| AC-6-6 | `fullscreenWheelScrollLines=3`/`auto` 均被构造进 `WheelScroll`（数值夹 1..=100） |
| AC-6-7 | **AC-11 逃生舱**：`regular` 不碰全屏面（无文档管线/无退出转写/无 OSC 52），其排版路径自 #141 未被 #142 改动 |
| AC-6-8 | 真机：无旗启动 = 备用屏；`--tui-mode regular` = 无备用屏序列 |

## 4. 登记（**D-38 只算部分消解，真解仍待**）

- 缓存消掉的是**空闲帧**成本（47 ms → 0.001 ms）；**内容变化帧**仍需全量 O(文档)
  ⇒ 流式期间每帧都变 ⇒ **万块级会话仍卡**。**真解 = pi 的可视区虚拟化**（保留为后续项）。
- 未做（沿用）：D-31 屏内搜索、D-32 语义跳跃、D-41 双击选词、D-42 拖边缘自动滚动、D-43 复制回退链、D-46 hover 态。
