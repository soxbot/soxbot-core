//! #197 T2 / decision-model D2：意图路由装配与采信判定（runtime 配置面 → core 判定面的桥）。
//!
//! 职责两件事，**不含任何策略之外的行为**：
//!
//! 1. [`ModelRouter::assemble`]：config（[`DecisionConfig`]）→ 路由器（决策模型 role
//!    校验 + 低档目标模型选择 + **工具能力校验**——#197 R2：`low` 无 `supports_tools`
//!    ⇒ 拒绝装配，绝不静默降级为无工具的便宜轮）；
//! 2. [`ModelRouter::decide`]：一轮用户消息 → `Some(low)` 或 `None`（**fail-open**
//!    ——任何 Unclear/Unavailable/采信不达标都回落主力 = 现状；判错的代价是
//!    「多用一次贵模型」，与 classifier 的 fail-closed 相反，#197 D3）。
//!
//! # 零配置不变式（AC-1）
//!
//! `config.decision` 缺段 ⇒ [`ModelRouter::assemble`] 返回 `None`，调用方**不注入、
//! 不构造、journal 无 `intent-route` 行**——主环行为与未引入本模块时逐字节一致。
//!
//! # 出域边界（AC-8）
//!
//! 发给决策模型的只有**本轮用户消息文本**（不含系统提示、工具结果、会话历史）；
//! `decision` 段配置本身即数据出域的显式同意（业主 2026-11-26 口径）。
//!
//! # decision-model D1/D2（业主裁定 1A/2A）
//!
//! 决策模型不是特殊渠道：`provider`/`endpoint`/`key` 全部来自 `models.json` 的
//! provider 段（jingyuan 有 jev、阿里有 qwen-decision，都是普通 `role: "decision"`
//! 模型）；`config.json` 只做选型与分层指配。

use soxbot_core::agent::classifier::ClassifyStatus;
use soxbot_core::i18n::Key;
use soxbot_core::provider::{
    JevTransport, ModelRole, ROUTE_LIGHT, ROUTE_TRIVIAL, RouteVerdict, SelectedModel,
};

use crate::config::DecisionConfig;

/// 意图路由器（#197 T2）：判定 + 采信 + 目标模型三件套。
///
/// **手写 `Debug`**（不 derive）：`JevTransport` 内持 API key，derive 会把
/// 其格式化进调试输出——调试面**不得**含凭据（R13）。
pub struct ModelRouter {
    transport: JevTransport,
    low: SelectedModel,
    /// mid 档目标（3tier 2A：`decision.mid` 未配 ⇒ `None`，light 判档回落主力）。
    mid: Option<SelectedModel>,
    /// 显式主力（3tier D2 补遗：`decision.high` 未配 ⇒ `None` = CLI/session 选型；
    /// 配了 ⇒ work 档与一切回落档落到它）。
    high: Option<SelectedModel>,
    threshold: f64,
    /// 3tier D4：light→mid 下探置信带下限（`midThreshold ≥ threshold`，配置期校验）。
    mid_threshold: f64,
    /// TUI 状态栏显示独立开关（AC-9；显示开关 ≠ 路由开关）。
    pub show_in_tui: bool,
}

impl std::fmt::Debug for ModelRouter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelRouter")
            .field("low", &format!("{}/{}", self.low.provider, self.low.model))
            .field(
                "mid",
                &self
                    .mid
                    .as_ref()
                    .map(|m| format!("{}/{}", m.provider, m.model)),
            )
            .field(
                "high",
                &self
                    .high
                    .as_ref()
                    .map(|m| format!("{}/{}", m.provider, m.model)),
            )
            .field("threshold", &self.threshold)
            .field("mid_threshold", &self.mid_threshold)
            .field("show_in_tui", &self.show_in_tui)
            .field("api_key", &"<redacted>")
            .finish()
    }
}

impl ModelRouter {
    /// config 段 → 路由器（`None` = 未配置/路由关闭 ⇒ 调用方零注入，AC-1）。
    ///
    /// # Errors
    /// 装配期失败三路（S3 起由调用方降级为 warning + 禁用路由，不中止会话）：
    /// - 决策/低档模型 `provider/model` 形式非法或 models.json 中不存在；
    /// - 决策模型未标 `role: "decision"`（D1）；
    /// - 低档模型**不支持工具**（#197 R2）。
    pub fn assemble(
        dec: &DecisionConfig,
        models: &soxbot_core::provider::config::ModelsConfig,
        env: &dyn Fn(&str) -> Option<String>,
        use_keychain: bool,
        soxbot_root: &std::path::Path,
    ) -> Result<Option<Self>, String> {
        if !dec.enabled {
            return Ok(None);
        }
        let select = |spec: &str| -> Result<SelectedModel, String> {
            let (prov, mdl) = match spec.split_once('/') {
                Some((p, m)) => (p, m),
                None => {
                    return Err(Key::RtCfgJevCheapModelSpecMalformed
                        .render(soxbot_core::i18n::Lang::Zh, &[spec]));
                }
            };
            let out = if use_keychain {
                let kc = soxbot_core::provider::keychain::default_store(soxbot_root);
                models.select_with_store(prov, mdl, env, Some(&kc))
            } else {
                models.select(prov, mdl, env)
            };
            out.map_err(|e| e.message(soxbot_core::i18n::Lang::Zh))
        };
        // D1：决策模型必须是 models.json 里标了 role="decision" 的普通模型。
        let dec_spec = dec.model.as_deref().unwrap_or("").trim();
        let decision = select(dec_spec)?;
        if decision.caps.role != ModelRole::Decision {
            return Err(
                Key::RtCfgDecisionModelRoleMissing.render(soxbot_core::i18n::Lang::Zh, &[dec_spec])
            );
        }
        // D2：低档目标（原 cheapModel）——工具轮需工具面（#197 R2）。
        let low_spec = dec.low.as_deref().unwrap_or("").trim();
        let low = select(low_spec)?;
        if !low.caps.supports_tools {
            let spec = format!("{}/{}", low.provider, low.model);
            return Err(
                Key::RtCfgJevCheapModelNoTools.render(soxbot_core::i18n::Lang::Zh, &[&spec])
            );
        }
        // 传输层凭据/端点全部取自决策模型所属 provider 段（无旁路）。
        let api_key = decision.api_key.clone().unwrap_or_default();
        // 3tier 2A：mid 缺配 ⇒ None（light 判档回落主力，平滑升级；mid 也须工具面）。
        let mid = match dec.mid.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => {
                let m = select(spec)?;
                if !m.caps.supports_tools {
                    return Err(
                        Key::RtCfgDecisionMidNoTools.render(soxbot_core::i18n::Lang::Zh, &[spec])
                    );
                }
                Some(m)
            }
            None => None,
        };
        // 3tier D2 补遗：显式 high（未配 = CLI/session 选型不变；配了 = work 档与
        // 一切回落档的目标；与 low/mid 同判 R2 工具面）。
        let high = match dec.high.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(spec) => {
                let h = select(spec)?;
                if !h.caps.supports_tools {
                    return Err(
                        Key::RtCfgDecisionHighNoTools.render(soxbot_core::i18n::Lang::Zh, &[spec])
                    );
                }
                Some(h)
            }
            None => None,
        };
        Ok(Some(Self {
            transport: JevTransport::new(&decision.base_url, api_key, dec.timeout_ms),
            low,
            mid,
            high,
            threshold: dec.threshold,
            mid_threshold: dec.mid_threshold,
            show_in_tui: dec.show_in_tui,
        }))
    }

    /// 一轮用户消息 → 路由判定（fail-open）。
    ///
    /// 采信条件（#197 AC-2 + 3tier D1/D3）：Noul 门已在 jev 层并检
    /// （`relevance ≥ NOUL_YES`）；本层按 label 分档：
    /// - `trivial` 且 `choice_prob ≥ threshold` ⇒ [`RouteTarget::Low`]；
    /// - `light` 且 `choice_prob ≥ mid_threshold` ⇒ mid（未配 ⇒ 主力）；
    ///   置信带不足 ⇒ 不下探（取主力，3A）；
    /// - `work` / Unclear / Unavailable ⇒ [`RouteTarget::None`] = 回落主力。
    /// 路由永不使会话变差（AC-3/AC-7）。
    #[must_use]
    pub fn decide(&self, user_message: &str) -> RouteTarget<'_> {
        let v: RouteVerdict = self.transport.route(user_message);
        self.map_verdict(&v)
    }

    /// 判定 → 目标分档（`decide`/`verdict`/journal 共用的单一真源，不二次请求；
    /// `pub(crate)`：run.rs 消费点直接复用，避免语义漂移）。
    pub(crate) fn map_verdict(&self, v: &RouteVerdict) -> RouteTarget<'_> {
        if !matches!(v.status, ClassifyStatus::Classified) {
            return RouteTarget::None;
        }
        match v.label.as_str() {
            ROUTE_TRIVIAL if v.choice_prob >= self.threshold => RouteTarget::Low(&self.low),
            ROUTE_LIGHT if v.choice_prob >= self.mid_threshold => match &self.mid {
                Some(m) => RouteTarget::Mid(m),
                // 2A：mid 未配 ⇒ light 判档回落主力（不误用 low 的小模型）。
                None => RouteTarget::None,
            },
            _ => RouteTarget::None,
        }
    }

    /// 判定并返回**完整证据**（#197 T4：journal/事件面需要 status/confidence，
    /// `decide` 的 `Option` 形态承载不了——一次调用产出两者，不二次请求）。
    #[must_use]
    pub fn verdict(&self, user_message: &str) -> RouteVerdict {
        self.transport.route(user_message)
    }

    /// 采信阈值（T4 侧复算命中，避免 `decide`/`verdict` 两次语义漂移）。
    #[must_use]
    pub fn threshold(&self) -> f64 {
        self.threshold
    }

    /// #211 A3：审批辅助旁路判定（复用同一 transport——D5 复用 `decision.model`；
    /// 阈值取 `approvalAssist.threshold`，由调用方传入）。**建议 ≠ 决策**：结果仅
    /// 供 UI/journal 观测，裁决仍在人/既有审批策略。
    #[must_use]
    pub fn approval_advise(
        &self,
        req: &soxbot_core::tools::approval::ApprovalRequest,
    ) -> soxbot_core::provider::ApprovalAdvice {
        self.transport.approval_assist(req)
    }

    /// 同 [`Self::approval_advise`]，但按调用方给定的总超时派生传输层（#211 D5：
    /// `approvalAssist.timeoutMs` 独立于路由面超时；0 沿用路由面超时）。
    #[must_use]
    pub fn approval_advise_with_timeout(
        &self,
        req: &soxbot_core::tools::approval::ApprovalRequest,
        timeout_ms: u64,
    ) -> soxbot_core::provider::ApprovalAdvice {
        if timeout_ms == 0 {
            return self.transport.approval_assist(req);
        }
        self.transport.with_timeout(timeout_ms).approval_assist(req)
    }

    /// 路由目标（低档模型；未命中时调用方不消费）。
    #[must_use]
    pub fn low(&self) -> &SelectedModel {
        &self.low
    }

    /// 本 run 的有效主力（3tier D2 补遗）：显式 `decision.high` 优先，未配 = 调用方
    /// 选型 `sel`。work 档与一切回落档（Unclear/Unavailable/置信带不足/mid 未配）
    /// 的目标都经此解析——单一出口，不散落两处。
    #[must_use]
    pub fn primary<'a>(&'a self, sel: &'a SelectedModel) -> &'a SelectedModel {
        self.high.as_ref().unwrap_or(sel)
    }

    /// journal 行载荷（诊断面；不含用户消息——消息文本不进 journal）。
    /// 3tier D5：目标面 = 分档目标（未命中 = 主力）；带判定证据（error 不丢，
    /// 调阈值不再需要 curl 复现——decision 配置轮发现面）。
    #[must_use]
    pub fn journal_fields(&self, verdict: &RouteVerdict, sel: &SelectedModel) -> String {
        let status = verdict.status.as_str();
        let prob = format!("{:.2}", verdict.choice_prob);
        let tier = self.map_verdict(verdict);
        let target = match &tier {
            RouteTarget::Low(m) | RouteTarget::Mid(m) => format!("{}/{}", m.provider, m.model),
            RouteTarget::None => {
                format!("{}/{}", self.primary(sel).provider, self.primary(sel).model)
            }
        };
        let evidence = if verdict.error.is_empty() {
            String::new()
        } else {
            // F1（0.9.0 评审）：证据标签入文案表（棘轮：裸中文 0 行）。
            soxbot_core::i18n::Key::JevRouteEvidence
                .render(soxbot_core::i18n::Lang::Zh, &[&verdict.error])
        };
        Key::JevRouteJournal.render(
            soxbot_core::i18n::Lang::Zh,
            &[status, &prob, &target, &evidence],
        )
    }
}

/// 路由目标三档（3tier D1）：`None` = 回落主力（fail-open），`Low`/`Mid` =
/// 便宜/中档执行模型。`High` 恒等主力（缺省语义，不单独建模）。
pub enum RouteTarget<'a> {
    /// 回落主力。
    None,
    /// trivial 档命中 ⇒ low 执行模型。
    Low(&'a SelectedModel),
    /// light 档命中且过置信带 ⇒ mid 执行模型。
    Mid(&'a SelectedModel),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DecisionConfig, JevConfig};
    use crate::test_support::accept_with_retry;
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
                    "jev-latest": { "reasoning": false, "contextWindow": 32768, "maxTokens": 4096, "role": "decision" },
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

    fn dec() -> DecisionConfig {
        DecisionConfig {
            model: Some("jingyuan/jev-latest".into()),
            high: None,
            mid: None,
            low: Some("jingyuan/haiku-class".into()),
            enabled: true,
            threshold: 0.7,
            mid_threshold: 0.85,
            timeout_ms: 2000,
            show_in_tui: true,
            approval_assist: None,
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
                    let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) else {
                        return buf_all;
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

    /// TC-AC1-1（配置面）：enabled=false ⇒ None（路由器不构造）；
    /// 缺段（config.decision 为 None）由调用方跳过，不入本模块。
    #[test]
    fn t197_assemble_none_when_disabled() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.enabled = false;
        assert!(
            ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
                .expect("ok")
                .is_none()
        );
    }

    /// D1：决策模型未标 role="decision" ⇒ Err（选型面校验）。
    #[test]
    fn t_decision_model_role_missing_rejected() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.model = Some("jingyuan/haiku-class".into());
        let err = ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test")).expect_err("role 未标必须拒绝");
        assert!(err.contains("decision"), "{err}");
    }

    /// D1：决策模型不存在（provider/model 未知）⇒ Err。
    #[test]
    fn t_decision_model_unknown_rejected() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.model = Some("jingyuan/no-such".into());
        assert!(ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test")).is_err());
    }

    /// #197 R2：low 无工具能力 ⇒ Err（不许静默降级）。
    #[test]
    fn t197_assemble_no_tools_fails_loud() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.low = Some("jingyuan/no-tools".into());
        let err = ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test")).expect_err("无工具模型必须拒绝");
        assert!(err.contains("supports_tools=false"), "{err}");
    }

    /// 短名（无 provider 前缀）⇒ Err（不给猜测面）。
    #[test]
    fn t197_assemble_short_name_rejected() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.low = Some("haiku-class".into());
        assert!(ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test")).is_err());
    }

    /// D4：旧 jev 段映射——cheapModel→low、旋钮平移、apiKeyRef 弃用。
    #[test]
    fn t_legacy_jev_maps_to_decision() {
        let legacy = JevConfig {
            provider: Some("typesafe".into()),
            api_key_ref: Some("$OLD_KEY".into()),
            base_url: Some("https://old.example.com".into()),
            intent_routing: Some(crate::config::LegacyIntentRouting {
                enabled: true,
                cheap_model: Some("jingyuan/haiku-class".into()),
                threshold: 0.8,
                timeout_ms: 500,
                show_in_tui: false,
            }),
        };
        let d = legacy.to_decision();
        assert_eq!(d.low.as_deref(), Some("jingyuan/haiku-class"));
        assert!(d.enabled);
        assert!((d.threshold - 0.8).abs() < f64::EPSILON);
        assert_eq!(d.timeout_ms, 500);
        assert!(!d.show_in_tui);
        assert!(d.model.is_none(), "旧段无决策模型选型，须由用户补配");
    }

    /// TC-AC2-1：choice=trivial + noul=0.95 + conf=0.93 ≥ 0.7 ⇒ Some(low)。
    /// 传输层凭据/端点来自决策模型 provider 段（baseUrl=stub 端口）。
    #[test]
    fn t197_decide_hit_routes_to_low() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let stub = Stub::start(answers_json("trivial", 0.93, 0.95));
        // 把 jev-latest 挂到本地 stub：重写 models.json 内容里的 baseUrl。
        let models_json = VALID_MODELS.replace(
            "https://api.example.com",
            &format!("http://127.0.0.1:{}", stub.port),
        );
        let m = soxbot_core::provider::config::ModelsConfig::parse(
            &models_json,
            std::path::Path::new("models.json"),
        )
        .expect("parse stub models");
        let router = ModelRouter::assemble(&dec(), &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        let picked = router.decide("这个函数什么意思？");
        assert!(matches!(picked, RouteTarget::Low(_)), "命中必须路由到 low");
        if let RouteTarget::Low(m) = picked {
            assert_eq!(m.model, "haiku-class");
        }
        let _ = stub.request();
    }

    /// TC-AC3-1：choice=work（即使 noul/conf 双高）⇒ None 回落主力（纯本地判定）。
    #[test]
    fn t197_decide_work_falls_back() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        // 不可达端点：若误采信就会连网失败，反证 work 分支不依赖网络应答。
        d.model = Some("jingyuan/jev-latest".into());
        let models_json = VALID_MODELS.replace("https://api.example.com", "http://127.0.0.1:1");
        let m = soxbot_core::provider::config::ModelsConfig::parse(
            &models_json,
            std::path::Path::new("models.json"),
        )
        .expect("parse");
        let router = ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        assert!(
            matches!(router.decide("把 #151 的语义改成三态"), RouteTarget::None),
            "work 判档必须回落主力"
        );
    }

    /// TC-AC3-2：conf=0.5 < threshold=0.7（noul 高）⇒ None（采信条件第三项生效）。
    #[test]
    fn t197_decide_conf_below_threshold_falls_back() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let stub = Stub::start(answers_json("trivial", 0.5, 0.95));
        let models_json = VALID_MODELS.replace(
            "https://api.example.com",
            &format!("http://127.0.0.1:{}", stub.port),
        );
        let m = soxbot_core::provider::config::ModelsConfig::parse(
            &models_json,
            std::path::Path::new("models.json"),
        )
        .expect("parse");
        let router = ModelRouter::assemble(&dec(), &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        assert!(
            matches!(router.decide("q?"), RouteTarget::None),
            "conf 低于 threshold 必须回落主力"
        );
        let _ = stub.request();
    }

    /// TC-AC7-1：决策模型端点不可达 ⇒ None（静默回落；不 panic 不阻塞）。
    #[test]
    fn t197_decide_unreachable_falls_back() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let models_json = VALID_MODELS.replace("https://api.example.com", "http://127.0.0.1:1");
        let m = soxbot_core::provider::config::ModelsConfig::parse(
            &models_json,
            std::path::Path::new("models.json"),
        )
        .expect("parse");
        let router = ModelRouter::assemble(&dec(), &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        let picked = router.decide("q?");
        assert!(matches!(picked, RouteTarget::None), "不可达必须回落主力");
    }

    // ══════════════ 3tier D1/D3：三档分档钉板 ══════════════

    /// light 判档 + conf 过 midThreshold + mid 已配 ⇒ Mid（3tier 2A）。
    #[test]
    fn t3t_decide_light_hits_mid() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.mid = Some("jingyuan/haiku-class".into()); // 复用支持工具的模型当 mid
        let stub = Stub::start(answers_json("light", 0.88, 0.95));
        let models_json = VALID_MODELS.replace(
            "https://api.example.com",
            &format!("http://127.0.0.1:{}", stub.port),
        );
        let m = soxbot_core::provider::config::ModelsConfig::parse(
            &models_json,
            std::path::Path::new("models.json"),
        )
        .expect("parse");
        let router = ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        let tier = router.decide("给这个函数加一行日志");
        assert!(matches!(tier, RouteTarget::Mid(_)), "light+0.88≥0.85 ⇒ Mid");
        let _ = stub.request();
    }

    /// light 判档但 conf 落在 [threshold, midThreshold) 置信带内 ⇒ None（3A：
    /// 不下探，模糊带一律取高档）。
    #[test]
    fn t3t_decide_light_conf_band_falls_back() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.mid = Some("jingyuan/haiku-class".into());
        let stub = Stub::start(answers_json("light", 0.75, 0.95));
        let models_json = VALID_MODELS.replace(
            "https://api.example.com",
            &format!("http://127.0.0.1:{}", stub.port),
        );
        let m = soxbot_core::provider::config::ModelsConfig::parse(
            &models_json,
            std::path::Path::new("models.json"),
        )
        .expect("parse");
        let router = ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        assert!(
            matches!(router.decide("q?"), RouteTarget::None),
            "0.75 ∈ [0.7, 0.85) ⇒ 不下探，回落主力"
        );
        let _ = stub.request();
    }

    /// light 判档、conf 过带，但 mid 未配 ⇒ None（2A：未配回落主力，不误用 low）。
    #[test]
    fn t3t_decide_light_without_mid_falls_back() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let stub = Stub::start(answers_json("light", 0.95, 0.95));
        let models_json = VALID_MODELS.replace(
            "https://api.example.com",
            &format!("http://127.0.0.1:{}", stub.port),
        );
        let m = soxbot_core::provider::config::ModelsConfig::parse(
            &models_json,
            std::path::Path::new("models.json"),
        )
        .expect("parse");
        let router = ModelRouter::assemble(&dec(), &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        assert!(
            matches!(router.decide("q?"), RouteTarget::None),
            "mid 未配 ⇒ light 回落主力"
        );
        let _ = stub.request();
    }

    /// mid 指配无工具面模型 ⇒ 装配 Err（同 low 的 R2 判例；fail-open 由调用方）。
    #[test]
    fn t3t_assemble_mid_no_tools_fails() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.mid = Some("jingyuan/no-tools".into());
        let err = ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test")).expect_err("mid 无工具必须拒绝");
        assert!(err.contains("supports_tools=false"), "{err}");
    }

    /// 3tier D2 补遗：显式 high ⇒ primary() = high（work 档与一切回落档的目标）；
    /// 未配 high ⇒ primary() = 调用方选型（CLI/session 选型不变）。
    #[test]
    fn t3t_primary_resolves_explicit_high() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.high = Some("jingyuan/haiku-class".into());
        let router = ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        let sel = models()
            .select("jingyuan", "glm-5.3", &|k: &str| {
                env_of(&[("TEST_KEY", "v")])(k)
            })
            .expect("select main");
        let p = router.primary(&sel);
        assert_eq!(
            format!("{}/{}", p.provider, p.model),
            "jingyuan/haiku-class",
            "显式 high ⇒ work 档目标 = high"
        );
        // 未配 high：primary() = sel 逐字段不变。
        let mut d2 = dec();
        d2.high = None;
        let r2 = ModelRouter::assemble(
            &d2,
            &m,
            &env,
            false,
            std::path::Path::new("/tmp/soxbot-test"),
        )
            .expect("ok")
            .expect("enabled");
        let p2 = r2.primary(&sel);
        assert_eq!(p2.provider, sel.provider, "未配 high ⇒ provider = sel");
        assert_eq!(p2.model, sel.model, "未配 high ⇒ model = sel");
    }

    /// high 指配无工具面模型 ⇒ 装配 Err（同 mid/low 判例；fail-open 由调用方）。
    #[test]
    fn t3t_assemble_high_no_tools_fails() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let mut d = dec();
        d.high = Some("jingyuan/no-tools".into());
        let err = ModelRouter::assemble(&d, &m, &env, false, std::path::Path::new("/tmp/soxbot-test")).expect_err("high 无工具必须拒绝");
        assert!(err.contains("supports_tools=false"), "{err}");
    }

    /// journal 行：Unclear 时证据（relevance/choice）随行落盘（decision 配置轮
    /// 发现的观测缺口——调阈值不再需要 curl 复现）。
    #[test]
    fn t3t_journal_includes_evidence_on_unclear() {
        let m = models();
        let env = env_of(&[("TEST_KEY", "v")]);
        let stub = Stub::start(answers_json("trivial", 0.94, 0.22));
        let models_json = VALID_MODELS.replace(
            "https://api.example.com",
            &format!("http://127.0.0.1:{}", stub.port),
        );
        let m = soxbot_core::provider::config::ModelsConfig::parse(
            &models_json,
            std::path::Path::new("models.json"),
        )
        .expect("parse");
        let router = ModelRouter::assemble(&dec(), &m, &env, false, std::path::Path::new("/tmp/soxbot-test"))
            .expect("ok")
            .expect("enabled");
        let v = router.verdict("你好");
        // 主力占位（journal 未命中时 target = 主力 provider/model——只看字符串面）。
        let main = models()
            .select("jingyuan", "glm-5.3", &|k: &str| {
                env_of(&[("TEST_KEY", "v")])(k)
            })
            .expect("select main");
        let line = router.journal_fields(&v, &main);
        assert!(line.contains("证据=relevance=0.22"), "{line}");
        let _ = stub.request();
    }
}
