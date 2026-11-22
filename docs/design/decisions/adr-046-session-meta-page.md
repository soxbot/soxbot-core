# ADR-046: daemon Session* 应答面扩帧——SessionMetaPage（Envelope.150）

- 状态：**accepted**（T12 Epic #193 T1 交付；contract-compat L2 准入判据——契约类不可逆面变更同提交附 ADR）
- 日期：2026-11-22
- 关联：#193（T12 Epic，本轮 T1）、#171 T2（StateSnapshot/MessagePage 扩帧先例）、#171 T4（SessionMetaInfo 复用）、roadmap R2-1（daemon Run 通道主攻）

## 1. 背景与问题

T12 T1 需承接 `session.list` 请求。协议面已有四个 Session* 请求（client.proto 23–46），但应答体只有一个可复用的单帧 `SessionMetaInfo`（envelope.46，fork/import 应答体）——**没有批量容器**。`session.list` 天然是批量语义（会话列表，`updated_at` 降序），单帧无法承载。

## 2. 决策

### 2.1 扩帧而非复用

新增 wire 消息 `SessionMetaPage`（`repeated SessionMetaInfo items`），挂 `Envelope.body` oneof **字段号 150**：

- **不复用** `SessionMetaInfo` 单帧循环发送：一次性请求应答对（请求-响应面，非事件流）语义下，多帧应答无游标无终止帧，客户端无法判定完整性；
- **不塞进** `MessagePage` 同型分页：会话列表量级 = 会话数（≪ 消息数），首版**一次全量返回**（不做分页游标），分页留给未来需求驱动（扩展位 2..15 保留）。

### 2.2 字段号：150（服务端应答批的下一自由号）

编号分配图登记批 121..149 已**整批 reserved**（ADR-033 M3 slice 2），注释「后续应答扩展自此取号」与实际 reserved 冲突（protoc 实测报错并建议 150）。本 ADR 一并修正注释：**服务端应答扩展自 150 起**；121..149 维持预留永不复用（编号只增不改纪律不受影响）。

### 2.3 方向纪律

`SessionMetaPage` 属**服务端 → 客户端**方向（应答体）：`route_client_message` 归入 UNSUPPORTED 臂（方向不符），runtime `route_request` 的服务端方向错误臂同步收录。

## 3. 兼容性

- 旧端（v0.7.0 及此前）收到 `SessionMetaPage` 帧：oneof 未知成员 ⇒ 解码后 `body = None` ⇒ **忽略并继续**（ADR-005 决策 6 既有语义，C-3/C-4 conformance 钉板覆盖）——fail-safe，不崩；
- 新端旧 daemon：`session.list` 在旧 daemon 仍是 UNSUPPORTED（本批之前语义），无退化；
- proto3 默认值语义：空 items 列表编码后省略字段，零 payload 增量。

## 4. 影响

- `proto/soxbot/v1/envelope.proto`：oneof 增成员 + 新 message（唯一 IDL 变更）；
- `crates/runtime/src/server.rs`：SessionList 臂承接；
- `crates/protocol/src/negotiate.rs`：路由穷尽 match 增臂（无 `_ =>` 兜底纪律 ⇒ 编译期强制）。

## 5. 验证

- conformance gate（C-1~C-6）PASS；contract-compat 83 passed / 1 failed（本 ADR 补齐后应归零）；
- `session_management_family_is_routed`（四臂路由 + NOT_FOUND 钉板）、`unsupported_requests_are_explicit`（UNSUPPORTED 集合收缩钉板：RunStart/ApprovalAnswer/EventsResume 三项）。
