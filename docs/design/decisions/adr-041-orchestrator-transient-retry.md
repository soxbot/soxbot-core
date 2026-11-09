# ADR-041: 编排层 transient 错误重试——语义定案与 #152 骨架确认

- 状态: Accepted（2026-11-04，Issue #179 T1）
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
