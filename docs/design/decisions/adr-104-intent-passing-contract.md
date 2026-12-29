# ADR-104：Coordinator / Thread 原意传递契约

- 状态：Accepted（2026-12-29）
- 关联：Epic #229 T3；上承 [adr-103](adr-103-project-harness-domain-model.md)（领域模型与状态机）；
  落地 `crates/core/src/project/model.rs`（纯数据契约 + 校验，13 个单元测试）
- 轨道：轻轨（契约层，不做 I/O / 调度 / 持久化）

## 背景

ADR-103 §1 要求 Thread 保存原始意图、§2 要求 Relay 带 `provenance`，但没有回答三个
实现层问题：原意怎么引用？回读失败怎么办？派发与结果怎么防串线？现状实测：

- `delegate` 工具的入参只有 `goal` + `role`（`crates/core/src/agent/delegate.rs:35-42`），
  子任务描述由模型临场改写，原始用户消息不可回读。
- `SessionMeta` 没有 `project_id` / `thread_id`，journal 的 `MessageRecord` 只有
  `seq` + 正文，没有「被谁引用」的语义。
- 全仓无 `provenance` 结构（现有 provenance 仅 `is_tool_output` 轻量 bool，
  ADR-030 / ADR-032 口径），无 `correlation_id` 概念。

若直接按「传 goal 字符串」实现，Coordinator 拆解会静默丢原意，AC-3 无法验证。

## 决定

### 1. 原始意图：引用 + 快照双轨（AC-3 判据）

`OriginalIntent = { reference: MessageRef { session_id, seq, text_sha256? }, text, captured_at_ms }`。

- **引用**：指向来源 Session 的 journal 行（`MessageRecord.seq`），回读经 `IntentSource` trait
  取原文；生产实现读 `SessionStore` journal，测试用内存实现。
- **快照**：原文副本存进 Thread Memory（T9 落盘）。journal 被 compact 丢弃后仍可读。
- **回读规则**（`resolve_intent`）：journal 优先；缺失回落快照并诚实标注 `via: SnapshotFallback`；
  journal 正文与快照不一致、或 sha256 不符 ⇒ **fail-loud**，不静默选边。
- 快照校验用 FNV-1a 哨兵摘要（本模块无哈希依赖）；T9 落盘时可换真 sha256，性质不变
  （同文同摘要、异文异摘要）。

### 2. 派发：原意与验收标准必填

`DispatchEnvelope` 校验：`dispatch_id` / `project_id` / `thread_id` / `correlation_id` /
`goal` 非空、`acceptance` 至少一条非空、`original_intent` 有效。只传 `goal` 不构成派发。
`DispatchLedger` 以 `dispatch_id` 去重，重复派发 fail-closed。

### 3. 结果回传：关联校验 + 终局分离

`accept_result` 校验 `thread_id` / `dispatch_id` / `correlation_id` 三键与派发原样相等，
终局正文非空。`ThreadOutcome` 分四类：`Completed` / `Blocked`（等待用户，非终态）/
`Failed { recoverable }` / `Cancelled`；`ThreadStatus::from_outcome` 机械推导目标状态
（Blocked ⇒ `waiting`，其余直达终态）。Session 完成不推 Thread 完成（ADR-103 §4）。

### 4. 失败恢复：机械规划

`plan_recovery`：Completed / Cancelled ⇒ Terminal；Blocked ⇒ `WaitForUser`；
可恢复失败且已尝试 < 3（`MAX_RECOVERY_ATTEMPTS`）⇒ 换全新 Primary Session 重试
（不 resume 旧 Session，保留审计）；不可恢复或超限 ⇒ Terminal。未完成副作用的调用
不标记为可恢复（ADR-103 §3）。

### 5. Relay：provenance 必填，`no_reply_needed` 原因四值已取证

`RelayMessage` 字段与 ADR-103 §2 一致，增 `provenance: { source_kind, source_id,
source_version?, captured_at_ms }`。校验：`requires_reply == false` 当且仅当带
`no_reply_reason`；同 Thread 互发非法。**`no_reply_reason` 四个取值已由 T6 取证**（文章正文块
是 `atomic` 占位符，取值在 `entityMap` 的 `MARKDOWN` 实体）：`nothing_to_add` / `not_for_me` /
`asked_to_be_quiet` / `holding_updates`，见 ADR-107。

### 6. Thread 状态机：出口判据

迁移表：`open → active / cancelled`；`active → waiting / completed / failed / cancelled`；
`waiting → active / failed / cancelled`；终态不可迁出。测试
`every_non_terminal_state_has_terminal_exit` 对每个非终态做可达性枚举，断言终态可达
（AGENTS.md §7 判例）。

## 后果

- T5（Wake/Event/Relay 纵切片）与 T9（持久化）直接消费本模块类型；`DispatchLedger` /
  `MemoryIntentSource` 是内存占位，T9 以存储层唯一约束 / journal 读取替换，校验语义不变。
- 明确不做：`delegate` 工具改造（T5/T10 结合 Coordinator Session 落地）、`SessionMeta`
  加 `project_id`（T9）；`no_reply_reason` 原因值补全（T6 已完成，见 ADR-107）。
- 未决：快照摘要是否换真 sha256（T9 裁定）。

## 替代方案（不采纳）

- **只传 goal 字符串**：拆解丢原意且不可审计——正是本契约要消除的问题。
- **只存快照不存引用**：compact 后可读，但丢失「原意出自哪条消息」的 provenance，
  无法复核 Coordinator 是否篡改。
- **结果回传只靠 thread_id**：多轮派发串线风险；correlation_id 三键校验成本低。
