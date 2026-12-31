//! 会话数据模型：元数据、消息/事件/Run 记录与 JSONL 行型。
//!
//! ★ 版本纪律（Epic #3 §4.10）：
//! - 库表（`meta.schema_version`）与会话文件头（`schema_version`）各带版本号；
//! - 新版本**必须能读 N-1**（读取路径只增不改）；破坏性变更走显式迁移（`migrate.rs`）；
//! - 版本**新于**当前实现 ⇒ 显式报错（fail-closed，不猜测）。
//!
//! ★ `seq` 双轨：本文件中 `seq` 是**会话文件内**的行序号（journal 局部单调），
//!   与 runtime `EventBus` 的**全局**事件序号（T2）**无关**——两者不得混用。

use serde::{Deserialize, Serialize};

/// 当前实现支持的 schema 版本。
///
/// 历史：`1` = M1a 首发；`2` = **#149 P1 会话归属**（`sessions` 表增 `cwd` 列，
/// 记录会话所属工作区，供 `/resume`/`-c` 的作用域过滤）。v1→v2 = 纯加列（可读 N-1）。
/// `3` = **ADR-032 上下文压缩**（journal 新增 `Compact` 行型——纯 JSONL 加变体，serde 后向兼容；
/// DB schema 不变）。v2→v3 = 纯加行型（旧 v2 文件无 Compact 行，新代码读取不报错）。
/// `4` = **ADR-043 会话模式**（journal 新增 `Mode` 行型——纯 JSONL 加变体；DB schema 不变；
/// resume 回放取最后一个 Mode 行恢复会话模式）。v3→v4 = 纯加行型。
pub const CURRENT_SCHEMA_VERSION: u32 = 4;

/// **DB** schema 版本（ADR-032：DB 不随 journal 行型变更——`Compact` 纯 JSONL）。
///
/// 与 [`CURRENT_SCHEMA_VERSION`]（JSONL）分离：journal 行型加变体不需 DB 迁移。
/// `ensure_schema` 用本常量判 DB 版本；迁移注册表 `to` = 本常量。
/// 历史：`1` = 首发；`2` = #149 P1（`sessions` 增 `cwd`）；
/// `3` = **会话模型隔离**（`sessions` 增 `model_provider` / `model_name`——
/// 每会话自选模型，切换不再污染全局 config；纯加列，可读 N-1）。
/// `4` = **#230 Project Harness 落盘面**（新建 `project_memory` 与 `session_bindings`
/// 两张表；**不触碰 `sessions` 行**——旧库打开即得两张空表 + 旧会话原样可读）。
/// 纯加表（可读 N-1）：`sessions` / `runs` 的列与语义一字未改。
/// `5` = **#233 `session.delete` 的 tombstone 留痕**（新建 `session_tombstones` 表；
/// **不触碰 `sessions` 行**——删除是物理删 + 留痕，旧库打开即得一张空表 + 旧会话原样可读）。
/// 纯加表（可读 N-1）：`sessions` / `runs` 的列与语义一字未改。
pub const CURRENT_DB_SCHEMA_VERSION: u32 = 5;

/// 消息角色（JSONL/DB 统一小写序列化）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    System,
    Tool,
}

impl Role {
    /// DB 存储用小写串（与 serde 序列化保持一致，防两套口径）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::System => "system",
            Self::Tool => "tool",
        }
    }

    /// 从小写串解析（DB 读取路径）；未知值报错不猜测。
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "user" => Ok(Self::User),
            "assistant" => Ok(Self::Assistant),
            "system" => Ok(Self::System),
            "tool" => Ok(Self::Tool),
            other => Err(crate::i18n::Key::SesMdlUnknownRole.render(
                crate::i18n::Lang::Zh,
                &[&format!("{other:?}", other = other)],
            )),
        }
    }
}

/// Run 状态机（Epic #3 §4.3）：`queued → running → completed|cancelled|failed`；
/// **崩溃恢复**时 `queued|running ⇒ interrupted`（E5：Run 不自动续跑）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Queued,
    Running,
    Completed,
    Cancelled,
    Failed,
    Interrupted,
}

impl RunState {
    /// DB 存储用小写串。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::Interrupted => "interrupted",
        }
    }

    /// 从小写串解析（DB 读取路径）；未知值报错不猜测。
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "completed" => Ok(Self::Completed),
            "cancelled" => Ok(Self::Cancelled),
            "failed" => Ok(Self::Failed),
            "interrupted" => Ok(Self::Interrupted),
            other => Err(crate::i18n::Key::SesMdlUnknownRunState.render(
                crate::i18n::Lang::Zh,
                &[&format!("{other:?}", other = other)],
            )),
        }
    }

    /// 是否属于「未完成」态（崩溃恢复的标记对象；E5）。
    #[must_use]
    pub fn is_unfinished(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

/// 会话状态（M1a 只有 active；archived 为 schema 预留）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Active,
    Archived,
}

impl SessionStatus {
    /// DB 存储用小写串。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }

    /// 从小写串解析（DB 读取路径）。
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "active" => Ok(Self::Active),
            "archived" => Ok(Self::Archived),
            other => Err(crate::i18n::Key::SesMdlUnknownSesState.render(
                crate::i18n::Lang::Zh,
                &[&format!("{other:?}", other = other)],
            )),
        }
    }
}

/// 会话模式（**ADR-043** M1：两值；M2 再议扩展）。
///
/// journal `Mode` 行型负载；缺省（无 Mode 行）= [`SessionMode::Normal`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionMode {
    /// 常规模式（缺省）：无特殊约束。
    #[default]
    Normal,
    /// 方案模式：禁写（bash 组整组禁用；写类工具入口 fail-loud，#123 F-4 教训——
    /// 约束在工具路径内实现，不靠 prompt 自觉）。
    Plan,
}

impl SessionMode {
    /// DB/journal 存储用小写串。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Plan => "plan",
        }
    }

    /// 从小写串解析；未知值报错不猜测。
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "normal" => Ok(Self::Normal),
            "plan" => Ok(Self::Plan),
            other => Err(crate::i18n::Key::SesMdlUnknownMode.render(
                crate::i18n::Lang::Zh,
                &[&format!("{other:?}", other = other)],
            )),
        }
    }
}

/// 会话元数据（DB `sessions` 行的内存映像）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMeta {
    /// 会话 ID（UUID v4）。
    pub id: String,
    /// 标题（可空串）。
    pub title: String,
    /// 状态。
    pub status: SessionStatus,
    /// 创建时间（Unix 毫秒）。
    pub created_at_ms: i64,
    /// 最近更新时间（Unix 毫秒）。
    pub updated_at_ms: i64,
    /// 已落盘消息数（`append_message` 递增）。
    pub message_count: u64,
    /// **会话所属工作区**（`canonicalize(cwd)`；#149 P1）。
    ///
    /// `None` = **位置未知**（schema v1 时期的旧会话，迁移不回填）⇒ 只在「全部会话」
    /// 视图里出现并如实标注，**不**参与工作区作用域过滤。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// **会话自选模型 provider**（会话模型隔离；DB schema v3 加列）。
    ///
    /// `None` = 未选 ⇒ 跟随全局 `config.defaultProvider`（旧会话语义不变）。
    /// 与 [`SessionMeta::model_name`] 成对生效；写入口 = `/model`（TUI）与
    /// `model.switch` RPC（daemon 面）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_provider: Option<String>,
    /// **会话自选模型名**（会话模型隔离；DB schema v3 加列）。
    ///
    /// `None` = 未选 ⇒ 跟随全局 `config.defaultModel`；`Some` ⇒ 本会话选模
    /// **只**用本对（provider+model），**不**读写全局 config——多会话互不影响。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
}

/// Run 记录（DB `runs` 行的内存映像）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// Run ID（UUID v4）。
    pub id: String,
    /// 所属会话 ID。
    pub session_id: String,
    /// 当前状态。
    pub state: RunState,
    /// 创建时间（Unix 毫秒）。
    pub created_at_ms: i64,
    /// 最近状态变更时间（Unix 毫秒）。
    pub updated_at_ms: i64,
}

/// **#233 `session.delete`**：删除留痕行（`session_tombstones` 表）。
///
/// 只记「曾有过哪个会话、删了它什么元数据、谁在何时删的」——**不含会话内容**
/// （内容已随物理删消失，留痕不承担恢复语义）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TombstoneRecord {
    /// 被删会话 ID。
    pub session_id: String,
    /// 删除时点的标题快照。
    pub title: String,
    /// 删除时点的消息数快照。
    pub message_count: i64,
    /// 删除时点的工作区快照（`None` = 位置未知）。
    pub cwd: Option<String>,
    /// 删除时间（Unix 毫秒）。
    pub deleted_at_ms: i64,
    /// 删除来源标签（`rpc` / `cli` / …——调用面给，不猜）。
    pub deleted_by: String,
}

/// 消息中的图像引用（#125 MM-1 / ADR-021 §7：**落盘不内联字节**）。
///
/// 默认记「工作区路径 + sha256」（会话文件不随图膨胀）；**仅当无来源路径**时
/// （如 stdin 输入）才内联 base64。回放时校验 sha256：**文件缺失 / 内容不符 ⇒
/// fail-loud**（绝不静默当作「记得这张图」）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRef {
    /// 媒体类型（`image/png` / `image/jpeg` / `image/webp` / `image/gif`）。
    pub mime: String,
    /// 工作区路径（引用形态）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// 内联 base64（**仅**无 `path` 时使用；二者互斥）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_b64: Option<String>,
    /// 内容 sha256（小写十六进制；回放校验用）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// 像素宽（`None` = 未探测）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// 像素高（`None` = 未探测）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// 消息内容块（**落盘形态**；#125 MM-1）。
///
/// 与模型层 `provider::ContentBlock` **刻意分离**：此处**不持字节**（图像走 [`ImageRef`]
/// 引用），且需要 serde 契约。二者生命周期与不变量不同。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum MessageBlock {
    /// 文本块。
    Text {
        /// 文本。
        text: String,
    },
    /// 图像块（引用形态）。
    Image(ImageRef),
}

/// 消息记录（journal 行 `type=message`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRecord {
    /// 会话内行序号。
    pub seq: u64,
    /// 时间（Unix 毫秒）。
    pub ts_ms: i64,
    /// 角色。
    pub role: Role,
    /// 文本投影（**旧读者兼容**）：新写入时 = `blocks` 的文本拼接；旧文件只有本字段。
    pub text: String,
    /// **保序**内容块（#125 MM-1；含图时才是权威真相）。
    ///
    /// ★ 纯文本消息**不落本键**（`skip_serializing_if`）⇒ 纯文本行字节与 M1a **完全一致**；
    /// 旧文件无本字段 ⇒ 空 ⇒ 由 `text` 降级还原（读取路径只增不改）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<MessageBlock>,
    /// **#165**（ADR-032 确认-1 B）：工具输出 provenance 标记（轻量 bool，不扩口径）。
    ///
    /// `false` 不落本键（旧行字节零变化）；`true` ⇒ 回放路径 wrap_tool_output 包裹生效
    /// （旧文件无本字段 ⇒ serde default `false`——读取路径只增不改）。
    #[serde(default, skip_serializing_if = "is_tool_output_absent")]
    pub is_tool_output: bool,
}

/// `is_tool_output = false` ⇒ 序列化时省略（journal 字节兼容：旧行/新行同字节）。
fn is_tool_output_absent(b: &bool) -> bool {
    !*b
}

/// 事件记录（journal 行 `type=event`；payload 保持开放 JSON，读取路径只增不改）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventRecord {
    /// 会话内行序号。
    pub seq: u64,
    /// 时间（Unix 毫秒）。
    pub ts_ms: i64,
    /// 事件种类（如 `tool.call.started`）。
    pub kind: String,
    /// 开放负载。
    pub payload: serde_json::Value,
}

/// 会话视图（`get`/`resume` 的返回）：元数据 + 回放消息 + Run 列表。
///
/// ★ Run 不自动续跑：`runs` 中可能出现 `interrupted`（E5），调用方如实呈现。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionView {
    /// 元数据。
    pub meta: SessionMeta,
    /// 回放的消息（按 seq 升序）。
    pub messages: Vec<MessageRecord>,
    /// Run 列表（按创建时间升序；含 interrupted）。
    pub runs: Vec<RunRecord>,
}

/// 会话文件的一行（`#[serde(tag)]` 内部标签：`type` 字段判别）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JournalLine {
    /// 首行头（**必须**是第一行）：schema 版本 + 会话身份。
    Header {
        /// schema 版本。
        schema_version: u32,
        /// 会话 ID（须与文件名/DB 一致）。
        session_id: String,
        /// 创建时间（Unix 毫秒）。
        created_at_ms: i64,
    },
    /// 消息。
    Message {
        /// 会话内行序号。
        seq: u64,
        /// 时间（Unix 毫秒）。
        ts_ms: i64,
        /// 角色。
        role: Role,
        /// 文本。
        text: String,
        /// **保序**内容块（#125 MM-1；纯文本消息不落本键）。
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blocks: Vec<MessageBlock>,
        /// **#165**：工具输出 provenance 标记（`false` 不落本键——旧行字节零变化）。
        #[serde(default, skip_serializing_if = "is_tool_output_absent")]
        is_tool_output: bool,
    },
    /// 事件。
    Event {
        /// 会话内行序号。
        seq: u64,
        /// 时间（Unix 毫秒）。
        ts_ms: i64,
        /// 种类。
        kind: String,
        /// 开放负载。
        payload: serde_json::Value,
    },
    /// Run 状态变更（历史日志；当前态以 DB 为准）。
    RunState {
        /// 会话内行序号。
        seq: u64,
        /// 时间（Unix 毫秒）。
        ts_ms: i64,
        /// Run ID。
        run_id: String,
        /// 变更后的状态。
        state: RunState,
    },
    /// **ADR-032 上下文压缩标记**：表示此 seq 之前的 Message 行已被摘要覆盖。
    ///
    /// append-only 不改写——历史 Message 行原样留在磁盘，本标记仅供装配层截取。
    /// 装配只认**最后一个** `Compact` 标记（多次压缩 = 多个标记，仅末个生效）。
    /// 占一个 seq（与 Message/Event/RunState 同口径，参与 seq 连续性校验）。
    /// DB schema 不变（纯 JSONL 行型）；v2 文件无此行型，v3 代码读取不报错。
    Compact {
        /// 会话内行序号。
        seq: u64,
        /// 时间（Unix 毫秒）。
        ts_ms: i64,
        /// 压缩点：`seq < cut_seq` 的 Message 被摘要覆盖。
        cut_seq: u64,
        /// 保留段起点（= `cut_seq`；当前合并方案下两者恒等，独立字段备未来口径扩展）。
        kept_from_seq: u64,
        /// 六段式摘要全文（附录 A prompt 产出）。
        summary: String,
        /// 压缩前装配估算（诚实计量）。
        est_tokens_before: u64,
        /// 压缩后装配估算（含摘要）。
        est_tokens_after: u64,
        /// 压缩请求自身消耗（诚实计量，不隐藏成本）。
        compact_cost_tokens: u64,
    },
    /// **ADR-043 会话模式**：模式切换标记（resume 回放取最后一个恢复）。
    ///
    /// append-only；占一个 seq（与 Message/Event/RunState/Compact 同口径）。
    /// DB schema 不变（纯 JSONL 行型）；v3 文件无此行型，v4 代码读取不报错。
    Mode {
        /// 会话内行序号。
        seq: u64,
        /// 时间（Unix 毫秒）。
        ts_ms: i64,
        /// 切换后的模式。
        mode: SessionMode,
    },
}

impl JournalLine {
    /// 该行的会话内序号（Header 无序号 ⇒ `None`）。
    #[must_use]
    pub fn seq(&self) -> Option<u64> {
        match self {
            Self::Header { .. } => None,
            Self::Message { seq, .. }
            | Self::Event { seq, .. }
            | Self::RunState { seq, .. }
            | Self::Compact { seq, .. }
            | Self::Mode { seq, .. } => Some(*seq),
        }
    }
}

/// Run 状态的稳定小写名集合（状态名钉住测试 + 白名单单一来源）。
#[must_use]
pub fn run_state_names() -> [&'static str; 6] {
    [
        RunState::Queued.as_str(),
        RunState::Running.as_str(),
        RunState::Completed.as_str(),
        RunState::Cancelled.as_str(),
        RunState::Failed.as_str(),
        RunState::Interrupted.as_str(),
    ]
}

/// 当前 Unix 毫秒时间（系统时钟早于 1970 ⇒ 0，不 panic）。
#[must_use]
pub fn now_ms() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_schema_version_is_four() {
        assert_eq!(
            CURRENT_SCHEMA_VERSION, 4,
            "ADR-043 会话模式 ⇒ journal 新增 Mode 行型（v4）；再改动必须走迁移（`migrate.rs` + 生产注册表）"
        );
    }

    #[test]
    fn session_mode_roundtrip_is_lowercase() {
        for (m, s) in [(SessionMode::Normal, "normal"), (SessionMode::Plan, "plan")] {
            assert_eq!(m.as_str(), s);
            assert_eq!(SessionMode::parse(s).ok(), Some(m));
            assert_eq!(
                serde_json::to_string(&m).expect("序列化"),
                format!("\"{s}\"")
            );
        }
        assert!(
            SessionMode::parse("yolo").is_err(),
            "未知模式必须报错不猜测"
        );
    }

    #[test]
    fn mode_line_roundtrip_and_seq() {
        let line = JournalLine::Mode {
            seq: 9,
            ts_ms: 42,
            mode: SessionMode::Plan,
        };
        let json = serde_json::to_string(&line).expect("序列化");
        assert!(json.contains("\"type\":\"mode\""), "内部标签：{json}");
        assert!(json.contains("\"mode\":\"plan\""), "模式负载：{json}");
        let back: JournalLine = serde_json::from_str(&json).expect("反序列化");
        assert_eq!(back, line);
        assert_eq!(back.seq(), Some(9));
    }

    #[test]
    fn role_roundtrip_is_lowercase() {
        for (r, s) in [
            (Role::User, "user"),
            (Role::Assistant, "assistant"),
            (Role::System, "system"),
            (Role::Tool, "tool"),
        ] {
            assert_eq!(r.as_str(), s);
            assert_eq!(Role::parse(s).ok(), Some(r));
            assert_eq!(
                serde_json::to_string(&r).expect("序列化"),
                format!("\"{s}\"")
            );
        }
        assert!(Role::parse("bot").is_err(), "未知角色必须报错不猜测");
    }

    #[test]
    fn run_state_roundtrip_and_unfinished_set() {
        for (st, s) in [
            (RunState::Queued, "queued"),
            (RunState::Running, "running"),
            (RunState::Completed, "completed"),
            (RunState::Cancelled, "cancelled"),
            (RunState::Failed, "failed"),
            (RunState::Interrupted, "interrupted"),
        ] {
            assert_eq!(st.as_str(), s);
            assert_eq!(RunState::parse(s).ok(), Some(st));
        }
        assert!(RunState::parse("flying").is_err());
        assert!(RunState::Queued.is_unfinished() && RunState::Running.is_unfinished());
        for done in [
            RunState::Completed,
            RunState::Cancelled,
            RunState::Failed,
            RunState::Interrupted,
        ] {
            assert!(!done.is_unfinished(), "{done:?} 是终态");
        }
    }

    #[test]
    fn session_status_roundtrip() {
        assert_eq!(SessionStatus::Active.as_str(), "active");
        assert_eq!(SessionStatus::Archived.as_str(), "archived");
        assert_eq!(
            SessionStatus::parse("archived").ok(),
            Some(SessionStatus::Archived)
        );
        assert!(SessionStatus::parse("frozen").is_err());
    }

    #[test]
    fn journal_line_tagged_roundtrip() {
        let line = JournalLine::Message {
            seq: 7,
            ts_ms: 1234,
            role: Role::User,
            text: "你好".into(),
            blocks: Vec::new(),
            is_tool_output: false,
        };
        let json = serde_json::to_string(&line).expect("序列化");
        assert!(
            json.contains("\"type\":\"message\""),
            "内部标签必须是 type 字段：{json}"
        );
        let back: JournalLine = serde_json::from_str(&json).expect("反序列化必须还原同型行");
        assert_eq!(back, line);
        assert_eq!(back.seq(), Some(7));
        assert_eq!(
            JournalLine::Header {
                schema_version: 1,
                session_id: "s".into(),
                created_at_ms: 0
            }
            .seq(),
            None
        );
    }

    #[test]
    fn unknown_line_type_is_rejected() {
        let json = r#"{"type":"quantum","seq":1,"ts_ms":0}"#;
        let err = serde_json::from_str::<JournalLine>(json).unwrap_err();
        assert!(err.to_string().contains("unknown variant") || err.to_string().contains("quantum"));
    }

    #[test]
    fn now_ms_is_monotonic_enough() {
        let a = now_ms();
        let b = now_ms();
        assert!(b >= a, "时间必须单调不减：{a} -> {b}");
        assert!(a > 1_700_000_000_000, "应当是合理的当代时间戳：{a}");
    }
}
