# TUI 布局设计（shell-tui）

> 真源 = `crates/shell-tui/src/render.rs` 的 `build_frame`（唯一组帧函数）。
> 本文是布局的**地图**；行为细节以代码与行内注释为准，冲突时改本文。

## 范围

- 覆盖：备用屏内每帧的分区结构、出帧顺序、行数预算、各区域的代码锚点。
- 不覆盖：渲染管线（`screen.rs` 差量绘制）、状态区树内部结构（`status_area.rs`）、补全候选来源（`cli` 层）。

## 总模型：底部锚定活动区 + 原生 scrollback（#97 / #112）

完整历史**不画在自绘屏上**——会话层经 `commit` 把已定稿内容落到**终端原生 scrollback**（退出备用屏后可原生回看 / 搜索 / 复制）。备用屏（`?1049h`，`screen.rs`）每帧整屏重绘**底部活动区**，`build_frame`（`render.rs:796`）是唯一组帧真源。

```mermaid
flowchart TD
    subgraph term["终端原生 scrollback（帧外，commit 落盘）"]
        HIST["用户输入 / 助手回复 / 工具块 / 分隔空行"]
    end
    subgraph alt["备用屏 ?1049h · 每帧重绘，钉屏底"]
        direction TB
        BODY["① 正文活动区 ctx.text（流式 pending 尾部，软折行）"]
        Q["② queued_line 排队行"]
        HINT["③ activity_hint 阶段提示行"]
        BG["④ bg_task_line 后台任务摘要行"]
        TREE["⑤ 状态区树 StatusArea（上带 1 空行）"]
        SP["（spacer 空行，恒 1 行）"]
        COMP["⑥ 补全菜单 CompletionView"]
        TB["⑦ 输入框上边框（内嵌状态段 / ↑ N more）"]
        IN["⑧ 输入行 > ctx.line"]
        BB["⑨ 下边框（纯横线）"]
        EV["⑩ events 瞬时事件行（≤3）"]
        F1["⑪ footer 第一行 cwd (分支) • 会话名"]
        F2["⑫ footer 第二行 计数·上下文 / 模型·档位"]
        BODY --> Q --> HINT --> BG --> TREE --> SP --> COMP --> TB --> IN --> BB --> EV --> F1 --> F2
    end
    HIST -.commit.-> alt
```

## 帧内出帧顺序（`build_frame` 真源）

| # | 区域 | 数据来源 | 代码锚点（render.rs） | 说明 |
|---|------|----------|----------------------|------|
| ① | 正文活动区 | `ctx.text` | 886–957 | 未提交流式块尾行；#166 头部行只预估折行数不实际 wrap；#112-P6f 按显示宽度软折行（CJK 不劈字）；被裁行数 → ⑦ `↑ N more` |
| ② | 排队行 | `ctx.queued` | 959–963 | `None` 不占行 |
| ③ | 阶段提示行 | `ctx.activity_hint` | 965–975 | #167 S2；只渲活动区，**不入 transcript** |
| ④ | 后台任务摘要行 | `ctx.bg_task_line` | 977–986 | 「有多少在跑」一眼结论；空不占行 |
| ⑤ | 状态区树 | `ctx.status_area` | 836–856 | ADR-033 D1；树自带 1 行前置空行；`MAX_LINES=6` 硬上界，溢出 `… +N` |
| — | spacer | 常量 | 859, 1019–1020 | #112-P5b **无条件** 1 行，隔开内容区与输入框 |
| ⑥ | 补全菜单 | `ctx.completion` | 819–834, 1035–1035 前段 | #149 P3：画在**输入框外**（上边框之上），不受输入框高度限制；候选由调用方给，渲染层以 `sel` 为锚的**无状态滑窗** `COMPLETION_VISIBLE` 行 |
| ⑦ | 上边框 | `status_in_border` + `hidden` | 234–313, 1040 | 空闲=纯横线；运行中嵌 `spinner + 7态标签 · ⚙ 工具 · skill: N · nodes d/t`（pi `embedWorkingStatus`）；`hidden>0` 嵌 `↑ N more`（pi `createScrollBorder`） |
| ⑧ | 输入行 | `ctx.line` | 1042–1057 | `> ` 前缀；多行（Ctrl+J，#156）续行 `  ` 对齐；#112-P7 软折行不丢字；硬件光标经 `frame_input_cursor` 反查定位（兼 IME 候选窗锚点） |
| ⑨ | 下边框 | `c.border × sep` | 1059–1060 | **纯横线**（#136 TUI-3：`↑ N more` 属上边框语义） |
| ⑩ | events 行 | `ctx.events` | 1062–1076 | 业主需求 2026-11-04；下边框与 footer 之间；≤3 行（`tui_session.rs:1530` `len>=3` 挤最老）；TTL 红 30s / 黄 10s / 绿 5s（`EV_TTL_*`）；色为 token 级 SGR |
| ⑪ | footer 第一行 | `footer_pwd_line` | 1078–1084 | #136 TUI-2，pi 1:1：`cwd (分支) • 会话名`，整行 dim；cwd 做 `~` 缩写 |
| ⑫ | footer 第二行 | `footer_stats_line` | 1085–1092 | 左=计数 + 上下文用量（>90% err 色）+ `↑in ↓out` token；右=`模型 • 档位` 右对齐 |

## 示意（典型帧）

```
…（原生 scrollback：已 commit 的完整历史，帧外）…
┄┄┄┄┄┄┄┄┄┄┄┄ 备用屏，以下每帧整屏重绘 ┄┄┄┄┄┄┄┄┄┄┄┄
 ⚙ 正在读取 crates/shell-tui/src/render.rs 128 行…   ← ① 正文活动区
 ⏳ 排队第 2 位                                      ← ② 排队行
 ● 阶段：检索中                                      ← ③ 阶段提示
 ▣ 2 个后台任务运行中                                ← ④ 后台摘要
                                                     ← spacer（恒有）
 ◈ subagents                                        ← ⑤ 状态区树 ┐
 ├─ reviewer   running                                            ├ ≤6 行
 └─ tester     done                                               ┘
 /compact   压缩当前会话上下文                        ← ⑥ 补全菜单（滑窗）
 ─────── ⠸ Thinking · ⚙ read_file · skill: 2 · nodes 1/3 ──────  ← ⑦ 上边框
 > 帮我看看这个 layout                               ← ⑧ 输入行
   的实现
 ──────────────────────────────────────────────────  ← ⑨ 下边框（纯横线）
 ⓘ Copied 128 chars                                  ← ⑩ events
 ~/Development/onedotnet/sox.bot (main) • soxbot    ← ⑪ footer·1（dim）
 3 msgs · 29.1%/1.0k ↑in ↓out        opus • V1.4    ← ⑫ footer·2
```

## 行数预算（`build_frame:824–874`）

```
input_rows     = 折行后的输入物理行数（≥1，#112-P7 / #156）
reserved_base  = 4                    // 上下边框 + footer 两行
reserved_total = reserved_base + input_rows
               + completions.len()    // ⑥
               + spacer(恒 1)
               + bg_reserved          // ④ 有则 1
               + tree_reserved        // ⑤ 树行数 + 1 前置空行
               + hint_reserved        // ③ 有则 1
               + events_reserved      // ⑩ 实际行数
body_lines     = height − reserved_total（下限 1）   // ① 正文可见区
```

推论：⑤状态树 / ⑥补全菜单每长一行，①正文可见区就矮一行——⑤ 封顶 6 行、⑥ 滑窗封顶 `COMPLETION_VISIBLE` 行正是为此。

## 上边框降级链（⑦，`top_border_line:234`）

```
宽度够： ── <状态段> ────── <↑ N more> ──────      （两者并存）
放不下： 状态段降级为只剩 spinner，再判一次
仍不够： ── <spinner> ──（最后一级只剩转轮）
```

冲突时 `↑ N more` 优先：只要有被裁行数（`hidden>0`），状态段先让位降级（测试锚定 `render.rs:2601` 一带）。⑨ 下边框**永远**是纯横线。

## 依赖

- `screen.rs`：备用屏进退、差量绘制、光标定位（消费 `build_frame` 产物）。
- `status_area.rs`：⑤ 的树结构与渲染（`MAX_LINES=6` 唯一截断点）。
- `cli/tui_session.rs`：events 环（`VecDeque`，≤3 + TTL）、候选计算（`/` 命令与 `@path`）。

## 失败模式

| 场景 | 行为 |
|------|------|
| 终端过小（<40 列 / <12 行） | `width.max(40)` / `height.max(12)` 下限钳制；`body_lines` 下限 1（degenerate 守卫，测试 `build_frame_guards_degenerate_size`） |
| 状态区树与正文重叠 | reserved 按树实际行数计（`render.rs:840` 注释），不会重叠 |
| events 超 3 条 | 调用侧（`tui_session.rs:1530`）挤掉最老条目 |
| 补全候选超滑窗 | 无状态滑窗以 `sel` 为锚，选中项恒在窗内 |

## 可观测性

- 每帧产物为纯字符串（`\r\n` 分隔，#94：raw mode 无 ONLCR）；诊断可在 `build_frame` 返回处打断点/加日志，无需进渲染管线。
- 版本号随构建注入日志（§5 版本规则），布局异常先核对终端上报的 width/height。

## 回滚方案

布局改动全部收敛在 `build_frame` 及其辅助函数；回滚 = 还原对应 commit，无迁移态。区域增删必须同步更新本文的顺序表与预算公式（本文与代码不一致视为文档缺陷）。

## 关联

- [decisions/](../decisions/README.md)：ADR-023（D-9 活动区裁剪）、ADR-033（D1 状态区树）
- `docs/tasks/fastlane.md`：#97 / #112 / #136 TUI-2/3/5 / #149 P3 / #156 / #166 / #167 S2 各条记账
