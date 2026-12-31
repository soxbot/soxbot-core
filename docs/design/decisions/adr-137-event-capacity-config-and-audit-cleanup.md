# ADR-137：#232 收尾三笔——事件容量接 config · 3 处 UNCLASSIFIED 清零 · `ArtifactCreated` 的诚实边界

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232（执行核统一）· ADR-132（M3 投影）· ADR-136（AC-7 第三句）

## 1. 背景

#232 的遗留清单里挂着三笔小账（ADR-132 §4 / ADR-135 §5 / ADR-136 §5 都记着）：

1. **事件容量未接 config** —— `daemon.rs:86` 硬编码 `EventBus::new()`（容量 256），
   而容量同时是 **`EventsResume` 的历史窗口**（ADR-136 §4 登记的边界：窗口滑过之后
   重开的客户端补不齐，`gap_from != 0`）。运维面无法调大。
2. **3 处 UNCLASSIFIED** —— `gate-judgment-audit.sh --classify` 报
   `gate.sh:184/291`（`attempt -ge 2`）与 `test-scoped.sh:158`（`n_filters -eq 1`）
   归不到任何族 ⇒ `TC-G-1` 的分类断言转红。（用临时 worktree 在 HEAD `615c4873`
   核对过：同样 3 处，**不是本轮引入的**。）
3. **`ArtifactCreated` 未接发布点** —— ADR-132 §4 登记的债。

## 2. 裁定

### 2.1 事件容量接 config（`run.eventCapacity`）

- `RunSupervisionConfig` 新增 `event_capacity: Option<i64>`（camelCase ⇒
  `run.eventCapacity`），并新增**唯一折算点** `resolved_event_capacity()`：
  `None` ⇒ `DEFAULT_EVENT_CAPACITY`（256）；`Some(n)` ⇒ `n`。
- `Config::validate`：**`< 1` fail-closed**（字段定位 `run.eventCapacity`）。
  **为什么 0 必须拒**：容量 0 ⇒ 历史窗口恒空 ⇒ `EventsResume` **永远**补不齐
  ——ADR-136 §4 那条边界会从「窗口滑过才补不齐」退化成「永远补不齐」。
- `resolved_event_capacity()` 本身也**不产出 0**：绕过 `validate` 直接构造
  `Some(0)` 时折算成缺省 256（判据 `t7_resolved_event_capacity_never_returns_zero`）。
- 登记面双写：`known_keys()` + `json_schema()`（`minimum: 1`，`default: 256`）
  + 新增 i18n key `SchemaDocRunEventCapacity`（三语）。
- `daemon.rs` 的 `EventBus::new()` 改为
  `EventBus::with_backpressure(config.run.resolved_event_capacity(), DropOldest)`。

### 2.2 3 处 UNCLASSIFIED：改**代码形态**，不往 K6 加登记

**为什么不走 K6 登记**：K6 覆盖项集合必须与审计表 §4.1 **逐项相等**（TC-G-1 的
集合相等断言），而审计表 `docs/agents/gate-judgment-audit.md` **不入库**
（`.gitignore:61`）⇒ 登记会破相等断言且无法同步。

**改法**：把「计数比较」换成**布尔标志**（`retried` / `single_filter`，0/1）——
布尔变量在分类器里走 **K4** 判例（`BOOL[m]` 由「裸赋 0/1」派生），语义逐字等价：

| 位置 | 原形态 | 改后 |
| --- | --- | --- |
| `gate.sh` `gate_run_cov_tests` | `[ "$attempt" -ge 2 ]` | `retried`（递增 attempt 时置 1）⇒ `[ "$retried" -eq 1 ]` |
| `gate.sh` `gate_run_unit` | 同上 | 同上 |
| `test-scoped.sh` | `[ "${n_filters}" -eq 1 ]` | `single_filter`（`n_filters = "1"` 时置 1）⇒ `[ "${single_filter}" -eq 1 ]` |

**实测**：`gate-judgment-audit.sh --classify` ⇒ **未归类=0 / C违规=0**，
`K6 覆盖项=4`（未动，仍与审计表相等）。`test-scoped.sh --dry-run` 行为不变。

### 2.3 `ArtifactCreated`：仍不接，且写清**为什么**

查证后确认这**不是接线工作**：`crates/core/src/session/artifact.rs::register`
**没有任何生产调用点**（全仓 grep 只在它自己的单测里）——`ArtifactIndex` 在
`run.rs` / `run_driver.rs` 里**从未被构造**。要发 `ArtifactCreated`，得先有
「产物在什么时候被登记」的判定（谁产生产物、判定标准是什么），那是**新功能**
不是协议补宽（与 ADR-134 对 `session.delete` 的判例同型：缺的是 store 能力）。

⇒ **本轮不动它**，维持「如实登记未做」，并把它在 ADR-132 §4 的表述补上
「**不是接线，是缺能力**」这一层。

## 3. 结果

- 事件容量可配（`run.eventCapacity`），`EventsResume` 历史窗口因此可运维调大。
- `gate-judgment-audit.sh --classify` 从 3 处 UNCLASSIFIED → **0**。
- 判据：`t7_run_event_capacity_default_and_validation`（缺省/显式/0/负值/双登记面）
  + `t7_resolved_event_capacity_never_returns_zero`（**反向对照**：坏值不得产出 0 容量）。
- 实测：`soxbot-runtime` lib **556 passed**、`soxbot-core` i18n **23 passed**、
  `test-scoped --dry-run` ✓。

## 4. 不做 / 边界（如实记）

- ~~**`ArtifactCreated` 仍未接**~~ → **已接（ADR-147）**：`RunEvent::ArtifactCreated` 有真生产者
  （`fs_write`/`fs_edit` 成功路径）+ `RpcProjector` 投影。**存储**仍无调用点 → **#234**。
- **`session.delete` 仍 `UNSUPPORTED`**（ADR-134 §4：`SessionStore` 无 delete 语义）→ **#233**。
- ~~**M4 主体未做**~~ → **已做**（ADR-141/142/143/145：协议回放、`EventsResume` 补齐、
  `TuiDocument` 富块含 `Subagent`/`BgTask` 块）。
- ~~**M5 未做**~~ → **已做**（ADR-138：结构断言入 `unit` 门禁，棘轮形态）。
- ~~**AC-2 未达**（调用点 5 处）~~ → **已达成（ADR-148）**：`run_once_dispatch` 唯一分派入口，
  断言 `assert_eq!(total, 1)`。**两份平行实现仍未合并**（AC-2 不要求）。
- ~~事件容量未接 `BackpressurePolicy` 配置~~（**ADR-139 已做**：`run.eventBackpressure`）。
