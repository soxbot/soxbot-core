# ADR-158 `events.resume` 路由结论改 `Accepted`（§5=A，业主裁定）

- 状态：`accepted`（轻轨，业主裁定 `§5=A`）
- 日期：2026-12-31
- 相关：ADR-153（同一事实的**注释版**处置，本 ADR 把它换成**行为版**）· ADR-047（`EventsResume` 回放实现）· ADR-136/141（AC-7 用它补齐）· Issue #67 TC-T1-14

## 1. 背景

ADR-153 查清的一件事：`negotiate.rs::route_client_message` 把 `events.resume` 判为
`ClientRoute::Unsupported`，而实际情形是：

| 层 | 现状 |
| --- | --- |
| 服务端 | **已实现** `EventsResume` 回放（`server.rs` 的 `route_request`，#193 T12-T3） |
| 客户端 | **真的在发**（`attach.rs`，ADR-136/141 实测通过） |
| 协议路由层 | 仍判 `Unsupported`（M1a 时期的结论） |
| 判据 | `tc_t1_14_events_resume_returns_unsupported_and_connection_continues` 锁着这个判定 |
| conformance | 6 处把它当**活性探针**并断言回 `UNSUPPORTED`（`c-1` / `c-3` / `c-4` / `c-5`×2） |

ADR-153 当时只补了注释（把「M1a 未实现」改成「这是历史结论，与现状不一致」），
并在 `docs/tasks/plan-232-remaining-decisions.md` §5 留了 3 个选项待裁定。
**业主裁定 `§5=A`**：改判定。

## 2. 决策

### 2.1 路由表

`Body::EventsResume(_)` 从 `ClientRoute::Unsupported` **移入 `ClientRoute::Accepted`**。
`Unsupported` 臂的语义收窄为两类（代码与文档同步）：

- **方向不符**——服务端 → 客户端方向的消息被客户端发来（`handshake.ack` / `error` /
  `run.state_changed` / `events.resumed` / M2·M3 的应答与事件体…）；
- **M4 预留事件**（`agent.*`：只定义、未实现）。

### 2.2 判据（TC-T1-14 修订）

`tc_t1_14_events_resume_returns_unsupported_and_connection_continues` 改名为
`tc_t1_14_events_resume_is_accepted_and_unsupported_family_rejects_non_fatally`，五条断言：

1. `events.resume` ⇒ `Accepted`（**不再是** `Unsupported`）；
2. `Unsupported` 臂**仍存在**、由**方向不符**的 `warning` 承载（防止把整个臂删掉）；
3. 结构化错误载荷 `code = UNSUPPORTED`（经 `resolve_error_code`）· `detail` 点明是哪条消息；
4. **非致命**（`!FrameError::Unsupported.is_fatal()`）；
5. 不崩：`body=None` ⇒ `Ignored`。

同时把 `events.resume` 加进 `Accepted` 的**抽样列表**（路由穷尽覆盖），
并**删除**已无调用点的 `events_resume_reply`（它只是 `unsupported_error_envelope` 的别名，
而后者仍在用）。

### 2.3 conformance 探针换消息

「原子消息」的定位是「**一条必然得到应答**的消息」——`events.resume` 变成 `Accepted` 之后
不再应答（对端 P-3「已定义请求不应答」），所以 6 处探针改用**方向不符**的消息：

- 新增 `loopback::unsupported_probe_envelope(tag)` → 发一个 `warning { message: "probe-<tag>" }`
  ⇒ 对端 `Unsupported` 臂回结构化 `UNSUPPORTED`，`detail` 带 `tag`；
- **自对应判据不变**：`detail.contains("probe-<tag>")` 仍能证明「应答对应它自己那帧」
  （C-4 的自对应、C-5 粘包两条各自对应各自）。
- `events_resume_envelope` 删除（无调用点）。

**为什么不用「已定义请求 + 应答」当探针**：本对端对已定义请求**不应答**（P-3），
用它们会得到一个「等着永远不来的应答」；方向不符是唯一既能得到应答、
又不改变对端任何业务语义的选择。

### 2.4 文档

`negotiate.rs` 的 `ClientRoute` 文档、`protocol/src/lib.rs` 的模块与 `pub mod negotiate;`
文档、loopback 的模块头与 `self_test` 文案、conformance 的断言文案全部同步。

## 3. 验证

| 命令 | 结果 |
| --- | --- |
| `cargo test -p soxbot-protocol` | 全绿（含 `tc_t1_14` 修订版、`tc_b2_1` 的 `Node*` 方向不符断言未受影响） |
| `cargo test -p soxbot-protocol --test conformance` | **CONFORMANCE SUMMARY passed=6 failed=0**（10 passed） |

## 4. 影响面与风险

- **零生产行为改动**：`route_client_message` 生产不调用（`route_request` 有自己的 match）；
  本改动只影响协议层**路由结论**与**判据/对端**。
- **conformance 语义不变**：C-1「Accept 后连接仍可用」、C-3「未知字段不导致断连」、
  C-4「未知事件不导致断连」、C-5「粘包两帧各自被处理且序号严格 +1」全部仍然成立，
  只是探针从 `events.resume` 换成方向不符的消息。
- **未做**：`ClientRoute::Accepted` 的「业务语义」仍归后续任务解释（本层不解释，
  与既有分界一致）；旧 daemon 仍回 `UNSUPPORTED` 的情形（ADR-047 §3）不受影响。

## 5. 残留过时表述的订正（本轮补，零行为改动）

`events.resume` 改成 `Accepted` 之后，仍有 4 处文字沿用旧口径（把 `events.resume`
说成「未实现 / 回 `UNSUPPORTED`」，或把「未装配的面」写成「T2 只实现 `DebugTasks`」）：

| 文件 | 旧口径 | 新口径 |
| --- | --- | --- |
| `crates/cli/src/attach.rs` | 「`EventsResume` 未实现时旧服务端会回 UNSUPPORTED」 | 「**旧服务端**会回 UNSUPPORTED；本仓服务端自 #193 T12-T3 已实现，路由结论自 ADR-158 起为 `Accepted`」 |
| `crates/core/src/i18n/messages.rs` | `RpcDetailSessionDeleteNeedsConfirm` 上挂着一条「`session.delete` 尚未实现」的注释（#232 M2 时期） | 删掉（#233 已实现删除语义，该注释与代码相反） |
| `crates/protocol/src/negotiate.rs` | 「`Unsupported` 臂 = 均**未实现**发送方向」 | 「**方向不符**（服务端→客户端方向的消息由客户端发来）⇒ 显式结构化 `UNSUPPORTED`」；`unsupported_error` 文档同步为「未实现 / 方向不符」 |
| `crates/runtime/src/server.rs` | 模块头与 `route_request` 文档写「T2 只实现 `DebugTasks`，其余请求回 `UNSUPPORTED`（T3/T12 承接）」 | 列出已承接的面（会话管理族 / `RunStart` / 事件回放 / #232 M2 GUI 面 / #233·#234），并写明「**仍未装配的面**（执行核缺位、跨进程面未启用、方向不符 / M4 预留）回结构化 `UNSUPPORTED`」 |
| `crates/runtime/src/run_driver.rs` | 「AC-3 的 wire 投递**在 T3 接线**」「wire 投递 T3 接线」 | 「**已接线**（T3）」 |

**为什么必须改**：这 5 处都会让读代码的人得到与实现相反的结论 —— 特别是
`server.rs` 的模块头写「其余请求回 UNSUPPORTED」，而紧随其后的 `route_request`
里 `Session*` / `RunStart` / `EventsResume` / `ArtifactsList` 全都有实现。

**验证**：`scoped` ✓ · `conformance` ✓ 6/0 · `ci-check` ✓ · `i18n` ✓ 0 行 ·
`contract-compat` ✓（3 passed）。
