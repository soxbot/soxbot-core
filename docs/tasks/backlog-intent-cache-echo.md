# Backlog — intent 路由缓存 + turn 结束回显模型（`plan-intent-cache-echo` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-intent-cache-echo.md`
- 确认日期：2026-12-18
- 状态：done（S1+S2+S3 全部收口，2026-12-19）

## 1. 范围摘要

- Goal: ① intent 路由「配置未变 = 跳过判定」——同会话内路由配置未变则不再向裁断模型发请求，沿用上一轮分档；② 每个 turn 结束后，TUI 会话流回显一行本轮实际生效的模型名（`provider/model`）。
- Acceptance criteria:
  - AC-1 配置未变 ⇒ 第二轮零裁断请求（mock 计数）+ journal 带 `cached:true`
  - AC-2 任一签名相关字段变化 ⇒ 缓存失效重判
  - AC-3 缓存缺失/损坏 ⇒ fail-open 照常判定
  - AC-4 每 run 结束（含失败/取消终态）恰回显一行生效模型
  - AC-5 路由未启用也回显主力模型
  - AC-6 既有钉板（每 run 至多一条 `intent-route` 行、showInTui 闸门、状态栏布局测试）全绿，覆盖率不降
- Out of scope: 裁断窗口（方案 B）、会话摘要判定（方案 C）、状态栏回显、`/intent-refresh` 手动命令、跨进程缓存持久化。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | **tracer**：路由判定结果缓存端到端——同会话第二轮零裁断请求、journal 行带 `cached:true`，配置变化/缓存损坏即失效重判 | — | 单测：mock 计数（第二轮 0 发裁断 HTTP）+ journal 回放见 `cached:true`；失效矩阵（decision 段/主力模型/key 存在性任一变化 ⇒ 重判）；fail-open（缺失/损坏 ⇒ 判定）；`RunOnceOutcome` 带出 `effective_model`（`provider/model` 串）供 S2 消费 | `crates/runtime/src/run.rs`（`apply_intent_routing` 接线 + 缓存读写）、`crates/core/src/session/journal.rs`（行形态扩展） | M | done |
| S2 | **回显**：每个 run 结束（成功/失败/取消终态）TUI 会话流恰一行 `⟳ 模型：<provider/model>`；路由未启用照显主力模型 | S1 | 单测：终态三臂（Succeeded/Failed/Cancelled）各恰一行；`decision.enabled=false` 仍有回显；i18n 三语入 `messages.rs`；状态栏既有钉板与 `intent-route` 行纪律测试不回归 | `crates/cli/src/tui_session.rs`、`crates/cli/src/tui_bridge.rs`、`crates/core/src/i18n/messages.rs` | M | done |
| S3 | **记账收口**：`fastlane.md` 追加各行 + 台账 §2 打勾 + 受影响门禁集合全绿 + `classify-change.sh` 复核 | S1, S2 | `bash scripts/gate.sh all` 或受影响门禁子集全绿；fastlane 每 commit 一行；本表 §4 执行记录完整 | `docs/tasks/fastlane.md`、本文件 | S | done |

> 纪律（to-backlog §1–§2）：
> - 每条切片独立可演示、独立可验收，大小适配单个上下文窗口；
> - `blocked_by` 只写**真实前置**，无边即并行可派（fanout 时排除有边的条目）；
> - **宽面重构例外**：S1 触碰共享 crate 载荷面（`RunOnceOutcome`），故 S2 串行于 S1——这是真实前置（事件载荷先存在，回显才有数据可渲染），非偏好。

## 3. 关键路径与并行度

- 关键路径（最长 blocked_by 链）：S1 → S2 → S3
- 可并行：无（三条全链依赖；S1/S2 共触 `run.rs` 载荷面与事件面，不宜 fanout）

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-19 | S1 | `07eaa094` | unit,coverage,ci-check,i18n,contract | 绿 | 缓存源语义修正一处（`cached` 是观测面非开关）；ADR-061 同提交；S2 解锁 |
| 2026-12-19 | S2 | `c3377f5` | unit,coverage,ci-check,i18n | 绿 | 回显落地：`RunEvent::EffectiveModel`（瞬时行，不迁 7 态/不上 wire）+ `TuiEffModel` 三语 + runtime 两入口兜底（路由未启用 ⇒ 回落判定前主力，S1「另行兜底」注释落地；journal 行口径不动）+ cli 四处 run 线程出口接线；测试 +7（runtime 3 + cli 4，含旧断言按 S2 语义更新） |
| 2026-12-19 | S3 | `99e8c3e`+收口追认行 | ci-check | 绿 | 验收项已随 S2 收口提交满足（fastlane 行 + 台账打勾 + 门禁全绿 + classify 复核）；S1 fastlane 漏记行由追认行补齐 |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
> 升格 Issue 的条件（发布批次 / Epic / 业主明示）见 AGENTS.md §4 R4/R6；发布批次 Release Note 引用本表 id。

## 5. 不在本台账的内容（防蔓延）

以下来自 plan 的 Out of scope，**明确不在**本台账：

- 裁断窗口 / N 轮后停判（方案 B）
- 判定携带会话摘要（方案 C）
- 状态栏（status bar）内回显模型
- `/intent-refresh` 等手动失效命令（D6=A：配置变化/换会话自然失效，`config_ops::set` 单点写盘已覆盖）
- 跨进程/跨会话缓存共享