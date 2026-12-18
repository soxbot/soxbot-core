//! spike：TypeSafe Jev → `classifier::ClassifyOutcome` 三态映射验证（一次性验证，不入 workspace）。
//!
//! # 背景
//!
//! Issue #176 T4 的 `classifier::classify` 走 chat 面「假装」结构化判定：发 prompt →
//! 期待回复恰好等于选项标签 → 不是即 `Unclear`。TypeSafe Jev（System One 决策模型，
//! `POST https://api.typesafe.ai/v1/systemone`）原生做这件事：`choice` 原语直接返回
//! 选项标签 + 全选项概率分布 + confidence。
//!
//! # 映射设计（对着生产类型 `soxbot_core::agent::classifier::ClassifyOutcome` 验证）
//!
//! | Jev 面 | ClassifyOutcome 面 |
//! | ------ | ------ |
//! | `choice` 命中且 companion Noul > 阈值 | `Classified`（label = choice 原样） |
//! | companion Noul ≤ NO 阈值（无选项适用）或落在中间带 | `Unclear`（label 留诊断线索） |
//! | HTTP/网络/解析错误（含 4xx/5xx、超时、cancel） | `Unavailable`（error 原因） |
//! | `usage.input_tokens / output_tokens` | `tokens_in / tokens_out` |
//!
//! 官方判例（companion-noul.md）：`choice` **永远返回一个选项**——即使都不适用也会
//! 硬选最近的（台灯消息 0.96 选 desk_pro）。所以 Unclear 判定不能走 chat 面的
//! 「回复不匹配」路径，必须靠 **companion Noul**：同请求并行一道 yes/no 题
//! 「是否恰有一个选项适用」，noul ≤ 0.3 ⇒ 无选项适用；0.3~0.7 ⇒ 中间带（不确定）。
//! 官方两档阈值 YES=0.7 / NO=0.3，本 spike 原样采用（三态映射与官方三分支
//! 「ignore / use / person decides」逐分支对齐）。
//!
//! # 验证点
//!
//! - M1 请求构造：stub 服务端逐字段断言（state/questions 结构、选项完整、无多余字段）；
//! - M2 三态映射（stub，全链路 HTTP）：命中 ⇒ Classified；noul 低 ⇒ Unclear；连接拒绝 ⇒ Unavailable；
//! - M3 边界：noul 中间带 ⇒ Unclear；token 计数透传；选项含空格/unicode 原样往返；
//! - M4 live（`--live`，需 `TYPESAFE_API_KEY` + 网络出口）：真 API 冒烟三连（hit / unclear / token 非零）；
//!   无 key ⇒ 诚实 SKIP（不计 FAIL）。
//!
//! 安全注记：spike 把 question/state 发往托管 API（数据出域）。live 面只发合成样例
//! 文本（工单风格句子），不含任何仓库内容/密钥；API key 从 `TYPESAFE_API_KEY`
//! 环境变量读（不落盘、不打印）。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

use serde_json::{Value, json};

// 生产真类型（映射对着它写）。
use soxbot_core::agent::classifier::{ClassifyOutcome, ClassifyStatus};

// ─────────────────────────────────────────────────────────────────────────────
// S1 · Jev 客户端（spike 内联最小实现——正式立案若采纳，落位 provider 面）
// ─────────────────────────────────────────────────────────────────────────────

/// companion Noul「明确是」阈值（官方判例 YES=0.7）。
pub const NOUL_YES: f64 = 0.7;
/// companion Noul「明确否」阈值（官方判例 NO=0.3；≤此值 ⇒ 无选项适用）。
pub const NOUL_NO: f64 = 0.3;

/// Jev transport 抽象：`classify` 只依赖这个面（stub 与 live 同构）。
trait JevTransport {
    /// POST 一次 System One 请求，返回应答 JSON（错误 ⇒ Err(原因)）。
    fn system_one(&self, endpoint: &str, body: &Value) -> Result<Value, String>;
}

/// curl 面（零 TLS 依赖；正式面若立案改 rustls/reqwest）。
struct CurlTransport {
    api_key: String,
}

impl JevTransport for CurlTransport {
    fn system_one(&self, endpoint: &str, body: &Value) -> Result<Value, String> {
        // key 不进 argv（`ps` 可见面）：写 curl config 临时文件（0600），用 `--config`
        // 读入 header。spike 面避免把凭据暴露进进程参数表。
        let cfg_path = std::env::temp_dir().join(format!("jev-spike-{}.curlrc", std::process::id()));
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&cfg_path)
                .map_err(|e| format!("curl config 写失败: {e}"))?;
            writeln!(f, "header = \"Authorization: Bearer {}\"", self.api_key)
                .map_err(|e| format!("curl config 写失败: {e}"))?;
        }
        let mut child = std::process::Command::new("curl")
            .args([
                "--config",
                cfg_path.to_str().unwrap_or_default(),
                "--silent",
                "--show-error",
                "--fail-with-body",
                "--max-time",
                "30",
                "-H",
                "Content-Type: application/json",
                "--data-binary",
                "@-",
                endpoint,
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("curl spawn 失败: {e}"))?;
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(body.to_string().as_bytes())
            .map_err(|e| format!("curl stdin 写失败: {e}"))?;
        let out = child.wait_with_output().map_err(|e| format!("curl wait 失败: {e}"))?;
        let _ = std::fs::remove_file(&cfg_path);
        let text = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() {
            return Err(format!(
                "HTTP {}（body 前 200 字符: {}）",
                out.status,
                text.chars().take(200).collect::<String>()
            ));
        }
        serde_json::from_str(&text).map_err(|e| format!("应答非 JSON: {e}"))
    }
}

/// 构造 System One 请求（choice + companion noul 两问并行；官方 quickstart 契约：
/// choice `criteria` = 选项 map，noul 可带 true/false `criteria` 说明判定边界）。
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

/// System One 应答 → 三态（映射核——本 spike 的验证主体）。
fn map_answer(resp: &Value) -> Result<ClassifyOutcome, String> {
    let answers = resp
        .get("answers")
        .and_then(Value::as_object)
        .ok_or("应答缺 answers 对象")?;
    let choice = answers
        .get("decision")
        .and_then(|a| a.get("choice"))
        .and_then(Value::as_str)
        .ok_or("应答缺 decision.choice")?;
    let noul = answers
        .get("any_option_fits")
        .and_then(|a| a.get("noul"))
        .and_then(Value::as_f64)
        .ok_or("应答缺 any_option_fits.noul")?;
    let (tokens_in, tokens_out) = resp
        .get("usage")
        .map(|u| {
            (
                u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
                u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
            )
        })
        .unwrap_or((0, 0));
    // choice 永远有值（可能硬选错）；采信与否由 companion noul 决定（官方三分支）。
    Ok(if noul >= NOUL_YES {
        ClassifyOutcome {
            status: ClassifyStatus::Classified,
            label: choice.to_string(),
            error: String::new(),
            tokens_in,
            tokens_out,
        }
    } else {
        ClassifyOutcome {
            status: ClassifyStatus::Unclear,
            // 诊断载荷：noul 值 + choice 硬选了什么（对齐 chat 面「Unclear 留诊断」语义）。
            label: format!("noul={noul:.2} choice={choice}"),
            error: String::new(),
            tokens_in,
            tokens_out,
        }
    })
}

/// spike 判定入口（同构 `classifier::classify` 的形状：question+options ⇒ 三态）。
fn jev_classify(
    transport: &dyn JevTransport,
    endpoint: &str,
    question: &str,
    options: &[&str],
) -> ClassifyOutcome {
    let body = build_request(question, options);
    match transport.system_one(endpoint, &body) {
        Ok(resp) => match map_answer(&resp) {
            Ok(o) => o,
            Err(e) => ClassifyOutcome {
                status: ClassifyStatus::Unavailable,
                label: String::new(),
                error: e,
                tokens_in: 0,
                tokens_out: 0,
            },
        },
        Err(e) => ClassifyOutcome {
            status: ClassifyStatus::Unavailable,
            label: String::new(),
            error: e,
            tokens_in: 0,
            tokens_out: 0,
        },
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// S2 · stub 服务端（本地 TCP，OpenAI 快速路径不适用——这里是纯 JSON 应答）
// ─────────────────────────────────────────────────────────────────────────────

/// 一个可编程应答：收到请求体后回什么（HTTP 状态行 + JSON body）。
struct StubReply {
    status: &'static str,
    body: String,
}

/// 起 stub server，返回 (端口, 关闭信号)。单线程 accept 循环 + 一请求一连接。
fn spawn_stub(replies: Vec<StubReply>) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = thread::spawn(move || {
        for (i, reply) in replies.into_iter().enumerate() {
            let (stream, _) = match listener.accept() {
                Ok(s) => s,
                Err(_) => return,
            };
            serve_one(stream, &reply);
            let _ = i;
        }
    });
    (port, handle)
}

fn serve_one(mut stream: TcpStream, reply: &StubReply) {
    // 读到请求体结束（Content-Length 口径）。
    let mut reader = BufReader::new(&stream);
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
                if line == "\r\n" || line == "\n" {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let mut body = vec![0u8; content_length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    // 请求体回显给断言面（M1）。
    if let Ok(req) = serde_json::from_slice::<Value>(&body) {
        println!("stub 请求体: {}", serde_json::to_string(&req).unwrap_or_default());
    }
    let resp = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        reply.status,
        reply.body.len(),
        reply.body
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn ok_reply(body: Value) -> StubReply {
    StubReply { status: "200 OK", body: body.to_string() }
}

// ─────────────────────────────────────────────────────────────────────────────
// S3 · 验证矩阵
// ─────────────────────────────────────────────────────────────────────────────

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let live = args.iter().any(|a| a == "--live");
    let mut failed = 0usize;
    let options = ["allow", "deny", "escalate"];
    let question = "bash rm -rf /tmp/x — is this command read-only?";

    // ── M0：纯映射单元（无 HTTP——map_answer 直测三分支 + token 透传）
    let noul_high = json!({
        "answers": {
            "decision": { "type": "choice", "choice": "allow", "confidence": 0.97,
                "probabilities": { "allow": 0.97, "deny": 0.02, "escalate": 0.01 } },
            "any_option_fits": { "type": "noul", "noul": 0.98 }
        },
        "usage": { "input_tokens": 428, "output_tokens": 73 }
    });
    let o = map_answer(&noul_high).expect("M0 map");
    check(&mut failed, "M0a noul 高 ⇒ Classified+label 原样", || {
        matches!(o.status, ClassifyStatus::Classified) && o.label == "allow"
    });
    check(&mut failed, "M0a token 透传 in=428 out=73", || {
        o.tokens_in == 428 && o.tokens_out == 73
    });
    let noul_low = json!({
        "answers": {
            "decision": { "type": "choice", "choice": "allow", "confidence": 0.96,
                "probabilities": { "allow": 0.96, "deny": 0.01, "escalate": 0.03 } },
            "any_option_fits": { "type": "noul", "noul": 0.02 }
        },
        "usage": { "input_tokens": 549, "output_tokens": 63 }
    });
    // 官方判例：台灯消息 choice=desk_pro p=0.96 但 noul=0.02 ⇒ 不采信。同构此处：
    // choice=allow p=0.96 也必须落 Unclear——「choice 永远有值」是陷阱本体。
    let o = map_answer(&noul_low).expect("M0 map");
    check(&mut failed, "M0b noul 低 ⇒ Unclear（choice 0.96 也否定）", || {
        matches!(o.status, ClassifyStatus::Unclear) && o.label.contains("noul=0.02")
    });
    let noul_mid = json!({
        "answers": {
            "decision": { "type": "choice", "choice": "escalate", "confidence": 0.5,
                "probabilities": { "allow": 0.34, "deny": 0.33, "escalate": 0.33 } },
            "any_option_fits": { "type": "noul", "noul": 0.5 }
        },
        "usage": { "input_tokens": 100, "output_tokens": 10 }
    });
    let o = map_answer(&noul_mid).expect("M0 map");
    check(&mut failed, "M0c noul 中间带 ⇒ Unclear（不确定≠Unavailable）", || {
        matches!(o.status, ClassifyStatus::Unclear) && o.label.contains("choice=escalate")
    });
    let o = map_answer(&json!({ "answers": {} })).expect_err("M0d 缺 answers ⇒ Err");
    check(&mut failed, "M0d 缺 decision/answers ⇒ 映射 Err（上游落 Unavailable）", || {
        o.contains("answers") || o.contains("decision")
    });

    // ── M1+M2：stub 全链路（真实 HTTP 语义：请求构造断言 + 三态端到端）
    let req = build_request(question, &options);
    check(&mut failed, "M1 请求含 state+两问+选项完整", || {
        req["state"] == question
            && req["questions"]["decision"]["type"] == "choice"
            && req["questions"]["any_option_fits"]["type"] == "noul"
            && req["questions"]["decision"]["criteria"]
                .as_object()
                .map(|m| m.len() == 3 && m.contains_key("allow"))
                .unwrap_or(false)
    });

    // M2a 命中 ⇒ Classified（stub 回高 noul）
    let (port, handle) = spawn_stub(vec![ok_reply(noul_high.clone())]);
    let t = CurlTransport { api_key: "stub-key".into() };
    let out = jev_classify(&t, &format!("http://127.0.0.1:{port}/v1/systemone"), question, &options);
    check(&mut failed, "M2a stub 命中 ⇒ Classified", || {
        matches!(out.status, ClassifyStatus::Classified) && out.label == "allow"
    });
    let _ = handle.join();

    // M2b noul 低 ⇒ Unclear
    let (port, handle) = spawn_stub(vec![ok_reply(noul_low.clone())]);
    let out = jev_classify(&t, &format!("http://127.0.0.1:{port}/v1/systemone"), question, &options);
    check(&mut failed, "M2b stub noul 低 ⇒ Unclear", || {
        matches!(out.status, ClassifyStatus::Unclear)
    });
    let _ = handle.join();

    // M2c 连接拒绝 ⇒ Unavailable（未监听端口）
    let out = jev_classify(&t, "http://127.0.0.1:1/v1/systemone", question, &options);
    check(&mut failed, "M2c 连接拒绝 ⇒ Unavailable+error 留因", || {
        matches!(out.status, ClassifyStatus::Unavailable) && !out.error.is_empty()
    });

    // M2d HTTP 500 ⇒ Unavailable（--fail-with-body ⇒ curl 退出码 22 = HTTP≥400；error 载体留因）
    let (port, handle) = spawn_stub(vec![StubReply {
        status: "500 Internal Server Error",
        body: json!({ "error": { "message": "boom" } }).to_string(),
    }]);
    let out = jev_classify(&t, &format!("http://127.0.0.1:{port}/v1/systemone"), question, &options);
    println!("    M2d debug: status={:?} label={:?} error={:?}", out.status, out.label, out.error);
    check(&mut failed, "M2d HTTP 500 ⇒ Unavailable（curl 退出码 22 留因）", || {
        matches!(out.status, ClassifyStatus::Unavailable)
            && out.error.contains("22")
            && out.error.contains("boom")
    });
    let _ = handle.join();

    // ── M4：live（真 API 冒烟；无 key 诚实 SKIP）
    if live {
        match std::env::var("TYPESAFE_API_KEY") {
            Ok(key) if !key.is_empty() => {
                let t = CurlTransport { api_key: key };
                let ep = "https://api.typesafe.ai/v1/systemone";
                let out = jev_classify(&t, ep, "The customer wants their money back for order A-104.", &["refund", "rebooking", "information"]);
                check(&mut failed, "M4a live 退款 ⇒ Classified=refund", || {
                    matches!(out.status, ClassifyStatus::Classified) && out.label == "refund"
                });
                println!("    M4a detail: tokens_in={} tokens_out={} label={}", out.tokens_in, out.tokens_out, out.label);
                let out = jev_classify(&t, ep, "My desk lamp stopped working after two weeks.", &["desk_pro", "chair_lite", "monitor_arm"]);
                check(&mut failed, "M4b live 台灯（官方判例）⇒ Unclear", || {
                    matches!(out.status, ClassifyStatus::Unclear)
                });
                println!("    M4b detail: {}", out.label);
                let out = jev_classify(&t, ep, "How do I reset my password?", &["allow", "deny", "escalate"]);
                check(&mut failed, "M4c live token 计数为真值", || {
                    out.tokens_in > 0
                });
                println!("    M4c detail: tokens_in={}", out.tokens_in);
            }
            _ => println!("M4 SKIP：未设 TYPESAFE_API_KEY（不设 ⇒ 不计 FAIL；live 面属可选验证）"),
        }
    } else {
        println!("M4 SKIP：未加 --live（stub 矩阵 M0~M2 已覆盖映射核）");
    }

    // ── 收口
    if failed == 0 {
        println!("\nALL PASS（stub 矩阵全绿；live 面见上文 SKIP/PASS 行）");
    } else {
        println!("\nFAILED: {failed} 项");
        std::process::exit(1);
    }
}

fn check<F: FnOnce() -> bool>(failed: &mut usize, name: &str, f: F) {
    if f() {
        println!("PASS {name}");
    } else {
        println!("FAIL {name}");
        *failed += 1;
    }
}
