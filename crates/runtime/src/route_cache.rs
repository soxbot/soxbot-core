//! `intent-cache-echo` S1：意图路由判定缓存（**配置未变 = 跳过判定**，D1=A）。
//!
//! 载体 = 会话 journal 的 `intent-route` 行（D5=A）：行载荷扩展两个字段——
//! `cached`（本轮是否沿用缓存；判定轮 `false` / 缓存轮 `true`，恒落键）与
//! `sig`（判定时的配置签名，仅缓存面适用时落键）。**任何带 `sig` 的行都是
//! 合法缓存源**（`cached` 是观测面，不是可缓存性开关）。同会话第二轮开始：
//! 签名一致 ⇒ **零裁断请求**，直接沿用上一轮分档结论；任一签名相关字段
//! 变化 ⇒ 缓存失效重判（AC-2）。
//!
//! # 签名输入面（D2=A）
//!
//! `decision` 全字段（model/low/mid/high/enabled/threshold/midThreshold/
//! timeoutMs/showInTui/approvalAssist 子段）+ 主力模型（defaultProvider/
//! defaultModel）+ 决策 provider 的 API key **存在性**（**不存 key 值**，
//! R13：凭据不进 journal）。
//!
//! # fail-open（AC-3）
//!
//! 缓存读失败/不存在/journal 损坏 ⇒ 返回 `None` ⇒ 调用方照常判定——
//! 路由永不使会话变差（与 `ModelRouter` 的 S3 fail-open 同纪律）。

use crate::config::{Config, DecisionConfig};
use soxbot_core::provider::config::ModelsConfig;

/// journal `intent-route` 行里缓存证据的字段名（机器面，跨版本冻结）。
pub const FIELD_CACHED: &str = "cached";
pub const FIELD_SIG: &str = "sig";

/// 判定缓存的一条命中记录（从 journal 行解析而来）。
#[derive(Debug, Clone, PartialEq)]
pub struct CachedRoute {
    /// 本轮实际生效模型（`provider/model`；上一轮判定结论）。
    pub effective_model: String,
    /// 判定前主力模型（`provider/model`；`from` 字段原样带出）。
    pub from_model: String,
    /// 判定三态字面量（`classified`/`unclear`/`unavailable`）。
    pub status: String,
    /// choice 置信度（上一轮判定证据，不造数）。
    pub confidence: f64,
    /// journal 行诊断正文（`detail` 字段原样带出——诊断面恒 zh 机器面）。
    pub detail: String,
}

/// 缓存命中判定：journal 里最新一条 `intent-route` 行的签名与本会话当前
/// 配置签名一致 ⇒ `Some(记录)`（AC-1）；不一致/缺失/journal 打不开/行损坏
/// ⇒ `None`（照常判定，fail-open AC-3）。
///
/// **缓存源语义**：任何带 `sig` 的 `intent-route` 行都可作缓存源——`cached`
/// 字段只表示「该行所属轮是否沿用了缓存」（观测面），**不是**「可否被缓存」
/// （判定轮 `cached:false` 的行同样携带结论与签名，是下一轮的合法缓存源）。
/// 缺 `sig` 键 = 旧形态行（本功能落地前写入）⇒ 不命中（照常判定）。
///
/// `journal_path` = `<sessions_dir>/<session_id>.jsonl`（与 `SessionStore::journal_path`
/// 同约定——run 入口在 store 建立前调用，故此处不经 store 句柄）。
#[must_use]
pub fn lookup(journal_path: &std::path::Path, sig: &str) -> Option<CachedRoute> {
    let j = soxbot_core::session::journal::SessionJournal::open(journal_path).ok()?;
    let ev = j
        .events()
        .into_iter()
        .filter(|e| e.kind == "intent-route")
        .next_back()?;
    let p = &ev.payload;
    // 缺 `sig` = 旧形态行（缓存面落地前写入）⇒ 不命中。
    if p.get(FIELD_SIG).and_then(|v| v.as_str()) != Some(sig) {
        return None;
    }
    Some(CachedRoute {
        effective_model: p.get("to")?.as_str()?.to_string(),
        from_model: p.get("from")?.as_str()?.to_string(),
        status: p.get("status")?.as_str()?.to_string(),
        confidence: p.get("confidence")?.as_f64()?,
        detail: p.get("detail")?.as_str()?.to_string(),
    })
}

/// 当前配置 → 签名（`sig` 字段值）。输入面 = D2=A：`decision` 全字段 +
/// 主力模型 + 决策 provider 的 key 存在性（不存值）。
///
/// `decision` 段存在性与启用性由调用方先行把关（`apply_intent_routing` 同款
/// 前置）；本函数只处理「路由已启用」的签名构造。
#[must_use]
pub fn signature(
    config: &Config,
    dec: &DecisionConfig,
    models: &ModelsConfig,
    env: &dyn Fn(&str) -> Option<String>,
    use_keychain: bool,
    soxbot_root: &std::path::Path,
) -> String {
    let mut v = serde_json::json!({
        "decision": {
            "model": dec.model,
            "low": dec.low,
            "mid": dec.mid,
            "high": dec.high,
            "enabled": dec.enabled,
            "threshold": dec.threshold,
            "midThreshold": dec.mid_threshold,
            "timeoutMs": dec.timeout_ms,
            "showInTui": dec.show_in_tui,
            "approvalAssist": dec.approval_assist.as_ref().map(|a| serde_json::json!({
                "enabled": a.enabled,
                "threshold": a.threshold,
                "timeoutMs": a.timeout_ms,
            })),
        },
        "default": format!("{}/{}", config.default_provider, config.default_model),
    });
    // key 存在性（不存值，R13）：决策 provider 段的 apiKey 引用能否解析出
    // 非空凭据。无引用 ⇒ 恒 false（与装配面一致：无鉴权 provider 照常装配）。
    let key_present = dec.model.as_deref().and_then(|spec| {
        let (provider, model) = spec.split_once('/')?;
        let p = models.providers.get(provider)?;
        let m = p.models.get(model)?;
        let _ = m;
        match &p.api_key_ref {
            None => Some(false),
            Some(r) => {
                let var = r.trim_start_matches('$');
                let from_env = env(var).filter(|s| !s.is_empty()).is_some();
                let from_kc = if use_keychain {
                    use soxbot_core::provider::keychain::CredentialStore as _;
                    soxbot_core::provider::keychain::default_store(soxbot_root)
                        .get(soxbot_core::provider::keychain::SERVICE_DEFAULT, var)
                        .ok()
                        .flatten()
                        .is_some_and(|s| !s.is_empty())
                } else {
                    false
                };
                Some(from_env || from_kc)
            }
        }
    });
    if let Some(kp) = key_present {
        v["keyPresent"] = serde_json::json!(kp);
    }
    serde_json::to_string(&v).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 行载荷 → journal `intent-route` 行 JSON（模拟 store.append_event 的落盘形态）。
    fn route_line(seq: u64, payload: serde_json::Value) -> String {
        serde_json::json!({
            "type": "event",
            "seq": seq,
            "ts_ms": 1_700_000_000_000u64,
            "kind": "intent-route",
            "payload": payload,
        })
        .to_string()
    }

    /// 写一个合法 journal（头行 + 若干事件行）。
    fn write_journal(path: &std::path::Path, lines: &[String]) {
        let header = serde_json::json!({
            "type": "header",
            "schema_version": 1,
            "session_id": "s-cache",
            "created_at_ms": 1_700_000_000_000u64,
        });
        let mut text = header.to_string();
        for l in lines {
            text.push('\n');
            text.push_str(l);
        }
        text.push('\n');
        std::fs::write(path, text).expect("写 journal");
    }

    fn hit_payload(sig: &str, cached: bool) -> serde_json::Value {
        serde_json::json!({
            "routed": true,
            "status": "classified",
            "confidence": 0.93,
            "from": "mock/m1",
            "to": "cheap/haiku-class",
            "detail": "状态=classified 概率=0.93 目标=cheap/haiku-class",
            "cached": cached,
            "sig": sig,
        })
    }

    #[test]
    fn lookup_hits_when_sig_matches() {
        let dir = std::env::temp_dir().join(format!("soxbot-rc-hit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("s.jsonl");
        write_journal(&path, &[route_line(1, hit_payload("SIG-A", true))]);
        let hit = lookup(&path, "SIG-A").expect("签名一致 ⇒ 命中");
        assert_eq!(hit.effective_model, "cheap/haiku-class");
        assert_eq!(hit.from_model, "mock/m1");
        assert_eq!(hit.status, "classified");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn lookup_misses_on_sig_mismatch() {
        let dir = std::env::temp_dir().join(format!("soxbot-rc-miss-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("s.jsonl");
        write_journal(&path, &[route_line(1, hit_payload("SIG-A", true))]);
        assert!(
            lookup(&path, "SIG-B").is_none(),
            "签名变化 ⇒ 失效重判（AC-2）"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn lookup_misses_on_absent_or_legacy() {
        let dir = std::env::temp_dir().join(format!("soxbot-rc-unc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        // ① 缺 `sig` 键（旧形态行——缓存面落地前写入）⇒ 不命中。
        let path = dir.join("s.jsonl");
        let legacy = serde_json::json!({
            "routed": true,
            "status": "classified",
            "confidence": 0.93,
            "from": "mock/m1",
            "to": "cheap/haiku-class",
            "detail": "状态=classified 概率=0.93 目标=cheap/haiku-class",
        });
        write_journal(&path, &[route_line(1, legacy)]);
        assert!(lookup(&path, "SIG-A").is_none(), "旧形态行（无 sig）不命中");
        // ② 无 intent-route 行 ⇒ 不命中（首轮）。
        let path2 = dir.join("s2.jsonl");
        write_journal(&path2, &[route_line(1, serde_json::json!({"round": 1}))]);
        assert!(lookup(&path2, "SIG-A").is_none(), "无路由行 ⇒ 照常判定");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 判定轮行（`cached:false` + `sig`）也是合法缓存源（AC-1 语义：
    /// `cached` 是观测面，不是可缓存性开关）。
    #[test]
    fn lookup_hits_on_verdict_line_as_cache_source() {
        let dir = std::env::temp_dir().join(format!("soxbot-rc-src-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("s.jsonl");
        write_journal(&path, &[route_line(1, hit_payload("SIG-A", false))]);
        let hit = lookup(&path, "SIG-A").expect("判定轮行作缓存源 ⇒ 命中");
        assert_eq!(hit.effective_model, "cheap/haiku-class");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn lookup_fail_open_on_missing_or_corrupt_journal() {
        let dir = std::env::temp_dir().join(format!("soxbot-rc-failopen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        // ① 文件不存在 ⇒ None（fail-open，AC-3）。
        assert!(lookup(&dir.join("nope.jsonl"), "SIG-A").is_none());
        // ② 损坏内容 ⇒ None（不报错、不静默崩溃）。
        let path = dir.join("corrupt.jsonl");
        std::fs::write(&path, "这不是 JSON\n").expect("写坏文件");
        assert!(lookup(&path, "SIG-A").is_none(), "损坏 ⇒ 照常判定");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn signature_covers_decision_and_primary_and_key_presence() {
        let cfg_json = |dp: &str, dm: &str| {
            format!(
                r#"{{
                    "schema_version": 1,
                    "defaultProvider": "{dp}",
                    "defaultModel": "{dm}",
                    "defaultThinkingLevel": "off",
                    "sessionDir": "~/tmp-rc-sessions",
                    "approval": {{ "mode": "deny-bash" }},
                    "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
                    "logging": {{ "level": "info", "dir": "~/tmp-rc-logs" }},
                    "decision": {{
                        "model": "decider/jev-latest",
                        "low": "cheap/haiku-class",
                        "enabled": true
                    }}
                }}"#
            )
        };
        let cfg = Config::from_json_validated(&cfg_json("mock", "m1")).expect("cfg");
        let dec = cfg.decision.clone().expect("decision 段");
        let no_key = ModelsConfig::default();
        let sig_a = signature(&cfg, &dec, &no_key, &|_| None, false, std::path::Path::new("/tmp/soxbot-test"));
        // 主力模型变化 ⇒ 签名变化（AC-2）。
        let cfg2 = Config::from_json_validated(&cfg_json("mock", "m2")).expect("cfg2");
        let sig_b = signature(&cfg2, &dec, &no_key, &|_| None, false, std::path::Path::new("/tmp/soxbot-test"));
        assert_ne!(sig_a, sig_b, "主力模型变化 ⇒ 重判");
        // decision 字段变化 ⇒ 签名变化。
        let mut dec2 = dec.clone();
        dec2.threshold = 0.9;
        let sig_c = signature(&cfg, &dec2, &no_key, &|_| None, false, std::path::Path::new("/tmp/soxbot-test"));
        assert_ne!(sig_a, sig_c, "阈值变化 ⇒ 重判");
        // 同输入 ⇒ 同签名（缓存可命中）。
        assert_eq!(sig_a, signature(&cfg, &dec, &no_key, &|_| None, false, std::path::Path::new("/tmp/soxbot-test")));
    }

    #[test]
    fn signature_reflects_key_presence_without_storing_value() {
        let cfg_json = r#"{
            "schema_version": 1,
            "defaultProvider": "mock",
            "defaultModel": "m1",
            "defaultThinkingLevel": "off",
            "sessionDir": "~/tmp-rc-sessions",
            "approval": { "mode": "deny-bash" },
            "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
            "logging": { "level": "info", "dir": "~/tmp-rc-logs" },
            "decision": { "model": "decider/jev-latest", "low": "cheap/haiku-class", "enabled": true }
        }"#;
        let cfg = Config::from_json_validated(cfg_json).expect("cfg");
        let dec = cfg.decision.clone().expect("decision 段");
        let mut models = ModelsConfig::default();
        models.providers.insert(
            "decider".to_string(),
            soxbot_core::provider::config::Provider {
                api: soxbot_core::provider::config::Api::OpenAiCompletions,
                base_url: "http://127.0.0.1:9".to_string(),
                api_key_ref: Some("$DECIDER_KEY".to_string()),
                api_version: None,
                auth: None,
                models: [(
                    "jev-latest".to_string(),
                    soxbot_core::provider::config::ModelDef {
                        name: None,
                        reasoning: false,
                        context_window: 32768,
                        max_tokens: 4096,
                        supports_tools: true,
                        image_auto_resize: None,
                        rank: None,
                        thinking_mode: Default::default(),
                        role: Default::default(),
                    },
                )]
                .into_iter()
                .collect(),
            },
        );
        let sig_no_key = signature(&cfg, &dec, &models, &|_| None, false, std::path::Path::new("/tmp/soxbot-test"));
        let sig_key = signature(
            &cfg,
            &dec,
            &models,
            &|v| (v == "DECIDER_KEY").then(|| "super-secret".to_string()),
            false,
            std::path::Path::new("/tmp/soxbot-test"),
        );
        assert_ne!(sig_no_key, sig_key, "key 存在性变化 ⇒ 重判");
        assert!(
            !sig_key.contains("super-secret"),
            "签名不得含 key 值（R13）：{sig_key}"
        );
    }
}
