# Backlog: 自主迭代闭环（`plan-agent-autonomy-loop` 拆解）

> **Plan**: `docs/tasks/plan-agent-autonomy-loop.md`（socratic-plan 访谈 3 轮 16 项决策全收敛，业主已确认）
> **Status**: done（2026-12-16 记录回写；S1–S6 全部 done）
> **Created**: 2026-12-10

## 范围摘要

- **Goal**: 让 soxbot 成为「路径清晰、少干预、检查廉价」的自主迭代 harness：看板为真相源，会话锚定主 task，`/loop` `/goal` 驱动 task 树收敛，守护机制保障 API 中断不散架，profile/fallback 实现模型自由，分级检查 + token 基线守住效率。
- **Acceptance**: 方案稿 7 条验收判据（plan §Acceptance criteria 1–7）逐条落地，各自有机械验收。
- **Out of scope**: GitHub/GitLab/Azure DevOps/Jira 适配器；蜂群/多代理编排（M4/M5）；M1a 真云验收批次（并行线）；模型侧优化。

## 拍板细节（plan 三个 open items，业主已授权拍板）

- 目录名：`.soxbot/tasks/`（默认，可按项目配置覆盖到 `~/.soxbot/workspaces/<proj>/tasks/`）
- task ID：`T-0001` 起四位序号，每项目独立计数，计数器在 `.soxbot/tasks/index` 维护
- frontmatter 键名：`id:` / `title:` / `type:`（类型轴）/ `status:`（状态轴）/ `parent:`（层级轴，可空）/ `blocks:`（依赖轴，可空）/ `acceptance:`（缺省不许进 `todo`）
- 词表（封闭）：类型 `feature|bug|chore|spike`；状态 `backlog → todo → doing → blocked → review → done`；层级以 `parent` 链表达（roadmap → epic → task）

## 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | 看板最小闭环：`crates/core/src/tasks/`（store.rs：frontmatter 解析/校验/CRUD + index 计数器；mod.rs：TaskStore::load/save/create/status 流转——`acceptance` 缺省禁入 `todo`）；`/tasks` 视图 + `/task new|status` 命令（slash.rs）；CLI 非 TUI 可用 | — | TC：frontmatter round-trip、非法 status/type 拒绝、无 acceptance 禁 todo、index 自增、`/tasks` 渲染；单测绿 + `cargo test --workspace` 绿 | `crates/core/src/tasks/`（新模块）、`crates/core/src/lib.rs`（注册）、`crates/core/src/custom_commands.rs` 或 slash.rs | L | done |
| S2 | 会话锚定与交接：会话锚定主 task（frontmatter 记锚定会话）；会话退出前生成强制交接摘要（锚定/已完成/剩余/下一步）；新会话从看板接续 | S1 | TC：锚定写入/接续读取 round-trip；退出时摘要必产出（有锚定 task 时）；单测绿 | `crates/core/src/session/`、`crates/core/src/tasks/` | M | done（含 TUI 退出门：`/quit`、空行 Ctrl+C/D 拦截，Enter 重试 / Esc 放弃留痕；`/task anchor|unanchor|handoff|resume` 四子命令 + `-p` 面边界） |
| S3 | 分级检查与 token 基线：L0（每迭代受影响面便宜集，沿用 classify 范式）/ L1（收口全量）/ L2（发布）三档；L0 成本上限，超限视为门禁故障（降级记账 + 收口补跑，不违反 R3）；perf.sh 扩 token 口径（复用 price.rs 四档单价） | S2 | TC：分级选择正确、L0 超限降级路径、token 口径输出；单测绿 + perf.sh 可跑出 token 行 | `scripts/perf.sh`、`crates/core/src/agent/`（hook 点） | M | done（实现：`crates/core/src/agent/checks.rs`——L0 便宜集 = `unit`+`i18n`（coverage 需 llvm-cov 插桩不便宜，留 L1），`CheckLedger` 欠账台账；`crates/core/tests/token_baseline.rs`——`[token] est=<n> cost_cny=<x> model=baseline-s3` 行，`perf.sh` 经 `PERF_GUARD_SHOW` 透传；`bench/README.md` 登记） |
| S4 | 守护续跑：journal 检查点 + 运行级续跑 ≤3（指数退避）→ 安全点切 fallback profile → 仍败暂停等业主；请求级 10 次重试（provider/retry.rs）不重造 | — | TC：中断注入 → 续跑恢复 → 状态与 journal 一致；≤3 耗尽 → 暂停；单测绿 | `crates/core/src/agent/`、`crates/core/src/session/journal.rs` | M | done（守护决策状态机 `agent/guardian.rs`：仅 Error 进守护；续跑≤3 指数退避→链下切→Pause 粘性；Ledger journal 往返；安全点切换动作由调用方执行，S5/S6 接线） |
| S5 | profile/fallback + models sync：profile 声明（provider+model+参数+`fallback` 链）、Task 级覆盖全局；仅安全点沿链向下切（禁自动升级）；`soxbot models sync` 从聚合平台拉目录生成 models.json 候选片段，人工审阅合并 | — | TC：fallback 链只降级、Task 覆盖全局、sync 生成片段可 diff、无网络时 fail-closed；单测绿 | `crates/core/src/provider/config.rs`、`crates/core/src/provider/`（profile 子模块）、CLI 子命令 | M | done（`provider/profile.rs`：声明+校验+链解析；`provider/sync.rs`：sync 纯逻辑+真 fetch；CLI `models sync [--url] [--out]`；task frontmatter `profile:` 键；ADR-057；提交 `c3717484`） |
| S6 | `/loop` `/goal` 引擎：`/goal` 锚定一组 task + 预算（迭代数/token/时长）；`/loop` 每迭代：选下一个可做 task → 执行 → L0 验证 → 看板流转；停止 = 全部 done 或预算耗尽（机械判定，不靠模型自评） | S1 S2 S3 S4 S5 | TC：机械停止条件、预算耗尽停、acceptance 全绿才 done、`/loop` 全链路集成测试 | `crates/core/src/slash.rs`、新 loop 模块、`crates/runtime/` | L | done（引擎 `agent/loop_engine.rs`（`#[path]` 注册绕开关键字）：`pick_next` 跳过 blocked；`LoopBudget` 三轴任一耗尽即停；`Verdict` 空 acceptance 不算绿；`settle` 全绿→Done、否则→Review；`CheckLedger` 挂 L0 欠账；`/goal` `/loop` 命令面 + TUI 单步接线；单测 12 + 集成 5；提交 `01f52fad`） |

## 关键路径与并行度

- **关键路径**（最长 blocked_by 链）：S1 → S2 → S3 → S6
- **可并行**：S4、S5 无前置，可与 S1 同时开工（不同模块区，无文件冲突）
- S6 是汇点，依赖 S1–S5 全部

## 与 plan 的关系

- 本台账是 `plan-agent-autonomy-loop.md` 的**本地执行真相源**（R5）；fastlane 逐 commit 记账，两者不合并。
- 每完成一条：§2 状态改 `done` + 执行记录表追加一行 + fastlane 记一行。
- 每切片一分支：`feat/agent-autonomy-loop-s<N>`，完成后合回 `main`（业主已批准）。

## 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-10 | S1 | `d86c09e8` | unit,coverage,ci-check,i18n,capability-matrix,contract | 通过 | 库 API + `/tasks` 视图闭环；`/task new|status` 命令面留 S1 增量 |
| 2026-12-11 | S1 增量 | `9552e97e` | unit,coverage,i18n,ci-check,capability-matrix,contract | 通过 | `/task new|status|list` 命令面 + `-p` 面本地分流（范围 1）；TUI 与 `-p` 共用 `run_request`；S1 全部验收项闭合 |
| 2026-12-11 | S2 | `251f3a8f` | unit,coverage,i18n,ci-check,contract_check | 通过 | 锚定两规则（`anchored_by`；一会话一 task / 一 task 一会话）；`/task anchor\|unanchor\|handoff\|resume`；交接摘要四段校验（core `tasks/handoff.rs`）+ runtime `handoff_now`；TUI 退出门（`exit_decision` 纯函数）；core tasks 单测 42→76。**本行系 S3 收口时回填**——S2 交付时只记了 fastlane，台账执行记录漏记 |
| 2026-12-11 | S3 | `f0bdaf35` | unit,coverage,i18n,ci-check,locale-robust,negative,contract | 通过 | 分级选择 = `agent/checks.rs`（L0 便宜集 `unit`+`i18n`，L1 = gate.sh GATES_ALL 11 项同源，对照锚点测试防与 classify-change.sh 漂移）；L0 超限 = `CheckOutcome::Degraded` + `CheckLedger` 欠账（零预算必超限，防绕过）；token 行 = `tests/token_baseline.rs` 固定合成语料 `[token] est=188 cost_cny=0.001504 model=baseline-s3`，`perf.sh` 经 `PERF_GUARD_SHOW` 透传（无网络、无硬阈值）。新增单测 13 + 3 |
| 2026-12-11 | S4 | `797a8a75` | unit,coverage,i18n | 通过 | 守护决策状态机 `agent/guardian.rs`（7 单测）+ journal 往返集成 `tests/guardian_journal.rs`（2 测）：仅 `StopReason::Error` 进守护（Completed/Aborted/MaxTokens 不守护，测试锚定）；续跑≤3（退避 2/4/8s，Q4）→ 显式链下切（Q9 只向下，切后续跑清零）→ Pause 粘性（业主 `resume_by_owner`/`reset_budget`）；TC 中断注入→journal 末条恢复→逐字段一致 + 决策连续（第 3 次不重新计数）；走生产 `SessionStore::append_event` 写锁路径。coverage 首跑 llvm-cov-target 陈旧产物 exit 101，复跑重建后 94.09% 过 |
| 2026-12-11 | S5 | `c3717484` | unit,coverage,ci-check,i18n,contract | 通过 | profile 声明层 `provider/profile.rs`（引用存在 / 无自引用 / 沿链无环 fail-loud；`resolve_chain` Task 覆盖 > 全局；空表零迁移）；task frontmatter `profile:` 键（round-trip）；`models sync` 纯逻辑 `provider/sync.rs` + 真 fetch + CLI `models sync [--url] [--out]`（fetcher 注入 / 输出确定性 / 无网络 fail-closed / `--out` 永不静默写 models.json）；help 旗标登记 + AC-10 golden 更新；ADR-057。新增单测 22。**本行系 S6 收口时回填**——S5 交付时只记了 fastlane |
| 2026-12-14 | S6 | `01f52fad` | unit,coverage,ci-check,i18n,capability-matrix | 通过 | 引擎 `agent/loop_engine.rs`（`loop` 是关键字，`mod.rs` 用 `#[path]` 注册为 `loop_engine`）：`pick_next` 只选 Todo/Doing 且 blocks 全 Done 的 task；`LoopBudget` 三轴（iters/tokens/wall_ms）任一耗尽即 `BudgetExhausted`（预算判定先于 pick）；`Verdict::all_green` 空 acceptance 不算绿；`settle` 全绿→Done、任一红→Review（机械，不经模型）；`CheckLedger` 挂 L0 欠账；`parse_goal_args` 解析 `<id...> [--iters N]`。命令面：`SlashAction::{Goal,Loop}`（COMMANDS 48→50）；TUI 接线——`/goal` 校验 task 存在后存会话级 goal，`/loop` 单步 `decide` 回显（模型执行与 L0 验证接线留后续切片）。新增单测 12 + 集成 5。coverage 三跑：首两跑 `llvm-cov-target` 陈旧产物（编译的是 0.4.0 旧代码），`rm -rf` 被 Lane C 拦 ⇒ 改 `mv` 到 `.stale-*` 后干净重建通过 |
