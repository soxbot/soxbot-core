# ADR-050: TUI 声明式行数预算（LayoutSpec / FrameBudget）

- 状态：accepted（业主 2026-11-19 批准 TUI layout 改组 M1–M5；M1 落地同提交）
- 关联：ADR-033（状态区 D1）、#112-P6a（inline 钉底布局）、#149（补全无状态滑窗）

## 1. 背景

`render::build_frame` 的 reserved（正文之外的屏底区域）由**六项散落加法**组成：
`base(reserved) + completions + spacer + bg + tree + hint + events`。每加一个区域
就在 `build_frame` 里多一个 `*_reserved` 局部变量并手写连加——M2–M5 还要增删区域
（统计行上移 / `TaskKind::Shell` / 折叠规则），散加不可持续。

## 2. 裁定

1. **唯一真源**：帧区域行数预算收敛到 `shell-tui::layout`——
   - `FRAME_BASE_LINES`（reserved 基数，现 4 = 输入框边框 2 + footer 2）；
   - `LayoutSpec`（正文保底 `BODY_MIN_LINES=4` / 状态区上限镜像 `STATUS_MAX_LINES`
     （真源 `status_area::MAX_LINES`）/ 统计行 `STATS_LINES` / 淡出阈值
     `SHELL_TASK_RETAIN_SECS=30`，M2/M3 启用前登记为 0/30 不改行为）；
   - `FrameBudget`（一帧六项实测值的**显式求和器**，`reserved_total()` 为唯一入口）。
2. `build_frame` 保持纯函数；`FrameCtx` 与帧输出**逐字节不变**（现有帧单测兜底）。
3. M2–M5 的预算调整**只改本 crate 的 layout 表**与 `build_frame` 对应项，不再新增
   散落的 `*_reserved` 手写连加。

## 3. M1 契约兼容说明（L2 判据）

| 载体 | 改动 | 兼容性 |
| --- | --- | --- |
| `shell_tui::layout` | **新增**模块：`FRAME_BASE_LINES` / `LayoutSpec` / `FrameBudget` | 纯新增，无破坏 |
| `render::build_frame` | 内部 reserved 求和改走 `FrameBudget::reserved_total()` | 私有实现细节，函数签名与输出不变 |

**判定**：未触及 `proto/`、`docs/schema/`、wire 字段 ⇒ L3/L4 无字段级风险；
L2 要求的「兼容说明」即本节。

## 4. 里程碑（M1–M5）

- **M1**（本提交）：LayoutSpec/FrameBudget 收口，逐字节等价。
- **M2**：状态区下沉合并——删 `bg_task_line` 与 events 独立区并入状态区；
  统计行上移到输入框上方（`STATS_LINES=1`、`FRAME_BASE_LINES` 4→3）、footer 瘦身 1 行。
- **M3**：`TaskKind::Shell`——bash 工具调用全生命周期入树（含 `bash_bg`），
  完成态 30 秒淡出（`SHELL_TASK_RETAIN_SECS`）/ 失败态驻留到下次用户输入；
  接线点 `cli/src/tui_session.rs`（`ToolStarted/ToolFinished` 映射）。
- **M4**：折叠规则——正文 < `BODY_MIN_LINES` 时状态区折叠单行摘要；
  小屏（<10 行）只留统计行 + 输入框。
- **M5**：Fullscreen（`tui_document.rs`）同步分区（状态区不折叠）。
