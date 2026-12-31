# 会话索引库（`<sessions_dir>/index.db`，SQLite）

> **真相源**：DDL 与列语义以本文件为准；实现见 `crates/core/src/session/store.rs`
> （`ensure_schema` / `default_migrations`），版本常量 `crates/core/src/session/model.rs::CURRENT_SCHEMA_VERSION`。
> **会话内容**（消息/事件）**不在本库**——它们是 append-only JSONL（`<id>.jsonl`，见
> [../messages/journal-message-v1.md](../messages/journal-message-v1.md)）；本库是**索引 + 元数据**，
> 且自 **v4**（ADR-115）起额外承载 **Project Harness 的状态**（`project_memory` / `session_bindings`）——
> 后两表的内容**没有**对应的 JSONL（`project_memory.content` 本身就是内容真相）。

## 1. 版本与迁移

| 版本 | 变更 | 迁移 | 兼容 |
| --- | --- | --- | --- |
| v1 | 首发：`meta` / `sessions` / `runs` 三表 | — | — |
| **v2** | `sessions` 增 **`cwd`** 列（会话所属工作区；[#149](https://github.com/soxbot/soxbot-core/issues/149) P1） | `ALTER TABLE sessions ADD COLUMN cwd TEXT`（`default_migrations()` 的 `v1→v2` 步） | **纯加列** ⇒ 旧实现读新库会忽略该列；新实现读旧库靠迁移补齐 |
| v3 | `sessions` 增 **`model_provider` / `model_name`**（会话模型隔离，[ADR-063](../../design/decisions/adr-063-session-model-isolation.md)） | `ALTER TABLE sessions ADD COLUMN model_provider TEXT; ALTER TABLE sessions ADD COLUMN model_name TEXT`（`v2→v3` 步） | 纯加列 |
| **v4** | 新建 **`project_memory`** 与 **`session_bindings`** 两表（#230 Project Harness 落盘面，[ADR-115](../../design/decisions/adr-115-project-store-schema-v4.md)） | `CREATE TABLE IF NOT EXISTS ...`（`v3→v4` 步） | **纯加表** ⇒ `sessions` / `runs` 的列与语义一字未改；旧会话照常可读、归属 = 未归属 |
| **v5** | 新建 **`session_tombstones`** 表（`session.delete` 的删除留痕，#233，[ADR-155](../../design/decisions/adr-155-session-delete-store-semantics.md)） | `CREATE TABLE IF NOT EXISTS ...`（`v4→v5` 步） | **纯加表** ⇒ `sessions` / `runs` 的列与语义一字未改；旧库打开即得一张空表 |
| v6+ | 预留 | 必须同时补 `default_migrations()` 步骤（缺步 ⇒ `SessionError::MissingMigration`，**库打不开**） | — |

**迁移机制**（`crates/core/src/session/migrate.rs`）：先 `wal_checkpoint` → 复制 `<db>.v<from>.<ts>.bak` →
事务内逐步 `apply` → 写回 `meta.schema_version` → 记 `logs/migrations.jsonl`；**任一步失败**
⇒ 关闭连接、清 `-wal/-shm`、备份改名回原位（数据未受损）并报 `MigrationFailed`。
版本**新于**当前实现 ⇒ `SchemaTooNew`（fail-closed，不猜）。

## 2. DDL（v4）

```sql
CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);          -- 'schema_version' = '5'

CREATE TABLE sessions(
  id            TEXT PRIMARY KEY,                    -- UUID v4；= journal 文件名主干
  title         TEXT NOT NULL DEFAULT '',
  status        TEXT NOT NULL DEFAULT 'active',      -- active | archived（小写序列化）
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  message_count INTEGER NOT NULL DEFAULT 0,
  journal_file  TEXT NOT NULL,                       -- <id>.jsonl（相对 sessions_dir）
  cwd           TEXT,                                -- ★ v2：工作区作用域键；NULL = 位置未知
  model_provider TEXT,                               -- ★ v3：会话自选 provider；NULL = 跟随全局
  model_name     TEXT                                -- ★ v3：会话自选 model；NULL = 跟随全局
);
CREATE INDEX idx_runs_session ON runs(session_id);   -- （随 runs 建，见下）

CREATE TABLE runs(
  id            TEXT PRIMARY KEY,
  session_id    TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  state         TEXT NOT NULL,                       -- queued | running | succeeded | failed | interrupted
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);

-- ★ v4（#230 Project Harness 落盘面，ADR-115）---
CREATE TABLE project_memory(
  project_id    TEXT NOT NULL,
  topic         TEXT NOT NULL,                       -- 归一化（trim）后的项目内相对主题
  name          TEXT NOT NULL,
  description   TEXT NOT NULL,
  content       TEXT NOT NULL,
  source_refs   TEXT NOT NULL,                       -- JSON 数组
  origin        TEXT NOT NULL,                       -- MemoryOrigin 的 label
  trust         TEXT NOT NULL,                       -- MemoryTrust 的 label
  status        TEXT NOT NULL,                       -- MemoryStatus 的 wire name
  version       TEXT NOT NULL,                       -- 真 SHA-256 前 12 hex
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  updated_by    TEXT NOT NULL,
  PRIMARY KEY (project_id, topic)                     -- ★ T8 「一个主题一份文档」的库级约束
);

CREATE TABLE session_bindings(
  session_id    TEXT PRIMARY KEY,
  project_id    TEXT,                                -- NULL = 未归属（v1–v3 旧会话的形态）
  thread_id     TEXT,
  role          TEXT NOT NULL                        -- primary | child
);
CREATE UNIQUE INDEX idx_session_bindings_primary
  ON session_bindings(thread_id) WHERE role = 'primary' AND thread_id IS NOT NULL;

-- ★ v5（#233 session.delete 留痕，ADR-155）---
CREATE TABLE session_tombstones(
  session_id     TEXT PRIMARY KEY,                   -- 被删会话 id（uuid 不复用）
  title          TEXT NOT NULL,                      -- 删除时点标题快照
  message_count  INTEGER NOT NULL,                   -- 删除时点消息数快照
  cwd            TEXT,                               -- 删除时点工作区快照（NULL = 位置未知）
  deleted_at_ms  INTEGER NOT NULL,                   -- 删除时间（Unix 毫秒）
  deleted_by     TEXT NOT NULL                       -- 删除来源标签（rpc / cli / …）
);
```

## 2.2 `session_tombstones`（v5）语义

| 点 | 语义 |
| --- | --- |
| 为什么有这张表 | 删除是**物理删**（不可逆，Q2=A）⇒ 需要留痕（Q1=C）；表里**不含会话内容**（留痕不承担恢复语义） |
| 谁写 | `SessionStore::delete_session(id, deleted_by)`——与 `DELETE FROM sessions` **同一事务** |
| 谁读 | `SessionStore::list_tombstones()`（审计 / 诊断；**无**协议面暴露，当前只是库内留痕） |
| `session_bindings` | 同事务一起删（Q4=A；否则该 id 永远 `AlreadyBound`） |
| `runs` | 经既有 `ON DELETE CASCADE` 级联删（**先拒**活动 run：`queued`/`running` 在则 `DeleteWhileRunning`，Q5=A） |
| 出问题怎么办 | `jsonl` 删不掉 ⇒ **不回滚 DB 行**，返回 `Io{SesOpDeleteJournal}`（可诊断，不静默） |

## 2.1 `project_memory` / `session_bindings`（v4）语义

| 点 | 语义 |
| --- | --- |
| `PRIMARY KEY (project_id, topic)` | T8 的「一个主题一份文档、更新不新增条目」落成库级约束；OCC 分支因此只有 INSERT/UPDATE 两条
| `version` | 真 SHA-256（FIPS 180-4）前 12 hex（v4 起；旧判定层的 FNV-1a 已在落盘面换掉） |
| `project_id IS NULL` | **未归属**：旧会话登记后的形态；不参与任何 Project 作用域过滤 |
| 部分唯一索引 | 「一个 Thread 至多一个 active Primary」（ADR-103 §3）的库级兜底；第一道防线仍是 `BindingRegistry::bind` |
| `sessions` 一字未改 | 归属放独立表而不给 `sessions` 加列：「旧会话从未被 Project 化」与「显式绑定过但只绑了 Project」是两种状态 |
| 迁移写入 | `v3→v4` 纯加两表（`CREATE TABLE IF NOT EXISTS`）；旧行不动、不猜 Project |
| **本库不再只是索引** | `project_memory.content` **本身就是内容真相**（没有对应 JSONL）⇒ 迁移前的 `.bak` 同时是它的唯一回滚载体 |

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
3. 索引库**不是备份**：journal 才是会话内容的真相。迁移前的 `.bak` 仅供回滚。
   但 v4 的 `project_memory` **例外**：它没有对应的 JSONL ⇒ `.bak` 同时是它的唯一回滚载体（仍**不是日常备份**）。
