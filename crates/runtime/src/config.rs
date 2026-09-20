//! `config.json` 的 **M1a 子集**解析（T2 / Issue #74）。
//!
//! 判据来源：Epic #3 §4.10「`config.json` 的 M1a 子集 schema」与 §4.12（审批语义）。
//!
//! * M1a 只解析已登记的键；**未知键保留不报错**（前向兼容 ⇒ 不得加 `deny_unknown_fields`）。
//! * `concurrency.*` 的非法值**必须报错**（AC-11 · TC-AC11-3：解析成功 / 非法值报错）。
//! * 审批语义属 **T8**；本模块只把 `approval.mode` 解析为 §4.12 登记的两态（`ask` / `deny-bash`）。

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::RuntimeError;

/// `config.json`（M1a 子集）。
///
/// ⚠️ 键名**以 Epic #3 §4.10 逐字为准**：`schema_version` 是 snake_case，其余为 camelCase
/// （这正是 §4.11 黄金配置测试要钉住的点 —— 键名风格不一致是 spec 事实，不得“统一化”）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// schema 版本（M1a = 1）。**snake_case**（Epic §4.10 逐字）。
    #[serde(rename = "schema_version")]
    pub schema_version: u32,
    /// 默认 provider（如 `jingyuan`）。
    pub default_provider: String,
    /// 默认模型（如 `glm-5.3`）。
    pub default_model: String,
    /// 默认思考档位。
    pub default_thinking_level: String,
    /// 会话目录（支持前导 `~`；落盘实现属 T3）。
    pub session_dir: String,
    /// 审批配置（语义属 T8）。
    pub approval: ApprovalConfig,
    /// 并发配置（ADR-014）。
    pub concurrency: ConcurrencyConfig,
    /// 日志配置（Epic §4.13）。
    pub logging: LoggingConfig,
}

/// 审批模式（§4.12）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalMode {
    /// 交互内联确认（`y` / `a` / `n`）。
    Ask,
    /// 非交互默认：bash 一律拒绝（agent 须换方案或明确上报，**不静默绕过**）。
    DenyBash,
}

/// 审批配置（语义属 T8；T2 只解析）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalConfig {
    /// 审批模式（默认 `ask`；非交互 `-p` 默认 `deny-bash`）。
    pub mode: ApprovalMode,
}

/// 并发配置（ADR-014）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct ConcurrencyConfig {
    /// **全局**同时执行的 Run 数上限（跨会话；默认 1）。
    pub max_concurrent_runs: usize,
    /// 单会话同时执行的 Run 数上限（默认 1）。
    pub per_session_max: usize,
    /// 队列策略（M1a 仅 `fifo`）。
    pub queue_policy: QueuePolicy,
}

impl ConcurrencyConfig {
    /// 全局信号量的许可数（`tokio::sync::Semaphore`）。
    #[must_use]
    pub fn global_permits(&self) -> usize {
        self.max_concurrent_runs
    }

    /// 单会话并发窗口。
    #[must_use]
    pub fn per_session_permits(&self) -> usize {
        self.per_session_max
    }
}

/// 队列策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QueuePolicy {
    /// 先进先出（M1a 唯一实现；其它值在解析期即报错）。
    Fifo,
}

/// 日志级别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// 最详细。
    Trace,
    /// 调试。
    Debug,
    /// 常规。
    Info,
    /// 警告。
    Warn,
    /// 错误。
    Error,
}

impl LogLevel {
    /// JSONL 日志里使用的名字。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// 日志配置（Epic §4.13）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoggingConfig {
    /// 日志级别。
    pub level: LogLevel,
    /// 日志目录（支持前导 `~`）。
    pub dir: String,
}

impl Config {
    /// 从 JSON 字符串解析（**不校验**；校验见 [`Config::validate`]）。
    ///
    /// # Errors
    /// JSON 语法错误 / 必需键缺失 / 枚举值非法 ⇒ [`RuntimeError::Config`]。
    pub fn from_json(json: &str) -> Result<Self, RuntimeError> {
        serde_json::from_str(json).map_err(|e| RuntimeError::config(format!("解析失败：{e}")))
    }

    /// 从文件读取并解析。
    ///
    /// # Errors
    /// 读取失败 ⇒ [`RuntimeError::Io`]；解析失败 ⇒ [`RuntimeError::Config`]。
    pub fn load(path: &Path) -> Result<Self, RuntimeError> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| RuntimeError::io("读取 config.json", path, e))?;
        Self::from_json(&raw)
    }

    /// 语义校验（在解析之后调用；**fail-closed**）。
    ///
    /// # Errors
    /// `schema_version != 1`、并发值 < 1 ⇒ [`RuntimeError::Config`]。
    pub fn validate(&self) -> Result<(), RuntimeError> {
        if self.schema_version != 1 {
            return Err(RuntimeError::config(format!(
                "schema_version 必须为 1（M1a），得到 {}",
                self.schema_version
            )));
        }
        if self.default_provider.trim().is_empty() {
            return Err(RuntimeError::config("defaultProvider 不得为空"));
        }
        if self.default_model.trim().is_empty() {
            return Err(RuntimeError::config("defaultModel 不得为空"));
        }
        if self.concurrency.max_concurrent_runs == 0 {
            return Err(RuntimeError::config(
                "concurrency.max_concurrent_runs 必须 ≥ 1（0 会让所有 Run 永远排队）",
            ));
        }
        if self.concurrency.per_session_max == 0 {
            return Err(RuntimeError::config("concurrency.per_session_max 必须 ≥ 1"));
        }
        if self.concurrency.per_session_max > self.concurrency.max_concurrent_runs {
            return Err(RuntimeError::config(format!(
                "concurrency.per_session_max（{}）不得超过 max_concurrent_runs（{}）：单会话无法突破全局上限",
                self.concurrency.per_session_max, self.concurrency.max_concurrent_runs
            )));
        }
        Ok(())
    }

    /// 解析 + 校验（推荐入口）。
    ///
    /// # Errors
    /// 见 [`Config::from_json`] 与 [`Config::validate`]。
    pub fn from_json_validated(json: &str) -> Result<Self, RuntimeError> {
        let c = Self::from_json(json)?;
        c.validate()?;
        Ok(c)
    }

    /// `concurrency` 三键的便捷访问。
    #[must_use]
    pub const fn concurrency(&self) -> &ConcurrencyConfig {
        &self.concurrency
    }

    /// 会话目录的原始配置值（`~` 展开由 [`crate::paths::RuntimePaths::expand`] 负责）。
    #[must_use]
    pub fn session_dir_raw(&self) -> &str {
        &self.session_dir
    }

    /// 日志目录的绝对化路径（`~` 展开交由调用方传入 home）。
    ///
    /// 无 home 且配置带 `~` ⇒ 落到 `root/~/…`（**可判定**，不静默猜，见 `paths` 的纪律）。
    #[must_use]
    pub fn log_dir_path(&self, home: Option<&std::ffi::OsStr>, root: &Path) -> PathBuf {
        match crate::paths::strip_tilde_prefix(&self.logging.dir) {
            Some(rest) => match home.filter(|h| !h.is_empty()) {
                Some(h) => PathBuf::from(h).join(rest),
                None => root.join(self.logging.dir.as_str()),
            },
            None => {
                let p = PathBuf::from(&self.logging.dir);
                if p.is_absolute() { p } else { root.join(p) }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_protocol::v1::ErrorCode;

    /// Epic §4.10 的样例配置（逐键照抄，作为黄金输入）。
    const GOLDEN: &str = r#"{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "low",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "ask" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" }
}"#;

    #[test]
    fn golden_config_parses_and_validates() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置必须可用");
        assert_eq!(c.schema_version, 1);
        assert_eq!(c.default_provider, "jingyuan");
        assert_eq!(c.default_model, "glm-5.3");
        assert_eq!(c.default_thinking_level, "low");
        assert_eq!(c.session_dir, "~/.soxbot/sessions");
        assert_eq!(c.approval.mode, ApprovalMode::Ask);
        assert_eq!(c.concurrency.max_concurrent_runs, 1);
        assert_eq!(c.concurrency.per_session_max, 1);
        assert_eq!(c.concurrency.queue_policy, QueuePolicy::Fifo);
        assert_eq!(c.logging.level, LogLevel::Info);
        assert_eq!(c.logging.dir, "~/.soxbot/logs");
        assert_eq!(c.concurrency().global_permits(), 1);
        assert_eq!(c.session_dir_raw(), "~/.soxbot/sessions");
    }

    /// 前向兼容：未知键**保留不报错**（不得加 deny_unknown_fields）。
    #[test]
    fn unknown_keys_are_tolerated() {
        let json = r#"{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "low",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "ask", "futureKey": 1 },
  "concurrency": { "max_concurrent_runs": 2, "per_session_max": 1, "queue_policy": "fifo", "per_run_max_agents": 3 },
  "logging": { "level": "info", "dir": "~/.soxbot/logs", "rotate": true },
  "unknownTopLevel": { "x": 1 }
}"#;
        let c = Config::from_json_validated(json).expect("未知键必须被容忍");
        assert_eq!(c.concurrency.max_concurrent_runs, 2);
    }

    /// AC-11 · TC-AC11-3：`concurrency.*` 非法值必须报错（fail-closed）。
    #[test]
    fn invalid_queue_policy_is_rejected() {
        let json = GOLDEN.replace("\"fifo\"", "\"lifo\"");
        let err = Config::from_json_validated(&json).expect_err("非法 queue_policy 必须报错");
        assert!(matches!(err, RuntimeError::Config { .. }));
        assert_eq!(err.protocol_code(), ErrorCode::DecodeError);
    }

    #[test]
    fn zero_max_concurrent_runs_is_rejected() {
        let json = GOLDEN.replace("\"max_concurrent_runs\": 1", "\"max_concurrent_runs\": 0");
        let c = Config::from_json(&json).expect("解析应成功（校验在 validate）");
        let err = c.validate().expect_err("0 必须被拒绝");
        assert!(err.to_string().contains("max_concurrent_runs"), "{}", err);
    }

    #[test]
    fn zero_per_session_max_is_rejected() {
        let json = GOLDEN.replace("\"per_session_max\": 1", "\"per_session_max\": 0");
        let c = Config::from_json(&json).expect("解析应成功");
        assert!(c.validate().is_err());
    }

    /// 单会话上限不得突破全局上限（否则 `max_concurrent_runs=1` 的排队语义被架空）。
    #[test]
    fn per_session_exceeding_global_is_rejected() {
        let json = GOLDEN
            .replace("\"max_concurrent_runs\": 1", "\"max_concurrent_runs\": 2")
            .replace("\"per_session_max\": 1", "\"per_session_max\": 3");
        let c = Config::from_json(&json).expect("解析应成功");
        let err = c
            .validate()
            .expect_err("per_session_max > 全局上限必须被拒绝");
        assert!(err.to_string().contains("per_session_max"), "{}", err);
    }

    #[test]
    fn wrong_schema_version_is_rejected() {
        let json = GOLDEN.replace("\"schema_version\": 1", "\"schema_version\": 2");
        let c = Config::from_json(&json).expect("解析应成功");
        let err = c.validate().expect_err("M1a 只认 1");
        assert!(err.to_string().contains("schema_version"));
    }

    #[test]
    fn empty_provider_or_model_is_rejected() {
        // ★逐键显式替换（不做循环内拼串）：本仓已有「replace 静默无效」教训（§9.2）。
        let no_provider = GOLDEN.replace(
            "\"defaultProvider\": \"jingyuan\"",
            "\"defaultProvider\": \"\"",
        );
        let c = Config::from_json(&no_provider).expect("解析应成功");
        assert!(c.validate().is_err(), "defaultProvider 为空必须被拒绝");

        let no_model = GOLDEN.replace("\"defaultModel\": \"glm-5.3\"", "\"defaultModel\": \"\"");
        let c = Config::from_json(&no_model).expect("解析应成功");
        assert!(c.validate().is_err(), "defaultModel 为空必须被拒绝");
    }

    #[test]
    fn malformed_json_is_config_error() {
        let err = Config::from_json("{ not json }").expect_err("坏 JSON 必须报错");
        assert!(matches!(err, RuntimeError::Config { .. }));
        assert!(err.to_string().contains("解析失败"));
    }

    #[test]
    fn missing_required_key_is_rejected() {
        let json = GOLDEN.replace("\"defaultModel\": \"glm-5.3\",", "");
        assert!(Config::from_json_validated(&json).is_err());
    }

    #[test]
    fn approval_mode_kebab_case_and_log_levels() {
        let json = GOLDEN
            .replace("\"mode\": \"ask\"", "\"mode\": \"deny-bash\"")
            .replace("\"level\": \"info\"", "\"level\": \"warn\"");
        let c = Config::from_json_validated(&json).expect("deny-bash / warn 必须可解析");
        assert_eq!(c.approval.mode, ApprovalMode::DenyBash);
        assert_eq!(c.logging.level.as_str(), "warn");
    }

    #[test]
    fn unknown_approval_mode_is_rejected() {
        let json = GOLDEN.replace("\"mode\": \"ask\"", "\"mode\": \"yolo\"");
        assert!(
            Config::from_json(&json).is_err(),
            "未知审批模式必须报错（§4.12 只登记两态）"
        );
    }

    #[test]
    fn log_dir_path_uses_root_when_relative() {
        let c = Config::from_json_validated(GOLDEN).expect("黄金配置");
        let root = Path::new("/tmp/iso");
        // `~/.soxbot/logs` 无 home ⇒ 展开为 root 下的 `~` 目录（可判定，见 paths 的纪律）。
        assert_eq!(c.log_dir_path(None, root), root.join("~/.soxbot/logs"));
    }
}
