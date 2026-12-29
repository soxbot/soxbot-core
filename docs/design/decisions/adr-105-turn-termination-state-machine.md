# ADR-105：Turn 终止与 Thread 生命周期状态机

- 状态：Accepted（2026-12-29）
- 关联：Epic #229 T4；上承 [adr-103](adr-103-project-harness-domain-model.md) §4（状态机）、
  [adr-104](adr-104-intent-passing-contract.md)（结果回传 / `no_reply_needed`，原因值已由
  [adr-107](adr-107-no-reply-reason-evidence.md) 取证补全）；
  落地 `crates/core/src/project/turn.rs`（纯数据契约 + 守卫判定，9 个单元测试）
- 轨道：轻轨（契约层，不做调度 / I/O；唤醒由 T5 落地）

## 背景

ADR-103 §4 定了 Turn 六终态与 Thread 状态机，但三个实现层问题未定：

1. 等待类终局（`等待 Wake` / `等待用户`）如何防孤儿？「无超时即孤儿」没有机械判据。
2. Session 完成与 Thread 完成如何隔离？现有 `RunState::Completed` 与 `ThreadStatus::Completed`
   名称相似，误推风险高。
3. `no_reply_needed` 在 Turn 层的等价语义是什么？ADR-104 §5 已定 `no_reply_reason`
   T4 不得凭常识补全，但 Turn 层仍需要一个可判定的「不再唤醒」标志。

## 决定

### 1. 六终态与终态性

`TurnOutcome` 六变体：`Continue` / `WaitForWake { kind, deadline_ms }` /
`WaitForUser { question, deadline_ms }` / `Completed { result, artifacts, requires_followup }` /
`Failed { reason, recoverable }` / `Cancelled`。`Continue` 与等待类为非终态终局
（Turn 结束 ≠ Thread 终局）；`Completed` / `Failed` / `Cancelled` 为终态。
`TurnRecord::finish` 校验后落终局，已落终局的 Turn 二次终结 fail-closed。

### 2. 等待守卫：无超时即孤儿，超时即终结

- 等待类 `validate(now_ms)`：`deadline_ms <= now_ms` ⇒ `WaitingDeadlineInPast`，不允许
  写入已过期等待；`WaitForUser` 问题文本必填。
- `ThreadWait` 记录：进入 `waiting` 必须一并写入 `condition`（`Wake(kind)` /
  `User { question }` / `Relay { correlation_id }`）与 `deadline_ms`；构造时同样
  拒绝过期 deadline。
- `assess_wait` 三态判定（T5 调度器巡检判据）：无记录 ⇒ `Orphaned`（fail-loud）；
  `now > deadline` ⇒ `Expired`；否则 `Healthy`。

### 3. 超时后果（分条件）

- **Wake 超时**：Thread 转 `failed`，原因记录为「Wake 超时」（ADR-103 §4 明文）。
- **等待用户超时**：升级为 `Needs you` 通知并重新打开等待窗口（不直接标 failed——
  用户未回复不是 Thread 失败；连续超时次数上限与通知策略在 T6 裁定）。
- **Relay 超时**：视为目标 Thread 未处理，Coordinator 重新派发或标 failed（T6 裁定；
  本 ADR 只钉「超时必须被判定、不得静默」）。

### 4. Session 与 Thread 状态隔离

`session_event_thread_effect` 恒为 `None`：Session `Completed` / `Failed` / `Cancelled`
均不改变 Thread 状态。Thread 状态只由三类事件改动：Turn 终局（`thread_status()` 推导）、
结果回传（ADR-104 `accept_result` + `from_outcome`）、等待守卫过期处置。
`ThreadStatus::can_transition_to` 迁移表与出口可达性测试（ADR-104 §6）继续有效。

### 5. `no_reply_needed` 的 Turn 级等价

`Completed { requires_followup: false }` 即 `no_reply_needed` 语义：结果已记录为终态，
不再唤醒 Coordinator 开启新 Turn；`requires_followup: true` 时 Coordinator 汇总通知
（`Finished`）。原因值已由 T6 取证并落进 `NoReplyReason`（ADR-107）；`requires_followup`
的按原因细分已由 T6 接上：`completed_for_no_reply` 使 `requires_followup == true` **当且仅当**
`holding_updates`（「暂存待汇报」），见 [adr-108](adr-108-notification-classification-and-presence.md) §6。

## 后果

- T5（Wake/Event/Relay 纵切片）直接消费 `TurnOutcome` / `ThreadWait` / `assess_wait`；
  调度器巡检必须先跑 `assess_wait`，孤儿等待立即 fail-loud，不许跳过。
- T6（通知与在场）消费 §3 的超时升级规则，通知阈值仍待裁定。
- 明确不做：调度循环、超时扫描的执行体（T5）、`no_reply_reason` 原因值补全（已由 T6 完成，
  见 ADR-107）、
  Session 状态枚举新增（ADR-103 §4 裁定复用既有 `SessionStatus` / `RunState`）。

## 替代方案（不采纳）

- **等待不记超时**：`waiting` 永久停留，与 ADR-103 §4「不得静默停留」冲突。
- **Session 完成自动推 Thread 完成**：违反「Session 结束 ≠ Thread 完成」，多轮派发
  下会把未收尾的 Thread 误判完成。
- **等待用户超时直接标 failed**：用户迟迟未回复不是执行失败，会丢失可恢复的 Thread；
  改为升级通知。
