//! #230：Project Harness 的落盘面（SQLite，`<sessions_dir>/index.db` 的 v4 表）。
//!
//! T3–T9 落了纯判定层（`project::memory` / `project::binding` 等），但那些结构都是内存
//! 索引：进程重启即失。本模块把**判定层原样接到磁盘上**——判定仍只有一处
//! （[`crate::project::memory::judge_write`]、[`BindingRegistry::bind`]），本模块只负责
//! 「读写哪一行」。
//!
//! 三件事：
//!
//! 1. **建库/迁移**：复用 `session::migrate` 的既有机制（备份 → 事务 → 回滚），
//!    走 `default_migrations()` 的 `v3 → v4` 步（纯加两张表，不动既有行）；
//! 2. **Project Memory 落盘**：`project_memory` 表，`(project_id, topic)` 主键；
//!    OCC 在 `BEGIN IMMEDIATE` 事务内重读版本令牌再判定（并发写不静默覆盖）；
//! 3. **Session 归属落盘**：`session_bindings` 表；旧会话（v1–v3 无该行）一律「未归属」。
//!
//! 边界（诚实）：本轮只做存储层，**不做** TUI/CLI 接线、不改 `SessionMeta` 的字段
//! （`sessions` 表列与语义一字未改）。令牌用真 SHA-256（见 `memory::version_token`）。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::Connection;

use crate::project::binding::{
    BindingError, BindingRegistry, LegacySession, SessionBinding, SessionRole, migrate_legacy_batch,
};
use crate::project::memory::{
    MemoryEntry, MemoryError, MemoryIndexItem, MemoryLimits, MemoryOrigin, MemoryStatus,
    MemoryTrust, MemoryWrite, MemoryWriteOutcome, judge_write, preview_of,
};
use crate::session::error::SessionError;

/// 落盘面错误：迁移/IO 走 [`SessionError`]（既有可操作文案），判定走判定层的错误类型。
///
/// 三层分开是为了让调用方按「要不要重试 / 要不要改请求 / 要不要报维护」分流，
/// 不把判定错误（如 `VersionConflict`）压成一句「数据库错误」。
#[derive(Debug)]
pub enum StoreError {
    /// 打开数据库 / 迁移 / SQLite 读写失败。
    Session(SessionError),
    /// Project Memory 判定被拒（阈值、来源策略、OCC 冲突、跨 Project …）。
    Memory(MemoryError),
    /// Session 归属判定被拒（跨 Project、重复绑定、Thread 已有 Primary …）。
    Binding(BindingError),
    /// 旧会话批量迁移有失败项（AC-1 / AC-9：fail-closed，原数据保留）。
    LegacyMigration { session_id: String, detail: String },
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Session(e) => write!(f, "{e}"),
            StoreError::Memory(e) => write!(f, "{e}"),
            StoreError::Binding(e) => write!(f, "{e}"),
            StoreError::LegacyMigration {
                session_id,
                detail,
            } => write!(
                f,
                "project: legacy session migration failed at `{session_id}`: {detail} (no row written)"
            ),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<SessionError> for StoreError {
    fn from(e: SessionError) -> Self {
        StoreError::Session(e)
    }
}

impl From<MemoryError> for StoreError {
    fn from(e: MemoryError) -> Self {
        StoreError::Memory(e)
    }
}

impl From<BindingError> for StoreError {
    fn from(e: BindingError) -> Self {
        StoreError::Binding(e)
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Session(SessionError::db(
            crate::session::error::SessionIoOp::Store(&crate::i18n::Key::SesOpProjectStore),
            e,
        ))
    }
}

/// Project 落盘面门面（同一个 `index.db`，`Connection` 非 `Sync` ⇒ `Mutex` 包裹）。
///
/// 打开即跑迁移（与 `SessionStore` 共用 [`crate::session::store::open_index_connection`]）：
/// 旧 v1/v2/v3 库会被链式迁到 v4 并留 `.bak`；失败 ⇒ 自动还原 + `MigrationFailed`。
pub struct ProjectStore {
    conn: Mutex<Connection>,
    sessions_dir: PathBuf,
}

impl std::fmt::Debug for ProjectStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectStore")
            .field("sessions_dir", &self.sessions_dir)
            .finish_non_exhaustive()
    }
}

/// 只读落盘面快照（#231 后续：诊断面读库，**不创建、不迁移、不改状态**）。
///
/// 与 [`ProjectStore::open`] 的区别是**语义**而不是实现细节：`open` 会建目录、开库、
/// 跑迁移——那是启动路径该干的事；诊断命令（`soxbot project status`）如果走它，
/// 一次「看一眼」就会改磁盘状态。所以本入口按**只读**打开，库不存在 ⇒ `Ok(None)`
/// （调用方报「未初始化」，不假装有数据）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoreSnapshot {
    /// 数据库文件是否存在（`false` ⇒ 从未初始化）。
    pub has_db: bool,
    /// `meta.schema_version`（库存在但读不到 ⇒ `None`）。
    pub schema_version: Option<u32>,
    /// `project_memory` 的行数（库未初始化 / 表缺失 ⇒ 0）。
    pub memory_rows: usize,
    /// 涉及的 Project 数（`project_memory` 的 distinct `project_id`）。
    pub memory_projects: usize,
    /// `session_bindings` 的行数。
    pub binding_rows: usize,
    /// 其中已归属 Project 的行数。
    pub assigned_rows: usize,
    /// 未归属（`project_id IS NULL`）的行数——旧会话迁移后的形态。
    pub unassigned_rows: usize,
}

impl ProjectStore {
    /// **只读**快照：不建目录、不建库、不迁移、不写任何东西。
    ///
    /// 库不存在 ⇒ `Ok(StoreSnapshot{has_db:false, ..})`，**不报错**（诊断命令不该因为
    /// 「还没初始化」而 fail）；库存在但读不动（损坏 / 版本超前）⇒ `Err`，由调用方
    /// 如实打印失败原因。
    pub fn read_snapshot(sessions_dir: &Path) -> Result<StoreSnapshot, StoreError> {
        let db_path = crate::session::store::SessionStore::db_path(sessions_dir);
        if !db_path.is_file() {
            return Ok(StoreSnapshot::default());
        }
        let conn = Connection::open_with_flags(
            &db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        // 版本（读不到 ⇒ None；表不存在 / 值非整数都算读不到）。
        let schema_version: Option<u32> = conn
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|v| v.parse().ok());
        // 表缺失（旧库还没迁到 v4）⇒ 计数 0，不报错（诊断要能看着旧库）。
        let count = |sql: &str| -> usize {
            conn.query_row(sql, [], |r| r.get::<_, i64>(0))
                .map(|n| usize::try_from(n).unwrap_or(0))
                .unwrap_or(0)
        };
        let memory_rows = count("SELECT COUNT(*) FROM project_memory");
        let memory_projects = count("SELECT COUNT(DISTINCT project_id) FROM project_memory");
        let binding_rows = count("SELECT COUNT(*) FROM session_bindings");
        let assigned_rows = count(
            "SELECT COUNT(*) FROM session_bindings WHERE project_id IS NOT NULL",
        );
        let unassigned_rows = count(
            "SELECT COUNT(*) FROM session_bindings WHERE project_id IS NULL",
        );
        Ok(StoreSnapshot {
            has_db: true,
            schema_version,
            memory_rows,
            memory_projects,
            binding_rows,
            assigned_rows,
            unassigned_rows,
        })
    }

    /// 打开（建目录 → 开库 → 迁移到 v4 → 落盘面就绪）。
    ///
    /// `logs_dir` 与 `SessionStore::open` 同义：`Some` ⇒ 迁移写 `migrations.jsonl`。
    pub fn open(sessions_dir: impl Into<PathBuf>, logs_dir: Option<&Path>) -> Result<Self, StoreError> {
        let sessions_dir = sessions_dir.into();
        let conn = crate::session::store::open_index_connection(
            &sessions_dir,
            logs_dir,
            &crate::session::store::default_migrations(),
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
            sessions_dir,
        })
    }

    /// 数据库路径（`<sessions_dir>/index.db`）。
    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        crate::session::store::SessionStore::db_path(&self.sessions_dir)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StoreError> {
        self.conn
            .lock()
            .map_err(|_| StoreError::Session(SessionError::CorruptRow {
                table: "project_store",
                id: "<lock>".into(),
                detail: "connection lock poisoned".into(),
            }))
    }

    // ── Project Memory（AC-3 / AC-4）────────────────────────────────────────

    /// 读一条记忆。**跨 Project 拒绝并指名归属**（与内存判定层同口径，排序确定）。
    pub fn memory_read(&self, project_id: &str, topic: &str) -> Result<MemoryEntry, StoreError> {
        let topic = topic.trim();
        let conn = self.lock()?;
        if let Some(entry) = query_entry(&conn, project_id, topic)? {
            return Ok(entry);
        }
        // 不在本 Project：看是不是别家的（指名归属，取字典序最小 → 确定性）。
        let owner: Option<String> = conn
            .query_row(
                "SELECT project_id FROM project_memory
                 WHERE topic = ?1 AND project_id <> ?2
                 ORDER BY project_id LIMIT 1",
                rusqlite::params![topic, project_id],
                |r| r.get::<_, String>(0),
            )
            .ok();
        match owner {
            Some(owner) => Err(StoreError::Memory(MemoryError::CrossProject { owner })),
            None => Err(StoreError::Memory(MemoryError::NoSuchTopic(
                topic.to_string(),
            ))),
        }
    }

    /// 某 Project 的主题清单（按 topic 升序，确定性）。
    pub fn memory_topics(&self, project_id: &str) -> Result<Vec<String>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT topic FROM project_memory WHERE project_id = ?1 ORDER BY topic")?;
        let rows = stmt.query_map(rusqlite::params![project_id], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// `memory_list`：列目录（按 Project 隔离）+ 可选预览；`prefix` 按 topic 字面前缀匹配。
    ///
    /// 与 [`crate::project::memory::MemoryStore::list`] 同口径（前导 `/` 剥掉）。
    pub fn memory_list(
        &self,
        project_id: &str,
        prefix: Option<&str>,
        include_preview: bool,
    ) -> Result<Vec<MemoryIndexItem>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT topic, name, description, version, status, content
             FROM project_memory WHERE project_id = ?1 ORDER BY topic",
        )?;
        let rows = stmt.query_map(rusqlite::params![project_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let normalized = prefix.map(|p| p.trim_start_matches('/'));
        let mut items = Vec::new();
        for row in rows {
            let (topic, name, description, version, status, content) = row?;
            if let Some(p) = normalized {
                if !topic.starts_with(p) {
                    continue;
                }
            }
            items.push(MemoryIndexItem {
                topic,
                name,
                description,
                version,
                status: MemoryStatus::parse(&status)?,
                preview: if include_preview {
                    Some(preview_of(&content))
                } else {
                    None
                },
            });
        }
        Ok(items)
    }

    /// 写入（OCC 落盘）：**在 `BEGIN IMMEDIATE` 事务内**重读版本令牌再判定。
    ///
    /// 判定本身是 [`judge_write`]（与内存实现**同一份**）；拒绝时事务回滚、
    /// 已有行一个字节都不动（AC-4）。并发写：后到者拿到前者的令牌 ⇒
    /// `VersionConflict`，不静默覆盖。
    pub fn memory_write(
        &self,
        write: &MemoryWrite,
        limits: &MemoryLimits,
    ) -> Result<MemoryWriteOutcome, StoreError> {
        let topic = write.topic.trim().to_string();
        let conn = self.lock()?;
        conn.execute_batch("BEGIN IMMEDIATE;")?;
        let outcome = (|| -> Result<MemoryWriteOutcome, StoreError> {
            let existing: Option<String> = conn
                .query_row(
                    "SELECT version FROM project_memory WHERE project_id = ?1 AND topic = ?2",
                    rusqlite::params![write.project_id, topic],
                    |r| r.get::<_, String>(0),
                )
                .ok();
            let judged = judge_write(write, existing.as_deref(), limits)?;
            let refs = serde_json::to_string(&write.source_refs).map_err(|e| {
                StoreError::Memory(MemoryError::CorruptColumn {
                    column: "source_refs",
                    value: e.to_string(),
                })
            })?;
            if judged.created {
                conn.execute(
                    "INSERT INTO project_memory(
                       project_id, topic, name, description, content, source_refs,
                       origin, trust, status, version,
                       created_at_ms, updated_at_ms, updated_by)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12)",
                    rusqlite::params![
                        write.project_id,
                        judged.topic,
                        write.name,
                        write.description,
                        write.content,
                        refs,
                        write.origin.label(),
                        write.trust.label(),
                        judged.status.wire_name(),
                        judged.version,
                        write.now_ms,
                        write.writer,
                    ],
                )?;
            } else {
                conn.execute(
                    "UPDATE project_memory SET
                       name = ?3, description = ?4, content = ?5, source_refs = ?6,
                       origin = ?7, trust = ?8, status = ?9, version = ?10,
                       updated_at_ms = ?11, updated_by = ?12
                     WHERE project_id = ?1 AND topic = ?2",
                    rusqlite::params![
                        write.project_id,
                        judged.topic,
                        write.name,
                        write.description,
                        write.content,
                        refs,
                        write.origin.label(),
                        write.trust.label(),
                        judged.status.wire_name(),
                        judged.version,
                        write.now_ms,
                        write.writer,
                    ],
                )?;
            }
            Ok(MemoryWriteOutcome {
                version: judged.version,
                status: judged.status,
                created: judged.created,
            })
        })();
        match outcome {
            Ok(o) => {
                conn.execute_batch("COMMIT;")?;
                Ok(o)
            }
            Err(e) => {
                // 拒绝 ⇒ 回滚，既有行不动（AC-4）。
                let _ = conn.execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }

    // ── Session 归属（AC-5）─────────────────────────────────────────────────

    /// 读全部归属行（按 session_id 升序）。
    pub fn bindings(&self) -> Result<Vec<SessionBinding>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT session_id, project_id, thread_id, role
             FROM session_bindings ORDER BY session_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (session_id, project_id, thread_id, role) = row?;
            out.push(SessionBinding {
                session_id,
                project_id,
                thread_id,
                role: parse_role(&role)?,
            });
        }
        Ok(out)
    }

    /// 绑定一个 Session（判定规则走 [`BindingRegistry::bind`]，随后落盘该行）。
    pub fn bind(&self, binding: SessionBinding) -> Result<(), StoreError> {
        let session_id = binding.session_id.clone();
        let conn = self.lock()?;
        conn.execute_batch("BEGIN IMMEDIATE;")?;
        // 事务内重读（并发绑定：后到者看到前者已落盘的 Primary ⇒ 撞判定，不靠内存快照）。
        let existing = {
            let mut stmt = conn.prepare(
                "SELECT session_id, project_id, thread_id, role FROM session_bindings
                 ORDER BY session_id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (session_id, project_id, thread_id, role) = row?;
                out.push(SessionBinding {
                    session_id,
                    project_id,
                    thread_id,
                    role: parse_role(&role)?,
                });
            }
            out
        };
        let outcome = (|| -> Result<SessionBinding, StoreError> {
            let mut reg = BindingRegistry::new();
            for b in existing {
                reg.bind(b)?;
            }
            reg.bind(binding)?;
            let stored = reg
                .get(&session_id)
                .cloned()
                .ok_or_else(|| StoreError::Binding(BindingError::UnassignedSession(session_id.clone())))?;
            conn.execute(
                "INSERT INTO session_bindings(session_id, project_id, thread_id, role)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(session_id) DO UPDATE SET
                   project_id = excluded.project_id,
                   thread_id = excluded.thread_id,
                   role = excluded.role",
                rusqlite::params![
                    stored.session_id,
                    stored.project_id,
                    stored.thread_id,
                    role_label(stored.role),
                ],
            )?;
            Ok(stored)
        })();
        match outcome {
            Ok(_) => {
                conn.execute_batch("COMMIT;")?;
                Ok(())
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }

    /// 取一个 Session 的归属行（`None` = 没有行 = 未归属的旧会话）。
    pub fn binding_of(&self, session_id: &str) -> Result<Option<SessionBinding>, StoreError> {
        Ok(self
            .bindings()?
            .into_iter()
            .find(|b| b.session_id == session_id))
    }

    /// 某 Project 的全部 Session（按 session_id 排序）。
    pub fn sessions_of(&self, project_id: &str) -> Result<Vec<String>, StoreError> {
        Ok(self
            .bindings()?
            .into_iter()
            .filter(|b| b.project_id.as_deref() == Some(project_id))
            .map(|b| b.session_id)
            .collect())
    }

    /// 未归属的 Session（`project_id IS NULL`；旧会话的形态）。
    pub fn unassigned(&self) -> Result<Vec<String>, StoreError> {
        Ok(self
            .bindings()?
            .into_iter()
            .filter(|b| b.project_id.is_none())
            .map(|b| b.session_id)
            .collect())
    }

    /// 某 Thread 当前的 active Primary（若有）。
    pub fn active_primary(&self, thread_id: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .bindings()?
            .into_iter()
            .find(|b| b.role == SessionRole::Primary && b.thread_id.as_deref() == Some(thread_id))
            .map(|b| b.session_id))
    }

    /// 读归属（跨 Project 拒绝、未归属明确拒绝）——与内存判定层同口径。
    pub fn read_for_project(
        &self,
        session_id: &str,
        project_id: &str,
    ) -> Result<SessionBinding, StoreError> {
        match self.binding_of(session_id)? {
            None => Err(StoreError::Binding(BindingError::UnassignedSession(
                session_id.to_string(),
            ))),
            Some(b) => match b.project_id.as_deref() {
                None => Err(StoreError::Binding(BindingError::UnassignedSession(
                    session_id.to_string(),
                ))),
                Some(owner) if owner != project_id => Err(StoreError::Binding(
                    BindingError::CrossProject {
                        owner: owner.to_string(),
                    },
                )),
                Some(_) => Ok(b),
            },
        }
    }

    // ── 旧会话迁移执行（AC-1）────────────────────────────────────────────────

    /// 把既有 `sessions` 行**登记**为未归属绑定（幂等：已有绑定行则跳过）。
    ///
    /// 只写 `session_bindings`，**不改** `sessions` 行（AC-1：旧会话照常可读）。
    /// 判定走 [`crate::project::binding::migrate_legacy_batch`]（迁移规则只有一处）；
    /// 有失败项 ⇒ **整批不写**并返回 `requires_rollback` 的错误信息（fail-closed）。
    pub fn migrate_legacy_sessions(&self) -> Result<usize, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, cwd, model_provider, model_name FROM sessions ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(LegacySession {
                session_id: r.get::<_, String>(0)?,
                cwd: r.get::<_, Option<String>>(1)?,
                model_provider: r.get::<_, Option<String>>(2)?,
                model_name: r.get::<_, Option<String>>(3)?,
            })
        })?;
        let mut legacy = Vec::new();
        for row in rows {
            legacy.push(row?);
        }
        let batch = migrate_legacy_batch(&legacy);
        if batch.requires_rollback() {
            let (id, err) = batch
                .failed
                .first()
                .map(|(id, e)| (id.clone(), e.to_string()))
                .unwrap_or_else(|| ("<batch>".into(), "unknown".into()));
            return Err(StoreError::LegacyMigration {
                session_id: id,
                detail: err,
            });
        }
        conn.execute_batch("BEGIN IMMEDIATE;")?;
        let mut inserted = 0usize;
        let outcome = (|| -> Result<(), StoreError> {
            for migrated in &batch.migrated {
                let b = &migrated.binding;
                // 幂等：已有绑定行（含用户显式绑过 Project 的）一律不覆盖。
                inserted += conn.execute(
                    "INSERT OR IGNORE INTO session_bindings(session_id, project_id, thread_id, role)
                     VALUES (?1, NULL, NULL, ?2)",
                    rusqlite::params![b.session_id, role_label(b.role)],
                )?;
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => {
                conn.execute_batch("COMMIT;")?;
                Ok(inserted)
            }
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }
}

/// `role` 列的稳定串（与 serde 的 `snake_case` 同值：`primary` / `child`）。
fn role_label(role: SessionRole) -> &'static str {
    match role {
        SessionRole::Primary => "primary",
        SessionRole::Child => "child",
    }
}

/// 读回 `role` 列；未知值 fail-closed（不猜）。
fn parse_role(raw: &str) -> Result<SessionRole, StoreError> {
    match raw {
        "primary" => Ok(SessionRole::Primary),
        "child" => Ok(SessionRole::Child),
        other => Err(StoreError::Memory(MemoryError::CorruptColumn {
            column: "session_bindings.role",
            value: other.to_string(),
        })),
    }
}

/// 按 `(project_id, topic)` 查一行并还原成 [`MemoryEntry`]。
fn query_entry(
    conn: &Connection,
    project_id: &str,
    topic: &str,
) -> Result<Option<MemoryEntry>, StoreError> {
    let row = conn
        .query_row(
            "SELECT project_id, topic, name, description, content, source_refs,
                    origin, trust, status, version, created_at_ms, updated_at_ms, updated_by
             FROM project_memory WHERE project_id = ?1 AND topic = ?2",
            rusqlite::params![project_id, topic],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, i64>(10)?,
                    r.get::<_, i64>(11)?,
                    r.get::<_, String>(12)?,
                ))
            },
        )
        .ok();
    let Some((
        project_id,
        topic,
        name,
        description,
        content,
        source_refs,
        origin,
        trust,
        status,
        version,
        created_at_ms,
        updated_at_ms,
        updated_by,
    )) = row
    else {
        return Ok(None);
    };
    let source_refs: Vec<String> =
        serde_json::from_str(&source_refs).map_err(|e| {
            StoreError::Memory(MemoryError::CorruptColumn {
                column: "source_refs",
                value: e.to_string(),
            })
        })?;
    Ok(Some(MemoryEntry {
        project_id,
        topic,
        name,
        description,
        content,
        source_refs,
        origin: MemoryOrigin::parse(&origin)?,
        trust: MemoryTrust::parse(&trust)?,
        status: MemoryStatus::parse(&status)?,
        version,
        created_at_ms,
        updated_at_ms,
        updated_by,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::memory::{IfVersion, version_token};
    use crate::session::store::SessionStore;

    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn write(project: &str, topic: &str, content: &str) -> MemoryWrite {
        MemoryWrite::new(
            project,
            topic,
            "Retry design",
            "read when touching retry budget",
            content,
            MemoryOrigin::UserStatement,
        )
        .with_status(MemoryStatus::Confirmed)
    }

    fn limits() -> MemoryLimits {
        MemoryLimits::default()
    }

    /// **TC-AC1-1**：v3 旧库打开 ⇒ 迁到 v4、旧会话照常可读、归属列 = NULL（未归属）。
    #[test]
    fn tc_ac1_1_v3_database_opens_as_v4_and_legacy_sessions_stay_unassigned() {
        let d = tmp();
        let dir = d.path().join("sessions");
        std::fs::create_dir_all(&dir).expect("mkdir");
        // 造一个真实的 v3 库（v3 DDL：无 project_memory / session_bindings 两表）。
        {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("open v3");
            conn.execute_batch(
                "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE sessions(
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
                 CREATE TABLE runs(
                   id TEXT PRIMARY KEY,
                   session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                   state TEXT NOT NULL,
                   created_at_ms INTEGER NOT NULL,
                   updated_at_ms INTEGER NOT NULL
                 );
                 INSERT INTO meta(key, value) VALUES ('schema_version', 3);
                 INSERT INTO sessions(id, title, status, created_at_ms, updated_at_ms,
                                      message_count, journal_file, cwd, model_provider, model_name)
                 VALUES ('legacy-1', '旧会话', 'active', 1, 2, 3, 'legacy-1.jsonl',
                         '/ws/a', 'anthropic', 'opus');",
            )
            .expect("build v3");
        }
        let store = ProjectStore::open(&dir, None).expect("open + migrate");
        // 版本已升 v4，且两表已建。
        let v: String = {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("旁路");
            conn.query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get(0),
            )
            .expect("read version")
        };
        assert_eq!(v, "5", "v3 库必须链式迁到 v5（经 v4）");
        // 旧会话照常可读（sessions 表一字未改）。
        let sessions = SessionStore::open(&dir, None).expect("session store");
        let meta = sessions.meta("legacy-1").expect("旧会话可读");
        assert_eq!(meta.title, "旧会话");
        assert_eq!(meta.cwd.as_deref(), Some("/ws/a"));
        assert_eq!(meta.model_provider.as_deref(), Some("anthropic"));
        // 归属列 = NULL（未归属）——但还没有绑定行：binding_of ⇒ None 就是未归属。
        assert!(store.binding_of("legacy-1").expect("binding").is_none());
        // 迁移执行后：登记为未归属（project_id = NULL），可读、可显式绑定。
        let n = store.migrate_legacy_sessions().expect("migrate legacy");
        assert_eq!(n, 1, "一条旧会话登记一条未归属绑定");
        let b = store.binding_of("legacy-1").expect("binding").expect("row");
        assert_eq!(b.project_id, None, "迁移不猜 Project");
        assert_eq!(b.role, SessionRole::Primary);
        assert_eq!(store.unassigned().expect("unassigned"), vec!["legacy-1"]);
        // 幂等：再跑一次不重复插。
        assert_eq!(store.migrate_legacy_sessions().expect("again"), 0);
        // 迁移留一份 .bak。
        let baks = std::fs::read_dir(&dir)
            .expect("ls")
            .filter_map(Result::ok)
            .filter(|e| e.path().to_string_lossy().contains(".bak"))
            .count();
        assert_eq!(baks, 1, "迁移必须留备份");
    }

    /// **TC-AC2-1**：坏迁移步骤 ⇒ 备份还原、原库未损、fail-closed。
    #[test]
    fn tc_ac2_1_bad_migration_restores_backup_and_fails_closed() {
        let d = tmp();
        let dir = d.path().join("sessions");
        std::fs::create_dir_all(&dir).expect("mkdir");
        {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("open v3");
            conn.execute_batch(
                "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE sessions(
                   id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '',
                   status TEXT NOT NULL DEFAULT 'active',
                   created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL,
                   message_count INTEGER NOT NULL DEFAULT 0, journal_file TEXT NOT NULL,
                   cwd TEXT, model_provider TEXT, model_name TEXT);
                 CREATE TABLE runs(
                   id TEXT PRIMARY KEY, session_id TEXT NOT NULL,
                   state TEXT NOT NULL, created_at_ms INTEGER NOT NULL,
                   updated_at_ms INTEGER NOT NULL);
                 INSERT INTO meta(key, value) VALUES ('schema_version', 3);
                 INSERT INTO sessions(id, title, status, created_at_ms, updated_at_ms,
                                      message_count, journal_file)
                 VALUES ('s-1', '迁移前', 'active', 1, 2, 1, 's-1.jsonl');",
            )
            .expect("build v3");
        }
        // 注入必败的 v3→v4（真实表不动：只让迁移体报错）。
        let bad = crate::session::MigrationStep {
            from: 3,
            to: 4,
            name: "test:必败 v3→v4".into(),
            apply: |_conn| Err("故意失败".into()),
        };
        // **#223 M3**：不在此处另开一条 `Connection` ——Windows 上「已打开的文件」会锁住
        // `rename`（回滚把 .bak 还原成 index.db 时报 `PermissionDenied`），而 Unix 允许
        // rename 已打开文件 ⇒ macOS 上碰巧过。`open_index_connection` 自己开会话连接。
        // **#233**：链完整性先于任何写动作 ⇒ 注册表必须能链到 CURRENT（v5）；
        // 这里补一条 4→5 的空步，让「3→4 必败」成为真正的失败点（否则报 MissingMigration{4}）。
        let step_4_to_5 = crate::session::MigrationStep {
            from: 4,
            to: 5,
            name: "test:4→5 占位".into(),
            apply: |conn| {
                conn.execute_batch("CREATE TABLE IF NOT EXISTS m45(x INTEGER);")
                    .map_err(|e| e.to_string())
            },
        };
        let err = crate::session::store::open_index_connection(&dir, None, &[bad, step_4_to_5])
            .expect_err("必须失败");
        assert!(
            matches!(
                err,
                SessionError::MigrationFailed {
                    from: 3,
                    to: crate::session::CURRENT_DB_SCHEMA_VERSION,
                    ..
                }
            ),
            "{err:?}"
        );
        // 原库未损：版本仍 3、旧行还在、两表未建。
        let conn = Connection::open(SessionStore::db_path(&dir)).expect("旁路");
        let v: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get(0),
            )
            .expect("read version");
        assert_eq!(v, "3", "还原后版本必须是迁移前");
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
            .expect("count");
        assert_eq!(n, 1, "还原后旧数据必须在");
        let has_memory: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='project_memory'",
                [],
                |r| r.get(0),
            )
            .expect("probe");
        assert_eq!(has_memory, 0, "失败迁移不得留下半成品表");
        // 生产注册表仍能把它正常迁上去（还原后的库可用）。
        drop(conn);
        let store = ProjectStore::open(&dir, None).expect("重新打开成功");
        assert!(store.memory_topics("proj-a").expect("topics").is_empty());
    }

    /// **TC-AC3-1**：两个 Project 各写一条记忆 ⇒ 读别家被拒并指名归属。
    #[test]
    fn tc_ac3_1_memory_is_isolated_per_project() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        store
            .memory_write(&write("proj-a", "system/retry.md", "a 的内容"), &limits())
            .expect("write a");
        store
            .memory_write(&write("proj-b", "system/retry.md", "b 的内容"), &limits())
            .expect("write b");

        // 自己的读得到。
        assert_eq!(
            store.memory_read("proj-a", "system/retry.md").expect("a").content,
            "a 的内容"
        );
        assert_eq!(
            store.memory_read("proj-b", "system/retry.md").expect("b").content,
            "b 的内容"
        );

        // 别家的（proj-b 没有的主题）⇒ 指名归属。
        store
            .memory_write(&write("proj-a", "system/only-a.md", "a 独有"), &limits())
            .expect("write a2");
        let err = store
            .memory_read("proj-b", "system/only-a.md")
            .expect_err("跨 Project 必须拒绝");
        assert!(
            matches!(&err, StoreError::Memory(MemoryError::CrossProject { owner }) if owner == "proj-a"),
            "{err:?}"
        );

        // 列目录只列本 Project。
        let a_topics = store.memory_topics("proj-a").expect("a topics");
        assert_eq!(a_topics, vec!["system/only-a.md", "system/retry.md"]);
        let b_topics = store.memory_topics("proj-b").expect("b topics");
        assert_eq!(b_topics, vec!["system/retry.md"], "看不到别家主题");
    }

    /// **TC-AC4-1**：OCC 落盘——令牌不匹配 ⇒ 拒绝写入、原内容不动。
    #[test]
    fn tc_ac4_1_occ_conflict_rejects_write_and_keeps_content() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        let first = store
            .memory_write(&write("proj-a", "t.md", "v1"), &limits())
            .expect("create");
        assert!(first.created);
        assert_eq!(first.version, version_token("v1"));

        // 携带正确令牌更新。
        let ok = write("proj-a", "t.md", "v2").with_if_version(IfVersion::Token(first.version.clone()));
        let second = store.memory_write(&ok, &limits()).expect("update");
        assert!(!second.created);
        assert_eq!(
            store.memory_read("proj-a", "t.md").expect("read").content,
            "v2"
        );

        // 携带过期令牌 ⇒ 拒绝，且内容仍是 v2。
        let stale = write("proj-a", "t.md", "v3").with_if_version(IfVersion::Token(first.version.clone()));
        let err = store.memory_write(&stale, &limits()).expect_err("冲突必须拒绝");
        assert!(
            matches!(
                &err,
                StoreError::Memory(MemoryError::VersionConflict { expected, actual })
                    if expected == &first.version && actual == &second.version
            ),
            "{err:?}"
        );
        let entry = store.memory_read("proj-a", "t.md").expect("read");
        assert_eq!(entry.content, "v2", "拒绝的写入不得改动原内容");
        assert_eq!(entry.version, second.version);
        // 已存在的主题用 if_version=new ⇒ AlreadyExists。
        let dup = write("proj-a", "t.md", "v4");
        let err = store.memory_write(&dup, &limits()).expect_err("new 撞已有");
        assert!(
            matches!(&err, StoreError::Memory(MemoryError::AlreadyExists(t)) if t == "t.md"),
            "{err:?}"
        );
    }

    /// **TC-AC5-1**：旧会话绑到错误 Project ⇒ `CrossProject` 拒绝。
    #[test]
    fn tc_ac5_1_binding_legacy_session_to_wrong_project_is_denied() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        let b = SessionBinding::unassigned("legacy-1", SessionRole::Primary).expect("u");
        store.bind(b).expect("bind unassigned");
        // 显式绑到 proj-a（未归属 → 有归属是合法入口）。
        let bind_a = SessionBinding::bound("legacy-1", "proj-a", Some("t1"), SessionRole::Primary)
            .expect("bound");
        store.bind(bind_a).expect("explicit bind");
        assert_eq!(store.sessions_of("proj-a").expect("a"), vec!["legacy-1"]);

        // 再绑 proj-b ⇒ CrossProject 指名归属。
        let bind_b = SessionBinding::bound("legacy-1", "proj-b", None, SessionRole::Primary)
            .expect("bound");
        let err = store.bind(bind_b).expect_err("跨 Project 必须拒绝");
        assert!(
            matches!(&err, StoreError::Binding(BindingError::CrossProject { owner }) if owner == "proj-a"),
            "{err:?}"
        );
        // 被拒后归属不变。
        assert_eq!(
            store
                .binding_of("legacy-1")
                .expect("get")
                .expect("row")
                .project_id
                .as_deref(),
            Some("proj-a")
        );
        // 读别家 ⇒ CrossProject。
        let err = store.read_for_project("legacy-1", "proj-b").expect_err("read 跨");
        assert!(
            matches!(&err, StoreError::Binding(BindingError::CrossProject { owner }) if owner == "proj-a")
        );
    }

    /// 重启后记忆与归属仍在（落盘面的核心语义：不是内存索引）。
    #[test]
    fn tc_ac4_1_memory_and_bindings_survive_reopen() {
        let d = tmp();
        let dir = d.path().to_path_buf();
        let version = {
            let store = ProjectStore::open(&dir, None).expect("open");
            let out = store
                .memory_write(&write("proj-a", "t.md", "持久内容"), &limits())
                .expect("write");
            store
                .bind(
                    SessionBinding::bound("s-1", "proj-a", Some("t1"), SessionRole::Primary)
                        .expect("bound"),
                )
                .expect("bind");
            out.version
        };
        let store = ProjectStore::open(&dir, None).expect("reopen");
        let entry = store.memory_read("proj-a", "t.md").expect("read after reopen");
        assert_eq!(entry.content, "持久内容");
        assert_eq!(entry.version, version);
        assert_eq!(entry.status, MemoryStatus::Confirmed);
        assert_eq!(entry.origin, MemoryOrigin::UserStatement);
        assert_eq!(entry.trust, MemoryTrust::UserConfirmed);
        assert_eq!(
            store
                .binding_of("s-1")
                .expect("b")
                .expect("row")
                .thread_id
                .as_deref(),
            Some("t1")
        );
    }

    /// 同一 Thread 至多一个 active Primary 在落盘面同样成立（判定走 `BindingRegistry`）。
    #[test]
    fn tc_ac5_1_at_most_one_primary_per_thread_persists() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        store
            .bind(
                SessionBinding::bound("s-1", "proj-a", Some("t1"), SessionRole::Primary)
                    .expect("b"),
            )
            .expect("bind 1");
        let err = store
            .bind(
                SessionBinding::bound("s-2", "proj-a", Some("t1"), SessionRole::Primary)
                    .expect("b"),
            )
            .expect_err("第二个 Primary 必须拒绝");
        assert!(
            matches!(
                &err,
                StoreError::Binding(BindingError::PrimaryAlreadyActive { thread_id, holder })
                    if thread_id == "t1" && holder == "s-1"
            ),
            "{err:?}"
        );
        // Child 不受限。
        store
            .bind(
                SessionBinding::bound("s-3", "proj-a", Some("t1"), SessionRole::Child)
                    .expect("b"),
            )
            .expect("child ok");
        assert_eq!(store.active_primary("t1").expect("primary").as_deref(), Some("s-1"));
    }

    /// 拒绝的写入不落盘（来源策略 / 字段校验在落盘面同样拦截）。
    #[test]
    fn memory_write_rejects_denied_source_and_oversized_doc() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        let denied = MemoryWrite::new(
            "proj-a",
            "t.md",
            "n",
            "d",
            "body",
            MemoryOrigin::McpConnectorPayload,
        );
        let err = store.memory_write(&denied, &limits()).expect_err("MCP 原文拒存");
        assert!(
            matches!(&err, StoreError::Memory(MemoryError::SourceNotStorable(_))),
            "{err:?}"
        );
        let big = write("proj-a", "big.md", &"a".repeat(4097));
        let err = store.memory_write(&big, &limits()).expect_err("超 4KB 拒");
        assert!(
            matches!(&err, StoreError::Memory(MemoryError::DocTooLarge { .. })),
            "{err:?}"
        );
        assert!(store.memory_topics("proj-a").expect("topics").is_empty());
    }

    /// `memory_list` 的 prefix / preview 语义与内存实现同口径。
    #[test]
    fn memory_list_prefix_and_preview() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        store
            .memory_write(&write("proj-a", "channel_private/retry.md", "body line1\nline2"), &limits())
            .expect("w1");
        store
            .memory_write(&write("proj-a", "general/other.md", "other"), &limits())
            .expect("w2");
        let all = store.memory_list("proj-a", None, false).expect("list");
        assert_eq!(all.len(), 2);
        assert!(all[0].preview.is_none());
        let filtered = store
            .memory_list("proj-a", Some("/channel_private/"), true)
            .expect("list prefix");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].topic, "channel_private/retry.md");
        assert_eq!(filtered[0].preview.as_deref(), Some("body line1 line2"));
        // 别家列不到。
        assert!(store.memory_list("proj-b", None, true).expect("b list").is_empty());
    }

    /// 主题带首尾空白：校验用 trim 值，落盘与查也用同一个值。
    #[test]
    fn topics_are_trimmed_before_storage() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        store
            .memory_write(&write("proj-a", "  t.md  ", "body"), &limits())
            .expect("write");
        assert_eq!(
            store.memory_read("proj-a", "t.md").expect("trim 后能读到").content,
            "body"
        );
        assert!(matches!(
            store.memory_read("proj-a", "  t.md  ").map(|e| e.topic),
            Ok(t) if t == "t.md"
        ));
    }

    /// 存储错误的三层诊断可读（不把判定错误压成「数据库错误」）。
    #[test]
    fn store_error_display_keeps_layers_distinct() {
        let mem = StoreError::Memory(MemoryError::VersionConflict {
            expected: "a".into(),
            actual: "b".into(),
        });
        assert!(mem.to_string().starts_with("memory: "), "{mem}");
        let bind = StoreError::Binding(BindingError::CrossProject {
            owner: "proj-a".into(),
        });
        assert!(bind.to_string().starts_with("binding: "), "{bind}");
        let legacy = StoreError::LegacyMigration {
            session_id: "s-1".into(),
            detail: "boom".into(),
        };
        assert!(legacy.to_string().starts_with("project: "), "{legacy}");
    }

    /// 读不存在的主题（本 Project 也没有、别家也没有）⇒ NoSuchTopic，不猜。
    #[test]
    fn memory_read_missing_topic_is_no_such_topic() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        let err = store
            .memory_read("proj-a", "nope.md")
            .expect_err("不存在的主题");
        assert!(
            matches!(&err, StoreError::Memory(MemoryError::NoSuchTopic(t)) if t == "nope.md"),
            "{err:?}"
        );
        assert!(store.memory_topics("proj-a").expect("topics").is_empty());
        assert!(store.memory_topics("proj-unknown").expect("topics").is_empty());
    }

    /// 落盘面的列值被外部改坏 ⇒ fail-closed（不猜），指名是哪一列。
    #[test]
    fn corrupt_columns_fail_closed_and_name_the_column() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        store
            .memory_write(&write("proj-a", "t.md", "body"), &limits())
            .expect("write");
        let db = store.db_path();
        drop(store);

        // 逐列改坏 → 读回必须报 CorruptColumn 且指名该列。
        for (col, bad) in [
            ("status", "banana"),
            ("origin", "banana"),
            ("trust", "banana"),
            ("source_refs", "not-json"),
        ] {
            {
                let conn = Connection::open(&db).expect("raw");
                conn.execute(
                    &format!("UPDATE project_memory SET {col} = ?1"),
                    rusqlite::params![bad],
                )
                .expect("corrupt");
            }
            let store = ProjectStore::open(Path::new(&d.path()), None).expect("reopen");
            let err = store
                .memory_read("proj-a", "t.md")
                .expect_err("坏列必须 fail-closed");
            match &err {
                StoreError::Memory(MemoryError::CorruptColumn { column, .. }) => {
                    assert_eq!(*column, col, "必须指名哪一列坏了：{err}");
                }
                other => panic!("期望 CorruptColumn，得到 {other:?}"),
            }
            // 读回原值，进入下一轮。
            {
                let conn = Connection::open(&db).expect("raw");
                let good = match col {
                    "status" => "confirmed",
                    "origin" => "user_statement",
                    "trust" => "user_confirmed",
                    _ => "[]",
                };
                conn.execute(
                    &format!("UPDATE project_memory SET {col} = ?1"),
                    rusqlite::params![good],
                )
                .expect("restore");
            }
        }
        // 读路径的 status 列也会在 list 里被解析（同一判据）。
        {
            let conn = Connection::open(&db).expect("raw");
            conn.execute(
                "UPDATE project_memory SET status = 'banana'",
                [],
            )
            .expect("corrupt");
        }
        let store = ProjectStore::open(Path::new(&d.path()), None).expect("reopen");
        let err = store.memory_list("proj-a", None, false).expect_err("坏 status");
        assert!(
            matches!(&err, StoreError::Memory(MemoryError::CorruptColumn { column, .. }) if *column == "status"),
            "{err:?}"
        );
    }

    /// 归属读写的边界：缺失行 / 未归属行 / 已归属行 / 「自己的 Project 读自己」。
    #[test]
    fn read_for_project_covers_all_four_paths() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        // 1) 没有这一行 ⇒ UnassignedSession。
        let err = store.read_for_project("ghost", "proj-a").expect_err("无行");
        assert!(
            matches!(&err, StoreError::Binding(BindingError::UnassignedSession(s)) if s == "ghost"),
            "{err:?}"
        );
        // 2) 有行但未归属 ⇒ UnassignedSession。
        store
            .bind(SessionBinding::unassigned("legacy-1", SessionRole::Primary).expect("u"))
            .expect("bind");
        let err = store.read_for_project("legacy-1", "proj-a").expect_err("未归属");
        assert!(
            matches!(&err, StoreError::Binding(BindingError::UnassignedSession(s)) if s == "legacy-1"),
            "{err:?}"
        );
        // 3) 已归属 → 自己的 Project 能读（第 4 条路径：Some(_) => Ok）。
        store
            .bind(
                SessionBinding::bound("s-1", "proj-a", Some("t1"), SessionRole::Primary)
                    .expect("b"),
            )
            .expect("bind");
        let b = store.read_for_project("s-1", "proj-a").expect("own project");
        assert_eq!(b.session_id, "s-1");
        assert_eq!(b.thread_id.as_deref(), Some("t1"));
        // 4) 查不到 / 列不出时返回空集合（不是错误）。
        assert!(store.binding_of("ghost").expect("none").is_none());
        assert!(store.sessions_of("proj-unknown").expect("empty").is_empty());
        assert!(store.active_primary("t-unknown").expect("none").is_none());
    }

    /// 落盘行的 `role` 被改坏 ⇒ fail-closed（不猜 primary/child）。
    #[test]
    fn corrupt_role_column_fails_closed() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        store
            .bind(
                SessionBinding::bound("s-1", "proj-a", Some("t1"), SessionRole::Primary)
                    .expect("b"),
            )
            .expect("bind");
        {
            let conn = Connection::open(store.db_path()).expect("raw");
            conn.execute("UPDATE session_bindings SET role = 'banana'", [])
                .expect("corrupt");
        }
        let err = store.bindings().expect_err("坏 role 必须 fail-closed");
        assert!(
            matches!(&err, StoreError::Memory(MemoryError::CorruptColumn { column, value }) if *column == "session_bindings.role" && value == "banana"),
            "{err:?}"
        );
        // bind 路径也读同一列（事务内重读）⇒ 同样 fail-closed。
        let err = store
            .bind(
                SessionBinding::bound("s-2", "proj-a", Some("t2"), SessionRole::Child)
                    .expect("b"),
            )
            .expect_err("坏 role 时不得写入");
        assert!(matches!(err, StoreError::Memory(MemoryError::CorruptColumn { .. })), "{err:?}");
    }

    /// 旧会话批量迁移：有一条坏记录（空 session_id）⇒ 整批不写、指名失败项（fail-closed）。
    #[test]
    fn legacy_migration_fails_closed_when_any_row_is_bad() {
        let d = tmp();
        let dir = d.path().join("sessions");
        let store = ProjectStore::open(&dir, None).expect("open");
        // 造一条「合法」old session 与一条「空 id」的坏行（直接写 sessions 表）。
        {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("raw");
            conn.execute(
                "INSERT INTO sessions(id, title, status, created_at_ms, updated_at_ms,
                                      message_count, journal_file)
                 VALUES ('ok-1', '正常', 'active', 1, 2, 0, 'ok-1.jsonl'),
                        ('', '坏行', 'active', 1, 2, 0, 'bad.jsonl')",
                [],
            )
            .expect("insert legacy");
        }
        let err = store
            .migrate_legacy_sessions()
            .expect_err("批内有失败项 ⇒ 整批不写");
        match &err {
            StoreError::LegacyMigration { session_id, detail } => {
                assert!(session_id.is_empty() || session_id == "ok-1", "指名失败项：{session_id}");
                assert!(!detail.is_empty(), "要带失败原因：{detail}");
            }
            other => panic!("期望 LegacyMigration，得到 {other:?}"),
        }
        assert!(
            store.unassigned().expect("unassigned").is_empty(),
            "整批回滚 ⇒ 一条不得写入"
        );
        // 修掉坏行后重跑成功。
        {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("raw");
            conn.execute("DELETE FROM sessions WHERE id = ''", [])
                .expect("delete bad");
        }
        assert_eq!(store.migrate_legacy_sessions().expect("ok"), 1);
        assert_eq!(store.unassigned().expect("unassigned"), vec!["ok-1"]);
    }

    /// 错误转换与 Debug/db_path：三层错误各自可格式化，Debug 不泄漏连接。
    #[test]
    fn conversions_and_debug_are_available() {
        let d = tmp();
        let store = ProjectStore::open(d.path(), None).expect("open");
        assert!(store.db_path().ends_with("index.db"));
        let dbg = format!("{store:?}");
        assert!(dbg.contains("ProjectStore"), "{dbg}");
        // SessionError → StoreError 走 Display 直通（保留既有可操作文案）。
        let se = SessionError::NotFound {
            entity: crate::session::error::SessionEntity::Session,
            id: "x".into(),
        };
        let se_text = se.to_string();
        let conv: StoreError = se.into();
        assert!(matches!(&conv, StoreError::Session(_)));
        assert_eq!(conv.to_string(), se_text);
        // rusqlite::Error → StoreError::Session（带 SesOpProjectStore 操作名）。
        let rq = rusqlite::Error::QueryReturnedNoRows;
        let conv: StoreError = rq.into();
        assert!(matches!(&conv, StoreError::Session(_)));
        assert!(!conv.to_string().is_empty());
    }

    /// **#231 后续（诊断面读库）**：`read_snapshot` 必须是**真只读**——库不存在时
    /// 不建目录、不建库、不跑迁移；有数据时计数正确。
    #[test]
    fn read_snapshot_is_read_only_and_counts_rows() {
        let d = tmp();
        let dir = d.path().join("sessions");

        // 1) 库不存在 ⇒ has_db=false，且**目录都没被创建**（诊断不该改磁盘）。
        let snap = ProjectStore::read_snapshot(&dir).expect("snapshot on missing dir");
        assert!(!snap.has_db, "库不存在 ⇒ has_db=false");
        assert_eq!(snap.memory_rows, 0);
        assert_eq!(snap.binding_rows, 0);
        assert!(
            !dir.exists(),
            "只读快照不得创建 sessions 目录（诊断命令不落盘）"
        );

        // 2) 有数据 ⇒ 计数如实。
        let store = ProjectStore::open(&dir, None).expect("open");
        store
            .memory_write(&write("proj-a", "system/retry.md", "body"), &limits())
            .expect("w1");
        store
            .memory_write(&write("proj-a", "system/other.md", "body2"), &limits())
            .expect("w2");
        store
            .memory_write(&write("proj-b", "docs/x.md", "body3"), &limits())
            .expect("w3");
        store
            .bind(
                SessionBinding::bound("s-1", "proj-a", Some("t1"), SessionRole::Primary)
                    .expect("b"),
            )
            .expect("bind");
        store
            .bind(SessionBinding::unassigned("legacy-1", SessionRole::Primary).expect("u"))
            .expect("bind unassigned");
        drop(store);

        let snap = ProjectStore::read_snapshot(&dir).expect("snapshot");
        assert!(snap.has_db);
        assert_eq!(snap.schema_version, Some(5), "schema v5");
        assert_eq!(snap.memory_rows, 3);
        assert_eq!(snap.memory_projects, 2, "两个 Project 各若干主题");
        assert_eq!(snap.binding_rows, 2);
        assert_eq!(snap.assigned_rows, 1);
        assert_eq!(snap.unassigned_rows, 1, "旧会话登记 = 未归属");

        // 3) 只读：快照前后文件清单逐字相同（没写日志、没留 .bak）。
        let before: Vec<String> = std::fs::read_dir(&dir)
            .expect("ls")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let _ = ProjectStore::read_snapshot(&dir).expect("snapshot again");
        let after: Vec<String> = std::fs::read_dir(&dir)
            .expect("ls")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(before, after, "只读快照不得改动目录内容");
    }

    /// v3 旧库（`project_memory` / `session_bindings` 两表还不存在）⇒ 快照读得出
    /// 版本与 0 计数，**不报错、不迁移**（诊断要能看着旧库）。
    #[test]
    fn read_snapshot_tolerates_v3_database_without_tables() {
        let d = tmp();
        let dir = d.path().join("sessions");
        std::fs::create_dir_all(&dir).expect("mkdir");
        {
            let conn = Connection::open(SessionStore::db_path(&dir)).expect("open");
            conn.execute_batch(
                "CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE sessions(id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '');
                 INSERT INTO meta(key, value) VALUES ('schema_version', 3);",
            )
            .expect("v3");
        }
        let snap = ProjectStore::read_snapshot(&dir).expect("snapshot v3");
        assert!(snap.has_db);
        assert_eq!(snap.schema_version, Some(3), "版本如实报 3（不迁）");
        assert_eq!(snap.memory_rows, 0, "表都不存在 ⇒ 0 计数，不报错");
        assert_eq!(snap.binding_rows, 0);
        // 只读 ⇒ 版本仍是 3（没被顺手迁到 4）。
        let conn = Connection::open(SessionStore::db_path(&dir)).expect("raw");
        let v: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key='schema_version'",
                [],
                |r| r.get(0),
            )
            .expect("v");
        assert_eq!(v, "3", "只读快照不得迁移");
    }
}
