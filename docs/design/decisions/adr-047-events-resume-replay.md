# ADR-047: daemon 事件回放扩帧——EventsResumed（Envelope.151）与 EventBus 历史缓冲

- 状态：**accepted**（T12 Epic #193 T3 交付；contract-compat L2 准入判据——契约类不可逆面变更同提交附 ADR）
- 日期：2026-11-22
- 关联：#193（T12 Epic，本轮 T3）、ADR-046（SessionMetaPage 扩帧先例）、#74 T2（EventBus 分发）、#101-T5（有界背压）、roadmap R2-1（daemon Run 通道主攻）

## 1. 背景与问题

T12 T3 需承接 `events.resume`（client.proto 80，预留 ④：断线续传）。三个断链：

1. **EventBus 只有在线分发**（#74 判例）：`publish` 即时分发给已 attach 的客户端，无历史缓冲——断线期间的事件无法回放；
2. **serve 循环无事件转发**：`serve_connection` 只写请求应答帧，总线事件从未到过客户端；
3. **应答体缺失**：`EventsResume` 有请求帧但无 ack 帧（回放批次 + 衔接起点无法承载）。

## 2. 决策

### 2.1 EventBus 历史缓冲（回放真源）

`EventBus` 增 `history: Mutex<VecDeque<Envelope>>`（容量 = 每客户端 capacity，发布满 ⇒ 丢最旧，与 drop-oldest 同向）。`publish` 盖章后同步入史，`replay_since(since_seq)` 按序返回其后事件。

**fail-closed 缺口检测**：`since_seq + 1 < 窗口首条 seq` ⇒ `None`——缺口不可静默跨越（回放半段历史冒充完整语义比不回放更危险）；调用方以 `gap_from` 显式标注。

### 2.2 扩帧 EventsResumed（字段号 151）

新增 wire 消息 `EventsResumed`（`repeated Envelope replayed` + `uint64 last_seq` + `uint64 gap_from`），挂 oneof **字段号 151**（ADR-046 修正后的服务端应答扩展位 150 起，150 已占用取 151）：

- **不逐帧重放旧请求-响应语义**：一条 ack 内嵌全部回放帧（`replayed`），客户端一次解码即得完整性判定（回放结束 = ack 收到，衔接起点 = `last_seq + 1`）；
- `gap_from` = 窗口首条 seq（缺口时 `replayed` 为空、`last_seq` 照实——客户端显式感知不可回放区间，0 = 无缺口）。

### 2.3 serve 循环事件转发

`serve_connection` 请求循环改 `tokio::select!` 双臂：

- **事件臂**：`bus.attach()` 的接收端 `recv()` ⇒ 直接 `write_frame`——事件帧与应答帧共用同一写端，单连接内顺序写无交错；
- **请求臂**：原路由循环原样。

衔接语义：`EventsResume` 应答（含回放）走请求-响应面先行，其后实时帧经事件臂接续——`last_seq + 1` 即实时期望起点，seq 单调校验连续。

### 2.4 方向纪律

`EventsResumed` 属服务端 → 客户端方向：`route_client_message` 归 UNSUPPORTED 臂（方向不符），runtime `route_request` 的服务端方向错误臂同步收录。

## 3. 兼容性

- 旧端收到 `EventsResumed` 帧：oneof 未知成员 ⇒ `body = None` ⇒ 忽略并继续（ADR-005 决策 6，conformance C-3/C-4 钉板）——fail-safe；
- 新端旧 daemon：`events.resume` 在旧 daemon 仍 UNSUPPORTED（本批之前语义），无退化；
- 事件臂对旧客户端的影响：旧客户端同样开始收到事件帧（此前 daemon 从不发事件）——这是**能力增量**而非破坏；旧客户端若不预期事件帧，按「未知帧忽略」语义处理（协议侧无 body 必有的帧不存在，事件帧全部有合法 body）；
- proto3 默认值语义：空 replayed/gap=0 编码省略，零 payload 增量。

## 4. 影响

- `proto/soxbot/v1/envelope.proto`：oneof 增成员 + 新 message；
- `crates/runtime/src/dispatch.rs`：EventBus 历史缓冲 + `replay_since`/`first_seq`；
- `crates/runtime/src/server.rs`：EventsResume 臂承接 + serve 循环 select! 事件转发；
- `crates/protocol/src/negotiate.rs`：路由穷尽 match 增臂。

## 5. 验证

- 单测：`events_resume_replays_history`（since=1 ⇒ 回放 2、3；since=末条 ⇒ 空）、`events_resume_gap_is_fail_closed`（小容量窗口外 ⇒ gap_from 标注）；
- UNSUPPORTED 钉板收缩为「无 driver 的 RunStart/ApprovalAnswer」（`run_family_without_driver_is_unsupported`）；
- conformance C-1~C-6 PASS；contract-compat L2/L3/L4 全 PASS（本 ADR 同提交满足准入）。

## 6. 后续（不在本 ADR 范围）

- attach 客户端消费面（CLI-8 / M7 `/attach`）——roadmap R2-2/R2-3；
- 历史持久化（journal 事件树投影复用）——需求驱动再议；
- delta 事件粒度设计点（roadmap 立案三设计点之一）——本 ADR 未触碰投影器粒度，`RpcProjector` 单一真源不变。
