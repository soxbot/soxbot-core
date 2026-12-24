//! Provider catalog（`plan-onboard-provider-login` S3 / D6）。
//!
//! 静态能力目录：**哪家供应商、用什么认证方式、模型能力字段**从哪来。
//! `/v1/models` 只返回模型 id，而 `plan_request` 会用 `maxTokens`/`contextWindow` **阻断**
//! 请求 ⇒ 能力字段必须由本目录提供（D5 的「保守缺省」也定义在这里）。
//!
//! 数据来源与刷新：
//! - 线上：`https://sox.bot/providers/catalog.json`（`www.sox.bot/public/providers/catalog.json`）；
//! - 内置：`include_str!("../../data/provider-catalog.json")`（离线/远程失败时的回落）；
//! - 刷新：`scripts/update-provider-catalog.sh`（本机跑，R1 禁 CI）。
//!
//! 解析纪律：**fail-closed**（坏 JSON / 未知 schema 版本 / 空 providers / 重复 id ⇒ Err），
//! 未知 `auth` 值 ⇒ 容忍并归为 [`CatalogAuth::Unknown`]（前向兼容；不进向导）。

use serde::Deserialize;

use super::config::Api;

/// 线上目录 URL（D6）。
pub const CATALOG_URL: &str = "https://sox.bot/providers/catalog.json";

/// 当前 schema 版本（不匹配 ⇒ 拒绝解析）。
pub const SCHEMA_VERSION: u32 = 1;

/// 解析错误（fail-closed 全家福）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// 不是合法 JSON。
    BadJson(String),
    /// `schemaVersion` 不是 [`SCHEMA_VERSION`]。
    UnsupportedSchema(u32),
    /// `providers` 为空（拉了目录却一家没有）。
    Empty,
    /// 形状不对（缺 id / 重复 id / 模型缺 id）。
    BadShape(String),
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadJson(why) => write!(f, "catalog: bad json: {why}"),
            Self::UnsupportedSchema(v) => {
                write!(
                    f,
                    "catalog: unsupported schemaVersion {v} (want {SCHEMA_VERSION})"
                )
            }
            Self::Empty => write!(f, "catalog: providers is empty"),
            Self::BadShape(why) => write!(f, "catalog: bad shape: {why}"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// 供应商的认证方式（catalog 里是字符串；未知值归 [`CatalogAuth::Unknown`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogAuth {
    /// API key（贴 key）。
    ApiKey,
    /// OAuth 回环 PKCE（S4）。
    OAuthPkce,
    /// OAuth 设备码（S4）。
    OAuthDevice,
    /// 未知 / 待确认（**不进向导**）。
    Unknown,
}

impl CatalogAuth {
    /// 解析（未知值 ⇒ `Unknown`，不报错：前向兼容）。
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "api_key" => Self::ApiKey,
            "oauth_pkce" => Self::OAuthPkce,
            "oauth_device" => Self::OAuthDevice,
            _ => Self::Unknown,
        }
    }

    /// 是否可进向导（只有已知认证方式可）。
    #[must_use]
    pub fn is_selectable(self) -> bool {
        !matches!(self, Self::Unknown)
    }
}

/// 目录里的一个模型（能力字段来自目录）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    /// 模型 id（写进 models.json 的键）。
    pub id: String,
    /// 展示名。
    #[serde(default)]
    pub name: String,
    /// 是否支持推理。
    #[serde(default)]
    pub reasoning: bool,
    /// 上下文窗口（tokens）。
    pub context_window: u64,
    /// 最大输出（tokens）。
    #[serde(default)]
    pub max_tokens: u64,
    /// 是否支持工具调用（缺省 true）。
    #[serde(default = "default_true")]
    pub supports_tools: bool,
}

fn default_true() -> bool {
    true
}

/// 目录里一家供应商的 OAuth 参数（S4）。
///
/// `kind` 决定走哪条流：
/// - `"pkce"`：回环回调 PKCE（OpenRouter）——只需 `authorizeUrl` + `exchangeUrl`（**无 client_id**）。
/// - `"device"`：设备码（RFC 8628，Qwen Coder）——`clientId` + `deviceCodeUrl` + `tokenUrl` + `scope`。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OAuthConfig {
    /// `"pkce"` | `"device"`（原样字符串，由 `kind()` 归类）。
    #[serde(default)]
    pub kind: String,
    /// PKCE：授权页 URL。
    #[serde(default)]
    pub authorize_url: String,
    /// PKCE：用 code 换 API key 的端点。
    #[serde(default)]
    pub exchange_url: String,
    /// device：client_id（公开常量）。
    #[serde(default)]
    pub client_id: String,
    /// device：设备码申请端点。
    #[serde(default)]
    pub device_code_url: String,
    /// device：token 端点（轮询 + 刷新）。
    #[serde(default)]
    pub token_url: String,
    /// device：scope 串。
    #[serde(default)]
    pub scope: String,
    /// 凭据存储里的条目名（`auth.account`）。
    #[serde(default)]
    pub account: String,
}

/// 归类的 OAuth 流类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthKind {
    /// 回环 PKCE（OpenRouter）。
    Pkce,
    /// 设备码（Qwen Coder，RFC 8628）。
    Device,
    /// OpenAI 订阅设备码（ChatGPT：usercode → 轮询 → 授权码换 token）。
    OpenAiDevice,
    /// Google Code Assist PKCE 回环（Gemini 订阅）。
    GooglePkce,
    /// 未知/不可用。
    Unknown,
}

impl OAuthConfig {
    /// 归类的流类型。
    #[must_use]
    pub fn kind(&self) -> OAuthKind {
        match self.kind.trim() {
            "pkce" => OAuthKind::Pkce,
            "device" => OAuthKind::Device,
            "openai_device" => OAuthKind::OpenAiDevice,
            "google_pkce" => OAuthKind::GooglePkce,
            _ => OAuthKind::Unknown,
        }
    }

    /// 参数是否齐备（缺一不可 —— fail-closed 的进向导条件）。
    #[must_use]
    pub fn is_complete(&self) -> bool {
        let account_ok = !self.account.is_empty();
        match self.kind() {
            OAuthKind::Pkce => {
                account_ok && !self.authorize_url.is_empty() && !self.exchange_url.is_empty()
            }
            OAuthKind::Device => {
                account_ok
                    && !self.client_id.is_empty()
                    && !self.device_code_url.is_empty()
                    && !self.token_url.is_empty()
            }
            // OpenAI 订阅设备码：端点与 client_id 用代码里的公开常量（catalog 只放 account）。
            OAuthKind::OpenAiDevice => account_ok,
            // Google Code Assist PKCE：端点与 client_id/secret 用代码里的公开常量。
            OAuthKind::GooglePkce => account_ok,
            OAuthKind::Unknown => false,
        }
    }
}

/// 目录里的一家供应商。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogProvider {
    /// `models.json` 里的 provider 名。
    pub id: String,
    /// 展示名。
    #[serde(default)]
    pub label: String,
    /// 认证方式（原样字符串，由 [`CatalogAuth::parse`] 归类）。
    #[serde(default)]
    pub auth: String,
    /// `openai-completions` | `anthropic-messages`。
    #[serde(default)]
    pub api: String,
    /// `baseUrl`（**不带尾 `/v1`**——客户端会再拼 `/v1/…`）。
    #[serde(default)]
    pub base_url: String,
    /// 环境变量名（也是凭据存储的条目名）。
    #[serde(default)]
    pub env_var: String,
    /// 数据来源说明（人工可复核）。
    #[serde(default)]
    pub source: String,
    /// **S4**：OAuth 参数（`auth` 为 `oauth_pkce` / `oauth_device` 时才有）。
    #[serde(default)]
    pub oauth: Option<OAuthConfig>,
    /// 模型表（可能为空：目录未收录，靠 live 列表补）。
    #[serde(default)]
    pub models: Vec<CatalogModel>,
}

impl CatalogProvider {
    /// 归类后的认证方式。
    #[must_use]
    pub fn auth_kind(&self) -> CatalogAuth {
        CatalogAuth::parse(&self.auth)
    }

    /// 能否进向导：认证方式已知 + 有模型可选 + `api`/`baseUrl`/`envVar` 齐备。
    ///
    /// 缺一不可：例如 `auth: unknown`（opencode / workbuddy）**不进向导**（D6/开放项），
    /// 模型表为空（soxai 网关，模型靠 live 列表）暂不进（S5 接 live 后再开）。
    #[must_use]
    pub fn is_selectable(&self) -> bool {
        let auth_ok = match self.auth_kind() {
            // OAuth 流要靠 oauth 参数跑起来；参数不全 ⇒ 不进向导（fail-closed）。
            CatalogAuth::OAuthPkce | CatalogAuth::OAuthDevice => {
                self.oauth.as_ref().is_some_and(OAuthConfig::is_complete)
            }
            _ => self.auth_kind().is_selectable(),
        };
        auth_ok
            && !self.models.is_empty()
            && !self.api.is_empty()
            && !self.base_url.is_empty()
            && !self.env_var.is_empty()
            && Api::parse(&self.api).is_some_and(Api::implemented)
    }
}

/// 能力字段的来源（S5 / D5）：目录里写的（可信）还是 live 列表新出现、由本仓保守假设的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapsSource {
    /// 来自 catalog（人工策展，可复核）。
    Catalog,
    /// live `/v1/models` 出现而 catalog 没有 ⇒ 保守缺省（D5：128k / 8k / supportsTools=true）。
    Assumed,
}

/// `capsSource: assumed` 时用的保守上下文窗口（D5 裁定；GENERIC）。
pub const ASSUMED_CONTEXT_WINDOW: u64 = 128_000;
/// `capsSource: assumed` 时用的保守最大输出（D5 裁定；GENERIC）。
pub const ASSUMED_MAX_TOKENS: u64 = 8_192;

/// 合并后的一条模型（模型本体 + 能力来源）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedModel {
    /// 模型（能力字段已定：catalog 命中 ⇒ 目录值；否则保守缺省）。
    pub model: CatalogModel,
    /// 能力字段来源（写 `models.json` 的 `capsSource` 标注用）。
    pub caps_source: CapsSource,
}

/// 合并「目录模型表」与「live `/v1/models` 的 id 列表」（S5 / AC-3 / D5）。
///
/// 语义（确定性、可单测）：
/// 1. **目录顺序为主**：catalog 里的每个模型都在结果里（保留目录能力字段，`caps_source=Catalog`）
///    ——目录是策展顺序（第 0 项 = 默认推荐），且 live 列表可能缺项（例：ollama 只回已拉取者）。
/// 2. **live 新出现的**按 live 顺序追加在后，能力给保守缺省（D5）+ `caps_source=Assumed`。
/// 3. live 为空 ⇒ 等价于只看目录（回落，不是错误）。
/// 4. 同一 id 只出现一次（目录已含者不再追加）。
#[must_use]
pub fn merge_models(catalog: &[CatalogModel], live: &[String]) -> Vec<MergedModel> {
    let mut out: Vec<MergedModel> = Vec::with_capacity(catalog.len() + live.len());
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for m in catalog {
        if seen.insert(m.id.clone()) {
            out.push(MergedModel {
                model: m.clone(),
                caps_source: CapsSource::Catalog,
            });
        }
    }
    for id in live {
        let id = id.trim();
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        out.push(MergedModel {
            model: CatalogModel {
                id: id.to_string(),
                name: String::new(),
                reasoning: false,
                context_window: ASSUMED_CONTEXT_WINDOW,
                max_tokens: ASSUMED_MAX_TOKENS,
                supports_tools: true,
            },
            caps_source: CapsSource::Assumed,
        });
    }
    out
}

/// live `/v1/models` 拉取（S5）：`GET <baseUrl>/v1/models`，按 `api` 选鉴权头。
///
/// **不 fail-closed**：live 是增补，失败由调用方回落目录（`merge_models` 传空 live）。
///
/// # Errors
/// 传输失败 / 非 2xx / 坏 JSON / 空列表（原因串供调用方记录或忽略）。
pub fn fetch_live_models(
    base_url: &str,
    api: &str,
    api_key: Option<&str>,
) -> Result<Vec<String>, String> {
    let parsed = super::config::Api::parse(api).ok_or_else(|| format!("unknown api `{api}`"))?;
    let url = super::sync::catalog_url(base_url);
    let body = super::sync::http_fetch_models(&url, parsed, api_key)?;
    super::sync::parse_model_ids(&body).map_err(|e| e.to_string())
}

/// 整份目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCatalog {
    /// schema 版本。
    pub schema_version: u32,
    /// 最近一次刷新的日期（`YYYY-MM-DD`）。
    pub updated_at: String,
    /// 供应商表（顺序即展示顺序）。
    pub providers: Vec<CatalogProvider>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogDe {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    providers: Vec<CatalogProvider>,
}

impl ProviderCatalog {
    /// 解析并校验（fail-closed）。
    ///
    /// # Errors
    /// 见 [`CatalogError`]。
    pub fn parse(raw: &str) -> Result<Self, CatalogError> {
        let de: CatalogDe =
            serde_json::from_str(raw).map_err(|e| CatalogError::BadJson(e.to_string()))?;
        if de.schema_version != SCHEMA_VERSION {
            return Err(CatalogError::UnsupportedSchema(de.schema_version));
        }
        if de.providers.is_empty() {
            return Err(CatalogError::Empty);
        }
        let mut seen = std::collections::BTreeSet::new();
        for p in &de.providers {
            if p.id.trim().is_empty() {
                return Err(CatalogError::BadShape("provider with empty id".into()));
            }
            if !seen.insert(p.id.as_str()) {
                return Err(CatalogError::BadShape(format!(
                    "duplicate provider id: {}",
                    p.id
                )));
            }
            let mut model_seen = std::collections::BTreeSet::new();
            for m in &p.models {
                if m.id.trim().is_empty() {
                    return Err(CatalogError::BadShape(format!(
                        "provider {}: model with empty id",
                        p.id
                    )));
                }
                if !model_seen.insert(m.id.as_str()) {
                    return Err(CatalogError::BadShape(format!(
                        "provider {}: duplicate model id {}",
                        p.id, m.id
                    )));
                }
            }
        }
        Ok(Self {
            schema_version: de.schema_version,
            updated_at: de.updated_at,
            providers: de.providers,
        })
    }

    /// 内置副本（`data/provider-catalog.json`，编进二进制）。
    ///
    /// # Panics
    /// 仅当内置文件损坏（编译期常量；单测 `builtin_parses` 守住）。
    #[must_use]
    pub fn builtin() -> Self {
        Self::parse(include_str!("../../data/provider-catalog.json"))
            .expect("builtin provider-catalog.json must parse")
    }

    /// 可进向导的供应商（`is_selectable` 为真者，保持目录顺序）。
    #[must_use]
    pub fn selectable(&self) -> Vec<&CatalogProvider> {
        self.providers
            .iter()
            .filter(|p| p.is_selectable())
            .collect()
    }

    /// 按 id 取一家。
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&CatalogProvider> {
        self.providers.iter().find(|p| p.id == id)
    }
}

/// 远程优先、**失败回落内置副本**（AC-6）。
///
/// `fetch` 是网络边界（测试注入假 fetch；CLI 传 [`http_fetch`]）。任何失败（网络/非 2xx/
/// 坏 JSON/未知 schema）都回落内置副本，不返回 Err——目录是**增补**，缺了也能跑。
#[must_use]
pub fn load_with<F>(fetch: F) -> ProviderCatalog
where
    F: FnOnce(&str) -> Result<String, String>,
{
    match fetch(CATALOG_URL) {
        Ok(raw) => match ProviderCatalog::parse(&raw) {
            Ok(cat) => cat,
            Err(_) => ProviderCatalog::builtin(),
        },
        Err(_) => ProviderCatalog::builtin(),
    }
}

/// 真实网络 fetch 的薄包装（30s 超时 / 8 MiB 限长，复用 `sync::http_fetch_catalog`）。
#[must_use]
pub fn http_fetch(url: &str) -> Result<String, String> {
    super::sync::http_fetch_catalog(url)
}

/// 远程优先 + 内置回落（真实网络）。**向导当前用 [`ProviderCatalog::builtin`]**——
/// 远程抓取在 S5 与 live 列表一并接线（保证 PTY 端到端确定性）。
#[must_use]
pub fn load_or_builtin() -> ProviderCatalog {
    load_with(http_fetch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::accept_with_retry;

    #[test]
    fn builtin_parses_and_is_well_formed() {
        let cat = ProviderCatalog::builtin();
        assert_eq!(cat.schema_version, SCHEMA_VERSION);
        assert!(!cat.updated_at.is_empty(), "updatedAt 必填");
        assert!(
            cat.providers.len() >= 10,
            "10 家供应商：{}",
            cat.providers.len()
        );
        // 每家：api 与 baseUrl 的约定（不带尾 /v1）+ 可进向导者的能力字段齐全。
        for p in &cat.providers {
            assert!(!p.id.is_empty());
            assert!(!p.label.is_empty(), "{} 缺 label", p.id);
            assert!(!p.source.is_empty(), "{} 缺 source（可复核）", p.id);
            if p.is_selectable() {
                assert!(
                    !p.base_url.trim_end_matches('/').ends_with("/v1"),
                    "{}: baseUrl 不得带尾 /v1",
                    p.id
                );
                for m in &p.models {
                    assert!(
                        m.context_window > 0 && m.max_tokens > 0,
                        "{}:{} 能力字段必须 > 0",
                        p.id,
                        m.id
                    );
                }
            }
        }
    }

    /// 10 家供应商都在目录里（D2 覆盖），且 id 唯一（parse 已校验）。
    #[test]
    fn catalog_lists_all_ten_providers() {
        let cat = ProviderCatalog::builtin();
        for want in [
            "openrouter",
            "claude",
            "openai",
            "gemini",
            "xai",
            "qwen",
            "ollama",
            "soxai",
            "opencode",
            "workbuddy",
        ] {
            assert!(cat.get(want).is_some(), "目录缺 {want}");
        }
    }

    /// `auth: unknown`（opencode / workbuddy）与无模型者（soxai）**不进向导**。
    #[test]
    fn unknown_auth_and_empty_models_are_not_selectable() {
        let cat = ProviderCatalog::builtin();
        let oc = cat.get("opencode").expect("opencode");
        assert_eq!(oc.auth_kind(), CatalogAuth::Unknown);
        assert!(!oc.is_selectable(), "opencode auth unknown 不得进向导");
        let wb = cat.get("workbuddy").expect("workbuddy");
        assert_eq!(wb.auth_kind(), CatalogAuth::Unknown);
        assert!(!wb.is_selectable(), "workbuddy auth unknown 不得进向导");
        let sox = cat.get("soxai").expect("soxai");
        assert_eq!(sox.auth_kind(), CatalogAuth::ApiKey);
        assert!(sox.models.is_empty());
        assert!(
            !sox.is_selectable(),
            "无模型者暂不进向导（S5 live 列表再开）"
        );

        let ids: Vec<&str> = cat.selectable().iter().map(|p| p.id.as_str()).collect();
        assert!(!ids.contains(&"opencode"));
        assert!(!ids.contains(&"workbuddy"));
        assert!(!ids.contains(&"soxai"));
        assert!(ids.contains(&"openrouter"));
        assert!(ids.contains(&"claude"));

        // 选择器是**过滤**而非硬编码名单：判定与 is_selectable 同源。
        for p in cat.selectable() {
            assert_eq!(p.id, p.id.trim());
            assert!(p.auth_kind().is_selectable());
            assert!(!p.models.is_empty());
        }
    }

    /// **接缝一致性**：catalog 里 qwen 的 `oauth` 段与 `oauth::QWEN_*` 常量是
    /// **同一个事实的两个算点**——必须逐字段相等，否则「目录驱动的向导」与
    /// 「代码里的默认常量」会各自跑出不同的 client_id/端点/scope。
    ///
    /// （历史上正是这两处同时指向被 WAF 拦成 405 的旧端点；改一处漏一处 ⇒
    /// 向导拿目录的参数、测试拿常量 ⇒ 两边都绿而线上不通。）
    #[test]
    fn qwen_oauth_catalog_matches_the_code_constants() {
        use super::super::oauth::{
            QWEN_CLIENT_ID, QWEN_DEVICE_CODE_URL, QWEN_SCOPE, QWEN_TOKEN_URL,
        };
        let cat = ProviderCatalog::builtin();
        let qwen = cat.get("qwen").expect("qwen");
        let oauth = qwen.oauth.as_ref().expect("qwen 必须带 oauth 段");
        assert_eq!(oauth.kind(), OAuthKind::Device, "qwen 走设备码");
        assert_eq!(oauth.client_id, QWEN_CLIENT_ID);
        assert_eq!(oauth.device_code_url, QWEN_DEVICE_CODE_URL);
        assert_eq!(oauth.token_url, QWEN_TOKEN_URL);
        assert_eq!(oauth.scope, QWEN_SCOPE);
    }

    /// **C 接缝一致性**：catalog 里新增的两家订阅型 OAuth（ChatGPT 设备码 / Gemini
    /// Code Assist PKCE）必须与 `oauth.rs` 的常量一致（同一事实的两个算点）。
    #[test]
    fn subscription_oauth_catalog_matches_the_code_constants() {
        let cat = ProviderCatalog::builtin();
        let gpt = cat.get("chatgpt-subscription").expect("chatgpt-subscription");
        let gpt_oauth = gpt.oauth.as_ref().expect("chatgpt-subscription 必须带 oauth 段");
        assert_eq!(gpt_oauth.kind(), OAuthKind::OpenAiDevice, "ChatGPT 走 OpenAI 设备码");
        assert_eq!(gpt.api, "openai-responses", "订阅走 Responses 适配器");
        assert_eq!(gpt.base_url, super::super::oauth::OPENAI_CHATGPT_BASE_URL);
        assert_eq!(gpt_oauth.account, "CHATGPT_OAUTH");

        let gem = cat.get("gemini-code-assist").expect("gemini-code-assist");
        let gem_oauth = gem.oauth.as_ref().expect("gemini-code-assist 必须带 oauth 段");
        assert_eq!(gem_oauth.kind(), OAuthKind::GooglePkce, "Gemini 订阅走 Google PKCE");
        assert_eq!(gem.api, "gemini-code-assist", "订阅走 Code Assist 适配器");
        assert_eq!(gem.base_url, super::super::oauth::CLOUDCODE_BASE_URL);
        assert_eq!(gem_oauth.account, "GEMINI_OAUTH");
    }

    /// **C**：两家订阅型 OAuth 都必须可进向导（`is_selectable`，参数齐备）。
    #[test]
    fn subscription_oauth_providers_are_selectable() {
        let cat = ProviderCatalog::builtin();
        let ids: Vec<&str> = cat.selectable().iter().map(|p| p.id.as_str()).collect();
        assert!(ids.contains(&"chatgpt-subscription"), "{ids:?}");
        assert!(ids.contains(&"gemini-code-assist"), "{ids:?}");
        // 既有 10 家（API key 路径）仍在——subscription 是**新增**不是替换。
        assert!(ids.contains(&"openai"), "{ids:?}");
        assert!(ids.contains(&"gemini"), "{ids:?}");
    }

    #[test]
    fn parse_rejects_bad_json() {
        assert!(matches!(
            ProviderCatalog::parse("not json"),
            Err(CatalogError::BadJson(_))
        ));
    }

    #[test]
    fn parse_rejects_unsupported_schema() {
        let raw = r#"{"schemaVersion":2,"providers":[{"id":"a","auth":"api_key"}]}"#;
        assert_eq!(
            ProviderCatalog::parse(raw),
            Err(CatalogError::UnsupportedSchema(2))
        );
    }

    #[test]
    fn parse_rejects_empty_providers() {
        let raw = r#"{"schemaVersion":1,"providers":[]}"#;
        assert_eq!(ProviderCatalog::parse(raw), Err(CatalogError::Empty));
    }

    #[test]
    fn parse_rejects_empty_and_duplicate_ids() {
        let empty = r#"{"schemaVersion":1,"providers":[{"id":" ","auth":"api_key"}]}"#;
        assert!(matches!(
            ProviderCatalog::parse(empty),
            Err(CatalogError::BadShape(_))
        ));
        let dup = r#"{"schemaVersion":1,"providers":[{"id":"a","auth":"api_key"},{"id":"a","auth":"api_key"}]}"#;
        assert!(matches!(
            ProviderCatalog::parse(dup),
            Err(CatalogError::BadShape(_))
        ));
        let dup_model = r#"{"schemaVersion":1,"providers":[{"id":"a","auth":"api_key","models":[{"id":"m","contextWindow":1,"maxTokens":1},{"id":"m","contextWindow":1,"maxTokens":1}]}]}"#;
        assert!(matches!(
            ProviderCatalog::parse(dup_model),
            Err(CatalogError::BadShape(_))
        ));
        let empty_model = r#"{"schemaVersion":1,"providers":[{"id":"a","auth":"api_key","models":[{"id":"","contextWindow":1,"maxTokens":1}]}]}"#;
        assert!(matches!(
            ProviderCatalog::parse(empty_model),
            Err(CatalogError::BadShape(_))
        ));
    }

    /// AC-6：**远程失败 ⇒ 内置回落**（不返回 Err）；远程成功 ⇒ 用远程。
    #[test]
    fn load_with_falls_back_to_builtin_on_failure() {
        // 网络失败
        let cat = load_with(|_| Err("dns boom".into()));
        assert_eq!(cat, ProviderCatalog::builtin());
        // 坏 JSON
        let cat = load_with(|_| Ok("{{{".into()));
        assert_eq!(cat, ProviderCatalog::builtin());
        // 未知 schema
        let cat = load_with(|_| Ok(r#"{"schemaVersion":9,"providers":[]}"#.into()));
        assert_eq!(cat, ProviderCatalog::builtin());

        // 远程成功 ⇒ 用远程内容（区分于内置：只有一家）。
        let remote = r#"{"schemaVersion":1,"updatedAt":"2026-12-21","providers":[{"id":"remote-only","label":"R","auth":"api_key","api":"openai-completions","baseUrl":"https://r.example","envVar":"R_KEY","source":"test","models":[{"id":"m1","name":"M1","contextWindow":1000,"maxTokens":100}]}]}"#;
        let cat = load_with(|url| {
            assert_eq!(url, CATALOG_URL, "必须打 D6 约定的 URL");
            Ok(remote.to_string())
        });
        assert_eq!(cat.updated_at, "2026-12-21");
        assert!(cat.get("remote-only").is_some());
        assert!(cat.get("openrouter").is_none(), "远程成功时不用内置副本");
    }

    /// `auth` 字符串 → 三态 + Unknown（前向兼容）。
    #[test]
    fn auth_kind_parses_known_and_unknown() {
        assert_eq!(CatalogAuth::parse("api_key"), CatalogAuth::ApiKey);
        assert_eq!(CatalogAuth::parse("oauth_pkce"), CatalogAuth::OAuthPkce);
        assert_eq!(CatalogAuth::parse("oauth_device"), CatalogAuth::OAuthDevice);
        assert_eq!(CatalogAuth::parse("magic"), CatalogAuth::Unknown);
        assert_eq!(CatalogAuth::parse(""), CatalogAuth::Unknown);
        assert!(CatalogAuth::ApiKey.is_selectable());
        assert!(CatalogAuth::OAuthPkce.is_selectable());
        assert!(CatalogAuth::OAuthDevice.is_selectable());
        assert!(!CatalogAuth::Unknown.is_selectable());
    }

    /// 模型缺省字段：supportsTools 缺省 true；name 缺省空串。
    #[test]
    fn model_defaults_are_sane() {
        let raw = r#"{"schemaVersion":1,"providers":[{"id":"a","auth":"api_key","api":"openai-completions","baseUrl":"https://x","envVar":"X","models":[{"id":"m","contextWindow":10,"maxTokens":5}]}]}"#;
        let cat = ProviderCatalog::parse(raw).expect("parse");
        let m = &cat.providers[0].models[0];
        assert!(m.supports_tools, "supportsTools 缺省 true");
        assert_eq!(m.name, "");
        assert!(!m.reasoning);
    }

    /// `is_selectable` 逐项把关（缺 api / baseUrl / envVar / 未知 api 都不进）。
    #[test]
    fn selectable_requires_every_field() {
        let mk = |api: &str, base: &str, env: &str| {
            let raw = format!(
                r#"{{"schemaVersion":1,"providers":[{{"id":"p","label":"P","auth":"api_key","api":"{api}","baseUrl":"{base}","envVar":"{env}","models":[{{"id":"m","contextWindow":1,"maxTokens":1}}]}}]}}"#
            );
            ProviderCatalog::parse(&raw).expect("parse").providers[0].is_selectable()
        };
        assert!(mk("openai-completions", "https://x", "X"));
        assert!(mk("anthropic-messages", "https://x", "X"));
        assert!(!mk("", "https://x", "X"), "缺 api");
        assert!(!mk("openai-completions", "", "X"), "缺 baseUrl");
        assert!(!mk("openai-completions", "https://x", ""), "缺 envVar");
        assert!(!mk("carrier-pigeon", "https://x", "X"), "未知 api");
    }
    /// **S5**：合并语义——目录顺序为主、live 新出现的追加在后并标 `Assumed`。
    #[test]
    fn merge_models_puts_catalog_first_then_live_extras_as_assumed() {
        let cat = vec![CatalogModel {
            id: "m1".into(),
            name: "M1".into(),
            reasoning: true,
            context_window: 200_000,
            max_tokens: 16_000,
            supports_tools: true,
        }];
        let merged = merge_models(&cat, &["m2".to_string(), "m1".to_string(), "m3".into()]);
        let ids: Vec<&str> = merged.iter().map(|m| m.model.id.as_str()).collect();
        assert_eq!(ids, vec!["m1", "m2", "m3"], "目录顺序在前，live 去重后追加");
        assert_eq!(merged[0].caps_source, CapsSource::Catalog, "目录命中");
        assert_eq!(merged[0].model.context_window, 200_000, "目录能力不被覆盖");
        assert_eq!(merged[1].caps_source, CapsSource::Assumed, "live 新出现");
        assert_eq!(merged[1].model.context_window, ASSUMED_CONTEXT_WINDOW);
        assert_eq!(merged[1].model.max_tokens, ASSUMED_MAX_TOKENS);
        assert!(merged[1].model.supports_tools, "D5：assumed 默认支持工具");
    }

    /// live 为空（回落）⇒ 等价于只看目录；空 id / 空列表不制造假模型。
    #[test]
    fn merge_models_with_empty_live_is_catalog_only() {
        let cat = vec![CatalogModel {
            id: "m1".into(),
            name: "".into(),
            reasoning: false,
            context_window: 1,
            max_tokens: 1,
            supports_tools: true,
        }];
        let merged = merge_models(&cat, &[]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].caps_source, CapsSource::Catalog);
        // 空/空白 id 被忽略（不写进 models.json）
        let merged2 = merge_models(&cat, &["".to_string(), "  ".to_string()]);
        assert_eq!(merged2.len(), 1);
        // 目录为空 + live 有 ⇒ 也能得到模型（soxai 网关型供应商）
        let merged3 = merge_models(&[], &["gpt-x".into()]);
        assert_eq!(merged3.len(), 1);
        assert_eq!(merged3[0].caps_source, CapsSource::Assumed);
    }

    /// **S5**：`parse_model_ids` 是 `/v1/models` 的唯一解析点（去重、保序、fail-closed）。
    #[test]
    fn parse_model_ids_dedups_preserves_order_and_fails_closed() {
        let ids =
            super::super::sync::parse_model_ids(r#"{"data":[{"id":"b"},{"id":"a"},{"id":"b"}]}"#)
                .expect("ok");
        assert_eq!(ids, vec!["b", "a"], "保序 + 去重");
        assert!(matches!(
            super::super::sync::parse_model_ids(r#"{"data":[]}"#),
            Err(super::super::sync::SyncError::EmptyCatalog) | Err(_)
        ));
        assert!(super::super::sync::parse_model_ids("not json").is_err());
        assert!(super::super::sync::parse_model_ids(r#"{"data":[{"no_id":1}]}"#).is_err());
    }

    /// **S5**：`http_fetch_models` 的鉴权头按 api 分类（本地 stub，不打真网络）。
    #[test]
    fn http_fetch_models_sends_the_right_auth_header_per_api() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        fn serve_and_capture() -> (String, Arc<Mutex<String>>, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let addr = listener.local_addr().expect("addr");
            let seen = Arc::new(Mutex::new(String::new()));
            let seen2 = Arc::clone(&seen);
            let h = std::thread::spawn(move || {
                if let Some((mut stream, _)) = accept_with_retry(|| listener.accept()) {
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
                    let body = r#"{"data":[{"id":"z"}]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            });
            (format!("http://{addr}"), seen, h)
        }

        // openai 系 ⇒ Authorization: Bearer
        let (base, seen, h) = serve_and_capture();
        let out = super::super::sync::http_fetch_models(
            &format!("{base}/v1/models"),
            super::super::config::Api::OpenAiCompletions,
            Some("sk-test"),
        )
        .expect("200");
        assert!(out.contains("z"));
        h.join().unwrap();
        let req = seen.lock().unwrap().clone();
        assert!(
            req.to_lowercase().contains("authorization: bearer sk-test"),
            "{req}"
        );

        // anthropic 系 ⇒ x-api-key + anthropic-version
        let (base, seen, h) = serve_and_capture();
        let _ = super::super::sync::http_fetch_models(
            &format!("{base}/v1/models"),
            super::super::config::Api::AnthropicMessages,
            Some("ak-test"),
        )
        .expect("200");
        h.join().unwrap();
        let req = seen.lock().unwrap().clone();
        assert!(req.to_lowercase().contains("x-api-key: ak-test"), "{req}");
        assert!(req.to_lowercase().contains("anthropic-version:"), "{req}");
        assert!(!req.to_lowercase().contains("authorization:"), "{req}");

        // 无 key（ollama 等公开列表）⇒ 不发鉴权头
        let (base, seen, h) = serve_and_capture();
        let _ = super::super::sync::http_fetch_models(
            &format!("{base}/v1/models"),
            super::super::config::Api::OpenAiCompletions,
            None,
        )
        .expect("200");
        h.join().unwrap();
        let req = seen.lock().unwrap().clone();
        assert!(!req.to_lowercase().contains("authorization:"), "{req}");
    }

    /// **S5/S7**：`CatalogError` 的 `Display` 每个变体都有可读文案（错误最终会进日志，
    /// 不能让用户只看到 `Debug` 形状）。
    #[test]
    fn catalog_error_display_covers_every_variant() {
        assert!(
            CatalogError::BadJson("x".into())
                .to_string()
                .contains("bad json")
        );
        assert!(
            CatalogError::UnsupportedSchema(9)
                .to_string()
                .contains("schemaVersion 9")
        );
        assert!(CatalogError::Empty.to_string().contains("empty"));
        assert!(
            CatalogError::BadShape("y".into())
                .to_string()
                .contains("bad shape")
        );
        // 实现 Error ⇒ 可作 `?` 的源。
        let _: &dyn std::error::Error = &CatalogError::Empty;
    }

    /// **S5**：`merge_models` 的边界——live 里的空串/纯空白 id 必须丢掉，
    /// 否则会写进一个「名字是空白」的模型段（下游 plan_request 会困惑）。
    #[test]
    fn merge_models_drops_blank_live_ids() {
        let cat = vec![CatalogModel {
            id: "keep".into(),
            name: "K".into(),
            reasoning: false,
            context_window: 100,
            max_tokens: 10,
            supports_tools: true,
        }];
        let live = vec!["".to_string(), "   ".to_string(), "\t".to_string()];
        let merged = merge_models(&cat, &live);
        assert_eq!(merged.len(), 1, "空白 id 一个都不留");
        assert_eq!(merged[0].model.id, "keep");
        assert_eq!(merged[0].caps_source, CapsSource::Catalog);
    }

    /// **S5**：live 增补模型的缺省能力值是**明确常量**（不是魔法数散落在两处）。
    #[test]
    fn merge_models_assumed_defaults_are_the_declared_constants() {
        let merged = merge_models(&[], &["brand-new".to_string()]);
        assert_eq!(merged.len(), 1);
        let m = &merged[0];
        assert_eq!(m.caps_source, CapsSource::Assumed);
        assert_eq!(m.model.context_window, ASSUMED_CONTEXT_WINDOW);
        assert_eq!(m.model.max_tokens, ASSUMED_MAX_TOKENS);
        assert!(m.model.supports_tools, "保守假设：支持工具（否则不可用）");
        assert!(m.model.name.is_empty(), "不编造展示名");
        assert!(!m.model.reasoning, "不编造推理能力");
    }

    /// **S5**：`fetch_live_models` 对未知 `api` 必须**在发起网络前**就报错
    /// （不能拿一个解析不了的 api 去猜鉴权头）。
    #[test]
    fn fetch_live_models_rejects_unknown_api_before_any_network_io() {
        // 用一个连不上的地址也无所谓——错误必须来自 api 解析，而不是传输层。
        let e = fetch_live_models("http://127.0.0.1:1", "carrier-pigeon", None).unwrap_err();
        assert!(e.contains("unknown api"), "{e}");
        assert!(e.contains("carrier-pigeon"), "错误要点名 api：{e}");
    }

    /// **S3/S5**：`http_fetch` 是真实网络的薄包装——给一个立刻拒绝的地址，
    /// 它必须**返回 Err 而不是 panic**（调用方 `load_with` 靠它回落内置副本）。
    #[test]
    fn http_fetch_reports_error_instead_of_panicking() {
        let e = http_fetch("http://127.0.0.1:1/catalog.json").unwrap_err();
        assert!(!e.is_empty(), "错误必须带原因");
    }

    /// **S3**：`load_or_builtin` 在真实网络不可用（或拉到坏内容）时**必须回落内置副本**，
    /// 绝不返回空目录或 panic——向导依赖「目录永远可用」这个前提。
    #[test]
    fn load_or_builtin_falls_back_to_the_builtin_catalog() {
        let cat = load_or_builtin();
        assert!(!cat.providers.is_empty(), "回落后仍有供应商");
        assert_eq!(cat.schema_version, SCHEMA_VERSION);
        assert!(
            cat.selectable().iter().any(|p| p.id == "openrouter"),
            "内置副本里 openrouter 必须可选"
        );
    }
}
