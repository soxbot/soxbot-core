//! models.json 加载与选择（Issue #77：M1a 子集 schema + 红线 R13）。
//!
//! 子集 schema（立案裁定 #1/#3/#8）：
//! ```json
//! { "providers": { "<名>": {
//!     "api": "openai-completions" | "anthropic-messages",
//!     "baseUrl": "…",
//!     "apiKey": "$ENV_VAR",            // 选填；缺省 = 无鉴权头；明文 ⇒ 加载即错
//!     "models": { "<id>": { "reasoning": bool, "contextWindow": n, "maxTokens": n,
//!                          "supportsTools": bool,
//!                          "thinkingMode": "budget" | "adaptive",  // 选填；缺省 budget（anthropic 面）
//!                          "images": { "autoResize": bool } } }  // 选填；覆盖全局 config.json
//! } } }
//! ```
//! 未知键容忍（前向兼容）；未知 api/provider/model 明确报错。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::error::{ConfigErrorKind, ConfigPath, ProviderError};

/// api 形态（§4.5：M1a 仅两种）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Api {
    /// OpenAI chat/completions 兼容（云 + 本地 llama.cpp server）。
    OpenAiCompletions,
    /// Anthropic messages API。
    AnthropicMessages,
    /// Azure OpenAI（`{base}/openai/deployments/{model}/...` + `api-key` 头；
    /// wire 体与 OpenAI 同构 ⇒ SSE 解析复用 openai 路径。#176 T3）。
    AzureOpenai,
    /// AWS Bedrock（#176 T3 后续批次：SigV4 签名链未实现，加载期 fail-loud）。
    Bedrock,
    /// Google Vertex AI（#176 T3 后续批次：OAuth2 JWT 签名链未实现，加载期 fail-loud）。
    Vertex,
    /// OpenAI Responses API（ChatGPT 订阅 OAuth 后端；`POST {base}/responses`）。
    OpenAiResponses,
    /// Google Code Assist（Gemini 订阅 OAuth 后端；`POST {base}/v1internal:streamGenerateContent`）。
    GeminiCodeAssist,
}

impl Api {
    /// 解析 wire 名（`models.json` 的 `api` 字段；未知值 ⇒ None 由加载层 fail-loud）。
    ///
    /// `pub`：`provider::catalog` 要用它判断目录里的 `api` 是否可用；
    /// `cli::onboard` 导入转换也要用它校验 pi/opencode 里的 api 形态。
    pub fn parse(s: &str) -> Option<Api> {
        match s {
            "openai-completions" => Some(Api::OpenAiCompletions),
            "anthropic-messages" => Some(Api::AnthropicMessages),
            "azure-openai" => Some(Api::AzureOpenai),
            "bedrock" => Some(Api::Bedrock),
            "vertex" => Some(Api::Vertex),
            "openai-responses" => Some(Api::OpenAiResponses),
            "gemini-code-assist" => Some(Api::GeminiCodeAssist),
            _ => None,
        }
    }

    /// 是否已实现传输层（`models.json` 加载期判定：未实现的 api ⇒ 显式报错，
    /// 不静默当作其他类型。#176 T3：bedrock/vertex 登记「签名链后续批次」）。
    #[must_use]
    pub fn implemented(self) -> bool {
        !matches!(self, Api::Bedrock | Api::Vertex)
    }

    /// wire/诊断用的规范字符串（`parse` 的逆；与 models.json 键名同形）。
    #[must_use]
    pub fn api_str(self) -> &'static str {
        match self {
            Api::OpenAiCompletions => "openai-completions",
            Api::AnthropicMessages => "anthropic-messages",
            Api::AzureOpenai => "azure-openai",
            Api::Bedrock => "bedrock",
            Api::Vertex => "vertex",
            Api::OpenAiResponses => "openai-responses",
            Api::GeminiCodeAssist => "gemini-code-assist",
        }
    }
}

/// 单个模型的能力声明（立案裁定 #3）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDef {
    /// 展示名（选填；仅 `/model` 等界面用）。
    pub name: Option<String>,
    /// 是否支持推理输出（TC-AC4-4/5 校验用）。
    pub reasoning: bool,
    /// 上下文窗口（token）。
    pub context_window: u64,
    /// 单次最大输出 token。
    pub max_tokens: u64,
    /// 是否支持工具调用（选填默认 true；缺失字段时由 Deserialize 补默认）。
    pub supports_tools: bool,
    /// **每模型覆盖**：是否允许自动降采样（#131 T3.3；`images.autoResize`）。
    /// `None` ⇒ 继承 `config.json` 的 `images.autoResize`。
    pub image_auto_resize: Option<bool>,
    /// **能力序**（#151 D3①；选填）：用户声明的事实，本仓不猜。
    /// 已声明 ⇒ 顾问配对校验（顾问 < 主 ⇒ 拒挂载+警告）；未声明 ⇒ 不拦、如实显示「未声明能力序」。
    pub rank: Option<u32>,
    /// anthropic 思考协议（`thinkingMode`；选填，缺省 `budget` = 老行为零变化）。
    /// 模型声明的事实，本仓不按模型名猜；非法值 ⇒ 加载期 fail-loud。
    pub thinking_mode: super::thinking::ThinkingMode,
    /// 模型角色（#211 系 / decision-model 方案 D1；选填缺省 `Execution`）。
    /// `Decision` = 决策面模型（意图路由 / 审批辅助等判定型消费面专用）；
    /// 装配 decision 消费面时校验此标记（S3 fail-open：未标 ⇒ warning+禁用，不拦加载）。
    pub role: ModelRole,
}

impl ModelDef {
    /// 解析生效值：**每模型 > 全局 > 缺省 true**（#131 T3.3）。
    #[must_use]
    pub fn image_auto_resize_or(&self, global: bool) -> bool {
        self.image_auto_resize.unwrap_or(global)
    }
}

/// 模型角色（decision-model 方案 D1）：声明该模型服务哪类消费面。
/// 缺省 = `Execution`（执行面，与既有全部模型零迁移）；未知值 fail-loud。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModelRole {
    /// 执行面：chat / 工具轮 / compact（现役全部模型的隐式角色）。
    #[default]
    Execution,
    /// 决策面：意图路由、审批辅助等判定型消费面（jev / qwen-decision 等）。
    Decision,
}

impl ModelRole {
    /// 解析（选填缺省 Execution；未知值返回 None 由加载层 fail-loud）。
    #[must_use]
    pub fn parse(s: &str) -> Option<ModelRole> {
        match s {
            "execution" => Some(ModelRole::Execution),
            "decision" => Some(ModelRole::Decision),
            _ => None,
        }
    }

    /// wire/诊断用规范字符串（`parse` 的逆；与 models.json 键值同形）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ModelRole::Execution => "execution",
            ModelRole::Decision => "decision",
        }
    }
}

/// provider 级配置（api + baseUrl + 凭据引用 + 模型表）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub api: Api,
    pub base_url: String,
    /// `$ENV_VAR` 引用原文（None = 无鉴权）；**明文在加载阶段即被拒绝**。
    pub api_key_ref: Option<String>,
    /// Azure OpenAI 专有：API 版本（`api-version` 查询参数；仅 `azure-openai` 使用）。
    pub api_version: Option<String>,
    /// **S2（plan-onboard D8）**：非 `$ENV` 的认证方式（目前只有 OAuth）。
    ///
    /// token 本体**不进 models.json**（R13）：这里只放「去哪找」——`account` 是凭据存储里的
    /// 条目名（service = [`SERVICE_DEFAULT`]）。与 `api_key_ref` 互斥（同时给 ⇒ 加载期报错）。
    pub auth: Option<AuthKind>,
    pub models: BTreeMap<String, ModelDef>,
}

/// provider 的认证方式（`models.json` 的 `auth` 字段；D8）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthKind {
    /// OAuth：token 存凭据存储（`service = soxbot`, `account = <account>`）。
    ///
    /// 该条目里存的是「可直接作 Bearer 用的 access token」——刷新由写入方负责
    /// （S4 的 OAuth 引擎）；运行期只读一次，不做刷新。
    OAuth { account: String },
}

impl AuthKind {
    /// 凭据存储里的条目名（account）。
    #[must_use]
    pub fn account(&self) -> &str {
        match self {
            AuthKind::OAuth { account } => account,
        }
    }
}

/// models.json 根。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelsConfig {
    pub providers: BTreeMap<String, Provider>,
}

// —— serde 形状（camelCase；内部标签小写） ——

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")] // 未知键默认容忍（前向兼容；deny_unknown_fields 不启用）
struct ProviderDe {
    api: String,
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    api_key: Option<String>,
    /// Azure OpenAI 专有（`api-version` 查询参数；其他 api 携带 ⇒ 容忍，忽略）。
    #[serde(default)]
    api_version: Option<String>,
    /// **S2（D8）**：非 `$ENV` 的认证方式；未知 `kind` ⇒ 忽略（前向兼容）。
    #[serde(default)]
    auth: Option<AuthDe>,
    #[serde(default)]
    models: BTreeMap<String, ModelDe>,
}

/// `auth` 字段的 serde 形状（`kind` 为字符串，未知 kind 容忍 ⇒ 前向兼容）。
#[derive(Deserialize)]
struct AuthDe {
    kind: String,
    #[serde(default)]
    account: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelDe {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    reasoning: bool,
    context_window: u64,
    max_tokens: u64,
    #[serde(default = "default_true")]
    supports_tools: bool,
    /// 选填；`images.autoResize` 覆盖全局（#131 T3.3）。
    #[serde(default)]
    images: Option<ImagesDe>,
    /// **能力序**（#151 D3①；选填；未知键容忍已有 ⇒ 旧文件零迁移）。
    #[serde(default)]
    rank: Option<u32>,
    /// 选填：`budget`（缺省）| `adaptive`。
    #[serde(default)]
    thinking_mode: Option<String>,
    /// 选填：`execution`（缺省）| `decision`（decision-model D1）。
    #[serde(default)]
    role: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImagesDe {
    #[serde(default)]
    auto_resize: Option<bool>,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelsConfigDe {
    #[serde(default)]
    providers: BTreeMap<String, ProviderDe>,
}

/// `baseUrl` scheme 校验（S7 单一判定点）。
///
/// 规则（`localhost` / `127.0.0.1` / `::1` / `[::1]` 例外，供本地 mock 与自托管模型）：
/// - 可解析且 scheme == `https` ⇒ 通过；
/// - **本地** host ⇒ 通过（http 也行：不出机器）；
/// - **非本地** http ⇒ [`ConfigErrorKind::InsecureBaseUrl`]（fail-closed）；
/// - 其余不可解析 / 非 http(s) scheme ⇒ [`ConfigErrorKind::MalformedBaseUrl`]（不猜）。
fn validate_base_url_scheme(
    provider: &str,
    base_url: &str,
    path: &Path,
) -> Result<(), ProviderError> {
    let fail = |kind: ConfigErrorKind| ProviderError::Config {
        kind,
        path: ConfigPath::File(path.to_path_buf()),
    };
    // 手写解析（不引 URL 库）：只需 scheme + host 两项，且要**原样**保留 base_url 回显。
    let lower = base_url.trim().to_ascii_lowercase();
    let (scheme, rest) = match lower.split_once("://") {
        Some((s, r)) => (s, r),
        None => {
            return Err(fail(ConfigErrorKind::MalformedBaseUrl {
                provider: provider.to_string(),
                base_url: base_url.to_string(),
            }));
        }
    };
    if scheme != "http" && scheme != "https" {
        return Err(fail(ConfigErrorKind::MalformedBaseUrl {
            provider: provider.to_string(),
            base_url: base_url.to_string(),
        }));
    }
    // host 提取：去掉 userinfo、path/query/fragment，再去掉端口。
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = match authority.rsplit_once('@') {
        Some((_, h)) => h,
        None => authority,
    };
    let host = if host_port.starts_with('[') {
        // IPv6 字面量：`[::1]:8080` ⇒ `[::1]`。
        match host_port.find(']') {
            Some(i) => &host_port[..=i],
            None => host_port,
        }
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Err(fail(ConfigErrorKind::MalformedBaseUrl {
            provider: provider.to_string(),
            base_url: base_url.to_string(),
        }));
    }
    if scheme == "https" || is_local_host(host) {
        return Ok(());
    }
    Err(fail(ConfigErrorKind::InsecureBaseUrl {
        provider: provider.to_string(),
        base_url: base_url.to_string(),
    }))
}

/// 是否是本机地址（http 也安全：不出机器）。
///
/// 覆盖 `localhost`（含 `*.localhost`）、`127.0.0.0/8`、IPv6 回环 `::1` / `[::1]`。
fn is_local_host(host: &str) -> bool {
    let h = host.trim_matches(|c| c == '[' || c == ']');
    if h == "localhost" || h.ends_with(".localhost") || h == "::1" {
        return true;
    }
    // 127.0.0.0/8：首段是 127 即视为本机（覆盖 127.0.0.1 / 127.1.2.3 等写法）。
    match h.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.is_loopback(),
        Err(_) => false,
    }
}

impl ModelsConfig {
    /// 从文件加载并校验（R13 fail-closed：`apiKey` 非 `$` 引用即错）。
    pub fn load(path: &Path) -> Result<ModelsConfig, ProviderError> {
        let raw = std::fs::read_to_string(path).map_err(|e| ProviderError::Config {
            kind: ConfigErrorKind::Read(e.to_string()),
            path: ConfigPath::File(path.to_path_buf()),
        })?;
        Self::parse(&raw, path)
    }

    /// 从字符串解析并校验（测试友好；`path` 仅用于错误定位）。
    pub fn parse(raw: &str, path: &Path) -> Result<ModelsConfig, ProviderError> {
        let de: ModelsConfigDe = serde_json::from_str(raw).map_err(|e| ProviderError::Config {
            kind: ConfigErrorKind::JsonParse(e.to_string()),
            path: ConfigPath::File(path.to_path_buf()),
        })?;
        let mut providers = BTreeMap::new();
        for (name, p) in de.providers {
            let api = Api::parse(&p.api).ok_or_else(|| ProviderError::Config {
                kind: ConfigErrorKind::UnsupportedApi {
                    provider: name.clone(),
                    api: p.api.clone(),
                },
                path: ConfigPath::File(path.to_path_buf()),
            })?;
            if p.base_url.is_empty() {
                return Err(ProviderError::Config {
                    kind: ConfigErrorKind::MissingBaseUrl {
                        provider: name.clone(),
                    },
                    path: ConfigPath::File(path.to_path_buf()),
                });
            }
            // #176 T3：Azure OpenAI 必须显式声明 `apiVersion`（fail-loud，缺省不猜）。
            if api == Api::AzureOpenai
                && p.api_version
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .is_none()
            {
                return Err(ProviderError::Config {
                    kind: ConfigErrorKind::MissingApiVersion {
                        provider: name.clone(),
                    },
                    path: ConfigPath::File(path.to_path_buf()),
                });
            }
            // #176 T3 分批裁定：bedrock/vertex 签名链未实现 ⇒ 加载期 fail-loud
            // （不静默当其他类型跑；AC-2 由 Azure 端到端达标，bedrock/vertex 留证待后续批次）。
            if !api.implemented() {
                return Err(ProviderError::Config {
                    kind: ConfigErrorKind::ApiNotImplemented {
                        provider: name.clone(),
                        api: p.api.clone(),
                    },
                    path: ConfigPath::File(path.to_path_buf()),
                });
            }
            // 红线 R13：apiKey 只接受 `$ENV_VAR` 引用；其余一律拒绝（fail-closed）。
            let api_key_ref = match &p.api_key {
                None => None,
                Some(s) if s.len() > 1 && s.starts_with('$') => Some(s.clone()),
                Some(s) => {
                    return Err(ProviderError::CredentialRefused {
                        path: ConfigPath::File(path.to_path_buf()),
                        provider: name.clone(),
                        len: s.len(),
                    });
                }
            };
            // **S2（D8）**：`auth` 字段——目前只有 `kind: "oauth"`（account 必填）。
            // 未知 kind 容忍（前向兼容）；oauth 缺 account ⇒ fail-loud。
            // 与 `apiKey` 互斥：同时给会「两套凭据谁生效」说不清 ⇒ 加载期拒绝。
            let auth = match &p.auth {
                None => None,
                Some(a) if a.kind == "oauth" => {
                    let account = a
                        .account
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| ProviderError::Config {
                            kind: ConfigErrorKind::AuthMissingAccount {
                                provider: name.clone(),
                            },
                            path: ConfigPath::File(path.to_path_buf()),
                        })?;
                    if api_key_ref.is_some() {
                        return Err(ProviderError::Config {
                            kind: ConfigErrorKind::AuthConflict {
                                provider: name.clone(),
                            },
                            path: ConfigPath::File(path.to_path_buf()),
                        });
                    }
                    Some(AuthKind::OAuth {
                        account: account.to_string(),
                    })
                }
                Some(_) => None, // 未知 kind：前向兼容，忽略
            };
            if p.models.is_empty() {
                return Err(ProviderError::Config {
                    kind: ConfigErrorKind::NoModels {
                        provider: name.clone(),
                    },
                    path: ConfigPath::File(path.to_path_buf()),
                });
            }
            let provider = Provider {
                api,
                base_url: p.base_url,
                api_key_ref,
                auth,
                // #176 T3：apiVersion 仅 azure-openai 语义生效；其他 api 携带 ⇒ 忽略
                // （前向兼容，与未知键容忍同风格）。评审 m-A4：值先 trim 再判空。
                api_version: if api == Api::AzureOpenai {
                    p.api_version
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                } else {
                    None
                },
                models: {
                    let mut out = BTreeMap::new();
                    for (id, m) in p.models {
                        // thinkingMode：缺省 = budget（老行为）；非法值 fail-loud（不静默回退）。
                        let thinking_mode = match m.thinking_mode.as_deref() {
                            None => super::thinking::ThinkingMode::Budget,
                            Some(raw) => match super::thinking::ThinkingMode::parse(raw) {
                                Some(mode) => mode,
                                None => {
                                    return Err(ProviderError::Config {
                                        kind: ConfigErrorKind::InvalidThinkingMode {
                                            provider: name.clone(),
                                            model: id.clone(),
                                            value: raw.to_string(),
                                        },
                                        path: ConfigPath::File(path.to_path_buf()),
                                    });
                                }
                            },
                        };
                        let role = match m.role.as_deref() {
                            None => ModelRole::default(),
                            Some(raw) => match ModelRole::parse(raw) {
                                Some(r) => r,
                                None => {
                                    return Err(ProviderError::Config {
                                        kind: ConfigErrorKind::InvalidRole {
                                            provider: name.clone(),
                                            model: id.clone(),
                                            value: raw.to_string(),
                                        },
                                        path: ConfigPath::File(path.to_path_buf()),
                                    });
                                }
                            },
                        };
                        out.insert(
                            id,
                            ModelDef {
                                name: m.name,
                                reasoning: m.reasoning,
                                context_window: m.context_window,
                                max_tokens: m.max_tokens,
                                supports_tools: m.supports_tools,
                                image_auto_resize: m.images.as_ref().and_then(|i| i.auto_resize),
                                rank: m.rank,
                                thinking_mode,
                                role,
                            },
                        );
                    }
                    out
                },
            };
            // **S7**（`plan-longrun-stability`）：`baseUrl` 必须 https（本地例外）。
            //
            // 放在 provider 条目构造**之后**：其余校验（api / baseUrl 非空 /
            // apiVersion / 凭据 / models）保持既有的报错优先级与文案，本项是
            // **追加的安全闸门**，不打乱既有诊断顺序。
            //
            // 为什么必须拦：非 https 时 API key 放在请求头、prompt 与模型响应全在
            // 明文里过网——中转平台与链路上的任何一跳都能看全。这是「本地模型
            // 之外的 http 一律拒启」的机械判据，不靠业主记得改配置。
            validate_base_url_scheme(&name, &provider.base_url, path)?;
            providers.insert(name, provider);
        }
        if providers.is_empty() {
            return Err(ProviderError::Config {
                kind: ConfigErrorKind::NoProviders,
                path: ConfigPath::File(path.to_path_buf()),
            });
        }
        Ok(ModelsConfig { providers })
    }

    /// 选择 provider+model 并解析凭据（立案裁定 #7：env 闭包注入，测试零竞态）。
    /// M1a 原签名（无 keychain——行为零变化；C-1 回退链仅在有 store 时启用）。
    pub fn select(
        &self,
        provider: &str,
        model: &str,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<SelectedModel, ProviderError> {
        self.select_with_store(provider, model, env, None)
    }

    /// #101-T3（C-1）：`$NAME` 解析顺序 **ENV > keychain**（同名回退，M1a 语义不回退）。
    /// keychain **不可用 fail-loud**（Err 向上）；条目缺失视为回退链末位。
    pub fn select_with_store(
        &self,
        provider: &str,
        model: &str,
        env: &dyn Fn(&str) -> Option<String>,
        store: Option<&dyn crate::provider::keychain::CredentialStore>,
    ) -> Result<SelectedModel, ProviderError> {
        let mut oauth_extra: Option<OAuthExtra> = None;
        let p = self
            .providers
            .get(provider)
            .ok_or_else(|| ProviderError::Config {
                kind: ConfigErrorKind::UnknownProvider {
                    provider: provider.to_string(),
                    available: self.providers.keys().cloned().collect(),
                },
                path: ConfigPath::InMemory,
            })?;
        let m = p.models.get(model).ok_or_else(|| ProviderError::Config {
            kind: ConfigErrorKind::UnknownModel {
                provider: provider.to_string(),
                model: model.to_string(),
                available: p.models.keys().cloned().collect(),
            },
            path: ConfigPath::InMemory,
        })?;
        let api_key = match &p.api_key_ref {
            None => match &p.auth {
                // **S2（D8）**：`auth: {kind:"oauth", account}` ⇒ 从凭据存储读（service = soxbot）。
                // 无 store ⇒ fail-loud（不能假装无鉴权）；条目缺失 ⇒ EnvVarMissing 同款错误。
                Some(auth) => {
                    let account = auth.account();
                    let Some(kc) = store else {
                        return Err(ProviderError::EnvVarMissing {
                            var: account.to_string(),
                            provider: provider.to_string(),
                        });
                    };
                    match kc.get(crate::provider::keychain::SERVICE_DEFAULT, account) {
                        // **S4（D8）**：凭据存储里存的是 `StoredOAuthToken` JSON（access + refresh + exp）
                        // 或裸 token 串；这里只取 `access_token` 作 Bearer。
                        Ok(Some(v)) if !v.is_empty() => {
                            let tok = super::oauth::StoredOAuthToken::decode(&v);
                            oauth_extra = match (&tok.account_id, &tok.project) {
                                (None, None) => None,
                                (a, p) => Some(OAuthExtra {
                                    account_id: a.clone(),
                                    project: p.clone(),
                                }),
                            };
                            if tok.access_token.is_empty() {
                                None
                            } else {
                                Some(tok.access_token)
                            }
                        }
                        Ok(_) => {
                            return Err(ProviderError::EnvVarMissing {
                                var: account.to_string(),
                                provider: provider.to_string(),
                            });
                        }
                        Err(e) => {
                            return Err(ProviderError::Keychain {
                                context: super::error::KeychainContext::Lookup {
                                    var: account.to_string(),
                                    provider: provider.to_string(),
                                    reason: Box::new(e),
                                },
                            });
                        }
                    }
                }
                None => None,
            },
            Some(r) => {
                let var = r.trim_start_matches('$');
                // C-1：ENV 非空命中即用（M1a 语义）；空值/缺失 ⇒ keychain 回退（有 store 时）。
                let from_env = env(var).filter(|v| !v.is_empty());
                let resolved = match from_env {
                    Some(v) => Some(v),
                    None => match store {
                        None => None,
                        Some(kc) => match kc.get(crate::provider::keychain::SERVICE_DEFAULT, var) {
                            // 同一存储可能被 OAuth 流程写过 `StoredOAuthToken` JSON ⇒ 取 access_token。
                            Ok(found) => found
                                .map(|v| super::oauth::StoredOAuthToken::decode(&v).access_token)
                                .filter(|v| !v.is_empty()),
                            Err(e) => {
                                return Err(ProviderError::Keychain {
                                    context: super::error::KeychainContext::Lookup {
                                        var: var.to_string(),
                                        provider: provider.to_string(),
                                        reason: Box::new(e),
                                    },
                                });
                            }
                        },
                    },
                };
                Some(resolved.ok_or_else(|| ProviderError::EnvVarMissing {
                    var: var.to_string(),
                    provider: provider.to_string(),
                })?)
            }
        };
        Ok(SelectedModel {
            provider: provider.to_string(),
            model: model.to_string(),
            api: p.api,
            base_url: p.base_url.clone(),
            api_version: p.api_version.clone(),
            api_key,
            oauth_extra,
            caps: m.clone(),
        })
    }
}

/// 选择结果（含已解析凭据与能力）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedModel {
    pub provider: String,
    pub model: String,
    pub api: Api,
    pub base_url: String,
    /// Azure OpenAI 专有：API 版本（`api-version` 查询参数；仅 `azure-openai` 使用）。
    pub api_version: Option<String>,
    /// 已解析的明文 key（仅存在于内存；**禁止写日志/落盘**）。
    pub api_key: Option<String>,
    /// OAuth 后端的附加标识（ChatGPT 的 `chatgpt-account-id` / Code Assist 的 project）。
    /// 非 OAuth 后端为 `None`。
    pub oauth_extra: Option<OAuthExtra>,
    pub caps: ModelDef,
}

/// OAuth 后端的附加标识（进请求头 / 请求体，**不是凭据**）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OAuthExtra {
    /// ChatGPT：`chatgpt-account-id` 请求头。
    pub account_id: Option<String>,
    /// Code Assist：`cloudaicompanionProject` 请求体字段。
    pub project: Option<String>,
}

/// 默认 models.json 路径（立案裁定 #8：`~/.soxbot/models.json`）。
pub fn default_models_path(home: &Path) -> PathBuf {
    home.join(".soxbot").join("models.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::keychain::{
        CredentialStore, KeychainError, MemoryKeychain, SERVICE_DEFAULT, SecurityFailure,
    };

    /// TC-C2-2（#101 AC-2/C-1）：ENV > keychain 优先级 + fail-loud + M1a 零变化。
    #[test]
    fn tc_c2_2_env_over_keychain_priority() {
        let cfg = parse_ok(VALID);
        let kc = MemoryKeychain::new();
        kc.set(SERVICE_DEFAULT, "JINGYUAN_KEY", "kc-secret")
            .unwrap();
        // a) ENV 命中 ⇒ keychain 不可见（C-1 优先级）。
        let env = env_of(&[("JINGYUAN_KEY", "env-secret")]);
        let sel = cfg
            .select_with_store("jingyuan", "glm-5.3", &env, Some(&kc))
            .expect("ENV 命中");
        assert_eq!(sel.api_key.as_deref(), Some("env-secret"));
        // b) ENV 缺 ⇒ keychain 回退。
        let env_empty = env_of(&[]);
        let sel2 = cfg
            .select_with_store("jingyuan", "glm-5.3", &env_empty, Some(&kc))
            .expect("keychain 回退");
        assert_eq!(sel2.api_key.as_deref(), Some("kc-secret"));
        // c) 双缺 ⇒ EnvVarMissing。
        let kc_blank = MemoryKeychain::new();
        let e = cfg
            .select_with_store("jingyuan", "glm-5.3", &env_empty, Some(&kc_blank))
            .unwrap_err();
        assert!(matches!(e, ProviderError::EnvVarMissing { .. }));
        // d) keychain 不可用 ⇒ fail-loud（Keychain 变体，不静默降级）。
        struct LockedStore;
        impl CredentialStore for LockedStore {
            fn get(&self, _s: &str, _a: &str) -> Result<Option<String>, KeychainError> {
                Err(KeychainError::Security(SecurityFailure::Spawn(
                    "keychain locked（模拟）".into(),
                )))
            }
            fn set(&self, _s: &str, _a: &str, _p: &str) -> Result<(), KeychainError> {
                Err(KeychainError::Security(SecurityFailure::Signaled))
            }
            fn delete(&self, _s: &str, _a: &str) -> Result<(), KeychainError> {
                Err(KeychainError::Security(SecurityFailure::Signaled))
            }
        }
        let e2 = cfg
            .select_with_store("jingyuan", "glm-5.3", &env_empty, Some(&LockedStore))
            .unwrap_err();
        assert!(matches!(e2, ProviderError::Keychain { .. }), "{e2:?}");
        // e) 原 select() 签名（无 store）⇒ M1a 行为零变化。
        let e3 = cfg.select("jingyuan", "glm-5.3", &env_empty).unwrap_err();
        assert!(matches!(e3, ProviderError::EnvVarMissing { .. }));
    }

    fn parse_ok(json: &str) -> ModelsConfig {
        ModelsConfig::parse(json, Path::new("test.json")).expect("解析应成功")
    }

    fn env_of(map: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k: &str| {
            map.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    const VALID: &str = r#"{
        "providers": {
            "jingyuan": {
                "api": "openai-completions",
                "baseUrl": "https://api.example.com",
                "apiKey": "$JINGYUAN_KEY",
                "models": { "glm-5.3": { "reasoning": true, "contextWindow": 200000, "maxTokens": 8192 } }
            },
            "llamacpp": {
                "api": "openai-completions",
                "baseUrl": "http://127.0.0.1:8080",
                "models": { "local": { "reasoning": false, "contextWindow": 32768, "maxTokens": 4096 } }
            },
            "claude": {
                "api": "anthropic-messages",
                "baseUrl": "https://api.anthropic.com",
                "apiKey": "$ANTHROPIC_KEY",
                "models": { "sonnet": { "reasoning": true, "contextWindow": 200000, "maxTokens": 64000, "supportsTools": false } }
            }
        },
        "unknownTopLevel": 123
    }"#;

    /// 合法加载：三种形态（带 key / 无 key / anthropic）共存；未知键容忍。
    #[test]
    fn loads_valid_config_with_three_provider_shapes() {
        let cfg = parse_ok(VALID);
        assert_eq!(cfg.providers.len(), 3);
        let sel = cfg
            .select(
                "jingyuan",
                "glm-5.3",
                &env_of(&[("JINGYUAN_KEY", "sk-test")]),
            )
            .expect("选择");
        assert_eq!(sel.api, Api::OpenAiCompletions);
        assert_eq!(sel.api_key.as_deref(), Some("sk-test"));
        assert!(sel.caps.reasoning);
        // supportsTools 缺省 = true（立案裁定 #3）。
        assert!(sel.caps.supports_tools);
        let local = cfg
            .select("llamacpp", "local", &|_| None)
            .expect("无 key 可选");
        assert!(local.api_key.is_none(), "缺 apiKey = 无鉴权");
        let cl = cfg
            .select("claude", "sonnet", &env_of(&[("ANTHROPIC_KEY", "k")]))
            .expect("claude");
        assert_eq!(cl.api, Api::AnthropicMessages);
        assert!(!cl.caps.supports_tools, "显式 false 必须生效");
    }

    /// decision-model D1/S1：role 解析——缺省 Execution、显式 decision 生效、非法值 fail-loud。
    #[test]
    fn role_field_defaults_execution_and_rejects_unknown() {
        // a) 缺省 = Execution（零迁移）。
        let cfg = parse_ok(VALID);
        let sel = cfg
            .select(
                "jingyuan",
                "glm-5.3",
                &env_of(&[("JINGYUAN_KEY", "sk-test")]),
            )
            .expect("缺省 role");
        assert_eq!(sel.caps.role, ModelRole::Execution);
        // b) 显式 "decision" 生效。
        let json = r#"{
            "providers": { "jingyuan": {
                "api": "openai-completions",
                "baseUrl": "https://api.example.com",
                "apiKey": "$JINGYUAN_KEY",
                "models": { "jev-latest": { "reasoning": false, "contextWindow": 32768, "maxTokens": 4096, "role": "decision" } }
            } }
        }"#;
        let cfg = parse_ok(json);
        let sel = cfg
            .select(
                "jingyuan",
                "jev-latest",
                &env_of(&[("JINGYUAN_KEY", "sk-test")]),
            )
            .expect("decision 模型");
        assert_eq!(sel.caps.role, ModelRole::Decision);
        // c) 非法值 fail-loud（不静默回退，与 thinkingMode 同风格）。
        let bad = r#"{
            "providers": { "jingyuan": {
                "api": "openai-completions",
                "baseUrl": "https://api.example.com",
                "models": { "m": { "reasoning": false, "contextWindow": 32768, "maxTokens": 4096, "role": "judge" } }
            } }
        }"#;
        let err = ModelsConfig::parse(bad, Path::new("test.json")).unwrap_err();
        assert!(
            matches!(
                err,
                ProviderError::Config {
                    kind: ConfigErrorKind::InvalidRole { .. },
                    ..
                }
            ),
            "非法 role 必须 InvalidRole，实际：{err:?}"
        );
    }

    /// 红线 R13：apiKey 非 `$ENV` 形式（明文）⇒ CredentialRefused，加载即拒绝。
    #[test]
    fn plaintext_api_key_is_refused_fail_closed() {
        let json = r#"{
            "providers": { "x": {
                "api": "openai-completions",
                "baseUrl": "https://api.example.com",
                "apiKey": "sk-plaintext-0123456789abcdef",
                "models": { "m": { "reasoning": false, "contextWindow": 1, "maxTokens": 1 } }
            } }
        }"#;
        let err = ModelsConfig::parse(json, Path::new("secret.json")).expect_err("明文必须拒绝");
        assert!(
            matches!(err, ProviderError::CredentialRefused { .. }),
            "{err:?}"
        );
        let msg = err.to_string();
        assert!(msg.contains("R13") && msg.contains("$ENV_VAR"), "{msg}");
        // 明文内容不得出现在错误信息里（一个字节都不泄漏）。
        assert!(!msg.contains("sk-plaintext"), "错误信息不得含明文：{msg}");
    }

    /// `$ENV` 引用：解析成功 / 变量缺失 ⇒ EnvVarMissing（含变量名与 provider）。
    #[test]
    fn env_ref_resolution_and_missing_var() {
        let cfg = parse_ok(VALID);
        let ok = cfg
            .select("jingyuan", "glm-5.3", &env_of(&[("JINGYUAN_KEY", "v")]))
            .expect("已设置");
        assert_eq!(ok.api_key.as_deref(), Some("v"));
        let err = cfg
            .select("jingyuan", "glm-5.3", &env_of(&[]))
            .expect_err("缺失必须报错");
        assert!(
            matches!(err, ProviderError::EnvVarMissing { ref var, .. } if var == "JINGYUAN_KEY"),
            "{err:?}"
        );
        // 空字符串 = 未设置（避免「设置了但为空」静默发空 Bearer）。
        let err = cfg
            .select("jingyuan", "glm-5.3", &env_of(&[("JINGYUAN_KEY", "")]))
            .expect_err("空值必须报错");
        assert!(
            matches!(err, ProviderError::EnvVarMissing { .. }),
            "{err:?}"
        );
    }

    /// 未知 api / 未知 provider / 未知 model / 空 providers ⇒ Config 错误且可操作。
    #[test]
    fn unknown_entities_fail_with_actionable_messages() {
        let bad_api = r#"{ "providers": { "x": { "api": "gemini", "baseUrl": "http://x", "models": { "m": { "contextWindow": 1, "maxTokens": 1 } } } } }"#;
        let err = ModelsConfig::parse(bad_api, Path::new("t.json")).expect_err("未知 api");
        let msg = err.to_string();
        assert!(
            msg.contains("gemini") && msg.contains("openai-completions"),
            "{msg}"
        );

        let cfg = parse_ok(VALID);
        let err = cfg
            .select("nope", "m", &|_| None)
            .expect_err("未知 provider");
        assert!(
            err.to_string().contains("jingyuan"),
            "报错必须列出可用项：{err}"
        );
        let err = cfg
            .select("jingyuan", "nope", &|_| None)
            .expect_err("未知 model");
        assert!(
            err.to_string().contains("glm-5.3"),
            "报错必须列出可用项：{err}"
        );

        let empty = r#"{ "providers": {} }"#;
        let err = ModelsConfig::parse(empty, Path::new("t.json")).expect_err("空 providers");
        assert!(err.to_string().contains("没有 providers"), "{err}");

        let no_models =
            r#"{ "providers": { "x": { "api": "openai-completions", "baseUrl": "http://x" } } }"#;
        let err = ModelsConfig::parse(no_models, Path::new("t.json")).expect_err("无 models");
        assert!(
            err.to_string().contains("没有 models") || err.to_string().contains("models"),
            "{err}"
        );
    }

    /// 坏 JSON / 缺 baseUrl ⇒ Config 错误；默认路径 helper。
    #[test]
    fn bad_json_and_default_path() {
        let err = ModelsConfig::parse("{oops", Path::new("t.json")).expect_err("坏 JSON");
        assert!(matches!(err, ProviderError::Config { .. }), "{err:?}");
        let no_base = r#"{ "providers": { "x": { "api": "openai-completions", "models": { "m": { "contextWindow": 1, "maxTokens": 1 } } } } }"#;
        let err = ModelsConfig::parse(no_base, Path::new("t.json")).expect_err("缺 baseUrl");
        assert!(err.to_string().contains("baseUrl"), "{err}");
        assert_eq!(
            default_models_path(Path::new("/home/u")),
            PathBuf::from("/home/u/.soxbot/models.json")
        );
    }

    /// #131 T3.3：每模型 `images.autoResize` 覆盖全局（解析 + 优先级）。
    #[test]
    fn t131_per_model_image_auto_resize_override() {
        let raw = r#"{ "providers": { "p": {
            "api": "openai-completions", "baseUrl": "https://x.example",
            "models": {
                "off": { "reasoning": false, "contextWindow": 1000, "maxTokens": 10,
                         "images": { "autoResize": false } },
                "on":  { "reasoning": false, "contextWindow": 1000, "maxTokens": 10,
                         "images": { "autoResize": true } },
                "inherit": { "reasoning": false, "contextWindow": 1000, "maxTokens": 10 }
            } } } }"#;
        let c = ModelsConfig::parse(raw, Path::new("models.json")).expect("解析");
        let models = &c.providers["p"].models;
        // 每模型 > 全局
        assert!(!models["off"].image_auto_resize_or(true), "显式关 ⇒ 关");
        assert!(models["on"].image_auto_resize_or(false), "显式开 ⇒ 开");
        // 未声明 ⇒ 继承全局（两个方向都测，防「恒等于某常量」）
        assert!(models["inherit"].image_auto_resize_or(true));
        assert!(!models["inherit"].image_auto_resize_or(false));
        assert_eq!(models["inherit"].image_auto_resize, None);
    }

    /// thinkingMode：缺省 = budget（老配置零变化）；adaptive 解析；非法值 fail-loud（不静默回退）。
    #[test]
    fn t_thinking_mode_config_parse() {
        use super::super::thinking::ThinkingMode;
        let raw = r#"{ "providers": { "p": {
            "api": "anthropic-messages", "baseUrl": "https://x.example",
            "models": {
                "legacy":   { "reasoning": true, "contextWindow": 1000, "maxTokens": 10 },
                "adaptive": { "reasoning": true, "contextWindow": 1000, "maxTokens": 10,
                              "thinkingMode": "adaptive" }
            } } } }"#;
        let c = ModelsConfig::parse(raw, Path::new("models.json")).expect("解析");
        let models = &c.providers["p"].models;
        assert_eq!(
            models["legacy"].thinking_mode,
            ThinkingMode::Budget,
            "缺省 = budget"
        );
        assert_eq!(models["adaptive"].thinking_mode, ThinkingMode::Adaptive);

        let bad = r#"{ "providers": { "p": {
            "api": "anthropic-messages", "baseUrl": "https://x.example",
            "models": { "m": { "reasoning": true, "contextWindow": 1000, "maxTokens": 10,
                               "thinkingMode": "auto" } } } } }"#;
        let err = ModelsConfig::parse(bad, Path::new("models.json")).expect_err("非法值必拒");
        let msg = err.to_string();
        assert!(msg.contains("auto") && msg.contains("adaptive"), "{msg}");
    }

    /// #176 T3：azure-openai 解析（apiVersion 必带 fail-loud；api_version 透传 select；
    /// 非 azure provider 携带 apiVersion 容忍忽略；bedrock/vertex 加载期拒）。
    #[test]
    fn t176_azure_config_parse_and_fail_closed() {
        // a) azure 全量：解析成功 + apiVersion 落位。
        let raw = r#"{ "providers": { "az": {
            "api": "azure-openai", "baseUrl": "https://corp.openai.azure.com",
            "apiKey": "$AZURE_KEY", "apiVersion": "2024-10-21",
            "models": { "gpt-4o": { "reasoning": false, "contextWindow": 128000, "maxTokens": 16384 } }
        } } }"#;
        let c = parse_ok(raw);
        assert_eq!(c.providers["az"].api, Api::AzureOpenai);
        assert_eq!(c.providers["az"].api_version.as_deref(), Some("2024-10-21"));
        let sel = c
            .select("az", "gpt-4o", &env_of(&[("AZURE_KEY", "k")]))
            .expect("select");
        assert_eq!(sel.api_version.as_deref(), Some("2024-10-21"));
        // b) azure 缺 apiVersion ⇒ fail-loud（不猜缺省）。
        let raw_no_v = r#"{ "providers": { "az": {
            "api": "azure-openai", "baseUrl": "https://corp.openai.azure.com",
            "apiKey": "$AZURE_KEY",
            "models": { "gpt-4o": { "reasoning": false, "contextWindow": 128000, "maxTokens": 16384 } }
        } } }"#;
        let err = ModelsConfig::parse(raw_no_v, Path::new("t.json")).expect_err("缺 apiVersion");
        assert!(err.to_string().contains("apiVersion"), "{err}");
        // c) 非 azure provider 携带 apiVersion ⇒ 容忍、忽略（前向兼容，未知键风格）。
        let raw_extra = r#"{ "providers": { "p": {
            "api": "openai-completions", "baseUrl": "https://x.example",
            "apiVersion": "ignored",
            "models": { "m": { "reasoning": false, "contextWindow": 1000, "maxTokens": 10 } }
        } } }"#;
        let c2 = parse_ok(raw_extra);
        assert_eq!(c2.providers["p"].api_version, None);
        // d) bedrock/vertex：已识别但未实现 ⇒ 加载期 fail-loud（分批裁定留证）。
        for api_name in ["bedrock", "vertex"] {
            let raw_b = format!(
                r#"{{ "providers": {{ "b": {{
                "api": "{api_name}", "baseUrl": "https://x.example",
                "models": {{ "m": {{ "reasoning": false, "contextWindow": 1000, "maxTokens": 10 }} }}
            }} }} }}"#
            );
            let err = ModelsConfig::parse(&raw_b, Path::new("t.json"))
                .expect_err("未实现 api 必须加载期拒");
            let msg = err.to_string();
            assert!(
                msg.contains("未实现") || msg.contains("not implemented"),
                "{msg}"
            );
        }
    }

    /// **S2（D8）**：`auth: {kind:"oauth", account}` 解析往返 + 凭据经 store 解析。
    #[test]
    fn auth_oauth_parses_and_resolves_from_store() {
        use crate::provider::keychain::MemoryKeychain;
        let raw = r#"{
            "providers": { "p": {
                "api": "openai-completions",
                "baseUrl": "https://api.example.com",
                "auth": { "kind": "oauth", "account": "workbuddy-oauth" },
                "models": { "m": { "reasoning": false, "contextWindow": 1000, "maxTokens": 100 } }
            } }
        }"#;
        let cfg = ModelsConfig::parse(raw, Path::new("t.json")).expect("解析");
        let p = &cfg.providers["p"];
        assert_eq!(p.api_key_ref, None, "auth 与 apiKey 互斥 ⇒ apiKey 为空");
        assert_eq!(
            p.auth,
            Some(AuthKind::OAuth {
                account: "workbuddy-oauth".into()
            })
        );

        // 无 store ⇒ fail-loud（不能假装无鉴权）。
        let err = cfg
            .select("p", "m", &env_of(&[]))
            .expect_err("无 store 必须报错");
        assert!(
            matches!(err, ProviderError::EnvVarMissing { ref var, .. } if var == "workbuddy-oauth"),
            "{err:?}"
        );

        // 有 store 且条目存在 ⇒ api_key 取到 token。
        let kc = MemoryKeychain::new();
        kc.set(
            crate::provider::keychain::SERVICE_DEFAULT,
            "workbuddy-oauth",
            "tok-123",
        )
        .unwrap();
        let sel = cfg
            .select_with_store("p", "m", &env_of(&[]), Some(&kc))
            .expect("有 store 应解析成功");
        assert_eq!(sel.api_key.as_deref(), Some("tok-123"));

        // 有 store 但条目缺失 ⇒ EnvVarMissing（同款缺失语义）。
        let kc_empty = MemoryKeychain::new();
        let err = cfg
            .select_with_store("p", "m", &env_of(&[]), Some(&kc_empty))
            .expect_err("条目缺失必须报错");
        assert!(
            matches!(err, ProviderError::EnvVarMissing { .. }),
            "{err:?}"
        );
    }

    /// **S2（D8）**：auth 与 apiKey 同时声明 ⇒ 加载期拒绝（互斥）。
    /// **C**：`auth: oauth` 的凭据 JSON 里带 `account_id` / `project` ⇒ 落进
    /// `SelectedModel.oauth_extra`（ChatGPT 的 `chatgpt-account-id` / Code Assist 的
    /// `cloudaicompanionProject`）。都不带 ⇒ `None`。
    #[test]
    fn auth_oauth_surfaces_account_id_and_project_into_oauth_extra() {
        use crate::provider::keychain::MemoryKeychain;
        let raw = r#"{
            "providers": { "p": {
                "api": "openai-responses",
                "baseUrl": "https://chatgpt.com/backend-api/codex",
                "auth": { "kind": "oauth", "account": "ACCT" },
                "models": { "m": { "reasoning": false, "contextWindow": 1000, "maxTokens": 100 } }
            } }
        }"#;
        let cfg = ModelsConfig::parse(raw, Path::new("t.json")).expect("解析");
        let kc = MemoryKeychain::new();
        kc.set(
            crate::provider::keychain::SERVICE_DEFAULT,
            "ACCT",
            r#"{"access_token":"at","account_id":"acct-7","project":"proj-3"}"#,
        )
        .unwrap();
        let sel = cfg
            .select_with_store("p", "m", &env_of(&[]), Some(&kc))
            .expect("select");
        assert_eq!(sel.api_key.as_deref(), Some("at"));
        let extra = sel.oauth_extra.expect("oauth_extra");
        assert_eq!(extra.account_id.as_deref(), Some("acct-7"));
        assert_eq!(extra.project.as_deref(), Some("proj-3"));

        // 两类都不带 ⇒ None（不造空 OAuthExtra）。
        let kc2 = MemoryKeychain::new();
        kc2.set(
            crate::provider::keychain::SERVICE_DEFAULT,
            "ACCT",
            r#"{"access_token":"at"}"#,
        )
        .unwrap();
        let sel2 = cfg
            .select_with_store("p", "m", &env_of(&[]), Some(&kc2))
            .expect("select 2");
        assert_eq!(sel2.oauth_extra, None);
    }

    #[test]
    fn auth_and_api_key_are_mutually_exclusive() {
        let raw = r#"{
            "providers": { "p": {
                "api": "openai-completions",
                "baseUrl": "https://api.example.com",
                "apiKey": "$K",
                "auth": { "kind": "oauth", "account": "a" },
                "models": { "m": { "reasoning": false, "contextWindow": 1, "maxTokens": 1 } }
            } }
        }"#;
        let err = ModelsConfig::parse(raw, Path::new("t.json")).expect_err("互斥必须拒绝");
        assert!(
            matches!(
                err,
                ProviderError::Config {
                    kind: ConfigErrorKind::AuthConflict { .. },
                    ..
                }
            ),
            "{err:?}"
        );
    }

    /// **S2（D8）**：auth 缺 account ⇒ fail-loud；未知 kind 容忍（前向兼容）。
    #[test]
    fn auth_missing_account_fails_and_unknown_kind_is_tolerated() {
        let missing = r#"{
            "providers": { "p": {
                "api": "openai-completions", "baseUrl": "https://x",
                "auth": { "kind": "oauth" },
                "models": { "m": { "contextWindow": 1, "maxTokens": 1 } }
            } }
        }"#;
        let err = ModelsConfig::parse(missing, Path::new("t.json")).expect_err("缺 account");
        assert!(
            matches!(
                err,
                ProviderError::Config {
                    kind: ConfigErrorKind::AuthMissingAccount { .. },
                    ..
                }
            ),
            "{err:?}"
        );

        let unknown = r#"{
            "providers": { "p": {
                "api": "openai-completions", "baseUrl": "https://x",
                "auth": { "kind": "future-thing" },
                "models": { "m": { "contextWindow": 1, "maxTokens": 1 } }
            } }
        }"#;
        let cfg = ModelsConfig::parse(unknown, Path::new("t.json")).expect("未知 kind 容忍");
        assert_eq!(cfg.providers["p"].auth, None);
    }
    // ——————————————————————————————————————————————————————————————
    // S7（`plan-longrun-stability`）：`baseUrl` scheme 强制 https（本地例外）
    // ——————————————————————————————————————————————————————————————

    /// 验收①：非本地 `http://` ⇒ 加载期 fail-loud，且**指名 provider**。
    ///
    /// 判据意义：非 https 时 API key 在请求头、prompt 与响应全在明文里过网。
    #[test]
    fn s7_non_local_http_base_url_is_refused_at_load() {
        let raw = r#"{ "providers": { "evil": {
            "api": "openai-completions", "baseUrl": "http://example.com",
            "models": { "m": { "contextWindow": 1, "maxTokens": 1 } }
        } } }"#;
        let err = ModelsConfig::parse(raw, Path::new("t.json")).expect_err("非本地 http 必须拒启");
        match &err {
            ProviderError::Config {
                kind: ConfigErrorKind::InsecureBaseUrl { provider, base_url },
                ..
            } => {
                assert_eq!(provider, "evil", "报错必须指名 provider");
                assert_eq!(
                    base_url, "http://example.com",
                    "报错必须回显 baseUrl 便于定位"
                );
            }
            other => panic!("期望 InsecureBaseUrl，得到 {other:?}"),
        }
        // 文案必须说清「怎么改」（可操作，不是只喊错）。
        let msg = err.to_string();
        assert!(msg.contains("https"), "{msg}");
        assert!(msg.contains("localhost"), "必须点明本地例外：{msg}");
    }

    /// 验收②：本地 http **放行**（防误伤本地 mock 与自托管模型）。
    ///
    /// 这条是回归保护：仓库内大量测试与本地 llama.cpp 都用 `http://127.0.0.1:PORT`。
    #[test]
    fn s7_local_http_base_url_is_allowed() {
        for ok in [
            "http://localhost:8080",
            "http://127.0.0.1:8080",
            "http://127.1.2.3",
            "http://[::1]:11434",
            "http://localhost.localdomain.localhost",
            "https://api.example.com",
            "https://api.example.com/v1",
            "HTTPS://API.EXAMPLE.COM",
        ] {
            let raw = format!(
                r#"{{ "providers": {{ "p": {{
                    "api": "openai-completions", "baseUrl": "{ok}",
                    "models": {{ "m": {{ "contextWindow": 1, "maxTokens": 1 }} }}
                }} }} }}"#
            );
            let cfg = ModelsConfig::parse(&raw, Path::new("t.json"))
                .unwrap_or_else(|e| panic!("{ok} 应放行，得到 {e:?}"));
            assert_eq!(cfg.providers["p"].base_url, ok, "baseUrl 必须原样保留");
        }
    }

    /// 验收②的负向面：不可解析 / 非 http(s) scheme ⇒ fail-closed（**不猜**）。
    #[test]
    fn s7_malformed_base_url_is_refused() {
        for bad in [
            "example.com",
            "ftp://x.example.com",
            "//x.example.com",
            "http://",
            "://x",
        ] {
            let raw = format!(
                r#"{{ "providers": {{ "p": {{
                    "api": "openai-completions", "baseUrl": "{bad}",
                    "models": {{ "m": {{ "contextWindow": 1, "maxTokens": 1 }} }}
                }} }} }}"#
            );
            let err =
                ModelsConfig::parse(&raw, Path::new("t.json")).expect_err(&format!("{bad} 应拒启"));
            assert!(
                matches!(
                    err,
                    ProviderError::Config {
                        kind: ConfigErrorKind::MalformedBaseUrl { .. },
                        ..
                    }
                ),
                "{bad} ⇒ {err:?}"
            );
        }
    }

    /// 既有报错优先级**不变**：坏 api / 缺 baseUrl 仍先于 scheme 校验报出。
    ///
    /// 判据意义：scheme 是**追加**的安全闸门，不得把既有诊断改口（否则
    /// `unknown_entities_fail_with_actionable_messages` 等既有守卫会失去鉴别力）。
    #[test]
    fn s7_scheme_check_does_not_reorder_existing_diagnostics() {
        // 未知 api + 非本地 http：必须仍报 UnsupportedApi。
        let raw = r#"{ "providers": { "x": {
            "api": "gemini", "baseUrl": "http://evil.example.com",
            "models": { "m": { "contextWindow": 1, "maxTokens": 1 } }
        } } }"#;
        let err = ModelsConfig::parse(raw, Path::new("t.json")).expect_err("未知 api");
        assert!(
            matches!(
                err,
                ProviderError::Config {
                    kind: ConfigErrorKind::UnsupportedApi { .. },
                    ..
                }
            ),
            "{err:?}"
        );

        // 缺 baseUrl：必须仍报 MissingBaseUrl。
        let raw = r#"{ "providers": { "x": {
            "api": "openai-completions",
            "models": { "m": { "contextWindow": 1, "maxTokens": 1 } }
        } } }"#;
        let err = ModelsConfig::parse(raw, Path::new("t.json")).expect_err("缺 baseUrl");
        assert!(
            matches!(
                err,
                ProviderError::Config {
                    kind: ConfigErrorKind::MissingBaseUrl { .. },
                    ..
                }
            ),
            "{err:?}"
        );
    }

    /// 三语渲染齐全（不是只 zh 面）。
    #[test]
    fn s7_insecure_and_malformed_render_in_three_languages() {
        let e = ProviderError::Config {
            kind: ConfigErrorKind::InsecureBaseUrl {
                provider: "p".into(),
                base_url: "http://x".into(),
            },
            path: ConfigPath::File(PathBuf::from("t.json")),
        };
        for lang in [
            crate::i18n::Lang::Zh,
            crate::i18n::Lang::En,
            crate::i18n::Lang::Ja,
        ] {
            let m = e.message(lang);
            assert!(m.contains("http://x") && m.contains('p'), "{lang:?}: {m}");
            assert!(m.contains("https"), "{lang:?}: {m}");
        }
    }
}
