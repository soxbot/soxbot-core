# Backlog: DeepSeek Harness 采纳项落地（Issue #201 / `docs/research/` 决议回链）

> **Plan**: 研究笔记决议索引（`docs/research/deepseek-harness-agent-loop.md` §4）+ Issue #201（socratic-plan 访谈已收口 D1~D9 全确认，决议留痕于 Issue §10）
> **Status**: done（2026-12-16 记录回写；S1–S5 全部 done）
> **Created**: 2025-12-04

## 范围摘要

- **Goal**: 落地 DeepSeek Harness 研究产出的 4 条无前置采纳项 + 1 条核对结论，四项语义改进全部「零配置行为逐字节不变」。
- **Acceptance**: AC-1~AC-6（Issue #201 §3 定义，含 TC-1~TC-5 测试计划单测覆盖）。
- **Out of scope**: 步级 steer 排水（4.1 另案访谈）；durable inbox / fork / 结构化输出（研究笔记判不采纳/远期）；`runtime/steer.rs` 双队列、RunOutcome 枚举改造、provider 协议层。
- **决议要点**（对照 Issue #201 §10）: D1 并入 4.7 核对为 T5；D2 `ok` 字段保留 + `stop_reason` 并存、一致性测试钉死；D3 通知载体 `Role::User` + 前缀标记；D4 T2/T3 合并同链；D5 缺口 ≤~100 行当场补（合成结果三类）；D6 重 registry（命名 + 显式序数 `order: u32` 小者先、拒绝短路、`Allow`/`Reject(Reason)` 双词、Reason 结算可见、构建期注册进 run loop 冻结）。

## 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | 工具集 diff 通知：相邻轮有效工具集不同 ⇒ 史中注入恰一条 `Role::User` 前缀标记通知（D3 判例对齐 `SteerInjected`） | — | TC-3：变化 ⇒ 恰一条注入；不变 ⇒ 零注入；单测绿 | `crates/core/src/agent/run.rs`（组装点，唯一落点） | S | done `50c8408` |
| S2 | `StopReason` 枚举与 length 粘性（4.6+4.2 同链，D4）：run.rs `finish_reason="length"` ⇒ `DelegateOutcome.stop_reason = MaxTokens` 贯通结算，不降级泛化失败 | S1 | TC-4：length ⇒ `MaxTokens` 贯通到 DelegateOutcome；单测绿 | `crates/core/src/agent/run.rs`、`crates/core/src/agent/delegate.rs`、`crates/runtime/src/run.rs` | M | ✅ done `2063232`（2026-12-06，门禁 unit/coverage 94.14%/ci-check/i18n PASS） |
| S3 | stopReason 并存兼容（D2）：`DelegateOutcome`/`ChildResult` 保留 `ok` 字段 + 新增 `stop_reason`，一致性由单元测试钉死；AC-4 既有消费点编译零改动 | S2 | TC-4 扩展：`ok` 与 `stop_reason` 一致性单元测试（error⇒false、completed⇒true 等）+ 全 crate 编译绿 | `crates/core/src/agent/delegate.rs`、`crates/runtime/src/run.rs` | M | ✅ done `6d0babd`（2026-12-06，settle_child 单一真源四臂收口 + 兜底同源 + 留痕 stopReason；门禁 unit/coverage 94.18%/ci-check/i18n PASS） |
| S4 | pre-step waterfall 钩子面（4.3，D6/D7/D8/D9）：re-registry（命名 + `order: u32`，小者先执行，首个 Reject 短路）、双词 `Allow`/`Reject(Reason)`、构建期注入进 run loop 即冻结；零配置直通实现内置 | — | TC-1：钩子拒绝 ⇒ 开轮不开步（零请求零史写入）、Reason 投给模型结算文本；TC-2：零配置 ⇒ 逐字节不变；单测绿 | `crates/core/src/agent/run.rs`（钩子面单文件/单模块）、runtime 装配层 | L | ✅ done `82b4fde`（2026-12-06，admission registry D6~D9 全按决议落地；测试 +9；门禁 unit/coverage 94.16%/ci-check/i18n PASS） |
| S5 | 中断路径 tool_use/result 配对核对（4.7，D1/D5）：产出配对结论 + 证据；缺 ≤~100 行 ⇒ 合成结果三类当场补，大缺口另案 | — | AC-5：核对结论 + 证据留痕（补记臂按结论定），快照/证据文件落 `docs/tasks/` | `crates/core/src/agent/run.rs`（中断/失败路径） | S | ✅ done `22c7f18`（2026-12-06，核对结论=缺口不可达、补记臂钉不变量；门禁 unit/coverage/ci-check/i18n PASS） |

## 关键路径与并行度

- **关键路径**（最长 blocked_by 链）：S1 → S2 → S3（stopReason 链）
- **可并行的独立起点**：S4（waterfall）、S5（核对）与 S1 无依赖，可与 S1 同时派。
- S4 是 L 尺寸——按 to-backlog §1，若单上下文窗口吃不下，可拆 S4a（钩子面类型 + registry + 直通实现）+ S4b（主环接入 + TC-1/TC-2），拆分须业主确认后再动。

## 与 Issue #201 的关系

- 本台账是 #201 的**本地执行真相源**（R5）；fastlane 逐 commit 记账，两者不合并。
- 每完成一条：§2 状态改 `done` + 执行记录表追加一行 + fastlane 记一行。
- 台账消化完毕后 #201 关单；若 S5 核对出大缺口需另案，在 #201 留痕后新开 Issue。

## 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-06 | S1 | `50c8408`（merge `5126deb`） | unit/coverage(94.14%)/ci-check/i18n | PASS | TC-1/2/3 全绿；测试实证「deferred 清空 ⇒ tool_search 撤下」语义（promote 使入口自注入面移除，通知如实报移除） |
| 2026-12-06 | S3 | `6d0babd`（merge `46aa35b`） | unit/coverage(94.18%)/ci-check/i18n | PASS | settle_child 单一真源 + 兜底同源 + 留痕 stopReason；测试 +3 全绿 |
| 2026-12-06 | S4 | `82b4fde` | unit/coverage(94.16%)/ci-check/i18n | PASS | admission registry（D6~D9）；TC-1 开轮不开步（零请求零史）+ TC-2 零配置直通；测试 +9；coverage 门禁首跑因新文件未跟踪 FAIL，git add 后复跑 PASS（机械判据，非语义失败） |
| 2026-12-06 | S2 | `2063232`（merge `46aa35b`） | unit/coverage(94.14%)/ci-check/i18n | PASS | StopReason 五态 + RunReport 载体 + 委派链贯通；resume 回放 unreachable! 既有缺陷顺带修复（#151 白名单两 kind 无 match 臂） |
| 2026-12-06 | S5 | `22c7f18` | unit/coverage/ci-check/i18n | PASS | 核对结论：缺口结构存在但不可达（persist_turn 只落 model_text，跨轮无未配对 tool_use 上 wire）⇒ 补记臂=不变量钉进代码；纯函数可单测 + 破坏性自检（禁用补记⇒红，R3） |

