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
    /// 回环 PKCE。
    Pkce,
    /// 设备码。
    Device,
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
}
