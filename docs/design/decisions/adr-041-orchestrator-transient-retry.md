# ADR-041: 编排层 transient 错误重试——语义定案与 #152 骨架确认

- 状态: Accepted（2026-11-04，Issue #179 T1）；**Amended**（2026-11-19，业主裁定 A/B/C/D——API 错误处理统一设计，见文末）
- 关联: Issue #152（重试骨架落地）、Issue #179、ADR-031（限流退避 / bg 任务预算）、ADR-039（文案目录）、`crates/core/src/agent/run.rs`

## 背景

Issue #179 立案时的背景描述为「编排层无重试：流载荷无效/连接中断直接终止 run」。
T1 盘点发现该描述已**过时**：#152 已把重试器骨架完整落地，#179 的真实剩余面
收敛为「成文 + 钉板补证 + 耗时台账补强」。

## 盘点结论（#152 已覆盖面）

| #179 §2 诉求 | #152 现状 | 落点 |
| --- | --- | --- |
| transient 分类清单 | `is_retryable()`：Network / InvalidPayload / EmptyResponse / 429 / 5xx ⇒ 可重试；CredentialRefused / 4xx（非 429/5xx）/ Sse 协议错误 ⇒ 不可重试 | `core/src/provider/error.rs` |
| 退避序列 | `RETRY_BACKOFF` = 1s / 2s / 4s，上限 3 次 | `core/src/agent/run.rs:63` |
| 触发面 | ①请求前置失败 ②流中途 text_only（#166 AC-7b：零工具副作用幂等）③零载荷；**有 ToolCallDelta 不重试**（半截工具不可执行） | `run.rs` 主环三处 |
| 可中断退避 | `sleep_backoff_interruptible` 50ms 步进查 cancel；退避中取消 ⇒ 诚实 Failed（错误是真因） | `run.rs:99` |
| journal / 呈现 | `Retrying { attempt, reason }` 事件 → journal 落盘 + TUI 呈现；契约台账（次数/末次原因） | `contract.rs` |
| 外围请求面 | advisor 同源重试（#155） | `run.rs` advisor 注入 |

## 本 ADR 决策

1. **重试语义沿用 #152 实现，不另起炉灶**；#179 的价值是把它成文为本仓裁决依据，
   并补齐缺口而非重构。
2. **AC-3 耗时台账补强**（本批唯一行为增量）：`RunReport` 增 `retry_elapsed_ms`
   （退避累计实际休眠 ms；取消提前醒按实际值计）。耗尽/成功的契约台账在
   重试次数 > 0 且耗时 > 0 时追加耗时行（恒 zh 机器面）；**零退避（测试/配置）
   ⇒ 耗时 == 0 ⇒ 不写耗时行**（诚实语义，不伪造数据）。
3. **AC-7b 不放宽**：有 ToolCallDelta（半截工具调用）仍不重试——payload 语义
   不明确、不可执行，重试将产生模型可见的重复工具意图。#166 判例维持。
4. **compact 摘要 / 分类器等外围请求不纳入主环重试台账**：它们有独立失败路径
   （摘要失败降级为占位标记、分类器 fail-closed 三态），主环台账只记主链路。

## 后果

- 正向：重试行为从「代码事实」升格为「成文裁决」；耗尽错误可回答
  「重试了几次、等了多久」；零退避诚实语义防止测试面伪造耗时。
- 负向：`RunReport` 增字段 ⇒ 构造点全量补默认值（本批 5 处）；
  契约行数在重试场景 +1。
- 风险登记：B3（仅推理截断自动降档重试）与本题同源，立案时须明确边界——
  B3 是**降档换参重试**（换 thinking 档位），不是本题的**原样重发**；实现时
  复用 `retry_elapsed_ms` 台账与可中断退避，但触发条件独立判定。

## 附录：B3 闭环注记（#180）

B3 已按上述边界实现（Issue #180）：

- 触发面独立：仅推理截断（`finish_reason=length` + 空正文 + 有 reasoning）在
  `AgReasoningOnly` 判定点改道降档链——`ThinkingLevel::downgrade()` 逐级降一
  （High→Medium→Low→Minimal→Off），同请求重发（rounds 不递增，零退避——换参
  无需等待）。
- 台账分列：`RunReport.degrade_count` 与 `retry_count` **互不混计**；契约台账行
  `CtrDegradeSummary`（次数 > 0 才写）；事件 `ThinkingDegraded` 每次必派发
  （ADR-018 不静默），journal 落 `run.thinking_degraded`（结构 from/to，不焊语种）。
- 终态诚实：至 Off 仍仅推理 ⇒ 维持 `AgReasoningOnly` 失败；普通 length 截断
  （有正文）不降档（输出预算问题，降档无效）。

## Amended（2026-11-19，业主裁定 A/B/C/D——API 错误处理统一设计）

业主口径（会话拍板）：错误重试预算 10 次、路径判定统一单点管理、400 诊断不盲重、
429 细分余额/限流、余额/凭据类暂停告知。工程修正一处：**401/403 不退避重试**
（凭据被拒重发必败，归 Pause——业主原话列为「退避后重试」，方案讨论 D 已裁定）。

| # | 决策 | 落点 |
| --- | --- | --- |
| 1 | **路径判定单点化**：四处调用面（主环 send / 流中途 / advisor+council / classifier）统一消费 [`RetryPolicy::decide`]，不再各自内联 `is_retryable` 判定 | `core/src/provider/retry.rs`（新模块，单一真源） |
| 2 | **预算 3→10**：`RETRY_BACKOFF` 扩为 10 档序列 X `1,2,4,8,16,32,60,60,60,60`（60s 封顶，总等待 ≈5.2 分钟）；配置键 `retryMaxAttempts`（缺省 10；`0` = 关闭自动重试，与 `timeoutTotalSecs=0` 同款 escape hatch）；生效上限 = `min(配置, 序列长)`——测试注入短序列自动钳制 | `core/src/provider/retry.rs`、`runtime/config.rs`、`run.rs` |
| 3 | **400/413 = Fail + 诊断交付**：不盲重发（同请求重发必得同错误）；解析 body 给可行动建议（`request_too_large`/`context_length_exceeded` ⇒ `/compact` 建议；其余 ⇒ 检查方向），诊断行进 ③ 风险注记 | `retry.rs::diagnose_request_error` + 主环终局两臂 |
| 4 | **429 子分类**：body 命中余额词表（`insufficient_quota`/`billing`/`余额不足` 等中英方言）⇒ `Pause(InsufficientBalance)`；限流/未识别方言 ⇒ Retry（**fail-safe：宁可多试不可误停**）；判序余额词先于限流回落（`insufficient_quota` 含 "quota"） | `retry.rs::decide_429` + `BALANCE_BODY_KEYS` |
| 5 | **401/403 = Pause(Credential)**；402 = Pause(InsufficientBalance)：终局不重发，行动指引进 ③ 风险注记（重配 key / 充值） | `retry.rs::decide` |
| 6 | **Retry-After 支持**：`Api` 错误变体增 `retry_after` 字段（delta-seconds 形态；封顶 120s——服务端节拍不可信时的护栏）；429 限流路径优先尊重 | `client.rs`（捕获）+ `error.rs` |
| 7 | **既有裁决不放宽**：AC-7b（半截工具调用不重试）、零交付守卫、`Retrying` 禁静默、可中断退避、重试台账（次数/末因/耗时）全部维持；Pause 终态复用 `risk_notes` 通道呈现（不新增 RunOutcome 变体——60 处匹配面零扰动） | `run.rs` 主环/advisor/classifier |

行为不变量（测试钉板）：400/401/402/429-余额 **请求计数 == 1**（不重发）；
429-限流/5xx/Network 走退避至上限；`max_attempts=0` 只发 1 次；
诊断/Pause 注记经 `RunReport.risk_notes` 落契约（`amd_*` 测试族）。

负向后果：`ProviderError::Api` 增字段 ⇒ 全部构造/匹配点同步（8 处）；classifier
与 advisor 的 Unavailable 语义吸收 Pause（分类器无用户暂停面，原因照录）。

