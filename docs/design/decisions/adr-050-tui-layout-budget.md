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
     （真源 `status_area::MAX_LINES`）/ 淡出阈值 `SHELL_TASK_RETAIN_SECS=30`
     （M3 启用前登记不改行为）；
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
- **M2**（已落地，2026-11-19）：输入框**下方**区成组（业主 Q2 原话裁定：「状态这些
  都可以显示在输入框下面的区域，和 PI 一样，例如 TOKEN 的统计数据上面」）——
  顺序 = 下边框 → 状态区树 → events → token 统计行 → footer（瘦身为 1 行，
  原 footer 两行中 `cwd (分支) • 会话名` 保留、统计行上移到 footer 之上）。
  `bg_task_line` 摘要行**删除**（信息全在状态区树；计数能力由
  `StatusArea::running_count/total_nodes` 承接，M4 折叠摘要复用）。
  **口径更正**：`FRAME_BASE_LINES` 维持 4（上边框 1 + 下边框 1 + 统计 1 + footer 1），
  并非 M1 文中预估的 3——统计行移到下方后与 footer 同属基数。
  下方区三段顺序钉板：`m2_below_input_order_tree_events_stats_footer` 单测。
  **M1 文中「统计行置于输入框上方」系误读业主原话，M2 已按原话更正并在此留痕。**
- **M3**（已落地，2026-11-19）：`TaskKind::Shell`——前台 `bash` 工具调用全
  生命周期入树（接线点 `cli/src/tui_session.rs`：`ToolStarted/ToolFinished` 映射，
  `ShellToolTracker` 呈现层 id `sh-N`）。淡出**真源在本 tracker**：成功节点完成
  后驻留 `SHELL_TASK_RETAIN_SECS`(30s)，主循环每轮 `retain_due()` 判定到点收走
  （评审更正——原实现依赖 1.2s 统一终态驻留拍，30s 从未生效，规格违背已修）；
  失败节点驻留到用户下一次发消息（`note_user_submitted`），可回看 exit code。
  配对口径：`ToolFinished` 不带调用 id ⇒ FIFO 队列配对（core 工具循环串行 ⇒
  队首即精确配对）。
- **M4**（已落地，2026-11-19）：折叠规则——正文 < `BODY_MIN_LINES` 时状态区
  折叠单行摘要（`StatusArea::collapse_summary`）；小屏阈值 **14**（非本表 M1
  文中预估的 10：`build_frame` 自身把高度 clamp 到 `max(12)`，阈值必须 > 12
  才有意义——测试抓出后更正并留痕）。
- **M5**（已落地，2026-11-19）：**Fullscreen 与 Regular 共用同一帧**
  （`paint_document` 复用 `build_frame` 输出、`doc_rows = h − 实测帧行数`），
  M1–M4 的分区在 Fullscreen 下**自动生效**——无需分模式实现（原计划
  「Fullscreen 同步分区 + 状态区不折叠」被结构事实取代：同一帧不可能分模式
  出两套）。新增纯函数 `doc_rows_for(height, frame_rows)` 固化「文档区按实测
  帧行数动态让位」口径（旧注释「frame 固定 5 行」已删），M5 单测 ×2 钉板。
