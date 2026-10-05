//! 会话存储错误（Epic #3 §4.10：错误必须**可操作**——说清下一步做什么）。

use std::path::PathBuf;

/// 会话存储错误。所有变体的 `Display` 都带**下一步动作**（§4.3 E4 同款纪律）。
#[derive(Debug)]
pub enum SessionError {
    /// 文件系统 I/O。
    Io {
        /// 操作描述（如「创建会话文件」）。
        op: String,
        /// 目标路径。
        path: PathBuf,
        /// 底层 I/O 错误。
        source: std::io::Error,
    },
    /// SQLite 操作。
    Db {
        /// 操作描述（如「插入会话行」）。
        op: &'static str,
        /// 底层 rusqlite 错误。
        source: rusqlite::Error,
    },
    /// 数据/会话文件由**更新版本**的 soxbot 创建 ⇒ 拒绝读取（fail-closed）。
    SchemaTooNew {
        /// 对象描述（「数据库」/「会话文件」）。
        what: String,
        /// 实际版本。
        found: u32,
        /// 本实现支持的最高版本。
        current: u32,
        /// 对象路径。
        path: PathBuf,
    },
    /// 会话文件头身份与期望不符（防错拿文件）。
    JournalHeaderMismatch {
        /// 文件路径。
        path: PathBuf,
        /// 期望的会话 ID。
        expected: String,
        /// 头里声明的会话 ID。
        found: String,
    },
    /// 会话文件损坏（**非**撕裂尾——撕裂尾会被修复；这是中间完整行的坏 JSON）。
    CorruptJournal {
        /// 文件路径。
        path: PathBuf,
        /// 出错行号（1 起）。
        line: usize,
        /// 细节。
        detail: String,
    },
    /// 迁移失败——**备份已自动还原**，数据未受损（Epic §4.10 回滚语义）。
    MigrationFailed {
        /// 迁移起点版本。
        from: u32,
        /// 迁移目标版本。
        to: u32,
        /// 已还原的备份路径。
        backup: PathBuf,
        /// 失败细节。
        detail: String,
    },
    /// 库表行损坏（枚举值超出白名单——状态串被外部改坏）。
    CorruptRow {
        /// 表名。
        table: &'static str,
        /// 行主键。
        id: String,
        /// 细节。
        detail: String,
    },
    /// 迁移注册表缺少步骤（实现缺口；**数据未被触碰**，与迁移失败的"已还原"区分）。
    MissingMigration {
        /// 缺失步骤的起点版本。
        from: u32,
    },
    /// 图像引用不可用（#125 MM-1 / ADR-021 §7）：引用文件缺失、内容 sha256 不符、
    /// 或内联 base64 坏 ⇒ **fail-loud**（绝不静默当作「记得这张图」）。
    ImageRefUnavailable {
        /// 引用路径（内联形为 `<inline>`；非法形为 `<none>`）。
        path: PathBuf,
        /// 细节。
        detail: String,
    },
    /// 实体不存在。
    NotFound {
        /// 实体种类（「会话」/「Run」）。
        entity: &'static str,
        /// 所查 ID。
        id: String,
    },
}

impl SessionError {
    /// I/O 错误快捷构造。
    pub fn io(op: impl Into<String>, path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            op: op.into(),
            path: path.into(),
            source,
        }
    }

    /// SQLite 错误快捷构造。
    pub fn db(op: &'static str, source: rusqlite::Error) -> Self {
        Self::Db { op, source }
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { op, path, source } => {
                write!(
                    f,
                    "{op} 失败（{}）：{source}；请检查目录权限与磁盘状态",
                    path.display()
                )
            }
            Self::Db { op, source } => {
                write!(
                    f,
                    "SQLite {op} 失败：{source}；若持续出现，请备份 sessions 目录后报告"
                )
            }
            Self::SchemaTooNew {
                what,
                found,
                current,
                path,
            } => write!(
                f,
                "{what}由更新版本的 soxbot 创建（schema v{found} > 本实现 v{current}，{}）；\
                 请升级 soxbot，或用更新版本的 --export 导出后另行处理（拒绝读取以防数据损坏）",
                path.display()
            ),
            Self::JournalHeaderMismatch {
                path,
                expected,
                found,
            } => write!(
                f,
                "会话文件头身份不符（{}）：期望 {expected}，实际 {found}；\
                 文件可能被改名或错拿——请核对 sessions 目录",
                path.display()
            ),
            Self::CorruptJournal { path, line, detail } => write!(
                f,
                "会话文件损坏（{} 第 {line} 行）：{detail}；\
                 只有文件末尾的半行会被自动修复，中间行损坏请从备份恢复",
                path.display()
            ),
            Self::MigrationFailed {
                from,
                to,
                backup,
                detail,
            } => write!(
                f,
                "schema 迁移 v{from}→v{to} 失败：{detail}；\
                 备份已自动还原到原位（{}），数据未受损；请修复原因后重试",
                backup.display()
            ),
            Self::CorruptRow { table, id, detail } => write!(
                f,
                "会话库表 {table} 中 {id} 行损坏：{detail}；数据可能被外部改动——请从备份恢复",
            ),
            Self::ImageRefUnavailable { path, detail } => write!(
                f,
                "会话中的图像引用不可用（{}）：{detail}；\
                 soxbot 不会假装「记得这张图」——请恢复该文件后重试，或从该消息起开新会话",
                path.display()
            ),
            Self::MissingMigration { from } => write!(
                f,
                "迁移注册表缺少 schema v{from}→v{} 的步骤（实现缺口，数据未被触碰）；\
                 请报告此错误并升级 soxbot",
                from + 1
            ),
            Self::NotFound { entity, id } => {
                write!(
                    f,
                    "{entity}不存在：{id}；请用会话列表核对 ID（恢复最近会话可省略 ID）"
                )
            }
        }
    }
}

impl std::error::Error for SessionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Db { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;

    #[test]
    fn schema_too_new_is_actionable() {
        let e = SessionError::SchemaTooNew {
            what: "数据库".into(),
            found: 9,
            current: 1,
            path: PathBuf::from("/tmp/index.db"),
        };
        let msg = e.to_string();
        assert!(msg.contains("v9 > 本实现 v1"), "{msg}");
        assert!(
            msg.contains("--export") || msg.contains("升级"),
            "必须给下一步：{msg}"
        );
    }

    #[test]
    fn migration_failed_reports_rollback_not_data_loss() {
        let e = SessionError::MigrationFailed {
            from: 1,
            to: 2,
            backup: PathBuf::from("/tmp/index.db.bak"),
            detail: "add column 失败".into(),
        };
        let msg = e.to_string();
        assert!(msg.contains("已自动还原"), "{msg}");
        assert!(msg.contains("数据未受损"), "{msg}");
    }

    #[test]
    fn corrupt_journal_distinguishes_from_torn_tail() {
        let e = SessionError::CorruptJournal {
            path: PathBuf::from("/tmp/s.jsonl"),
            line: 3,
            detail: "bad json".into(),
        };
        let msg = e.to_string();
        assert!(
            msg.contains("半行会被自动修复"),
            "必须区分撕裂尾与真损坏：{msg}"
        );
    }

    #[test]
    fn journal_mismatch_carries_both_ids() {
        let e = SessionError::JournalHeaderMismatch {
            path: PathBuf::from("/tmp/a.jsonl"),
            expected: "aaa".into(),
            found: "bbb".into(),
        };
        let msg = e.to_string();
        assert!(msg.contains("aaa") && msg.contains("bbb"), "{msg}");
    }

    #[test]
    fn not_found_suggests_list() {
        let e = SessionError::NotFound {
            entity: "会话",
            id: "x".into(),
        };
        assert!(e.to_string().contains("列表"));
    }

    #[test]
    fn source_chain_for_wrapped_errors() {
        let io_err = std::io::Error::other("boom");
        let e = SessionError::io("写日志", "/tmp/x", io_err);
        assert!(e.source().is_some());
        // Db 变体的 source 链（与 Io 分开覆盖）。
        let e_db = SessionError::db(
            "插入会话行",
            rusqlite::Error::InvalidColumnType(0, "x".into(), rusqlite::types::Type::Null),
        );
        assert!(e_db.source().is_some());
        let e2 = SessionError::NotFound {
            entity: "会话",
            id: "x".into(),
        };
        assert!(e2.source().is_none(), "无底层错误的变体 source 必须为 None");
    }

    #[test]
    fn display_arms_render_op_path_and_next_step() {
        // Io 臂（含路径与操作描述）。
        let io = SessionError::io(
            "创建会话文件",
            "/tmp/s.jsonl",
            std::io::Error::other("denied"),
        );
        let m = io.to_string();
        assert!(
            m.contains("创建会话文件") && m.contains("/tmp/s.jsonl"),
            "{m}"
        );
        // Db 臂（含操作与兑底建议）。
        let db = SessionError::db(
            "插入会话行",
            rusqlite::Error::InvalidColumnType(0, "x".into(), rusqlite::types::Type::Null),
        );
        let m = db.to_string();
        assert!(m.contains("插入会话行") && m.contains("备份"), "{m}");
        // CorruptRow 臂（表名 + 主键 + 恢复建议）。
        let row = SessionError::CorruptRow {
            table: "sessions",
            id: "abc".into(),
            detail: "未知状态".into(),
        };
        let m = row.to_string();
        assert!(
            m.contains("sessions") && m.contains("abc") && m.contains("备份"),
            "{m}"
        );
    }
}
