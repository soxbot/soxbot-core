# ADR-106：Wake / Event / Relay 纵切片（#229 T5）

- 状态：已采纳
- 日期：2026-12-29
- 任务：#229 T5（依赖 T3、T4）
- 前置：ADR-103（领域模型）、ADR-104（原意传递契约）、ADR-105（Turn 状态机）

## 1. 决定

Wake / Event / Relay 的纯数据调度逻辑先行落地（`crates/core/src/project/wake.rs`），
持久化（T9）与实际唤醒 Session（T10）接本模块的判定结果。本模块不做 I/O、
不做调度器：它只回答「能不能触发 / 该不该唤醒 / 超时了怎么办」，调用方负责执行。

## 2. Wake

- `WakeRecord`：`wake_id` 全局唯一（`WakeRegistry` 去重，重复插入 fail-closed）；
  `due_ms` 必须在未来、`max_fires >= 1`（预算口径，与 ADR-102 重试预算一致：
  只约束触发次数，不约束其他终局）；Quiet Wake 必须带 `quiet_since_ms` 基线。
- 触发：`fire()` 达 `max_fires` 即 `Fired`；非 Pending 或已耗尽 ⇒ fail-closed，
  记录不动；取消后不得再次取消（终态）。
- Quiet 资格：`quiet_since_ms` 之后用户有新消息 ⇒ 不触发；无消息记录视为
  无干扰。注册表不持有用户消息时间，调用方先过 `quiet_eligible` 再触发。
- 到期列表按 `due_ms` 升序，调用方按序触发。

## 3. Event

- `ProjectEvent` 必须带 `Provenance`（事件从哪来可诊断）。
- `EventDispatcher` 按 topic 匹配订阅、按 `(event_id, thread_id)` 去重：
  同事件同订阅只唤醒一次，重复投递返回 `Duplicate`（no-op，防重复 Wake，AC-5）。
- 订阅有 `deadline_ms`；过期订阅不再唤醒，`expired_subscriptions` 供巡检
  把 Thread 判为 Wake 超时（fail-loud，不静默挂起）。

## 4. Relay

- 先过 T3 的 `RelayMessage::validate`（provenance / `no_reply_reason` 规则 /
  自发自收），再按目标 Thread 的等待条件决定：`requires_reply` 且目标正在
  等待同一 `correlation_id` ⇒ 唤醒目标；目标未等待 ⇒ `TargetNotWaiting`
  fail-loud；`requires_reply == false` ⇒ 只记录、不唤醒（`no_reply_needed` 语义，
  即使目标在等待也只记录）。

## 5. 等待巡检

`sweep_wait` 消费 T4 的 `assess_wait`：健康 ⇒ 无动作；Wake / Relay 等待过期 ⇒
`FailThread`（ADR-103 §4：Wake 超时转 failed）；等待用户过期 ⇒ `Escalate`
（升级通知，不直接 failed，见 ADR-105 §3）；waiting 无等待记录 ⇒ `Orphaned`
fail-loud。`Wake triggered` ≠ Thread 恢复：触发只是「可开新 Turn」的许可，
Thread 状态迁移仍由 Turn 终局 / 结果回传驱动。

## 6. 验收

- `wake_construction_guards` / `fire_budget_exhausted` / `quiet_eligible_requires_no_new_message` /
  `registry_dedups_and_orders_due`：Wake 预算、Quiet 基线、去重。
- `event_dispatch_dedups_by_event_and_thread` / `expired_subscription_does_not_wake`：事件去重与过期。
- `relay_wakes_only_waiting_target` / `relay_no_reply_records_only`：Relay 唤醒判据。
- `sweep_maps_expiry_to_actions`：巡检映射（含孤儿）。

## 7. 明确不做

- 不持久化 Wake / 订阅 / 投递台账（T9）。
- 不实际唤醒 Session / 开新 Turn（T10）。
- 不新增 `no_reply_needed` 原因值（T6 已取证并补全，见 ADR-107）；`holding_updates`
  的「之后重新唤醒」副作用已由 T6 落成判定（`no_reply_disposition` / `completed_for_no_reply`，
  ADR-108 §6），但真正安排 `WakeRecord` 的接线归 T9/T10。
- 不接 T6 通知分类：`Escalate` 只是巡检信号，通知决策已由 T6 落成纯判定层
  （`project/notify.rs`，见 [adr-108](adr-108-notification-classification-and-presence.md)）；
  ~~`sweep_wait` 的 `Escalate` 与 `notify` 的分类**尚未接线**，接线归 T9/T10。~~
  → **已接线**（#231 W3，ADR-116）：`wake::escalate_report` 把 `SweepAction` 折成
  `NotificationKind`（`Escalate⇒NeedsYou` / `FailThread⇒Failed` / `Orphaned⇒Failed` / `Healthy⇒None`）。
