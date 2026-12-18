# Backlog — 约束库离线复核（`plan-memory-dream` 拆解）

> 产出自 `socratic-plan` 确认稿（docs/tasks/plan-memory-dream.md）+ `to-backlog`。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-memory-dream.md`
- 确认日期：2026-12-18
- 状态：todo

## 1. 范围摘要

- Goal: 新增离线复核通道 `soxbot runtime dream`——读 `constraints.json`，按 `source_verdict` 反查原始会话 transcript，由模型逐条给出「保留 / 改写 / 淘汰」三态建议；默认只出报告，`--apply` 才落盘（写前备份）。
- Acceptance criteria:
  1. 不加 `--apply` ⇒ 只打印报告，`constraints.json` 字节级不变（回归测试）；
  2. 加 `--apply` ⇒ 写前 `constraints.json.bak-<ts>`（沿用 `~/.soxbot/` 既有命名）落盘，三态生效；
  3. 模型不可用 / 输出不可解析 ⇒ fail-closed：不改库、明确报错、非 0 退出码；
  4. 反查不到 `source_verdict` 对应会话 ⇒ 保留 + 报告标 `no-source`，不送模型判定；
  5. `--max-items` 默认 16，超出截断并明示；
  6. 落痕：控制台报告 + `.bak` + 来源会话 journal 追加 `constraint.lifecycle{action=reviewed}`；受影响门禁全绿；fastlane 记账。
- Out of scope: 会话启动自动跑 / 定时任务（D10）；改 `pattern.tool`（D11）；slash 命令；改 `distill()` 抽取规则；`constraint.lifecycle` payload 结构变更（D14）。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | core 复核内核：`DreamOutcome` 三态 + 模型调用封装（复用 `config.json` 默认模型链，一批一次调用，重试 2 次）+ 三态解析与 200 字符校验（超限 / 不可解析 ⇒ `Err`）+ 纯函数单测（输入构造、解析、fail-closed 分支） | — | 单测覆盖：三态解析、200 字符边界、不可解析失败、重试后 fail-closed；`cargo test -p soxbot-core` 绿 | `crates/core/src/agent/memory_dream.rs`（新）、`learning_edge.rs`（`CONSTRAINT_MAX` 复用） | M | done |
| S2 | core 反查与写入面：`source_verdict` → 会话 journal 定位 `session_id`（反查不到 ⇒ `no-source` 保留不送模型）；`ConstraintStore` 写入面（`constraints.json.bak-<ts>` 备份 / `--apply` 落盘 / `reviewed` 事件追加到来源会话） | S1 | 集成测试：反查命中会话；命中时 apply 后 `.bak` 存在 + 文件三态生效；`no-source` 不被送判且不被改；不 apply 时文件字节级不变 | `crates/core/src/agent/learning_edge.rs`、`crates/core/src/session/store.rs`（只读复用） | M | done |
| S3 | cli 接线：`RuntimeSub::Dream` 参数解析（`--apply` / `--max-items`，默认 16）+ 分支接线 + 帮助文案 + 三语 i18n + 测试（含 fail-closed 非 0 退出） | S1, S2 | 单测/集成：`runtime dream` 无 `--apply` 只打印；`--apply` 备份并落盘；`--max-items` 截断并明示；模型失败 ⇒ 非 0 退出且库不变；`scripts/classify-change.sh` 选出门禁全绿 | `crates/cli/src/args.rs`、`crates/cli/src/main.rs`、i18n 资源 | S | done |

## 3. 关键路径与并行度

- 关键路径：S1 → S2 → S3
- 可并行：无（S3 的接线依赖 S2 的写入面；S2 与 S3 若强行并行会重复定义 `--apply` 语义）

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-19 | S1 | `7497962d` | unit, coverage, ci-check, i18n | 绿 | core `memory_dream`（14 单测）；覆盖率门禁首跑因新文件未被 git 跟踪 FAIL（`git add` 后绿）；区域覆盖 94.03% |
| 2026-12-19 | S2 | `0969c4ca` | unit, coverage, ci-check, i18n | 绿 | 反查（按 `delegate.verdict` 事件）+ 三态 plan/commit + 先备份后写 + reviewed 事件；+12 单测；区域覆盖 94.03%（`memory_dream.rs` 95.31% 行 / 94.17% 区域） |
| 2026-12-19 | S3 | 本笔 | unit, coverage, ci-check, i18n, standard, contract | 绿（coverage 基线同红，见备注） | CLI 接线（`RuntimeSub::Dream` + `--apply`/`--max-items` + 三语 i18n + 帮助）+ `dream_now`/`dream_report` 执行核 + 9 单测（dry-run 只读 / apply 备份+事件 / fail-closed 库不变 / 截断明示 / no-source 保留 / 报告段序）。**coverage 门禁红系既有工具链问题**：`cargo-llvm-cov 0.9.0` × `cargo 1.96.0` ⇒ `error: Unrecognized option: 'p'`（106 处、零 `test result:` 行），`git stash` 基线复跑同红 ⇒ 与本笔无关，按 L-V 口径不调阈值、不跳门禁，如实留痕。 |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
