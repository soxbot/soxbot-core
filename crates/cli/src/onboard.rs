//! `soxbot onboard`：首次引导（行式 CLI，可 PTY 测）。
//!
//! 三步：**选供应商 → 填 API key → 选默认模型**，然后写 `models.json`（该 provider 段）
//! 与 `config.json`（`defaultProvider` / `defaultModel`，必要时先按 `--init` 同模板建骨架）。
//!
//! 设计要点（plan-onboard-provider-login 的 S1）：
//! - **非交互终端拒绝**：stdin 或 stdout 不是 TTY ⇒ 直接报错退出（不写盘）。
//! - **明文 key 不落盘**：key 只进凭据存储（`CredentialStore`，macOS keychain）；
//!   `models.json` 里只写 `$ENV` 引用（R13）。存储不可用（非 macOS）⇒ 提示 export 环境变量。
//! - **baseUrl 不带尾 `/v1`**：客户端按 `{baseUrl}/v1/chat/completions` 拼（`provider/client.rs`）
//!   ——`--init` 模板曾带 `/v1` 导致实测 `/v1/v1/...`，本向导写「规范 base」（不带 `/v1`）。
//! - **纯逻辑可测**：预设表、序号解析、models 段生成都是纯函数；IO 经参数注入。

use soxbot_core::i18n::{Key, Lang};
use soxbot_core::provider::ProviderCatalog;
use soxbot_core::provider::keychain::{CredentialStore, SERVICE_DEFAULT};
use soxbot_runtime::paths::RuntimePaths;

/// 一个可选的模型（由 catalog 生成，或 live `/v1/models` 补进来）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetModel {
    /// 模型 id（写进 models.json 的键）。
    pub id: String,
    /// 展示名。
    pub label: String,
    pub reasoning: bool,
    pub context_window: u64,
    pub max_tokens: u64,
    pub supports_tools: bool,
    /// **S5（D5）**：能力字段来源——目录里的（`Catalog`）还是 live 新出现者的保守缺省（`Assumed`）。
    pub caps_source: soxbot_core::provider::CapsSource,
}

/// 一家可选的供应商（由 catalog 生成；S3 起不再硬编码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderPreset {
    /// models.json 里的 provider 名。
    pub id: String,
    /// 展示名。
    pub label: String,
    /// `openai-completions` | `anthropic-messages`。
    pub api: String,
    /// `baseUrl`（**不带尾 `/v1`**——见模块头注）。
    pub base_url: String,
    /// `models.json` 里的 `apiKey` 引用（`$ENV` 形态）。
    pub api_key_ref: String,
    /// keychain 条目名（= 环境变量名，无 `$`）。
    pub env_var: String,
    /// 可选模型（第 0 项 = 默认推荐）。
    pub models: Vec<PresetModel>,
    /// **S4**：OAuth 参数（`auth` 为 `oauth_pkce` / `oauth_device` 时才有）。
    pub oauth: Option<soxbot_core::provider::OAuthConfig>,
}

/// 从 catalog 生成本次向导可选的供应商表（`is_selectable` 过滤，保持目录顺序）。
///
/// **数据驱动**（D2）：新供应商只改 `provider-catalog.json`，不改代码。
/// `auth: unknown` 与无模型者（opencode / workbuddy / soxai）不在此列。
#[must_use]
pub fn presets_from_catalog(catalog: &ProviderCatalog) -> Vec<ProviderPreset> {
    catalog
        .selectable()
        .into_iter()
        .map(|p| ProviderPreset {
            id: p.id.clone(),
            label: p.label.clone(),
            api: p.api.clone(),
            base_url: p.base_url.clone(),
            api_key_ref: format!("${}", p.env_var),
            env_var: p.env_var.clone(),
            models: p
                .models
                .iter()
                .map(|m| PresetModel {
                    id: m.id.clone(),
                    label: if m.name.is_empty() {
                        m.id.clone()
                    } else {
                        m.name.clone()
                    },
                    reasoning: m.reasoning,
                    context_window: m.context_window,
                    max_tokens: m.max_tokens,
                    supports_tools: m.supports_tools,
                    caps_source: soxbot_core::provider::CapsSource::Catalog,
                })
                .collect(),
            oauth: p.oauth.clone(),
        })
        .collect()
}

/// 解析「序号」输入（1 基；未给序号 / 非数字 / 越界 ⇒ None）。
#[must_use]
pub fn parse_pick(input: &str, count: usize) -> Option<usize> {
    let t = input.trim();
    if t.is_empty() {
        return None;
    }
    let n: usize = t.parse().ok()?;
    if n >= 1 && n <= count {
        Some(n - 1)
    } else {
        None
    }
}

/// 生成 `models.json` 的 provider 段（`Value`；调用方据此 merge 进现有文件）。
#[must_use]
pub fn provider_json(preset: &ProviderPreset) -> serde_json::Value {
    let mut models = serde_json::Map::new();
    for m in &preset.models {
        let mut entry = serde_json::json!({
            "name": m.label,
            "reasoning": m.reasoning,
            "contextWindow": m.context_window,
            "maxTokens": m.max_tokens,
            "supportsTools": m.supports_tools,
        });
        // **S5（D5）**：能力字段来源写进 models.json（`capsSource`）——live 新出现者
        // 是保守假设，用户/排障一眼可辨。目录命中的模型也写 `catalog`（同一字段两值）。
        if let Some(obj) = entry.as_object_mut() {
            obj.insert(
                "capsSource".to_string(),
                serde_json::Value::String(match m.caps_source {
                    soxbot_core::provider::CapsSource::Catalog => "catalog".to_string(),
                    soxbot_core::provider::CapsSource::Assumed => "assumed".to_string(),
                }),
            );
        }
        models.insert(m.id.to_string(), entry);
    }
    // **S4（D8）**：OAuth 类供应商写 `auth: {kind:"oauth", account}`（token 只在凭据存储），
    // API key 类写 `apiKey: $ENV`（R13）。**两者互斥**（S2 加载期会拒同时给）。
    let oauth_account = preset
        .oauth
        .as_ref()
        .filter(|o| !o.account.is_empty())
        .map(|o| o.account.clone());
    match oauth_account {
        Some(account) => serde_json::json!({
            "api": preset.api,
            "baseUrl": preset.base_url,
            "auth": { "kind": "oauth", "account": account },
            "models": serde_json::Value::Object(models),
        }),
        None => serde_json::json!({
            "api": preset.api,
            "baseUrl": preset.base_url,
            "apiKey": preset.api_key_ref,
            "models": serde_json::Value::Object(models),
        }),
    }
}

/// 把 provider 段 merge 进 `models.json`（存在则保留其它 provider，不存在则新建）。
///
/// 返回值 = 最终写盘的 JSON 文本（pretty + 换行）。
///
/// # Errors
/// 现有文件读/解析失败，或序列化失败。
pub fn merge_models_json(
    existing: Option<&str>,
    preset: &ProviderPreset,
) -> Result<String, String> {
    let mut root: serde_json::Value = match existing {
        Some(raw) => serde_json::from_str(raw).map_err(|e| e.to_string())?,
        None => serde_json::json!({ "providers": {} }),
    };
    let obj = root
        .as_object_mut()
        .ok_or_else(|| "models.json root is not an object".to_string())?;
    let providers = obj
        .entry("providers".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let prov_obj = providers
        .as_object_mut()
        .ok_or_else(|| "models.json providers is not an object".to_string())?;
    prov_obj.insert(preset.id.clone(), provider_json(preset));
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// 把一个 provider 段（`provider_json` 产物）merge 进现有 `models.json` 文本。
///
/// 与 [`merge_models_json`] 同口径（保留其它 provider）；供导入与 custom provider
/// 复用——两者都不经过 catalog 预设表。
pub fn merge_provider_segment(existing: Option<&str>, id: &str, segment: serde_json::Value) -> Result<String, String> {
    let mut root: serde_json::Value = match existing {
        Some(raw) => serde_json::from_str(raw).map_err(|e| e.to_string())?,
        None => serde_json::json!({ "providers": {} }),
    };
    let obj = root.as_object_mut().ok_or_else(|| "models.json root is not an object".to_string())?;
    let providers = obj.entry("providers".to_string()).or_insert_with(|| serde_json::json!({}));
    let prov_obj = providers.as_object_mut().ok_or_else(|| "models.json providers is not an object".to_string())?;
    prov_obj.insert(id.to_string(), segment);
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// custom provider 向导可选项的 api 形态（序号 1/2/3）。
pub const CUSTOM_APIS: [&str; 3] = ["openai-completions", "openai-responses", "anthropic-messages"];

/// 校验 custom provider 的 baseUrl：必须是 `http(s)://` 开头、非空路径。
pub fn valid_base_url(s: &str) -> bool {
    let t = s.trim();
    (t.starts_with("http://") || t.starts_with("https://")) && t.len() > 7
}

/// 由用户填入的 custom provider 字段构造预设（models 由 live 增补或手填填充）。
///
/// id 空 ⇒ `custom`；env var 由 id 派生（大写 + 非字母数字转 `_`，前缀
/// `SOXBOT_`），保证 keychain 条目名与 `$ENV` 引用成对。
pub fn custom_preset(id_input: &str, api: &str, base_url: &str) -> ProviderPreset {
    let id = id_input.trim();
    let id = if id.is_empty() { "custom".to_string() } else { id.to_string() };
    let env_var = format!(
        "SOXBOT_{}",
        id.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect::<String>()
    );
    ProviderPreset {
        id,
        label: "Custom provider".to_string(),
        api: api.to_string(),
        base_url: base_url.trim().to_string(),
        api_key_ref: format!("${env_var}"),
        env_var,
        models: Vec::new(),
        oauth: None,
    }
}

/// pi `~/.pi/agent/models.json` 的 provider 段 → soxbot provider 段（纯函数）。
///
/// pi 形态：`providers.<id> = { baseUrl, api, apiKey, models: [ {id, name,
/// contextWindow, maxTokens, reasoning, input} ] }`（models 是**数组**）。
/// soxbot 形态：models 是**对象**（键 = 模型 id）。apiKey 绝不透传明文：`$VAR`
/// 引用原样保留；明文 key ⇒ 整段拒绝（R13），不写半成品。
pub fn pi_provider_segment(id: &str, raw: &serde_json::Value) -> Result<serde_json::Value, String> {
    let obj = raw.as_object().ok_or_else(|| format!("pi provider `{id}` is not an object"))?;
    let api = obj.get("api").and_then(serde_json::Value::as_str).unwrap_or("openai-completions");
    if soxbot_core::provider::config::Api::parse(api).is_none() {
        return Err(format!("pi provider `{id}`: unsupported api `{api}`"));
    }
    let base_url = obj.get("baseUrl").and_then(serde_json::Value::as_str).unwrap_or("");
    if !valid_base_url(base_url) {
        return Err(format!("pi provider `{id}`: missing/invalid baseUrl"));
    }
    let key_ref = match obj.get("apiKey") {
        None => None,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| format!("pi provider `{id}`: apiKey is not a string"))?;
            if s.len() > 1 && s.starts_with('$') { Some(s.to_string()) }
            else { return Err(format!("pi provider `{id}`: plaintext apiKey refused (R13)")); }
        }
    };
    let mut models = serde_json::Map::new();
    let arr = obj.get("models").and_then(serde_json::Value::as_array).ok_or_else(|| format!("pi provider `{id}`: models is not an array"))?;
    for m in arr {
        let mid = m.get("id").and_then(serde_json::Value::as_str).ok_or_else(|| format!("pi provider `{id}`: model missing id"))?;
        let mut entry = serde_json::json!({
            "name": m.get("name").and_then(serde_json::Value::as_str).unwrap_or(mid),
            "reasoning": m.get("reasoning").and_then(serde_json::Value::as_bool).unwrap_or(false),
            "contextWindow": m.get("contextWindow").and_then(serde_json::Value::as_u64).unwrap_or(0),
            "maxTokens": m.get("maxTokens").and_then(serde_json::Value::as_u64).unwrap_or(0),
            "supportsTools": true,
        });
        if let Some(o) = entry.as_object_mut() {
            o.insert("capsSource".to_string(), serde_json::Value::String("catalog".to_string()));
        }
        models.insert(mid.to_string(), entry);
    }
    if models.is_empty() {
        return Err(format!("pi provider `{id}`: no models"));
    }
    let mut seg = serde_json::json!({ "api": api, "baseUrl": base_url, "models": serde_json::Value::Object(models) });
    if let Some(k) = key_ref {
        seg.as_object_mut().expect("json object").insert("apiKey".to_string(), serde_json::Value::String(k));
    }
    Ok(seg)
}

/// pi 整份 `models.json` → (provider id, 段) 列表（按 JSON 对象顺序）。
pub fn pi_providers(raw: &serde_json::Value) -> Result<Vec<(String, serde_json::Value)>, String> {
    let providers = raw.get("providers").and_then(serde_json::Value::as_object)
        .ok_or_else(|| "pi models.json: missing providers object".to_string())?;
    providers.iter().map(|(id, seg)| pi_provider_segment(id, seg).map(|s| (id.clone(), s))).collect()
}

/// opencode `~/.config/opencode/opencode.json` 的 provider 段 → soxbot provider 段。
///
/// opencode 形态：`provider.<id> = { name, npm, options: { baseURL, apiKey },
/// models: { <id>: { id, name, tools, limit: { context, output } } } }`（models 是
/// **对象**）。`npm` 决定 api：含 `anthropic` ⇒ `anthropic-messages`，含
/// `openai` ⇒ `openai-completions`，否则按 baseURL 含 `/responses` 判，否则拒绝
/// （不猜）。apiKey 明文 ⇒ 拒绝（R13）。
pub fn opencode_provider_segment(id: &str, raw: &serde_json::Value) -> Result<serde_json::Value, String> {
    let obj = raw.as_object().ok_or_else(|| format!("opencode provider `{id}` is not an object"))?;
    let npm = obj.get("npm").and_then(serde_json::Value::as_str).unwrap_or("");
    let base_url = obj.get("options").and_then(|o| o.get("baseURL")).and_then(serde_json::Value::as_str).unwrap_or("");
    if !valid_base_url(base_url) {
        return Err(format!("opencode provider `{id}`: missing/invalid options.baseURL"));
    }
    let api = if npm.contains("anthropic") {
        "anthropic-messages"
    } else if npm.contains("openai") {
        "openai-completions"
    } else if base_url.contains("/responses") {
        "openai-responses"
    } else {
        return Err(format!("opencode provider `{id}`: cannot determine api from npm `{npm}`"));
    };
    let key_ref = match obj.get("options").and_then(|o| o.get("apiKey")) {
        None => None,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| format!("opencode provider `{id}`: apiKey is not a string"))?;
            if s.len() > 1 && s.starts_with('$') { Some(s.to_string()) }
            else { return Err(format!("opencode provider `{id}`: plaintext apiKey refused (R13)")); }
        }
    };
    let mut models = serde_json::Map::new();
    let map = obj.get("models").and_then(serde_json::Value::as_object)
        .ok_or_else(|| format!("opencode provider `{id}`: models is not an object"))?;
    for (mid, m) in map {
        let limit = m.get("limit");
        let mut entry = serde_json::json!({
            "name": m.get("name").and_then(serde_json::Value::as_str).unwrap_or(mid.as_str()),
            "reasoning": false,
            "contextWindow": limit.and_then(|l| l.get("context")).and_then(serde_json::Value::as_u64).unwrap_or(0),
            "maxTokens": limit.and_then(|l| l.get("output")).and_then(serde_json::Value::as_u64).unwrap_or(0),
            "supportsTools": m.get("tools").and_then(serde_json::Value::as_bool).unwrap_or(true),
        });
        if let Some(o) = entry.as_object_mut() {
            o.insert("capsSource".to_string(), serde_json::Value::String("catalog".to_string()));
        }
        models.insert(mid.clone(), entry);
    }
    if models.is_empty() {
        return Err(format!("opencode provider `{id}`: no models"));
    }
    let mut seg = serde_json::json!({ "api": api, "baseUrl": base_url, "models": serde_json::Value::Object(models) });
    if let Some(k) = key_ref {
        seg.as_object_mut().expect("json object").insert("apiKey".to_string(), serde_json::Value::String(k));
    }
    Ok(seg)
}

/// opencode 整份配置 → (provider id, 段) 列表。
pub fn opencode_providers(raw: &serde_json::Value) -> Result<Vec<(String, serde_json::Value)>, String> {
    let providers = raw.get("provider").and_then(serde_json::Value::as_object)
        .ok_or_else(|| "opencode.json: missing provider object".to_string())?;
    providers.iter().map(|(id, seg)| opencode_provider_segment(id, seg).map(|s| (id.clone(), s))).collect()
}

/// 把导入出的 provider 段列表逐个 merge 进 `models.json` 文本（纯函数）。
/// 合并后用 `ModelsConfig::parse` 复验最终文本（评审 M-2）：现有文件非法或
/// 合并结果非法 ⇒ `Err`，调用方不落盘（与 `patch_config_json` 同口径）。
pub fn merge_imported_models(existing: Option<&str>, segments: &[(String, serde_json::Value)]) -> Result<String, String> {
    let mut text = existing.map(str::to_string);
    for (id, seg) in segments {
        text = Some(merge_provider_segment(text.as_deref(), id, seg.clone())?);
    }
    let text = text.expect("merge_imported_models: at least one segment required");
    soxbot_core::provider::ModelsConfig::parse(&text, std::path::Path::new("models.json"))
        .map_err(|e| format!("imported models.json failed revalidation: {e}"))?;
    Ok(text)
}

/// 把 `defaultProvider` / `defaultModel` 写进已有的 config.json 文本（返回新文本）。
///
/// 先按数值复验（`Config::from_json_validated`）——非法模板 fail-closed 不落盘。
///
/// # Errors
/// 现有文本非法 JSON / 复验失败 / 序列化失败。
pub fn patch_config_json(existing: &str, provider: &str, model: &str) -> Result<String, String> {
    let mut v: serde_json::Value = serde_json::from_str(existing).map_err(|e| e.to_string())?;
    let obj = v
        .as_object_mut()
        .ok_or_else(|| "config.json root is not an object".to_string())?;
    obj.insert(
        "defaultProvider".to_string(),
        serde_json::Value::String(provider.to_string()),
    );
    obj.insert(
        "defaultModel".to_string(),
        serde_json::Value::String(model.to_string()),
    );
    // **S2（D4）**：凭据写进存储的同一动作打开 `useKeychain`——否则「写了没人读」
    // （默认 false 时运行时不查存储，凭据白存）。
    obj.insert("useKeychain".to_string(), serde_json::Value::Bool(true));
    let mut text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    text.push('\n');
    soxbot_runtime::config::Config::from_json_validated(&text).map_err(|e| e.to_string())?;
    Ok(text)
}

/// 把合并后的 `models.json` 文本落盘（评审 M-2）：既有文件先备份为
/// `models.json.bak`，新文本走临时文件 `models.json.tmp` 再原子重命名——
/// 中途失败不留半截文件，既有内容可回滚。
fn write_models_atomic(models_path: &std::path::Path, text: &str) -> Result<(), String> {
    if models_path.is_file() {
        let bak = models_path.with_extension("json.bak");
        std::fs::copy(models_path, &bak).map_err(|e| e.to_string())?;
    }
    let tmp = models_path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, models_path).map_err(|e| e.to_string())?;
    Ok(())
}

/// 从 pi / opencode 配置文件导入 provider 段进 `~/.soxbot/models.json`（向导首步）。
///
/// 失败只报原因、不中断向导；凭据明文永不导入（转换层 fail-closed）。
fn import_from(src: &std::path::Path, source_name: &str, paths: &RuntimePaths, io: &mut dyn OnboardIo, lang: Lang) {
    if !src.exists() {
        io.say(&Key::OnboardImportMissing.render(lang, &[&src.display().to_string()]));
        return;
    }
    let raw = match std::fs::read_to_string(src).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => {
            io.say(&Key::OnboardImportFailed.render(lang, &[&e]));
            return;
        }
    };
    let segments = match source_name {
        "pi" => pi_providers(&raw),
        _ => opencode_providers(&raw),
    };
    match segments {
        Ok(segs) if !segs.is_empty() => {
            let models_path = paths.root().join("models.json");
            let existing = if models_path.exists() {
                std::fs::read_to_string(&models_path).ok()
            } else {
                None
            };
            match merge_imported_models(existing.as_deref(), &segs) {
                Ok(text) => {
                    // 评审 M-2：备份 + 原子重命名落盘（见 write_models_atomic）。
                    if let Err(e) = write_models_atomic(&models_path, &text) {
                        io.say(&Key::OnboardImportFailed.render(lang, &[&e]));
                    } else {
                        io.say(&Key::OnboardImportDone.render(lang, &[source_name]));
                    }
                }
                Err(e) => io.say(&Key::OnboardImportFailed.render(lang, &[&e])),
            }
        }
        Ok(_) => io.say(&Key::OnboardImportFailed.render(lang, &["no providers found"])),
        Err(e) => io.say(&Key::OnboardImportFailed.render(lang, &[&e])),
    }
}

/// 把凭据写进存储（keychain）；成功返回条目名，失败返回 `Err(原因)`。
///
/// # Errors
/// 存储不可用（非 macOS / security CLI 失败 / 值域拒绝）。
pub fn store_key(store: &dyn CredentialStore, env_var: &str, key: &str) -> Result<(), String> {
    store
        .set(SERVICE_DEFAULT, env_var, key)
        .map_err(|e| e.message(Lang::En))
}

/// 交互 IO 的注入面（`onboard` 的读行/打印都在这里，便于 PTY 测与单测）。
pub trait OnboardIo {
    /// 打印一行（到 stdout）。
    fn say(&mut self, line: &str);
    /// 读一行输入（回显可选）；EOF ⇒ `None`。
    fn read_line(&mut self, echo: bool) -> Option<String>;
    /// 用系统浏览器打开 URL（默认：不打开 —— 生产实现见 `main.rs` 的 `TermIo`）。
    ///
    /// 返回 `true` 表示「已尝试打开」（不是「成功」）；无浏览器环境返回 `false` 时
    /// 调用方会打印 URL 让用户手动打开。
    fn open_browser(&mut self, _url: &str) -> bool {
        false
    }
    /// 等用户按回车（用于「浏览器授权完回来」/设备码经浏览器授权后确认）。EOF ⇒ `false`。
    fn wait_enter(&mut self) -> bool {
        self.read_line(true).is_some()
    }
}

/// OAuth 流程的**执行器注入面**（S4）：生产用 [`soxbot_core::provider::oauth::UreqExchange`]，
/// 单测喂脚本化 HTTP（离线、确定性）。
///
/// `run` 的语义 = 「给定供应商的 OAuth 配置，跑完授权，返回要存进凭据存储的 token JSON 串」。
/// 返回 `Err` 是给用户看的原因串（**不含凭据**）。
pub trait OnboardOAuth {
    /// 跑一次授权（`oauth` 是 catalog 里的参数；`io` 用来打印 URL/设备码并等输入）。
    ///
    /// # Errors
    /// 用户取消 / 网络失败 / 被拒 / 超时（原因串供三语文案拼接）。
    fn run(
        &self,
        oauth: &soxbot_core::provider::OAuthConfig,
        io: &mut dyn OnboardIo,
        lang: Lang,
    ) -> Result<String, String>;
}

/// 生产 OAuth 执行器：`ureq` HTTP + 回环 `TcpListener` + 真时钟（S4）。
#[derive(Debug, Clone, Copy, Default)]
pub struct RealOAuth;

impl OnboardOAuth for RealOAuth {
    fn run(
        &self,
        oauth: &soxbot_core::provider::OAuthConfig,
        io: &mut dyn OnboardIo,
        lang: Lang,
    ) -> Result<String, String> {
        use soxbot_core::provider::oauth::{self as o};
        let mut clock = o::RealClock;
        run_oauth_flow(
            &o::UreqExchange,
            &mut clock,
            oauth,
            io,
            lang,
            OAuthEndpoints {
                openai: OpenAiEndpoints {
                    usercode: o::OPENAI_DEVICE_USERCODE_URL,
                    token: o::OPENAI_DEVICE_TOKEN_URL,
                    oauth_token: o::OPENAI_OAUTH_TOKEN_URL,
                    verify_url: o::OPENAI_DEVICE_VERIFY_URL,
                },
                google: GoogleEndpoints {
                    token: o::GOOGLE_TOKEN_URL,
                    load_code_assist: "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist",
                    // 从环境变量读（仓库里不放 client 凭据）。
                    client: o::GoogleClient::from_env(),
                },
            },
        )
    }
}

/// OAuth 端点集合（生产 = 代码常量；测试 = 本地 stub）。
#[derive(Debug, Clone)]
struct OAuthEndpoints {
    openai: OpenAiEndpoints,
    google: GoogleEndpoints,
}

/// OAuth 全流程（**HTTP/时钟/端点全注入**：单测可用本地 stub 覆盖每条路径）。
#[allow(clippy::too_many_arguments)]
fn run_oauth_flow(
    http: &dyn soxbot_core::provider::oauth::HttpExchange,
    clock: &mut dyn soxbot_core::provider::oauth::PollClock,
    oauth: &soxbot_core::provider::OAuthConfig,
    io: &mut dyn OnboardIo,
    lang: Lang,
    ep: OAuthEndpoints,
) -> Result<String, String> {
    {
        use soxbot_core::provider::OAuthKind;
        use soxbot_core::provider::oauth::{self as o};
        match oauth.kind() {
            OAuthKind::Pkce => {
                let pair = o::pkce_pair().map_err(|e| e.detail())?;
                let state = o::fresh_verifier().map_err(|e| e.detail())?;
                let srv = o::LoopbackServer::bind().map_err(|e| e.detail())?;
                let url = o::pkce_authorize_url(
                    &oauth.authorize_url,
                    &srv.callback_url(),
                    &pair.challenge,
                    &state,
                );
                io.say(&Key::OnboardOAuthStart.render(lang, &[&oauth.account]));
                // **始终**把授权 URL 打到终端：`open_browser` 只表示「已派发进程」，
                // 不代表浏览器真的打开（无图形会话 / `open` 静默失败时返回 true 却什么也没发生）。
                // 只在不成功时才打印 ⇒ 用户既看不到 URL 又没浏览器窗口，无从下手。
                let _ = io.open_browser(&url);
                io.say(&Key::OnboardOAuthOpenUrl.render(lang, &[&url]));
                let query = srv
                    .wait_for_callback(std::time::Duration::from_secs(300))
                    .map_err(|e| e.detail())?;
                let key =
                    o::complete_pkce(http, &oauth.exchange_url, &pair.verifier, &state, &query)
                        .map_err(|e| e.detail())?;
                // OpenRouter PKCE 换到的是**一次性 API key**（不过期、无 refresh）⇒ 存裸串。
                let tok = o::StoredOAuthToken {
                    access_token: key,
                    refresh_token: None,
                    expires_at: None,
                    account_id: None,
                    project: None,
                };
                tok.encode().map_err(|e| e)
            }
            OAuthKind::Device => {
                let pair = o::pkce_pair().map_err(|e| e.detail())?;
                let dc = o::request_device_code(
                    http,
                    &oauth.device_code_url,
                    &oauth.client_id,
                    &oauth.scope,
                    &pair.challenge,
                )
                .map_err(|e| e.detail())?;
                io.say(&Key::OnboardOAuthStart.render(lang, &[&oauth.account]));
                io.say(&Key::OnboardOAuthDeviceCode.render(lang, &[dc.best_url(), &dc.user_code]));
                let _ = io.open_browser(dc.best_url());
                let tok = o::poll_device_token(
                    http,
                    clock,
                    &oauth.token_url,
                    &oauth.client_id,
                    &dc,
                    &pair.verifier,
                    900,
                )
                .map_err(|e| e.detail())?;
                let now = o::StoredOAuthToken::now_unix();
                let stored = o::StoredOAuthToken {
                    access_token: tok.access_token,
                    refresh_token: tok.refresh_token,
                    expires_at: tok.expires_in.map(|s| now + s),
                    account_id: None,
                    project: None,
                };
                stored.encode()
            }
            OAuthKind::OpenAiDevice => {
                // ChatGPT 订阅：usercode → 轮询 → 授权码换 token（id_token 里取 account id）。
                openai_device_flow(
                    http,
                    clock,
                    io,
                    lang,
                    &oauth.account,
                    ep.openai,
                    900,
                )
            }
            OAuthKind::GooglePkce => {
                // Gemini 订阅（Code Assist）：回环 PKCE → 换 token → loadCodeAssist 取 project。
                // Google client 凭据来自环境变量（仓库不内置）；缺了就先说清楚缺哪两个变量。
                if ep.google.client.is_none() {
                    return Err(Key::OnboardOAuthMissingGoogleClient.render(
                        lang,
                        &[o::GOOGLE_CLIENT_ID_ENV, o::GOOGLE_CLIENT_SECRET_ENV],
                    ));
                }
                let pair = o::pkce_pair().map_err(|e| e.detail())?;
                let state = o::fresh_verifier().map_err(|e| e.detail())?;
                let srv = o::LoopbackServer::bind().map_err(|e| e.detail())?;
                let callback_url = srv.callback_url();
                let url = o::google_authorize_url(
                    &ep.google.client()?.client_id,
                    &callback_url,
                    &pair.challenge,
                    &state,
                );
                io.say(&Key::OnboardOAuthStart.render(lang, &[&oauth.account]));
                let _ = io.open_browser(&url);
                io.say(&Key::OnboardOAuthOpenUrl.render(lang, &[&url]));
                let query = srv
                    .wait_for_callback(std::time::Duration::from_secs(300))
                    .map_err(|e| e.detail())?;
                google_codeassist_flow(
                    http,
                    &query,
                    &state,
                    &pair.verifier,
                    &callback_url,
                    ep.google,
                )
            }
            OAuthKind::Unknown => Err("unsupported oauth kind".to_string()),
        }
    }
}

/// OpenAI 设备码流程的端点集合（生产 = 代码常量；测试 = 本地 stub）。
#[derive(Debug, Clone, Copy)]
struct OpenAiEndpoints {
    usercode: &'static str,
    token: &'static str,
    oauth_token: &'static str,
    verify_url: &'static str,
}

/// ChatGPT 订阅设备码的完整流程（**端点注入**：单测可用本地 stub 覆盖全路径）。
///
/// 返回存进凭据存储的 `StoredOAuthToken` JSON 串（含 `account_id`）。
#[allow(clippy::too_many_arguments)]
fn openai_device_flow(
    http: &dyn soxbot_core::provider::oauth::HttpExchange,
    clock: &mut dyn soxbot_core::provider::oauth::PollClock,
    io: &mut dyn OnboardIo,
    lang: Lang,
    account: &str,
    ep: OpenAiEndpoints,
    timeout_secs: u64,
) -> Result<String, String> {
    use soxbot_core::provider::oauth as o;
    let uc = o::request_openai_user_code_at(http, ep.usercode, o::OPENAI_CLIENT_ID)
        .map_err(|e| e.detail())?;
    io.say(&Key::OnboardOAuthStart.render(lang, &[account]));
    io.say(&Key::OnboardOAuthDeviceCode.render(
        lang,
        &[ep.verify_url, &uc.user_code],
    ));
    let _ = io.open_browser(ep.verify_url);
    let auth = o::poll_openai_device_token_at(http, clock, ep.token, &uc, timeout_secs)
        .map_err(|e| e.detail())?;
    let ex = o::exchange_openai_code_at(
        http,
        ep.oauth_token,
        &auth.authorization_code,
        &auth.code_verifier,
    )
    .map_err(|e| e.detail())?;
    let now = o::StoredOAuthToken::now_unix();
    let stored = o::StoredOAuthToken {
        access_token: ex.token.access_token,
        refresh_token: ex.token.refresh_token,
        expires_at: ex.token.expires_in.map(|s| now + s),
        account_id: ex.account_id,
        project: None,
    };
    stored.encode()
}

/// Google Code Assist 流程的端点集合（生产 = 代码常量；测试 = 本地 stub）。
///
/// `client` 是 Google OAuth 的 client 凭据（`client_id` + `client_secret`）：
/// **仓库里不放明文**，生产从环境变量读（见 `oauth::GoogleClient`），测试注入假值。
#[derive(Debug, Clone)]
struct GoogleEndpoints {
    token: &'static str,
    load_code_assist: &'static str,
    client: Option<soxbot_core::provider::oauth::GoogleClient>,
}

impl GoogleEndpoints {
    /// 取 Google client；没配置（环境变量未设）⇒ 明确报错（fail-closed）。
    fn client(&self) -> Result<&soxbot_core::provider::oauth::GoogleClient, String> {
        self.client.as_ref().ok_or_else(|| {
            format!(
                "missing Google OAuth client: set {} and {}",
                soxbot_core::provider::oauth::GOOGLE_CLIENT_ID_ENV,
                soxbot_core::provider::oauth::GOOGLE_CLIENT_SECRET_ENV,
            )
        })
    }
}

/// Gemini 订阅（Code Assist）PKCE 的完整流程（**端点注入**）。
///
/// `callback_query` 由调用方喂（生产由回环服务等来；单测直接给 query 对）。
/// 返回存进凭据存储的 `StoredOAuthToken` JSON 串（含 `project`）。
fn google_codeassist_flow(
    http: &dyn soxbot_core::provider::oauth::HttpExchange,
    callback_query: &[(String, String)],
    expected_state: &str,
    verifier: &str,
    callback_url: &str,
    ep: GoogleEndpoints,
) -> Result<String, String> {
    use soxbot_core::provider::oauth as o;
    // state 必须存在且匹配（CSRF 校验，同 complete_pkce 口径）。
    let got_state = o::query_get(callback_query, "state")
        .ok_or_else(|| "callback missing state".to_string())?;
    if got_state != expected_state {
        return Err("state mismatch".to_string());
    }
    let code = o::query_get(callback_query, "code")
        .ok_or_else(|| "callback missing code".to_string())?;
    let tok = o::google_exchange_code_at(http, ep.token, ep.client()?, code, verifier, callback_url)
        .map_err(|e| e.detail())?;
    // loadCodeAssist 拿 project（失败不致命：自由 tier 可以没有 project）。
    let project = o::cloudcode_load_code_assist_at(http, ep.load_code_assist, &tok.access_token, None)
        .ok()
        .and_then(|(p, _)| p);
    let now = o::StoredOAuthToken::now_unix();
    let stored = o::StoredOAuthToken {
        access_token: tok.access_token,
        refresh_token: tok.refresh_token,
        expires_at: tok.expires_in.map(|s| now + s),
        account_id: None,
        project,
    };
    stored.encode()
}

/// 一次完整引导的结果（写盘摘要）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardOutcome {
    /// 写入了哪个 provider。
    pub provider: String,
    /// 默认模型。
    pub model: String,
    /// 是否把 key 存进了凭据存储。
    pub key_stored: bool,
    /// 是否写了 config.json（否则仅 models.json）。
    pub config_written: bool,
}

/// live 模型列表拉取的**注入面**（S5）：生产用 [`RealLiveModels`]（真网络），
/// 单测喂脚本化结果（离线、确定性）。
///
/// 返回 `Ok(ids)` = 拉到了；`Err` = 拉不到（调用方**回落目录**，不视为错误）。
pub trait LiveModelsFetcher {
    /// `GET <base_url>/v1/models`（按 `api` 选鉴权头；`api_key` 可能为 `None`）。
    ///
    /// # Errors
    /// 传输/HTTP/解析失败（原因串；调用方据此回落目录）。
    fn fetch(
        &self,
        base_url: &str,
        api: &str,
        api_key: Option<&str>,
    ) -> Result<Vec<String>, String>;
}

/// 生产 live 拉取：真网络（`ureq`，30s/8MiB，非 2xx 失败）。
#[derive(Debug, Clone, Copy, Default)]
pub struct RealLiveModels;

impl LiveModelsFetcher for RealLiveModels {
    fn fetch(
        &self,
        base_url: &str,
        api: &str,
        api_key: Option<&str>,
    ) -> Result<Vec<String>, String> {
        // 离线/确定性开关：`SOXBOT_NO_LIVE_MODELS=1` ⇒ 不连网，直接回落目录。
        // （端到端用例与无网环境用；值语义沿用 `SOXBOT_NET_ENABLED` 的 0/1 习惯。）
        if matches!(
            std::env::var("SOXBOT_NO_LIVE_MODELS").as_deref(),
            Ok("1") | Ok("true") | Ok("on")
        ) {
            return Err("live model list disabled (SOXBOT_NO_LIVE_MODELS)".to_string());
        }
        soxbot_core::provider::catalog::fetch_live_models(base_url, api, api_key)
    }
}

/// 引导主流程（库的便捷入口：真 OAuth，**不拉 live 列表**）。
///
/// live 列表要联网 ⇒ **绝不放在库的默认入口里**（单测用它会碰到真实网络）。
/// 生产 CLI（`cmd_onboard`）显式调 [`run_onboard_with_live`] 并注入 [`RealLiveModels`]。
///
/// # Errors
/// 非 TTY / 写盘失败 / 用户取消（返回 `None` 表示用户取消，不写盘）。
pub fn run_onboard(
    paths: &RuntimePaths,
    lang: Lang,
    io: &mut dyn OnboardIo,
    store: Option<&dyn CredentialStore>,
    catalog: &ProviderCatalog,
) -> Result<Option<OnboardOutcome>, String> {
    run_onboard_with_live(paths, lang, io, store, catalog, &RealOAuth, None, None)
}

/// 引导主流程（OAuth 执行器可注入；**不拉 live 列表** ⇒ 模型表纯目录，单测确定性）。
///
/// # Errors
/// 同上。
pub fn run_onboard_with(
    paths: &RuntimePaths,
    lang: Lang,
    io: &mut dyn OnboardIo,
    store: Option<&dyn CredentialStore>,
    catalog: &ProviderCatalog,
    oauth_runner: &dyn OnboardOAuth,
) -> Result<Option<OnboardOutcome>, String> {
    run_onboard_with_live(paths, lang, io, store, catalog, oauth_runner, None, None)
}

/// 引导主流程全注入面（OAuth + live 模型列表）。
///
/// # Errors
/// 同上。
pub fn run_onboard_with_live(
    paths: &RuntimePaths,
    lang: Lang,
    io: &mut dyn OnboardIo,
    store: Option<&dyn CredentialStore>,
    catalog: &ProviderCatalog,
    oauth_runner: &dyn OnboardOAuth,
    live_fetch: Option<&dyn LiveModelsFetcher>,
    home: Option<&std::path::Path>,
) -> Result<Option<OnboardOutcome>, String> {
    let presets = presets_from_catalog(catalog);
    if presets.is_empty() {
        return Err(Key::OnboardNoProvider.get(lang).to_string());
    }
    io.say(Key::OnboardTitle.get(lang));
    // ⓪ 导入已有配置（pi / opencode）：仅当至少一个导入源真实存在时才问；
    // 无源 ⇒ 静默跳过。`home` 由调用方注入（生产 = `$HOME`，单测 = tempdir ⇒ 无源）。
    if let Some(home) = home {
        if home.join(".pi").join("agent").join("models.json").exists()
            || home.join(".config").join("opencode").join("opencode.json").exists() {
        io.say(Key::OnboardImportAsk.get(lang));
        if let Some(line) = io.read_line(true) {
            if let Some(choice) = parse_pick(&line, 3) {
                match choice {
                    0 => import_from(&home.join(".pi").join("agent").join("models.json"), "pi", paths, io, lang),
                    1 => import_from(&home.join(".config").join("opencode").join("opencode.json"), "opencode", paths, io, lang),
                    _ => {} // 跳过
                }
            }
        }
        }
    }
    // ① 选供应商（末尾追加 Custom provider）
    io.say(Key::OnboardPickProvider.get(lang));
    for (i, p) in presets.iter().enumerate() {
        // 认证方式进标签：OAuth 类标 "[sign in]"，API key 类标 "[API key]"。
        let auth = match p.oauth.as_ref().map(|o| o.kind()) {
            Some(soxbot_core::provider::OAuthKind::Pkce)
            | Some(soxbot_core::provider::OAuthKind::Device)
            | Some(soxbot_core::provider::OAuthKind::OpenAiDevice)
            | Some(soxbot_core::provider::OAuthKind::GooglePkce) => "sign in",
            _ => "API key",
        };
        io.say(&format!(
            "  {}) {} [{}] — {}",
            i + 1,
            p.label,
            auth,
            p.base_url
        ));
    }
    io.say(&format!("  {}) {} — {}", presets.len() + 1, Key::OnboardCustomProvider.get(lang), "api / baseUrl / apiKey"));
    let Some(line) = io.read_line(true) else {
        return Ok(None);
    };
    let Some(pi) = parse_pick(&line, presets.len() + 1) else {
        if !line.trim().is_empty() {
            io.say(&Key::OnboardBadPick.render(lang, &[line.trim()]));
        }
        return Ok(None);
    };
    // custom 分支：向导式填 api / baseUrl / id（key 在 ② 段填，与预设共用存 key + live 流程）。
    let custom_preset = if pi == presets.len() {
        io.say(Key::OnboardAskApi.get(lang));
        let Some(api_line) = io.read_line(true) else { return Ok(None); };
        let Some(api_i) = parse_pick(&api_line, CUSTOM_APIS.len()) else {
            io.say(&Key::OnboardBadPick.render(lang, &[api_line.trim()]));
            return Ok(None);
        };
        io.say(Key::OnboardAskCustomId.get(lang));
        let Some(id_line) = io.read_line(true) else { return Ok(None); };
        io.say(Key::OnboardAskBaseUrl.get(lang));
        let Some(base_line) = io.read_line(true) else { return Ok(None); };
        let base = base_line.trim().to_string();
        if !valid_base_url(&base) {
            io.say(Key::OnboardBadBaseUrl.get(lang));
            return Ok(None);
        }
        Some(custom_preset(&id_line, CUSTOM_APIS[api_i], &base))
    } else {
        None
    };
    let preset_owned;
    let preset = if let Some(cp) = custom_preset {
        preset_owned = cp;
        &preset_owned
    } else {
        &presets[pi]
    };

    // ② 认证：OAuth 类走流（S4），否则贴 API key。
    let mut key_stored = false;
    // S5：live `/v1/models` 要用的凭据（API key 或 OAuth access token）。
    let mut typed_key: Option<String> = None;
    let mut oauth_used = false;
    let oauth_account = preset
        .oauth
        .as_ref()
        .filter(|o| o.is_complete())
        .map(|o| (o.account.clone(), o.clone()));
    if let Some((account, oauth)) = oauth_account {
        oauth_used = true;
        match oauth_runner.run(&oauth, io, lang) {
            Ok(token_json) => match store {
                Some(kc) => match kc.set(SERVICE_DEFAULT, &account, &token_json) {
                    Ok(()) => {
                        io.say(&Key::OnboardOAuthDone.render(lang, &[&account]));
                        key_stored = true;
                    }
                    Err(e) => {
                        io.say(
                            &Key::OnboardKeyStoreFailed.render(lang, &[&e.message(lang), &account]),
                        );
                        return Ok(None);
                    }
                },
                None => {
                    io.say(&Key::OnboardNoKeychain.render(lang, &[&account]));
                    return Ok(None);
                }
            },
            Err(why) => {
                io.say(&Key::OnboardOAuthFailed.render(lang, &[&why]));
                return Ok(None);
            }
        }
    } else {
        io.say(&Key::OnboardAskKey.render(lang, &[&preset.env_var]));
        let Some(key) = io.read_line(false).map(|s| s.trim().to_string()) else {
            return Ok(None);
        };
        if key.is_empty() {
            io.say(Key::OnboardKeyEmpty.get(lang));
            return Ok(None);
        }
        typed_key = Some(key.clone());
        match store {
            Some(kc) => match store_key(kc, &preset.env_var, &key) {
                Ok(()) => {
                    io.say(&Key::OnboardKeyStored.render(lang, &[&preset.env_var]));
                    key_stored = true;
                }
                Err(why) => {
                    io.say(&Key::OnboardKeyStoreFailed.render(lang, &[&why, &preset.env_var]));
                }
            },
            None => {
                io.say(&Key::OnboardNoKeychain.render(lang, &[&preset.env_var]));
            }
        }
    }

    // ②b **S5**：模型表 = 目录（策展顺序）+ live `/v1/models` 的增补（能力给保守缺省）。
    //
    // live 是增补不是必需：拉不到（无网络/401/无端点）⇒ **回落目录**，向导照走。
    // 凭据来源：OAuth 存的 token JSON（取 access_token）或用户刚贴的 API key。
    let live_ids: Vec<String> = match live_fetch {
        Some(f) => {
            let key = if oauth_used {
                store
                    .and_then(|kc| preset.oauth.as_ref().map(|o| (kc, o.account.clone())))
                    .and_then(|(kc, acct)| kc.get(SERVICE_DEFAULT, &acct).ok().flatten())
                    .map(|raw| {
                        soxbot_core::provider::oauth::StoredOAuthToken::decode(&raw).access_token
                    })
            } else {
                typed_key.clone()
            };
            f.fetch(&preset.base_url, &preset.api, key.as_deref())
                .unwrap_or_default()
        }
        None => Vec::new(),
    };
    let catalog_models: Vec<soxbot_core::provider::CatalogModel> = preset
        .models
        .iter()
        .map(|m| soxbot_core::provider::CatalogModel {
            id: m.id.clone(),
            name: m.label.clone(),
            reasoning: m.reasoning,
            context_window: m.context_window,
            max_tokens: m.max_tokens,
            supports_tools: m.supports_tools,
        })
        .collect();
    let merged = soxbot_core::provider::catalog::merge_models(&catalog_models, &live_ids);
    let mut models: Vec<PresetModel> = merged
        .into_iter()
        .map(|mm| PresetModel {
            id: mm.model.id.clone(),
            label: if mm.model.name.is_empty() {
                mm.model.id.clone()
            } else {
                mm.model.name.clone()
            },
            reasoning: mm.model.reasoning,
            context_window: mm.model.context_window,
            max_tokens: mm.model.max_tokens,
            supports_tools: mm.model.supports_tools,
            caps_source: mm.caps_source,
        })
        .collect();
    // 目录为空且 live 也空 ⇒ 无模型可选（fail-closed，不写半个 provider 段）。
    if models.is_empty() && preset.models.is_empty() {
        // custom provider 且 live 拉不到模型 ⇒ 手填一个模型 id（能力用保守缺省）。
        io.say(Key::OnboardAskCustomModel.get(lang));
        if let Some(mid) = io.read_line(true).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            models.push(PresetModel {
                id: mid.clone(),
                label: mid,
                reasoning: false,
                context_window: 128_000,
                max_tokens: 4096,
                supports_tools: true,
                caps_source: soxbot_core::provider::CapsSource::Assumed,
            });
        }
    }
    if models.is_empty() {
        io.say(&Key::OnboardNoProvider.get(lang));
        return Ok(None);
    }
    // 有 live 增补（catalog 外的模型）时，如实提示一行「这些能力是假设的」。
    if models
        .iter()
        .any(|m| m.caps_source == soxbot_core::provider::CapsSource::Assumed)
    {
        io.say(&Key::OnboardAssumedCaps.render(lang, &[]));
    }

    // 下游（写 models.json）用**合并后**的模型表（含 live 增补与 capsSource）。
    let chosen_preset = ProviderPreset {
        models: models.clone(),
        ..preset.clone()
    };
    let preset = &chosen_preset;

    // ③ 选默认模型（回车 = 第一项）
    io.say(&Key::OnboardPickModel.render(lang, &[&models[0].id]));
    for (i, m) in models.iter().enumerate() {
        io.say(&format!("  {}) {} — {}", i + 1, m.label, m.id));
    }
    let model = match io.read_line(true) {
        None => return Ok(None),
        Some(l) if l.trim().is_empty() => models[0].clone(),
        Some(l) => match parse_pick(&l, models.len()) {
            Some(mi) => models[mi].clone(),
            None => {
                io.say(&Key::OnboardBadPick.render(lang, &[l.trim()]));
                return Ok(None);
            }
        },
    };

    // ④ 写盘：先建骨架（若缺）→ 写 models.json provider 段 → 改 config.json 默认值
    paths.ensure_root().map_err(|e| e.to_string())?;
    let cfg_path = paths.root().join("config.json");
    let cfg_text = if cfg_path.exists() {
        std::fs::read_to_string(&cfg_path).map_err(|e| e.to_string())?
    } else {
        // 与 `--init` 同模板建骨架（不覆盖已存在者）。
        crate::init::run_init_with(paths, false).map_err(|e| e.message(lang))?;
        std::fs::read_to_string(&cfg_path).map_err(|e| e.to_string())?
    };
    let models_path = paths.root().join("models.json");
    let existing_models = if models_path.exists() {
        Some(std::fs::read_to_string(&models_path).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let new_models = merge_models_json(existing_models.as_deref(), preset)?;
    std::fs::write(&models_path, new_models).map_err(|e| e.to_string())?;
    let new_cfg = patch_config_json(&cfg_text, &preset.id, &model.id)?;
    std::fs::write(&cfg_path, new_cfg).map_err(|e| e.to_string())?;
    io.say(&Key::OnboardWritten.render(
        lang,
        &[&preset.id, &model.id, &paths.root().display().to_string()],
    ));
    Ok(Some(OnboardOutcome {
        provider: preset.id.clone(),
        model: model.id.clone(),
        key_stored,
        config_written: true,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::accept_with_retry;

    /// 测试用 Google OAuth client（**与真实值无关**：仓库里不放任何 client 凭据）。
    fn test_google_client() -> soxbot_core::provider::oauth::GoogleClient {
        soxbot_core::provider::oauth::GoogleClient {
            client_id: "test-client-id.apps.googleusercontent.com".into(),
            client_secret: "test-client-secret".into(),
        }
    }

    /// pi 导入：数组 models → 对象段；`$ENV` 引用保留，明文 key 拒绝（R13）。
    #[test]
    fn pi_import_converts_array_models_and_refuses_plaintext_key() {
        let raw: serde_json::Value = serde_json::from_str(r#"{
            "providers": { "jingyuan": {
                "baseUrl": "https://gateway.jingyuan.ai/v1",
                "api": "openai-completions",
                "apiKey": "$JINGYUAN_KEY",
                "models": [ { "id": "glm-5.3", "name": "Glm 5.3", "contextWindow": 300000, "maxTokens": 4096, "reasoning": true } ]
            } }
        }"#).expect("fixture");
        let segs = pi_providers(&raw).expect("import ok");
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].1["api"], "openai-completions");
        assert_eq!(segs[0].1["apiKey"], "$JINGYUAN_KEY");
        assert_eq!(segs[0].1["models"]["glm-5.3"]["contextWindow"], 300000);
        let plain: serde_json::Value = serde_json::from_str(r#"{
            "providers": { "x": { "baseUrl": "https://x.example", "api": "openai-completions", "apiKey": "sk-secret", "models": [ { "id": "m" } ] } }
        }"#).expect("fixture");
        assert!(pi_providers(&plain).is_err(), "明文 key 必须拒绝");
    }

    /// opencode 导入：npm 判 api、options.baseURL、limit → contextWindow/maxTokens。
    #[test]
    fn opencode_import_maps_npm_and_limit() {
        let raw: serde_json::Value = serde_json::from_str(r#"{
            "provider": { "local": {
                "npm": "@ai-sdk/openai-compatible",
                "options": { "baseURL": "http://localhost:8080/v1" },
                "models": { "qwen3.6-claude": { "id": "qwen3.6-claude", "tools": true, "limit": { "context": 32768, "output": 8192 } } }
            } }
        }"#).expect("fixture");
        let segs = opencode_providers(&raw).expect("import ok");
        assert_eq!(segs[0].1["api"], "openai-completions");
        assert_eq!(segs[0].1["baseUrl"], "http://localhost:8080/v1");
        assert_eq!(segs[0].1["models"]["qwen3.6-claude"]["maxTokens"], 8192);
        assert!(!segs[0].1.as_object().expect("seg object").contains_key("apiKey"), "无 apiKey 不得凭空生成");
    }

    /// custom preset：空 id 默认 custom，env var 派生与 `$ENV` 引用成对。
    #[test]
    fn custom_preset_derives_env_var_from_id() {
        let p = custom_preset("", "openai-responses", " https://api.example.com/ ");
        assert_eq!(p.id, "custom");
        assert_eq!(p.api, "openai-responses");
        assert_eq!(p.base_url, "https://api.example.com/");
        assert_eq!(p.env_var, "SOXBOT_CUSTOM");
        assert_eq!(p.api_key_ref, "$SOXBOT_CUSTOM");
        assert!(p.oauth.is_none());
        assert!(valid_base_url("https://x.example") && !valid_base_url("x.example"));
    }

    /// 序号解析：1 基、越界/空/非数字 ⇒ None。
    #[test]
    fn parse_pick_is_one_based_and_total() {
        assert_eq!(parse_pick("1", 3), Some(0));
        assert_eq!(parse_pick("3", 3), Some(2));
        assert_eq!(parse_pick(" 2 ", 3), Some(1));
        assert_eq!(parse_pick("0", 3), None);
        assert_eq!(parse_pick("4", 3), None);
        assert_eq!(parse_pick("", 3), None);
        assert_eq!(parse_pick("x", 3), None);
    }

    /// builtin catalog → 向导可选表（S3 起数据驱动）。
    fn builtin_presets() -> Vec<ProviderPreset> {
        presets_from_catalog(&ProviderCatalog::builtin())
    }

    /// 预设表：id 唯一、baseUrl 不带尾 `/v1`、apiKey 为 `$VAR`（R13）、至少 1 个模型。
    #[test]
    fn presets_are_well_formed() {
        let presets = builtin_presets();
        assert!(presets.len() >= 2, "至少两家可选：{}", presets.len());
        let mut seen = std::collections::BTreeSet::new();
        for p in &presets {
            assert!(seen.insert(p.id.clone()), "preset id 重复：{}", p.id);
            assert!(
                !p.base_url.trim_end_matches('/').ends_with("/v1"),
                "baseUrl 不得带尾 /v1（客户端再拼 /v1/…）：{}",
                p.base_url
            );
            assert!(p.api_key_ref.starts_with('$'), "R13: {}", p.api_key_ref);
            assert_eq!(p.api_key_ref.trim_start_matches('$'), p.env_var);
            assert!(!p.models.is_empty());
            assert!(
                p.models
                    .iter()
                    .all(|m| m.context_window > 0 && m.max_tokens > 0)
            );
        }
    }

    /// **S3 数据驱动**：向导的预设表来自 catalog（不再硬编码）；改 JSON 即改向导。
    #[test]
    fn presets_come_from_catalog_not_hardcoded() {
        // 构建一份「只有一家」的目录 ⇒ 向导只能看到这一家（且它的模型字段逐值透传）。
        let raw = r#"{"schemaVersion":1,"updatedAt":"2026-12-21","providers":[
            {"id":"solo","label":"Solo","auth":"api_key","api":"openai-completions",
             "baseUrl":"https://solo.example","envVar":"SOLO_KEY","source":"test",
             "models":[{"id":"m1","name":"M1","reasoning":true,"contextWindow":1234,"maxTokens":99,"supportsTools":false}]},
            {"id":"hidden","label":"Hidden","auth":"unknown","api":"openai-completions",
             "baseUrl":"https://h.example","envVar":"H_KEY","source":"test",
             "models":[{"id":"x","contextWindow":1,"maxTokens":1}]}]}"#;
        let cat = ProviderCatalog::parse(raw).expect("parse");
        let presets = presets_from_catalog(&cat);
        assert_eq!(presets.len(), 1, "只有 auth 已知且可用的进向导");
        let p = &presets[0];
        assert_eq!(p.id, "solo");
        assert_eq!(
            p.api_key_ref, "$SOLO_KEY",
            "apiKey 引用由 envVar 生成（R13）"
        );
        assert_eq!(p.models.len(), 1);
        let m = &p.models[0];
        assert_eq!((m.id.as_str(), m.label.as_str()), ("m1", "M1"));
        assert_eq!((m.context_window, m.max_tokens), (1234, 99));
        assert!(m.reasoning);
        assert!(!m.supports_tools, "supportsTools 透传，不默认写成 true");

        // 模型缺 name ⇒ 展示名回落 id（不出现空白行）。
        let raw2 = raw.replace(r#""name":"M1","#, "");
        let cat2 = ProviderCatalog::parse(&raw2).expect("parse");
        assert_eq!(presets_from_catalog(&cat2)[0].models[0].label, "m1");
    }

    /// 目录空 / 全不可选 ⇒ 向导 fail-closed（不写盘、给出明确错误）。
    #[test]
    fn run_onboard_fails_closed_when_catalog_has_no_usable_provider() {
        let raw = r#"{"schemaVersion":1,"providers":[
            {"id":"hidden","label":"H","auth":"unknown","api":"openai-completions","baseUrl":"https://h","envVar":"H"}]}"#;
        let cat = ProviderCatalog::parse(raw).expect("parse");
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("1")]);
        let err = run_onboard(&paths, Lang::En, &mut io, None, &cat).unwrap_err();
        assert!(err.contains("catalog"), "错误应说明是目录问题：{err}");
        assert!(!paths.root().join("models.json").exists());
    }

    /// models 段生成 + merge：新建 / 保留既有 provider。
    #[test]
    fn merge_models_json_creates_and_preserves() {
        let presets = builtin_presets();
        // S4：presets[0]（OpenRouter）现在是 OAuth 类，models.json 写 `auth` 而非 `apiKey`。
        // 这条断言针对 API key 形态，所以取一家 API key 供应商（Claude）。
        let p = presets
            .iter()
            .find(|p| p.oauth.is_none())
            .expect("an api-key preset");
        let fresh = merge_models_json(None, p).expect("新建");
        let v: serde_json::Value = serde_json::from_str(&fresh).expect("json");
        assert_eq!(v["providers"][&p.id]["api"], p.api);
        assert_eq!(v["providers"][&p.id]["baseUrl"], p.base_url);
        assert_eq!(v["providers"][&p.id]["apiKey"], p.api_key_ref);
        assert!(v["providers"][&p.id]["models"].is_object());

        let other = r#"{"providers":{"keep":{"api":"openai-completions","baseUrl":"http://x","models":{"m":{"contextWindow":1,"maxTokens":1}}}}}"#;
        let merged = merge_models_json(Some(other), p).expect("merge");
        let vm: serde_json::Value = serde_json::from_str(&merged).expect("json");
        assert!(
            vm["providers"]["keep"].is_object(),
            "既有 provider 必须保留"
        );
        assert!(vm["providers"][&p.id].is_object(), "新 provider 必须写入");
    }

    /// **S1/S2**：`merge_models_json` / `patch_config_json` 的错误分支必须**如实报错**，
    /// 不能静默改写（models.json 被用户手改成数组/标量时，写进去等于毁配置）。
    #[test]
    fn merge_and_patch_fail_closed_on_wrong_shapes() {
        let p = builtin_presets().into_iter().next().expect("至少一家");

        // models.json 根不是对象（数组）⇒ 报错，不覆写。
        let e = merge_models_json(Some("[]"), &p).unwrap_err();
        assert!(e.contains("root is not an object"), "{e}");
        // providers 不是对象 ⇒ 报错。
        let e = merge_models_json(Some(r#"{"providers":[]}"#), &p).unwrap_err();
        assert!(e.contains("providers is not an object"), "{e}");
        // 坏 JSON ⇒ 报错（含解析信息）。
        assert!(merge_models_json(Some("{oops"), &p).is_err());

        // config.json 根不是对象 ⇒ 报错。
        let e = patch_config_json("[]", "p", "m").unwrap_err();
        assert!(e.contains("root is not an object"), "{e}");
        // 坏 JSON ⇒ 报错。
        assert!(patch_config_json("{oops", "p", "m").is_err());
        // 合法 JSON 但过不了 runtime 复验（缺必填）⇒ 报错，不返回「看似成功」的文本。
        assert!(patch_config_json(r#"{"schema_version":1}"#, "p", "m").is_err());
    }

    /// **S5（D5）**：`provider_json` 必须把 `capsSource` 写进每个模型段——
    /// 目录命中写 `catalog`，live 增补写 `assumed`（用户与排障一眼可辨「这能力是猜的」）。
    #[test]
    fn provider_json_carries_caps_source_for_both_values() {
        use soxbot_core::provider::CapsSource;
        let mut p = builtin_presets().into_iter().next().expect("至少一家");
        p.models = vec![
            PresetModel {
                id: "from-catalog".into(),
                label: "From Catalog".into(),
                reasoning: true,
                context_window: 1000,
                max_tokens: 100,
                supports_tools: true,
                caps_source: CapsSource::Catalog,
            },
            PresetModel {
                id: "from-live".into(),
                label: String::new(),
                reasoning: false,
                context_window: 128000,
                max_tokens: 8000,
                supports_tools: true,
                caps_source: CapsSource::Assumed,
            },
        ];
        let v = provider_json(&p);
        assert_eq!(v["models"]["from-catalog"]["capsSource"], "catalog");
        assert_eq!(v["models"]["from-live"]["capsSource"], "assumed");
        // 能力字段照抄（不做二次推算）。
        assert_eq!(v["models"]["from-live"]["contextWindow"], 128000);
        assert_eq!(v["models"]["from-live"]["maxTokens"], 8000);
    }

    /// **S4（D8）**：`provider_json` 的 `auth` 与 `apiKey` **互斥**——OAuth 类写 `auth`、
    /// 不写 `apiKey`；API key 类反之。两者同时出现会被加载期拒绝，所以生成阶段就要分开。
    #[test]
    fn provider_json_never_writes_auth_and_api_key_together() {
        let presets = builtin_presets();
        for p in &presets {
            let v = provider_json(p);
            let has_auth = v.get("auth").is_some();
            let has_key = v.get("apiKey").is_some();
            assert!(
                has_auth ^ has_key,
                "{}: auth={has_auth} apiKey={has_key} —— 必须恰好一个",
                p.id
            );
            if has_auth {
                assert_eq!(v["auth"]["kind"], "oauth", "{}: kind 必须是 oauth", p.id);
                assert!(
                    v["auth"]["account"].as_str().is_some_and(|s| !s.is_empty()),
                    "{}: account 不能为空",
                    p.id
                );
            }
        }
    }

    /// **评审 M-2**：导入合并后复验最终文本——既有 `models.json` 本身非法
    /// （明文 apiKey）时，合并不得放行（调用方不落盘，不覆盖既有文件）。
    #[test]
    fn merge_imported_models_rejects_illegal_existing_file() {
        let existing = r#"{
            "providers": {
                "bad": {
                    "api": "openai-completions",
                    "baseUrl": "https://x.example",
                    "apiKey": "sk-plaintext",
                    "models": { "m": { "name": "m", "contextWindow": 1, "maxTokens": 1 } }
                }
            }
        }"#;
        let seg = serde_json::json!({
            "api": "openai-completions",
            "baseUrl": "https://ok.example",
            "models": { "m": { "name": "m", "contextWindow": 1, "maxTokens": 1 } }
        });
        let e = merge_imported_models(Some(existing), &[("ok".to_string(), seg.clone())])
            .expect_err("既有文件含明文 apiKey ⇒ 复验必须拒");
        assert!(e.contains("revalidation"), "应报复验失败：{e}");

        // 反向对照：既有文件合法时合并放行。
        let ok_existing = r#"{
            "providers": {
                "good": {
                    "api": "openai-completions",
                    "baseUrl": "https://good.example",
                    "apiKey": "$GOOD_KEY",
                    "models": { "m": { "name": "m", "contextWindow": 1, "maxTokens": 1 } }
                }
            }
        }"#;
        let out = merge_imported_models(Some(ok_existing), &[("ok".to_string(), seg)])
            .expect("合法既有文件应放行");
        assert!(out.contains("\"good\"") && out.contains("\"ok\""));
    }

    /// **评审 M-2**：`write_models_atomic`——首次写无备份、覆盖写备份旧内容、
    /// 临时文件不残留、父目录缺失 fail-closed。
    #[test]
    fn write_models_atomic_first_write_and_overwrite_backup() {
        let dir = std::env::temp_dir().join(format!("soxbot-onboard-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let path = dir.join("models.json");

        // 首次写：无既有文件 ⇒ 无 .bak，内容落盘，.tmp 不残留。
        write_models_atomic(&path, "{\"providers\":{}}").expect("首次写");
        assert_eq!(std::fs::read_to_string(&path).expect("读回"), "{\"providers\":{}}");
        assert!(!dir.join("models.json.bak").exists(), "首次写不应产生备份");
        assert!(!dir.join("models.json.tmp").exists(), "临时文件应已重命名");

        // 覆盖写：旧内容进 .bak，新内容落盘。
        write_models_atomic(&path, "{\"providers\":{\"x\":{}}}").expect("覆盖写");
        assert_eq!(std::fs::read_to_string(&dir.join("models.json.bak")).expect("读备份"), "{\"providers\":{}}");
        assert!(std::fs::read_to_string(&path).expect("读新文件").contains("\"x\""));

        // 父目录缺失：fail-closed，不静默成功。
        assert!(write_models_atomic(&dir.join("no-such-dir/models.json"), "{}").is_err());

        // 备份失败（`.bak` 已是目录）：fail-closed，目标文件保持旧内容。
        std::fs::remove_file(dir.join("models.json.bak")).expect("清旧 .bak 文件");
        std::fs::create_dir_all(dir.join("models.json.bak")).expect("建 .bak 目录");
        assert!(write_models_atomic(&path, "{\"providers\":{\"y\":{}}}").is_err());
        assert_eq!(
            std::fs::read_to_string(&path).expect("读旧文件"),
            "{\"providers\":{\"x\":{}}}",
            "备份失败时不得覆盖目标"
        );
        std::fs::remove_dir_all(dir.join("models.json.bak")).expect("清 .bak 目录");

        // rename 失败（目标是非空目录）：fail-closed，不静默成功。
        let dest_dir = dir.join("dest");
        std::fs::create_dir_all(dest_dir.join("inner")).expect("建目标目录");
        assert!(write_models_atomic(&dest_dir, "{}").is_err());
        assert!(dest_dir.join("inner").exists(), "目标目录不应被破坏");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// config 补丁：改 defaultProvider/defaultModel 且过 runtime 复验。
    #[test]
    fn patch_config_json_sets_defaults_and_validates() {
        let base = r#"{"schema_version":1,"defaultProvider":"openai","defaultModel":"gpt-4o","defaultThinkingLevel":"off","sessionDir":"/tmp/s","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"/tmp/l"}}"#;
        let out =
            patch_config_json(base, "openrouter", "anthropic/claude-sonnet-4.6").expect("patch");
        let v: serde_json::Value = serde_json::from_str(&out).expect("json");
        assert_eq!(v["defaultProvider"], "openrouter");
        assert_eq!(v["defaultModel"], "anthropic/claude-sonnet-4.6");
        // **S2（D4）**：凭据写进存储的同一动作把 useKeychain 打开——否则凭据写了没人读。
        assert_eq!(v["useKeychain"], true, "onboard 必须打开 useKeychain");
        soxbot_runtime::config::Config::from_json_validated(&out).expect("复验");
        let cfg = soxbot_runtime::config::Config::from_json_validated(&out).expect("parse");
        assert!(cfg.use_keychain, "反序列化后 use_keychain 必须为 true");
    }

    /// **评审 M-2**：`import_from` 端到端——合法 pi 源导入后 `models.json` 落盘
    /// 且含导入段；既有非法 `models.json` 时复验拒绝且既有文件不被覆盖。
    #[test]
    fn import_from_writes_models_json_and_refuses_illegal_existing() {
        struct CollectIo {
            said: Vec<String>,
        }
        impl OnboardIo for CollectIo {
            fn say(&mut self, line: &str) {
                self.said.push(line.to_string());
            }
            fn read_line(&mut self, _echo: bool) -> Option<String> {
                None
            }
        }
        let dir = tempfile::tempdir().expect("tmpdir");
        let src = dir.path().join("pi-models.json");
        std::fs::write(
            &src,
            r#"{
                "providers": {
                    "jingyuan": {
                        "baseUrl": "https://gateway.jingyuan.ai/v1",
                        "api": "openai-completions",
                        "apiKey": "$JINGYUAN_KEY",
                        "models": [ { "id": "glm-5.3", "name": "Glm 5.3", "contextWindow": 300000, "maxTokens": 4096 } ]
                    }
                }
            }"#,
        )
        .expect("写源文件");
        let paths = RuntimePaths::from_root(dir.path().join("root"));
        std::fs::create_dir_all(paths.root()).expect("建 root");
        let mut io = CollectIo { said: Vec::new() };
        import_from(&src, "pi", &paths, &mut io, Lang::En);
        let written = std::fs::read_to_string(paths.root().join("models.json")).expect("应落盘");
        assert!(written.contains("jingyuan"), "导入段应落盘：{written}");
        assert!(io.said.iter().any(|l| l.contains("Imported config from pi")), "应提示导入成功：{:?}", io.said);

        // 既有非法文件：复验拒绝，不覆盖既有内容。
        let bad = r#"{"providers":{"bad":{"api":"openai-completions","baseUrl":"https://x.example","apiKey":"sk-plaintext","models":{"m":{"name":"m","contextWindow":1,"maxTokens":1}}}}}"#;
        std::fs::write(paths.root().join("models.json"), bad).expect("写非法既有文件");
        let mut io2 = CollectIo { said: Vec::new() };
        import_from(&src, "pi", &paths, &mut io2, Lang::En);
        assert_eq!(
            std::fs::read_to_string(paths.root().join("models.json")).expect("读既有文件"),
            bad,
            "非法既有文件不得被覆盖"
        );
        assert!(
            io2.said.iter().any(|l| l.contains("failed") || l.contains("error")),
            "应提示失败：{:?}",
            io2.said
        );

        // 落盘失败：models.json 是目录 ⇒ write_models_atomic 的 rename 失败，
        // import_from 应提示失败而非 panic/静默成功。
        std::fs::remove_file(paths.root().join("models.json")).expect("清非法文件");
        std::fs::create_dir_all(paths.root().join("models.json")).expect("建目录");
        let mut io3 = CollectIo { said: Vec::new() };
        import_from(&src, "pi", &paths, &mut io3, Lang::En);
        assert!(
            io3.said.iter().any(|l| l.contains("Import failed")),
            "落盘失败应提示：{:?}",
            io3.said
        );
    }

    /// 引导主流程（注入 IO + MemoryKeychain）：走完三步写盘，明文 key 不进 models.json。
    #[test]
    fn run_onboard_e2e_with_injected_io() {
        use soxbot_core::provider::keychain::MemoryKeychain;
        struct ScriptIo {
            answers: Vec<String>,
            said: Vec<String>,
        }
        impl OnboardIo for ScriptIo {
            fn say(&mut self, line: &str) {
                self.said.push(line.to_string());
            }
            fn read_line(&mut self, _echo: bool) -> Option<String> {
                if self.answers.is_empty() {
                    None
                } else {
                    Some(self.answers.remove(0))
                }
            }
        }
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path());
        let kc = MemoryKeychain::new();
        let mut io = ScriptIo {
            // S4：序号 2 = Claude（API key 类）；序号 1 现在是 OAuth 流。
            answers: vec!["2".into(), "sk-secret-xyz".into(), "2".into()],
            said: Vec::new(),
        };
        let out = run_onboard(
            &paths,
            Lang::En,
            &mut io,
            Some(&kc),
            &ProviderCatalog::builtin(),
        )
        .expect("onboard")
        .expect("not cancelled");
        assert_eq!(out.provider, "claude");
        assert_eq!(out.model, "claude-sonnet-5-5", "catalog 第 2 项");
        assert!(out.key_stored);
        // 明文 key 绝不落盘
        let models = std::fs::read_to_string(paths.root().join("models.json")).expect("models");
        assert!(
            !models.contains("sk-secret-xyz"),
            "明文 key 不得进 models.json"
        );
        assert!(
            models.contains("$ANTHROPIC_API_KEY"),
            "Claude 的 apiKey 引用"
        );
        let cfg = std::fs::read_to_string(paths.root().join("config.json")).expect("config");
        assert!(cfg.contains("\"defaultProvider\": \"claude\""));
        assert!(cfg.contains(&format!("\"defaultModel\": \"{}\"", out.model)));
        // 凭据进了存储（条目 = 环境变量名）
        assert_eq!(
            kc.get(SERVICE_DEFAULT, "ANTHROPIC_API_KEY")
                .unwrap()
                .as_deref(),
            Some("sk-secret-xyz")
        );
    }

    /// 取消路径（空输入）不写盘。
    #[test]
    fn run_onboard_cancel_writes_nothing() {
        struct EmptyIo;
        impl OnboardIo for EmptyIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                Some(String::new())
            }
        }
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path());
        let out = run_onboard(
            &paths,
            Lang::En,
            &mut EmptyIo,
            None,
            &ProviderCatalog::builtin(),
        )
        .expect("ok");
        assert!(out.is_none(), "空序号 = 取消");
        assert!(!paths.root().join("models.json").exists());
        assert!(!paths.root().join("config.json").exists());
    }

    /// 可编排的 IO 夹具：按序吐答案，记录所有 `say` 文本。
    struct ScriptIo2 {
        answers: Vec<Option<String>>,
        said: Vec<String>,
    }
    impl ScriptIo2 {
        fn new(ans: Vec<Option<&str>>) -> Self {
            Self {
                answers: ans.into_iter().map(|a| a.map(str::to_string)).collect(),
                said: Vec::new(),
            }
        }
        fn next(&mut self) -> Option<String> {
            if self.answers.is_empty() {
                None
            } else {
                self.answers.remove(0)
            }
        }
    }
    impl OnboardIo for ScriptIo2 {
        fn say(&mut self, line: &str) {
            self.said.push(line.to_string());
        }
        fn read_line(&mut self, _echo: bool) -> Option<String> {
            self.next()
        }
    }

    /// 测试用 OAuth 桩：成功返回一次性 token JSON（S4 形态），记录被调的 account。
    struct StubOAuth;
    impl OnboardOAuth for StubOAuth {
        fn run(
            &self,
            oauth: &soxbot_core::provider::OAuthConfig,
            _io: &mut dyn OnboardIo,
            _lang: Lang,
        ) -> Result<String, String> {
            assert_eq!(oauth.account, "OPENROUTER_OAUTH");
            assert_eq!(oauth.kind(), soxbot_core::provider::OAuthKind::Pkce);
            Ok(r#"{"access_token":"sk-or-v1-oauth"}"#.to_string())
        }
    }

    fn tmp_paths2() -> (tempfile::TempDir, RuntimePaths) {
        let d = tempfile::tempdir().expect("tmpdir");
        let p = RuntimePaths::from_root(d.path());
        (d, p)
    }

    /// EOF 于第一步 ⇒ 取消，不写盘。
    #[test]
    fn run_onboard_eof_at_provider_cancels() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![None]);
        let out =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).expect("ok");
        assert!(out.is_none());
        assert!(!paths.root().join("models.json").exists());
    }

    /// 无效序号 ⇒ 报 `OnboardBadPick` 并取消。
    #[test]
    fn run_onboard_invalid_provider_index_cancels_with_message() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("99")]);
        let out =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).expect("ok");
        assert!(out.is_none());
        assert!(
            io.said.iter().any(|s| s.contains("invalid choice")),
            "{:?}",
            io.said
        );
        assert!(!paths.root().join("models.json").exists());
    }

    /// 第二步空 key ⇒ `OnboardKeyEmpty`，不写盘（且不碰存储）。
    #[test]
    fn run_onboard_empty_key_cancels_before_writing() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("2"), Some("   ")]);
        let out =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).expect("ok");
        assert!(out.is_none());
        assert!(
            io.said.iter().any(|s| s.contains("no key entered")),
            "{:?}",
            io.said
        );
        assert!(!paths.root().join("models.json").exists());
    }

    /// 第二步 EOF ⇒ 取消。
    #[test]
    fn run_onboard_eof_at_key_cancels() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("2"), None]);
        let out =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).expect("ok");
        assert!(out.is_none());
    }

    /// 第三步回车 = 取第一项；且无存储（store=None）时提示 export 变量。
    #[test]
    fn run_onboard_enter_picks_first_model_and_reports_no_keychain() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("2"), Some("sk-x"), Some("")]);
        let out = run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin())
            .expect("ok")
            .expect("completed");
        assert_eq!(out.provider, "claude");
        assert_eq!(out.model, "claude-opus-5-5", "回车应取第一项");
        assert!(!out.key_stored, "无 store ⇒ key_stored=false");
        assert!(
            io.said.iter().any(|s| s.contains("export")),
            "{:?}",
            io.said
        );
    }

    /// 第三步无效序号 ⇒ 报错并取消（已不在写盘前）。
    #[test]
    fn run_onboard_invalid_model_index_cancels() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("2"), Some("sk-x"), Some("9")]);
        let out =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).expect("ok");
        assert!(out.is_none());
        assert!(!paths.root().join("models.json").exists());
    }

    /// 第三步 EOF ⇒ 取消。
    #[test]
    fn run_onboard_eof_at_model_cancels() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("2"), Some("sk-x"), None]);
        let out =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).expect("ok");
        assert!(out.is_none());
    }

    /// 存储写失败 ⇒ 仍继续完成（模型与配置文件照常写），并提示失败原因。
    #[test]
    fn run_onboard_store_failure_still_finishes() {
        use soxbot_core::provider::keychain::{CredentialStore, KeychainError, MemoryKeychain};
        struct FailingKc;
        impl CredentialStore for FailingKc {
            fn get(&self, _: &str, _: &str) -> Result<Option<String>, KeychainError> {
                Ok(None)
            }
            fn set(&self, _: &str, _: &str, _: &str) -> Result<(), KeychainError> {
                Err(KeychainError::NotFound)
            }
            fn delete(&self, _: &str, _: &str) -> Result<(), KeychainError> {
                Ok(())
            }
        }
        let _ = MemoryKeychain::new();
        let (_d, paths) = tmp_paths2();
        let kc = FailingKc;
        let mut io = ScriptIo2::new(vec![Some("2"), Some("sk-x"), Some("2")]);
        let out = run_onboard(
            &paths,
            Lang::En,
            &mut io,
            Some(&kc),
            &ProviderCatalog::builtin(),
        )
        .expect("ok")
        .expect("completed");
        assert!(!out.key_stored, "store 失败 ⇒ key_stored=false");
        assert!(
            io.said.iter().any(|s| s.contains("failed to store")),
            "{:?}",
            io.said
        );
        assert!(paths.root().join("models.json").exists(), "配置仍应写出");
    }

    /// 已有 models.json + config.json ⇒ 不覆盖他人 provider，只改默认值与新增段。
    #[test]
    fn run_onboard_preserves_existing_providers_and_config() {
        let (_d, paths) = tmp_paths2();
        std::fs::create_dir_all(paths.root()).unwrap();
        let cfg0 = r#"{"schema_version":1,"defaultProvider":"keep","defaultModel":"km","defaultThinkingLevel":"off","sessionDir":"/tmp/s","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"/tmp/l"},"useKeychain":true}"#;
        std::fs::write(paths.root().join("config.json"), cfg0).unwrap();
        let models0 = r#"{"providers":{"keep":{"api":"openai-completions","baseUrl":"http://x","models":{"km":{"contextWindow":1000,"maxTokens":100}}}}}"#;
        std::fs::write(paths.root().join("models.json"), models0).unwrap();
        let mut io = ScriptIo2::new(vec![Some("2"), Some("sk-y"), Some("2")]);
        let out = run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin())
            .unwrap()
            .unwrap();
        let models = std::fs::read_to_string(paths.root().join("models.json")).unwrap();
        assert!(models.contains("\"keep\""), "既有 provider 必须保留");
        assert!(models.contains("\"claude\""), "新 provider 必须写入");
        let cfg = std::fs::read_to_string(paths.root().join("config.json")).unwrap();
        assert!(cfg.contains("\"useKeychain\": true"), "其余配置键不得丢");
        assert!(cfg.contains(&format!("\"defaultProvider\": \"{}\"", out.provider)));
    }

    /// S4：OAuth 类供应商（序号 1 = OpenRouter）走 OAuth 流，不走「贴 key」。
    ///
    /// 断言：models.json 写 `auth: {kind:"oauth", account:"OPENROUTER_OAUTH"}`（**无 apiKey**），
    /// 凭据存储条目 = account，内容为 OAuth token JSON。
    #[test]
    fn run_onboard_oauth_provider_writes_auth_field_and_stores_token() {
        use soxbot_core::provider::keychain::MemoryKeychain;
        struct StubOAuth;
        impl OnboardOAuth for StubOAuth {
            fn run(
                &self,
                oauth: &soxbot_core::provider::OAuthConfig,
                _io: &mut dyn OnboardIo,
                _lang: Lang,
            ) -> Result<String, String> {
                assert_eq!(oauth.account, "OPENROUTER_OAUTH");
                assert_eq!(oauth.kind(), soxbot_core::provider::OAuthKind::Pkce);
                Ok(r#"{"access_token":"sk-or-v1-oauth"}"#.to_string())
            }
        }
        let (_d, paths) = tmp_paths2();
        let kc = MemoryKeychain::new();
        let mut io = ScriptIo2::new(vec![Some("1"), Some("1")]);
        let out = run_onboard_with(
            &paths,
            Lang::En,
            &mut io,
            Some(&kc),
            &ProviderCatalog::builtin(),
            &StubOAuth,
        )
        .expect("onboard")
        .expect("completed");
        assert_eq!(out.provider, "openrouter");
        assert!(out.key_stored, "OAuth token 应写入凭据存储");
        // 模型选择：用户在第 2 个输入填了 "1"（OAuth 不再问 key，所以是第 2 个输入）
        let models = std::fs::read_to_string(paths.root().join("models.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&models).unwrap();
        let or = &v["providers"]["openrouter"];
        assert_eq!(or["auth"]["kind"], "oauth", "{or}");
        assert_eq!(or["auth"]["account"], "OPENROUTER_OAUTH", "{or}");
        assert!(
            or.get("apiKey").is_none(),
            "OAuth 类不得同时写 apiKey（S2 互斥）"
        );
        // 凭据条目 = account；内容是 token JSON（含 access_token）
        let stored = kc
            .get(SERVICE_DEFAULT, "OPENROUTER_OAUTH")
            .unwrap()
            .expect("token stored");
        assert!(stored.contains("sk-or-v1-oauth"), "{stored}");
        let tok = soxbot_core::provider::oauth::StoredOAuthToken::decode(&stored);
        assert_eq!(tok.access_token, "sk-or-v1-oauth");
        // 明文 token 不进 models.json
        assert!(!models.contains("sk-or-v1-oauth"));
    }

    /// S4：OAuth 失败 ⇒ 不写盘（不落半个 provider 段）。
    #[test]
    fn run_onboard_oauth_failure_writes_nothing() {
        use soxbot_core::provider::keychain::MemoryKeychain;
        struct FailOAuth;
        impl OnboardOAuth for FailOAuth {
            fn run(
                &self,
                _oauth: &soxbot_core::provider::OAuthConfig,
                _io: &mut dyn OnboardIo,
                _lang: Lang,
            ) -> Result<String, String> {
                Err("HTTP 403: access_denied".to_string())
            }
        }
        let (_d, paths) = tmp_paths2();
        let kc = MemoryKeychain::new();
        let mut io = ScriptIo2::new(vec![Some("1")]);
        let out = run_onboard_with(
            &paths,
            Lang::En,
            &mut io,
            Some(&kc),
            &ProviderCatalog::builtin(),
            &FailOAuth,
        )
        .expect("ok");
        assert!(out.is_none(), "OAuth 失败 ⇒ 取消（不写盘）");
        assert!(!paths.root().join("models.json").exists());
        assert!(!paths.root().join("config.json").exists());
        assert!(
            io.said
                .iter()
                .any(|s| s.contains("OAuth authorization failed")),
            "{:?}",
            io.said
        );
    }

    /// S4：设备码类（序号 6 = Qwen Coder）也走 OAuth 流，account = QWEN_OAUTH。
    #[test]
    fn run_onboard_device_provider_uses_oauth_and_stores_token() {
        use soxbot_core::provider::keychain::MemoryKeychain;
        struct StubDevice;
        impl OnboardOAuth for StubDevice {
            fn run(
                &self,
                oauth: &soxbot_core::provider::OAuthConfig,
                _io: &mut dyn OnboardIo,
                _lang: Lang,
            ) -> Result<String, String> {
                assert_eq!(oauth.account, "QWEN_OAUTH");
                assert_eq!(oauth.kind(), soxbot_core::provider::OAuthKind::Device);
                Ok(r#"{"access_token":"qwen-at","refresh_token":"qwen-rt","expires_at":9999999999}"#.to_string())
            }
        }
        let (_d, paths) = tmp_paths2();
        let kc = MemoryKeychain::new();
        let mut io = ScriptIo2::new(vec![Some("6"), Some("1")]);
        let out = run_onboard_with(
            &paths,
            Lang::En,
            &mut io,
            Some(&kc),
            &ProviderCatalog::builtin(),
            &StubDevice,
        )
        .expect("onboard")
        .expect("completed");
        assert_eq!(out.provider, "qwen");
        let models = std::fs::read_to_string(paths.root().join("models.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&models).unwrap();
        assert_eq!(v["providers"]["qwen"]["auth"]["kind"], "oauth");
        assert_eq!(v["providers"]["qwen"]["auth"]["account"], "QWEN_OAUTH");
        let stored = kc
            .get(SERVICE_DEFAULT, "QWEN_OAUTH")
            .unwrap()
            .expect("token");
        assert!(stored.contains("qwen-rt"), "{stored}");
    }

    /// 极简本地 HTTP 服务：按脚本回复（每次 accept 一条），用于打真 `UreqExchange` 的路径。
    ///
    /// 只支持 `POST`（读掉请求体后回预设响应）；请求记录在返回的 Vec 里（`(path, body)`）。
    fn spawn_http_stub(replies: Vec<(u16, String)>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stub");
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, body) in replies {
                let Some((mut stream, _)) = accept_with_retry(|| listener.accept()) else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                // 读到 \r\n\r\n（头）+ 按 Content-Length 读体。
                loop {
                    match stream.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                                let cl = head
                                    .lines()
                                    .find_map(|l| {
                                        l.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .and_then(|v| v.trim().parse::<usize>().ok())
                                    })
                                    .unwrap_or(0);
                                if buf.len() >= pos + 4 + cl {
                                    seen.push(String::from_utf8_lossy(&buf).to_string());
                                    break;
                                }
                            }
                        }
                    }
                }
                let reason = if status == 200 { "OK" } else { "ERR" };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
            seen
        });
        (port, handle)
    }

    /// `RealOAuth`（生产执行器）的 PKCE 路径：本地 stub 换 key + 自打回环回调。
    #[test]
    fn real_oauth_pkce_flow_against_local_stub() {
        // stub = 兑换端点（POST /auth/keys）
        let (port, stub) = spawn_http_stub(vec![(200, r#"{"key":"sk-or-v1-from-stub"}"#.into())]);
        let oauth = soxbot_core::provider::OAuthConfig {
            kind: "pkce".into(),
            authorize_url: "http://127.0.0.1:1/auth".into(), // 不会被真正访问（浏览器由 io 模拟）
            exchange_url: format!("http://127.0.0.1:{port}/auth/keys"),
            account: "OPENROUTER_OAUTH".into(),
            ..Default::default()
        };
        struct BrowserIo {
            said: Vec<String>,
        }
        impl OnboardIo for BrowserIo {
            fn say(&mut self, line: &str) {
                self.said.push(line.to_string());
            }
            fn read_line(&mut self, _: bool) -> Option<String> {
                Some(String::new())
            }
            fn open_browser(&mut self, url: &str) -> bool {
                // 从授权 URL 里抠出 callback_url 与真实 state，然后像浏览器一样带 code 回调。
                let param = |name: &str| -> String {
                    url.split(&format!("{name}="))
                        .nth(1)
                        .and_then(|rest| rest.split('&').next())
                        .unwrap_or_default()
                        .replace("%3A", ":")
                        .replace("%2F", "/")
                        .replace("%2f", "/")
                };
                let cb = param("callback_url");
                let state = param("state");
                assert!(cb.starts_with("http://127.0.0.1:"), "callback_url={cb}");
                assert!(!state.is_empty(), "state must be present: {url}");
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(80));
                    let host_port = cb.trim_start_matches("http://").split('/').next().unwrap();
                    let mut parts = host_port.split(':');
                    let host = parts.next().unwrap_or("127.0.0.1");
                    let p: u16 = parts.next().unwrap().parse().unwrap();
                    let _ = std::net::TcpStream::connect((host, p)).and_then(|mut s| {
                        use std::io::Write;
                        write!(
                            s,
                            "GET /callback?code=stub-code&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
                        )?;
                        s.flush()
                    });
                });
                true
            }
        }
        let mut io = BrowserIo { said: Vec::new() };
        let out = RealOAuth
            .run(&oauth, &mut io, Lang::En)
            .expect("PKCE flow must succeed");
        let saved = stub.join().expect("stub thread");
        assert_eq!(
            saved.len(),
            1,
            "exchange endpoint must be called once: {saved:?}"
        );
        assert!(
            saved[0].contains("stub-code"),
            "code must reach exchange: {}",
            saved[0]
        );
        let token: serde_json::Value = serde_json::from_str(&out).expect("stored token JSON");
        assert_eq!(token["access_token"], "sk-or-v1-from-stub");
        assert!(
            token["refresh_token"].is_null(),
            "one-shot key has no refresh: {out}"
        );
        assert!(
            io.said.iter().any(|s| s.contains("OPENROUTER_OAUTH")),
            "start message must name the account: {:?}",
            io.said
        );
        // **A**：`open_browser` 返回 true（只表示「进程已派发」）时也要把授权 URL
        // 打到终端——否则浏览器没真开时用户既没窗口也没 URL，无从下手。
        // 这里 BrowserIo::open_browser 恒返回 true，所以这条断言正守「true 也要打印」。
        assert!(
            io.said.iter().any(|s| s.contains("127.0.0.1:") && s.contains("callback_url")),
            "authorization URL must be printed even when open_browser said yes: {:?}",
            io.said
        );
    }

    /// `RealOAuth` 设备码路径：本地 stub 出 device_code + 一次 token 成功。
    #[test]
    fn real_oauth_device_flow_against_local_stub() {
        let device_body = r#"{"device_code":"dc","user_code":"UC","verification_uri":"http://127.0.0.1:1/authorize","expires_in":60,"interval":1}"#;
        let token_body =
            r#"{"access_token":"qwen-at","refresh_token":"qwen-rt","expires_in":3600}"#;
        let (port, stub) =
            spawn_http_stub(vec![(200, device_body.into()), (200, token_body.into())]);
        let oauth = soxbot_core::provider::OAuthConfig {
            kind: "device".into(),
            client_id: "cid".into(),
            device_code_url: format!("http://127.0.0.1:{port}/device/code"),
            token_url: format!("http://127.0.0.1:{port}/token"),
            scope: "openid model.completion".into(),
            account: "QWEN_OAUTH".into(),
            ..Default::default()
        };
        struct QuietIo;
        impl OnboardIo for QuietIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                Some(String::new())
            }
            fn open_browser(&mut self, _url: &str) -> bool {
                true
            }
        }
        let mut io = QuietIo;
        let out = RealOAuth
            .run(&oauth, &mut io, Lang::En)
            .expect("device flow");
        let tok = soxbot_core::provider::oauth::StoredOAuthToken::decode(&out);
        assert_eq!(tok.access_token, "qwen-at");
        assert_eq!(tok.refresh_token.as_deref(), Some("qwen-rt"));
        assert!(tok.expires_at.is_some(), "expires_in 要换算成 expires_at");
        let seen = stub.join().expect("stub thread");
        assert_eq!(seen.len(), 2, "一次 device/code + 一次 token 轮询");
        assert!(seen[0].contains("code_challenge"), "{}", seen[0]);
        assert!(seen[1].contains("device_code"), "{}", seen[1]);
    }

    /// **C**：ChatGPT 订阅设备码流程（端点注入）——usercode → 轮询 → 换 token；
    /// 结果带 `account_id`（从 id_token 解出）。用本地 stub 覆盖整条路径。
    #[test]
    fn openai_device_flow_against_local_stub() {
        use soxbot_core::provider::oauth::{HttpExchange, PollClock};
        use std::time::{Duration, Instant};
        // 脚本化 HTTP：按顺序回 usercode / deviceauth token / oauth token。
        struct Scripted {
            replies: std::cell::RefCell<std::collections::VecDeque<(u16, String)>>,
            seen: std::cell::RefCell<Vec<String>>,
        }
        impl HttpExchange for Scripted {
            fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, String), String> {
                self.seen.borrow_mut().push(format!("{url} {form:?}"));
                Ok(self.replies.borrow_mut().pop_front().expect("reply"))
            }
            fn post_json(&self, url: &str, body: &serde_json::Value) -> Result<(u16, String), String> {
                self.seen.borrow_mut().push(format!("{url} {body}"));
                Ok(self.replies.borrow_mut().pop_front().expect("reply"))
            }
        }
        struct FakeClock {
            now: Instant,
        }
        impl PollClock for FakeClock {
            fn now(&self) -> Instant {
                self.now
            }
            fn sleep(&mut self, dur: Duration) {
                self.now += dur;
            }
        }
        struct QuietIo;
        impl OnboardIo for QuietIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                Some(String::new())
            }
            fn open_browser(&mut self, _: &str) -> bool {
                true
            }
        }
        // 造 id_token（base64url 载荷里带 chatgpt_account_id）。
        let payload = r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acct-42"}}"#;
        let b64 = soxbot_core::encoding::base64url_encode_nopad(payload.as_bytes());
        let jwt = format!("hdr.{b64}.sig");
        let token_body = format!(
            r#"{{"access_token":"gpt-at","refresh_token":"gpt-rt","expires_in":3600,"id_token":"{jwt}"}}"#
        );
        let http = Scripted {
            replies: std::cell::RefCell::new(
                vec![
                    (200, r#"{"device_auth_id":"d-1","user_code":"ABCD-1234","interval":"1"}"#.into()),
                    (200, r#"{"authorization_code":"ac-1","code_challenge":"cc","code_verifier":"cv"}"#.into()),
                    (200, token_body),
                ]
                .into_iter()
                .collect(),
            ),
            seen: std::cell::RefCell::new(Vec::new()),
        };
        let mut clock = FakeClock {
            now: Instant::now(),
        };
        let mut io = QuietIo;
        let out = openai_device_flow(
            &http,
            &mut clock,
            &mut io,
            Lang::En,
            "CHATGPT_OAUTH",
            OpenAiEndpoints {
                usercode: "http://127.0.0.1:9/usercode",
                token: "http://127.0.0.1:9/devtoken",
                oauth_token: "http://127.0.0.1:9/oauth/token",
                verify_url: "https://auth.openai.com/codex/device",
            },
            60,
        )
        .expect("openai device flow");
        let tok = soxbot_core::provider::oauth::StoredOAuthToken::decode(&out);
        assert_eq!(tok.access_token, "gpt-at");
        assert_eq!(tok.refresh_token.as_deref(), Some("gpt-rt"));
        assert_eq!(tok.account_id.as_deref(), Some("acct-42"));
        assert!(tok.project.is_none());
        assert!(tok.expires_at.is_some());
        let seen = http.seen.borrow();
        assert_eq!(seen.len(), 3, "usercode + deviceauth token + oauth token");
        assert!(seen[0].contains("usercode"), "{}", seen[0]);
        assert!(seen[2].contains("code_verifier"), "{}", seen[2]);
    }

    /// **C**：ChatGPT 设备码流程的错误路径——usercode 失败 / 轮询超时 都要把原因
    /// 透传出去（不含凭据）。
    #[test]
    fn openai_device_flow_propagates_errors() {
        use soxbot_core::provider::oauth::{HttpExchange, PollClock};
        use std::time::{Duration, Instant};
        struct ErrHttp;
        impl HttpExchange for ErrHttp {
            fn post_form(&self, _: &str, _: &[(&str, &str)]) -> Result<(u16, String), String> {
                Err("connection refused".into())
            }
            fn post_json(&self, _: &str, _: &serde_json::Value) -> Result<(u16, String), String> {
                Err("connection refused".into())
            }
        }
        struct QuietIo;
        impl OnboardIo for QuietIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                None
            }
        }
        struct C;
        impl PollClock for C {
            fn now(&self) -> Instant {
                Instant::now()
            }
            fn sleep(&mut self, _: Duration) {}
        }
        let mut io = QuietIo;
        let mut clock = C;
        let e = openai_device_flow(
            &ErrHttp,
            &mut clock,
            &mut io,
            Lang::En,
            "CHATGPT_OAUTH",
            OpenAiEndpoints {
                usercode: "http://x/usercode",
                token: "http://x/token",
                oauth_token: "http://x/oauth",
                verify_url: "http://x/verify",
            },
            10,
        )
        .unwrap_err();
        assert!(e.contains("network"), "{e}");
    }

    /// **C**：Gemini Code Assist 流程（端点注入）——state 校验 + 换 token +
    /// loadCodeAssist 取 project；state 不匹配 / 缺 code ⇒ 明确报错。
    #[test]
    fn google_codeassist_flow_against_local_stub() {
        use soxbot_core::provider::oauth::HttpExchange;
        struct Scripted {
            replies: std::cell::RefCell<std::collections::VecDeque<(u16, String)>>,
            seen: std::cell::RefCell<Vec<String>>,
        }
        impl HttpExchange for Scripted {
            fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, String), String> {
                self.seen.borrow_mut().push(format!("{url} {form:?}"));
                Ok(self.replies.borrow_mut().pop_front().expect("reply"))
            }
            fn post_json(&self, url: &str, body: &serde_json::Value) -> Result<(u16, String), String> {
                self.seen.borrow_mut().push(format!("{url} {body}"));
                Ok(self.replies.borrow_mut().pop_front().expect("reply"))
            }
            fn post_json_bearer(
                &self,
                url: &str,
                bearer: &str,
                body: &serde_json::Value,
            ) -> Result<(u16, String), String> {
                self.seen
                    .borrow_mut()
                    .push(format!("{url} bearer={bearer} {body}"));
                Ok(self.replies.borrow_mut().pop_front().expect("reply"))
            }
        }
        let http = Scripted {
            replies: std::cell::RefCell::new(
                vec![
                    (200, r#"{"access_token":"ga","refresh_token":"gr","expires_in":3600}"#.into()),
                    (200, r#"{"cloudaicompanionProject":"proj-7"}"#.into()),
                ]
                .into_iter()
                .collect(),
            ),
            seen: std::cell::RefCell::new(Vec::new()),
        };
        let q = vec![
            ("state".to_string(), "st-1".to_string()),
            ("code".to_string(), "code-1".to_string()),
        ];
        let out = google_codeassist_flow(
            &http,
            &q,
            "st-1",
            "ver-1",
            "http://127.0.0.1:9/callback",
            GoogleEndpoints {
                token: "http://127.0.0.1:9/google/token",
                load_code_assist: "http://127.0.0.1:9/loadCodeAssist",
                client: Some(test_google_client()),
            },
        )
        .expect("google flow");
        let tok = soxbot_core::provider::oauth::StoredOAuthToken::decode(&out);
        assert_eq!(tok.access_token, "ga");
        assert_eq!(tok.refresh_token.as_deref(), Some("gr"));
        assert_eq!(tok.project.as_deref(), Some("proj-7"));
        assert!(tok.account_id.is_none());
        let seen = http.seen.borrow();
        assert_eq!(seen.len(), 2, "换 token + loadCodeAssist");
        assert!(seen[0].contains("code-1"), "{}", seen[0]);
        assert!(seen[1].contains("bearer=ga"), "{}", seen[1]);

        // state 不匹配 ⇒ 明确报错（不静默继续）。
        let http2 = Scripted {
            replies: std::cell::RefCell::new(std::collections::VecDeque::new()),
            seen: std::cell::RefCell::new(Vec::new()),
        };
        let e = google_codeassist_flow(
            &http2,
            &q,
            "st-other",
            "ver",
            "http://cb",
            GoogleEndpoints {
                token: "http://t",
                load_code_assist: "http://l",
                client: Some(test_google_client()),
            },
        )
        .unwrap_err();
        assert!(e.contains("state mismatch"), "{e}");
        // 缺 code ⇒ 明确报错。
        let q2 = vec![("state".to_string(), "st-1".to_string())];
        let e2 = google_codeassist_flow(
            &http2,
            &q2,
            "st-1",
            "ver",
            "http://cb",
            GoogleEndpoints {
                token: "http://t",
                load_code_assist: "http://l",
                client: Some(test_google_client()),
            },
        )
        .unwrap_err();
        assert!(e2.contains("missing code"), "{e2}");
        // 缺 state ⇒ 明确报错。
        let e3 = google_codeassist_flow(
            &http2,
            &[],
            "st-1",
            "ver",
            "http://cb",
            GoogleEndpoints {
                token: "http://t",
                load_code_assist: "http://l",
                client: Some(test_google_client()),
            },
        )
        .unwrap_err();
        assert!(e3.contains("missing state"), "{e3}");
    }

    /// **C**：`run_oauth_flow` 的 OpenAI 设备码分支（端点注入）——走完整流程，
    /// 结果带 account_id。覆盖 RealOAuth 的 OpenAiDevice 分派臂。
    #[test]
    fn run_oauth_flow_openai_device_branch() {
        use soxbot_core::provider::oauth::{HttpExchange, PollClock};
        use std::time::{Duration, Instant};
        struct Scripted {
            replies: std::cell::RefCell<std::collections::VecDeque<(u16, String)>>,
        }
        impl HttpExchange for Scripted {
            fn post_form(&self, _: &str, _: &[(&str, &str)]) -> Result<(u16, String), String> {
                Ok(self.replies.borrow_mut().pop_front().expect("reply"))
            }
            fn post_json(&self, _: &str, _: &serde_json::Value) -> Result<(u16, String), String> {
                Ok(self.replies.borrow_mut().pop_front().expect("reply"))
            }
        }
        struct FakeClock {
            now: Instant,
        }
        impl PollClock for FakeClock {
            fn now(&self) -> Instant {
                self.now
            }
            fn sleep(&mut self, dur: Duration) {
                self.now += dur;
            }
        }
        struct QuietIo;
        impl OnboardIo for QuietIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                Some(String::new())
            }
            fn open_browser(&mut self, _: &str) -> bool {
                true
            }
        }
        let payload = r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acct-77"}}"#;
        let b64 = soxbot_core::encoding::base64url_encode_nopad(payload.as_bytes());
        let jwt = format!("hdr.{b64}.sig");
        let token_body = format!(
            r#"{{"access_token":"gpt-at","refresh_token":"gpt-rt","expires_in":3600,"id_token":"{jwt}"}}"#
        );
        let http = Scripted {
            replies: std::cell::RefCell::new(
                vec![
                    (200, r#"{"device_auth_id":"d","user_code":"UC","interval":"1"}"#.into()),
                    (200, r#"{"authorization_code":"ac","code_verifier":"cv"}"#.into()),
                    (200, token_body),
                ]
                .into_iter()
                .collect(),
            ),
        };
        let mut clock = FakeClock {
            now: Instant::now(),
        };
        let mut io = QuietIo;
        let oauth = soxbot_core::provider::OAuthConfig {
            kind: "openai_device".into(),
            account: "CHATGPT_OAUTH".into(),
            ..Default::default()
        };
        let ep = OAuthEndpoints {
            openai: OpenAiEndpoints {
                usercode: "http://127.0.0.1:9/u",
                token: "http://127.0.0.1:9/t",
                oauth_token: "http://127.0.0.1:9/o",
                verify_url: "http://127.0.0.1:9/v",
            },
            google: GoogleEndpoints {
                token: "http://127.0.0.1:9/gt",
                load_code_assist: "http://127.0.0.1:9/lca",
                client: Some(test_google_client()),
            },
        };
        let out = run_oauth_flow(&http, &mut clock, &oauth, &mut io, Lang::En, ep)
            .expect("openai device branch");
        let tok = soxbot_core::provider::oauth::StoredOAuthToken::decode(&out);
        assert_eq!(tok.access_token, "gpt-at");
        assert_eq!(tok.account_id.as_deref(), Some("acct-77"));
    }

    /// **C**：`run_oauth_flow` 的 Google PKCE 分支（端点注入）——回环回调 + 换 token +
    /// loadCodeAssist。用会自打回调的 io（模拟浏览器）。
    #[test]
    fn run_oauth_flow_google_pkce_branch() {
        use soxbot_core::provider::oauth::PollClock;
        use std::time::{Duration, Instant};
        struct FakeClock {
            now: Instant,
        }
        impl PollClock for FakeClock {
            fn now(&self) -> Instant {
                self.now
            }
            fn sleep(&mut self, dur: Duration) {
                self.now += dur;
            }
        }
        // 自打回调的 io：从授权 URL 解析 callback_url 与 state，连回去送 code。
        struct BrowserIo;
        impl OnboardIo for BrowserIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                Some(String::new())
            }
            fn open_browser(&mut self, url: &str) -> bool {
                let param = |name: &str| -> String {
                    url.split(&format!("{name}="))
                        .nth(1)
                        .and_then(|r| r.split('&').next())
                        .unwrap_or_default()
                        .replace("%3A", ":")
                        .replace("%2F", "/")
                        .replace("%2f", "/")
                };
                let cb = param("redirect_uri");
                let state = param("state");
                assert!(cb.starts_with("http://127.0.0.1:"), "cb={cb}");
                assert!(!state.is_empty(), "state must be present");
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(80));
                    let host_port = cb.trim_start_matches("http://").split('/').next().unwrap();
                    let mut it = host_port.split(':');
                    let host = it.next().unwrap_or("127.0.0.1");
                    let p: u16 = it.next().unwrap().parse().unwrap();
                    let _ = std::net::TcpStream::connect((host, p)).and_then(|mut s| {
                        use std::io::Write;
                        write!(s, "GET /callback?code=gc-1&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")?;
                        s.flush()
                    });
                });
                true
            }
        }
        // 端点走本地 stub（token + loadCodeAssist 两个 POST）。
        let (port, stub) = spawn_http_stub(vec![
            (200, r#"{"access_token":"ga","refresh_token":"gr","expires_in":3600}"#.into()),
            (200, r#"{"cloudaicompanionProject":"proj-9"}"#.into()),
        ]);
        let token_url: &'static str = Box::leak(format!("http://127.0.0.1:{port}/token").into_boxed_str());
        let lca_url: &'static str =
            Box::leak(format!("http://127.0.0.1:{port}/loadCodeAssist").into_boxed_str());
        let oauth = soxbot_core::provider::OAuthConfig {
            kind: "google_pkce".into(),
            account: "GEMINI_OAUTH".into(),
            ..Default::default()
        };
        let ep = OAuthEndpoints {
            openai: OpenAiEndpoints {
                usercode: "http://x",
                token: "http://x",
                oauth_token: "http://x",
                verify_url: "http://x",
            },
            google: GoogleEndpoints {
                token: token_url,
                load_code_assist: lca_url,
                client: Some(test_google_client()),
            },
        };
        let mut io = BrowserIo;
        let mut clock = FakeClock {
            now: Instant::now(),
        };
        let http = soxbot_core::provider::oauth::UreqExchange;
        let out = run_oauth_flow(&http, &mut clock, &oauth, &mut io, Lang::En, ep)
            .expect("google pkce branch");
        let tok = soxbot_core::provider::oauth::StoredOAuthToken::decode(&out);
        assert_eq!(tok.access_token, "ga");
        assert_eq!(tok.project.as_deref(), Some("proj-9"));
        let seen = stub.join().expect("stub");
        assert_eq!(seen.len(), 2, "换 token + loadCodeAssist");
    }

    /// **C**：Google client 未配置（环境变量没设）⇒ 明确报错，不发起网络请求。
    #[test]
    fn run_oauth_flow_google_pkce_missing_client_fails_closed() {
        use std::time::Instant;
        struct FakeClock {
            now: Instant,
        }
        impl soxbot_core::provider::oauth::PollClock for FakeClock {
            fn now(&self) -> Instant {
                self.now
            }
            fn sleep(&mut self, dur: std::time::Duration) {
                self.now += dur;
            }
        }
        struct QuietIo;
        impl OnboardIo for QuietIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                None
            }
        }
        let oauth = soxbot_core::provider::OAuthConfig {
            kind: "google_pkce".into(),
            account: "GEMINI_OAUTH".into(),
            ..Default::default()
        };
        let ep = OAuthEndpoints {
            openai: OpenAiEndpoints {
                usercode: "http://x",
                token: "http://x",
                oauth_token: "http://x",
                verify_url: "http://x",
            },
            google: GoogleEndpoints {
                token: "http://127.0.0.1:9/t",
                load_code_assist: "http://127.0.0.1:9/l",
                client: None,
            },
        };
        let mut io = QuietIo;
        let mut clock = FakeClock {
            now: Instant::now(),
        };
        let http = soxbot_core::provider::oauth::UreqExchange;
        let err = run_oauth_flow(&http, &mut clock, &oauth, &mut io, Lang::En, ep).unwrap_err();
        assert!(
            err.contains(soxbot_core::provider::oauth::GOOGLE_CLIENT_ID_ENV),
            "{err}"
        );
        assert!(
            err.contains(soxbot_core::provider::oauth::GOOGLE_CLIENT_SECRET_ENV),
            "{err}"
        );
    }

    /// `RealOAuth` 未知 kind ⇒ 明确报错（不静默）。
    #[test]
    fn real_oauth_unknown_kind_fails_closed() {
        let oauth = soxbot_core::provider::OAuthConfig {
            kind: "magic".into(),
            account: "X".into(),
            ..Default::default()
        };
        struct QuietIo;
        impl OnboardIo for QuietIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                None
            }
        }
        let err = RealOAuth.run(&oauth, &mut QuietIo, Lang::En).unwrap_err();
        assert!(err.contains("unsupported oauth kind"), "{err}");
    }

    /// 坏 models.json（非 JSON）⇒ 返回 Err（fail-closed，不覆盖）。
    #[test]
    fn run_onboard_bad_models_json_fails_closed() {
        let (_d, paths) = tmp_paths2();
        std::fs::create_dir_all(paths.root()).unwrap();
        std::fs::write(paths.root().join("models.json"), "not json").unwrap();
        let mut io = ScriptIo2::new(vec![Some("2"), Some("sk-y"), Some("2")]);
        let err =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(
            std::fs::read_to_string(paths.root().join("models.json")).unwrap(),
            "not json",
            "失败不得改原文件"
        );
    }

    /// OAuth 提供方 + 凭据存储失败 ⇒ 提示失败、不写盘、不静默当成功。
    #[test]
    fn run_onboard_oauth_store_failure_reports_and_writes_nothing() {
        use soxbot_core::provider::keychain::{CredentialStore, KeychainError};
        struct FailingKc;
        impl CredentialStore for FailingKc {
            fn get(&self, _: &str, _: &str) -> Result<Option<String>, KeychainError> {
                Ok(None)
            }
            fn set(&self, _: &str, _: &str, _: &str) -> Result<(), KeychainError> {
                Err(KeychainError::NotFound)
            }
            fn delete(&self, _: &str, _: &str) -> Result<(), KeychainError> {
                Ok(())
            }
        }
        struct StubOAuth;
        impl OnboardOAuth for StubOAuth {
            fn run(
                &self,
                _oauth: &soxbot_core::provider::OAuthConfig,
                _io: &mut dyn OnboardIo,
                _lang: Lang,
            ) -> Result<String, String> {
                Ok(r#"{"access_token":"sk-or-v1-oauth"}"#.to_string())
            }
        }
        let (_d, paths) = tmp_paths2();
        let kc = FailingKc;
        let mut io = ScriptIo2::new(vec![Some("1")]);
        let out = run_onboard_with(
            &paths,
            Lang::En,
            &mut io,
            Some(&kc),
            &ProviderCatalog::builtin(),
            &StubOAuth,
        )
        .expect("no hard error");
        assert!(
            out.is_none(),
            "store 失败 ⇒ 引导返回 None（未完成，但不崩）"
        );
        assert!(!io.said.is_empty());
        assert!(
            io.said.iter().any(|s| s.contains("failed to store")),
            "{:?}",
            io.said
        );
        assert!(
            !paths.root().join("models.json").exists(),
            "store 失败不得写 models.json"
        );
    }

    /// 无凭据存储（Linux 无 keychain / 未注入）时 OAuth 也要 fail-closed 而不是 panic。
    #[test]
    fn run_onboard_oauth_without_store_reports_and_writes_nothing() {
        struct StubOAuth;
        impl OnboardOAuth for StubOAuth {
            fn run(
                &self,
                _oauth: &soxbot_core::provider::OAuthConfig,
                _io: &mut dyn OnboardIo,
                _lang: Lang,
            ) -> Result<String, String> {
                Ok(r#"{"access_token":"sk-or-v1-oauth"}"#.to_string())
            }
        }
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("1")]);
        let out = run_onboard_with(
            &paths,
            Lang::En,
            &mut io,
            None,
            &ProviderCatalog::builtin(),
            &StubOAuth,
        )
        .expect("no hard error");
        assert!(out.is_none(), "无存储 ⇒ 返回 None（不静默当成功）");
        assert!(
            io.said
                .iter()
                .any(|s| s.contains("no credential store") || s.contains("keychain")),
            "{:?}",
            io.said
        );
        assert!(
            !paths.root().join("models.json").exists(),
            "无存储不得写 models.json"
        );
    }

    /// `OnboardIo` 的默认方法：不打开浏览器（返回 false）且 `wait_enter` 走 read_line。
    #[test]
    fn onboard_io_default_methods_are_honest() {
        struct BareIo {
            lines: Vec<String>,
        }
        impl OnboardIo for BareIo {
            fn say(&mut self, _: &str) {}
            fn read_line(&mut self, _: bool) -> Option<String> {
                self.lines.pop()
            }
        }
        let mut io = BareIo {
            lines: vec!["x".into()],
        };
        assert!(
            !io.open_browser("https://example.invalid"),
            "default must not claim to open"
        );
        assert!(io.wait_enter(), "default wait_enter consumes a line");
        assert!(!io.wait_enter(), "EOF ⇒ false");
    }

    /// 已有 `models.json` 时，models 路径被读取并参与 merge（不是无视旧文件）。
    #[test]
    fn run_onboard_reads_existing_models_json() {
        let (_d, paths) = tmp_paths2();
        std::fs::create_dir_all(paths.root()).unwrap();
        std::fs::write(
            paths.root().join("models.json"),
            r#"{"providers":{"mine":{"api":"openai-completions","baseUrl":"http://x","apiKey":"$MY_KEY","models":[]}}}"#,
        )
        .unwrap();
        let mut io = ScriptIo2::new(vec![Some("2"), Some("sk-z"), Some("1")]);
        let out = run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin())
            .expect("ok")
            .expect("completed");
        assert_eq!(out.provider, "claude");
        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(paths.root().join("models.json")).unwrap(),
        )
        .unwrap();
        assert!(v["providers"]["mine"].is_object(), "已有 provider 必须保留");
        assert!(v["providers"]["claude"].is_object(), "新 provider 必须加入");
    }

    // ---------- S5：live `/v1/models` 合并 + capsSource ----------

    /// 脚本化 live 拉取（记录入参，返回预设结果或错误）。
    struct StubLive {
        reply: Result<Vec<String>, String>,
        seen: std::cell::RefCell<Vec<(String, String, Option<String>)>>,
    }
    impl LiveModelsFetcher for StubLive {
        fn fetch(
            &self,
            base_url: &str,
            api: &str,
            api_key: Option<&str>,
        ) -> Result<Vec<String>, String> {
            self.seen.borrow_mut().push((
                base_url.to_string(),
                api.to_string(),
                api_key.map(str::to_string),
            ));
            self.reply.clone()
        }
    }

    /// live 成功：目录外模型被追加，写入 `capsSource: assumed` 与保守能力值。
    #[test]
    fn run_onboard_live_models_merge_into_models_json_with_caps_source() {
        use soxbot_core::provider::keychain::MemoryKeychain;
        let (_d, paths) = tmp_paths2();
        let kc = MemoryKeychain::new();
        let live = StubLive {
            reply: Ok(vec![
                "anthropic/claude-sonnet-4.6".to_string(), // 目录已有 ⇒ 不重复
                "brand-new/model-x".to_string(),           // 目录外 ⇒ assumed
            ]),
            seen: std::cell::RefCell::new(Vec::new()),
        };
        // 1 = OpenRouter（OAuth 桩），然后回车选第 1 个模型（目录首项）。
        let mut io = ScriptIo2::new(vec![Some("1"), Some("")]);
        let out = run_onboard_with_live(
            &paths,
            Lang::En,
            &mut io,
            Some(&kc),
            &ProviderCatalog::builtin(),
            &StubOAuth,
            Some(&live),
            None,
        )
        .expect("ok")
        .expect("completed");
        assert_eq!(out.provider, "openrouter");

        // live 用了 OAuth token（不是 apiKey），且 baseUrl/api 透传
        let seen = live.seen.borrow();
        assert_eq!(seen.len(), 1, "应恰好拉一次 live 列表");
        assert_eq!(seen[0].0, "https://openrouter.ai/api");
        assert_eq!(seen[0].1, "openai-completions");
        assert_eq!(
            seen[0].2.as_deref(),
            Some("sk-or-v1-oauth"),
            "用 OAuth access_token"
        );

        let models = std::fs::read_to_string(paths.root().join("models.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&models).unwrap();
        let m = &v["providers"]["openrouter"]["models"];
        let new = &m["brand-new/model-x"];
        assert_eq!(new["capsSource"], "assumed", "live 新出现 ⇒ assumed");
        assert_eq!(new["contextWindow"], 128_000, "保守上下文（D5）");
        assert_eq!(new["maxTokens"], 8_192, "保守输出（D5）");
        assert_eq!(new["supportsTools"], true, "D5：assumed 默认支持工具");
        // 目录命中的模型写 catalog 来源，能力不被 live 覆盖
        assert_eq!(m["anthropic/claude-sonnet-4.6"]["capsSource"], "catalog");
        // 目录外模型不是第 0 项 ⇒ 默认模型仍是目录首项（策展顺序为主）
        assert_eq!(out.model, "anthropic/claude-sonnet-4.6");
    }

    /// live 失败（401 / 无网络）⇒ 回落目录：向导照常完成，不写 assumed 模型。
    #[test]
    fn run_onboard_live_failure_falls_back_to_catalog() {
        use soxbot_core::provider::keychain::MemoryKeychain;
        let (_d, paths) = tmp_paths2();
        let kc = MemoryKeychain::new();
        let live = StubLive {
            reply: Err("HTTP 401".to_string()),
            seen: std::cell::RefCell::new(Vec::new()),
        };
        let mut io = ScriptIo2::new(vec![Some("1"), Some("")]);
        let out = run_onboard_with_live(
            &paths,
            Lang::En,
            &mut io,
            Some(&kc),
            &ProviderCatalog::builtin(),
            &StubOAuth,
            Some(&live),
            None,
        )
        .expect("ok")
        .expect("live 失败也必须完成向导");
        assert_eq!(out.provider, "openrouter");
        let models = std::fs::read_to_string(paths.root().join("models.json")).unwrap();
        assert!(
            !models.contains("assumed"),
            "回落目录时不得写入假定模型：{models}"
        );
        // 只有目录里的模型
        let v: serde_json::Value = serde_json::from_str(&models).unwrap();
        assert_eq!(
            v["providers"]["openrouter"]["models"]
                .as_object()
                .unwrap()
                .len(),
            5,
            "目录 5 个模型"
        );
    }

    /// 无 live 注入（`run_onboard_with`）⇒ 行为与 S4 完全一致（模型表纯目录）。
    #[test]
    fn run_onboard_without_live_injection_uses_catalog_only() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("2"), Some("sk-z"), Some("")]);
        let out = run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin())
            .expect("ok")
            .expect("completed");
        assert_eq!(out.provider, "claude");
        let models = std::fs::read_to_string(paths.root().join("models.json")).unwrap();
        assert!(!models.contains("assumed"));
        let v: serde_json::Value = serde_json::from_str(&models).unwrap();
        assert_eq!(
            v["providers"]["claude"]["models"]
                .as_object()
                .unwrap()
                .len(),
            4
        );
        // 目录模型的 capsSource 也写（同字段两值）
        assert_eq!(
            v["providers"]["claude"]["models"]["claude-sonnet-5-5"]["capsSource"],
            "catalog"
        );
    }
}
