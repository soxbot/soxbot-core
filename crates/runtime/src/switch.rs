//! 模型 / 思考级热切换(#171 T3 / Epic #171 §4.2 / AC-4)。
//!
//! 判据(逐条对应 AC):
//! * **单一真源**:`config_ops::set`(schema+值域复验·原子写)——与 CLI/TUI 设置侧
//!   同库同语义(#112-P1 热切换基建);持久化即生效(run 间读盘 ⇒ 下一回合生效);
//! * **失败不变**(AC-4 负面半边):模型复验失败 / 档位值域外 ⇒ **原配置不动** +
//!   显式错误(不静默、不半切换);
//! * 模型复验与 CLI `validate_model_choice` 同源(`ModelsConfig::select`——
//!   provider 限定语义一致);思考档位值域与 CLI `--thinking` 同域。
//!
//! 键名(`defaultModel` / `defaultProvider` / `defaultThinkingLevel`)与
//! `tui_session.rs` 的 `apply_model_choice` / `config_set_key` 同源——camelCase。

use crate::config_ops;
use crate::paths::RuntimePaths;

/// 思考档位值域(CLI `--thinking` 同域;`runtime::run::ApprovalPolicy::parse` 同表)。
pub const THINKING_LEVELS: [&str; 6] = ["off", "minimal", "low", "medium", "high", "xhigh"];

/// 模型热切换:复验(`models.select`)→ `config_ops::set` 落盘。
///
/// `provider` 非空 ⇒ 先 `defaultProvider` 再 `defaultModel`(与 TUI `apply_model_pick`
/// 同序——避免「provider 换了、模型没换成」的半切换);复验失败 ⇒ 原配置不动。
///
/// # Errors
/// 模型不可选 / 落盘失败 ⇒ [`SwitchError`](`message` 为人类可读原文)。
pub fn switch_model(
    paths: &RuntimePaths,
    model: &str,
    provider: &str,
) -> Result<String, SwitchError> {
    if model.trim().is_empty() {
        return Err(SwitchError {
            message: crate::error::doc_fixed_zh(soxbot_core::i18n::Key::SwitchModelEmpty, &[]),
        });
    }
    // 复验(models.json 真值;provider 空 ⇒ 用盘上当前 defaultProvider)。
    let models =
        soxbot_core::provider::config::ModelsConfig::load(&paths.root().join("models.json"))
            .map_err(|e| SwitchError {
                message: e.to_string(),
            })?;
    let current =
        crate::config::Config::load(&config_ops::config_path(paths)).map_err(|e| SwitchError {
            message: e.to_string(),
        })?;
    let effective_provider = if provider.is_empty() {
        current.default_provider.clone()
    } else {
        provider.to_string()
    };
    let env = |name: &str| std::env::var(name).ok();
    models
        .select(&effective_provider, model, &env)
        .map_err(|e| SwitchError {
            message: e.to_string(),
        })?;
    // provider 显式给出且 ≠ 盘上当前 ⇒ 先换 provider(与 TUI 同序)。
    if !provider.is_empty() && provider != current.default_provider {
        config_ops::set(paths, "defaultProvider", provider).map_err(|e| SwitchError {
            message: e.to_string(),
        })?;
    }
    config_ops::set(paths, "defaultModel", model).map_err(|e| SwitchError {
        message: e.to_string(),
    })
}

/// 思考档位热切换:值域复验 → `config_ops::set` 落盘。
///
/// # Errors
/// 档位值域外 / 落盘失败 ⇒ [`SwitchError`]。
pub fn switch_thinking(paths: &RuntimePaths, level: &str) -> Result<String, SwitchError> {
    if !THINKING_LEVELS.contains(&level) {
        return Err(SwitchError {
            message: crate::error::doc_fixed_zh(
                soxbot_core::i18n::Key::SwitchThinkingUnknown,
                &[level, &THINKING_LEVELS.join("|")],
            ),
        });
    }
    config_ops::set(paths, "defaultThinkingLevel", level).map_err(|e| SwitchError {
        message: e.to_string(),
    })
}

/// 切换失败(AC-4 负面半边:原配置已保证不变——复验先行,`set` 原子写)。
#[derive(Debug)]
pub struct SwitchError {
    /// 人类可读失败原因(`Error.message` 原样)。
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, RuntimePaths) {
        let d = tempfile::tempdir().expect("tmp");
        let p = RuntimePaths::from_root(d.path());
        // config.json 初始化(set 之前须有盘上文件——config_ops::set 读改写)。
        // 必填字段与 Config::from_json required 对齐(schema_version / provider / model /
        // thinking / sessionDir / approval / concurrency / logging)。
        std::fs::create_dir_all(p.root()).expect("mkdir");
        std::fs::write(
            config_ops::config_path(&p),
            serde_json::json!({
                "schema_version": 1,
                "defaultProvider": "openai",
                "defaultModel": "gpt-test",
                "defaultThinkingLevel": "off",
                "sessionDir": "sessions",
                "approval": {"mode": "ask"},
                "concurrency": {"max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo"},
                "logging": {"level": "info", "dir": "logs"}
            })
            .to_string(),
        )
        .expect("write config");
        // models.json fixture(openai/gpt-test 与 openai/claude-test 各一——
        // 供 switch_model 复验正/负两路径)。
        std::fs::write(
            p.root().join("models.json"),
            serde_json::json!({
                "providers": {
                    "openai": {
                        "api": "openai-completions",
                        "baseUrl": "https://api.test/v1",
                        "models": {
                            "gpt-test": {"contextWindow": 100000, "maxTokens": 8192},
                            "claude-test": {"contextWindow": 200000, "maxTokens": 8192, "reasoning": true}
                        }
                    },
                    "anthropic": {
                        "api": "anthropic-messages",
                        "baseUrl": "https://api.test/v1",
                        "models": {
                            "claude-test": {"contextWindow": 200000, "maxTokens": 8192}
                        }
                    }
                }
            })
            .to_string(),
        )
        .expect("write models");
        (d, p)
    }

    /// AC-4:合法档位 ⇒ 落盘生效。
    #[test]
    fn tc_ac4_1_thinking_switch_persists() {
        let (_d, p) = paths();
        let msg = switch_thinking(&p, "high").expect("切换");
        assert!(msg.contains("defaultThinkingLevel"));
        let cfg = crate::config::Config::load(&config_ops::config_path(&p)).expect("读回");
        assert_eq!(cfg.default_thinking_level, "high");
    }

    /// AC-4(负面):值域外 ⇒ 错误且**原配置不变**(fail-closed)。
    #[test]
    fn tc_ac4_2_thinking_invalid_keeps_config() {
        let (_d, p) = paths();
        let err = switch_thinking(&p, "ultra").expect_err("应拒");
        assert!(err.message.contains("未知思考档位"), "{}", err.message);
        let cfg = crate::config::Config::load(&config_ops::config_path(&p)).expect("读回");
        assert_eq!(cfg.default_thinking_level, "off", "原配置不变");
    }

    /// AC-4(负面):模型不可选(models.json 无此模型)⇒ 错误且原配置不变。
    #[test]
    fn tc_ac4_3_model_unknown_keeps_config() {
        let (_d, p) = paths();
        let err = switch_model(&p, "ghost-model", "").expect_err("应拒");
        assert!(!err.message.is_empty());
        let cfg = crate::config::Config::load(&config_ops::config_path(&p)).expect("读回");
        assert_eq!(cfg.default_model, "gpt-test", "原配置不变");
    }

    /// AC-4:空模型目标 ⇒ 快速失败(不触碰盘)。
    #[test]
    fn tc_ac4_4_model_empty_rejected() {
        let (_d, p) = paths();
        assert!(switch_model(&p, "", "").is_err());
    }

    /// AC-4:合法模型 ⇒ 落盘生效(同 provider 内切换)。
    #[test]
    fn tc_ac4_5_model_switch_persists() {
        let (_d, p) = paths();
        switch_model(&p, "claude-test", "").expect("切换");
        let cfg = crate::config::Config::load(&config_ops::config_path(&p)).expect("读回");
        assert_eq!(cfg.default_model, "claude-test");
        assert_eq!(cfg.default_provider, "openai", "provider 未指定 ⇒ 不动");
    }

    /// AC-4:provider+model 双切(与 TUI apply_model_pick 同序——先 provider 后 model)。
    #[test]
    fn tc_ac4_6_model_with_provider_switches_both() {
        let (_d, p) = paths();
        switch_model(&p, "claude-test", "anthropic").expect("切换");
        let cfg = crate::config::Config::load(&config_ops::config_path(&p)).expect("读回");
        assert_eq!(cfg.default_provider, "anthropic");
        assert_eq!(cfg.default_model, "claude-test");
    }

    /// AC-4(负面):provider 给出但该 provider 下无此模型 ⇒ 错误且原配置不变。
    #[test]
    fn tc_ac4_7_model_provider_mismatch_keeps_config() {
        let (_d, p) = paths();
        let err = switch_model(&p, "gpt-test", "anthropic").expect_err("应拒");
        assert!(!err.message.is_empty());
        let cfg = crate::config::Config::load(&config_ops::config_path(&p)).expect("读回");
        assert_eq!(cfg.default_model, "gpt-test", "原配置不变");
        assert_eq!(cfg.default_provider, "openai", "provider 不变");
    }
}
