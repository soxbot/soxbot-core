# ADR-108：通知分类、在场三态与汇报策略（#229 T6）

- 状态：已采纳
- 日期：2026-12-29
- 任务：#229 T6（依赖 T4 状态机、T5 Wake）
- 前置：ADR-103 §6（阈值留给 T6 重新裁定）、ADR-105 §3/§5（超时升级与 `no_reply_needed` 细分）、
  ADR-106（三段 Wake）、ADR-107（`no_reply_needed` 四原因值）
- 落地：`crates/core/src/project/notify.rs`（纯判定层，21 个单元测试）
- 轨道：轻轨（契约层，不做 I/O / 不发通知；UI 面属 T10）

## 1. 决定

把文章《Claude Project: Harness 设计的巅峰》「什么信息值得向人汇报」与
「用户是否在场」两节落成可机械判定的纯函数：**默认静默** → 三类信息才主动汇报 →
用户在场三态决定「立即报」还是「先攒着」→ 攒着等哪一种 Wake。

本模块不落盘、不发通知、不起定时器：它回答「要不要报 / 报哪一类 / 攒着等哪种 Wake /
这个决定为什么」，调度归 T5，持久化归 T9，呈现归 T10。

## 2. 通知三类是封闭集

`NotificationKind` 只有 `NeedsYou` / `Finished` / `Failed`（wire 名 `needs_you` / `finished` /
`failed`）。「普通进展」不是第四类，而是**默认静默**——`classify(&ThreadReport::Progress)`
返回 `None`。

`classify: ThreadReport -> Result<Option<Report>, NotifyError>` 的映射表：

| 输入 | 结果 | 文章依据 |
| --- | --- | --- |
| `Progress` | 静默（`ProgressOnly`） | §5 规则 1：普通进展保持沉默 |
| `Started` | 静默（`AlreadyStarted`） | §5 规则 2：表示已开始工作 ⇒ 跳过 |
| `ProgressWithAction` | `NeedsYou`（`action_required=true`） | §5 规则 3：混合消息只报必做部分 |
| `Waiting{User}` | `NeedsYou` | §3：缺用户介入就干不下去才算 |
| `Waiting{Wake}` / `Waiting{Relay}` | 静默（`SelfHealing`） | §4：让停滞的 Thread 重新运转是 Coordinator 的职责 |
| `Outcome{Completed}` | `Finished`（带 `artifacts`） | §5 规则 6：交付物走 `attached_outputs` |
| `Outcome{Blocked}` | `NeedsYou` | §3 |
| `Outcome{Failed}` + `plan_recovery == Terminal` | `Failed` | §2：Coordinator 无法使其恢复 |
| `Outcome{Failed}` + 还能重试 | 静默（`Recoverable`） | §4：先自行解决再汇报 |
| `Outcome{Cancelled}` | 静默（`Cancelled`） | 🔍 文章未提：取消是用户自己的动作 |
| `Unrecoverable` | `Failed`（`action_required=false`） | §5 规则 7：无法恢复且用户也无解 ⇒ 明示无需行动 |

**单一真相源**：失败是否值得汇报不再自己数重试次数，直接复用 T3 的 `plan_recovery`
（`Terminal` ⇒ 汇报）。这样「能不能恢复」全仓只有一处算（AGENTS.md §7 判例）。

`classify` 的取值**不是** `ReportDecision`：分类只管「该不该报、报哪一类」，去重与在场
过滤在 `decide` 里做。

## 3. 在场三态与阈值裁定

`Presence` 三态，阈值收在 `NotificationThresholds`（可注入，`Default` 为文章记录值）：

| 状态 | 判据 | 阈值 |
| --- | --- | --- |
| `ActiveConversation` | `elapsed <= active_conversation_ms` | 1 分钟（60 000 ms） |
| `Present` | 其余 | — |
| `Away` | `elapsed > away_after_ms` | 30 分钟（1 800 000 ms） |

**裁定（ADR-103 §6 要求重新裁定的部分）**：阈值的**数值采纳文章记录值**，但形态从
「写死的常量」改为「可注入的策略结构体」——数值是策略不是事实，调用方（配置 / 测试）
可改写；`NotificationThresholds::validate` 拒绝非正数，也拒绝
`active_conversation_ms > away_after_ms`（区间重叠会让三态判定歧义）。

两条文章没写、本轮补的裁定（标 🔍）：

- **没有发言记录 ⇒ `Present`**。「Away」的语义是「离开」，不是「从没来过」；把无记录
  判成 Away 会让首个会话的通知全部被暂缓。
- **边界含等号方向**：`<= 1 分钟` 算 Active（文章原文「最近 1 分钟内」），
  `> 30 分钟` 才算 Away（文章原文「超过 30 分钟」是严格大于）。

## 4. 汇报策略：立即报 / 先攒着

`decide(report, ctx, ledger) -> ReportDecision`，三类结果：`Silent` / `Report` / `Hold`。

过滤顺序（先过滤后判在场，避免给不会报的东西挂 Wake）：

1. 分类静默 ⇒ `Silent(原因)`；
2. `ReportLedger` 已记过同 Thread 同类 ⇒ `Silent(AlreadyReported)`（§5 规则 8）；
3. 用户正在目标 Thread 中工作 ⇒ `Silent(UserInThread)`（§5 规则 4）；
4. 在场三态：

| 在场 | 待汇报队列 | 决策 | 挂的 Wake |
| --- | --- | --- | --- |
| `Away` | 任意 | `Hold`（`UserAway`） | `CatchUp` |
| `ActiveConversation` | 任意 | `Hold`（`ConversationActive`） | `Quiet` |
| `Present` | `pending > 0`（多任务） | `Hold`（`BatchPending`） | `TimeLimit` |
| `Present` | `pending == 0`（单任务） | `Report`（立即） | — |

- **Away 暂缓全部，含 Needs you**——文章明文：「暂缓所有更新，包括需要用户介入的阻塞」。
- **Present 单任务立即报、多任务攒批**——文章的「单任务及时汇报，多任务 Batch」。
- **Active Conversation 也暂缓三类** 🔍：文章对该态只说「避免插入普通进展」，本轮把三类
  一并挂 `Quiet`，理由与 Quiet Wake 的原文一致（避免打断正在交流的用户）。

`ReportDecision::reason_code()` 给每个决定一个机器可读理由码（`silent.*` / `report.*` /
`hold.*`），满足 AC-6「所有通知决策可解释」——诊断行 / 日志只读这一个函数即可。

## 5. 三种 Wake 与时间下限

`hold_wake_for(presence)` 是三态到三种 Wake 的双射：Away ⇒ `CatchUp`（用户回来集中汇报）、
ActiveConversation ⇒ `Quiet`（等用户停止连续发言）、Present ⇒ `TimeLimit`（至少 10 分钟，
避免因等别的 Thread 而无限推迟）。

`hold_earliest_due(presence, now, thresholds)` 给**下限**：`TimeLimit` ⇒
`now + min_time_limit_wake_ms`（文章原文「至少等待 10 分钟后唤醒」）；`Quiet` / `CatchUp`
是事件驱动（用户停止发言 / 用户回来），没有时间下限，返回 `None`。
T4 要求等待必须带 deadline，所以**上限仍由调用方给**——本函数只给下限，不替调用方兜底。

## 6. `holding_updates` 细分「暂存待汇报」

ADR-105 §5 写「`requires_followup` 可按原因值进一步细分（T6 通知分类时接）」，本节接上：

- `no_reply_disposition(reason, presence)`：`holding_updates` ⇒
  `Holding { wake: hold_wake_for(presence) }`；其余三个 ⇒ `Done`。
- `completed_for_no_reply(result, artifacts, reason)`：产出 T4 的
  `TurnOutcome::Completed`，`requires_followup == true` **当且仅当** `holding_updates`。
  于是「暂存待汇报」与「无话可说」在 Turn 层就分开了：前者重新唤醒 Coordinator 汇总，
  后者就此收口。
- `NoReplyDisposition::requires_wake()` 与 `NoReplyReason::schedules_followup_wake()`
  是同一条事实的两个计算点，测试 `no_reply_followup_truth_has_single_answer` 断言两者
  在全部 4×3 组合上恒等。

## 7. 验收

- `notification_kinds_are_three_with_stable_wire_names`：三类封闭集 + wire 名。
- `default_is_silence_for_progress_started_cancel_and_recoverable`：默认静默。
- `classify_maps_three_kinds` / `waiting_only_needs_user_counts_as_needs_you` /
  `mixed_message_and_unrecoverable_shapes` / `classification_rejects_empty_fields`：分类表逐行。
- `presence_three_states_and_boundaries` / `thresholds_validation`：边界含等号方向、无记录、时钟回拨。
- `away_holds_everything_including_needs_you` / `active_conversation_holds_until_quiet` /
  `present_single_reports_multi_batches_under_time_limit`：在场 × 队列的决策矩阵。
- `user_working_in_target_thread_is_not_repeated` / `already_reported_result_is_not_repeated`：
  §5 规则 4 与 8 的过滤。
- `hold_wake_maps_three_presences_to_three_wakes`：三态 ↔ 三 Wake 双射 + 10 分钟下限。
- `holding_updates_is_the_only_no_reply_reason_that_holds` /
  `no_reply_followup_truth_has_single_answer` / `completed_for_no_reply_splits_holding_updates_from_the_rest`：
  暂存待汇报的细分与一致性。

## 8. 明确不做

- 不算「连续超时次数上限」（ADR-105 §3 留给 T6 的另半句）：那需要跨 Turn 计数状态与
  持久化，归 T9；本模块只提供每次超时升级时的分类（`Waiting{User}` ⇒ `NeedsYou`）。
- 不实现 Relay 超时的重派（ADR-105 §3 的「Coordinator 重新派发或标 failed」）：归 T5/T9
  的调度与 `sweep_wait`。
- 不发通知、不落盘、不起定时器（T9/T10）；不接 GUI 的 Overview 聚合视图（T10 的最小表面
  只做状态视图）。
- 不按在场三态改写 T5 的 Wake 记录：`hold_wake_for` 只返回 `WakeKind`，构造 `WakeRecord`
  仍走 T5 的 `WakeRecord::new`（预算 / 去重 / Quiet 基线那套守卫不变）。
