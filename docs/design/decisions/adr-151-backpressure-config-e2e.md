# ADR-151 config 驱动的背压策略端到端判据（补 ADR-139 §4 那条边界）

- 状态：`accepted`（轻轨，2026-12-31）
- 日期：2026-12-31
- 相关：ADR-139（事件背压策略接 config）· ADR-137（事件容量接 config）· #232 AC-6

## 1. 背景

ADR-139 §4 如实登记过一条边界：

> **`Disconnect` 策略在 daemon 路径的端到端行为未实测**（只有单元判据在 `dispatch.rs`
> 的既有测试里覆盖 `Disconnect` 的语义；本轮只接**配置面**）。

也就是：配置面（`run.eventBackpressure` 解析 + 折算 + validate）、总线语义
（`tc_c6_1_disconnect_policy_removes_slow_consumer`）各有判据，但**两者之间没有一条判据**——
「从 config 读出来的值真的能驱动出那个行为」没有被断言过。这类「两个计算点各测一半」的缺口，
在 ADR-139 里已被自己标出来。

## 2. 决策

新增一条**端到端判据**（`crates/runtime/src/config.rs::tests::t7_config_drives_event_bus_backpressure_end_to_end`），
路径是 `配置 → EventBus → 行为`：

| 段落 | 输入 | 断言 |
| --- | --- | --- |
| ① Disconnect | `run: {eventCapacity: 4, eventBackpressure: "disconnect"}` | `disconnect_count() == 1` · `client_count() == 1` · 健康客户端**全量 9 条**送达（`reader.await == 9`） |
| ② 反向对照 DropOldest | 同容量 + `"drop-oldest"` | `disconnect_count() == 0`（**不**摘除）· `dropped_events() > 0`（丢弃计数可观测） |

**判据取行为不取字面量**：不是断言「`resolved_event_backpressure()` 返回枚举值」（那已由
`t7_run_event_backpressure_default_and_validation` 覆盖），而是断言**总线真的按配置表现**。

**双向（防恒真）**：① 与 ② 是两个相反方向 —— 如果实现退化成「无论配置都摘除」，② 会红；
如果退化成「无论配置都不摘除」，① 会红。

## 3. 实现细节（踩到的两个点）

| 点 | 现象 | 处置 |
| --- | --- | --- |
| `event_state_changed` 是 `dispatch::tests` 的私有 helper | 编译报 `cannot find function`（`E0425`，提示「exists but is inaccessible」） | 改用公开 API `EventBus::publish_body(...)` + 就地构造 `envelope::Body::RunStateChanged` |
| 必须 `drop(bus)` 才能让健康端 EOF | 否则 `reader.await` 永不返回 | 与既有 `tc_c6_1` 同一写法 |

## 4. 验证

`cargo test -p soxbot-runtime --lib t7_config_drives_event_bus` ⇒ **1 passed / 0 failed / 0.05s**
（`560 filtered out` —— 只跑了这一条，符合业主「开发期只跑改动模块」的裁定）。

## 5. 未做

- 仍然**没有**起真 daemon 进程验证 `config.json` 里写 `eventBackpressure: disconnect` 后
  真实客户端的表现（要起 daemon + 慢客户端，成本高）。本轮补的是「config 值 → 总线行为」这一段；
  真进程层的证据仍属专用测试机 / 后续 e2e。
- ADR-139 §4 其余条目状态：`session.delete` → **#233**；`M4 主体` 与 `AC-2 终态` → 已在
  ADR-141/143/148 完成（ADR-139 写于它们之前）。
