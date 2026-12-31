//! `SessionStore`：SQLite（WAL）索引 + 会话文件（JSONL）的存储门面。
//!
//! 语义锚点（Epic #3 §4.10 + §4.3）：
//! - **E5 崩溃恢复**：open 时把 `queued|running` 的 Run 标记为 `interrupted`
//!   （Run **不自动续跑**），并回写 journal；`session.get` 可见（[`SessionView::runs`]）。
//! - **E7 落盘时机**：运行中 = 逐条 append（增量）；`draining` 前强制 =
//!   [`SessionStore::flush_for_drain`]（全 journal fsync + WAL checkpoint TRUNCATE）。
//! - **版本纪律**：库表带 `schema_version`；旧于当前 ⇒ 迁移（[`migrate`]）；
//!   新于当前 ⇒ 拒绝打开（fail-closed）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use rusqlite::{Connection, params};

use super::error::{SchemaWhat, SessionEntity, SessionError, SessionIoOp};
use super::journal::SessionJournal;
use super::migrate::MigrationStep;
use super::model::{
    CURRENT_DB_SCHEMA_VERSION, EventRecord, ImageRef, JournalLine, MessageBlock, MessageRecord,
    Role, RunRecord, RunState, SessionMeta, SessionStatus, SessionView, TombstoneRecord,
    now_ms,
};
use crate::encoding::{base64_decode, base64_encode, sha256_hex};
use crate::provider::client::{ChatMessage, ContentBlock, ImageBlock};

/// **ADR-032**：压缩标记的元信息（`/context` 显示与触发判定用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactInfo {
    /// 压缩点（`seq < cut_seq` 的 Message 被摘要覆盖）。
    pub cut_seq: u64,
    /// 保留段起点（= `cut_seq`）。
    pub kept_from_seq: u64,
    /// 摘要全文。
    pub summary: String,
}

/// **工作区作用域键**（#149 P1）：`canonicalize(cwd)`，失败 ⇒ 原样使用。
///
/// 创建（写 `cwd` 列）与查询（`WHERE cwd = ?1`）**两侧必须用同一函数**——
/// 存 `canonicalize` 结果而查原串（或反之）会导致「自己的会话看不见」
/// （macOS 上 `/tmp` → `/private/tmp` 这类符号链接是真实存在的）。
#[must_use]
pub fn scope_key(cwd: &Path) -> String {
    std::fs::canonicalize(cwd)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| cwd.to_string_lossy().into_owned())
}

/// `sessions` 行的原始列（列序 = `id,title,status,created_at_ms,updated_at_ms,message_count,cwd,model_provider,model_name`）。
type MetaRow = (
    String,
    String,
    String,
    i64,
    i64,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// **journal 写串行化锁**（seq 竞争修复，`plan-session-journal-seq-race` D1-A）。
///
/// 不变量：journal 的 `seq` 会话内严格连续（journal.rs 回放校验，断裂 = 拒载）。
/// 而 journal 写是「open → 回放算 next_seq → append → drop」，`conn: Mutex<Connection>`
/// 只护 SQLite、不护 journal——异步 delegate 臂（W2：worker 写父 `delegate.finished`；
/// W3：批量 fanout 多 worker 互写）与父 Run 主环 sink（W1）并发时，两线程各算出同一
/// next_seq ⇒ seq 重复（事故：会话 3d86c49c 第 4547 行）。
///
/// 锁按 **journal 文件路径** 全局注册（进程级 `OnceLock` 注册表 + 每-路径 `Mutex<()>`）：
/// run.rs:721 场景下 worker 会**另开 `SessionStore` 实例**写同一 journal 文件，
/// 实例级锁不够；路径级注册表保证跨实例互斥。同一 journal 的所有写/读
///（读路径 `open` 回放含撕裂尾修复，会截断并发写的半行，必须同锁）。
///
/// 中毒语义（fail-open）：锁持有方 panic ⇒ `lock()` 返回 `Err` ⇒ journal 写路径
/// 以 `SessionError` 返回（调用方降级，不 panic、不炸会话）——与 conn 锁同款。
type JournalLockRegistry = Mutex<HashMap<PathBuf, &'static Mutex<()>>>;

fn journal_lock_registry() -> &'static JournalLockRegistry {
    static REGISTRY: OnceLock<JournalLockRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 取（或注册）某 journal 路径的写锁并加锁。注册表锁只护 HashMap，不等路径锁。
fn journal_write_lock(path: &Path) -> Result<std::sync::MutexGuard<'static, ()>, SessionError> {
    let path = path.to_path_buf();
    let mut reg = journal_lock_registry()
        .lock()
        .map_err(|_| SessionError::journal_lock_poisoned(&path))?;
    let entry: &'static Mutex<()> = match reg.get(&path) {
        Some(l) => l,
        None => {
            let l: &'static Mutex<()> = Box::leak(Box::default());
            reg.entry(path.clone()).or_insert(l);
            l
        }
    };
    drop(reg);
    entry
        .lock()
        .map_err(|_| SessionError::journal_lock_poisoned(&path))
}

/// journal 读写临界区助手：`open` + 改写期间持有路径锁，闭包拿到 `SessionJournal`。
/// 锁中毒 / open 失败 ⇒ 返回 Err（fail-open 语义：调用方降级，不 panic）。
fn with_journal<T>(
    path: &Path,
    f: impl FnOnce(&mut SessionJournal) -> Result<T, SessionError>,
) -> Result<T, SessionError> {
    let _guard = journal_write_lock(path)?;
    let mut j = SessionJournal::open(path)?;
    f(&mut j)
}

/// 行 → [`MetaRow`]（rusqlite 映射层；列序是**约定**，与所有 SELECT 保持一致）。
fn meta_from_row(r: &rusqlite::Row<'_>) -> Result<MetaRow, rusqlite::Error> {
    Ok((
        r.get::<_, String>(0)?,
        r.get::<_, String>(1)?,
        r.get::<_, String>(2)?,
        r.get::<_, i64>(3)?,
        r.get::<_, i64>(4)?,
        r.get::<_, i64>(5)?,
        r.get::<_, Option<String>>(6)?,
        r.get::<_, Option<String>>(7)?,
        r.get::<_, Option<String>>(8)?,
    ))
}

/// 列 → [`SessionMeta`]（状态字符串解析失败 ⇒ [`SessionError::CorruptRow`]，不猜）。
fn meta_from_parts(t: MetaRow) -> Result<SessionMeta, SessionError> {
    let (
        id,
        title,
        status,
        created_at_ms,
        updated_at_ms,
        message_count,
        cwd,
        model_provider,
        model_name,
    ) = t;
    let status = SessionStatus::parse(&status).map_err(|detail| SessionError::CorruptRow {
        table: "sessions",
        id: id.clone(),
        detail,
    })?;
    Ok(SessionMeta {
        id,
        title,
        status,
        created_at_ms,
        updated_at_ms,
        message_count: u64::try_from(message_count).unwrap_or(0),
        cwd,
        model_provider,
        model_name,
    })
}

/// 生产迁移注册表：`v1 → v2`（#149 P1：`sessions` 增 `cwd` 列）、
/// `v2 → v3`（**会话模型隔离**：`sessions` 增 `model_provider` / `model_name`）、
/// `v3 → v4`（**#230 Project Harness 落盘面**：新建 `project_memory` 与 `session_bindings`）。
///
/// 前三步都是纯加列/加表 ⇒ **不触碰既有行**（旧会话两列 = NULL = 未选模型，跟随全局
/// config，语义与旧版一致；`cwd = NULL` = 位置未知，由调用面如实标注）；
/// 备份/回滚由 [`super::migrate::migrate_schema`] 的既有机制保证。
///
/// ⚠️ 每步的 `to` 必须写**字面量**（`= from + 1`），不得写 `CURRENT_DB_SCHEMA_VERSION`：
/// 版本常量一升，旧步骤的 `to` 会跟着漂 ⇒ 链断（`MissingMigration`）。
#[must_use]
pub fn default_migrations() -> Vec<MigrationStep> {
    vec![
        MigrationStep {
            from: 1,
            to: 2,
            name: crate::i18n::Key::SesMgV1toV2
                .get(crate::i18n::Lang::Zh)
                .into(),
            apply: |conn| {
                conn.execute_batch("ALTER TABLE sessions ADD COLUMN cwd TEXT;")
                    .map_err(|e| e.to_string())
            },
        },
        MigrationStep {
            from: 2,
            to: 3,
            name: crate::i18n::Key::SesMgV2toV3
                .get(crate::i18n::Lang::Zh)
                .into(),
            apply: |conn| {
                conn.execute_batch(
                    "ALTER TABLE sessions ADD COLUMN model_provider TEXT;
                     ALTER TABLE sessions ADD COLUMN model_name TEXT;",
                )
                .map_err(|e| e.to_string())
            },
        },
        MigrationStep {
            from: 3,
            to: 4,
            name: crate::i18n::Key::SesMgV3toV4
                .get(crate::i18n::Lang::Zh)
                .into(),
            apply: |conn| conn.execute_batch(PROJECT_TABLES_DDL).map_err(|e| e.to_string()),
        },
        MigrationStep {
            from: 4,
            to: 5,
            name: crate::i18n::Key::SesMgV4toV5
                .get(crate::i18n::Lang::Zh)
                .into(),
            apply: |conn| conn.execute_batch(TOMBSTONE_TABLE_DDL).map_err(|e| e.to_string()),
        },
    ]
}

/// #230 Project Harness 落盘面：两张表的 DDL（**纯加表**，不触碰 `sessions` / `runs`）。
///
/// 建库（全新库）与 `v3 → v4` 迁移**共用这一段**——两处各写一份 DDL 会漂
/// （同一事实两处算）。
///
/// - `project_memory`：`(project_id, topic)` 主键 = T8 判定层的唯一键（更新不新增条目）；
/// - `session_bindings`：`session_id` 主键；`project_id = NULL` = 未归属（v1–v3 旧会话）；
///   部分唯一索引 `(thread_id) WHERE role='primary' AND thread_id IS NOT NULL` 把
///   「一个 Thread 至多一个 active Primary」落成**库级约束**（判定层之外的第二道）。
pub(crate) const PROJECT_TABLES_DDL: &str = "
CREATE TABLE IF NOT EXISTS project_memory(
  project_id TEXT NOT NULL,
  topic TEXT NOT NULL,
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  content TEXT NOT NULL,
  source_refs TEXT NOT NULL,
  origin TEXT NOT NULL,
  trust TEXT NOT NULL,
  status TEXT NOT NULL,
  version TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  updated_by TEXT NOT NULL,
  PRIMARY KEY (project_id, topic)
);
CREATE TABLE IF NOT EXISTS session_bindings(
  session_id TEXT PRIMARY KEY,
  project_id TEXT,
  thread_id TEXT,
  role TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_session_bindings_primary
  ON session_bindings(thread_id) WHERE role = 'primary' AND thread_id IS NOT NULL;
";

/// **#233 `session.delete`**：tombstone 表 DDL（**纯加表**，不触碰 `sessions` / `runs`）。
///
/// 建库（全新库）与 `v4 → v5` 迁移**共用这一段**——两处各写一份 DDL 会漂。
///
/// 删除是**物理删**（`DELETE FROM sessions` + 删 `<id>.jsonl`）⇒ 不可逆；
/// 本表只留「曾有过这个会话、谁在何时因为什么删了它」——**不含会话内容**
/// （内容已删，留痕表不承担恢复语义）。
///
/// 列：
/// - `session_id` 主键（被删会话 id；uuid 不复用）；
/// - `title` / `message_count` / `cwd`：删除时点的元数据快照（审计可读）；
/// - `deleted_at_ms`：删除时间（毫秒）；
/// - `deleted_by`：删除来源标签（调用面给；协议面 = `"rpc"`，CLI 面 = `"cli"`）。
pub(crate) const TOMBSTONE_TABLE_DDL: &str = "
CREATE TABLE IF NOT EXISTS session_tombstones(
  session_id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  message_count INTEGER NOT NULL,
  cwd TEXT,
  deleted_at_ms INTEGER NOT NULL,
  deleted_by TEXT NOT NULL
);
";

/// 打开索引库连接：建目录 → 首开互斥 → `Connection::open` → WAL 配置 → ensure_schema（含迁移）。
///
/// 抽成模块级函数是为了让 Project 落盘面（`project::store`）**复用同一套**打开/迁移/回滚
/// 机制——两边各写一份「怎么打开 index.db」= 同一事实两个计算点（迁移链断一处、备份语义
/// 差一处都不易发现）。调用方负责加锁与 recover（两者的 recover 语义不同）。
pub(crate) fn open_index_connection(
    sessions_dir: &Path,
    logs_dir: Option<&Path>,
    migrations: &[MigrationStep],
) -> Result<Connection, SessionError> {
    std::fs::create_dir_all(sessions_dir).map_err(|e| {
        SessionError::io(
            SessionIoOp::Store(&crate::i18n::Key::SesOpCreateDir),
            sessions_dir,
            e,
        )
    })?;
    let db_path = SessionStore::db_path(sessions_dir);
    // 首开建库串行化：库文件尚不存在 ⇒ 拿进程间互斥，避免两个进程同时抢
    // WAL/journal_mode（SQLite 不为该 PRAGMA 走 busy_timeout 重试）。
    let _first_open_lock = if db_path.exists() {
        None
    } else {
        SessionStore::lock_first_open(&db_path)
    };
    let conn = Connection::open(&db_path)
        .map_err(|e| SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpOpenDb), e))?;
    SessionStore::configure(&conn, &db_path)?;
    SessionStore::ensure_schema(conn, &db_path, logs_dir, migrations)
}

/// 会话存储门面（`Connection` 非 `Sync` ⇒ `Mutex` 包裹；M1a 单守护进程低并发）。
#[derive(Debug)]
pub struct SessionStore {
    conn: Mutex<Connection>,
    sessions_dir: PathBuf,
    logs_dir: Option<PathBuf>,
    migrations: Vec<MigrationStep>,
}

impl SessionStore {
    /// 打开（迁移注册表 = [`default_migrations`]）。
    ///
    /// 自动执行：建目录 → 开库（WAL）→ ensure_schema（含迁移）→ **E5 recover**。
    ///
    /// ⚠️ 注册表**必须**与 [`CURRENT_DB_SCHEMA_VERSION`] 同提交维护：否则旧库
    /// `version < CURRENT` 时找不到步骤 ⇒ [`SessionError::MissingMigration`]（**打不开**）。
    pub fn open(
        sessions_dir: impl Into<PathBuf>,
        logs_dir: Option<&Path>,
    ) -> Result<Self, SessionError> {
        Self::open_with_migrations(sessions_dir, logs_dir, default_migrations())
    }

    /// 打开但**跳过 E5 recover**（ADR-033 M2 fanout / 派生链专用）。
    ///
    /// 为什么存在：`recover_unfinished` 会把**所有** `queued|running` Run 改判
    /// `Interrupted`——它是「进程启动时清理上次崩溃残留」的语义。并行 fanout 下多个
    /// 子 Run **同时** open 同一个 index.db，先到者的 recover 会把仍在运行的兄弟
    /// 子 Run 误标为 Interrupted（C4 潜伏缺陷变真）。子 Run 是父进程**活着时**派生的，
    /// 崩溃恢复语义不适用 ⇒ 派生链打开一律走这里（`RunOverrides::skip_recover` 承载）。
    pub fn open_skip_recover(
        sessions_dir: impl Into<PathBuf>,
        logs_dir: Option<&Path>,
    ) -> Result<Self, SessionError> {
        Self::open_inner(sessions_dir, logs_dir, default_migrations(), false)
    }

    /// 打开并注入迁移注册表（测试与未来版本演进用）。
    pub fn open_with_migrations(
        sessions_dir: impl Into<PathBuf>,
        logs_dir: Option<&Path>,
        migrations: Vec<MigrationStep>,
    ) -> Result<Self, SessionError> {
        Self::open_inner(sessions_dir, logs_dir, migrations, true)
    }

    /// 打开的公共实现（`recover` = 是否执行 E5 崩溃恢复）。
    fn open_inner(
        sessions_dir: impl Into<PathBuf>,
        logs_dir: Option<&Path>,
        migrations: Vec<MigrationStep>,
        recover: bool,
    ) -> Result<Self, SessionError> {
        let sessions_dir = sessions_dir.into();
        let conn = open_index_connection(&sessions_dir, logs_dir, &migrations)?;
        let store = Self {
            conn: Mutex::new(conn),
            sessions_dir,
            logs_dir: logs_dir.map(Path::to_path_buf),
            migrations,
        };
        // E5：启动即恢复（unfinished ⇒ interrupted），调用方无需记得调。
        if recover {
            store.recover_unfinished()?;
        }
        Ok(store)
    }

    /// 索引库路径（`<sessions_dir>/index.db`）。
    #[must_use]
    pub fn db_path(sessions_dir: &Path) -> PathBuf {
        sessions_dir.join("index.db")
    }

    /// 首开建库的互斥（**只在库文件尚不存在时用**）。
    ///
    /// 为什么需要：`PRAGMA journal_mode=WAL` 改的是库级状态，SQLite **不会**为它走
    /// `busy_timeout` 重试——两个进程同时首开同一个全新 `index.db` 时，后到者直接拿到
    /// `database is locked`（2026-12-20 在 worktree 并行门禁下实测；同一竞态还会先一步
    /// 表现为 `table meta already exists`）。所以首开必须串行化。
    ///
    /// 稳态（库已存在）**不进这个分支**，因此不给日常路径增加任何锁开销。
    fn lock_first_open(db_path: &Path) -> Option<std::fs::File> {
        let lock_path = db_path.with_extension("db.init.lock");
        // 拿不到锁文件本身（权限等）就退回无锁——不能因为「想加锁」而让建库更糟。
        let f = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(lock_path)
            .ok()?;
        // 阻塞式独占（工作区 `unsafe_code = "forbid"` ⇒ 不直调 libc）。
        // 用标准库 `File::lock`（#223 M3：跨平台；Unix 底层即 flock，Windows 为 LockFileEx）。
        // 只在首开路径使用，且临界区很短（建表 + 写 schema_version），可接受阻塞。
        f.lock().ok()?;
        Some(f)
    }

    /// 会话文件路径（`<sessions_dir>/<id>.jsonl`）。
    #[must_use]
    pub fn journal_path(&self, session_id: &str) -> PathBuf {
        self.sessions_dir.join(format!("{session_id}.jsonl"))
    }

    /// 会话目录。
    #[must_use]
    pub fn sessions_dir(&self) -> &Path {
        &self.sessions_dir
    }

    /// 连接参数：WAL + NORMAL 同步 + 外键（并**断言** WAL 生效，静默降级 = 假持久化）。
    fn configure(conn: &Connection, db_path: &Path) -> Result<(), SessionError> {
        // 先给 busy_timeout：并发首开同一新库时，`PRAGMA journal_mode=WAL` 会拿到
        // `database is locked`（2026-12-20 与 `table meta already exists` 同一竞态下实测）。
        // SQLite 的标准做法就是这个顺序——没有预算就抢写锁，等于把并发交给运气。
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpSetWal), e))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpSetWal), e))?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .map_err(|e| {
                SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpReadJournalMode),
                    e,
                )
            })?;
        ensure_wal_mode(&mode, db_path)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| {
                SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpSetSynchronous),
                    e,
                )
            })?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpEnableFk), e)
            })?;
        Ok(())
    }

    /// 建表（全新库）或迁移（旧库）；版本超前 ⇒ 拒绝。
    fn ensure_schema(
        conn: Connection,
        db_path: &Path,
        logs_dir: Option<&Path>,
        migrations: &[MigrationStep],
    ) -> Result<Connection, SessionError> {
        let has_meta: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='meta'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n > 0)
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpProbeMeta), e)
            })?;
        if !has_meta {
            // 并发建库竞态（既有缺陷，2026-12-20 在 worktree 并行门禁下实测触发）：
            // 两个进程同时看到「meta 不存在」，后到的那个拿到 `table meta already exists`。
            // 端口用 `IF NOT EXISTS` 消掉；`INSERT OR IGNORE` 让后来的那次不覆盖已有版本行
            // （先建者已写入 schema_version，后来者读到的是既成事实）。整段仍在同一事务里，
            // 因此不会出现「表建了、版本没写」的中间态可见给别的连接。
            conn.execute_batch(&format!(
                "BEGIN;
                 CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS sessions(
                   id TEXT PRIMARY KEY,
                   title TEXT NOT NULL DEFAULT '',
                   status TEXT NOT NULL DEFAULT 'active',
                   created_at_ms INTEGER NOT NULL,
                   updated_at_ms INTEGER NOT NULL,
                   message_count INTEGER NOT NULL DEFAULT 0,
                   journal_file TEXT NOT NULL,
                   cwd TEXT,
                   model_provider TEXT,
                   model_name TEXT
                 );
                 CREATE TABLE IF NOT EXISTS runs(
                   id TEXT PRIMARY KEY,
                   session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                   state TEXT NOT NULL,
                   created_at_ms INTEGER NOT NULL,
                   updated_at_ms INTEGER NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS idx_runs_session ON runs(session_id);
                 {PROJECT_TABLES_DDL}
                 {TOMBSTONE_TABLE_DDL}
                 INSERT OR IGNORE INTO meta(key, value) VALUES ('schema_version', 5);
                 COMMIT;"
            ))
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpInitSchemaV2), e)
            })?;
            return Ok(conn);
        }
        let version: u32 = conn
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| SessionError::CorruptRow {
                table: "meta",
                id: "schema_version".into(),
                detail: crate::i18n::Key::SesStMetaVersionMissing
                    .get(crate::i18n::Lang::Zh)
                    .into(),
            })?;
        if version > CURRENT_DB_SCHEMA_VERSION {
            return Err(SessionError::SchemaTooNew {
                what: SchemaWhat::Database,
                found: version,
                current: CURRENT_DB_SCHEMA_VERSION,
                path: db_path.to_path_buf(),
            });
        }
        if version < CURRENT_DB_SCHEMA_VERSION {
            return super::migrate::migrate_schema(conn, db_path, logs_dir, migrations, version);
        }
        Ok(conn)
    }

    // ── 会话 ────────────────────────────────────────────────────────────────

    /// 新建会话（ID 自动生成 UUID v4；`cwd = None` = 位置未知）。
    pub fn create_session(&self, title: &str) -> Result<SessionMeta, SessionError> {
        self.create_session_in(title, None)
    }

    /// 新建会话并记录**所属工作区**（`cwd = canonicalize(工作区)`；#149 P1）。
    ///
    /// 作用域键由**调用方**规范化（`std::fs::canonicalize` 失败时退回原串），
    /// 存储层只做**精确匹配**，不猜路径等价性。
    pub fn create_session_in(
        &self,
        title: &str,
        cwd: Option<&str>,
    ) -> Result<SessionMeta, SessionError> {
        self.create_session_with_id_in(&uuid::Uuid::new_v4().to_string(), title, cwd)
    }

    /// 新建会话（**显式 ID**；测试与恢复工具用）。
    pub fn create_session_with_id(
        &self,
        id: &str,
        title: &str,
    ) -> Result<SessionMeta, SessionError> {
        self.create_session_with_id_in(id, title, None)
    }

    /// 新建会话（**显式 ID + 工作区**）。
    ///
    /// 先建 journal（create_new），再插 DB 行；**DB 失败 ⇒ 回滚删除 journal**（不留半成品）。
    pub fn create_session_with_id_in(
        &self,
        id: &str,
        title: &str,
        cwd: Option<&str>,
    ) -> Result<SessionMeta, SessionError> {
        let now = now_ms();
        let journal_path = self.journal_path(id);
        // **#209 S1**：建文件也过路径锁——并发重放同 ID 时与写面互斥（锁先于 create_new）。
        {
            let _guard = journal_write_lock(&journal_path)?;
            SessionJournal::create(&journal_path, id)?;
        }
        let insert = {
            let conn = self.lock()?;
            conn.execute(
                "INSERT INTO sessions(id, title, status, created_at_ms, updated_at_ms, message_count, journal_file, cwd)
                 VALUES (?1, ?2, 'active', ?3, ?3, 0, ?4, ?5)",
                params![id, title, now, journal_path.file_name().and_then(|s| s.to_str()).unwrap_or_default(), cwd],
            )
            .map_err(|e| SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpInsertSession), e))
        };
        if let Err(e) = insert {
            // 回滚 journal（DB 是索引真相；不留孤儿文件）。
            let _ = std::fs::remove_file(&journal_path);
            return Err(e);
        }
        Ok(SessionMeta {
            id: id.to_string(),
            title: title.to_string(),
            status: SessionStatus::Active,
            created_at_ms: now,
            updated_at_ms: now,
            message_count: 0,
            cwd: cwd.map(str::to_string),
            // 会话模型隔离：新会话不预置 ⇒ NULL = 跟随全局默认（显式 `/model` 才写）。
            model_provider: None,
            model_name: None,
        })
    }

    /// 列出会话（`updated_at` 降序；`runtime status` 的会话数来源）——**机器全部**。
    pub fn list(&self) -> Result<Vec<SessionMeta>, SessionError> {
        self.list_filtered(None)
    }

    /// 列出**本工作区**的会话（`cwd` 精确匹配；#149 P1）。
    ///
    /// `cwd` 归属未知（`NULL`）的旧会话**不入列**——它们只在 [`Self::list`]（`/resume --all`）
    /// 里出现，由调用面如实标注「位置未知」（不静默隐藏、也不冒充本工作区）。
    pub fn list_in(&self, cwd: &str) -> Result<Vec<SessionMeta>, SessionError> {
        self.list_filtered(Some(cwd))
    }

    /// 列表查询实现（`cwd = None` ⇒ 不过滤）。
    fn list_filtered(&self, cwd: Option<&str>) -> Result<Vec<SessionMeta>, SessionError> {
        let conn = self.lock()?;
        let sql = "SELECT id, title, status, created_at_ms, updated_at_ms, message_count, cwd, model_provider, model_name
                   FROM sessions";
        let order = " ORDER BY updated_at_ms DESC, created_at_ms DESC";
        let mut out = Vec::new();
        match cwd {
            Some(c) => {
                let mut stmt = conn
                    .prepare(&format!("{sql} WHERE cwd = ?1{order}"))
                    .map_err(|e| {
                        SessionError::db(
                            SessionIoOp::Store(&crate::i18n::Key::SesOpQueryWsSessions),
                            e,
                        )
                    })?;
                let rows = stmt.query_map(params![c], meta_from_row).map_err(|e| {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpEnumWsRows), e)
                })?;
                for row in rows {
                    out.push(meta_from_parts(row.map_err(|e| {
                        SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpReadWsRow), e)
                    })?)?);
                }
            }
            None => {
                let mut stmt = conn.prepare(&format!("{sql}{order}")).map_err(|e| {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpQuerySessions), e)
                })?;
                let rows = stmt.query_map([], meta_from_row).map_err(|e| {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpEnumRows), e)
                })?;
                for row in rows {
                    out.push(meta_from_parts(row.map_err(|e| {
                        SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpReadRow), e)
                    })?)?);
                }
            }
        }
        Ok(out)
    }

    /// 最近活跃的会话（`-c` 无参恢复用；仅 active）。
    pub fn latest(&self) -> Result<Option<SessionMeta>, SessionError> {
        Ok(self
            .list()?
            .into_iter()
            .find(|m| m.status == SessionStatus::Active))
    }

    /// **本工作区**最近活跃的会话（`-c/--continue` 语义 = pi「当前目录」；#149 P1）。
    pub fn latest_in(&self, cwd: &str) -> Result<Option<SessionMeta>, SessionError> {
        Ok(self
            .list_in(cwd)?
            .into_iter()
            .find(|m| m.status == SessionStatus::Active))
    }

    /// 读取会话（元数据 + 回放消息 + Run 列表，含 `interrupted`——E5 可见性）。
    ///
    /// `resume` 与 [`Self::get`] 同体：恢复**绝不**续跑 Run，只如实返回状态。
    pub fn get(&self, session_id: &str) -> Result<SessionView, SessionError> {
        let meta = self.meta_of(session_id)?;
        let runs = self.runs_of(session_id)?;
        // **#209 S1**：读也过同一把路径锁——回放中的撕裂尾修复会截断并发写者的半行。
        let messages = with_journal(&self.journal_path(session_id), |j| Ok(j.messages().clone()))?;
        Ok(SessionView {
            meta,
            messages,
            runs,
        })
    }

    /// `resume` 语义别名（`-c` 恢复；Run 不自动续跑）。
    pub fn resume(&self, session_id: &str) -> Result<SessionView, SessionError> {
        self.get(session_id)
    }

    /// 追加用户/助手消息（增量落盘 + 计数与 `updated_at` 前移）。
    pub fn append_message(
        &self,
        session_id: &str,
        role: Role,
        text: &str,
    ) -> Result<MessageRecord, SessionError> {
        self.append_message_with_blocks(session_id, role, text, Vec::new())
    }

    /// **#165**（ADR-032 确认-1 B）：追加带 provenance 标记的消息
    ///（`is_tool_output=false` ⇒ 与 [`SessionStore::append_message`] 落盘字节一致）。
    pub fn append_message_provenance(
        &self,
        session_id: &str,
        role: Role,
        text: &str,
        is_tool_output: bool,
    ) -> Result<MessageRecord, SessionError> {
        // **#209 S1**：journal 写统一过路径级写锁（W2/W3 与父 Run sink 并发面）。
        let record = with_journal(&self.journal_path(session_id), |j| {
            j.append_message_provenance(role, text, is_tool_output)
        })?;
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET message_count = message_count + 1, updated_at_ms = ?2
                 WHERE id = ?1",
                rusqlite::params![session_id, record.ts_ms],
            )
            .map_err(|e| {
                SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpUpdateMsgCount),
                    e,
                )
            })?;
        }
        Ok(record)
    }

    /// 追加一条**含保序内容块**的消息（#125 MM-1 落盘入口）。
    ///
    /// `blocks` 为空 ⇒ 与 [`SessionStore::append_message`] **完全等价**（纯文本行字节不变）。
    pub fn append_message_with_blocks(
        &self,
        session_id: &str,
        role: Role,
        text: &str,
        blocks: Vec<MessageBlock>,
    ) -> Result<MessageRecord, SessionError> {
        // **#209 S1**：journal 写统一过路径级写锁（W2/W3 与父 Run sink 并发面）。
        let record = with_journal(&self.journal_path(session_id), |j| {
            j.append_message_with_blocks(role, text, blocks)
        })?;
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET message_count = message_count + 1, updated_at_ms = ?2
                 WHERE id = ?1",
                params![session_id, record.ts_ms],
            )
            .map_err(|e| {
                SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpUpdateMsgCount),
                    e,
                )
            })?;
        }
        Ok(record)
    }

    /// 追加一条模型层消息（#125 MM-1）：图像块 → 引用形态（路径 + sha256 / 内联 base64）。
    ///
    /// ★ 纯文本消息**不落** `blocks` 键 ⇒ 行字节与 M1a 一致。
    pub fn append_chat_message(
        &self,
        session_id: &str,
        msg: &ChatMessage,
    ) -> Result<MessageRecord, SessionError> {
        let mut blocks = Vec::new();
        if msg.has_images() {
            for b in &msg.blocks {
                match b {
                    ContentBlock::Text { text } => {
                        blocks.push(MessageBlock::Text { text: text.clone() });
                    }
                    ContentBlock::Image(img) => {
                        blocks.push(MessageBlock::Image(self.image_to_ref(img)?));
                    }
                }
            }
        }
        self.append_message_with_blocks(session_id, msg.role, &msg.text(), blocks)
    }

    /// [`ImageBlock`] → [`ImageRef`]：有来源路径走**引用 + sha256**，否则内联 base64。
    ///
    /// 失败即 fail-loud（路径不可读 / 内存字节与磁盘不一致）——**不静默产物**。
    fn image_to_ref(&self, img: &ImageBlock) -> Result<ImageRef, SessionError> {
        let (path, data_b64, sha256) = match &img.path {
            Some(p) => {
                let path = std::path::Path::new(p.as_str());
                let canon =
                    std::fs::canonicalize(path).map_err(|e| SessionError::ImageRefUnavailable {
                        path: path.to_path_buf(),
                        detail: crate::i18n::Key::SesStRefUnreadable
                            .render(crate::i18n::Lang::Zh, &[&e.to_string()]),
                    })?;
                let bytes =
                    std::fs::read(&canon).map_err(|e| SessionError::ImageRefUnavailable {
                        path: canon.clone(),
                        detail: crate::i18n::Key::SesStRefReadFailed
                            .render(crate::i18n::Lang::Zh, &[&e.to_string()]),
                    })?;
                let disk = sha256_hex(&bytes);
                if !img.data.is_empty() {
                    let mem = sha256_hex(&img.data);
                    if mem != disk {
                        return Err(SessionError::ImageRefUnavailable {
                            path: canon,
                            detail: crate::i18n::Key::SesStBytesDiverged
                                .render(crate::i18n::Lang::Zh, &[&mem, &disk]),
                        });
                    }
                }
                (Some(canon.to_string_lossy().into_owned()), None, Some(disk))
            }
            None => (
                None,
                Some(base64_encode(&img.data)),
                Some(sha256_hex(&img.data)),
            ),
        };
        Ok(ImageRef {
            mime: img.mime.clone(),
            path,
            data_b64,
            sha256,
            width: img.width,
            height: img.height,
        })
    }

    /// [`ImageRef`] → [`ImageBlock`]：校验 sha256，缺失/不符 ⇒ fail-loud。
    fn image_from_ref(&self, r: &ImageRef) -> Result<ImageBlock, SessionError> {
        let bad = |path: &str, detail: String| SessionError::ImageRefUnavailable {
            path: PathBuf::from(path),
            detail,
        };
        let bytes = match (&r.path, &r.data_b64) {
            (Some(_), Some(_)) => {
                return Err(bad(
                    r.path.as_deref().unwrap_or("<none>"),
                    crate::i18n::Key::SesStPathDataExclusive
                        .get(crate::i18n::Lang::Zh)
                        .into(),
                ));
            }
            (Some(p), None) => std::fs::read(p).map_err(|e| {
                bad(
                    p,
                    crate::i18n::Key::SesStRefLost.render(crate::i18n::Lang::Zh, &[&e.to_string()]),
                )
            })?,
            (None, Some(b64)) => base64_decode(b64).map_err(|e| {
                bad(
                    "<inline>",
                    crate::i18n::Key::SesStB64Decode
                        .render(crate::i18n::Lang::Zh, &[&e.to_string()]),
                )
            })?,
            (None, None) => {
                return Err(bad(
                    "<none>",
                    crate::i18n::Key::SesStNoRef
                        .get(crate::i18n::Lang::Zh)
                        .into(),
                ));
            }
        };
        if let Some(want) = &r.sha256 {
            let got = sha256_hex(&bytes);
            if &got != want {
                let where_ = r.path.as_deref().unwrap_or("<inline>");
                return Err(bad(
                    where_,
                    crate::i18n::Key::SesStShaMismatch.render(crate::i18n::Lang::Zh, &[want, &got]),
                ));
            }
        }
        let mut img = ImageBlock::new(r.mime.clone(), bytes);
        img.width = r.width;
        img.height = r.height;
        img.sha256 = r.sha256.clone();
        img.path = r.path.clone();
        Ok(img)
    }

    /// 追加事件（不进消息计数；`updated_at` 前移）。
    pub fn append_event(
        &self,
        session_id: &str,
        kind: &str,
        payload: serde_json::Value,
    ) -> Result<EventRecord, SessionError> {
        // **#209 S1**：journal 写统一过路径级写锁（W2/W3 与父 Run sink 并发面）。
        let record = with_journal(&self.journal_path(session_id), |j| {
            j.append_event(kind, payload)
        })?;
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET updated_at_ms = ?2 WHERE id = ?1",
                params![session_id, record.ts_ms],
            )
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpUpdateTime), e)
            })?;
        }
        Ok(record)
    }

    // ── Run ─────────────────────────────────────────────────────────────────

    /// 发起 Run（入账为 `queued`；排队语义由 runtime `RunGate` 承担，这里只记账）。
    pub fn start_run(&self, session_id: &str) -> Result<RunRecord, SessionError> {
        // 预检存在性（比 FK 报错更可操作）。
        self.meta_of(session_id)?;
        let id = uuid::Uuid::new_v4().to_string();
        let now = now_ms();
        {
            let conn = self.lock()?;
            conn.execute(
                "INSERT INTO runs(id, session_id, state, created_at_ms, updated_at_ms)
                 VALUES (?1, ?2, 'queued', ?3, ?3)",
                params![id, session_id, now],
            )
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpInsertRun), e)
            })?;
        }
        self.journal_run_state(session_id, &id, RunState::Queued)?;
        Ok(RunRecord {
            id,
            session_id: session_id.to_string(),
            state: RunState::Queued,
            created_at_ms: now,
            updated_at_ms: now,
        })
    }

    /// 变更 Run 状态（DB 为当前态真相 + journal 记历史；两处都写 = E7 增量落盘）。
    pub fn mark_run(&self, run_id: &str, state: RunState) -> Result<RunRecord, SessionError> {
        let existing = self.run_of(run_id)?;
        let now = now_ms();
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE runs SET state = ?2, updated_at_ms = ?3 WHERE id = ?1",
                params![run_id, state.as_str(), now],
            )
            .map_err(|e| {
                SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpUpdateRunState),
                    e,
                )
            })?;
        }
        self.journal_run_state(&existing.session_id, run_id, state)?;
        Ok(RunRecord {
            state,
            updated_at_ms: now,
            ..existing
        })
    }

    /// **E5 崩溃恢复**：`queued|running ⇒ interrupted`（Run 不自动续跑）+ journal 回写。
    ///
    /// 幂等：无未完成 Run 时返回空表。open 时自动调用一次。
    pub fn recover_unfinished(&self) -> Result<Vec<RunRecord>, SessionError> {
        let unfinished: Vec<RunRecord> = {
            let conn = self.lock()?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, session_id, state, created_at_ms, updated_at_ms
                          FROM runs WHERE state IN ('queued', 'running') ORDER BY created_at_ms",
                )
                .map_err(|e| {
                    SessionError::db(
                        SessionIoOp::Store(&crate::i18n::Key::SesOpQueryUnfinished),
                        e,
                    )
                })?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                })
                .map_err(|e| {
                    SessionError::db(
                        SessionIoOp::Store(&crate::i18n::Key::SesOpEnumUnfinished),
                        e,
                    )
                })?;
            let mut out = Vec::new();
            for row in rows {
                let (id, session_id, state, created_at_ms, updated_at_ms) = row.map_err(|e| {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpReadRun), e)
                })?;
                let state = RunState::parse(&state).map_err(|detail| SessionError::CorruptRow {
                    table: "runs",
                    id: id.clone(),
                    detail,
                })?;
                out.push(RunRecord {
                    id,
                    session_id,
                    state,
                    created_at_ms,
                    updated_at_ms,
                });
            }
            out
        };
        let mut recovered = Vec::new();
        for run in unfinished {
            recovered.push(self.mark_run(&run.id, RunState::Interrupted)?);
        }
        Ok(recovered)
    }

    // ── E7 强制落盘 ────────────────────────────────────────────────────────

    /// `draining` 前调用：fsync 全部会话文件 + WAL checkpoint（TRUNCATE）。
    pub fn flush_for_drain(&self) -> Result<(), SessionError> {
        {
            let conn = self.lock()?;
            let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                r.get::<_, i64>(0)
            });
        }
        let entries = std::fs::read_dir(&self.sessions_dir).map_err(|e| {
            SessionError::io(
                SessionIoOp::Store(&crate::i18n::Key::SesOpEnumDir),
                &self.sessions_dir,
                e,
            )
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                SessionError::io(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpReadDirEntry),
                    &self.sessions_dir,
                    e,
                )
            })?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                let f = std::fs::OpenOptions::new()
                    .append(true)
                    .open(&path)
                    .map_err(|e| {
                        SessionError::io(
                            SessionIoOp::Store(&crate::i18n::Key::SesOpOpenForFsync),
                            &path,
                            e,
                        )
                    })?;
                f.sync_all().map_err(|e| {
                    SessionError::io(
                        SessionIoOp::Store(&crate::i18n::Key::SesOpFsyncFile),
                        &path,
                        e,
                    )
                })?;
            }
        }
        Ok(())
    }

    // ── 内部 ────────────────────────────────────────────────────────────────

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, SessionError> {
        self.conn.lock().map_err(|_| SessionError::Db {
            op: SessionIoOp::Store(&crate::i18n::Key::SesOpConnLock),
            source: rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(1),
                Some(
                    crate::i18n::Key::SesStLockPoisoned
                        .get(crate::i18n::Lang::Zh)
                        .into(),
                ),
            ),
        })
    }

    /// 会话消息 → ChatMessage（#106-T2 会话连续性：续跑历史来源）。
    pub fn load_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>, SessionError> {
        with_journal(&self.journal_path(session_id), |j| {
            j.messages()
                .iter()
                .map(|m| self.record_to_message(m))
                .collect()
        })
    }

    /// **ADR-032**：装配后的历史（压缩标记已应用）——**消费/读取路径**。
    ///
    /// 若存在 `Compact` 标记（只认末个）：
    /// - 摘要以 `Role::User` + 框界前缀插入最前；
    /// - **前缀合并规则**：若保留段首条为 `Role::User`，摘要文本前缀合并进该条
    ///   （`[conversation summary]\n{summary}\n──\n{原文}`），不新增独立消息——避免连续 User
    ///   在严格交替 provider 上被拒（ADR-032 D6/M2）。
    /// - 保留段首条为 `Role::Assistant`/`Role::System` ⇒ 摘要作为独立 User 消息插在最前。
    ///
    /// 无标记 ⇒ 与 [`Self::load_messages`] 完全一致（零行为变化）。
    pub fn load_assembled_history(
        &self,
        session_id: &str,
    ) -> Result<Vec<ChatMessage>, SessionError> {
        // **#209 S1**：读同锁（撕裂尾修复面）。
        with_journal(&self.journal_path(session_id), |j| {
            let messages = j.messages();
            let Some((cut_seq, kept_from_seq, summary)) = j.last_compact() else {
                // 无压缩标记 ⇒ 原样返回（与 load_messages 一致）。
                return messages.iter().map(|m| self.record_to_message(m)).collect();
            };
            let kept: Vec<&MessageRecord> =
                messages.iter().filter(|m| m.seq >= kept_from_seq).collect();
            // #173：标记与压缩 prompt 的识别标记**同源**（单一真源，防两处漂移）。
            let marker = crate::agent::compact::SUMMARY_MARKER;
            let summary_prefix = format!("{marker}\n{summary}\n──\n");
            let mut out = Vec::with_capacity(kept.len() + 1);
            match kept.first().map(|m| m.role) {
                Some(Role::User) => {
                    // 前缀合并：摘要文本拼进首条 User（不新增独立消息）。
                    for (i, m) in kept.iter().enumerate() {
                        if i == 0 {
                            let mut merged = self.record_to_message(m)?;
                            merged.blocks.insert(
                                0,
                                ContentBlock::Text {
                                    text: summary_prefix.clone(),
                                },
                            );
                            out.push(merged);
                        } else {
                            out.push(self.record_to_message(m)?);
                        }
                    }
                }
                _ => {
                    // 首条非 User（或空）⇒ 摘要作为独立 User 消息插在最前。
                    out.push(ChatMessage::new(Role::User, format!("{marker}\n{summary}")));
                    for m in kept {
                        out.push(self.record_to_message(m)?);
                    }
                }
            }
            let _ = cut_seq; // cut_seq = kept_from_seq（当前恒等）；保留供未来口径扩展。
            Ok(out)
        })
    }

    /// **ADR-032**：带 seq 的原始 Message 行——**压缩/写入路径**。
    ///
    /// 压缩逻辑需 seq 确定切割点（`cut_seq`），故不经 [`Self::load_assembled_history`]（后者返回 `Vec<ChatMessage>` 无 seq）。
    pub fn load_raw_messages_with_seq(
        &self,
        session_id: &str,
    ) -> Result<Vec<MessageRecord>, SessionError> {
        with_journal(&self.journal_path(session_id), |j| Ok(j.messages().clone()))
    }

    /// **ADR-032**：追加压缩标记（透传到 journal；随后 sync 耐崩溃）。
    pub fn append_compact(
        &self,
        session_id: &str,
        cut_seq: u64,
        kept_from_seq: u64,
        summary: &str,
        est_tokens_before: u64,
        est_tokens_after: u64,
        compact_cost_tokens: u64,
    ) -> Result<u64, SessionError> {
        // **#209 S1**：journal 写统一过路径级写锁（W4：与 W2/W3 理论并发）。
        with_journal(&self.journal_path(session_id), |j| {
            j.append_compact(
                cut_seq,
                kept_from_seq,
                summary,
                est_tokens_before,
                est_tokens_after,
                compact_cost_tokens,
            )
        })
    }

    /// **ADR-032**：最后一个 `Compact` 标记的元信息（供触发判定与 `/context` 显示）。
    #[must_use]
    pub fn last_compact_info(&self, session_id: &str) -> Result<Option<CompactInfo>, SessionError> {
        // **#209 S1**：读同锁（撕裂尾修复面）。
        Ok(with_journal(&self.journal_path(session_id), |j| {
            Ok(j.last_compact()
                .map(|(cut_seq, kept_from_seq, summary)| CompactInfo {
                    cut_seq,
                    kept_from_seq,
                    summary: summary.to_string(),
                }))
        })?)
    }

    /// **ADR-043**：追加模式切换标记（#209 S1：与全部 journal 写路径同锁）。
    ///
    /// TUI `/plan` 的持久化入口——此前（tui_session.rs:8359）直开 journal 且路径
    /// 布局错误（`<dir>/<sid>/journal.jsonl`，store 真实布局 = `<dir>/<id>.jsonl`），
    /// 写必然失败；本 API 收敛布局真源并纳入锁面。
    pub fn append_mode_persisted(
        &self,
        session_id: &str,
        mode: super::model::SessionMode,
    ) -> Result<u64, SessionError> {
        with_journal(&self.journal_path(session_id), |j| j.append_mode(mode))
    }

    /// [`MessageRecord`] → [`ChatMessage`]：含图时**还原保序块**并校验 sha256。
    ///
    /// 旧文件无 `blocks` ⇒ 由 `text` 降级还原（读取路径只增不改）。
    /// [`MessageRecord`] → [`ChatMessage`]（回放路径；#165 provenance 标记置位）。
    ///
    /// **#auto-compact-fix（2026-11）**：`pub` 化——Run 内自动压缩 seam 的重建面与
    /// [`Self::load_assembled_history`] **同源**（避免两处各写一份转换逻辑而漂移；
    /// 含图消息走同一 sha256 校验路径）。
    pub fn record_to_message(&self, m: &MessageRecord) -> Result<ChatMessage, SessionError> {
        // **#165**：回放路径置位 provenance 标记（旧行 serde default=false ⇒ 零变化）。
        if m.blocks.is_empty() {
            let mut msg = ChatMessage::new(m.role, m.text.clone());
            msg.is_tool_output = m.is_tool_output;
            return Ok(msg);
        }
        let mut blocks = Vec::with_capacity(m.blocks.len());
        for b in &m.blocks {
            match b {
                MessageBlock::Text { text } => {
                    blocks.push(ContentBlock::Text { text: text.clone() });
                }
                MessageBlock::Image(r) => {
                    blocks.push(ContentBlock::Image(self.image_from_ref(r)?));
                }
            }
        }
        let mut msg = ChatMessage::from_blocks(m.role, blocks);
        msg.is_tool_output = m.is_tool_output;
        Ok(msg)
    }

    /// 前缀复制（#106-T2 /fork /clone）：`upto`=journal **seq 上限（含）**；None=全量
    ///（/clone 特例）。新会话 title = 源 title +「（fork）」；seq 重编号（顺序不变）。
    pub fn fork_session(
        &self,
        session_id: &str,
        upto: Option<u64>,
    ) -> Result<SessionMeta, SessionError> {
        let src_meta = self.meta_of(session_id)?;
        let new_title = format!("{}（fork）", src_meta.title);
        let dest_meta = self.create_session(&new_title)?;
        // **#209 S1**：fork 复制 = 源读 + 目标写两个 journal 文件 ⇒ 源过读语义（持锁开），
        // 目标写与其它写面同锁（新会话路径独占，锁不致冲突，仍统一入口）。
        let msg_count = with_journal(self.journal_path(session_id).as_path(), |src| {
            let mut dest = SessionJournal::open(self.journal_path(&dest_meta.id))?;
            copy_journal_lines(src, &mut dest, upto)
        })?;
        // DB 计数同步（create_session 落 0；复制后以实数为准）。
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET message_count=?2, updated_at_ms=?3 WHERE id=?1",
                params![dest_meta.id, msg_count as i64, now_ms()],
            )
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpSyncFork), e)
            })?;
        }
        Ok(dest_meta)
    }

    /// 重命名（#106-T2 /name）：title 持久化 + updated_at 前移；未知 id ⇒ NotFound。
    pub fn rename_session(&self, session_id: &str, title: &str) -> Result<(), SessionError> {
        let conn = self.lock()?;
        let n = conn
            .execute(
                "UPDATE sessions SET title=?2, updated_at_ms=?3 WHERE id=?1",
                params![session_id, title, now_ms()],
            )
            .map_err(|e| SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpRename), e))?;
        if n == 0 {
            return Err(SessionError::NotFound {
                entity: SessionEntity::Session,
                id: session_id.into(),
            });
        }
        Ok(())
    }

    /// **#233**：物理删除会话（**不可逆**）+ tombstone 留痕。
    ///
    /// 裁定（`docs/tasks/plan-232-remaining-decisions.md` 推荐组合 + Issue #233 Q1–Q5）：
    /// - **Q1=C**：物理删 + 写一份 tombstone 行（`session_tombstones`，**不含会话内容**）；
    /// - **Q2=A**：**不可恢复**（内容已删；留痕只记账不承担恢复语义）；
    /// - **Q4=A**：`session_bindings` 的归属行**一起删**（否则该 id 永远 `AlreadyBound`）；
    /// - **Q5=A**：有 run 正在执行 ⇒ **先拒**（见 [`SessionError::DeleteWhileRunning`]）——
    ///   「先停 run 再删」比「连带取消」保守：连带取消会杀掉正在产生副作用的执行体。
    ///
    /// 顺序（失败语义写清）：
    /// 1. **事务内** `DELETE FROM sessions WHERE id=?`（`runs` 经 FK `ON DELETE CASCADE` 级联）
    ///    + `DELETE FROM session_bindings WHERE session_id=?` + `INSERT INTO session_tombstones`；
    /// 2. **事务提交后**删 `<sessions_dir>/<id>.jsonl`（不存在不算错）。
    ///
    /// ⚠️ `jsonl` 删不掉（权限 / 被占用）⇒ **不回滚 DB 行**，但返回可诊断错误
    /// （`SessionError::Io { op: SesOpDeleteJournal, .. }`）——不留「DB 说删了、文件还在」的静默假象。
    ///
    /// # Errors
    /// - [`SessionError::NotFound`]：`session_id` 不存在（fail-closed，不静默成功）；
    /// - [`SessionError::DeleteWhileRunning`]：该会话有 `queued` / `running` 的 run；
    /// - DB / IO 失败。
    pub fn delete_session(
        &self,
        session_id: &str,
        deleted_by: &str,
        workspace: Option<&Path>,
    ) -> Result<SessionMeta, SessionError> {
        let meta = self.meta_of(session_id)?;
        // Q5=A：有活动 run ⇒ 先拒（不连带取消——「先停再删」由调用面决策）。
        let active_runs: i64 = {
            let conn = self.lock()?;
            conn.query_row(
                "SELECT COUNT(*) FROM runs WHERE session_id = ?1 AND state IN ('queued', 'running')",
                params![session_id],
                |r| r.get(0),
            )
            .map_err(|e| {
                SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpQuerySessionRuns),
                    e,
                )
            })?
        };
        if active_runs > 0 {
            return Err(SessionError::DeleteWhileRunning {
                session_id: session_id.to_string(),
                active: active_runs,
            });
        }
        let now = now_ms();
        {
            let conn = self.lock()?;
            conn.execute_batch("BEGIN IMMEDIATE;")
                .map_err(|e| SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpDeleteSession), e))?;
            let outcome = (|| -> Result<(), SessionError> {
                conn.execute(
                    "DELETE FROM sessions WHERE id=?1",
                    params![session_id],
                )
                .map_err(|e| {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpDeleteSession), e)
                })?;
                conn.execute(
                    "DELETE FROM session_bindings WHERE session_id=?1",
                    params![session_id],
                )
                .map_err(|e| {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpDeleteBinding), e)
                })?;
                conn.execute(
                    "INSERT OR REPLACE INTO session_tombstones
                       (session_id, title, message_count, cwd, deleted_at_ms, deleted_by)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        session_id,
                        meta.title,
                        i64::try_from(meta.message_count).unwrap_or(i64::MAX),
                        meta.cwd,
                        now,
                        deleted_by,
                    ],
                )
                .map_err(|e| {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpInsertTombstone), e)
                })?;
                Ok(())
            })();
            match outcome {
                Ok(()) => conn.execute_batch("COMMIT;").map_err(|e| {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpDeleteSession), e)
                })?,
                Err(e) => {
                    let _ = conn.execute_batch("ROLLBACK;");
                    return Err(e);
                }
            }
        }
        // 事务提交后删 journal（不存在不算错——如从未落盘的会话）。
        let journal = self.journal_path(session_id);
        if journal.exists() {
            let _guard = journal_write_lock(&journal)?;
            std::fs::remove_file(&journal).map_err(|e| {
                SessionError::io(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpDeleteJournal),
                    &journal,
                    e,
                )
            })?;
        }
        let _ = workspace; // 预留：将来若需 workspace 相对路径审计，就地取用（不改签名）
        Ok(meta)
    }

    /// **#233**：读 tombstone 留痕（按 `deleted_at_ms` 降序；审计/测试可读）。
    ///
    /// # Errors
    /// DB 失败。
    pub fn list_tombstones(&self) -> Result<Vec<TombstoneRecord>, SessionError> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT session_id, title, message_count, cwd, deleted_at_ms, deleted_by
                   FROM session_tombstones ORDER BY deleted_at_ms DESC, session_id",
            )
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpQueryTombstone), e)
            })?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TombstoneRecord {
                    session_id: r.get::<_, String>(0)?,
                    title: r.get::<_, String>(1)?,
                    message_count: r.get::<_, i64>(2)?,
                    cwd: r.get::<_, Option<String>>(3)?,
                    deleted_at_ms: r.get::<_, i64>(4)?,
                    deleted_by: r.get::<_, String>(5)?,
                })
            })
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpQueryTombstone), e)
            })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpQueryTombstone), e)
            })?);
        }
        Ok(out)
    }

    /// **会话模型隔离**：写会话自选模型（`/model` 与 `model.switch` RPC 的落点）。
    ///
    /// `provider = None` ⇒ 写入当前生效 provider 快照（调用面已复验，`models.select`
    /// 同域）；`model = None` ⇒ 清除自选（回到跟随全局 config 的旧语义）。
    /// 只动本会话的行——**不触碰**全局 config.json（其他会话不受影响）。
    /// 未知 id ⇒ NotFound（fail-closed，与 [`SessionStore::rename_session`] 同口径）。
    ///
    /// # Errors
    /// DB 失败 / 会话不存在。
    pub fn set_model_override(
        &self,
        session_id: &str,
        provider: Option<&str>,
        model: Option<&str>,
    ) -> Result<(), SessionError> {
        let conn = self.lock()?;
        let n = conn
            .execute(
                "UPDATE sessions SET model_provider=?2, model_name=?3, updated_at_ms=?4 WHERE id=?1",
                params![session_id, provider, model, now_ms()],
            )
            .map_err(|e| SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpSetModel), e))?;
        if n == 0 {
            return Err(SessionError::NotFound {
                entity: SessionEntity::Session,
                id: session_id.into(),
            });
        }
        Ok(())
    }

    /// 外部 journal 导入为**新会话**（#106-T3 /import）：文件级校验（SessionJournal::open
    /// 解析失败/撕裂中段 ⇒ fail-closed）+ 全量行复制（seq 重编号）；title 沿用源内
    /// 消息不可得 ⇒ 调用方给 title（缺省「导入会话」）。行序/种类保持（开放 kind 不白名单——
    /// journal 行种类由解析器把关，与 resume 重放的 F-7 白名单分层）。
    pub fn import_journal(&self, path: &Path, title: &str) -> Result<SessionMeta, SessionError> {
        let dest_meta = self.create_session(title)?;
        // **#209 S1**：import 复制同 fork——源（外部路径）读 + 目标写统一过锁入口。
        let msg_count = with_journal(path, |src| {
            let mut dest = SessionJournal::open(self.journal_path(&dest_meta.id))?;
            copy_journal_lines(src, &mut dest, None)
        })?;
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET message_count=?2, updated_at_ms=?3 WHERE id=?1",
                params![dest_meta.id, msg_count as i64, now_ms()],
            )
            .map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpSyncImport), e)
            })?;
        }
        Ok(dest_meta)
    }

    /// 会话元数据**点查**（SQLite 主键索引，µs 级）——不回放 journal、不取 Run 列表。
    ///
    /// 供只关心 meta 字段的调用方（如 TUI 每帧的模型显示）使用：[`Self::get`] 会
    /// 打开并**全量反序列化**整个 JSONL（大会话 = 每帧数百 MB 解析，CPU 灾难），
    /// 点查场景必须走本 API（与 git 分支探测同款的轻读纪律）。
    pub fn meta(&self, session_id: &str) -> Result<SessionMeta, SessionError> {
        self.meta_of(session_id)
    }

    fn meta_of(&self, session_id: &str) -> Result<SessionMeta, SessionError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, title, status, created_at_ms, updated_at_ms, message_count, cwd, model_provider, model_name
                 FROM sessions WHERE id = ?1",
                params![session_id],
                meta_from_row,
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => SessionError::NotFound {
                    entity: SessionEntity::Session,
                    id: session_id.to_string(),
                },
                other => SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpQuerySession),
                    other,
                ),
            })?;
        meta_from_parts(row)
    }

    fn runs_of(&self, session_id: &str) -> Result<Vec<RunRecord>, SessionError> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, state, created_at_ms, updated_at_ms
                      FROM runs WHERE session_id = ?1 ORDER BY created_at_ms, id",
            )
            .map_err(|e| {
                SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpQuerySessionRuns),
                    e,
                )
            })?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })
            .map_err(|e| {
                SessionError::db(
                    SessionIoOp::Store(&crate::i18n::Key::SesOpEnumSessionRuns),
                    e,
                )
            })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, session_id, state, created_at_ms, updated_at_ms) = row.map_err(|e| {
                SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpReadRun), e)
            })?;
            let state = RunState::parse(&state).map_err(|detail| SessionError::CorruptRow {
                table: "runs",
                id: id.clone(),
                detail,
            })?;
            out.push(RunRecord {
                id,
                session_id,
                state,
                created_at_ms,
                updated_at_ms,
            });
        }
        Ok(out)
    }

    fn run_of(&self, run_id: &str) -> Result<RunRecord, SessionError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, session_id, state, created_at_ms, updated_at_ms
                 FROM runs WHERE id = ?1",
                params![run_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => SessionError::NotFound {
                    entity: SessionEntity::Run,
                    id: run_id.to_string(),
                },
                other => {
                    SessionError::db(SessionIoOp::Store(&crate::i18n::Key::SesOpQueryRun), other)
                }
            })?;
        let (id, session_id, state, created_at_ms, updated_at_ms) = row;
        let state = RunState::parse(&state).map_err(|detail| SessionError::CorruptRow {
            table: "runs",
            id: id.clone(),
            detail,
        })?;
        Ok(RunRecord {
            id,
            session_id,
            state,
            created_at_ms,
            updated_at_ms,
        })
    }

    /// journal 里补一条 Run 状态历史（DB 写成功的伴随动作）。
    fn journal_run_state(
        &self,
        session_id: &str,
        run_id: &str,
        state: RunState,
    ) -> Result<(), SessionError> {
        // **#209 S1**：journal 写统一过路径级写锁（W4）。
        with_journal(&self.journal_path(session_id), |j| {
            j.append_run_state(run_id, state)
        })?;
        Ok(())
    }
}

/// WAL 生效断言（静默降级 = 假持久化；独立成函数以便测试注入非法模式串）。
fn ensure_wal_mode(mode: &str, db_path: &Path) -> Result<(), SessionError> {
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(SessionError::Io {
            op: SessionIoOp::Raw(
                crate::i18n::Key::SesStWalNotActive.render(crate::i18n::Lang::Zh, &[mode]),
            ),
            path: db_path.to_path_buf(),
            source: std::io::Error::other("journal_mode is not wal"),
        });
    }
    Ok(())
}

/// journal 行复制（#106-T2/T3）：fork 与 import 共用——顺序保持、seq 重编号；
/// `upto`=seq 上限（含）裁剪；Header 不复制（dest 有自己的头）。返回复制消息数。
fn copy_journal_lines(
    src: &SessionJournal,
    dest: &mut SessionJournal,
    upto: Option<u64>,
) -> Result<usize, SessionError> {
    let mut msg_count = 0usize;
    for line in src.lines() {
        match line {
            JournalLine::Message {
                role, text, blocks, ..
            } => {
                dest.append_message_with_blocks(*role, text, blocks.clone())?;
                msg_count += 1;
            }
            JournalLine::Event { kind, payload, .. } => {
                dest.append_event(kind, payload.clone())?;
            }
            JournalLine::RunState { run_id, state, .. } => {
                dest.append_run_state(run_id, *state)?;
            }
            // ADR-032：Compact 标记原样复制（fork/import 保持压缩状态一致）。
            JournalLine::Compact {
                cut_seq,
                kept_from_seq,
                summary,
                est_tokens_before,
                est_tokens_after,
                compact_cost_tokens,
                ..
            } => {
                dest.append_compact(
                    *cut_seq,
                    *kept_from_seq,
                    summary,
                    *est_tokens_before,
                    *est_tokens_after,
                    *compact_cost_tokens,
                )?;
            }
            // ADR-043：Mode 标记原样复制（fork/import 保持模式状态一致）。
            JournalLine::Mode { mode, .. } => {
                dest.append_mode(*mode)?;
            }
            JournalLine::Header { .. } => {}
        }
        // seq 上限裁剪：当前行 seq ≥ upto ⇒ 停（lines 顺序即 seq 序）。
        let seq = match line {
            JournalLine::Message { seq, .. }
            | JournalLine::Event { seq, .. }
            | JournalLine::RunState { seq, .. }
            | JournalLine::Compact { seq, .. }
            | JournalLine::Mode { seq, .. } => Some(*seq),
            JournalLine::Header { .. } => None,
        };
        if let (Some(cap), Some(sq)) = (upto, seq)
            && sq >= cap
        {
            break;
        }
    }
    Ok(msg_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 并发建库不得因 `table meta already exists` 失败（既有缺陷回归锁）。
    ///
    /// 2026-12-20 在 worktree 并行门禁下实测触发：`ensure_schema` 原来先 `SELECT COUNT(*)`
    /// 再看 `meta` 是否存在，然后无条件 `CREATE TABLE meta`——两个进程同时首开同一个
    /// 全新 `sessions/` 目录时，后到的那个拿到 `table meta already exists`。
    /// 修法是把该事务里的建表/索引/版本行全部改成幂等（`IF NOT EXISTS` /
    /// `INSERT OR IGNORE`）。本测试用两个线程同时首开同一目录来钉住它。
    ///
    /// 注意：这条**不是**恒真——把事务里任一处 `IF NOT EXISTS` 去掉，两个线程几乎总会
    /// 有一个失败（本机实测复现率极高）。
    #[test]
    fn concurrent_first_open_of_the_same_new_dir_does_not_race() {
        use std::sync::{Arc, Barrier};

        // 多轮以放大竞态窗口（每轮用新目录，互不干扰）。
        for round in 0..8 {
            let dir = tempfile::tempdir().expect("tmpdir");
            let sessions = Arc::new(dir.path().join(format!("sessions-{round}")));
            let barrier = Arc::new(Barrier::new(2));
            let mut handles = Vec::new();
            for _ in 0..2 {
                let sessions = Arc::clone(&sessions);
                let barrier = Arc::clone(&barrier);
                handles.push(std::thread::spawn(move || {
                    barrier.wait();
                    SessionStore::open(sessions.as_ref(), None).map(|_| ())
                }));
            }
            for h in handles {
                let res = h.join().expect("线程不应 panic");
                assert!(
                    res.is_ok(),
                    "并发首开同一新目录不得失败（round {round}）：{res:?}"
                );
            }
        }
    }

    use crate::session::model::run_state_names;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    /// #106-T2：load_messages 往返（store 级 append → ChatMessage 续跑历史）。
    #[test]
    fn load_messages_roundtrip() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("历史往返").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "第一问")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "第一答")
            .expect("写");
        let hist = store.load_messages(&meta.id).expect("读历史");
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].role, Role::User);
        assert_eq!(hist[0].text_ref(), "第一问");
        assert_eq!(hist[1].role, Role::Assistant);
        assert_eq!(hist[1].text_ref(), "第一答");
    }

    /// **ADR-032 TC-3**：Compact 标记落盘 + resume 装配等价（压缩后 resume 的 history == 当场装配）。
    #[test]
    fn tc3_compact_marker_and_resume_equivalence() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("压缩等价").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "老问题一")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "老回答一")
            .expect("写");
        store
            .append_message(&meta.id, Role::User, "新问题二")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "新回答二")
            .expect("写");
        // 压缩前两个回合（cut_seq = 3：seq 1-2 被摘要覆盖，seq 3-4 保留）。
        store
            .append_compact(&meta.id, 3, 3, "## Goal\ntest compaction", 100, 50, 20)
            .expect("落盘 Compact 标记");
        // 当场装配。
        let hist1 = store.load_assembled_history(&meta.id).expect("装配");
        // resume 等价：重新 open store + 装配 == 当场装配。
        let store2 = SessionStore::open(dir.path(), None).expect("重开库");
        let hist2 = store2
            .load_assembled_history(&meta.id)
            .expect("resume 装配");
        assert_eq!(hist1.len(), hist2.len(), "TC-3：装配等价");
        // 装配结果 = 保留段首条 User ⇒ 前缀合并（2 条：合并摘要的 User + Assistant）。
        assert_eq!(
            hist1.len(),
            2,
            "前缀合并：摘要合进首条 User + 1 条 Assistant"
        );
        assert_eq!(hist1[0].role, Role::User);
        assert!(
            hist1[0]
                .text()
                .contains(crate::agent::compact::SUMMARY_MARKER)
        );
        // 摘要正文由本测试自造（段头形态与 #173 的英文模板一致）。
        assert!(hist1[0].text().contains("## Goal"));
        assert!(hist1[0].text().ends_with("新问题二"), "原文保留在后");
        assert_eq!(hist1[1].role, Role::Assistant);
        assert_eq!(hist1[1].text_ref(), "新回答二");
        // Compact 行落盘验证（磁盘真相含 compact 行 + 全部历史行）。
        let raw = std::fs::read_to_string(dir.path().join(format!("{}.jsonl", meta.id)))
            .expect("读 journal");
        assert!(raw.contains("\"type\":\"compact\""), "Compact 行落盘");
        assert!(raw.contains("老问题一"), "历史行不被改写（append-only）");
    }

    /// **ADR-032 TC-2**：连续同角色两形态（保留段首条 User ⇒ 前缀合并；首条 Assistant ⇒ 独立消息）。
    #[test]
    fn tc2_continuous_same_role_two_forms() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        // 形态 1：保留段首条为 User ⇒ 摘要前缀合并（不新增独立 User 消息）。
        {
            let meta = store.create_session("形态甲").expect("建会话");
            store
                .append_message(&meta.id, Role::Assistant, "老回答")
                .expect("写");
            store
                .append_message(&meta.id, Role::User, "新问题")
                .expect("写");
            store
                .append_compact(&meta.id, 2, 2, "摘要内容", 100, 50, 10)
                .expect("落盘");
            let hist = store.load_assembled_history(&meta.id).expect("装配");
            // 保留段首条是 User（seq 2）⇒ 前缀合并：1 条消息（无独立摘要消息）。
            assert_eq!(hist.len(), 1, "前缀合并不新增独立消息");
            assert_eq!(hist[0].role, Role::User);
            let text = hist[0].text();
            assert!(
                text.starts_with(&format!(
                    "{}\n摘要内容\n──\n",
                    crate::agent::compact::SUMMARY_MARKER
                )),
                "前缀合并形态：{text}"
            );
            assert!(text.ends_with("新问题"), "原文保留在后");
        }
        // 形态 2：保留段首条为 Assistant ⇒ 摘要作为独立 User 消息插在最前。
        {
            let meta = store.create_session("形态乙").expect("建会话");
            store
                .append_message(&meta.id, Role::User, "老问题")
                .expect("写");
            store
                .append_message(&meta.id, Role::Assistant, "新回答")
                .expect("写");
            store
                .append_compact(&meta.id, 2, 2, "摘要内容", 100, 50, 10)
                .expect("落盘");
            let hist = store.load_assembled_history(&meta.id).expect("装配");
            // 保留段首条是 Assistant（seq 2）⇒ 独立摘要 User 消息 + 1 条保留段。
            assert_eq!(hist.len(), 2, "独立摘要消息 + 保留段");
            assert_eq!(hist[0].role, Role::User);
            assert!(hist[0].text_ref().starts_with(&format!(
                "{}\n摘要内容",
                crate::agent::compact::SUMMARY_MARKER
            )));
            assert_eq!(hist[1].role, Role::Assistant);
            assert_eq!(hist[1].text_ref(), "新回答");
        }
    }

    /// **ADR-032 TC-4**：JSONL 版本兼容（v2 文件被 v3 代码读 ✓；v3 文件被 v2 代码拒——
    /// 由 `SessionJournal::open` 的 `schema_version > CURRENT` fail-closed 覆盖，此处测 v2 可读）。
    #[test]
    fn tc4_jsonl_v2_file_readable_by_v3() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("v2 文件").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "v2 时期消息")
            .expect("写");
        // 手工把 header 的 schema_version 改回 2（构造 v2 文件）。
        let path = dir.path().join(format!("{}.jsonl", meta.id));
        let raw = std::fs::read_to_string(&path).expect("读");
        let v2 = raw.replace(
            &format!(
                "\"schema_version\":{}",
                crate::session::model::CURRENT_SCHEMA_VERSION
            ),
            "\"schema_version\":2",
        );
        assert_ne!(raw, v2, "测试前提：替换生效");
        std::fs::write(&path, v2).expect("写回 v2");
        // v3 代码（CURRENT_SCHEMA_VERSION = 3）读 v2 文件必须正常。
        let hist = store.load_assembled_history(&meta.id).expect("v2 可读");
        assert_eq!(hist.len(), 1);
        assert_eq!(hist[0].text_ref(), "v2 时期消息");
    }

    /// **ADR-032 TC-9**：摘要消息 `is_tool_output = false` 不带 provenance 包裹。
    #[test]
    fn tc9_summary_message_not_tool_output() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("摘要不包裹").expect("建会话");
        store
            .append_message(&meta.id, Role::Assistant, "回答")
            .expect("写");
        store
            .append_compact(&meta.id, 2, 2, "摘要", 100, 50, 10)
            .expect("落盘");
        let hist = store.load_assembled_history(&meta.id).expect("装配");
        let summary_msg = &hist[0]; // 独立摘要消息（首条 Assistant ⇒ 独立）
        assert_eq!(summary_msg.role, Role::User);
        assert!(!summary_msg.is_tool_output, "TC-9：摘要不包裹");
    }

    /// **ADR-032 TC-12**：fork 已压缩会话后装配与源一致（`copy_journal_lines` Compact 臂）。
    #[test]
    fn tc12_fork_preserves_compact_state() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("fork 压缩").expect("建会话");
        store
            .append_message(&meta.id, Role::Assistant, "老回答")
            .expect("写");
        store
            .append_message(&meta.id, Role::User, "新问题")
            .expect("写");
        store
            .append_compact(&meta.id, 2, 2, "fork 摘要", 100, 50, 10)
            .expect("落盘");
        let src_hist = store.load_assembled_history(&meta.id).expect("源装配");
        // fork（全量）。
        let fork_meta = store.fork_session(&meta.id, None).expect("fork");
        let fork_hist = store
            .load_assembled_history(&fork_meta.id)
            .expect("fork 装配");
        assert_eq!(src_hist.len(), fork_hist.len(), "TC-12：fork 装配与源一致");
        for (s, f) in src_hist.iter().zip(fork_hist.iter()) {
            assert_eq!(s.role, f.role);
            assert_eq!(s.text_ref(), f.text_ref());
        }
    }

    /// **ADR-032**：`last_compact_info` + `load_assembled_history` 无标记路径。
    #[test]
    fn adr032_last_compact_info_and_no_marker_path() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("compact info").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "消息一")
            .expect("写");
        // 无 Compact 标记 ⇒ last_compact_info 返回 None。
        assert!(
            store.last_compact_info(&meta.id).expect("查").is_none(),
            "无标记 ⇒ None"
        );
        // 无标记 ⇒ load_assembled_history == load_messages（零行为变化）。
        let assembled = store.load_assembled_history(&meta.id).expect("装配");
        let raw = store.load_messages(&meta.id).expect("原始");
        assert_eq!(assembled.len(), raw.len(), "无标记 ⇒ 装配=原始");
        assert_eq!(assembled[0].text_ref(), raw[0].text_ref());
        // 加 Compact 标记后 ⇒ last_compact_info 返回 Some。
        store
            .append_compact(&meta.id, 2, 2, "摘要", 100, 50, 10)
            .expect("落盘");
        let info = store
            .last_compact_info(&meta.id)
            .expect("查")
            .expect("有标记");
        assert_eq!(info.cut_seq, 2);
        assert_eq!(info.kept_from_seq, 2);
        assert_eq!(info.summary, "摘要");
    }

    /// #108-T8 波16：runs_of 非空遍历（start_run 落行 ⇒ RunRecord 投影）。
    #[test]
    fn t8_runs_of_nonempty_projection() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let sid = store.create_session("runs-proj").expect("建会话").id;
        let r = store.start_run(&sid).expect("起 Run");
        let rows = store.runs_of(&sid).expect("枚举");
        assert_eq!(rows.len(), 1, "应有 1 行");
        assert_eq!(rows[0].id, r.id);
        assert_eq!(rows[0].state, RunState::Queued, "start_run 落 queued");
        assert_eq!(rows[0].session_id, sid);
    }

    /// #108-T8 波11：runs 行坏 state ⇒ CorruptRow（runs_of 臂·recover 臂为 SQL 滤后防御性不可达——诚实注记）。
    #[test]
    fn t8_run_corrupt_row_arms() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let sid = store.create_session("corrupt-seed").expect("建会话").id;
        let db = Connection::open(SessionStore::db_path(dir.path())).expect("直连");
        db.execute(
            "INSERT INTO runs(id, session_id, state, created_at_ms, updated_at_ms)
             VALUES ('r-bad', ?1, '不是合法状态', 1, 2)",
            [sid.as_str()],
        )
        .expect("插坏行");
        // 注：recover_unfinished 的 SELECT 先按 state IN ('queued','running') 过滤，
        // 坏 state 行被 SQL 滤除——其 CorruptRow 臂为防御性不可达（诚实注记）。
        let e2 = store.runs_of(&sid).expect_err("runs_of 应拒");
        assert!(
            matches!(e2, SessionError::CorruptRow { table, .. } if table == "runs"),
            "{e2:?}"
        );
        // 洗白后 recover 正常收敛（Interrupted 标记臂）。
        db.execute("UPDATE runs SET state='queued' WHERE id='r-bad'", [])
            .expect("洗白");
        let rec = store.recover_unfinished().expect("应收敛");
        assert_eq!(rec.len(), 1, "恰一条被标 Interrupted");
        assert_eq!(rec[0].state, RunState::Interrupted);
    }

    /// #108-T8 波12：NotFound 双臂（会话/Run）+ journal 重放 RunState 臂。
    #[test]
    fn t8_notfound_arms_and_runstate_replay() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let e = store.get("no-such-session").expect_err("会话应 NotFound");
        assert!(matches!(e, SessionError::NotFound { .. }), "{e:?}");
        let e2 = store.run_of("no-such-run").expect_err("Run 应 NotFound");
        assert!(matches!(e2, SessionError::NotFound { .. }), "{e2:?}");
        // 源会话：Message+Event+RunState 三类行（start_run/mark_run 落 journal）⇒ 重放全臂。
        let meta = store.create_session("重放源").expect("建");
        store
            .append_message(&meta.id, Role::User, "重放问")
            .expect("写");
        store
            .append_event(&meta.id, "run.started", serde_json::json!({}))
            .expect("写事件");
        let run = store.start_run(&meta.id).expect("起 run");
        store.mark_run(&run.id, RunState::Completed).expect("终态");
        let src_path = dir.path().join("export.jsonl");
        std::fs::copy(store.journal_path(&meta.id), &src_path).expect("导出字节");
        let imp = store.import_journal(&src_path, "重放导入").expect("导入");
        let view = store.get(&imp.id).expect("读导入");
        assert_eq!(view.messages.len(), 1, "重放消息");
    }

    /// #106-T2：fork_session——全量/前缀裁剪 + title（fork）+ 新 id + 计数同步。
    #[test]
    fn fork_session_prefix_and_count() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("源会话").expect("建");
        store
            .append_message(&meta.id, Role::User, "问一")
            .expect("写");
        store
            .append_message(&meta.id, Role::Assistant, "答一")
            .expect("写");
        store
            .append_message(&meta.id, Role::User, "问二")
            .expect("写");
        // 全量（upto=None）。
        let full = store.fork_session(&meta.id, None).expect("fork 全量");
        assert_ne!(full.id, meta.id, "fork 必须新 id");
        assert!(full.title.contains("（fork）"), "{}", full.title);
        let view = store.get(&full.id).expect("读全量");
        assert_eq!(view.messages.len(), 3, "全量复制 3 条");
        assert_eq!(view.messages[2].text, "问二");
        // 前缀（upto=seq 1 ⇒ 仅首条）。
        let half = store.fork_session(&meta.id, Some(1)).expect("fork 前缀");
        let v2 = store.get(&half.id).expect("读前缀");
        assert_eq!(v2.messages.len(), 1, "seq≤1 仅首条");
        assert_eq!(v2.messages[0].text, "问一");
    }

    /// #106-T3：import_journal——外部文件 → 新会话（往返 + 撕裂/坏行 fail-closed）。
    #[test]
    fn import_journal_roundtrip_and_fail_closed() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        // 源：真实 store 会话 → 导出文件（原样字节）。
        let meta = store.create_session("源").expect("建");
        store
            .append_message(&meta.id, Role::User, "导入问")
            .expect("写");
        store
            .append_event(&meta.id, "run.finished", serde_json::json!({}))
            .expect("写事件");
        let src_path = dir.path().join("export.jsonl");
        std::fs::copy(store.journal_path(&meta.id), &src_path).expect("导出字节");
        // 导入 → 新会话，消息/事件齐。
        let imp = store.import_journal(&src_path, "导入会话").expect("导入");
        assert_ne!(imp.id, meta.id, "导入必须新 id");
        let view = store.get(&imp.id).expect("读导入");
        assert_eq!(view.messages.len(), 1);
        assert_eq!(view.messages[0].text, "导入问");
        // 坏文件（半行）⇒ fail-closed。
        let bad = dir.path().join("bad.jsonl");
        std::fs::write(&bad, "{\"type\":\"header\"...截断").expect("写坏文件");
        assert!(store.import_journal(&bad, "x").is_err(), "坏文件必须拒绝");
    }

    /// #106-T2：rename_session——持久化 + 未知 id fail-closed（NotFound）。
    #[test]
    fn rename_session_persists_and_fails_closed() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("旧名").expect("建");
        store.rename_session(&meta.id, "新名").expect("改名");
        assert_eq!(store.get(&meta.id).expect("读").meta.title, "新名");
        let e = store
            .rename_session("no-such-id", "x")
            .expect_err("未知 id");
        assert!(matches!(e, SessionError::NotFound { .. }), "{e:?}");
    }

    /// **会话模型隔离**：set_model_override——写会话行（provider 快照 + 模型名）、
    /// 清除回退全局语义、未知 id fail-closed；**全局 config 不在本层**（行级隔离）。
    #[test]
    fn set_model_override_persists_and_clears() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let a = store.create_session("会话A").expect("建A");
        let b = store.create_session("会话B").expect("建B");
        // 初始：未自选 ⇒ 跟随全局。
        assert_eq!(store.get(&a.id).expect("读A").meta.model_name, None);
        // 写入自选（跨会话重开仍有效——持久化真源）。
        store
            .set_model_override(&a.id, Some("anthropic"), Some("glm-5.3-flash"))
            .expect("写自选");
        let va = store.get(&a.id).expect("读A");
        assert_eq!(va.meta.model_provider.as_deref(), Some("anthropic"));
        assert_eq!(va.meta.model_name.as_deref(), Some("glm-5.3-flash"));
        // **隔离判据**：另一会话不受影响。
        let vb = store.get(&b.id).expect("读B");
        assert_eq!(vb.meta.model_name, None, "会话B 不得被会话A 的切换波及");
        // 清除 ⇒ 回退全局语义。
        store
            .set_model_override(&a.id, None, None)
            .expect("清除自选");
        let va2 = store.get(&a.id).expect("读A2");
        assert_eq!(va2.meta.model_name, None);
        assert_eq!(va2.meta.model_provider, None);
        // 未知 id ⇒ NotFound（fail-closed）。
        let e = store
            .set_model_override("no-such-id", Some("p"), Some("m"))
            .expect_err("未知 id");
        assert!(matches!(e, SessionError::NotFound { .. }), "{e:?}");
        // 重开库仍可读（落盘真源）。
        drop(store);
        let store2 = SessionStore::open(dir.path(), None).expect("重开");
        store2
            .set_model_override(&a.id, Some("openai"), Some("gpt-x"))
            .expect("再写");
        assert_eq!(
            store2.get(&a.id).expect("读").meta.model_name.as_deref(),
            Some("gpt-x")
        );
    }

    /// **meta() 点查纪律**（CPU 修复）：只回 meta 字段，不回放 journal、不取 Run 列表。
    /// 与 [`SessionStore::get`] 同值（同一条 DB 行），但开销是主键点查而非全量反序列化。
    #[test]
    fn meta_point_query_matches_get_without_journal_replay() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("开库");
        let s = store.create_session("点查会话").expect("建会话");
        store
            .set_model_override(&s.id, Some("openai"), Some("gpt-x"))
            .expect("写自选");
        // 点查 = get 的 meta（同值判据）。
        let m = store.meta(&s.id).expect("点查");
        let g = store.get(&s.id).expect("全量");
        assert_eq!(m.model_name, g.meta.model_name);
        assert_eq!(m.model_provider, g.meta.model_provider);
        assert_eq!(m.id, s.id);
        // 未自选 ⇒ None（回落全局语义）。
        store.set_model_override(&s.id, None, None).expect("清除");
        assert_eq!(store.meta(&s.id).expect("点查2").model_name, None);
        // 未知 id ⇒ NotFound（fail-closed，与 get 同口径）。
        let e = store.meta("no-such-id").expect_err("未知 id");
        assert!(matches!(e, SessionError::NotFound { .. }), "{e:?}");
    }

    /// 假 `v1→v2`（**只加标记表**，不动真实列——真实库建库时已是 v2 DDL）。
    fn step_v1_to_v2() -> MigrationStep {
        MigrationStep {
            from: 1,
            to: 2,
            name: "test:v1→v2 加标记表".into(),
            apply: |conn| {
                conn.execute_batch("CREATE TABLE IF NOT EXISTS migrated_marker_v2(x INTEGER);")
                    .map_err(|e| e.to_string())
            },
        }
    }

    fn step_v2_to_v3() -> MigrationStep {
        MigrationStep {
            from: 2,
            to: 3,
            name: "test:v2→v3 加标记表".into(),
            apply: |conn| {
                conn.execute_batch("CREATE TABLE IF NOT EXISTS migrated_marker_v3(x INTEGER);")
                    .map_err(|e| e.to_string())
            },
        }
    }

    fn step_v3_to_v4() -> MigrationStep {
        MigrationStep {
            from: 3,
            to: 4,
            name: "test:v3→v4 加标记表".into(),
            apply: |conn| {
                conn.execute_batch("CREATE TABLE IF NOT EXISTS migrated_marker_v4(x INTEGER);")
                    .map_err(|e| e.to_string())
            },
        }
    }

    fn step_v4_to_v5() -> MigrationStep {
        MigrationStep {
            from: 4,
            to: 5,
            name: "test:v4→v5 加标记表".into(),
            apply: |conn| {
                conn.execute_batch("CREATE TABLE IF NOT EXISTS migrated_marker_v5(x INTEGER);")
                    .map_err(|e| e.to_string())
            },
        }
    }

    fn step_v0_to_v1() -> MigrationStep {
        MigrationStep {
            from: 0,
            to: 1,
            name: "test:v0→v1 加标记表".into(),
            apply: |conn| {
                conn.execute_batch("CREATE TABLE IF NOT EXISTS migrated_marker(x INTEGER);")
                    .map_err(|e| e.to_string())
            },
        }
    }

    /// 把已建库的 schema_version 手工降级（构造旧版本库，测试迁移机制）。
    fn downgrade(conn_path: &Path, to: &str) {
        let conn = Connection::open(conn_path).expect("开库降级");
        conn.execute(
            "UPDATE meta SET value = ?1 WHERE key='schema_version'",
            params![to],
        )
        .expect("降级");
        drop(conn);
    }

    #[test]
    fn wal_is_enforced_and_fresh_schema_is_current() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        let conn_path = SessionStore::db_path(d.path());
        let check = Connection::open(&conn_path).expect("旁路开库");
        let mode: String = check
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .expect("读模式");
        assert_eq!(mode.to_lowercase(), "wal", "必须 WAL（Epic §4.10）");
        let v: String = check
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get(0),
            )
            .expect("读版本");
        assert_eq!(v, "5", "全新库直接建当前版本（含 cwd / 模型隔离列 / Project 落盘两表 / tombstone 表）");
        drop(store);
    }

    #[test]
    fn create_list_get_resume_roundtrip_across_reopen() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        let meta = {
            let store = SessionStore::open(&dir, None).expect("打开");
            let m = store.create_session("首个会话").expect("创建");
            store
                .append_message(&m.id, Role::User, "你好")
                .expect("追加");
            store
                .append_message(&m.id, Role::Assistant, "你好！")
                .expect("追加");
            store
                .append_event(
                    &m.id,
                    "tool.call.started",
                    serde_json::json!({"tool":"bash"}),
                )
                .expect("事件");
            m
        }; // drop ⇒ “重启”

        let store = SessionStore::open(&dir, None).expect("重开");
        let list = store.list().expect("列表");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, meta.id);
        assert_eq!(list[0].title, "首个会话");
        assert_eq!(list[0].message_count, 2);

        let view = store.resume(&meta.id).expect("恢复");
        assert_eq!(view.messages.len(), 2);
        assert_eq!(view.messages[0].text, "你好");
        assert_eq!(view.messages[0].role, Role::User);
        assert_eq!(view.messages[1].role, Role::Assistant);
        assert!(view.runs.is_empty());
    }

    #[test]
    fn latest_returns_most_recent_active() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        assert!(store.latest().expect("查询").is_none(), "空库无最近会话");
        let first = store.create_session("一").expect("创建");
        let second = store.create_session("二").expect("创建");
        // second 创建晚 ⇒ latest = second（updated_at 单调）。
        let got = store.latest().expect("查询").expect("必有");
        assert_eq!(got.id, second.id, "最近创建者胜出");
        std::thread::sleep(std::time::Duration::from_millis(2));
        store
            .append_message(&first.id, Role::User, "把一顶到最新")
            .expect("追加");
        let got = store.latest().expect("查询").expect("必有");
        assert_eq!(
            got.id, first.id,
            "append_message 前移 updated_at ⇒ 一成为最新"
        );
    }

    #[test]
    fn get_unknown_session_is_not_found() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        let err = store.get("nope").expect_err("必须 NotFound");
        assert!(
            matches!(
                err,
                SessionError::NotFound {
                    entity: SessionEntity::Session,
                    ..
                }
            ),
            "{err:?}"
        );
        assert!(err.to_string().contains("列表"), "错误文案给下一步：{err}");
    }

    #[test]
    fn run_lifecycle_and_recover_marks_interrupted() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        let run_id = {
            let store = SessionStore::open(&dir, None).expect("打开");
            let m = store.create_session("崩溃受害者").expect("创建");
            let r = store.start_run(&m.id).expect("发起 Run");
            assert_eq!(r.state, RunState::Queued);
            store
                .mark_run(&r.id, RunState::Running)
                .expect("转 running");
            r.id
        }; // 模拟崩溃（running 状态遗留）

        let store = SessionStore::open(&dir, None).expect("重开（自动 recover）");
        let m = store.list().expect("列表").pop().expect("必有会话");
        let view = store.get(&m.id).expect("读取");
        assert_eq!(view.runs.len(), 1);
        assert_eq!(
            view.runs[0].state,
            RunState::Interrupted,
            "E5：未完成 Run ⇒ interrupted"
        );
        assert_eq!(view.runs[0].id, run_id);
        // journal 也留了痕迹（可审计）。
        let j = SessionJournal::open(store.journal_path(&m.id)).expect("开 journal");
        assert!(
            j.run_states()
                .contains(&(run_id.clone(), RunState::Interrupted))
        );
        // 幂等：再次 recover ⇒ 空。
        assert!(store.recover_unfinished().expect("再恢复").is_empty());
    }

    #[test]
    fn completed_run_is_not_touched_by_recover() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        let m = store.create_session("正常收尾").expect("创建");
        let r = store.start_run(&m.id).expect("发起");
        store.mark_run(&r.id, RunState::Running).expect("running");
        store
            .mark_run(&r.id, RunState::Completed)
            .expect("completed");
        assert!(store.recover_unfinished().expect("恢复").is_empty());
        let view = store.get(&m.id).expect("读取");
        assert_eq!(
            view.runs[0].state,
            RunState::Completed,
            "终态不被 recover 碰"
        );
    }

    #[test]
    fn mark_unknown_run_is_not_found() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        let err = store
            .mark_run("nope", RunState::Failed)
            .expect_err("必须 NotFound");
        assert!(
            matches!(
                err,
                SessionError::NotFound {
                    entity: SessionEntity::Run,
                    ..
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn start_run_requires_existing_session() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        let err = store.start_run("nope").expect_err("必须 NotFound");
        assert!(
            matches!(
                err,
                SessionError::NotFound {
                    entity: SessionEntity::Session,
                    ..
                }
            ),
            "{err:?}"
        );
    }

    /// **#209 S1**：`append_mode_persisted`——TUI `/plan` 持久化入口（布局真源 + 锁面）。
    /// 此前 CLI 直开 `<dir>/<sid>/journal.jsonl`（布局错误）⇒ 写必败、resume 模式恢复
    /// 永远缺省。回归：写走 store 布局 `<dir>/<id>.jsonl`，重开可读回 Mode 行。
    #[test]
    fn append_mode_persisted_uses_store_layout_and_replays() {
        use crate::session::model::SessionMode;
        let d = tmp();
        let dir = d.path().to_path_buf();
        let id = {
            let store = SessionStore::open(&dir, None).expect("打开");
            let m = store.create_session("模式").expect("创建");
            let seq = store
                .append_mode_persisted(&m.id, SessionMode::Plan)
                .expect("模式落盘");
            assert!(seq >= 1, "Mode 行必须占 seq");
            // 旧缺陷布局不得再被使用（文件在 <dir>/<id>.jsonl，非子目录）。
            assert!(
                !dir.join(&m.id).join("journal.jsonl").exists(),
                "不得按 <dir>/<sid>/journal.jsonl 落盘"
            );
            m.id
        };
        let store = SessionStore::open(&dir, None).expect("重开");
        let j = SessionJournal::open(store.journal_path(&id)).expect("重开 journal");
        assert_eq!(j.last_mode(), Some(SessionMode::Plan), "Mode 行必须可回放");
    }

    #[test]
    fn flush_for_drain_syncs_and_survives_reopen() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        let id = {
            let store = SessionStore::open(&dir, None).expect("打开");
            let m = store.create_session("排水测试").expect("创建");
            store
                .append_message(&m.id, Role::User, "排水前")
                .expect("追加");
            store.flush_for_drain().expect("强制落盘");
            m.id
        };
        let store = SessionStore::open(&dir, None).expect("重开");
        assert_eq!(store.get(&id).expect("读取").messages[0].text, "排水前");
    }

    #[test]
    fn journal_torn_tail_surfaces_flag_via_store_get() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        let id = {
            let store = SessionStore::open(&dir, None).expect("打开");
            let m = store.create_session("撕裂").expect("创建");
            store
                .append_message(&m.id, Role::User, "好行")
                .expect("追加");
            m.id
        };
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(SessionStore::db_path(&dir).with_file_name(format!("{id}.jsonl")))
                .expect("打开 journal");
            f.write_all(b"{\"type\":\"mess").expect("写半行");
        }
        let store = SessionStore::open(&dir, None).expect("重开");
        let view = store.get(&id).expect("读取（修复撕裂尾后）");
        assert_eq!(view.messages.len(), 1, "半行不得进入回放");
    }

    #[test]
    fn migration_success_backs_up_migrates_and_logs() {
        let d = tmp();
        let logs = d.path().join("logs");
        let dir = d.path().join("sessions");
        {
            SessionStore::open(&dir, None).expect("建库");
        }
        downgrade(&SessionStore::db_path(&dir), "0");
        let store = SessionStore::open_with_migrations(
            &dir,
            Some(&logs),
            vec![
                step_v0_to_v1(),
                step_v1_to_v2(),
                step_v2_to_v3(),
                step_v3_to_v4(),
                step_v4_to_v5(),
            ],
        )
        .expect("带注册表重开");
        // 迁移体生效（两步都跑了）。
        let conn = Connection::open(SessionStore::db_path(&dir)).expect("旁路开库");
        assert!(
            conn.query_row("SELECT COUNT(*) FROM migrated_marker", [], |r| r
                .get::<_, i64>(0))
                .is_ok(),
            "v0→v1 步骤必须已执行"
        );
        assert!(
            conn.query_row("SELECT COUNT(*) FROM migrated_marker_v2", [], |r| r
                .get::<_, i64>(0))
                .is_ok(),
            "v1→v2 步骤必须已执行"
        );
        let v: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get(0),
            )
            .expect("读版本");
        assert_eq!(v, "5", "版本必须写回 CURRENT");
        // 备份存在。
        let backups: Vec<_> = std::fs::read_dir(&dir)
            .expect("列目录")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().contains(".bak"))
            .collect();
        assert_eq!(backups.len(), 1, "必须恰好一个备份：{backups:?}");
        // 日志已记。
        let log = std::fs::read_to_string(logs.join("migrations.jsonl")).expect("读日志");
        assert!(log.contains("\"result\":\"ok\""), "{log}");
        assert!(log.contains("test:v0→v1"), "{log}");
        assert!(log.contains("\"from\":0"), "{log}");
        // 库照常可用。
        let m = store.create_session("迁移后").expect("创建");
        assert_eq!(store.get(&m.id).expect("读取").meta.title, "迁移后");
    }

    #[test]
    fn migration_failure_restores_backup_and_errors() {
        let d = tmp();
        let logs = d.path().join("logs");
        let dir = d.path().join("sessions");
        {
            let store = SessionStore::open(&dir, None).expect("建库");
            let m = store.create_session("迁移前数据").expect("创建");
            store
                .append_message(&m.id, Role::User, "不能丢")
                .expect("追加");
        }
        downgrade(&SessionStore::db_path(&dir), "0");
        let bad = MigrationStep {
            from: 0,
            to: 1,
            name: "test:必败步骤".into(),
            apply: |_conn| Err("故意失败".into()),
        };
        // 注册表必须**链完整**（缺失 ⇒ 链完整性检查会先报 MissingMigration，测不到失败回滚）。
        let err = SessionStore::open_with_migrations(
            &dir,
            Some(&logs),
            vec![bad, step_v1_to_v2(), step_v2_to_v3(), step_v3_to_v4(), step_v4_to_v5()],
        )
        .expect_err("必须失败");
        match &err {
            SessionError::MigrationFailed {
                from: 0,
                to: CURRENT_DB_SCHEMA_VERSION,
                detail,
                ..
            } => {
                assert!(detail.contains("故意失败"), "{detail}");
            }
            other => panic!("期望 MigrationFailed，得到 {other:?}"),
        }
        // 数据完好：原库原样（版本仍 0、消息还在）。
        let conn = Connection::open(SessionStore::db_path(&dir)).expect("旁路开库");
        let v: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get(0),
            )
            .expect("读版本");
        assert_eq!(v, "0", "还原后版本必须仍是迁移前");
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .expect("数会话");
        assert_eq!(n, 1, "还原后数据必须在");
        drop(conn);
        // 备份已改名回原位（不留 .bak）。
        let baks: Vec<_> = std::fs::read_dir(&dir)
            .expect("列目录")
            .filter_map(Result::ok)
            .filter(|e| e.path().to_string_lossy().contains(".bak"))
            .collect();
        assert!(baks.is_empty(), "备份应已还原，不应残留：{baks:?}");
        // 无日志（未成功）。
        assert!(
            !logs.join("migrations.jsonl").exists(),
            "失败不得写成功日志"
        );
        // 还原后可正常重开（版本 0 但注册表为空 ⇒ 缺步骤报错；带注册表 ⇒ 成功）。
        let err = SessionStore::open(&dir, None).expect_err("空注册表 + 旧版本 ⇒ 缺步骤");
        assert!(
            matches!(err, SessionError::MissingMigration { from: 0 }),
            "{err:?}"
        );
        assert!(err.to_string().contains("数据未被触碰"), "{err}");
        let store = SessionStore::open_with_migrations(
            &dir,
            None,
            vec![
                step_v0_to_v1(),
                step_v1_to_v2(),
                step_v2_to_v3(),
                step_v3_to_v4(),
                step_v4_to_v5(),
            ],
        )
        .expect("带注册表重开成功");
        assert_eq!(store.list().expect("列表").len(), 1);
    }

    /// **#149 P1 / AC-4**：真实 `v1 → v2` **生产迁移**——旧行保留、`cwd = NULL`（位置未知）、
    /// 版本写回 2、备份存在；旧会话**不入**工作区列表但仍在全局可见（逃生舱不隐藏数据）。
    #[test]
    fn migration_v1_to_v2_keeps_legacy_rows_unknown() {
        let d = tmp();
        let dir = d.path().join("sessions");
        std::fs::create_dir_all(&dir).expect("建目录");
        let db = SessionStore::db_path(&dir);
        // 手工造 **v1 库**（历史 DDL：`sessions` 无 `cwd` 列）。
        {
            let conn = Connection::open(&db).expect("开库");
            conn.execute_batch(
                "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE sessions(
                   id TEXT PRIMARY KEY,
                   title TEXT NOT NULL DEFAULT '',
                   status TEXT NOT NULL DEFAULT 'active',
                   created_at_ms INTEGER NOT NULL,
                   updated_at_ms INTEGER NOT NULL,
                   message_count INTEGER NOT NULL DEFAULT 0,
                   journal_file TEXT NOT NULL
                 );
                 CREATE TABLE runs(
                   id TEXT PRIMARY KEY,
                   session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                   state TEXT NOT NULL,
                   created_at_ms INTEGER NOT NULL,
                   updated_at_ms INTEGER NOT NULL
                 );
                 CREATE INDEX idx_runs_session ON runs(session_id);
                 INSERT INTO meta(key, value) VALUES ('schema_version', 1);
                 INSERT INTO sessions(id, title, status, created_at_ms, updated_at_ms,
                                      message_count, journal_file)
                 VALUES ('legacy-1', '旧会话', 'active', 1, 2, 3, 'legacy-1.jsonl');",
            )
            .expect("建 v1 库");
        }
        // 生产注册表（`SessionStore::open`）必须自动迁移（v1 → 当前，链式两步）。
        let store = SessionStore::open(&dir, None).expect("自动迁移 + 打开");
        let v: String = {
            let conn = Connection::open(&db).expect("旁路开库");
            conn.query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get(0),
            )
            .expect("读版本")
        };
        assert_eq!(v, "5", "生产注册表必须把 v1 库链式迁到当前版本（v5）");
        // 旧行走迁后**原样保留**，`cwd` 为空（不回填、不猜）。
        let all = store.list().expect("全局列表");
        assert_eq!(all.len(), 1, "旧行不得丢失");
        assert_eq!(all[0].id, "legacy-1");
        assert_eq!(all[0].title, "旧会话");
        assert_eq!(all[0].message_count, 3);
        assert_eq!(all[0].cwd, None, "迁移不回填 ⇒ 位置未知");
        assert_eq!(all[0].model_provider, None, "模型自选迁移不回填 ⇒ 跟随全局");
        assert_eq!(all[0].model_name, None, "模型自选迁移不回填 ⇒ 跟随全局");
        assert!(
            store.list_in("/ws/a").expect("作用域列表").is_empty(),
            "归属未知的旧会话**不入**工作区列表"
        );
        assert_eq!(store.latest_in("/ws/a").expect("latest_in"), None);
        assert_eq!(
            store.latest().expect("全局 latest").map(|m| m.id),
            Some("legacy-1".to_string()),
            "全局仍可见（/resume --all 不隐藏数据）"
        );
        // 迁移必须留一份备份。
        let baks = std::fs::read_dir(&dir)
            .expect("列目录")
            .filter_map(Result::ok)
            .filter(|e| e.path().to_string_lossy().contains(".bak"))
            .count();
        assert_eq!(baks, 1, "迁移必须留备份（.bak）");
    }

    /// **#149 P1**：`create_session_in` 记工作区；`list_in`/`latest_in` **严格按工作区**过滤，
    /// 且归属跨重开持久。
    #[test]
    fn sessions_are_scoped_to_workspace() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        let ids = |v: Vec<SessionMeta>| -> Vec<String> { v.into_iter().map(|m| m.id).collect() };
        let store = SessionStore::open(&dir, None).expect("打开");
        let a = store.create_session_in("A", Some("/ws/a")).expect("建 A");
        let b = store.create_session_in("B", Some("/ws/b")).expect("建 B");
        let legacy = store.create_session("旧").expect("建 旧");
        assert_eq!(ids(store.list_in("/ws/a").expect("a")), vec![a.id.clone()]);
        assert_eq!(ids(store.list_in("/ws/b").expect("b")), vec![b.id.clone()]);
        assert!(
            store.list_in("/ws/c").expect("c").is_empty(),
            "无会话的工作区 ⇒ 空（不串会话）"
        );
        assert_eq!(
            store.list().expect("全局").len(),
            3,
            "全局含归属未知的旧会话"
        );
        assert_eq!(
            store.latest_in("/ws/a").expect("a").map(|m| m.id),
            Some(a.id.clone())
        );
        assert_eq!(store.latest_in("/ws/c").expect("c"), None);
        // 元数据往返：`cwd` 如实读写。
        assert_eq!(
            store.get(&a.id).expect("get a").meta.cwd.as_deref(),
            Some("/ws/a")
        );
        assert_eq!(store.get(&legacy.id).expect("get 旧").meta.cwd, None);
        // 重开后作用域仍成立（DB 是真相）。
        drop(store);
        let store = SessionStore::open(&dir, None).expect("重开");
        assert_eq!(ids(store.list_in("/ws/a").expect("a2")), vec![a.id.clone()]);
        assert_eq!(ids(store.list_in("/ws/b").expect("b2")), vec![b.id.clone()]);
    }

    /// **#149 P1**：`scope_key` = `canonicalize`（符号链接等价 ⇒ 同一工作区不会分裂成两条）；
    /// 规范化失败（路径不存在）⇒ 退回原串，不 panic。
    #[test]
    fn scope_key_canonicalizes_and_falls_back() {
        let d = tmp();
        let real = d.path().join("ws");
        std::fs::create_dir_all(&real).expect("建目录");
        assert_eq!(
            scope_key(&real),
            std::fs::canonicalize(&real)
                .expect("canonical")
                .to_string_lossy()
        );
        // 同一目录的**符号链接** ⇒ 同一个作用域键。
        #[cfg(unix)]
        {
            let link = d.path().join("link");
            std::os::unix::fs::symlink(&real, &link).expect("建链接");
            assert_eq!(scope_key(&link), scope_key(&real), "符号链接必须归一");
        }
        // 不存在的路径 ⇒ 原样返回（不 panic、不丢弃）。
        let ghost = d.path().join("no-such-dir");
        assert_eq!(scope_key(&ghost), ghost.to_string_lossy());
    }

    #[test]
    fn schema_too_new_refuses_to_open() {
        let d = tmp();
        let dir = d.path().join("sessions");
        {
            SessionStore::open(&dir, None).expect("建库");
        }
        downgrade(&SessionStore::db_path(&dir), "9");
        let err = SessionStore::open(&dir, None).expect_err("超前版本必须拒绝");
        assert!(
            matches!(
                err,
                SessionError::SchemaTooNew {
                    found: 9,
                    current,
                    ..
                } if current == CURRENT_DB_SCHEMA_VERSION
            ),
            "{err:?}"
        );
        assert!(err.to_string().contains("升级"), "必须给下一步：{err}");
    }

    #[test]
    fn create_session_persists_journal_and_row() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        let m = store.create_session("正常创建").expect("创建");
        let list = store.list().expect("列表");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, m.id);
        let j = SessionJournal::open(store.journal_path(&m.id)).expect("journal 存在");
        assert_eq!(j.session_id(), m.id);
    }

    #[test]
    fn create_session_with_db_failure_rolls_back_journal() {
        // 真回滚链路：journal 已建 → DB UNIQUE 冲突 → 回滚删 journal，不留半成品。
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        let first = store.create_session("占据 ID").expect("首次创建");
        // 制造「DB 有行、盘上无 journal」的状态（重放同 ID 的前提）。
        std::fs::remove_file(store.journal_path(&first.id)).expect("删 journal");
        // 同 ID 再建：journal create_new 成功 → DB 插入 UNIQUE 失败 ⇒ 必须回滚删 journal。
        let err = store
            .create_session_with_id(&first.id, "ID 冲突重放")
            .expect_err("ID 冲突必须失败");
        assert!(matches!(err, SessionError::Db { .. }), "{err:?}");
        assert!(
            !store.journal_path(&first.id).exists(),
            "回滚后不得残留半成品 journal"
        );
        // 原行原样（未被第二次插入污染）。
        let list = store.list().expect("列表");
        assert_eq!(list.len(), 1, "不得出现第二行");
        assert_eq!(list[0].created_at_ms, first.created_at_ms, "原行未被改动");
    }

    #[test]
    fn run_state_names_are_stable() {
        assert_eq!(
            run_state_names(),
            [
                "queued",
                "running",
                "completed",
                "cancelled",
                "failed",
                "interrupted"
            ]
        );
    }

    /// WAL 守卫（提取后可注入非法模式串）：静默降级 = 假持久化，必须报错。
    #[test]
    fn wal_guard_rejects_non_wal_mode() {
        let err = ensure_wal_mode("delete", Path::new("/tmp/x.db")).expect_err("非 WAL 必须拒绝");
        let msg = err.to_string();
        assert!(msg.contains("journal_mode=delete"), "{msg}");
        assert!(
            msg.contains("网络盘") || msg.contains("文件系统"),
            "必须给排查方向：{msg}"
        );
        assert!(
            ensure_wal_mode("WAL", Path::new("/tmp/x.db")).is_ok(),
            "大小写不敏感"
        );
    }

    /// 目录访问器 + db/journal 路径约定（`<dir>/index.db`、`<dir>/<id>.jsonl`）。
    #[test]
    fn paths_and_accessors_follow_convention() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        assert_eq!(store.sessions_dir(), d.path());
        assert_eq!(SessionStore::db_path(d.path()), d.path().join("index.db"));
        let m = store.create_session("路径约定").expect("创建");
        assert_eq!(
            store.journal_path(&m.id),
            d.path().join(format!("{}.jsonl", m.id))
        );
    }

    /// meta.schema_version 行丢失 ⇒ CorruptRow（fail-closed，不猜版本）。
    #[test]
    fn missing_schema_version_row_is_corrupt_row() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        {
            SessionStore::open(&dir, None).expect("建库");
        }
        {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("旁路开库");
            conn.execute("DELETE FROM meta WHERE key='schema_version'", [])
                .expect("删版本行");
        }
        let err = SessionStore::open(&dir, None).expect_err("版本行缺失必须报错");
        assert!(
            matches!(err, SessionError::CorruptRow { table: "meta", .. }),
            "{err:?}"
        );
    }

    /// 会话状态串被外部改坏 ⇒ list/get 均 CorruptRow（不猜状态）。
    #[test]
    fn corrupted_session_status_is_corrupt_row_in_list_and_get() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        let id = {
            let store = SessionStore::open(&dir, None).expect("打开");
            store.create_session("受害者").expect("创建").id
        };
        {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("旁路开库");
            conn.execute(
                "UPDATE sessions SET status='frozen' WHERE id=?1",
                params![id],
            )
            .expect("改坏状态");
        }
        let store = SessionStore::open(&dir, None).expect("重开（状态坏不影响 open）");
        let err = store.list().expect_err("list 必须报错");
        assert!(
            matches!(
                err,
                SessionError::CorruptRow {
                    table: "sessions",
                    ..
                }
            ),
            "{err:?}"
        );
        let err = store.get(&id).expect_err("get 必须报错");
        assert!(
            matches!(
                err,
                SessionError::CorruptRow {
                    table: "sessions",
                    ..
                }
            ),
            "{err:?}"
        );
    }

    /// Run 状态串被外部改坏 ⇒ get / mark_run 均 CorruptRow。
    #[test]
    fn corrupted_run_state_is_corrupt_row_in_get_and_mark() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        let (sid, rid) = {
            let store = SessionStore::open(&dir, None).expect("打开");
            let s = store.create_session("Run 受害者").expect("创建");
            let r = store.start_run(&s.id).expect("发起");
            (s.id, r.id)
        };
        {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("旁路开库");
            conn.execute("UPDATE runs SET state='flying' WHERE id=?1", params![rid])
                .expect("改坏状态");
        }
        let store = SessionStore::open(&dir, None)
            .expect("重开（flying 不在 unfinished 集 ⇒ recover 不碰）");
        let err = store.get(&sid).expect_err("get 必须报错");
        assert!(
            matches!(err, SessionError::CorruptRow { table: "runs", .. }),
            "{err:?}"
        );
        let err = store
            .mark_run(&rid, RunState::Failed)
            .expect_err("mark_run 必须报错");
        assert!(
            matches!(err, SessionError::CorruptRow { table: "runs", .. }),
            "{err:?}"
        );
    }

    /// 连接锁中毒（持有方曾 panic）⇒ Db 错误而非二次 panic。
    #[test]
    fn poisoned_lock_maps_to_db_error() {
        let d = tmp();
        let store = SessionStore::open(d.path(), None).expect("打开");
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = store.conn.lock().expect("持锁");
            panic!("持锁期间崩溃（制造中毒）");
        }));
        assert!(result.is_err(), "panic 必须发生才能制造中毒");
        let err = store.list().expect_err("中毒后必须报 Db 错");
        assert!(
            matches!(
                err,
                SessionError::Db {
                    op: SessionIoOp::Store(&crate::i18n::Key::SesOpConnLock),
                    ..
                }
            ),
            "{err:?}"
        );
        assert!(err.to_string().contains("中毒"), "{err}");
    }

    // ── #125 MM-1 / ADR-021 §7：图像引用落盘与还原 ─────────────────────

    fn write_png(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, bytes).expect("写图片文件");
        p
    }

    fn img(path: Option<&Path>, bytes: &[u8]) -> ImageBlock {
        let b = ImageBlock::new("image/png", bytes.to_vec());
        match path {
            Some(p) => b.with_path(p.to_string_lossy().into_owned()),
            None => b,
        }
    }

    fn raw_journal(store: &SessionStore, id: &str) -> String {
        std::fs::read_to_string(store.journal_path(id)).expect("读 journal")
    }

    /// TC-AC3-1：**保序**往返（文本/图/文本）；有路径 ⇒ 走「引用 + sha256」，不内联字节。
    #[test]
    fn t129_roundtrip_path_ref_preserves_order() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("多模态往返").expect("建会话");
        let png = write_png(dir.path(), "a.png", b"\x89PNG-first");
        let msg = ChatMessage::from_blocks(
            Role::User,
            vec![
                ContentBlock::Text { text: "前".into() },
                ContentBlock::Image(img(Some(&png), b"\x89PNG-first")),
                ContentBlock::Text { text: "后".into() },
            ],
        );
        let rec = store.append_chat_message(&meta.id, &msg).expect("落盘");
        assert_eq!(rec.blocks.len(), 3, "落盘记录须保序");
        let raw = raw_journal(&store, &meta.id);
        assert!(raw.contains("\"kind\":\"image\""), "须落图像块：{raw}");
        assert!(raw.contains("\"kind\":\"text\""), "须落文本块：{raw}");
        assert!(!raw.contains("data_b64"), "有路径时不得内联 base64：{raw}");

        let back = store.load_messages(&meta.id).expect("还原");
        assert_eq!(back.len(), 1);
        let b = &back[0];
        assert_eq!(b.blocks.len(), 3, "保序：文本/图/文本");
        assert!(matches!(b.blocks[0], ContentBlock::Text { .. }));
        match &b.blocks[1] {
            ContentBlock::Image(i) => {
                assert_eq!(i.mime, "image/png");
                assert_eq!(i.data, b"\x89PNG-first", "字节逐字等价");
                let want = sha256_hex(b"\x89PNG-first");
                assert_eq!(i.sha256.as_deref(), Some(want.as_str()), "须带指纹");
            }
            other => panic!("第 2 块必须是图像：{other:?}"),
        }
        assert!(matches!(b.blocks[2], ContentBlock::Text { .. }));
        assert_eq!(b.text(), "前\n后", "文本投影");
    }

    /// TC-AC3-1b：两张图 + 两段文本 ⇒ 交错顺序不变。
    #[test]
    fn t129_two_images_order_preserved() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("双图").expect("建会话");
        let p1 = write_png(dir.path(), "1.png", b"I1");
        let p2 = write_png(dir.path(), "2.png", b"I2");
        let msg = ChatMessage::from_blocks(
            Role::User,
            vec![
                ContentBlock::Text { text: "t1".into() },
                ContentBlock::Image(img(Some(&p1), b"I1")),
                ContentBlock::Text { text: "t2".into() },
                ContentBlock::Image(img(Some(&p2), b"I2")),
            ],
        );
        store.append_chat_message(&meta.id, &msg).expect("落盘");
        let back = store.load_messages(&meta.id).expect("还原");
        let kinds: Vec<&str> = back[0]
            .blocks
            .iter()
            .map(|b| match b {
                ContentBlock::Text { .. } => "t",
                ContentBlock::Image(_) => "i",
            })
            .collect();
        assert_eq!(kinds, vec!["t", "i", "t", "i"], "块序必须逐块还原");
        let datas: Vec<Vec<u8>> = back[0]
            .blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Image(i) => Some(i.data.clone()),
                ContentBlock::Text { .. } => None,
            })
            .collect();
        assert_eq!(datas, vec![b"I1".to_vec(), b"I2".to_vec()], "图像顺序");
    }

    /// TC-AC3-2：纯文本行**不含** `blocks` 键（字节与 M1a 一致）；旧行（缺该键）可读。
    #[test]
    fn t129_plain_text_line_has_no_blocks_key_and_legacy_reads() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("纯文本").expect("建会话");
        store
            .append_message(&meta.id, Role::User, "只回复：OK")
            .expect("写");
        let raw = raw_journal(&store, &meta.id);
        assert!(!raw.contains("blocks"), "纯文本不得落 blocks：{raw}");

        let back = store.load_messages(&meta.id).expect("读历史");
        assert_eq!(back[0].text_ref(), "只回复：OK");
        assert!(!back[0].has_images());

        // 旧格式行（M1a：无 `blocks` 键）必须仍可解析（读取路径只增不改）。
        let legacy = r#"{"type":"message","seq":2,"ts_ms":1,"role":"user","text":"旧行"}"#;
        let line: JournalLine = serde_json::from_str(legacy).expect("旧行可读");
        match line {
            JournalLine::Message { blocks, text, .. } => {
                assert!(blocks.is_empty(), "缺键 ⇒ 默认空");
                assert_eq!(text, "旧行");
            }
            other => panic!("应为 message 行：{other:?}"),
        }
    }

    /// TC-AC3-3：**sha256 不符 ⇒ fail-loud**（文件被改，不静默当作「记得这张图」）。
    #[test]
    fn t129_sha256_mismatch_fails_loud() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("校验").expect("建会话");
        let png = write_png(dir.path(), "b.png", b"AAA");
        let msg = ChatMessage::new(Role::User, "看图").with_image(img(Some(&png), b"AAA"));
        store.append_chat_message(&meta.id, &msg).expect("落盘");
        std::fs::write(&png, b"BBB").expect("改图");
        let err = store.load_messages(&meta.id).expect_err("必须 fail-loud");
        assert!(
            matches!(err, SessionError::ImageRefUnavailable { .. }),
            "{err:?}"
        );
        let s = err.to_string();
        assert!(s.contains("sha256"), "文案须点明指纹不符：{s}");
        assert!(s.contains("不会假装"), "文案须给下一步：{s}");
    }

    /// TC-AC3-4：**引用文件缺失 ⇒ fail-loud**。
    #[test]
    fn t129_missing_file_fails_loud() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("缺失").expect("建会话");
        let png = write_png(dir.path(), "gone.png", b"X");
        let msg = ChatMessage::new(Role::User, "看图").with_image(img(Some(&png), b"X"));
        store.append_chat_message(&meta.id, &msg).expect("落盘");
        std::fs::remove_file(&png).expect("删图");
        let err = store.load_messages(&meta.id).expect_err("必须 fail-loud");
        let s = err.to_string();
        assert!(s.contains("不可读"), "文案须说明不可访问：{s}");
    }

    /// TC-AC3-5：**无来源路径**（如 stdin）⇒ 内联 base64 往返。
    #[test]
    fn t129_inline_base64_roundtrip_no_path() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("内联").expect("建会话");
        let msg = ChatMessage::new(Role::User, "无来源").with_image(img(None, b"\x01\x02\x03"));
        let rec = store.append_chat_message(&meta.id, &msg).expect("落盘");
        assert_eq!(rec.blocks.len(), 2);
        let raw = raw_journal(&store, &meta.id);
        assert!(raw.contains("data_b64"), "无路径须内联：{raw}");

        let back = store.load_messages(&meta.id).expect("还原");
        match &back[0].blocks[1] {
            ContentBlock::Image(i) => assert_eq!(i.data, b"\x01\x02\x03", "内联字节等价"),
            other => panic!("应为图像块：{other:?}"),
        }
    }

    /// TC-AC3-6：落盘时**内存字节 ≠ 磁盘文件** ⇒ fail-loud，且不留半条消息。
    #[test]
    fn t129_memory_disk_mismatch_fails_loud_on_persist() {
        let dir = tmp();
        let store = SessionStore::open(dir.path(), None).expect("开库");
        let meta = store.create_session("不一致").expect("建会话");
        let png = write_png(dir.path(), "c.png", b"DISK");
        let msg = ChatMessage::new(Role::User, "看图").with_image(img(Some(&png), b"MEM"));
        let err = store
            .append_chat_message(&meta.id, &msg)
            .expect_err("必须 fail-loud");
        assert!(err.to_string().contains("不一致"), "{err}");
        assert!(
            store.load_messages(&meta.id).expect("读").is_empty(),
            "失败不得留下半条消息"
        );
    }
}

// ═══ #165：provenance 回放缺口修复测试（ADR-032 确认-1 B）═══
#[cfg(test)]
mod i165_tests {
    use super::*;

    fn tmp_root(tag: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("soxbot-i165-{tag}-{}-{}", tag, std::process::id()));
        std::fs::create_dir_all(&d).expect("建临时根");
        d
    }

    #[test]
    fn i165_append_and_replay_provenance_roundtrip() {
        let root = tmp_root("rt");
        let store = SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("I165").expect("建会话");
        // 普通 User 消息（false ⇒ 不落键）。
        store
            .append_message(&meta.id, Role::User, "普通目标")
            .expect("写普通消息");
        // provenance 消息（true ⇒ 落键）。
        let rec = store
            .append_message_provenance(
                &meta.id,
                Role::User,
                "[后台任务 t1 完成] exit: 0\n摘要",
                true,
            )
            .expect("写 provenance 消息");
        assert!(rec.is_tool_output, "写入返回的记录须带标记");

        // 回放：load_messages 置位。
        let hist = store.load_messages(&meta.id).expect("读历史");
        assert_eq!(hist.len(), 2);
        assert!(!hist[0].is_tool_output, "普通消息不置位");
        assert!(hist[1].is_tool_output, "provenance 消息回放置位");

        // 装配后历史（load_assembled_history）同样置位（无压缩标记路径）。
        let assembled = store.load_assembled_history(&meta.id).expect("装配历史");
        assert!(assembled[1].is_tool_output, "装配路径同样置位");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn i165_false_flag_serializes_to_old_bytes() {
        // false ⇒ 序列化省略键 ⇒ 旧格式字节兼容（旧读者零变化）。
        let rec_false = MessageRecord {
            seq: 1,
            ts_ms: 0,
            role: Role::User,
            text: "x".into(),
            blocks: Vec::new(),
            is_tool_output: false,
        };
        let json = serde_json::to_string(&rec_false).expect("序列化");
        assert!(
            !json.contains("is_tool_output"),
            "false 不得落键（字节兼容）：{json}"
        );
        // 旧格式行（无键）⇒ serde default false。
        let old_line = r#"{"seq":1,"ts_ms":0,"role":"user","text":"x"}"#;
        let back: MessageRecord = serde_json::from_str(old_line).expect("旧格式必须可读");
        assert!(!back.is_tool_output, "旧行 default false");
        let rec_true = MessageRecord {
            is_tool_output: true,
            ..rec_false.clone()
        };
        let json_true = serde_json::to_string(&rec_true).expect("序列化");
        assert!(
            json_true.contains("\"is_tool_output\":true"),
            "true 须落键：{json_true}"
        );
    }

    #[test]
    fn i165_old_journal_file_reads_flag_false() {
        // 手写旧格式 journal 文件（无 is_tool_output 键）⇒ 读取零变化（只增不改）。
        let root = tmp_root("old");
        let store = SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("I165Old").expect("建会话");
        let path = store.journal_path(&meta.id);
        let old = format!(
            "{{\"type\":\"header\",\"schema_version\":3,\"session_id\":\"{}\",\"created_at_ms\":1}}\n{{\"type\":\"message\",\"seq\":1,\"ts_ms\":2,\"role\":\"user\",\"text\":\"旧消息\"}}\n",
            meta.id
        );
        std::fs::write(&path, old).expect("写旧格式 journal");
        let hist = store.load_messages(&meta.id).expect("读旧文件");
        assert_eq!(hist.len(), 1);
        assert!(hist[0].text_ref() == "旧消息");
        assert!(!hist[0].is_tool_output, "旧文件无键 ⇒ default false");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **#233 AC-1/AC-2**：删除成功 ⇒ 4 类载体全清（含 `runs` 级联）+ tombstone 留痕。
    #[test]
    fn i233_delete_session_clears_all_carriers_and_leaves_tombstone() {
        let root = tmp_root("del1");
        let store = SessionStore::open(root.join("sessions"), None).expect("开库");
        let keep = store.create_session("留着").expect("建 keep");
        let meta = store.create_session("要删").expect("建 meta");
        store.append_message(&meta.id, Role::User, "一条").expect("追加");
        let run = store.start_run(&meta.id).expect("起 run");
        store
            .mark_run(&run.id, RunState::Completed)
            .expect("收尾 run");
        let journal = store.journal_path(&meta.id);
        assert!(journal.exists(), "删除前 journal 在位");

        let deleted = store
            .delete_session(&meta.id, "test", None)
            .expect("删除成功");
        assert_eq!(deleted.id, meta.id);
        assert_eq!(deleted.title, "要删");

        // AC-2：4 类载体全清（sessions 行 / runs 级联 / jsonl / session_bindings）。
        assert!(
            matches!(
                store.get(&meta.id).expect_err("删后 get 必须 NotFound"),
                SessionError::NotFound { .. }
            ),
            "get 必须 NotFound"
        );
        assert!(
            !store.list().expect("列表").iter().any(|m| m.id == meta.id),
            "list 不含它"
        );
        assert!(!journal.exists(), "jsonl 已删");
        {
            let conn = store.lock().expect("锁");
            let runs: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM runs WHERE session_id=?1",
                    params![meta.id],
                    |r| r.get(0),
                )
                .expect("查 runs");
            assert_eq!(runs, 0, "runs 行必须级联消失");
            let bindings: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM session_bindings WHERE session_id=?1",
                    params![meta.id],
                    |r| r.get(0),
                )
                .expect("查 bindings");
            assert_eq!(bindings, 0, "session_bindings 行必须一起删（Q4=A）");
        }
        // AC-5：tombstone 留痕有记录（id / 标题 / 时间 / 谁）。
        let t = store.list_tombstones().expect("查留痕");
        let rec = t.iter().find(|r| r.session_id == meta.id).expect("有留痕");
        assert_eq!(rec.title, "要删");
        assert_eq!(rec.deleted_by, "test");
        assert_eq!(rec.message_count, 1);
        assert!(rec.deleted_at_ms > 0, "删除时间戳必须为真值");
        // AC-6：其余会话逐字节不变（反向对照——删除不是「清库」）。
        let got = store.get(&keep.id).expect("keep 仍在");
        assert_eq!(got.meta.title, "留着");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **#233 AC-4**：不存在的 id ⇒ NotFound（不静默成功）；**AC-3 反向对照**由 server 层测。
    #[test]
    fn i233_delete_missing_session_is_not_found() {
        let root = tmp_root("del2");
        let store = SessionStore::open(root.join("sessions"), None).expect("开库");
        let e = store
            .delete_session("no-such-id", "test", None)
            .expect_err("未知 id 必须报错");
        assert!(matches!(e, SessionError::NotFound { .. }), "{e:?}");
        assert!(store.list_tombstones().expect("留痕").is_empty(), "不得留痕");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **#233 Q5=A**：有活动 run（queued/running）⇒ 拒删，且**一处都没动**。
    #[test]
    fn i233_delete_refused_while_run_active() {
        let root = tmp_root("del3");
        let store = SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("跑着").expect("建");
        let run = store.start_run(&meta.id).expect("起 run");
        store.mark_run(&run.id, RunState::Running).expect("running");
        let e = store
            .delete_session(&meta.id, "test", None)
            .expect_err("活动 run 必须拒删");
        match e {
            SessionError::DeleteWhileRunning { active, .. } => assert_eq!(active, 1),
            other => panic!("期望 DeleteWhileRunning，得到 {other:?}"),
        }
        // 反向对照：一条都没动。
        assert!(store.get(&meta.id).is_ok(), "会话仍在");
        assert!(store.journal_path(&meta.id).exists(), "journal 仍在");
        assert!(store.list_tombstones().expect("留痕").is_empty());
        std::fs::remove_dir_all(&root).ok();
    }
}
