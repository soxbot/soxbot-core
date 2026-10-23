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
}

impl Api {
    fn parse(s: &str) -> Option<Api> {
        match s {
            "openai-completions" => Some(Api::OpenAiCompletions),
            "anthropic-messages" => Some(Api::AnthropicMessages),
            _ => None,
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
}

impl ModelDef {
    /// 解析生效值：**每模型 > 全局 > 缺省 true**（#131 T3.3）。
    #[must_use]
    pub fn image_auto_resize_or(&self, global: bool) -> bool {
        self.image_auto_resize.unwrap_or(global)
    }
}

/// provider 级配置（api + baseUrl + 凭据引用 + 模型表）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub api: Api,
    pub base_url: String,
    /// `$ENV_VAR` 引用原文（None = 无鉴权）；**明文在加载阶段即被拒绝**。
    pub api_key_ref: Option<String>,
    pub models: BTreeMap<String, ModelDef>,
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
    #[serde(default)]
    models: BTreeMap<String, ModelDe>,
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
            if p.models.is_empty() {
                return Err(ProviderError::Config {
                    kind: ConfigErrorKind::NoModels {
                        provider: name.clone(),
                    },
                    path: ConfigPath::File(path.to_path_buf()),
                });
            }
            providers.insert(
                name,
                Provider {
                    api,
                    base_url: p.base_url,
                    api_key_ref,
                    models: p
                        .models
                        .into_iter()
                        .map(|(id, m)| {
                            (
                                id,
                                ModelDef {
                                    name: m.name,
                                    reasoning: m.reasoning,
                                    context_window: m.context_window,
                                    max_tokens: m.max_tokens,
                                    supports_tools: m.supports_tools,
                                    image_auto_resize: m
                                        .images
                                        .as_ref()
                                        .and_then(|i| i.auto_resize),
                                    rank: m.rank,
                                },
                            )
                        })
                        .collect(),
                },
            );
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
            None => None,
            Some(r) => {
                let var = r.trim_start_matches('$');
                // C-1：ENV 非空命中即用（M1a 语义）；空值/缺失 ⇒ keychain 回退（有 store 时）。
                let from_env = env(var).filter(|v| !v.is_empty());
                let resolved = match from_env {
                    Some(v) => Some(v),
                    None => match store {
                        None => None,
                        Some(kc) => match kc.get(crate::provider::keychain::SERVICE_DEFAULT, var) {
                            Ok(found) => found,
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
            api_key,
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
    /// 已解析的明文 key（仅存在于内存；**禁止写日志/落盘**）。
    pub api_key: Option<String>,
    pub caps: ModelDef,
}

/// 默认 models.json 路径（立案裁定 #8：`~/.soxbot/models.json`）。
pub fn default_models_path(home: &Path) -> PathBuf {
    home.join(".soxbot").join("models.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::keychain::{
        CredentialStore, KeychainError, MemoryKeychain, SecurityFailure, SERVICE_DEFAULT,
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
}
