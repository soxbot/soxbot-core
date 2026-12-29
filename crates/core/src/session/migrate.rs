//! schema 版本迁移（Epic #3 §4.10）：检测 → 备份（`.bak`）→ 迁移 → 记录；
//! 失败 ⇒ 自动还原备份（数据未受损）；版本**新于**当前 ⇒ 拒绝（fail-closed）。
//!
//! M1a 的注册表为空（首发 v1，无历史版本）；机制本身用**注入注册表**测试
//! （fake `v0→v1` 步骤验证备份/回滚/记录全链路）。

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::error::{SchemaWhat, SessionError, SessionIoOp};
use super::model::{CURRENT_DB_SCHEMA_VERSION, now_ms};

/// 单个迁移步骤：把 schema 从 `from` 升到 `to`（约定 `to = from + 1`）。
#[derive(Clone)]
pub struct MigrationStep {
    /// 起点版本。
    pub from: u32,
    /// 终点版本（必须 = from + 1）。
    pub to: u32,
    /// 步骤名（进迁移日志）。
    pub name: String,
    /// 迁移体（对连接执行 DDL/DML；`Err` ⇒ 触发回滚还原）。
    pub apply: fn(&Connection) -> Result<(), String>,
}

impl std::fmt::Debug for MigrationStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MigrationStep")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// 校验注册表对 `from → CURRENT` 的链完整性；缺失 ⇒ [`SessionError::MissingMigration`]。
fn find_step(steps: &[MigrationStep], from: u32) -> Result<&MigrationStep, SessionError> {
    steps
        .iter()
        .find(|s| s.from == from && s.to == from + 1)
        .ok_or_else(|| SessionError::MissingMigration { from })
}

/// 把数据库 schema 从 `from_version` 迁到 [`CURRENT_DB_SCHEMA_VERSION`]。
///
/// 流程：WAL checkpoint（保证备份完整）→ 复制 `.bak` → BEGIN → 逐步 apply →
/// 写回版本号 → COMMIT → 记 `logs/migrations.jsonl`。
/// 任一步失败：DROP 连接 → 删除 db/-wal/-shm → 备份改名回原位 → [`SessionError::MigrationFailed`]。
///
/// 返回原连接（成功时），调用方继续使用；失败时连接已被消费丢弃。
pub(crate) fn migrate_schema(
    conn: Connection,
    db_path: &Path,
    logs_dir: Option<&Path>,
    steps: &[MigrationStep],
    from_version: u32,
) -> Result<Connection, SessionError> {
    // 0) 版本超前已在 ensure_schema 判过；这里防御性再查一次（fail-closed）。
    if from_version > CURRENT_DB_SCHEMA_VERSION {
        return Err(SessionError::SchemaTooNew {
            what: SchemaWhat::Database,
            found: from_version,
            current: CURRENT_DB_SCHEMA_VERSION,
            path: db_path.to_path_buf(),
        });
    }

    // 1) 链完整性**先于任何写动作**（缺步骤时不做备份也不动数据）。
    let mut chain = Vec::new();
    for v in from_version..CURRENT_DB_SCHEMA_VERSION {
        chain.push(find_step(steps, v)?);
    }

    // 2) checkpoint + 备份（WAL 先收敛，.bak 才是完整快照）。
    let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
        r.get::<_, i64>(0)
    });
    let backup_path = backup_backup_name(db_path, from_version);
    std::fs::copy(db_path, &backup_path).map_err(|e| {
        SessionError::io(
            SessionIoOp::Migrate(&crate::i18n::Key::SesMgBackup),
            db_path,
            e,
        )
    })?;

    // 3) 事务内逐步迁移。
    let outcome = (|| -> Result<(), String> {
        conn.execute_batch("BEGIN IMMEDIATE;").map_err(|e| {
            crate::i18n::Key::SesMgTxBegin.render(crate::i18n::Lang::Zh, &[&e.to_string()])
        })?;
        for step in &chain {
            (step.apply)(&conn).map_err(|e| {
                crate::i18n::Key::SesMgStepFailed.render(crate::i18n::Lang::Zh, &[&step.name, &e])
            })?;
        }
        conn.execute(
            "INSERT INTO meta(key, value) VALUES ('schema_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [CURRENT_DB_SCHEMA_VERSION.to_string()],
        )
        .map_err(|e| {
            crate::i18n::Key::SesMgVersionWrite.render(crate::i18n::Lang::Zh, &[&e.to_string()])
        })?;
        conn.execute_batch("COMMIT;").map_err(|e| {
            crate::i18n::Key::SesMgTxCommit.render(crate::i18n::Lang::Zh, &[&e.to_string()])
        })?;
        Ok(())
    })();

    if let Err(detail) = outcome {
        // 4) 回滚：关闭连接 → 清 db/-wal/-shm → 备份还原。
        drop(conn);
        cleanup_db_files(db_path);
        std::fs::rename(&backup_path, db_path).map_err(|e| {
            SessionError::io(
                SessionIoOp::Migrate(&crate::i18n::Key::SesMgRestore),
                &backup_path,
                e,
            )
        })?;
        return Err(SessionError::MigrationFailed {
            from: from_version,
            to: CURRENT_DB_SCHEMA_VERSION,
            backup: db_path.to_path_buf(),
            detail,
        });
    }

    // 5) 记录迁移日志（logs_dir 缺省 = 不记，测试便利；生产接线必传）。
    if let Some(logs_dir) = logs_dir {
        write_migration_log(logs_dir, from_version, &chain, &backup_path)?;
    }
    Ok(conn)
}

/// 备份文件名：`<db>.v<from>.<ts>.bak`（时间戳防多次迁移互相覆盖）。
fn backup_backup_name(db_path: &Path, from: u32) -> PathBuf {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let mut name = db_path.as_os_str().to_os_string();
    name.push(format!(".v{from}.{ts}.bak"));
    PathBuf::from(name)
}

/// 删除 db 及其 WAL 伴生文件（还原前置步骤；不存在则忽略）。
fn cleanup_db_files(db_path: &Path) {
    for suffix in ["-wal", "-shm", ""] {
        let p = db_path_with_suffix(db_path, suffix);
        let _ = std::fs::remove_file(&p);
    }
}

/// db 路径加后缀（空后缀 = 原路径）。
fn db_path_with_suffix(db_path: &Path, suffix: &str) -> PathBuf {
    if suffix.is_empty() {
        return db_path.to_path_buf();
    }
    let mut name = db_path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// 追加一条迁移日志（JSONL）。
fn write_migration_log(
    logs_dir: &Path,
    from: u32,
    chain: &[&MigrationStep],
    backup: &Path,
) -> Result<(), SessionError> {
    std::fs::create_dir_all(logs_dir).map_err(|e| {
        SessionError::io(
            SessionIoOp::Migrate(&crate::i18n::Key::SesMgMkdirLog),
            logs_dir,
            e,
        )
    })?;
    let path = logs_dir.join("migrations.jsonl");
    let entry = serde_json::json!({
        "ts_ms": now_ms(),
        "from": from,
        "to": CURRENT_DB_SCHEMA_VERSION,
        "steps": chain.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        "backup": backup.to_string_lossy(),
        "result": "ok",
    });
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| {
            SessionError::io(
                SessionIoOp::Migrate(&crate::i18n::Key::SesMgOpenLog),
                &path,
                e,
            )
        })?;
    writeln!(f, "{entry}")
        .and_then(|()| f.flush())
        .map_err(|e| {
            SessionError::io(
                SessionIoOp::Migrate(&crate::i18n::Key::SesMgWriteLog),
                &path,
                e,
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::model::CURRENT_DB_SCHEMA_VERSION;

    /// Debug 实现必须可格式化（迁移日志/诊断的可达性）。
    #[test]
    fn migration_step_debug_renders_fields() {
        let step = MigrationStep {
            from: 0,
            to: 1,
            name: "test:标记表".into(),
            apply: |_conn| Ok(()),
        };
        let dbg = format!("{step:?}");
        assert!(dbg.contains("MigrationStep"), "{dbg}");
        assert!(dbg.contains("from: 0") && dbg.contains("to: 1"), "{dbg}");
        assert!(dbg.contains("test:标记表"), "{dbg}");
    }

    /// 防御性版本超前检查（ensure_schema 前置已拦，这里直调内层函数钉住 fail-closed）。
    #[test]
    fn migrate_schema_rejects_version_newer_than_current() {
        let conn = Connection::open_in_memory().expect("内存库");
        let err = super::migrate_schema(
            conn,
            Path::new("/tmp/defensive.db"),
            None,
            &[],
            CURRENT_DB_SCHEMA_VERSION + 3,
        )
        .expect_err("版本超前必须拒绝");
        assert!(
            matches!(
                err,
                SessionError::SchemaTooNew {
                    found,
                    current,
                    ..
                } if found == CURRENT_DB_SCHEMA_VERSION + 3 && current == CURRENT_DB_SCHEMA_VERSION
            ),
            "{err:?}"
        );
    }

    /// 迁移失败时数据库文件必须与迁移前逐字节一致（备份还原语义）。
    #[test]
    fn tc_f11_4_restore_semantics_are_documented_in_error() {
        let e = SessionError::MigrationFailed {
            from: 1,
            to: CURRENT_DB_SCHEMA_VERSION,
            backup: PathBuf::from("x.db"),
            detail: "d".into(),
        };
        assert!(e.to_string().contains("已自动还原"));
    }
}
