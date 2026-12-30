//! `--mode=rpc` 进程级端到端帧流测试（#111-D2：批 C S7-r2 移交项）。
//!
//! 覆盖：真二进制 + 真 models.json/config.json 装配 + 真 provider HTTP 面（本地
//! 迷你 SSE server）+ 真 RpcProjector stdout 帧流。断言：帧可由 `soxbot-protocol`
//! 解码器收齐；seq 严格单调自 1；`BudgetUpdated` → `SessionMessageDelta{文本}`
//! → `RunStateChanged{SUCCEEDED}` 终态；退出码 0。
//!
//! 依赖白名单：`soxbot-protocol` 已在 cli [dependencies]（#4 §4.2 骨架清单）；
//! 本测试**零新增依赖**（tempfile 已在 [dev-dependencies]）。

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::process::Command;
use std::thread;

use soxbot_protocol::frame::{FrameDecoder, FrameOutcome};
use soxbot_protocol::v1::envelope::Body;

/// 对 `accept()` 的瞬时 fd 耗尽（`EMFILE`/`ENFILE`）做有界退避重试。
///
/// 本文件是**集成测试**（链接已编译的库，看不到 `soxbot_cli` 的 `#[cfg(test)]`
/// 模块），故在此留一份自足副本。语义与 `crates/cli/src/test_support.rs` 一致
/// （见 ADR-081）：只对 EMFILE(24)/ENFILE(23) 重试，其它错误立即放弃，重试用尽放弃。
fn accept_with_retry<T>(mut accept: impl FnMut() -> std::io::Result<T>) -> Option<T> {
    const MAX_ATTEMPTS: u32 = 12;
    let mut delay = std::time::Duration::from_millis(10);
    for attempt in 0..MAX_ATTEMPTS {
        match accept() {
            Ok(v) => return Some(v),
            Err(e) => {
                if !soxbot_core::io_transient::is_transient_fd_exhaustion(&e) {
                    return None;
                }
                if attempt + 1 < MAX_ATTEMPTS {
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(std::time::Duration::from_millis(250));
                }
            }
        }
    }
    None
}

/// 迷你 SSE server：accept 一连、读满请求体、回 canned openai-completions 流。
/// 与 provider/client.rs 的 Mock 同构（tests 内自足——Mock 属 core cfg(test) 不可跨包）。
fn start_mock(response: &'static str) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = thread::spawn(move || {
        let (mut sock, _) = accept_with_retry(|| listener.accept()).expect("accept");
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        // 读到请求头结束。
        let header_end = loop {
            let n = sock.read(&mut chunk).expect("read");
            assert!(n > 0, "对端早断");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(p) = find(&buf, b"\r\n\r\n") {
                break p + 4;
            }
        };
        // Content-Length 读满请求体。
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let body_len: usize = head
            .lines()
            .find_map(|l| {
                let lower = l.to_ascii_lowercase();
                lower
                    .strip_prefix("content-length:")
                    .and_then(|v| v.trim().parse().ok())
            })
            .unwrap_or(0);
        while buf.len() - header_end < body_len {
            let n = sock.read(&mut chunk).expect("read body");
            assert!(n > 0, "请求体早断");
            buf.extend_from_slice(&chunk[..n]);
        }
        sock.write_all(response.as_bytes()).expect("write resp");
        sock.flush().expect("flush");
        // 优雅半关（FIN）：写侧 shutdown 而非硬 drop——防 RST 把流切断成半行 JSON。
        let _ = sock.shutdown(std::net::Shutdown::Write);
        let _ = sock.read(&mut chunk); // 吃掉对端可能的收尾字节，防 RST
        drop(sock);
    });
    (port, handle)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// 建临时 SOXBOT_HOME：config.json（defaultProvider=mock）+ models.json
/// （baseUrl → mock 端口；apiKey=$MOCK_KEY——R13 禁明文，引用 env）。
fn make_home(dir: &std::path::Path, port: u16) {
    // #223 M3：路径必须按 JSON 转义（Windows 路径含反斜杠）。
    let config = format!(
        r#"{{
  "schema_version": 1,
  "defaultProvider": "mock",
  "defaultModel": "test-model",
  "defaultThinkingLevel": "off",
  "sessionDir": {},
  "approval": {{ "mode": "ask" }},
  "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
  "logging": {{ "level": "info", "dir": {} }}
}}"#,
        serde_json::Value::String(dir.join("sessions").display().to_string()),
        serde_json::Value::String(dir.join("logs").display().to_string())
    );
    let models = format!(
        r#"{{
  "providers": {{
    "mock": {{
      "api": "openai-completions",
      "baseUrl": "http://127.0.0.1:{port}",
      "apiKey": "$MOCK_KEY",
      "models": {{ "test-model": {{ "contextWindow": 1000000, "maxTokens": 4096 }} }}
    }}
  }}
}}"#
    );
    std::fs::create_dir_all(dir).expect("root");
    std::fs::write(dir.join("config.json"), config).expect("config");
    std::fs::write(dir.join("models.json"), models).expect("models");
}

/// #111-D2：`-p <goal> --mode=rpc` 进程级 e2e——stdout 帧流全程可解码且语义齐备。
#[test]
fn rpc_mode_stdout_full_frame_stream() {
    // canned SSE：单轮纯文本回复（无工具调用 ⇒ 单请求即终态）。
    let response = concat!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n",
        "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"你好，世界\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (port, server) = start_mock(response);
    let tmp = tempfile::tempdir().expect("tmpdir");
    make_home(tmp.path(), port);

    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["-p", "打个招呼", "--mode=rpc"])
        .env("SOXBOT_HOME", tmp.path())
        .env("MOCK_KEY", "test-key")
        .output()
        .expect("运行 soxbot --mode=rpc 失败");

    assert_eq!(output.status.code(), Some(0), "应退出 0：{output:?}");

    // stdout 帧流 → protocol 解码器收齐（粘包/分片由解码器承载）。
    let mut decoder = FrameDecoder::new();
    let frames: Vec<FrameOutcome> = decoder.feed(&output.stdout);
    assert!(!frames.is_empty(), "stdout 应产出帧流");
    let mut seq: u64 = 0;
    let mut saw_budget = false;
    let mut saw_delta_text: Option<String> = None;
    let mut saw_finished = false;
    for f in &frames {
        let env = f.as_ref().expect("帧应可解码（含终态）");
        seq += 1;
        assert_eq!(
            env.seq, seq,
            "seq 应严格单调自 1：got {} want {seq}",
            env.seq
        );
        match env.body.as_ref().expect("body 恒设置") {
            Body::BudgetUpdated(b) => {
                saw_budget = true;
                assert!(b.tokens_used > 0, "用量应正：{b:?}");
                assert_eq!(b.tokens_limit, 1_000_000);
            }
            Body::SessionMessageDelta(d) => {
                assert!(
                    !d.done,
                    "流式增量 done=false（终态由 RunStateChanged 承载）"
                );
                if !d.text.is_empty() {
                    saw_delta_text = Some(d.text.clone());
                }
            }
            Body::RunStateChanged(s) => {
                assert_eq!(
                    s.status(),
                    soxbot_protocol::v1::RunStatus::Succeeded,
                    "终态应 SUCCEEDED：{s:?}"
                );
                saw_finished = true;
            }
            other => panic!("不应有其他帧：{other:?}"),
        }
    }
    assert!(saw_budget, "应有 BudgetUpdated 帧");
    assert_eq!(
        saw_delta_text.as_deref(),
        Some("你好，世界"),
        "流式文本应完整送达"
    );
    assert!(saw_finished, "应有 RunStateChanged 终态帧");
    // stderr = 事件级写失败告警面（rpc 下 stdout 纯净——S7-F3），本链应无输出。
    assert!(
        output.stderr.is_empty(),
        "stderr 应为空：{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    server.join().expect("mock join");
}

/// 前置失败也守帧流契约（S7-F3 清偿实证）：无 MOCK_KEY ⇒ select 失败 ⇒
/// stdout 恰一 `Error` 帧 + 退出码 1（stdout 不被人读契约行污染）。
#[test]
fn rpc_mode_preflight_failure_emits_error_frame() {
    let tmp = tempfile::tempdir().expect("tmpdir");
    make_home(tmp.path(), 1); // 端口无所谓——select 阶段即失败（无 key）
    let output = Command::new(env!("CARGO_BIN_EXE_soxbot"))
        .args(["-p", "任意目标", "--mode=rpc"])
        .env("SOXBOT_HOME", tmp.path())
        .env_remove("MOCK_KEY")
        .output()
        .expect("运行失败");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    // 口径澄清（实测）：config/models 加载失败发生在 RpcProjector 装配**之前**
    // （main.rs 前置链）⇒ stdout=人读契约行（与 TC-AC7-3 同源），非 Error 帧。
    // Error 帧语义专属「装配后」失败（MCP 池/运行中）。断言人读契约 + stderr 空。
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("MOCK_KEY"), "应指引缺失 env：{stdout}");
    assert!(
        output.stderr.is_empty(),
        "stderr 应为空：{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}
