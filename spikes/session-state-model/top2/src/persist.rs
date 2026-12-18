//! 持久化：**SQLite 行**（真实 SQL，直接映射）+ **JSONL 事件流**（与候选 A 同口径）。
//!
//! 与 A 的差异仅在**消息 key 的编码**：A′ 的消息引用是 `MsgRef::{Base, Arena}`，
//! 序列化为 `h{i}`（共享历史前缀）/ `a{slot}g{generation}`（自有 arena）。
//! 这使「分叉点之前的结构共享前缀」在行里可辨认，也让恢复端能**校验**
//! 「key 形状 ↔ inherited 计数」的一致性（见 `restore_from_rows`）。

use crate::arena::Idx;
use crate::{MessageNode, MsgRef, Role, Session, SessionSlot, SessionStore, StoreError};
use std::sync::Arc;

// ---------------------------------------------------------------- 行模型

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub key: String,
    pub label: String,
    pub head: Option<String>,
    pub msg_len: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRow {
    pub session_key: String,
    pub ordinal: u32,
    pub key: String,
    pub parent: Option<String>,
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkRow {
    pub session_key: String,
    pub origin_session: String,
    pub origin_message: String,
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SqliteRows {
    pub sessions: Vec<SessionRow>,
    pub messages: Vec<MessageRow>,
    pub forks: Vec<ForkRow>,
}

pub const DDL: &str = "\
CREATE TABLE IF NOT EXISTS sessions(key TEXT PRIMARY KEY, label TEXT NOT NULL, head TEXT, msg_len INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS messages(session_key TEXT NOT NULL, ordinal INTEGER NOT NULL, key TEXT NOT NULL, parent TEXT, role TEXT NOT NULL, content TEXT NOT NULL, PRIMARY KEY(session_key, ordinal));
CREATE TABLE IF NOT EXISTS forks(session_key TEXT PRIMARY KEY, origin_session TEXT NOT NULL, origin_message TEXT NOT NULL, label TEXT NOT NULL);";

impl SqliteRows {
    /// 产出可直接执行的 SQL（DDL + INSERT）。
    pub fn to_sql(&self) -> String {
        let mut sql = String::from("BEGIN;\n");
        sql.push_str(DDL);
        sql.push('\n');
        for row in &self.sessions {
            sql.push_str(&format!(
                "INSERT INTO sessions(key,label,head,msg_len) VALUES ({},{},{},{});\n",
                sql_str(&row.key),
                sql_str(&row.label),
                sql_opt(&row.head),
                row.msg_len
            ));
        }
        for row in &self.messages {
            sql.push_str(&format!(
                "INSERT INTO messages(session_key,ordinal,key,parent,role,content) VALUES ({},{},{},{},{},{});\n",
                sql_str(&row.session_key),
                row.ordinal,
                sql_str(&row.key),
                sql_opt(&row.parent),
                sql_str(&row.role),
                sql_str(&row.content)
            ));
        }
        for row in &self.forks {
            sql.push_str(&format!(
                "INSERT INTO forks(session_key,origin_session,origin_message,label) VALUES ({},{},{},{});\n",
                sql_str(&row.session_key),
                sql_str(&row.origin_session),
                sql_str(&row.origin_message),
                sql_str(&row.label)
            ));
        }
        sql.push_str("COMMIT;\n");
        sql
    }

    /// 解析三张表的 `sqlite3 -json` 查询输出。
    pub fn from_json(sessions: &str, messages: &str, forks: &str) -> Result<Self, StoreError> {
        let mut rows = Self::default();
        for row in json_rows(sessions, "sessions")? {
            rows.sessions.push(SessionRow {
                key: row.string("key")?,
                label: row.string("label")?,
                head: row.opt_string("head")?,
                msg_len: row.usize("msg_len")?,
            });
        }
        for row in json_rows(messages, "messages")? {
            rows.messages.push(MessageRow {
                session_key: row.string("session_key")?,
                ordinal: u32::try_from(row.usize("ordinal")?).map_err(|_| bad("ordinal 越界"))?,
                key: row.string("key")?,
                parent: row.opt_string("parent")?,
                role: row.string("role")?,
                content: row.string("content")?,
            });
        }
        for row in json_rows(forks, "forks")? {
            rows.forks.push(ForkRow {
                session_key: row.string("session_key")?,
                origin_session: row.string("origin_session")?,
                origin_message: row.string("origin_message")?,
                label: row.string("label")?,
            });
        }
        rows.sessions.sort_by_key(|r| loose_key(&r.key));
        rows.messages
            .sort_by_key(|r| (loose_key(&r.session_key), r.ordinal));
        rows.forks.sort_by_key(|r| loose_key(&r.session_key));
        Ok(rows)
    }

    pub fn session_row(&self, key: &str) -> Option<&SessionRow> {
        self.sessions.iter().find(|row| row.key == key)
    }
}

fn sql_str(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn sql_opt(value: &Option<String>) -> String {
    match value {
        Some(v) => sql_str(v),
        None => "NULL".to_string(),
    }
}

fn bad(message: &str) -> StoreError {
    StoreError::Persist(message.to_string())
}

/// 稳定索引 key：`s{slot}g{generation}`。
pub fn session_key(id: crate::SessionId) -> String {
    format!("s{id}")
}

pub fn message_key(id: MsgRef) -> String {
    id.to_key()
}

fn parse_slot_generation(key: &str) -> Result<(u32, u32), StoreError> {
    let (slot, generation) = key
        .split_once('g')
        .ok_or_else(|| bad(&format!("非法稳定索引: {key:?}")))?;
    let slot = slot
        .parse::<u32>()
        .map_err(|_| bad(&format!("非法 slot: {key:?}")))?;
    let generation = generation
        .parse::<u32>()
        .map_err(|_| bad(&format!("非法 generation: {key:?}")))?;
    Ok((slot, generation))
}

fn loose_key(key: &str) -> (u32, u32) {
    let rest = key
        .strip_prefix(|c: char| c.is_ascii_alphabetic() && c != 'g')
        .unwrap_or(key);
    parse_slot_generation(rest).unwrap_or((u32::MAX, u32::MAX))
}

fn session_id(key: &str) -> Result<crate::SessionId, StoreError> {
    let rest = key
        .strip_prefix('s')
        .ok_or_else(|| bad(&format!("会话 key 缺少 's' 前缀: {key:?}")))?;
    let (slot, generation) = parse_slot_generation(rest)?;
    Ok(Idx::from_parts(slot, generation))
}

fn message_ref(key: &str) -> Result<MsgRef, StoreError> {
    MsgRef::parse_key(key).ok_or_else(|| {
        bad(&format!(
            "非法消息 key（期望 h{{i}} 或 a{{slot}}g{{gen}}）: {key:?}"
        ))
    })
}

// ---------------------------------------------------------------- 导出

pub fn export_rows(store: &SessionStore) -> SqliteRows {
    let mut rows = SqliteRows::default();
    for (sid, slot) in store.sessions.iter() {
        rows.sessions.push(SessionRow {
            key: session_key(sid),
            label: slot.label.clone(),
            head: slot.session.head().map(message_key),
            msg_len: slot.session.len(),
        });
        for (ordinal, (mid, body)) in slot.session.iter().enumerate() {
            rows.messages.push(MessageRow {
                session_key: session_key(sid),
                ordinal: ordinal as u32,
                key: message_key(mid),
                parent: slot.session.parent_of(mid).flatten().map(message_key),
                role: body.role.as_str().to_string(),
                content: body.content.clone(),
            });
        }
        if let Some((origin, from)) = slot.origin {
            rows.forks.push(ForkRow {
                session_key: session_key(sid),
                origin_session: session_key(origin),
                origin_message: message_key(from),
                label: slot.label.clone(),
            });
        }
    }
    rows
}

// ---------------------------------------------------------------- 从行恢复

pub fn restore_from_rows(rows: &SqliteRows) -> Result<SessionStore, StoreError> {
    let mut store = SessionStore::new();
    let mut ordered: Vec<&SessionRow> = rows.sessions.iter().collect();
    ordered.sort_by_key(|r| loose_key(&r.key));

    for (position, row) in ordered.iter().enumerate() {
        let id = session_id(&row.key)?;
        if id.index() != position {
            return Err(bad(&format!(
                "会话槽位不连续: {} 出现在位置 {position}",
                row.key
            )));
        }
        let origin = match rows.forks.iter().find(|f| f.session_key == row.key) {
            Some(fork) => Some((
                session_id(&fork.origin_session)?,
                message_ref(&fork.origin_message)?,
            )),
            None => None,
        };
        // A′：fork 的子会话继承「分叉点及其之前」的全部消息 ⇒ inherited 由 fork 记录**在父会话上**导出
        // （用父会话自身的 `index_of` 解析分叉点，从而同时**校验**该分叉点确实存在于父会话）
        let inherited = match origin {
            Some((origin_id, from)) => {
                let parent = store
                    .sessions
                    .get(origin_id)
                    .ok_or_else(|| bad("fork 记录指向不存在的父会话"))?;
                let index = parent.session.index_of(from).ok_or_else(|| {
                    bad(&format!("fork 记录的分叉点不在父会话中: {}", from.to_key()))
                })?;
                index + 1
            }
            None => 0,
        };

        let mut own: Vec<&MessageRow> = rows
            .messages
            .iter()
            .filter(|m| m.session_key == row.key)
            .collect();
        own.sort_by_key(|m| m.ordinal);
        if own.len() != row.msg_len {
            return Err(bad(&format!(
                "会话 {} 消息数不符: {} vs {}",
                row.key,
                own.len(),
                row.msg_len
            )));
        }

        let mut prefix_bodies: Vec<Arc<crate::MessageBody>> = Vec::new();
        let mut arena_messages: Vec<(MessageNode, u32)> = Vec::new();
        let mut previous: Option<MsgRef> = None;
        for (index, message) in own.iter().enumerate() {
            let ordinal = message.ordinal as usize;
            if ordinal != index {
                return Err(bad(&format!(
                    "ordinal 不连续: {} 出现在位置 {index}",
                    message.ordinal
                )));
            }
            let role = Role::parse(&message.role)
                .ok_or_else(|| bad(&format!("未知 role: {}", message.role)))?;
            let parent_row = match message.parent.as_deref() {
                Some(key) => Some(message_ref(key)?),
                None => None,
            };
            if parent_row != previous {
                return Err(bad(&format!(
                    "消息 {} 的 parent {parent_row:?} 与恢复的链式 parent {previous:?} 不一致",
                    message.key
                )));
            }
            let body = Arc::new(crate::MessageBody {
                role,
                content: message.content.clone(),
            });
            if index < inherited {
                if message.key != format!("h{index}") {
                    return Err(bad(&format!(
                        "继承前缀的 key 必须为 h{index}，实得 {}",
                        message.key
                    )));
                }
                prefix_bodies.push(body);
                previous = Some(MsgRef::Base(index as u32));
            } else {
                let expected_slot = index - inherited;
                match message_ref(&message.key)? {
                    MsgRef::Arena(idx) if idx.index() == expected_slot => {
                        arena_messages.push((MessageNode::new(body, previous), idx.generation()));
                        previous = Some(MsgRef::Arena(idx));
                    }
                    other => {
                        return Err(bad(&format!(
                            "自有消息的 key 必须为 a{expected_slot}g*，实得 {} ({other})",
                            message.key
                        )));
                    }
                }
            }
        }

        let head = match row.head.as_deref() {
            Some(key) => Some(message_ref(key)?),
            None => None,
        };
        let mut session = Session::new();
        session.restore_base(inherited, &prefix_bodies);
        for (node, generation) in arena_messages {
            session.restore_arena(node, generation);
        }
        session.set_head(head);
        if session.len() != row.msg_len {
            return Err(bad(&format!(
                "会话 {} 恢复后长度不符: {} vs {}",
                row.key,
                session.len(),
                row.msg_len
            )));
        }
        // head 必须**恰为末条消息**（A′ 的 head 语义：最后写入的消息；空会话必须为 None）
        match (head, session.len()) {
            (None, 0) => {}
            (Some(head), len) if len > 0 => {
                if session.index_of(head) != Some(len - 1) {
                    return Err(bad(&format!(
                        "会话 {} 的 head 不是末条消息: {}",
                        row.key,
                        head.to_key()
                    )));
                }
            }
            (head, len) => {
                return Err(bad(&format!(
                    "会话 {} 的 head 与长度不自洽: {head:?} / {len}",
                    row.key
                )));
            }
        }
        store.sessions.push_with_generation(
            SessionSlot::new(row.label.clone(), session, origin),
            id.generation(),
        );
    }

    for fork in &rows.forks {
        let origin = session_id(&fork.origin_session)?;
        let from = message_ref(&fork.origin_message)?;
        if let Some(slot) = store.sessions.get_mut(origin) {
            slot.session.record_branch(from);
        }
    }
    Ok(store)
}

// ---------------------------------------------------------------- JSONL 事件

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    SessionCreated {
        session: String,
        label: String,
    },
    MessageAppended {
        session: String,
        message: String,
        parent: Option<String>,
        ordinal: u32,
        role: String,
        content: String,
    },
    SessionForked {
        session: String,
        origin: String,
        origin_message: String,
        label: String,
    },
}

impl Event {
    pub fn to_json(&self) -> String {
        match self {
            Self::SessionCreated { session, label } => {
                format!(
                    "{{\"type\":\"session_created\",\"session\":{},\"label\":{}}}",
                    json_str(session),
                    json_str(label)
                )
            }
            Self::MessageAppended {
                session,
                message,
                parent,
                ordinal,
                role,
                content,
            } => format!(
                "{{\"type\":\"message_appended\",\"session\":{},\"message\":{},\"parent\":{},\"ordinal\":{},\"role\":{},\"content\":{}}}",
                json_str(session),
                json_str(message),
                json_opt(parent),
                ordinal,
                json_str(role),
                json_str(content)
            ),
            Self::SessionForked {
                session,
                origin,
                origin_message,
                label,
            } => format!(
                "{{\"type\":\"session_forked\",\"session\":{},\"origin\":{},\"origin_message\":{},\"label\":{}}}",
                json_str(session),
                json_str(origin),
                json_str(origin_message),
                json_str(label)
            ),
        }
    }

    pub fn parse_json(line: &str) -> Result<Self, StoreError> {
        let Json::Obj(fields) = parse_json(line)? else {
            return Err(bad("事件行不是 JSON 对象"));
        };
        let obj = JsonObj { fields };
        let kind = obj.string("type")?;
        match kind.as_str() {
            "session_created" => Ok(Self::SessionCreated {
                session: obj.string("session")?,
                label: obj.string("label")?,
            }),
            "message_appended" => Ok(Self::MessageAppended {
                session: obj.string("session")?,
                message: obj.string("message")?,
                parent: obj.opt_string("parent")?,
                ordinal: u32::try_from(obj.usize("ordinal")?).map_err(|_| bad("ordinal 越界"))?,
                role: obj.string("role")?,
                content: obj.string("content")?,
            }),
            "session_forked" => Ok(Self::SessionForked {
                session: obj.string("session")?,
                origin: obj.string("origin")?,
                origin_message: obj.string("origin_message")?,
                label: obj.string("label")?,
            }),
            other => Err(bad(&format!("未知事件类型: {other}"))),
        }
    }
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn json_str(value: &str) -> String {
    format!("\"{}\"", json_escape(value))
}

fn json_opt(value: &Option<String>) -> String {
    match value {
        Some(v) => json_str(v),
        None => "null".to_string(),
    }
}

// ---------------------------------------------------------------- 最小 JSON 解析器

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Str(String),
    Int(u64),
    Obj(Vec<(String, Json)>),
    Arr(Vec<Json>),
}

impl Json {
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }
}

fn parse_json(input: &str) -> Result<Json, StoreError> {
    let mut parser = JsonParser {
        bytes: input.as_bytes(),
        at: 0,
    };
    let value = parser.value()?;
    parser.skip_ws();
    if parser.at != parser.bytes.len() {
        return Err(bad(&format!("JSON 尾部有多余字节（位置 {}）", parser.at)));
    }
    Ok(value)
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl JsonParser<'_> {
    fn skip_ws(&mut self) {
        while self.at < self.bytes.len() && self.bytes[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }

    fn eat(&mut self, expected: u8) -> Result<(), StoreError> {
        self.skip_ws();
        match self.bytes.get(self.at) {
            Some(byte) if *byte == expected => {
                self.at += 1;
                Ok(())
            }
            other => Err(bad(&format!(
                "JSON 位置 {} 期望 {:?}，实得 {other:?}",
                self.at, expected as char
            ))),
        }
    }

    fn value(&mut self) -> Result<Json, StoreError> {
        self.skip_ws();
        match self.bytes.get(self.at) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b'n') => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            Some(byte) if byte.is_ascii_digit() => self.number(),
            other => Err(bad(&format!(
                "JSON 位置 {} 出现未支持的构造: {other:?}",
                self.at
            ))),
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), StoreError> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(())
        } else {
            Err(bad(&format!("JSON 位置 {} 期望字面量 {word}", self.at)))
        }
    }

    fn number(&mut self) -> Result<Json, StoreError> {
        let start = self.at;
        while self.at < self.bytes.len() && self.bytes[self.at].is_ascii_digit() {
            self.at += 1;
        }
        let text =
            core::str::from_utf8(&self.bytes[start..self.at]).map_err(|e| bad(&e.to_string()))?;
        Ok(Json::Int(
            text.parse::<u64>()
                .map_err(|_| bad(&format!("整数解析失败: {text}")))?,
        ))
    }

    fn array(&mut self) -> Result<Json, StoreError> {
        self.eat(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.at) == Some(&b']') {
            self.at += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Json::Arr(items));
                }
                other => {
                    return Err(bad(&format!(
                        "JSON 数组位置 {} 期望 ',' 或 ']'，实得 {other:?}",
                        self.at
                    )));
                }
            }
        }
    }

    fn object(&mut self) -> Result<Json, StoreError> {
        self.eat(b'{')?;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.at) == Some(&b'}') {
            self.at += 1;
            return Ok(Json::Obj(fields));
        }
        loop {
            let key = self.string()?;
            self.eat(b':')?;
            let value = self.value()?;
            fields.push((key, value));
            self.skip_ws();
            match self.bytes.get(self.at) {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Obj(fields));
                }
                other => {
                    return Err(bad(&format!(
                        "JSON 对象位置 {} 期望 ',' 或 '}}'，实得 {other:?}",
                        self.at
                    )));
                }
            }
        }
    }

    fn string(&mut self) -> Result<String, StoreError> {
        self.eat(b'"')?;
        let mut out = String::new();
        loop {
            let byte = *self
                .bytes
                .get(self.at)
                .ok_or_else(|| bad("JSON 字符串未闭合"))?;
            self.at += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escape = *self
                        .bytes
                        .get(self.at)
                        .ok_or_else(|| bad("JSON 转义未完成"))?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'u' => {
                            let hex = self
                                .bytes
                                .get(self.at..self.at + 4)
                                .ok_or_else(|| bad("\\u 转义不完整"))?;
                            self.at += 4;
                            let hex = core::str::from_utf8(hex).map_err(|e| bad(&e.to_string()))?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|_| bad(&format!("非法 \\u 转义: {hex}")))?;
                            if (0xD800..0xE000).contains(&code) {
                                return Err(bad("本原型不支持 \\uXXXX 代理对（写入端不会产生）"));
                            }
                            out.push(
                                char::from_u32(code)
                                    .ok_or_else(|| bad(&format!("非法码点: {code}")))?,
                            );
                        }
                        other => return Err(bad(&format!("未支持的转义: \\{}", other as char))),
                    }
                }
                _ => {
                    let start = self.at - 1;
                    let mut end = self.at;
                    while end < self.bytes.len()
                        && self.bytes[end] != b'"'
                        && self.bytes[end] != b'\\'
                    {
                        end += 1;
                    }
                    let chunk = core::str::from_utf8(&self.bytes[start..end])
                        .map_err(|e| bad(&e.to_string()))?;
                    out.push_str(chunk);
                    self.at = end;
                }
            }
        }
    }
}

fn json_rows(input: &str, table: &str) -> Result<Vec<JsonObj>, StoreError> {
    // `sqlite3 -json` 对空结果集输出空字符串（不是 `[]`）
    if input.trim().is_empty() {
        return Ok(Vec::new());
    }
    match parse_json(input)? {
        Json::Arr(items) => items
            .into_iter()
            .map(|item| match item {
                Json::Obj(fields) => Ok(JsonObj { fields }),
                _ => Err(bad(&format!("表 {table} 的查询结果含非对象元素"))),
            })
            .collect(),
        _ => Err(bad(&format!("表 {table} 的查询结果不是 JSON 数组"))),
    }
}

struct JsonObj {
    fields: Vec<(String, Json)>,
}

impl JsonObj {
    fn find(&self, key: &str) -> Result<&Json, StoreError> {
        self.fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
            .ok_or_else(|| bad(&format!("缺少字段 {key:?}")))
    }

    fn opt_string(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self.find(key)?.as_str().map(str::to_string))
    }

    fn string(&self, key: &str) -> Result<String, StoreError> {
        self.opt_string(key)?
            .ok_or_else(|| bad(&format!("字段 {key:?} 不是字符串")))
    }

    fn usize(&self, key: &str) -> Result<usize, StoreError> {
        self.find(key)?
            .as_u64()
            .map(|n| n as usize)
            .ok_or_else(|| bad(&format!("字段 {key:?} 不是整数")))
    }
}

// ---------------------------------------------------------------- 从事件恢复

pub fn restore_from_events(events: &[Event]) -> Result<SessionStore, StoreError> {
    let mut store = SessionStore::new();
    for event in events {
        match event {
            Event::SessionCreated { session, label } => {
                let id = store.create(label);
                same_key(&session_key(id), session, "session_created")?;
            }
            Event::MessageAppended {
                session,
                message,
                parent,
                ordinal,
                role,
                content,
            } => {
                let id = session_id(session)?;
                let expected_parent = match parent.as_deref() {
                    Some(key) => Some(message_ref(key)?),
                    None => None,
                };
                let len = store
                    .sessions
                    .get(id)
                    .ok_or_else(|| bad(&format!("事件引用未知会话: {session}")))?
                    .session
                    .len();
                if len != *ordinal as usize {
                    return Err(bad(&format!(
                        "事件 ordinal 不连续: {ordinal} vs 实长 {len}"
                    )));
                }
                let role = Role::parse(role).ok_or_else(|| bad(&format!("未知 role: {role}")))?;
                let appended = store.append(id, role, content)?;
                same_key(&appended.to_key(), message, "message_appended")?;
                let slot = store
                    .sessions
                    .get(id)
                    .ok_or_else(|| bad("会话在追加后消失"))?;
                if slot.session.parent_of(appended) != Some(expected_parent) {
                    return Err(bad(&format!("事件 parent 与重建结果不一致: {message}")));
                }
                if slot.session.head() != Some(appended) {
                    return Err(bad(&format!("重放后 head 不是最后一条: {message}")));
                }
            }
            Event::SessionForked {
                session,
                origin,
                origin_message,
                label,
            } => {
                let origin_id = session_id(origin)?;
                let from = message_ref(origin_message)?;
                let child = store.fork(origin_id, from)?;
                same_key(&session_key(child), session, "session_forked")?;
                let slot = store
                    .sessions
                    .get(child)
                    .ok_or_else(|| bad("子会话在 fork 后消失"))?;
                if &slot.label != label {
                    return Err(bad(&format!("fork 标签不一致: {} vs {label}", slot.label)));
                }
            }
        }
    }
    Ok(store)
}

fn same_key(actual: &str, expected: &str, event: &str) -> Result<(), StoreError> {
    if actual == expected {
        Ok(())
    } else {
        Err(bad(&format!(
            "{event} 重放后稳定索引变化: {actual} vs {expected}"
        )))
    }
}

// ---------------------------------------------------------------- 逐字段比对

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompareReport {
    pub fields_compared: usize,
    pub mismatches: Vec<String>,
}

impl CompareReport {
    pub fn is_equal(&self) -> bool {
        self.mismatches.is_empty()
    }

    fn field(&mut self, path: &str, left: String, right: String) {
        self.fields_compared += 1;
        if left != right {
            self.mismatches.push(format!("{path}: {left} != {right}"));
        }
    }
}

/// **逐字段**比对两个容器（含 `MsgRef` 稳定索引本身与 inherited 计数）。
pub fn compare(left: &SessionStore, right: &SessionStore) -> CompareReport {
    let mut report = CompareReport::default();
    let lhs: Vec<(crate::SessionId, &SessionSlot)> = left.sessions.iter().collect();
    let rhs: Vec<(crate::SessionId, &SessionSlot)> = right.sessions.iter().collect();
    report.field(
        "store.session_count",
        lhs.len().to_string(),
        rhs.len().to_string(),
    );
    for (position, (l, r)) in lhs.iter().zip(rhs.iter()).enumerate() {
        let base = format!("sessions[{position}]");
        report.field(&format!("{base}.key"), l.0.to_string(), r.0.to_string());
        report.field(
            &format!("{base}.label"),
            l.1.label.clone(),
            r.1.label.clone(),
        );
        report.field(
            &format!("{base}.msg_len"),
            l.1.session.len().to_string(),
            r.1.session.len().to_string(),
        );
        report.field(
            &format!("{base}.inherited"),
            l.1.session.inherited().to_string(),
            r.1.session.inherited().to_string(),
        );
        // 注：**不比对** `chunk_count` —— 链的分块拓扑是实现细节（非持久化状态），
        // 从行/事件重建时可能重新分块；列入比对会引入假阳性。
        report.field(
            &format!("{base}.head"),
            fmt_ref(l.1.session.head()),
            fmt_ref(r.1.session.head()),
        );
        report.field(
            &format!("{base}.branches"),
            fmt_refs(l.1.session.branches()),
            fmt_refs(r.1.session.branches()),
        );
        report.field(
            &format!("{base}.origin"),
            fmt_origin(l.1.origin),
            fmt_origin(r.1.origin),
        );
        for (mid, body) in l.1.session.iter() {
            let name = format!("{base}.msg[{}]", mid.to_key());
            let Some(other) = r.1.session.body(mid) else {
                report.field(
                    &format!("{name}.exists"),
                    "true".to_string(),
                    "false".to_string(),
                );
                continue;
            };
            report.field(
                &format!("{name}.role"),
                body.role.as_str().to_string(),
                other.role.as_str().to_string(),
            );
            report.field(
                &format!("{name}.content"),
                body.content.clone(),
                other.content.clone(),
            );
            report.field(
                &format!("{name}.parent"),
                fmt_ref(l.1.session.parent_of(mid).flatten()),
                fmt_ref(r.1.session.parent_of(mid).flatten()),
            );
        }
    }
    report
}

fn fmt_ref(value: Option<MsgRef>) -> String {
    match value {
        Some(id) => id.to_key(),
        None => "null".to_string(),
    }
}

fn fmt_refs(ids: &[MsgRef]) -> String {
    ids.iter()
        .map(|id| id.to_key())
        .collect::<Vec<_>>()
        .join(",")
}

fn fmt_origin(value: Option<(crate::SessionId, MsgRef)>) -> String {
    match value {
        Some((session, message)) => format!("{session}@{}", message.to_key()),
        None => "null".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_and_sql_helpers() {
        assert_eq!(sql_str("it's"), "'it''s'");
        assert_eq!(sql_opt(&None), "NULL");
        assert_eq!(session_key(Idx::from_parts(2, 5)), "s2g5");
        assert_eq!(message_key(MsgRef::Base(3)), "h3");
        assert_eq!(message_key(MsgRef::Arena(Idx::from_parts(4, 1))), "a4g1");
        assert!(session_id("a4g1").is_err());
        assert!(message_ref("4g1").is_err());
        assert_eq!(loose_key("s12g3"), (12, 3));
        let rows = SqliteRows {
            sessions: vec![SessionRow {
                key: "s0g1".into(),
                label: "s".into(),
                head: None,
                msg_len: 0,
            }],
            messages: Vec::new(),
            forks: Vec::new(),
        };
        assert!(
            rows.to_sql().contains(
                "INSERT INTO sessions(key,label,head,msg_len) VALUES ('s0g1','s',NULL,0);"
            )
        );
        assert_eq!(
            rows.session_row("s0g1").map(|r| r.label.as_str()),
            Some("s")
        );
        assert_eq!(rows.session_row("s9g9"), None);
    }

    #[test]
    fn event_json_roundtrip() {
        let events = [
            Event::SessionCreated {
                session: "s0g1".into(),
                label: "s".into(),
            },
            Event::MessageAppended {
                session: "s0g1".into(),
                message: "a0g1".into(),
                parent: None,
                ordinal: 0,
                role: "user".into(),
                content: "引号\" 反斜杠\\ 换行\n".into(),
            },
            Event::SessionForked {
                session: "s1g1".into(),
                origin: "s0g1".into(),
                origin_message: "a0g1".into(),
                label: "s/fork@a0g1".into(),
            },
        ];
        for event in &events {
            assert_eq!(
                &Event::parse_json(&event.to_json()).expect("roundtrip"),
                event
            );
        }
        assert!(Event::parse_json("[1,2]").is_err());
        assert!(Event::parse_json("{\"type\":\"nope\"}").is_err());
        assert!(parse_json("{\"a\":true}").is_err(), "布尔未覆盖 ⇒ 显式报错");
        assert!(
            parse_json("\"\\ud83d\\ude00\"").is_err(),
            "代理对 ⇒ 显式报错"
        );
    }

    #[test]
    fn from_json_reads_sqlite_json_output_and_rejects_malformed() {
        let sessions = r#"[{"key":"s0g1","label":"base","head":null,"msg_len":0}]"#;
        let messages = r#"[{"session_key":"s0g1","ordinal":0,"key":"a0g1","parent":null,"role":"user","content":"x"}]"#;
        let rows = SqliteRows::from_json(sessions, messages, "[]").expect("解析 -json 输出");
        assert_eq!(rows.sessions.len(), 1);
        assert_eq!(rows.messages[0].key, "a0g1");
        assert!(SqliteRows::from_json("{\"key\":\"s0g1\"}", "[]", "[]").is_err());
        assert!(SqliteRows::from_json("[{\"key\":\"s0g1\"}]", "[]", "[]").is_err());
    }
}
