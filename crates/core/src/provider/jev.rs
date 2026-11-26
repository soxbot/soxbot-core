//! TypeSafe Jev（System One 决策模型）transport —— #197 T1（spike `spikes/jev-classify`
//! 映射核升格，commit `0b9651e` 判例）。
//!
//! # 三态语义（对齐 `crate::agent::classifier` 的 `ClassifyOutcome`）
//!
//! Jev `choice` **永远返回一个选项**（官方判例：台灯消息 0.96 硬选 desk_pro）——
//! 采信与否必须由 **companion Noul**（同请求并行一道 yes/no 题「是否恰有一个选项
//! 适用」）判定。三态映射：
//!
//! | Jev 面 | ClassifyOutcome 面 |
//! | ------ | ------ |
//! | `noul >= NOUL_YES` 且 choice 在 options 内 | `Classified`（label 原样） |
//! | `noul < NOUL_YES`（<=0.3 无选项适用 / 0.3~0.7 中间带） | `Unclear`（label 留诊断线索） |
//! | HTTP/网络/解析错误（含 4xx/5xx、超时） | `Unavailable`（error 留因） |
//!
//! # 安全注记
//!
//! - API key 经 ureq header 传（进程内，**不进 argv**、不落盘、不打印）；
//! - 请求体仅含调用方传入的 state/questions——**出域最小化**（#197 AC-8）；
//! - HTTP 总超时由构造参数注入（#197 F5：`timeoutMs` 缺省 800ms；路由面超时即
//!   回落主力，本模块不做重试——fail-open 由调用方兜底）。

use std::io::Read as _;
use std::time::Duration;

use serde_json::{Value, json};

use super::error::{NetworkDetail, ProviderError};
use crate::agent::classifier::{ClassifyOutcome, ClassifyStatus};
use crate::i18n::{Key, Lang};

/// companion Noul「明确是」阈值（官方判例 YES=0.7；S2 F1 采信条件之一）。
pub const NOUL_YES: f64 = 0.7;

/// Jev System One 端点路径（拼接在调用方给的 base 之后）。
pub const SYSTEM_ONE_PATH: &str = "/v1/systemone";

/// Jev HTTP transport（进程内 ureq——API key 进 header **不进 argv**，比 spike 的
/// curl config 文件面更干净；stub/live 同构：测试用本地 TCP stub 复刻 System One
/// 契约，判例 `client.rs` 测试模块 `Mock`）。
pub struct JevTransport {
    agent: ureq::Agent,
    api_key: String,
    /// System One 完整 endpoint。
    endpoint: String,
}

impl JevTransport {
    /// 生产构造：endpoint = base + [`SYSTEM_ONE_PATH`]；连接超时 3s，总超时 =
    /// `timeout_ms`（#197 F5 旋钮；路由面超时即回落，本模块不重试）。
    #[must_use]
    pub fn new(base_url: &str, api_key: String, timeout_ms: u64) -> Self {
        let endpoint = format!("{base_url}{SYSTEM_ONE_PATH}");
        Self::with_endpoint(endpoint, api_key, timeout_ms)
    }

    /// endpoint 直构造（生产入口 [`JevTransport::new`] 组装后委托；测试以本地
    /// stub 地址直接构造）。
    #[must_use]
    pub fn with_endpoint(endpoint: impl Into<String>, api_key: String, timeout_ms: u64) -> Self {
        let config = ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_millis(3_000)))
            .timeout_global(Some(Duration::from_millis(timeout_ms.max(1))))
            .build();
        Self {
            agent: config.new_agent(),
            api_key,
            endpoint: endpoint.into(),
        }
    }

    /// POST 一次 System One 请求，返回应答 JSON；错误统一收敛 [`ProviderError`]。
    pub fn system_one(&self, body: &Value) -> Result<Value, ProviderError> {
        let resp = self
            .agent
            .post(&self.endpoint)
            .header("Authorization", &format!("Bearer {}", self.api_key))
            .send_json(body)
            .map_err(|e| ProviderError::Network {
                url: self.endpoint.clone(),
                detail: NetworkDetail::Transport(e.to_string()),
            })?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let mut excerpt = String::new();
            let _ = resp
                .into_body()
                .into_reader()
                .take(300)
                .read_to_string(&mut excerpt);
            return Err(ProviderError::Api {
                status,
                url: self.endpoint.clone(),
                body_excerpt: excerpt,
                retry_after: None,
            });
        }
        // 体限长（64 KiB——System One 应答很小，越界/读失败按 Network 收敛）。
        let mut bytes = Vec::new();
        if let Err(e) = resp
            .into_body()
            .into_reader()
            .take(64 * 1024)
            .read_to_end(&mut bytes)
        {
            return Err(ProviderError::Network {
                url: self.endpoint.clone(),
                detail: NetworkDetail::StreamRead(e.to_string()),
            });
        }
        serde_json::from_slice(&bytes).map_err(|e| {
            ProviderError::Network {
                url: self.endpoint.clone(),
                detail: NetworkDetail::Transport(Key::JevErrNotJson
                    .render(Lang::Zh, &[&e.to_string()])),
            }
        })
    }

    /// 单次结构化判定（spike `jev_classify` 升格）：构造 choice + companion Noul
    /// 双问请求，应答映射 [`ClassifyOutcome`] 三态。
    #[must_use]
    pub fn classify(&self, question: &str, options: &[&str]) -> ClassifyOutcome {
        let body = build_request(question, options);
        match self.system_one(&body) {
            Ok(resp) => map_answer(&resp, options).unwrap_or_else(|e| outcome_unavailable(&e)),
            Err(e) => outcome_unavailable(&e.to_string()),
        }
    }
}

/// 构造 System One 请求（choice + companion Noul 两问并行；官方 quickstart 契约：
/// choice `criteria` = 选项 map，noul 带 instructions 说明判定边界；请求体仅含
/// state + questions 两键——出域最小化，AC-8）。
fn build_request(question: &str, options: &[&str]) -> Value {
    let mut criteria = serde_json::Map::new();
    for o in options {
        criteria.insert((*o).to_string(), json!(format!("The decision is: {o}")));
    }
    json!({
        "model": "jev-latest",
        "state": question,
        "questions": {
            "decision": {
                "type": "choice",
                "instructions": "Which option applies to the state? Choose exactly one.",
                "criteria": criteria,
            },
            "any_option_fits": {
                "type": "noul",
                "instructions": "Exactly one of the decision options applies to the state.",
            },
        },
    })
}

/// System One 应答 → 三态（映射核——spike 判例逐分支对齐；解析失败 ⇒ Err，由
/// 上游收敛 `Unavailable`）。
fn map_answer(resp: &Value, options: &[&str]) -> Result<ClassifyOutcome, String> {
    let answers = resp
        .get("answers")
        .and_then(Value::as_object)
        .ok_or(Key::JevErrNoAnswers.get(Lang::Zh))?;
    let choice = answers
        .get("decision")
        .and_then(|a| a.get("choice"))
        .and_then(Value::as_str)
        .ok_or(Key::JevErrNoChoice.get(Lang::Zh))?;
    let noul = answers
        .get("any_option_fits")
        .and_then(|a| a.get("noul"))
        .and_then(Value::as_f64)
        .ok_or(Key::JevErrNoNoul.get(Lang::Zh))?;
    let (tokens_in, tokens_out) = resp.get("usage").map_or((0, 0), |u| {
        (
            u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
            u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        )
    });
    // 采信条件（S2 F1）：noul >= 0.7 且 choice 属于 options；任一不满足 ⇒ Unclear
    //（choice 永远有值——可能硬选错；不采信时 label 留诊断线索）。
    if noul >= NOUL_YES && options.contains(&choice) {
        Ok(ClassifyOutcome {
            status: ClassifyStatus::Classified,
            label: choice.to_string(),
            error: String::new(),
            tokens_in,
            tokens_out,
        })
    } else {
        Ok(ClassifyOutcome {
            status: ClassifyStatus::Unclear,
            label: format!("noul={noul:.2} choice={choice}"),
            error: String::new(),
            tokens_in,
            tokens_out,
        })
    }
}

/// `Unavailable` 收敛（error 限长 200——诊断面，不是回显面）。
fn outcome_unavailable(error: &str) -> ClassifyOutcome {
    ClassifyOutcome {
        status: ClassifyStatus::Unavailable,
        label: String::new(),
        error: error.chars().take(200).collect(),
        tokens_in: 0,
        tokens_out: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;

    /// 本地 TCP stub（一请求一连接，回 canned JSON；判例 `client.rs::Mock` 简化——
    /// 状态行固定 200，body 原样回放，捕获全部请求字节）。
    struct Stub {
        port: u16,
        handle: Option<thread::JoinHandle<Vec<u8>>>,
    }

    impl Stub {
        fn start(replies: Vec<String>) -> Stub {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let port = listener.local_addr().expect("addr").port();
            let handle = thread::spawn(move || {
                let mut captured = Vec::new();
                for reply in replies {
                    let (mut sock, _) = match listener.accept() {
                        Ok(s) => s,
                        Err(_) => return captured,
                    };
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
                    captured.extend_from_slice(&buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        reply.len(),
                        reply
                    );
                    let _ = sock.write_all(resp.as_bytes());
                    let _ = sock.flush();
                }
                captured
            });
            Stub {
                port,
                handle: Some(handle),
            }
        }

        fn requests(mut self) -> Vec<u8> {
            self.handle.take().expect("handle").join().expect("join")
        }
    }

    fn ok_body(choice: &str, conf: f64, noul: f64, tin: u64, tout: u64) -> String {
        json!({
            "answers": {
                "decision": { "type": "choice", "choice": choice, "confidence": conf },
                "any_option_fits": { "type": "noul", "noul": noul }
            },
            "usage": { "input_tokens": tin, "output_tokens": tout }
        })
        .to_string()
    }

    const OPTIONS: [&str; 2] = ["trivial", "work"];

    fn jev(port: u16) -> JevTransport {
        JevTransport::with_endpoint(
            format!("http://127.0.0.1:{port}/v1/systemone"),
            "stub-key".into(),
            2000,
        )
    }

    /// spike M0 直测映射核（无 HTTP）：命中 ⇒ Classified + token 透传。
    #[test]
    fn t197_map_noul_high_classified_tokens() {
        let resp = json!({
            "answers": {
                "decision": { "type": "choice", "choice": "trivial", "confidence": 0.97 },
                "any_option_fits": { "type": "noul", "noul": 0.98 }
            },
            "usage": { "input_tokens": 428, "output_tokens": 73 }
        });
        let o = map_answer(&resp, &OPTIONS).expect("map");
        assert!(matches!(o.status, ClassifyStatus::Classified));
        assert_eq!(o.label, "trivial");
        assert_eq!((o.tokens_in, o.tokens_out), (428, 73));
    }

    /// spike M0b 判例：choice 0.96 硬选也必须被 noul 否定 ⇒ Unclear（陷阱本体）。
    #[test]
    fn t197_map_noul_low_unclear_despite_high_conf() {
        let resp = json!({
            "answers": {
                "decision": { "type": "choice", "choice": "trivial", "confidence": 0.96 },
                "any_option_fits": { "type": "noul", "noul": 0.02 }
            },
            "usage": { "input_tokens": 549, "output_tokens": 63 }
        });
        let o = map_answer(&resp, &OPTIONS).expect("map");
        assert!(matches!(o.status, ClassifyStatus::Unclear));
        assert!(o.label.contains("noul=0.02"), "label={}", o.label);
    }

    /// spike M0c：中间带 0.4 ⇒ Unclear（不确定 ≠ Unavailable）。
    #[test]
    fn t197_map_noul_mid_band_unclear() {
        let resp = json!({
            "answers": {
                "decision": { "type": "choice", "choice": "work", "confidence": 0.5 },
                "any_option_fits": { "type": "noul", "noul": 0.4 }
            },
            "usage": { "input_tokens": 100, "output_tokens": 10 }
        });
        let o = map_answer(&resp, &OPTIONS).expect("map");
        assert!(matches!(o.status, ClassifyStatus::Unclear));
    }

    /// choice 不在 options 内（模型自由发挥）⇒ Unclear 而非 Classified。
    #[test]
    fn t197_map_choice_outside_options_unclear() {
        let resp = json!({
            "answers": {
                "decision": { "type": "choice", "choice": "bogus", "confidence": 0.99 },
                "any_option_fits": { "type": "noul", "noul": 0.99 }
            }
        });
        let o = map_answer(&resp, &OPTIONS).expect("map");
        assert!(matches!(o.status, ClassifyStatus::Unclear), "{o:?}");
    }

    /// 缺 answers/decision ⇒ 映射 Err ⇒ classify 收敛 Unavailable。
    #[test]
    fn t197_map_missing_fields_err() {
        assert!(map_answer(&json!({"answers": {}}), &OPTIONS).is_err());
        assert!(map_answer(&json!({}), &OPTIONS).is_err());
    }

    /// spike M2c 升格：连接拒绝 ⇒ Unavailable + error 留因。
    #[test]
    fn t197_unavailable_connection_refused() {
        let t = JevTransport::with_endpoint("http://127.0.0.1:1/v1/systemone", "k".into(), 500);
        let out = t.classify("q?", &OPTIONS);
        assert!(matches!(out.status, ClassifyStatus::Unavailable), "{out:?}");
        assert!(!out.error.is_empty());
    }

    /// stub 回 200 但应答缺 decision ⇒ Unavailable（解析错误收敛路径）。
    #[test]
    fn t197_http_200_bad_payload_unavailable() {
        let stub = Stub::start(vec![json!({"error": {"message": "boom"}}).to_string()]);
        let t = jev(stub.port);
        let out = t.classify("q?", &OPTIONS);
        assert!(matches!(out.status, ClassifyStatus::Unavailable), "{out:?}");
        assert!(
            out.error.contains("decision") || out.error.contains("answers"),
            "error={}",
            out.error
        );
        let _ = stub.requests();
    }

    /// TC-AC8-1：请求体仅含调用方载荷（state + questions；无 messages/history 等
    /// 系统上下文），且 key 走 header（不进 argv）。
    #[test]
    fn t197_request_body_minimal_payload_ac8() {
        let stub = Stub::start(vec![ok_body("trivial", 0.9, 0.9, 10, 2)]);
        let t = jev(stub.port);
        let out = t.classify("bash rm -rf /tmp/x read-only?", &OPTIONS);
        assert!(matches!(out.status, ClassifyStatus::Classified), "{out:?}");
        let req_bytes = stub.requests();
        let text = String::from_utf8_lossy(&req_bytes);
        assert!(
            text.starts_with("POST /v1/systemone"),
            "wire: {}",
            &text[..text.len().min(80)]
        );
        // ureq 归一化 header 名为小写，断言大小写不敏感（不依赖 wire 大小写）。
        assert!(
            text.to_ascii_lowercase()
                .contains("authorization: bearer stub-key"),
            "wire dump (first 600): {}",
            &text[..text.len().min(600)]
        );
        let body_start = text.find("\r\n\r\n").expect("header end") + 4;
        let body: Value =
            serde_json::from_str(text[body_start..].trim_end_matches('\0')).expect("stub body json");
        assert_eq!(body["state"], json!("bash rm -rf /tmp/x read-only?"));
        assert_eq!(body["questions"]["decision"]["type"], "choice");
        assert_eq!(body["questions"]["any_option_fits"]["type"], "noul");
        assert_eq!(body["model"], json!("jev-latest"));
        // 出域最小化：请求体只有 model/state/questions 三键（AC-8）。
        let keys: Vec<&String> = body.as_object().expect("obj").keys().collect();
        assert_eq!(keys.len(), 3, "keys={keys:?}");
    }

    /// usage 缺失 ⇒ token 计数 0（不猜）。
    #[test]
    fn t197_tokens_missing_zero() {
        let stub = Stub::start(vec![json!({
            "answers": {
                "decision": {"type": "choice", "choice": "work", "confidence": 0.8},
                "any_option_fits": {"type": "noul", "noul": 0.9}
            }
        })
        .to_string()]);
        let t = jev(stub.port);
        let out = t.classify("q?", &OPTIONS);
        assert!(matches!(out.status, ClassifyStatus::Classified), "{out:?}");
        assert_eq!((out.tokens_in, out.tokens_out), (0, 0));
        let _ = stub.requests();
    }

    /// 阈值常量与 spike 判例一致（0.7 / endpoint 路径）。
    #[test]
    fn t197_constants_match_spike() {
        assert!((NOUL_YES - 0.7_f64).abs() < 1e-9);
        assert_eq!(SYSTEM_ONE_PATH, "/v1/systemone");
    }
}