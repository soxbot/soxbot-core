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

/// 一个可选的模型（由 catalog 生成）。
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
                })
                .collect(),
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
        models.insert(
            m.id.to_string(),
            serde_json::json!({
                "name": m.label,
                "reasoning": m.reasoning,
                "contextWindow": m.context_window,
                "maxTokens": m.max_tokens,
                "supportsTools": true,
            }),
        );
    }
    serde_json::json!({
        "api": preset.api,
        "baseUrl": preset.base_url,
        "apiKey": preset.api_key_ref,
        "models": serde_json::Value::Object(models),
    })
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

/// 引导主流程（交互）。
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
    let presets = presets_from_catalog(catalog);
    if presets.is_empty() {
        return Err(Key::OnboardNoProvider.get(lang).to_string());
    }
    io.say(Key::OnboardTitle.get(lang));
    // ① 选供应商
    io.say(Key::OnboardPickProvider.get(lang));
    for (i, p) in presets.iter().enumerate() {
        io.say(&format!("  {}) {} — {}", i + 1, p.label, p.base_url));
    }
    let Some(line) = io.read_line(true) else {
        return Ok(None);
    };
    let Some(pi) = parse_pick(&line, presets.len()) else {
        if !line.trim().is_empty() {
            io.say(&Key::OnboardBadPick.render(lang, &[line.trim()]));
        }
        return Ok(None);
    };
    let preset = &presets[pi];

    // ② 填 key
    io.say(&Key::OnboardAskKey.render(lang, &[&preset.env_var]));
    let Some(key) = io.read_line(false).map(|s| s.trim().to_string()) else {
        return Ok(None);
    };
    if key.is_empty() {
        io.say(Key::OnboardKeyEmpty.get(lang));
        return Ok(None);
    }
    let mut key_stored = false;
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

    // ③ 选默认模型（回车 = 第一项）
    io.say(&Key::OnboardPickModel.render(lang, &[&preset.models[0].id]));
    for (i, m) in preset.models.iter().enumerate() {
        io.say(&format!("  {}) {} — {}", i + 1, m.label, m.id));
    }
    let model = match io.read_line(true) {
        None => return Ok(None),
        Some(l) if l.trim().is_empty() => &preset.models[0],
        Some(l) => match parse_pick(&l, preset.models.len()) {
            Some(mi) => &preset.models[mi],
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
        let p = &presets[0];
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
            answers: vec!["1".into(), "sk-secret-xyz".into(), "2".into()],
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
        assert_eq!(out.provider, "openrouter");
        assert_eq!(out.model, "openai/gpt-6.3-astra", "catalog 第 2 项");
        assert!(out.key_stored);
        // 明文 key 绝不落盘
        let models = std::fs::read_to_string(paths.root().join("models.json")).expect("models");
        assert!(
            !models.contains("sk-secret-xyz"),
            "明文 key 不得进 models.json"
        );
        assert!(models.contains("$OPENROUTER_API_KEY"));
        let cfg = std::fs::read_to_string(paths.root().join("config.json")).expect("config");
        assert!(cfg.contains("\"defaultProvider\": \"openrouter\""));
        assert!(cfg.contains(&format!("\"defaultModel\": \"{}\"", out.model)));
        // 凭据进了存储（条目 = 环境变量名）
        assert_eq!(
            kc.get(SERVICE_DEFAULT, "OPENROUTER_API_KEY")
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
        let mut io = ScriptIo2::new(vec![Some("1"), Some("   ")]);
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
        let mut io = ScriptIo2::new(vec![Some("1"), None]);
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
        let mut io = ScriptIo2::new(vec![Some("1"), Some("sk-x"), Some("9")]);
        let out =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).expect("ok");
        assert!(out.is_none());
        assert!(!paths.root().join("models.json").exists());
    }

    /// 第三步 EOF ⇒ 取消。
    #[test]
    fn run_onboard_eof_at_model_cancels() {
        let (_d, paths) = tmp_paths2();
        let mut io = ScriptIo2::new(vec![Some("1"), Some("sk-x"), None]);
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
        let mut io = ScriptIo2::new(vec![Some("1"), Some("sk-x"), Some("1")]);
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
        let mut io = ScriptIo2::new(vec![Some("1"), Some("sk-y"), Some("1")]);
        let out = run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin())
            .unwrap()
            .unwrap();
        let models = std::fs::read_to_string(paths.root().join("models.json")).unwrap();
        assert!(models.contains("\"keep\""), "既有 provider 必须保留");
        assert!(models.contains("\"openrouter\""), "新 provider 必须写入");
        let cfg = std::fs::read_to_string(paths.root().join("config.json")).unwrap();
        assert!(cfg.contains("\"useKeychain\": true"), "其余配置键不得丢");
        assert!(cfg.contains(&format!("\"defaultProvider\": \"{}\"", out.provider)));
    }

    /// 坏 models.json（非 JSON）⇒ 返回 Err（fail-closed，不覆盖）。
    #[test]
    fn run_onboard_bad_models_json_fails_closed() {
        let (_d, paths) = tmp_paths2();
        std::fs::create_dir_all(paths.root()).unwrap();
        std::fs::write(paths.root().join("models.json"), "not json").unwrap();
        let mut io = ScriptIo2::new(vec![Some("1"), Some("sk-y"), Some("1")]);
        let err =
            run_onboard(&paths, Lang::En, &mut io, None, &ProviderCatalog::builtin()).unwrap_err();
        assert!(!err.is_empty());
        assert_eq!(
            std::fs::read_to_string(paths.root().join("models.json")).unwrap(),
            "not json",
            "失败不得改原文件"
        );
    }
}
