# Backlog — 状态栏显示 intent 裁断模型（`plan-intent-status-bar` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-intent-status-bar.md`（状态 confirmed，2026-12-14）
- Issue：#218
- 确认日期：2026-12-14
- 状态：done（S1–S3 完成，2026-12-14）

## 1. 范围摘要

- Goal: TUI 底部 token 统计行右侧，在 intent 路由生效时显示 `裁断模型 (intent) → 执行模型 • 档位`，让业主每一眼都能看到「这一档配置下谁在裁断、谁在执行」。
- Acceptance criteria: 见计划文档 §Acceptance criteria 的 AC-1–AC-5。
- Out of scope（计划文档已否决，不入板）：
  - 逐轮动态（随每轮 `IntentRouted.to` 换显示）——D1 否决；
  - 同 provider 省略前缀——D2 否决；
  - 状态区另起一行——D3 否决；
  - 路由未生效时打 ✗ 标——D4 否决（继续走瞬时事件 `IntentRoutedDisabled`）。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | `footer_stats_line` 右段在 `intent_model=Some` 时渲染为 `{{intent}} (intent) → {{model}}[ • 档位]`；`None` 时输出与改动前逐字节相同；窄屏走既有 `truncate_cols` | — | `TC-ISB-1-1`：`Some("jev/x")` + `model="p/m"` + `thinking=None` ⇒ 右段 == `"jev/x (intent) → p/m"`；`TC-ISB-1-2`：`Some(..)` + `thinking=Some("high")` ⇒ 右段以 ` • high` 结尾；`TC-ISB-1-3`：`None` ⇒ 与改动前快照逐字节相同（含 `thinking off` 分支）；`TC-ISB-1-4`：width=20 且右段超宽 ⇒ `visible_cols(行) ≤ 20` 且含 `…` 或截断尾；既有 `tui2_stats_line_layout_colors_and_no_fabrication` 保持绿 | `crates/shell-tui/src/render.rs`（`FrameCtx` 增 `intent_model: Option<&'a str>`、`footer_stats_line` 签名增参、两处测试夹具 L2017 / L2474 补字段） | M | done |
| S2 | cli 接线：`intent_active` 状态机 + `make_ctx` 传值 + `IntentRoutedDisabled` 置 false | S1 | `TC-ISB-2-1`：`decision.enabled=true` 且 `decision.model=Some` ⇒ 初始帧 `ctx.intent_model == Some("jev/x")`；`TC-ISB-2-2`：`decision` 缺段 / `enabled=false` ⇒ `ctx.intent_model == None`；`TC-ISB-2-3`：收到 `RunEvent::IntentRoutedDisabled` 后 ⇒ `intent_model == None`（且后续帧保持 None）；`TC-ISB-2-4`：`/model` 切换后 ⇒ 执行模型随之变化、intent 段不变 | `crates/cli/src/tui_session.rs`（`intent_active: bool` 字段、L2063 事件臂置 false、L5178 `make_ctx` 增参、L5264 / L10580 两处调用点） | M | done |
| S3 | `render_gallery` 加一帧「intent 生效」样例；fastlane 记账 | S1, S2 | `TC-ISB-3-1`：`cargo run -p soxbot-cli -- --render-gallery`（或既有 gallery 入口）输出含 `(intent) →` 字样；`TC-ISB-3-2`：`fastlane.md` 新增一行含 commit 与受影响门禁 | `crates/cli/src/`（gallery 样例）、`docs/tasks/fastlane.md` | S | done |

> 纪律（to-backlog §1–§2）：
> - 每条切片独立可演示、独立可验收，大小适配单个上下文窗口；
> - `blocked_by` 只写**真实前置**，无边即并行可派（fanout 时排除有边的条目）。

### 2.1 TC 前缀声明

本计划用 `TC-ISB-<slice>-<n>`（Intent Status Bar）。**已核空闲**：`grep -rn "TC-ISB" docs crates scripts` 命中 0；`gh issue list --state all --search "TC-ISB in:body"` 命中 0（2026-12-14）。

## 3. 关键路径与并行度

- 关键路径：**S1 → S2 → S3**（线性，三跳）。
- 无可并行条目：S2 依赖 S1 的 `FrameCtx` 字段，S3 依赖 S1+S2 的最终渲染形态。

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-14 | S1 | `918dd26f` | unit,coverage,ci-check,i18n | 绿 | `FrameCtx.intent_model` + `footer_stats_line` 拼接 + 4 测（TC-ISB-1-1~1-4）；**实际构造点 9 处**（台账只列 2 处）：render.rs 2 / backend.rs 2 / tui_document.rs 2 / tui_session.rs 3（均无 `..Default::default()`） |
| 2026-12-14 | S2 | `918dd26f` | 同上 | 绿 | `TuiInfo.intent_model` + 纯函数 `intent_initial_model` / `intent_str` + 主循环 `intent_active`（`IntentRoutedDisabled` 置 false）+ 2 测（TC-ISB-2-1~2-4） |
| 2026-12-14 | S3 | `918dd26f` | 同上 | 绿 | **偏离 AC-5 前提**：`render_gallery` 18 节全走 `TuiDocument::render_lines`、**不含统计行** ⇒「若含 stats 行样例」不成立，不新增节（`SECTIONS=18` 被 e2e A1 + 单测钉死）；改为 80 列固定宽样例测试（TC-ISB-3-1） |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。

## 5. 实现约束（从计划文档继承，防实现时跑偏）

1. **配置态显示**：只依赖 `config.decision` + `intent_active` 标志，**不订阅** `IntentRouted` 事件（D1）。
2. **不造数**：`intent_model=None` 时右段必须与改动前**逐字节相同**——不得留空括号、不得打 `(intent)` 空壳（AC-2 / ADR-023 口径）。
3. **provider 写全**：`decision.model` 形如 `jingyuan/jev-latest`，原样显示，不做同 provider 省略（D2）。
4. **`showInTui=false` 不影响状态栏**：❓1 落定——状态栏是配置态，与过程事件开关无关。
5. **装配失败只走既有通道**：`IntentRoutedDisabled` ⇒ `intent_active=false`，不新增跨 crate 的 `ModelRouter::assemble` 调用（❓2 乙）。
6. **`FrameCtx.provider_model` 唯一消费点是 `footer_stats_line`**（计划 F3）——改签名前先确认 `rg "provider_model" crates/shell-tui` 仍只有那一处。
