# ADR-153 `ClientRoute::Unsupported` 补「历史结论」说明：`events.resume` 服务端已实现

- 状态：`accepted`（轻轨，2026-12-31；**只改文档注释，零行为**）
- 日期：2026-12-31
- 相关：Issue #67 TC-T1-14（M1a 判据）· ADR-047（`EventsResume` 回放）· ADR-136/141（AC-7 用它补齐）

## 1. 问题

`crates/protocol/src/negotiate.rs:515` 把 `Body::EventsResume(_)` 归为 `ClientRoute::Unsupported`，
其文档只写「M1a **未实现**的消息（`events.resume` 及方向不符 / M4 预留事件）」。

但现状是：

| 层 | 现状 | 证据 |
| --- | --- | --- |
| 服务端 | **已实现** `EventsResume` 回放（历史缓冲 + 缺口 fail-closed） | `crates/runtime/src/server.rs:964`（#193 T12-T3） |
| 客户端 | **真的在发**（AC-7 断线重连 / 重开补齐） | `crates/cli/src/attach.rs:116`；ADR-136/141 实测通过 |
| 协议路由层 | 仍判 `Unsupported` | `negotiate.rs:515` |
| 判据 | 有测试**锁着**这个判定 | `negotiate.rs::tests::tc_t1_14_events_resume_returns_unsupported_and_connection_continues` |
| conformance | **6 处**把 `events.resume` 当**活性探针**并断言回 `UNSUPPORTED` | `c-1-version-match-handshake.rs:83`、`c-3:129`、`c-4:118`、`c-5` 两处等 |

**生产是否受影响：否。** 服务端 `route_request` 有自己那份 `match`，**不走** `route_client_message`；
该函数只在**测试**与 `examples/loopback-server.rs` 里被调用
（`grep -rn route_client_message crates/runtime/src/server.rs` 只命中测试）。

⇒ 这是「**协议层的路由结论与实现脱节**」（判据说未实现，实现已做），不是运行时缺陷；
但读者（尤其看 `examples/loopback-server.rs` 的人）会被误导。

## 2. 决策（保守、只动注释）

**不改判定**，只把 `ClientRoute::Unsupported` 的文档注释补成诚实的现状：

- 明说这是 **M1a 时期的历史结论**，与 runtime 现状已不完全一致；
- 指出 `events.resume` 的服务端实现在 `server.rs::route_request`（#193 T12-T3），
  客户端真在发（ADR-136/141）；
- 指出**生产无影响**（`route_request` 不走本函数，本函数只在测试与 example 用）；
- 指出**为什么保留** `Unsupported`：**TC-T1-14 与 6 处 conformance 把它当「非致命
  UNSUPPORTED 活性探针」**——改它属协议层契约判断，需单独裁定；
- 指向待裁定项：`docs/tasks/plan-232-remaining-decisions.md` §5。

**为什么不直接改成 `Accepted`**：那要同时改 TC-T1-14（Issue #67 AC-6 的判据）与 6 处
conformance（探针要换成别的 `Unsupported` 消息）。那是**改协议层契约判据**，不是我能
单方面裁的（且改探针会动 conformance 的既有断言）。

## 3. 影响面

- **零行为改动**：只改 `///` 注释。
- `contract_check=1`（`crates/protocol/src/negotiate.rs` 属契约类不可逆面）⇒ 本 ADR 同一提交。
- 门禁：`scoped`（`negotiate` 模块测试）· `conformance`（C-1~C-6，10 passed）· `ci-check` · `i18n`。

## 4. 后续

待业主裁定（问卷 §5 的 A/B/C）：
- **A** 改判定为 `Accepted` + 改 TC-T1-14 + 改 6 处 conformance 探针；
- **B** 本次已做（只补注释说明现状）；
- **C** 先不动。

**已裁定：`§5=A`（业主）⇒ 由 [ADR-158](adr-158-events-resume-route-accepted.md) 取代本 ADR 的
处置**（本 ADR 的注释现已由 ADR-158 改写为「`events.resume` 归入 `Accepted`，`Unsupported`
臂只管方向不符 / M4 预留」）。本 ADR 保留仅作**查证记录**（那张「服务端已实现 / 客户端真在发 /
路由仍判 Unsupported」的事实表仍是解读 ADR-158 的入口）。
