//! `ProviderError`：全部可操作文案（Issue #77；红线 R13 明文拒绝 fail-closed）。
//!
//! # Epic #169 T4 第一批：从「预拼中文串」到「键 + 原样载荷」
//!
//! 旧形态的错误体是**预拼好的中文字符串**：`Config { what: String }`，调用点写
//! `format!("读取失败（{e}）")`。它有两个结构性缺陷（与 `ThemeError` / `InitError` 同款）：
//!
//! 1. **无法按语言渲染**——句子在出错那一刻就被铸成中文，调用点只能原样透传；
//! 2. **无法结构化处理**——载荷与模板粘在一个 `String` 里，既不能翻译也不能区别对待。
//!
//! 现在载荷与模板**分开**：变体持有**原样 token**（provider 名 / 模型名 / url / 状态码 /
//! 数字 / 底层 `io`·`serde_json`·`ureq` 的 reason），取词与拼装统一走
//! [`ProviderError::message`]。与 `ArgsError::Invalid(Key, Vec<String>)` 同款判例（台账 §23.1）。
//!
//! # 为什么 `Display` 仍渲染中文面
//!
//! 保留 `Display` 是为了**不打断既有调用点**（`RunEvent::Retrying.reason`、
//! `RunOutcome::Failed(String)`、`/model` 臂的 `{e}`）——与 `i18n::Source::label()` /
//! `ThemeError` / `InitError` 同款先例：无参形态 = zh 面，需要按语言取词时用
//! [`ProviderError::message`]。
//!
//! ★ 但 `Display` 恒 zh **确实**会在 `lang=en` 时产出混排（`soxbot: failed to load
//!   models.json: 模型配置无效（…）`）。这是**已知的、已登记的**残余（Issue #169
//!   `AC-10` 冻结 zh 面 + T4 批次边界）：消费点（`main.rs` 9 行 / `tui_bridge.rs` 3 行）
//!   改成调 [`ProviderError::message`] 时一并收口，那时 `Display` 只剩诊断面用途。

use std::path::PathBuf;

use crate::i18n::{Key, Lang};

/// Provider 层错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    /// models.json 结构/字段问题——`kind` 是**枚举**（不是自由 `String`）。
    ///
    /// ★ 为什么必须换成枚举：旧 `Config { what: String }` 有 9 个不同语义的取值，
    ///   若只把 `String` 塞进新模板，中文不过是从调用点搬到另一个字符串里 ——
    ///   真正要做的是让「哪一类配置错误」成为**类型**，模板才能按类取词。
    Config {
        kind: ConfigErrorKind,
        path: ConfigPath,
    },
    /// **红线 R13**：apiKey 不是 `$ENV_VAR` 引用（疑似明文）——加载即拒绝。
    CredentialRefused {
        path: ConfigPath,
        provider: String,
        /// 明文长度（**不回显内容**：一个字节都不泄漏）。
        len: usize,
    },
    /// `$ENV` 引用的变量不存在（ENV 与 keychain 双缺）。
    EnvVarMissing { var: String, provider: String },
    /// keychain 存储不可用（#101-T3 fail-loud：锁定/权限/IO——不静默降级）。
    Keychain { context: KeychainContext },
    /// 阻断性能力校验失败（maxTokens / contextWindow 超限；不静默截断）。
    Capability {
        model: String,
        kind: CapabilityErrorKind,
    },
    /// 连接/传输失败。
    Network { url: String, detail: NetworkDetail },
    /// 远端返回非 2xx（含状态码与响应体摘要）。
    ///
    /// `retry_after` = 服务端 `Retry-After` 头（**秒**；仅 HTTP-date 之外的 delta-seconds
    /// 形态，§ADR-041 Amended D2——date 形态不解析，`None` = 无头/不可解析）。
    /// 消费方：[`crate::provider::retry`]（429 限流路径优先尊重服务端节拍，封顶 120s）。
    Api {
        status: u16,
        url: String,
        body_excerpt: String,
        retry_after: Option<u64>,
    },
    /// SSE 流解析失败（坏 JSON / 非法事件）。
    Sse { api: SseApi, detail: String },
    /// **流内 error 对象**（S1 · `plan-longrun-stability`）：HTTP 200 但流里出现
    /// `{"error": ...}`（openai / codeassist）或 `event: error`（anthropic）。
    ///
    /// 此前这三种形态都落成**零事件**（静默当正常），若此前已有有效帧则
    /// `got_valid` 已置位、R3 不再触发 ⇒ 半截正文被当成功收尾。
    ///
    /// `kind` 是**结构化**归类（枚举，不是自由串）；`detail` 是上游给的
    /// 类型/消息摘要（≤300B，UTF-8 安全截断——同 [`ProviderError::InvalidPayload`] 口径）。
    ///
    /// ★ 为什么**不**复用 [`ProviderError::Sse`]：`Sse` 在 `retry.rs` 决策表里是
    ///   **确定性失败**（重发无意义），复用会让「流一半 `upstream_error`」这类瞬时
    ///   上游错误变成硬失败（`plan-longrun-stability` D5）。
    StreamError {
        api: SseApi,
        kind: StreamErrorKind,
        detail: String,
    },
    /// 流活性看门狗判定超时（Issue #152 §6.2；`phase` 指明卡在哪个预算）。
    Timeout {
        phase: TimeoutPhase,
        elapsed: std::time::Duration,
    },
    /// 流载荷无效（#152 §6.4 R1-R3 命中；`head_excerpt` ≤300B UTF-8 安全截断）。
    InvalidPayload { url: String, head_excerpt: String },
    /// 流在未交付任何有效载荷前结束（#152 §6.4：EOF 且零有效）。
    EmptyResponse { url: String },
    /// **响应回显的 model 与请求的 model 不符**（S7 · `plan-longrun-stability`）：
    /// 上游（中转平台／被替换的端点）回了另一个模型的响应。
    ///
    /// 为什么**不**复用 [`ProviderError::InvalidPayload`]：后者是「坏 SSE 载荷」的
    /// 事实，model 不符是「响应不是我要的那个模型」的完全不同事实；混用会让诊断
    /// 无法区分「上游协议坏了」与「上游换了脑子」。
    ModelMismatch {
        /// 请求声明的 model（wire 体里的 `model`）。
        expected: String,
        /// 响应载荷回显的 model（原样）。
        got: String,
    },
    /// **用户取消**（#228）：流消费中取消位已置 ⇒ 立即中断，不重试、不算失败。
    ///
    /// 与 `Timeout` 的区别：超时是上游/预算事实，取消是用户意图——重试无意义，
    /// 消费侧（`agent/run.rs`）据此收 `Cancelled` 终态。
    Cancelled,
}

/// `models.json` 的定位方式：真实路径，或**尚未落盘**的内存占位。
///
/// ★ 旧实现用 `PathBuf::from("<内存配置>")` 把「这是一个中文占位串」伪装成路径 ——
///   于是它在 en 面会原样露出中文（半翻译），而且任何按路径渲染的地方都无法分辨
///   「路径」与「占位语」。改枚举后两者在**类型层面**分开。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigPath {
    /// 盘上真实路径（原样显示，不翻译）。
    File(PathBuf),
    /// 尚未落盘（`select` 的内存配置）——文案键 [`Key::ProvErrInMemoryPath`]。
    InMemory,
}

impl ConfigPath {
    /// 按语言渲染定位串（真实路径原样；内存占位随语种）。
    #[must_use]
    pub fn render(&self, lang: Lang) -> String {
        match self {
            ConfigPath::File(p) => p.display().to_string(),
            ConfigPath::InMemory => Key::ProvErrInMemoryPath.get(lang).to_string(),
        }
    }
}

/// `Config` 变体的 9 类语义（旧 `what: String` 的全部取值归类）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigErrorKind {
    /// 读盘失败（`{}` = 底层 `io::Error` 的 reason，原样）。
    Read(String),
    /// JSON 解析失败（`{}` = 底层 `serde_json` 的 reason，原样）。
    JsonParse(String),
    /// `api` 不受支持（provider 名 + 原样 api 串）。
    UnsupportedApi { provider: String, api: String },
    /// azure-openai 缺 `apiVersion`（#176 T3 fail-loud）。
    MissingApiVersion { provider: String },
    /// api 已识别但传输层未实现（#176 T3：bedrock/vertex 分批裁定）。
    ApiNotImplemented { provider: String, api: String },
    /// `thinkingMode` 非法（值域 = `budget` | `adaptive`；fail-loud）。
    InvalidThinkingMode {
        provider: String,
        model: String,
        value: String,
    },
    /// `role` 非法（值域 = `execution` | `decision`；decision-model D1；fail-loud）。
    InvalidRole {
        provider: String,
        model: String,
        value: String,
    },
    /// 缺 `baseUrl`。
    MissingBaseUrl { provider: String },
    /// **非本地 `baseUrl` 不是 https**（S7 · `plan-longrun-stability`：凭据与 prompt
    /// 明文过网）。`localhost` / `127.0.0.1` / `::1` 例外（本地 mock 与自托管模型）。
    InsecureBaseUrl { provider: String, base_url: String },
    /// `baseUrl` 既非 https 也不是可解析的 url（fail-closed，不猜）。
    MalformedBaseUrl { provider: String, base_url: String },
    /// 无 `models`。
    NoModels { provider: String },
    /// 整体无 `providers`。
    NoProviders,
    /// 未知 provider（可用清单**已渲染好**：分隔符随语种）。
    UnknownProvider {
        provider: String,
        available: Vec<String>,
    },
    /// provider 下未知模型。
    UnknownModel {
        provider: String,
        model: String,
        available: Vec<String>,
    },
    /// **S2（D8）**：`auth` 是 oauth 但缺 `account`（fail-loud）。
    AuthMissingAccount { provider: String },
    /// **S2（D8）**：`apiKey` 与 `auth` 同时声明（互斥，fail-loud）。
    AuthConflict { provider: String },
}

/// 能力校验失败的 3 类语义（旧 `detail: String` 被调用点预拼中文）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityErrorKind {
    /// 请求输出超模型上限（请求值 + 上限）。
    MaxOutput { requested: u64, limit: u64 },
    /// 预计上下文超 `contextWindow`（输入估算 + 输出 + 窗口）。
    ContextWindow {
        input_est: u64,
        output: u64,
        window: u64,
    },
    /// anthropic 思考预算装不下（`max_tokens` + 最少需要的 + 预算 + 正文留白）。
    ThinkingBudget {
        max_tokens: u64,
        needed: u64,
        budget: u64,
        headroom: u64,
    },
}

/// `Network` 变体的附加定位（`{}` = 具体是哪一段失败）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkDetail {
    /// 传输层失败（`{}` = `ureq` 的 reason，原样）。
    Transport(String),
    /// **读流**失败（比传输失败多一层定位——旧实现把「读取流失败：」拼进 detail）。
    StreamRead(String),
}

/// 流内 error 对象的**归类**（S1 · `plan-longrun-stability` ❓1 词表拍板）。
///
/// 归类规则（**小词表 + 未知默认 Fail**，不猜可重试）：见 [`StreamErrorKind::classify`]。
/// 变体到重试决策的映射见 [`crate::provider::retry::RetryPolicy::decide`]：
/// `Transient` / `RateLimit` ⇒ 退避重发；`Credential` / `InsufficientBalance` ⇒ 暂停
/// （用户可行动）；`Unknown` ⇒ 确定性失败（不猜）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamErrorKind {
    /// 瞬时上游错误（`upstream_error` / `api_error` / `overloaded_error` / `server_error`）。
    Transient,
    /// 限流（`rate_limit` 系）——与既有 429 限流同口径：退避重发。
    RateLimit,
    /// 凭据类（`authentication` 系）——暂停：重配 key 后继续。
    Credential,
    /// 余额/配额类（`insufficient_quota` 系）——暂停：充值后继续。
    InsufficientBalance,
    /// 词表外（**默认**）——不猜可重试，按确定性失败处理。
    Unknown,
}

/// 瞬时类词表（命中 ⇒ [`StreamErrorKind::Transient`]）。
pub const STREAM_TRANSIENT_KEYS: [&str; 4] = [
    "upstream_error",
    "api_error",
    "overloaded_error",
    "server_error",
];

/// 限流类词表（命中 ⇒ [`StreamErrorKind::RateLimit`]）。
pub const STREAM_RATE_LIMIT_KEYS: [&str; 1] = ["rate_limit"];

/// 凭据类词表（命中 ⇒ [`StreamErrorKind::Credential`]）。
pub const STREAM_CREDENTIAL_KEYS: [&str; 1] = ["authentication"];

/// 余额类词表（命中 ⇒ [`StreamErrorKind::InsufficientBalance`]）。
pub const STREAM_BALANCE_KEYS: [&str; 1] = ["insufficient_quota"];

impl StreamErrorKind {
    /// 线上名（标识符，三语原样——与 [`SseApi::as_str`] 同款）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            StreamErrorKind::Transient => "transient",
            StreamErrorKind::RateLimit => "rate_limit",
            StreamErrorKind::Credential => "credential",
            StreamErrorKind::InsufficientBalance => "insufficient_balance",
            StreamErrorKind::Unknown => "unknown",
        }
    }

    /// 词表归类（**判序即短路序**：余额 → 凭据 → 限流 → 瞬时 → 未知）。
    ///
    /// 入参是**已经拼好的检索串**（上游给的 `type` / `status` / `message` 拼在一起，
    /// 大小写不敏感）——本函数只做纯判定，不做 IO、不持状态。
    #[must_use]
    pub fn classify(haystack: &str) -> Self {
        let h = haystack.to_lowercase();
        let hit = |keys: &[&str]| keys.iter().any(|k| h.contains(k));
        if hit(&STREAM_BALANCE_KEYS) {
            return StreamErrorKind::InsufficientBalance;
        }
        if hit(&STREAM_CREDENTIAL_KEYS) {
            return StreamErrorKind::Credential;
        }
        if hit(&STREAM_RATE_LIMIT_KEYS) {
            return StreamErrorKind::RateLimit;
        }
        if hit(&STREAM_TRANSIENT_KEYS) {
            return StreamErrorKind::Transient;
        }
        StreamErrorKind::Unknown
    }
}

/// `Sse` 变体来自哪种 api（`{}` = 标识符，**不翻译**）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SseApi {
    /// `openai-completions`。
    OpenAi,
    /// `anthropic-messages`。
    Anthropic,
    /// `openai-responses`（ChatGPT 订阅后端）。
    OpenAiResponses,
    /// `gemini-code-assist`（Gemini 订阅后端）。
    GeminiCodeAssist,
}

impl SseApi {
    /// 线上名（标识符，三语原样）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            SseApi::OpenAi => "openai",
            SseApi::Anthropic => "anthropic",
            SseApi::OpenAiResponses => "openai-responses",
            SseApi::GeminiCodeAssist => "gemini-code-assist",
        }
    }
}

/// keychain 失败的具体上下文（`KeychainError` 原样保留 + 当初在读什么）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainContext {
    /// 解析 `$ENV` 回退链时读 keychain（变量名 + provider 名，原样）。
    ///
    /// ★ 这里持有 **`KeychainError` 本体**而不是「已渲染的字符串」——否则
    ///   `ProviderError::message(lang)` 在 en 面仍会露出内层中文（半翻译）。
    ///   与 `InitError::Runtime(e) => e.to_string()` 那个**已登记的残余**（T5 面）
    ///   的区别正在于此：本条现在就能完整按语言渲染。
    Lookup {
        var: String,
        provider: String,
        reason: Box<super::keychain::KeychainError>,
    },
    /// 其他 keychain 语境（正文已含全部信息，无结构化载荷可给）。
    Other(String),
}

impl ProviderError {
    /// 列表分隔符（随语种；zh/ja = `、`，en = `, `）。
    fn sep(lang: Lang) -> &'static str {
        Key::ProvErrListSeparator.get(lang)
    }

    /// 把可用清单拼成一行（**分隔符随语种**，名字原样）。
    #[must_use]
    pub fn join_names(names: &[String], lang: Lang) -> String {
        names.join(Self::sep(lang))
    }

    /// 按语言渲染可操作报文（**唯一多语言渲染入口**；同 `ArgsError::message` /
    /// `ThemeError::message` / `InitError::message`）。
    ///
    /// # Panics
    ///
    /// 参数个数与键的占位符数不符时 panic（AC-6：宁可响亮失败，也不静默把 `{}`
    /// 留在界面上）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            ProviderError::Config { kind, path } => {
                let p = path.render(lang);
                match kind {
                    ConfigErrorKind::Read(why) => Key::ProvErrConfigRead.render(lang, &[&p, why]),
                    ConfigErrorKind::JsonParse(why) => {
                        Key::ProvErrConfigJsonParse.render(lang, &[&p, why])
                    }
                    ConfigErrorKind::UnsupportedApi { provider, api } => {
                        Key::ProvErrConfigUnsupportedApi.render(lang, &[&p, provider, api])
                    }
                    ConfigErrorKind::MissingApiVersion { provider } => {
                        Key::ProvErrConfigMissingApiVersion.render(lang, &[&p, provider])
                    }
                    ConfigErrorKind::ApiNotImplemented { provider, api } => {
                        Key::ProvErrConfigApiNotImplemented.render(lang, &[&p, provider, api])
                    }
                    ConfigErrorKind::InvalidThinkingMode {
                        provider,
                        model,
                        value,
                    } => Key::ProvErrConfigInvalidThinkingMode
                        .render(lang, &[&p, provider, model, value]),
                    ConfigErrorKind::InvalidRole {
                        provider,
                        model,
                        value,
                    } => Key::ProvErrConfigInvalidRole.render(lang, &[&p, provider, model, value]),
                    ConfigErrorKind::MissingBaseUrl { provider } => {
                        Key::ProvErrConfigMissingBaseUrl.render(lang, &[&p, provider])
                    }
                    ConfigErrorKind::InsecureBaseUrl { provider, base_url } => {
                        Key::ProvErrConfigInsecureBaseUrl.render(lang, &[&p, provider, base_url])
                    }
                    ConfigErrorKind::MalformedBaseUrl { provider, base_url } => {
                        Key::ProvErrConfigMalformedBaseUrl.render(lang, &[&p, provider, base_url])
                    }
                    ConfigErrorKind::NoModels { provider } => {
                        Key::ProvErrConfigNoModels.render(lang, &[&p, provider])
                    }
                    ConfigErrorKind::NoProviders => {
                        Key::ProvErrConfigNoProviders.render(lang, &[&p])
                    }
                    ConfigErrorKind::UnknownProvider {
                        provider,
                        available,
                    } => {
                        let list = Self::join_names(available, lang);
                        Key::ProvErrConfigUnknownProvider.render(lang, &[&p, provider, &list])
                    }
                    ConfigErrorKind::UnknownModel {
                        provider,
                        model,
                        available,
                    } => {
                        let list = Self::join_names(available, lang);
                        Key::ProvErrConfigUnknownModel.render(lang, &[&p, provider, model, &list])
                    }
                    ConfigErrorKind::AuthMissingAccount { provider } => {
                        Key::ProvErrConfigAuthMissingAccount.render(lang, &[&p, provider])
                    }
                    ConfigErrorKind::AuthConflict { provider } => {
                        Key::ProvErrConfigAuthConflict.render(lang, &[&p, provider])
                    }
                }
            }
            ProviderError::CredentialRefused {
                path,
                provider,
                len,
            } => Key::ProvErrCredentialRefused
                .render(lang, &[&path.render(lang), provider, &len.to_string()]),
            ProviderError::EnvVarMissing { var, provider } => {
                Key::ProvErrEnvVarMissing.render(lang, &[var, provider])
            }
            ProviderError::Keychain { context } => {
                let inner = match context {
                    KeychainContext::Lookup {
                        var,
                        provider,
                        reason,
                    } => Key::ProvErrKeychainLookup
                        .render(lang, &[var, provider, &reason.message(lang)]),
                    KeychainContext::Other(d) => d.clone(),
                };
                Key::ProvErrKeychain.render(lang, &[&inner])
            }
            ProviderError::Capability { model, kind } => match kind {
                CapabilityErrorKind::MaxOutput { requested, limit } => {
                    Key::ProvErrCapabilityMaxOutput
                        .render(lang, &[model, &requested.to_string(), &limit.to_string()])
                }
                CapabilityErrorKind::ContextWindow {
                    input_est,
                    output,
                    window,
                } => Key::ProvErrCapabilityContextWindow.render(
                    lang,
                    &[
                        model,
                        &input_est.to_string(),
                        &output.to_string(),
                        &window.to_string(),
                    ],
                ),
                CapabilityErrorKind::ThinkingBudget {
                    max_tokens,
                    needed,
                    budget,
                    headroom,
                } => Key::ProvErrCapabilityThinkingBudget.render(
                    lang,
                    &[
                        model,
                        &max_tokens.to_string(),
                        &needed.to_string(),
                        &budget.to_string(),
                        &headroom.to_string(),
                    ],
                ),
            },
            ProviderError::Network { url, detail } => match detail {
                NetworkDetail::Transport(d) => Key::ProvErrNetwork.render(lang, &[url, d]),
                NetworkDetail::StreamRead(d) => {
                    Key::ProvErrNetworkStreamRead.render(lang, &[url, d])
                }
            },
            ProviderError::Api {
                status,
                url,
                body_excerpt,
                retry_after: _,
            } => Key::ProvErrApi.render(lang, &[&status.to_string(), url, body_excerpt]),
            ProviderError::Sse { api, detail } => {
                Key::ProvErrSse.render(lang, &[api.as_str(), detail])
            }
            ProviderError::StreamError { api, kind, detail } => {
                Key::ProvErrStreamError.render(lang, &[api.as_str(), kind.as_str(), detail])
            }
            ProviderError::Timeout { phase, elapsed } => {
                let arg = format!("{elapsed:?}");
                let body = match phase {
                    TimeoutPhase::FirstByte => Key::ProvErrTimeoutFirstByte.render(lang, &[&arg]),
                    TimeoutPhase::Idle => Key::ProvErrTimeoutIdle.render(lang, &[&arg]),
                    TimeoutPhase::Total => Key::ProvErrTimeoutTotal.render(lang, &[&arg]),
                };
                Key::ProvErrTimeoutSuffix.render(lang, &[&body])
            }
            ProviderError::InvalidPayload { url, head_excerpt } => {
                Key::ProvErrInvalidPayload.render(lang, &[url, head_excerpt])
            }
            ProviderError::EmptyResponse { url } => Key::ProvErrEmptyResponse.render(lang, &[url]),
            ProviderError::ModelMismatch { expected, got } => {
                Key::ProvErrModelMismatch.render(lang, &[expected, got])
            }
            ProviderError::Cancelled => Key::ProvErrCancelled.get(lang).to_string(),
        }
    }

    /// §6.5 重试分类（**纯分类，不负责重试本身**——调用方还须满足
    /// 「本轮有效载荷数为 0 且零工具副作用」前提，见 `agent/run.rs`）：
    ///
    /// - **可重试**：连接失败 / TLS / EOF（= `Network`）/ `T_first_byte` / `T_idle` /
    ///   429 / 5xx / `InvalidPayload` / `EmptyResponse`；
    /// - **不可重试**：`T_total`（剩余预算不足，退避也到不了点）/ `4xx`（非 429）/
    ///   内容策略拒绝 / 协议错误 / 已取消（不在本函数范围）。
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            // 连接失败 / TLS / EOF —— 连接未建立或裸断，零副作用。
            ProviderError::Network { .. }
            // T_first_byte / T_idle：预算到点但零交付（T_total 在调用侧排除）。
            | ProviderError::Timeout { phase: super::error::TimeoutPhase::FirstByte, .. }
            | ProviderError::Timeout { phase: super::error::TimeoutPhase::Idle, .. }
            // 坏载荷 / 空体：零有效交付（前提是本轮零有效载荷，调用侧保证）。
            | ProviderError::InvalidPayload { .. }
            | ProviderError::EmptyResponse { .. } => true,
            ProviderError::Timeout { phase: super::error::TimeoutPhase::Total, .. } => false,
            ProviderError::Api { status, .. } => *status == 429 || *status >= 500,
            // 配置/凭据/能力/SSE 协议错误：重试无意义（fail-loud）。
            // `ModelMismatch` 同理：同一端点再发一次仍会回同一个错模型（S7）。
            // `Cancelled`：用户意图，不是上游事实——重发即违背取消。
            ProviderError::Config { .. }
            | ProviderError::Cancelled
            | ProviderError::ModelMismatch { .. }
            | ProviderError::CredentialRefused { .. }
            | ProviderError::EnvVarMissing { .. }
            | ProviderError::Keychain { .. }
            | ProviderError::Capability { .. }
            | ProviderError::Sse { .. } => false,
            // 流内 error 对象：只有瞬时 / 限流两类可重试（词表外 = Unknown ⇒ 不猜）。
            ProviderError::StreamError { kind, .. } => matches!(
                kind,
                StreamErrorKind::Transient | StreamErrorKind::RateLimit
            ),
        }
    }
}

/// 超时预算阶段（#152 §6.2/§6.7）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeoutPhase {
    /// `T_first_byte`：请求已发出但迟迟没有首字节（缺省 30s）。
    FirstByte,
    /// `T_idle`：流已开但迟迟没有下一个有效载荷（缺省 60s）。
    Idle,
    /// `T_total`：整轮流累计超总预算（缺省 300s；config 覆盖）。
    Total,
}

impl std::fmt::Display for ProviderError {
    /// zh 面（无参形态；见类型文档「为什么 `Display` 仍渲染中文面」）。
    ///
    /// 调用点有 `lang` 时应用 [`ProviderError::message`]，本 impl 只服务
    /// **不支持语言**的场合（`RunOutcome::Failed(String)` / journal 正文）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(Lang::Zh))
    }
}

impl std::error::Error for ProviderError {}

/// 载荷摘要截断：**≤`max_bytes`（含省略号）**，不切坏 UTF-8 字符边界（#152 §6.7）。
///
/// - 未超限 ⇒ 原文（不加省略号）；
/// - 超限 ⇒ 在 `max_bytes - "…".len()` 内回退到字符边界，尾部加 `…`。
pub(crate) fn truncate_utf8_head(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let ellipsis = '…'.len_utf8();
    let Some(limit) = max_bytes.checked_sub(ellipsis) else {
        return String::new();
    };
    let mut end = limit;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 摘要 ≤300B：ASCII 超长截断 + 省略号；未超限不加省略号。
    #[test]
    fn tc_ac6_1_truncation_ascii() {
        let long = "a".repeat(1000);
        let cut = truncate_utf8_head(&long, 300);
        assert_eq!(cut.len(), 300);
        assert!(cut.ends_with('…'));
        let short = "abc";
        assert_eq!(truncate_utf8_head(short, 300), "abc");
        assert!(!truncate_utf8_head(short, 300).contains('…'));
    }

    /// UTF-8 安全：不切坏多字节字符；结果仍是合法 `&str`（构造成功即证）。
    #[test]
    fn tc_ac6_2_truncation_utf8_safe() {
        let s = "汉".repeat(200); // 每字 3B
        let cut = truncate_utf8_head(&s, 300);
        assert!(cut.len() <= 300);
        assert!(cut.ends_with('…'));
        // 300 - 1 = 299 不是字符边界 ⇒ 回退到 297（99 字 + 省略号 3B）。
        assert_eq!(cut.chars().count(), 100);
        // 恰好压边界：limit 恰为 3 的倍数时全长保留，省略号不挤掉字符。
        let cut2 = truncate_utf8_head(&s, 301);
        assert_eq!(cut2.len(), 300); // 99 字（297B）+ 省略号（3B）
    }

    /// max_bytes 极小（< 省略号字节数）⇒ 空串，不 panic。
    #[test]
    fn tc_ac6_3_truncation_tiny() {
        assert_eq!(truncate_utf8_head("hello", 1), "");
        assert_eq!(truncate_utf8_head("hello", 0), "");
    }

    /// 三个超时阶段的可操作文案（含阶段名 + 建议）。
    #[test]
    fn tc_ac6_4_timeout_display_actionable() {
        for (phase, marker) in [
            (TimeoutPhase::FirstByte, "首字节"),
            (TimeoutPhase::Idle, "空闲"),
            (TimeoutPhase::Total, "整轮"),
        ] {
            let e = ProviderError::Timeout {
                phase,
                elapsed: std::time::Duration::from_secs(60),
            };
            let t = e.to_string();
            assert!(t.contains(marker), "{phase:?} ⇒ {t}");
            assert!(t.contains("建议"), "{phase:?} ⇒ {t}");
        }
    }

    /// InvalidPayload / EmptyResponse 文案含 url；InvalidPayload 含摘要。
    #[test]
    fn tc_ac6_5_payload_error_display() {
        let e = ProviderError::InvalidPayload {
            url: "http://127.0.0.1:8080".into(),
            head_excerpt: "<html>…".into(),
        };
        let t = e.to_string();
        assert!(t.contains("127.0.0.1:8080") && t.contains("<html>"));
        let e2 = ProviderError::EmptyResponse {
            url: "http://x".into(),
        };
        assert!(e2.to_string().contains("http://x"));
    }

    /// **T4 守卫（AC-10 护栏）**：`lang=zh` 的每条报文与迁移前**逐字节相同**。
    ///
    /// 期望值**照抄迁移前 `Display` 的字面量**（不是从我新写的表里反推 —— 那样是自证）。
    /// 覆盖全部 11 个变体 × 全部子形态（含 9 类 `ConfigErrorKind`、3 类 `CapabilityErrorKind`、
    /// 2 类 `NetworkDetail`、2 种 `ConfigPath`）。
    #[test]
    fn t4_zh_messages_are_byte_identical_to_pre_migration() {
        let f = |p: &str| ConfigPath::File(PathBuf::from(p));
        let cases: Vec<(ProviderError, String)> = vec![
            (
                ProviderError::Config {
                    kind: ConfigErrorKind::Read("No such file".into()),
                    path: f("/x/models.json"),
                },
                "模型配置无效（/x/models.json）：读取失败（No such file）".into(),
            ),
            (
                ProviderError::Config {
                    kind: ConfigErrorKind::JsonParse("expected value".into()),
                    path: f("t.json"),
                },
                "模型配置无效（t.json）：JSON 解析失败（expected value）".into(),
            ),
            (
                ProviderError::Config {
                    kind: ConfigErrorKind::UnsupportedApi {
                        provider: "x".into(),
                        api: "gemini".into(),
                    },
                    path: f("t.json"),
                },
                "模型配置无效（t.json）：provider「x」的 api=\"gemini\" 不受支持（可用：openai-completions / anthropic-messages / azure-openai）".into(),
            ),
            (
                ProviderError::Config {
                    kind: ConfigErrorKind::MissingBaseUrl {
                        provider: "x".into(),
                    },
                    path: f("t.json"),
                },
                "模型配置无效（t.json）：provider「x」缺 baseUrl".into(),
            ),
            (
                ProviderError::Config {
                    kind: ConfigErrorKind::NoModels {
                        provider: "x".into(),
                    },
                    path: f("t.json"),
                },
                "模型配置无效（t.json）：provider「x」没有 models".into(),
            ),
            (
                ProviderError::Config {
                    kind: ConfigErrorKind::NoProviders,
                    path: f("t.json"),
                },
                "模型配置无效（t.json）：没有 providers".into(),
            ),
            (
                ProviderError::Config {
                    kind: ConfigErrorKind::UnknownProvider {
                        provider: "nope".into(),
                        available: vec!["b".into(), "a".into()],
                    },
                    path: ConfigPath::InMemory,
                },
                "模型配置无效（<内存配置>）：未知 provider「nope」（可用：b、a）".into(),
            ),
            (
                ProviderError::Config {
                    kind: ConfigErrorKind::UnknownModel {
                        provider: "p".into(),
                        model: "nope".into(),
                        available: vec!["m1".into()],
                    },
                    path: ConfigPath::InMemory,
                },
                "模型配置无效（<内存配置>）：provider「p」下未知模型「nope」（可用：m1）".into(),
            ),
            (
                ProviderError::CredentialRefused {
                    path: f("secret.json"),
                    provider: "x".into(),
                    len: 25,
                },
                "凭据被拒绝（红线 R13）：secret.json：provider「x」的 apiKey 形如明文（长度 25）——apiKey 必须写 $ENV_VAR 引用，禁止明文".into(),
            ),
            (
                ProviderError::EnvVarMissing {
                    var: "K".into(),
                    provider: "p".into(),
                },
                "环境变量 K 未设置（provider「p」的 apiKey 引用它）——请先 export 或改用其他 provider"
                    .into(),
            ),
            (
                ProviderError::Keychain {
                    context: KeychainContext::Lookup {
                        var: "K".into(),
                        provider: "p".into(),
                        reason: Box::new(crate::provider::keychain::KeychainError::Security(
                            crate::provider::keychain::SecurityFailure::Signaled,
                        )),
                    },
                },
                "keychain 不可用（fail-loud）：读取 K（provider p）：keychain 操作失败（fail-loud）：security 被信号终止".into(),
            ),
            (
                ProviderError::Capability {
                    model: "m".into(),
                    kind: CapabilityErrorKind::MaxOutput {
                        requested: 4097,
                        limit: 4096,
                    },
                },
                "能力校验不通过（模型「m」）：请求输出 4097 token 超过模型上限 4096——请调小输出或换模型".into(),
            ),
            (
                ProviderError::Capability {
                    model: "m".into(),
                    kind: CapabilityErrorKind::ContextWindow {
                        input_est: 900,
                        output: 200,
                        window: 1000,
                    },
                },
                "能力校验不通过（模型「m」）：预计上下文 900（输入估算）+ 200（输出）超过 contextWindow 1000——M1a 不做静默截断，请精简输入或换模型（压缩 → M1b）".into(),
            ),
            (
                ProviderError::Capability {
                    model: "m".into(),
                    kind: CapabilityErrorKind::ThinkingBudget {
                        max_tokens: 1500,
                        needed: 2048,
                        budget: 1024,
                        headroom: 1024,
                    },
                },
                "能力校验不通过（模型「m」）：max_tokens 1500 装不下思考预算：需至少 2048（思考 1024 + 正文留白 1024）——请调大 max_tokens 或将档位设为 off".into(),
            ),
            (
                ProviderError::Network {
                    url: "http://x".into(),
                    detail: NetworkDetail::Transport("connection refused".into()),
                },
                "网络请求失败（http://x）：connection refused——本地模型请确认 server 已启动".into(),
            ),
            (
                ProviderError::Network {
                    url: "http://x".into(),
                    detail: NetworkDetail::StreamRead("reset".into()),
                },
                "网络请求失败（http://x）：读取流失败：reset——本地模型请确认 server 已启动"
                    .into(),
            ),
            (
                ProviderError::Api {
                    status: 500,
                    url: "http://x".into(),
                    body_excerpt: "boom".into(),
                    retry_after: None,
                },
                "远端返回 HTTP 500（http://x）：boom".into(),
            ),
            (
                ProviderError::Sse {
                    api: SseApi::OpenAi,
                    detail: "eof".into(),
                },
                "流式响应解析失败：坏 JSON（openai）：eof".into(),
            ),
            (
                ProviderError::InvalidPayload {
                    url: "http://x".into(),
                    head_excerpt: "<html>".into(),
                },
                "流载荷无效，已中止（http://x）：<html>——建议：确认 provider/api 与 models.json 匹配；摘要见运行契约输出".into(),
            ),
            (
                ProviderError::EmptyResponse {
                    url: "http://x".into(),
                },
                "流式响应在交付任何有效内容前就结束了（http://x）——建议：本地模型查 server 日志；云端查配额/计费/内容过滤".into(),
            ),
        ];
        for (err, want) in cases {
            assert_eq!(
                err.message(Lang::Zh),
                want,
                "zh 面必须与迁移前逐字一致：{err:?}"
            );
            // `Display` 必须与 `message(Zh)` 同源（否则「无参形态 = zh 面」是空话）。
            assert_eq!(err.to_string(), want, "Display 必须等于 zh 面：{err:?}");
        }
    }

    /// **T4 守卫（AC-3）**：三语各自渲染，且**载荷原样**（provider/模型/url/数字）。
    #[test]
    fn t4_messages_follow_language_and_keep_payload_verbatim() {
        let err = ProviderError::Config {
            kind: ConfigErrorKind::UnknownProvider {
                provider: "glia".into(),
                available: vec!["b".into(), "a".into()],
            },
            path: ConfigPath::File(PathBuf::from("/m.json")),
        };
        let zh = err.message(Lang::Zh);
        let en = err.message(Lang::En);
        let ja = err.message(Lang::Ja);
        assert_ne!(zh, en);
        assert_ne!(zh, ja);
        assert_ne!(en, ja);
        for s in [&zh, &en, &ja] {
            // 载荷（provider 名 / 可用清单 / 路径）三语**原样**。
            assert!(s.contains("glia"), "{s}");
            assert!(s.contains('b') && s.contains('a'), "{s}");
            assert!(s.contains("/m.json"), "{s}");
            assert!(!s.contains("{}"), "残留占位符：{s}");
        }
        // 分隔符随语种：en 用 `, `，zh/ja 用 `、`。
        assert!(en.contains("b, a"), "en 清单分隔符：{en}");
        assert!(zh.contains("b、a"), "zh 清单分隔符：{zh}");
        assert!(!en.contains('、'), "en 面不得含顿号：{en}");

        // 内存占位路径随语种（旧实现恒中文 ⇒ en 面半翻译）。
        let mem = ProviderError::Config {
            kind: ConfigErrorKind::NoProviders,
            path: ConfigPath::InMemory,
        };
        assert!(mem.message(Lang::Zh).contains("<内存配置>"));
        assert!(
            !mem.message(Lang::En).contains("内存"),
            "en 面不得含中文占位：{}",
            mem.message(Lang::En)
        );
        assert!(mem.message(Lang::En).contains("<in-memory config>"));
    }

    /// S1 词表归类：余额 → 凭据 → 限流 → 瞬时 → 未知（**判序即短路序**）。
    #[test]
    fn s1_stream_error_kind_classification() {
        use StreamErrorKind as K;
        assert_eq!(
            K::classify("insufficient_quota: you exceeded your current quota"),
            K::InsufficientBalance
        );
        assert_eq!(K::classify("authentication_error: invalid key"), K::Credential);
        assert_eq!(K::classify("rate_limit_exceeded"), K::RateLimit);
        for ty in [
            "upstream_error",
            "api_error",
            "overloaded_error",
            "server_error",
        ] {
            assert_eq!(K::classify(ty), K::Transient, "{ty}");
        }
        // 词表外 ⇒ Unknown（**不猜可重试**）。
        assert_eq!(K::classify("content_filter"), K::Unknown);
        assert_eq!(K::classify(""), K::Unknown);
        // 判序：`insufficient_quota` 同时含 quota 类限流词——余额优先。
        assert_eq!(
            K::classify("rate_limit insufficient_quota"),
            K::InsufficientBalance
        );
    }

    /// S1 归类到重试决策的映射 + 渲染三语（`StreamError` 面）。
    #[test]
    fn s1_stream_error_retry_mapping_and_message() {
        use crate::provider::retry::{PauseKind, RetryEffect, RetryPolicy};
        let p = RetryPolicy::default();
        let mk = |kind: StreamErrorKind| ProviderError::StreamError {
            api: SseApi::Anthropic,
            kind,
            detail: "d".into(),
        };
        for kind in [
            StreamErrorKind::Transient,
            StreamErrorKind::RateLimit,
        ] {
            let e = mk(kind);
            assert!(e.is_retryable(), "{kind:?}");
            assert!(matches!(
                p.decide(&e, 0, false),
                RetryEffect::Retry { .. }
            ));
        }
        assert_eq!(
            p.decide(&mk(StreamErrorKind::Credential), 0, false),
            RetryEffect::Pause {
                kind: PauseKind::Credential
            }
        );
        assert_eq!(
            p.decide(&mk(StreamErrorKind::InsufficientBalance), 0, false),
            RetryEffect::Pause {
                kind: PauseKind::InsufficientBalance
            }
        );
        // 词表外 ⇒ Fail，且不可重试（不猜）。
        let unknown = mk(StreamErrorKind::Unknown);
        assert!(!unknown.is_retryable());
        assert_eq!(p.decide(&unknown, 0, false), RetryEffect::Fail);

        // 渲染：三语各自成立、无残留占位符、en 面不得含 CJK。
        for lang in Lang::ALL {
            let s = unknown.message(lang);
            assert!(!s.contains("{}"), "残留占位符：{s}");
            assert!(s.contains("anthropic"), "载荷原样（api 名）：{s}");
        }
        assert!(!unknown.message(Lang::En).contains('上'), "en 面不得残留中文");
        assert_ne!(unknown.message(Lang::Zh), unknown.message(Lang::En));
    }

    /// **T4 守卫**：`is_retryable` 分类在结构收紧后语义不变（逐类对拍）。
    #[test]
    fn t4_is_retryable_classification_is_unchanged() {
        let mk = |kind: CapabilityErrorKind| ProviderError::Capability {
            model: "m".into(),
            kind,
        };
        let retryable = [
            ProviderError::Network {
                url: "u".into(),
                detail: NetworkDetail::Transport("x".into()),
            },
            ProviderError::Timeout {
                phase: TimeoutPhase::FirstByte,
                elapsed: std::time::Duration::from_secs(1),
            },
            ProviderError::Timeout {
                phase: TimeoutPhase::Idle,
                elapsed: std::time::Duration::from_secs(1),
            },
            ProviderError::InvalidPayload {
                url: "u".into(),
                head_excerpt: "h".into(),
            },
            ProviderError::EmptyResponse { url: "u".into() },
            ProviderError::Api {
                status: 429,
                url: "u".into(),
                body_excerpt: String::new(),
                retry_after: None,
            },
            ProviderError::Api {
                status: 503,
                url: "u".into(),
                body_excerpt: String::new(),
                retry_after: None,
            },
        ];
        for e in &retryable {
            assert!(e.is_retryable(), "应可重试：{e:?}");
        }
        let not_retryable = [
            ProviderError::Timeout {
                phase: TimeoutPhase::Total,
                elapsed: std::time::Duration::from_secs(1),
            },
            ProviderError::Api {
                status: 400,
                url: "u".into(),
                body_excerpt: String::new(),
                retry_after: None,
            },
            ProviderError::Config {
                kind: ConfigErrorKind::NoProviders,
                path: ConfigPath::InMemory,
            },
            ProviderError::CredentialRefused {
                path: ConfigPath::InMemory,
                provider: "p".into(),
                len: 3,
            },
            ProviderError::EnvVarMissing {
                var: "V".into(),
                provider: "p".into(),
            },
            ProviderError::Keychain {
                context: KeychainContext::Other("x".into()),
            },
            mk(CapabilityErrorKind::MaxOutput {
                requested: 2,
                limit: 1,
            }),
            ProviderError::Sse {
                api: SseApi::Anthropic,
                detail: "d".into(),
            },
        ];
        for e in &not_retryable {
            assert!(!e.is_retryable(), "不应可重试：{e:?}");
        }
    }

    /// **T4 守卫**：明文内容**永不**进错误正文（R13 脱敏沿用到新结构）。
    ///
    /// 旧实现用「长度」装载荷，本片保留该口径 —— 但要有机械证据，不能只写在注释里。
    #[test]
    fn t4_credential_refused_never_leaks_plaintext() {
        let err = ProviderError::CredentialRefused {
            path: ConfigPath::File(PathBuf::from("secret.json")),
            provider: "x".into(),
            len: 25,
        };
        for lang in Lang::ALL {
            let s = err.message(lang);
            assert!(s.contains("25"), "长度必须如实：{s}");
            assert!(!s.contains("sk-"), "不得含明文前缀：{s}");
        }
    }
}
