# Backlog — session journal seq 竞争（`plan-session-journal-seq-race` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-session-journal-seq-race.md`
- 确认日期：2025-12-08
- 状态：**done**（S1 `d5f3a46` / S2 收口 / S3 #210 已立案已修；台账收口提交随本笔）

## 1. 范围摘要

- Goal: 消除 journal seq 竞争——「seq 会话内严格连续」不变量在异步 delegate 全链（W1–W4）下成立；修复落在 `SessionStore` 层统一串行化（D1=会话级写入锁）。
- Acceptance criteria: ① N 线程并发 `append_event` 同一会话 → 重放校验 seq 严格连续（修前必红）；② W3 批量 fanout 多 worker 并发写父 journal 有测试覆盖；③ `scripts/classify-change.sh` 选出门禁全绿；④ 写入面锁归属核对表随实现复核更新并留痕 fastlane。
- Out of scope: 加载器自修复放宽（D2：加载器不动）；集中式单一 writer 重构（D1-B 弃）；34f7320c 失败根因的**修复**（S3 仅排查，若发现独立 bug 另立案）；journal 文件格式变更。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | `SessionStore` journal 写路径统一过会话级写入锁（`append_event` / `journal_run_state` / `append_compact` / fork·import `copy_journal_lines` 全覆盖），seq 分配与落盘原子化；并发回归测试：N 线程并发 append 同一会话，重放校验 seq 严格连续通过（修前必红）；锁中毒路径保持 fail-open 语义并有测试 | — | 新增并发回归测试通过（含修前红验证）；`bash scripts/classify-change.sh` 选出门禁全绿；`crates/core/src/session/store.rs` 相关既有测试不回归 | `crates/core/src/session/store.rs`、新增测试文件（`crates/core/src/session/` 测试区）、`docs/tasks/plan-session-journal-seq-race.md`（§2 表复核） | M | done `d5f3a46`（顺带修 TUI /plan 持久化布局缺陷：<dir>/<sid>/journal.jsonl → store 真布局，新增 append_mode_persisted 入锁面；resume 读路径同修） |
| S2 | W3 批量 fanout 竞争点验证纳入 S1 锁面：多 worker 并发写父 `delegate.finished` 的竞争场景有专项测试覆盖，确认 S1 锁面已覆盖 W2/W3 两条异步臂 | S1 | 多 worker 并发写测试通过；写入面清单 W1–W4 锁归属逐条核对记录进 fastlane | `crates/runtime/src/run.rs`（测试/核对，不改锁逻辑——锁面在 S1）、`crates/core/src/session/` 测试区 | S | done（W3 留痕走 `store.append_event` 锁面内；S1 的 journal_concurrency AC-① 混合面/S2 fanout 测试覆盖多 worker 并发写；全仓 `SessionJournal::open` 审计无旁路写路径——剩余直接 open 均为纯读或测试） |
| S3 | 34f7320c 子代理启动即失败（`stopReason:"error"`）根因排查：只读复盘 + 结论记账；若有独立 bug，产出立案建议（不开工） | — | 排查结论写入 `docs/tasks/plan-session-journal-seq-race.md` 附录（或独立排查记录），含复现路径与定性；与 S1/S2 无代码耦合 | 只读：会话文件、`crates/runtime/src/run.rs` delegate 派生臂、相关日志 | S | done（#210：role 装载 fail-closed，独立 bug，已立案已修） |

> 纪律（to-backlog §1–§2）：
> - 每条切片独立可演示、独立可验收，大小适配单个上下文窗口；
> - `blocked_by` 只写**真实前置**，无边即并行可派（fanout 时排除有边的条目）；
> - S1 是本计划的宽面改动（覆盖全部 journal 写入路径），按 expand→contract 语义单条承载，不再细拆。

## 3. 关键路径与并行度

- 关键路径（最长 blocked_by 链）：S1 → S2（2 步）。
- 可并行：S3（与 S1/S2 无依赖，可与 S1 同时派）。

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-08 | S1 | `d5f3a46` | unit,coverage,ci-check,i18n | PASS | with_journal 贯通全部写/读路径；journal_concurrency 3 条修前必红验证；/plan 布局缺陷顺带修 |
| 2026-12-08 | S2 | (本笔·文档) | ci-check | PASS | W1–W4 锁归属逐条复核，无旁路写路径；测试覆盖由 S1 的 journal_concurrency 承载 |
| 2026-12-08 | S3 | — | — | done | 根因=role 装载 fail-closed（非并发拒绝）；独立 bug 已立案 #210 并已修 `f77b9d0`（方案 A 回落） |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
> 升格 Issue 的条件（发布批次 / Epic / 业主明示）见 AGENTS.md §4 R4/R6；发布批次 Release Note 引用本表 id。
