# ADR-155：`session.delete` 的 store 语义（不可逆 + tombstone 留痕）

- 日期：2026-12-31
- 状态：accepted（轻轨；`contract_check=1`——`proto` 与 `lib` 面改动）
- 相关 Issue：**#233**（本 ADR 的实现对象）；#232（AC-3 的 6/8 → 7/8）；ADB-134 §4（当时的 `UNSUPPORTED` 与「缺的是 store 能力」）
- 裁定来源：业主对问卷 `docs/tasks/plan-232-remaining-decisions.md` 的回复（选「推荐组合」）

## 1. 背景：一条消息、缺的是一个能力

`SessionDelete{session_id}` 协议消息**早就存在**（#232 M2 加的），但 `server.rs` 显式回
`ErrorCode::Unsupported` + `RpcDetail::SessionDeleteUnsupported`——因为 `SessionStore`
**没有任何删除方法**（`create/list/get/resume/append_*/start_run/mark_run/recover/flush/
load_*/fork/rename/set_model_override/import_journal/meta`，没有 delete/remove/purge）。

ADR-134 §4 当时写清了定性：**这缺的是 store 能力，不是缺少消息**；且删除是**不可逆面**，
按 AGENTS.md 「不代裁」的纪律留给业主裁定。

## 2. 裁定（业主已选「推荐组合」）

| # | 问题 | 裁定 | 后果 |
| --- | --- | --- | --- |
| Q1 | 物理删还是标记删 | **C：物理删 + tombstone 留痕** | `DELETE FROM sessions` + 写 `session_tombstones`；读路径不必加 `status<>'deleted'` 过滤 |
| Q2 | 是否可恢复 | **A：不可恢复**（fail-loud） | 内容已删；留痕表不承担恢复语义 |
| Q3 | 协议面是否要求 `confirm:true` | **B：要求** | 不传 / 传 false ⇒ 拒，**一条都没删** |
| Q4 | `session_bindings` 行 | **A：一起删** | 否则该 id 永远 `AlreadyBound`（id 是 uuid，不复用） |
| Q5 | 有 run 正在执行时 | **A：先拒**（提示先停） | **不连带取消**——连带取消会杀掉正在产生副作用的执行体 |

## 3. 实现

### 3.1 schema v4 → v5（纯加表）

```sql
CREATE TABLE IF NOT EXISTS session_tombstones(
  session_id     TEXT PRIMARY KEY,
  title          TEXT NOT NULL,
  message_count  INTEGER NOT NULL,
  cwd            TEXT,
  deleted_at_ms  INTEGER NOT NULL,
  deleted_by     TEXT NOT NULL
);
```

- `default_migrations()` 新增 `v4→v5` 步（`to` 写**字面量 5**——不得写 `CURRENT_DB_SCHEMA_VERSION`，
  该步的 `to` 会随版本常量漂 ⇒ 链断 `MissingMigration`，ADR-115 §3 已登记过这个坑）。
- 建库（全新库）与迁移**共用同一段 `TOMBSTONE_TABLE_DDL`**（两处各写一份 DDL 会漂）。

### 3.2 `SessionStore::delete_session(session_id, deleted_by, workspace)`

顺序（失败语义与顺序绑定）：

1. `meta_of(id)` —— 不存在 ⇒ `NotFound`（不静默成功）；
2. 活动 run 判定：`SELECT COUNT(*) FROM runs WHERE session_id=? AND state IN ('queued','running')`
   ⇒ 非 0 返回 `SessionError::DeleteWhileRunning { session_id, active }`（**一处都没动**）；
3. **事务内**（`BEGIN IMMEDIATE`）：`DELETE FROM sessions WHERE id=?`（`runs` 经既有
   `ON DELETE CASCADE` 级联）→ `DELETE FROM session_bindings WHERE session_id=?` →
   `INSERT OR REPLACE INTO session_tombstones`；失败 ⇒ `ROLLBACK` 并返回该错；
4. **提交后**删 `<sessions_dir>/<id>.jsonl`（经 `journal_write_lock`；不存在不算错）。
   删不掉 ⇒ **不回滚 DB 行**，返回 `Io { op: SesOpDeleteJournal }` —— 避免「DB 说删了、文件还在」的静默假象。

`workspace` 参数当前**未使用**（保留给将来的 workspace 相对路径审计；写进签名不猜它）。

配套：`SessionStore::list_tombstones() -> Vec<TombstoneRecord>`（按 `deleted_at_ms DESC`）。

### 3.3 协议面（`SessionDelete.confirm`）

`client.proto`：`SessionDelete { string session_id = 1; bool confirm = 2; reserved 3 to 15; }`（只增不改）。

`server.rs` 三道闸（顺序固定，均 fail-closed）：

| 闸 | 条件 | 应答 |
| --- | --- | --- |
| ① Q3=B | `confirm != true` | `DECODE_ERROR` + `RpcDetail::SessionDeleteNeedsConfirm`（点名缺 confirm），**零删除** |
| ② 存在性 | id 不存在 | `NOT_FOUND` + `SessionNotFound` detail |
| ③ Q5=A | 有活动 run | `UNSUPPORTED` + `RpcDetail::SessionDeleteWhileRunning{active}`（说清「先停 run 再删」） |
| 成功 | — | `SessionMetaInfo`（`session_status = "deleted"`、`message_count` = 删除时点快照） |

> ⚠️ **错误码口径偏差（如实登记）**：Issue #233 §4.2 草案写的是 `INVALID_ARGUMENT` / `FAILED_PRECONDITION`，
> 但**协议层的 `ErrorCode` 是闭合枚举 `0..=7`**（有判据锁住：`is_valid(8) == false`、`for raw in 0..=7`），
> 两者都不存在。本实现**复用既有码**、不扩枚举：
> * 缺 `confirm` ⇒ `DECODE_ERROR` —— 与「缺必填字段」的既有判例同型（`EmptyText` / `MissingSession` /
>   `EmptyPath` / `EmptyQuestion` 全部走 `DECODE_ERROR`），是**协议错误**不是业务拒绝；
> * 活动 run ⇒ `UNSUPPORTED` + detail（说清下一步动作）。
> 扩枚举需同时改 `frame.rs` 的双射断言与 `is_valid` 判据——属协议契约变更，本轮**未做**。

## 4. 判据（5 条，双向）

| 判据 | 面 | 断言 |
| --- | --- | --- |
| `i233_delete_session_clears_all_carriers_and_leaves_tombstone` | store（AC-1/2/5/6） | 4 类载体全清（sessions 行 / `runs` 级联 / jsonl / bindings）+ 留痕有（id/标题/时间/谁/消息数）+ **另一个会话逐字节不变** |
| `i233_delete_missing_session_is_not_found` | store（AC-4） | 未知 id ⇒ `NotFound`，且**不得留痕** |
| `i233_delete_refused_while_run_active` | store（Q5=A） | `queued`/`running` ⇒ `DeleteWhileRunning{active:1}`；**会话/journal/留痕三样都没动** |
| `tc_ac1_1_session_delete_confirm_gate_and_store_semantics` | server（AC-1/3/4/5） | 缺 confirm ⇒ `DECODE_ERROR` 且**零删除**；不存在 ⇒ `NOT_FOUND`；成功 ⇒ `SessionMetaInfo(deleted)` + 从 `list` 消失 + jsonl 已删 + 留痕 `deleted_by="rpc"`；活动 run ⇒ 拒且会话仍在 |
| `tc_ac3_1_protocol_widening_requests_have_structured_replies`（既有，改断言） | server | ⑨ 从「必须 UNSUPPORTED」改为「缺 confirm ⇒ DECODE_ERROR 且 detail 点名 confirm」 |

`SessionDeleteUnsupported`（`RpcDetail` 变体 + i18n key）**已删除**——它再无生产构造点（编译器
`never constructed` 警告逼出这次清理：不留死变体）。

## 5. 未做 / 边界（如实登记）

- **`ErrorCode` 未扩枚举**：`INVALID_ARGUMENT` / `FAILED_PRECONDITION` 不存在，用 `DECODE_ERROR` / `UNSUPPORTED` 顶（见 §3.3 偏差）。
- **无 `session.tombstones` 查询面**：`list_tombstones()` 只有 Rust API（无协议消息）——留痕的审计面要不要上 wire 另裁。
- **产物索引不联动**：删除会话**不清** `ArtifactStore` 里该 session 的条目（#234 的 `ArtifactIndex` 落盘也未做，两边都无索引时可忽略；落盘后需补）。
- **并发**：删除与 `append_message` 竞争 ⇒ 事务先删行，后续 append 因会话不存在（不静默写孤儿）。
- **Q2 不可恢复**：失败/成功文案均不提「可恢复」；tombstone 表**不含内容**。
- **`workspace` 参数当前未使用**（保留给将来的审计面）。

## 6. 来源

- Issue **#233**（`SessionDelete` 的 store 语义）
- 问卷：`docs/tasks/plan-232-remaining-decisions.md` §1（业主已选推荐组合）
- 相关：ADR-134 §4（当时显式 `UNSUPPORTED` 与定性）、ADR-115 §3（迁移 `to` 字面量纪律）、
  ADR-147（`ArtifactCreated` 已接事件但未落盘）
