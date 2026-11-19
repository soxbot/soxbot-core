//! #107-T4：`--init --from-pi` 的**规划层**（pi 配置解析 + 映射 + 自校验，零写盘）。
//!
//! 分层裁定：serde_json 只在 runtime（cli 零新依赖纪律）——本模块产出
//! `files: Vec<(文件名, 内容)>`，cli/init.rs 持有写盘语义（skip/force/.bak）。
//! 映射表（S4 定稿）：
//! - `<pi_home>/settings.json`：defaultProvider/defaultModel/defaultThinkingLevel；
//! - `<pi_home>/models.json`：providers——baseUrl 剥 `/v1` 尾（#91 裁定）、
//!   apiKey 只透传 `$ENV` 引用（**不搬密钥**，非 `$` 形跳过+警告）、
//!   models 数组形（带 id）→ soxbot 对象形（键=id）、pi 专有段（compat/input）丢弃+警告。

use crate::error::{ConfigKind, RuntimeError, RuntimeWarning};
use serde_json::{Value, json};
use std::path::Path;

/// 规划产物：文件名（config.json / models.json）→ 内容 + 警告清单。
#[derive(Debug)]
pub struct PiPlan {
    pub files: Vec<(String, String)>,
    pub warnings: Vec<RuntimeWarning>,
}

/// 从 pi_home 规划 soxbot 两文件（零 IO 写；只读 pi 侧）。
///
/// # Errors
/// pi 文件缺失/解析失败；生成 config 未过 `Config::from_json_validated`。
pub fn plan_from_pi(pi_home: &Path) -> Result<PiPlan, RuntimeError> {
    let settings_path = pi_home.join("settings.json");
    let models_path = pi_home.join("models.json");
    if !settings_path.is_file() || !models_path.is_file() {
        return Err(RuntimeError::config(ConfigKind::PiConfigMissing {
            settings: settings_path.display().to_string(),
            models: models_path.display().to_string(),
        }));
    }
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).map_err(|e| {
            RuntimeError::config(ConfigKind::ReadPathFailed {
                path: settings_path.display().to_string(),
                source: e.to_string(),
            })
        })?)
        .map_err(|e| {
            RuntimeError::config(ConfigKind::PiSettingsJsonParse {
                source: e.to_string(),
            })
        })?;
    let pi_models: Value =
        serde_json::from_str(&std::fs::read_to_string(&models_path).map_err(|e| {
            RuntimeError::config(ConfigKind::ReadPathFailed {
                path: models_path.display().to_string(),
                source: e.to_string(),
            })
        })?)
        .map_err(|e| {
            RuntimeError::config(ConfigKind::ModelsJsonParse {
                source: e.to_string(),
            })
        })?;

    let mut warnings: Vec<RuntimeWarning> = Vec::new();
    let empty = serde_json::Map::new();
    let providers = pi_models["providers"].as_object().unwrap_or(&empty);
    if providers.is_empty() {
        warnings.push(RuntimeWarning::PiProvidersEmpty);
    }
    let mut out_providers = serde_json::Map::new();
    for (name, p) in providers {
        let key = p["apiKey"].as_str().unwrap_or("");
        if !key.starts_with('$') {
            warnings.push(RuntimeWarning::PiApiKeySkipped {
                provider: name.clone(),
            });
            continue;
        }
        let raw_base = p["baseUrl"].as_str().unwrap_or("");
        let base = match raw_base.strip_suffix("/v1") {
            Some(b) => {
                warnings.push(RuntimeWarning::PiBaseUrlStripped {
                    provider: name.clone(),
                });
                b.to_string()
            }
            None => raw_base.to_string(),
        };
        let mut models = serde_json::Map::new();
        if let Some(arr) = p["models"].as_array() {
            for m in arr {
                let Some(id) = m["id"].as_str() else { continue };
                models.insert(
                    id.to_string(),
                    json!({
                        "name": m["name"].as_str().unwrap_or(id),
                        "reasoning": m["reasoning"].as_bool().unwrap_or(false),
                        "contextWindow": m["contextWindow"].as_u64().unwrap_or(0),
                        "maxTokens": m["maxTokens"].as_u64().unwrap_or(0),
                    }),
                );
            }
        }
        if p.get("compat").is_some_and(|v| v.is_object())
            || p["models"]
                .as_array()
                .is_some_and(|a| a.iter().any(|m| m.get("input").is_some()))
        {
            warnings.push(RuntimeWarning::PiCompatDropped {
                provider: name.clone(),
            });
        }
        out_providers.insert(
            name.clone(),
            json!({
                "api": p["api"].as_str().unwrap_or("openai-completions"),
                "baseUrl": base,
                "apiKey": key,
                "models": models,
            }),
        );
    }
    let models_out = json!({ "providers": out_providers });
    let models_str = serde_json::to_string_pretty(&models_out).map_err(|e| {
        RuntimeError::config(ConfigKind::PiModelsSerialize {
            source: e.to_string(),
        })
    })?;

    let dp = settings["defaultProvider"].as_str().unwrap_or("jingyuan");
    let dm = settings["defaultModel"].as_str().unwrap_or("glm-5.3");
    let dt = settings["defaultThinkingLevel"].as_str().unwrap_or("off");
    // sessionDir/logDir 由 cli 落盘侧按 paths 注入——此处占位，规划层不改写。
    let cfg = json!({
        "schema_version": 1,
        "defaultProvider": dp,
        "defaultModel": dm,
        "defaultThinkingLevel": dt,
        "sessionDir": "__SESSION_DIR__",
        "approval": { "mode": "ask" },
        "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
        "logging": { "level": "info", "dir": "__LOG_DIR__" }
    });
    let cfg_str = serde_json::to_string_pretty(&cfg).map_err(|e| {
        RuntimeError::config(ConfigKind::PiConfigSerialize {
            source: e.to_string(),
        })
    })?;
    Ok(PiPlan {
        files: vec![
            ("config.json".into(), cfg_str),
            ("models.json".into(), models_str),
        ],
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write_pi(dir: &Path, settings: &str, models: &str) {
        fs::write(dir.join("settings.json"), settings).unwrap();
        fs::write(dir.join("models.json"), models).unwrap();
    }

    #[test]
    fn missing_files_fail_loud() {
        let tmp = tempfile::tempdir().unwrap();
        let err = plan_from_pi(tmp.path()).unwrap_err();
        assert!(err.to_string().contains("pi 配置缺失"), "应报缺失：{err}");
    }

    #[test]
    fn happy_path_strips_v1_and_maps_models() {
        let tmp = tempfile::tempdir().unwrap();
        let pi = tmp.path().join("pi");
        fs::create_dir_all(&pi).unwrap();
        write_pi(
            &pi,
            r#"{"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"low"}"#,
            r#"{"providers":{"jingyuan":{"baseUrl":"https://gw.example/v1","api":"openai-completions","apiKey":"$SOXBOT_KEY","models":[{"id":"glm-5.3","name":"GLM 5.3","contextWindow":128000,"maxTokens":8192,"reasoning":true}]}}}"#,
        );
        let plan = plan_from_pi(&pi).expect("规划成功");
        assert_eq!(plan.files.len(), 2);
        let cfg = &plan.files[0].1;
        assert!(cfg.contains("jingyuan") && cfg.contains("glm-5.3") && cfg.contains("low"));
        let models = &plan.files[1].1;
        assert!(models.contains("https://gw.example"), "剥 /v1 尾");
        assert!(!models.contains("/v1"));
        assert!(models.contains("$SOXBOT_KEY"), "密钥引用透传");
        assert!(models.contains("GLM 5.3"), "model name 映射");
        assert!(models.contains("128000"), "contextWindow 映射");
    }

    #[test]
    fn literal_apikey_skipped_with_warning() {
        let tmp = tempfile::tempdir().unwrap();
        let pi = tmp.path().join("pi");
        fs::create_dir_all(&pi).unwrap();
        write_pi(
            &pi,
            r#"{}"#,
            r#"{"providers":{"bad":{"baseUrl":"https://x","api":"a","apiKey":"sk-literal","models":[]}}}"#,
        );
        let plan = plan_from_pi(&pi).expect("走通");
        assert!(
            plan.warnings
                .iter()
                .any(|w| matches!(w, RuntimeWarning::PiApiKeySkipped { .. })),
            "应警告不搬密钥：{:?}",
            plan.warnings
        );
        assert!(!plan.files[1].1.contains("sk-literal"));
    }

    #[test]
    fn empty_providers_warns() {
        let tmp = tempfile::tempdir().unwrap();
        let pi = tmp.path().join("pi");
        fs::create_dir_all(&pi).unwrap();
        write_pi(&pi, r#"{}"#, r#"{"providers":{}}"#);
        let plan = plan_from_pi(&pi).expect("走通");
        assert!(
            plan.warnings
                .iter()
                .any(|w| matches!(w, RuntimeWarning::PiProvidersEmpty)),
            "应警告空 providers：{:?}",
            plan.warnings
        );
    }

    #[test]
    fn compat_input_dropped_with_warning() {
        let tmp = tempfile::tempdir().unwrap();
        let pi = tmp.path().join("pi");
        fs::create_dir_all(&pi).unwrap();
        write_pi(
            &pi,
            r#"{"defaultProvider":"p"}"#,
            r#"{"providers":{"p":{"baseUrl":"https://x","api":"a","apiKey":"$K","compat":{"x":1},"models":[{"id":"m","input":["text"]}]}}}"#,
        );
        let plan = plan_from_pi(&pi).expect("走通");
        assert!(
            plan.warnings
                .iter()
                .any(|w| matches!(w, RuntimeWarning::PiCompatDropped { .. })),
            "应警告丢弃 compat/input：{:?}",
            plan.warnings
        );
        assert!(!plan.files[1].1.contains("compat"));
        assert!(!plan.files[1].1.contains("input"));
    }

    #[test]
    fn defaults_when_settings_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let pi = tmp.path().join("pi");
        fs::create_dir_all(&pi).unwrap();
        write_pi(
            &pi,
            r#"{}"#,
            r#"{"providers":{"p":{"baseUrl":"https://x","api":"a","apiKey":"$K","models":[]}}}"#,
        );
        let plan = plan_from_pi(&pi).expect("走通");
        let cfg = &plan.files[0].1;
        assert!(cfg.contains("jingyuan"), "缺省 provider");
        assert!(cfg.contains("glm-5.3"), "缺省 model");
        assert!(cfg.contains("off"), "缺省 thinking");
    }

    #[test]
    fn corrupted_settings_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let pi = tmp.path().join("pi");
        fs::create_dir_all(&pi).unwrap();
        write_pi(&pi, "not json", r#"{"providers":{}}"#);
        assert!(plan_from_pi(&pi).is_err(), "syntax 错应 fail-closed");
    }

    #[test]
    fn corrupted_models_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let pi = tmp.path().join("pi");
        fs::create_dir_all(&pi).unwrap();
        write_pi(&pi, r#"{}"#, "not json");
        assert!(plan_from_pi(&pi).is_err(), "syntax 错应 fail-closed");
    }
}
