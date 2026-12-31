//! #193 T12-T2：daemon Run 执行核（RunStart 承接）。
//!
//! 断链闭合（roadmap R2-1）：daemon 从「只会报数」到「能跑一次 Run」。
//!
//! 架构事实（侦察留痕，勿凭记忆改判）：
//! - `route_request` 是同步纯函数 ⇒ RunStart 臂只做**装配**（校验 + 登记失败拒绝
//!   + spawn）；阻塞执行核经 `spawn_blocking` 承载（T10 组合层本来就是阻塞函数）；
//! - `run_once_in_session` 与 server.rs **同在 runtime crate**（`run.rs:2591`）——
//!   无跨 crate 桥接问题；
//! - 审批 ask 档 = core `PromptHook` **阻塞桥**（TUI 判例：hook 阻塞在 `recv()`
//!   直到 UI 应答）——daemon 侧同构：hook 阻塞等 `ApprovalAnswer` 上行；
//! - 事件回流 = `EventBus`（`publish` 自动 EventSeq 全局单调盖章）+ `RpcProjector`
//!   投影（#108-T4 单一真源）；`publish` 只收 `Envelope` ⇒ 经 `frame::encode` 往返；
//! - `route_request` 是同步 ⇒ `RunGate::acquire`（async）不能在路由内等——permit
//!   在 **serve 循环侧**（async）拿好再传入路由（`active`/`queued` 计数已反映排队）。
//!
//! AC 映射（Issue #193）：AC-2 执行 / AC-4 审批 fail-closed / AC-5 RunGate 语义 /
//! AC-7 诚实降级（无 driver ⇒ UNSUPPORTED 保持）。AC-3 的 wire 投递在 T3 接线。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use prost::Message as _;
use soxbot_protocol::v1::envelope::Body;
use soxbot_protocol::v1::{
    ApprovalDecision, ApprovalRequested, Envelope, RunStateChanged, RunStatus,
};

use crate::cancel::CancelRegistry;
use crate::dispatch::EventBus;
use crate::run::RpcProjector;
use crate::{queue::RunGate, ApprovalPolicy};

/// daemon 执行核依赖包（`serve_with` 装配一次，跨连接共享）。
///
/// `None`（缺省）= 本 serve 未装配执行环境 ⇒ `RunStart` 保持结构化 `UNSUPPORTED`
/// （诚实降级 AC-7——不静默、不半成品）。
#[derive(Clone)]
pub struct RunDriver {
    pub config: Arc<crate::config::Config>,
    pub paths: Arc<crate::paths::RuntimePaths>,
    pub workspace: Arc<PathBuf>,
    pub skills: Arc<soxbot_core::prompt::SkillRoots>,
    /// 审批策略（daemon 侧从 config `approval.mode` 来——与 CLI runner 同源）。
    pub policy: ApprovalPolicy,
    /// 审批应答超时（毫秒）。`None` = **不超时**（缺省；与 TUI 同语义）。
    ///
    /// **S5 行为变化（业主 E3=A 裁决）**：旧实现恒取 120s 缺省 ⇒ daemon 与 TUI 对同一个
    /// 键有两种含义（同一个事实两处各自算）。现在两处同源：缺省不超时，显式配置才超时
    /// ——`approval.answerTimeoutMs` 是**唯一**那个键。
    ///
    /// ★ 如实登记风险：daemon 无人值守 + 业主从不配置该键 ⇒ 审批会**永久等待**
    ///（`ApprovalPending` 表随之持有该 run）。这正是「不超时」的含义；要防它，
    /// 就必须显式配置该键（或让 RPC 客户端超时后上行 `Deny`）。
    pub approval_timeout_ms: Option<u64>,
    /// steer 排水口（daemon 级两臂队列——#171 T1 面经此进入 run 侧每轮排水）。
    pub steer_inbox: Option<std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    /// **#232 M1**：默认角色名（`config.role`，可被 `--role` 覆盖）。
    ///
    /// `None` = 无角色（与 #232 之前逐字节一致）。`Some(name)` ⇒ 执行前经
    /// [`crate::assembly::assemble_role`] 取出提示词 / 工具策略 / 名字三个通道——
    /// 与 TUI 走**同一个**装配函数（此前 daemon 三项恒 `None` 是能力不同源的根）。
    pub role: Option<String>,
    /// **#232 M1**：MCP 旗标（`--no-mcp` / `--mcp name=path`）。
    ///
    /// daemon 侧没有 CLI 旗标面 ⇒ 默认「读 `mcp.json` 基线」（与 TUI 无旗标时同源）。
    /// 规格装配走 [`crate::assembly::mcp_specs`]，池构造走
    /// [`crate::assembly::build_mcp_pool`]——同样是 TUI 调的那两个函数。
    pub mcp_no_mcp: bool,
    /// **#232 M1**：`--mcp name=path` 覆写清单（形态同 CLI 旗标）。
    pub mcp_servers: Vec<String>,
}

impl RunDriver {
    /// 从 config 装配（`approval.mode` → 四值策略；`approval.answerTimeoutMs` 可选
    /// 覆盖缺省 120s——**只增不改**，无该键 = 现状字节级不变）。
    #[must_use]
    pub fn from_config(
        config: Arc<crate::config::Config>,
        paths: Arc<crate::paths::RuntimePaths>,
        workspace: Arc<PathBuf>,
        skills: Arc<soxbot_core::prompt::SkillRoots>,
    ) -> Self {
        let policy = config.approval.mode.to_policy();
        // 单一键直透（`None` = 不超时）——不再在 daemon 侧另设 120s 缺省。
        let approval_timeout_ms = config.approval.answer_timeout_ms.map(u64::from);
        // **#232 M1**：角色名取 config 的 `role` 键（缺省 None ⇒ 与 #232 之前逐字节一致）。
        let config_role = config.role.clone();
        Self {
            config,
            paths,
            workspace,
            skills,
            policy,
            approval_timeout_ms,
            steer_inbox: None,
            // **#232 M1**：角色名从 config 取（`config.role`，缺省 = 无角色 ⇒ 行为不变）；
            // MCP 缺省「读 mcp.json 基线、无旗标覆盖」——与 TUI 无旗标时口径一致。
            role: config_role,
            mcp_no_mcp: false,
            mcp_servers: Vec::new(),
        }
    }
}

/// 活动任务注册表（steer 路由的 `active_run` 判定 + RunStart 串行闸 + 收尾释放）。
///
/// 单会话串行首版（roadmap 设计点②裁定：多 Run 并行后置）⇒ 内部单槽；
/// `RunGate` 保留装配（AC-5 语义不回归——并发=1 时排队行为可测）。
#[derive(Default)]
pub struct ActiveRuns {
    inner: std::sync::Mutex<Option<ActiveRun>>,
}

pub struct ActiveRun {
    pub run_id: String,
    pub session_id: String,
    /// 取消旗（执行核线程消费）。
    pub cancel: Arc<AtomicBool>,
}

impl ActiveRuns {
    /// 登记活动 run；已有活动 run ⇒ `Some(run)`（归还调用方 ⇒ 拒绝）。
    pub fn try_register(&self, run: ActiveRun) -> Option<ActiveRun> {
        let mut slot = self.inner.lock().expect("active runs lock");
        if slot.is_some() {
            return Some(run);
        }
        *slot = Some(run);
        None
    }

    pub fn take(&self) -> Option<ActiveRun> {
        self.inner.lock().expect("active runs lock").take()
    }

    /// steer 路由的 `active_run` 判定源（#171 T5 承接点）。
    pub fn active_run_id(&self) -> Option<String> {
        self.inner
            .lock()
            .expect("active runs lock")
            .as_ref()
            .map(|r| r.run_id.clone())
    }
}

/// 审批 pending 登记表（AC-4 闭环：`ApprovalAnswer` 上行 → 应答投递 → hook 解除阻塞）。
#[derive(Default)]
pub struct ApprovalPending {
    inner: std::sync::Mutex<
        std::collections::HashMap<
            String,
            std::sync::mpsc::Sender<soxbot_core::tools::approval::PromptAnswer>,
        >,
    >,
}

impl ApprovalPending {
    fn register(
        &self,
        approval_id: &str,
    ) -> std::sync::mpsc::Receiver<soxbot_core::tools::approval::PromptAnswer> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.inner
            .lock()
            .expect("approval pending lock")
            .insert(approval_id.to_string(), tx);
        rx
    }

    /// `ApprovalAnswer` 上行投递；未知 id ⇒ false（调用方回结构化 Unsupported）。
    pub fn answer(
        &self,
        approval_id: &str,
        decision: soxbot_core::tools::approval::PromptAnswer,
    ) -> bool {
        let tx = self
            .inner
            .lock()
            .expect("approval pending lock")
            .remove(approval_id);
        tx.map(|tx| tx.send(decision).is_ok()).unwrap_or(false)
    }

    /// 断线/停机清扫：全部 pending 置 Deny（fail-closed——hook 阻塞解除）。
    pub fn deny_all(&self) {
        let mut map = self.inner.lock().expect("approval pending lock");
        for (_, tx) in map.drain() {
            let _ = tx.send(soxbot_core::tools::approval::PromptAnswer::Deny);
        }
    }
}

/// run_id 生成（`run-<uuid>`——可读性 + 唯一性）。
#[must_use]
pub fn new_run_id() -> String {
    format!("run-{}", uuid::Uuid::new_v4())
}

/// 审批超时的 distinct reason（AC-4：不冒充「用户拒绝」——codemode T2 `PendingGate` 先例）。
pub const APPROVAL_TIMEOUT_REASON: &str = "approval timeout (fail-closed)";

/// daemon ask 档审批桥：hook 发问 → `ApprovalRequested` 下行（bus）→ 阻塞等
/// `ApprovalAnswer` 上行（带超时）；超时/断连 ⇒ Deny（fail-closed）。
///
/// 与 TUI mpsc 阻塞桥同构（TUI 判例）——差异仅在应答来源（RPC 上行 vs 键盘）。
fn rpc_approval_hook(
    run_id: Arc<String>,
    bus: Arc<EventBus>,
    pending: Arc<ApprovalPending>,
    timeout: Option<std::time::Duration>,
) -> soxbot_core::tools::approval::PromptHook {
    Arc::new(move |req: &soxbot_core::tools::approval::ApprovalRequest| {
        let approval_id = format!("appr-{}", uuid::Uuid::new_v4());
        let rx = pending.register(&approval_id);
        // #211 A1：daemon 帧语义零变化——`tool` 仍空、`summary` 仍为提示文本。
        let _ = bus.publish_body(Body::ApprovalRequested(ApprovalRequested {
            approval_id: approval_id.clone(),
            run_id: (*run_id).clone(),
            tool: String::new(),
            summary: req.text.clone(),
        }));
        // 等应答：`Some(t)` ⇒ 到点 fail-closed；`None` ⇒ 不超时（与 TUI 同源）。
        let ans = match timeout {
            Some(t) => rx.recv_timeout(t).ok(),
            None => rx.recv().ok(),
        };
        // **S5**：超时（或发送端已删 = 断线清扫）⇒ `Timeout` 而**不是** `Deny`
        // ——闸门据此给出 distinct reason，不冒充「业主拒绝」。
        ans.unwrap_or(soxbot_core::tools::approval::PromptAnswer::Timeout)
    })
}

/// RunEvent → wire 投影（`RpcProjector` 单一真源；id 补章——daemon 面可关联性）。
struct TaggedProjector {
    inner: RpcProjector,
    run_id: String,
    session_id: String,
}

impl TaggedProjector {
    /// 投影一事件为**带章 Envelope**；无对应 wire 体 ⇒ `None`（诚实不出帧）。
    fn project(&mut self, ev: &crate::run::RunEvent) -> Option<Envelope> {
        let bytes = self.inner.push(ev);
        if bytes.is_empty() {
            return None;
        }
        // 解回 envelope 补章后发布（解码成本可接受：事件频率低、帧小；
        // 保持单一投影真源，不复制 project()）。
        if bytes.len() < 4 {
            return None;
        }
        let (len_bytes, payload) = bytes.split_at(4);
        let len = u32::from_be_bytes([len_bytes[0], len_bytes[1], len_bytes[2], len_bytes[3]]);
        if payload.len() != usize::try_from(len).ok()? {
            return None; // 自产字节不对称 ⇒ 丢弃（防御，理论上不可达）
        }
        let mut env = Envelope::decode(payload).ok()?;
        match &mut env.body {
            Some(Body::SessionMessageDelta(m)) => {
                m.run_id = self.run_id.clone();
                m.session_id = self.session_id.clone();
            }
            Some(Body::ToolCallStarted(m)) => m.run_id = self.run_id.clone(),
            Some(Body::ToolCallFinished(m)) => {
                m.call_id = format!("{}#{}", self.run_id, m.call_id);
            }
            Some(Body::BudgetUpdated(m)) => m.run_id = self.run_id.clone(),
            Some(Body::RunStateChanged(m)) => m.run_id = self.run_id.clone(),
            Some(Body::NodeStarted(m)) => m.run_id = self.run_id.clone(),
            Some(Body::NodeFinished(m)) => m.run_id = self.run_id.clone(),
            _ => {}
        }
        Some(env)
    }
}

/// RunStart 真入口（serve 循环侧，async 上下文）：
/// 拿 `RunGate` permit（AC-5）→ spawn_blocking 跑阻塞执行核 → 终态回流。
///
/// **会话模型隔离**（daemon 面）：从会话 DB 行读出自选模型（`provider/model`
/// 全名；无 provider 快照 ⇒ 短名，选模链按 config 默认 provider 补全）。
/// 未自选 / 库不可开 ⇒ `None`（回落旧链——与 run.rs 兜底同语义，fail-open）。
fn session_model_for(driver: &RunDriver, session_id: &str) -> Option<String> {
    let sessions_dir = driver.paths.sessions_dir();
    let store = soxbot_core::session::SessionStore::open_skip_recover(&sessions_dir, None).ok()?;
    let view = store.get(session_id).ok()?;
    let name = view.meta.model_name?;
    Some(match view.meta.model_provider {
        Some(p) => format!("{p}/{name}"),
        None => name,
    })
}

/// **permit 归属裁定**：`route_request` 是同步纯函数 ⇒ `RunGate::acquire`（async）
/// 不能在路由内等。permit 由 **serve 循环侧**（async，本函数调用方）持有并在
/// spawn_blocking 任务体 drop 时归还——本函数签名中的 `gate` 仅作装配完整性
/// 校验面（活动/排队计数已反映在 `route_request` 入参），不在此处 acquire。
///
/// 失败面：活动槽被占 ⇒ 事件流发 Failed 终态（诚实拒绝——不静默排队）。
#[allow(clippy::too_many_arguments)]
pub fn start_run_task(
    driver: RunDriver,
    session_id: String,
    goal: String,
    _gate: Arc<RunGate>,
    cancel_reg: Arc<CancelRegistry>,
    bus: Arc<EventBus>,
    pending: Arc<ApprovalPending>,
    active: Arc<ActiveRuns>,
) {
    // 串行闸（单会话首版）：已有活动 run ⇒ 拒绝（诚实拒绝，不静默排队）。
    // 拒绝必须在发 RUNNING 之前——否则状态机先 Running 后 Failed 的伪序列会污染事件流。
    let cancel = Arc::new(AtomicBool::new(false));
    if active
        .try_register(ActiveRun {
            run_id: String::new(), // 占位，成功后回填
            session_id: session_id.clone(),
            cancel: cancel.clone(),
        })
        .is_some()
    {
        let _ = bus.publish_body(Body::RunStateChanged(RunStateChanged {
            run_id: String::new(),
            status: RunStatus::Failed.into(),
            detail: String::from("run start rejected: another run is active"),
        }));
        return;
    }
    let run_id = new_run_id();
    // 回填占位（单槽互斥保证：try_register 成功后槽内就是本 run）。
    if let Some(slot) = active.inner.lock().expect("active runs lock").as_mut() {
        slot.run_id = run_id.clone();
    }
    // 取消监听端（**只登记一次**——重复 register 会顶掉旧信号端）。
    let mut cancel_watch = cancel_reg.register(&run_id);
    // RUNNING 起始态（AC-3 状态变化语义；wire 投递 T3 接线）。
    let _ = bus.publish_body(Body::RunStateChanged(RunStateChanged {
        run_id: run_id.clone(),
        status: RunStatus::Running.into(),
        detail: String::new(),
    }));

    // 取消旗桥：CancelRegistry watch → AtomicBool（执行核消费面——#101 cancel 路由复用）。
    let cancel_bridge = cancel.clone();
    let cancel_reg_done = cancel_reg.clone();
    let run_id_done = run_id.clone();
    tokio::spawn(async move {
        loop {
            if *cancel_watch.borrow_and_update() {
                cancel_bridge.store(true, Ordering::Relaxed);
                break;
            }
            if cancel_watch.changed().await.is_err() {
                break; // registry drop（shutdown）⇒ 取消语义自然终结
            }
        }
        // 取消路径的 registry 注销（正常完成由执行核线程 complete）。
        cancel_reg_done.complete(&run_id_done);
    });

    // **S5（longrun-stability）**：等审批不算「无进展」——等待窗与 hook 是同一个 `Arc`。
    let await_window = Arc::new(crate::guardian_run::AwaitWindow::new());

    // 审批桥（ask 档才有——与 CLI runner 同口径）。
    //
    // **S5 两处修正**：
    // ① `answerTimeoutMs` 现在是**真正生效**的那个键：缺省（`None`）⇒ **不超时**
    //    （与 TUI 同语义），只有显式配置才走 `recv_timeout`。旧实现 daemon 恒取
    //    120s 缺省 ⇒ 同一个键在不同运行面上是两个含义（业主改 TUI 侧「不超时」时，
    //    daemon 侧仍 120s 就断），这正是 E3「单一键同源」要收的东西。
    // ② 超时不再冒充「业主拒绝」：hook 返回 `PromptAnswer::Timeout`，
    //    闸门按操作类型给出 **distinct reason**（`ApprApprovalTimeout*`）。
    //    旧实现返回 `Deny` ⇒ `APPROVAL_TIMEOUT_REASON` 常量零消费者，
    //    业主看到的是「用户拒绝了该命令」——那是谎报。
    let hook = if driver.policy == ApprovalPolicy::Ask {
        Some(crate::guardian_run::wrap_hook_awaits(
            rpc_approval_hook(
                Arc::new(run_id.clone()),
                bus.clone(),
                pending.clone(),
                driver
                    .approval_timeout_ms
                    .map(std::time::Duration::from_millis),
            ),
            &await_window,
        ))
    } else {
        None
    };

    // ── 共享装配（**#232 M1**）──
    //
    // 这一段此前**不存在**：daemon 直调 `run_once_in_session` 时四个装配参数恒 `None`
    // ⇒ 与 TUI 能力不同源（ADR-002 第 3 条在代码里落不了地）。
    // 现在走与 TUI **同一个**装配函数（`crate::assembly`）：
    //   `assemble_role`   → role_prompt / role_policy / role_name 三通道
    //   `mcp_specs`       → 规格（file 基线 + 旗标覆盖）
    //   `build_mcp_pool`  → 真起进程（有副作用，与规格分开是为了可断言）
    //
    // **装配失败 ⇒ 直接判该 Run 失败（fail-closed）**：不静默降级成「无角色/无 MCP」——
    // 那会让业主以为角色策略生效了，实际工具全开。错误走既有 `RunStateChanged(Failed)`
    // 回流（`detail` 带原因），不 panic。
    let lang = soxbot_core::i18n::resolve_lang(driver.config.lang.as_deref()).lang;
    let tool_sel = soxbot_core::tools::registry::CliToolSelection::default();
    let assembled = crate::assembly::assemble_role(
        driver.paths.root(),
        driver.role.as_deref(),
        &tool_sel,
        lang,
    );
    let mcp_assembled = crate::assembly::mcp_specs(
        driver.paths.root(),
        driver.mcp_no_mcp,
        &driver.mcp_servers,
        lang,
    );
    let (role, mcp_pool) = match (assembled, mcp_assembled) {
        (Ok(role), Ok(specs)) => {
            for w in &specs.warnings {
                eprintln!("{w}");
            }
            match crate::assembly::build_mcp_pool(&specs.specs, lang) {
                Ok(pool) => (role, pool),
                Err(e) => {
                    // MCP 握手失败 ⇒ fail-closed（不静默降级成「没有 MCP」）。
                    let _ = bus.publish_body(Body::RunStateChanged(RunStateChanged {
                        run_id: run_id.clone(),
                        status: RunStatus::Failed.into(),
                        detail: e,
                    }));
                    let _ = active.take();
                    pending.deny_all();
                    return;
                }
            }
        }
        (Err(e), _) | (_, Err(e)) => {
            let _ = bus.publish_body(Body::RunStateChanged(RunStateChanged {
                run_id: run_id.clone(),
                status: RunStatus::Failed.into(),
                detail: e,
            }));
            let _ = active.take();
            pending.deny_all();
            return;
        }
    };

    // ── 阻塞执行核线程 ──
    let run_id_ev = run_id.clone();
    let session_ev = session_id.clone();
    tokio::task::spawn_blocking(move || {
        // 事件汇：RunEvent → RpcProjector → bus（AC-3 回流；#108-T4 投影器单一真源）。
        let mut projector = TaggedProjector {
            inner: RpcProjector::new(),
            run_id: run_id_ev.clone(),
            session_id: session_ev.clone(),
        };
        let bus_ev = bus.clone();
        let mut on_event = move |ev: &crate::run::RunEvent| {
            if let Some(env) = projector.project(ev) {
                let _ = bus_ev.publish(env);
            }
        };
        // **S4（longrun-stability）**：daemon 面也走三面共用入口（此前直调
        // `run_once_in_session`：没有看门狗、没有账本续跑——与 TUI 不同源）。
        //
        // 取消位的分界要看清：`cancel`（外层）是**业主/RPC 取消**（daemon 的
        // `CancelRegistry` 桥驱动）；看门狗用的是每次尝试自己的 `attempt_cancel`
        // ——所以判死取消**不会**污染 `cancel`，下面的 `RunStatus::Cancelled`
        // 判定仍只认业主取消（判死 ⇒ `Failed`，诚实）。
        let mut guardian = soxbot_core::agent::GuardianLedger::new(Vec::new());
        let outcome = crate::guardian_run::run_with_guardian_awaiting(
            driver.config.run.resolved_idle_timeout_secs(),
            driver.config.run.resolved_max_wall_secs(),
            cancel.as_ref(),
            &mut guardian,
            |on_event, attempt_cancel| {
                crate::run::run_once_dispatch(
                    &driver.config,
                    &driver.paths,
                    &driver.workspace,
                    &goal,
                    driver.policy,
                    attempt_cancel,
                    Some(&session_ev),
                    on_event,
                    hook.clone(),
                    // **#232 M1**：走共享装配函数的结果（此前三个恒 None ⇒ 与 TUI 不同源）。
                    role.prompt.as_deref(),
                    role.policy.as_ref(),
                    &driver.skills,
                    mcp_pool.as_ref(),
                    &crate::run::RunOverrides {
                        // steer 排水口：daemon 级两臂队列（#171 T1）——run 侧每轮开始排水。
                        steer_inbox: driver.steer_inbox.clone(),
                        // **会话模型隔离**：daemon 的 model.switch 落会话 DB 行 ⇒ 每 Run
                        // 从这里读回自选（`run_once_in_session` 的兜底自读同库同值；
                        // 此处显式注入 = 选模链单一入口可观测）。
                        session_model: session_model_for(&driver, &session_ev),
                        ..crate::run::RunOverrides::default()
                    },
                    role.name.as_deref(), // **#232 M1**：can_delegate 门控与派生链（同共享装配）
                )
            },
            &mut on_event,
            &await_window,
        );
        // 终态回流（AC-2/AC-3）：成功 / 失败 / **取消**（RunStatus::Cancelled——
        // 不冒充 Failed）。
        let status = match &outcome {
            Ok(o) if o.ok => RunStatus::Succeeded,
            Ok(_) => RunStatus::Failed,
            Err(_) => RunStatus::Failed,
        };
        let detail = match &outcome {
            Ok(o) if o.ok => String::new(),
            Ok(o) => o.contract.clone(),
            Err(e) => e.clone(),
        };
        // 取消判定：cancel 旗为真 ⇒ Cancelled（outcome 语义已含取消——ok=false 但
        // 细分状态用 wire 枚举表达）。
        let status = if cancel.load(Ordering::SeqCst) {
            RunStatus::Cancelled
        } else {
            status
        };
        let _ = bus.publish_body(Body::RunStateChanged(RunStateChanged {
            run_id: run_id_ev,
            status: status.into(),
            detail,
        }));
        // 收尾：释放活动槽（steer 路由 active_run 判定回归 None）+ pending 清扫
        // （fail-closed：任何未决审批全部拒绝——hook 阻塞解除）。
        let _ = active.take();
        pending.deny_all();
    });
}

/// `ApprovalDecision`（wire）→ `PromptAnswer`（core）。
///
/// UNSPECIFIED = 0 危险默认（common.proto 注释口径：忘填 ≠ 批准）⇒ Deny。
#[must_use]
pub fn decision_from_wire(d: ApprovalDecision) -> soxbot_core::tools::approval::PromptAnswer {
    match d {
        ApprovalDecision::Allow => soxbot_core::tools::approval::PromptAnswer::AllowOnce,
        ApprovalDecision::AllowSession => soxbot_core::tools::approval::PromptAnswer::AlwaysAllow,
        // Unspecified / Deny ⇒ Deny（危险默认 fail-closed）。
        _ => soxbot_core::tools::approval::PromptAnswer::Deny,
    }
}

/// daemon 执行核句柄（serve 装配一次；`route_request` 同步路由内消费）。
///
/// 聚合执行核全部共享面：driver 依赖包 + gate + cancel + bus + pending + active。
/// `start` / `answer` 是同步入口（内部 `tokio::spawn`——路由在 tokio worker 线程
/// 上被调用，spawn 合法；非 tokio 上下文调用 = 编排错误，直接 panic 暴露）。
pub struct RunDriverHandle {
    driver: RunDriver,
    gate: Arc<RunGate>,
    cancel_reg: Arc<CancelRegistry>,
    bus: Arc<EventBus>,
    pending: Arc<ApprovalPending>,
    active: Arc<ActiveRuns>,
}

impl RunDriverHandle {
    /// 装配句柄（serve_with 侧调用一次；共享面跨连接）。
    #[must_use]
    pub fn new(
        driver: RunDriver,
        gate: Arc<RunGate>,
        cancel_reg: Arc<CancelRegistry>,
        bus: Arc<EventBus>,
    ) -> Self {
        Self {
            driver,
            gate,
            cancel_reg,
            bus,
            pending: Arc::new(ApprovalPending::default()),
            active: Arc::new(ActiveRuns::default()),
        }
    }

    /// steer 路由的 run 存活判定源（#171 T5 承接点——T1 恒 `None` 在此闭环）。
    #[must_use]
    pub fn active_run_id(&self) -> Option<String> {
        self.active.active_run_id()
    }

    /// **#232 M4 修**：daemon 的**工作区**（`RunDriver.workspace`）。
    ///
    /// 用途：`SessionCreate` 要记 `cwd`（`scope_key(workspace)`）——否则 daemon 建的会话
    /// `cwd` 恒 `NULL` ⇒ TUI 的 `-c/--continue` 按工作区 scope 过滤时**找不到它**
    /// （实测报「本工作区没有可续的活跃会话」，ADR-140 §2.2 登记的那条）。
    #[must_use]
    pub fn workspace(&self) -> &std::path::Path {
        &self.driver.workspace
    }

    /// 发起 Run（同步入口——内部 spawn；spawn_blocking 承载阻塞执行核）。
    pub fn start(&self, goal: String, session_id: String) {
        crate::run_driver::start_run_task(
            self.driver.clone(),
            session_id,
            goal,
            self.gate.clone(),
            self.cancel_reg.clone(),
            self.bus.clone(),
            self.pending.clone(),
            self.active.clone(),
        );
    }

    /// 审批应答投递；未知 id ⇒ `None`（调用方回 NOT_FOUND）。
    pub fn answer(
        &self,
        approval_id: &str,
        decision: soxbot_core::tools::approval::PromptAnswer,
    ) -> Option<()> {
        if self.pending.answer(approval_id, decision) {
            Some(())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// T4 钉板①：审批超时 ⇒ fail-closed 拒绝，且**不悬挂**（recv_timeout 到点返回）。
    ///
    /// **S5 语义升级**：返回 `Timeout` 而不再是 `Deny`。理由：两者对业主的含义不同
    /// （`Deny` = 人看过了不同意；`Timeout` = 没人回答）。旧断言锁的正是被修掉的行为
    /// ——超时被渲染成「用户拒绝了该命令」。闸门侧按 kind 给 distinct reason
    /// （`ApprApprovalTimeout*`），见 `s5_timeout_has_distinct_reason`。
    #[test]
    fn approval_hook_times_out_fail_closed() {
        let bus = Arc::new(EventBus::default());
        let pending = Arc::new(ApprovalPending::default());
        let run_id = Arc::new(new_run_id());
        let hook = rpc_approval_hook(run_id, bus, pending, Some(Duration::from_millis(50)));
        let t0 = std::time::Instant::now();
        let ans = hook(&soxbot_core::tools::approval::ApprovalRequest::bash(
            "cargo test --locked",
            None,
        ));
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "hook 应在超时窗内返回，不应悬挂"
        );
        assert_eq!(ans, soxbot_core::tools::approval::PromptAnswer::Timeout);
    }

    /// T4 钉板②：deny_all 断线清扫 ⇒ 全部 pending 解除阻塞并落 Deny（fail-closed）。
    #[test]
    fn deny_all_releases_all_pending_with_deny() {
        let pending = ApprovalPending::default();
        let rx1 = pending.register("appr-1");
        let rx2 = pending.register("appr-2");
        pending.deny_all();
        assert_eq!(
            rx1.recv_timeout(Duration::from_secs(1)).ok(),
            Some(soxbot_core::tools::approval::PromptAnswer::Deny)
        );
        assert_eq!(
            rx2.recv_timeout(Duration::from_secs(1)).ok(),
            Some(soxbot_core::tools::approval::PromptAnswer::Deny)
        );
        // 清扫后表空：再 answer 未知 id ⇒ false（无复活）。
        assert!(!pending.answer(
            "appr-1",
            soxbot_core::tools::approval::PromptAnswer::AllowOnce
        ));
    }

    /// T4 钉板③：重复 `ApprovalAnswer`（重放/竞态双击）⇒ 仅首个生效，后续回 false
    ///（幂等钉板——NOT_FOUND 语义由 server 层映射）。
    #[test]
    fn duplicate_answer_is_idempotent_single_winner() {
        let pending = ApprovalPending::default();
        let rx = pending.register("appr-3");
        assert!(pending.answer(
            "appr-3",
            soxbot_core::tools::approval::PromptAnswer::AllowOnce
        ));
        assert!(!pending.answer("appr-3", soxbot_core::tools::approval::PromptAnswer::Deny));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)).ok(),
            Some(soxbot_core::tools::approval::PromptAnswer::AllowOnce)
        );
    }

    /// T4 钉板④：hook 触发 ⇒ bus 收到 `ApprovalRequested` 下行帧（带 run_id 补章，
    /// 多客户端可观测——事件流面证据钉板）。
    #[test]
    fn approval_hook_publishes_requested_frame() {
        let bus = Arc::new(EventBus::default());
        let pending = Arc::new(ApprovalPending::default());
        let run_id = Arc::new(new_run_id());
        let hook = rpc_approval_hook(
            run_id.clone(),
            bus.clone(),
            pending,
            Some(Duration::from_millis(50)),
        );
        let _ = hook(&soxbot_core::tools::approval::ApprovalRequest::bash(
            "cargo test --locked",
            None,
        ));
        // 短超时（50ms）必然到点 ⇒ Timeout（S5）；期间 ApprovalRequested 已入 bus 历史。
        let hist = bus.replay_since(0).expect("首条存在 ⇒ Some");
        assert_eq!(hist.len(), 1, "恰好一条 ApprovalRequested 下行帧");
        let env = &hist[0];
        assert!(matches!(
            &env.body,
            Some(Body::ApprovalRequested(m)) if m.run_id == *run_id
        ));
    }
}

#[cfg(test)]
mod s4_tests {
    /// **S4 验收①（daemon 面）**：daemon 必须走三面共用的守护入口。
    ///
    /// 断言形态 = 源码结构断言（同 S2/S3 判例）：`include_str!` 取生产段，
    /// 截掉 `#[cfg(test)]` 之后断言。
    #[test]
    fn s4_daemon_uses_the_shared_guardian_entry() {
        let full = include_str!("run_driver.rs");
        let prod = match full.find("\n#[cfg(test)]") {
            Some(i) => &full[..i],
            None => full,
        };
        let flat: String = prod.chars().filter(|c| !c.is_whitespace()).collect();
        // **S5**：daemon 面已改用**带等待窗**的变体（等审批不算卡住）——
        // 断言必须认这一形态，否则「更正确的那条路」反而被判违规。
        assert!(
            flat.contains("guardian_run::run_with_guardian_awaiting(")
                || flat.contains("guardian_run::run_with_guardian("),
            "daemon 必须走三面共用的守护入口"
        );
        assert!(
            flat.contains("resolved_idle_timeout_secs()"),
            "看门狗阈值必须从配置折算（单一真源）"
        );
    }
}

#[cfg(test)]
mod m1_assembly_tests {
    /// 生产段（截掉 `#[cfg(test)]` 之后）——结构断言的取景口径（同 S2/S3/S4 判例）。
    fn prod(src: &str) -> String {
        let cut = src.find("\n#[cfg(test)]").unwrap_or(src.len());
        src[..cut].chars().filter(|c| !c.is_whitespace()).collect()
    }

    /// **TC-AC1-2（daemon 侧）**：`run_once_in_session` 的四个装配参数不再是 `None`。
    ///
    /// 这是 #232 M1 的核心判据：此前 `role_prompt` / `role_policy` / `mcp` / `role_name`
    /// 四个位置写的都是 `None` 加一句「daemon 首版无 role 面——诚实降级」，于是同一条 goal
    /// 在 daemon 与 TUI 拿到不同能力。现在它们必须来自 `assembly::assemble_role` 与
    /// `assembly::build_mcp_pool` 的产出。
    #[test]
    fn tc_ac1_2_daemon_assembly_params_are_no_longer_none() {
        let flat = prod(include_str!("run_driver.rs"));
        assert!(
            flat.contains("assembly::assemble_role("),
            "daemon 必须走共享装配函数 assemble_role"
        );
        assert!(
            flat.contains("assembly::mcp_specs(") && flat.contains("assembly::build_mcp_pool("),
            "daemon 的 MCP 装配必须走共享函数（mcp_specs + build_mcp_pool）"
        );
        // 四个实参必须是装配结果，而不是字面 None。
        for needle in [
            "role.prompt.as_deref()",
            "role.policy.as_ref()",
            "role.name.as_deref()",
            "mcp_pool.as_ref()",
        ] {
            assert!(
                flat.contains(needle),
                "run_once_in_session 的装配实参必须是 {needle}（不再恒 None）"
            );
        }
        // 反向对照：旧的「诚实降级」注释/字面 None 不得残留。
        assert!(
            !flat.contains("None,//角色提示"),
            "旧的 `None, // 角色提示` 守卫必须已移除"
        );
        assert!(
            !flat.contains("daemon首版无role面"),
            "旧的「daemon 首版无 role 面」降级注释必须已移除"
        );
    }

    /// **TC-AC1-2（TUI 侧）**：TUI 的两个装配点同样走共享函数。
    ///
    /// 判据取的是 `crates/cli/src/main.rs` 的生产段——若有人把共享调用改回
    /// `load_role(...)` 直调，本断言立刻红（否则「两处各写一份」的债会悄悄回来）。
    #[test]
    fn tc_ac1_2_tui_assembly_goes_through_the_same_function() {
        let flat = prod(include_str!("../../cli/src/main.rs"));
        assert!(
            flat.contains("soxbot_runtime::assembly::assemble_role("),
            "TUI 必须走共享装配函数 assemble_role"
        );
        assert!(
            flat.contains("soxbot_runtime::assembly::mcp_specs("),
            "TUI 的 MCP 规格装配必须走共享函数"
        );
        // `-p` 面与 TUI 每轮面：两处都要走（≥2 个调用点）。
        assert!(
            flat.matches("soxbot_runtime::assembly::assemble_role(")
                .count()
                >= 2,
            "TUI 的两个装配点（-p 面 + 每轮面）都必须走共享函数"
        );
    }

    /// `config.role` 键存在且进 `known_keys`（否则 daemon 永远读不到角色 ⇒ M1 白做）。
    #[test]
    fn tc_ac1_2_config_role_key_is_registered() {
        assert!(
            crate::config::Config::known_keys().contains_key("role"),
            "config.role 必须在 known_keys（否则 `config set role` 会被点路径校验拒）"
        );
    }

    /// **相等断言的可达性**：`RunDriver` 的 `role` 字段默认 None（零行为变化），
    /// 但可从 config 取到 —— 两处答案相等的**前提**是两边都能拿到同一个值。
    #[test]
    fn tc_ac1_2_config_role_defaults_to_none() {
        let cfg = crate::config::Config::from_json_validated(
            r#"{"schema_version":1,"defaultProvider":"p","defaultModel":"m",
                "defaultThinkingLevel":"off","sessionDir":"~/.soxbot/sessions",
                "approval":{"mode":"auto"},
                "concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},
                "logging":{"level":"info","dir":"~/.soxbot/logs"}}"#,
        )
        .expect("最小合法配置");
        assert_eq!(cfg.role, None, "缺省无角色（零行为变化）");
    }

    /// **TC-AC2-1（#232 AC-2 结构断言·终态形态）**：`run_once_in_session(` 的**生产
    /// 调用点必须恰好 1 处**（在 `run.rs::run_once_dispatch` 内）。
    ///
    /// AC-2 的判据原文：「调用点只有 1 处（在共享装配函数内）；TUI 与 daemon 都从它进」。
    /// **达成方式**：新增 [`crate::run::run_once_dispatch`] 作为唯一分派入口
    /// （`None ⇒ 新会话` 走 `run_once`，`Some(id) ⇒ 续跑` 走 `run_once_in_session`），
    /// 五处调用点（`run.rs` 2 + `run_driver.rs` 1 + `cli/main.rs` 2）全部改为调它。
    ///
    /// 本断言锁住终态：任何人新增第二个调用点立刻红；且唯一的那个必须在 `run.rs`。
    ///
    /// # 取景口径（容易踩的两个坑）
    ///
    /// * **必须按括号配对剥 `#[cfg(test)]` 模块**——`run.rs` 的第一个 `#[cfg(test)]`
    ///   在第 285 行（`policy_tests` 小模块），而真正的生产调用点在其后。
    ///   若照「截断到第一个 `#[cfg(test)]`」的 `prod` 口径，会把生产调用点**误判成测试段**。
    /// * **定义处也要排除**——`pub fn run_once_in_session(` 也匹配 `run_once_in_session(`，
    ///   所以统计时按「前面不是 `fn `」排除（否则 `run.rs` 会多算 1）。
    ///
    /// **非恒真**：反向对照断言「数出来的数 > 0」——若取景失效（把文件剥空），
    /// 计数会变 0 而「恰好 1」的断言照样红 ⇒ 两条一起才排除「取景失效 + 计数为 0」的假绿。
    #[test]
    fn tc_ac2_1_run_once_in_session_call_sites_ratchet() {
        /// 剥掉 `#[cfg(test)]` 模块（按括号配对）——生产段取景口径。
        fn strip_test_modules(src: &str) -> String {
            let mut out = String::new();
            let mut i = 0usize;
            let n = src.len();
            while i < n {
                let Some(j) = src[i..].find("#[cfg(test)]").map(|k| i + k) else {
                    out.push_str(&src[i..]);
                    break;
                };
                out.push_str(&src[i..j]);
                let Some(k) = src[j..].find('{').map(|x| j + x) else {
                    break;
                };
                let mut depth = 0i32;
                let mut m = k;
                while m < n {
                    match src.as_bytes()[m] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    m += 1;
                }
                i = m + 1;
            }
            out
        }

        /// 数生产段里的**调用**（排除 `fn run_once_in_session(` 定义处）。
        fn count_calls(prod: &str) -> usize {
            let needle = "run_once_in_session(";
            let mut n = 0usize;
            let mut from = 0usize;
            while let Some(k) = prod[from..].find(needle).map(|x| from + x) {
                let pre = &prod[..k];
                let is_def = pre.trim_end().ends_with("fn");
                if !is_def {
                    n += 1;
                }
                from = k + needle.len();
            }
            n
        }

        let mut total = 0usize;
        let mut per_file: Vec<(String, usize)> = Vec::new();
        for (name, src) in [
            ("run.rs", include_str!("run.rs")),
            ("run_driver.rs", include_str!("run_driver.rs")),
            ("cli/main.rs", include_str!("../../cli/src/main.rs")),
        ] {
            let prod = strip_test_modules(src);
            let n = count_calls(&prod);
            per_file.push((name.to_string(), n));
            total += n;
        }

        assert!(
            total > 0,
            "取景失效：生产段里数不到 run_once_in_session( 调用点（剥测试段把文件剥空了？）\
             per_file={per_file:?}"
        );
        assert_eq!(
            total, 1,
            "**AC-2 终态**：run_once_in_session( 的生产调用点必须**恰好 1 处**\
             （在 `run.rs::run_once_dispatch` 内）——所有调用方一律走 `run_once_dispatch`\
             per_file={per_file:?}"
        );
        // 逐文件钉住终态：唯一的调用点必须在 run.rs（其余两文件必须为 0）。
        let want = [("run.rs", 1usize), ("run_driver.rs", 0), ("cli/main.rs", 0)];
        for (name, w) in want {
            let got = per_file
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, c)| *c)
                .unwrap_or(usize::MAX);
            assert_eq!(
                got, w,
                "{name} 的 run_once_in_session( 生产调用点数应为 {w}（得到 {got}）\
                 per_file={per_file:?}"
            );
        }
    }
}
