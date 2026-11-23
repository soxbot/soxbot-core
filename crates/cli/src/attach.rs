//! #194 CLI-8 T2/T3：attach 客户端（`-p` 面经 daemon 跑 Run）。
//!
//! 设计（草案 §4）：同步 `std::os::unix::net::UnixStream`（cli 零新依赖、不引 tokio）+
//! 读线程消费事件流、主线程发请求；协议面复用 `soxbot_protocol`（握手 / 帧编解码 /
//! envelope）——零 IDL 新增。
//!
//! 事件呈现（roadmap R2 口径）：直通打印（`TextDelta` 原样 stdout、工具/审批/状态行
//! stderr），M7 才入 TUI。审批闭环：`ApprovalRequested` 下行 → 提示 → `ApprovalAnswer`
//! 上行；连接死亡 ⇒ 不再应答（服务端 `deny_all` 断线清扫兜底，T12-T4 语义）。
//!
//! cwd 语义（草案「不做」边界）：首版 daemon 单工作区，客户端不传递本地 cwd——诚实留痕。

use std::io::{BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver};

use soxbot_protocol::frame::{self, FrameDecoder};
use soxbot_protocol::v1::{self, ApprovalAnswer, ApprovalDecision, Handshake, RunStart, SessionCreate, SessionGet, SessionList};
use soxbot_protocol::v1::envelope::Body;

/// 事件通道载荷：读线程解出的下行帧。
enum DownEvent {
    Frame(Box<v1::Envelope>),
    Eof(String),
}

/// attach 客户端（一次会话一个实例；非 Send 约束在单线程使用面内自洽）。
pub struct AttachClient {
    stream: UnixStream,
    /// 读线程持有流副本；主线程负责发请求。
    events: Receiver<DownEvent>,
    out_seq: u64,
}

impl AttachClient {
    /// 连接 + 握手。`url` 为 `None` ⇒ RuntimePaths 缺省 socket。
    pub fn connect(socket: &std::path::Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket)
            .map_err(|e| format!("connect {}: {e}", socket.display()))?;
        stream
            .set_nonblocking(false)
            .map_err(|e| e.to_string())?;
        let dup = stream.try_clone().map_err(|e| e.to_string())?;

        let (tx, rx) = mpsc::channel();
        let reader = BufReader::new(dup);
        std::thread::spawn(move || run_reader(reader, tx));

        let mut client = Self {
            stream,
            events: rx,
            out_seq: 0,
        };
        client.handshake()?;
        Ok(client)
    }

    fn handshake(&mut self) -> Result<(), String> {
        self.out_seq += 1;
        let hs = v1::Envelope {
            seq: 0, // 客户端请求面 seq 从 1 起（服务端 SeqCheck 容忍首请求 1）
            body: Some(Body::Handshake(Handshake {
                protocol_version: "1.0".to_string(),
                capabilities: vec!["protocol.v1".to_string(), "session".to_string(), "run.queue".to_string()],
                client_id: "soxbot-cli-attach".to_string(),
            })),
        };
        self.send_frame(&hs)
    }

    fn send_frame(&mut self, env: &v1::Envelope) -> Result<(), String> {
        let bytes = frame::encode(env);
        self.stream
            .write_all(&bytes)
            .map_err(|e| format!("write: {e}"))?;
        self.stream.flush().map_err(|e| format!("flush: {e}"))
    }

    fn request(&mut self, body: Body) -> Result<v1::Envelope, String> {
        self.out_seq += 1;
        let env = v1::Envelope {
            seq: self.out_seq,
            body: Some(body),
        };
        self.send_frame(&env)?;
        // 应答帧：读线程转发的下一个 RPC 应答（事件与应答共用通道，按 body 分流）。
        loop {
            match self.events.recv() {
                Ok(DownEvent::Frame(env)) => {
                    if is_rpc_reply(&env) {
                        return Ok(*env);
                    }
                    // 事件帧早于应答到达（如 run_state_changed）⇒ 本轮忽略（终态由调用面消费）。
                }
                Ok(DownEvent::Eof(msg)) => return Err(msg),
                Err(_) => return Err("reader closed".to_string()),
            }
        }
    }

    /// 建会话（或恢复既有），返回 `session_id`。
    pub fn session_create(&mut self, title: &str) -> Result<String, String> {
        let reply = self.request(Body::SessionCreate(SessionCreate {
            session_id: String::new(),
            title: title.to_string(),
        }))?;
        session_id_of(&reply).ok_or_else(|| format!("session.create reply lacked meta: {reply:?}"))
    }

    pub fn session_get(&mut self, session_id: &str) -> Result<Option<String>, String> {
        let reply = self.request(Body::SessionGet(SessionGet {
            session_id: session_id.to_string(),
        }))?;
        Ok(session_id_of(&reply))
    }

    /// **#195 M7 T1**：SessionList 真实往返——连接验证（不只握手成功，服务端路由面也要应答）。
    pub fn session_list(&mut self) -> Result<Vec<String>, String> {
        let reply = self.request(Body::SessionList(SessionList {
            include_archived: false,
        }))?;
        match reply.body {
            Some(Body::SessionMetaPage(page)) => Ok(page
                .items
                .iter()
                .map(|m| m.session_id.clone())
                .collect()),
            other => Err(format!("session.list reply unexpected body: {other:?}")),
        }
    }

    /// 跑一轮 Run：发 RunStart，随后泵事件流直至终态。
    ///
    /// 返回 `Ok(summary)`（终态 succeeded）或 `Err(原因)`（failed/cancelled/断线）。
    pub fn run(&mut self, session_id: &str, goal: &str) -> Result<String, String> {
        self.out_seq += 1;
        let env = v1::Envelope {
            seq: self.out_seq,
            body: Some(Body::RunStart(RunStart {
                goal: goal.to_string(),
                session_id: session_id.to_string(),
                orchestration: None,
            })),
        };
        self.send_frame(&env)?;

        // 事件泵：终态（succeeded/failed/cancelled）⇒ 结束；审批问询 ⇒ 提示并应答。
        loop {
            match self.events.recv() {
                Ok(DownEvent::Frame(env)) => {
                    let Some(body) = env.body.as_ref() else { continue };
                    match body {
                        Body::RunStateChanged(st) => match st.status() {
                            v1::RunStatus::Succeeded => return Ok(st.detail.clone()),
                            v1::RunStatus::Failed => {
                                return Err(if st.detail.is_empty() {
                                    "run failed".to_string()
                                } else {
                                    st.detail.clone()
                                })
                            }
                            v1::RunStatus::Cancelled => return Err("cancelled".to_string()),
                            _ => {}
                        },
                        Body::SessionMessageDelta(d) => {
                            print!("{}", d.text);
                            use std::io::Write as _;
                            let _ = std::io::stdout().flush();
                        }
                        Body::ToolCallStarted(t) => {
                            eprintln!("[tool] {}", t.tool);
                        }
                        Body::ToolCallFinished(_) => {}
                        Body::ApprovalRequested(a) => {
                            let answer = prompt_approval(&a.tool, &a.summary);
                            let decision = match answer {
                                soxbot_core::tools::approval::PromptAnswer::AllowOnce => {
                                    ApprovalDecision::Allow
                                }
                                soxbot_core::tools::approval::PromptAnswer::AlwaysAllow => {
                                    ApprovalDecision::AllowSession
                                }
                                soxbot_core::tools::approval::PromptAnswer::Deny => {
                                    ApprovalDecision::Deny
                                }
                            };
                            self.out_seq += 1;
                            let ans = v1::Envelope {
                                seq: self.out_seq,
                                body: Some(Body::ApprovalAnswer(ApprovalAnswer {
                                    approval_id: a.approval_id.clone(),
                                    decision: decision as i32,
                                })),
                            };
                            if let Err(e) = self.send_frame(&ans) {
                                eprintln!("soxbot attach: answer send failed: {e}");
                            }
                        }
                        _ => {}
                    }
                }
                Ok(DownEvent::Eof(msg)) => return Err(msg),
                Err(_) => return Err("reader closed".to_string()),
            }
        }
    }
}

/// 读线程主循环：解帧 → 转发；EOF/错误 ⇒ 终止通道（主线程侧以 Eof 收口）。
fn run_reader(
    mut reader: BufReader<UnixStream>,
    tx: mpsc::Sender<DownEvent>,
) {
    let mut decoder = FrameDecoder::new();
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                let _ = tx.send(DownEvent::Eof("daemon closed connection".to_string()));
                return;
            }
            Ok(n) => {
                for out in decoder.feed(&buf[..n]) {
                    match out {
                        Ok(env) => {
                            if tx.send(DownEvent::Frame(Box::new(env))).is_err() {
                                return;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(DownEvent::Eof(format!("frame: {e:?}")));
                            return;
                        }
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(DownEvent::Eof(format!("read: {e}")));
                return;
            }
        }
    }
}

/// RPC 应答判定：服务端对请求面的 error / session meta / debug 计数等应答体。
fn is_rpc_reply(env: &v1::Envelope) -> bool {
    matches!(
        env.body.as_ref(),
        Some(
            Body::Error(_)
                | Body::SessionMetaInfo(_)
                | Body::SessionMetaPage(_)
                | Body::DebugTasks(_)
                | Body::BudgetUpdated(_)
        )
    )
}

fn session_id_of(env: &v1::Envelope) -> Option<String> {
    match env.body.as_ref() {
        Some(Body::SessionMetaInfo(m)) => Some(m.session_id.clone()),
        _ => None,
    }
}

/// 审批提示（stderr 提问 + stdin 读一行；EOF ⇒ Deny fail-closed）。
fn prompt_approval(tool: &str, summary: &str) -> soxbot_core::tools::approval::PromptAnswer {
    use std::io::BufRead as _;
    eprintln!("approve? [{tool}] {summary} (y/a/n)");
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => soxbot_core::tools::approval::PromptAnswer::Deny,
        Ok(_) => match line.trim() {
            "a" => soxbot_core::tools::approval::PromptAnswer::AlwaysAllow,
            "n" | "" => soxbot_core::tools::approval::PromptAnswer::Deny,
            _ => soxbot_core::tools::approval::PromptAnswer::AllowOnce,
        },
    }
}

/// `RuntimeAttachMode` 的连接判定（AC-1 旗面语义，纯函数可单测）。
pub enum AttachDecision {
    /// 连接缺省 socket。
    AttachDefault,
    /// 连接显式 url（socket 路径或 host:port——首版只支持 unix socket 路径）。
    AttachUrl(String),
    /// 先 spawn 子进程 daemon，等 socket 就绪后转 attach（#194 T3）。
    SpawnDaemon,
    /// 走既有本地路径（`auto` 且 socket 不可达）。
    Local,
}

/// `auto` ⇒ socket 可达才 attach；`attach` ⇒ 不可达由调用方 fail-loud；
/// `spawn` ⇒ 由调用方先起 daemon 再 attach（T3）。
#[must_use]
pub fn decide(socket_exists: bool, mode: crate::args::RuntimeAttachMode, url: Option<&str>) -> AttachDecision {
    match (mode, url) {
        (crate::args::RuntimeAttachMode::Auto, _) if socket_exists => AttachDecision::AttachDefault,
        (crate::args::RuntimeAttachMode::Auto, _) => AttachDecision::Local,
        (crate::args::RuntimeAttachMode::Spawn, _) => AttachDecision::SpawnDaemon,
        (_, Some(u)) => AttachDecision::AttachUrl(u.to_string()),
        (_, None) => AttachDecision::AttachDefault,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::RuntimeAttachMode;

    /// TC-DRC-AC1-1：旗面语义矩阵（AC-1）。
    #[test]
    fn decide_matrix() {
        // auto：socket 可达 ⇒ attach；不可达 ⇒ 本地（零配置不变）。
        assert!(matches!(
            decide(true, RuntimeAttachMode::Auto, None),
            AttachDecision::AttachDefault
        ));
        assert!(matches!(
            decide(false, RuntimeAttachMode::Auto, None),
            AttachDecision::Local
        ));
        // attach：无论可达与否都要求 attach（不可达由调用方 fail-loud）。
        assert!(matches!(
            decide(false, RuntimeAttachMode::Attach, None),
            AttachDecision::AttachDefault
        ));
        // 显式 url ⇒ AttachUrl。
        assert!(matches!(
            decide(true, RuntimeAttachMode::Attach, Some("/tmp/s.sock")),
            AttachDecision::AttachUrl(_)
        ));
        // spawn：无论 socket 是否存在都显式起子进程（TC-DRC-AC1-2）。
        assert!(matches!(
            decide(false, RuntimeAttachMode::Spawn, None),
            AttachDecision::SpawnDaemon
        ));
        assert!(matches!(
            decide(true, RuntimeAttachMode::Spawn, None),
            AttachDecision::SpawnDaemon
        ));
    }

    /// TC-DRC-AC4-1：`auto` 缺省且 socket 不可达 ⇒ 本地路径（AC-4 零配置不变）。
    #[test]
    fn auto_unreachable_is_local() {
        assert!(matches!(
            decide(false, RuntimeAttachMode::Auto, None),
            AttachDecision::Local
        ));
    }
}
