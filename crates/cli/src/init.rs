//! `--init`：生成最小可用配置（TC-AC7-1 幂等；裁定 #3/#4）。
//!
//! 两文件逐个处理：存在即**跳过**（不覆盖），不存在才写。
//! 「可用」机测代理：config.json 过 `runtime::Config::from_json_validated`；
//! models.json 结构键齐全 + R13（`apiKey` 为 `$ENV_VAR` 引用）。
//! 全 round-trip（真启动对话）→ TC-AC7-2 e2e → T13。

use std::path::{Path, PathBuf};

use soxbot_runtime::config::Config;
use soxbot_runtime::paths::RuntimePaths;

/// 单文件结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitFileOutcome {
    /// 不存在 ⇒ 写入。
    Created(PathBuf),
    /// 已存在 ⇒ 跳过（不覆盖）。
    Skipped(PathBuf),
}

impl InitFileOutcome {
    pub fn path(&self) -> &Path {
        match self {
            InitFileOutcome::Created(p) | InitFileOutcome::Skipped(p) => p,
        }
    }

    pub fn verb(&self) -> &'static str {
        match self {
            InitFileOutcome::Created(_) => "created",
            InitFileOutcome::Skipped(_) => "skipped（已存在，不覆盖）",
        }
    }
}

/// init 报告（逐文件结果；供 main 打印）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitReport {
    pub outcomes: Vec<InitFileOutcome>,
}

impl InitReport {
    /// 全 skipped？（幂等二次运行）
    pub fn all_skipped(&self) -> bool {
        self.outcomes
            .iter()
            .all(|o| matches!(o, InitFileOutcome::Skipped(_)))
    }
}

/// 生成 config.json 内容（键名以 runtime::Config 的 serde 形状逐字为准：
/// `schema_version` snake_case + 其余 camelCase）。
fn config_json(paths: &RuntimePaths) -> String {
    let session_dir = paths.root().join("sessions").display().to_string();
    let log_dir = paths.root().join("logs").display().to_string();
    format!(
        r#"{{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "off",
  "sessionDir": "{session_dir}",
  "approval": {{ "mode": "ask" }},
  "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
  "logging": {{ "level": "info", "dir": "{log_dir}" }}
}}
"#
    )
}

/// 生成 models.json 内容（T5 schema；R13：`apiKey` 必须是 `$ENV_VAR` 引用；
/// 默认 provider=jingyuan / model=glm-5.3，端点为 jingyuan 网关（OpenAI completions 兼容；
/// 容量与 pi 实用配置对齐，#91 业主裁定「不用 bigmodel.cn，直接用 jingyuan 的」））。
fn models_json() -> String {
    r#"{
  "providers": {
    "jingyuan": {
      "api": "openai-completions",
      "baseUrl": "https://gateway.jingyuan.ai/v1",
      "apiKey": "$SOXBOT_API_KEY",
      "models": {
        "glm-5.3": {
          "name": "GLM-5.3",
          "reasoning": true,
          "contextWindow": 1000000,
          "maxTokens": 38400
        }
      }
    }
  }
}
"#
    .to_string()
}

/// 执行 init（裁定 #3：逐文件幂等；裁定 #4：写后自校验，模板本身非法即 fail-closed）。
///
/// # Errors
/// 目录创建/写入失败；自校验失败（模板 bug ⇒ 立即暴露）。
pub fn run_init(paths: &RuntimePaths) -> Result<InitReport, String> {
    paths
        .ensure_root()
        .map_err(|e| format!("创建运行时目录失败：{e}"))?;

    // 自校验先行：模板必须能通过 runtime 配置校验（fail-closed）。
    let cfg = config_json(paths);
    Config::from_json_validated(&cfg)
        .map_err(|e| format!("生成的 config.json 未通过自校验：{e}"))?;

    let mut outcomes = Vec::new();
    for (path, content) in [
        (paths.root().join("config.json"), cfg),
        (paths.root().join("models.json"), models_json()),
    ] {
        if path.exists() {
            outcomes.push(InitFileOutcome::Skipped(path));
        } else {
            std::fs::write(&path, content)
                .map_err(|e| format!("写入 {} 失败：{e}", path.display()))?;
            outcomes.push(InitFileOutcome::Created(path));
        }
    }
    Ok(InitReport { outcomes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn tmp_paths() -> (tempfile::TempDir, RuntimePaths) {
        let d = tempfile::tempdir().expect("tmpdir");
        let root = d.path().to_path_buf(); // 先算 root 再返回（E0382 move-then-borrow，T3/T4 教训）
        (d, RuntimePaths::from_root(root))
    }

    /// TC-AC7-1（第一次）：created×2 + config 过 runtime 校验 + models 结构键 + R13。
    #[test]
    fn tc_ac7_1_first_init_creates_both_files() {
        let (_d, paths) = tmp_paths();
        let report = run_init(&paths).expect("首次 init");
        assert_eq!(report.outcomes.len(), 2);
        assert!(
            report
                .outcomes
                .iter()
                .all(|o| matches!(o, InitFileOutcome::Created(_)))
        );
        // config.json：能通过 runtime 全校验（「可用」机测代理）
        let cfg_text = std::fs::read_to_string(paths.root().join("config.json")).expect("读回");
        Config::from_json_validated(&cfg_text).expect("生成配置必须可用");
        // models.json：结构键齐全 + R13
        let models_text = std::fs::read_to_string(paths.root().join("models.json")).expect("读回");
        let v: Value = serde_json::from_str(&models_text).expect("合法 JSON");
        let provider = &v["providers"]["jingyuan"];
        assert_eq!(provider["api"], "openai-completions");
        assert_eq!(provider["baseUrl"], "https://gateway.jingyuan.ai/v1");
        let key = provider["apiKey"].as_str().expect("apiKey");
        assert!(key.starts_with('$'), "R13：必须是 $ENV_VAR 引用：{key}");
        let model = &provider["models"]["glm-5.3"];
        assert!(model["contextWindow"].as_u64().expect("contextWindow") > 0);
        assert!(model["maxTokens"].as_u64().expect("maxTokens") > 0);
    }

    /// TC-AC7-1（第二次）：skipped×2 且**哨兵内容不被覆盖**（幂等）。
    #[test]
    fn tc_ac7_1_second_init_is_idempotent() {
        let (_d, paths) = tmp_paths();
        run_init(&paths).expect("首次");
        let sentinel = "{/* 哨兵：二次 init 不得覆盖 */}";
        std::fs::write(paths.root().join("config.json"), sentinel).expect("预写哨兵");
        std::fs::write(paths.root().join("models.json"), sentinel).expect("预写哨兵");

        let report = run_init(&paths).expect("二次 init");
        assert!(report.all_skipped(), "二次必须全 skipped：{report:?}");
        assert_eq!(
            std::fs::read_to_string(paths.root().join("config.json")).expect("读回"),
            sentinel,
            "已存在文件不得覆盖"
        );
        assert_eq!(
            std::fs::read_to_string(paths.root().join("models.json")).expect("读回"),
            sentinel
        );
    }

    /// 生成路径落点 = paths.root()（SOXBOT_HOME 语义随 runtime）。
    #[test]
    fn report_paths_are_under_root() {
        let (_d, paths) = tmp_paths();
        let report = run_init(&paths).expect("init");
        for o in &report.outcomes {
            assert!(o.path().starts_with(paths.root()), "{}", o.path().display());
        }
    }
}
