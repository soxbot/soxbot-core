# ADR-139：#232 收尾——`BackpressurePolicy` 接 config（`run.eventBackpressure`）

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232（执行核统一）· ADR-137 §4（登记的边界「BackpressurePolicy 仍固定 DropOldest」）

## 1. 背景

ADR-137 §2.1 把**事件容量**接到了 config（`run.eventCapacity`），但**背压策略**仍硬编码
`DropOldest`——ADR-137 §4 与 ADR-132 §4 都把它登记为边界。`EventBus::with_backpressure`
早就支持 `DropOldest` / `Disconnect` 两种策略（AC-6 的语义），只是**没有配置面**。

## 2. 裁定

### 2.1 `run.eventBackpressure`（`drop-oldest` | `disconnect`）

- `RunSupervisionConfig` 新增 `event_backpressure: Option<String>`（camelCase ⇒
  `run.eventBackpressure`）。
- **`BackpressurePolicy::parse(&str) -> Option<Self>` + `as_str()`**（新增，`dispatch.rs`）：
  - 大小写不敏感；别名 `drop_oldest` / `dropoldest` 也认（配置面宽容读）；
  - 其余 **一律 `None`**（不静默回落缺省，让写错的键被看见）。
  - 判据 `t7_backpressure_parse_and_as_str_are_inverse` 钉住**互逆**
    （否则「写下去再读回来」会漂）。
- **唯一折算点** `RunSupervisionConfig::resolved_event_backpressure()`：
  `None` ⇒ `DropOldest`；`Some(s)` ⇒ `parse(s)`，解析不了回落 `DropOldest`
  （`validate` 已 fail-closed 拒掉非法值；这里是绕过 validate 的兜底，不 panic）。
- **`validate`**：非法策略名 ⇒ fail-closed 并定位 `run.eventBackpressure`
  （`domain: drop-oldest | disconnect`）。
- 登记面双写：`known_keys()`（`enum`）+ `json_schema()`（`enum: [drop-oldest, disconnect]`，
  `default: drop-oldest`）+ 新增 i18n key `SchemaDocRunEventBackpressure`（三语）。
- `daemon.rs` 的 `EventBus::with_backpressure(cap, policy)` 第二参改为
  `config.run.resolved_event_backpressure()`。

### 2.2 为什么「写错就 fail-closed」而不是静默回落

与 `run.eventCapacity` 的 `<1` fail-closed 同口径：配置面写错的**策略名**若静默回落
`DropOldest`，用户会以为 `disconnect` 生效了（实际没有）——那是**不诚实的降级**。
`resolved_*` 里的回落只服务「绕过 validate 直接构造结构体」的兜底，不是运行面常态。

## 3. 结果

- 事件总线的**容量与策略**现在都可配（`run.eventCapacity` / `run.eventBackpressure`）。
- 判据 3 条：`t7_run_event_backpressure_default_and_validation`（缺省/显式/大小写/
  非法 fail-closed/双登记）+ `t7_backpressure_parse_and_as_str_are_inverse`（互逆）。
- 实测：`soxbot-runtime` lib **559 passed**；`soxbot-core` i18n **23 passed**。

## 4. 不做 / 边界（如实记）

- ~~**`Disconnect` 策略在 daemon 路径的端到端行为未实测**~~ → **已补（ADR-151，2026-12-31）**：
  `config::tests::t7_config_drives_event_bus_backpressure_end_to_end` —— 从
  `config.run.{eventCapacity,eventBackpressure}` 取值直接喂 `EventBus::with_backpressure`，
  断言**行为**（容量 4 + `disconnect` ⇒ `disconnect_count()==1`、`client_count()==1`、
  健康客户端全量 9 条送达；反向对照：同容量 + `drop-oldest` ⇒ `disconnect_count()==0`
  且 `dropped_events()>0`）。
- **`session.delete` 仍 `UNSUPPORTED`**（`SessionStore` 无 delete 语义，ADR-134 §4）。
- **M4 主体未做**：`tui_session.rs` 主循环按协议假设重审 + 真 TUI 进程消费
  `EventsResume` 回放批次。
- **AC-2 终态未达**：`run_once_in_session(` 仍 5 处（棘轮锁在 ≤5，ADR-138）。
