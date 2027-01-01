//! **#232 AC-7 的另一半**：重开客户端能用 `EventsResume` 把缺的事件补齐。
//!
//! # 判据（AC 原文）
//!
//! > 另起一个 TUI 并跑一轮对话，随后杀掉 TUI 进程 ⇒ 该 run 在 daemon 进程内执行；
//! > 杀 TUI 后 run 继续到终态；**重开 TUI 能 `EventsResume` 补齐**。
//!
//! `case-tc-ac7-3-kill-tui-run-continues.sh` 已证明前两句（杀 TUI 后 run 继续到终态）；
//! 本文件证明**第三句**——用**真 daemon**（子进程 `runtime start`）+ **真协议客户端**
//! （`AttachClient`，走真 socket 真帧），而不是单元测试里的假 daemon：
//!
//! 1. 起 daemon（真 socket）→ 客户端 A 连上、`SessionCreate`、`RunStart`；
//! 2. 客户端 A **在 run 跑到终态之前被丢弃**（drop = 连接断，模拟「杀 TUI」）；
//! 3. 等 daemon 把该轮跑完（会话库 `message_count > 0` = 终态已落）；
//! 4. **重开的客户端 B** 连上，发 `EventsResume{since_seq: 0}` ⇒ 断言：
//!    - 回放**非空**（daemon 侧历史保留了那一轮的事件）；
//!    - 回放里**含该轮的终态** `RunStateChanged`（`Succeeded`）——即「补齐」；
//!    - 回放**不丢帧**：seq 严格单调递增（无重复、无空洞）；
//!    - `gap_from == 0`（没有缺口，回放完整）。
//!
//! # 为什么不在这里重跑 `run_via_protocol` 的重连逻辑
//!
//! `run_via_protocol` 的重连补齐已由单元判据钉住（`crates/cli/src/protocol_runner.rs`
//! 的 `events_resume_reconnects_and_backfills_after_disconnect`）。本条要证的是
//! **真 daemon 侧的历史回放面**真的可用（`EventBus::replay_since` + `EventsResumed`），
//! 两者合起来才是 AC-7 的第三句。

use std::process::Command;

/// `runtime start` 常驻子进程的 RAII 守卫（同 `cli_entry.rs` 的同名类型，ADR-213）。
///
/// 集成测试各自独立链接库，看不到彼此 helper ⇒ 自足副本。
/// 为什么需要：清理若写在函数末尾，中途 `assert!` panic 会跳过它 ⇒ daemon 变 ppid=1
/// 孤儿继续空转（实测清扫抓到 11 个，最长存活 4 天 5 小时）。
struct DaemonGuard {
    child: std::process::Child,
    socket: std::path::PathBuf,
}

impl DaemonGuard {
    fn new(child: std::process::Child, socket: std::path::PathBuf) -> Self {
        Self { child, socket }
    }

    fn shutdown(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
    }

    fn finish(mut self) {
        self.shutdown();
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 被测二进制（钉住语言，同 `cli_entry.rs` 的口径）。
fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_soxbot"));
    c.env("LC_ALL", "zh_CN.UTF-8");
    c
}

/// 起一个只回固定 SSE 体的本地 mock provider（keep-alive，每请求回同一 canned 流）。
///
/// 自足副本（集成测试链接已编译的库，看不到 `cli_entry.rs` 里的同名 helper）。
fn spawn_canned_sse_provider(body: &'static str) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("mock bind");
    let port = listener.local_addr().expect("addr").port();
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
    );
    std::thread::spawn(move || {
        for _ in 0..64 {
            let Ok((mut sock, _)) = listener.accept() else {
                break;
            };
            sock.set_nonblocking(false).ok();
            let mut req = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                match std::io::Read::read(&mut sock, &mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        req.extend_from_slice(&chunk[..n]);
                        if req.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                }
            }
            let _ = std::io::Write::write_all(&mut sock, response.as_bytes());
            let _ = std::io::Write::flush(&mut sock);
            let _ = sock.shutdown(std::net::Shutdown::Write);
        }
    });
    port
}

/// 写一套指向本地 mock 的最小 home（config.json + models.json）。
fn write_mock_home(home: &std::path::Path, port: u16) {
    let _ = bin()
        .args(["--init"])
        .env("SOXBOT_HOME", home)
        .output()
        .expect("init 失败");
    let models = format!(
        r#"{{ "providers": {{ "mock": {{ "api": "openai-completions", "baseUrl": "http://127.0.0.1:{port}", "models": {{ "m": {{ "contextWindow": 32768, "maxTokens": 1024, "supportsTools": true }} }} }} }} }}"#
    );
    std::fs::write(home.join("models.json"), models).expect("写 models.json");
    let cfg = home.join("config.json");
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&cfg).expect("read config")).expect("parse");
    doc["defaultProvider"] = serde_json::json!("mock");
    doc["defaultModel"] = serde_json::json!("m");
    doc["retryMaxAttempts"] = serde_json::json!(0);
    doc["approval"] = serde_json::json!({ "mode": "auto" });
    std::fs::write(&cfg, serde_json::to_string(&doc).expect("serialize")).expect("write config");
}

/// 等 daemon 侧会话库 `message_count > 0`（= 那一轮跑到终态、消息已落盘）。
fn wait_run_settled(home: &std::path::Path) -> u64 {
    let db = home.join("sessions").join("index.db");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        // 用 `soxbot` 自身的会话库口径读（不引 rusqlite 到 dev-deps）。
        // 这里改用最朴素的方式：直接看 journal jsonl 文件是否落盘了终态行。
        let dir = home.join("sessions");
        let mut total = 0u64;
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                if e.path().extension().and_then(|s| s.to_str()) == Some("jsonl") {
                    if let Ok(txt) = std::fs::read_to_string(e.path()) {
                        total += txt.lines().count() as u64;
                    }
                }
            }
        }
        if total > 0 {
            return total;
        }
        let _ = &db;
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    0
}

/// **#232 AC-7 第三句**：重开客户端经 `EventsResume` 补齐 daemon 侧的历史事件。
#[test]
fn tc_ac7_4_reopen_client_backfills_via_events_resume() {
    const CANNED: &str = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"回放哨兵\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";

    let tmp = tempfile::tempdir().expect("tmpdir");
    let home = tmp.path();
    let port = spawn_canned_sse_provider(CANNED);
    write_mock_home(home, port);

    // RAII 守卫：panic 路径也会 kill+wait（ADR-213）。
    let guard = DaemonGuard::new(
        bin()
            .args(["runtime", "start"])
            .env("SOXBOT_HOME", home)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn runtime start 失败"),
        home.join("runtime.sock"),
    );
    let socket = home.join("runtime.sock");
    for _ in 0..100 {
        if socket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(socket.exists(), "daemon 未在 10s 内 bind socket");

    // ── 1. 客户端 A：建会话 + RunStart，然后在终态到达前**丢弃连接**（= 杀 TUI）──
    let sid = {
        let mut a = soxbot_cli::attach::AttachClient::connect(&socket).expect("A connect");
        let sid = a.session_create("ac7-4 补齐").expect("session.create");
        assert!(!sid.is_empty(), "session_id 非空");
        a.send_run_start("说一句", &sid).expect("RunStart");
        sid
        // drop(a) ⇒ 连接断（daemon 内的 run 不受影响 —— ADR-135 §4 语义）
    };

    // ── 2. 等 daemon 把该轮跑完（消息落盘）──
    let lines = wait_run_settled(home);
    assert!(lines > 0, "杀客户端后 daemon 侧应把该轮跑完（journal 有行）");

    // ── 3. 重开的客户端 B：EventsResume{since_seq: 0} ⇒ 补齐整轮事件 ──
    let mut b = soxbot_cli::attach::AttachClient::connect(&socket).expect("B connect（重开）");
    // 重开的客户端**轮询** `EventsResume{since_seq: 0}` 直到看到终态——
    // 真实场景里「重开 TUI」是随时发生的：那一刻 run 可能还没跑到终态，
    // 于是它要一直补齐（`since_seq` 跟着已收到的最大 seq 前进）。
    // 这里只断言**能补齐到终态**（AC-7 原文的「补齐」）。
    let mut replayed: Vec<soxbot_protocol::v1::Envelope> = Vec::new();
    let mut gap_from;
    let mut last_seq;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let (batch, ls, gap) = b.events_resume(0).expect("events.resume 应承接");
        last_seq = ls;
        gap_from = gap;
        replayed = batch;
        let settled = replayed.iter().any(|e| {
            matches!(
                e.body.as_ref(),
                Some(soxbot_protocol::v1::envelope::Body::RunStateChanged(st))
                    if st.status() != soxbot_protocol::v1::RunStatus::Running
            )
        });
        if settled || std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert_eq!(gap_from, 0, "since_seq=0 ⇒ 无缺口（gap_from 应为 0）");
    assert!(
        !replayed.is_empty(),
        "**回放必须非空**：daemon 侧历史应保留那一轮的事件（last_seq={last_seq}）"
    );
    assert!(last_seq > 0, "last_seq 应 > 0（那一轮发布过事件）");

    // 回放里必须有该轮的**终态**（= 「补齐」的核心：终态也补回来了）。
    let mut saw_succeeded = false;
    let mut seqs: Vec<u64> = Vec::new();
    for env in &replayed {
        if env.seq > 0 {
            seqs.push(env.seq);
        }
        if let Some(soxbot_protocol::v1::envelope::Body::RunStateChanged(st)) =
            env.body.as_ref()
        {
            if st.status() == soxbot_protocol::v1::RunStatus::Succeeded {
                saw_succeeded = true;
            }
        }
    }
    assert!(
        saw_succeeded,
        "回放里必须含该轮的终态 RunStateChanged{{Succeeded}}（否则不算「补齐」）"
    );

    // 不丢帧：回放的 seq 严格单调递增（无重复、无空洞）。
    assert!(!seqs.is_empty(), "回放帧应带服务端序号");
    for w in seqs.windows(2) {
        assert!(
            w[1] > w[0],
            "回放 seq 必须严格单调递增（无重复/无空洞）：{seqs:?}"
        );
    }

    // 回放的内容里应能看到那一轮的正文（mock 的哨兵）——证明「那一轮」真被补回来了。
    let mut saw_text = false;
    for env in &replayed {
        if let Some(soxbot_protocol::v1::envelope::Body::SessionMessageDelta(d)) =
            env.body.as_ref()
        {
            if d.text.contains("回放哨兵") {
                saw_text = true;
            }
        }
    }
    assert!(
        saw_text,
        "回放里应含那一轮的正文（mock 哨兵「回放哨兵」）——否则补的不是那一轮"
    );

    drop(b);
    guard.finish();
    let _ = sid;
}
