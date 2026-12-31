//! #229 T9：Session 归属、策略继承与兼容迁移（ADR-111）。
//!
//! 对应 AC-8（provenance）与 AC-9（兼容回滚）。本模块是纯判定层：不做 I/O、
//! 不建库、不执行迁移。它回答四件事：
//!
//! 1. **归属**：一个 Session 属于哪个 Project / Thread，角色是 Primary 还是 Child，
//!    resume / fork 之后归属怎么算（ADR-103 §3 的 Primary/Child 规则）；
//! 2. **策略继承**：模型 / 角色 / 工具 / 审批四类策略的覆盖矩阵——
//!    **越具体越优先，且只能收紧不能放宽**（ADR-103 §5：Project 级策略只能收紧，
//!    不能绕过 sandbox / approval / sensitive / Lane C）；
//! 3. **旧数据迁移**：v1–v3 旧会话没有 Project 归属 ⇒ 迁移到「未归属」而不是
//!    猜一个 Project；迁移失败保留原数据并 fail-closed（AC-9）；
//! 4. **跨 Project 污染负例**：把 Session 绑到不属于它的 Project / 读别家归属 ⇒ 拒绝。
//!
//! 与 `session::migrate` 的分工：那边是**磁盘** schema 迁移（备份 / 回滚 / 版本链），
//! 本模块只判「这条旧记录该被归成什么」，不碰文件。

use serde::{Deserialize, Serialize};

// ── 归属：Project / Thread / 角色 ────────────────────────────────────────────

/// Session 的角色（ADR-103 §3 的 Primary/Child 规则）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionRole {
    /// 主会话：一个 Thread 至多一个 active Primary；只有它能改变 Thread 主状态。
    Primary,
    /// 子会话：只读（调查 / 测试 / 审查 / 实验），经 Relay 返回结果，
    /// 不能直接结束 Thread 或覆盖 Thread 主状态。
    Child,
}

impl SessionRole {
    /// 诊断用稳定名字。
    pub fn label(self) -> &'static str {
        match self {
            SessionRole::Primary => "primary",
            SessionRole::Child => "child",
        }
    }

    /// 能否改变 Thread 主状态（只有 Primary 能）。
    pub fn can_mutate_thread(self) -> bool {
        matches!(self, SessionRole::Primary)
    }
}

/// Session 的归属：属于哪个 Project、哪个 Thread、什么角色。
///
/// `project_id` 为 `None` = **未归属**——这是 v1–v3 旧会话迁移后的形态（AC-9：
/// 旧数据可读；迁移**不猜** Project）。未归属的 Session 只出现在「全部会话」视图，
/// 不参与任何 Project 作用域过滤（与 `SessionMeta.cwd = None` 的旧例同口径）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionBinding {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    pub role: SessionRole,
}

impl SessionBinding {
    /// 未归属（旧会话迁移后的形态）。
    pub fn unassigned(session_id: &str, role: SessionRole) -> Result<Self, BindingError> {
        if session_id.trim().is_empty() {
            return Err(BindingError::EmptyField("session_id"));
        }
        Ok(SessionBinding {
            session_id: session_id.to_string(),
            project_id: None,
            thread_id: None,
            role,
        })
    }

    /// 绑定到一个 Project（可选同时绑 Thread）。
    pub fn bound(
        session_id: &str,
        project_id: &str,
        thread_id: Option<&str>,
        role: SessionRole,
    ) -> Result<Self, BindingError> {
        if session_id.trim().is_empty() {
            return Err(BindingError::EmptyField("session_id"));
        }
        if project_id.trim().is_empty() {
            return Err(BindingError::EmptyField("project_id"));
        }
        if let Some(t) = thread_id {
            if t.trim().is_empty() {
                return Err(BindingError::EmptyField("thread_id"));
            }
        }
        Ok(SessionBinding {
            session_id: session_id.to_string(),
            project_id: Some(project_id.to_string()),
            thread_id: thread_id.map(str::to_string),
            role,
        })
    }

    /// 是否已归属 Project。
    pub fn is_assigned(&self) -> bool {
        self.project_id.is_some()
    }
}

/// 归属操作被拒的理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingError {
    EmptyField(&'static str),
    /// 未归属的 Session 不能直接读别家 Project 的归属（AC-9 负例）。
    UnassignedSession(String),
    /// Session 已属于**别的** Project ⇒ 跨 Project 拒绝并指名归属（不静默改绑）。
    CrossProject { owner: String },
    /// 该 Thread 已经有一个 active Primary Session（ADR-103 §3：至多一个）。
    PrimaryAlreadyActive { thread_id: String, holder: String },
    /// Child Session 不能执行只有 Primary 能做的动作（改 Thread 主状态）。
    ChildCannotMutate(String),
    /// 这个 session_id 已经被绑定过（同 Project 重复绑定）。
    AlreadyBound(String),
    /// 角色与动作不匹配（例：Child 不能 fork 出 Primary）。
    RoleNotAllowed(String),
    /// resume 指向的 Session 不属于该 Thread。
    NotInThread { session_id: String, thread_id: String },
}

impl std::fmt::Display for BindingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BindingError::EmptyField(field) => {
                write!(f, "binding: required field empty: {field}")
            }
            BindingError::UnassignedSession(id) => {
                write!(f, "binding: session {id} is not assigned to any project")
            }
            BindingError::CrossProject { owner } => {
                write!(f, "binding: session belongs to another project ({owner})")
            }
            BindingError::PrimaryAlreadyActive { thread_id, holder } => write!(
                f,
                "binding: thread {thread_id} already has an active primary session ({holder})"
            ),
            BindingError::ChildCannotMutate(what) => {
                write!(f, "binding: child session cannot mutate thread state ({what})")
            }
            BindingError::AlreadyBound(id) => {
                write!(f, "binding: session {id} is already bound")
            }
            BindingError::RoleNotAllowed(what) => {
                write!(f, "binding: role is not allowed to {what}")
            }
            BindingError::NotInThread {
                session_id,
                thread_id,
            } => write!(
                f,
                "binding: session {session_id} is not in thread {thread_id}"
            ),
        }
    }
}

impl std::error::Error for BindingError {}

// ── 策略覆盖矩阵 ────────────────────────────────────────────────────────────

/// 策略的四层（越靠前越宽，越靠后越具体）。
///
/// 取值顺序即**收紧方向**：后一层只能比前一层更严，不能更宽（ADR-103 §5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyLayer {
    /// 全局默认（config）。
    Global,
    /// Project 级策略（一个 Project 一份）。
    Project,
    /// Thread 级策略。
    Thread,
    /// Session 级（最具体：`/model` 选模、会话级授权）。
    Session,
}

impl PolicyLayer {
    /// 四层全表（按宽度从宽到窄）。
    pub const ALL: [PolicyLayer; 4] = [
        PolicyLayer::Global,
        PolicyLayer::Project,
        PolicyLayer::Thread,
        PolicyLayer::Session,
    ];

    /// 诊断用稳定名字。
    pub fn label(self) -> &'static str {
        match self {
            PolicyLayer::Global => "global",
            PolicyLayer::Project => "project",
            PolicyLayer::Thread => "thread",
            PolicyLayer::Session => "session",
        }
    }
}

/// 模型策略：`provider` + `model`（会话模型隔离，对应 `SessionMeta.model_provider/model_name`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPolicy {
    pub provider: String,
    pub model: String,
}

impl ModelPolicy {
    pub fn new(provider: &str, model: &str) -> Result<Self, BindingError> {
        if provider.trim().is_empty() {
            return Err(BindingError::EmptyField("model.provider"));
        }
        if model.trim().is_empty() {
            return Err(BindingError::EmptyField("model.model"));
        }
        Ok(ModelPolicy {
            provider: provider.to_string(),
            model: model.to_string(),
        })
    }
}

/// 审批档位（与 `tools::approval::ApprovalMode` 同口径的**策略面**镜像）。
///
/// 六档（全序见 [`ApprovalPolicy::strictness`]）：
/// `DenyBash > DenyReadonly > Strict > Auto > AutoApprove > Interactive`。
/// 覆盖时取**更严**的一档（不得放宽）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalPolicy {
    /// 最严：bash 一律拒绝（非交互默认，fail-closed）。
    DenyBash,
    /// 只读放行、写类拒绝。
    DenyReadonly,
    /// bash / net / fs 读写全需同意。
    Strict,
    /// fs 读放行；fs 写需同意；bash/net 沿用 AutoApprove。
    Auto,
    /// bash 自动允许（`-a`）。
    AutoApprove,
    /// 交互 TUI：内联三选一。
    Interactive,
}

impl ApprovalPolicy {
    /// 严格程度（数字大 = 更严）。
    pub fn strictness(self) -> u8 {
        match self {
            ApprovalPolicy::Interactive => 0,
            ApprovalPolicy::AutoApprove => 1,
            ApprovalPolicy::Auto => 2,
            ApprovalPolicy::Strict => 3,
            ApprovalPolicy::DenyReadonly => 4,
            ApprovalPolicy::DenyBash => 5,
        }
    }

    /// 诊断用稳定名字。
    pub fn label(self) -> &'static str {
        match self {
            ApprovalPolicy::DenyBash => "deny_bash",
            ApprovalPolicy::DenyReadonly => "deny_readonly",
            ApprovalPolicy::Strict => "strict",
            ApprovalPolicy::Auto => "auto",
            ApprovalPolicy::AutoApprove => "auto_approve",
            ApprovalPolicy::Interactive => "interactive",
        }
    }

    /// 取更严的一档（相等时返回自身）。
    pub fn stricter(self, other: ApprovalPolicy) -> ApprovalPolicy {
        if other.strictness() > self.strictness() {
            other
        } else {
            self
        }
    }
}

/// 工具策略：允许 / 拒绝的显式工具名单（**只能收紧**：拒绝项并集，允许项交集）。
///
/// `allow: None` = **该层不设允许名单**（无额外限制）；
/// `allow: Some(vec![])` = **该层要求「什么都不允许」**（交集为空时的正确形态）。
/// 这个区分是必需的：若用空 `Vec` 同时表示两件事，两层 allow 交集为空时
/// 会从「只有 A」锕变成「全部允许」——那是**提权**而不是收紧。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPolicy {
    /// 显式允许（`None` = 不额外限制；`Some([])` = 什么都不允许）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<String>>,
    /// 显式拒绝（只增不减：任何一层的拒绝都生效）。
    #[serde(default)]
    pub deny: Vec<String>,
}

impl ToolPolicy {
    /// 构造：`allow` 为空 ⇒ 不设允许名单（无额外限制）；非空 ⇒ 设为允许集。
    pub fn new(allow: Vec<String>, deny: Vec<String>) -> Self {
        ToolPolicy {
            allow: if allow.is_empty() { None } else { Some(allow) },
            deny,
        }
    }

    /// 显式「什么都不允许」：交集为空时产出这个形态（**不是**无限制）。
    pub fn allow_nothing(deny: Vec<String>) -> Self {
        ToolPolicy {
            allow: Some(Vec::new()),
            deny,
        }
    }

    /// 合并两层：**拒绝取并集**（任一层拒绝 ⇒ 拒），**允许取交集**（两层都允许 ⇒ 允许）。
    ///
    /// `None` = 该层不设限制，因此与另一层合并时取另一层；
    /// `Some([])` = 该层要求全禁，交集必然为空 ⇒ 结果仍是 `Some([])`（不得退回 `None`）。
    pub fn tighten(&self, more_specific: &ToolPolicy) -> ToolPolicy {
        let allow = match (&self.allow, &more_specific.allow) {
            (None, None) => None,
            (None, Some(other)) => Some(other.clone()),
            (Some(mine), None) => Some(mine.clone()),
            (Some(mine), Some(other)) => Some(
                mine.iter()
                    .filter(|t| other.contains(t))
                    .cloned()
                    .collect(),
            ),
        };
        let mut deny = self.deny.clone();
        for t in &more_specific.deny {
            if !deny.contains(t) {
                deny.push(t.clone());
            }
        }
        ToolPolicy { allow, deny }
    }

    /// 某个工具在当前策略下是否允许：deny 优先；`allow: None` = 不额外限制。
    pub fn is_allowed(&self, tool: &str) -> bool {
        if self.deny.iter().any(|t| t == tool) {
            return false;
        }
        match &self.allow {
            None => true,
            Some(allow) => allow.iter().any(|t| t == tool),
        }
    }
}

/// 角色策略：一个 Session 的职责标签（不是模型角色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    /// Coordinator：Project 级协调职责（V1 不常驻）。
    Coordinator,
    /// Worker：执行 Thread 的 Primary Session。
    Worker,
    /// Child：只读子会话。
    Child,
}

impl AgentRole {
    /// 诊断用稳定名字。
    pub fn label(self) -> &'static str {
        match self {
            AgentRole::Coordinator => "coordinator",
            AgentRole::Worker => "worker",
            AgentRole::Child => "child",
        }
    }
}

/// 某一层的策略覆盖（四类策略；`None` = 该层不设，继承上一层）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<AgentRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<ApprovalPolicy>,
}

/// 四层策略栈（Global → Project → Thread → Session）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyStack {
    #[serde(default)]
    pub global: PolicyOverride,
    #[serde(default)]
    pub project: PolicyOverride,
    #[serde(default)]
    pub thread: PolicyOverride,
    #[serde(default)]
    pub session: PolicyOverride,
}

/// 解析后的**生效策略**（每项都带「来自哪一层」的 provenance，AC-8）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectivePolicy {
    pub model: Option<(ModelPolicy, PolicyLayer)>,
    pub role: Option<(AgentRole, PolicyLayer)>,
    pub tools: ToolPolicy,
    /// 工具策略的**来源层列表**（哪些层参与了收紧，从宽到窄）。
    pub tools_from: Vec<PolicyLayer>,
    pub approval: Option<(ApprovalPolicy, PolicyLayer)>,
}

impl EffectivePolicy {
    /// 诊断视图（AC-8：策略来源可诊断）。
    pub fn view(&self) -> String {
        let mut out = String::from("policy provenance:\n");
        match &self.model {
            Some((m, layer)) => out.push_str(&format!(
                "- model: {}:{} (from {})\n",
                m.provider,
                m.model,
                layer.label()
            )),
            None => out.push_str("- model: unset\n"),
        }
        match &self.role {
            Some((r, layer)) => {
                out.push_str(&format!("- role: {} (from {})\n", r.label(), layer.label()))
            }
            None => out.push_str("- role: unset\n"),
        }
        if self.tools_from.is_empty() {
            out.push_str("- tools: unrestricted\n");
        } else {
            let layers: Vec<&str> = self.tools_from.iter().map(|l| l.label()).collect();
            let allow = match &self.tools.allow {
                None => "unset".to_string(),
                Some(list) => format!("{list:?}"),
            };
            out.push_str(&format!(
                "- tools: allow={} deny={:?} (tightened by {})\n",
                allow,
                self.tools.deny,
                layers.join(" > ")
            ));
        }
        match &self.approval {
            Some((a, layer)) => out.push_str(&format!(
                "- approval: {} (from {}, strictness {})\n",
                a.label(),
                layer.label(),
                a.strictness()
            )),
            None => out.push_str("- approval: unset\n"),
        }
        out
    }
}

/// 解析四层策略：**越具体越优先；只有更严的覆盖才生效**。
///
/// 规则（ADR-103 §5「Project 级策略只能收紧，不能绕过」）：
/// - `model` / `role`：**最具体的一层说了算**（换模型不是放宽权限，是选执行体）；
/// - `tools`：**逐层收紧**（拒绝并集 / 允许交集），来源层按宽→窄记进 `tools_from`；
/// - `approval`：**取最严的一档**（不是「最具体说了算」——具体层不能放宽全局的严）。
pub fn resolve_policy(stack: &PolicyStack) -> EffectivePolicy {
    let layers = [
        (PolicyLayer::Global, &stack.global),
        (PolicyLayer::Project, &stack.project),
        (PolicyLayer::Thread, &stack.thread),
        (PolicyLayer::Session, &stack.session),
    ];

    // model / role：最具体的一层优先（后来的覆盖前面的）。
    let mut model: Option<(ModelPolicy, PolicyLayer)> = None;
    let mut role: Option<(AgentRole, PolicyLayer)> = None;
    // tools：逐层收紧。
    let mut tools = ToolPolicy::default();
    let mut tools_from = Vec::new();
    // approval：取最严。
    let mut approval: Option<(ApprovalPolicy, PolicyLayer)> = None;

    for (layer, o) in layers {
        if let Some(m) = &o.model {
            model = Some((m.clone(), layer));
        }
        if let Some(r) = o.role {
            role = Some((r, layer));
        }
        if let Some(t) = &o.tools {
            tools = tools.tighten(t);
            tools_from.push(layer);
        }
        if let Some(a) = o.approval {
            approval = match approval {
                Some((current, cur_layer)) if current.strictness() > a.strictness() => {
                    // 已有**更严**的 ⇒ 保持原档与来源（收紧不得被放宽）。
                    Some((current, cur_layer))
                }
                // 相等或更严 ⇒ 取更具体的一层作来源（与 model/role 的「最具体优先」一致）：
                // 等严时两层都设了同一档，说「来自最早那层」是任意的（取决于遍历顺序）。
                _ => Some((a, layer)),
            };
        }
    }

    EffectivePolicy {
        model,
        role,
        tools,
        tools_from,
        approval,
    }
}

// ── resume / fork 的归属判定 ────────────────────────────────────────────────

/// 归属表：`session_id → SessionBinding`（内存索引；落盘在 `project::store` 的
/// `session_bindings` 表，见 #230）。
#[derive(Debug, Default, Clone)]
pub struct BindingRegistry {
    bindings: Vec<SessionBinding>,
}

impl BindingRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// 绑定一个 Session（同一 session_id 重复绑定 ⇒ 拒绝；跨 Project 改绑 ⇒ 拒绝）。
    pub fn bind(&mut self, binding: SessionBinding) -> Result<(), BindingError> {
        if let Some(existing) = self.bindings.iter().find(|b| b.session_id == binding.session_id) {
            match (&existing.project_id, &binding.project_id) {
                // 已有归属，且与本次不同 ⇒ 跨 Project 改绑被拒（指名归属）。
                (Some(owner), other) if Some(owner) != other.as_ref() => {
                    return Err(BindingError::CrossProject {
                        owner: owner.clone(),
                    });
                }
                // 既有条目**未归属**（旧会话迁移后的形态）⇒ 这是「显式绑定进 Project」
                // 的唯一入口，不是跨 Project：允许改绑到有归属的形态。
                (None, Some(_)) => {}
                // 两边都未归属，或同 Project 重复绑定 ⇒ 已绑定。
                _ => return Err(BindingError::AlreadyBound(binding.session_id.clone())),
            }
            if existing.project_id.is_none() && binding.project_id.is_some() {
                // 未归属 → 有归属：只改归属，不新增条目（旧会话的迁移形态）。
                let slot = self
                    .bindings
                    .iter_mut()
                    .find(|b| b.session_id == binding.session_id)
                    .expect("existing entry");
                slot.project_id = binding.project_id.clone();
                slot.thread_id = binding.thread_id.clone();
                slot.role = binding.role;
                return Ok(());
            }
        }
        // 同一 Thread 至多一个 active Primary（ADR-103 §3）。
        if binding.role == SessionRole::Primary {
            if let Some(t) = &binding.thread_id {
                if let Some(holder) = self.active_primary(t) {
                    return Err(BindingError::PrimaryAlreadyActive {
                        thread_id: t.clone(),
                        holder: holder.to_string(),
                    });
                }
            }
        }
        self.bindings.push(binding);
        Ok(())
    }

    /// 某 Thread 当前的 active Primary（若有）。
    pub fn active_primary(&self, thread_id: &str) -> Option<&str> {
        self.bindings
            .iter()
            .find(|b| {
                b.role == SessionRole::Primary && b.thread_id.as_deref() == Some(thread_id)
            })
            .map(|b| b.session_id.as_str())
    }

    /// 取一个 Session 的归属。
    pub fn get(&self, session_id: &str) -> Option<&SessionBinding> {
        self.bindings.iter().find(|b| b.session_id == session_id)
    }

    /// 读归属：跨 Project 读取被拒（AC-9 负例），未归属 ⇒ 明确拒绝。
    pub fn read_for_project(
        &self,
        session_id: &str,
        project_id: &str,
    ) -> Result<&SessionBinding, BindingError> {
        let binding = self
            .get(session_id)
            .ok_or_else(|| BindingError::UnassignedSession(session_id.to_string()))?;
        match &binding.project_id {
            None => Err(BindingError::UnassignedSession(session_id.to_string())),
            Some(owner) if owner != project_id => Err(BindingError::CrossProject {
                owner: owner.clone(),
            }),
            Some(_) => Ok(binding),
        }
    }

    /// 某 Project 的全部 Session（按 session_id 排序，确定性）。
    pub fn sessions_of(&self, project_id: &str) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .bindings
            .iter()
            .filter(|b| b.project_id.as_deref() == Some(project_id))
            .map(|b| b.session_id.as_str())
            .collect();
        out.sort_unstable();
        out
    }

    /// 未归属的 Session（旧数据迁移后的形态；不参与任何 Project 过滤）。
    pub fn unassigned(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .bindings
            .iter()
            .filter(|b| b.project_id.is_none())
            .map(|b| b.session_id.as_str())
            .collect();
        out.sort_unstable();
        out
    }

    /// resume：在同一 Thread 内恢复一个 Session（归属不变，角色必须是 Primary）。
    ///
    /// 拒绝：Session 不存在 / 不属于该 Thread / 角色不是 Primary。
    pub fn resume(&self, session_id: &str, thread_id: &str) -> Result<&SessionBinding, BindingError> {
        let binding = self
            .get(session_id)
            .ok_or_else(|| BindingError::UnassignedSession(session_id.to_string()))?;
        if binding.thread_id.as_deref() != Some(thread_id) {
            return Err(BindingError::NotInThread {
                session_id: session_id.to_string(),
                thread_id: thread_id.to_string(),
            });
        }
        if binding.role != SessionRole::Primary {
            return Err(BindingError::RoleNotAllowed("resume a child session".into()));
        }
        Ok(binding)
    }

    /// fork：从既有 Session 派生一个新 Session，**归属继承**（同 Project 同 Thread），
    /// 角色按调用方指定；新 id 必须未被占用。
    ///
    /// 拒绝：源 Session 未归属（不能从旧的无主会话 fork 出 Project 归属）/ 新 id 已存在 /
    /// Child 不能 fork 出 Primary（只有 Primary 能开启新的 Primary 世代）。
    pub fn fork(
        &mut self,
        source_session_id: &str,
        new_session_id: &str,
        role: SessionRole,
    ) -> Result<SessionBinding, BindingError> {
        if new_session_id.trim().is_empty() {
            return Err(BindingError::EmptyField("new_session_id"));
        }
        let source = self
            .get(source_session_id)
            .cloned()
            .ok_or_else(|| BindingError::UnassignedSession(source_session_id.to_string()))?;
        if source.project_id.is_none() {
            return Err(BindingError::UnassignedSession(source_session_id.to_string()));
        }
        if self.get(new_session_id).is_some() {
            return Err(BindingError::AlreadyBound(new_session_id.to_string()));
        }
        if source.role == SessionRole::Child && role == SessionRole::Primary {
            return Err(BindingError::RoleNotAllowed(
                "fork a primary session from a child".into(),
            ));
        }
        let forked = SessionBinding {
            session_id: new_session_id.to_string(),
            project_id: source.project_id.clone(),
            thread_id: source.thread_id.clone(),
            role,
        };
        self.bind(forked.clone())?;
        Ok(forked)
    }

    /// 只有 Primary 能改变 Thread 主状态（ADR-103 §3）。
    pub fn assert_can_mutate_thread(
        &self,
        session_id: &str,
        what: &str,
    ) -> Result<(), BindingError> {
        let binding = self
            .get(session_id)
            .ok_or_else(|| BindingError::UnassignedSession(session_id.to_string()))?;
        if !binding.role.can_mutate_thread() {
            return Err(BindingError::ChildCannotMutate(what.to_string()));
        }
        Ok(())
    }
}

// ── 兼容迁移（AC-9）────────────────────────────────────────────────────────

/// 旧会话记录（v1–v3 的 `SessionMeta` 投影；本层只读这几个字段）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacySession {
    pub session_id: String,
    /// `SessionMeta.cwd`（v1 为 `None`）。
    pub cwd: Option<String>,
    /// `SessionMeta.model_provider`（v3 起）。
    pub model_provider: Option<String>,
    /// `SessionMeta.model_name`（v3 起）。
    pub model_name: Option<String>,
}

/// 一条旧会话的迁移判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigratedSession {
    pub binding: SessionBinding,
    /// 旧会话的模型选择（若有）⇒ 迁进 Session 层策略（**不丢**）。
    pub session_policy: PolicyOverride,
    /// 迁移备注（可审计：为什么这样归）。
    pub note: &'static str,
}

/// 迁移一批旧会话：**一律归为未归属**（`project_id = None`），模型选择保留。
///
/// AC-9 口径：旧数据可读、迁移不猜 Project——没有 Project 归属的旧会话只能进「未归属」，
/// 由用户显式绑定；`cwd` 存在也**不**据此推断 Project（「文件在 Workspace 里不自动
/// 成为 Project 知识」的同一条边界，ADR-103 §1 ③）。
pub fn migrate_legacy_session(legacy: &LegacySession) -> Result<MigratedSession, BindingError> {
    if legacy.session_id.trim().is_empty() {
        return Err(BindingError::EmptyField("session_id"));
    }
    let binding = SessionBinding::unassigned(&legacy.session_id, SessionRole::Primary)?;
    let session_policy = match (&legacy.model_provider, &legacy.model_name) {
        (Some(provider), Some(model)) => PolicyOverride {
            model: Some(ModelPolicy::new(provider, model)?),
            ..PolicyOverride::default()
        },
        _ => PolicyOverride::default(),
    };
    let note = if session_policy.model.is_some() {
        "unassigned: legacy session kept its model choice, project must be bound explicitly"
    } else {
        "unassigned: legacy session has no project binding, must be bound explicitly"
    };
    Ok(MigratedSession {
        binding,
        session_policy,
        note,
    })
}

/// 迁移批次的结果（成功项 + 失败项；**失败不吞掉**，调用方决定 fail-closed 还是跳过）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationBatch {
    pub migrated: Vec<MigratedSession>,
    pub failed: Vec<(String, BindingError)>,
}

impl MigrationBatch {
    /// 是否全批成功（有失败项 ⇒ `false`，调用方应 fail-closed 保留原数据）。
    pub fn all_ok(&self) -> bool {
        self.failed.is_empty()
    }

    /// 有失败项时调用方必须保留原数据（AC-9：迁移失败保留原数据并 fail-closed）。
    pub fn requires_rollback(&self) -> bool {
        !self.failed.is_empty()
    }
}

/// 批量迁移：逐条判定，失败项收集（不静默丢弃、不半途而废地污染结果）。
pub fn migrate_legacy_batch(batch: &[LegacySession]) -> MigrationBatch {
    let mut out = MigrationBatch::default();
    for legacy in batch {
        match migrate_legacy_session(legacy) {
            Ok(m) => out.migrated.push(m),
            Err(e) => out.failed.push((legacy.session_id.clone(), e)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(session: &str, project: &str, thread: Option<&str>, role: SessionRole) -> SessionBinding {
        SessionBinding::bound(session, project, thread, role).expect("binding")
    }

    /// 四层策略：宽度次序固定、标签互不相同。
    #[test]
    fn policy_layers_are_ordered_and_labelled() {
        assert_eq!(PolicyLayer::ALL.len(), 4);
        let mut labels: Vec<&str> = PolicyLayer::ALL.iter().map(|l| l.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 4);
        assert!(PolicyLayer::Global < PolicyLayer::Project);
        assert!(PolicyLayer::Project < PolicyLayer::Thread);
        assert!(PolicyLayer::Thread < PolicyLayer::Session);
        assert_eq!(
            serde_json::to_string(&PolicyLayer::Session).expect("encode"),
            "\"session\""
        );
    }

    /// 模型 / 角色：最具体的一层说了算（不是「取最严」——换模型不是放宽权限）。
    #[test]
    fn model_and_role_take_the_most_specific_layer() {
        let stack = PolicyStack {
            global: PolicyOverride {
                model: Some(ModelPolicy::new("anthropic", "opus").expect("m")),
                role: Some(AgentRole::Coordinator),
                ..Default::default()
            },
            project: PolicyOverride {
                model: Some(ModelPolicy::new("openai", "gpt-5").expect("m")),
                ..Default::default()
            },
            thread: PolicyOverride::default(),
            session: PolicyOverride {
                model: Some(ModelPolicy::new("anthropic", "sonnet").expect("m")),
                role: Some(AgentRole::Worker),
                ..Default::default()
            },
        };
        let eff = resolve_policy(&stack);
        let (model, layer) = eff.model.expect("model");
        assert_eq!(model.model, "sonnet");
        assert_eq!(layer, PolicyLayer::Session, "最具体的一层生效");
        let (role, layer) = eff.role.expect("role");
        assert_eq!(role, AgentRole::Worker);
        assert_eq!(layer, PolicyLayer::Session);

        // 没有 Session 层覆盖 ⇒ 落到 Project 层。
        let mut stack2 = stack.clone();
        stack2.session.model = None;
        let eff2 = resolve_policy(&stack2);
        let (model, layer) = eff2.model.expect("model");
        assert_eq!(model.model, "gpt-5");
        assert_eq!(layer, PolicyLayer::Project);
        assert_eq!(eff2.role.expect("role").1, PolicyLayer::Session);
    }

    /// 审批：取最严的一档——具体层**不能**放宽全局的严（ADR-103 §5）。
    #[test]
    fn approval_never_loosens() {
        let stack = PolicyStack {
            global: PolicyOverride {
                approval: Some(ApprovalPolicy::Strict),
                ..Default::default()
            },
            project: PolicyOverride::default(),
            thread: PolicyOverride::default(),
            // Session 层想放宽到 Interactive ⇒ 无效。
            session: PolicyOverride {
                approval: Some(ApprovalPolicy::Interactive),
                ..Default::default()
            },
        };
        let eff = resolve_policy(&stack);
        let (approval, layer) = eff.approval.expect("approval");
        assert_eq!(approval, ApprovalPolicy::Strict, "放宽被拒，保持最严");
        assert_eq!(layer, PolicyLayer::Global, "来源仍是设下最严那一层的");

        // ★ 等严：两层都设了同一档 ⇒ 来源取**更具体**的那层（与 model/role 一致）；
        // 取「最早那层」是任意的（取决于层遍历顺序），不可作诊断信据。
        let equal = PolicyStack {
            global: PolicyOverride {
                approval: Some(ApprovalPolicy::Strict),
                ..Default::default()
            },
            session: PolicyOverride {
                approval: Some(ApprovalPolicy::Strict),
                ..Default::default()
            },
            ..PolicyStack::default()
        };
        let eff_equal = resolve_policy(&equal);
        let (a, l) = eff_equal.approval.expect("approval");
        assert_eq!(a, ApprovalPolicy::Strict);
        assert_eq!(l, PolicyLayer::Session, "等严 ⇒ 来源取最具体的层");
        assert!(eff_equal
            .view()
            .contains("approval: strict (from session, strictness 3)"));

        // 具体层更严 ⇒ 生效，来源记具体层。
        let mut stack2 = stack.clone();
        stack2.session.approval = Some(ApprovalPolicy::DenyBash);
        let eff2 = resolve_policy(&stack2);
        assert_eq!(eff2.approval.expect("approval").0, ApprovalPolicy::DenyBash);
        assert_eq!(eff2.approval.expect("approval").1, PolicyLayer::Session);

        // 严格度全序：DenyBash 最严、Interactive 最宽。
        let ordered = [
            ApprovalPolicy::Interactive,
            ApprovalPolicy::AutoApprove,
            ApprovalPolicy::Auto,
            ApprovalPolicy::Strict,
            ApprovalPolicy::DenyReadonly,
            ApprovalPolicy::DenyBash,
        ];
        for pair in ordered.windows(2) {
            assert!(pair[0].strictness() < pair[1].strictness());
            assert_eq!(pair[0].stricter(pair[1]), pair[1]);
            assert_eq!(pair[1].stricter(pair[0]), pair[1]);
        }
        let mut labels: Vec<&str> = ordered.iter().map(|a| a.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 6);
    }

    /// 工具：逐层收紧——拒绝并集、允许交集；deny 优先。
    #[test]
    fn tools_tighten_by_union_of_deny_and_intersection_of_allow() {
        let global = ToolPolicy::new(
            vec!["bash".into(), "fs_read".into(), "fs_write".into()],
            vec![],
        );
        let project = ToolPolicy::new(vec![], vec!["bash".into()]);
        let merged = global.tighten(&project);
        assert!(!merged.is_allowed("bash"), "任一层拒绝 ⇒ 拒");
        assert!(merged.is_allowed("fs_read"));
        assert!(merged.is_allowed("fs_write"));

        // 两层都设 allow ⇒ 交集。
        let thread = ToolPolicy::new(vec!["fs_read".into()], vec![]);
        let merged2 = merged.tighten(&thread);
        assert!(merged2.is_allowed("fs_read"));
        assert!(!merged2.is_allowed("fs_write"), "交集里没有");
        assert!(!merged2.is_allowed("bash"), "deny 仍然优先");

        // 空 allow（None）= 无额外限制：与另一层合并取另一层。
        let empty = ToolPolicy::default();
        let with_empty = global.tighten(&empty);
        assert_eq!(with_empty.allow, global.allow);
        assert!(with_empty.is_allowed("bash"));
        let from_empty = empty.tighten(&thread);
        assert!(from_empty.is_allowed("fs_read"));
        assert!(!from_empty.is_allowed("fs_write"));

        // 两层都不设 allow（None）⇒ 无限制（一切允许）。
        let both_empty = ToolPolicy::default().tighten(&ToolPolicy::default());
        assert!(both_empty.allow.is_none() && both_empty.deny.is_empty());
        assert!(both_empty.is_allowed("anything"));

        // ★ 交集为空不得退化成「无限制」（提权）：
        // global allow=[bash] + thread allow=[fs_read] ⇒ 交集空 ⇒ Some([])，两个都不允许。
        let a = ToolPolicy::new(vec!["bash".into()], vec![]);
        let b = ToolPolicy::new(vec!["fs_read".into()], vec![]);
        let disjoint = a.tighten(&b);
        assert_eq!(disjoint.allow, Some(Vec::new()), "交集空 ⇒ Some([]) 不是 None");
        assert!(!disjoint.is_allowed("bash"), "不能从「只有 bash」变成全允许");
        assert!(!disjoint.is_allowed("fs_read"));
        assert!(!disjoint.is_allowed("anything"));
        // 显式「什么都不允许」的构造器同形。
        assert_eq!(ToolPolicy::allow_nothing(vec![]).allow, Some(Vec::new()));
        assert!(!ToolPolicy::allow_nothing(vec![]).is_allowed("bash"));

        // 同一 deny 重复不产生重复项。
        let dup = project.tighten(&project);
        assert_eq!(dup.deny, vec!["bash".to_string()]);
    }

    /// 四层一起解析：tools 记录收紧来源层（宽→窄），可诊断（AC-8）。
    #[test]
    fn policy_provenance_view_lists_sources() {
        let stack = PolicyStack {
            global: PolicyOverride {
                model: Some(ModelPolicy::new("anthropic", "opus").expect("m")),
                tools: Some(ToolPolicy::new(vec!["bash".into(), "fs_read".into()], vec![])),
                approval: Some(ApprovalPolicy::Auto),
                ..Default::default()
            },
            project: PolicyOverride {
                tools: Some(ToolPolicy::new(vec![], vec!["bash".into()])),
                ..Default::default()
            },
            thread: PolicyOverride::default(),
            session: PolicyOverride {
                role: Some(AgentRole::Worker),
                approval: Some(ApprovalPolicy::Strict),
                ..Default::default()
            },
        };
        let eff = resolve_policy(&stack);
        assert_eq!(eff.tools_from, vec![PolicyLayer::Global, PolicyLayer::Project]);
        assert!(!eff.tools.is_allowed("bash"));
        assert!(eff.tools.is_allowed("fs_read"));
        assert_eq!(eff.approval.expect("approval").0, ApprovalPolicy::Strict);

        let view = eff.view();
        assert!(view.contains("model: anthropic:opus (from global)"));
        assert!(view.contains("role: worker (from session)"));
        assert!(view.contains("tightened by global > project"));
        assert!(view.contains("approval: strict (from session"));
        // 空栈：全部 unset / unrestricted。
        let empty = resolve_policy(&PolicyStack::default());
        let empty_view = empty.view();
        assert!(empty_view.contains("model: unset"));
        assert!(empty_view.contains("role: unset"));
        assert!(empty_view.contains("tools: unrestricted"));
        assert!(empty_view.contains("approval: unset"));
    }

    /// 绑定：重复绑定 / 跨 Project 改绑 ⇒ 拒绝；未归属可读回。
    #[test]
    fn binding_registry_rejects_duplicates_and_cross_project_rebind() {
        let mut reg = BindingRegistry::new();
        assert!(reg.is_empty());
        reg.bind(binding("s1", "proj-a", Some("t1"), SessionRole::Primary))
            .expect("bind");
        assert_eq!(reg.len(), 1);
        assert!(!reg.is_empty());
        assert_eq!(reg.get("s1").expect("get").project_id.as_deref(), Some("proj-a"));
        assert!(reg.get("nope").is_none());

        // 重复绑定同一 id（同 Project）⇒ AlreadyBound。
        assert_eq!(
            reg.bind(binding("s1", "proj-a", Some("t2"), SessionRole::Child)),
            Err(BindingError::AlreadyBound("s1".into()))
        );
        // 跨 Project 改绑 ⇒ CrossProject 指名归属。
        assert_eq!(
            reg.bind(binding("s1", "proj-b", None, SessionRole::Primary)),
            Err(BindingError::CrossProject {
                owner: "proj-a".into()
            })
        );
        assert_eq!(reg.len(), 1, "被拒的绑定不得留下条目");
    }

    /// ADR-103 §3：同一 Thread 至多一个 active Primary。
    #[test]
    fn at_most_one_active_primary_per_thread() {
        let mut reg = BindingRegistry::new();
        reg.bind(binding("s1", "proj-a", Some("t1"), SessionRole::Primary))
            .expect("first");
        assert_eq!(reg.active_primary("t1"), Some("s1"));
        assert_eq!(reg.active_primary("t2"), None);

        // 第二个 Primary 绑同一 Thread ⇒ 拒绝并指名持有者。
        assert_eq!(
            reg.bind(binding("s2", "proj-a", Some("t1"), SessionRole::Primary)),
            Err(BindingError::PrimaryAlreadyActive {
                thread_id: "t1".into(),
                holder: "s1".into()
            })
        );
        // Child 不受限（可以多个）。
        reg.bind(binding("s3", "proj-a", Some("t1"), SessionRole::Child))
            .expect("child ok");
        reg.bind(binding("s4", "proj-a", Some("t1"), SessionRole::Child))
            .expect("child ok");
        assert_eq!(reg.len(), 3);

        // 别的 Thread 的 Primary 不受影响。
        reg.bind(binding("s5", "proj-a", Some("t2"), SessionRole::Primary))
            .expect("other thread");
        assert_eq!(reg.active_primary("t2"), Some("s5"));
    }

    /// AC-9 负例：读别家 Project 的 Session ⇒ CrossProject 指名归属；未归属 ⇒ 明确拒绝。
    #[test]
    fn cross_project_read_is_denied_with_owner() {
        let mut reg = BindingRegistry::new();
        reg.bind(binding("s1", "proj-a", Some("t1"), SessionRole::Primary))
            .expect("a");
        reg.bind(binding("s2", "proj-b", Some("t2"), SessionRole::Primary))
            .expect("b");
        reg.bind(SessionBinding::unassigned("legacy-1", SessionRole::Primary).expect("legacy"))
            .expect("bind legacy");

        // 各自读自己那份。
        reg.read_for_project("s1", "proj-a").expect("own");
        reg.read_for_project("s2", "proj-b").expect("own");

        // a 读 b 的 ⇒ CrossProject 指名 b。
        assert_eq!(
            reg.read_for_project("s2", "proj-a").expect_err("cross"),
            BindingError::CrossProject {
                owner: "proj-b".into()
            }
        );
        // 未归属 ⇒ UnassignedSession（不泄漏到任何 Project）。
        assert_eq!(
            reg.read_for_project("legacy-1", "proj-a").expect_err("unassigned"),
            BindingError::UnassignedSession("legacy-1".into())
        );
        // 不存在的 ⇒ UnassignedSession。
        assert_eq!(
            reg.read_for_project("nope", "proj-a").expect_err("missing"),
            BindingError::UnassignedSession("nope".into())
        );

        // 作用域清单：sessions_of 只列本 Project 且排序；unassigned 单列。
        assert_eq!(reg.sessions_of("proj-a"), vec!["s1"]);
        assert_eq!(reg.sessions_of("proj-b"), vec!["s2"]);
        assert!(reg.sessions_of("proj-none").is_empty());
        assert_eq!(reg.unassigned(), vec!["legacy-1"]);
    }

    /// resume：同 Thread 的 Primary 才能 resume；跨 Thread / Child ⇒ 拒绝。
    #[test]
    fn resume_requires_same_thread_and_primary_role() {
        let mut reg = BindingRegistry::new();
        reg.bind(binding("s1", "proj-a", Some("t1"), SessionRole::Primary))
            .expect("primary");
        reg.bind(binding("s2", "proj-a", Some("t1"), SessionRole::Child))
            .expect("child");

        assert_eq!(reg.resume("s1", "t1").expect("resume").session_id, "s1");
        // 不属于该 Thread ⇒ NotInThread。
        assert_eq!(
            reg.resume("s1", "t2").expect_err("wrong thread"),
            BindingError::NotInThread {
                session_id: "s1".into(),
                thread_id: "t2".into()
            }
        );
        // Child 不能 resume 成主执行体。
        assert_eq!(
            reg.resume("s2", "t1").expect_err("child"),
            BindingError::RoleNotAllowed("resume a child session".into())
        );
        // 不存在 ⇒ UnassignedSession。
        assert_eq!(
            reg.resume("nope", "t1").expect_err("missing"),
            BindingError::UnassignedSession("nope".into())
        );
    }

    /// fork：归属继承（同 Project 同 Thread）、新 id 唯一、Child 不能 fork 出 Primary。
    #[test]
    fn fork_inherits_binding_and_respects_role_rules() {
        let mut reg = BindingRegistry::new();
        reg.bind(binding("s1", "proj-a", Some("t1"), SessionRole::Primary))
            .expect("primary");

        let forked = reg.fork("s1", "s1-fork", SessionRole::Child).expect("fork");
        assert_eq!(forked.project_id.as_deref(), Some("proj-a"));
        assert_eq!(forked.thread_id.as_deref(), Some("t1"));
        assert_eq!(forked.role, SessionRole::Child);
        assert_eq!(reg.len(), 2);

        // 新 id 已被占用 ⇒ AlreadyBound。
        assert_eq!(
            reg.fork("s1", "s1-fork", SessionRole::Child),
            Err(BindingError::AlreadyBound("s1-fork".into()))
        );
        // Child 不能 fork 出 Primary。
        assert_eq!(
            reg.fork("s1-fork", "s1-grand", SessionRole::Primary),
            Err(BindingError::RoleNotAllowed(
                "fork a primary session from a child".into()
            ))
        );
        // Child 可以 fork 出 Child（调查分支）。
        reg.fork("s1-fork", "s1-grand", SessionRole::Child)
            .expect("child fork child");
        // 源不存在 / 空新 id ⇒ 拒绝。
        assert!(reg.fork("nope", "x", SessionRole::Child).is_err());
        assert_eq!(
            reg.fork("s1", " ", SessionRole::Child),
            Err(BindingError::EmptyField("new_session_id"))
        );
        // 未归属的源不能 fork 出 Project 归属（不猜 Project）。
        reg.bind(SessionBinding::unassigned("legacy-1", SessionRole::Primary).expect("legacy"))
            .expect("bind");
        assert_eq!(
            reg.fork("legacy-1", "legacy-fork", SessionRole::Primary),
            Err(BindingError::UnassignedSession("legacy-1".into()))
        );
    }

    /// 只有 Primary 能改变 Thread 主状态（Child 被拒，且带动作名便于诊断）。
    #[test]
    fn only_primary_can_mutate_thread_state() {
        let mut reg = BindingRegistry::new();
        reg.bind(binding("s1", "proj-a", Some("t1"), SessionRole::Primary))
            .expect("primary");
        reg.bind(binding("s2", "proj-a", Some("t1"), SessionRole::Child))
            .expect("child");

        reg.assert_can_mutate_thread("s1", "complete thread")
            .expect("primary may");
        assert_eq!(
            reg.assert_can_mutate_thread("s2", "complete thread"),
            Err(BindingError::ChildCannotMutate("complete thread".into()))
        );
        assert_eq!(
            reg.assert_can_mutate_thread("nope", "complete thread"),
            Err(BindingError::UnassignedSession("nope".into()))
        );
        assert!(SessionRole::Primary.can_mutate_thread());
        assert!(!SessionRole::Child.can_mutate_thread());
    }

    /// AC-9：旧会话迁移**不猜 Project**，模型选择保留；失败项不静默吞掉。
    #[test]
    fn legacy_migration_keeps_sessions_unassigned_and_preserves_model() {
        let legacy = LegacySession {
            session_id: "sess-old-1".into(),
            cwd: Some("/w/a".into()),
            model_provider: Some("anthropic".into()),
            model_name: Some("opus".into()),
        };
        let migrated = migrate_legacy_session(&legacy).expect("migrate");
        assert_eq!(migrated.binding.project_id, None, "不猜 Project");
        assert_eq!(migrated.binding.thread_id, None);
        assert_eq!(migrated.binding.role, SessionRole::Primary);
        assert!(!migrated.binding.is_assigned());
        // 模型选择不丢：迁进 Session 层策略。
        let model = migrated.session_policy.model.expect("model kept");
        assert_eq!(model.provider, "anthropic");
        assert_eq!(model.model, "opus");
        assert!(migrated.note.contains("model choice"));

        // v1 旧会话：cwd/model 都 None ⇒ 仍然未归属，无策略。
        let v1 = LegacySession {
            session_id: "sess-v1".into(),
            cwd: None,
            model_provider: None,
            model_name: None,
        };
        let migrated_v1 = migrate_legacy_session(&v1).expect("v1");
        assert!(migrated_v1.session_policy.model.is_none());
        assert!(migrated_v1.note.contains("no project binding"));

        // 半对模型（只有 provider 没有 model）⇒ 不丢也不造：无策略。
        let half = LegacySession {
            session_id: "sess-half".into(),
            cwd: None,
            model_provider: Some("anthropic".into()),
            model_name: None,
        };
        assert!(migrate_legacy_session(&half)
            .expect("half")
            .session_policy
            .model
            .is_none());

        // 空 session_id ⇒ 失败项（不静默跳过）。
        let batch = migrate_legacy_batch(&[
            legacy,
            LegacySession {
                session_id: " ".into(),
                cwd: None,
                model_provider: None,
                model_name: None,
            },
        ]);
        assert!(!batch.all_ok());
        assert!(batch.requires_rollback(), "有失败项 ⇒ 调用方须保留原数据");
        assert_eq!(batch.migrated.len(), 1);
        assert_eq!(batch.failed.len(), 1);
        assert_eq!(batch.failed[0].1, BindingError::EmptyField("session_id"));

        // 全成功批 ⇒ 无需回滚。
        let ok_batch = migrate_legacy_batch(&[LegacySession {
            session_id: "sess-ok".into(),
            cwd: Some("/w/b".into()),
            model_provider: None,
            model_name: None,
        }]);
        assert!(ok_batch.all_ok());
        assert!(!ok_batch.requires_rollback());
    }

    /// 迁移后的旧会话可被显式绑定进 Project（唯一入口），绑定后参与作用域过滤。
    #[test]
    fn migrated_session_can_be_bound_explicitly_later() {
        let mut reg = BindingRegistry::new();
        let legacy = LegacySession {
            session_id: "sess-old".into(),
            cwd: Some("/w/a".into()),
            model_provider: None,
            model_name: None,
        };
        let migrated = migrate_legacy_session(&legacy).expect("migrate");
        reg.bind(migrated.binding).expect("bind unassigned");
        assert_eq!(reg.unassigned(), vec!["sess-old"]);
        assert!(reg.sessions_of("proj-a").is_empty(), "未归属不参与作用域过滤");

        // 显式绑定：**同一个**注册表上从「未归属」改成有归属（唯一入口）。
        // 这不是跨 Project（旧条目的 project_id 本来就是 None），因此允许；
        // 且不新增条目（仍是 1 条，只改归属）。
        reg.bind(binding("sess-old", "proj-a", Some("t1"), SessionRole::Primary))
            .expect("explicit bind from unassigned");
        assert_eq!(reg.len(), 1, "改绑不新增条目");
        assert_eq!(reg.sessions_of("proj-a"), vec!["sess-old"]);
        assert!(reg.unassigned().is_empty());
        assert_eq!(reg.get("sess-old").expect("get").thread_id.as_deref(), Some("t1"));

        // 已经归属的条目再改绑到别的 Project ⇒ CrossProject（不静默改归属）。
        assert_eq!(
            reg.bind(binding("sess-old", "proj-b", None, SessionRole::Primary)),
            Err(BindingError::CrossProject {
                owner: "proj-a".into()
            })
        );
        // 未归属条目绑一个仍无归属的绑定 ⇒ AlreadyBound（没有变化）。
        let mut reg3 = BindingRegistry::new();
        reg3.bind(SessionBinding::unassigned("s-2", SessionRole::Primary).expect("u"))
            .expect("bind u");
        assert_eq!(
            reg3.bind(SessionBinding::unassigned("s-2", SessionRole::Primary).expect("u")),
            Err(BindingError::AlreadyBound("s-2".into()))
        );
    }

    /// 空字段校验与全部错误的可读诊断。
    #[test]
    fn binding_validation_and_error_display() {
        assert_eq!(
            SessionBinding::unassigned(" ", SessionRole::Primary).expect_err("empty"),
            BindingError::EmptyField("session_id")
        );
        assert_eq!(
            SessionBinding::bound(" ", "p", None, SessionRole::Primary).expect_err("empty"),
            BindingError::EmptyField("session_id")
        );
        assert_eq!(
            SessionBinding::bound("s", " ", None, SessionRole::Primary).expect_err("empty"),
            BindingError::EmptyField("project_id")
        );
        assert_eq!(
            SessionBinding::bound("s", "p", Some(" "), SessionRole::Primary).expect_err("empty"),
            BindingError::EmptyField("thread_id")
        );
        assert_eq!(
            ModelPolicy::new(" ", "m").expect_err("empty"),
            BindingError::EmptyField("model.provider")
        );
        assert_eq!(
            ModelPolicy::new("p", " ").expect_err("empty"),
            BindingError::EmptyField("model.model")
        );

        let cases = [
            BindingError::EmptyField("x"),
            BindingError::UnassignedSession("s".into()),
            BindingError::CrossProject {
                owner: "proj-a".into(),
            },
            BindingError::PrimaryAlreadyActive {
                thread_id: "t".into(),
                holder: "s".into(),
            },
            BindingError::ChildCannotMutate("x".into()),
            BindingError::AlreadyBound("s".into()),
            BindingError::RoleNotAllowed("x".into()),
            BindingError::NotInThread {
                session_id: "s".into(),
                thread_id: "t".into(),
            },
        ];
        for case in cases {
            let text = case.to_string();
            assert!(text.starts_with("binding: "), "诊断前缀统一: {text}");
            assert!(text.len() > "binding: ".len());
        }
    }

    /// 角色标签互不相同；wire 名固定（诊断与序列化同源）。
    #[test]
    fn role_and_agent_role_labels_are_stable() {
        assert_eq!(SessionRole::Primary.label(), "primary");
        assert_eq!(SessionRole::Child.label(), "child");
        assert_eq!(
            serde_json::to_string(&SessionRole::Primary).expect("encode"),
            "\"primary\""
        );
        let mut labels: Vec<&str> = [
            AgentRole::Coordinator,
            AgentRole::Worker,
            AgentRole::Child,
        ]
        .iter()
        .map(|r| r.label())
        .collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 3);
        assert_eq!(
            serde_json::to_string(&AgentRole::Coordinator).expect("encode"),
            "\"coordinator\""
        );
    }
}
