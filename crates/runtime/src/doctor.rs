//! #107-T4：doctor 环境自检（只读逐项报告）+ 诊断包导出。
//!
//! S4 定稿口径：
//! - 自检项：根目录 / config.json（解析+警告）/ models.json（解析+providers+**凭据链
//!   只读探测**：ENV 非空命中 → keychain 回退，account=$VAR 名——与 provider/config.rs
//!   解析链同源）/ skills discover（用户级根 + cwd 工作区根）/ 版本号；
//! - 逐项报告不 fail-fast（诊断面：单点坏不遮蔽其余）；结构性失败与 R13 违规判 ✘；
//! - `--export`：报告落 `~/.soxbot/doctor/<纪元>/report.txt`；**密钥值一律不落盘**
//!   （探测只输出命中/未命中状态；models.json 字面 apiKey 以 [REDACTED] 记名不记值）。

use crate::config_ops;
use crate::error::{ConfigKind, RuntimeError};
use crate::paths::RuntimePaths;
use serde_json::Value;
use soxbot_core::prompt::{SkillRoots, discover_skills};
use std::path::{Path, PathBuf};

/// 单条自检结果（ok=false 仅结构性失败/R13 违规；凭据未命中属 ✔+明示）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckLine {
    pub ok: bool,
    pub name: String,
    pub detail: String,
}

/// T5-E：doctor 文案单一真源（**固定 zh**——机器可读面，§26.4 判例）。
fn doc(key: soxbot_core::i18n::Key, args: &[&str]) -> String {
    crate::error::doc_fixed_zh(key, args)
}

/// 渲染逐项报告（✔/✘ 前缀；供 CLI 直出与 export 落盘）。
#[must_use]
pub fn render(lines: &[CheckLine]) -> String {
    lines
        .iter()
        .map(|l| format!("{} {}——{}", if l.ok { "✔" } else { "✘" }, l.name, l.detail))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 凭据链只读探测：`$VAR` 形 → ENV 非空命中？→ keychain 回退（macOS；account=$VAR）。
/// 非 `$` 形 = R13 违规（✘）。**任何路径都不输出密钥值。**
fn probe_credential(api_key: &str, provider: &str, soxbot_root: &Path) -> CheckLine {
    use soxbot_core::i18n::Key;
    let name = || doc(Key::DocCredName, &[provider]);
    let Some(var) = api_key.strip_prefix('$') else {
        return CheckLine {
            ok: false,
            name: name(),
            detail: doc(Key::DocCredR13Plaintext, &[]),
        };
    };
    if var.trim().is_empty() {
        return CheckLine {
            ok: false,
            name: name(),
            detail: doc(Key::DocCredR13EmptyVar, &[]),
        };
    }
    let env_hit = std::env::var(var).ok().filter(|v| !v.is_empty()).is_some();
    if env_hit {
        return CheckLine {
            ok: true,
            name: name(),
            detail: doc(Key::DocCredEnvHit, &[var]),
        };
    }
    // 凭据存储回退探测（S2：与生产装配同源——macOS 系统 keychain；其余平台 auth.json）。
    {
        use soxbot_core::provider::keychain::{CredentialStore, SERVICE_DEFAULT, default_store};
        let store = default_store(soxbot_root);
        match store.get(SERVICE_DEFAULT, var) {
            Ok(Some(_)) => CheckLine {
                ok: true,
                name: name(),
                detail: doc(Key::DocCredKeychainHit, &[var]),
            },
            Ok(None) => CheckLine {
                ok: true,
                name: name(),
                detail: doc(Key::DocCredBothMiss, &[var]),
            },
            Err(e) => CheckLine {
                ok: true,
                name: name(),
                detail: doc(Key::DocCredKeychainErr, &[var, &e.to_string()]),
            },
        }
    }
}

/// 读取 models.json（Value）；缺失/坏 JSON 透传为错误行用。
fn load_models(paths: &RuntimePaths) -> Result<Value, RuntimeError> {
    let path = paths.root().join("models.json");
    let raw = std::fs::read_to_string(&path).map_err(|e| {
        RuntimeError::config(ConfigKind::ReadFileFailed {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })?;
    serde_json::from_str(&raw).map_err(|e| {
        RuntimeError::config(ConfigKind::JsonParse {
            source: e.to_string(),
        })
    })
}

/// doctor 自检主入口（只读；逐项报告）。
#[must_use]
pub fn run(paths: &RuntimePaths, version: &str, cwd: &Path) -> Vec<CheckLine> {
    let mut lines = Vec::new();
    // 1 版本 / OS。
    lines.push(CheckLine {
        ok: true,
        name: doc(soxbot_core::i18n::Key::DocNameVersion, &[]),
        detail: format!("{version}（os={}）", std::env::consts::OS),
    });
    // 2 根目录。
    let root = paths.root();
    lines.push(CheckLine {
        ok: root.is_dir(),
        name: doc(soxbot_core::i18n::Key::DocNameRoot, &[]),
        detail: if root.is_dir() {
            format!("{}", root.display())
        } else {
            doc(
                soxbot_core::i18n::Key::DocRootMissing,
                &[&root.display().to_string()],
            )
        },
    });
    // 3 config.json。
    match config_ops::validate_file(paths) {
        Ok(warnings) => lines.push(CheckLine {
            ok: true,
            name: "config.json".to_string(),
            detail: if warnings.is_empty() {
                doc(soxbot_core::i18n::Key::DocCfgOkNoWarn, &[])
            } else {
                // ★ doctor 报告是**机器可读面**（`doctor --export` 的 JSON 同源）⇒ 恒 zh：
                //   与 `--print-config-schema` 同类，非人类可读流。依据见台账 §26.4「登记不翻」
                //   与 §23.2「同一条链必须一起翻或一起不翻」——此处整链保持 zh，不是半翻译。
                let rendered =
                    crate::error::render_warnings(&warnings, soxbot_core::i18n::Lang::Zh);
                doc(
                    soxbot_core::i18n::Key::DocCfgWarnCount,
                    &[&rendered.len().to_string(), &rendered.join("；")],
                )
            },
        }),
        Err(e) => lines.push(CheckLine {
            ok: false,
            name: "config.json".to_string(),
            detail: format!("{e}"),
        }),
    }
    // 4 models.json + 凭据链。
    match load_models(paths) {
        Ok(v) => match v["providers"].as_object() {
            Some(providers) if !providers.is_empty() => {
                lines.push(CheckLine {
                    ok: true,
                    name: "models.json".to_string(),
                    detail: doc(
                        soxbot_core::i18n::Key::DocModelsParsed,
                        &[&providers.len().to_string()],
                    ),
                });
                for (name, p) in providers {
                    let key = p["apiKey"].as_str().unwrap_or("");
                    if !key.is_empty() {
                        lines.push(probe_credential(key, name, paths.root()));
                    } else if let Some(acct) = p["auth"]["account"].as_str() {
                        // S2（D8）：oauth 认证——凭据条目名即 account。
                        lines.push(probe_credential(
                            &format!("${acct}"),
                            name,
                            paths.root(),
                        ));
                    }
                }
            }
            Some(_) => lines.push(CheckLine {
                ok: false,
                name: "models.json".to_string(),
                detail: doc(soxbot_core::i18n::Key::DocModelsEmpty, &[]),
            }),
            None => lines.push(CheckLine {
                ok: false,
                name: "models.json".to_string(),
                detail: doc(soxbot_core::i18n::Key::DocModelsNoSection, &[]),
            }),
        },
        Err(e) => lines.push(CheckLine {
            ok: false,
            name: "models.json".to_string(),
            detail: format!("{e}"),
        }),
    }
    // 5 skills discover（用户级 + cwd 工作区级）。
    let roots = SkillRoots::from_layout(root, cwd);
    let scan = discover_skills(&roots);
    let detail = if scan.errors.is_empty() {
        doc(
            soxbot_core::i18n::Key::DocSkillsFound,
            &[&scan.skills.len().to_string()],
        )
    } else {
        doc(
            soxbot_core::i18n::Key::DocSkillsWithErrors,
            &[
                &scan.skills.len().to_string(),
                &scan.errors.len().to_string(),
                &scan.errors.join("；"),
            ],
        )
    };
    lines.push(CheckLine {
        ok: true,
        name: "skills".to_string(),
        detail,
    });
    lines
}

/// `--export`：诊断包落 `~/.soxbot/doctor/<纪元>/report.txt`（密钥值零落盘）。
///
/// # Errors
/// 目录创建/写盘失败透传。
pub fn export(paths: &RuntimePaths, version: &str, cwd: &Path) -> Result<PathBuf, RuntimeError> {
    let lines = run(paths, version, cwd);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dir = paths.root().join("doctor").join(now.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| {
        RuntimeError::config(ConfigKind::DirCreateFailed {
            path: dir.display().to_string(),
            source: e.to_string(),
        })
    })?;
    let mut body = render(&lines);
    body.push_str("\n\n");
    body.push_str(&doc(soxbot_core::i18n::Key::DocSanitizeNote1, &[]));
    body.push('\n');
    body.push_str(&doc(soxbot_core::i18n::Key::DocSanitizeNote2, &[]));
    body.push('\n');
    // R13 违规明文的 redact 记名（只记 provider 名与事实，不记值）。
    if let Ok(v) = load_models(paths)
        && let Some(providers) = v["providers"].as_object()
    {
        for (name, p) in providers {
            let key = p["apiKey"].as_str().unwrap_or("");
            if !key.starts_with('$') {
                body.push_str(&doc(soxbot_core::i18n::Key::DocR13RedactLine, &[name]));
                body.push('\n');
            }
        }
    }
    let file = dir.join("report.txt");
    std::fs::write(&file, body).map_err(|e| {
        RuntimeError::config(ConfigKind::WritePathFailed {
            path: file.display().to_string(),
            source: e.to_string(),
        })
    })?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, RuntimePaths) {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path().join("soxbot"));
        std::fs::create_dir_all(paths.root()).expect("建根");
        (dir, paths)
    }

    fn template_config(root: &Path) -> String {
        let session_dir = root.join("sessions").display().to_string();
        let log_dir = root.join("logs").display().to_string();
        format!(
            r#"{{"schema_version":1,"defaultProvider":"jingyuan","defaultModel":"glm-5.3","defaultThinkingLevel":"off","sessionDir":"{session_dir}","approval":{{"mode":"ask"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":"{log_dir}"}}}}"#
        )
    }

    /// TC-D2-5：健康态全 ✔——凭据未命中属 ✔+明示（不粉饰也不误报）。
    #[test]
    fn t4_doctor_all_green() {
        let (_d, paths) = setup();
        std::fs::write(
            config_ops::config_path(&paths),
            template_config(paths.root()),
        )
        .expect("写 config");
        std::fs::write(
            paths.root().join("models.json"),
            r#"{"providers":{"jingyuan":{"api":"openai-completions","baseUrl":"https://x","apiKey":"$SOXBOT_DOCTOR_NO_SUCH_VAR","models":{"glm-5.3":{"name":"G","reasoning":true,"contextWindow":1,"maxTokens":1}}}}}"#,
        )
        .expect("写 models");
        let lines = run(&paths, "test-v9", paths.root());
        let rendered = render(&lines);
        assert!(rendered.contains("test-v9"));
        assert!(lines.iter().all(|l| l.ok), "{rendered}");
        let cred = lines
            .iter()
            .find(|l| l.name.contains("凭据"))
            .expect("凭据行");
        assert!(cred.detail.contains("未命中"), "{cred:?}");
    }

    /// TC-D2-5：结构性失败逐项 ✘——config 缺失/models 坏 JSON。
    #[test]
    fn t4_doctor_structural_fails() {
        let (_d, paths) = setup();
        let lines = run(&paths, "v", paths.root());
        assert!(lines.iter().any(|l| !l.ok && l.name == "config.json"));
        assert!(lines.iter().any(|l| !l.ok && l.name == "models.json"));
    }

    /// #108-R6 补测：R13 空变量名（`$` 后无变量名）⇒ ✘ 明示。
    #[test]
    fn t4_doctor_r13_empty_var_name() {
        let (_d, paths) = setup();
        std::fs::write(
            config_ops::config_path(&paths),
            template_config(paths.root()),
        )
        .expect("写 config");
        std::fs::write(
            paths.root().join("models.json"),
            r#"{"providers":{"p":{"api":"openai-completions","baseUrl":"https://x","apiKey":"$","models":{}}}}"#,
        )
        .expect("写 models");
        let lines = run(&paths, "v", paths.root());
        let cred = lines
            .iter()
            .find(|l| l.name.contains("凭据"))
            .expect("凭据行");
        assert!(!cred.ok, "空变量名必须 ✘：{cred:?}");
        assert!(cred.detail.contains("变量名为空"), "{cred:?}");
    }

    /// #108-R6 补测：models.json providers 空/段缺失 ⇒ ✘ 明示。
    #[test]
    fn t4_doctor_models_json_providers_empty_or_missing() {
        let (_d, paths) = setup();
        std::fs::write(
            config_ops::config_path(&paths),
            template_config(paths.root()),
        )
        .expect("写 config");
        std::fs::write(paths.root().join("models.json"), r#"{"providers":{}}"#)
            .expect("写空 providers");
        let lines = run(&paths, "v", paths.root());
        assert!(
            lines.iter().any(|l| l.detail.contains("providers 为空")),
            "{lines:?}"
        );
        // 无 providers 键（文件在但段缺）⇒「段缺失或非对象」。
        std::fs::write(paths.root().join("models.json"), r#"{}"#).expect("写无段 models");
        let lines = run(&paths, "v", paths.root());
        assert!(
            lines.iter().any(|l| l.detail.contains("providers 段缺失")),
            "{lines:?}"
        );
    }

    /// TC-D2-5：R13 违规（明文 apiKey）判 ✘。
    #[test]
    fn t4_doctor_r13_violation() {
        let (_d, paths) = setup();
        std::fs::write(
            config_ops::config_path(&paths),
            template_config(paths.root()),
        )
        .expect("写 config");
        std::fs::write(
            paths.root().join("models.json"),
            r#"{"providers":{"bad":{"api":"openai-completions","baseUrl":"https://x","apiKey":"sk-literal-secret","models":{}}}}"#,
        )
        .expect("写 models");
        let lines = run(&paths, "v", paths.root());
        let bad = lines
            .iter()
            .find(|l| l.name.contains("provider bad"))
            .expect("R13 行");
        assert!(!bad.ok, "{bad:?}");
        assert!(bad.detail.contains("R13"));
    }

    /// TC-D2-5：export 落盘且 sanitize——明文密钥只记 [REDACTED] 不记值。
    #[test]
    fn t4_doctor_export_redact() {
        let (_d, paths) = setup();
        std::fs::write(
            config_ops::config_path(&paths),
            template_config(paths.root()),
        )
        .expect("写 config");
        std::fs::write(
            paths.root().join("models.json"),
            r#"{"providers":{"bad":{"api":"openai-completions","baseUrl":"https://x","apiKey":"sk-DO-NOT-LEAK-123","models":{}}}}"#,
        )
        .expect("写 models");
        let dir = export(&paths, "v", paths.root()).expect("export");
        let report = std::fs::read_to_string(dir.join("report.txt")).expect("读报告");
        assert!(report.contains("[REDACTED]"));
        assert!(report.contains("provider bad"));
        assert!(!report.contains("sk-DO-NOT-LEAK-123"), "密钥值不得落盘");
    }
}
