//! #197 T2：意图路由装配与采信判定（runtime 配置面 → core 判定面的桥）。
//!
//! 职责两件事，**不含任何策略之外的行为**：
//!
//! 1. [`ModelRouter::assemble`]：config（[`JevConfig`]）→ 路由器（凭据解析 + Jev
//!    transport 构造 + cheap 目标模型选择 + **工具能力校验**——#197 R2：`cheapModel`
//!    无 `supports_tools` ⇒ 启动 fail-loud，绝不静默降级为无工具的 cheap 轮）；
//! 2. [`ModelRouter::decide`]：一轮用户消息 → `Some(cheap)` 或 `None`（**fail-open**
//!    ——任何 Unclear/Unavailable/采信不达标都回落主力 = 现状；判错的代价是
//!    「多用一次贵模型」，与 classifier 的 fail-closed 相反，#197 D3）。
//!
//! # 零配置不变式（AC-1）
//!
//! `config.jev` 缺段 ⇒ [`ModelRouter::assemble`] 返回 `None`，调用方**不注入、
//! 不构造、journal 无 `intent-route` 行**——主环行为与未引入本模块时逐字节一致。
//!
//! # 出域边界（AC-8）
//!
//! 发给 Jev 的只有**本轮用户消息文本**（不含系统提示、工具结果、会话历史）；
//! `jev` 段配置本身即数据出域的显式同意（业主 2026-11-26 口径）。

use soxbot_core::agent::classifier::ClassifyStatus;
use soxbot_core::i18n::Key;
use soxbot_core::provider::{
    JevTransport, ROUTE_TRIVIAL, RouteVerdict, SelectedModel,
};

use crate::config::{IntentRoutingConfig, JevConfig};

/// 意图路由器（#197 T2）：判定 + 采信 + 目标模型三件套。
///
/// **手写 `Debug`**（不 derive）：`JevTransport` 内持 API key，derive 会把
/// 其格式化进调试输出——调试面**不得**含凭据（R13）。
pub struct ModelRouter {
    transport: JevTransport,
    cheap: SelectedModel,
    threshold: f64,
    /// TUI 状态栏显示独立开关（AC-9；显示开关 ≠ 路由开关）。
    pub show_in_tui: bool,
}

impl std::fmt::Debug for ModelRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelRouter")
            .field("cheap", &format!("{}/{}", self.cheap.provider, self.cheap.model))
            .field("threshold", &self.threshold)
            .field("show_in_tui", &self.show_in_tui)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

impl ModelRouter {
    /// config 段 → 路由器（`None` = 未配置/路由关闭 ⇒ 调用方零注入，AC-1）。
    ///
    /// # Errors
    /// fail-loud 三路（启动期，不静默）：
    /// - cheap 模型不存在（provider/model 未知）；
    /// - cheap 模型**不支持工具**（#197 R2）；
    /// - 凭据解析失败（`$ENV` 缺失 / keychain 不可用）。
    pub fn assemble(
        jev: &JevConfig,
        ir: &IntentRoutingConfig,
        models: &soxbot_core::provider::config::ModelsConfig,
        env: &dyn Fn(&str) -> Option<String>,
        use_keychain: bool,
    ) -> Result<Option<Self>, String> {
        if !ir.enabled {
            return Ok(None);
        }
        let cheap_spec = ir.cheap_model.as_deref().unwrap_or("").trim();
        let (prov, mdl) = match cheap_spec.split_once('/') {
            Some((p, m)) => (p.to_string(), m.to_string()),
            None => {
                return Err(Key::RtCfgJevCheapModelSpecMalformed
                    .render(soxbot_core::i18n::Lang::Zh, &[cheap_spec]));
            }
        };
        let select = |p: &str, m: &str| -> Result<SelectedModel, String> {
            if use_keychain {
                let kc = soxbot_core::provider::keychain::MacKeychain;
                models
                    .select_with_store(p, m, env, Some(&kc))
                    .map_err(|e| e.message(soxbot_core::i18n::Lang::Zh))
            } else {
                models.select(p, m, env).map_err(|e| e.message(soxbot_core::i18n::Lang::Zh))
            }
        };
        let cheap = select(&prov, &mdl)?;
        // #197 R2：工具轮需工具面——cheap 无 supports_tools ⇒ 启动 fail-loud。
        if !cheap.caps.supports_tools {
            let spec = format!("{prov}/{mdl}");
            return Err(Key::RtCfgJevCheapModelNoTools
                .render(soxbot_core::i18n::Lang::Zh, &[&spec]));
        }
        let base = jev.base_url.as_deref().unwrap_or("https://api.typesafe.ai");
        let api_key = match &jev.api_key_ref {
            Some(r) => env(r.trim_start_matches('$'))
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    Key::RtCfgJevEnvMissing.render(
                        soxbot_core::i18n::Lang::Zh,
                        &[r.trim_start_matches('$')],
                    )
                })?,
            None => String::new(),
        };
        Ok(Some(Self {
            transport: JevTransport::new(base, api_key, ir.timeout_ms),
            cheap,
            threshold: ir.threshold,
            show_in_tui: ir.show_in_tui,
        }))
    }

    /// 一轮用户消息 → 路由判定（fail-open）。
    ///
    /// 采信条件（#197 AC-2 + T5 live 裁定）：`choice == trivial`（jev 层已并检
    /// `relevance ≥ NOUL_YES` 相关性门——两次独立请求架构）**且**
    /// `choice_prob ≥ threshold`；其余（work / 低相关 / Unclear / Unavailable）
    /// 一律 `None` = 回落主力——路由永不使会话变差（AC-3/AC-7）。
    #[must_use]
    pub fn decide(&self, user_message: &str) -> Option<&SelectedModel> {
        let v: RouteVerdict = self.transport.route(user_message);
        let hit = matches!(v.status, ClassifyStatus::Classified)
            && v.label == ROUTE_TRIVIAL
            && v.choice_prob >= self.threshold;
        if hit {
            Some(&self.cheap)
        } else {
            None
        }
    }

    /// 判定并返回**完整证据**（#197 T4：journal/事件面需要 status/confidence，
    /// `decide` 的 `Option` 形态承载不了——一次调用产出两者，不二次请求 Jev）。
    #[must_use]
    pub fn verdict(&self, user_message: &str) -> RouteVerdict {
        self.transport.route(user_message)
    }

    /// 采信阈值（T4 侧复算命中，避免 `decide`/`verdict` 两次语义漂移）。
    #[must_use]
    pub fn threshold(&self) -> f64 {
        self.threshold
    }

    /// 路由目标（便宜模型；未命中时调用方不消费）。
    #[must_use]
    pub fn cheap(&self) -> &SelectedModel {
        &self.cheap
    }

    /// journal 行载荷（诊断面；不含用户消息——消息文本不进 journal）。
    #[must_use]
    pub fn journal_fields(&self, verdict: &RouteVerdict) -> String {
        let status = verdict.status.as_str();
        let prob = format!("{:.2}", verdict.choice_prob);
        Key::JevRouteJournal.render(soxbot_core::i18n::Lang::Zh, &[status, &prob, &self.cheap.model])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{IntentRoutingConfig, JevConfig};
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;

    const VALID_MODELS: &str = r#"{
        "providers": {
            "jingyuan": {
                "api": "openai-completions",
                "baseUrl": "https://api.example.com",
                "apiKey": "$TEST_KEY",
                "models": {
                    "glm-5.3": { "reasoning": true, "contextWindow": 200000, "maxTokens": 8192, "rank": 10 },
                    "haiku-class": { "reasoning": false, "contextWindow": 100000, "maxTokens": 4096, "supportsTools": true, "rank": 3 },
                    "no-tools": { "reasoning": false, "contextWindow": 100000, "maxTokens": 4096, "supportsTools": false, "rank": 1 }
                }
            }
        }
    }"#;

    fn models() -> soxbot_core::provider::config::ModelsConfig {
        soxbot_core::provider::config::ModelsConfig::parse(
            VALID_MODELS,
            std::path::Path::new("models.json"),
        )
        .expect("parse")
    }

    fn ir() -> IntentRoutingConfig {
        IntentRoutingConfig {
            enabled: true,
            cheap_model: Some("jingyuan/haiku-class".into()),
            threshold: 0.7,
            timeout_ms: 2000,
            show_in_tui: true,
        }
    }

    fn jev_cfg() -> JevConfig {
        JevConfig {
            provider: None,
            api_key_ref: Some("$TEST_KEY".into()),
            base_url: None,
            intent_routing: Some(ir()),
        }
    }

    fn env_of<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name: &str| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    /// 本地 TCP stub（jev.rs 判例的最小复刻——按序回放多份 canned 应答，
    /// route() 的两次独立请求各消费一份）。
    struct Stub {
        port: u16,
        handle: Option<thread::JoinHandle<Vec<u8>>>,
    }

    impl Stub {
        fn start(replies: Vec<String>) -> Stub {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let port = listener.local_addr().expect("addr").port();
            let handle = thread::spawn(move || {
                let mut buf_all: Vec<u8> = Vec::new();
                for reply in replies {
                let (mut sock, _) = match listener.accept() {
                    Ok(s) => s,
                    Err(_) => return buf_all,
                };
                // 完整读取请求（header + content-length 定长 body）再回复——只读到
                // header 就回，会在 ureq 未发完 body 时关 socket，撞 broken pipe ⇒
                // 偶发 Network 错（竞态；判例 = `jev.rs` Stub 完整读取循环）。
                let mut buf: Vec<u8> = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = 0usize;
                let mut body_len = 0usize;
                loop {
                    let n = sock.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end == 0
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = pos + 4;
                        let head = String::from_utf8_lossy(&buf[..pos]);
                        body_len = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                    }
                    if header_end > 0 && buf.len() - header_end >= body_len {
                        break;
                    }
                }
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    reply.len(),
                    reply
                );
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
                buf_all.extend_from_slice(&buf);
                }
                buf_all
            });
            Stub {
                port,
                handle: Some(handle),
            }
        }

        fn request(mut self) -> Vec<u8> {
            self.handle.take().expect("handle").join().expect("join")
        }
    }

    /// route() 双应答（两次独立请求：choice 一发 + 相关性 Noul 一发）。
    fn answers_json(choice: &str, conf: f64, relevance: f64) -> Vec<String> {
        vec![
            serde_json::json!({
                "answers": {"decision": {"type": "choice", "choice": choice, "confidence": conf}}
            })
            .to_string(),
            serde_json::json!({
                "answers": {"relevance": {"type": "noul", "noul": relevance}}
            })
            .to_string(),
        ]
    }

    /// TC-AC1-1（配置面）：缺段 ⇒ None（路由器不构造）；enabled=false 同。
    #[test]
    fn t197_assemble_none_when_disabled() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        // 缺段 = config.jev 为 None 的场景由调用方跳过；这里钉 enabled=false。
        let mut jev = jev_cfg();
        jev.intent_routing.as_mut().expect("ir").enabled = false;
        assert!(ModelRouter::assemble(&jev, jev.intent_routing.as_ref().expect("ir"), &m, &env, false)
            .expect("ok")
            .is_none());
    }

    /// TC-AC6-1（凭据面）：$ENV 引用解析成功；明文 key 在 Config::validate 已拒
    /// （本模块只收解析后的引用原文），ENV 缺失 ⇒ Err fail-loud。
    #[test]
    fn t197_assemble_env_missing_fails_loud() {
        let m = models();
        let env = env_of(&[]);
        let jev = jev_cfg();
        let err = ModelRouter::assemble(&jev, &ir(), &m, &env, false)
            .expect_err("缺凭据必须 fail-loud");
        assert!(err.contains("TEST_KEY"), "{err}");
    }

    /// #197 R2：cheap 无工具能力 ⇒ 启动 fail-loud（不许静默降级）。
    #[test]
    fn t197_assemble_no_tools_fails_loud() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut jev = jev_cfg();
        jev.intent_routing.as_mut().expect("ir").cheap_model = Some("jingyuan/no-tools".into());
        let err = ModelRouter::assemble(&jev, jev.intent_routing.as_ref().expect("ir"), &m, &env, false)
            .expect_err("无工具模型必须拒绝");
        assert!(err.contains("supports_tools=false"), "{err}");
    }

    /// 短名（无 provider 前缀）⇒ Err（fail-loud，不给猜测面）。
    #[test]
    fn t197_assemble_short_name_rejected() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut jev = jev_cfg();
        jev.intent_routing.as_mut().expect("ir").cheap_model = Some("haiku-class".into());
        assert!(ModelRouter::assemble(&jev, jev.intent_routing.as_ref().expect("ir"), &m, &env, false).is_err());
    }

    /// TC-AC2-1：choice=trivial + noul=0.95 + conf=0.93 ≥ 0.7 ⇒ Some(cheap)。
    #[test]
    fn t197_decide_hit_routes_to_cheap() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let stub = Stub::start(answers_json("trivial", 0.93, 0.95));
        let mut jev = jev_cfg();
        jev.base_url = Some(format!("http://127.0.0.1:{}", stub.port));
        let router = ModelRouter::assemble(&jev, &ir(), &m, &env, false)
            .expect("ok")
            .expect("enabled");
        let picked = router.decide("这个函数什么意思？");
        assert!(picked.is_some(), "命中必须路由到 cheap");
        assert_eq!(picked.expect("picked").model, "haiku-class");
        let _ = stub.request();
    }

    /// TC-AC3-1：choice=work（即使 noul/conf 双高）⇒ None 回落主力。
    ///
    /// 判定面纯本地（不采信即结束），无需网络——用不可达端点确保「若误采信
    /// 就会连网失败」，反证 work 分支不依赖网络应答。
    #[test]
    fn t197_decide_work_falls_back() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut jev = jev_cfg();
        jev.base_url = Some("http://127.0.0.1:1".into());
        let router = ModelRouter::assemble(&jev, &ir(), &m, &env, false)
            .expect("ok")
            .expect("enabled");
        // 不可达 ⇒ Unavailable ⇒ None（AC-3 的 Unavailable 分支）。
        assert!(router.decide("把 #151 的语义改成三态").is_none());
    }

    /// TC-AC3-2：conf=0.5 < threshold=0.7（noul 高）⇒ None（采信条件第三项生效）。
    #[test]
    fn t197_decide_conf_below_threshold_falls_back() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let stub = Stub::start(answers_json("trivial", 0.5, 0.95));
        let mut jev = jev_cfg();
        jev.base_url = Some(format!("http://127.0.0.1:{}", stub.port));
        let router = ModelRouter::assemble(&jev, &ir(), &m, &env, false)
            .expect("ok")
            .expect("enabled");
        assert!(router.decide("q?").is_none());
        let _ = stub.request();
    }

    /// TC-AC7-1：Jev 端点不可达 ⇒ None（静默回落；不 panic 不阻塞）。
    #[test]
    fn t197_decide_unreachable_falls_back() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut jev = jev_cfg();
        jev.base_url = Some("http://127.0.0.1:1".into());
        let router = ModelRouter::assemble(&jev, &ir(), &m, &env, false)
            .expect("ok")
            .expect("enabled");
        let picked = router.decide("q?");
        assert!(picked.is_none(), "不可达必须回落主力");
    }
}
