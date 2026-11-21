//! 会话文件（JSONL，**append-only**）。
//!
//! 格式（Epic #3 §4.10）：
//! - 首行必须是 [`JournalLine::Header`]（schema 版本 + 会话身份）；
//! - 其后每行一条记录，`seq` 为**会话内**单调序号（从 1 起，严格连续）；
//! - **读取路径只增不改**：绝不改写既有完整行；唯一的例外是文件**末尾撕裂半行**
//!   （崩溃留下的不完整行）——修复 = 截断到最后一条完整行 + 置 [`SessionJournal::repaired_torn_tail`]；
//! - 中间行的坏 JSON ⇒ [`SessionError::CorruptJournal`]（fail-closed，不静默跳过）。

use std::io::Write as _;
use std::path::{Path, PathBuf};

use super::error::{SchemaWhat, SessionError, SessionIoOp};
use super::model::{
    CURRENT_SCHEMA_VERSION, EventRecord, JournalLine, MessageBlock, MessageRecord, Role, RunState,
    SessionMode, now_ms,
};

/// 一条会话文件的读写句柄（内存持有已解析行；磁盘为 append-only 真相）。
#[derive(Debug)]
pub struct SessionJournal {
    path: PathBuf,
    session_id: String,
    created_at_ms: i64,
    schema_version: u32,
    lines: Vec<JournalLine>,
    next_seq: u64,
    repaired_torn_tail: bool,
}

impl SessionJournal {
    /// 新建会话文件并写入头（文件**已存在** ⇒ I/O 错误，不覆盖）。
    pub fn create(path: impl Into<PathBuf>, session_id: &str) -> Result<Self, SessionError> {
        let path = path.into();
        let now = now_ms();
        let header = JournalLine::Header {
            schema_version: CURRENT_SCHEMA_VERSION,
            session_id: session_id.to_string(),
            created_at_ms: now,
        };
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| {
                SessionError::io(
                    SessionIoOp::Journal(&crate::i18n::Key::SesJrCreate),
                    &path,
                    e,
                )
            })?;
        write_line(&mut file, &path, &header)?;
        file.sync_all().map_err(|e| {
            SessionError::io(
                SessionIoOp::Journal(&crate::i18n::Key::SesJrFsyncHeader),
                &path,
                e,
            )
        })?;
        Ok(Self {
            path,
            session_id: session_id.to_string(),
            created_at_ms: now,
            schema_version: CURRENT_SCHEMA_VERSION,
            lines: vec![header],
            next_seq: 1,
            repaired_torn_tail: false,
        })
    }

    /// 打开既有会话文件：校验头、回放行、**修复撕裂尾**、校验 seq 连续性。
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, SessionError> {
        let path = path.into();
        let bytes = std::fs::read(&path).map_err(|e| {
            SessionError::io(SessionIoOp::Journal(&crate::i18n::Key::SesJrRead), &path, e)
        })?;
        let (mut complete, tail) = split_complete_lines(&bytes);
        let mut repaired = false;
        match tail {
            Tail::None => {}
            Tail::UnterminatedValid(line_json) => {
                // 完整 JSON 但缺收尾换行（写 \n 前崩溃）⇒ 补上换行，不丢数据；
                // 并把它并入回放（走同一套头检查 + seq 连续性校验）。
                append_raw(&path, line_json.as_bytes())?;
                append_raw(&path, b"\n")?;
                complete.push(line_json);
            }
            Tail::Torn(trailing_bytes) => {
                // 半行（坏 JSON）⇒ 截断到最后一条完整行（§4.10 撕裂尾语义）。
                let boundary = bytes.len() - trailing_bytes.len();
                let f = std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .map_err(|e| {
                        SessionError::io(
                            SessionIoOp::Journal(&crate::i18n::Key::SesJrOpenRepair),
                            &path,
                            e,
                        )
                    })?;
                f.set_len(boundary as u64).map_err(|e| {
                    SessionError::io(
                        SessionIoOp::Journal(&crate::i18n::Key::SesJrTruncate),
                        &path,
                        e,
                    )
                })?;
                f.sync_all().map_err(|e| {
                    SessionError::io(
                        SessionIoOp::Journal(&crate::i18n::Key::SesJrFsyncRepair),
                        &path,
                        e,
                    )
                })?;
                repaired = true;
            }
        }

        if complete.is_empty() {
            return Err(SessionError::CorruptJournal {
                path: path.clone(),
                line: 1,
                detail: crate::i18n::Key::SesJrEmptyOrTorn
                    .get(crate::i18n::Lang::Zh)
                    .into(),
            });
        }

        let mut lines = Vec::with_capacity(complete.len());
        let mut schema_version = 0u32;
        let mut session_id = String::new();
        let mut created_at_ms = 0i64;
        for (idx, raw) in complete.iter().enumerate() {
            let line_no = idx + 1;
            let parsed: JournalLine =
                serde_json::from_str(raw).map_err(|e| SessionError::CorruptJournal {
                    path: path.clone(),
                    line: line_no,
                    detail: crate::i18n::Key::SesJrJsonParse
                        .render(crate::i18n::Lang::Zh, &[&e.to_string()]),
                })?;
            match (&parsed, line_no) {
                (
                    JournalLine::Header {
                        schema_version: v,
                        session_id: s,
                        created_at_ms: c,
                    },
                    1,
                ) => {
                    schema_version = *v;
                    session_id = s.clone();
                    created_at_ms = *c;
                    // m-2（0.7.0 评审备忘）：版本校验先行——先于头行之后各行的行型
                    // 反序列化。旧二进制读未来版本文件时，在首个未知行型之前即报
                    // SchemaTooNew，不会被后续行的 serde 失败误分类为 CorruptJournal。
                    if schema_version > CURRENT_SCHEMA_VERSION {
                        return Err(SessionError::SchemaTooNew {
                            what: SchemaWhat::SessionFile,
                            found: schema_version,
                            current: CURRENT_SCHEMA_VERSION,
                            path: path.clone(),
                        });
                    }
                }
                (JournalLine::Header { .. }, _) => {
                    return Err(SessionError::CorruptJournal {
                        path: path.clone(),
                        line: line_no,
                        detail: crate::i18n::Key::SesJrDupHeader
                            .get(crate::i18n::Lang::Zh)
                            .into(),
                    });
                }
                _ if line_no == 1 => {
                    return Err(SessionError::CorruptJournal {
                        path: path.clone(),
                        line: 1,
                        detail: crate::i18n::Key::SesJrNotHeader
                            .get(crate::i18n::Lang::Zh)
                            .into(),
                    });
                }
                _ => {}
            }
            lines.push(parsed);
        }

        // 版本校验已前移至头行臂内（m-2，0.7.0 评审备忘）——此处不再重复。

        // seq 连续性：非头行从 1 起严格 +1（本文件只由本实现写入，断裂⇒损坏）。
        // 非头行四变体全部携带 seq ⇒ 用穷尽匹配，不存在「缺 seq」路径。
        let mut next_seq = 1u64;
        for (idx, line) in lines.iter().enumerate().skip(1) {
            let line_no = idx + 1;
            let seq = match line {
                JournalLine::Message { seq, .. }
                | JournalLine::Event { seq, .. }
                | JournalLine::RunState { seq, .. }
                | JournalLine::Compact { seq, .. }
                | JournalLine::Mode { seq, .. } => *seq,
                JournalLine::Header { .. } => {
                    return Err(SessionError::CorruptJournal {
                        path: path.clone(),
                        line: line_no,
                        detail: crate::i18n::Key::SesJrDupHeader
                            .get(crate::i18n::Lang::Zh)
                            .into(),
                    });
                }
            };
            if seq != next_seq {
                return Err(SessionError::CorruptJournal {
                    path: path.clone(),
                    line: line_no,
                    detail: crate::i18n::Key::SesJrSeqBreak.render(
                        crate::i18n::Lang::Zh,
                        &[&next_seq.to_string(), &seq.to_string()],
                    ),
                });
            }
            next_seq += 1;
        }

        Ok(Self {
            path,
            session_id,
            created_at_ms,
            schema_version,
            lines,
            next_seq,
            repaired_torn_tail: repaired,
        })
    }

    /// 追加一条消息（写入 + flush = 增量落盘；E7）。
    pub fn append_message(
        &mut self,
        role: Role,
        text: &str,
    ) -> Result<MessageRecord, SessionError> {
        self.append_message_with_blocks(role, text, Vec::new())
    }

    /// 追加一条**含内容块**的消息（#125 MM-1）。
    ///
    /// `blocks` 为空 ⇒ 与 [`SessionJournal::append_message`] 完全等价（纯文本行字节不变）。
    /// `text` 恒为文本投影（旧读者兼容）；`blocks` 非空时才是保序权威真相。
    pub fn append_message_with_blocks(
        &mut self,
        role: Role,
        text: &str,
        blocks: Vec<MessageBlock>,
    ) -> Result<MessageRecord, SessionError> {
        let seq = self.next_seq;
        let ts_ms = now_ms();
        let line = JournalLine::Message {
            seq,
            ts_ms,
            role,
            text: text.to_string(),
            blocks: blocks.clone(),
            is_tool_output: false,
        };
        self.write_and_remember(line)?;
        Ok(MessageRecord {
            seq,
            ts_ms,
            role,
            text: text.to_string(),
            blocks,
            is_tool_output: false,
        })
    }

    /// **#165**：追加一条带 provenance 标记的消息（ADR-032 确认-1 B——轻量 bool，
    /// 不扩 Tool/tool_calls 口径）。`is_tool_output=false` ⇒ 与
    /// [`SessionJournal::append_message_with_blocks`] 落盘字节完全一致。
    pub fn append_message_provenance(
        &mut self,
        role: Role,
        text: &str,
        is_tool_output: bool,
    ) -> Result<MessageRecord, SessionError> {
        let seq = self.next_seq;
        let ts_ms = now_ms();
        let line = JournalLine::Message {
            seq,
            ts_ms,
            role,
            text: text.to_string(),
            blocks: Vec::new(),
            is_tool_output,
        };
        self.write_and_remember(line)?;
        Ok(MessageRecord {
            seq,
            ts_ms,
            role,
            text: text.to_string(),
            blocks: Vec::new(),
            is_tool_output,
        })
    }

    /// 追加一条事件。
    pub fn append_event(
        &mut self,
        kind: &str,
        payload: serde_json::Value,
    ) -> Result<EventRecord, SessionError> {
        let seq = self.next_seq;
        let ts_ms = now_ms();
        let line = JournalLine::Event {
            seq,
            ts_ms,
            kind: kind.to_string(),
            payload: payload.clone(),
        };
        self.write_and_remember(line)?;
        Ok(EventRecord {
            seq,
            ts_ms,
            kind: kind.to_string(),
            payload,
        })
    }

    /// 追加一条 Run 状态变更（随后 [`Self::sync`]，状态变更必须耐崩溃）。
    pub fn append_run_state(&mut self, run_id: &str, state: RunState) -> Result<u64, SessionError> {
        let seq = self.next_seq;
        let ts_ms = now_ms();
        let line = JournalLine::RunState {
            seq,
            ts_ms,
            run_id: run_id.to_string(),
            state,
        };
        self.write_and_remember(line)?;
        self.sync()?;
        Ok(seq)
    }

    /// **ADR-032**：追加一条上下文压缩标记。
    ///
    /// `cut_seq` = 压缩点（`seq < cut_seq` 的 Message 被摘要覆盖）；
    /// `kept_from_seq` = 保留段起点（当前合并方案下 = `cut_seq`）；
    /// `summary` = 六段式摘要全文；`est_*` = 压缩前/后装配估算；
    /// `compact_cost_tokens` = 压缩请求自身消耗。随后 [`Self::sync`]（耐崩溃）。
    pub fn append_compact(
        &mut self,
        cut_seq: u64,
        kept_from_seq: u64,
        summary: &str,
        est_tokens_before: u64,
        est_tokens_after: u64,
        compact_cost_tokens: u64,
    ) -> Result<u64, SessionError> {
        let seq = self.next_seq;
        let ts_ms = now_ms();
        let line = JournalLine::Compact {
            seq,
            ts_ms,
            cut_seq,
            kept_from_seq,
            summary: summary.to_string(),
            est_tokens_before,
            est_tokens_after,
            compact_cost_tokens,
        };
        self.write_and_remember(line)?;
        self.sync()?;
        Ok(seq)
    }

    /// **ADR-032**：最后一个 `Compact` 标记（装配层只认末个标记）。
    ///
    /// `None` = 从未压缩。返回 `(cut_seq, kept_from_seq, summary)` 供装配层截取。
    #[must_use]
    pub fn last_compact(&self) -> Option<(u64, u64, &str)> {
        self.lines.iter().rev().find_map(|l| match l {
            JournalLine::Compact {
                cut_seq,
                kept_from_seq,
                summary,
                ..
            } => Some((*cut_seq, *kept_from_seq, summary.as_str())),
            _ => None,
        })
    }

    /// **ADR-043**：追加 `Mode` 行型（模式切换标记；resume 回放取最后一个恢复）。
    pub fn append_mode(&mut self, mode: SessionMode) -> Result<u64, SessionError> {
        let seq = self.next_seq;
        let ts_ms = now_ms();
        let line = JournalLine::Mode {
            seq,
            ts_ms,
            mode,
        };
        self.write_and_remember(line)?;
        self.sync()?;
        Ok(seq)
    }

    /// **ADR-043**：最后一个 `Mode` 行（`None` = 从未切换 ⇒ 缺省 [`SessionMode::Normal`]）。
    #[must_use]
    pub fn last_mode(&self) -> Option<SessionMode> {
        self.lines.iter().rev().find_map(|l| match l {
            JournalLine::Mode { mode, .. } => Some(*mode),
            _ => None,
        })
    }

    /// 强制 `fsync`（E7：draining 前的强制落盘由 store 层聚合调用）。
    pub fn sync(&self) -> Result<(), SessionError> {
        let f = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.path)
            .map_err(|e| {
                SessionError::io(
                    SessionIoOp::Journal(&crate::i18n::Key::SesJrOpenSync),
                    &self.path,
                    e,
                )
            })?;
        f.sync_all().map_err(|e| {
            SessionError::io(
                SessionIoOp::Journal(&crate::i18n::Key::SesJrSync),
                &self.path,
                e,
            )
        })
    }

    /// 回放的消息（seq 升序）。
    #[must_use]
    pub fn messages(&self) -> Vec<MessageRecord> {
        self.lines
            .iter()
            .filter_map(|l| match l {
                JournalLine::Message {
                    seq,
                    ts_ms,
                    role,
                    text,
                    blocks,
                    is_tool_output,
                } => Some(MessageRecord {
                    seq: *seq,
                    ts_ms: *ts_ms,
                    role: *role,
                    text: text.clone(),
                    blocks: blocks.clone(),
                    is_tool_output: *is_tool_output,
                }),
                _ => None,
            })
            .collect()
    }

    /// 回放的事件。
    #[must_use]
    pub fn events(&self) -> Vec<EventRecord> {
        self.lines
            .iter()
            .filter_map(|l| match l {
                JournalLine::Event {
                    seq,
                    ts_ms,
                    kind,
                    payload,
                } => Some(EventRecord {
                    seq: *seq,
                    ts_ms: *ts_ms,
                    kind: kind.clone(),
                    payload: payload.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    /// 回放的 Run 状态历史（`run_id → state` 变更序列，按发生顺序）。
    #[must_use]
    pub fn run_states(&self) -> Vec<(String, RunState)> {
        self.lines
            .iter()
            .filter_map(|l| match l {
                JournalLine::RunState { run_id, state, .. } => Some((run_id.clone(), *state)),
                _ => None,
            })
            .collect()
    }

    /// 全部行（含头）。
    #[must_use]
    pub fn lines(&self) -> &[JournalLine] {
        &self.lines
    }

    /// 会话 ID（来自头）。
    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// 头里的 schema 版本。
    #[must_use]
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// 创建时间（头）。
    #[must_use]
    pub fn created_at_ms(&self) -> i64 {
        self.created_at_ms
    }

    /// 下一行将使用的 seq。
    #[must_use]
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// 打开时是否修复过撕裂尾（调用方应记 warning）。
    #[must_use]
    pub fn repaired_torn_tail(&self) -> bool {
        self.repaired_torn_tail
    }

    /// 文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn write_and_remember(&mut self, line: JournalLine) -> Result<(), SessionError> {
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.path)
            .map_err(|e| {
                SessionError::io(
                    SessionIoOp::Journal(&crate::i18n::Key::SesJrOpenAppend),
                    &self.path,
                    e,
                )
            })?;
        write_line(&mut f, &self.path, &line)?;
        self.lines.push(line);
        self.next_seq += 1;
        Ok(())
    }
}

/// 序列化一行并写入（含换行）+ flush（增量落盘语义的最小单位）。
///
/// 写入端泛化为 [`std::io::Write`]（AC-12 错误注入缝，decode.rs「参数化内核」同款形态）：
/// 生产调用面恒传 `&mut std::fs::File`（行为零变化）；测试侧传入失败注入 writer
/// （如对端已关闭的 [`std::os::unix::net::UnixStream`] ⇒ `write_all` 返回 EPIPE），
/// 真实走亮 `SesJrWriteLine` 错误臂（M7 覆盖债务点名 `journal.rs:478` region 债）。
fn write_line<W: std::io::Write>(
    f: &mut W,
    path: &Path,
    line: &JournalLine,
) -> Result<(), SessionError> {
    let mut json = serde_json::to_string(line).map_err(|e| {
        SessionError::io(
            SessionIoOp::Journal(&crate::i18n::Key::SesJrSerialize),
            path,
            std::io::Error::other(e),
        )
    })?;
    json.push('\n');
    f.write_all(json.as_bytes())
        .and_then(|()| f.flush())
        .map_err(|e| {
            SessionError::io(
                SessionIoOp::Journal(&crate::i18n::Key::SesJrWriteLine),
                path,
                e,
            )
        })
}

/// 追加裸字节（仅撕裂尾修复路径使用）。
fn append_raw(path: &Path, bytes: &[u8]) -> Result<(), SessionError> {
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .map_err(|e| {
            SessionError::io(
                SessionIoOp::Journal(&crate::i18n::Key::SesJrOpenNewline),
                path,
                e,
            )
        })?;
    f.write_all(bytes).and_then(|()| f.flush()).map_err(|e| {
        SessionError::io(
            SessionIoOp::Journal(&crate::i18n::Key::SesJrPadBytes),
            path,
            e,
        )
    })
}

/// 把字节流切成「完整行（不含 \\n）」与「尾部残留」。
#[derive(Debug, PartialEq, Eq)]
enum Tail {
    None,
    /// 完整 JSON 但缺收尾换行（携带原文）。
    UnterminatedValid(String),
    /// 撕裂半行（携带原始字节）。
    Torn(Vec<u8>),
}

#[must_use]
fn split_complete_lines(bytes: &[u8]) -> (Vec<String>, Tail) {
    let Some(last_nl) = bytes.iter().rposition(|b| *b == b'\n') else {
        // 整个文件没有换行：非空 ⇒ 视为撕裂尾；空 ⇒ 无尾。
        if bytes.is_empty() {
            return (Vec::new(), Tail::None);
        }
        return (Vec::new(), Tail::Torn(bytes.to_vec()));
    };
    let complete: Vec<String> = bytes[..last_nl]
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| String::from_utf8_lossy(l).into_owned())
        .collect();
    let trailing = &bytes[last_nl + 1..];
    let tail = if trailing.is_empty() {
        Tail::None
    } else {
        let text = String::from_utf8_lossy(trailing).into_owned();
        if serde_json::from_str::<serde_json::Value>(&text).is_ok() {
            Tail::UnterminatedValid(text)
        } else {
            Tail::Torn(trailing.to_vec())
        }
    };
    (complete, tail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::model::RunState;

    fn tmp() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let p = dir.path().join("s.jsonl");
        (dir, p)
    }

    #[test]
    fn append_mode_and_last_mode_roundtrip() {
        let (_d, p) = tmp();
        let mut j = SessionJournal::create(&p, "s1").expect("create");
        assert_eq!(j.last_mode(), None, "未切换 ⇒ None（缺省 Normal）");
        let seq = j.append_mode(SessionMode::Plan).expect("append");
        assert_eq!(seq, 1, "Header 后首个 seq");
        j.append_message(Role::User, "hi").expect("msg");
        let seq2 = j.append_mode(SessionMode::Normal).expect("append2");
        assert_eq!(seq2, 3, "占独立 seq（与 Message 同口径）");
        assert_eq!(
            j.last_mode(),
            Some(SessionMode::Normal),
            "只认最后一个 Mode 行"
        );

        // 重开回放：模式标记持久化。
        let j2 = SessionJournal::open(&p).expect("reopen");
        assert_eq!(j2.last_mode(), Some(SessionMode::Normal));
    }

    #[test]
    fn v3_journal_without_mode_lines_reads_clean() {
        // v3 文件（schema_version=3，无 Mode 行）在 v4 代码下必须照读。
        let (_d, p) = tmp();
        let header = format!(
            "{}\n",
            serde_json::to_string(&JournalLine::Header {
                schema_version: 3,
                session_id: "s1".into(),
                created_at_ms: 1
            })
            .expect("序列化")
        );
        std::fs::write(&p, header).expect("写");
        let j = SessionJournal::open(&p).expect("v3 文件必须可读");
        assert_eq!(j.schema_version(), 3);
        assert_eq!(j.last_mode(), None);
    }

    #[test]
    fn schema_too_new_fires_before_later_line_parse() {
        // m-2 回归（0.7.0 评审备忘）：版本校验必须先于头行之后各行的行型反序列化。
        // 头行为未来版本 + 尾行为当前二进制不可反序列化的未知行型 ⇒ 必须报
        // SchemaTooNew（版本诊断）而非 CorruptJournal（损坏误报）。
        let (_d, p) = tmp();
        let header = format!(
            "{}\n",
            serde_json::to_string(&JournalLine::Header {
                schema_version: CURRENT_SCHEMA_VERSION + 1,
                session_id: "s1".into(),
                created_at_ms: 1
            })
            .expect("序列化")
        );
        let unknown_line = r#"{"type":"mode_from_the_future","seq":1}"#;
        std::fs::write(&p, format!("{header}{unknown_line}\n")).expect("写");
        let err = SessionJournal::open(&p).expect_err("未来版本必须拒读");
        assert!(
            matches!(err, SessionError::SchemaTooNew { .. }),
            "应报 SchemaTooNew（先于行型解析），实际：{err:?}"
        );
    }

    #[test]
    fn create_writes_header_and_syncs() {
        let (_d, p) = tmp();
        let j = SessionJournal::create(&p, "abc").expect("创建");
        assert_eq!(j.session_id(), "abc");
        assert_eq!(j.schema_version(), CURRENT_SCHEMA_VERSION);
        assert_eq!(j.next_seq(), 1);
        assert!(!j.repaired_torn_tail());
        let raw = std::fs::read_to_string(&p).expect("读");
        assert!(raw.starts_with("{\"type\":\"header\","), "{raw}");
        assert!(raw.ends_with('\n'));
    }

    /// 全部只读访问器一次走完（防「写了没测」的 accessor 漏覆盖）。
    #[test]
    fn accessors_expose_journal_state() {
        let (_d, p) = tmp();
        let mut j = SessionJournal::create(&p, "acc").expect("创建");
        j.append_message(Role::User, "x").expect("追加");
        assert_eq!(j.lines().len(), 2, "头 + 1 条消息");
        assert_eq!(j.session_id(), "acc");
        assert_eq!(j.schema_version(), CURRENT_SCHEMA_VERSION);
        assert!(j.created_at_ms() > 0);
        assert_eq!(j.next_seq(), 2);
        assert_eq!(j.path(), p.as_path());
        assert!(!j.repaired_torn_tail());
    }

    #[test]
    fn create_refuses_existing_file() {
        let (_d, p) = tmp();
        SessionJournal::create(&p, "a").expect("首次创建");
        let err = SessionJournal::create(&p, "a").expect_err("已存在必须拒绝");
        assert!(matches!(err, SessionError::Io { .. }), "{err:?}");
    }

    #[test]
    fn append_and_replay_roundtrip() {
        let (_d, p) = tmp();
        let mut j = SessionJournal::create(&p, "s1").expect("创建");
        let m1 = j.append_message(Role::User, "你好").expect("追加");
        let m2 = j.append_message(Role::Assistant, "在的").expect("追加");
        j.append_event("tool.call.started", serde_json::json!({"tool": "bash"}))
            .expect("追加事件");
        j.append_run_state("r1", RunState::Queued)
            .expect("追加运行态");
        assert_eq!(m1.seq, 1);
        assert_eq!(m2.seq, 2);
        assert_eq!(j.next_seq(), 5); // 4 条记录 +1

        let back = SessionJournal::open(&p).expect("重开");
        assert_eq!(back.session_id(), "s1");
        assert_eq!(back.messages().len(), 2);
        assert_eq!(back.messages()[0].text, "你好");
        assert_eq!(back.messages()[1].role, Role::Assistant);
        assert_eq!(back.events().len(), 1);
        assert_eq!(back.events()[0].kind, "tool.call.started");
        assert_eq!(
            back.run_states(),
            vec![("r1".to_string(), RunState::Queued)]
        );
        assert_eq!(back.next_seq(), 5);
        assert!(!back.repaired_torn_tail());
    }

    #[test]
    fn torn_tail_is_repaired_and_flagged() {
        let (_d, p) = tmp();
        {
            let mut j = SessionJournal::create(&p, "s1").expect("创建");
            j.append_message(Role::User, "完整行").expect("追加");
        }
        // 追加半行（无换行的坏 JSON）。
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&p)
                .expect("打开");
            f.write_all(b"{\"type\":\"message\",").expect("写半行");
        }
        let j = SessionJournal::open(&p).expect("重开必须修复撕裂尾");
        assert!(j.repaired_torn_tail(), "必须置修复标志");
        assert_eq!(j.messages().len(), 1, "撕裂行不得进入回放");
        assert_eq!(j.next_seq(), 2);
        // 修复后文件回到干净态（可继续追加）。
        let mut j = j;
        j.append_message(Role::Assistant, "修复后追加")
            .expect("追加");
        let again = SessionJournal::open(&p).expect("再开");
        assert_eq!(again.messages().len(), 2);
        assert!(!again.repaired_torn_tail(), "二次打开不应再报修复");
    }

    #[test]
    fn unterminated_valid_line_is_completed_not_truncated() {
        let (_d, p) = tmp();
        {
            let mut j = SessionJournal::create(&p, "s1").expect("创建");
            j.append_message(Role::User, "完整行").expect("追加");
        }
        // 追加一条**完整 JSON** 但缺换行。
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&p)
                .expect("打开");
            let line = JournalLine::Message {
                seq: 2,
                ts_ms: 5,
                role: Role::User,
                text: "无换行".into(),
                blocks: Vec::new(),
                is_tool_output: false,
            };
            f.write_all(serde_json::to_string(&line).expect("序列化").as_bytes())
                .expect("写");
        }
        let j = SessionJournal::open(&p).expect("重开");
        assert!(!j.repaired_torn_tail(), "完整行不算撕裂");
        assert_eq!(j.messages().len(), 2, "补换行后数据不丢");
        assert_eq!(j.messages()[1].text, "无换行");
        let raw = std::fs::read_to_string(&p).expect("读");
        assert!(raw.ends_with('\n'), "补上换行后文件必须以 \\n 结尾");
    }

    #[test]
    fn corrupt_middle_line_fails_closed() {
        let (_d, p) = tmp();
        {
            let mut j = SessionJournal::create(&p, "s1").expect("创建");
            j.append_message(Role::User, "好行").expect("追加");
        }
        // 在**中间**插入坏行（头与好行之间）——重写文件（测试专用构造）。
        let raw = std::fs::read_to_string(&p).expect("读");
        let lines: Vec<&str> = raw.lines().collect();
        let mut evil = lines[0].to_string();
        evil.push('\n');
        evil.push_str("{\"type\":\"message\", BROKEN\n");
        evil.push_str(lines[1]);
        evil.push('\n');
        std::fs::write(&p, evil).expect("写坏文件");

        let err = SessionJournal::open(&p).expect_err("中间坏行必须报错");
        assert!(
            matches!(err, SessionError::CorruptJournal { line: 2, .. }),
            "坏行在第 2 行：{err:?}"
        );
    }

    #[test]
    fn seq_gap_is_corruption() {
        let (_d, p) = tmp();
        {
            let mut j = SessionJournal::create(&p, "s1").expect("创建");
            j.append_message(Role::User, "a").expect("追加");
            j.append_message(Role::User, "b").expect("追加");
        }
        // 把第 3 行的 seq 从 2 改成 5（制造断裂）。
        let raw = std::fs::read_to_string(&p).expect("读");
        let fixed = raw.replace("\"seq\":2", "\"seq\":5");
        assert_ne!(raw, fixed, "测试前提：替换必须生效（§9.2 教训）");
        std::fs::write(&p, fixed).expect("写");
        let err = SessionJournal::open(&p).expect_err("seq 断裂必须报错");
        assert!(err.to_string().contains("seq 断裂"), "{err}");
    }

    #[test]
    fn header_must_be_first_and_only() {
        let (_d, p) = tmp();
        std::fs::write(
            &p,
            "{\"type\":\"message\",\"seq\":1,\"ts_ms\":0,\"role\":\"user\",\"text\":\"x\"}\n",
        )
        .expect("写");
        let err = SessionJournal::open(&p).expect_err("首行非头必须报错");
        assert!(err.to_string().contains("首行不是头"), "{err}");

        let (_d2, p2) = tmp();
        {
            let mut j = SessionJournal::create(&p2, "s1").expect("创建");
            j.append_message(Role::User, "a").expect("追加");
        }
        let raw = std::fs::read_to_string(&p2).expect("读");
        let with_dup = format!("{raw}{}\n", raw.trim_end());
        std::fs::write(&p2, with_dup).expect("写重复头");
        let err = SessionJournal::open(&p2).expect_err("重复头必须报错");
        assert!(err.to_string().contains("重复的头行"), "{err}");
    }

    #[test]
    fn schema_too_new_is_rejected() {
        let (_d, p) = tmp();
        let header = format!(
            "{}\n",
            serde_json::to_string(&JournalLine::Header {
                schema_version: 99,
                session_id: "s1".into(),
                created_at_ms: 1
            })
            .expect("序列化")
        );
        std::fs::write(&p, header).expect("写");
        let err = SessionJournal::open(&p).expect_err("超前版本必须拒绝");
        assert!(
            matches!(
                err,
                SessionError::SchemaTooNew {
                    found: 99,
                    current: 4,
                    ..
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn empty_file_is_corrupt_not_panic() {
        let (_d, p) = tmp();
        std::fs::write(&p, b"").expect("写空");
        let err = SessionJournal::open(&p).expect_err("空文件必须报错");
        assert!(
            err.to_string().contains("首行即撕裂") || err.to_string().contains("为空"),
            "{err}"
        );
    }

    #[test]
    fn header_only_file_opens_fine() {
        let (_d, p) = tmp();
        SessionJournal::create(&p, "s1").expect("创建");
        let j = SessionJournal::open(&p).expect("仅头文件可开");
        assert!(j.messages().is_empty());
        assert_eq!(j.next_seq(), 1);
    }

    #[test]
    fn split_complete_lines_cases() {
        assert_eq!(split_complete_lines(b""), (vec![], Tail::None));
        assert_eq!(
            split_complete_lines(b"abc"),
            (vec![], Tail::Torn(b"abc".to_vec()))
        );
        let (lines, tail) = split_complete_lines(b"{\"a\":1}\n{\"b\":2}");
        assert_eq!(lines, vec!["{\"a\":1}".to_string()]);
        assert_eq!(tail, Tail::UnterminatedValid("{\"b\":2}".to_string()));
        let (lines, tail) = split_complete_lines(b"a\nb\nc\n");
        assert_eq!(lines, vec!["a", "b", "c"]);
        assert_eq!(tail, Tail::None);
    }

    // ---------------------------------------------------------------- AC-12 错误注入缝
    // #170-M8：journal 写失败灾难路径（M7 点名 journal.rs:478 `SesJrWriteLine` 失败臂 region 债）。
    // 注入形态 = `write_line` 写入端泛化 `impl Write`（生产面恒传 `&mut File`，行为零变化）；
    // 注入 writer 定义在 `#[cfg(test)] mod tests` 内 ⇒ 不进生产构建面（issue-170 §160 约束）。

    /// 确定性注入 writer：任何 write 即失败（AC-12「第 N 次写失败」的 N=1 形态）。
    struct InjectWriteFailure;
    impl std::io::Write for InjectWriteFailure {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("注入写失败"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn msg_line(seq: u64) -> JournalLine {
        JournalLine::Message {
            seq,
            ts_ms: 0,
            role: Role::User,
            text: "灾难路径注入".to_string(),
            blocks: Vec::new(),
            is_tool_output: false,
        }
    }

    /// TC-M8-2：注入写失败 ⇒ `SesJrWriteLine` 错误臂被真实走亮（fail-closed，
    /// 返回 [`SessionError::Io`] 而非 panic / 静默吞掉），且 path 原样透传。
    #[test]
    fn write_failure_arm_lights_up_via_injected_writer() {
        let (_d, p) = tmp();
        let err = write_line(&mut InjectWriteFailure, &p, &msg_line(1))
            .expect_err("注入写失败必须 Err（灾难路径走亮）");
        match err {
            SessionError::Io {
                op: SessionIoOp::Journal(&crate::i18n::Key::SesJrWriteLine),
                path,
                ..
            } => assert_eq!(path, p, "错误必须携带 journal 真实路径"),
            other => panic!("应为 Io(JrWriteLine) 错误，实际 {other:?}"),
        }
    }

    /// 真实 OS 级写失败：对端已关闭的 [`std::os::unix::net::UnixStream`] ⇒ `write_all`
    /// 返回 EPIPE（非模拟错误对象）⇒ 同一错误臂。`#[cfg(unix)]`（仓内仅 macOS/Linux 面）。
    #[cfg(unix)]
    #[test]
    fn write_failure_arm_lights_up_via_epipe() {
        let (mut a, b) = std::os::unix::net::UnixStream::pair().expect("unix pair");
        drop(b);
        let (_d, p) = tmp();
        let err = write_line(&mut a, &p, &msg_line(2)).expect_err("对端关闭 ⇒ EPIPE ⇒ Err");
        match err {
            SessionError::Io {
                op: SessionIoOp::Journal(&crate::i18n::Key::SesJrWriteLine),
                ..
            } => {}
            other => panic!("应为 Io(JrWriteLine) 错误，实际 {other:?}"),
        }
    }
}
