# ADR-118：诊断面读库——`project status` 的只读快照

- 状态：已采纳
- 日期：2026-12-30
- 任务：#231 后续（诊断面闭环）
- 前置：ADR-115（schema v4 落盘面）、ADR-116 / ADR-117（接线与 AC-8 收口）
- 轨道：轻轨

## 1. 背景

#230 落了落盘面（`project_memory` / `session_bindings` 两张表），#231 把判定接进行为。
但 `soxbot project status` 仍**只报判定层的阈值与枚举**——磁盘上到底有几条记忆、
几个归属行，诊断面看不到。也就是说：**库在那里，没人读它**。

## 2. 裁定

给诊断面加一个**只读快照** `ProjectStore::read_snapshot(sessions_dir)`，并让
`project status` 打一行 `[store] …`。

### 2.1 只读语义是硬约束（不是实现细节）

诊断命令**不得改磁盘**。所以：

- 用 `SQLITE_OPEN_READ_ONLY` 打开（不是 `Connection::open`）；
- **不建目录、不建库、不跑迁移**——库不存在 ⇒ `Ok(StoreSnapshot{has_db:false})`，
  调用方打 `[store] not initialized (no index.db yet)`；
- 旧库（v3，两表还不存在）⇒ 表缺失的计数按 0 处理，**版本如实报 3**（不顺手迁到 4）。
  测试钉住「只读快照后 `schema_version` 仍是 3」。

### 2.2 三个入口，一个渲染

```
project_diagnostics(action)              → 无库面（无 sessions_dir 上下文）
project_diagnostics_at(action, dir)      → 带只读快照的 [store] 行
（内部 render(action, Option<dir>) —— 一份渲染）
```

- CLI `cmd_project` 用 `RuntimePaths::resolve()` 取 `sessions_dir`（解析失败 ⇒ 退回无库面，
  不因「HOME 未设」把整条命令打掉）；
- TUI `/project` 用已有的 `sessions_dir`；
- 两边**同一份文本**（`assert_eq!` 钉住），不给 TUI 另写一份。

### 2.3 快照字段（`StoreSnapshot`）

| 字段 | 含义 |
| --- | --- |
| `has_db` | 库文件是否存在（`false` ⇒ 未初始化） |
| `schema_version` | `meta.schema_version`（读不到 ⇒ `None`） |
| `memory_rows` / `memory_projects` | `project_memory` 行数 / distinct `project_id` 数 |
| `binding_rows` / `assigned_rows` / `unassigned_rows` | `session_bindings` 总行 / 已归属 / 未归属 |

输出行（`status` 独有；`policy` 不读库，口径保持）：

```text
[store] schema v4 | memory 1 row(s) across 1 project(s) | bindings 2 row(s) (1 assigned, 1 unassigned)
[store] not initialized (no index.db yet)
[store] unreadable: <err>            # 损坏 / 版本超前 / 锁 —— 如实打印，不假装有数据
[store] (not inspected: no sessions dir)
```

## 3. 测试

| 测试 | 钉住什么 |
| --- | --- |
| `read_snapshot_is_read_only_and_counts_rows` | 库不存在 ⇒ 不建目录（**目录都没被创建**）；有数据时各计数正确；快照前后目录清单逐字相同 |
| `read_snapshot_tolerates_v3_database_without_tables` | v3 旧库 ⇒ 版本报 3（**不迁**）、计数 0、不报错 |
| `store_section_reports_uninitialized_and_counts`（cli） | 三个入口的 `[store]` 分节：无上下文 / 未初始化 / 有数据；`policy` 不带库面 |

## 4. 后果

- `soxbot project status` 能看到落盘面的真实规模；`policy` 保持不读库。
- `StoreSnapshot` 是 `project` 模块的公开面新增（`pub use store::{ProjectStore, StoreError,
  StoreSnapshot}`）。
- 仍未做：`status` / `policy` 输出**不按 Project 分列**（只给总数）——真要按 Project 看，
  得先有「当前 Project」的概念（`ProjectRegistry` 还没有落盘载体）。
