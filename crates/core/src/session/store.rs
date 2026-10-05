//! `SessionStore`：SQLite（WAL）索引 + 会话文件（JSONL）的存储门面。
//!
//! 语义锚点（Epic #3 §4.10 + §4.3）：
//! - **E5 崩溃恢复**：open 时把 `queued|running` 的 Run 标记为 `interrupted`
//!   （Run **不自动续跑**），并回写 journal；`session.get` 可见（[`SessionView::runs`]）。
//! - **E7 落盘时机**：运行中 = 逐条 append（增量）；`draining` 前强制 =
//!   [`SessionStore::flush_for_drain`]（全 journal fsync + WAL checkpoint TRUNCATE）。
//! - **版本纪律**：库表带 `schema_version`；旧于当前 ⇒ 迁移（[`migrate`]）；
//!   新于当前 ⇒ 拒绝打开（fail-closed）。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{Connection, params};

use super::error::SessionError;
use super::journal::SessionJournal;
use super::migrate::MigrationStep;
use super::model::{
    CURRENT_SCHEMA_VERSION, EventRecord, JournalLine, MessageRecord, Role, RunRecord, RunState,
    SessionMeta, SessionStatus, SessionView, now_ms,
};
use crate::provider::client::ChatMessage;

/// 会话存储门面（`Connection` 非 `Sync` ⇒ `Mutex` 包裹；M1a 单守护进程低并发）。
#[derive(Debug)]
pub struct SessionStore {
    conn: Mutex<Connection>,
    sessions_dir: PathBuf,
    logs_dir: Option<PathBuf>,
    migrations: Vec<MigrationStep>,
}

impl SessionStore {
    /// 打开（默认迁移注册表 = 空；M1a 首发无历史版本）。
    ///
    /// 自动执行：建目录 → 开库（WAL）→ ensure_schema（含迁移）→ **E5 recover**。
    pub fn open(
        sessions_dir: impl Into<PathBuf>,
        logs_dir: Option<&Path>,
    ) -> Result<Self, SessionError> {
        Self::open_with_migrations(sessions_dir, logs_dir, Vec::new())
    }

    /// 打开并注入迁移注册表（测试与未来版本演进用）。
    pub fn open_with_migrations(
        sessions_dir: impl Into<PathBuf>,
        logs_dir: Option<&Path>,
        migrations: Vec<MigrationStep>,
    ) -> Result<Self, SessionError> {
        let sessions_dir = sessions_dir.into();
        std::fs::create_dir_all(&sessions_dir)
            .map_err(|e| SessionError::io("创建会话目录", &sessions_dir, e))?;
        let db_path = Self::db_path(&sessions_dir);
        let conn = Connection::open(&db_path).map_err(|e| SessionError::db("打开索引库", e))?;
        Self::configure(&conn, &db_path)?;
        let conn = Self::ensure_schema(conn, &db_path, logs_dir, &migrations)?;
        let store = Self {
            conn: Mutex::new(conn),
            sessions_dir,
            logs_dir: logs_dir.map(Path::to_path_buf),
            migrations,
        };
        // E5：启动即恢复（unfinished ⇒ interrupted），调用方无需记得调。
        store.recover_unfinished()?;
        Ok(store)
    }

    /// 索引库路径（`<sessions_dir>/index.db`）。
    #[must_use]
    pub fn db_path(sessions_dir: &Path) -> PathBuf {
        sessions_dir.join("index.db")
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
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| SessionError::db("设置 WAL", e))?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .map_err(|e| SessionError::db("读取 journal_mode", e))?;
        ensure_wal_mode(&mode, db_path)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(|e| SessionError::db("设置 synchronous", e))?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| SessionError::db("启用外键", e))?;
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
            .map_err(|e| SessionError::db("探测 meta 表", e))?;
        if !has_meta {
            conn.execute_batch(
                "BEGIN;
                 CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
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
                 COMMIT;",
            )
            .map_err(|e| SessionError::db("初始化 schema v1", e))?;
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
                detail: "缺失或非整数".into(),
            })?;
        if version > CURRENT_SCHEMA_VERSION {
            return Err(SessionError::SchemaTooNew {
                what: "数据库".into(),
                found: version,
                current: CURRENT_SCHEMA_VERSION,
                path: db_path.to_path_buf(),
            });
        }
        if version < CURRENT_SCHEMA_VERSION {
            return super::migrate::migrate_schema(conn, db_path, logs_dir, migrations, version);
        }
        Ok(conn)
    }

    // ── 会话 ────────────────────────────────────────────────────────────────

    /// 新建会话（ID 自动生成 UUID v4）。
    pub fn create_session(&self, title: &str) -> Result<SessionMeta, SessionError> {
        self.create_session_with_id(&uuid::Uuid::new_v4().to_string(), title)
    }

    /// 新建会话（**显式 ID**；测试与恢复工具用）。
    ///
    /// 先建 journal（create_new），再插 DB 行；**DB 失败 ⇒ 回滚删除 journal**（不留半成品）。
    pub fn create_session_with_id(
        &self,
        id: &str,
        title: &str,
    ) -> Result<SessionMeta, SessionError> {
        let now = now_ms();
        let journal_path = self.journal_path(id);
        SessionJournal::create(&journal_path, id)?;
        let insert = {
            let conn = self.lock()?;
            conn.execute(
                "INSERT INTO sessions(id, title, status, created_at_ms, updated_at_ms, message_count, journal_file)
                 VALUES (?1, ?2, 'active', ?3, ?3, 0, ?4)",
                params![id, title, now, journal_path.file_name().and_then(|s| s.to_str()).unwrap_or_default()],
            )
            .map_err(|e| SessionError::db("插入会话行", e))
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
        })
    }

    /// 列出会话（`updated_at` 降序；`runtime status` 的会话数来源）。
    pub fn list(&self) -> Result<Vec<SessionMeta>, SessionError> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, status, created_at_ms, updated_at_ms, message_count
                      FROM sessions ORDER BY updated_at_ms DESC, created_at_ms DESC",
            )
            .map_err(|e| SessionError::db("查询会话列表", e))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .map_err(|e| SessionError::db("枚举会话行", e))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, title, status, created_at_ms, updated_at_ms, message_count) =
                row.map_err(|e| SessionError::db("读取会话行", e))?;
            let status =
                SessionStatus::parse(&status).map_err(|detail| SessionError::CorruptRow {
                    table: "sessions",
                    id: id.clone(),
                    detail,
                })?;
            out.push(SessionMeta {
                id,
                title,
                status,
                created_at_ms,
                updated_at_ms,
                message_count: u64::try_from(message_count).unwrap_or(0),
            });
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

    /// 读取会话（元数据 + 回放消息 + Run 列表，含 `interrupted`——E5 可见性）。
    ///
    /// `resume` 与 [`Self::get`] 同体：恢复**绝不**续跑 Run，只如实返回状态。
    pub fn get(&self, session_id: &str) -> Result<SessionView, SessionError> {
        let meta = self.meta_of(session_id)?;
        let runs = self.runs_of(session_id)?;
        let messages = SessionJournal::open(self.journal_path(session_id))?.messages();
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
        let record = {
            let mut j = SessionJournal::open(self.journal_path(session_id))?;
            j.append_message(role, text)?
        };
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET message_count = message_count + 1, updated_at_ms = ?2
                 WHERE id = ?1",
                params![session_id, record.ts_ms],
            )
            .map_err(|e| SessionError::db("更新消息计数", e))?;
        }
        Ok(record)
    }

    /// 追加事件（不进消息计数；`updated_at` 前移）。
    pub fn append_event(
        &self,
        session_id: &str,
        kind: &str,
        payload: serde_json::Value,
    ) -> Result<EventRecord, SessionError> {
        let record = {
            let mut j = SessionJournal::open(self.journal_path(session_id))?;
            j.append_event(kind, payload)?
        };
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET updated_at_ms = ?2 WHERE id = ?1",
                params![session_id, record.ts_ms],
            )
            .map_err(|e| SessionError::db("更新会话时间", e))?;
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
            .map_err(|e| SessionError::db("插入 Run 行", e))?;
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
            .map_err(|e| SessionError::db("更新 Run 状态", e))?;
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
                .map_err(|e| SessionError::db("查询未完成 Run", e))?;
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
                .map_err(|e| SessionError::db("枚举未完成 Run", e))?;
            let mut out = Vec::new();
            for row in rows {
                let (id, session_id, state, created_at_ms, updated_at_ms) =
                    row.map_err(|e| SessionError::db("读取 Run 行", e))?;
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
        let entries = std::fs::read_dir(&self.sessions_dir)
            .map_err(|e| SessionError::io("枚举会话目录", &self.sessions_dir, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| SessionError::io("读取目录项", &self.sessions_dir, e))?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                let f = std::fs::OpenOptions::new()
                    .append(true)
                    .open(&path)
                    .map_err(|e| SessionError::io("打开会话文件以强制落盘", &path, e))?;
                f.sync_all()
                    .map_err(|e| SessionError::io("强制落盘会话文件", &path, e))?;
            }
        }
        Ok(())
    }

    // ── 内部 ────────────────────────────────────────────────────────────────

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, SessionError> {
        self.conn.lock().map_err(|_| SessionError::Db {
            op: "获取连接锁",
            source: rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(1),
                Some("会话连接锁中毒（持有方曾 panic）".into()),
            ),
        })
    }

    /// 会话消息 → ChatMessage（#106-T2 会话连续性：续跑历史来源）。
    pub fn load_messages(&self, session_id: &str) -> Result<Vec<ChatMessage>, SessionError> {
        let j = SessionJournal::open(self.journal_path(session_id))?;
        Ok(j.messages()
            .into_iter()
            .map(|m| ChatMessage::new(m.role, m.text))
            .collect())
    }

    /// 前缀复制（#106-T2 /fork /clone）：`upto`=journal **seq 上限（含）**；None=全量
    ///（/clone 特例）。新会话 title = 源 title +「（fork）」；seq 重编号（顺序不变）。
    pub fn fork_session(
        &self,
        session_id: &str,
        upto: Option<u64>,
    ) -> Result<SessionMeta, SessionError> {
        let src_meta = self.meta_of(session_id)?;
        let src = SessionJournal::open(self.journal_path(session_id))?;
        let new_title = format!("{}（fork）", src_meta.title);
        let dest_meta = self.create_session(&new_title)?;
        let mut dest = SessionJournal::open(self.journal_path(&dest_meta.id))?;
        let msg_count = copy_journal_lines(&src, &mut dest, upto)?;
        // DB 计数同步（create_session 落 0；复制后以实数为准）。
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET message_count=?2, updated_at_ms=?3 WHERE id=?1",
                params![dest_meta.id, msg_count as i64, now_ms()],
            )
            .map_err(|e| SessionError::db("fork 计数同步", e))?;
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
            .map_err(|e| SessionError::db("重命名会话", e))?;
        if n == 0 {
            return Err(SessionError::NotFound {
                entity: "会话",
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
        let src = SessionJournal::open(path)?;
        let dest_meta = self.create_session(title)?;
        let mut dest = SessionJournal::open(self.journal_path(&dest_meta.id))?;
        let msg_count = copy_journal_lines(&src, &mut dest, None)?;
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE sessions SET message_count=?2, updated_at_ms=?3 WHERE id=?1",
                params![dest_meta.id, msg_count as i64, now_ms()],
            )
            .map_err(|e| SessionError::db("导入计数同步", e))?;
        }
        Ok(dest_meta)
    }

    fn meta_of(&self, session_id: &str) -> Result<SessionMeta, SessionError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, title, status, created_at_ms, updated_at_ms, message_count
                 FROM sessions WHERE id = ?1",
                params![session_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => SessionError::NotFound {
                    entity: "会话",
                    id: session_id.to_string(),
                },
                other => SessionError::db("查询会话", other),
            })?;
        let (id, title, status, created_at_ms, updated_at_ms, message_count) = row;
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
        })
    }

    fn runs_of(&self, session_id: &str) -> Result<Vec<RunRecord>, SessionError> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, state, created_at_ms, updated_at_ms
                      FROM runs WHERE session_id = ?1 ORDER BY created_at_ms, id",
            )
            .map_err(|e| SessionError::db("查询会话 Run", e))?;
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
            .map_err(|e| SessionError::db("枚举会话 Run", e))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, session_id, state, created_at_ms, updated_at_ms) =
                row.map_err(|e| SessionError::db("读取 Run 行", e))?;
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
                    entity: "Run",
                    id: run_id.to_string(),
                },
                other => SessionError::db("查询 Run", other),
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
        let mut j = SessionJournal::open(self.journal_path(session_id))?;
        j.append_run_state(run_id, state)?;
        Ok(())
    }
}

/// WAL 生效断言（静默降级 = 假持久化；独立成函数以便测试注入非法模式串）。
fn ensure_wal_mode(mode: &str, db_path: &Path) -> Result<(), SessionError> {
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(SessionError::Io {
            op: format!("WAL 未生效（journal_mode={mode}）；请检查文件系统（如网络盘不支持 WAL）"),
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
            JournalLine::Message { role, text, .. } => {
                dest.append_message(*role, text)?;
                msg_count += 1;
            }
            JournalLine::Event { kind, payload, .. } => {
                dest.append_event(kind, payload.clone())?;
            }
            JournalLine::RunState { run_id, state, .. } => {
                dest.append_run_state(run_id, *state)?;
            }
            JournalLine::Header { .. } => {}
        }
        // seq 上限裁剪：当前行 seq ≥ upto ⇒ 停（lines 顺序即 seq 序）。
        let seq = match line {
            JournalLine::Message { seq, .. }
            | JournalLine::Event { seq, .. }
            | JournalLine::RunState { seq, .. } => Some(*seq),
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
        assert!(matches!(e2, SessionError::CorruptRow { table, .. } if table == "runs"), "{e2:?}");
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
    fn wal_is_enforced_and_fresh_schema_is_v1() {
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
        assert_eq!(v, "1");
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
                    entity: "会话", ..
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
            matches!(err, SessionError::NotFound { entity: "Run", .. }),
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
                    entity: "会话", ..
                }
            ),
            "{err:?}"
        );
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
        let store = SessionStore::open_with_migrations(&dir, Some(&logs), vec![step_v0_to_v1()])
            .expect("带注册表重开");
        // 迁移体生效。
        let conn = Connection::open(SessionStore::db_path(&dir)).expect("旁路开库");
        assert!(
            conn.query_row("SELECT COUNT(*) FROM migrated_marker", [], |r| r
                .get::<_, i64>(0))
                .is_ok(),
            "v0→v1 步骤必须已执行"
        );
        let v: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get(0),
            )
            .expect("读版本");
        assert_eq!(v, "1", "版本必须写回");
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
        let err =
            SessionStore::open_with_migrations(&dir, Some(&logs), vec![bad]).expect_err("必须失败");
        match &err {
            SessionError::MigrationFailed {
                from: 0,
                to: 1,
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
        let store = SessionStore::open_with_migrations(&dir, None, vec![step_v0_to_v1()])
            .expect("带注册表重开成功");
        assert_eq!(store.list().expect("列表").len(), 1);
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
                    current: 1,
                    ..
                }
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
                    op: "获取连接锁",
                    ..
                }
            ),
            "{err:?}"
        );
        assert!(err.to_string().contains("中毒"), "{err}");
    }
}
