//! #194 CLI-8 T2/T3：attach 客户端（`-p` 面经 daemon 跑 Run）。
//!
//! 设计（草案 §4）：同步传输流（cli 零新依赖、不引 tokio）——**#223 M1/T1** 起
//! 经 [`soxbot_runtime::transport`] 取得（Unix = `UnixStream`，平台差异收在那一处）+
//! 读线程消费事件流、主线程发请求；协议面复用 `soxbot_protocol`（握手 / 帧编解码 /
//! envelope）——零 IDL 新增。
//!
//! 事件呈现（roadmap R2 口径）：直通打印（`TextDelta` 原样 stdout、工具/审批/状态行
//! stderr），M7 才入 TUI。审批闭环：`ApprovalRequested` 下行 → 提示 → `ApprovalAnswer`
//! 上行；连接死亡 ⇒ 不再应答（服务端 `deny_all` 断线清扫兜底，T12-T4 语义）。
//!
//! cwd 语义（草案「不做」边界）：首版 daemon 单工作区，客户端不传递本地 cwd——诚实留痕。

use std::io::{BufReader, Read, Write};
use std::sync::mpsc::{self, Receiver};

use soxbot_protocol::frame::{self, FrameDecoder};
use soxbot_protocol::v1::envelope::Body;
use soxbot_protocol::v1::{
    self, ApprovalAnswer, ApprovalDecision, Handshake, RunStart, SessionCreate, SessionGet,
    SessionList,
};

/// 事件通道载荷：读线程解出的下行帧。
enum DownEvent {
    Frame(Box<v1::Envelope>),
    Eof(String),
}

/// attach 客户端（一次会话一个实例；非 Send 约束在单线程使用面内自洽）。
pub struct AttachClient {
    stream: soxbot_runtime::transport::SyncStream,
    /// 读线程持有流副本；主线程负责发请求。
    events: Receiver<DownEvent>,
    out_seq: u64,
}

impl AttachClient {
    /// 连接 + 握手。`url` 为 `None` ⇒ RuntimePaths 缺省 socket。
    pub fn connect(socket: &std::path::Path) -> Result<Self, String> {
        let stream = soxbot_runtime::transport::connect(socket)
            .map_err(|e| format!("connect {}: {e}", socket.display()))?;
        stream.set_nonblocking(false).map_err(|e| e.to_string())?;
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
                capabilities: vec![
                    "protocol.v1".to_string(),
                    "session".to_string(),
                    "run.queue".to_string(),
                ],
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

    /// **#232 AC-7**：`EventsResume` —— 断线后按 `since_seq` 补齐历史事件。
    ///
    /// 返回 `(replayed, last_seq, gap_from)`：
    /// * `replayed` 按 seq 升序（服务端已盖章，客户端按单调校验）；
    /// * `last_seq` = 服务端当前末序号（实时流衔接起点 = `last_seq + 1`）；
    /// * `gap_from != 0` ⇒ **fail-closed 缺口**（请求起点已滑出历史窗口，`replayed` 为空）
    ///   —— 调用方必须显式处理（不能当「没有事件」）。
    ///
    /// # Errors
    /// 写失败 / 对端回 `Error`（**旧服务端**会回 UNSUPPORTED；本仓服务端自 #193 T12-T3 已实现，
    /// 协议层路由结论自 ADR-158 起为 `Accepted`）。
    pub fn events_resume(
        &mut self,
        since_seq: u64,
    ) -> Result<(Vec<v1::Envelope>, u64, u64), String> {
        let reply = self.request(Body::EventsResume(v1::EventsResume { since_seq }))?;
        match reply.body {
            Some(Body::EventsResumed(r)) => Ok((r.replayed, r.last_seq, r.gap_from)),
            Some(Body::Error(e)) => Err(format!(
                "events.resume rejected: {} {}",
                e.message, e.detail
            )),
            other => Err(format!("events.resume reply unexpected body: {other:?}")),
        }
    }

    /// 建会话（或恢复既有），返回 `session_id`。
    pub fn session_create(&mut self, title: &str) -> Result<String, String> {
        self.session_create_in(title, "")
    }

    /// **#232 M4（wire 补宽）**：建会话并**指定工作区**（`cwd` 空串 = 未指定 ⇒ 服务端
    /// 默认 = daemon 的 workspace）。
    ///
    /// 用途：TUI 在协议模式下建会话时传**它自己的 cwd**（`scope_key` 口径的值），
    /// 这样跨 cwd 的 TUI 也能把会话建到自己的 scope 里（`-c` 才找得到）。
    pub fn session_create_in(&mut self, title: &str, cwd: &str) -> Result<String, String> {
        let reply = self.request(Body::SessionCreate(SessionCreate {
            session_id: String::new(),
            title: title.to_string(),
            cwd: cwd.to_string(),
        }))?;
        session_id_of(&reply).ok_or_else(|| format!("session.create reply lacked meta: {reply:?}"))
    }

    pub fn session_get(&mut self, session_id: &str) -> Result<Option<String>, String> {
        let reply = self.request(Body::SessionGet(SessionGet {
            session_id: session_id.to_string(),
        }))?;
        Ok(session_id_of(&reply))
    }

    /// **#195 M7 T3**：审批应答上行（AC-4）——从 [`AttachWatch::answer`] 使用。
    pub(crate) fn next_seq(&mut self) -> u64 {
        self.out_seq += 1;
        self.out_seq
    }

    pub(crate) fn send_frame_pub(&mut self, env: &v1::Envelope) -> Result<(), String> {
        self.send_frame(env)
    }

    /// **#195 M7 T1**：SessionList 真实往返——连接验证（不只握手成功，服务端路由面也要应答）。
    pub fn session_list(&mut self) -> Result<Vec<String>, String> {
        let reply = self.request(Body::SessionList(SessionList {
            include_archived: false,
        }))?;
        match reply.body {
            Some(Body::SessionMetaPage(page)) => {
                Ok(page.items.iter().map(|m| m.session_id.clone()).collect())
            }
            other => Err(format!("session.list reply unexpected body: {other:?}")),
        }
    }

    /// **#195 M7 T2**：非阻塞取下行事件帧（TUI 主循环 16ms 轮询消费）。
    ///
    /// `Ok(None)` = 暂无事件；`Err` = 读线程 EOF（daemon 断开——AC-5 收口路径）。
    /// 应答帧不在此返回（`request()` 的私有消费面）——监看态下不发请求，
    /// 通道内只会出现事件帧与 EOF。
    pub fn try_recv_event(&mut self) -> Result<Option<v1::Envelope>, String> {
        match self.events.try_recv() {
            Ok(DownEvent::Frame(env)) => Ok(Some(*env)),
            Ok(DownEvent::Eof(msg)) => Err(msg),
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(None),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("reader closed".to_string()),
        }
    }

    /// **#232 M4**：发 `RunStart`（异步受理——终态/事件经事件流回来，不走 `request`）。
    ///
    /// 与 [`AttachClient::run`] 的差别：`run` 是 `-p` 面的「发+泵+等终态」一体式；
    /// 本方法只发，泵由调用方（[`crate::protocol_runner::run_via_protocol`]）掌管，
    /// 因为它要把 `on_event` 喂给 TUI 而不是打印到 stdout。
    ///
    /// # Errors
    /// 写失败（连接断）/ 服务端回 `Error`（空 goal / 空 session / 未知会话）。
    pub fn send_run_start(&mut self, goal: &str, session_id: &str) -> Result<(), String> {
        self.out_seq += 1;
        let env = v1::Envelope {
            seq: self.out_seq,
            body: Some(Body::RunStart(RunStart {
                goal: goal.to_string(),
                session_id: session_id.to_string(),
                orchestration: None,
            })),
        };
        self.send_frame(&env)
    }

    /// **#232 M4**：上行 `ApprovalAnswer`（协议 runner 的审批闭环）。
    ///
    /// # Errors
    /// 写失败。
    pub fn send_approval_answer(
        &mut self,
        approval_id: &str,
        answer: soxbot_core::tools::approval::PromptAnswer,
    ) -> Result<(), String> {
        self.out_seq += 1;
        let env = v1::Envelope {
            seq: self.out_seq,
            body: Some(Body::ApprovalAnswer(ApprovalAnswer {
                approval_id: approval_id.to_string(),
                decision: wire_decision(answer) as i32,
            })),
        };
        self.send_frame(&env)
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
                    let Some(body) = env.body.as_ref() else {
                        continue;
                    };
                    match body {
                        Body::RunStateChanged(st) => match st.status() {
                            v1::RunStatus::Succeeded => return Ok(st.detail.clone()),
                            v1::RunStatus::Failed => {
                                return Err(if st.detail.is_empty() {
                                    "run failed".to_string()
                                } else {
                                    st.detail.clone()
                                });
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
                            let decision = wire_decision(answer);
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
    mut reader: BufReader<soxbot_runtime::transport::SyncStream>,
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
///
/// **`BudgetUpdated` 不在其中**（#232 AC-7 实测发现）：它是**服务端→客户端的事件**
/// （`negotiate::route_request` 的服务端方向臂），与 `SessionMessageDelta` /
/// `RunStateChanged` 同类。此前把它列在这里 ⇒ `request()` 会把它误当应答返回
/// （实测：重开的客户端 `EventsResume` 请求被一帧 `BudgetUpdated` 截胡，
/// 应答体 `unexpected body` 报错）。方向真源是 `negotiate.rs`，此处与之对齐。
fn is_rpc_reply(env: &v1::Envelope) -> bool {
    matches!(
        env.body.as_ref(),
        Some(
            Body::Error(_)
                | Body::SessionMetaInfo(_)
                | Body::SessionMetaPage(_)
                | Body::DebugTasks(_)
                // **#232 AC-7**：`EventsResume` 的应答体（历史回放批次）——它也是请求-响应面。
                | Body::EventsResumed(_)
                // **#232 M2**：协议补宽的应答体（此前未列 ⇒ `request()` 会把它们当事件丢弃
                // ⇒ 那些请求会永远等不到应答）。
                | Body::ConfigValue(_)
                | Body::ModelsPage(_)
                | Body::SkillsPage(_)
                | Body::RolesPage(_)
                | Body::DoctorReport(_)
                | Body::SwitchApplied(_)
        )
    )
}

fn session_id_of(env: &v1::Envelope) -> Option<String> {
    match env.body.as_ref() {
        Some(Body::SessionMetaInfo(m)) => Some(m.session_id.clone()),
        _ => None,
    }
}

/// `PromptAnswer` → wire `ApprovalDecision`（**纯映射，单一真源**）。
///
/// 抽成纯函数的理由：`Timeout` 臂在 attach 面**不可达**（本地 `prompt_approval` 是
/// stdin 阻塞读，没有超时概念），若留在内联 match 里就永远不被覆盖、也无法断言
/// 它的语义是**刻意的**（而不是忘了处理）。
///
/// **S5 诚实边界**：wire 的 `ApprovalDecision` 只有三值，所以 `Timeout` 只能落到
/// `Deny`（fail-closed 方向正确）。要让它「distinct」必须在协议侧新增枚举值
/// ——那属发布门范围（改 wire 契约），本批不做；这里如实注明，不假装已区分。
fn wire_decision(answer: soxbot_core::tools::approval::PromptAnswer) -> ApprovalDecision {
    use soxbot_core::tools::approval::PromptAnswer as A;
    match answer {
        A::AllowOnce => ApprovalDecision::Allow,
        A::AlwaysAllow => ApprovalDecision::AllowSession,
        A::Deny | A::Timeout => ApprovalDecision::Deny,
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
pub fn decide(
    socket_exists: bool,
    mode: crate::args::RuntimeAttachMode,
    url: Option<&str>,
) -> AttachDecision {
    match (mode, url) {
        (crate::args::RuntimeAttachMode::Auto, _) if socket_exists => AttachDecision::AttachDefault,
        (crate::args::RuntimeAttachMode::Auto, _) => AttachDecision::Local,
        (crate::args::RuntimeAttachMode::Spawn, _) => AttachDecision::SpawnDaemon,
        (_, Some(u)) => AttachDecision::AttachUrl(u.to_string()),
        (_, None) => AttachDecision::AttachDefault,
    }
}

// ---------------------------------------------------------------------------
// **#195 M7 T2**：监看面（事件投影 + 监看态持有）
// ---------------------------------------------------------------------------

/// 监看事件投影：daemon 下行事件 → TUI 转录行（`[attach]` 前缀区分监看流与本地流）。
///
/// 投影纪律（草案 §4 + 诚实降级）：
/// - delta 非 done ⇒ 追加片段；done ⇒ 空行收口（监看流消息边界）；
/// - tool 开始/结束 ⇒ 单行快照（含 duration_ms）；审批 ⇒ 提示行（应答回流属 T3）；
/// - Run 状态变化 ⇒ 状态行（`RunStatus` 渲染取 i18n 面之外的裸状态名——监看流是
///   观察面不是执行面，保持 wire 值原样）；
/// - 未知 Body 变体与 RPC 应答体 ⇒ `None`（不投影——诚实跳过，不伪造语义）。
#[must_use]
pub fn project_watch_line(env: &v1::Envelope) -> Option<String> {
    const P: &str = "[attach] ";
    match env.body.as_ref()? {
        Body::SessionMessageDelta(d) => {
            if d.done {
                // wire 恒 zh（投影面无 lang 通道，对齐 intercom 判例）。
                Some(format!(
                    "{P}{}",
                    soxbot_core::i18n::Key::CliAttachMsgEnd.get(soxbot_core::i18n::Lang::Zh)
                ))
            } else if d.text.is_empty() {
                None
            } else {
                Some(format!("{P}{}", d.text))
            }
        }
        Body::ToolCallStarted(t) => Some(format!("{P}⚙ {} …\n", t.tool)),
        Body::ToolCallFinished(t) => {
            let base = format!("{P}⚙ {} ", t.call_id);
            if t.ok {
                Some(format!("{base}✓ ({}ms)\n", t.duration_ms))
            } else {
                Some(format!("{base}✘ {}\n", t.error))
            }
        }
        Body::ApprovalRequested(a) => Some(format!("{P}? [{}] {}\n", a.tool, a.summary)),
        Body::RunStateChanged(s) => Some(format!(
            "{P}▶ run {}: {:?}{}\n",
            s.run_id,
            s.status,
            if s.detail.is_empty() {
                String::new()
            } else {
                format!(" — {}", s.detail)
            }
        )),
        _ => None,
    }
}

/// 监看态下行事件（TUI 消费面）：转录行 / 审批问询（AC-4 TUI 应答回流）。
pub enum WatchEvent {
    /// 投影转录行（`[attach]` 前缀）。
    Line(String),
    /// 审批问询——TUI 弹应答 UI，经 [`AttachWatch::answer`] 回流裁决。
    Approval {
        approval_id: String,
        tool: String,
        summary: String,
    },
}

/// 监看态持有（TUI 主循环状态字段；草案 §4「状态持有」）。
///
/// 生命周期：`/attach` 成功 ⇒ `Some(Self)`；`/detach` 与断线收口共用 [`Self::take`]
/// 清理路径（AC-3/AC-5 同一路径）。client 内置读线程持续解帧——TUI 主循环 16ms
/// 轮询 [`Self::drain`] 非阻塞排空投影行（比独立泵线程更简：无第二线程、无 stop 信号）。
pub struct AttachWatch {
    client: AttachClient,
}

impl AttachWatch {
    /// 进入监看态：连接（握手）+ SessionList 验证（T1 同款连接成立判定）。
    ///
    /// # Errors
    /// 连接失败 / 握手失败 / 路由面无应答 ⇒ 原样冒泡（fail-loud，AC-1）。
    pub fn enter(socket: &std::path::Path) -> Result<Self, String> {
        let mut client = AttachClient::connect(socket)?;
        client.session_list()?;
        Ok(Self { client })
    }

    /// 非阻塞排空：读线程解出的下行帧 → 结构化事件（转录行 / 审批问询）。
    ///
    /// EOF（daemon 断开）⇒ `Err(reason)`（调用方收口：提示 + 回本地视图，AC-5）。
    pub fn drain(&mut self) -> Result<Vec<WatchEvent>, String> {
        let mut events = Vec::new();
        loop {
            match self.client.try_recv_event() {
                Ok(Some(env)) => {
                    if let Some(body) = env.body.as_ref() {
                        match body {
                            Body::ApprovalRequested(a) => events.push(WatchEvent::Approval {
                                approval_id: a.approval_id.clone(),
                                tool: a.tool.clone(),
                                summary: a.summary.clone(),
                            }),
                            _ => {
                                if let Some(line) = project_watch_line(&env) {
                                    events.push(WatchEvent::Line(line));
                                }
                            }
                        }
                    }
                }
                Ok(None) => return Ok(events),
                Err(reason) => return Err(reason),
            }
        }
    }

    /// 审批应答上行（AC-4）：decision 映射复用 CLI 直连判例
    /// （Allow→Allow / AllowSession→AllowSession / Deny→Deny）。
    ///
    /// # Errors
    /// 发送失败 ⇒ `Err`（读线程随后 EOF ⇒ 调用方断线收口路径）。
    pub fn answer(&mut self, approval_id: &str, decision: ApprovalDecision) -> Result<(), String> {
        let env = v1::Envelope {
            seq: self.client.next_seq(),
            body: Some(Body::ApprovalAnswer(ApprovalAnswer {
                approval_id: approval_id.to_string(),
                decision: decision as i32,
            })),
        };
        self.client.send_frame_pub(&env)
    }

    /// 收口（`/detach` 与断线共用）：返回监看缓冲内的投影遗留（诊断用），
    /// 消费后丢弃 client（Drop 断连；daemon 侧 `deny_all` 清扫兜底 pending 审批）。
    pub fn take(self) -> Vec<String> {
        let _ = self;
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::RuntimeAttachMode;

    /// TC-AT-2-1（#195 M7 T2）：事件投影六族 —— delta 片段 / tool 起止 /
    /// 审批 / 状态变化；RPC 应答体与未知变体 ⇒ None（诚实跳过，不伪造）。
    #[test]
    fn project_watch_line_matrix() {
        use soxbot_protocol::v1::{
            ApprovalRequested, RunStateChanged, SessionMessageDelta, ToolCallFinished,
            ToolCallStarted,
        };
        let env = |body: Body| v1::Envelope {
            seq: 0,
            body: Some(body),
        };

        // delta 非 done ⇒ 前缀 + 片段原文（增量不吞）。
        let d = env(Body::SessionMessageDelta(SessionMessageDelta {
            session_id: "s".into(),
            run_id: "r".into(),
            message_id: "m".into(),
            text: "你好".into(),
            done: false,
        }));
        assert_eq!(project_watch_line(&d).unwrap(), "[attach] 你好");
        // delta done ⇒ 消息边界行（收口可见）。
        let d_done = env(Body::SessionMessageDelta(SessionMessageDelta {
            done: true,
            ..Default::default()
        }));
        assert!(project_watch_line(&d_done).unwrap().contains("消息结束"));
        // 空增量 ⇒ None（不产空行）。
        let d_empty = env(Body::SessionMessageDelta(SessionMessageDelta {
            done: false,
            ..Default::default()
        }));
        assert!(project_watch_line(&d_empty).is_none());

        // tool 开始 ⇒ 工具名行。
        let t = env(Body::ToolCallStarted(ToolCallStarted {
            run_id: "r".into(),
            call_id: "c1".into(),
            tool: "fs_read".into(),
            args_json: "{}".into(),
        }));
        assert!(project_watch_line(&t).unwrap().contains("fs_read"));

        // tool 结束 ok ⇒ ✓ + duration；失败 ⇒ ✘ + error（失败不吞）。
        let tf_ok = env(Body::ToolCallFinished(ToolCallFinished {
            call_id: "c1".into(),
            ok: true,
            result_json: "{}".into(),
            error: String::new(),
            duration_ms: 42,
        }));
        let line = project_watch_line(&tf_ok).unwrap();
        assert!(line.contains('✓') && line.contains("42"));
        let tf_err = env(Body::ToolCallFinished(ToolCallFinished {
            call_id: "c1".into(),
            ok: false,
            result_json: String::new(),
            error: "boom".into(),
            duration_ms: 1,
        }));
        assert!(project_watch_line(&tf_err).unwrap().contains("boom"));

        // 审批 ⇒ 提示行（含工具与摘要；应答回流属 T3，行内明示）。
        let a = env(Body::ApprovalRequested(ApprovalRequested {
            approval_id: "ap1".into(),
            run_id: "r".into(),
            tool: "bash".into(),
            summary: "rm -rf /tmp/x".into(),
        }));
        let line = project_watch_line(&a).unwrap();
        assert!(line.contains("bash") && line.contains("rm -rf"));

        // 状态变化 ⇒ 状态行（wire 值原样呈现——监看是观察面）。
        let s = env(Body::RunStateChanged(RunStateChanged {
            run_id: "r1".into(),
            status: 3,
            detail: "finished".into(),
        }));
        let line = project_watch_line(&s).unwrap();
        assert!(line.contains("r1") && line.contains("finished"));

        // RPC 应答体（SessionMetaInfo）⇒ None（应答不进转录）。
        let meta = env(Body::SessionMetaInfo(Default::default()));
        assert!(project_watch_line(&meta).is_none());
        // 空 body ⇒ None（防御深面：不 panic）。
        assert!(project_watch_line(&v1::Envelope { seq: 0, body: None }).is_none());
    }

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

    /// **S5**：`PromptAnswer` → wire 的三值映射（四臂全测，含不可达臂的**刻意**语义）。
    ///
    /// 为何要测不可达臂：`Timeout` 在 attach 面不可达，但映射函数是**类型级**的——
    /// 将来若 attach 也加了超时，这里的语义必须已经是深思熟虑的（fail-closed），
    /// 而不是「碰巧落到某个臂」。本条钉死「它刻意落到 Deny」。
    #[test]
    fn s5_prompt_answer_to_wire_decision_matrix() {
        use soxbot_core::tools::approval::PromptAnswer as A;
        assert_eq!(wire_decision(A::AllowOnce), ApprovalDecision::Allow);
        assert_eq!(wire_decision(A::AlwaysAllow), ApprovalDecision::AllowSession);
        assert_eq!(wire_decision(A::Deny), ApprovalDecision::Deny);
        assert_eq!(
            wire_decision(A::Timeout),
            ApprovalDecision::Deny,
            "wire 无 Timeout 值 ⇒ 必须 fail-closed 落 Deny（不是 Allow）"
        );
    }

    /// **#232 AC-7**：`events_resume` 的客户端消费（此前**完全没有**）+ 缺口 fail-closed。
    ///
    /// 用假 daemon（std UnixListener）驱动：断言 `since_seq` 真的发上去了、
    /// 回放批次被原样返回、`gap_from != 0` 时调用方能看见（不当「没有事件」）。
    #[test]
    fn events_resume_returns_replayed_batch_and_exposes_gap() {
        use soxbot_protocol::frame::{FrameDecoder, encode};
        use std::io::{Read as _, Write as _};
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("fake.sock");
        let listener = UnixListener::bind(&sock).expect("bind");

        let daemon = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().expect("accept");
            let mut dec = FrameDecoder::new();
            let mut buf = [0u8; 4096];
            // **帧队列**：客户端把 Handshake 与 EventsResume 连续 write 时，两者常被
            // 合并成**一次 read**；旧写法「feed 后取第一帧就返回」会把后面的帧丢掉
            // ⇒ 假 daemon 永久等不到 EventsResume（并发时实测挂死 >60s）。
            let mut pending: std::collections::VecDeque<v1::Envelope> =
                std::collections::VecDeque::new();
            let mut read_one = |s: &mut std::os::unix::net::UnixStream,
                                dec: &mut FrameDecoder,
                                buf: &mut [u8],
                                pending: &mut std::collections::VecDeque<v1::Envelope>|
             -> Option<v1::Envelope> {
                loop {
                    if let Some(e) = pending.pop_front() {
                        return Some(e);
                    }
                    let n = s.read(buf).ok()?;
                    if n == 0 {
                        return None;
                    }
                    for out in dec.feed(&buf[..n]) {
                        if let Ok(e) = out {
                            pending.push_back(e);
                        }
                    }
                }
            };
            // 握手
            let _ = read_one(&mut s, &mut dec, &mut buf, &mut pending).expect("握手");
            let ack = v1::Envelope {
                seq: 0,
                body: Some(Body::HandshakeAck(v1::HandshakeAck {
                    degraded: false,
                    reason: String::new(),
                    runtime_id: "fake".into(),
                    capabilities: vec!["protocol.v1".into()],
                })),
            };
            s.write_all(&encode(&ack)).ok();
            s.flush().ok();
            // 收 EventsResume（断言 since_seq 真的发上来了）
            let er = read_one(&mut s, &mut dec, &mut buf, &mut pending).expect("EventsResume");
            let since = match er.body.as_ref() {
                Some(Body::EventsResume(r)) => r.since_seq,
                _ => 999,
            };
            // 回：一条回放事件 + last_seq/gap_from
            let reply = v1::Envelope {
                seq: 0,
                body: Some(Body::EventsResumed(v1::EventsResumed {
                    replayed: vec![v1::Envelope {
                        seq: 7,
                        body: Some(Body::SessionMessageDelta(v1::SessionMessageDelta {
                            text: "replayed".into(),
                            ..Default::default()
                        })),
                    }],
                    last_seq: 1,
                    gap_from: 0,
                })),
            };
            s.write_all(&encode(&reply)).ok();
            s.flush().ok();
            std::thread::sleep(std::time::Duration::from_millis(30));
            since
        });

        let mut c = AttachClient::connect(&sock).expect("connect");
        let (replayed, last_seq, gap_from) = c.events_resume(6).expect("events_resume");
        assert_eq!(replayed.len(), 1);
        assert_eq!(replayed[0].seq, 7, "回放帧号原样");
        assert_eq!(last_seq, 1);
        assert_eq!(gap_from, 0);
        let since = daemon.join().expect("join");
        assert_eq!(since, 6, "since_seq 必须真的发上去（不是写死 0）");
    }

    /// **#232 AC-7**：`EventsResumed` 必须被 `is_rpc_reply` 认作应答——否则
    /// `request()` 会把它当事件丢掉 ⇒ `events_resume` 永远等不到应答（挂死）。
    /// 同时 M2 的应答体也都要在（同一个坑）。
    #[test]
    fn is_rpc_reply_covers_events_resumed_and_m2_replies() {
        let e = |b: Body| v1::Envelope {
            seq: 0,
            body: Some(b),
        };
        assert!(is_rpc_reply(&e(Body::EventsResumed(v1::EventsResumed::default()))));
        for b in [
            Body::ConfigValue(v1::ConfigValue::default()),
            Body::ModelsPage(v1::ModelsPage::default()),
            Body::SkillsPage(v1::SkillsPage::default()),
            Body::RolesPage(v1::RolesPage::default()),
            Body::DoctorReport(v1::DoctorReport::default()),
            Body::SwitchApplied(v1::SwitchApplied::default()),
        ] {
            assert!(is_rpc_reply(&e(b)), "M2 应答体必须是 RPC 应答（否则 request 挂死）");
        }
    }

    /// **#232 AC-7 实测发现的真缺陷**：`BudgetUpdated` 是**服务端事件**（`negotiate.rs`
    /// 的服务端方向臂），不是 RPC 应答。此前它列在 `is_rpc_reply` 里 ⇒ `request()`
    /// 会把一帧 `BudgetUpdated` 当成"应答"返回 ⇒ **真正的应答永远等不到**。
    ///
    /// 这条是**反向对照**（钉住"事件不是应答"），与上一条（应答都在）互补：
    /// 只加应答不删事件 = 恒真，必须两侧都有。
    #[test]
    fn budget_updated_is_an_event_not_an_rpc_reply() {
        let e = |b: Body| v1::Envelope {
            seq: 0,
            body: Some(b),
        };
        assert!(
            !is_rpc_reply(&e(Body::BudgetUpdated(v1::BudgetUpdated::default()))),
            "BudgetUpdated 是服务端事件，不得被 request() 当应答吞掉"
        );
        // 同族的其余服务端事件也不得混进应答面（防"顺手多列"）。
        for b in [
            Body::SessionMessageDelta(v1::SessionMessageDelta::default()),
            Body::RunStateChanged(v1::RunStateChanged::default()),
            Body::ToolCallStarted(v1::ToolCallStarted::default()),
            Body::ApprovalRequested(v1::ApprovalRequested::default()),
            Body::Warning(v1::Warning::default()),
        ] {
            assert!(!is_rpc_reply(&e(b)), "服务端事件不得是 RPC 应答");
        }
    }
}
