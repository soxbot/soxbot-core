//! **#232 M4**：协议 runner 的反投影面——把 daemon 的 wire 事件流还原成 `RunEvent`，
//! 使 TUI 可以**作为协议客户端**跑一轮（执行核在 daemon 进程内）。
//!
//! # 为什么需要它
//!
//! TUI 的 runner 类型 [`crate::tui_session::RunFn`] 的契约是「喂 goal → 收一串
//! `RunEvent` → 返回 [`soxbot_runtime::run::RunOnceOutcome`]」。此前只有一个实现：
//! 进程内直调 `run_once_in_session`（ADR-002 第 3 条自此落不了地）。
//!
//! 本模块给同一个 `RunFn` 一个**协议实现**所需的反投影：
//!
//! ```text
//! TUI ──RunStart──▶ daemon ──(run_once_in_session)──▶ RunEvent 流
//!   ◀── Envelope seq 单调（TextDelta/ToolCall/Agent*/BackgroundTask*/…）──┘
//! ```
//!
//! # 判据的诚实边界（重要）
//!
//! **这不是无损还原**：`RunEvent` 有 40 个变体，而 wire 只承载其中一部分
//! （`RpcProjector` 的投影面）。**反投影只还原「能还原的那些」**——
//! 无 wire 对应的变体（`RoundStarted` / `Retrying` / `Notices` / …）在协议模式下
//! **不会到达 TUI**。`decode` 的返回是 `Option<RunEvent>`，`None` 就是这一类的诚实表达。
//!
//! 同理，`RunOnceOutcome` 的 `contract` / `model_text` / `effective_model` 在协议面
//! **没有对应载体**（`RunStateChanged.detail` 只有终态原因）——协议 runner 返回的
//! 是「尽力而为」的 outcome：`ok` / `session_id` 来自协议，其余为空串并在
//! `contract` 里写明「协议模式不提供交付契约正文」。**不伪造**。

use soxbot_protocol::v1;
use soxbot_protocol::v1::envelope::Body;
use soxbot_runtime::run::RunEvent;

/// wire → `RunEvent`：**能还原的才还原**（无对应 ⇒ `None`）。
///
/// 这是 [`crate::tui_session::RunFn`] 在协议模式下的事件来源。
#[must_use]
pub fn decode(env: &v1::Envelope) -> Option<RunEvent> {
    let body = env.body.as_ref()?;
    Some(match body {
        Body::SessionMessageDelta(d) => RunEvent::TextDelta(d.text.clone()),
        Body::ReasoningDelta(d) => RunEvent::ReasoningDelta(d.text.clone()),
        Body::ToolCallStarted(t) => RunEvent::ToolStarted {
            name: t.tool.clone(),
            // wire 侧是 JSON 文本（`ToolCallStarted.args_json`）；解析失败 ⇒ Null
            // （**不编造参数**——坏 JSON 就是坏 JSON）。
            args: serde_json::from_str(&t.args_json).unwrap_or(serde_json::Value::Null),
        },
        Body::ToolCallFinished(f) => RunEvent::ToolFinished {
            // wire 无 `tool` 字段（只有 call_id）⇒ 用 call_id 回落（与 ToolStarted 的
            // `call_id = name` 同口径，见 `RpcProjector::project`）。
            name: f.call_id.clone(),
            ok: f.ok,
            summary: if f.ok {
                f.result_json.clone()
            } else {
                f.error.clone()
            },
            duration_ms: f.duration_ms,
        },
        // ── **#232 M3** 新投影的四组（wire 侧刚补上，反投影跟着能用）──
        Body::AgentSpawned(a) => RunEvent::SubagentStarted {
            id: a.agent_id.clone(),
            role: if a.role.is_empty() {
                None
            } else {
                Some(a.role.clone())
            },
            goal: a.goal.clone(),
            parent_id: a.parent_agent_id.clone(),
            model: None,
        },
        Body::AgentMessage(m) => RunEvent::SubagentProgress {
            id: m.agent_id.clone(),
            tool: m
                .text
                .strip_prefix("tool:")
                .unwrap_or(m.text.as_str())
                .to_string(),
            timeout_secs: None,
        },
        Body::AgentCompleted(c) => RunEvent::SubagentFinished {
            id: c.agent_id.clone(),
            ok: c.ok,
            duration_ms: c
                .summary
                .strip_prefix("duration_ms=")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0),
        },
        Body::BackgroundTaskEvent(b) => match b.phase.as_str() {
            "queued" => RunEvent::BackgroundTaskQueued {
                task_id: b.task_id.clone(),
                command: b.command.clone(),
            },
            "started" => RunEvent::BackgroundTaskStarted {
                task_id: b.task_id.clone(),
                command: b.command.clone(),
            },
            "orphaned" => RunEvent::BackgroundTaskOrphaned {
                task_id: b.task_id.clone(),
                command: b.command.clone(),
            },
            "finished" => RunEvent::BackgroundTaskFinished {
                task_id: b.task_id.clone(),
                exit_code: b.exit_code,
                summary: b.summary.clone(),
                // wire 只给词表（无信号号）⇒ 反投影**不编造编号**：`signal` 用 Signal(0)。
                death_cause: match b.death_cause.as_str() {
                    "signal" => soxbot_core::agent::bg_registry::DeathCause::Signal(0),
                    "timeout" => soxbot_core::agent::bg_registry::DeathCause::Timeout,
                    "resource_limit" => soxbot_core::agent::bg_registry::DeathCause::ResourceLimit,
                    "killed_by_us" => soxbot_core::agent::bg_registry::DeathCause::KilledByUs,
                    _ => soxbot_core::agent::bg_registry::DeathCause::Exit(b.exit_code),
                },
                peak_rss_kb: b.peak_rss_kb,
                elapsed_ms: b.elapsed_ms,
            },
            // 未知 phase ⇒ 忽略该帧（与「未知 body 忽略」同口径，不猜）。
            _ => return None,
        },
        // 终态：`RunStateChanged` 带 status（Running 时为中间态 ⇒ 不是 Finished）。
        Body::RunStateChanged(st) => match st.status() {
            v1::RunStatus::Succeeded => {
                RunEvent::Finished(soxbot_core::agent::RunOutcome::Succeeded)
            }
            v1::RunStatus::Failed => {
                RunEvent::Finished(soxbot_core::agent::RunOutcome::Failed(st.detail.clone()))
            }
            v1::RunStatus::Cancelled => {
                RunEvent::Finished(soxbot_core::agent::RunOutcome::Cancelled)
            }
            _ => return None, // Running 等中间态不是终局事件
        },
        // 审批问询不是 RunEvent（它走 `on_ask` 钩子）——由调用方单独处理。
        _ => return None,
    })
}

/// wire `RunStateChanged.status` → 终态 outcome（非终态 ⇒ `None`）。
///
/// 与 [`decode`] 的 `Finished` 臂同口径：拆出来是因为 TUI 侧要**先判终态再退出泵循环**。
#[must_use]
pub fn terminal_outcome(env: &v1::Envelope) -> Option<soxbot_core::agent::RunOutcome> {
    match env.body.as_ref()? {
        Body::RunStateChanged(st) => match st.status() {
            v1::RunStatus::Succeeded => Some(soxbot_core::agent::RunOutcome::Succeeded),
            v1::RunStatus::Failed => {
                Some(soxbot_core::agent::RunOutcome::Failed(st.detail.clone()))
            }
            v1::RunStatus::Cancelled => Some(soxbot_core::agent::RunOutcome::Cancelled),
            _ => None,
        },
        _ => None,
    }
}

/// 协议模式下 `RunOnceOutcome` 的**诚实**填充（见模块文档 §「判据的诚实边界」）。
///
/// `contract` 在 wire 上无载体 ⇒ 写明「协议模式不提供」而不是编一段空的。
#[must_use]
pub fn outcome_of(
    outcome: &soxbot_core::agent::RunOutcome,
    session_id: &str,
) -> soxbot_runtime::run::RunOnceOutcome {
    let ok = matches!(outcome, soxbot_core::agent::RunOutcome::Succeeded);
    let contract = match outcome {
        soxbot_core::agent::RunOutcome::Succeeded => {
            soxbot_core::i18n::Key::ProtocolRunContractUnavailable
                .get(soxbot_core::i18n::Lang::Zh)
                .to_string()
        }
        soxbot_core::agent::RunOutcome::Failed(d) => format!("failed: {d}"),
        soxbot_core::agent::RunOutcome::Cancelled => "cancelled".to_string(),
    };
    soxbot_runtime::run::RunOnceOutcome {
        contract,
        model_text: String::new(),
        ok,
        session_id: session_id.to_string(),
        compact_cost_tokens: 0,
        effective_model: String::new(),
    }
}

/// **协议 runner**（`#232 M4`）：让 TUI 的 [`crate::tui_session::RunFn`] 能经协议跑一轮。
///
/// # 它做什么
///
/// 1. 连 daemon（复用 [`crate::attach::AttachClient`]——同一份握手/帧编解码）；
/// 2. 发 `RunStart{goal, session_id}`；
/// 3. 泵下行事件：`decode` → 喂 `on_event`（TUI 的渲染面）；
/// 4. `ApprovalRequested` → 调 `on_ask` 钩子（TUI 的审批面板），把答案回 `ApprovalAnswer`；
/// 5. `RunStateChanged` 终态 ⇒ 返回 [`outcome_of`]（诚实 outcome）。
///
/// # 已知边界（不假装）
///
/// * **取消**：`cancel` 旗标只在本端生效（停泵、断连）——**不发 `RunCancel`**
///   （要先知道 `run_id` 才发得出，而 `RunStart` 的 ack 不带 run_id）。daemon 侧
///   该 run 会继续跑到终态（**这正是 M4 想要的语义**：执行核在 daemon 里）。
///   要真取消得先在协议面拿到 run_id——见 ADR-135 §4。
/// * **`policy` / `attachments`** 参数在此实现里**未被使用**（策略在 daemon 侧定；
///   附件属 `RunStart` 未承载的面）——签名照收是为了与 `RunFn` 同型。
///
/// # Errors
/// 连接失败 / 握手失败 / `RunStart` 被拒 / 读端 EOF 均返回错误文本。
pub fn run_via_protocol(
    socket: &std::path::Path,
    session_id: &str,
    goal: &str,
    cancel: &std::sync::atomic::AtomicBool,
    on_event: &mut dyn FnMut(&soxbot_runtime::run::RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
) -> Result<soxbot_runtime::run::RunOnceOutcome, String> {
    use soxbot_protocol::v1;
    use soxbot_protocol::v1::envelope::Body;
    use std::sync::atomic::Ordering;

    let mut client = crate::attach::AttachClient::connect(socket)?;
    // **#232 M4**：`session_id` 空 ⇒ 先经协议建会话（daemon 的 `RunStart` 要求会话存在；
    // 首轮用户消息在进程内模式下是 `run_once_in_session` 自己建会话，协议模式没有那条路）。
    // 建出的 id 会随 outcome 回去，TUI 的 `spawn_user_message_run` 据此回填 `session_cell`。
    let sid = if session_id.is_empty() {
        client.session_create("")?
    } else {
        session_id.to_string()
    };
    // RunStart：daemon 侧 `route_request` 要求 session_id 非空且会话存在。
    client.send_run_start(goal, &sid)?;

    loop {
        if cancel.load(Ordering::SeqCst) {
            // 本端取消：停泵。执行核在 daemon —— 该 run 会跑到终态（M4 语义）。
            return Err("cancelled (local)".to_string());
        }
        let env = match client.try_recv_event()? {
            Some(e) => e,
            None => {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
        };
        // 审批问询：不是 RunEvent，走钩子。
        if let Some(Body::ApprovalRequested(a)) = env.body.as_ref() {
            let kind = soxbot_core::tools::approval::ApprovalKind::Bash;
            let req = soxbot_core::tools::approval::ApprovalRequest::new(kind, a.summary.clone());
            let answer = match on_ask.as_ref() {
                Some(h) => h(&req),
                None => soxbot_core::tools::approval::PromptAnswer::Deny,
            };
            client.send_approval_answer(&a.approval_id, answer)?;
            continue;
        }
        // 终态：先取 outcome（decode 会给 Finished，但 detail 要一致取用）。
        if let Some(outcome) = terminal_outcome(&env) {
            if let Some(ev) = decode(&env) {
                on_event(&ev);
            }
            return Ok(outcome_of(&outcome, &sid));
        }
        if let Some(ev) = decode(&env) {
            on_event(&ev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_protocol::v1::envelope::Body;

    fn env(body: Body) -> v1::Envelope {
        v1::Envelope {
            seq: 1,
            body: Some(body),
        }
    }

    /// **#232 M4**：`run_via_protocol` 的判据——起一个**假 daemon**（std UnixListener），
    /// 走完整链路：握手 → RunStart → 事件流（正文 + 审批）→ 终态。
    ///
    /// 断言：① `on_event` 收到 `TextDelta`；② `on_ask` 被调用且答案（AllowOnce）真的
    /// 上行了（假 daemon 读到 `ApprovalAnswer`）；③ 返回的 outcome `ok=true`。
    ///
    /// 这条测试覆盖 [`run_via_protocol`] 的 IO 循环（新增生产区域覆盖率的下限判据）。
    #[test]
    fn run_via_protocol_pumps_events_and_answers_approval() {
        use soxbot_protocol::frame::{FrameDecoder, encode};
        use soxbot_protocol::v1;
        use std::io::{BufReader, Read as _, Write as _};
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("fake.sock");
        let listener = UnixListener::bind(&sock).expect("bind fake daemon");

        // 假 daemon：握手 → 收 RunStart → 推 ApprovalRequested + TextDelta + 终态。
        // 同时**读**客户端上行的 ApprovalAnswer（断言它真的来了）。
        let daemon = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().expect("accept");
            let mut dec = FrameDecoder::new();
            let mut buf = [0u8; 4096];
            let mut saw_approval_answer = false;
            let mut read_one = |s: &mut std::os::unix::net::UnixStream,
                                dec: &mut FrameDecoder,
                                buf: &mut [u8]|
             -> Option<v1::Envelope> {
                loop {
                    let n = s.read(buf).ok()?;
                    if n == 0 {
                        return None;
                    }
                    for out in dec.feed(&buf[..n]) {
                        if let Ok(e) = out {
                            return Some(e);
                        }
                    }
                }
            };
            // ① 握手
            let hs = read_one(&mut s, &mut dec, &mut buf).expect("握手帧");
            assert!(matches!(hs.body, Some(Body::Handshake(_))));
            let ack = v1::Envelope {
                seq: 0,
                body: Some(Body::HandshakeAck(v1::HandshakeAck {
                    degraded: false,
                    reason: String::new(),
                    runtime_id: "fake".into(),
                    capabilities: vec!["protocol.v1".into()],
                })),
            };
            s.write_all(&encode(&ack)).expect("write ack");
            s.flush().ok();

            // ② RunStart
            let rs = read_one(&mut s, &mut dec, &mut buf).expect("RunStart 帧");
            assert!(matches!(rs.body, Some(Body::RunStart(_))));

            // ③ 推事件：审批问询 → 正文 → 终态
            for b in [
                Body::ApprovalRequested(v1::ApprovalRequested {
                    approval_id: "a1".into(),
                    run_id: "r1".into(),
                    tool: "bash".into(),
                    summary: "echo hi".into(),
                }),
                Body::SessionMessageDelta(v1::SessionMessageDelta {
                    text: "hello".into(),
                    ..Default::default()
                }),
                Body::RunStateChanged(v1::RunStateChanged {
                    run_id: "r1".into(),
                    status: v1::RunStatus::Succeeded.into(),
                    detail: String::new(),
                }),
            ] {
                let e = v1::Envelope {
                    seq: 1,
                    body: Some(b),
                };
                s.write_all(&encode(&e)).expect("write event");
                s.flush().ok();
                // 在审批那一帧后读一次客户端的上行答案。
                if saw_approval_answer == false {
                    if let Some(ans) = read_one(&mut s, &mut dec, &mut buf) {
                        if matches!(ans.body, Some(Body::ApprovalAnswer(_))) {
                            saw_approval_answer = true;
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            saw_approval_answer
        });

        let mut got_text = false;
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let asked_c = std::sync::Arc::clone(&asked);
        let on_ask: soxbot_core::tools::approval::PromptHook =
            std::sync::Arc::new(move |_req| {
                asked_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            });
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let out = run_via_protocol(
            &sock,
            "s1",
            "say hi",
            &cancel,
            &mut |ev| {
                if matches!(ev, soxbot_runtime::run::RunEvent::TextDelta(t) if t == "hello") {
                    got_text = true;
                }
            },
            Some(on_ask),
        )
        .expect("协议 runner 应成功");

        assert!(got_text, "on_event 必须收到 TextDelta");
        assert_eq!(
            asked.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "on_ask 必须被调用一次"
        );
        assert!(out.ok, "终态 Succeeded ⇒ outcome.ok");
        assert_eq!(out.session_id, "s1");
        let saw = daemon.join().expect("daemon join");
        assert!(saw, "假 daemon 必须收到客户端上行的 ApprovalAnswer");
    }

    /// **#232 M4**：`session_id` 空 ⇒ 协议路径**先建会话**（`SessionCreate`）再 `RunStart`
    /// —— daemon 的 `RunStart` 要求会话存在；进程内模式下是 `run_once_in_session` 自己建，
    /// 协议模式没有那条路，所以必须显式建。
    ///
    /// 断言：假 daemon 先收到 `SessionCreate`、再收到 `RunStart`，且返回的 `session_id`
    /// 是**新建的那个**（不是空串）。
    #[test]
    fn run_via_protocol_creates_session_when_id_is_empty() {
        use soxbot_protocol::frame::{FrameDecoder, encode};
        use soxbot_protocol::v1;
        use std::io::{Read as _, Write as _};
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("fake2.sock");
        let listener = UnixListener::bind(&sock).expect("bind");

        let daemon = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().expect("accept");
            let mut dec = FrameDecoder::new();
            let mut buf = [0u8; 4096];
            let mut read_one = |s: &mut std::os::unix::net::UnixStream,
                                dec: &mut FrameDecoder,
                                buf: &mut [u8]|
             -> Option<v1::Envelope> {
                loop {
                    let n = s.read(buf).ok()?;
                    if n == 0 {
                        return None;
                    }
                    for out in dec.feed(&buf[..n]) {
                        if let Ok(e) = out {
                            return Some(e);
                        }
                    }
                }
            };
            // ① 握手
            let _hs = read_one(&mut s, &mut dec, &mut buf).expect("握手");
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
            // ② 应收到 SessionCreate（不是 RunStart）
            let sc = read_one(&mut s, &mut dec, &mut buf).expect("SessionCreate");
            let created = matches!(sc.body, Some(Body::SessionCreate(_)));
            let reply = v1::Envelope {
                seq: 0,
                body: Some(Body::SessionMetaInfo(v1::SessionMetaInfo {
                    session_id: "new-sess-1".into(),
                    ..Default::default()
                })),
            };
            s.write_all(&encode(&reply)).ok();
            s.flush().ok();
            // ③ 再收 RunStart（带着新建的 id）
            let rs = read_one(&mut s, &mut dec, &mut buf).expect("RunStart");
            let used_new_id = matches!(rs.body.as_ref(), Some(Body::RunStart(r)) if r.session_id == "new-sess-1");
            // ④ 终态
            let fin = v1::Envelope {
                seq: 1,
                body: Some(Body::RunStateChanged(v1::RunStateChanged {
                    run_id: "r".into(),
                    status: v1::RunStatus::Succeeded.into(),
                    detail: String::new(),
                })),
            };
            s.write_all(&encode(&fin)).ok();
            s.flush().ok();
            std::thread::sleep(std::time::Duration::from_millis(30));
            (created, used_new_id)
        });

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let out = run_via_protocol(&sock, "", "hi", &cancel, &mut |_| {}, None)
            .expect("协议 runner 应成功");
        let (created, used_new_id) = daemon.join().expect("join");
        assert!(created, "session 空 ⇒ 必须先发 SessionCreate");
        assert!(used_new_id, "RunStart 必须带新建的 session_id");
        assert_eq!(out.session_id, "new-sess-1", "outcome 回传新建的 id");
    }

    /// 正文 / 推理 都还原成对应 RunEvent（值逐字相等）。
    #[test]
    fn decode_text_and_reasoning() {
        let e = env(Body::SessionMessageDelta(v1::SessionMessageDelta {
            text: "hi".into(),
            ..Default::default()
        }));
        assert!(matches!(decode(&e), Some(RunEvent::TextDelta(t)) if t == "hi"));

        let e = env(Body::ReasoningDelta(v1::ReasoningDelta {
            run_id: String::new(),
            text: "think".into(),
        }));
        assert!(matches!(decode(&e), Some(RunEvent::ReasoningDelta(t)) if t == "think"));
    }

    /// 终态三态：Succeeded / Failed(detail) / Cancelled；Running 不是终态。
    #[test]
    fn decode_terminal_statuses() {
        let ok = env(Body::RunStateChanged(v1::RunStateChanged {
            run_id: String::new(),
            status: v1::RunStatus::Succeeded.into(),
            detail: String::new(),
        }));
        assert!(matches!(
            decode(&ok),
            Some(RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded
            ))
        ));

        let failed = env(Body::RunStateChanged(v1::RunStateChanged {
            run_id: String::new(),
            status: v1::RunStatus::Failed.into(),
            detail: "boom".into(),
        }));
        match decode(&failed) {
            Some(RunEvent::Finished(soxbot_core::agent::RunOutcome::Failed(d))) => {
                assert_eq!(d, "boom")
            }
            other => panic!("应 Failed(boom)，得到 {other:?}"),
        }

        let running = env(Body::RunStateChanged(v1::RunStateChanged {
            run_id: String::new(),
            status: v1::RunStatus::Running.into(),
            detail: String::new(),
        }));
        assert!(decode(&running).is_none(), "Running 不是终态");
    }

    /// M3 的四组投影都要能反投影回来（值逐字相等）。
    #[test]
    fn decode_m3_projected_events() {
        // 子代理
        let e = env(Body::AgentSpawned(v1::AgentSpawned {
            agent_id: "c1".into(),
            parent_agent_id: "root".into(),
            role: "worker".into(),
            goal: "do".into(),
        }));
        match decode(&e) {
            Some(RunEvent::SubagentStarted {
                id,
                role,
                goal,
                parent_id,
                ..
            }) => {
                assert_eq!(id, "c1");
                assert_eq!(role.as_deref(), Some("worker"));
                assert_eq!(goal, "do");
                assert_eq!(parent_id, "root");
            }
            other => panic!("应 SubagentStarted，得到 {other:?}"),
        }
        // 后台任务四阶段
        let e = env(Body::BackgroundTaskEvent(v1::BackgroundTaskEvent {
            task_id: "bg".into(),
            phase: "queued".into(),
            command: "sleep 1".into(),
            ..Default::default()
        }));
        assert!(matches!(
            decode(&e),
            Some(RunEvent::BackgroundTaskQueued { task_id, .. }) if task_id == "bg"
        ));
        // 未知 phase ⇒ None（不猜）
        let e = env(Body::BackgroundTaskEvent(v1::BackgroundTaskEvent {
            task_id: "bg".into(),
            phase: "weird".into(),
            ..Default::default()
        }));
        assert!(decode(&e).is_none(), "未知 phase 必须忽略");
    }

    /// 诚实边界：wire 无对应的 RunEvent **不会**被 decode 出来（`None`）。
    #[test]
    fn decode_returns_none_for_non_projected_frames() {
        let e = env(Body::Warning(v1::Warning {
            message: "w".into(),
        }));
        assert!(decode(&e).is_none(), "Warning 不是 RunEvent");
        assert!(
            decode(&v1::Envelope {
                seq: 1,
                body: None
            })
            .is_none(),
            "未知 oneof 成员 ⇒ 忽略"
        );
    }

    /// `outcome_of` 的三态映射 + `ok` 真值 + 不伪造契约正文。
    #[test]
    fn outcome_of_maps_three_states() {
        use soxbot_core::agent::RunOutcome;
        let ok = outcome_of(&RunOutcome::Succeeded, "s1");
        assert!(ok.ok);
        assert_eq!(ok.session_id, "s1");
        assert!(ok.contract.contains("协议模式"), "不得伪造契约正文");

        let bad = outcome_of(&RunOutcome::Failed("x".into()), "s1");
        assert!(!bad.ok);
        assert!(bad.contract.contains('x'));

        let c = outcome_of(&RunOutcome::Cancelled, "s1");
        assert!(!c.ok);
        assert!(c.contract.contains("cancelled"));
    }
}
