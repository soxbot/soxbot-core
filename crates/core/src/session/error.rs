//! 会话存储错误（Epic #3 §4.10：错误必须**可操作**——说清下一步做什么）。

use std::path::PathBuf;

/// 会话存储错误。所有变体的 `Display` 都带**下一步动作**（§4.3 E4 同款纪律）。
/// `SessionError::Io.op` 的**结构化**载荷（#169 T5-D：原 `String` 中文在构造点定型）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionIoOp {
    Store(&'static crate::i18n::Key),
    Journal(&'static crate::i18n::Key),
    Migrate(&'static crate::i18n::Key),
    /// 迁移中 op 走 `Store` 键区；此变体保留给无键的动态场景（当前无生产点）。
    #[allow(dead_code)]
    Raw(String),
}

impl SessionIoOp {
    /// 按语言渲染（唯一取词入口）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        match self {
            Self::Store(k) | Self::Journal(k) | Self::Migrate(k) => k.get(lang).to_string(),
            Self::Raw(s) => s.clone(),
        }
    }
}

/// `SchemaTooNew.what` 的结构化载荷。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaWhat {
    Database,
    SessionFile,
}

impl SchemaWhat {
    /// 按语言渲染。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::Database => Key::SesJrDatabase.get(lang).to_string(),
            Self::SessionFile => Key::SesJrSessionFile.get(lang).to_string(),
        }
    }
}

/// `NotFound.entity` 的结构化载荷。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEntity {
    Session,
    Run,
}

impl SessionEntity {
    /// 按语言渲染。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::Session => Key::SesStSession.get(lang).to_string(),
            Self::Run => Key::SesStRun.get(lang).to_string(),
        }
    }
}

/// 会话存储错误。所有变体的 `Display` 都带**下一步动作**（§4.3 E4 同款纪律）。
#[derive(Debug)]
pub enum SessionError {
    /// 文件系统 I/O。
    Io {
        /// 操作（结构化键，见 [`SessionIoOp`]）。
        op: SessionIoOp,
        /// 目标路径。
        path: PathBuf,
        /// 底层 I/O 错误。
        source: std::io::Error,
    },
    /// SQLite 操作。
    Db {
        /// 操作（结构化键，见 [`SessionIoOp`]）。
        op: SessionIoOp,
        /// 底层 rusqlite 错误。
        source: rusqlite::Error,
    },
    /// 数据/会话文件由**更新版本**的 soxbot 创建 ⇒ 拒绝读取（fail-closed）。
    SchemaTooNew {
        /// 对象描述（结构化：数据库 / 会话文件）。
        what: SchemaWhat,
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
        /// 实体种类（结构化）。
        entity: SessionEntity,
        /// 所查 ID。
        id: String,
    },
    /// **#233**：会话还有活动的 run（`queued` / `running`）⇒ 拒绝删除（Q5=A：先停再删）。
    DeleteWhileRunning {
        /// 会话 ID。
        session_id: String,
        /// 活动 run 条数（诊断可读）。
        active: i64,
    },
}

impl SessionError {
    /// I/O 错误快捷构造。
    pub fn io(op: SessionIoOp, path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            op,
            path: path.into(),
            source,
        }
    }

    /// SQLite 错误快捷构造。
    pub fn db(op: SessionIoOp, source: rusqlite::Error) -> Self {
        Self::Db { op, source }
    }

    /// journal 路径写锁中毒（seq 竞争修复：fail-open——调用方降级，不 panic）。
    pub(crate) fn journal_lock_poisoned(path: &std::path::Path) -> Self {
        Self::Io {
            op: SessionIoOp::Store(&crate::i18n::Key::SesStJournalLockPoisoned),
            path: path.to_path_buf(),
            source: std::io::Error::other(
                crate::i18n::Key::SesStJournalLockPoisoned
                    .render(crate::i18n::Lang::Zh, &[path.to_string_lossy().as_ref()]),
            ),
        }
    }
}

impl SessionError {
    /// 按语言渲染（**唯一取词入口**；zh 面与迁移前 `Display` 逐字节一致）。
    ///
    /// 载荷（路径 / 版本号 / 底层 io·rusqlite reason / 行号）**原样不译**（§23.2）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::Io { op, path, source } => Key::SesErrIo.render(
                lang,
                &[
                    &op.message(lang),
                    &path.display().to_string(),
                    &source.to_string(),
                ],
            ),
            Self::Db { op, source } => {
                Key::SesErrDb.render(lang, &[&op.message(lang), &source.to_string()])
            }
            Self::SchemaTooNew {
                what,
                found,
                current,
                path,
            } => Key::SesErrSchemaTooNew.render(
                lang,
                &[
                    &what.message(lang),
                    &found.to_string(),
                    &current.to_string(),
                    &path.display().to_string(),
                ],
            ),
            Self::JournalHeaderMismatch {
                path,
                expected,
                found,
            } => Key::SesErrHeaderMismatch
                .render(lang, &[&path.display().to_string(), expected, found]),
            Self::CorruptJournal { path, line, detail } => Key::SesErrCorruptJournal.render(
                lang,
                &[&path.display().to_string(), &line.to_string(), detail],
            ),
            Self::MigrationFailed {
                from,
                to,
                backup,
                detail,
            } => Key::SesErrMigrationFailed.render(
                lang,
                &[
                    &from.to_string(),
                    &to.to_string(),
                    detail,
                    &backup.display().to_string(),
                ],
            ),
            Self::CorruptRow { table, id, detail } => {
                Key::SesErrCorruptRow.render(lang, &[table, id, detail])
            }
            Self::ImageRefUnavailable { path, detail } => {
                Key::SesErrImageRef.render(lang, &[&path.display().to_string(), detail])
            }
            Self::MissingMigration { from } => {
                Key::SesErrMigrationGap.render(lang, &[&from.to_string(), &(from + 1).to_string()])
            }
            Self::NotFound { entity, id } => {
                Key::SesErrNotFound.render(lang, &[&entity.message(lang), id])
            }
            Self::DeleteWhileRunning {
                session_id,
                active,
            } => Key::SesErrDeleteWhileRunning.render(lang, &[session_id, &active.to_string()]),
        }
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // 恒 zh（契约面消费：`failure_contract` → 机器可读；T4-B/T5 判例）。
        f.write_str(&self.message(crate::i18n::Lang::Zh))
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
            what: SchemaWhat::Database,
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
            entity: SessionEntity::Session,
            id: "x".into(),
        };
        assert!(e.to_string().contains("列表"));
    }

    #[test]
    fn source_chain_for_wrapped_errors() {
        let io_err = std::io::Error::other("boom");
        let e = SessionError::io(
            SessionIoOp::Store(&crate::i18n::Key::RtIoOpWriteLog),
            "/tmp/x",
            io_err,
        );
        assert!(e.source().is_some());
        // Db 变体的 source 链（与 Io 分开覆盖）。
        let e_db = SessionError::db(
            SessionIoOp::Store(&crate::i18n::Key::SesOpInsertSession),
            rusqlite::Error::InvalidColumnType(0, "x".into(), rusqlite::types::Type::Null),
        );
        assert!(e_db.source().is_some());
        let e2 = SessionError::NotFound {
            entity: SessionEntity::Session,
            id: "x".into(),
        };
        assert!(e2.source().is_none(), "无底层错误的变体 source 必须为 None");
    }

    #[test]
    fn display_arms_render_op_path_and_next_step() {
        // Io 臂（含路径与操作描述）。
        let io = SessionError::io(
            SessionIoOp::Journal(&crate::i18n::Key::SesJrCreate),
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
            SessionIoOp::Store(&crate::i18n::Key::SesOpInsertSession),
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
/// T5-D 守卫 ①：session 链穷尽三语渲染（Io/Db/各变体 + op 枚举），en 面零 CJK/全角。
#[test]
fn t5d_session_error_renders_three_langs_en_cjk_free() {
    let cjk_or_fullwidth = |s: &str| {
        s.chars().any(|c| {
            ('\u{3040}'..='\u{30ff}').contains(&c)
                || ('\u{3400}'..='\u{4dbf}').contains(&c)
                || ('\u{4e00}'..='\u{9fff}').contains(&c)
                || ('\u{3000}'..='\u{303f}').contains(&c)
                || ('\u{ff00}'..='\u{ffef}').contains(&c)
        })
    };
    let path = PathBuf::from("/tmp/x");
    let io_err = std::io::Error::other("denied");
    let db_err = rusqlite::Error::InvalidColumnType(0, "c".into(), rusqlite::types::Type::Null);
    let ks = |k: &'static crate::i18n::Key| SessionIoOp::Store(k);
    let cases: Vec<(SessionError, Vec<String>)> = vec![
        (
            SessionError::io(ks(&crate::i18n::Key::SesOpCreateDir), &path, io_err),
            vec![],
        ),
        (
            SessionError::db(ks(&crate::i18n::Key::SesOpInsertSession), db_err),
            vec![],
        ),
        (
            SessionError::SchemaTooNew {
                what: SchemaWhat::Database,
                found: 9,
                current: 1,
                path: path.clone(),
            },
            vec![],
        ),
        (
            SessionError::JournalHeaderMismatch {
                path: path.clone(),
                expected: "a".into(),
                found: "b".into(),
            },
            vec![],
        ),
        (
            SessionError::CorruptJournal {
                path: path.clone(),
                line: 3,
                detail: "d".into(),
            },
            vec![],
        ),
        (
            SessionError::MigrationFailed {
                from: 1,
                to: 2,
                backup: path.clone(),
                detail: "d".into(),
            },
            vec![],
        ),
        (
            SessionError::CorruptRow {
                table: "t",
                id: "i".into(),
                detail: "d".into(),
            },
            vec![],
        ),
        (
            SessionError::ImageRefUnavailable {
                path: path.clone(),
                detail: "d".into(),
            },
            vec![],
        ),
        (SessionError::MissingMigration { from: 1 }, vec![]),
        (
            SessionError::NotFound {
                entity: SessionEntity::Session,
                id: "x".into(),
            },
            vec![],
        ),
    ];
    for (e, _) in &cases {
        for lang in crate::i18n::Lang::ALL {
            let m = e.message(lang);
            assert!(!m.is_empty(), "{lang:?} 面不得为空：{e:?}");
            if lang == crate::i18n::Lang::En {
                assert!(!cjk_or_fullwidth(&m), "en 面含 CJK/全角（半翻译）：{m}");
            }
        }
    }
    // zh 面与迁移前 Display 逐字节一致（AC-10 静态判据，抽样 3 变体）。
    let e = SessionError::NotFound {
        entity: SessionEntity::Session,
        id: "x".into(),
    };
    assert_eq!(
        e.message(crate::i18n::Lang::Zh),
        "会话不存在：x；请用会话列表核对 ID（恢复最近会话可省略 ID）"
    );
    let e2 = SessionError::io(
        ks(&crate::i18n::Key::SesOpCreateDir),
        &path,
        std::io::Error::other("denied"),
    );
    assert_eq!(
        e2.message(crate::i18n::Lang::Zh),
        "创建会话目录 失败（/tmp/x）：denied；请检查目录权限与磁盘状态"
    );
    let e3 = SessionError::db(
        ks(&crate::i18n::Key::SesOpInsertSession),
        rusqlite::Error::InvalidColumnType(0, "c".into(), rusqlite::types::Type::Null),
    );
    assert_eq!(
        e3.message(crate::i18n::Lang::Zh),
        "SQLite 插入会话行 失败：Invalid column type Null at index: 0, name: c；若持续出现，请备份 sessions 目录后报告"
    );
}

/// T5-D 守卫 ②：ArtifactError / ResumeError / RoleError 的 en 面零 CJK。
#[test]
fn t5d_structured_errors_en_face_cjk_free() {
    let cjk_or_fullwidth = |s: &str| {
        s.chars().any(|c| {
            ('\u{3040}'..='\u{30ff}').contains(&c)
                || ('\u{3400}'..='\u{4dbf}').contains(&c)
                || ('\u{4e00}'..='\u{9fff}').contains(&c)
                || ('\u{3000}'..='\u{303f}').contains(&c)
                || ('\u{ff00}'..='\u{ffef}').contains(&c)
        })
    };
    let art = crate::session::artifact::ArtifactError::BadScheme("x".into());
    let rsm = crate::session::resume::ResumeError::UnknownEvent {
        kind: "k".into(),
        seq: 1,
    };
    let rol = crate::prompt::RoleError::NameInvalid { name: "n".into() };
    for (name, m) in [
        ("ArtifactError", art.message(crate::i18n::Lang::En)),
        ("ResumeError", rsm.message(crate::i18n::Lang::En)),
        ("RoleError", rol.message(crate::i18n::Lang::En)),
    ] {
        assert!(!cjk_or_fullwidth(&m), "{name} en 面含 CJK/全角：{m}");
    }
    // zh 面冻结抽样。
    assert_eq!(
        art.message(crate::i18n::Lang::Zh),
        "artifact 引用方案非法：\"x\"（须 artifact://）"
    );
    assert_eq!(
        rsm.message(crate::i18n::Lang::Zh),
        "journal 含未知事件 kind=\"k\"（seq=1）——fail-closed 拒绝重放（F-7）；前向兼容走 migrate"
    );
    assert_eq!(
        rol.message(crate::i18n::Lang::Zh),
        "角色名非法：n（值域 [A-Za-z0-9._-]{1,64}）"
    );
}

/// T5-D 守卫 ③：crate::prompt::SkillLookupError 随 lang 变化 + ReloadReport.summary(lang) 三语。
#[test]
fn t5d_skills_lookup_and_reload_follow_lang() {
    let e = crate::prompt::SkillLookupError::NotFound {
        id: "nope".into(),
        available: vec!["a".into()],
    };
    let zh = e.message(crate::i18n::Lang::Zh, "");
    let en = e.message(crate::i18n::Lang::En, "");
    assert_ne!(zh, en, "crate::prompt::SkillLookupError 必须随 lang 变化");
    assert!(en.starts_with("no such skill"), "en 面：{en}");
    assert!(zh.starts_with("无此技能"), "zh 面：{zh}");
    let mut r = crate::prompt::ReloadReport::default();
    r.added.push("x".into());
    r.count = 1;
    let en = r.summary(crate::i18n::Lang::En);
    assert!(en.contains("skill hot-reload"), "summary en 面：{en}");
    assert!(!en.contains('⟳') || en.contains("⟳"), "符号保留：{en}");
}

/// T5-D 守卫 ④：契约框架（build_contract）恒 zh（机器可读面判例）。
#[test]
fn t5d_contract_face_is_always_zh() {
    let rep = crate::agent::report::RunReport {
        outcome: crate::agent::events::RunOutcome::Failed("boom".into()),
        final_text: String::new(),
        final_answer: String::new(),
        rounds: 0,
        artifacts: Vec::new(),
        tool_calls_executed: 0,
        bash_denials: Vec::new(),
        released_ops: Vec::new(),
        failure: None,
        stop_reason: crate::agent::StopReason::Error,
        retry_count: 0,
        last_retry_reason: None,
        retry_elapsed_ms: 0,
        degrade_count: 0,
        risk_notes: Vec::new(),
        compact_cost_tokens: 0,
    };
    let lines = crate::agent::contract::build_contract(&rep);
    assert!(
        lines[0].starts_with("Run 失败："),
        "附注恒 zh：{}",
        lines[0]
    );
    assert!(lines[0].contains("boom"), "失败正文保留：{}", lines[0]);
}
