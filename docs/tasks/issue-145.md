# #145 DOC-3：主题 / 宽度 / resize 热重排完整验收（Epic #142）

> 期次：**DOC-3**；上游 [DOC-1 #143](https://github.com/soxbot/soxbot-core/issues/143)（文档模型 + 视口 + 备用屏）、
> [DOC-2 #144](https://github.com/soxbot/soxbot-core/issues/144)（滚动交互）已收口。
> 口径来源：**pi 源码实测**（`dist/bundle/chunks/chunk-64GOPQSC.js` 的 `ScrollView.updateLayout` /
> `getScrollbarGeometry` / 鼠标上报与键位表）；业主指示「参考 pi」，**不自拟语义**。

## 1. 背景

DOC-1/DOC-2 建立了「**文档 → 视口 → 帧**」单向数据流：文档只存**源文本/结构化块**，
渲染与折行都在**每帧**按当前宽度与主题重算。因此「热重排」不是新能力，而是**验收面**：
本期把 pi 的重排语义**逐条对齐并验证**，凡做不到的**如实登记为差异**（不假装完成）。

## 2. pi 源码实测（本期的语义依据）

`ScrollView.updateLayout(contentHeight, viewportHeight, requestRender)`：

```js
this.contentHeight = Math.max(0, Math.floor(contentHeight));
this.currentViewportHeight = Math.max(0, Math.floor(viewportHeight));
let maxScrollTop = Math.max(0, this.contentHeight - this.currentViewportHeight);
this.followingEnd ? this.currentScrollTop = maxScrollTop
                  : this.currentScrollTop = Math.max(0, Math.min(this.currentScrollTop, maxScrollTop));
if (this.currentScrollTop < maxScrollTop) this.followSuppressedAtEnd = false;
if (this.followEnd && this.currentScrollTop === maxScrollTop && !this.followSuppressedAtEnd)
  this.followingEnd = true;
if (this.contentHeight <= this.currentViewportHeight) this.hideTransientScrollbar();
```

⇒ **pi 在布局变化（resize / 任何重排）时：跟随尾部 ⇒ 钉到 `maxScrollTop`；否则只夹紧，不做位移补偿**。
这条**推翻** DOC-2 里我写的「按位移锚定（`Viewport::shift`）」——那是自拟语义，**必须改回 pi 口径**。

## 3. 范围

| # | 内容 |
| --- | --- |
| 1 | **纠正重排策略**：去掉「按位移锚定」，改为 pi `updateLayout` 口径（跟随 ⇒ 钉底；否则仅夹紧） |
| 2 | **宽度热重排**：变窄/变宽 ⇒ 文档按新宽度重折行、视口行号语义按 pi（不跳补偿）、无越界 |
| 3 | **resize（含屏高变化）**：活动区帧仍钉屏底、文档窗口行数随之变化、无残影（`ESC[2K` + 形状变化全量重绘）、滚动条几何重算 |
| 4 | **主题热切**：`/theme <名称>` 后**已上屏的历史块**在下一帧即换色（文档存源文本 ⇒ 重渲染生效） |
| 5 | **折叠态跨重排保持**（`ctrl+o`/`ctrl+t` 是文档级状态，与宽度/主题无关） |
| 6 | **regular 模式零变化**（#141 逐字节保真） |

## 4. 验收（AC）

| AC | 判据 |
| --- | --- |
| AC-3-1 | 重排策略 = pi `updateLayout`：**跟随 ⇒ 钉底**；**手动上滚（脱离跟随）⇒ 重排后只夹紧**（不回跳、不位移补偿） |
| AC-3-2 | 宽度变窄 ⇒ 每帧可见行宽 ≤ 新宽，且**同一源块在更宽/更窄下都完整**（无截断、无丢块） |
| AC-3-3 | resize（高变）⇒ 文档窗口行数 = 屏高 − 帧行数（≥1），帧形状变化时**全量重绘 + 清多余行** |
| AC-3-4 | 主题热切 ⇒ 历史块的 SGR 在**切换后的帧**变化（不是只影响新块） |
| AC-3-5 | 折叠态（`tools_expanded` / `thinking_hidden`）跨 resize / 换宽保持 |
| AC-3-6 | 滚动条几何随 resize 重算（溢出判定 / 滑块位置按新视口与新高） |
| AC-3-7 | regular 模式：不重折行、不重绘文档、不画滚动条（既有测试守护 + 本期望言） |

## 5. 已知差异（登记，不在本期消解）

| 编号 | 差异 | 归属 |
| --- | --- | --- |
| D-38 | **每帧全量重渲染**（`render_lines` 遍历全部块，O(文档)），pi 为**可视区虚拟化**（`visibleStackEntries`，O(视口)） | DOC-5 性能红线处置（先登记） |
| D-39 | pi 的 `followEnd` / `followSuppressedAtEnd` **配置面**未做（本仓 = 缺省跟随 + 滚回底部恢复） | DOC-5 |
| D-40 | 主题切换只经 `/theme`；pi 的**主题文件热加载 / 逐 token 覆盖**未做；另：**纯正文不带 SGR**（终端缺省前景色）⇒ 换主题对纯正文无可见差异（设计取舍，非缺陷） | 后置 |

## 6. 出口

- 门禁：`gate.sh all` 全绿、覆盖率不降（≥95%）、负例 0 失败、契约 rc=0。
- **真机 pty 证据**：会话中途 `TIOCSWINSZ` 改宽/改高 ⇒ 文档重折行、活动区钉屏底、无残影；`/theme light` ⇒ 历史块换色。
- ADR-024：**修订决策 9 的重排口径**（改为 pi `updateLayout`）+ 新增差异 D-38～D-40。
