# 会话索引库（`<sessions_dir>/index.db`，SQLite）

> **真相源**：DDL 与列语义以本文件为准；实现见 `crates/core/src/session/store.rs`
> （`ensure_schema` / `default_migrations`），版本常量 `crates/core/src/session/model.rs::CURRENT_SCHEMA_VERSION`。
> **会话内容**（消息/事件）**不在本库**——它们是 append-only JSONL（`<id>.jsonl`，见
> [../messages/journal-message-v1.md](../messages/journal-message-v1.md)）；本库只是**索引 + 元数据**。

## 1. 版本与迁移

| 版本 | 变更 | 迁移 | 兼容 |
| --- | --- | --- | --- |
| v1 | 首发：`meta` / `sessions` / `runs` 三表 | — | — |
| **v2** | `sessions` 增 **`cwd`** 列（会话所属工作区；[#149](https://github.com/soxbot/soxbot-core/issues/149) P1） | `ALTER TABLE sessions ADD COLUMN cwd TEXT`（`default_migrations()` 的 `v1→v2` 步） | **纯加列** ⇒ 旧实现读新库会忽略该列；新实现读旧库靠迁移补齐 |
| v3+ | 预留 | 必须同时补 `default_migrations()` 步骤（缺步 ⇒ `SessionError::MissingMigration`，**库打不开**） | — |

**迁移机制**（`crates/core/src/session/migrate.rs`）：先 `wal_checkpoint` → 复制 `<db>.v<from>.<ts>.bak` →
事务内逐步 `apply` → 写回 `meta.schema_version` → 记 `logs/migrations.jsonl`；**任一步失败**
⇒ 关闭连接、清 `-wal/-shm`、备份改名回原位（数据未受损）并报 `MigrationFailed`。
版本**新于**当前实现 ⇒ `SchemaTooNew`（fail-closed，不猜）。

## 2. DDL（v2）

```sql
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);          -- 'schema_version' = '2'

CREATE TABLE sessions(
  id            TEXT PRIMARY KEY,                    -- UUID v4；= journal 文件名主干
  title         TEXT NOT NULL DEFAULT '',
  status        TEXT NOT NULL DEFAULT 'active',      -- active | archived（小写序列化）
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  message_count INTEGER NOT NULL DEFAULT 0,
  journal_file  TEXT NOT NULL,                       -- <id>.jsonl（相对 sessions_dir）
  cwd           TEXT                                 -- ★ v2：工作区作用域键；NULL = 位置未知
);
CREATE INDEX idx_runs_session ON runs(session_id);   -- （随 runs 建，见下）

CREATE TABLE runs(
  id            TEXT PRIMARY KEY,
  session_id    TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  state         TEXT NOT NULL,                       -- queued | running | succeeded | failed | interrupted
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
```

## 3. `cwd` 列语义（工作区作用域）

| 值 | 含义 | 行为 |
| --- | --- | --- |
| `canonicalize(工作区路径)` 字符串 | 会话**归属于**该工作区 | 出现在该工作区的 `/resume`、`-c/--continue`、裸 `-r` 选择器里 |
| `NULL` | **位置未知**（v1 时期的旧会话；迁移**不回填、不猜**） | **不**入工作区列表；只在「全部会话」（`/resume --all`）里出现，并由 UI 如实标注「位置未知」 |

- 作用域键由 `soxbot_core::session::scope_key()` 统一生成（`canonicalize`，失败退回原串）——
  **写入与查询必须同源**，否则「自己的会话看不见」（macOS 上 `/tmp` → `/private/tmp` 即真实存在）。
- 查询是**单条 SQL** `WHERE cwd = ?1`（不在内存里过滤），排序恒为
  `ORDER BY updated_at_ms DESC, created_at_ms DESC`。

## 4. 破坏性变更须知

1. 删列 / 改类型 / 改语义 ⇒ 必须给迁移脚本、回滚方案、数据校验查询（`docs/schema/README.md` 硬性要求 1）。
2. `cwd` 一旦写入即视为**事实**；**不要**用「路径前缀相似」等启发式给旧会话回填（宁可为 `NULL`）。
3. 索引库**不是**备份：journal 才是内容真相。迁移前的 `.bak` 仅供回滚。
