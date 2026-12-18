# feat(tui): DOC-2 滚动交互——键位 / 滚轮加速器 / 滚动条（Epic #142）

> Epic [#142](https://github.com/soxbot/soxbot-core/issues/142) 第二期。DOC-1（[#143](https://github.com/soxbot/soxbot-core/issues/143)）
> 已把 **文档 → 视口 → 帧** 接通（`Viewport` / `screen` / `TuiDocument` / `paint_document` / 退出 dump）。
> 本期把「**看哪一段**」交给用户：键位、滚轮、滚动条。**口径全部照抄 pi**（业主指示），不再自拟。

## 1. 范围

| 项 | 内容 |
| --- | --- |
| 键位 | `pageUp` / `pageDown`（整页，**overlap 4 行**）、`ctrl+home`（到顶）、`ctrl+end`（到底） |
| 滚轮 | 鼠标上报开启（**照 pi 分流**）+ `WheelScrollAccelerator` **1:1 移植**（`auto` 缺省；Alt ×5） |
| 滚动条 | `auto` 缺省：内容溢出 + **近 1 s 内滚动过**才画；几何 / 字形 / 颜色照 pi |
| 重排锚定 | `ctrl+o` / `ctrl+t` / 换宽度 / 换主题后**保持视口位移**（`Viewport::shift`） |
| regular | **零行为变化**（不开鼠标、不画滚动条、不拦键） |

## 2. 验收（AC）

| # | 判据 | 证据 |
| --- | --- | --- |
| AC-2-1 | `pageUp`/`pageDown` 步长 = `viewport_height - PAGE_SCROLL_OVERLAP(4)`，最小 1 | `scroll::tests::page_step_*` |
| AC-2-2 | `ctrl+home` ⇒ 顶（脱离跟随）；`ctrl+end` ⇒ 底（恢复跟随） | `viewport` 既有 + 集成键位测试 |
| AC-2-3 | 鼠标上报序列：tmux/Zellij/screen（或 `TERM` 以 `tmux`/`screen` 开头）⇒ `?1000h?1002h?1004h?1006h`；否则含 `?1003h`；退屏 `?1006l?1004l?1003l?1002l?1000l` 且**在 `?7h` 之前** | `screen::tests::mouse_sequence_*`（字节级） |
| AC-2-4 | 加速器 1:1：`auto` + 本机 macOS 本地（终端自身加速）⇒ **恒 1 行**；`accelerate` 路径 = 同向 gap ≤ 200 ms 才算同手势、EWMA、`clamp(1..6, 100/avg)+carry`；数值档 `clamp(1..100)` | `scroll::tests::wheel_*` |
| AC-2-5 | 滚动条 `auto`：内容 ≤ 视口 ⇒ 不画；溢出 + 近 1 s 内滚动过 ⇒ 画；`thumb_height = max(min(2,th), min(th, round(th²/ch)))`；字形 `█`(活动) / `┃` / `│`，色 `ESC[37m` / `ESC[90m` | `scroll::tests::scrollbar_geometry_*` |
| AC-2-6 | 折叠 / 换宽 / 换主题重排后视口位移不变 | `tui_session::tests::doc2_reflow_keeps_viewport` |
| AC-2-7 | regular 模式：不写鼠标序列、不画滚动条、PageUp 照旧由编辑器处理 | `doc2_regular_mode_no_mouse_no_scrollbar` |
| AC-2-8 | 退出顺序 = 关鼠标 → `?7h` → `?1049l` → dump transcript | `screen::tests::exit_sequence_*` + pty |
| AC-2-9 | 真机 pty：`pageUp` 后屏内容变化 + 滚动条出现；退出后无残留上报 | pty 取证（Issue 评论） |

## 3. 照抄来源（pi 1.0.4 实测）

`dist/bundle/chunks/chunk-64GOPQSC.js`：
`PAGE_SCROLL_OVERLAP=4`、`ALT_WHEEL_SCROLL_MULTIPLIER=5`、`WheelScrollAccelerator`、
`terminalAcceleratesWheel()`（darwin 且无 `SSH_*`）、`ENABLE_BUTTON_MOTION_MOUSE` /
`ENABLE_ALL_MOTION_MOUSE` / `DISABLE_MOUSE`、`getScrollbarGeometry()`、
scrollbar 字形 `█`/`┃`/`│` 与样式 `ESC[37m`/`ESC[90m`、`scrollbarHideDelayMs ?? 1000`。

## 4. 登记差异（本期待收敛，全部写进 ADR-024）

| 编号 | 差异 | 归属 |
| --- | --- | --- |
| D-31 | **屏内搜索未做**（pi `ctrl+shift+f` + next/prev） | 后置 |
| D-32 | **语义跳跃未做**（pi `ctrl+↑/↓` = 上/下一条用户消息） | 后置 |
| D-33 | 滚动条用**预留右列**（内容宽度 `w-1`），pi 是**覆盖最后一格** | 观感差一列；DOC-4 复核 |
| D-34 | 滚动条**拖拽 / 点轨道**未做（pi 有 thumb 拖拽） | DOC-4 |
| D-35 | `fullscreenScrollbar` / `fullscreenWheelScrollLines` / `tuiMode` 的**配置面**（读写 + 配置菜单）未做 | DOC-5 |
| D-36 | `scrollbarHideDelayMs` 固定 1000 ms（不可配） | DOC-5 |

## 5. 铁律对齐

- **regular 零改动**（AC-2-7）；`fullscreen` 仍是显式 opt-in（缺省切换 = DOC-5）。
- 门禁：`unit` / `coverage`（≤ 不降）/ `ci-check` / 契约（若触 `lib.rs` 登记面则 `contract_check=1`）。
