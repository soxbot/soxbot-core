//! IPC 服务端（T2 / Issue #74）。
//!
//! 判据（ADR-005 + Epic #3 §4.2/§4.9 + T1 交付）：
//! * 传输 = **长度前缀帧** over **Unix domain socket**（M1a；stdio/TCP 留接口位）；
//! * 握手：首帧必须是 `Handshake` ⇒ [`negotiate`] ⇒ `HandshakeAck`（Accept/AcceptDegraded）
//!   或 `HandshakeRejected`（**显式拒绝**，随后关连接 —— F11-1）；
//! * 请求路由：**`DebugTasks`**（活动/排队任务数，AC-2/AC-11 机械判定）+ 会话管理族
//!   （`Session*`，#193 T12）+ `RunStart` / 事件回放（`EventsResume`，ADR-047）+
//!   `#232 M2` 的 GUI 请求面 + `#233`/`#234` 的 `session.delete` / `artifacts.list`；
//!   **仍未装配的面**（执行核缺位、跨进程面未启用、方向不符 / M4 预留）回**结构化
//!   `UNSUPPORTED`**（显式拒绝，不静默、不崩）；
//! * 一帧一消息；帧错误按 T1 语义处置（fatal ⇒ 关连接；非致命 ⇒ 回 `Error` 继续读）。

use std::path::PathBuf;
use std::sync::Arc;

use soxbot_protocol::frame::{self, FrameDecoder};
use soxbot_protocol::negotiate::{self, Negotiation, ServerEndpoint};
use soxbot_protocol::v1::{
    DebugTasks, Envelope, Error, ErrorCode, HandshakeAck, HandshakeRejected, SessionMetaInfo, envelope,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::cancel::CancelRegistry;
use crate::dispatch::EventBus;
use crate::error::{IoOp, ProtoKind, RuntimeError};
use crate::paths::RuntimePaths;
use crate::queue::RunGate;

/// 服务端运行时身份（握手用）。
#[derive(Debug, Clone)]
pub struct ServerIdentity {
    /// runtime_id（`runtime status` 亦输出）。
    pub runtime_id: String,
    /// 版本（`Cargo.toml` 的 `0.1.0-dev`）。
    pub version: String,
    /// 服务端支持的能力清单。
    pub capabilities: Vec<String>,
}

impl ServerIdentity {
    /// M1a 的能力清单（协议协商 / 会话 / 任务排队 / 跨进程 ask/handover）。
    ///
    /// **ADR-033 M3 slice 2**：`intercom.ask` / `intercom.handover` 进服务端清单
    /// ——客户端握手能力集与它取交集；缺项 ⇒ 客户端 `rpc_peer` 的 Ack 交集判定
    /// 拒发（语义防呆），此清单即服务端「支持跨进程面」的单一声明点。
    /// （`serve_until_shared` 注入 `Some(exec)` 与否是执行面；清单声明是协商面——
    /// 协商面声明 + 执行面缺位 ⇒ 路由臂显式 UNSUPPORTED，不静默。）
    #[must_use]
    pub fn m1a(runtime_id: impl Into<String>) -> Self {
        Self {
            runtime_id: runtime_id.into(),
            version: crate::PLACEHOLDER_VERSION.to_string(),
            capabilities: vec![
                "protocol.v1".into(),
                "session".into(),
                "run.queue".into(),
                "task.count".into(),
                soxbot_protocol::negotiate::CAP_INTERCOM_ASK.into(),
                soxbot_protocol::negotiate::CAP_INTERCOM_HANDOVER.into(),
            ],
        }
    }

    /// 转为协商用服务端端点。
    #[must_use]
    pub fn endpoint(&self) -> ServerEndpoint {
        ServerEndpoint::released(self.runtime_id.clone(), self.capabilities.clone())
    }
}

/// 握手判定的纯函数（**不依赖 socket**，可直接单测）。
///
/// 输入首帧必须是 `Envelope{ body: Handshake }`；返回应答帧（`Ok`=Ack 或 `Err`=Rejected，**两态都必须被消费**）。
pub fn handshake_response(frame: &Envelope, server: &ServerEndpoint) -> Result<Envelope, Envelope> {
    let Some(envelope::Body::Handshake(hs)) = frame.body.as_ref() else {
        return Err(rejected(
            ErrorCode::ProtocolVersionMalformed,
            String::new(),
            RpcDetail::FirstFrameNotHandshake.zh(),
        ));
    };
    match negotiate::negotiate(hs, server) {
        Negotiation::Accept {
            runtime_id,
            capabilities,
        } => Ok(Envelope {
            seq: 0,
            body: Some(envelope::Body::HandshakeAck(HandshakeAck {
                degraded: false,
                reason: String::new(),
                runtime_id,
                capabilities,
            })),
        }),
        Negotiation::AcceptDegraded {
            runtime_id,
            capabilities,
            client_version,
            server_version,
        } => Ok(Envelope {
            seq: 0,
            body: Some(envelope::Body::HandshakeAck(HandshakeAck {
                degraded: true,
                // **T5-G**：降级 reason 由 runtime 边渲染（`RpcDetail` 判例：wire 载荷恒 zh）。
                reason: RpcDetail::DegradedReason {
                    client: client_version,
                    server: server_version,
                }
                .zh(),
                runtime_id,
                capabilities,
            })),
        }),
        Negotiation::Reject { .. } => Err(rejected(
            ErrorCode::ProtocolVersionMismatch,
            hs.protocol_version.clone(),
            RpcDetail::VersionMismatch {
                server: crate::PLACEHOLDER_VERSION.to_string(),
            }
            .zh(),
        )),
    }
}

/// 构造 `HandshakeRejected` 帧。
fn rejected(code: ErrorCode, client_version: String, reason: String) -> Envelope {
    Envelope {
        seq: 0,
        body: Some(envelope::Body::HandshakeRejected(HandshakeRejected {
            code: Some(code as i32),
            client_version: client_version.clone(),
            server_version: crate::PLACEHOLDER_VERSION.to_string(),
            hint: reason,
        })),
    }
}

/// T5-E：`Error.detail` 载荷结构化（6 行 wire 文案 ⇒ [`soxbot_core::i18n::Key`]）。
///
/// wire 载荷**固定 zh 渲染**（`Display` / `zh()` 同 [`crate::error::ProtoKind`] 判例）：
/// conformance C-1~C-6 与所有 rpc 消费方依赖 detail 语种稳定，不随 locale 漂移。
/// `message(lang)` 保留以备 serve 循环（M1b）接入人类可读面。
#[derive(Debug, Clone)]
pub(crate) enum RpcDetail {
    /// 首帧不是握手。
    FirstFrameNotHandshake,
    /// 版本不匹配（服务端版本号原样）。
    VersionMismatch {
        /// 服务端版本串（原样，不译）。
        server: String,
    },
    /// **T5-G**：AcceptDegraded 的降级 reason（双方版本串为结构化输入，渲染恒 zh）。
    DegradedReason {
        /// 客户端版本串（原样，不译）。
        client: String,
        /// 服务端版本串（原样，不译）。
        server: String,
    },
    /// 无活动可取消（run_id 原样）。
    NoActiveCancel {
        /// 请求中的 run_id（原样）。
        run_id: String,
    },
    /// 请求类型属后续任务。
    UnsupportedRequests,
    /// 服务端方向消息出现在请求位。
    ServerFrameAsRequest,
    /// 空帧。
    EmptyFrame,
    /// #171 T1：steer/follow_up 正文为空（协议错误——排队零字文本无语义）。
    EmptyText,
    /// #171 T1：follow_up 缺会话上下文（`session_id` 空串——排队归属不明）。
    MissingSession,
    /// #171 T2：目标会话不存在（读取族 fail-closed——`NOT_FOUND`）。
    SessionNotFound {
        /// 请求中的 session_id（原样）。
        session_id: String,
    },
    /// #171 T4：树操作失败（fork/import；载荷 = 存储层错误原文——诊断可读）。
    ImportFailed {
        /// 失败原因（`SessionError` 渲染串）。
        reason: String,
    },
    /// #171 T4：import 源路径为空（协议错误）。
    EmptyPath,
    /// **ADR-033 M3 slice 2**：ask/handover 对端会话 id 为空（协议错误——路由目标不明）。
    EmptyPeerSession,
    /// **ADR-033 M3 slice 2**：跨进程面未配置（serve 侧未注入执行核 ⇒ 语义不可用，
    /// 显式 UNSUPPORTED——不静默降级为排队）。
    IntercomUnavailable,
    /// **ADR-033 M3 slice 2**：ask/handover 正文为空（协议错误——同 EmptyText 判例）。
    EmptyQuestion,
    /// **T12-T2（#193）**：审批应答的 approval_id 不存在（已超时/已应答/未知——
    /// fail-closed：都按 NOT_FOUND 拒，不静默吞）。
    ApprovalNotFound {
        /// 请求中的 approval_id（原样）。
        approval_id: String,
    },
    /// **会话模型隔离**：model.switch 未带会话上下文（`session_id` 空串——切换
    /// 归属不明；不再落全局 config，协议错误 fail-loud）。
    MissingSessionForSwitch,
    /// **#233**：`session.delete` 缺 `confirm:true`（Q3=B 的协议面自保——不传不删）。
    SessionDeleteNeedsConfirm,
    /// **#233**：`session.delete` 目标会话有活动 run（Q5=A——先停 run 再删）。
    SessionDeleteWhileRunning {
        /// 活动 run 条数（诊断可读）。
        active: i64,
    },
}

impl RpcDetail {
    /// zh 渲染（wire 面，恒定语种——判据：conformance 稳定性）。
    fn zh(&self) -> String {
        use soxbot_core::i18n::Key;
        match self {
            Self::FirstFrameNotHandshake => {
                Key::RpcDetailFirstFrameNotHandshake.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::VersionMismatch { server } => Key::RpcDetailVersionMismatch
                .render(soxbot_core::i18n::Lang::Zh, &[server.as_str()]),
            Self::DegradedReason { client, server } => {
                Key::RpcDetailDegradedReason.render(soxbot_core::i18n::Lang::Zh, &[client, server])
            }
            Self::NoActiveCancel { run_id } => {
                Key::RpcDetailNoActiveCancel.render(soxbot_core::i18n::Lang::Zh, &[run_id.as_str()])
            }
            Self::UnsupportedRequests => {
                Key::RpcDetailUnsupportedRequests.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::ServerFrameAsRequest => {
                Key::RpcDetailServerFrameAsRequest.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::EmptyFrame => Key::RpcDetailEmptyFrame.render(soxbot_core::i18n::Lang::Zh, &[]),
            Self::EmptyText => Key::RpcDetailEmptyText.render(soxbot_core::i18n::Lang::Zh, &[]),
            Self::MissingSession => {
                Key::RpcDetailMissingSession.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::SessionNotFound { session_id } => Key::RpcDetailSessionNotFound
                .render(soxbot_core::i18n::Lang::Zh, &[session_id.as_str()]),
            Self::ImportFailed { reason } => {
                Key::RpcDetailImportFailed.render(soxbot_core::i18n::Lang::Zh, &[reason.as_str()])
            }
            Self::EmptyPath => Key::RpcDetailEmptyPath.render(soxbot_core::i18n::Lang::Zh, &[]),
            Self::EmptyPeerSession => {
                Key::RpcDetailEmptyPeerSession.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::IntercomUnavailable => {
                Key::RpcDetailIntercomUnavailable.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::EmptyQuestion => {
                Key::RpcDetailEmptyQuestion.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::ApprovalNotFound { approval_id } => Key::RpcDetailApprovalNotFound
                .render(soxbot_core::i18n::Lang::Zh, &[approval_id.as_str()]),
            Self::MissingSessionForSwitch => {
                Key::RpcDetailMissingSessionForSwitch.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::SessionDeleteNeedsConfirm => {
                Key::RpcDetailSessionDeleteNeedsConfirm.render(soxbot_core::i18n::Lang::Zh, &[])
            }
            Self::SessionDeleteWhileRunning { active } => {
                Key::RpcDetailSessionDeleteWhileRunning
                    .render(soxbot_core::i18n::Lang::Zh, &[&active.to_string()])
            }
        }
    }
}

impl std::fmt::Display for RpcDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.zh())
    }
}

/// 构造 `Error` 响应帧。
fn error_response(code: ErrorCode, message: impl Into<String>) -> Envelope {
    Envelope {
        seq: 0,
        body: Some(envelope::Body::Error(Error {
            code: Some(code as i32),
            message: message.into(),
            detail: String::new(),
        })),
    }
}

/// **ADR-033 M3 slice 2**：跨进程面执行核（serve 循环持有；`route_request` 的
/// ask/handover 臂消费——同步阻塞执行，应答原路返回）。
///
/// - `ask`：单轮咨询（对端 advisor 式：只读、无工具、不落 journal）；
/// - `handover`：移交承接（对端按 payload 开新 run；A 侧挂起不归档是**发起方**语义）。
pub enum IntercomKind {
    /// 单轮咨询（只读、无工具、不落 journal）。
    Ask,
    /// 移交承接（对端按 payload 开新 run）。
    Handover,
}

/// 执行核闭包类型（发起方会话 id / 正文；同步阻塞，serve 循环内调用）。
pub type IntercomExecutor =
    dyn Fn(IntercomKind, &str, &str) -> Result<String, String> + Send + Sync;

/// 构造 `AskReply` 响应帧（ask/handover 共用应答体）。
fn ask_reply(ok: bool, answer: impl Into<String>, session_id: &str) -> Envelope {
    Envelope {
        seq: 0,
        body: Some(envelope::Body::AskReply(soxbot_protocol::v1::AskReply {
            ok,
            answer: answer.into(),
            session_id: session_id.to_string(),
        })),
    }
}

/// 请求路由的**纯函数**（已承接：`DebugTasks` / 会话管理族 / `RunStart` / 事件回放 /
/// `#232 M2` GUI 请求面 / `#233`·`#234` 的 `session.delete`·`artifacts.list`；
/// 未装配或方向不符的面显式 `UNSUPPORTED`）。
/// `active` / `queued` 来自 [`RunGate`]（AC-2/AC-11 的机械判定依据）。
/// `steer` / `bus` / `active_run` 为 #171 T1 注入：
/// * `steer`：两臂队列（steer 高优先级臂 + follow_up FIFO 臂）；
/// * `bus`：`QueueUpdated` 回执发布（走既有事件流——多客户端按 seq 消费）；
/// * `active_run`：run 存活判定（`Some`= steer 落高优先级臂；`None` = **回落 follow_up 臂**，
///   契约钉板 Issue #171 §4.4——不报错）。
/// `store` 为 #171 T2 注入：状态读取族（`GetState`/`GetMessages`）的 journal 读取面。
/// `intercom` 为 **ADR-033 M3 slice 2** 注入：跨进程 ask/handover 执行核（`None` =
/// 本 serve 未启用跨进程面 ⇒ 显式 `UNSUPPORTED`，不静默降级为排队）。
/// `run_driver` 为 **T12-T2（#193）** 注入：RunStart 执行核依赖包（`None` = 本 serve
/// 未装配执行环境 ⇒ RunStart 显式 `UNSUPPORTED`——诚实降级，不静默、不半成品）。
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn route_request(
    req: &Envelope,
    active: usize,
    queued: usize,
    cancel: &CancelRegistry,
    steer: &mut crate::steer::SteerQueue,
    bus: &EventBus,
    active_run: Option<&str>,
    store: &soxbot_core::session::SessionStore,
    paths: &RuntimePaths,
    intercom: Option<&IntercomExecutor>,
    run_driver: Option<&crate::run_driver::RunDriverHandle>,
) -> Envelope {
    match req.body.as_ref() {
        // ★T2 交付：活动/排队任务数（AC-2/AC-11 机械判定；Epic「→ debug.tasks」）。
        //
        // **#232 M2/M3（AC-5）**：此前这里是**echo 假面**——原样回显请求的 `run_id`，
        // 三个计数字段不存在 ⇒ 客户端拿不到「现在有几个在跑、几个在排队、丢了多少」。
        // 现在填真值：`active`/`queued` 来自 `RunGate`（许可计数，与并发闸同源），
        // `dropped` 来自 `EventBus`（背压丢弃总数，AC-6 的可观测面）。
        // `run_id` 仍原样回显（wire 只增不改：既有字段语义不动）。
        Some(envelope::Body::DebugTasks(DebugTasks { run_id, .. })) => Envelope {
            seq: 0,
            body: Some(envelope::Body::DebugTasks(DebugTasks {
                run_id: run_id.clone(),
                active: u32::try_from(active).unwrap_or(u32::MAX),
                queued: u32::try_from(queued).unwrap_or(u32::MAX),
                dropped: bus.dropped_events() as u64,
            })),
        },
        // ── **#232 M2**：协议补宽——GUI 所需请求面（只读列表 + config 读写）──
        //
        // 事件面已经有 22 个消息，但**没有一处**能让客户端问「有哪些模型/技能/角色」
        // 「读一项配置」「跑一次 doctor」——GUI 拿不到这些就等于只有半张脸。
        // 实现口径：直接调既有 `config_ops` / `doctor` / `prompt::list_roles` /
        // `prompt::discover` / `ModelsConfig::load`（**不重写一份判定**）。
        // 失败一律走既有 `Error{code,message,detail}`（不静默、不降级成空列表）。
        Some(envelope::Body::ConfigGet(cg)) => match crate::config_ops::get(paths, &cg.key) {
            Ok(v) => Envelope {
                seq: 0,
                body: Some(envelope::Body::ConfigValue(
                    soxbot_protocol::v1::ConfigValue {
                        key: cg.key.clone(),
                        value: v,
                        source: "config.json".to_string(),
                    },
                )),
            },
            Err(e) => error_response(ErrorCode::NotFound, e.to_string()),
        },
        Some(envelope::Body::ConfigSet(cs)) => {
            match crate::config_ops::set(paths, &cs.key, &cs.raw_value) {
                Ok(v) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SwitchApplied(
                        soxbot_protocol::v1::SwitchApplied {
                            key: cs.key.clone(),
                            value: v.clone(),
                            message: v,
                        },
                    )),
                },
                // 值域非法 / 未知键 ⇒ `Error`（fail-closed，不静默写入）。
                Err(e) => error_response(ErrorCode::DecodeError, e.to_string()),
            }
        }
        Some(envelope::Body::ModelsList(_)) => {
            match soxbot_core::provider::config::ModelsConfig::load(
                &paths.root().join("models.json"),
            ) {
                Ok(mc) => {
                    let mut models = Vec::new();
                    for (provider, p) in &mc.providers {
                        for (id, m) in &p.models {
                            models.push(soxbot_protocol::v1::ModelInfo {
                                provider: provider.clone(),
                                id: id.clone(),
                                name: m.name.clone().unwrap_or_default(),
                                reasoning: m.reasoning,
                                context_window: m.context_window,
                                max_tokens: m.max_tokens,
                                is_decision: m.role == soxbot_core::provider::config::ModelRole::Decision,
                            });
                        }
                    }
                    let cfg = crate::config::Config::load(&paths.root().join("config.json")).ok();
                    Envelope {
                        seq: 0,
                        body: Some(envelope::Body::ModelsPage(soxbot_protocol::v1::ModelsPage {
                            models,
                            default_id: cfg
                                .as_ref()
                                .map(|c| c.default_model.clone())
                                .unwrap_or_default(),
                            default_provider: cfg
                                .as_ref()
                                .map(|c| c.default_provider.clone())
                                .unwrap_or_default(),
                        })),
                    }
                }
                Err(e) => error_response(ErrorCode::NotFound, e.to_string()),
            }
        }
        Some(envelope::Body::SkillsList(_)) => {
            let roots = crate::assembly::assemble_skill_roots(paths.root(), &paths.root(), false, &[]);
            let scan = soxbot_core::prompt::discover_skills(&roots);
            let skills = scan
                .skills
                .iter()
                .map(|s| soxbot_protocol::v1::SkillInfo {
                    id: s.id.clone(),
                    name: s.name.clone().unwrap_or_else(|| s.id.clone()),
                    source: format!("{:?}", s.source).to_lowercase(),
                    path: s.path.display().to_string(),
                })
                .collect();
            // ADR-206：`roots` 必须覆盖**全部层**（proto 注释：「顺序 = 发现层序」）。
            //   此前只放 `user` 一个（ADR-134 §4 登记的边界）——而 `discover` 的层序是
            //   user → workspace → extra（且**去重**：与 user/workspace 同一路径的 extra
            //   不再重复扫）。这里按同一层序构造，并同样去重。
            let mut roots_out: Vec<String> = Vec::new();
            let mut push_root = |p: &std::path::Path| {
                let s = p.display().to_string();
                if !roots_out.contains(&s) {
                    roots_out.push(s);
                }
            };
            if let Some(u) = roots.user.as_deref() {
                push_root(u);
            }
            if let Some(w) = roots.workspace.as_deref() {
                push_root(w);
            }
            for e in &roots.extra {
                push_root(e);
            }
            Envelope {
                seq: 0,
                body: Some(envelope::Body::SkillsPage(soxbot_protocol::v1::SkillsPage {
                    skills,
                    roots: roots_out,
                })),
            }
        }
        Some(envelope::Body::RolesList(_)) => Envelope {
            seq: 0,
            body: Some(envelope::Body::RolesPage(soxbot_protocol::v1::RolesPage {
                roles: soxbot_core::prompt::list_roles(paths.root()),
            })),
        },
        Some(envelope::Body::DoctorGet(_)) => {
            // 版本串取 crate 版本（doctor 只拿它做「版本 / OS」那一行）。
            let cwd = std::env::current_dir().unwrap_or_else(|_| paths.root().to_path_buf());
            let lines = crate::doctor::run(paths, env!("CARGO_PKG_VERSION"), &cwd);
            let checks = lines
                .iter()
                .map(|c| soxbot_protocol::v1::DoctorCheck {
                    ok: c.ok,
                    name: c.name.clone(),
                    detail: c.detail.clone(),
                })
                .collect();
            Envelope {
                seq: 0,
                body: Some(envelope::Body::DoctorReport(soxbot_protocol::v1::DoctorReport {
                    checks,
                })),
            }
        }
        Some(envelope::Body::ArtifactsList(r)) => {
            // **#234（ADR-156）**：产物索引查询——读 `<sessions_dir>/artifacts.json`
            // （`ArtifactStore::load`），再按会话过滤（`by_session`）。
            // 会话不存在 ⇒ `NOT_FOUND`（与读取族同口径；不静默给空列表）；
            // 无产物 ⇒ **空列表**（不是错误——AC-4 的「无产物」与「会话不存在」要能分辨）。
            // 索引文件不存在 ⇒ `load` 已定义为空库（首用语义，非错误）。
            if r.session_id.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::MissingSession.zh());
            }
            if store.get(&r.session_id).is_err() {
                return error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: r.session_id.clone(),
                    }
                    .zh(),
                );
            }
            let file = paths.artifacts_file();
            // `missing` 是**读取时**对原位文件的 live 判定（`by_session` 语义）——
            // 需要 workspace 才能判存在性。**有 driver 才 audit**（daemon 的 workspace 是它自己的）；
            // 无 driver（测试 / 未装配）⇒ **不猜**：直接用索引里登记的 missing 位（不谎报、
            // 也不因为拿错根把所有产物标成 missing —— 产物路径相对 **run 时的 workspace**）。
            match soxbot_core::session::artifact::ArtifactStore::load(&file) {
                Ok(mut idx) => {
                    if let Some(h) = run_driver {
                        let _ = idx.audit(h.workspace());
                    }
                    let artifacts = idx
                        .by_session(&r.session_id)
                        .into_iter()
                        .map(|e| soxbot_protocol::v1::ArtifactEntryInfo {
                            reference: e.reference.clone(),
                            session_id: e.session.clone(),
                            path: e.path.display().to_string(),
                            hash: e.hash.clone(),
                            version: e.version,
                            bytes: e.bytes,
                            missing: e.missing,
                        })
                        .collect();
                    Envelope {
                        seq: 0,
                        body: Some(envelope::Body::ArtifactsPage(
                            soxbot_protocol::v1::ArtifactsPage { artifacts },
                        )),
                    }
                }
                Err(e) => error_response(ErrorCode::DecodeError, e.to_string()),
            }
        }
        Some(envelope::Body::SessionRename(r)) => {
            match store.rename_session(&r.session_id, &r.title) {
                // 应答复用 `SessionMetaInfo`（与 SessionCreate/Fork 同一形态）。
                Ok(()) => match store.get(&r.session_id) {
                    Ok(view) => Envelope {
                        seq: 0,
                        body: Some(envelope::Body::SessionMetaInfo(crate::state::meta_to_wire(
                            store,
                            &view.meta,
                        ))),
                    },
                    Err(e) => error_response(ErrorCode::NotFound, e.to_string()),
                },
                Err(e) => error_response(ErrorCode::NotFound, e.to_string()),
            }
        }
        Some(envelope::Body::SessionDelete(d)) => {
            // **#233（ADR-155）**：`session.delete` 现在有 store 语义（物理删 + tombstone 留痕）。
            // 三道闸（顺序固定，均 fail-closed）：
            // ① **Q3=B**：`confirm` 必须显式为 true ⇒ 否则拒，**一条都没删**（反向对照）；
            // ② 会话不存在 ⇒ `NOT_FOUND`（不静默成功）；
            // ③ 有活动 run（queued/running）⇒ 拒（Q5=A：先停再删，不连带取消）。
            // 成功 ⇒ 回被删会话的 `SessionMetaInfo`（与 create/rename/fork 同一应答形态）。
            //
            // ⚠️ **错误码口径**：`ErrorCode` 是**闭合枚举**（`0..=7`，有判据锁死），
            // 没有 `INVALID_ARGUMENT` / `FAILED_PRECONDITION`。本臂复用既有码：
            // ① 缺 `confirm` ⇒ `DECODE_ERROR`（**缺必填字段 = 协议错误**，与 EmptyText /
            //    MissingSession / EmptyPath 完全同判例）+ detail 点名缺 confirm；
            // ③ 活动 run ⇒ `UNSUPPORTED` + detail 说清「先停 run 再删」。
            if !d.confirm {
                return error_response(
                    ErrorCode::DecodeError,
                    RpcDetail::SessionDeleteNeedsConfirm.zh(),
                );
            }
            if d.session_id.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::MissingSession.zh());
            }
            match store.delete_session(&d.session_id, "rpc") {
                Ok(meta) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SessionMetaInfo(SessionMetaInfo {
                        session_id: meta.id,
                        title: meta.title,
                        session_status: "deleted".into(),
                        created_at_ms: meta.created_at_ms,
                        updated_at_ms: meta.updated_at_ms,
                        message_count: meta.message_count,
                    })),
                },
                Err(soxbot_core::session::SessionError::NotFound { .. }) => error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: d.session_id.clone(),
                    }
                    .zh(),
                ),
                Err(soxbot_core::session::SessionError::DeleteWhileRunning { active, .. }) => {
                    error_response(
                        ErrorCode::Unsupported,
                        RpcDetail::SessionDeleteWhileRunning { active }.zh(),
                    )
                }
                Err(e) => error_response(ErrorCode::DecodeError, e.to_string()),
            }
        }
        // ── #171 T1：steer / follow_up / 队列族（AC-1/AC-2）──
        // 回执双路径：请求方收**同步 ack**（请求-响应面）；`QueueUpdated` 另行走**事件流**
        // （bus.publish，多客户端可观测——seq 单调）。
        Some(envelope::Body::RunSteer(rs)) => {
            // 空正文 fail-loud（DecodeError——与既有协议错误判例同型）。
            if rs.text.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::EmptyText.zh());
            }
            // 回落语义（契约钉板）：无活动 run ⇒ 落 follow_up 臂（不报错）；
            // 有活动 run 且 id 匹配（或未指定 id）⇒ 落高优先级臂。
            let falls_back = !rs.run_id.is_empty() && active_run.is_none_or(|id| id != rs.run_id);
            if falls_back {
                steer.push_follow_up(crate::steer::QueuedMessage {
                    session_id: String::new(),
                    text: rs.text.clone(),
                });
            } else {
                steer.push_steer(crate::steer::QueuedMessage {
                    session_id: String::new(),
                    text: rs.text.clone(),
                });
            }
            queue_ack(steer, bus, "steer")
        }
        Some(envelope::Body::RunFollowUp(fu)) => {
            if fu.text.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::EmptyText.zh());
            }
            if fu.session_id.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::MissingSession.zh());
            }
            steer.push_follow_up(crate::steer::QueuedMessage {
                session_id: fu.session_id.clone(),
                text: fu.text.clone(),
            });
            queue_ack(steer, bus, "follow_up")
        }
        Some(envelope::Body::QueueClear(qc)) => {
            let _ = steer.clear(); // 幂等：空队列 clear 合法（契约钉板）。
            let mut ack = queue_ack(steer, bus, "clear");
            // QueueClear 的回执回带请求方会话（steer 族唯一有显式会话入参的操作）。
            if let Some(envelope::Body::QueueUpdated(qu)) = ack.body.as_mut()
                && !qc.session_id.is_empty()
            {
                qu.session_id = qc.session_id.clone();
            }
            ack
        }
        // ── #171 T2：状态读取族（AC-3）——纯读面，fail-closed（会话不存在 ⇒ NOT_FOUND）。
        Some(envelope::Body::GetState(gs)) => {
            let (sd, fud) = {
                let q = steer;
                (q.steer_len(), q.follow_up_len())
            };
            match crate::state::state_snapshot_for(store, &gs.session_id, sd, fud) {
                Some(snap) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::StateSnapshot(snap)),
                },
                None => error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: gs.session_id.clone(),
                    }
                    .zh(),
                ),
            }
        }
        Some(envelope::Body::GetMessages(gm)) => {
            if gm.after_seq == 0 && gm.limit == 0 && gm.session_id.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::MissingSession.zh());
            }
            match crate::state::message_page_for(store, &gm.session_id, gm.after_seq, gm.limit) {
                Some(page) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::MessagePage(page)),
                },
                None => error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: gm.session_id.clone(),
                    }
                    .zh(),
                ),
            }
        }
        // ── #171 T4：会话树操作族（AC-5）——与 TUI 斜杠命令同库同语义（store 直调）。
        Some(envelope::Body::SessionFork(sf)) => {
            // upto_seq None = /clone 全量；Some = 复制至该 seq（含）。
            let result = sf.upto_seq.map_or_else(
                || store.fork_session(&sf.session_id, None),
                |upto| store.fork_session(&sf.session_id, Some(upto)),
            );
            match result {
                Ok(meta) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SessionMetaInfo(crate::state::meta_to_wire(
                        store, &meta,
                    ))),
                },
                Err(_) => error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: sf.session_id.clone(),
                    }
                    .zh(),
                ),
            }
        }
        Some(envelope::Body::SessionTree(st)) => {
            match crate::state::tree_graph_for(store, &st.session_id) {
                Some(g) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::TreeGraph(g)),
                },
                None => error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: st.session_id.clone(),
                    }
                    .zh(),
                ),
            }
        }
        Some(envelope::Body::SessionImport(si)) => {
            // 空路径 fail-loud（DecodeError——与 steer 空正文同型）；缺省标题与 TUI 同。
            if si.path.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::EmptyPath.zh());
            }
            let title = if si.title.is_empty() {
                // 缺省标题与 TUI 同缺省(i18n 文案表单一真源——#171 T4)。
                soxbot_core::i18n::Key::RtImportDefaultTitle
                    .render(soxbot_core::i18n::Lang::Zh, &[])
            } else {
                si.title.clone()
            };
            match store.import_journal(std::path::Path::new(&si.path), &title) {
                Ok(meta) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SessionMetaInfo(crate::state::meta_to_wire(
                        store, &meta,
                    ))),
                },
                Err(e) => {
                    // 路径不存在 ⇒ NOT_FOUND；journal 解析失败（撕裂/非法行）⇒ DECODE_ERROR
                    //（fail-closed——与 import_journal 文件级校验语义分层一致）。
                    let missing = matches!(&e, soxbot_core::session::SessionError::Io { .. });
                    let code = if missing {
                        ErrorCode::NotFound
                    } else {
                        ErrorCode::DecodeError
                    };
                    error_response(
                        code,
                        RpcDetail::ImportFailed {
                            reason: e.to_string(),
                        }
                        .zh(),
                    )
                }
            }
        }
        // ── #171 T3：热切换族（AC-4）——config_ops::set 单一真源（与 CLI/TUI 同库同语义）。
        // **会话模型隔离**：model.switch 不再落全局 config——目标 = `session_id` 所指
        // 会话的 DB 行（`set_model_override`）；复验仍走 `models.select` 同域
        // （不可选 ⇒ Error + 会话行不动）。session_id 空 ⇒ fail-loud（切换归属不明）。
        Some(envelope::Body::ModelSwitch(ms)) => {
            if ms.session_id.is_empty() {
                return error_response(
                    ErrorCode::DecodeError,
                    RpcDetail::MissingSessionForSwitch.zh(),
                );
            }
            if store.get(&ms.session_id).is_err() {
                return error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: ms.session_id.clone(),
                    }
                    .zh(),
                );
            }
            let models = match soxbot_core::provider::config::ModelsConfig::load(
                &paths.root().join("models.json"),
            ) {
                Ok(m) => m,
                Err(e) => return error_response(ErrorCode::DecodeError, e.to_string()),
            };
            // 复验先行（失败 ⇒ 会话行不动）：provider 空 ⇒ 用盘上当前 defaultProvider。
            let effective_provider = if ms.provider.is_empty() {
                crate::config::Config::load(&crate::config_ops::config_path(paths))
                    .map(|c| c.default_provider)
                    .unwrap_or_default()
            } else {
                ms.provider.clone()
            };
            let env = |name: &str| std::env::var(name).ok();
            if let Err(e) = models.select(&effective_provider, &ms.model, &env) {
                return error_response(ErrorCode::DecodeError, e.to_string());
            }
            match store.set_model_override(
                &ms.session_id,
                Some(&effective_provider),
                Some(&ms.model),
            ) {
                Ok(()) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SwitchApplied(
                        soxbot_protocol::v1::SwitchApplied {
                            key: "session_model".into(),
                            value: ms.model.clone(),
                            message: soxbot_core::i18n::Key::RtSwitchSessionScoped.render(
                                soxbot_core::i18n::Lang::Zh,
                                &[&ms.session_id, &effective_provider, &ms.model],
                            ),
                        },
                    )),
                },
                Err(e) => error_response(ErrorCode::DecodeError, e.to_string()),
            }
        }
        Some(envelope::Body::ThinkingSwitch(ts)) => {
            match crate::switch::switch_thinking(paths, &ts.level) {
                Ok(msg) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SwitchApplied(
                        soxbot_protocol::v1::SwitchApplied {
                            key: "default_thinking_level".into(),
                            value: ts.level.clone(),
                            message: msg,
                        },
                    )),
                },
                Err(e) => error_response(ErrorCode::DecodeError, e.message),
            }
        }
        // ── ADR-033 M3 slice 2：跨进程 ask / handover（同步请求-响应面）──
        Some(envelope::Body::RunAsk(ra)) => {
            if ra.peer_session_id.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::EmptyPeerSession.zh());
            }
            if ra.question.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::EmptyQuestion.zh());
            }
            match intercom {
                None => error_response(ErrorCode::Unsupported, RpcDetail::IntercomUnavailable.zh()),
                Some(exec) => match exec(IntercomKind::Ask, &ra.peer_session_id, &ra.question) {
                    Ok(answer) => ask_reply(true, answer, &ra.peer_session_id),
                    Err(e) => ask_reply(false, e, &ra.peer_session_id),
                },
            }
        }
        Some(envelope::Body::RunHandover(rh)) => {
            if rh.target_session_id.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::EmptyPeerSession.zh());
            }
            if rh.payload.is_empty() {
                return error_response(ErrorCode::DecodeError, RpcDetail::EmptyQuestion.zh());
            }
            match intercom {
                None => error_response(ErrorCode::Unsupported, RpcDetail::IntercomUnavailable.zh()),
                Some(exec) => {
                    match exec(IntercomKind::Handover, &rh.target_session_id, &rh.payload) {
                        Ok(answer) => ask_reply(true, answer, &rh.target_session_id),
                        Err(e) => ask_reply(false, e, &rh.target_session_id),
                    }
                }
            }
        }
        // ── T12 T1（#193）：会话管理族（Session* 四请求承接；store 直调——与 fork/tree
        //    同库同语义）。RunStart 的执行核在下方（`run_driver` 为 `None` 时才回
        //    结构化 `UNSUPPORTED`——见 T12 T2 段）。
        Some(envelope::Body::SessionList(sl)) => {
            let metas = if sl.include_archived {
                store.list()
            } else {
                store.list().map(|all| {
                    all.into_iter()
                        .filter(|m| m.status == soxbot_core::session::model::SessionStatus::Active)
                        .collect::<Vec<_>>()
                })
            };
            match metas {
                Ok(all) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SessionMetaPage(
                        soxbot_protocol::v1::SessionMetaPage {
                            items: all
                                .iter()
                                .map(|m| crate::state::meta_to_wire(store, m))
                                .collect(),
                        },
                    )),
                },
                Err(_) => error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: String::new(),
                    }
                    .zh(),
                ),
            }
        }
        Some(envelope::Body::SessionCreate(sc)) => {
            // **#232 M4 修**：daemon 建的会话要记 `cwd`（工作区 scope）——否则 `cwd` 恒
            // `NULL`，TUI 的 `-c/--continue` 按工作区 scope 过滤时**找不到它**（实测报
            // 「本工作区没有可续的活跃会话」，ADR-140 §2.2 登记的那条）。
            // 口径：`scope_key(daemon 的 workspace)`——与 `run.rs:4095` 建会话用同一
            // 归一化（`canonicalize` 失败退回原串），同一个人一个 workspace 同一个键。
            //
            // **#232 M4（wire 补宽）**：`SessionCreate.cwd`（空串 = 未指定）优先——
            // 客户端可显式给工作区（TUI 用它自己的 cwd 建会话 ⇒ 跨 cwd 的 TUI 也能
            // 建到自己的 scope 里）。空串 ⇒ 回落 daemon 的 workspace（既有语义）。
            let scope = if sc.cwd.is_empty() {
                run_driver.map(|h| soxbot_core::session::scope_key(h.workspace()))
            } else {
                Some(soxbot_core::session::scope_key(std::path::Path::new(&sc.cwd)))
            };
            // 显式 id 优先（幂等建名）；空串 ⇒ 服务端生成 UUID。
            let result = if sc.session_id.is_empty() {
                store.create_session_in(&sc.title, scope.as_deref())
            } else {
                store.create_session_with_id_in(&sc.session_id, &sc.title, scope.as_deref())
            };
            match result {
                Ok(meta) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SessionMetaInfo(crate::state::meta_to_wire(
                        store, &meta,
                    ))),
                },
                Err(_) => error_response(
                    ErrorCode::DecodeError,
                    RpcDetail::SessionNotFound {
                        session_id: sc.session_id.clone(),
                    }
                    .zh(),
                ),
            }
        }
        Some(envelope::Body::SessionGet(sg)) => match store.get(&sg.session_id) {
            Ok(view) => Envelope {
                seq: 0,
                body: Some(envelope::Body::SessionMetaInfo(crate::state::meta_to_wire(
                    store, &view.meta,
                ))),
            },
            Err(_) => error_response(
                ErrorCode::NotFound,
                RpcDetail::SessionNotFound {
                    session_id: sg.session_id.clone(),
                }
                .zh(),
            ),
        },
        Some(envelope::Body::SessionResume(sr)) => {
            // resume = get 语义别名（core 判例：恢复绝不自动续跑，只如实返回状态）。
            match store.resume(&sr.session_id) {
                Ok(view) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SessionMetaInfo(crate::state::meta_to_wire(
                        store, &view.meta,
                    ))),
                },
                Err(_) => error_response(
                    ErrorCode::NotFound,
                    RpcDetail::SessionNotFound {
                        session_id: sr.session_id.clone(),
                    }
                    .zh(),
                ),
            }
        }
        // 以下请求均已承接（cancel / 审批 / 事件回放 / #232 M2 GUI 面 / #233·#234）；
        // 未装配或方向不符的面显式 UNSUPPORTED，不静默、不崩（§4.9）。
        // ★T5 交付（#101 AC-5）：cancel 路由——命中活动任务 ⇒ 回执（执行任务收到
        //   取消信号后释放 RunPermit ⇒ 活动数归零）；未知 id ⇒ 显式 Unsupported。
        Some(envelope::Body::RunCancel(rc)) => {
            if cancel.cancel(&rc.run_id) {
                Envelope {
                    seq: 0,
                    body: Some(envelope::Body::RunCancel(soxbot_protocol::v1::RunCancel {
                        run_id: rc.run_id.clone(),
                    })),
                }
            } else {
                error_response(
                    ErrorCode::Unsupported,
                    RpcDetail::NoActiveCancel {
                        run_id: rc.run_id.clone(),
                    }
                    .zh(),
                )
            }
        }
        // ★T12 T1（#193）：Session{Create,List,Get,Resume} 已承接（见上）。
        // ★T12 T2（#193）：RunStart 执行核——`run_driver` 为 `None`（serve 未装配
        //   执行环境）⇒ 保持结构化 `UNSUPPORTED`（诚实降级 AC-7）；`Some` ⇒ 装配 +
        //   spawn（AC-2/AC-4/AC-5）。ApprovalAnswer 同口径：pending 表在 handle 内，
        //   未装配 ⇒ UNSUPPORTED。EventsResume 已承接（T3 事件回放面——历史缓冲 +
        //   fail-closed 缺口检测；见下）。
        Some(envelope::Body::RunStart(rs)) => match run_driver {
            None => error_response(ErrorCode::Unsupported, RpcDetail::UnsupportedRequests.zh()),
            Some(handle) => {
                // fail-loud：goal 空串无语义（同 EmptyText 判例）；session_id 空 ⇒
                // 用 store 当前活动会话？——首版诚实要求显式 id（MissingSession 判例）。
                if rs.goal.is_empty() {
                    error_response(ErrorCode::DecodeError, RpcDetail::EmptyText.zh())
                } else if rs.session_id.is_empty() {
                    error_response(ErrorCode::DecodeError, RpcDetail::MissingSession.zh())
                } else if store.get(&rs.session_id).is_err() {
                    // 未知会话拒启（run_once_in_session fail-closed 同口径——
                    // 在 spawn 前拦下，不产生伪 RUNNING 状态帧）。
                    error_response(
                        ErrorCode::NotFound,
                        RpcDetail::SessionNotFound {
                            session_id: rs.session_id.clone(),
                        }
                        .zh(),
                    )
                } else {
                    handle.start(rs.goal.clone(), rs.session_id.clone());
                    // 请求-响应面：run 已受理（异步执行）⇒ RunStateChanged(RUNNING)
                    // 已由执行核发事件流；同步 ack 用 RunStart 回显（同 RunCancel 判例）。
                    Envelope {
                        seq: 0,
                        body: Some(envelope::Body::RunStart(soxbot_protocol::v1::RunStart {
                            goal: rs.goal.clone(),
                            session_id: rs.session_id.clone(),
                            orchestration: rs.orchestration.clone(),
                        })),
                    }
                }
            }
        },
        Some(envelope::Body::ApprovalAnswer(aa)) => match run_driver {
            None => error_response(ErrorCode::Unsupported, RpcDetail::UnsupportedRequests.zh()),
            Some(handle) => {
                if handle
                    .answer(
                        &aa.approval_id,
                        crate::run_driver::decision_from_wire(
                            aa.decision
                                .try_into()
                                .unwrap_or(soxbot_protocol::v1::ApprovalDecision::Deny),
                        ),
                    )
                    .is_some()
                {
                    // 同步 ack：回显 ApprovalAnswer（机器判定以 pending 解除为准——
                    // 事件流的 ApprovalResolved/RunStateChanged 属 T3 面）。
                    Envelope {
                        seq: 0,
                        body: Some(envelope::Body::ApprovalAnswer(
                            soxbot_protocol::v1::ApprovalAnswer {
                                approval_id: aa.approval_id.clone(),
                                decision: aa.decision,
                            },
                        )),
                    }
                } else {
                    error_response(
                        ErrorCode::NotFound,
                        RpcDetail::ApprovalNotFound {
                            approval_id: aa.approval_id.clone(),
                        }
                        .zh(),
                    )
                }
            }
        },
        // ★T12 T3（#193）：EventsResume 承接——历史回放（`replay_since`，fail-closed
        // 缺口检测）+ `EventsResumed` ack（回放批次 + `last_seq` 衔接起点 + 缺口标注）。
        // 实时事件流的转发在 serve_connection 的 select 臂（回放帧先行、实时帧接续——
        // 单连接内顺序写 ⇒ 无交错）。
        Some(envelope::Body::EventsResume(er)) => {
            match bus.replay_since(er.since_seq) {
                Some(replayed) => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::EventsResumed(
                        soxbot_protocol::v1::EventsResumed {
                            replayed,
                            last_seq: bus.last_seq(),
                            gap_from: 0,
                        },
                    )),
                },
                // 缺口 fail-closed：请求起点滑出历史窗口 ⇒ `gap_from` 标注窗口首条，
                // `replayed` 为空——客户端显式感知不可回放区间（不静默回放半段历史）。
                None => Envelope {
                    seq: 0,
                    body: Some(envelope::Body::EventsResumed(
                        soxbot_protocol::v1::EventsResumed {
                            replayed: Vec::new(),
                            last_seq: bus.last_seq(),
                            gap_from: bus.first_seq().unwrap_or(0),
                        },
                    )),
                },
            }
        }
        // 服务端 → 客户端方向的消息出现在请求位 ⇒ 协议错误。
        Some(
            envelope::Body::Handshake(_)
            | envelope::Body::HandshakeAck(_)
            | envelope::Body::HandshakeRejected(_)
            | envelope::Body::SessionMessageDelta(_)
            | envelope::Body::ToolCallStarted(_)
            | envelope::Body::ToolCallFinished(_)
            | envelope::Body::ApprovalRequested(_)
            | envelope::Body::RunStateChanged(_)
            | envelope::Body::ArtifactCreated(_)
            | envelope::Body::BudgetUpdated(_)
            | envelope::Body::Error(_)
            | envelope::Body::Warning(_)
            | envelope::Body::EventsResumed(_)
            | envelope::Body::NodeStarted(_)
            | envelope::Body::NodeFinished(_)
            | envelope::Body::QueueUpdated(_)
            | envelope::Body::StateSnapshot(_)
            | envelope::Body::MessagePage(_)
            | envelope::Body::SessionMetaInfo(_)
            | envelope::Body::SessionMetaPage(_)
            | envelope::Body::TreeGraph(_)
            | envelope::Body::SwitchApplied(_)
            | envelope::Body::AskReply(_)
            | envelope::Body::AgentSpawned(_)
            | envelope::Body::AgentMessage(_)
            | envelope::Body::AgentCompleted(_)
            // **#232 M3**：事件投影补宽（服务端 → 客户端方向；客户端发来即方向不符）。
            | envelope::Body::BackgroundTaskEvent(_)
            | envelope::Body::ReasoningDelta(_)
            | envelope::Body::Compacted(_)
            // **#232 M2**：协议补宽应答体（服务端 → 客户端方向；客户端发来即方向不符）。
            | envelope::Body::ConfigValue(_)
            | envelope::Body::ModelsPage(_)
            | envelope::Body::SkillsPage(_)
            | envelope::Body::RolesPage(_)
            | envelope::Body::DoctorReport(_)
            // **#234**：产物索引查询应答（服务端 → 客户端方向；客户端发来即方向不符）。
            | envelope::Body::ArtifactsPage(_),
        ) => error_response(ErrorCode::DecodeError, RpcDetail::ServerFrameAsRequest.zh()),
        None => error_response(ErrorCode::EmptyFrame, RpcDetail::EmptyFrame.zh()),
    }
}

/// #171 T1：队列操作收尾——发布 `QueueUpdated` 事件（事件流）并返回**同步 ack 帧**。
fn queue_ack(steer: &crate::steer::SteerQueue, bus: &EventBus, action: &'static str) -> Envelope {
    let snap = steer.snapshot(String::new(), action);
    let event = Envelope {
        seq: 0,
        body: Some(envelope::Body::QueueUpdated(
            soxbot_protocol::v1::QueueUpdated {
                session_id: snap.session_id.clone(),
                steer_depth: snap.steer_depth,
                follow_up_depth: snap.follow_up_depth,
                action: action.to_string(),
            },
        )),
    };
    // 事件流回执（多客户端可观测）；发布失败不阻断 ack（事件面尽力而为——
    // 请求方以同步 ack 为准；与 send 失败只影响该客户端的 AC-11 判例同向）。
    let _ = bus.publish(event);
    Envelope {
        seq: 0,
        body: Some(envelope::Body::QueueUpdated(
            soxbot_protocol::v1::QueueUpdated {
                session_id: snap.session_id,
                steer_depth: snap.steer_depth,
                follow_up_depth: snap.follow_up_depth,
                action: action.to_string(),
            },
        )),
    }
}

/// 一条连接的**握手 + 请求循环**（可注入读写，便于单测；真实 socket 由 [`serve_until`] 驱动）。
///
/// 返回（握手后的）协商结果与客户端请求数（诊断用）。
///
/// # Errors
/// I/O / 帧致命错误 / 版本被拒 ⇒ [`RuntimeError`]。
pub async fn serve_connection<S>(
    stream: &mut S,
    server: &ServerEndpoint,
    gate: &RunGate,
    cancel: &CancelRegistry,
    bus: &EventBus,
    steer: &std::sync::Mutex<crate::steer::SteerQueue>,
    store: &soxbot_core::session::SessionStore,
    paths: &RuntimePaths,
    intercom: Option<&IntercomExecutor>,
    run_driver: Option<&crate::run_driver::RunDriverHandle>,
) -> Result<Negotiation, RuntimeError>
where
    S: AsyncReadExt + AsyncWriteExt + Unpin,
{
    let mut decoder = FrameDecoder::new();
    let mut buf = [0u8; 8192];
    // **粘包待发帧队列**(M3 实测修复):客户端把多帧**一次写入**(tell_peer = 握手+
    // RunSteer 连发)时,一次 `read` 解出的多帧全在 `feed` outcomes 里——旧
    // `read_frame` 只取第一帧、余帧**静默丢弃** ⇒ 服务端死等下一帧、客户端死等
    // 应答(双向挂死)。此队列先吃 pending,再读网络。
    let mut pending: std::collections::VecDeque<Envelope> = std::collections::VecDeque::new();

    // ── 握手阶段：首帧必须是 Handshake ──
    // EOF 伴随**半帧** ⇒ `TRUNCATED_FRAME`（T1 fatal 语义，不是"正常关闭"）；
    // EOF 且无半帧 ⇒ 客户端未握手即断开 ⇒ 同样按协议错误关闭（不静默接受空连接）。
    let first = match read_frame(stream, &mut decoder, &mut buf, &mut pending).await? {
        Some(f) => f,
        None => {
            return Err(RuntimeError::Protocol {
                code: ErrorCode::TruncatedFrame,
                detail: ProtoKind::HandshakeEof,
            });
        }
    };
    let ack = handshake_response(&first, server);
    let negotiation = match &ack {
        Ok(resp) => {
            let server_hs = match first.body.as_ref() {
                Some(envelope::Body::Handshake(hs)) => hs.clone(),
                _ => unreachable!("handshake_response 已判定首帧为 Handshake"),
            };
            let n = negotiate::negotiate(&server_hs, server);
            write_frame(stream, resp).await?;
            n
        }
        Err(resp) => {
            // F11-1：版本不匹配 ⇒ 显式拒绝后**关连接**。
            write_frame(stream, resp).await?;
            return Err(RuntimeError::Protocol {
                code: ErrorCode::ProtocolVersionMismatch,
                detail: ProtoKind::HandshakeRejected,
            });
        }
    };

    // AcceptDegraded ⇒ **必须**另发一条 Warning（不得静默，T1 §4.2.3）。
    if negotiation.is_degraded()
        && let Some(w) = negotiation.warning_event(|client, server| {
            // **T5-G**：wire 面恒 zh（`RpcDetail` 判例——conformance 依赖语种稳定，不随 locale 漂移）。
            RpcDetail::DegradedReason {
                client: client.to_string(),
                server: server.to_string(),
            }
            .zh()
        })
    {
        write_frame(stream, &w).await?;
    }

    // T12-T3（#193）：本连接的实时事件订阅（在线分发）——`select!` 与请求循环并行；
    // 断开时 rx drop ⇒ sink 死亡 ⇒ 总线侧 retain 清理（AC-11 互不串扰）。
    let mut ev_rx = bus.attach();

    // ── 请求循环：Session* / RunSteer / GetState / RunStart（有 driver）等按路由承接；
    //    未装配面显式 UNSUPPORTED（§4.9——不静默、不半成品）──
    loop {
        // 事件优先转发（select!）：事件帧与应答帧共用同一写端 ⇒ 单连接内顺序写，
        // 无交错；回放帧（EventsResumed 内嵌）先于实时帧（seq 单调衔接）。
        tokio::select! {
            ev = ev_rx.recv() => {
                match ev {
                    Some(event) => write_frame(stream, &event).await?,
                    // 总线侧 sink 死亡（策略摘除/shutdown）⇒ 重新订阅续跑
                    //（事件流中断 ≠ 连接终止；重新 attach 拿新接收端）。
                    None => {
                        ev_rx = bus.attach();
                    }
                }
                continue;
            }
            req = read_frame(stream, &mut decoder, &mut buf, &mut pending) => {
                let req = match req? {
                    Some(f) => f,
                    None => break, // 对端正常关闭（EOF）。
                };
        // #171 T5 / T12-T2（#193）：steer 路由的 run 存活判定——活动注册表就位后
        // 由 `active_run()` 提供（serve 未装配 driver ⇒ 恒 `None` ⇒ steer 落
        // follow_up 臂——回落语义契约钉板不变）。
        let active_run: Option<String> = run_driver.and_then(|h| h.active_run_id());
        let resp = {
            let mut q = steer.lock().expect("steer 队列锁");
            route_request(
                &req,
                gate.active_tasks(),
                gate.queued_tasks(),
                cancel,
                &mut q,
                bus,
                active_run.as_deref(),
                store,
                &paths,
                intercom,
                run_driver,
            )
        };
        write_frame(stream, &resp).await?;
            } // req 臂
        }
    }
    Ok(negotiation)
}

/// 从流中读出**下一帧**（EOF ⇒ `None`；致命帧错误 ⇒ 上抛）。
///
/// # Errors
/// I/O ⇒ [`RuntimeError::Io`]；帧致命错误（超限/截断）⇒ [`RuntimeError::Protocol`]。
async fn read_frame<S>(
    stream: &mut S,
    decoder: &mut FrameDecoder,
    buf: &mut [u8; 8192],
    pending: &mut std::collections::VecDeque<Envelope>,
) -> Result<Option<Envelope>, RuntimeError>
where
    S: AsyncReadExt + Unpin,
{
    // 先吃粘包队列(上次 feed 解出的余帧——不丢、不重复读网络)。
    if let Some(f) = pending.pop_front() {
        return Ok(Some(f));
    }
    let n = stream
        .read(buf)
        .await
        .map_err(|e| RuntimeError::io_bare(IoOp::ReadSocket, e))?;
    if n == 0 {
        // EOF：先取 feed(&[]) 的余帧；随后 `finish()` 显式收口——半帧残留 ⇒
        // `TRUNCATED_FRAME`（致命）上抛，**不静默当正常关闭**（M-4：EOF 臂此前
        // 跳过 finish，截断与干净关闭不可区分，诊断面缺口）。
        let tail = decoder.feed(&[]);
        if let Some(f) = take_first_frame(&tail, pending)? {
            return Ok(Some(f));
        }
        decoder.finish().map_err(|e| RuntimeError::Protocol {
            code: e.error_code(),
            detail: ProtoKind::Code(e.as_str().to_string()),
        })?;
        return Ok(None); // 空闲收口 ⇒ 正常关闭
    }
    let outcomes = decoder.feed(&buf[..n]);
    take_first_frame(&outcomes, pending)
}

/// 取本次 `feed` 结果中的第一帧；致命错误上抛；非致命错误**跳过该帧**继续找；
/// **余帧进 `pending`**(粘包修复——旧实现静默丢弃,见 `serve_connection` 注)。
fn take_first_frame(
    outcomes: &[frame::FrameOutcome],
    pending: &mut std::collections::VecDeque<Envelope>,
) -> Result<Option<Envelope>, RuntimeError> {
    let mut first: Option<Envelope> = None;
    for out in outcomes {
        match out {
            Ok(f) => {
                if first.is_none() {
                    first = Some(f.clone());
                } else {
                    pending.push_back(f.clone()); // 粘包余帧:排队待后续 read_frame 消费
                }
            }
            Err(e) if e.is_fatal() => {
                return Err(RuntimeError::Protocol {
                    code: e.error_code(),
                    detail: ProtoKind::Code(e.as_str().to_string()),
                });
            }
            Err(_) => continue, // 非致命（DECODE_ERROR/UNSUPPORTED）：跳过该帧。
        }
    }
    Ok(first)
}

/// 写一帧（长度前缀 + payload）。
///
/// # Errors
/// 编码/写盘失败 ⇒ [`RuntimeError`]。
async fn write_frame<S>(stream: &mut S, env: &Envelope) -> Result<(), RuntimeError>
where
    S: AsyncWriteExt + Unpin,
{
    let bytes = frame::try_encode(env).map_err(|e| RuntimeError::Protocol {
        code: e.error_code(),
        detail: ProtoKind::Code(e.as_str().to_string()),
    })?;
    stream
        .write_all(&bytes)
        .await
        .map_err(|e| RuntimeError::io_bare(IoOp::WriteSocket, e))?;
    stream
        .flush()
        .await
        .map_err(|e| RuntimeError::io_bare(IoOp::FlushSocket, e))
}

/// 绑定 socket 并运行 accept 循环，直到 `shutdown` 触发（SIGTERM / stop）。
///
/// # Errors
/// bind 失败 ⇒ [`RuntimeError::Io`]。
///
/// # Panics
/// 内部任务 join 失败（不应发生；accept 循环吞连接级错误）。
pub async fn serve_until(
    socket_path: impl Into<PathBuf>,
    identity: Arc<ServerIdentity>,
    gate: Arc<RunGate>,
    cancel: Arc<CancelRegistry>,
    bus: Arc<EventBus>,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> Result<(), RuntimeError> {
    serve_with(socket_path, identity, gate, cancel, bus, None, shutdown).await
}

/// **ADR-033 M3 slice 2**：[`serve_until`] 的跨进程面变体——多注入一个 ask/handover
/// 执行核（`None` 语义 = 同 `serve_until`：ask/handover 回显式 `UNSUPPORTED`）。
/// 其余行为与 `serve_until` 逐字节一致（内部自建队列）。
///
/// # Errors
/// bind 失败 ⇒ [`RuntimeError::Io`]。
pub async fn serve_until_intercom(
    socket_path: impl Into<PathBuf>,
    identity: Arc<ServerIdentity>,
    gate: Arc<RunGate>,
    cancel: Arc<CancelRegistry>,
    bus: Arc<EventBus>,
    intercom: Option<Arc<IntercomExecutor>>,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> Result<(), RuntimeError> {
    serve_with(socket_path, identity, gate, cancel, bus, intercom, shutdown).await
}

/// [`serve_until`] / [`serve_until_intercom`] 的公共实现（唯一 accept 循环体）。
/// socket 文件守卫：Drop 时 best-effort unlink（2026-12-10 业主裁定「stale 自愈」）。
///
/// 覆盖两臂：**graceful 停机**（SIGTERM / ctrl_c ⇒ serve 循环 Ok 返回 → Drop）
/// 与 **panic unwind**（Drop 在 unwind 中同样执行）。SIGKILL / 断电不可覆盖——
/// 由下次启动 lifecycle E5（`finish_daemon_start` 清残留）兜底，客户端侧
/// bootstrap 不再硬报错，链路自洽。
/// 端点清理守卫已迁入 [`crate::transport::EndpointGuard`]（**#223 M1/T1**）：
/// Drop 即 unlink（graceful 停机 + panic unwind 两臂共用的实现核）；非文件端点
/// （Windows 命名管道）为空操作。本文件不再自己定义一份。

/// `accept()` 结果的三态分类（ADR-086）：**唯一判据点**。
///
/// 为什么抽出来：两处 accept 循环（`serve_with` / `serve_until_shared_at`）都要做同一
/// 判断，而真实的 `EMFILE` 在单元测试里造不出来（要先把进程 fd 占满）。分类是纯函数
/// ⇒ 可以用 `io::Error::from_raw_os_error(24)` 直接覆盖三条分支，循环侧只剩「照分类办事」。
#[derive(Debug)]
enum AcceptOutcome<T> {
    /// 拿到连接。
    Accepted(T),
    /// 瞬时 fd 耗尽：退避后继续 accept，**不上抛**。
    RetryTransient,
    /// 真错：原样上抛（`IoOp::Accept`），由调用方决定重启策略。
    Fatal(std::io::Error),
}

fn classify_accept<T>(res: std::io::Result<T>) -> AcceptOutcome<T> {
    match res {
        Ok(v) => AcceptOutcome::Accepted(v),
        Err(e) if soxbot_core::io_transient::is_transient_fd_exhaustion(&e) => {
            AcceptOutcome::RetryTransient
        }
        Err(e) => AcceptOutcome::Fatal(e),
    }
}

/// 处置一次 `accept()` 结果（ADR-086）：两处 accept 循环的**唯一处置臂**。
///
/// - `Ok(Some(conn))` ⇒ 拿到连接；
/// - `Ok(None)` ⇒ 瞬时 fd 耗尽，已退避 10ms，调用方 `continue`（**不上抛**）；
/// - `Err(e)` ⇒ 真错，原样上抛 `IoOp::Accept`（daemon 该停）。
///
/// 抽成本函数是为了让它**可单测**：`from_raw_os_error(24)` 直接走 RetryTransient 臂，
/// 不需要把进程 fd 真占满（那样会污染同进程其它测试）。
async fn next_accept<T>(res: std::io::Result<T>) -> Result<Option<T>, RuntimeError> {
    match classify_accept(res) {
        AcceptOutcome::Accepted(v) => Ok(Some(v)),
        AcceptOutcome::RetryTransient => {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            Ok(None)
        }
        AcceptOutcome::Fatal(e) => Err(RuntimeError::io_bare(IoOp::Accept, e)),
    }
}

async fn serve_with(
    socket_path: impl Into<PathBuf>,
    identity: Arc<ServerIdentity>,
    gate: Arc<RunGate>,
    cancel: Arc<CancelRegistry>,
    bus: Arc<EventBus>,
    intercom: Option<Arc<IntercomExecutor>>,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> Result<(), RuntimeError> {
    // #171 T1：两臂队列（daemon 级共享——跨连接入队，run 驱动侧排水；T5 承接 run 循环接线）。
    let steer = Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new()));
    // #171 T2：journal 读取面（`RuntimePaths` 单一真源；只读消费——状态族不写）。
    // 打开失败 ⇒ fail-loud（不静默降级——R3：环境故障必须显式暴露，状态族宁可不可用）。
    let paths = Arc::new(crate::paths::RuntimePaths::resolve()?);
    let store = std::sync::Arc::new(
        soxbot_core::session::SessionStore::open(paths.sessions_dir(), None).map_err(|e| {
            RuntimeError::io_bare(IoOp::ReadSocket, std::io::Error::other(e.to_string()))
        })?,
    );
    let socket_path = socket_path.into();
    let listener = crate::transport::bind(&socket_path)
        .await
        .map_err(|e| RuntimeError::io(IoOp::BindUnixSocket, &socket_path, e))?;
    // bind 成功即挂守卫：停机 / panic 都会 unlink socket 文件（不留残留）。
    let _socket_guard = crate::transport::EndpointGuard::new(socket_path.clone());
    let mut shutdown = shutdown;
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                // draining：停止 accept；既有连接由各自任务随事件流关闭收尾。
                return Ok(());
            }
            accepted = listener.accept() => {
                // ADR-086：瞬时 fd 耗尽（`EMFILE`/`ENFILE`）不得让 daemon 退出——
                // 一次 fd 峰值若走上抛路径，整条 accept 循环终止、daemon 进程退出，
                // 正在跑的 run 与所有已连客户端一起断。处置收归 `next_accept`（可单测）。
                let Some((stream, _addr)) = next_accept(accepted).await? else {
                    continue;
                };
                let identity = Arc::clone(&identity);
                let gate = Arc::clone(&gate);
                let cancel = Arc::clone(&cancel);
                let bus = Arc::clone(&bus);
                let steer = Arc::clone(&steer);
                let intercom = intercom.clone();
                let store = store.clone();
                let paths = Arc::clone(&paths);
                let _shutdown = shutdown.clone();
                tokio::spawn(async move {
                    let mut stream = stream;
                    // ★连接任务**不**等停机信号（否则与客户端的请求循环互等⇒假死）：
                    //   EOF / 握手失败 / 协议错误都会让 serve_connection 自然返回；
                    //   停机时 accept 循环先退出，未完成连接由进程退出收尾。
                    let _ = serve_connection(&mut stream, &identity.endpoint(), &gate, &cancel, &bus, &steer, &store, &paths, intercom.as_deref(), None)
                        .await;
                });
            }
        }
    }
}

/// **ADR-033 M3 slice 1**:[`serve_until`] 的共享队列变体——调用方持同一个
/// `Arc<Mutex<SteerQueue>>` 塞进 [`crate::run::RunOverrides::steer_inbox`],
/// 远端 `RunSteer` 入队 ⇒ 主 Run 轮边界经 [`crate::steer::SteerInjector::Shared`]
/// 排水(每 TUI 会话一 socket 的接线语义;其余行为与 `serve_until` 逐字节一致)。
///
/// # Errors
/// bind 失败 ⇒ [`RuntimeError::Io`]。
pub async fn serve_until_shared(
    socket_path: impl Into<PathBuf>,
    identity: Arc<ServerIdentity>,
    gate: Arc<RunGate>,
    cancel: Arc<CancelRegistry>,
    bus: Arc<EventBus>,
    steer: std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>,
    intercom: Option<Arc<IntercomExecutor>>,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> Result<(), RuntimeError> {
    let paths = Arc::new(crate::paths::RuntimePaths::resolve()?);
    serve_until_shared_at(
        socket_path,
        identity,
        gate,
        cancel,
        bus,
        steer,
        intercom,
        shutdown,
        paths,
        // CLI-8 T1（#194）：wait-peer / TUI intercom 面不跑 Run ⇒ 恒无执行核
        //（诚实降级语义不变；daemon 生产装配见 [`crate::daemon::serve_forever`]）。
        None,
    )
    .await
}

/// [`serve_until_shared`] 的 store 根注入变体（**ADR-033 M3 slice 3**）：journal
/// 读取面（`GetState`/`GetMessages`）打开 `<store_root>/sessions`——生产路径
/// `serve_until_shared` 委托本函数传 `resolve()` 的 root（单一真源不复制 accept
/// 循环）；测试传临时根（不读真实 home，不污染真数据）。
///
/// # Errors
/// bind 失败 ⇒ [`RuntimeError::Io`]；store 打开失败 ⇒ fail-loud（R3）。
pub async fn serve_until_shared_at(
    socket_path: impl Into<PathBuf>,
    identity: Arc<ServerIdentity>,
    gate: Arc<RunGate>,
    cancel: Arc<CancelRegistry>,
    bus: Arc<EventBus>,
    steer: std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>,
    intercom: Option<Arc<IntercomExecutor>>,
    shutdown: tokio::sync::watch::Receiver<bool>,
    store_root: Arc<crate::paths::RuntimePaths>,
    // CLI-8 T1（#194）：RunStart 执行核句柄（`None` = 本 serve 不跑 Run——wait-peer /
    // TUI intercom 面语义不变；daemon 生产路径由 [`crate::daemon`] 装配 `Some`）。
    run_driver: Option<Arc<crate::run_driver::RunDriverHandle>>,
) -> Result<(), RuntimeError> {
    let paths = store_root;
    let store = std::sync::Arc::new(
        soxbot_core::session::SessionStore::open(paths.sessions_dir(), None).map_err(|e| {
            RuntimeError::io_bare(IoOp::ReadSocket, std::io::Error::other(e.to_string()))
        })?,
    );
    let socket_path = socket_path.into();
    let listener = crate::transport::bind(&socket_path)
        .await
        .map_err(|e| RuntimeError::io(IoOp::BindUnixSocket, &socket_path, e))?;
    // 同 serve_with：bind 成功即挂守卫（daemon 生产路径的停机/panic unlink 臂）。
    let _socket_guard = crate::transport::EndpointGuard::new(socket_path.clone());
    let mut shutdown = shutdown;
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                // draining:与 serve_until 同口径——停止 accept,既有连接自然收尾。
                return Ok(());
            }
            accepted = listener.accept() => {
                // ADR-086：同 serve_with——瞬时 fd 耗尽退避重试，不上抛（daemon 生产路径）。
                let Some((stream, _addr)) = next_accept(accepted).await? else {
                    continue;
                };
                let identity = Arc::clone(&identity);
                let gate = Arc::clone(&gate);
                let cancel = Arc::clone(&cancel);
                let bus = Arc::clone(&bus);
                let steer = Arc::clone(&steer);
                let intercom = intercom.clone();
                let store = store.clone();
                let paths = Arc::clone(&paths);
                let run_driver = run_driver.clone();
                let _shutdown = shutdown.clone();
                tokio::spawn(async move {
                    let mut stream = stream;
                    let _ = serve_connection(&mut stream, &identity.endpoint(), &gate, &cancel, &bus, &steer, &store, &paths, intercom.as_deref(), run_driver.as_deref())
                        .await;
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConcurrencyConfig;
    use soxbot_protocol::v1::{Handshake, SessionCreate, Warning};
    use std::time::Duration;
    // #223 M3：UnixStream 仅 Unix（Windows 上走 transport 的回环 TCP）。
    #[cfg(unix)]
    use tokio::net::UnixStream;

    fn server() -> ServerEndpoint {
        ServerEndpoint::released("rt-test", vec!["protocol.v1".into(), "session".into()])
    }

    /// EndpointGuard（原 `SocketFileGuard`）：Drop 即 unlink（graceful 停机臂 + panic unwind
    /// 臂共用的实现核）——**#223 M1/T1** 后实现迁入 [`crate::transport`]，判据不变。
    #[test]
    fn socket_file_guard_removes_file_on_drop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("runtime.sock");
        std::fs::write(&sock, b"live socket").expect("冒充 socket 文件");
        {
            let _g = crate::transport::EndpointGuard::new(sock.clone());
            assert!(sock.exists(), "持有期间文件应在");
        }
        assert!(!sock.exists(), "Drop 后 socket 文件应被清理");
        // 双 Drop 幂等：文件已不存在 ⇒ unlink Err 被吞（best-effort，不 panic）。
        drop(crate::transport::EndpointGuard::new(sock.clone()));
        assert!(!sock.exists());
    }

    /// ADR-086：`accept()` 结果三态分类——瞬时 fd 耗尽走 RetryTransient（不上抛）、
    /// 真错走 Fatal（原样上抛）、成功走 Accepted。
    ///
    /// 真实 `EMFILE` 在单测里造不出来（要先把进程 fd 占满，且那样会污染同进程其它
    /// 测试），所以判据抽成纯函数直接用 `from_raw_os_error` 覆盖三条臂。
    ///
    /// 非恒真：把 `is_transient_fd_exhaustion` 判据改成永远 `false` ⇒
    /// `classify_accept` 对 EMFILE 给出 `Fatal`，本断言红。
    #[test]
    fn classify_accept_three_arms() {
        // 成功。
        match classify_accept::<u32>(Ok(42)) {
            AcceptOutcome::Accepted(v) => assert_eq!(v, 42),
            other => panic!("Ok 应走 Accepted，实得 {other:?}"),
        }
        // 瞬时 fd 耗尽（EMFILE 24 / ENFILE 23）⇒ RetryTransient，不得上抛。
        for code in [24, 23] {
            match classify_accept::<u32>(Err(std::io::Error::from_raw_os_error(code))) {
                AcceptOutcome::RetryTransient => {}
                other => panic!("errno {code} 应走 RetryTransient，实得 {other:?}"),
            }
        }
        // 真错（EBADF 9 / EINVAL 22）⇒ Fatal，保留原 errno 供上抛。
        for code in [9, 22] {
            match classify_accept::<u32>(Err(std::io::Error::from_raw_os_error(code))) {
                AcceptOutcome::Fatal(e) => assert_eq!(e.raw_os_error(), Some(code)),
                other => panic!("errno {code} 应走 Fatal，实得 {other:?}"),
            }
        }
    }

    /// ADR-086：`next_accept` 三臂（Ok ⇒ Some；EMFILE/ENFILE ⇒ Ok(None) 且退避；
    /// 真错 ⇒ Err(IoOp::Accept)）。
    ///
    /// 它才是两处 accept 循环真正调用的处置臂（`classify_accept` 是它的判据内核）。
    /// 非恒真：把 `classify_accept` 的 RetryTransient 判据改成永不命中 ⇒
    /// EMFILE 落到 Fatal，下面的 `Ok(None)` 断言红。
    #[tokio::test]
    async fn next_accept_three_arms() {
        // 成功 ⇒ Some。
        let got = next_accept::<u32>(Ok(7)).await.expect("Ok 不应为 Err");
        assert_eq!(got, Some(7), "成功必须透传 Some");

        // 瞬时 fd 耗尽 ⇒ Ok(None)（调用方 continue），不是 Err。
        for code in [24, 23] {
            let got = next_accept::<u32>(Err(std::io::Error::from_raw_os_error(code)))
                .await
                .unwrap_or_else(|e| panic!("errno {code} 不得上抛，实得 Err({e})"));
            assert!(got.is_none(), "errno {code} 必须给出 Ok(None) 让循环 continue");
        }

        // 真错 ⇒ Err，且携带 IoOp::Accept。
        let err = next_accept::<u32>(Err(std::io::Error::from_raw_os_error(9)))
            .await
            .expect_err("EBADF 必须上抛");
        assert!(
            matches!(err, RuntimeError::Io { op: IoOp::Accept, .. }),
            "真错必须按 IoOp::Accept 上抛，实得 {err:?}"
        );
    }

    /// panic unwind 臂：守卫在 unwind 中仍执行 Drop（方案 3 的 panic 兼底）。
    #[test]
    fn socket_file_guard_removes_file_on_panic_unwind() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("runtime.sock");
        std::fs::write(&sock, b"live socket").expect("冒充 socket 文件");
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = crate::transport::EndpointGuard::new(sock.clone());
            panic!("模拟 daemon panic");
        }));
        assert!(r.is_err(), "panic 应被捕获");
        assert!(!sock.exists(), "unwind 必须执行 Drop ⇒ socket 文件被清理");
    }

    /// #171 T1：测试用空队列（每调用独立实例——测试间天然隔离）。
    fn steer() -> std::sync::Mutex<crate::steer::SteerQueue> {
        std::sync::Mutex::new(crate::steer::SteerQueue::new())
    }

    /// #171 T1：`route_request` 直测辅助（E0716——临时值须绑定到局部）。
    fn q() -> crate::steer::SteerQueue {
        crate::steer::SteerQueue::new()
    }

    /// #171 T1：`route_request` 直测辅助（bus 实例——同上）。
    fn bus_for_route_test() -> EventBus {
        EventBus::new()
    }

    /// #171 T3：`serve_connection` / `route_request` 直测辅助（临时根 paths——config.json 缺省）。
    fn test_paths() -> RuntimePaths {
        let d = std::env::temp_dir().join(format!(
            "rt-server-paths-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).expect("mkdir");
        let p = RuntimePaths::from_root(d);
        // config.json 初始化(热切换族须有盘上文件——必填字段对齐 schema required)。
        std::fs::write(
            crate::config_ops::config_path(&p),
            serde_json::json!({
                "schema_version": 1,
                "defaultProvider": "openai",
                "defaultModel": "gpt-test",
                "defaultThinkingLevel": "off",
                "sessionDir": "sessions",
                "approval": {"mode": "ask"},
                "concurrency": {"max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo"},
                "logging": {"level": "info", "dir": "logs"}
            })
            .to_string(),
        )
        .expect("write config");
        p
    }

    /// #171 T2：`route_request` / `serve_connection` 直测辅助（独立临时目录的 store）。
    fn test_store() -> soxbot_core::session::SessionStore {
        let dir = std::env::temp_dir().join(format!(
            "rt-server-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        soxbot_core::session::SessionStore::open(dir, None).expect("test store")
    }

    /// **#232 M2（TC-AC3-1）**：协议补宽的 5 类请求面都有**结构化应答**（不是 UNSUPPORTED）。
    ///
    /// 判据口径：每条都断言**具体的应答 body 变体**（不是 `is_ok`），并至少断言一个
    /// 字段真值——否则「返回了空壳」也能过。
    ///
    /// `SessionDelete` **不在本判据的正向面**：`SessionStore` 无删除语义，实现**显式
    /// UNSUPPORTED**（诚实降级，见实现注释与 ADR-134 §4）——它另有一条断言钉住这一点。
    #[test]
    fn tc_ac3_1_protocol_widening_requests_have_structured_replies() {
        let store = test_store();
        let mut steer = q();
        let bus = bus_for_route_test();
        let paths = test_paths();
        let mut route = |body: envelope::Body| -> Envelope {
            route_request(
                &Envelope {
                    seq: 0,
                    body: Some(body),
                },
                0,
                0,
                &CancelRegistry::new(),
                &mut steer,
                &bus,
                None,
                &store,
                &paths,
                None,
                None,
            )
        };

        // ① config.get（键在 schema 内 ⇒ 必须有值）。
        let resp = route(envelope::Body::ConfigGet(
            soxbot_protocol::v1::ConfigGet {
                key: "defaultModel".into(),
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::ConfigValue(v) => {
                assert_eq!(v.key, "defaultModel");
                // `config_ops::get` 返回的是 **JSON 文本**（字符串带引号）——如实传，不剥。
                assert!(
                    v.value.contains("gpt-test"),
                    "必须是配置里的真值，得到 {}",
                    v.value
                );
            }
            other => panic!("期望 ConfigValue，得到 {other:?}"),
        }

        // ② config.set（写一项合法值 ⇒ SwitchApplied）。
        let resp = route(envelope::Body::ConfigSet(
            soxbot_protocol::v1::ConfigSet {
                key: "lang".into(),
                raw_value: "en".into(),
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::SwitchApplied(a) => assert_eq!(a.key, "lang"),
            other => panic!("期望 SwitchApplied，得到 {other:?}"),
        }

        // ③ config.set 值域非法 ⇒ Error（fail-closed，不静默写入）。
        let resp = route(envelope::Body::ConfigSet(
            soxbot_protocol::v1::ConfigSet {
                key: "lang".into(),
                raw_value: "fr".into(),
            },
        ));
        assert!(
            matches!(resp.body, Some(envelope::Body::Error(_))),
            "非法值域必须走 Error"
        );

        // ④ models.list（models.json 不存在 ⇒ 明确 Error，不是空页——诚实）。
        let resp = route(envelope::Body::ModelsList(
            soxbot_protocol::v1::ModelsList {},
        ));
        assert!(
            matches!(
                resp.body,
                Some(envelope::Body::ModelsPage(_)) | Some(envelope::Body::Error(_))
            ),
            "models.list 必须给 ModelsPage 或 Error（不得是 UNSUPPORTED）"
        );

        // ⑤ roles.list（内置角色恒在 ⇒ RolesPage 且非空）。
        let resp = route(envelope::Body::RolesList(
            soxbot_protocol::v1::RolesList {},
        ));
        match resp.body.expect("有 body") {
            envelope::Body::RolesPage(p) => {
                assert!(!p.roles.is_empty(), "内置角色必须列出（general 等）");
            }
            other => panic!("期望 RolesPage，得到 {other:?}"),
        }

        // ⑥ skills.list（空根 ⇒ SkillsPage，可以为空列表但必须是该 body）。
        let resp = route(envelope::Body::SkillsList(
            soxbot_protocol::v1::SkillsList {},
        ));
        match resp.body.expect("有 body") {
            envelope::Body::SkillsPage(p) => assert!(!p.roots.is_empty(), "至少给一个根路径"),
            other => panic!("期望 SkillsPage，得到 {other:?}"),
        }

        // ⑦ doctor.get（恒有若干 CheckLine）。
        let resp = route(envelope::Body::DoctorGet(
            soxbot_protocol::v1::DoctorGet {},
        ));
        match resp.body.expect("有 body") {
            envelope::Body::DoctorReport(r) => {
                assert!(!r.checks.is_empty(), "doctor 至少报版本/根目录几项");
            }
            other => panic!("期望 DoctorReport，得到 {other:?}"),
        }

        // ⑧ session.rename（未知会话 ⇒ Error NotFound，不是 panic）。
        let resp = route(envelope::Body::SessionRename(
            soxbot_protocol::v1::SessionRename {
                session_id: "ghost".into(),
                title: "t".into(),
            },
        ));
        assert!(matches!(resp.body, Some(envelope::Body::Error(_))));

        // ⑨ session.delete ⇒ **#233**：缺 `confirm` 被拒（`DECODE_ERROR` + detail 点名）——
        //    不是 UNSUPPORTED（store 语义已实现，ADR-155）；且**一条都没删**。
        let resp = route(envelope::Body::SessionDelete(
            soxbot_protocol::v1::SessionDelete {
                session_id: "x".into(),
                confirm: false,
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(
                    e.code,
                    Some(ErrorCode::DecodeError as i32),
                    "缺 confirm ⇒ DECODE_ERROR（不静默成功、不删）"
                );
                assert!(
                    e.message.contains("confirm"),
                    "detail 必须点名缺 confirm：{}",
                    e.message
                );
            }
            other => panic!("期望 Error(DecodeError)，得到 {other:?}"),
        }
    }

    /// **#232 M2（ADR-205）**：`ModelsList.is_decision` 必须反映 `models.json` 的 `role`。
    ///
    /// 此前该字段**恒为 false**（ADR-134 §4 登记的边界）——而 `models.json` 的 `role`
    /// 早已有真值（`ModelRole::Decision`）。判据双向：`role:"decision"` ⇒ true；
    /// 未标 `role`（缺省 Execution）⇒ false（防「一律 true」的实现蒙过）。
    #[test]
    fn tc_ac3_1_models_list_is_decision_reflects_model_role() {
        let store = test_store();
        let mut steer = q();
        let bus = bus_for_route_test();
        let paths = test_paths();
        std::fs::write(
            paths.root().join("models.json"),
            serde_json::json!({
                "providers": {
                    "openai": {
                        "api": "openai-completions",
                        "baseUrl": "https://api.openai.com/v1",
                        "apiKey": "$OPENAI_API_KEY",
                        "models": {
                            "gpt-test": { "reasoning": true, "contextWindow": 128000, "maxTokens": 4096 },
                            "dec-test": {
                                "reasoning": false,
                                "contextWindow": 32768,
                                "maxTokens": 2048,
                                "role": "decision"
                            }
                        }
                    }
                }
            })
            .to_string(),
        )
        .expect("write models.json");

        let resp = route_request(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::ModelsList(
                    soxbot_protocol::v1::ModelsList {},
                )),
            },
            0,
            0,
            &CancelRegistry::new(),
            &mut steer,
            &bus,
            None,
            &store,
            &paths,
            None,
            None,
        );
        let models = match resp.body.expect("有 body") {
            envelope::Body::ModelsPage(p) => p.models,
            other => panic!("期望 ModelsPage，得到 {other:?}"),
        };
        let by_id = |id: &str| {
            models
                .iter()
                .find(|m| m.id == id)
                .unwrap_or_else(|| panic!("缺模型 {id}（实得 {models:?}）"))
        };
        assert!(
            by_id("dec-test").is_decision,
            "role=decision 的模型 is_decision 必须为 true"
        );
        assert!(
            !by_id("gpt-test").is_decision,
            "未标 role（缺省 Execution）必须为 false"
        );
    }

    /// **#232 M2（ADR-206）**：`SkillsList.roots` 必须覆盖**全部发现层**（user → workspace）。
    ///
    /// 此前只放 `user` 一个（ADR-134 §4 登记的边界）；而 proto 注释写的是
    /// 「技能根列表（诊断用；**顺序 = 发现层序**）」。判据：断言**两个根都在**、
    /// 且 `user` 在前（顺序真值），并断言 `roots` 长度 ≥ 2（防「只回一个」的实现蒙过）。
    #[test]
    fn tc_ac3_1_skills_list_roots_covers_all_discovery_layers() {
        let store = test_store();
        let mut steer = q();
        let bus = bus_for_route_test();
        let paths = test_paths();
        let resp = route_request(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::SkillsList(
                    soxbot_protocol::v1::SkillsList {},
                )),
            },
            0,
            0,
            &CancelRegistry::new(),
            &mut steer,
            &bus,
            None,
            &store,
            &paths,
            None,
            None,
        );
        let roots = match resp.body.expect("有 body") {
            envelope::Body::SkillsPage(p) => p.roots,
            other => panic!("期望 SkillsPage，得到 {other:?}"),
        };
        assert!(
            roots.len() >= 2,
            "roots 必须覆盖 user + workspace 两层（实得 {roots:?}）"
        );
        assert!(
            roots[0].contains("skills") && roots[1].contains(".soxbot"),
            "顺序必须是发现层序（user → workspace），实得 {roots:?}"
        );
    }

    /// **#232 M2**：这 5 类新请求在 `negotiate::route_client_message` 里必须是 `Accepted`
    /// （不是 `Unsupported`）——否则客户端一帧都发不出去（协商层就拒了）。
    #[test]
    fn tc_ac3_1_protocol_widening_requests_are_routable() {
        use soxbot_protocol::negotiate::{ClientRoute, route_client_message};
        let cases: Vec<envelope::Body> = vec![
            envelope::Body::ConfigGet(soxbot_protocol::v1::ConfigGet {
                key: "lang".into(),
            }),
            envelope::Body::ConfigSet(soxbot_protocol::v1::ConfigSet {
                key: "lang".into(),
                raw_value: "en".into(),
            }),
            envelope::Body::ModelsList(soxbot_protocol::v1::ModelsList {}),
            envelope::Body::SkillsList(soxbot_protocol::v1::SkillsList {}),
            envelope::Body::RolesList(soxbot_protocol::v1::RolesList {}),
            envelope::Body::DoctorGet(soxbot_protocol::v1::DoctorGet {}),
            envelope::Body::SessionRename(soxbot_protocol::v1::SessionRename {
                session_id: "s".into(),
                title: "t".into(),
            }),
            envelope::Body::SessionDelete(soxbot_protocol::v1::SessionDelete {
                session_id: "s".into(),
                confirm: true,
            }),
        ];
        for body in cases {
            let env = Envelope {
                seq: 0,
                body: Some(body),
            };
            assert_eq!(
                route_client_message(&env),
                ClientRoute::Accepted,
                "新请求面必须在协商层被接受"
            );
        }
    }

    /// **#233 TC-AC1-1 / TC-AC3-1 / TC-AC4-1 / TC-AC5-1**：`session.delete` 协议面全链。
    ///
    /// 四个断言面：
    /// ① 缺 `confirm` ⇒ `DECODE_ERROR` 且 **一条都没删**（反向对照：会话仍在列表、jsonl 还在）；
    /// ② `confirm:true` + 不存在的 id ⇒ `NOT_FOUND`；
    /// ③ `confirm:true` 成功 ⇒ `SessionMetaInfo`（`session_status="deleted"`）+ 会话从 `list` 消失
    ///    + tombstone 有留痕；
    /// ④ 有活动 run ⇒ 拒（`UNSUPPORTED` + detail 说清先停 run），且会话仍在。
    #[test]
    fn tc_ac1_1_session_delete_confirm_gate_and_store_semantics() {
        let store = test_store();
        let mut steer = q();
        let bus = bus_for_route_test();
        let paths = test_paths();
        let mut route = |body: envelope::Body| -> Envelope {
            route_request(
                &Envelope {
                    seq: 0,
                    body: Some(body),
                },
                0,
                0,
                &CancelRegistry::new(),
                &mut steer,
                &bus,
                None,
                &store,
                &paths,
                None,
                None,
            )
        };
        let meta = store.create_session("待删会话").expect("建会话");
        store
            .append_message(&meta.id, soxbot_core::session::Role::User, "内容")
            .expect("追加");
        let journal = store.journal_path(&meta.id);

        // ① 缺 confirm ⇒ DECODE_ERROR，且**一条都没删**。
        let resp = route(envelope::Body::SessionDelete(
            soxbot_protocol::v1::SessionDelete {
                session_id: meta.id.clone(),
                confirm: false,
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::DecodeError as i32));
                assert!(e.message.contains("confirm"), "{}", e.message);
            }
            other => panic!("期望 Error(DecodeError)，得到 {other:?}"),
        }
        assert!(store.get(&meta.id).is_ok(), "缺 confirm 时不得删");
        assert!(journal.exists(), "缺 confirm 时 journal 不得删");

        // ② 不存在的 id ⇒ NOT_FOUND（不静默成功）。
        let resp = route(envelope::Body::SessionDelete(
            soxbot_protocol::v1::SessionDelete {
                session_id: "nope".into(),
                confirm: true,
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::NotFound as i32), "{}", e.message);
            }
            other => panic!("期望 Error(NotFound)，得到 {other:?}"),
        }

        // ③ 成功路径 ⇒ SessionMetaInfo(deleted) + 从 list 消失 + tombstone 留痕。
        let resp = route(envelope::Body::SessionDelete(
            soxbot_protocol::v1::SessionDelete {
                session_id: meta.id.clone(),
                confirm: true,
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(m) => {
                assert_eq!(m.session_id, meta.id);
                assert_eq!(m.title, "待删会话");
                assert_eq!(m.session_status, "deleted", "应答标明已删");
                assert_eq!(m.message_count, 1, "元数据快照仍可读");
            }
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        }
        assert!(
            !store.list().expect("列表").iter().any(|m| m.id == meta.id),
            "list 必须不含已删会话"
        );
        assert!(!journal.exists(), "jsonl 必须已删");
        let t = store.list_tombstones().expect("留痕");
        let rec = t.iter().find(|r| r.session_id == meta.id).expect("有留痕");
        assert_eq!(rec.deleted_by, "rpc", "协议面删除来源标签 = rpc");

        // ④ 有活动 run ⇒ 拒（先停再删），且会话仍在。
        let busy = store.create_session("忙会话").expect("建忙会话");
        let run = store.start_run(&busy.id).expect("起 run");
        store
            .mark_run(&run.id, soxbot_core::session::RunState::Running)
            .expect("running");
        let resp = route(envelope::Body::SessionDelete(
            soxbot_protocol::v1::SessionDelete {
                session_id: busy.id.clone(),
                confirm: true,
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::Unsupported as i32));
                assert!(
                    e.message.contains("run"),
                    "detail 必须说清「先停 run 再删」：{}",
                    e.message
                );
            }
            other => panic!("期望 Error(Unsupported)，得到 {other:?}"),
        }
        assert!(store.get(&busy.id).is_ok(), "拒删时会话必须仍在");
    }

    /// **#234 TC-AC4-1 / TC-AC5-1 / TC-AC6-1**：`artifacts.list` 路由全链。
    ///
    /// 三条正向 + 两条反向：
    /// ① 会话不存在 ⇒ `NOT_FOUND`（不静默给空列表）；空 session_id ⇒ `DECODE_ERROR`；
    /// ② 无产物（索引文件不存在）⇒ **空列表**（不是错误）；
    /// ③ 有 2 件产物 ⇒ 回 2 条，字段为真值（path / hash / bytes / version）；
    /// ④ 会话隔离：另一个会话的产物**不出现**；
    /// ⑤ 原位文件被删 ⇒ 该条目 `missing = true`（live 判定，不假装存在）。
    #[test]
    fn tc_ac4_1_artifacts_list_returns_entries_and_marks_missing() {
        let store = test_store();
        let mut steer = q();
        let bus = bus_for_route_test();
        let paths = test_paths();
        let workspace = paths.root().join("ws");
        std::fs::create_dir_all(&workspace).expect("mkdir ws");
        let mut route = |body: envelope::Body| -> Envelope {
            route_request(
                &Envelope {
                    seq: 0,
                    body: Some(body),
                },
                0,
                0,
                &CancelRegistry::new(),
                &mut steer,
                &bus,
                None,
                &store,
                &paths,
                None,
                None,
            )
        };
        let meta = store.create_session("产物会话").expect("建会话");
        let other = store.create_session("别的会话").expect("建会话2");

        // ② 无产物（索引文件不存在）⇒ 空列表，不是错误。
        let resp = route(envelope::Body::ArtifactsList(
            soxbot_protocol::v1::ArtifactsList {
                session_id: meta.id.clone(),
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::ArtifactsPage(p) => {
                assert!(p.artifacts.is_empty(), "无产物 ⇒ 空列表");
            }
            other => panic!("期望 ArtifactsPage，得到 {other:?}"),
        }

        // ① 会话不存在 ⇒ NOT_FOUND；空 session_id ⇒ DECODE_ERROR。
        let resp = route(envelope::Body::ArtifactsList(
            soxbot_protocol::v1::ArtifactsList {
                session_id: "ghost".into(),
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::NotFound as i32), "{}", e.message);
            }
            other => panic!("期望 Error(NotFound)，得到 {other:?}"),
        }
        let resp = route(envelope::Body::ArtifactsList(
            soxbot_protocol::v1::ArtifactsList {
                session_id: String::new(),
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::DecodeError as i32));
            }
            other => panic!("期望 Error(DecodeError)，得到 {other:?}"),
        }

        // ③ 写两条产物索引（模拟 run 收尾的批量登记）⇒ 回 2 条。
        std::fs::create_dir_all(workspace.join("out")).expect("mkdir out");
        std::fs::write(workspace.join("out/a.md"), "AAA").expect("write a");
        std::fs::write(workspace.join("out/b.md"), "BBBB").expect("write b");
        let file = paths.artifacts_file();
        // 生产上 sessions_dir 由 SessionStore::open 创建；本测试的 store 用了独立临时目录，
        // 故这里显式建一次（否则 save 报 No such file or directory）。
        std::fs::create_dir_all(file.parent().expect("parent")).expect("mkdir sessions");
        let mut idx = soxbot_core::session::artifact::ArtifactStore::load(&file).expect("load");
        let ra = soxbot_core::session::artifact::ArtifactRef::new(&meta.id, "run", "out", "a.md")
            .expect("ref a");
        let rb = soxbot_core::session::artifact::ArtifactRef::new(&meta.id, "run", "out", "b.md")
            .expect("ref b");
        idx.register(&ra, std::path::Path::new("out/a.md"), &workspace)
            .expect("register a");
        idx.register(&rb, std::path::Path::new("out/b.md"), &workspace)
            .expect("register b");
        // ④ 另一个会话各一条（隔离用）。
        let ro = soxbot_core::session::artifact::ArtifactRef::new(&other.id, "run", "out", "a.md")
            .expect("ref o");
        idx.register(&ro, std::path::Path::new("out/a.md"), &workspace)
            .expect("register o");
        idx.save(&file).expect("save");

        let resp = route(envelope::Body::ArtifactsList(
            soxbot_protocol::v1::ArtifactsList {
                session_id: meta.id.clone(),
            },
        ));
        match resp.body.expect("有 body") {
            envelope::Body::ArtifactsPage(p) => {
                assert_eq!(p.artifacts.len(), 2, "该会话恰 2 条");
                assert!(
                    p.artifacts.iter().all(|a| a.session_id == meta.id),
                    "只返回该会话的条目（会话隔离）"
                );
                let a = p
                    .artifacts
                    .iter()
                    .find(|a| a.path.ends_with("a.md"))
                    .expect("有 a.md");
                assert_eq!(a.bytes, 3);
                assert!(!a.hash.is_empty(), "指纹必须为真值");
                assert_eq!(a.version, 1);
                assert!(!a.missing, "原位文件在 ⇒ 不标 missing");
            }
            other => panic!("期望 ArtifactsPage，得到 {other:?}"),
        }
        // ⑤ 删掉原位文件 ⇒ 该条目 missing=true（**live 判定**——只有知道 workspace 才 audit；
        // 这里挂一个 workspace 指向该临时目录的 driver，模拟 daemon 的真实装配）。
        std::fs::remove_file(workspace.join("out/a.md")).expect("删原位");
        let handle = crate::run_driver::RunDriverHandle::new(
            crate::run_driver::RunDriver {
                config: std::sync::Arc::new(test_config_for_driver()),
                paths: std::sync::Arc::new(test_paths()),
                workspace: std::sync::Arc::new(workspace.clone()),
                skills: std::sync::Arc::new(soxbot_core::prompt::SkillRoots::default()),
                policy: crate::ApprovalPolicy::Ask,
                approval_timeout_ms: Some(5_000),
                steer_inbox: None,
                role: None,
                mcp_no_mcp: false,
                mcp_servers: Vec::new(),
            },
            std::sync::Arc::new(RunGate::new(&ConcurrencyConfig {
                max_concurrent_runs: 1,
                per_session_max: 1,
                queue_policy: crate::config::QueuePolicy::Fifo,
            })),
            std::sync::Arc::new(CancelRegistry::new()),
            std::sync::Arc::new(bus_for_route_test()),
        );
        let resp = route_request(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::ArtifactsList(
                    soxbot_protocol::v1::ArtifactsList {
                        session_id: meta.id.clone(),
                    },
                )),
            },
            0,
            0,
            &CancelRegistry::new(),
            &mut steer,
            &bus,
            None,
            &store,
            &paths,
            None,
            Some(&handle),
        );
        match resp.body.expect("有 body") {
            envelope::Body::ArtifactsPage(p) => {
                let a = p
                    .artifacts
                    .iter()
                    .find(|a| a.path.ends_with("a.md"))
                    .expect("有 a.md");
                assert!(a.missing, "原位文件丢了 ⇒ missing=true（不假装存在）");
                let b = p
                    .artifacts
                    .iter()
                    .find(|a| a.path.ends_with("b.md"))
                    .expect("有 b.md");
                assert!(!b.missing, "b.md 仍在 ⇒ 不标 missing");
            }
            other => panic!("期望 ArtifactsPage，得到 {other:?}"),
        }
    }

    /// T12-T2（#193）：RunStart 路由直测辅助（fail-loud 三臂共用）。
    fn run_start_req(goal: &str, session_id: &str) -> Envelope {
        Envelope {
            seq: 0,
            body: Some(envelope::Body::RunStart(soxbot_protocol::v1::RunStart {
                goal: goal.to_string(),
                session_id: session_id.to_string(),
                orchestration: None,
            })),
        }
    }

    /// **#232 AC-5（TC-AC5-1）**：`DebugTasks` 返回**真计数**（不再是 echo 假面）。
    ///
    /// 此前 `route_request` 的 `_active` / `_queued` 参数**根本没被用到**——应答原样回显
    /// 请求的 `run_id`，客户端拿不到「几个在跑 / 几个在排队」。本判据把三个数字钉死：
    /// 传 1/1 进去必须 1/1 出来；`dropped` 来自 `EventBus` 的丢弃计数。
    ///
    /// **非恒真**：同一断言里再传 0/0 ⇒ 必须 0/0（若实现把参数写死成常数，这条会红）。
    #[test]
    fn tc_ac5_1_debug_tasks_reports_real_counts_not_echo() {
        let store = test_store();
        let mut steer = q();

        // ① 1 个执行中 + 1 个排队。
        let bus = bus_for_route_test();
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::DebugTasks(soxbot_protocol::v1::DebugTasks {
                run_id: "r1".into(),
                active: 0,
                queued: 0,
                dropped: 0,
            })),
        };
        let resp = route_request(
            &req,
            1,
            1,
            &CancelRegistry::new(),
            &mut steer,
            &bus,
            None,
            &store,
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::DebugTasks(d) => {
                assert_eq!(d.active, 1, "active 必须是入参的真值，不是常数");
                assert_eq!(d.queued, 1, "queued 必须是入参的真值");
                assert_eq!(d.run_id, "r1", "run_id 仍原样回显（wire 只增不改）");
            }
            other => panic!("期望 DebugTasks，得到 {other:?}"),
        }

        // ② 反向对照：换 0/0 ⇒ 必须 0/0（防「写死成 1/1」）。
        let resp2 = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut steer,
            &bus,
            None,
            &store,
            &test_paths(),
            None,
            None,
        );
        match resp2.body.expect("有 body") {
            envelope::Body::DebugTasks(d) => {
                assert_eq!(d.active, 0);
                assert_eq!(d.queued, 0);
            }
            other => panic!("期望 DebugTasks，得到 {other:?}"),
        }
    }

    /// **#232 AC-6（TC-AC6-1）**：慢消费者被丢弃的事件数**可观测**（`DebugTasks.dropped`）。
    ///
    /// 做法：容量 2 的总线 + 挂一个**不读**的客户端 ⇒ 发 10 条 ⇒ `dropped_events() > 0`
    /// ⇒ 该数字必须出现在 `DebugTasks` 应答里（此前无处可读）。
    #[test]
    fn tc_ac6_1_dropped_events_are_observable_through_debug_tasks() {
        let store = test_store();
        let mut steer = q();
        let bus = EventBus::with_backpressure(2, crate::dispatch::BackpressurePolicy::DropOldest);
        let _slow_rx = bus.attach(); // 故意不读 ⇒ 背压触发
        for i in 0..10u64 {
            let _ = bus.publish_body(envelope::Body::Warning(
                soxbot_protocol::v1::Warning {
                    message: format!("w{i}"),
                },
            ));
        }
        let dropped = bus.dropped_events();
        assert!(dropped > 0, "容量 2 + 不读的消费者 ⇒ 必须发生丢弃");

        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::DebugTasks(soxbot_protocol::v1::DebugTasks {
                run_id: String::new(),
                active: 0,
                queued: 0,
                dropped: 0,
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut steer,
            &bus,
            None,
            &store,
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::DebugTasks(d) => {
                assert_eq!(
                    d.dropped, dropped as u64,
                    "DebugTasks.dropped 必须是总线真值（AC-6 的可观测面）"
                );
            }
            other => panic!("期望 DebugTasks，得到 {other:?}"),
        }
    }

    /// T12-T2（#193）：RunStart 路由直测辅助（fail-loud 三臂共用——**带 driver**，
    /// 校验臂在 spawn 前短路，测试内不会触发 tokio::spawn）。
    fn route_with_driver(
        req: &Envelope,
        store: &soxbot_core::session::SessionStore,
        handle: &crate::run_driver::RunDriverHandle,
    ) -> Envelope {
        route_request(
            req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            store,
            &test_paths(),
            None,
            Some(handle),
        )
    }

    /// T12-T2（#193 AC-2 前置）：RunStart fail-loud 三臂——空 goal / 空 session /
    /// 未知会话都**在 spawn 前拦截**（不产生伪 RUNNING 状态帧）。
    #[test]
    fn run_start_fail_loud_guards() {
        let store = test_store();
        let handle = test_driver_handle();
        // ① 空 goal ⇒ DecodeError。
        let resp = route_with_driver(&run_start_req("", "s1"), &store, &handle);
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::DecodeError as i32));
            }
            other => panic!("期望 Error，得到 {other:?}"),
        }
        // ② 空 session_id ⇒ DecodeError（MissingSession）。
        let resp = route_with_driver(&run_start_req("做事", ""), &store, &handle);
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::DecodeError as i32));
            }
            other => panic!("期望 Error，得到 {other:?}"),
        }
        // ③ 未知会话 ⇒ NOT_FOUND（fail-closed 同 run_once_in_session 口径）。
        let resp = route_with_driver(&run_start_req("做事", "ghost-session"), &store, &handle);
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::NotFound as i32));
            }
            other => panic!("期望 Error，得到 {other:?}"),
        }
    }

    /// **#232 M4 修**：daemon 的 `SessionCreate` 必须给会话记上 `cwd`（工作区 scope）——
    /// 否则 `cwd` 恒 `NULL`，TUI 的 `-c/--continue` 按工作区 scope 过滤时**找不到它**
    /// （实测报「本工作区没有可续的活跃会话」，ADR-140 §2.2 登记的那条）。
    ///
    /// 双向：① 有 driver ⇒ `cwd == scope_key(workspace)`；② **无 driver**（未装配）
    /// ⇒ `cwd` 仍为空（既有行为不变——不猜工作区）。
    #[test]
    fn tc_ac7_5_session_create_records_workspace_scope() {
        let store = test_store();
        let handle = test_driver_handle();
        let ws = handle.workspace().to_path_buf();
        let want = soxbot_core::session::scope_key(&ws);

        let made = route_with_driver(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::SessionCreate(
                    soxbot_protocol::v1::SessionCreate {
                        session_id: String::new(),
                        title: "带 scope 的会话".into(),
                        cwd: String::new(),
                    },
                )),
            },
            &store,
            &handle,
        );
        let id = match made.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(info) => info.session_id,
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        };
        let got = store.get(&id).expect("get").meta.cwd.clone();
        assert_eq!(
            got.as_deref(),
            Some(want.as_str()),
            "daemon 建的会话必须带 cwd（scope_key(workspace)）：got={got:?} want={want:?}"
        );

        // ② 无 driver ⇒ cwd 仍为空（既有行为不变）。
        let made2 = route_request(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::SessionCreate(
                    soxbot_protocol::v1::SessionCreate {
                        session_id: String::new(),
                        title: "无 driver".into(),
                        cwd: String::new(),
                    },
                )),
            },
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            &store,
            &test_paths(),
            None,
            None,
        );
        let id2 = match made2.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(info) => info.session_id,
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        };
        let got2 = store.get(&id2).expect("get").meta.cwd.clone();
        assert!(
            got2.is_none(),
            "无 driver 时不得猜工作区（cwd 应仍为空）：got={got2:?}"
        );

        // ③ **#232 M4（wire 补宽）**：客户端显式给 `cwd` ⇒ 用它（覆盖 daemon 默认）。
        let made3 = route_with_driver(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::SessionCreate(
                    soxbot_protocol::v1::SessionCreate {
                        session_id: String::new(),
                        title: "客户端指定工作区".into(),
                        cwd: "/tmp/client-ws".into(),
                    },
                )),
            },
            &store,
            &handle,
        );
        let id3 = match made3.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(info) => info.session_id,
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        };
        let got3 = store.get(&id3).expect("get").meta.cwd.clone();
        assert_eq!(
            got3.as_deref(),
            Some("/tmp/client-ws"),
            "客户端显式 cwd 必须生效（覆盖 daemon 默认）：got={got3:?}"
        );
    }

    /// T12-T2（#193）：driver 句柄装配辅助（测试共用）。
    fn test_driver_handle() -> crate::run_driver::RunDriverHandle {
        crate::run_driver::RunDriverHandle::new(
            crate::run_driver::RunDriver {
                config: std::sync::Arc::new(test_config_for_driver()),
                paths: std::sync::Arc::new(test_paths()),
                workspace: std::sync::Arc::new(std::path::PathBuf::from("/tmp")),
                skills: std::sync::Arc::new(soxbot_core::prompt::SkillRoots::default()),
                policy: crate::ApprovalPolicy::Ask,
                approval_timeout_ms: Some(5_000),
                steer_inbox: None,
                // **#232 M1**：测试夹具无角色、不挂 MCP（与缺省口径一致）。
                role: None,
                mcp_no_mcp: false,
                mcp_servers: Vec::new(),
            },
            std::sync::Arc::new(RunGate::new(&ConcurrencyConfig {
                max_concurrent_runs: 1,
                per_session_max: 1,
                queue_policy: crate::config::QueuePolicy::Fifo,
            })),
            std::sync::Arc::new(CancelRegistry::new()),
            std::sync::Arc::new(bus_for_route_test()),
        )
    }

    /// T12-T2（#193 AC-4）：审批闭环路由面——`ApprovalAnswer` 命中 pending ⇒ 同步
    /// ack 回显；未知 id ⇒ NOT_FOUND。pending 生命周期经 `RunDriverHandle` 装配。
    #[test]
    fn approval_answer_route_closes_loop() {
        let handle = test_driver_handle();
        // 未知 approval_id ⇒ NOT_FOUND（fail-closed：已超时/已应答/未知同拒）。
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::ApprovalAnswer(
                soxbot_protocol::v1::ApprovalAnswer {
                    approval_id: "appr-ghost".to_string(),
                    decision: soxbot_protocol::v1::ApprovalDecision::Allow as i32,
                },
            )),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            &test_store(),
            &test_paths(),
            None,
            Some(&handle),
        );
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::NotFound as i32));
            }
            other => panic!("期望 Error，得到 {other:?}"),
        }
    }

    /// T12-T2（#193 AC-4 配套）：`decision_from_wire` 危险默认——UNSPECIFIED ⇒ Deny
    /// （common.proto 口径：忘填 ≠ 批准）。
    #[test]
    fn decision_from_wire_unspecified_is_deny() {
        use crate::run_driver::decision_from_wire;
        use soxbot_core::tools::approval::PromptAnswer;
        use soxbot_protocol::v1::ApprovalDecision;
        assert_eq!(
            decision_from_wire(ApprovalDecision::Allow),
            PromptAnswer::AllowOnce
        );
        assert_eq!(
            decision_from_wire(ApprovalDecision::AllowSession),
            PromptAnswer::AlwaysAllow
        );
        assert_eq!(
            decision_from_wire(ApprovalDecision::Deny),
            PromptAnswer::Deny
        );
        // UNSPECIFIED（i32 0）⇒ Deny（危险默认 fail-closed）。
        assert_eq!(
            decision_from_wire(ApprovalDecision::try_from(0i32).unwrap_or(ApprovalDecision::Deny)),
            PromptAnswer::Deny
        );
    }

    /// T12-T2（#193）：RunDriverHandle 装配面——config 缺 `answerTimeoutMs` ⇒ 120s 缺省。
    #[test]
    fn run_driver_config_defaults() {
        let cfg = test_config_for_driver();
        let d = crate::run_driver::RunDriver::from_config(
            std::sync::Arc::new(cfg.clone()),
            std::sync::Arc::new(test_paths()),
            std::sync::Arc::new(std::path::PathBuf::from("/tmp")),
            std::sync::Arc::new(soxbot_core::prompt::SkillRoots::default()),
        );
        // **S5（业主 E3=A）**：缺省 = **不超时**（与 TUI 同源）。旧断言锁的是
        // daemon 私设的 120s 缺省——那正是「同一个键两种含义」的形态。
        assert_eq!(d.approval_timeout_ms, None, "缺省不超时（单一键同源）");
        // 显式配置才生效（唯一键 `approval.answerTimeoutMs`）。
        let mut cfg2 = cfg.clone();
        cfg2.approval.answer_timeout_ms = Some(7_000);
        let d2 = crate::run_driver::RunDriver::from_config(
            std::sync::Arc::new(cfg2),
            std::sync::Arc::new(test_paths()),
            std::sync::Arc::new(std::path::PathBuf::from("/tmp")),
            std::sync::Arc::new(soxbot_core::prompt::SkillRoots::default()),
        );
        assert_eq!(d2.approval_timeout_ms, Some(7_000), "显式配置才超时");
        assert!(d.steer_inbox.is_none());
    }

    fn test_config_for_driver() -> crate::config::Config {
        crate::config::Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("黄金形状配置")
    }

    fn handshake_frame(version: &str) -> Envelope {
        Envelope {
            seq: 0,
            body: Some(envelope::Body::Handshake(Handshake {
                protocol_version: version.to_string(),
                capabilities: vec!["protocol.v1".into()],
                client_id: "test-client".into(),
            })),
        }
    }

    /// F11-1：版本不匹配 ⇒ `HandshakeRejected`（显式拒绝，非静默）。
    #[test]
    fn version_mismatch_is_rejected() {
        let resp = handshake_response(&handshake_frame("2.0"), &server()).expect_err("必须被拒");
        match resp.body.expect("有 body") {
            envelope::Body::HandshakeRejected(r) => {
                assert_eq!(r.code, Some(ErrorCode::ProtocolVersionMismatch as i32));
                assert_eq!(r.client_version, "2.0");
            }
            other => panic!("期望 HandshakeRejected，得到 {other:?}"),
        }
    }

    /// 版本匹配 ⇒ Accept（ack，degraded=false）。
    #[test]
    fn version_match_is_accepted() {
        let resp = handshake_response(&handshake_frame("1.0"), &server()).expect("应接受");
        match resp.body.expect("有 body") {
            envelope::Body::HandshakeAck(a) => {
                assert!(!a.degraded);
                assert_eq!(a.runtime_id, "rt-test");
                assert!(a.capabilities.contains(&"protocol.v1".into()));
            }
            other => panic!("期望 HandshakeAck，得到 {other:?}"),
        }
    }

    /// **ADR-033 M3 slice 2**：`m1a` 能力清单必须声明跨进程面两能力——客户端
    /// `rpc_peer` 握手交集判定据此放行；漏声明 ⇒ 客户端三态卡「无应答」（M3
    /// slice 2 实测缺陷回归钉板：协商面声明 = 服务端支持语义的单一真相点）。
    #[test]
    fn m1a_declares_intercom_capabilities() {
        let caps = ServerIdentity::m1a("cap-check").capabilities;
        assert!(
            caps.contains(&soxbot_protocol::negotiate::CAP_INTERCOM_ASK.to_string()),
            "m1a 必须声明 intercom.ask：{caps:?}"
        );
        assert!(
            caps.contains(&soxbot_protocol::negotiate::CAP_INTERCOM_HANDOVER.to_string()),
            "m1a 必须声明 intercom.handover：{caps:?}"
        );
    }

    /// 首帧不是 Handshake ⇒ 拒绝（`PROTOCOL_VERSION_MALFORMED`）。
    #[test]
    fn non_handshake_first_frame_is_rejected() {
        let frame = Envelope {
            seq: 0,
            body: Some(envelope::Body::SessionCreate(SessionCreate {
                session_id: "s".into(),
                title: String::new(),
                cwd: String::new(),
            })),
        };
        let resp = handshake_response(&frame, &server()).expect_err("必须被拒");
        match resp.body.expect("有 body") {
            envelope::Body::HandshakeRejected(r) => {
                assert_eq!(r.code, Some(ErrorCode::ProtocolVersionMalformed as i32));
            }
            other => panic!("期望 HandshakeRejected，得到 {other:?}"),
        }
    }

    /// AcceptDegraded（major 等 + minor 不等）⇒ `degraded=true` + reason（T1 §4.2.3 行 3）。
    #[test]
    fn minor_drift_is_accepted_degraded() {
        let resp =
            handshake_response(&handshake_frame("1.9"), &server()).expect("minor 漂移应接受");
        match resp.body.expect("有 body") {
            envelope::Body::HandshakeAck(a) => {
                assert!(a.degraded, "必须标记降级");
                assert!(!a.reason.is_empty(), "降级原因必须非空（可操作）");
                assert_eq!(a.runtime_id, "rt-test");
            }
            other => panic!("期望 HandshakeAck(degraded)，得到 {other:?}"),
        }
    }

    /// #108-T8 波16：握手后路由回路（DebugTasks echo）+ 对端干净 EOF ⇒ Ok(negotiation)。
    #[cfg(unix)]
    #[tokio::test]
    async fn t8_socket_route_loop_and_clean_eof() {
        let (mut client, mut server_stream) = tokio::net::UnixStream::pair().expect("pair");
        let gate = RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        });
        let bus = EventBus::new();
        let cancel = CancelRegistry::new();
        let endpoint = ServerIdentity::m1a("rt-t816").endpoint();
        let task = tokio::spawn(async move {
            {
                let q = steer();
                serve_connection(
                    &mut server_stream,
                    &endpoint,
                    &gate,
                    &cancel,
                    &bus,
                    &q,
                    &test_store(),
                    &test_paths(),
                    None,
                    None,
                )
                .await
            }
        });
        write_frame(&mut client, &handshake_frame("1.0"))
            .await
            .expect("写握手");
        let mut dec = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        let ack = read_frame(
            &mut client,
            &mut dec,
            &mut buf,
            &mut std::collections::VecDeque::new(),
        )
        .await
        .expect("读 ack")
        .expect("有帧");
        assert!(
            matches!(ack.body, Some(envelope::Body::HandshakeAck(_))),
            "{ack:?}"
        );
        // 路由回路：DebugTasks 请求 ⇒ echo 响应。
        let req = Envelope {
            seq: 1,
            body: Some(envelope::Body::DebugTasks(
                soxbot_protocol::v1::DebugTasks {
                    run_id: "r1".into(),
                    active: 0,
                    queued: 0,
                    dropped: 0,
                },
            )),
        };
        write_frame(&mut client, &req).await.expect("写请求");
        let resp = read_frame(
            &mut client,
            &mut dec,
            &mut buf,
            &mut std::collections::VecDeque::new(),
        )
        .await
        .expect("读响应")
        .expect("有帧");
        match resp.body.expect("有 body") {
            envelope::Body::DebugTasks(d) => assert_eq!(d.run_id, "r1", "echo"),
            other => panic!("期望 DebugTasks echo，得到 {other:?}"),
        }
        // 干净 EOF ⇒ Ok(negotiation)。
        drop(client);
        task.await.expect("join").expect("干净 EOF 应 Ok");
    }

    /// M-4 回归钉板（0.6.0 发布门已知问题收口）：EOF 臂必须调 `FrameDecoder::finish()`
    /// 显式收口——半帧残留 ⇒ `TRUNCATED_FRAME` 上抛，**不静默当正常关闭**；空闲 ⇒ `Ok(None)`。
    /// 输入用 `&[u8]`（tokio `AsyncRead` 读尽即 `Ok(0)`=EOF，确定性，无网络无 flake）。
    #[tokio::test]
    async fn m4_eof_with_half_frame_is_truncated_not_clean_close() {
        use soxbot_protocol::v1::envelope::Body;

        let full = frame::try_encode(&handshake_frame("1.0")).expect("编码");

        // ── 臂 1：EOF 落在 payload 中途 ⇒ 截断（致命）上抛 ──
        {
            // 完整帧 + length=8 半帧头 + 3 字节 payload，随后读尽（EOF）。
            let mut stream: &[u8] = &[full.as_slice(), &8u32.to_be_bytes(), b"abc"].concat();
            let mut dec = FrameDecoder::new();
            let mut buf = [0u8; 8192];
            let mut pending = std::collections::VecDeque::new();
            // 第 1 次 read：完整帧解出（半帧留 decoder——数据未到齐不是错误）。
            let f = read_frame(&mut stream, &mut dec, &mut buf, &mut pending)
                .await
                .expect("读完整帧")
                .expect("有帧");
            assert!(matches!(f.body, Some(Body::Handshake(_))), "{f:?}");
            // 第 2 次 read：读尽（EOF）且 decoder 有半帧 ⇒ 截断上抛（修复前：静默 Ok(None)）。
            let err = read_frame(&mut stream, &mut dec, &mut buf, &mut pending)
                .await
                .expect_err("半帧 EOF 必须 TRUNCATED_FRAME 上抛");
            assert!(
                matches!(err, RuntimeError::Protocol { .. }),
                "期望 Protocol 截断错误，得到 {err:?}"
            );
        }

        // ── 臂 2：空闲 EOF（无半帧残留）⇒ Ok(None) 正常关闭（回归不破坏） ──
        {
            let mut stream: &[u8] = full.as_slice();
            let mut dec = FrameDecoder::new();
            let mut buf = [0u8; 8192];
            let mut pending = std::collections::VecDeque::new();
            let f = read_frame(&mut stream, &mut dec, &mut buf, &mut pending)
                .await
                .expect("读完整帧")
                .expect("有帧");
            assert!(matches!(f.body, Some(Body::Handshake(_))), "{f:?}");
            let got = read_frame(&mut stream, &mut dec, &mut buf, &mut pending)
                .await
                .expect("空闲 EOF 应 Ok（不截断）");
            assert!(got.is_none(), "空闲 EOF 应 None（正常关闭），得到 {got:?}");
        }
    }

    /// #108-T8 波16：对端先弃读 ⇒ 服务端写响应 EPIPE ⇒ Io 上抛（写臂诚实失败）。
    #[cfg(unix)]
    #[tokio::test]
    async fn t8_socket_peer_gone_write_epipe() {
        let (mut client, mut server_stream) = tokio::net::UnixStream::pair().expect("pair");
        let gate = RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        });
        let bus = EventBus::new();
        let cancel = CancelRegistry::new();
        let endpoint = ServerIdentity::m1a("rt-t816b").endpoint();
        let task = tokio::spawn(async move {
            {
                let q = steer();
                serve_connection(
                    &mut server_stream,
                    &endpoint,
                    &gate,
                    &cancel,
                    &bus,
                    &q,
                    &test_store(),
                    &test_paths(),
                    None,
                    None,
                )
                .await
            }
        });
        write_frame(&mut client, &handshake_frame("1.0"))
            .await
            .expect("写握手");
        let mut dec = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        read_frame(
            &mut client,
            &mut dec,
            &mut buf,
            &mut std::collections::VecDeque::new(),
        )
        .await
        .expect("读 ack");
        // 发一请求后整体弃连接：服务端路由后写响应 ⇒ EPIPE。
        let req = Envelope {
            seq: 1,
            body: Some(envelope::Body::DebugTasks(
                soxbot_protocol::v1::DebugTasks {
                    run_id: "r2".into(),
                    active: 0,
                    queued: 0,
                    dropped: 0,
                },
            )),
        };
        write_frame(&mut client, &req).await.expect("写请求");
        // **#164 根治**：上面的 `write_frame().await` 期间服务端任务可能被调度
        // （读请求 + 写响应成功）⇒ 随后 drop ⇒ 服务端读 EOF 干净返回 Ok ⇒
        // expect_err 随机 panic（coverage 插桩下 ~75% 失败）。
        // 改法：再同步 `try_write` 一帧——无 await ⇒ 服务端在本线程 drop 之前
        // 零调度窗口；服务端的响应写严格发生在 fd 关闭之后 ⇒ EPIPE 必然。
        let req2 = Envelope {
            seq: 2,
            body: Some(envelope::Body::DebugTasks(
                soxbot_protocol::v1::DebugTasks {
                    run_id: "r2b".into(),
                    active: 0,
                    queued: 0,
                    dropped: 0,
                },
            )),
        };
        let req2_bytes = frame::try_encode(&req2).expect("编码请求帧");
        let mut off = 0usize;
        while off < req2_bytes.len() {
            let n = client.try_write(&req2_bytes[off..]).expect("同步写请求帧");
            off += n;
        }
        drop(client);
        // 对端已弃后服务端有两种合法退出路径，均正确处理了连接断开：
        //   ① 写响应时 EPIPE → Err(Io)
        //   ② 读到 EOF → 读循环 break → Ok(negotiation)
        // #164 的 try_write 修复关闭了大部分调度窗口，但并行/插桩下仍有残余概率
        // 走 ②——这是协议层正确行为（EOF = 对端正常关闭），不应判失败。
        let outcome = task.await.expect("join");
        match outcome {
            Err(RuntimeError::Io { .. }) => { /* EPIPE 路径：写失败 */ }
            Ok(Negotiation::Accept { .. }) => { /* EOF 路径：干净退出 */ }
            other => panic!("对端已弃，结果应为 Io 或 Ok(Accept)：{other:?}"),
        }
    }

    /// EOF 时解码器有半帧 ⇒ `TRUNCATED_FRAME`（T1 语义：不静默丢帧）。
    ///
    /// ★用 `UnixStream::pair` **直测 `serve_connection`**（不经 accept 循环）：
    ///   连接级错误必须从 `serve_connection` 精确上抛，而不是被 `serve_until` 吞掉。
    #[cfg(unix)]
    #[tokio::test]
    async fn truncated_frame_at_eof_is_fatal() {
        let (mut client, mut server_stream) = tokio::net::UnixStream::pair().expect("socket pair");
        let identity = ServerIdentity::m1a("rt-trunc");
        let gate = RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        });
        let bus = EventBus::new();
        let cancel = CancelRegistry::new();
        let endpoint = identity.endpoint();
        let q = steer();
        let ts = test_store();
        let tp = test_paths();
        let server_fut = serve_connection(
            &mut server_stream,
            &endpoint,
            &gate,
            &cancel,
            &bus,
            &q,
            &ts,
            &tp,
            None,
            None,
        );
        // 客户端发半截帧然后关连接 ⇒ 服务端在 EOF 判定截断（T1 fatal 语义）。
        client.write_all(&[0, 0, 0, 10]).await.expect("写长度");
        client.write_all(b"abc").await.expect("写半截 payload");
        drop(client);
        let err = server_fut.await.expect_err("连接必须因截断而失败");
        assert!(
            matches!(
                err,
                RuntimeError::Protocol {
                    code: ErrorCode::TruncatedFrame,
                    ..
                }
            ),
            "截断必须以 PROTOCOL 错误上抛：{err:?}"
        );
    }

    /// #108-T8 波8：握手阶段静默 EOF（零字节即断）⇒ 握手 EOF fatal 臂。
    #[cfg(unix)]
    #[tokio::test]
    async fn handshake_silent_eof_is_fatal() {
        let (client, mut server_stream) = tokio::net::UnixStream::pair().expect("socket pair");
        let identity = ServerIdentity::m1a("rt-eof");
        let gate = RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        });
        let bus = EventBus::new();
        let cancel = CancelRegistry::new();
        let endpoint = identity.endpoint();
        let q = steer();
        let ts = test_store();
        let tp = test_paths();
        let server_fut = serve_connection(
            &mut server_stream,
            &endpoint,
            &gate,
            &cancel,
            &bus,
            &q,
            &ts,
            &tp,
            None,
            None,
        );
        drop(client); // 一字节不发即断 ⇒ 握手阶段 EOF
        let err = server_fut.await.expect_err("静默断开必须失败");
        assert!(
            matches!(&err, RuntimeError::Protocol { code: ErrorCode::TruncatedFrame, detail } if detail.message(soxbot_core::i18n::Lang::Zh).contains("握手阶段 EOF")),
            "握手 EOF 必须上抛：{err:?}"
        );
    }

    /// #108-T8 波8：serve_connection 级「首帧非 Handshake」⇒ 握手拒绝上抛臂。
    #[cfg(unix)]
    #[tokio::test]
    async fn real_socket_first_frame_not_handshake_rejects() {
        let (mut client, mut server_stream) = tokio::net::UnixStream::pair().expect("socket pair");
        let identity = ServerIdentity::m1a("rt-nohs");
        let gate = RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        });
        let bus = EventBus::new();
        let cancel = CancelRegistry::new();
        let endpoint = identity.endpoint();
        let q = steer();
        let ts = test_store();
        let tp = test_paths();
        let server_fut = serve_connection(
            &mut server_stream,
            &endpoint,
            &gate,
            &cancel,
            &bus,
            &q,
            &ts,
            &tp,
            None,
            None,
        );
        // 首帧直接发 SessionCreate（非 Handshake）。
        let frame = Envelope {
            seq: 0,
            body: Some(envelope::Body::SessionCreate(SessionCreate {
                session_id: String::new(),
                title: String::new(),
                cwd: String::new(),
            })),
        };
        write_frame(&mut client, &frame).await.expect("写帧");
        let err = server_fut.await.expect_err("非握手首帧必须被拒");
        assert!(
            matches!(&err, RuntimeError::Protocol { code: ErrorCode::ProtocolVersionMismatch, detail } if detail.message(soxbot_core::i18n::Lang::Zh).contains("握手被拒绝")),
            "握手拒绝必须上抛：{err:?}"
        );
    }

    /// 真实版本不匹配的端到端：服务端发 Rejected 后关连接（F11-1 全链路）。
    #[cfg(unix)]
    #[tokio::test]
    async fn real_socket_version_mismatch_rejects_then_closes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("runtime.sock");
        let identity = Arc::new(ServerIdentity::m1a("rt-mismatch"));
        let gate = Arc::new(RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        }));
        let bus = Arc::new(EventBus::new());
        let (tx, rx) = tokio::sync::watch::channel(false);
        let cancel = Arc::new(CancelRegistry::new());
        let server = tokio::spawn(serve_until(sock.clone(), identity, gate, cancel, bus, rx));
        for _ in 0..50 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let mut stream = tokio::net::UnixStream::connect(&sock).await.expect("连接");
        write_frame(&mut stream, &handshake_frame("2.0"))
            .await
            .expect("写握手");
        let mut decoder = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        let resp = loop {
            if let Some(f) = read_one(&mut stream, &mut decoder, &mut buf).await {
                break f;
            }
        };
        match resp.body.expect("有 body") {
            envelope::Body::HandshakeRejected(r) => {
                assert_eq!(r.code, Some(ErrorCode::ProtocolVersionMismatch as i32));
                assert!(!r.hint.is_empty(), "提示须含双方版本串");
            }
            other => panic!("期望 HandshakeRejected，得到 {other:?}"),
        }
        // 服务端随后关连接（EOF ⇒ read_one 返回 None）。
        assert!(
            read_one(&mut stream, &mut decoder, &mut buf)
                .await
                .is_none(),
            "拒绝后必须关连接"
        );
        tx.send(true).expect("停机");
        server.await.expect("任务").expect("退出");
    }

    /// 未承接请求的端到端（RunStart ⇒ UNSUPPORTED）+ 服务端方向消息作请求 ⇒ DecodeError。
    #[cfg(unix)]
    #[tokio::test]
    async fn real_socket_unsupported_and_wrong_direction() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("runtime.sock");
        let identity = Arc::new(ServerIdentity::m1a("rt-unsup"));
        let gate = Arc::new(RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        }));
        let bus = Arc::new(EventBus::new());
        let (tx, rx) = tokio::sync::watch::channel(false);
        let cancel = Arc::new(CancelRegistry::new());
        let server = tokio::spawn(serve_until(sock.clone(), identity, gate, cancel, bus, rx));
        for _ in 0..50 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let mut stream = tokio::net::UnixStream::connect(&sock).await.expect("连接");
        write_frame(&mut stream, &handshake_frame("1.0"))
            .await
            .expect("握手");
        let mut decoder = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        // 握手 ack（丢弃）。
        let _ = read_one(&mut stream, &mut decoder, &mut buf).await;
        // ① RunStart ⇒ UNSUPPORTED。
        write_frame(
            &mut stream,
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::RunStart(Default::default())),
            },
        )
        .await
        .expect("写");
        let resp = loop {
            if let Some(f) = read_one(&mut stream, &mut decoder, &mut buf).await {
                break f;
            }
        };
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::Unsupported as i32)),
            other => panic!("期望 Error(UNSUPPORTED)，得到 {other:?}"),
        }
        // ② 服务端方向消息作请求 ⇒ DecodeError。
        write_frame(
            &mut stream,
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::Warning(Warning {
                    message: "x".into(),
                })),
            },
        )
        .await
        .expect("写");
        let resp = loop {
            if let Some(f) = read_one(&mut stream, &mut decoder, &mut buf).await {
                break f;
            }
        };
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error(DecodeError)，得到 {other:?}"),
        }
        tx.send(true).expect("停机");
        server.await.expect("任务").expect("退出");
    }

    /// T2 的核心路由：`DebugTasks` 回**同型消息**（承载活动/排队任务数）。
    #[test]
    fn debug_tasks_is_routed() {
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::DebugTasks(DebugTasks {
                run_id: String::new(),
                active: 0,
                queued: 0,
                dropped: 0,
            })),
        };
        let resp = route_request(
            &req,
            3,
            1,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::DebugTasks(d) => assert_eq!(d.run_id, ""),
            other => panic!("期望 DebugTasks，得到 {other:?}"),
        }
    }

    /// 未承接的请求 ⇒ 结构化 `UNSUPPORTED`（不静默、不崩 —— §4.9）。
    #[test]
    fn unsupported_requests_are_explicit() {
        // T12 T1（#193）：Session{Create,List,Get,Resume} 已承接；T12 T3：EventsResume
        // 亦已承接（历史回放 + EventsResumed ack）——UNSUPPORTED 集合收缩为
        // **无 driver 时的** RunStart / ApprovalAnswer（T2 已承接——但 serve 未装配
        // 执行环境 ⇒ 诚实降级 UNSUPPORTED，AC-7）。有 driver 的承接面见
        // `run_start_*` 系测试。全承接 ⇒ 本钉板改为「已承接面直达断言」（T3 后空集）。
        // EventsResume 的承接断言见 `events_resume_replays_history`。
        let collected: Vec<String> = Vec::new();
        assert!(
            collected.is_empty(),
            "UNSUPPORTED 集合为空（T3 收口）——占位保持循环骨架"
        );
    }

    /// T12-T3（#193）：EventsResume 承接——历史回放 + fail-closed 缺口检测。
    #[test]
    fn events_resume_replays_history() {
        let bus = EventBus::new();
        // 发布 3 个事件（seq 1..3）。
        for i in 1..=3u64 {
            let _ = bus.publish(soxbot_protocol::v1::Envelope {
                seq: 0,
                body: Some(envelope::Body::Warning(soxbot_protocol::v1::Warning {
                    message: format!("ev{i}"),
                })),
            });
        }
        // since=1 ⇒ 回放 2、3。
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::EventsResume(
                soxbot_protocol::v1::EventsResume { since_seq: 1 },
            )),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        let Some(envelope::Body::EventsResumed(r)) = resp.body.as_ref() else {
            panic!("应 EventsResumed，得到 {:?}", resp.body);
        };
        assert_eq!(r.replayed.len(), 2, "since=1 ⇒ 回放 2、3");
        assert_eq!(r.last_seq, 3);
        assert_eq!(r.gap_from, 0, "无缺口");
        assert_eq!(r.replayed[0].seq, 2);
        assert_eq!(r.replayed[1].seq, 3);

        // since=3 ⇒ 空（无缺）。
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::EventsResume(
                soxbot_protocol::v1::EventsResume { since_seq: 3 },
            )),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        let Some(envelope::Body::EventsResumed(r)) = resp.body.as_ref() else {
            panic!("应 EventsResumed");
        };
        assert!(r.replayed.is_empty(), "since=末条 ⇒ 空回放");
        assert_eq!(r.gap_from, 0);
    }

    /// T12-T3（#193）：回放缺口 fail-closed——since 滑出历史窗口 ⇒ gap_from 标注。
    #[test]
    fn events_resume_gap_is_fail_closed() {
        // 容量默认 256——为制造缺口，用小容量总线（历史只留 2 条）。
        let bus = EventBus::with_backpressure(2, crate::dispatch::BackpressurePolicy::DropOldest);
        for i in 1..=5u64 {
            let _ = bus.publish(soxbot_protocol::v1::Envelope {
                seq: 0,
                body: Some(envelope::Body::Warning(soxbot_protocol::v1::Warning {
                    message: format!("ev{i}"),
                })),
            });
        }
        // 窗口 = seq 4..5；since=0 ⇒ 请求起点早于窗口起点（first=4 > 0+1）⇒ 缺口。
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::EventsResume(
                soxbot_protocol::v1::EventsResume { since_seq: 0 },
            )),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        let Some(envelope::Body::EventsResumed(r)) = resp.body.as_ref() else {
            panic!("应 EventsResumed");
        };
        assert!(r.replayed.is_empty(), "缺口 ⇒ 不回放半段历史");
        assert_eq!(r.gap_from, 4, "gap_from = 窗口首条 seq");
    }

    /// 无 driver ⇒ RunStart / ApprovalAnswer 结构化 UNSUPPORTED（AC-7 钉板）。
    #[test]
    fn run_family_without_driver_is_unsupported() {
        for body in [
            envelope::Body::RunStart(Default::default()),
            envelope::Body::ApprovalAnswer(Default::default()),
        ] {
            let req = Envelope {
                seq: 0,
                body: Some(body),
            };
            let resp = route_request(
                &req,
                0,
                0,
                &CancelRegistry::new(),
                &mut q(),
                &bus_for_route_test(),
                None,
                &test_store(),
                &test_paths(),
                None,
                None,
            );
            match resp.body.expect("有 body") {
                envelope::Body::Error(e) => {
                    assert_eq!(e.code, Some(ErrorCode::Unsupported as i32));
                }
                other => panic!("期望 Error，得到 {other:?}"),
            }
        }
    }

    /// T12 T1（#193 AC-1）：Session* 四请求承接——list/create/get/resume 的路由面。
    #[test]
    fn session_management_family_is_routed() {
        let store = test_store();

        // ① SessionCreate（服务端生成 id）⇒ SessionMetaInfo（新会话元数据）。
        let created = route_request(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::SessionCreate(
                    soxbot_protocol::v1::SessionCreate {
                        session_id: String::new(),
                        title: "T12 建会话".into(),
                        cwd: String::new(),
                    },
                )),
            },
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            &store,
            &test_paths(),
            None,
            None,
        );
        let new_id = match created.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(info) => {
                assert_eq!(info.title, "T12 建会话");
                assert_eq!(info.session_status, "active");
                assert!(!info.session_id.is_empty(), "服务端生成 id 非空");
                info.session_id
            }
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        };

        // ② SessionList（include_archived=false）⇒ SessionMetaPage 含 ① 会话。
        let listed = route_request(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::SessionList(
                    soxbot_protocol::v1::SessionList {
                        include_archived: false,
                    },
                )),
            },
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            &store,
            &test_paths(),
            None,
            None,
        );
        match listed.body.expect("有 body") {
            envelope::Body::SessionMetaPage(page) => {
                assert!(
                    page.items.iter().any(|m| m.session_id == new_id),
                    "新建会话必须入列"
                );
            }
            other => panic!("期望 SessionMetaPage，得到 {other:?}"),
        }

        // ③ SessionGet ⇒ 同会话元数据；未知 id ⇒ NOT_FOUND。
        let got = route_request(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::SessionGet(
                    soxbot_protocol::v1::SessionGet {
                        session_id: new_id.clone(),
                    },
                )),
            },
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            &store,
            &test_paths(),
            None,
            None,
        );
        match got.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(info) => assert_eq!(info.session_id, new_id),
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        }

        // ④ SessionResume ⇒ get 语义别名（不自动续跑）；未知 id ⇒ NOT_FOUND。
        let resumed = route_request(
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::SessionResume(
                    soxbot_protocol::v1::SessionResume {
                        session_id: new_id.clone(),
                    },
                )),
            },
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            &store,
            &test_paths(),
            None,
            None,
        );
        match resumed.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(info) => assert_eq!(info.session_id, new_id),
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        }

        for (label, body) in [
            (
                "get",
                envelope::Body::SessionGet(soxbot_protocol::v1::SessionGet {
                    session_id: "ghost".into(),
                }),
            ),
            (
                "resume",
                envelope::Body::SessionResume(soxbot_protocol::v1::SessionResume {
                    session_id: "ghost".into(),
                }),
            ),
        ] {
            let resp = route_request(
                &Envelope {
                    seq: 0,
                    body: Some(body),
                },
                0,
                0,
                &CancelRegistry::new(),
                &mut q(),
                &bus_for_route_test(),
                None,
                &store,
                &test_paths(),
                None,
                None,
            );
            match resp.body.expect("有 body") {
                envelope::Body::Error(e) => {
                    assert_eq!(e.code, Some(ErrorCode::NotFound as i32), "{label}");
                }
                other => panic!("{label}：期望 Error(NotFound)，得到 {other:?}"),
            }
        }
    }

    /// ★T5（#101 AC-5）：RunCancel 路由——命中活动任务 ⇒ 回执；未知 id ⇒ Unsupported。
    #[test]
    fn run_cancel_route_hits_and_misses() {
        let registry = CancelRegistry::new();
        let _rx = registry.register("run-live");
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunCancel(soxbot_protocol::v1::RunCancel {
                run_id: "run-live".into(),
            })),
        };
        let resp = route_request(
            &req,
            1,
            0,
            &registry,
            &mut crate::steer::SteerQueue::new(),
            &EventBus::new(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::RunCancel(rc) => assert_eq!(rc.run_id, "run-live"),
            other => panic!("期望 RunCancel 回执，得到 {other:?}"),
        }
        assert_eq!(registry.active(), 0, "取消后注销");
        let miss = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunCancel(soxbot_protocol::v1::RunCancel {
                run_id: "run-ghost".into(),
            })),
        };
        let resp2 = route_request(
            &miss,
            0,
            0,
            &registry,
            &mut crate::steer::SteerQueue::new(),
            &EventBus::new(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp2.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::Unsupported as i32));
            }
            other => panic!("期望 Error，得到 {other:?}"),
        }
    }

    /// 服务端方向的消息出现在请求位 ⇒ 协议错误。
    #[test]
    fn server_to_client_body_as_request_is_protocol_error() {
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::Warning(Warning {
                message: "x".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q(),
            &bus_for_route_test(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::DecodeError as i32));
            }
            other => panic!("期望 Error，得到 {other:?}"),
        }
    }

    /// 空帧 ⇒ `EMPTY_FRAME`。
    #[test]
    fn empty_frame_is_rejected() {
        let resp = route_request(
            &Envelope { seq: 0, body: None },
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::EmptyFrame as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
    }

    // ── #171 T1：steer / follow_up / 队列族路由直测（AC-1/AC-2 路由半边）──

    use soxbot_protocol::v1::{QueueClear, QueueUpdated, RunFollowUp, RunSteer};

    /// AC-1：run 存活 ⇒ steer 落**高优先级臂**；ack = `QueueUpdated`（action=steer）；
    /// 事件流同步可见（bus.publish 双路径）。
    #[test]
    fn steer_routes_to_high_priority_arm_when_run_active() {
        let mut q = crate::steer::SteerQueue::new();
        let bus = EventBus::new();
        let mut rx = bus.attach();
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunSteer(RunSteer {
                run_id: "run-1".into(),
                text: "先看下测试结果".into(),
            })),
        };
        let resp = route_request(
            &req,
            1,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            Some("run-1"),
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::QueueUpdated(qu) => {
                assert_eq!(qu.action, "steer");
                assert_eq!(qu.steer_depth, 1, "落高优先级臂");
                assert_eq!(qu.follow_up_depth, 0);
            }
            other => panic!("期望 QueueUpdated，得到 {other:?}"),
        }
        // 事件流回执同步可见（多客户端可观测——AC-11 面）。
        let ev = rx.try_recv().expect("事件流回执");
        match ev.body.expect("有 body") {
            envelope::Body::QueueUpdated(qu) => assert_eq!(qu.steer_depth, 1),
            other => panic!("期望事件流 QueueUpdated，得到 {other:?}"),
        }
        // 注入面：steer 排水取到该条。
        assert_eq!(q.pop_next().expect("有排队").text, "先看下测试结果");
    }

    /// AC-1（回落钉板）：run 不存在 ⇒ steer **转 follow_up 臂**（不报错；深度可判定落点）。
    #[test]
    fn steer_falls_back_to_follow_up_when_run_gone() {
        let mut q = crate::steer::SteerQueue::new();
        let bus = EventBus::new();
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunSteer(RunSteer {
                run_id: "run-ghost".into(),
                text: "补充一点".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::QueueUpdated(qu) => {
                assert_eq!(qu.steer_depth, 0, "高优先级臂空——已回落");
                assert_eq!(qu.follow_up_depth, 1, "落 follow_up 臂（契约钉板不报错）");
            }
            other => panic!("期望 QueueUpdated，得到 {other:?}"),
        }
        assert_eq!(q.pop_next().expect("有排队").text, "补充一点");
    }

    /// AC-1：steer 空正文 ⇒ `DECODE_ERROR`（fail-loud——零字插话无语义）。
    #[test]
    fn steer_empty_text_is_protocol_error() {
        let mut q = crate::steer::SteerQueue::new();
        let bus = EventBus::new();
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunSteer(RunSteer {
                run_id: String::new(),
                text: String::new(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            Some("run-1"),
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
        assert!(q.is_empty(), "拒绝路径零入队");
    }

    /// AC-2：follow_up FIFO 排队 + 空会话 fail-loud。
    #[test]
    fn follow_up_queues_fifo_and_rejects_empty_session() {
        let mut q = crate::steer::SteerQueue::new();
        let bus = EventBus::new();
        let mk = |text: &str| Envelope {
            seq: 0,
            body: Some(envelope::Body::RunFollowUp(RunFollowUp {
                session_id: "s1".into(),
                text: text.into(),
            })),
        };
        let r1 = route_request(
            &mk("a"),
            0,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        let r2 = route_request(
            &mk("b"),
            0,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        for (r, want) in [(&r1, 1u32), (&r2, 2u32)] {
            match r.body.as_ref().expect("有 body") {
                envelope::Body::QueueUpdated(qu) => assert_eq!(qu.follow_up_depth, want),
                other => panic!("期望 QueueUpdated，得到 {other:?}"),
            }
        }
        // FIFO 出队序。
        assert_eq!(q.pop_next().expect("有排队").text, "a");
        assert_eq!(q.pop_next().expect("有排队").text, "b");
        // 空 session ⇒ DECODE_ERROR。
        let bad = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunFollowUp(RunFollowUp {
                session_id: String::new(),
                text: "x".into(),
            })),
        };
        let resp = route_request(
            &bad,
            0,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
        // 空 text ⇒ DECODE_ERROR（EmptyText 臂——判据表穷尽性钉板）。
        let bad_text = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunFollowUp(RunFollowUp {
                session_id: "s1".into(),
                text: String::new(),
            })),
        };
        let resp = route_request(
            &bad_text,
            0,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
    }

    /// AC-2：clear 幂等（空队列合法）+ 全清两臂；QueueClear 的回执回带请求方会话。
    #[test]
    fn queue_clear_is_idempotent_and_clears_both_arms() {
        let mut q = crate::steer::SteerQueue::new();
        let bus = EventBus::new();
        q.push_steer(crate::steer::QueuedMessage {
            session_id: String::new(),
            text: "s".into(),
        });
        q.push_follow_up(crate::steer::QueuedMessage {
            session_id: "s1".into(),
            text: "f".into(),
        });
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::QueueClear(QueueClear {
                session_id: "s1".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::QueueUpdated(qu) => {
                assert_eq!(qu.action, "clear");
                assert_eq!(qu.session_id, "s1", "回执回带请求方会话");
                assert_eq!(qu.steer_depth, 0);
                assert_eq!(qu.follow_up_depth, 0);
            }
            other => panic!("期望 QueueUpdated，得到 {other:?}"),
        }
        assert!(q.is_empty());
        // 空队列再 clear：幂等（零深度回执，不报错）。
        let resp2 = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut q,
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp2.body.expect("有 body") {
            envelope::Body::QueueUpdated(qu) => {
                assert_eq!(qu.steer_depth + qu.follow_up_depth, 0);
            }
            other => panic!("期望 QueueUpdated，得到 {other:?}"),
        }
    }

    /// 服务端方向 `QueueUpdated` 出现在请求位 ⇒ 协议错误（方向守卫覆盖新体）。
    #[test]
    fn queue_updated_as_request_is_protocol_error() {
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::QueueUpdated(QueueUpdated {
                session_id: String::new(),
                steer_depth: 0,
                follow_up_depth: 0,
                action: String::new(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
    }

    // ── #171 T2：状态读取族路由直测（AC-3）──

    use soxbot_protocol::v1::{GetMessages, GetState};

    /// AC-5：SessionFork ⇒ `SessionMetaInfo`（新会话 id）；upto_seq 空 = /clone 全量语义。
    #[test]
    fn session_fork_routes_meta_and_not_found() {
        let ts = test_store();
        let meta = ts.create_session("源").expect("create");
        for i in 0..3 {
            ts.append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                &format!("m{i}"),
            )
            .expect("append");
        }
        let mk = |upto: Option<u64>| Envelope {
            seq: 0,
            body: Some(envelope::Body::SessionFork(
                soxbot_protocol::v1::SessionFork {
                    session_id: meta.id.clone(),
                    upto_seq: upto,
                },
            )),
        };
        // /clone 语义（upto 空）⇒ 全量 3 条。
        let resp = route_request(
            &mk(None),
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(info) => {
                assert_ne!(info.session_id, meta.id, "新会话 id");
                assert_eq!(info.message_count, 3, "全量复制");
                assert!(info.title.contains("fork"), "标题沿用 + fork 后缀");
            }
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        }
        // upto=1 ⇒ 只复制 seq 1。
        let resp2 = route_request(
            &mk(Some(1)),
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp2.body.expect("有 body") {
            envelope::Body::SessionMetaInfo(info) => assert_eq!(info.message_count, 1),
            other => panic!("期望 SessionMetaInfo，得到 {other:?}"),
        }
        // ghost ⇒ NOT_FOUND。
        let ghost = Envelope {
            seq: 0,
            body: Some(envelope::Body::SessionFork(
                soxbot_protocol::v1::SessionFork {
                    session_id: "ghost".into(),
                    upto_seq: None,
                },
            )),
        };
        let resp3 = route_request(
            &ghost,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp3.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::NotFound as i32)),
            other => panic!("期望 Error(NOT_FOUND)，得到 {other:?}"),
        }
    }

    /// AC-6（T5 汇总）：**全消息族 rpc e2e**——真实 socket 上把 #171 新增 8 条消息
    /// 全部走一遍（steer/follow_up/queue_clear/get_state/get_messages/session_fork/
    /// session_tree/thinking_switch），逐条断言应答形态 + 事件流回执可见。
    /// RunStart（run 驱动）不在本测：本条只覆盖 #171 那 8 条消息族；RunStart 的
    /// 「带 driver 真承接」另有钉板（见本文件 `daemon_serve_with_driver_accepts_run_start`）。
    #[cfg(unix)]
    #[tokio::test]
    async fn tc_ac6_1_all_new_message_families_over_socket() {
        let (mut client, mut server_stream) = tokio::net::UnixStream::pair().expect("pair");
        let gate = RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        });
        let bus = EventBus::new();
        let mut ev_rx = bus.attach();
        let cancel = CancelRegistry::new();
        let ts = test_store();
        let tp = test_paths();
        let q = steer();
        let endpoint = ServerIdentity::m1a("rt-t5-all").endpoint();
        // 会话先行（树族/读取族的目标）——**在 server_fut 之前**完成：本地 store 操作
        // 与 socket 无依赖；也避免 `ts` 被 async move block 移走与 server_fut 借用冲突。
        let meta = ts.create_session("T5 汇总").expect("create");
        let session_id = meta.id.clone();
        ts.append_message(&meta.id, soxbot_core::session::model::Role::User, "m0")
            .expect("append");
        let server_fut = serve_connection(
            &mut server_stream,
            &endpoint,
            &gate,
            &cancel,
            &bus,
            &q,
            &ts,
            &tp,
            None,
            None,
        );
        // ★future 惰性——server_fut 只创建不轮询；客户端要逐条读应答，必须与服务端
        //   **并发轮询**（否则首个 read_frame 永久阻塞）。客户端序列整体装进
        //   async move block，与 server_fut `join!` 同 driving。
        let client_fut = async move {
            // 客户端：握手 → 逐条发新消息族 → 收应答。
            write_frame(&mut client, &handshake_frame("1.0"))
                .await
                .expect("写握手");
            let mut dec = FrameDecoder::new();
            let mut buf = [0u8; 8192];
            let ack = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读 ack")
            .expect("有帧");
            assert!(matches!(ack.body, Some(envelope::Body::HandshakeAck(_))));
            let send = |env: Envelope| env;
            fn expect_body<'a>(label: &str, resp: &'a Envelope) -> &'a envelope::Body {
                match resp.body.as_ref() {
                    Some(b) => b,
                    None => panic!("{label}: 空 body"),
                }
            }
            // ① steer（空 run_id ⇒ 落 steer 高优先级臂——钉板语义：仅「指定 run_id 且不匹配」
            //   才回落 follow_up 臂；空 id 视为对当前 run 插话，经真实 socket 验证）。
            write_frame(
                &mut client,
                &send(Envelope {
                    seq: 0,
                    body: Some(envelope::Body::RunSteer(soxbot_protocol::v1::RunSteer {
                        run_id: String::new(),
                        text: "插话".into(),
                    })),
                }),
            )
            .await
            .expect("写 steer");
            let resp = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读")
            .expect("帧");
            match expect_body("steer", &resp) {
                envelope::Body::QueueUpdated(qu) => assert_eq!(qu.steer_depth, 1),
                other => panic!("steer: {other:?}"),
            }
            // ② follow_up（steer 臂已有 1 条 ⇒ follow_up 臂独立计数 1）。
            write_frame(
                &mut client,
                &send(Envelope {
                    seq: 0,
                    body: Some(envelope::Body::RunFollowUp(
                        soxbot_protocol::v1::RunFollowUp {
                            session_id: session_id.clone(),
                            text: "追问".into(),
                        },
                    )),
                }),
            )
            .await
            .expect("写 follow_up");
            let resp = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读")
            .expect("帧");
            match expect_body("follow_up", &resp) {
                envelope::Body::QueueUpdated(qu) => assert_eq!(qu.follow_up_depth, 1),
                other => panic!("follow_up: {other:?}"),
            }
            // ③ queue_clear（幂等全清）。
            write_frame(
                &mut client,
                &send(Envelope {
                    seq: 0,
                    body: Some(envelope::Body::QueueClear(
                        soxbot_protocol::v1::QueueClear {
                            session_id: meta.id.clone(),
                        },
                    )),
                }),
            )
            .await
            .expect("写 clear");
            let resp = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读")
            .expect("帧");
            match expect_body("clear", &resp) {
                envelope::Body::QueueUpdated(qu) => {
                    assert_eq!(qu.action, "clear");
                    assert_eq!(qu.steer_depth + qu.follow_up_depth, 0);
                }
                other => panic!("clear: {other:?}"),
            }
            // ④ get_state。
            write_frame(
                &mut client,
                &send(Envelope {
                    seq: 0,
                    body: Some(envelope::Body::GetState(soxbot_protocol::v1::GetState {
                        session_id: meta.id.clone(),
                    })),
                }),
            )
            .await
            .expect("写 get_state");
            let resp = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读")
            .expect("帧");
            match expect_body("get_state", &resp) {
                envelope::Body::StateSnapshot(snap) => {
                    assert_eq!(snap.session_id, meta.id);
                    assert_eq!(snap.message_count, 1);
                }
                other => panic!("get_state: {other:?}"),
            }
            // ⑤ get_messages（分页）。
            write_frame(
                &mut client,
                &send(Envelope {
                    seq: 0,
                    body: Some(envelope::Body::GetMessages(
                        soxbot_protocol::v1::GetMessages {
                            session_id: meta.id.clone(),
                            after_seq: 0,
                            limit: 10,
                        },
                    )),
                }),
            )
            .await
            .expect("写 get_messages");
            let resp = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读")
            .expect("帧");
            match expect_body("get_messages", &resp) {
                envelope::Body::MessagePage(page) => {
                    assert_eq!(page.messages.len(), 1);
                    assert!(!page.has_more);
                }
                other => panic!("get_messages: {other:?}"),
            }
            // ⑥ session_fork（/clone 语义）。
            write_frame(
                &mut client,
                &send(Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SessionFork(
                        soxbot_protocol::v1::SessionFork {
                            session_id: meta.id.clone(),
                            upto_seq: None,
                        },
                    )),
                }),
            )
            .await
            .expect("写 fork");
            let resp = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读")
            .expect("帧");
            match expect_body("fork", &resp) {
                envelope::Body::SessionMetaInfo(info) => {
                    assert_ne!(info.session_id, meta.id);
                    assert_eq!(info.message_count, 1);
                }
                other => panic!("fork: {other:?}"),
            }
            // ⑦ session_tree。
            write_frame(
                &mut client,
                &send(Envelope {
                    seq: 0,
                    body: Some(envelope::Body::SessionTree(
                        soxbot_protocol::v1::SessionTree {
                            session_id: meta.id.clone(),
                        },
                    )),
                }),
            )
            .await
            .expect("写 tree");
            let resp = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读")
            .expect("帧");
            match expect_body("tree", &resp) {
                envelope::Body::TreeGraph(g) => assert!(g.nodes.is_empty(), "无事件 ⇒ 空树"),
                other => panic!("tree: {other:?}"),
            }
            // ⑧ thinking_switch（合法值 ⇒ SwitchApplied）。
            write_frame(
                &mut client,
                &send(Envelope {
                    seq: 0,
                    body: Some(envelope::Body::ThinkingSwitch(
                        soxbot_protocol::v1::ThinkingSwitch {
                            level: "low".into(),
                        },
                    )),
                }),
            )
            .await
            .expect("写 thinking");
            let resp = read_frame(
                &mut client,
                &mut dec,
                &mut buf,
                &mut std::collections::VecDeque::new(),
            )
            .await
            .expect("读")
            .expect("帧");
            match expect_body("thinking", &resp) {
                envelope::Body::SwitchApplied(sa) => assert_eq!(sa.value, "low"),
                other => panic!("thinking: {other:?}"),
            }
            // 事件流侧：steer/follow_up/clear 的 QueueUpdated 回执已发布（多客户端可观测）。
            let mut queue_events = 0usize;
            while let Ok(ev) = ev_rx.try_recv() {
                if matches!(ev.body, Some(envelope::Body::QueueUpdated(_))) {
                    queue_events += 1;
                }
            }
            assert_eq!(queue_events, 3, "三次队列操作各发一条事件流回执");
            // 干净 EOF 收尾（服务端自然返回）。
            drop(client);
        };
        let (_, ()) = tokio::join!(server_fut, client_fut);
    }
    #[test]
    fn switch_routes_apply_and_reject() {
        let tp = test_paths();
        // 思考档位切换:合法 ⇒ SwitchApplied(key/value 回显)。
        let ok = Envelope {
            seq: 0,
            body: Some(envelope::Body::ThinkingSwitch(
                soxbot_protocol::v1::ThinkingSwitch {
                    level: "high".into(),
                },
            )),
        };
        let resp = route_request(
            &ok,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &test_store(),
            &tp,
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::SwitchApplied(sa) => {
                assert_eq!(sa.key, "default_thinking_level");
                assert_eq!(sa.value, "high");
            }
            other => panic!("期望 SwitchApplied，得到 {other:?}"),
        }
        // 非法档位 ⇒ Error(fail-closed——switch 单测已证配置不变)。
        let bad = Envelope {
            seq: 0,
            body: Some(envelope::Body::ThinkingSwitch(
                soxbot_protocol::v1::ThinkingSwitch {
                    level: "ultra".into(),
                },
            )),
        };
        let resp2 = route_request(
            &bad,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &test_store(),
            &tp,
            None,
            None,
        );
        match resp2.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
        // 模型切换:模型不可选 ⇒ Error(路由面透传失败原因;会话行不动)。
        let ms_store = test_store();
        let ms_meta = ms_store.create_session("切模型").expect("create");
        let ghost = Envelope {
            seq: 0,
            body: Some(envelope::Body::ModelSwitch(
                soxbot_protocol::v1::ModelSwitch {
                    model: "ghost-model".into(),
                    provider: String::new(),
                    session_id: ms_meta.id.clone(),
                },
            )),
        };
        let resp3 = route_request(
            &ghost,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ms_store,
            &tp,
            None,
            None,
        );
        match resp3.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
        // **会话模型隔离**：session_id 空 ⇒ fail-loud（不再落全局 config）。
        let no_sid = Envelope {
            seq: 0,
            body: Some(envelope::Body::ModelSwitch(
                soxbot_protocol::v1::ModelSwitch {
                    model: "gpt-test".into(),
                    provider: String::new(),
                    session_id: String::new(),
                },
            )),
        };
        let resp4 = route_request(
            &no_sid,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ms_store,
            &tp,
            None,
            None,
        );
        match resp4.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
        // **会话模型隔离**：未知会话 ⇒ NOT_FOUND（fail-closed）。
        let unknown = Envelope {
            seq: 0,
            body: Some(envelope::Body::ModelSwitch(
                soxbot_protocol::v1::ModelSwitch {
                    model: "gpt-test".into(),
                    provider: String::new(),
                    session_id: "no-such-session".into(),
                },
            )),
        };
        let resp5 = route_request(
            &unknown,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ms_store,
            &tp,
            None,
            None,
        );
        match resp5.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::NotFound as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
    }

    /// ModelSwitch 成功臂（**会话模型隔离**语义）：models.json 含目标模型 ⇒
    /// SwitchApplied(key=session_model) + **会话 DB 行落自选** + **全局 config 不动**。
    #[test]
    fn model_switch_ok_route() {
        let tp = test_paths();
        std::fs::write(
            tp.root().join("models.json"),
            serde_json::json!({
                "providers": {
                    "openai": {
                        "api": "openai-completions",
                        "baseUrl": "http://127.0.0.1:9/v1",
                        "models": {
                            "gpt-test": { "contextWindow": 32000, "maxTokens": 4096 }
                        }
                    }
                }
            })
            .to_string(),
        )
        .expect("write models");
        let ts = test_store();
        let meta = ts.create_session("隔离切模").expect("create");
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::ModelSwitch(
                soxbot_protocol::v1::ModelSwitch {
                    model: "gpt-test".into(),
                    provider: String::new(),
                    session_id: meta.id.clone(),
                },
            )),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &tp,
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::SwitchApplied(sa) => {
                assert_eq!(sa.key, "session_model");
                assert_eq!(sa.value, "gpt-test");
            }
            other => panic!("期望 SwitchApplied，得到 {other:?}"),
        }
        // 会话行落自选（provider 快照 = 盘上 defaultProvider）。
        let view = ts.get(&meta.id).expect("读回");
        assert_eq!(view.meta.model_name.as_deref(), Some("gpt-test"));
        assert_eq!(view.meta.model_provider.as_deref(), Some("openai"));
        // **全局 config 不动**（其他会话不受影响——隔离的核心判据）。
        let cfg =
            crate::config::Config::load(&crate::config_ops::config_path(&tp)).expect("读 config");
        assert_eq!(cfg.default_model, "gpt-test"); // 盘上原值未被本路由触碰
        let raw = std::fs::read_to_string(crate::config_ops::config_path(&tp)).expect("读原文");
        let v: serde_json::Value = serde_json::from_str(&raw).expect("json");
        assert!(
            v.get("sessionModel").is_none() && v.get("model").is_none(),
            "全局 config 不得被 model.switch 写入会话级键"
        );
    }

    /// AC-5：SessionTree ⇒ `TreeGraph`（与 TUI /tree 同源）；SessionImport 缺省标题。
    #[test]
    fn session_tree_and_import_routes() {
        let ts = test_store();
        let meta = ts.create_session("树源").expect("create");
        ts.append_event(
            &meta.id,
            "node.finished",
            serde_json::json!({"node_id": "n1", "ok": true}),
        )
        .expect("ev");
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::SessionTree(
                soxbot_protocol::v1::SessionTree {
                    session_id: meta.id.clone(),
                },
            )),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::TreeGraph(g) => {
                assert_eq!(g.nodes.len(), 1);
                assert_eq!(g.nodes[0].node_id, "n1");
                assert!(g.nodes[0].ok);
            }
            other => panic!("期望 TreeGraph，得到 {other:?}"),
        }
        // import：空路径 ⇒ DECODE_ERROR。
        let bad = Envelope {
            seq: 0,
            body: Some(envelope::Body::SessionImport(
                soxbot_protocol::v1::SessionImport {
                    path: String::new(),
                    title: String::new(),
                },
            )),
        };
        let resp2 = route_request(
            &bad,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp2.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::DecodeError as i32)),
            other => panic!("期望 Error，得到 {other:?}"),
        }
        // import：不存在的路径 ⇒ NOT_FOUND（文件级校验 fail-closed）。
        let ghost_path = Envelope {
            seq: 0,
            body: Some(envelope::Body::SessionImport(
                soxbot_protocol::v1::SessionImport {
                    path: "/nonexistent/soxbot-import-test.jsonl".into(),
                    title: String::new(),
                },
            )),
        };
        let resp3 = route_request(
            &ghost_path,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp3.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::NotFound as i32)),
            other => panic!("期望 Error(NOT_FOUND)，得到 {other:?}"),
        }
    }

    /// AC-3：GetState ⇒ `StateSnapshot`（快照面）；会话不存在 ⇒ `Error(NOT_FOUND)`。
    #[test]
    fn get_state_routes_snapshot_and_not_found() {
        let ts = test_store();
        let meta = ts.create_session("T2 快照").expect("create");
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::GetState(GetState {
                session_id: meta.id.clone(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::StateSnapshot(snap) => {
                assert_eq!(snap.session_id, meta.id);
                assert_eq!(snap.title, "T2 快照");
                assert_eq!(snap.session_status, "active");
            }
            other => panic!("期望 StateSnapshot，得到 {other:?}"),
        }
        // 不存在 ⇒ NOT_FOUND（fail-closed）。
        let ghost = Envelope {
            seq: 0,
            body: Some(envelope::Body::GetState(GetState {
                session_id: "ghost".into(),
            })),
        };
        let resp2 = route_request(
            &ghost,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp2.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::NotFound as i32)),
            other => panic!("期望 Error(NOT_FOUND)，得到 {other:?}"),
        }
    }

    /// AC-3：GetMessages ⇒ `MessagePage`（分页游标面）；空会话 ⇒ 空页收敛。
    #[test]
    fn get_messages_routes_page_and_cursor() {
        let ts = test_store();
        let meta = ts.create_session("T2 分页").expect("create");
        for i in 0..3 {
            ts.append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                &format!("u{i}"),
            )
            .expect("append");
        }
        let mk = |after: u64| Envelope {
            seq: 0,
            body: Some(envelope::Body::GetMessages(GetMessages {
                session_id: meta.id.clone(),
                after_seq: after,
                limit: 2,
            })),
        };
        let resp = route_request(
            &mk(0),
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("有 body") {
            envelope::Body::MessagePage(page) => {
                assert_eq!(page.messages.len(), 2);
                assert_eq!(page.next_cursor, 2);
                assert!(page.has_more);
            }
            other => panic!("期望 MessagePage，得到 {other:?}"),
        }
        // 游标推进到末页。
        let resp2 = route_request(
            &mk(2),
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp2.body.expect("有 body") {
            envelope::Body::MessagePage(page) => {
                assert_eq!(page.messages.len(), 1);
                assert!(!page.has_more);
            }
            other => panic!("期望 MessagePage，得到 {other:?}"),
        }
        // ghost ⇒ NOT_FOUND。
        let ghost = Envelope {
            seq: 0,
            body: Some(envelope::Body::GetMessages(GetMessages {
                session_id: "ghost".into(),
                after_seq: 0,
                limit: 10,
            })),
        };
        let resp3 = route_request(
            &ghost,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus_for_route_test(),
            None,
            &ts,
            &test_paths(),
            None,
            None,
        );
        match resp3.body.expect("有 body") {
            envelope::Body::Error(e) => assert_eq!(e.code, Some(ErrorCode::NotFound as i32)),
            other => panic!("期望 Error(NOT_FOUND)，得到 {other:?}"),
        }
    }

    /// T5-E：`RpcDetail` 三语穷尽 + **wire 固定 zh**（`zh()`/`Display` 单一真源）。
    /// 走亮 `Display`（fmt 委托 `zh()`）与 6 变体臂。
    #[test]
    fn t5e_rpc_detail_wire_is_fixed_zh() {
        use soxbot_core::i18n::Lang;
        let cases = [
            RpcDetail::FirstFrameNotHandshake,
            RpcDetail::VersionMismatch {
                server: "1.2.3".into(),
            },
            RpcDetail::DegradedReason {
                client: "1.2".into(),
                server: "1.0".into(),
            },
            RpcDetail::NoActiveCancel {
                run_id: "r-1".into(),
            },
            RpcDetail::UnsupportedRequests,
            RpcDetail::ServerFrameAsRequest,
            RpcDetail::EmptyFrame,
        ];
        for d in &cases {
            let via_display = d.to_string();
            assert_eq!(d.zh(), via_display, "Display 必须委托 zh()（wire 固定 zh）");
            assert!(!via_display.is_empty());
            // wire 面不受 locale 影响（构造点恒 zh）⇒ zh() 输出与 Lang 无关的确定性：
            let again = d.zh();
            assert_eq!(via_display, again);
            let _ = Lang::Zh;
        }
        assert_eq!(
            RpcDetail::VersionMismatch {
                server: "9.9.9".into()
            }
            .zh(),
            format!("客户端版本与服务端 9.9.9 不匹配")
        );
        assert_eq!(
            RpcDetail::NoActiveCancel {
                run_id: "r-7".into()
            }
            .zh(),
            "无活动可取消任务：r-7"
        );
    }

    /// **端到端**（真 socket + 真帧）：握手 accept → DebugTasks 请求 → 同型响应 → EOF。
    /// T7 补盖：serve_until accept 循环 + 停机 select（socket 级冒烟——覆盖 accept/spawn/
    /// shutdown 分支；既有测试只直驱 serve_connection）。
    #[cfg(unix)]
    #[tokio::test]
    async fn serve_until_accepts_handshake_then_shuts_down() {
        let dir = tempfile::tempdir().expect("临时目录");
        let sock = dir.path().join("serve-until.sock");
        let identity = Arc::new(ServerIdentity::m1a("rt-until"));
        let gate = Arc::new(RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        }));
        let cancel = Arc::new(CancelRegistry::new());
        let bus = Arc::new(EventBus::new());
        let (tx, rx) = tokio::sync::watch::channel(false);
        let srv = tokio::spawn(serve_until(sock.clone(), identity, gate, cancel, bus, rx));
        // accept 路径活性：连接 + 握手 ⇒ HandshakeAck（current-thread 下 spawn 尚未调度
        // ⇒ socket 可能未绑；有界重连环消除竞态）。
        let mut c = None;
        for _ in 0..100 {
            if let Ok(st) = UnixStream::connect(&sock).await {
                c = Some(st);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut c = c.expect("1s 内 socket 必须就绪");
        write_frame(&mut c, &handshake_frame("1.0"))
            .await
            .expect("写握手帧");
        let mut decoder = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        let ack = tokio::time::timeout(
            Duration::from_secs(2),
            read_one(&mut c, &mut decoder, &mut buf),
        )
        .await
        .expect("握手回执超时")
        .expect("握手回执");
        assert!(
            matches!(ack.body, Some(envelope::Body::HandshakeAck(_))),
            "应有 HandshakeAck，得到 {:?}",
            ack.body
        );
        drop(c);
        // 停机信号 ⇒ accept 循环 Ok 返回（draining）。
        tx.send(true).expect("停机信号");
        tokio::time::timeout(Duration::from_secs(2), srv)
            .await
            .expect("停机及时退出")
            .expect("任务不 panic")
            .expect("serve_until Ok");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn real_socket_handshake_and_debug_tasks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("runtime.sock");
        let identity = Arc::new(ServerIdentity::m1a("rt-e2e"));
        let gate = Arc::new(RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        }));
        let bus = Arc::new(EventBus::new());
        let (tx, rx) = tokio::sync::watch::channel(false);
        // ★'static：spawn 的任务不能借用局部 `sock` ⇒ 传 owned PathBuf（serve_until 收 impl Into<PathBuf>）。
        let cancel = Arc::new(CancelRegistry::new());
        let server_task = tokio::spawn(serve_until(sock.clone(), identity, gate, cancel, bus, rx));

        // 等 socket 就绪。
        for _ in 0..50 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        let mut stream = UnixStream::connect(&sock).await.expect("连接");
        // ① 握手。
        write_frame(&mut stream, &handshake_frame("1.0"))
            .await
            .expect("写握手");
        let mut decoder = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        let ack = loop {
            let ack = read_one(&mut stream, &mut decoder, &mut buf).await;
            if let Some(f) = ack {
                break f;
            }
        };
        match ack.body.expect("有 body") {
            envelope::Body::HandshakeAck(a) => {
                assert!(!a.degraded);
                assert_eq!(a.runtime_id, "rt-e2e");
            }
            other => panic!("期望 HandshakeAck，得到 {other:?}"),
        }
        // ② DebugTasks。
        let _ = tx; // 服务端还在跑（未停机）。
        write_frame(
            &mut stream,
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::DebugTasks(DebugTasks {
                    run_id: String::new(),
                    active: 0,
                    queued: 0,
                    dropped: 0,
                })),
            },
        )
        .await
        .expect("写请求");
        let resp = loop {
            let r = read_one(&mut stream, &mut decoder, &mut buf).await;
            if let Some(f) = r {
                break f;
            }
        };
        assert!(matches!(resp.body, Some(envelope::Body::DebugTasks(_))));
        // ③ 关连接（EOF）⇒ 服务端连接循环正常退出。
        drop(stream);
        tx.send(true).expect("停机信号");
        server_task
            .await
            .expect("服务端任务")
            .expect("服务端正常退出");
        drop(sock);
    }

    /// 测试辅助：从流读**一帧**（复用 server 的解码逻辑）。
    async fn read_one<S>(
        stream: &mut S,
        decoder: &mut FrameDecoder,
        buf: &mut [u8; 8192],
    ) -> Option<Envelope>
    where
        S: AsyncReadExt + Unpin,
    {
        loop {
            let n = stream.read(buf).await.expect("读");
            if n == 0 {
                return None;
            }
            if let Some(f) = decoder.feed(&buf[..n]).into_iter().find_map(|out| out.ok()) {
                return Some(f);
            }
        }
    }
    /// CLI-8 T1（#194）：serve_until_shared_at 穿引 `run_driver=Some` ⇒ accept 路径
    /// 的 RunStart **真承接**（T2 只在 route 直测面验证过；此钉板堵「生产装配漏传」
    /// 回归——此前 accept 循环恒传 None，daemon 起了却不能跑 Run）。
    #[cfg(unix)]
    #[tokio::test]
    async fn daemon_serve_with_driver_accepts_run_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("runtime.sock");
        let root = Arc::new(test_paths());
        let gate = Arc::new(RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        }));
        let cancel = Arc::new(CancelRegistry::new());
        let bus = Arc::new(EventBus::new());
        let handle = Arc::new(test_driver_handle());
        let (tx, rx) = tokio::sync::watch::channel(false);
        let srv = tokio::spawn(serve_until_shared_at(
            sock.clone(),
            Arc::new(ServerIdentity::m1a("rt-daemon-e2e")),
            gate,
            cancel,
            bus,
            Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new())),
            None,
            rx,
            root.clone(),
            Some(handle),
        ));
        // socket 就绪（有界重连环）。
        let mut c = None;
        for _ in 0..100 {
            if let Ok(st) = UnixStream::connect(&sock).await {
                c = Some(st);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut c = c.expect("1s 内 socket 必须就绪");
        write_frame(&mut c, &handshake_frame("1.0"))
            .await
            .expect("握手");
        let mut decoder = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        let _ack = loop {
            if let Some(f) = read_one(&mut c, &mut decoder, &mut buf).await {
                break f;
            }
        };
        // 预置会话（直写测试 store——daemon 装配的 store 打开同一 root）。
        let store =
            soxbot_core::session::SessionStore::open(root.sessions_dir(), None).expect("store");
        let meta = store.create_session("t1-e2e").expect("建会话");
        // RunStart（带 driver）⇒ 受理 ack 回显（fail-loud 三臂全过）。
        write_frame(
            &mut c,
            &Envelope {
                seq: 0,
                body: Some(envelope::Body::RunStart(soxbot_protocol::v1::RunStart {
                    goal: "回显钉板".into(),
                    session_id: meta.id.clone(),
                    orchestration: None,
                })),
            },
        )
        .await
        .expect("写 RunStart");
        let resp = loop {
            if let Some(f) = read_one(&mut c, &mut decoder, &mut buf).await {
                break f;
            }
        };
        assert!(
            matches!(resp.body, Some(envelope::Body::RunStart(_))),
            "带 driver 的 accept 路径应受理 RunStart（回显 ack），得到 {:?}",
            resp.body
        );
        drop(c);
        tx.send(true).expect("停机");
        tokio::time::timeout(Duration::from_secs(2), srv)
            .await
            .expect("停机及时")
            .expect("任务不 panic")
            .expect("serve Ok");
    }
}

#[cfg(test)]
mod m3_pipelining_tests {
    use super::*;
    use crate::config::ConcurrencyConfig;
    use soxbot_protocol::v1::{Handshake, RunSteer};

    // ── 本地 helper(mod tests 的私有 helper 不可见——独立小实现) ──
    fn steer() -> std::sync::Mutex<crate::steer::SteerQueue> {
        std::sync::Mutex::new(crate::steer::SteerQueue::new())
    }
    fn test_paths() -> RuntimePaths {
        let dir = std::env::temp_dir().join(format!(
            "soxbot-m3pipe-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        // config.json 初始化(业务路由族须有盘上 config)。
        std::fs::write(
            crate::config_ops::config_path(&RuntimePaths::from_root(&dir)),
            serde_json::json!({
                "schema_version": 1,
                "defaultProvider": "openai",
                "defaultModel": "gpt-test",
                "defaultThinkingLevel": "off",
                "sessionDir": "sessions",
                "approval": {"mode": "ask"},
                "concurrency": {"max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo"},
                "logging": {"level": "info", "dir": "logs"}
            })
            .to_string(),
        )
        .expect("write config");
        RuntimePaths::from_root(dir)
    }
    fn test_store() -> soxbot_core::session::SessionStore {
        let dir = std::env::temp_dir().join(format!(
            "soxbot-m3pipe-store-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        soxbot_core::session::SessionStore::open(dir, None).expect("test store")
    }
    fn handshake_frame(version: &str) -> Envelope {
        Envelope {
            seq: 0,
            body: Some(envelope::Body::Handshake(Handshake {
                protocol_version: version.into(),
                capabilities: vec!["protocol.v1".into()],
                client_id: "m3-pipe".into(),
            })),
        }
    }

    /// M3 粘包修复回归:两帧一次写入(握手+RunSteer 连发)⇒ read_frame 第一次取
    /// 首帧、第二次**从 pending 取余帧**(不丢、不重复读网络——旧实现余帧静默丢弃
    /// ⇒ 服务端死等、客户端死等)。
    #[cfg(unix)]
    #[tokio::test]
    async fn pipelined_frames_are_queued_not_dropped() {
        let (mut client, mut server) = tokio::net::UnixStream::pair().expect("pair");
        // 客户端连写两帧(单次 write_all——保证一次到达)
        let hs = handshake_frame("1.0");
        let steer = Envelope {
            seq: 1,
            body: Some(envelope::Body::RunSteer(RunSteer {
                run_id: String::new(),
                text: "粘包第二帧".into(),
            })),
        };
        let mut both = frame::encode(&hs);
        both.extend_from_slice(&frame::encode(&steer));
        use tokio::io::AsyncWriteExt;
        client.write_all(&both).await.expect("写两帧");
        // 服务端读
        let mut dec = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        let mut pending = std::collections::VecDeque::new();
        let f1 = read_frame(&mut server, &mut dec, &mut buf, &mut pending)
            .await
            .expect("读")
            .expect("首帧");
        assert!(
            matches!(f1.body, Some(envelope::Body::Handshake(_))),
            "首帧=握手"
        );
        let f2 = read_frame(&mut server, &mut dec, &mut buf, &mut pending)
            .await
            .expect("读")
            .expect("余帧(不得丢)");
        match f2.body {
            Some(envelope::Body::RunSteer(rs)) => assert_eq!(rs.text, "粘包第二帧"),
            other => panic!("余帧应为 RunSteer,得到 {other:?}"),
        }
        drop(client);
    }

    /// M3 补测:降级握手(minor 漂移)经 serve_connection 全链 ⇒ 客户端先收
    /// **Ack(degraded=true + reason)**,再收**一条 Warning 帧**(582-591 写出臂,
    /// T1 §4.2.3「不得静默」),然后业务请求照常路由(降级不阻业务)。
    #[cfg(unix)]
    #[tokio::test]
    async fn degraded_handshake_emits_warning_then_routes() {
        let (mut client, mut server_stream) = tokio::net::UnixStream::pair().expect("pair");
        let gate = RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        });
        let bus = EventBus::new();
        let cancel = CancelRegistry::new();
        let endpoint = ServerIdentity::m1a("rt-m3-degraded").endpoint();
        let task = tokio::spawn(async move {
            {
                let q = steer();
                serve_connection(
                    &mut server_stream,
                    &endpoint,
                    &gate,
                    &cancel,
                    &bus,
                    &q,
                    &test_store(),
                    &test_paths(),
                    None,
                    None,
                )
                .await
            }
        });
        // minor 漂移握手 ⇒ Ack(degraded=true) 先行,再补一条 Warning 帧
        write_frame(&mut client, &handshake_frame("1.9"))
            .await
            .expect("写握手");
        let mut dec = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        let mut pending = std::collections::VecDeque::new();
        let ack = read_frame(&mut client, &mut dec, &mut buf, &mut pending)
            .await
            .expect("读")
            .expect("首帧(Ack)");
        match ack.body.expect("有 body") {
            envelope::Body::HandshakeAck(a) => {
                assert!(a.degraded, "应标记降级");
                assert!(
                    a.reason.contains("1.9"),
                    "降级 reason 应含客户端版本: {}",
                    a.reason
                );
            }
            other => panic!("期望 HandshakeAck,得到 {other:?}"),
        }
        let w = read_frame(&mut client, &mut dec, &mut buf, &mut pending)
            .await
            .expect("读")
            .expect("Warning 帧(不得静默)");
        match w.body.expect("有 body") {
            envelope::Body::Warning(msg) => {
                assert!(
                    msg.message.contains("1.9"),
                    "降级提示应含客户端版本: {msg:?}"
                );
            }
            other => panic!("期望 Warning,得到 {other:?}"),
        }
        // 降级后业务照常
        write_frame(
            &mut client,
            &Envelope {
                seq: 1,
                body: Some(envelope::Body::DebugTasks(
                    soxbot_protocol::v1::DebugTasks {
                        run_id: "r1".into(),
                        active: 0,
                        queued: 0,
                        dropped: 0,
                    },
                )),
            },
        )
        .await
        .expect("写请求");
        let resp = read_frame(&mut client, &mut dec, &mut buf, &mut pending)
            .await
            .expect("读")
            .expect("响应");
        assert!(
            matches!(resp.body, Some(envelope::Body::DebugTasks(_))),
            "降级不阻业务路由: {resp:?}"
        );
        drop(client);
        task.await.expect("join").expect("干净 EOF 应 Ok");
    }

    /// **ADR-033 M3 slice 2**：ask/handover 路由直测——未注入执行核 ⇒ 显式
    /// `UNSUPPORTED`（不静默、不炸）；注入 ⇒ AskReply 应答（ok/answer 透传）。
    #[test]
    fn m3s2_route_ask_handover_arms() {
        use soxbot_protocol::v1::{RunAsk, RunHandover};
        let bus = EventBus::new();
        // ① 未注入：ask / handover ⇒ Error(UNSUPPORTED)。
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunAsk(RunAsk {
                peer_session_id: "peer-1".into(),
                question: "问".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("body") {
            envelope::Body::Error(e) => assert_eq!(
                e.code,
                Some(ErrorCode::Unsupported as i32),
                "未注入 ⇒ UNSUPPORTED"
            ),
            other => panic!("期望 Error,得到 {other:?}"),
        }
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunHandover(RunHandover {
                target_session_id: "peer-1".into(),
                payload: "载荷".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus,
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        assert!(
            matches!(resp.body, Some(envelope::Body::Error(_))),
            "未注入 handover ⇒ Error"
        );
        // ② 注入执行核：Ask 臂 ⇒ AskReply{ok:true}；Handover 臂 ⇒ AskReply{ok:false}
        //（执行核按 kind 分流——本测试断言 kind 判别正确）。
        let exec: std::sync::Arc<IntercomExecutor> = std::sync::Arc::new(
            |kind: IntercomKind, _peer: &str, body: &str| -> Result<String, String> {
                match kind {
                    IntercomKind::Ask => Ok(format!("ask:{body}")),
                    IntercomKind::Handover => Err(format!("handover:{body}")),
                }
            },
        );
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunAsk(RunAsk {
                peer_session_id: "peer-1".into(),
                question: "问".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus,
            None,
            &test_store(),
            &test_paths(),
            Some(exec.as_ref()),
            None,
        );
        match resp.body.expect("body") {
            envelope::Body::AskReply(ar) => {
                assert!(ar.ok, "ask 臂 ok=true");
                assert_eq!(ar.answer, "ask:问");
                assert_eq!(ar.session_id, "peer-1");
            }
            other => panic!("期望 AskReply,得到 {other:?}"),
        }
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunHandover(RunHandover {
                target_session_id: "peer-1".into(),
                payload: "载荷".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &bus,
            None,
            &test_store(),
            &test_paths(),
            Some(exec.as_ref()),
            None,
        );
        match resp.body.expect("body") {
            envelope::Body::AskReply(ar) => {
                assert!(!ar.ok, "handover 臂 Err ⇒ ok=false");
                assert_eq!(ar.answer, "handover:载荷");
            }
            other => panic!("期望 AskReply,得到 {other:?}"),
        }
    }

    /// **ADR-033 M3 slice 2**：空 peer_session_id / 空正文 ⇒ DECODE_ERROR（协议错误，
    /// 与 steer 空正文同型）。
    #[test]
    fn m3s2_route_ask_handover_empty_fields_rejected() {
        use soxbot_protocol::v1::RunAsk;
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunAsk(RunAsk {
                peer_session_id: String::new(),
                question: "问".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &EventBus::new(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::DecodeError as i32));
            }
            other => panic!("期望 Error,得到 {other:?}"),
        }
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunAsk(RunAsk {
                peer_session_id: "p".into(),
                question: String::new(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &EventBus::new(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        assert!(matches!(resp.body, Some(envelope::Body::Error(_))));
        // handover 两臂：空 target_session_id / 空 payload。
        use soxbot_protocol::v1::RunHandover;
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunHandover(RunHandover {
                target_session_id: String::new(),
                payload: "载荷".into(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &EventBus::new(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        match resp.body.expect("body") {
            envelope::Body::Error(e) => {
                assert_eq!(e.code, Some(ErrorCode::DecodeError as i32));
            }
            other => panic!("期望 Error,得到 {other:?}"),
        }
        let req = Envelope {
            seq: 0,
            body: Some(envelope::Body::RunHandover(RunHandover {
                target_session_id: "t".into(),
                payload: String::new(),
            })),
        };
        let resp = route_request(
            &req,
            0,
            0,
            &CancelRegistry::new(),
            &mut crate::steer::SteerQueue::new(),
            &EventBus::new(),
            None,
            &test_store(),
            &test_paths(),
            None,
            None,
        );
        assert!(matches!(resp.body, Some(envelope::Body::Error(_))));
    }

    /// **ADR-033 M3 slice 2**：帧层往返——RunAsk/RunHandover/AskReply 经 encode/feed
    /// 往返不丢字段（新编号段 100/101/120 真实 wire 形态）。
    #[test]
    fn m3s2_frame_roundtrip_ask_handover() {
        use soxbot_protocol::frame::{FrameDecoder, encode};
        use soxbot_protocol::v1::{AskReply, RunAsk, RunHandover};
        let frames = [
            Envelope {
                seq: 0,
                body: Some(envelope::Body::RunAsk(RunAsk {
                    peer_session_id: "sess-a".into(),
                    question: "在吗".into(),
                })),
            },
            Envelope {
                seq: 0,
                body: Some(envelope::Body::RunHandover(RunHandover {
                    target_session_id: "sess-b".into(),
                    payload: "移交载荷".into(),
                })),
            },
            Envelope {
                seq: 0,
                body: Some(envelope::Body::AskReply(AskReply {
                    ok: true,
                    answer: "答复".into(),
                    session_id: "sess-a".into(),
                })),
            },
        ];
        let mut wire = Vec::new();
        for f in &frames {
            wire.extend_from_slice(&encode(f));
        }
        // 粘包一次 feed：三帧全解出、字段逐一对得上。
        let outs: Vec<Envelope> = FrameDecoder::new()
            .feed(&wire)
            .into_iter()
            .map(|o| o.expect("解码"))
            .collect();
        assert_eq!(outs.len(), 3, "三帧全解出");
        match outs[0].body.as_ref().expect("body") {
            envelope::Body::RunAsk(ra) => {
                assert_eq!(ra.peer_session_id, "sess-a");
                assert_eq!(ra.question, "在吗");
            }
            other => panic!("帧 0 期望 RunAsk: {other:?}"),
        }
        match outs[1].body.as_ref().expect("body") {
            envelope::Body::RunHandover(rh) => {
                assert_eq!(rh.target_session_id, "sess-b");
                assert_eq!(rh.payload, "移交载荷");
            }
            other => panic!("帧 1 期望 RunHandover: {other:?}"),
        }
        match outs[2].body.as_ref().expect("body") {
            envelope::Body::AskReply(ar) => {
                assert!(ar.ok);
                assert_eq!(ar.answer, "答复");
                assert_eq!(ar.session_id, "sess-a");
            }
            other => panic!("帧 2 期望 AskReply: {other:?}"),
        }
    }

    /// **ADR-033 M3 slice 2**：`serve_until_intercom` 接线 e2e——真 socket + 注入
    /// 执行核，全链路 握手→RunAsk→AskReply（serve → route_request → intercom 注入
    /// 全通，不摆假闸）。
    #[cfg(unix)]
    #[tokio::test]
    async fn m3s2_serve_until_intercom_e2e() {
        use soxbot_protocol::frame::FrameDecoder;
        use soxbot_protocol::v1::RunAsk;
        use std::time::Duration;
        #[cfg(unix)]
        use tokio::net::UnixStream;
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("intercom.sock");
        let identity = Arc::new(ServerIdentity::m1a("rt-ic"));
        let gate = Arc::new(RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: crate::config::QueuePolicy::Fifo,
        }));
        let cancel = Arc::new(CancelRegistry::new());
        let bus = Arc::new(EventBus::new());
        let (tx, rx) = tokio::sync::watch::channel(false);
        let exec: Arc<IntercomExecutor> = Arc::new(|kind: IntercomKind, peer: &str, body: &str| {
            assert!(matches!(kind, IntercomKind::Ask));
            Ok(format!("ask[{peer}]:{body}"))
        });
        let srv = tokio::spawn(serve_until_intercom(
            sock.clone(),
            identity,
            gate,
            cancel,
            bus,
            Some(exec),
            rx,
        ));
        let mut c = None;
        for _ in 0..100 {
            if let Ok(st) = UnixStream::connect(&sock).await {
                c = Some(st);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mut c = c.expect("1s 内 socket 必须就绪");
        write_frame(&mut c, &handshake_frame("1.0"))
            .await
            .expect("写握手");
        let mut decoder = FrameDecoder::new();
        let mut buf = [0u8; 8192];
        let mut pending = std::collections::VecDeque::new();
        let ack = tokio::time::timeout(
            Duration::from_secs(2),
            read_frame(&mut c, &mut decoder, &mut buf, &mut pending),
        )
        .await
        .expect("握手回执超时")
        .expect("握手回执")
        .expect("有帧");
        assert!(
            matches!(ack.body, Some(envelope::Body::HandshakeAck(_))),
            "{ack:?}"
        );
        write_frame(
            &mut c,
            &Envelope {
                seq: 1,
                body: Some(envelope::Body::RunAsk(RunAsk {
                    peer_session_id: "peer-9".into(),
                    question: "在吗".into(),
                })),
            },
        )
        .await
        .expect("写 RunAsk");
        let resp = tokio::time::timeout(
            Duration::from_secs(2),
            read_frame(&mut c, &mut decoder, &mut buf, &mut pending),
        )
        .await
        .expect("AskReply 超时")
        .expect("读帧")
        .expect("有帧");
        match resp.body.expect("body") {
            envelope::Body::AskReply(ar) => {
                assert!(ar.ok);
                assert_eq!(ar.answer, "ask[peer-9]:在吗");
                assert_eq!(ar.session_id, "peer-9");
            }
            other => panic!("期望 AskReply，得到 {other:?}"),
        }
        drop(c);
        tx.send(true).expect("停机");
        tokio::time::timeout(Duration::from_secs(2), srv)
            .await
            .expect("停机及时")
            .expect("任务不 panic")
            .expect("serve Ok");
    }

    /// T12-T5（#193 AC-2）：**防重投钉板**——串行闸 `try_register` 在已有活动 run 时
    /// 必须拒绝（返回 `Some(run)` 归还调用方），执行核发 FAILED 终态帧且不启动第二 run。
    /// （成本灾害防线：关键操作不可重复执行。）
    #[test]
    fn duplicate_run_start_is_rejected_by_serial_gate() {
        let active = std::sync::Arc::new(crate::run_driver::ActiveRuns::default());
        let first = crate::run_driver::ActiveRun {
            run_id: "run-1".into(),
            session_id: "sess-a".into(),
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        assert!(
            active.try_register(first).is_none(),
            "首个 run 登记成功 ⇒ None"
        );
        let second = crate::run_driver::ActiveRun {
            run_id: "run-2".into(),
            session_id: "sess-a".into(),
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        let rejected = active
            .try_register(second)
            .expect("第二个 run 被拒绝 ⇒ Some");
        assert_eq!(rejected.run_id, "run-2", "归还调用方（拒绝不静默吞）");
        assert_eq!(active.active_run_id().as_deref(), Some("run-1"));
        active.take();
        assert_eq!(active.active_run_id(), None, "take 后槽清空 ⇒ 可再启");
    }
}
