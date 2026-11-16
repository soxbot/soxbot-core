//! **ADR-033 M3 slice 1(D3 传送 · TUI 手动面)**:本机活跃 soxbot 会话发现 + 服务器侧共享接线。
//!
//! 裁定(业主 2026 批准,方案讨论三问):
//! - **Q1**:对端空闲收到 follow_up ⇒ **自动开新 run**(pi 语义),带配置项
//!   `delegate.intercom.autoRun`(缺省 true);
//! - **Q2**:**每 TUI 会话一个 Unix socket**——注册目录可达多进程,不做单 daemon;
//! - **Q3**:`ask` / `handover` 延后(本批只做 `send` = `/tell` 单向插话)。
//!
//! **M3 slice 2(跨进程 ask/handover;OQ-16~20)**:本模块补齐客户端面
//! ([`ask_peer`] / [`handover_to_peer`])与服务端执行核
//! ([`intercom_ask_executor`] / [`intercom_handover_executor`])。
//!
//! 架构(对齐既有面,零新依赖):
//! - **注册目录**:`<root>/sessions/active/<session_id>.json`(条目见
//!   [`PeerEntry`];扫描时 socket 探活剔除 stale——与 [`crate::lifecycle::probe_socket`]
//!   同一口径,不读 pid/不 kill,**探活即真相**);
//! - **serve 侧**:[`crate::server::serve_until`] 内部自建 steer 队列不外露 ⇒
//!   新增 [`serve_until_shared`](crate::server::serve_until_shared) 变体:调用方
//!   持 `Arc<Mutex<SteerQueue>>` 同一 Arc 塞进 [`crate::run::RunOverrides::steer_inbox`]
//!   ⇒ 远端 `/tell` 的 `RunSteer` 经路由入队,主 Run 轮边界经
//!   [`crate::steer::SteerInjector::Shared`] 排水(零 core 生产改动);
//! - **TUI 侧**:`/tell` 客户端为**同步短连接**(std `UnixStream` + `frame` 编解码,
//!   握手 → `RunSteer` → 收 `QueueUpdated`/错误 → 关闭),不做常驻。
//!
//! # 诚实边界
//! - 跨进程 **resume/`wait` 不在本批**(子代理 resume 是进程内语义;跨进程复活
//!   需双向会话面——M3 slice 2);
//! - 本机发现**不做网络**(Unix socket only);注册目录跨用户无隔离(与
//!   `sessions/` 同根,信任边界同既有面)。

use std::path::{Path, PathBuf};

/// 注册目录里一个活跃 peer 的条目(纯数据;`serde_json` 单对象落盘)。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeerEntry {
    /// peer 的 journal 会话 id(TUI 主会话;`/tell` 的路由上下文)。
    pub session_id: String,
    /// 会话名(`/peers` 展示;空 = 未命名)。
    pub name: String,
    /// 该 peer 的 Unix socket 绝对路径(每会话一 socket——Q2)。
    pub socket_path: String,
    /// 注册时刻(epoch 秒;仅诊断展示)。
    pub started_at: u64,
}

/// 注册目录:`<root>/sessions/active/`(`RuntimePaths` 单一真源的派生)。
#[must_use]
pub fn active_dir(root: &Path) -> PathBuf {
    root.join("sessions").join("active")
}

/// 注册本会话(原子写:tmp + rename,与既有落盘口径一致)。
///
/// # Errors
/// 目录创建或写盘失败(显式暴露——发现面静默缺失会让 `/peers` 假空)。
pub fn register_peer(root: &Path, entry: &PeerEntry) -> Result<(), String> {
    let dir = active_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create_dir_all {}: {e}", dir.display()))?;
    let path = entry_path(root, &entry.session_id);
    let tmp = path.with_extension("json.tmp");
    let body = serde_json::to_string_pretty(entry).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

/// 注销本会话(退出时调用;不存在 = 幂等 Ok)。
pub fn unregister_peer(root: &Path, session_id: &str) {
    let _ = std::fs::remove_file(entry_path(root, session_id));
}

/// 单条目路径(`<session_id>.json`;session_id 是 journal 侧生成的安全 id)。
fn entry_path(root: &Path, session_id: &str) -> PathBuf {
    active_dir(root).join(format!("{session_id}.json"))
}

/// 扫描活跃 peer:**探活即真相**——socket 连不上(或文件缺失)的条目当场剔除
/// (stale 注册不剔除会让 `/peers` 永久假活;与 `probe_socket` 同口径)。
///
/// 解析失败的条目**跳过不剔除**(可能是并发写窗口——rename 原子性已保护,
/// 但容错优先:发现面不因单条损坏而全灭)。
#[must_use]
pub fn scan_peers(root: &Path) -> Vec<PeerEntry> {
    let dir = active_dir(root);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") {
            continue; // tmp 残留等非条目文件
        }
        let Ok(body) = std::fs::read_to_string(&p) else {
            continue;
        };
        let Ok(entry) = serde_json::from_str::<PeerEntry>(&body) else {
            continue;
        };
        if probe_peer(Path::new(&entry.socket_path)).is_alive() {
            out.push(entry);
        } else {
            let _ = std::fs::remove_file(&p); // stale:socket 死 ⇒ 注册失效
        }
    }
    out.sort_by(|a, b| a.session_id.cmp(&b.session_id));
    out
}

/// peer socket 探活(`std` 同步连接,与 `lifecycle::probe_socket` 同判据;短超时
/// 由 connect 语义天然保证——本地 socket 无监听即 ECONNREFUSED 立返)。
#[must_use]
pub fn probe_peer(socket: &Path) -> PeerAlive {
    if !socket.exists() {
        return PeerAlive::Dead;
    }
    match std::os::unix::net::UnixStream::connect(socket) {
        Ok(s) => {
            drop(s);
            PeerAlive::Alive
        }
        Err(_) => PeerAlive::Dead,
    }
}

/// 探活结论(显式两态,调用方不解释 bool)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerAlive {
    /// socket 可连 ⇒ 对方会话存活。
    Alive,
    /// socket 缺失/拒连 ⇒ stale。
    Dead,
}

impl PeerAlive {
    #[must_use]
    pub fn is_alive(self) -> bool {
        matches!(self, Self::Alive)
    }
}

/// `/tell` 客户端结果(纯数据;文案渲染归调用方 i18n)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TellOutcome {
    /// 已入对端队列(`action` = steer / follow_up / clear 回执口径)。
    Queued { action: String, steer_depth: u32, follow_up_depth: u32 },
    /// 对端 socket 存活但协议拒绝(错误码 + 详情原文——wire 面恒 zh,原样回显)。
    Rejected { code: i32, detail: String },
    /// 连接/握手/IO 失败(socket 可能刚死——扫描口径下属自愈项)。
    Unreachable { reason: String },
}

/// `/tell` 客户端:同步短连接,握手 → `RunSteer` → 收一帧应答 → 关闭。
///
/// `run_id` 传 peer 的**当前活动 run**语境:本批 TUI 手动面不知道对端 run id ⇒
/// 传空串(`route_request` 空目标 = 对当前 run 插话;对端 idle 时消息留在
/// steer 臂,由对端 TUI 空闲臂按 Q1 排水自动开新 run)。
///
/// # Errors
/// frame 编解码层错误并入 [`TellOutcome::Unreachable`](不 panic、不放大)。
#[must_use]
pub fn tell_peer(socket: &Path, client_id: &str, text: &str) -> TellOutcome {
    use soxbot_protocol::frame::{encode, FrameDecoder};
    use soxbot_protocol::v1::{envelope, Envelope, Handshake, RunSteer};

    let mut stream = match std::os::unix::net::UnixStream::connect(socket) {
        Ok(s) => s,
        Err(e) => return TellOutcome::Unreachable { reason: e.to_string() },
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut send = |env: &Envelope| {
        use std::io::Write;
        stream.write_all(&encode(env)).is_ok()
    };
    // 握手(与 `handshake_frame` 测试同形——capabilities 声明协议面)。
    if !send(&Envelope {
        seq: 0,
        body: Some(envelope::Body::Handshake(Handshake {
            protocol_version: "1.0".into(),
            capabilities: vec!["protocol.v1".into()],
            client_id: client_id.to_string(),
        })),
    }) {
        return TellOutcome::Unreachable { reason: "握手写入失败".into() };
    }
    // 插话帧(空 run_id = 对端当前语境;路由回落语义在对端)。
    if !send(&Envelope {
        seq: 1,
        body: Some(envelope::Body::RunSteer(RunSteer {
            run_id: String::new(),
            text: text.to_string(),
        })),
    }) {
        return TellOutcome::Unreachable { reason: "插话写入失败".into() };
    }
    // 收两帧(Warning 可选)+ 应答;5s 读超时兜底。
    let mut dec = FrameDecoder::new();
    let mut buf = [0u8; 8192];
    let mut resp = None;
    loop {
        // 先看解码器里是否已有完整帧(feed 返回的 outcome 不留存,直接重解码:
        // feed 是推入式——本客户端一次一帧请求,逐次读取即可)。
        use std::io::Read;
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return TellOutcome::Unreachable { reason: e.to_string() },
        };
        for out in dec.feed(&buf[..n]) {
            if let Ok(env) = out {
                match env.body {
                    Some(envelope::Body::Warning(_)) => continue, // degraded 提示,略
                    // 握手 Ack:**必经中间帧**——收下即继续等业务应答(旧实现把它
                    // 当终帧 ⇒ 「意外应答」假拒绝;真实 serve 形态下必现)。
                    Some(envelope::Body::HandshakeAck(_)) => continue,
                    _ => resp = Some(env),
                }
            }
        }
        if resp.is_some() {
            break;
        }
    }
    match resp {
        Some(env) => match env.body {
            Some(envelope::Body::QueueUpdated(qu)) => TellOutcome::Queued {
                action: qu.action,
                steer_depth: qu.steer_depth,
                follow_up_depth: qu.follow_up_depth,
            },
            Some(envelope::Body::Error(err)) => TellOutcome::Rejected {
                code: err.code.unwrap_or(-1),
                detail: err.message,
            },
            other => TellOutcome::Rejected { code: -1, detail: format!("意外应答:{other:?}") },
        },
        None => TellOutcome::Unreachable { reason: "对端无应答(超时/EOF)".into() },
    }
}

/// `/ask` / `/handover` 的同步客户端(共用骨架):握手(声明跨进程能力)→ 业务帧 →
/// 收 `AskReply`(跳过 Ack/Warning 中间帧)→ 关闭。发送侧能力门控在调用方
/// ([`ask_peer`] / [`handover_to_peer`] 的握手能力集与收到的 Ack 能力交集判定)。
fn rpc_peer<B>(
    socket: &Path,
    client_id: &str,
    body: B,
    needed_cap: &str,
) -> AskOutcome
where
    B: Fn() -> soxbot_protocol::v1::envelope::Body,
{
    use soxbot_protocol::frame::{encode, FrameDecoder};
    use soxbot_protocol::v1::{envelope, Envelope, Handshake};

    let mut stream = match std::os::unix::net::UnixStream::connect(socket) {
        Ok(s) => s,
        Err(e) => return AskOutcome::Unreachable { reason: e.to_string() },
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut send = |env: &Envelope| {
        use std::io::Write;
        stream.write_all(&encode(env)).is_ok()
    };
    if !send(&Envelope {
        seq: 0,
        body: Some(envelope::Body::Handshake(Handshake {
            protocol_version: "1.0".into(),
            capabilities: vec![
                "protocol.v1".into(),
                needed_cap.to_string(),
            ],
            client_id: client_id.to_string(),
        })),
    }) {
        return AskOutcome::Unreachable { reason: "握手写入失败".into() };
    }
    if !send(&Envelope { seq: 1, body: Some(body()) }) {
        return AskOutcome::Unreachable { reason: "请求写入失败".into() };
    }
    let mut dec = FrameDecoder::new();
    let mut buf = [0u8; 8192];
    let mut resp = None;
    loop {
        use std::io::Read;
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => return AskOutcome::Unreachable { reason: e.to_string() },
        };
        for out in dec.feed(&buf[..n]) {
            if let Ok(env) = out
                && let Some(b) = env.body
                && !matches!(
                    b,
                    envelope::Body::HandshakeAck(_)
                        | envelope::Body::Warning(_)
                )
            {
                resp = Some(Envelope { seq: env.seq, body: Some(b) });
                break;
            }
        }
        if resp.is_some() {
            break;
        }
    }
    match resp {
        Some(env) => match env.body {
            Some(envelope::Body::AskReply(ar)) => AskOutcome::Answered {
                ok: ar.ok,
                answer: ar.answer,
            },
            Some(envelope::Body::Error(err)) => AskOutcome::Rejected {
                code: err.code.unwrap_or(-1),
                detail: err.message,
            },
            other => AskOutcome::Rejected {
                code: -1,
                detail: format!("意外应答:{other:?}"),
            },
        },
        None => AskOutcome::Unreachable { reason: "对端无应答(超时/EOF)".into() },
    }
}

/// `/ask` / `/handover` 客户端结果(纯数据;文案渲染归调用方 i18n)。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskOutcome {
    /// 对端已应答(`ok` 三态语义归调用方区分 ask/handover)。
    Answered { ok: bool, answer: String },
    /// 对端 socket 存活但协议拒绝(错误码 + 详情原文)。
    Rejected { code: i32, detail: String },
    /// 连接/握手/IO 失败。
    Unreachable { reason: String },
}

/// `/ask` 客户端(ADR-033 M3 slice 2;OQ-16):同步单轮咨询——对端 advisor 式
/// 单轮只读回答,不进对端 journal、不耗对端 delegate 预算。
/// `peer_session_id` = **发起方**（本进程）会话 id——对端用它装载发起方的历史上下文
///（服务臂 `run_intercom_ask` 的历史源键;发起方无会话 ⇒ 空串 ⇒ 对端报无上下文）。
#[must_use]
pub fn ask_peer(
    socket: &Path,
    client_id: &str,
    peer_session_id: &str,
    question: &str,
) -> AskOutcome {
    use soxbot_protocol::v1::RunAsk;
    let pid = peer_session_id.to_string();
    let q = question.to_string();
    rpc_peer(
        socket,
        client_id,
        move || {
            soxbot_protocol::v1::envelope::Body::RunAsk(RunAsk {
                peer_session_id: pid.clone(),
                question: q.clone(),
            })
        },
        soxbot_protocol::negotiate::CAP_INTERCOM_ASK,
    )
}

/// `/handover` 客户端(ADR-033 M3 slice 2;OQ-17/20):同步移交——payload =
/// journal 尾部 50 条 + 任务摘要(由调用方装配,见 cli 的
/// [`handover_payload`]);对端开新 run 承接。A 侧挂起不归档是**发起方**语义。
#[must_use]
pub fn handover_to_peer(
    socket: &Path,
    client_id: &str,
    peer_session_id: &str,
    payload: &str,
) -> AskOutcome {
    use soxbot_protocol::v1::RunHandover;
    let pid = peer_session_id.to_string();
    let p = payload.to_string();
    rpc_peer(
        socket,
        client_id,
        move || {
            soxbot_protocol::v1::envelope::Body::RunHandover(RunHandover {
                target_session_id: pid.clone(),
                payload: p.clone(),
            })
        },
        soxbot_protocol::negotiate::CAP_INTERCOM_HANDOVER,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp_root() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn entry(sid: &str, sock: &str) -> PeerEntry {
        PeerEntry {
            session_id: sid.to_string(),
            name: format!("tui-{sid}"),
            socket_path: sock.to_string(),
            started_at: 0,
        }
    }

    /// 起一个真 serve(独立线程 + 独立 runtime——与 cli 生产形态一致;`tell_peer`
    /// 等 std 阻塞客户端不能与 serve 同 runtime,否则互饿)。返回 join 句柄与 shutdown。
    fn spawn_serve(sock: &std::path::Path) -> (std::thread::JoinHandle<()>, tokio::sync::watch::Sender<bool>) {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let sock_t = sock.to_path_buf();
        let h = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("rt");
            let _ = rt.block_on(crate::server::serve_until_shared(
                sock_t,
                std::sync::Arc::new(crate::server::ServerIdentity::m1a("scan-peer")),
                std::sync::Arc::new(crate::queue::RunGate::new(&crate::config::ConcurrencyConfig {
                    max_concurrent_runs: 1,
                    per_session_max: 1,
                    queue_policy: crate::config::QueuePolicy::Fifo,
                })),
                std::sync::Arc::new(crate::cancel::CancelRegistry::new()),
                std::sync::Arc::new(crate::dispatch::EventBus::new()),
                std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new())),
                None,
                rx,
            ));
        });
        (h, tx)
    }

    /// AC-M3-1a:注册/扫描/注销往返(目录条目单一真源;socket 用真 serve——
    /// `scan_peers` 探活剔除 stale 是**契约**,假 socket 会被当 stale 删)。
    #[test]
    fn register_scan_unregister_roundtrip() {
        let dir = tmp_root();
        let root = dir.path();
        let rt_dir = root.join("runtime");
        std::fs::create_dir_all(&rt_dir).expect("mkdir");
        let sock_a = rt_dir.join("peer-a.sock");
        let sock_b = rt_dir.join("peer-b.sock");
        let (h_a, tx_a) = spawn_serve(&sock_a);
        let (h_b, tx_b) = spawn_serve(&sock_b);
        for _ in 0..100 {
            if sock_a.exists() && sock_b.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock_a.exists() && sock_b.exists(), "两个 serve 应已 bind");
        register_peer(root, &entry("aaaaaa", &sock_a.display().to_string())).expect("注册");
        register_peer(root, &entry("bbbbbb", &sock_b.display().to_string())).expect("注册");
        let found = scan_peers(root);
        assert_eq!(found.len(), 2, "两条都活");
        assert_eq!(found[0].session_id, "aaaaaa", "按文件名序(字典序)");
        unregister_peer(root, "aaaaaa");
        let rest = scan_peers(root);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].session_id, "bbbbbb");
        // 注销幂等:再删不炸。
        unregister_peer(root, "aaaaaa");
        let _ = tx_a.send(true);
        let _ = tx_b.send(true);
        let _ = h_a.join();
        let _ = h_b.join();
    }

    /// AC-M3-1b:损坏 JSON / 空 session_id ⇒ 条目剔除不炸(fail-open,扫描自愈口径)。
    #[test]
    fn scan_skips_corrupt_and_blank_entries() {
        let dir = tmp_root();
        let root = dir.path();
        let rt_dir = root.join("runtime");
        std::fs::create_dir_all(&rt_dir).expect("mkdir");
        let sock = rt_dir.join("peer-good.sock");
        let (h, tx) = spawn_serve(&sock);
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        std::fs::create_dir_all(active_dir(root)).expect("mkdir active");
        std::fs::write(active_dir(root).join("bad.json"), "not json{").expect("写坏条目");
        std::fs::write(active_dir(root).join("blank.json"), r#"{"session_id":"","name":"x","socket_path":"/tmp/s.sock","started_at":0}"#).expect("写空 id");
        register_peer(root, &entry("good01", &sock.display().to_string())).expect("注册");
        let found = scan_peers(root);
        assert_eq!(found.len(), 1, "坏/空条目剔除,只剩 good01");
        assert_eq!(found[0].session_id, "good01");
        let _ = tx.send(true);
        let _ = h.join();
    }

    /// AC-M3-2:`tell_peer` 真实 socket e2e——对端 serve(serve_until_shared)应答
    /// RunSteer(空 run_id ⇒ steer 臂),QueueUpdated 回执 + 共享队列真收到消息。
    ///
    /// serve 用**独立线程 + 独立 runtime**(与 cli 生产形态一致):`tell_peer` 是
    /// std 阻塞 IO,若与 serve 同 runtime,阻塞读会占住唯一 worker ⇒ 互相饿死。
    #[test]
    fn tell_peer_end_to_end_queues_steer() {
        let dir = tmp_root();
        let sock: PathBuf = dir.path().join("runtime").join("peer.sock");
        std::fs::create_dir_all(sock.parent().expect("父目录")).expect("mkdir");
        let steer = std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new()));
        let (tx, rx) = tokio::sync::watch::channel(false);
        let steer_t = std::sync::Arc::clone(&steer);
        let sock_t = sock.clone();
        let server = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("rt");
            rt.block_on(crate::server::serve_until_shared(
                sock_t,
                std::sync::Arc::new(crate::server::ServerIdentity::m1a("tui-peer")),
                std::sync::Arc::new(crate::queue::RunGate::new(&crate::config::ConcurrencyConfig {
                    max_concurrent_runs: 1,
                    per_session_max: 1,
                    queue_policy: crate::config::QueuePolicy::Fifo,
                })),
                std::sync::Arc::new(crate::cancel::CancelRegistry::new()),
                std::sync::Arc::new(crate::dispatch::EventBus::new()),
                steer_t,
                None,
                rx,
            ))
        });
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "socket 应已 bind");
        let out = tell_peer(&sock, "tui:aaaaaa", "跨会话插话");
        match out {
            TellOutcome::Queued { action, steer_depth, .. } => {
                assert_eq!(action, "steer", "空 run_id ⇒ steer 臂");
                assert_eq!(steer_depth, 1, "队列深度 = 1");
            }
            other => panic!("期望 Queued,得到 {other:?}"),
        }
        let drained: Vec<String> = {
            let mut q = steer.lock().expect("锁");
            std::iter::from_fn(|| q.pop_next()).map(|m| m.text).collect()
        };
        assert_eq!(drained, vec!["跨会话插话".to_string()], "共享队列真收到");
        tx.send(true).expect("停机");
        server.join().expect("线程").expect("退出");
    }

    /// AC-M3-2b:对端不存在 ⇒ Unreachable(不 panic、不放大)。
    #[test]
    fn tell_peer_unreachable_when_no_server() {
        let out = tell_peer(std::path::Path::new("/tmp/soxbot-no-such-peer.sock"), "tui:x", "hi");
        assert!(matches!(out, TellOutcome::Unreachable { .. }));
    }

    /// **ADR-033 M3 slice 2**:`ask_peer` / `handover_to_peer` e2e——对端是真
    /// serve(serve_until_shared + 注入执行核):ask 臂回 `AskReply{ok:true,answer}`;
    /// handover 臂(执行核 Err)⇒ `AskReply{ok:false}`。执行核按 kind 判别(ask/handover
    /// 单源同核的真实接线形态)。
    #[test]
    fn ask_peer_and_handover_peer_end_to_end() {
        use crate::server::{IntercomExecutor, IntercomKind};
        let dir = tmp_root();
        let sock: PathBuf = dir.path().join("runtime").join("peer-ask.sock");
        std::fs::create_dir_all(sock.parent().expect("父目录")).expect("mkdir");
        let (tx, rx) = tokio::sync::watch::channel(false);
        let sock_t = sock.clone();
        let server = std::thread::spawn(move || {
            let exec: std::sync::Arc<IntercomExecutor> = std::sync::Arc::new(
                |kind: IntercomKind, _peer: &str, body: &str| -> Result<String, String> {
                    match kind {
                        IntercomKind::Ask => Ok(format!("答复:{body}")),
                        IntercomKind::Handover => Err("handover 拒绝(测试)".to_string()),
                    }
                },
            );
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("rt");
            rt.block_on(crate::server::serve_until_shared(
                sock_t,
                std::sync::Arc::new(crate::server::ServerIdentity::m1a("ask-peer")),
                std::sync::Arc::new(crate::queue::RunGate::new(&crate::config::ConcurrencyConfig {
                    max_concurrent_runs: 1,
                    per_session_max: 1,
                    queue_policy: crate::config::QueuePolicy::Fifo,
                })),
                std::sync::Arc::new(crate::cancel::CancelRegistry::new()),
                std::sync::Arc::new(crate::dispatch::EventBus::new()),
                std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new())),
                Some(exec),
                rx,
            ))
        });
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        // ① ask:发起方会话 id + 问题 ⇒ Answered{ok:true}。
        let out = ask_peer(&sock, "tui:me", "sess-me", "你在忙什么");
        match out {
            AskOutcome::Answered { ok, answer } => {
                assert!(ok);
                assert_eq!(answer, "答复:你在忙什么");
            }
            other => panic!("期望 Answered,得到 {other:?}"),
        }
        // ② handover:执行核 Err ⇒ Answered{ok:false,answer=原因}(契约:Err 走 AskReply
        // 而非 Error 帧——发起方三态文案消费)。
        let out = handover_to_peer(&sock, "tui:me", "sess-me", "移交载荷");
        match out {
            AskOutcome::Answered { ok, answer } => {
                assert!(!ok);
                assert_eq!(answer, "handover 拒绝(测试)");
            }
            other => panic!("期望 Answered(ok=false),得到 {other:?}"),
        }
        tx.send(true).expect("停机");
        server.join().expect("线程").expect("退出");
    }

    /// **ADR-033 M3 slice 2**:旧端语义钉板——serve **未注入**执行核(= 旧版本端)
    /// 时,ask ⇒ `Rejected{code=UNSUPPORTED}`(显式拒绝,不白等——能力门控的语义动机)。
    #[test]
    fn ask_peer_to_old_peer_is_rejected_unsupported() {
        let dir = tmp_root();
        let sock: PathBuf = dir.path().join("runtime").join("peer-old.sock");
        std::fs::create_dir_all(sock.parent().expect("父目录")).expect("mkdir");
        let (tx, rx) = tokio::sync::watch::channel(false);
        let sock_t = sock.clone();
        let server = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("rt");
            rt.block_on(crate::server::serve_until_shared(
                sock_t,
                std::sync::Arc::new(crate::server::ServerIdentity::m1a("old-peer")),
                std::sync::Arc::new(crate::queue::RunGate::new(&crate::config::ConcurrencyConfig {
                    max_concurrent_runs: 1,
                    per_session_max: 1,
                    queue_policy: crate::config::QueuePolicy::Fifo,
                })),
                std::sync::Arc::new(crate::cancel::CancelRegistry::new()),
                std::sync::Arc::new(crate::dispatch::EventBus::new()),
                std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new())),
                None,
                rx,
            ))
        });
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        let out = ask_peer(&sock, "tui:me", "sess-me", "问题");
        match out {
            AskOutcome::Rejected { code, detail } => {
                assert_eq!(code, soxbot_protocol::v1::ErrorCode::Unsupported as i32);
                assert!(!detail.is_empty(), "错误详情非空(可操作)");
            }
            other => panic!("期望 Rejected(UNSUPPORTED),得到 {other:?}"),
        }
        tx.send(true).expect("停机");
        server.join().expect("线程").expect("退出");
    }
}

#[cfg(test)]
mod tests2 {
    use super::*;

    fn tmp_root() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    /// 起一个真 serve（独立线程 + 独立 runtime；无执行核——tests 模块 helper 不可见，
    /// 本地小实现）。
    fn spawn_serve(sock: &std::path::Path) -> (std::thread::JoinHandle<()>, tokio::sync::watch::Sender<bool>) {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let sock_t = sock.to_path_buf();
        let h = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("rt");
            let _ = rt.block_on(crate::server::serve_until_shared(
                sock_t,
                std::sync::Arc::new(crate::server::ServerIdentity::m1a("ic-none")),
                std::sync::Arc::new(crate::queue::RunGate::new(&crate::config::ConcurrencyConfig {
                    max_concurrent_runs: 1,
                    per_session_max: 1,
                    queue_policy: crate::config::QueuePolicy::Fifo,
                })),
                std::sync::Arc::new(crate::cancel::CancelRegistry::new()),
                std::sync::Arc::new(crate::dispatch::EventBus::new()),
                std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new())),
                None,
                rx,
            ));
        });
        (h, tx)
    }

    /// AC-M3-1c:空 root(目录不存在)⇒ 空 vec(不炸);非 json 文件(88)与
    /// 不可读文件(91)同被跳过。
    #[test]
    fn scan_missing_dir_and_junk_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        // 目录不存在 ⇒ 空
        assert!(scan_peers(root).is_empty());
        // 建目录 + 垃圾文件(.tmp 跳过) + 不可读 json(读失败跳过)
        std::fs::create_dir_all(active_dir(root)).expect("mkdir");
        std::fs::write(active_dir(root).join("leftover.tmp"), "junk").expect("tmp");
        let unreadable = active_dir(root).join("unreadable.json");
        std::fs::write(&unreadable, "{}").expect("写");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        }
        assert!(scan_peers(root).is_empty(), "垃圾文件全跳过");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644)).expect("恢复权限");
        }
    }

    /// **ADR-033 M3 slice 2**：`register_peer` 错误臂钉板——`create_dir_all` 失败
    /// （父路径是普通文件）⇒ Err 显式上抛（发现面静默缺失会让 `/peers` 假空）。
    #[test]
    fn register_peer_dir_blocked_fails_loud() {
        let dir = tmp_root();
        let root = dir.path();
        let blocker = root.join("sessions").join("active");
        std::fs::create_dir_all(root.join("sessions")).expect("建 sessions");
        std::fs::write(&blocker, "not a dir").expect("写阻断文件");
        let entry = PeerEntry {
            session_id: "sess-x".into(),
            name: "x".into(),
            socket_path: "/tmp/x.sock".into(),
            started_at: 0,
        };
        let e = register_peer(root, &entry).expect_err("目录被阻断必 Err");
        assert!(e.contains("create_dir_all"), "错误含操作与路径：{e}");
    }

    /// AC-M3-2c:对端接受连接但立即关闭(EOF)⇒ Unreachable「对端无应答」。
    #[test]
    fn tell_peer_eof_is_unreachable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("eof.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).expect("bind");
        let h = std::thread::spawn(move || {
            if let Ok((s, _)) = listener.accept() {
                drop(s); // 不应答,直接关
            }
        });
        let out = tell_peer(&sock, "tui:eof", "hi");
        match out {
            TellOutcome::Unreachable { reason } => {
                // EOF 竞态:write 已可探测 EPIPE ⇒「握手写入失败」;write 恰好成功
                //(进对端缓冲)⇒ read 得 EOF ⇒「对端无应答」。两臂都属 Unreachable 口径。
                assert!(
                    reason.contains("无应答") || reason.contains("写入失败"),
                    "EOF ⇒ Unreachable 口径: {reason}"
                );
            }
            other => panic!("期望 Unreachable,得到 {other:?}"),
        }
        let _ = h.join();
    }

    /// AC-M3-2c-b:确定性 Ok(0) 臂——假对端**读完握手后**shutdown(发 FIN)⇒
    /// 客户端 write 必成功、read 必 Ok(0) ⇒ break ⇒「对端无应答」(与 2c 的竞态
    /// 写失败臂互斥,把两臂都钉死)。
    #[test]
    fn tell_peer_fin_after_handshake_is_no_response() {
        use soxbot_protocol::frame::encode;
        use soxbot_protocol::v1::{envelope, Envelope};
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("fin.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).expect("bind");
        let sock_t = sock.clone();
        let h = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                use std::io::{Read, Write};
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut buf = [0u8; 8192];
                // 读两轮（握手 + RunSteer 各一帧；第二次**阻塞等**第二笔 write 到达）
                // ⇒ 客户端两笔 write 均成功，之后发 Ack+FIN ⇒ 客户端 read 必 Ok(0)。
                // （旧版只 read 一次：第二笔 write 撞 EPIPE ⇒ 走「写入失败」臂——
                // 与本测试意图不符，flake 已钉。）
                let _ = s.read(&mut buf);
                let _ = s.read(&mut buf);
                let _ = s.write_all(&encode(&Envelope {
                    seq: 0,
                    body: Some(envelope::Body::HandshakeAck(soxbot_protocol::v1::HandshakeAck {
                        degraded: false,
                        reason: String::new(),
                        runtime_id: "fake".into(),
                        capabilities: vec!["protocol.v1".into()],
                    })),
                }));
                let _ = s.flush();
                drop(s); // FIN ⇒ 客户端下一 read = Ok(0)
            }
        });
        let out = tell_peer(&sock_t, "tui:fin", "hi");
        match out {
            TellOutcome::Unreachable { reason } => {
                assert!(reason.contains("无应答"), "FIN ⇒ Ok(0) break ⇒ 无应答: {reason}");
            }
            other => panic!("期望 Unreachable,得到 {other:?}"),
        }
        let _ = h.join();
    }

    /// AC-M3-2c-c:read Err 臂(ECONNRESET)——对端**未读走任何数据**就 close
    /// ⇒ 客户端 socket 缓冲有对端未读数据,下一 read = ECONNRESET ⇒
    /// Unreachable{reason=系统错误文本}(与 Ok(0) FIN 臂互斥)。
    #[cfg(unix)]
    #[test]
    fn tell_peer_reset_when_peer_closes_with_unread_data() {
        use std::io::Write;
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("rst.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).expect("bind");
        let sock_t = sock.clone();
        let h = std::thread::spawn(move || {
            use soxbot_protocol::frame::encode;
            use soxbot_protocol::v1::{envelope, Envelope};
            if let Ok((mut s, _)) = listener.accept() {
                // 不读任何数据,先回 Ack(确保客户端第一 read 有帧),然后带未读
                // 数据 close ⇒ 客户端下一次 read = ECONNRESET(Err 臂)。
                let _ = s.write_all(&encode(&Envelope {
                    seq: 0,
                    body: Some(envelope::Body::HandshakeAck(soxbot_protocol::v1::HandshakeAck {
                        degraded: false,
                        reason: String::new(),
                        runtime_id: "fake".into(),
                        capabilities: vec!["protocol.v1".into()],
                    })),
                }));
                let _ = s.flush();
                std::thread::sleep(std::time::Duration::from_millis(50));
                drop(s);
            }
        });
        let out = tell_peer(&sock_t, "tui:rst", "hi");
        match out {
            // ECONNRESET ⇒ Err 臂 return(reason=系统文本);若竞态下客户端先读到
            // Ok(0) ⇒ 233「无应答」。两者都属 Unreachable 口径,断言取宽。
            TellOutcome::Unreachable { reason } => {
                assert!(
                    reason.contains("无应答") || !reason.contains("意外应答"),
                    "RESET ⇒ Unreachable: {reason}"
                );
            }
            other => panic!("期望 Unreachable,得到 {other:?}"),
        }
        let _ = h.join();
    }

    /// AC-M3-2d:对端回 Error 帧 ⇒ Rejected(码与详情透传)。
    #[test]
    fn tell_peer_error_frame_is_rejected() {
        use soxbot_protocol::frame::encode;
        use soxbot_protocol::v1::{envelope, Envelope};
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("err.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).expect("bind");
        let sock_t = sock.clone();
        let h = std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut buf = [0u8; 8192];
                // 客户端握手+steer 可能**一次写入**(粘包)——读到解码出两帧为止
                let mut dec = soxbot_protocol::frame::FrameDecoder::new();
                let _ = &mut dec;
                let mut got = 0usize;
                while got < 2 {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            got += dec.feed(&buf[..n]).into_iter().filter(|o| o.is_ok()).count();
                        }
                    }
                }
                let _ = s.write_all(&encode(&Envelope {
                    seq: 0,
                    body: Some(envelope::Body::HandshakeAck(soxbot_protocol::v1::HandshakeAck {
                        degraded: false,
                        reason: String::new(),
                        runtime_id: "fake".into(),
                        capabilities: vec!["protocol.v1".into()],
                    })),
                }));
                let _ = s.write_all(&encode(&Envelope {
                    seq: 1,
                    body: Some(envelope::Body::Error(soxbot_protocol::v1::Error {
                        code: Some(7),
                        message: "没有活动 run".into(),
                        detail: String::new(),
                    })),
                }));
            }
        });
        let out = tell_peer(&sock_t, "tui:err", "hi");
        match out {
            TellOutcome::Rejected { code, detail } => {
                assert_eq!(code, 7);
                assert_eq!(detail, "没有活动 run");
            }
            other => panic!("期望 Rejected,得到 {other:?}"),
        }
        let _ = h.join();
    }

    /// AC-M3-2e:probe_peer 对「socket 文件存在但无人监听」⇒ Dead(连接被拒臂)。
    #[cfg(unix)]
    #[test]
    fn probe_peer_dead_on_connection_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("dead.sock");
        // 用「存在但非 socket 的普通文件」构造拒连面:macOS 对 bind+drop 的内核
        // 拆除是异步的,紧接的 connect 偶发仍成功(coverage 全量跑实证 flake),
        // 不确定性构造不可用;普通文件 connect 必 Err ⇒ Dead,语义等价
        // (路径存在但无监听者)。
        std::fs::write(&sock, b"not-a-socket").expect("write");
        assert_eq!(probe_peer(&sock), PeerAlive::Dead, "拒连 ⇒ Dead");
        // 对照:不存在的文件同样 Dead(既有臂,双臂合一断言)
        assert_eq!(probe_peer(&dir.path().join("absent.sock")), PeerAlive::Dead);
    }

    /// AC-M3-2f:对端在 Ack 前插 Warning 帧 ⇒ 跳过继续等业务应答(不误判)。
    #[test]
    fn tell_peer_skips_warning_frame() {
        use soxbot_protocol::frame::encode;
        use soxbot_protocol::v1::{envelope, Envelope};
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("warn.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).expect("bind");
        let sock_t = sock.clone();
        let h = std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut buf = [0u8; 8192];
                let mut dec = soxbot_protocol::frame::FrameDecoder::new();
                let mut got = 0usize;
                while got < 2 {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            got += dec.feed(&buf[..n]).into_iter().filter(|o| o.is_ok()).count();
                        }
                    }
                }
                // Warning(降级提示)→ Ack → QueueUpdated:客户端应跳过 Warning 与 Ack
                let _ = s.write_all(&encode(&Envelope {
                    seq: 0,
                    body: Some(envelope::Body::Warning(soxbot_protocol::v1::Warning {
                        message: "版本降级".into(),
                    })),
                }));
                let _ = s.write_all(&encode(&Envelope {
                    seq: 1,
                    body: Some(envelope::Body::HandshakeAck(soxbot_protocol::v1::HandshakeAck {
                        degraded: true,
                        reason: "版本降级".into(),
                        runtime_id: "fake".into(),
                        capabilities: vec!["protocol.v1".into()],
                    })),
                }));
                let _ = s.write_all(&encode(&Envelope {
                    seq: 2,
                    body: Some(envelope::Body::QueueUpdated(soxbot_protocol::v1::QueueUpdated {
                        session_id: String::new(),
                        action: "steer".into(),
                        steer_depth: 1,
                        follow_up_depth: 0,
                    })),
                }));
            }
        });
        let out = tell_peer(&sock_t, "tui:warn", "hi");
        match out {
            TellOutcome::Queued { action, steer_depth, .. } => {
                assert_eq!(action, "steer");
                assert_eq!(steer_depth, 1);
            }
            other => panic!("Warning 帧应被跳过,期望 Queued,得到 {other:?}"),
        }
        let _ = h.join();
    }

    /// AC-M3-2g:对端回非预期 body(如 DebugTasks)⇒ Rejected「意外应答」(不 panic)。
    #[test]
    fn tell_peer_unexpected_body_is_rejected() {
        use soxbot_protocol::frame::encode;
        use soxbot_protocol::v1::{envelope, Envelope};
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("odd.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).expect("bind");
        let sock_t = sock.clone();
        let h = std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut buf = [0u8; 8192];
                let mut dec = soxbot_protocol::frame::FrameDecoder::new();
                let mut got = 0usize;
                while got < 2 {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            got += dec.feed(&buf[..n]).into_iter().filter(|o| o.is_ok()).count();
                        }
                    }
                }
                let _ = s.write_all(&encode(&Envelope {
                    seq: 0,
                    body: Some(envelope::Body::HandshakeAck(soxbot_protocol::v1::HandshakeAck {
                        degraded: false,
                        reason: String::new(),
                        runtime_id: "fake".into(),
                        capabilities: vec!["protocol.v1".into()],
                    })),
                }));
                let _ = s.write_all(&encode(&Envelope {
                    seq: 1,
                    body: Some(envelope::Body::DebugTasks(soxbot_protocol::v1::DebugTasks {
                        run_id: "r1".into(),
                    })),
                }));
            }
        });
        let out = tell_peer(&sock_t, "tui:odd", "hi");
        match out {
            TellOutcome::Rejected { code, detail } => {
                assert_eq!(code, -1);
                assert!(detail.contains("意外应答"), "{detail}");
            }
            other => panic!("期望 Rejected,得到 {other:?}"),
        }
        let _ = h.join();
    }

    /// 起一个注入 ask/handover 执行核的 serve（独立线程 + 独立 runtime——客户端是
    /// std 阻塞面不能与 serve 同 runtime）。
    fn spawn_serve_exec(
        sock: &std::path::Path,
        exec: std::sync::Arc<crate::server::IntercomExecutor>,
    ) -> (std::thread::JoinHandle<()>, tokio::sync::watch::Sender<bool>) {
        let (tx, rx) = tokio::sync::watch::channel(false);
        let sock_t = sock.to_path_buf();
        let h = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("rt");
            let _ = rt.block_on(crate::server::serve_until_shared(
                sock_t,
                std::sync::Arc::new(crate::server::ServerIdentity::m1a("ic-exec")),
                std::sync::Arc::new(crate::queue::RunGate::new(&crate::config::ConcurrencyConfig {
                    max_concurrent_runs: 1,
                    per_session_max: 1,
                    queue_policy: crate::config::QueuePolicy::Fifo,
                })),
                std::sync::Arc::new(crate::cancel::CancelRegistry::new()),
                std::sync::Arc::new(crate::dispatch::EventBus::new()),
                std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new())),
                Some(exec),
                rx,
            ));
        });
        (h, tx)
    }

    /// **ADR-033 M3 slice 2**：`ask_peer` 真 e2e——握手（声明 intercom.ask 能力）→
    /// RunAsk → 注入执行核应答 AskReply；ok/answer 全链路透传。
    #[test]
    fn m3s2_ask_peer_e2e_with_executor() {
        let dir = tmp_root();
        let rt_dir = dir.path().join("runtime");
        std::fs::create_dir_all(&rt_dir).expect("mkdir");
        let sock = rt_dir.join("ask-e2e.sock");
        let exec = |kind: crate::server::IntercomKind, peer: &str, body: &str| {
            assert!(matches!(kind, crate::server::IntercomKind::Ask));
            Ok(format!("answered[{peer}]:{body}"))
        };
        let (h, tx) = spawn_serve_exec(&sock, std::sync::Arc::new(exec));
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        let out = ask_peer(&sock, "tui:ask", "sess-a", "帮我看看这个方案");
        match out {
            AskOutcome::Answered { ok, answer } => {
                assert!(ok);
                assert_eq!(answer, "answered[sess-a]:帮我看看这个方案");
            }
            other => panic!("期望 Answered,得到 {other:?}"),
        }
        let _ = tx.send(true);
        let _ = h.join();
    }

    /// **ADR-033 M3 slice 2**：`handover_to_peer` 真 e2e——RunHandover → 执行核 Err
    /// ⇒ AskReply(ok=false) 三态 Answered{ok:false}（对端拒绝是**应答**而非失联，
    /// 文案面归调用方区分）。
    #[test]
    fn m3s2_handover_peer_err_is_answered_false() {
        let dir = tmp_root();
        let rt_dir = dir.path().join("runtime");
        std::fs::create_dir_all(&rt_dir).expect("mkdir");
        let sock = rt_dir.join("ho-e2e.sock");
        let exec = |_kind: crate::server::IntercomKind, peer: &str, _body: &str| {
            Err(format!("对端 {peer} 承接失败:advisor 未配置"))
        };
        let (h, tx) = spawn_serve_exec(&sock, std::sync::Arc::new(exec));
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        let out = handover_to_peer(&sock, "tui:ho", "sess-b", "移交载荷");
        match out {
            AskOutcome::Answered { ok, answer } => {
                assert!(!ok, "执行核 Err ⇒ ok=false");
                assert!(answer.contains("承接失败"), "{answer}");
            }
            other => panic!("期望 Answered{{ok:false}},得到 {other:?}"),
        }
        let _ = tx.send(true);
        let _ = h.join();
    }

    /// **ADR-033 M3 slice 2**：对端回非预期 body（DebugTasks）⇒ `Rejected{code:-1,
    /// 意外应答}` 臂（与 tell_peer 同款钉板——rpc_peer 共用骨架的兜底臂）。
    #[test]
    fn m3s2_ask_peer_unexpected_body_is_rejected() {
        use soxbot_protocol::frame::{encode, FrameDecoder};
        use soxbot_protocol::v1::{envelope, Envelope};
        let dir = tmp_root();
        let sock = dir.path().join("ask-odd.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).expect("bind");
        let sock_t = sock.clone();
        let h = std::thread::spawn(move || {
            use std::io::{Read, Write};
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut buf = [0u8; 8192];
                let mut dec = soxbot_protocol::frame::FrameDecoder::new();
                let mut got = 0usize;
                while got < 2 {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            got += dec.feed(&buf[..n]).into_iter().filter(|o| o.is_ok()).count();
                        }
                    }
                }
                let _ = s.write_all(&encode(&Envelope {
                    seq: 0,
                    body: Some(envelope::Body::HandshakeAck(soxbot_protocol::v1::HandshakeAck {
                        degraded: false,
                        reason: String::new(),
                        runtime_id: "fake".into(),
                        capabilities: vec!["protocol.v1".into()],
                    })),
                }));
                let _ = s.write_all(&encode(&Envelope {
                    seq: 1,
                    body: Some(envelope::Body::DebugTasks(soxbot_protocol::v1::DebugTasks {
                        run_id: "r1".into(),
                    })),
                }));
            }
        });
        let out = ask_peer(&sock_t, "tui:odd", "sess-a", "问");
        match out {
            AskOutcome::Rejected { code, detail } => {
                assert_eq!(code, -1);
                assert!(detail.contains("意外应答"), "{detail}");
            }
            other => panic!("期望 Rejected,得到 {other:?}"),
        }
        let _ = h.join();
    }

    /// **ADR-033 M3 slice 2**：对端接受连接但立即关 ⇒ 写入失败/无应答两臂同属
    /// `Unreachable`（EOF 竞态口径——与 tell_peer EOF 钉板同判据）。
    #[test]
    fn m3s2_ask_peer_eof_is_unreachable() {
        let dir = tmp_root();
        let sock = dir.path().join("ask-eof.sock");
        let listener = std::os::unix::net::UnixListener::bind(&sock).expect("bind");
        let h = std::thread::spawn(move || {
            if let Ok((s, _)) = listener.accept() {
                drop(s);
            }
        });
        let out = ask_peer(&sock, "tui:eof", "sess-a", "问");
        match out {
            AskOutcome::Unreachable { reason } => {
                assert!(
                    reason.contains("无应答") || reason.contains("写入失败"),
                    "EOF ⇒ Unreachable 口径: {reason}"
                );
            }
            other => panic!("期望 Unreachable,得到 {other:?}"),
        }
        let _ = h.join();
    }

    /// **ADR-033 M3 slice 2**：对端拒收（执行核未注入 ⇒ UNSUPPORTED）⇒ 客户端
    /// `Rejected` 态（Error 帧路径——三态的第二臂，与 Answered 区分）。
    #[test]
    fn m3s2_ask_peer_rejected_when_peer_has_no_executor() {
        let dir = tmp_root();
        let rt_dir = dir.path().join("runtime");
        std::fs::create_dir_all(&rt_dir).expect("mkdir");
        let sock = rt_dir.join("ask-rej.sock");
        let (h, tx) = spawn_serve(&sock); // 无执行核（None）
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(sock.exists(), "serve 应已 bind");
        let out = ask_peer(&sock, "tui:rej", "sess-a", "问");
        match out {
            AskOutcome::Rejected { code, detail } => {
                assert_eq!(code, soxbot_protocol::v1::ErrorCode::Unsupported as i32);
                assert!(!detail.is_empty());
            }
            other => panic!("期望 Rejected,得到 {other:?}"),
        }
        let _ = tx.send(true);
        let _ = h.join();
    }
}
