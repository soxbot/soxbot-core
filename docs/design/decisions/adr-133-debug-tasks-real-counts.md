# ADR-133：#232 AC-5 / AC-6——`DebugTasks` 真计数 + 丢弃计数可观测

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #232（执行核统一）· ADR-132（M3 投影补宽）

## 1. 背景

`DebugTasks` 是 Epic #232 §4.3 **D4** 记账的债：

> `crates/runtime/src/server.rs:328-333`（原样回显 `run_id`）

实际读代码更糟：`route_request` 的签名里有 `_active: usize` / `_queued: usize`
两个**带下划线**的参数——调用方（`serve_connection`）已经把
`gate.active_tasks()` / `gate.queued_tasks()` 算好传进来了，但函数体**根本没用**。
于是应答是纯 echo：客户端拿不到「几个在跑 / 几个在排队」。

同时 **D6**（AC-6）说「事件流 256 + `DropOldest` 静默丢」——`EventBus` 自 #101-T5 起
已有 `capacity` / `policy` / `dropped_events()` / `disconnect_count()`，但**丢弃总数
没有任何客户端可读的出口**（`runtime status` 也不打）。

## 2. 裁定

### 2.1 `DebugTasks` 加三个字段（编号 2/3/4；只增不改）

```proto
message DebugTasks {
  string run_id = 1;   // 原有字段，语义不动（仍原样回显）
  uint32 active = 2;   // RunGate::active_tasks()  —— 执行中
  uint32 queued = 3;   // RunGate::queued_tasks()  —— 排队中
  uint64 dropped = 4;  // EventBus::dropped_events() —— 背压丢弃总数
  reserved 5 to 15;
}
```

**为什么加在同一个消息里而不是新开一个 `DebugTasksAck`**：

- Issue §4.4 写的是 `DebugTasksAck{active,queued,dropped}`，但它同时又说
  「既有 `DebugTasks` 的 `run_id` 字段保留（wire 只增不改）」。两者要同时成立，
  就必须在 `DebugTasks` 上**加字段**——否则请求一个消息、应答另一个消息，`run_id`
  的回显语义（既有契约 + 既有测试 `assert_eq!(d.run_id, "r1", "echo")`）就得搬走。
- proto3 的未知字段语义天然兼容：旧客户端忽略新字段，旧服务端不回 ⇒ 客户端读 0。
  **诚实边界**：此时「未知」与「真 0」不可区分（§4 记）。

### 2.2 三个数字各有唯一来源，服务端不自己算

| 字段 | 来源 | 为什么是它 |
| --- | --- | --- |
| `active` | `RunGate::active_tasks()` | 与并发闸（许可）同源——不是另数一遍 |
| `queued` | `RunGate::queued_tasks()` | 同上（含 `QueuedGuard` 的取消回落语义） |
| `dropped` | `EventBus::dropped_events()` | 背压策略的全局计数（DropOldest 累加） |

`route_request` 原本就收这两个 `usize`——本轮把它们**真的用上**（下划线去掉）。
`dropped` 从 `bus` 现取（`bus` 本来就在参数里）。

### 2.3 AC-6 的范围：可观测面已通，配置面未接

- **已通**：`dropped` 可经 `DebugTasks` 读到；`EventBus::with_backpressure(cap, policy)`
  与 `disconnect_count()` 早已存在（#101-T5）。
- **未接**：`config` 里没有「事件容量」键（daemon 仍用 `DEFAULT_EVENT_CAPACITY = 256`
  + `DropOldest`）；`disconnect` 策略同样只有测试构造能选。
  加配置键会动 `known_keys` / `json_schema` / 文档三处，属独立一格——**本轮不做**，记在 §4。

## 3. 判据

| TC | 断言 |
| --- | --- |
| TC-AC5-1 | `tc_ac5_1_debug_tasks_reports_real_counts_not_echo`：传 1/1 ⇒ 应答 1/1；**反向对照**传 0/0 ⇒ 0/0（防把参数写死成常数）；`run_id` 仍回显 |
| TC-AC6-1 | `tc_ac6_1_dropped_events_are_observable_through_debug_tasks`：容量 2 + 不读的消费者 + 发 10 条 ⇒ `dropped_events() > 0` ⇒ 该数字**必须出现在 `DebugTasks.dropped`** |

**实测**：`cargo test -p soxbot-runtime --lib` **552 passed / 0 failed**（原 550，新增 2）。

既有测试的连锁修改：`route_request` 的 `_active`/`_queued` 变 `active`/`queued`（签名不变）；
`DebugTasks` 构造点（`intercom.rs` 3 处 + `server.rs` 6 处）补三个零值。

## 4. 不做 / 边界（诚实登记）

- **「未知」与「真 0」不可区分**：旧服务端不回这三个字段时客户端读到 0——无法分辨
  「真的没有任务」还是「服务端不认这个请求」。消费方须配合本版服务端。
  （要可区分就得加 `optional`/`has_*`，那是另一刀。）
- ~~**事件容量 / 策略仍未接 config**（AC-6 的另一半，见 §2.3）~~ → **已做**：
  容量接 `run.eventCapacity`（ADR-137）、策略接 `run.eventBackpressure`（ADR-139）、
  config→总线端到端判据（ADR-151）。
- **`disconnect` 策略下的「客户端读到 EOF」** 已有实现与 #101 T5 的测试，本轮未新增判据。
- ~~**M2 其余（6 类请求面）未做**~~ → **已做（ADR-134）**：6 类实现 + rename；
  两项显式未达拆出（`SessionDelete` → #233、`ArtifactsList` → #234）。
- ~~**`ArtifactCreated` 仍未接发布点**~~ → **已接（ADR-147）**：`RunEvent::ArtifactCreated`
  有真生产者（`fs_write`/`fs_edit` 成功路径），`RpcProjector` 投影到 `Body::ArtifactCreated`。
- ~~**M4/M5 未做**~~ → **已做**（ADR-135–148）。

## 5. 结果

AC-5 达成（`DebugTasks` 真计数）；AC-6 的**可观测面**达成（`dropped` 可读），
~~**配置面**（容量/策略接 config）未做~~ → **已做**（ADR-137 容量 / ADR-139 策略 / ADR-151 端到端判据）。
