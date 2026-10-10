//! 流式对话客户端（Issue #77 立案裁定 #5/#6：ureq 同步 + SSE 手解析；M1a 不发 thinking 参数）。
//!
//! 两种 api（§4.5）：
//! - `openai-completions`：POST `{base}/v1/chat/completions`，`Authorization: Bearer`；
//!   SSE `data:` 行 → delta（content / reasoning_content / tool_calls）→ `[DONE]` 结束。
//! - `anthropic-messages`：POST `{base}/v1/messages`，`x-api-key` + `anthropic-version`；
//!   SSE `data:` JSON 的 `type` 字段分发（content_block_delta / message_delta / …）。
//!
//! 流式只透传 delta（工具调用增量聚合属 T12）；非 2xx ⇒ `Api` 错误（含状态与体摘要）。

use std::io::{BufRead, BufReader, Read as _};
use std::time::Duration;

use serde::Serialize;

use super::config::{Api, SelectedModel};
use super::error::ProviderError;
use super::thinking::ThinkingLevel;
use crate::encoding::base64_encode;
use crate::prompt::ToolDef;
use crate::session::model::Role;

/// 完整工具调用请求（delta 聚合产物，T12 裁定 #1）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    /// JSON 字符串（原样聚合；解析由执行方负责）。
    pub arguments: String,
}

/// 图像内容块（#125 MM-1 / ADR-021）——模型输入侧的图片承载单元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageBlock {
    /// 媒体类型（`image/png` / `image/jpeg` / `image/webp` / `image/gif`）。
    pub mime: String,
    /// 原始字节（内存态；线上编码为 base64 / data URL）。
    pub data: Vec<u8>,
    /// 像素宽（`None` = 未探测）。
    pub width: Option<u32>,
    /// 像素高（`None` = 未探测）。
    pub height: Option<u32>,
    /// 内容 sha256（落盘引用 / 去重 / 校验用；`None` = 未计算）。
    pub sha256: Option<String>,
    /// **来源工作区路径**（若有）：落盘走「引用 + sha256」形态；`None` ⇒ 只能内联
    /// base64（如 stdin 输入）。见 ADR-021 §7。
    pub path: Option<String>,
}

impl ImageBlock {
    /// 构造（**不**探测尺寸/哈希——探测属 MM-3 的 DEC 层，本层不做判定）。
    pub fn new(mime: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            mime: mime.into(),
            data,
            width: None,
            height: None,
            sha256: None,
            path: None,
        }
    }

    /// 记录来源工作区路径（链式；落盘走引用形态）。
    #[must_use]
    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// base64（标准字母表 + padding）——**零依赖自实现**（ADR-021 §依赖）。
    #[must_use]
    pub fn base64(&self) -> String {
        base64_encode(&self.data)
    }

    /// `data:<mime>;base64,<...>`（openai `image_url.url` 形态）。
    #[must_use]
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.base64())
    }
}

/// 消息内容块（#125 MM-1）：模型输入的**统一承载单元**，块序 = 模型看到的顺序。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentBlock {
    /// 文本块。
    Text { text: String },
    /// 图像块。
    Image(ImageBlock),
}

/// 对话消息（role 复用 session::model::Role——立案裁定 #9，K6 不重复定义）。
///
/// T12 扩展：`tool_call_id`（tool 结果关联）与 `tool_calls`（assistant 发起的调用）。
///
/// #125 MM-1 扩展：`content: String` → **`blocks: Vec<ContentBlock>`**（**保序**）。
/// 既有读点走 [`ChatMessage::text_ref`]（首块文本视图，零分配）⇒ 纯文本路径**逐字节不变**。
/// 本类型**不再 `derive(Serialize)`**：它是模型层类型，wire 形态由 `WireMessage*` 各自持有；
/// 去掉 derive 后任何对它的隐式序列化依赖都会**编译期 fail-loud**（ADR-021 §2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: Role,
    /// 内容块（**保序**：文本与图像的交错顺序即模型看到的顺序）。
    pub blocks: Vec<ContentBlock>,
    pub tool_call_id: Option<String>,
    pub tool_calls: Vec<ToolCallRequest>,
}

/// 一组消息里的图像**总数**（#131 T3.5：每请求张数上限的组装侧判定用）。
///
/// 放在这里而不是 agent 循环里：它是「消息 → 张数」的**纯函数**，可单测，
/// 且 #132（`@file`/stdin 接线）组装消息时是同一个口径。
#[must_use]
pub fn total_images(messages: &[ChatMessage]) -> usize {
    messages.iter().map(ChatMessage::image_count).sum()
}

impl ChatMessage {
    pub fn new(role: Role, content: impl Into<String>) -> ChatMessage {
        ChatMessage {
            role,
            blocks: vec![ContentBlock::Text {
                text: content.into(),
            }],
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }

    /// 工具结果消息（关联调用 id）。
    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> ChatMessage {
        ChatMessage::tool_result_with_blocks(tool_call_id, content, Vec::new())
    }

    /// 工具结果消息（**可携带内容块**；#131 `fs_read` 读图）。
    ///
    /// `text` 为纯文本投影（展示 + 兼容视图），`blocks` **追加在其后**——
    /// 这样 `read` 认出的图像才会真正进上下文（否则「认出却交不出去」）。
    pub fn tool_result_with_blocks(
        tool_call_id: impl Into<String>,
        text: impl Into<String>,
        blocks: Vec<ContentBlock>,
    ) -> ChatMessage {
        let mut all = vec![ContentBlock::Text { text: text.into() }];
        all.extend(blocks);
        ChatMessage {
            role: Role::Tool,
            blocks: all,
            tool_call_id: Some(tool_call_id.into()),
            tool_calls: Vec::new(),
        }
    }

    /// 带工具调用的 assistant 消息（多轮历史回放）。
    pub fn assistant_with_calls(
        content: impl Into<String>,
        tool_calls: Vec<ToolCallRequest>,
    ) -> ChatMessage {
        ChatMessage {
            role: Role::Assistant,
            blocks: vec![ContentBlock::Text {
                text: content.into(),
            }],
            tool_call_id: None,
            tool_calls,
        }
    }

    /// 由块构造（多模态；MM-3 的 DEC 产出 / MM-4 的 CLI 接线用）。
    pub fn from_blocks(role: Role, blocks: Vec<ContentBlock>) -> ChatMessage {
        ChatMessage {
            role,
            blocks,
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }

    /// 追加图像块（**保序**：追加在末尾）。
    #[must_use]
    pub fn with_image(mut self, image: ImageBlock) -> ChatMessage {
        self.blocks.push(ContentBlock::Image(image));
        self
    }

    /// 本消息的图像块数量（#131 T3.5；`total_images` 委托它 ⇒ 口径单一）。
    #[must_use]
    pub fn image_count(&self) -> usize {
        self.blocks
            .iter()
            .filter(|b| matches!(b, ContentBlock::Image(_)))
            .count()
    }

    /// 是否含图像块（编码层据此选 wire 形态）。
    #[must_use]
    pub fn has_images(&self) -> bool {
        self.blocks
            .iter()
            .any(|b| matches!(b, ContentBlock::Image(_)))
    }

    /// **首块文本视图**（零分配；无文本块 ⇒ `""`）——既有读点的兼容视图。
    ///
    /// 多文本块消息请用 [`ChatMessage::text`]。
    #[must_use]
    pub fn text_ref(&self) -> &str {
        self.text_parts().first().copied().unwrap_or("")
    }

    /// 全部文本块拼接（`\n` 分隔）——展示 / token 估算用。
    #[must_use]
    pub fn text(&self) -> String {
        self.text_cow().into_owned()
    }

    /// 文本视图（单文本块 ⇒ **借用零分配**，多块 ⇒ 拼接）——编码层用。
    #[must_use]
    pub fn text_cow(&self) -> std::borrow::Cow<'_, str> {
        let parts = self.text_parts();
        match parts.as_slice() {
            [] => std::borrow::Cow::Borrowed(""),
            [one] => std::borrow::Cow::Borrowed(one),
            many => std::borrow::Cow::Owned(many.join("\n")),
        }
    }

    /// 文本块切片（内部；图像块被跳过）。
    fn text_parts(&self) -> Vec<&str> {
        self.blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                ContentBlock::Image(_) => None,
            })
            .collect()
    }
}

/// 工具调用增量聚合器（T5 留白 → T12 裁定 #1）：按 index 归并碎片。
#[derive(Debug, Default)]
pub struct ToolCallAccumulator {
    slots: std::collections::BTreeMap<u32, PartialToolCall>,
}

#[derive(Debug, Default)]
struct PartialToolCall {
    id: String,
    name: String,
    args: String,
}

impl ToolCallAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入单个流事件（非 ToolCallDelta 忽略）。
    pub fn feed(&mut self, ev: &StreamEvent) {
        if let StreamEvent::ToolCallDelta {
            index,
            id,
            name,
            args_delta,
        } = ev
        {
            let slot = self.slots.entry(*index).or_default();
            if let Some(id) = id {
                slot.id = id.clone();
            }
            if let Some(name) = name {
                slot.name = name.clone();
            }
            slot.args.push_str(args_delta);
        }
    }

    /// 收尾：按 index 序输出完整调用（无名槽位丢弃——残缺调用不可执行）。
    pub fn finish(self) -> Vec<ToolCallRequest> {
        self.slots
            .into_iter()
            .filter(|(_, p)| !p.name.is_empty())
            .map(|(_, p)| ToolCallRequest {
                id: p.id,
                name: p.name,
                arguments: p.args,
            })
            .collect()
    }
}

/// 一次流式对话请求（M1a：文本 + 可选工具定义；图像/多模态 → M1b）。
#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub messages: Vec<ChatMessage>,
    /// 工具定义（plan.use_tools=false 时**不进 wire**——可用性不进缓存前缀的同源纪律）。
    pub tools: Vec<ToolDef>,
    /// 请求的最大输出 token。
    pub max_output_tokens: u64,
    /// #126 思考档位（`Off` = **不发任何思考字段**）。编码口径见
    /// [`crate::provider::thinking`]（openai 透传 / anthropic 预算表）。
    pub thinking: ThinkingLevel,
}

/// 流式事件（透传 delta；聚合属 T12）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    /// 正文增量。
    TextDelta(String),
    /// 推理增量（openai 的 `reasoning_content` / anthropic 的 `thinking_delta`）。
    ReasoningDelta(String),
    /// 工具调用增量（openai `tool_calls[i]` / anthropic `input_json_delta`）。
    ToolCallDelta {
        index: u32,
        id: Option<String>,
        name: Option<String>,
        args_delta: String,
    },
    /// 流结束（openai finish_reason / anthropic stop_reason）。
    Done { finish_reason: Option<String> },
    /// 流式真实用量（#108-T5 计费面收口：usage-only 块/message_start/message_delta 解析；
    /// 无 usage 块 ⇒ 不产生本事件——诚实零记录）。
    Usage(StreamUsage),
}

/// 流式真实用量（provider 计费口径；input=output 前置读入）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl StreamUsage {
    /// 合并（各分量取最大——anthropic 分块 input@start/output@delta ⇒ 并集；openai 单块自洽）。
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        Self {
            input_tokens: self.input_tokens.max(other.input_tokens),
            output_tokens: self.output_tokens.max(other.output_tokens),
        }
    }

    /// 总 tokens（计费面 used 口径）。
    #[must_use]
    pub fn total(self) -> u64 {
        self.input_tokens + self.output_tokens
    }
}

/// 传输抽象（测试用 mock 替换；生产为 HTTP）。
pub trait ChatTransport: Send + Sync {
    /// 发起流式请求并返回事件迭代器（懒拉取；每个事件单独判错）。
    fn stream(
        &self,
        sel: &SelectedModel,
        request: &ChatRequest,
        use_tools: bool,
    ) -> Result<ChatStream, ProviderError>;
}

#[cfg(test)]
fn to_wire_openai(m: &ChatMessage) -> WireMessage<'_> {
    WireMessage {
        role: wire_role(m.role),
        content: openai_content(m),
        tool_call_id: m.tool_call_id.as_deref(),
        tool_calls: if m.tool_calls.is_empty() {
            None
        } else {
            Some(
                m.tool_calls
                    .iter()
                    .map(|c| WireToolCall {
                        id: &c.id,
                        kind: "function",
                        function: WireToolCallFn {
                            name: &c.name,
                            arguments: &c.arguments,
                        },
                    })
                    .collect(),
            )
        },
    }
}

impl ChatStream {
    /// 测试支持：直接从 SSE 文本构造流（走真实解析路径）。
    ///
    /// 供本 crate 与组合层（runtime/cli）的 mock 测试使用——生产代码不应调用。
    pub fn from_sse_text(api: Api, body: &str) -> ChatStream {
        ChatStream {
            pending: std::collections::VecDeque::new(),
            inner: Box::new(BufReader::new(std::io::Cursor::new(body.to_string()))),
            api,
            finished: false,
        }
    }
}

/// 事件流（BufRead 行驱动）。
pub struct ChatStream {
    inner: Box<dyn BufRead + Send>,
    api: Api,
    /// openai：遇 `[DONE]` 即终止；anthropic：`message_stop` 即终止。
    finished: bool,
    /// 单载荷多事件缓冲（#92：tool_calls 与 finish_reason 同块时按序交付，不得丢弃）。
    pending: std::collections::VecDeque<StreamEvent>,
}

// 手实现：内部是泛型 Read 句柄，无需/不可 derive；测试的 expect_err 只需要 Debug 存在。
impl std::fmt::Debug for ChatStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatStream")
            .field("api", &self.api)
            .field("finished", &self.finished)
            .finish_non_exhaustive()
    }
}

/// 三级超时预算（#152 §6.2/§6.7；纯数据类型——接线由 T2 的 `with_budget` 完成）。
///
/// - 缺省 30s/60s/300s（§6.2 表格）；`T_total` 可被 `config.timeoutTotalSecs` 覆盖；
/// - 任一预算置 `Duration::ZERO`（0）= 该项**关闭**（不参与看门狗判定）；
/// - `T_idle` 的重置语义（**中性载荷不重置**）与三态分类见 `super::stream_contract`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeoutBudget {
    /// `T_first_byte`：请求发出 → 首个响应字节。
    pub first_byte: Duration,
    /// `T_idle`：上一次**有效载荷** → 下一次**有效载荷**（中性载荷不重置）。
    pub idle: Duration,
    /// `T_total`：单轮总预算（从请求发出计；不用 maxTokens 推导）。
    pub total: Duration,
}

impl TimeoutBudget {
    /// §6.2 缺省值：30s / 60s / 300s。
    pub const FIRST_BYTE: Duration = Duration::from_secs(30);
    /// §6.2 缺省值。
    pub const IDLE: Duration = Duration::from_secs(60);
    /// §6.2 缺省值（`config.timeoutTotalSecs` 可覆盖，0 = 关闭）。
    pub const TOTAL: Duration = Duration::from_secs(300);
}

impl Default for TimeoutBudget {
    fn default() -> Self {
        Self {
            first_byte: Self::FIRST_BYTE,
            idle: Self::IDLE,
            total: Self::TOTAL,
        }
    }
}

impl Iterator for ChatStream {
    type Item = Result<StreamEvent, ProviderError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        if let Some(ev) = self.pending.pop_front() {
            if matches!(ev, StreamEvent::Done { .. }) {
                self.finished = true;
            }
            return Some(Ok(ev));
        }
        loop {
            let mut line = String::new();
            match self.inner.read_line(&mut line) {
                Ok(0) => {
                    // EOF：openai 无 [DONE] 的结束也按 Done 收尾（llama.cpp 行为差异容忍）。
                    self.finished = true;
                    return Some(Ok(StreamEvent::Done {
                        finish_reason: None,
                    }));
                }
                Ok(_) => {}
                Err(e) => {
                    self.finished = true;
                    return Some(Err(ProviderError::Network {
                        url: "<流中>".into(),
                        detail: format!("读取流失败：{e}"),
                    }));
                }
            }
            let line = line.trim_end_matches(['\n', '\r']);
            let Some(payload) = line.strip_prefix("data:") else {
                continue; // 非数据行（event:/注释/空行）跳过——SSE 规范允许
            };
            let payload = payload.trim();
            if payload.is_empty() {
                continue;
            }
            match self.api {
                Api::OpenAiCompletions => {
                    if payload == "[DONE]" {
                        self.finished = true;
                        return Some(Ok(StreamEvent::Done {
                            finish_reason: None,
                        }));
                    }
                    // #92：解析出全部事件（同块多事件按序入队）；空载荷（role-only/usage-only）
                    // ⇒ continue 继续读流，**不得制造假 Done**（否则真 finish_reason 被吞、
                    // 工具调用收尾丢失）。[DONE]/EOF 仍是唯一收尾源。
                    match parse_openai_events(payload) {
                        Ok(evs) => {
                            self.pending.extend(evs);
                            if let Some(ev) = self.pending.pop_front() {
                                if matches!(ev, StreamEvent::Done { .. }) {
                                    self.finished = true;
                                }
                                return Some(Ok(ev));
                            }
                            continue;
                        }
                        Err(e) => {
                            self.finished = true; // 错误后终止（不继续拉流）
                            return Some(Err(e));
                        }
                    }
                }
                Api::AnthropicMessages => match parse_anthropic_payload(payload) {
                    Ok(evs) => {
                        self.pending.extend(evs);
                        if let Some(ev) = self.pending.pop_front() {
                            if matches!(ev, StreamEvent::Done { .. }) {
                                self.finished = true;
                            }
                            return Some(Ok(ev));
                        }
                        continue; // 无关事件类型（usage 提取后无余事件等）
                    }
                    Err(e) => {
                        self.finished = true;
                        return Some(Err(e));
                    }
                },
            }
        }
    }
}

/// openai-completions 实现。
pub struct OpenAiCompletions {
    agent: ureq::Agent,
}

impl OpenAiCompletions {
    /// 连接超时 10s（立案裁定 #5；总超时 M1a 不设——流式长对话由运行层管）。
    pub fn new() -> OpenAiCompletions {
        let config = ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .build();
        OpenAiCompletions {
            agent: config.new_agent(),
        }
    }
}

impl Default for OpenAiCompletions {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum WireRole {
    System,
    User,
    Assistant,
    /// openai wire 的 tool 角色（工具结果回传）；anthropic 侧不用此变体（见 anthropic_role）。
    Tool,
}

#[derive(Serialize)]
struct WireMessage<'a> {
    role: WireRole,
    /// #125 MM-1：纯文本 ⇒ 字符串（**既有字节不变**）；含图 ⇒ 部件数组。
    content: OpenAiContent<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<WireToolCall<'a>>>,
}

/// openai 消息内容：字符串（纯文本，**T5 既有形态**）或部件数组（多模态）。
#[derive(Serialize)]
#[serde(untagged)]
enum OpenAiContent<'a> {
    Text(std::borrow::Cow<'a, str>),
    Parts(Vec<OpenAiPart<'a>>),
}

/// openai 内容部件（`{"type":"text",…}` / `{"type":"image_url",…}`）。
#[derive(Serialize)]
#[serde(tag = "type")]
enum OpenAiPart<'a> {
    #[serde(rename = "text")]
    Text { text: std::borrow::Cow<'a, str> },
    #[serde(rename = "image_url")]
    ImageUrl { image_url: OpenAiImageUrl<'a> },
}

#[derive(Serialize)]
struct OpenAiImageUrl<'a> {
    url: std::borrow::Cow<'a, str>,
}

/// `ChatMessage` → openai 内容（**无图 ⇒ 字符串**，含图 ⇒ 部件数组且**保序**）。
fn openai_content(m: &ChatMessage) -> OpenAiContent<'_> {
    if !m.has_images() {
        return OpenAiContent::Text(m.text_cow());
    }
    let mut parts = Vec::new();
    for b in &m.blocks {
        match b {
            ContentBlock::Text { text } if text.is_empty() => {}
            ContentBlock::Text { text } => parts.push(OpenAiPart::Text {
                text: std::borrow::Cow::Borrowed(text.as_str()),
            }),
            ContentBlock::Image(img) => parts.push(OpenAiPart::ImageUrl {
                image_url: OpenAiImageUrl {
                    url: std::borrow::Cow::Owned(img.data_url()),
                },
            }),
        }
    }
    OpenAiContent::Parts(parts)
}

/// assistant 发起的工具调用（openai wire 正式形状，T12 裁定 #2）。
#[derive(Serialize)]
struct WireToolCall<'a> {
    id: &'a str,
    #[serde(rename = "type")]
    kind: &'static str,
    function: WireToolCallFn<'a>,
}

#[derive(Serialize)]
struct WireToolCallFn<'a> {
    name: &'a str,
    arguments: &'a str,
}

#[derive(Serialize)]
struct WireTool<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    function: WireToolFn<'a>,
}

#[derive(Serialize)]
struct WireToolFn<'a> {
    name: &'a str,
    description: &'a str,
    parameters: &'a serde_json::Value,
}

#[derive(Serialize)]
struct OpenAiBody<'a> {
    model: &'a str,
    messages: Vec<WireMessage<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<WireTool<'a>>>,
    /// #126：顶层 `reasoning_effort`（`Off` ⇒ **不发该键**）。
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'static str>,
    max_tokens: u64,
    stream: bool,
}

impl ChatTransport for OpenAiCompletions {
    fn stream(
        &self,
        sel: &SelectedModel,
        request: &ChatRequest,
        use_tools: bool,
    ) -> Result<ChatStream, ProviderError> {
        let url = format!("{}/v1/chat/completions", sel.base_url.trim_end_matches('/'));
        let body = OpenAiBody {
            model: &sel.model,
            messages: request
                .messages
                .iter()
                .map(|m| WireMessage {
                    role: wire_role(m.role),
                    content: openai_content(m),
                    tool_call_id: m.tool_call_id.as_deref(),
                    tool_calls: if m.tool_calls.is_empty() {
                        None
                    } else {
                        Some(
                            m.tool_calls
                                .iter()
                                .map(|c| WireToolCall {
                                    id: &c.id,
                                    kind: "function",
                                    function: WireToolCallFn {
                                        name: &c.name,
                                        arguments: &c.arguments,
                                    },
                                })
                                .collect(),
                        )
                    },
                })
                .collect(),
            tools: if use_tools && !request.tools.is_empty() {
                Some(
                    request
                        .tools
                        .iter()
                        .map(|t| WireTool {
                            kind: "function",
                            function: WireToolFn {
                                name: &t.name,
                                description: &t.description,
                                parameters: &t.parameters_schema,
                            },
                        })
                        .collect(),
                )
            } else {
                None
            },
            reasoning_effort: request
                .thinking
                .clamp_to_model(sel.caps.reasoning)
                .openai_effort(),
            max_tokens: request.max_output_tokens,
            stream: true,
        };
        let mut req = self.agent.post(&url);
        if let Some(key) = &sel.api_key {
            req = req.header("Authorization", &format!("Bearer {key}"));
        }
        send_and_stream(req, &body, Api::OpenAiCompletions, &url)
    }
}

/// anthropic-messages 实现。
pub struct AnthropicMessages {
    agent: ureq::Agent,
}

impl AnthropicMessages {
    pub fn new() -> AnthropicMessages {
        let config = ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .build();
        AnthropicMessages {
            agent: config.new_agent(),
        }
    }
}

impl Default for AnthropicMessages {
    fn default() -> Self {
        Self::new()
    }
}

/// anthropic 思考参数（#126）：`{"type":"enabled","budget_tokens":N}`。
#[derive(Serialize)]
struct AnthropicThinking {
    #[serde(rename = "type")]
    kind: &'static str,
    budget_tokens: u64,
}

#[derive(Serialize)]
struct AnthropicBody<'a> {
    model: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    /// #111-D2：Cow 消灭 Box::leak——单 system 借用零分配，多条合并走 Owned。
    system: Option<std::borrow::Cow<'a, str>>,
    messages: Vec<WireMessageA<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<WireToolA<'a>>>,
    /// #126：`thinking`（`Off` ⇒ **不发该键**；预算装不下 **fail-loud**）。
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<AnthropicThinking>,
    max_tokens: u64,
    stream: bool,
}

#[derive(Serialize)]
struct WireToolA<'a> {
    name: &'a str,
    description: &'a str,
    input_schema: &'a serde_json::Value,
}

/// anthropic 消息（role + 灵活内容：字符串或块数组）。
#[derive(Serialize)]
struct WireMessageA<'a> {
    role: WireRole,
    content: AnthropicContent<'a>,
}

/// anthropic 消息内容：纯文本（T5 既有形态）或块数组（工具轮，T12 裁定 #2）。
#[derive(Serialize)]
#[serde(untagged)]
enum AnthropicContent<'a> {
    Plain(std::borrow::Cow<'a, str>),
    Blocks(Vec<AnthropicBlock<'a>>),
}

/// anthropic 内容块（内部 tag = "type"）。
#[derive(Serialize)]
#[serde(tag = "type")]
enum AnthropicBlock<'a> {
    #[serde(rename = "text")]
    Text { text: &'a str },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: &'a str,
        name: &'a str,
        input: serde_json::Value,
    },
    #[serde(rename = "tool_result")]
    ToolResult {
        tool_use_id: &'a str,
        content: &'a str,
    },
    /// #125 MM-1：图像块（`{"type":"image","source":{"type":"base64",…}}`）。
    #[serde(rename = "image")]
    Image { source: AnthropicSource<'a> },
}

/// anthropic 图像源（base64 内联；MM-1 不做 url 源 / 文件源）。
#[derive(Serialize)]
#[serde(tag = "type")]
enum AnthropicSource<'a> {
    #[serde(rename = "base64")]
    Base64 {
        media_type: std::borrow::Cow<'a, str>,
        data: std::borrow::Cow<'a, str>,
    },
}

/// 按**原序**把内容块映射为 anthropic 块（跳过空文本块）。
///
/// #130 缺陷修复：此前实现把**所有文本块先发、图像块后发**（`text_parts()` 与
/// `images` 两个列表分开收集后再拼接）—— 形式上「有序」但**不是原序**，直接违反
/// ADR-021 §2 的保序不变量。后果真实可见：#132 的 `@file` 组装出
/// `[文本, 图像, 文本]`，在 anthropic provider 上图像会被挪到消息末尾
/// （模型看到的图文相对位置与调用方给出的不一致）。
fn anthropic_blocks_in_order<'a>(blocks: &'a [ContentBlock]) -> Vec<AnthropicBlock<'a>> {
    blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text { text } if !text.is_empty() => Some(AnthropicBlock::Text {
                text: text.as_str(),
            }),
            ContentBlock::Text { .. } => None,
            ContentBlock::Image(img) => Some(AnthropicBlock::Image {
                source: AnthropicSource::Base64 {
                    media_type: std::borrow::Cow::Borrowed(img.mime.as_str()),
                    data: std::borrow::Cow::Owned(img.base64()),
                },
            }),
        })
        .collect()
}

/// `ChatMessage` → anthropic 内容（无图且无工具 ⇒ 字符串；否则块数组，**保序**）。
fn anthropic_content(m: &ChatMessage) -> AnthropicContent<'_> {
    let has_image = m.has_images();
    if !m.tool_calls.is_empty() {
        // 工具调用：文本/图像**按原序**，`tool_use` 块随后（其位置由 anthropic 协议决定）。
        let mut blocks = anthropic_blocks_in_order(&m.blocks);
        for c in &m.tool_calls {
            let input: serde_json::Value = serde_json::from_str(&c.arguments)
                .unwrap_or(serde_json::Value::Object(Default::default()));
            blocks.push(AnthropicBlock::ToolUse {
                id: &c.id,
                name: &c.name,
                input,
            });
        }
        return AnthropicContent::Blocks(blocks);
    }
    if m.role == Role::Tool
        && let Some(id) = &m.tool_call_id
    {
        // 工具结果：`tool_result` 块**必须**承载文本投影（协议要求），故文本不由
        // 后续块重复表达；图像块按**原序**追加（不静默丢）。
        let mut blocks = vec![AnthropicBlock::ToolResult {
            tool_use_id: id,
            content: m.text_ref(),
        }];
        blocks.extend(
            anthropic_blocks_in_order(&m.blocks)
                .into_iter()
                .filter(|b| matches!(b, AnthropicBlock::Image { .. })),
        );
        return AnthropicContent::Blocks(blocks);
    }
    if !has_image {
        // 无图 ⇒ 纯字符串（**逐字节不变**，AC-4）。
        return AnthropicContent::Plain(m.text_cow());
    }
    AnthropicContent::Blocks(anthropic_blocks_in_order(&m.blocks))
}

impl ChatTransport for AnthropicMessages {
    fn stream(
        &self,
        sel: &SelectedModel,
        request: &ChatRequest,
        use_tools: bool,
    ) -> Result<ChatStream, ProviderError> {
        let url = format!("{}/v1/messages", sel.base_url.trim_end_matches('/'));
        // anthropic：system 角色必须走 system 参数，不走 messages。
        let (system, msgs): (Option<std::borrow::Cow<'_, str>>, Vec<&ChatMessage>) = {
            let mut system = None;
            let mut msgs = Vec::new();
            for m in &request.messages {
                if m.role == Role::System {
                    system = Some(match system {
                        // #111-D2：Cow 双态——首条借用零分配；后续 Owned 合并（原 Box::leak 每调用泄一段，已清）。
                        Some(prev) => std::borrow::Cow::Owned(format!("{prev}\n{}", m.text_cow())),
                        None => m.text_cow(),
                    });
                } else {
                    msgs.push(m);
                }
            }
            (system, msgs)
        };
        // #126：预算护栏在**发请求之前**判定（装不下 ⇒ Capability 失败，不发请求）。
        let thinking = match request
            .thinking
            .clamp_to_model(sel.caps.reasoning)
            .anthropic_budget_for(request.max_output_tokens)
        {
            Ok(v) => v.map(|budget| AnthropicThinking {
                kind: "enabled",
                budget_tokens: budget,
            }),
            Err(detail) => {
                return Err(ProviderError::Capability {
                    model: sel.model.clone(),
                    detail,
                });
            }
        };
        let body = AnthropicBody {
            model: &sel.model,
            system,
            messages: msgs
                .iter()
                .map(|m| WireMessageA {
                    role: anthropic_role(m.role),
                    content: anthropic_content(m),
                })
                .collect(),
            tools: if use_tools && !request.tools.is_empty() {
                Some(
                    request
                        .tools
                        .iter()
                        .map(|t| WireToolA {
                            name: &t.name,
                            description: &t.description,
                            input_schema: &t.parameters_schema,
                        })
                        .collect(),
                )
            } else {
                None
            },
            thinking,
            max_tokens: request.max_output_tokens,
            stream: true,
        };
        let mut req = self
            .agent
            .post(&url)
            .header("anthropic-version", "2023-06-01");
        if let Some(key) = &sel.api_key {
            req = req.header("x-api-key", key);
        }
        send_and_stream(req, &body, Api::AnthropicMessages, &url)
    }
}

fn wire_role(r: Role) -> WireRole {
    match r {
        Role::System => WireRole::System,
        Role::User => WireRole::User,
        Role::Assistant => WireRole::Assistant,
        Role::Tool => WireRole::Tool,
    }
}

/// anthropic wire：Tool 结果以 user 文本形态回传（立案裁定 #9 补充：结构化
/// tool_result 块属 T12/T6 的工具循环；M1a 简化为文本，已在 wire 处注明）。
fn anthropic_role(r: Role) -> WireRole {
    match r {
        Role::Tool => WireRole::User,
        other => wire_role(other),
    }
}

/// 发送并进入流（两种 api 共用：非 2xx ⇒ Api 错误；2xx ⇒ SSE 迭代器）。
fn send_and_stream<T: Serialize>(
    req: ureq::RequestBuilder<ureq::typestate::WithBody>,
    body: &T,
    api: Api,
    url: &str,
) -> Result<ChatStream, ProviderError> {
    let resp = req.send_json(body).map_err(|e| ProviderError::Network {
        url: url.to_string(),
        detail: e.to_string(),
    })?;
    if !resp.status().is_success() {
        let status = resp.status();
        // 体摘要：截前 300 字节（错误体可能含回显，M1a 照录但限长）。
        let mut excerpt = String::new();
        let _ = resp
            .into_body()
            .into_reader()
            .take(300)
            .read_to_string(&mut excerpt);
        return Err(ProviderError::Api {
            status: status.as_u16(),
            url: url.to_string(),
            body_excerpt: excerpt,
        });
    }
    Ok(ChatStream {
        inner: Box::new(BufReader::new(resp.into_body().into_reader())),
        api,
        finished: false,
        pending: std::collections::VecDeque::new(),
    })
}

/// openai SSE 载荷解析（#92：返回**全部**事件按序；无事件载荷（role-only/usage-only）⇒ 空 Vec，
/// 由 `[DONE]`/EOF 收尾——禁止制造假 Done 吞掉后续 finish_reason）。
fn parse_openai_events(payload: &str) -> Result<Vec<StreamEvent>, ProviderError> {
    let v: serde_json::Value = serde_json::from_str(payload).map_err(|e| ProviderError::Sse {
        detail: format!("坏 JSON（openai）：{e}"),
    })?;
    let mut out = Vec::new();
    // #108-T5：usage 提取（usage-only 块或 choices 内嵌；无 usage ⇒ 无事件——诚实零记录）。
    if let Some(u) = v.get("usage") {
        let input = u.get("prompt_tokens").and_then(|t| t.as_u64());
        let output = u.get("completion_tokens").and_then(|t| t.as_u64());
        if let (Some(i), Some(o)) = (input, output) {
            out.push(StreamEvent::Usage(StreamUsage {
                input_tokens: i,
                output_tokens: o,
            }));
        }
    }
    let Some(choices) = v.get("choices").and_then(|c| c.as_array()) else {
        return Ok(out); // usage-only 块：usage 已提取，无 choices 事件；[DONE]/EOF 收尾
    };
    for c in choices {
        let delta = c.get("delta");
        if let Some(d) = delta {
            if let Some(t) = d.get("content").and_then(|t| t.as_str())
                && !t.is_empty()
            {
                out.push(StreamEvent::TextDelta(t.to_string()));
            }
            if let Some(t) = d.get("reasoning_content").and_then(|t| t.as_str())
                && !t.is_empty()
            {
                out.push(StreamEvent::ReasoningDelta(t.to_string()));
            }
            if let Some(tcs) = d.get("tool_calls").and_then(|t| t.as_array()) {
                for tc in tcs {
                    let fn_obj = tc.get("function");
                    out.push(StreamEvent::ToolCallDelta {
                        index: tc.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as u32,
                        id: tc.get("id").and_then(|i| i.as_str()).map(str::to_string),
                        name: fn_obj
                            .and_then(|f| f.get("name"))
                            .and_then(|n| n.as_str())
                            .map(str::to_string),
                        args_delta: fn_obj
                            .and_then(|f| f.get("arguments"))
                            .and_then(|a| a.as_str())
                            .unwrap_or("")
                            .to_string(),
                    });
                }
            }
        }
        // **空串不是终止信号**：deepseek-v4.1 每块都带 `"finish_reason":""`。
        // 曾据此在首块（content 为空）就产出 Done ⇒ ChatStream 立即收尾 ⇒ 文本全丢 + 谎报 Succeeded。
        if let Some(fr) = c
            .get("finish_reason")
            .and_then(|f| f.as_str())
            .filter(|s| !s.is_empty())
        {
            out.push(StreamEvent::Done {
                finish_reason: Some(fr.to_string()),
            });
        }
    }
    // #92：全部事件按序交付（同块 tool_calls + finish_reason ⇒ 两事件，Done 在后）。
    Ok(out)
}

/// anthropic SSE 载荷解析（`type` 分发；无关类型 ⇒ 空 Vec）。
fn parse_anthropic_payload(payload: &str) -> Result<Vec<StreamEvent>, ProviderError> {
    let v: serde_json::Value = serde_json::from_str(payload).map_err(|e| ProviderError::Sse {
        detail: format!("坏 JSON（anthropic）：{e}"),
    })?;
    match v.get("type").and_then(|t| t.as_str()) {
        Some("content_block_delta") => {
            let d = v.get("delta");
            match d.and_then(|d| d.get("type")).and_then(|t| t.as_str()) {
                Some("text_delta") => {
                    let t = d
                        .and_then(|d| d.get("text"))
                        .and_then(|t| t.as_str())
                        .unwrap_or("");
                    Ok(vec![StreamEvent::TextDelta(t.to_string())])
                }
                Some("thinking_delta") => {
                    let t = d
                        .and_then(|d| d.get("thinking"))
                        .and_then(|t| t.as_str())
                        .unwrap_or("");
                    Ok(vec![StreamEvent::ReasoningDelta(t.to_string())])
                }
                Some("input_json_delta") => {
                    let idx = v.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as u32;
                    Ok(vec![StreamEvent::ToolCallDelta {
                        index: idx,
                        id: None,
                        name: None,
                        args_delta: d
                            .and_then(|d| d.get("partial_json"))
                            .and_then(|t| t.as_str())
                            .unwrap_or("")
                            .to_string(),
                    }])
                }
                _ => Ok(Vec::new()),
            }
        }
        Some("message_start") => {
            // #108-T5：input_tokens 在流首声明；无 usage 字段 ⇒ 无事件（诚实零记录）。
            let input = v
                .get("message")
                .and_then(|m| m.get("usage"))
                .and_then(|u| u.get("input_tokens"))
                .and_then(|t| t.as_u64());
            match input {
                Some(i) => Ok(vec![StreamEvent::Usage(StreamUsage {
                    input_tokens: i,
                    output_tokens: 0,
                })]),
                None => Ok(Vec::new()),
            }
        }
        Some("message_delta") => {
            // #108-T5：output_tokens 随 message_delta 累计——Usage 先于 Done（事件序）。
            let mut out = Vec::new();
            if let Some(o) = v
                .get("usage")
                .and_then(|u| u.get("output_tokens"))
                .and_then(|t| t.as_u64())
            {
                out.push(StreamEvent::Usage(StreamUsage {
                    input_tokens: 0,
                    output_tokens: o,
                }));
            }
            let fr = v
                .get("delta")
                .and_then(|d| d.get("stop_reason"))
                .and_then(|s| s.as_str())
                .map(str::to_string);
            out.push(StreamEvent::Done { finish_reason: fr });
            Ok(out)
        }
        Some("message_stop") => Ok(vec![StreamEvent::Done {
            finish_reason: None,
        }] as Vec<StreamEvent>),
        // ping / content_block_start / content_block_stop / error 等：M1a 透传层忽略
        _ => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    /// #108-T8 波16c：多条 system ⇒ 合并为单 system（Box::leak 拼接臂·Mock 500 收流失败不影响构建期覆盖）。
    #[test]
    fn t8_anthropic_system_merge() {
        static BODY: &str = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n";
        let mock = Mock::start(BODY);
        let transport = AnthropicMessages::new();
        let mut r = req();
        r.messages
            .insert(0, ChatMessage::new(Role::System, "sys-a"));
        r.messages
            .insert(1, ChatMessage::new(Role::System, "sys-b"));
        let s = sel(Api::AnthropicMessages, mock.port, Some("sk-test"));
        // 请求体构建（system 合并）先于 HTTP——500 ⇒ Err 亦可覆盖构建臂。
        assert!(transport.stream(&s, &r, false).is_err(), "500 应 Err");
        // S7-F5 断言实义化：合并体真实上发（system 参数含转义换行的两段拼接）。
        let bytes = mock.requests();
        let raw = String::from_utf8_lossy(&bytes);
        assert!(
            raw.contains("sys-a\\nsys-b"),
            "system 合并体应上发：{}",
            &raw[..raw.len().min(400)]
        );
    }

    /// #108-T8 波16：ToolCallAccumulator 跨帧 args 累积（id/name 置位 + delta 拼接）。
    #[test]
    fn t8_toolcall_args_accumulate() {
        let mut acc = ToolCallAccumulator::default();
        acc.feed(&StreamEvent::ToolCallDelta {
            index: 0,
            id: Some("t1".into()),
            name: Some("fs_write".into()),
            args_delta: r#"{"path":"x","#.into(),
        });
        acc.feed(&StreamEvent::ToolCallDelta {
            index: 0,
            id: None,
            name: None,
            args_delta: r#""content":"y"}"#.into(),
        });
        let calls = acc.finish();
        assert_eq!(calls.len(), 1, "同 index 应合并");
        assert_eq!(calls[0].id, "t1");
        assert_eq!(calls[0].name, "fs_write");
        assert_eq!(calls[0].arguments, r#"{"path":"x","content":"y"}"#);
    }

    /// #108-T8 波16：SSE 读取器空行 ⇒ continue（防御臂·mock 实流）。
    #[test]
    fn t8_openai_empty_data_line_skipped() {
        static BODY: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"空行后\"}}]}\n\n\
data: [DONE]\n\n";
        let mock = Mock::start(BODY);
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, Some("sk-test"));
        let stream = transport.stream(&s, &req(), false).expect("应建立流");
        let mut got = false;
        for ev in stream {
            match ev {
                Ok(StreamEvent::TextDelta(t)) if t.contains("空行后") => got = true,
                Ok(StreamEvent::Done { .. }) => break,
                Ok(_) => {}
                Err(e) => panic!("空行不应报错：{e}"),
            }
        }
        assert!(got, "空行后的 data 行应照常解析");
    }

    /// #108-T8 波13：anthropic Role::Tool 归一 + OpenAI finish/未知事件臂。
    #[test]
    fn t8_anthropic_role_and_openai_arms() {
        assert!(
            matches!(anthropic_role(Role::Tool), WireRole::User),
            "Tool 必须 映射 User"
        );
        let evs = parse_openai_events(r#"{"choices":[{"finish_reason":"stop"}]}"#).expect("应成");
        assert!(
            matches!(&evs[0], StreamEvent::Done { finish_reason: Some(fr) } if fr == "stop"),
            "{evs:?}"
        );
        let evs = parse_openai_events(r#"{"type":"weird_unknown"}"#).expect("应成");
        assert!(evs.is_empty(), "未知事件空透传：{evs:?}");
    }

    /// #108-T8 波9：anthropic message_stop ⇒ Done{None}；ping/content_block_* ⇒ 空（透传层忽略）。
    #[test]
    fn t8_anthropic_stop_and_passthrough_arms() {
        let evs = parse_anthropic_payload(r#"{"type":"message_stop"}"#).expect("应成");
        assert_eq!(evs.len(), 1, "恰一 Done");
        assert!(
            matches!(
                &evs[0],
                StreamEvent::Done {
                    finish_reason: None
                }
            ),
            "{:?}",
            evs[0]
        );
        for kind in ["ping", "content_block_start", "content_block_stop"] {
            let payload = format!(r#"{{"type":"{kind}"}}"#);
            let evs = parse_anthropic_payload(&payload).expect("应成");
            assert!(evs.is_empty(), "{kind} 忽略：{evs:?}");
        }
        // 坏 JSON ⇒ Sse 错误（fail-closed 不静默）。
        let e = parse_anthropic_payload("not-json{").expect_err("坏 JSON 必拒");
        assert!(format!("{e:?}").contains("坏 JSON（anthropic）"), "{e:?}");
    }

    /// #108-T5 TC-D3-7：openai usage-only 块 ⇒ Usage 事件（诚实提取·不造 Done）。
    #[test]
    fn t5_openai_usage_only_chunk() {
        let evs = parse_openai_events(
            "{\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7,\"total_tokens\":18}}",
        )
        .expect("应成");
        assert_eq!(evs.len(), 1);
        let Some(StreamEvent::Usage(u)) = evs.first() else {
            panic!("应 Usage");
        };
        assert_eq!(u.input_tokens, 11);
        assert_eq!(u.output_tokens, 7);
        assert_eq!(u.total(), 18);
    }

    /// #108-T5 TC-D3-7：choices+usage 同块 ⇒ Usage 先于 choice 事件（事件序）。
    #[test]
    fn t5_openai_usage_before_choices() {
        let evs = parse_openai_events(
            "{\"choices\":[{\"delta\":{\"content\":\"好\"},\"finish_reason\":null}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":5}}",
        )
        .expect("应成");
        assert_eq!(evs.len(), 2);
        assert!(matches!(evs[0], StreamEvent::Usage(_)), "{:?}", evs[0]);
        assert!(matches!(evs[1], StreamEvent::TextDelta(_)), "{:?}", evs[1]);
    }

    /// #108-T5 TC-D3-7：anthropic message_start(input)/message_delta(output) ⇒ Usage 对；
    /// message_delta 保留 Done（stop_reason 不丢）。
    #[test]
    fn t5_anthropic_usage_events() {
        let evs = parse_anthropic_payload(
            "{\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":21,\"output_tokens\":0}}}",
        )
        .expect("应成");
        assert_eq!(evs.len(), 1);
        let Some(StreamEvent::Usage(u)) = evs.first() else {
            panic!("应 Usage");
        };
        assert_eq!(u.input_tokens, 21);
        let evs = parse_anthropic_payload(
            "{\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":13}}",
        )
        .expect("应成");
        assert_eq!(evs.len(), 2);
        assert!(matches!(evs[0], StreamEvent::Usage(_)));
        assert!(matches!(evs[1], StreamEvent::Done { .. }));
        // merge 语义：start+delta ⇒ 并集。
        let merged = StreamUsage {
            input_tokens: 21,
            output_tokens: 0,
        }
        .merge(StreamUsage {
            input_tokens: 0,
            output_tokens: 13,
        });
        assert_eq!(merged.total(), 34);
    }

    /// #108-T5 TC-D3-7：无 usage 块 ⇒ 零 Usage 事件（诚实零记录）。
    #[test]
    fn t5_no_usage_honest_zero() {
        let evs = parse_openai_events(
            "{\"choices\":[{\"delta\":{\"content\":\"x\"},\"finish_reason\":null}]}",
        )
        .expect("应成");
        assert!(evs.iter().all(|e| !matches!(e, StreamEvent::Usage(_))));
    }

    /// openai wire：assistant.tool_calls / tool.tool_call_id 正式形状（T12 裁定 #2）。
    #[test]
    fn openai_wire_carries_tool_protocol() {
        let assistant = ChatMessage::assistant_with_calls(
            "我用工具",
            vec![ToolCallRequest {
                id: "t1".into(),
                name: "fs_read".into(),
                arguments: "{\"path\":\"a\"}".into(),
            }],
        );
        let tool = ChatMessage::tool_result("t1", "文件内容");
        let plain = ChatMessage::new(Role::User, "普通");
        let body = OpenAiBody {
            model: "m",
            messages: vec![
                to_wire_openai(&assistant),
                to_wire_openai(&tool),
                to_wire_openai(&plain),
            ],
            tools: None,
            reasoning_effort: None,
            max_tokens: 8,
            stream: true,
        };
        let v = serde_json::to_value(&body).expect("序列化");
        let msgs = v["messages"].as_array().expect("数组");
        assert_eq!(msgs[0]["tool_calls"][0]["id"], "t1");
        assert_eq!(msgs[0]["tool_calls"][0]["type"], "function");
        assert_eq!(msgs[0]["tool_calls"][0]["function"]["name"], "fs_read");
        assert_eq!(
            msgs[0]["tool_calls"][0]["function"]["arguments"],
            "{\"path\":\"a\"}"
        );
        assert!(msgs[0].get("tool_call_id").is_none());
        assert_eq!(msgs[1]["role"], "tool");
        assert_eq!(msgs[1]["tool_call_id"], "t1");
        assert!(msgs[1].get("tool_calls").is_none());
        assert!(msgs[2].get("tool_call_id").is_none());
        assert!(msgs[2].get("tool_calls").is_none());
    }

    /// anthropic wire：纯文本=字符串；工具轮=块数组（tool_use/tool_result）（裁定 #2）。
    #[test]
    fn anthropic_wire_blocks_vs_plain() {
        let plain = ChatMessage::new(Role::User, "你好");
        assert!(matches!(
            anthropic_content(&plain),
            AnthropicContent::Plain(std::borrow::Cow::Borrowed("你好"))
        ));
        let caller = ChatMessage::assistant_with_calls(
            "调用",
            vec![ToolCallRequest {
                id: "u1".into(),
                name: "bash".into(),
                arguments: "{\"command\":\"echo hi\"}".into(),
            }],
        );
        match anthropic_content(&caller) {
            AnthropicContent::Blocks(blocks) => {
                let v = serde_json::to_value(&blocks).expect("块序列化");
                assert_eq!(v[0]["type"], "text");
                assert_eq!(v[0]["text"], "调用");
                assert_eq!(v[1]["type"], "tool_use");
                assert_eq!(v[1]["id"], "u1");
                assert_eq!(v[1]["input"]["command"], "echo hi");
            }
            _ => panic!("工具轮应为 Blocks"),
        }
        let result = ChatMessage::tool_result("u1", "hi");
        match anthropic_content(&result) {
            AnthropicContent::Blocks(blocks) => {
                let v = serde_json::to_value(&blocks).expect("块序列化");
                assert_eq!(v[0]["type"], "tool_result");
                assert_eq!(v[0]["tool_use_id"], "u1");
                assert_eq!(v[0]["content"], "hi");
            }
            _ => panic!("工具结果应为 Blocks"),
        }
    }

    /// 聚合器负例：无名槽位丢弃（残缺调用不可执行）。
    #[test]
    fn accumulator_drops_nameless_slots() {
        let mut acc = ToolCallAccumulator::new();
        acc.feed(&StreamEvent::ToolCallDelta {
            index: 0,
            id: Some("x".into()),
            name: None,
            args_delta: "{}".into(),
        });
        assert!(acc.finish().is_empty());
    }

    use super::*;
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;

    // —— mock HTTP server：accept 一连、收请求、回 canned SSE ——

    struct Mock {
        pub port: u16,
        handle: Option<thread::JoinHandle<Vec<u8>>>,
    }

    impl Mock {
        /// 启动 mock：`response` 原样回写；捕获到的请求字节由 `requests()` 取。
        fn start(response: &'static str) -> Mock {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let port = listener.local_addr().expect("addr").port();
            let handle = thread::spawn(move || {
                let (mut sock, _) = listener.accept().expect("accept");
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                // 读到请求头结束（\r\n\r\n），再按 content-length 读满 body——wire 断言要看 body。
                let mut header_end = 0usize; // 头结束位置（\r\n\r\n 之后）
                let mut body_len = 0usize;
                loop {
                    let n = std::io::Read::read(&mut sock, &mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end == 0
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = pos + 4;
                        let head = String::from_utf8_lossy(&buf[..pos]);
                        body_len = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                    }
                    if header_end > 0 && buf.len() - header_end >= body_len {
                        break; // body 已读满
                    }
                }
                let _ = sock.write_all(response.as_bytes());
                let _ = sock.flush();
                buf
            });
            Mock {
                port,
                handle: Some(handle),
            }
        }

        fn requests(mut self) -> Vec<u8> {
            self.handle.take().expect("handle").join().expect("join")
        }
    }

    fn sel(api: Api, port: u16, key: Option<&str>) -> SelectedModel {
        SelectedModel {
            provider: "mock".into(),
            model: "test-model".into(),
            api,
            base_url: format!("http://127.0.0.1:{port}"),
            api_key: key.map(str::to_string),
            caps: super::super::config::ModelDef {
                name: None,
                reasoning: true,
                context_window: 1_000_000,
                max_tokens: 1_000_000,
                supports_tools: true,
                image_auto_resize: None,
                rank: None,
            },
        }
    }

    fn req() -> ChatRequest {
        ChatRequest {
            messages: vec![ChatMessage::new(Role::User, "你好")],
            tools: vec![ToolDef {
                name: "fs_read".into(),
                description: "读文件".into(),
                parameters_schema: serde_json::json!({"type": "object"}),
            }],
            max_output_tokens: 1024,
            thinking: ThinkingLevel::Off,
        }
    }

    const OPENAI_SSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"你\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"思考中\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"fs_read\",\"arguments\":\"{\\\"pa\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"th\\\":\\\"x\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";

    /// openai-completions 全链路（mock）：文本/推理/工具增量/finish/[DONE] 全部落位；
    /// Bearer 头与 wire 字段断言。
    /// T7 补盖：assistant 历史消息携带 tool_calls ⇒ wire 映射（419-429 面）+ ChatStream Debug。
    #[test]
    fn openai_wire_history_tool_calls_and_stream_debug() {
        let mock = Mock::start(OPENAI_SSE);
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, Some("sk-test"));
        let mut r = req();
        r.messages.push(ChatMessage {
            role: Role::Assistant,
            blocks: vec![ContentBlock::Text {
                text: String::new(),
            }],
            tool_call_id: None,
            tool_calls: vec![ToolCallRequest {
                id: "call_9".into(),
                name: "fs_read".into(),
                arguments: "{\"path\":\"y\"}".into(),
            }],
        });
        let stream = transport.stream(&s, &r, true).expect("应建立流");
        // Debug 契约（手实现不 derive——至少形状与字段名可见）。
        let dbg = format!("{stream:?}");
        assert!(
            dbg.contains("ChatStream") && dbg.contains("finished"),
            "{dbg}"
        );
        for ev in stream {
            let _ = ev.expect("事件应成功"); // 消费完即可——wire 才是本测断言点
        }
        drop(s);
        let bytes = mock.requests();
        let flat: String = String::from_utf8_lossy(&bytes)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        assert!(
            flat.contains("tool_calls") && flat.contains("call_9"),
            "{flat}"
        );
        assert!(flat.contains("fs_read"), "{flat}");
    }

    /// T7 补盖：流中**过早 EOF**（Content-Length 虚高）⇒ Network 错误（非静默截断）。
    #[test]
    fn stream_premature_eof_maps_to_network_error() {
        static TRUNCATED: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 5000\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"部分\"}}]}\n\n";
        let mock = Mock::start(TRUNCATED);
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, Some("sk-test"));
        let stream = transport.stream(&s, &req(), false).expect("应建立流");
        let mut saw_network_err = false;
        for ev in stream {
            if let Err(e) = ev {
                let msg = e.to_string();
                assert!(msg.contains("流"), "错误消息应指向流中读取：{msg}");
                saw_network_err = true;
                break;
            }
        }
        assert!(saw_network_err, "过早 EOF 必须产生 Network 错误");
    }

    /// T7 补盖：坏 JSON 载荷 ⇒ 流终止并报协议错（#92 收尾纪律：错误后不再拉流）。
    #[test]
    fn malformed_sse_payload_terminates_stream() {
        static BROKEN: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {not-json}\n\n\
data: [DONE]\n\n";
        let mock = Mock::start(BROKEN);
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, Some("sk-test"));
        let stream = transport.stream(&s, &req(), false).expect("应建立流");
        let mut n_err = 0;
        let mut n_after_err = 0;
        for ev in stream {
            match ev {
                Err(_) => n_err += 1,
                Ok(_) if n_err > 0 => n_after_err += 1, // 错误后不得再有事件
                Ok(_) => {}
            }
        }
        assert_eq!(n_err, 1, "恰好一次协议错：{n_err}");
        assert_eq!(n_after_err, 0, "错误后流必须终止");
    }

    #[test]
    fn openai_stream_end_to_end_with_mock() {
        let mock = Mock::start(OPENAI_SSE);
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, Some("sk-test"));
        let stream = transport.stream(&s, &req(), true).expect("应建立流");
        let mut text = String::new();
        let mut reasoning = String::new();
        let mut args = String::new();
        let mut done = None;
        let mut tool_name = None;
        let mut tool_id = None;
        for ev in stream {
            match ev.expect("事件应成功") {
                StreamEvent::Usage(_) => panic!("此测无 usage 块——不应出现 Usage 事件"),
                StreamEvent::TextDelta(t) => text.push_str(&t),
                StreamEvent::ReasoningDelta(t) => reasoning.push_str(&t),
                StreamEvent::ToolCallDelta {
                    id,
                    name,
                    args_delta,
                    ..
                } => {
                    if let Some(i) = id {
                        tool_id = Some(i);
                    }
                    if let Some(n) = name {
                        tool_name = Some(n);
                    }
                    args.push_str(&args_delta);
                }
                StreamEvent::Done { finish_reason } => done = finish_reason.or(done),
            }
        }
        assert_eq!(text, "你好");
        assert_eq!(reasoning, "思考中");
        assert_eq!(tool_id.as_deref(), Some("call_1"));
        assert_eq!(tool_name.as_deref(), Some("fs_read"));
        assert_eq!(args, "{\"path\":\"x\"}", "参数增量必须聚合出合法 JSON 形状");
        assert_eq!(done.as_deref(), Some("tool_calls"));
        drop(s);
        let bytes = mock.requests();
        let req_str = String::from_utf8_lossy(&bytes);
        // ureq send_json 落线为 pretty JSON ⇒ 断言前压平空白。
        let flat: String = req_str.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(req_str.contains("POST /v1/chat/completions"), "{req_str}");
        assert!(
            req_str.contains("authorization: Bearer sk-test"),
            "ureq 落线小写：{req_str}"
        );
        assert!(flat.contains("\"stream\":true"), "{req_str}");
        assert!(
            flat.contains("\"tools\""),
            "use_tools=true ⇒ 工具进 wire：{req_str}"
        );
    }

    /// #92 回归（真实网关 jingyuan/glm-5.3 字节形状）：
    /// role-only 块不得提前收尾；同块 tool_calls+finish_reason 两事件按序；usage-only 跳过。
    #[test]
    fn openai_stream_role_only_chunk_must_not_terminate_early() {
        const SSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"修\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"fs_edit\",\"arguments\":\"{}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
data: {\"usage\":{\"total_tokens\":9}}\n\n\
data: [DONE]\n\n";
        let mock = Mock::start(SSE);
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, Some("sk-test"));
        let stream = transport.stream(&s, &req(), true).expect("应建立流");
        let mut order: Vec<String> = Vec::new();
        let mut done_reason = None;
        for ev in stream {
            match ev.expect("事件应成功") {
                StreamEvent::Usage(_) => panic!("此测无 usage 块——不应出现 Usage 事件"),
                StreamEvent::TextDelta(t) => order.push(format!("text:{t}")),
                StreamEvent::ToolCallDelta { id, name, .. } => {
                    order.push(format!(
                        "tool:{}:{}",
                        id.as_deref().unwrap_or(""),
                        name.as_deref().unwrap_or("")
                    ));
                }
                StreamEvent::Done { finish_reason } => {
                    done_reason = finish_reason;
                    order.push("done".into());
                }
                StreamEvent::ReasoningDelta(_) => order.push("reasoning".into()),
            }
        }
        // 事件序：text → tool_call → done（role-only 与 usage-only 块不产生事件、不收尾）；
        // Done 必须携带真实 finish_reason="tool_calls"（而非 None）。
        assert_eq!(
            order,
            vec![
                "text:修".to_string(),
                "tool:c1:fs_edit".to_string(),
                "done".to_string()
            ],
            "事件序与不提前收尾：{order:?}"
        );
        assert_eq!(done_reason.as_deref(), Some("tool_calls"));
        drop(s);
        // 用例预期两次上游往返：工具执行后回环——mock 只收到首请求即足够（流层断言为主）。
        assert!(!mock.requests().is_empty(), "应至少收到首请求");
    }

    /// 回归（真实网关 jingyuan/deepseek-v4.1 字节形状）：
    /// **空串 `finish_reason` 不是终止信号**——曾把首块（content 为空）当 Done 掐断流，
    /// 导致文本全丢、`final_text` 空、却判 `Succeeded`（静默失败）。
    #[test]
    fn openai_stream_empty_finish_reason_must_not_terminate_early() {
        const SSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[]},\"finish_reason\":\"\"}]}\n\n\
data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"收到\"},\"finish_reason\":\"\"}]}\n\n\
data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"\"},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let mock = Mock::start(SSE);
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, Some("sk-test"));
        let stream = transport.stream(&s, &req(), true).expect("应建立流");
        let mut text = String::new();
        let mut done_count = 0usize;
        let mut done_reason = None;
        for ev in stream {
            match ev.expect("事件应成功") {
                StreamEvent::TextDelta(t) => text.push_str(&t),
                StreamEvent::Done { finish_reason } => {
                    done_count += 1;
                    done_reason = finish_reason.or(done_reason);
                }
                _ => {}
            }
        }
        assert_eq!(
            text, "收到",
            "空串 finish_reason 不得掐断流（文本必须到齐）"
        );
        assert_eq!(done_count, 1, "全程只应有一个 Done（空串不产 Done）");
        assert_eq!(done_reason.as_deref(), Some("stop"));
        drop(s);
    }

    const ANTHROPIC_SSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
event: message_start\ndata: {\"type\":\"message_start\"}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"想\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"a\\\":1}\"}}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    /// anthropic-messages 全链路（mock）：text/thinking/input_json/stop_reason；
    /// x-api-key 头、anthropic-version 头、system 参数化断言。
    #[test]
    fn anthropic_stream_end_to_end_with_mock() {
        let mock = Mock::start(ANTHROPIC_SSE);
        let transport = AnthropicMessages::new();
        let s = sel(Api::AnthropicMessages, mock.port, Some("ak-test"));
        let mut r = req();
        r.messages
            .insert(0, ChatMessage::new(Role::System, "你是测试"));
        let stream = transport.stream(&s, &r, true).expect("应建立流");
        let mut text = String::new();
        let mut thinking = String::new();
        let mut args = String::new();
        let mut done = None;
        for ev in stream {
            match ev.expect("事件应成功") {
                StreamEvent::Usage(_) => panic!("此测无 usage 块——不应出现 Usage 事件"),
                StreamEvent::TextDelta(t) => text.push_str(&t),
                StreamEvent::ReasoningDelta(t) => thinking.push_str(&t),
                StreamEvent::ToolCallDelta { args_delta, .. } => args.push_str(&args_delta),
                StreamEvent::Done { finish_reason } => done = finish_reason.or(done),
            }
        }
        assert_eq!(text, "Hello");
        assert_eq!(thinking, "想");
        assert_eq!(args, "{\"a\":1}");
        assert_eq!(done.as_deref(), Some("tool_use"));
        drop(s);
        let bytes = mock.requests();
        let req_str = String::from_utf8_lossy(&bytes);
        let flat: String = req_str.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(req_str.contains("POST /v1/messages"), "{req_str}");
        assert!(req_str.contains("x-api-key: ak-test"), "{req_str}");
        assert!(
            req_str.contains("anthropic-version: 2023-06-01"),
            "{req_str}"
        );
        // system 角色参数化（anthropic 不走 messages 数组）。
        assert!(flat.contains("\"system\":\"你是测试\""), "{req_str}");
        let body_start = flat.find("{").expect("json body");
        let body = &flat[body_start..];
        assert!(
            !body.contains("\"role\":\"system\""),
            "system 不得出现在 messages：{body}"
        );
    }

    /// use_tools=false ⇒ 工具不进 wire（与「可用性不进缓存前缀」同源纪律）。
    #[test]
    fn tools_omitted_from_wire_when_plan_disables() {
        let mock = Mock::start("HTTP/1.1 200 OK\r\n\r\ndata: [DONE]\n\n");
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, None);
        let stream = transport.stream(&s, &req(), false).expect("流");
        for ev in stream {
            ev.expect("事件");
        }
        drop(s);
        let bytes = mock.requests();
        let req_str = String::from_utf8_lossy(&bytes);
        assert!(
            !req_str.contains("\"tools\""),
            "use_tools=false ⇒ 无工具段：{req_str}"
        );
        assert!(
            !req_str.contains("Authorization"),
            "无 key ⇒ 无鉴权头：{req_str}"
        );
    }

    /// 非 2xx ⇒ Api 错误，含状态码与体摘要（≤300 字节）。
    #[test]
    fn non_2xx_maps_to_api_error_with_excerpt() {
        let body = "x".repeat(1000);
        let resp =
            format!("HTTP/1.1 503 Service Unavailable\r\nContent-Type: text/plain\r\n\r\n{body}");
        let mock = Mock::start(Box::leak(resp.into_boxed_str()));
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, None);
        let err = transport
            .stream(&s, &req(), true)
            .expect_err("503 必须报错");
        match err {
            ProviderError::Api {
                status,
                body_excerpt,
                ..
            } => {
                assert_eq!(status, 503);
                assert_eq!(body_excerpt.len(), 300, "摘要限长 300");
            }
            other => panic!("期望 Api，得到 {other:?}"),
        }
        drop(s);
        let _ = mock.requests();
    }

    /// 连接失败（端口未监听）⇒ Network 错误且文案给排查方向。
    #[test]
    fn connection_failure_maps_to_network_error() {
        // 65534 端口几乎必然未监听；若偶发被占，错误仍会是 Network/Api 之一——断言宽松。
        let s = sel(Api::OpenAiCompletions, 65534, None);
        let transport = OpenAiCompletions::new();
        let err = transport.stream(&s, &req(), true).expect_err("必须报错");
        assert!(matches!(err, ProviderError::Network { .. }), "{err:?}");
        assert!(err.to_string().contains("确认 server 已启动"), "{err}");
    }

    /// SSE 坏 JSON ⇒ Sse 错误；EOF 无 [DONE] ⇒ 以 Done 收尾（llama.cpp 差异容忍）。
    #[test]
    fn sse_errors_and_eof_done() {
        // 坏 JSON。
        let mock = Mock::start("HTTP/1.1 200 OK\r\n\r\ndata: {broken\n\n");
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, None);
        let mut stream = transport.stream(&s, &req(), true).expect("流");
        let err = stream
            .next()
            .expect("首个事件")
            .expect_err("坏 JSON 必须报错");
        assert!(matches!(err, ProviderError::Sse { .. }), "{err:?}");
        assert!(err.to_string().contains("坏 JSON"), "{err}");
        drop(s);
        let _ = mock.requests();

        // EOF 无 [DONE] ⇒ Done{None}。
        let mock = Mock::start(
            "HTTP/1.1 200 OK\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"尾\"}}]}\n\n",
        );
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, None);
        let events: Vec<StreamEvent> = transport
            .stream(&s, &req(), true)
            .expect("流")
            .map(|e| e.expect("事件"))
            .collect();
        assert_eq!(events.len(), 2, "文本 + EOF-Done：{events:?}");
        assert_eq!(events[0], StreamEvent::TextDelta("尾".into()));
        assert_eq!(
            events[1],
            StreamEvent::Done {
                finish_reason: None
            }
        );
        drop(s);
        let _ = mock.requests();
    }

    /// 迭代器在首个 Sse 错误后终止（不再无限拉取）。
    #[test]
    fn stream_terminates_after_error() {
        let mock = Mock::start("HTTP/1.1 200 OK\r\n\r\ndata: {bad1\n\ndata: {bad2\n\n");
        let transport = OpenAiCompletions::new();
        let s = sel(Api::OpenAiCompletions, mock.port, None);
        let stream = transport.stream(&s, &req(), true).expect("流");
        let results: Vec<_> = stream.map(|r| r.is_err()).collect();
        assert_eq!(results, vec![true], "错误后必须终止：{results:?}");
        drop(s);
        let _ = mock.requests();
    }

    // ── #125 MM-1 / ADR-021：内容块 + 图像编码 ─────────────────────────

    /// #129 AC-1 / TC-AC1-1：base64 对照 **RFC 4648 §10 公开测试向量**。
    #[test]
    fn t129_base64_matches_rfc4648_vectors() {
        for (raw, want) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_encode(raw.as_bytes()), want, "raw={raw:?}");
        }
        assert_eq!(
            base64_encode(&[0x00, 0xFF, 0x10]),
            "AP8Q",
            "含非 ASCII 字节"
        );
    }

    /// #129 AC-5 / TC-AC5-1：**纯文本路径逐字节不变**（无图 ⇒ `content` 仍是字符串）。
    #[test]
    fn t129_openai_text_only_content_is_plain_string() {
        let m = ChatMessage::new(Role::User, "你好");
        let v = serde_json::to_value(to_wire_openai(&m)).expect("序列化");
        assert_eq!(v["content"], serde_json::json!("你好"));
    }

    /// #129 AC-1：含图 ⇒ 部件数组，且**块序 = 模型看到的顺序**（保序）。
    #[test]
    fn t129_openai_image_parts_preserve_order() {
        let img = ImageBlock::new("image/png", vec![0x89, 0x50, 0x4E, 0x47]);
        let m = ChatMessage::from_blocks(
            Role::User,
            vec![
                ContentBlock::Text { text: "前".into() },
                ContentBlock::Image(img),
                ContentBlock::Text { text: "后".into() },
            ],
        );
        let v = serde_json::to_value(to_wire_openai(&m)).expect("序列化");
        let parts = v["content"].as_array().expect("部件数组");
        assert_eq!(parts.len(), 3, "保序：文本/图/文本三段");
        assert_eq!(parts[0]["type"], "text");
        assert_eq!(parts[0]["text"], "前");
        assert_eq!(parts[1]["type"], "image_url");
        assert_eq!(
            parts[1]["image_url"]["url"],
            "data:image/png;base64,iVBORw=="
        );
        assert_eq!(parts[2]["type"], "text");
        assert_eq!(parts[2]["text"], "后");
    }

    /// #129 AC-1：anthropic 图像块形态（base64 source）；无图仍为字符串。
    #[test]
    fn t129_anthropic_image_block_shape() {
        let plain = ChatMessage::new(Role::User, "纯文本");
        let v = serde_json::to_value(WireMessageA {
            role: wire_role(plain.role),
            content: anthropic_content(&plain),
        })
        .expect("序列化");
        assert_eq!(
            v["content"],
            serde_json::json!("纯文本"),
            "无图 ⇒ 字符串（字节不变）"
        );

        let img = ImageBlock::new("image/jpeg", vec![0xFF, 0xD8, 0xFF]);
        let m = ChatMessage::new(Role::User, "看图").with_image(img);
        let v = serde_json::to_value(WireMessageA {
            role: wire_role(m.role),
            content: anthropic_content(&m),
        })
        .expect("序列化");
        let blocks = v["content"].as_array().expect("块数组");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["type"], "text");
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[1]["source"]["type"], "base64");
        assert_eq!(blocks[1]["source"]["media_type"], "image/jpeg");
        assert_eq!(blocks[1]["source"]["data"], "/9j/");
    }

    /// #129：文本视图（`text_ref` 首块 / `text` 拼接 / `text_cow` 零分配借用）。
    #[test]
    fn t129_text_views() {
        let m = ChatMessage::new(Role::User, "首");
        assert_eq!(m.text_ref(), "首");
        assert_eq!(m.text(), "首");
        assert!(
            matches!(m.text_cow(), std::borrow::Cow::Borrowed("首")),
            "单文本块必须借用零分配"
        );
        assert!(!m.has_images());

        let multi = ChatMessage::from_blocks(
            Role::User,
            vec![
                ContentBlock::Text { text: "a".into() },
                ContentBlock::Text { text: "b".into() },
            ],
        );
        assert_eq!(multi.text_ref(), "a", "首块视图");
        assert_eq!(multi.text(), "a\nb", "拼接视图");

        let only_img = ChatMessage::from_blocks(
            Role::User,
            vec![ContentBlock::Image(ImageBlock::new("image/png", vec![1]))],
        );
        assert_eq!(only_img.text_ref(), "", "无文本块 ⇒ 空串");
        assert!(only_img.has_images());
    }

    /// #129 **不静默丢内容**：工具结果携带图像时，文本与图像**都**保留。
    #[test]
    fn t129_tool_result_with_image_no_silent_drop() {
        let m = ChatMessage::tool_result("t1", "说明")
            .with_image(ImageBlock::new("image/webp", vec![1, 2, 3]));
        let v = serde_json::to_value(WireMessageA {
            role: wire_role(m.role),
            content: anthropic_content(&m),
        })
        .expect("序列化");
        let blocks = v["content"].as_array().expect("块数组");
        assert_eq!(blocks[0]["type"], "tool_result");
        assert_eq!(blocks[0]["content"], "说明");
        assert_eq!(blocks[1]["type"], "image", "图像不得被静默丢弃");
    }

    /// #131 T3.5：图像**计数**（每请求张数上限的组装侧判定基础）。
    #[test]
    fn t131_total_images_counts_across_messages() {
        let img = || ContentBlock::Image(ImageBlock::new("image/png", vec![1, 2, 3]));
        let mut m1 = ChatMessage::new(Role::User, "看图");
        m1.blocks.push(img());
        m1.blocks.push(img());
        let m2 = ChatMessage::new(Role::Assistant, "好");
        let m3 = ChatMessage::tool_result_with_blocks("c1", "还有", vec![img()]);
        assert_eq!(total_images(&[m1.clone(), m2, m3.clone()]), 3);
        assert_eq!(total_images(&[]), 0);
        assert_eq!(total_images(&[ChatMessage::new(Role::User, "无图")]), 0);
        // 与 `has_images` 口径一致（同一真源）。
        assert!(m1.has_images() && m3.has_images());
        assert_eq!(m1.image_count(), 2);
    }

    /// #130 AC-3（anthropic 侧）：文本/图/文本**混排保序**。
    ///
    /// 与 openai 侧 `t129_openai_image_parts_preserve_order` 同款断言 —— 否则「保序」
    /// 只在**一条** provider 路径上被证明（MM-2 要求两类线上格式**各自**受证）。
    #[test]
    fn t130_anthropic_mixed_blocks_preserve_order() {
        let img = ImageBlock::new("image/webp", vec![0x00, 0xFF, 0x10]);
        let m = ChatMessage::from_blocks(
            Role::User,
            vec![
                ContentBlock::Text { text: "前".into() },
                ContentBlock::Image(img),
                ContentBlock::Text { text: "后".into() },
            ],
        );
        let v = serde_json::to_value(WireMessageA {
            role: wire_role(m.role),
            content: anthropic_content(&m),
        })
        .expect("序列化");
        let blocks = v["content"].as_array().expect("块数组");
        assert_eq!(blocks.len(), 3, "保序：文本/图/文本三段");
        assert_eq!(blocks[0]["type"], "text");
        assert_eq!(blocks[0]["text"], "前");
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[1]["source"]["type"], "base64");
        assert_eq!(blocks[1]["source"]["media_type"], "image/webp");
        assert_eq!(blocks[1]["source"]["data"], "AP8Q");
        assert_eq!(blocks[2]["type"], "text");
        assert_eq!(blocks[2]["text"], "后");
    }

    /// 取 mock 捕获请求的 JSON body（`\r\n\r\n` 之后为 body）。
    fn body_json(raw: &[u8]) -> serde_json::Value {
        let text = String::from_utf8_lossy(raw).to_string();
        let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
        serde_json::from_str(body).expect("请求 body 应为 JSON")
    }

    /// #126：openai 面 `reasoning_effort` **落 wire**（`xhigh`/`max` 原样透传）；`off` ⇒ **不发该键**；
    /// 模型不支持推理 ⇒ 也不发（pi `models.js:679`）。
    #[test]
    fn t126_openai_reasoning_effort_on_wire() {
        for (level, want) in [
            (ThinkingLevel::Minimal, Some("minimal")),
            (ThinkingLevel::High, Some("high")),
            (ThinkingLevel::Xhigh, Some("xhigh")),
            (ThinkingLevel::Max, Some("max")),
            (ThinkingLevel::Off, None),
        ] {
            let mock = Mock::start(OPENAI_SSE);
            let s = sel(Api::OpenAiCompletions, mock.port, None);
            let mut r = req();
            r.thinking = level;
            let stream = OpenAiCompletions::new()
                .stream(&s, &r, false)
                .expect("应建立流");
            for ev in stream {
                let _ = ev.expect("事件应成功");
            }
            let v = body_json(&mock.requests());
            match want {
                Some(w) => assert_eq!(v["reasoning_effort"], w, "{level:?} 应原样透传"),
                None => assert!(v.get("reasoning_effort").is_none(), "{level:?} ⇒ 不发该键"),
            }
        }
        // 模型不支持推理 ⇒ 档位被裁到 off（不发字段）。
        let mock = Mock::start(OPENAI_SSE);
        let mut s = sel(Api::OpenAiCompletions, mock.port, None);
        s.caps.reasoning = false;
        let mut r = req();
        r.thinking = ThinkingLevel::High;
        let stream = OpenAiCompletions::new()
            .stream(&s, &r, false)
            .expect("应建立流");
        for ev in stream {
            let _ = ev.expect("事件应成功");
        }
        let v = body_json(&mock.requests());
        assert!(
            v.get("reasoning_effort").is_none(),
            "capabilities.reasoning=false ⇒ 不发 reasoning_effort"
        );
    }

    /// #126：anthropic 面 `thinking` 落 wire（预算表；`xhigh`/`max` 预算面 clamp 到 `high`）；
    /// `off` ⇒ **不发该键**。
    #[test]
    fn t126_anthropic_thinking_block_on_wire() {
        for (level, want) in [
            (ThinkingLevel::Low, Some(2048u64)),
            (ThinkingLevel::High, Some(16_384)),
            (ThinkingLevel::Xhigh, Some(16_384)),
            (ThinkingLevel::Max, Some(16_384)),
            (ThinkingLevel::Off, None),
        ] {
            let mock = Mock::start(ANTHROPIC_SSE);
            let s = sel(Api::AnthropicMessages, mock.port, None);
            let mut r = req();
            r.max_output_tokens = 200_000; // 预算装得下（否则 fail-loud，另测）
            r.thinking = level;
            let stream = AnthropicMessages::new()
                .stream(&s, &r, false)
                .expect("应建立流");
            for ev in stream {
                let _ = ev.expect("事件应成功");
            }
            let v = body_json(&mock.requests());
            match want {
                Some(budget) => {
                    assert_eq!(v["thinking"]["type"], "enabled", "{level:?}");
                    assert_eq!(v["thinking"]["budget_tokens"], budget, "{level:?}");
                }
                None => assert!(v.get("thinking").is_none(), "{level:?} ⇒ 不发该键"),
            }
        }
    }

    /// #126：anthropic 预算装不下 ⇒ **发请求之前** fail-loud（`Capability`，不静默越界）。
    #[test]
    fn t126_anthropic_budget_overflow_is_fail_loud() {
        let mock = Mock::start(ANTHROPIC_SSE);
        let s = sel(Api::AnthropicMessages, mock.port, None);
        let mut r = req(); // max_output_tokens=1024 ⇒ 连最小预算（1024）+ 留白（1024）都装不下
        r.thinking = ThinkingLevel::High;
        let err = AnthropicMessages::new()
            .stream(&s, &r, false)
            .expect_err("必须 fail-loud");
        assert!(matches!(err, ProviderError::Capability { .. }), "{err:?}");
        let msg = err.to_string();
        assert!(msg.contains("1024"), "错误须含数字与出路：{msg}");
    }
}
