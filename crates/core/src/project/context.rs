//! #229 T7：Project instructions / knowledge / context provenance（ADR-109）。
//!
//! AC-8 要求「instructions、knowledge、session history、memory、原始消息、Thread relay
//! 的来源和版本可诊断；`/view-prompt` 与实际装配一致」。本模块是这件事的纯判定层：
//!
//! - **Project registry**：Project 的 workspace 根、显式声明的 instructions 与 knowledge；
//! - **显式知识边界**（ADR-103 §1 ③）：文件存在于 Workspace 中**不自动**成为 Project
//!   knowledge；未声明 ⇒ 拒绝，别家声明 ⇒ 跨 Project 拒绝（fail-loud 并指名归属）；
//! - **优先级**：六类上下文按固定次序注入，超预算时**从最低优先级开始**整项丢弃；
//! - **来源/版本**：每条上下文项带 `source_id` 与 `source_version`（正文摘要，可复核）；
//! - **`/view-prompt` 一致性**：注入文本与诊断视图由**同一个** [`ContextPlan`] 产出，
//!   视图逐行对应注入项，不多不少（一条测试钉住）。
//!
//! 本模块不做 I/O：读文件（`prompt::discovery`）与渲染六层（`prompt::assembly`）仍在
//! 各自模块；本模块只回答「哪些上下文允许进、按什么次序、带了什么来源和版本」。

use serde::{Deserialize, Serialize};

use crate::project::model::sha256_hex;

/// 上下文来源的六类（AC-8 的清单，封闭集）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextSourceKind {
    /// Project 级指令（必须遵守的规则）。
    ProjectInstructions,
    /// Project 声明的事实性知识（文档 / 规范）。
    ProjectKnowledge,
    /// Project Memory（跨 Thread 共享的持久记忆；T8 落地）。
    ProjectMemory,
    /// Session 历史（journal 摘要等易变上下文）。
    SessionHistory,
    /// 用户原始消息（原意，T3 的 `OriginalIntent`）。
    OriginalMessage,
    /// Thread 之间的 Relay 消息（T5）。
    ThreadRelay,
}

impl ContextSourceKind {
    /// 固定注入次序（数字小 = 优先级高）。ADR-109 §3 裁定，文章未给次序（🔍）。
    ///
    /// 次序原则：**指令 > 事实 > 记忆 > 历史 > 原始消息 > Relay**——越像「规则」的越
    /// 不能丢，越像「记录」的越先砍。
    pub fn rank(self) -> u8 {
        match self {
            ContextSourceKind::ProjectInstructions => 0,
            ContextSourceKind::ProjectKnowledge => 1,
            ContextSourceKind::ProjectMemory => 2,
            ContextSourceKind::SessionHistory => 3,
            ContextSourceKind::OriginalMessage => 4,
            ContextSourceKind::ThreadRelay => 5,
        }
    }

    /// 诊断行用的稳定标签（`/view-prompt` 与测试同源）。
    pub fn label(self) -> &'static str {
        match self {
            ContextSourceKind::ProjectInstructions => "project-instructions",
            ContextSourceKind::ProjectKnowledge => "project-knowledge",
            ContextSourceKind::ProjectMemory => "project-memory",
            ContextSourceKind::SessionHistory => "session-history",
            ContextSourceKind::OriginalMessage => "original-message",
            ContextSourceKind::ThreadRelay => "thread-relay",
        }
    }

    /// 六类全表（按注入次序；测试与诊断遍历用）。
    pub const ALL: [ContextSourceKind; 6] = [
        ContextSourceKind::ProjectInstructions,
        ContextSourceKind::ProjectKnowledge,
        ContextSourceKind::ProjectMemory,
        ContextSourceKind::SessionHistory,
        ContextSourceKind::OriginalMessage,
        ContextSourceKind::ThreadRelay,
    ];
}

// ── 显式知识边界：Project registry ──────────────────────────────────────────

/// 一个 Project 的声明面：workspace 根 + 显式声明的 instructions / knowledge 路径。
///
/// 路径为**项目内相对路径**（以 `/` 分隔，不带 `..`）；是否落在 workspace 根之内由
/// [`ProjectRegistry::resolve`] 机械判定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSpec {
    pub project_id: String,
    /// 主 Workspace 根（文件系统绝对路径；V1 一个 Project 默认绑一个主 Workspace）。
    pub workspace_root: String,
    /// 显式声明的 instructions 路径（项目内相对路径）。
    pub instructions: Vec<String>,
    /// 显式声明的 knowledge 路径（项目内相对路径）。
    pub knowledge: Vec<String>,
}

impl ProjectSpec {
    /// 构造并校验：id / workspace 根非空、每个声明路径合法且不重复。
    pub fn new(
        project_id: &str,
        workspace_root: &str,
        instructions: Vec<String>,
        knowledge: Vec<String>,
    ) -> Result<Self, ContextError> {
        if project_id.trim().is_empty() {
            return Err(ContextError::EmptyField("project_id"));
        }
        if workspace_root.trim().is_empty() {
            return Err(ContextError::EmptyField("workspace_root"));
        }
        for path in instructions.iter().chain(knowledge.iter()) {
            validate_relative_path(path)?;
        }
        // 归一化后再存：校验用的是 `trim()` 后的值，存的必须是同一个值。
        // 否则 `" AGENTS.md "` 能过校验却永远 `resolve` 不到（同一事实两处算）。
        let instructions: Vec<String> = instructions.iter().map(|p| p.trim().to_string()).collect();
        let knowledge: Vec<String> = knowledge.iter().map(|p| p.trim().to_string()).collect();
        let spec = ProjectSpec {
            project_id: project_id.to_string(),
            workspace_root: workspace_root.to_string(),
            instructions,
            knowledge,
        };
        if has_duplicate(&spec.instructions) || has_duplicate(&spec.knowledge) {
            return Err(ContextError::DuplicateDeclaration);
        }
        Ok(spec)
    }

    fn declares(&self, kind: ContextSourceKind, path: &str) -> bool {
        match kind {
            ContextSourceKind::ProjectInstructions => self.instructions.iter().any(|p| p == path),
            ContextSourceKind::ProjectKnowledge => self.knowledge.iter().any(|p| p == path),
            _ => false,
        }
    }
}

fn has_duplicate(list: &[String]) -> bool {
    list.iter()
        .any(|a| list.iter().filter(|b| *b == a).count() > 1)
}

/// 声明路径必须是项目内相对路径：非空、不以 `/` 开头、不含 `..` 段（防越出 workspace）。
fn validate_relative_path(path: &str) -> Result<(), ContextError> {
    let p = path.trim();
    if p.is_empty() {
        return Err(ContextError::EmptyField("declared path"));
    }
    if p.starts_with('/') || p.starts_with('\\') {
        return Err(ContextError::AbsolutePath);
    }
    if p.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(ContextError::PathEscape);
    }
    Ok(())
}

/// Project 注册表：`project_id` 唯一；声明面互不共享（默认隔离，ADR-103 §1）。
#[derive(Debug, Default, Clone)]
pub struct ProjectRegistry {
    projects: Vec<ProjectSpec>,
}

impl ProjectRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册（`project_id` 重复 ⇒ fail-closed）。
    pub fn register(&mut self, spec: ProjectSpec) -> Result<(), ContextError> {
        if self.projects.iter().any(|p| p.project_id == spec.project_id) {
            return Err(ContextError::DuplicateProject(spec.project_id));
        }
        self.projects.push(spec);
        Ok(())
    }

    pub fn get(&self, project_id: &str) -> Option<&ProjectSpec> {
        self.projects.iter().find(|p| p.project_id == project_id)
    }

    pub fn len(&self) -> usize {
        self.projects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.projects.is_empty()
    }

    /// 显式知识边界判定：这一 Project 能不能读这个上下文路径。
    ///
    /// 判定次序（先明确拒绝理由，再放行）：
    /// 1. 项目不存在 ⇒ [`KnowledgeDenial::UnknownProject`]；
    /// 2. 路径不是合法的项目内相对路径 ⇒ [`KnowledgeDenial::InvalidPath`]；
    /// 3. 路径**未在**本项目的该类声明里 ⇒
    ///    - 被别的项目声明过 ⇒ [`KnowledgeDenial::CrossProject`]（指名归属，便于诊断）；
    ///    - 否则 ⇒ [`KnowledgeDenial::NotDeclared`]（「文件在 Workspace 里」不自动成为知识）。
    /// 4. 本项目声明过 ⇒ `Ok`。
    ///
    /// `kind` 只接受 `ProjectInstructions` / `ProjectKnowledge`；其余四类不走本边界
    /// （它们不是声明式来源）⇒ [`ContextError::KindNotDeclarable`]。
    pub fn resolve(
        &self,
        project_id: &str,
        kind: ContextSourceKind,
        path: &str,
    ) -> Result<(), KnowledgeDenial> {
        let spec = self
            .projects
            .iter()
            .find(|p| p.project_id == project_id)
            .ok_or(KnowledgeDenial::UnknownProject)?;
        if validate_relative_path(path).is_err() {
            return Err(KnowledgeDenial::InvalidPath);
        }
        if spec.declares(kind, path) {
            return Ok(());
        }
        // 别家声明过 ⇒ 跨 Project 拒绝（默认隔离）。发货顺序稳定：按 project_id 排序取首个。
        let mut owners: Vec<&str> = self
            .projects
            .iter()
            .filter(|p| p.project_id != spec.project_id && p.declares(kind, path))
            .map(|p| p.project_id.as_str())
            .collect();
        owners.sort_unstable();
        match owners.first() {
            Some(owner) => Err(KnowledgeDenial::CrossProject {
                owner: (*owner).to_string(),
            }),
            None => Err(KnowledgeDenial::NotDeclared),
        }
    }

    /// 声明面校验：`kind` 不是可声明的两类 ⇒ 拒绝。
    pub fn resolve_declarable(
        &self,
        project_id: &str,
        kind: ContextSourceKind,
        path: &str,
    ) -> Result<(), ContextError> {
        match kind {
            ContextSourceKind::ProjectInstructions | ContextSourceKind::ProjectKnowledge => self
                .resolve(project_id, kind, path)
                .map_err(ContextError::KnowledgeDenied),
            _ => Err(ContextError::KindNotDeclarable),
        }
    }
}

/// 显式知识边界的拒绝理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnowledgeDenial {
    /// 项目未注册。
    UnknownProject,
    /// 路径不是合法的项目内相对路径（绝对路径 / 含 `..` / 空）。
    InvalidPath,
    /// 本项目没有声明过这个路径（「存在于 Workspace」不等于「是 knowledge」）。
    NotDeclared,
    /// 该路径是**别的** Project 声明的 ⇒ 跨 Project 读取被拒（默认隔离，AC-9 负例口径）。
    CrossProject { owner: String },
}

impl std::fmt::Display for KnowledgeDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KnowledgeDenial::UnknownProject => write!(f, "context: unknown project"),
            KnowledgeDenial::InvalidPath => write!(f, "context: invalid declared path"),
            KnowledgeDenial::NotDeclared => {
                write!(f, "context: path is not declared as project knowledge")
            }
            KnowledgeDenial::CrossProject { owner } => {
                write!(f, "context: path is declared by another project ({owner})")
            }
        }
    }
}

// ── 上下文项：来源 + 版本 ───────────────────────────────────────────────────

/// 一条上下文项：来源种类、来源 id、版本（正文摘要）、正文、捕获时间。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextItem {
    pub kind: ContextSourceKind,
    /// 来源标识（项目内路径 / `session:<id>:seq` / `relay:<relay_id>` 等）。
    pub source_id: String,
    /// 版本 = 正文摘要（[`sha256_hex`]；同文同版本、异文异版本）。
    pub source_version: String,
    pub content: String,
    pub captured_at_ms: i64,
    /// 同类之内的高低：`level` 大者优先（发现深度——越内层越优先，与
    /// `prompt::discovery` 的规则表同口径）。默认 0。
    #[serde(default)]
    pub level: u8,
    /// 来源注记（如 discovery 的「替代同目录 AGENTS.md」）：只进渲染行，不进诊断
    /// provenance 行（后者是 AC-8 判据 ③ 的判据对象，格式固定）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl ContextItem {
    /// 构造：来源 id / 正文非空（fail-closed），版本由正文摘要算出。
    pub fn new(
        kind: ContextSourceKind,
        source_id: &str,
        content: &str,
        captured_at_ms: i64,
    ) -> Result<Self, ContextError> {
        if source_id.trim().is_empty() {
            return Err(ContextError::EmptyField("source_id"));
        }
        if content.trim().is_empty() {
            return Err(ContextError::EmptyField("content"));
        }
        Ok(ContextItem {
            kind,
            source_id: source_id.to_string(),
            source_version: sha256_hex(content),
            content: content.to_string(),
            captured_at_ms,
            level: 0,
            note: None,
        })
    }

    /// 设定来源注记（只进渲染行）。
    #[must_use]
    pub fn with_note(mut self, note: Option<&str>) -> Self {
        self.note = note.map(str::to_string);
        self
    }

    /// 设定同类内的优先级层级（大者优先）。
    #[must_use]
    pub fn at_level(mut self, level: u8) -> Self {
        self.level = level;
        self
    }

    /// 版本复核：正文重新摘要是等于 `source_version`（防来源/版本被改）。
    pub fn version_matches_content(&self) -> bool {
        sha256_hex(&self.content) == self.source_version
    }

    pub fn bytes(&self) -> usize {
        self.content.len()
    }
}

// ── 上下文装配计划：优先级 + 预算 + `/view-prompt` 一致性 ────────────────────

/// 被预算丢弃的上下文项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedContext {
    pub kind: ContextSourceKind,
    pub source_id: String,
    pub bytes: usize,
}

/// 上下文计划：注入哪些、按什么次序、每条带什么来源与版本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextPlan {
    /// 按 `(rank, level ↓, source_id)` 排序后的注入项（**这就是实际装配的次序**）。
    pub items: Vec<ContextItem>,
    /// 超出预算被丢弃的项（保持原优先级次序）。
    pub dropped: Vec<DroppedContext>,
    /// 最高优先级单条**独超预算** ⇒ 保留整条并标记（渲染层按裁定 #3 就地截断）。
    /// `None` = 未发生。
    pub oversized: Option<String>,
    pub total_bytes: usize,
    pub budget_bytes: usize,
}

/// 计划一条上下文装配：确定性排序（rank ↑, source_id ↑）→ 按预算整项保留。
///
/// 预算规则：按优先级从高到低依次装入，装不下即**停止**（更低优先级不得越过更高
/// 优先级插队；与 `prompt::assembly` 的 `render_context_files` 同口径）。重复来源
/// （同 kind 同 source_id）⇒ fail-closed。
pub fn plan_context(
    items: Vec<ContextItem>,
    budget_bytes: usize,
) -> Result<ContextPlan, ContextError> {
    let mut sorted = items;
    sorted.sort_by(|a, b| {
        a.kind
            .rank()
            .cmp(&b.kind.rank())
            // 同类之内：level 大者优先（越内层越优先，与 discovery 规则表同口径）
            .then_with(|| b.level.cmp(&a.level))
            .then_with(|| a.source_id.cmp(&b.source_id))
    });
    // 重复来源（同 kind 同 source_id）⇒ fail-closed。
    // 不用 `windows(2)`：排序键含 `level`，同 kind 同 source_id 但 level 不同的项
    // **不相邻**（level 是二级键），相邻对会漏判。用集合全量查。
    let mut seen: std::collections::HashSet<(u8, &str)> = std::collections::HashSet::new();
    for item in &sorted {
        if !seen.insert((item.kind.rank(), item.source_id.as_str())) {
            return Err(ContextError::DuplicateSource(item.source_id.clone()));
        }
    }
    let mut kept = Vec::new();
    let mut dropped = Vec::new();
    let mut total = 0usize;
    let mut exhausted = false;
    let mut oversized = None;
    for item in sorted {
        let size = item.bytes();
        if exhausted {
            dropped.push(DroppedContext {
                kind: item.kind,
                source_id: item.source_id,
                bytes: size,
            });
            continue;
        }
        if total.saturating_add(size) <= budget_bytes {
            total += size;
            kept.push(item);
            continue;
        }
        if kept.is_empty() {
            // 裁定 #3（与 `prompt::assembly` 的 render_context_files 同口径）：
            // 最高优先级单条独超预算 ⇒ 保留整条并标记，渲染层就地截断；后续项不再装入。
            oversized = Some(item.source_id.clone());
            total = size;
            kept.push(item);
            exhausted = true;
            continue;
        }
        exhausted = true;
        dropped.push(DroppedContext {
            kind: item.kind,
            source_id: item.source_id,
            bytes: size,
        });
    }
    Ok(ContextPlan {
        items: kept,
        dropped,
        oversized,
        total_bytes: total,
        budget_bytes,
    })
}

impl ContextPlan {
    /// 诊断视图（`/view-prompt` 的 provenance 行）：每条注入项一行，含类别、来源、版本、
    /// 字节数；被丢弃项另起一节（不静默）。
    pub fn view(&self) -> String {
        let mut out = format!(
            "context provenance: {} item(s), {} bytes (budget {})\n",
            self.items.len(),
            self.total_bytes,
            self.budget_bytes
        );
        for item in &self.items {
            out.push_str(&format!(
                "- [{}] {} @ {} ({} bytes)\n",
                item.kind.label(),
                item.source_id,
                item.source_version,
                item.bytes()
            ));
        }
        if let Some(id) = &self.oversized {
            out.push_str(&format!(
                "oversized (kept whole, truncated in place by the renderer): {id}\n"
            ));
        }
        if !self.dropped.is_empty() {
            out.push_str(&format!(
                "dropped by budget: {} item(s)\n",
                self.dropped.len()
            ));
            for d in &self.dropped {
                out.push_str(&format!(
                    "- [{}] {} ({} bytes)\n",
                    d.kind.label(),
                    d.source_id,
                    d.bytes
                ));
            }
        }
        out
    }

    /// 视图与装配同源判据（AC-8「`/view-prompt` 与实际装配一致」）。
    ///
    /// 输入是**实际注入的上下文文本**（装配层交给模型的字节）：
    /// 1. 视图行数 == 注入项数（不多不少，逐项一行）；
    /// 2. 每条注入项的正文出现在实发文本里（视图列了却没发 ⇒ 假）；
    /// 3. 每条项的 provenance 行（`[kind] source @ version (N bytes)`）**出现在实发文本里**
    ///    ——不是「出现在视图里」（视图是 `view()` 现场算的，自比恒真）。
    ///
    /// 三条全过才为真——判据不是恒真：注入文本缺一条、或 provenance 行被篡改就会红
    /// （测试钉住，含三条反例）。
    pub fn view_matches_assembly(&self, injected_text: &str) -> bool {
        let view = self.view();
        let rows: Vec<&str> = view
            .lines()
            .filter(|l| l.starts_with("- [") && l.contains(" @ "))
            .collect();
        if rows.len() != self.items.len() {
            return false;
        }
        self.items.iter().all(|item| {
            let provenance = format!(
                "[{}] {} @ {} ({} bytes)",
                item.kind.label(),
                item.source_id,
                item.source_version,
                item.bytes()
            );
            // 视图必须列出这一行（诊断面完整）。
            view.contains(&provenance)
                // 实发文本必须同时含正文与该条的 provenance（装配真的带了来源）。
                && injected_text.contains(&item.content)
                && injected_text.contains(&provenance)
        })
    }

    /// 版本复核：所有注入项的 `source_version` 与正文摘要一致。
    pub fn versions_verified(&self) -> bool {
        self.items.iter().all(ContextItem::version_matches_content)
    }

    /// **实发文本（#231 W1 的接线口）**：把计划渲染成真正进 prompt 的字节。
    ///
    /// 为什么要有它：`/view-prompt` 的「展示即实发」要求视图与实发**同一个来源**。
    /// 在接线之前，装配层（`prompt::assembly::render_context_files`）与诊断视图
    /// （[`Self::view`]）**各自**算一遍预算/优先级——同一事实两个计算点。现在
    /// 装配层从本函数取字节、视图从 [`Self::view`] 取诊断行，两者都读同一个
    /// [`ContextPlan`]，[`Self::view_matches_assembly`] 于是有了真实判据对象。
    ///
    /// ## 两种次序（不得混为一谈）
    ///
    /// - **选择序 = 优先级序**（`items` 的排列）：rank ↑ / level ↓ / source_id ↑——
    ///   预算从高优先级往低装，装不下即停（[`plan_context`] 的裁定）。
    /// - **呈现序**（本函数输出）：kind.rank ↑ / level **↑** / source_id ↑——
    ///   即「外层在前、最内层最后」。这是 `prompt::discovery` 的既有约定（越靠近
    ///   模型上下文的越具体，后写的读作更具体的指令），接线不得把它翻转掉。
    ///
    /// 渲染规则（与既有第 5 层格式兼容，只**新增** provenance 行）：
    ///
    /// ```text
    /// [project-instructions] AGENTS.md @ <version> (<N> bytes)
    /// ### context file 1: <source_id>
    /// <content>
    /// ```
    ///
    /// - provenance 行是 **AC-8 判据 ③ 的判据对象**（实发文本必须带来源），ADR-109 §5 已定；
    /// - 无项 ⇒ 空串（占位文案由调用方给，因为呼叫方还管「禁用」等别的情形）；
    /// - oversized ⇒ 就地截断到 `budget_bytes`（按字符边界回退）+ 显式标记；
    /// - 有丢弃 / oversized ⇒ 尾部摘要行（不静默，与既有 `> [soxbot] context over limit` 同形）。
    #[must_use]
    pub fn render_injected(&self) -> String {
        let mut order: Vec<&ContextItem> = self.items.iter().collect();
        order.sort_by(|a, b| {
            a.kind
                .rank()
                .cmp(&b.kind.rank())
                .then_with(|| a.level.cmp(&b.level))
                .then_with(|| a.source_id.cmp(&b.source_id))
        });
        let mut out = String::new();
        for (i, item) in order.iter().enumerate() {
            out.push_str(&format!(
                "[{}] {} @ {} ({} bytes)\n",
                item.kind.label(),
                item.source_id,
                item.source_version,
                item.bytes()
            ));
            out.push_str(&format!(
                "### context file {}: {}{}\n",
                i + 1,
                item.source_id,
                match &item.note {
                    Some(n) => format!("（{n}）"),
                    None => String::new(),
                }
            ));
            if self.oversized.as_deref() == Some(item.source_id.as_str()) {
                // 裁定 #3：最高优先级单条独超预算 ⇒ 整条保留但就地截断并标记。
                out.push_str(clip_to_budget(&item.content, self.budget_bytes));
                out.push_str(&format!(
                    "\n…[soxbot] truncated (original {} bytes, limit {} bytes)\n",
                    item.bytes(),
                    self.budget_bytes
                ));
                continue;
            }
            out.push_str(&item.content);
            if !item.content.ends_with('\n') {
                out.push('\n');
            }
        }
        if !self.dropped.is_empty() || self.oversized.is_some() {
            out.push_str(&format!(
                "\n> [soxbot] context over limit ({} bytes): skipped {} item(s)",
                self.budget_bytes,
                self.dropped.len()
            ));
            if self.oversized.is_some() {
                out.push_str("; truncated 1 in place");
            }
            out.push('\n');
        }
        out
    }
}

/// 把正文截到 `limit` 字节（按 char 边界回退，不切碎多字节字符）。
fn clip_to_budget(content: &str, limit: usize) -> &str {
    if content.len() <= limit {
        return content;
    }
    let mut cut = limit;
    while cut > 0 && !content.is_char_boundary(cut) {
        cut -= 1;
    }
    &content[..cut]
}

// ── 错误 ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextError {
    EmptyField(&'static str),
    DuplicateDeclaration,
    DuplicateProject(String),
    DuplicateSource(String),
    AbsolutePath,
    PathEscape,
    KindNotDeclarable,
    KnowledgeDenied(KnowledgeDenial),
}

impl std::fmt::Display for ContextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContextError::EmptyField(field) => {
                write!(f, "context: required field empty: {field}")
            }
            ContextError::DuplicateDeclaration => {
                write!(f, "context: duplicate declared path in project spec")
            }
            ContextError::DuplicateProject(id) => write!(f, "context: duplicate project id: {id}"),
            ContextError::DuplicateSource(id) => {
                write!(f, "context: duplicate context source: {id}")
            }
            ContextError::AbsolutePath => {
                write!(f, "context: declared path must be relative to the project root")
            }
            ContextError::PathEscape => {
                write!(f, "context: declared path must not contain `..` segments")
            }
            ContextError::KindNotDeclarable => {
                write!(f, "context: source kind is not declarative")
            }
            ContextError::KnowledgeDenied(d) => write!(f, "{d}"),
        }
    }
}

impl std::error::Error for ContextError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(id: &str, root: &str, instructions: &[&str], knowledge: &[&str]) -> ProjectSpec {
        ProjectSpec::new(
            id,
            root,
            instructions.iter().map(|s| s.to_string()).collect(),
            knowledge.iter().map(|s| s.to_string()).collect(),
        )
        .expect("spec")
    }

    fn item(kind: ContextSourceKind, id: &str, content: &str) -> ContextItem {
        ContextItem::new(kind, id, content, 1_000).expect("item")
    }

    /// 六类是封闭集，次序稳定、标签互不相同（诊断行同源）。
    #[test]
    fn six_source_kinds_have_stable_order_and_labels() {
        assert_eq!(ContextSourceKind::ALL.len(), 6);
        let mut ranks: Vec<u8> = ContextSourceKind::ALL.iter().map(|k| k.rank()).collect();
        ranks.sort_unstable();
        assert_eq!(ranks, vec![0, 1, 2, 3, 4, 5], "次序必须是从 0 起的全排列");
        // 指令 > 事实 > 记忆 > 历史 > 原始消息 > Relay
        assert!(ContextSourceKind::ProjectInstructions.rank() < ContextSourceKind::ProjectKnowledge.rank());
        assert!(ContextSourceKind::ProjectKnowledge.rank() < ContextSourceKind::ProjectMemory.rank());
        assert!(ContextSourceKind::ProjectMemory.rank() < ContextSourceKind::SessionHistory.rank());
        assert!(ContextSourceKind::SessionHistory.rank() < ContextSourceKind::OriginalMessage.rank());
        assert!(
            ContextSourceKind::OriginalMessage.rank() < ContextSourceKind::ThreadRelay.rank()
        );
        let mut labels: Vec<&str> = ContextSourceKind::ALL.iter().map(|k| k.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 6, "标签必须互不相同");
        // wire 名固定。
        assert_eq!(
            serde_json::to_string(&ContextSourceKind::ProjectKnowledge).expect("encode"),
            "\"project_knowledge\""
        );
    }

    /// registry：注册 / 取回 / 重复 id 拒绝。
    #[test]
    fn registry_registers_and_rejects_duplicates() {
        let mut reg = ProjectRegistry::new();
        assert!(reg.is_empty());
        reg.register(spec("proj-a", "/w/a", &["AGENTS.md"], &["docs/arch.md"]))
            .expect("register");
        assert_eq!(reg.len(), 1);
        assert!(!reg.is_empty());
        assert_eq!(reg.get("proj-a").expect("get").workspace_root, "/w/a");
        assert!(reg.get("nope").is_none());
        assert_eq!(
            reg.register(spec("proj-a", "/w/b", &[], &[]))
                .expect_err("dup"),
            ContextError::DuplicateProject("proj-a".into())
        );
        assert_eq!(reg.len(), 1, "重复注册不得改动已有条目");
    }

    /// ProjectSpec 构造校验：空字段 / 绝对路径 / `..` / 重复声明。
    #[test]
    fn project_spec_validation() {
        assert_eq!(
            ProjectSpec::new(" ", "/w", vec![], vec![]).expect_err("empty id"),
            ContextError::EmptyField("project_id")
        );
        assert_eq!(
            ProjectSpec::new("p", " ", vec![], vec![]).expect_err("empty root"),
            ContextError::EmptyField("workspace_root")
        );
        assert_eq!(
            ProjectSpec::new("p", "/w", vec!["/etc/passwd".into()], vec![]).expect_err("abs"),
            ContextError::AbsolutePath
        );
        assert_eq!(
            ProjectSpec::new("p", "/w", vec![], vec!["../other/secret.md".into()])
                .expect_err("escape"),
            ContextError::PathEscape
        );
        assert_eq!(
            ProjectSpec::new("p", "/w", vec![" ".into()], vec![]).expect_err("blank path"),
            ContextError::EmptyField("declared path")
        );
        assert_eq!(
            ProjectSpec::new("p", "/w", vec!["a.md".into(), "a.md".into()], vec![])
                .expect_err("dup instruction"),
            ContextError::DuplicateDeclaration
        );
        assert_eq!(
            ProjectSpec::new("p", "/w", vec![], vec!["k.md".into(), "k.md".into()])
                .expect_err("dup knowledge"),
            ContextError::DuplicateDeclaration
        );
        ProjectSpec::new("p", "/w", vec!["AGENTS.md".into()], vec!["docs/a.md".into()])
            .expect("valid");
    }

    /// 声明过的 instructions / knowledge 才放行。
    #[test]
    fn declared_paths_are_admitted() {
        let mut reg = ProjectRegistry::new();
        reg.register(spec("proj-a", "/w/a", &["AGENTS.md"], &["docs/arch.md"]))
            .expect("register");
        reg.resolve("proj-a", ContextSourceKind::ProjectInstructions, "AGENTS.md")
            .expect("declared instruction");
        reg.resolve("proj-a", ContextSourceKind::ProjectKnowledge, "docs/arch.md")
            .expect("declared knowledge");
    }

    /// 声明路径带首尾空白 ⇒ 归一化后存（校验与保存同一份值，不是两处算）。
    #[test]
    fn declared_paths_are_trimmed_before_storage() {
        let mut reg = ProjectRegistry::new();
        reg.register(spec("proj-a", "/w/a", &["  AGENTS.md  "], &[" docs/arch.md "]))
            .expect("register");
        // 校验用 trim 后的值 ⇒ 存的也是 trim 后的值 ⇒ resolve 命中。
        reg.resolve("proj-a", ContextSourceKind::ProjectInstructions, "AGENTS.md")
            .expect("trimmed instruction resolves");
        reg.resolve("proj-a", ContextSourceKind::ProjectKnowledge, "docs/arch.md")
            .expect("trimmed knowledge resolves");
        assert_eq!(reg.get("proj-a").expect("spec").instructions, vec!["AGENTS.md"]);
    }

    /// ADR-103 §1 ③：文件存在于 Workspace 中**不自动**成为 knowledge ⇒ 未声明即拒绝。
    #[test]
    fn undeclared_path_in_workspace_is_not_knowledge() {
        let mut reg = ProjectRegistry::new();
        reg.register(spec("proj-a", "/w/a", &["AGENTS.md"], &["docs/arch.md"]))
            .expect("register");
        assert_eq!(
            reg.resolve("proj-a", ContextSourceKind::ProjectKnowledge, "README.md"),
            Err(KnowledgeDenial::NotDeclared)
        );
        // 声明在 instructions 的路径不算 knowledge（两类声明不互通）。
        assert_eq!(
            reg.resolve("proj-a", ContextSourceKind::ProjectKnowledge, "AGENTS.md"),
            Err(KnowledgeDenial::NotDeclared)
        );
        assert_eq!(
            reg.resolve("proj-a", ContextSourceKind::ProjectInstructions, "docs/arch.md"),
            Err(KnowledgeDenial::NotDeclared)
        );
    }

    /// AC-9 相邻负例：别家声明的路径 ⇒ 跨 Project 拒绝，并指名归属（不泄漏内容）。
    #[test]
    fn cross_project_knowledge_is_denied_with_owner() {
        let mut reg = ProjectRegistry::new();
        reg.register(spec("proj-a", "/w/a", &["AGENTS.md"], &["docs/arch.md"]))
            .expect("register a");
        reg.register(spec("proj-b", "/w/b", &["AGENTS.md"], &["docs/arch.md"]))
            .expect("register b");
        reg.register(spec("proj-c", "/w/c", &[], &[])).expect("register c");

        // a 与 b 各自声明了同名路径 ⇒ 各自放行（声明面按项目隔离，不是全局白名单）。
        reg.resolve("proj-a", ContextSourceKind::ProjectKnowledge, "docs/arch.md")
            .expect("a owns it");
        reg.resolve("proj-b", ContextSourceKind::ProjectKnowledge, "docs/arch.md")
            .expect("b owns it");

        // 只有 a 声明过的路径，b 读 ⇒ CrossProject 指名 a。
        let mut reg2 = ProjectRegistry::new();
        reg2.register(spec("proj-a", "/w/a", &[], &["docs/only-a.md"]))
            .expect("register a");
        reg2.register(spec("proj-b", "/w/b", &[], &[]))
            .expect("register b");
        assert_eq!(
            reg2.resolve("proj-b", ContextSourceKind::ProjectKnowledge, "docs/only-a.md"),
            Err(KnowledgeDenial::CrossProject {
                owner: "proj-a".into()
            })
        );
        // 多别家声明时按 project_id 排序取首个（确定性）。
        reg2.register(spec("proj-0", "/w/0", &[], &["docs/only-a.md".into()]))
            .expect("register 0");
        assert_eq!(
            reg2.resolve("proj-b", ContextSourceKind::ProjectKnowledge, "docs/only-a.md"),
            Err(KnowledgeDenial::CrossProject {
                owner: "proj-0".into()
            }),
            "归属报告必须确定（按 project_id 排序）"
        );
    }

    /// 未知项目 / 非法路径（绝对 / `..` / 空）⇒ 明确拒绝。
    #[test]
    fn unknown_project_and_invalid_paths_are_denied() {
        let mut reg = ProjectRegistry::new();
        reg.register(spec("proj-a", "/w/a", &["AGENTS.md"], &[]))
            .expect("register");
        assert_eq!(
            reg.resolve("nope", ContextSourceKind::ProjectKnowledge, "x.md"),
            Err(KnowledgeDenial::UnknownProject)
        );
        for bad in ["/etc/passwd", "../x.md", "", "  "] {
            assert_eq!(
                reg.resolve("proj-a", ContextSourceKind::ProjectKnowledge, bad),
                Err(KnowledgeDenial::InvalidPath),
                "{bad:?}"
            );
        }
    }

    /// 非声明类来源不走声明边界（`KindNotDeclarable`）。
    #[test]
    fn non_declarable_kinds_are_rejected_by_the_declaration_boundary() {
        let mut reg = ProjectRegistry::new();
        reg.register(spec("proj-a", "/w/a", &["AGENTS.md"], &[]))
            .expect("register");
        for kind in [
            ContextSourceKind::ProjectMemory,
            ContextSourceKind::SessionHistory,
            ContextSourceKind::OriginalMessage,
            ContextSourceKind::ThreadRelay,
        ] {
            assert_eq!(
                reg.resolve_declarable("proj-a", kind, "AGENTS.md"),
                Err(ContextError::KindNotDeclarable),
                "{kind:?}"
            );
        }
        reg.resolve_declarable("proj-a", ContextSourceKind::ProjectInstructions, "AGENTS.md")
            .expect("declarable kind ok");
        // 声明边界拒绝经 ContextError::KnowledgeDenied 透出。
        assert_eq!(
            reg.resolve_declarable("proj-a", ContextSourceKind::ProjectKnowledge, "AGENTS.md"),
            Err(ContextError::KnowledgeDenied(KnowledgeDenial::NotDeclared))
        );
    }

    /// ContextItem：空来源/空正文拒绝；版本 = 正文摘要，可复核。
    #[test]
    fn context_item_version_is_content_digest() {
        assert_eq!(
            ContextItem::new(ContextSourceKind::ProjectKnowledge, " ", "body", 1_000)
                .expect_err("empty id"),
            ContextError::EmptyField("source_id")
        );
        assert_eq!(
            ContextItem::new(ContextSourceKind::ProjectKnowledge, "docs/a.md", "  ", 1_000)
                .expect_err("empty content"),
            ContextError::EmptyField("content")
        );
        let a = item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "hello");
        let b = item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "hello");
        let c = item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "hello!");
        assert_eq!(a.source_version, b.source_version, "同文同版本");
        assert_ne!(a.source_version, c.source_version, "异文异版本");
        assert_eq!(a.source_version, sha256_hex("hello"), "版本就是正文摘要");
        assert!(a.version_matches_content());
        // 改正文不改版本 ⇒ 复核失败（防来源/版本被改）。
        let mut tampered = a.clone();
        tampered.content = "tampered".into();
        assert!(!tampered.version_matches_content());
    }

    /// 计划：按 (rank, source_id) 确定性排序，与输入顺序无关。
    #[test]
    fn plan_orders_by_rank_then_source_id() {
        let items = vec![
            item(ContextSourceKind::ThreadRelay, "relay:r2", "relay body"),
            item(ContextSourceKind::ProjectKnowledge, "docs/b.md", "kb b"),
            item(ContextSourceKind::ProjectInstructions, "AGENTS.md", "rules"),
            item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "kb a"),
            item(ContextSourceKind::SessionHistory, "session:s1:3", "hist"),
        ];
        let plan = plan_context(items.clone(), 1_000_000).expect("plan");
        let order: Vec<(&str, &str)> = plan
            .items
            .iter()
            .map(|i| (i.kind.label(), i.source_id.as_str()))
            .collect();
        assert_eq!(
            order,
            vec![
                ("project-instructions", "AGENTS.md"),
                ("project-knowledge", "docs/a.md"),
                ("project-knowledge", "docs/b.md"),
                ("session-history", "session:s1:3"),
                ("thread-relay", "relay:r2"),
            ]
        );
        assert!(plan.dropped.is_empty());
        assert_eq!(
            plan.total_bytes,
            plan.items.iter().map(ContextItem::bytes).sum::<usize>()
        );
        // 输入顺序打乱 ⇒ 结果相同。
        let mut reversed = items;
        reversed.reverse();
        let plan2 = plan_context(reversed, 1_000_000).expect("plan");
        assert_eq!(plan.items, plan2.items, "排序必须与输入顺序无关");
    }

    /// 超预算：从最低优先级开始整项丢弃，更高优先级不得被低优先级插队。
    #[test]
    fn over_budget_drops_lowest_priority_first() {
        let items = vec![
            item(ContextSourceKind::ProjectInstructions, "AGENTS.md", "12345"), // 5
            item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "12345"),    // 5
            item(ContextSourceKind::ThreadRelay, "relay:r1", "12345"),          // 5
        ];
        // 预算 12：指令(5)+知识(5)=10 进；Relay 5 装不下（10+5>12）⇒ 丢。
        let plan = plan_context(items.clone(), 12).expect("plan");
        assert_eq!(plan.items.len(), 2);
        assert_eq!(plan.dropped.len(), 1);
        assert_eq!(plan.dropped[0].kind, ContextSourceKind::ThreadRelay);
        assert_eq!(plan.total_bytes, 10);
        assert_eq!(plan.oversized, None, "不是单条独超，不得标 oversized");

        // 预算 6：只进指令；知识与 Relay 都丢（更低优先级不得越过）。
        let plan = plan_context(items.clone(), 6).expect("plan");
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].kind, ContextSourceKind::ProjectInstructions);
        assert_eq!(plan.dropped.len(), 2);
        assert_eq!(plan.oversized, None);

        // 预算 2：第一条（5 字节）就装不下 ⇒ 裁定 #3：保留整条 + 标记 oversized，
        // 其余全丢（渲染层就地截断，不静默）。
        let plan = plan_context(items, 2).expect("plan");
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].source_id, "AGENTS.md");
        assert_eq!(plan.dropped.len(), 2);
        assert_eq!(plan.oversized.as_deref(), Some("AGENTS.md"));
        assert_eq!(plan.total_bytes, 5, "total 记保留项原字节");
        assert!(plan.view().contains("oversized"), "{}", plan.view());
    }

    /// 同类之内按 level 降序（越内层越优先），再按 source_id 升序（确定性）。
    #[test]
    fn same_kind_orders_by_level_desc_then_source_id() {
        let items = vec![
            item(ContextSourceKind::ProjectInstructions, "repo/AGENTS.md", "outer")
                .at_level(0),
            item(ContextSourceKind::ProjectInstructions, "repo/sub/AGENTS.md", "inner")
                .at_level(2),
            item(ContextSourceKind::ProjectInstructions, "repo/mid/AGENTS.md", "mid")
                .at_level(1),
            item(ContextSourceKind::ProjectInstructions, "repo/sub/b/AGENTS.md", "b")
                .at_level(2),
        ];
        let plan = plan_context(items, 1_000_000).expect("plan");
        let order: Vec<&str> = plan.items.iter().map(|i| i.source_id.as_str()).collect();
        assert_eq!(
            order,
            vec![
                "repo/sub/AGENTS.md",
                "repo/sub/b/AGENTS.md",
                "repo/mid/AGENTS.md",
                "repo/AGENTS.md",
            ],
            "level 大者优先；同 level 按 source_id 升序"
        );
    }

    /// 独超预算的项若在预算耗尽后才出现（已有装入项）⇒ 不标 oversized，按普通丢弃。
    #[test]
    fn oversized_only_applies_to_the_first_item() {
        let items = vec![
            item(ContextSourceKind::ProjectInstructions, "AGENTS.md", "12345"), // 5
            item(ContextSourceKind::ProjectKnowledge, "docs/big.md", &"x".repeat(100)), // 100
        ];
        let plan = plan_context(items, 20).expect("plan");
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.oversized, None, "已有装入项 ⇒ 不标 oversized");
        assert_eq!(plan.dropped.len(), 1);
        assert_eq!(plan.dropped[0].source_id, "docs/big.md");
    }

    /// 重复来源（同 kind 同 source_id）⇒ fail-closed。
    #[test]
    fn duplicate_source_is_rejected() {
        let items = vec![
            item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "one"),
            item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "two"),
        ];
        assert_eq!(
            plan_context(items, 1_000).expect_err("dup source"),
            ContextError::DuplicateSource("docs/a.md".into())
        );
        // 不同 kind 同名 source_id 不算重复。
        let items = vec![
            item(ContextSourceKind::ProjectKnowledge, "x.md", "one"),
            item(ContextSourceKind::ProjectInstructions, "x.md", "two"),
        ];
        plan_context(items, 1_000).expect("不同类别同 id 合法");

        // ★ 同 kind 同 source_id 但**不同 level** ⇒ 仍重复（level 是二级排序键，
        // 两者在排序后**不相邻**；相邻对判重会漏判）。
        let items = vec![
            item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "one").at_level(1),
            item(ContextSourceKind::ProjectKnowledge, "docs/b.md", "other").at_level(1),
            item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "two").at_level(0),
        ];
        assert_eq!(
            plan_context(items, 1_000).expect_err("不同 level 的重复也必须拒"),
            ContextError::DuplicateSource("docs/a.md".into()),
            "排序后两项不相邻，相邻对判重会漏"
        );
    }

    /// AC-8 的 `/view-prompt` 一致性：视图逐行对应注入项，不多不少；丢弃项可见。
    #[test]
    fn view_matches_assembly_one_to_one() {
        let items = vec![
            item(ContextSourceKind::ProjectInstructions, "AGENTS.md", "rules"),
            item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "kb"),
            item(ContextSourceKind::SessionHistory, "session:s1:3", "hist"),
            item(ContextSourceKind::ThreadRelay, "relay:r1", "1234567890"),
        ];
        let plan = plan_context(items, 1_000_000).expect("plan");
        // 实发文本（装配层拼给模型的那份）：逐项拼 provenance 行 + 正文。
        // 判据 ③ 要求实发文本**带 provenance**（不是只带正文）。
        let injected: String = plan
            .items
            .iter()
            .map(|i| {
                format!(
                    "[{ }] {} @ {} ({} bytes)\n### {}\n{}\n",
                    i.kind.label(),
                    i.source_id,
                    i.source_version,
                    i.bytes(),
                    i.source_id,
                    i.content
                )
            })
            .collect();
        assert!(plan.view_matches_assembly(&injected), "{}", plan.view());
        let v = plan.view();
        assert!(v.starts_with("context provenance: 4 item(s)"), "{v}");
        assert!(v.contains(&format!(
            "- [project-instructions] AGENTS.md @ {} (5 bytes)",
            sha256_hex("rules")
        )));
        assert!(!v.contains("dropped by budget"), "无丢弃时不出现该节");

        // 有丢弃 ⇒ 视图多一节，但仍与注入项一一对应（丢弃行不算注入行）。
        let plan = plan_context(
            vec![
                item(ContextSourceKind::ProjectInstructions, "AGENTS.md", "12345"),
                item(ContextSourceKind::ThreadRelay, "relay:r1", "12345"),
            ],
            6,
        )
        .expect("plan");
        // 实发文本带 provenance 行（与上面第一条同形）。
        let injected = format!(
            "[{}] AGENTS.md @ {} ({} bytes)\n### AGENTS.md\n12345\n",
            plan.items[0].kind.label(),
            plan.items[0].source_version,
            plan.items[0].bytes()
        );
        assert!(plan.view_matches_assembly(&injected), "{}", plan.view());
        assert!(plan.view().contains("dropped by budget: 1 item(s)"));
        assert!(plan.view().contains("- [thread-relay] relay:r1 (5 bytes)"));
        assert_eq!(
            plan.view().lines().filter(|l| l.starts_with("- [")).count(),
            2,
            "1 注入行 + 1 丢弃行"
        );

        // 判据非恒真：① 实发文本为空（视图列了、实际没发）⇒ 假；
        assert!(
            !plan.view_matches_assembly(""),
            "空实发文本必须判为不一致"
        );
        let truncated = "### AGENTS.md\n1234\n"; // 正文被截断 ⇒ 不再包含原正文
        assert!(!plan.view_matches_assembly(truncated), "正文被改 ⇒ 不同源");
        // ② 注入项被追加但计划没重算（视图少一行）⇒ 假。
        let mut broken = plan.clone();
        broken.items.push(item(
            ContextSourceKind::ProjectKnowledge,
            "ghost.md",
            "not in view",
        ));
        assert!(!broken.view_matches_assembly(""), "多一项但视图没变 ⇒ 不同源");
    }

    /// 版本复核：计划全体项版本与正文一致。
    #[test]
    fn plan_versions_are_verified() {
        let plan = plan_context(
            vec![
                item(ContextSourceKind::ProjectInstructions, "AGENTS.md", "rules"),
                item(ContextSourceKind::ProjectKnowledge, "docs/a.md", "kb"),
            ],
            1_000,
        )
        .expect("plan");
        assert!(plan.versions_verified());
        let mut tampered = plan.clone();
        tampered.items[0].content = "changed".into();
        assert!(!tampered.versions_verified());
    }

    /// 一条端到端判定链：registry 放行 → 构项 → 计划 → 视图与装配同源。
    #[test]
    fn registry_to_plan_end_to_end() {
        let mut reg = ProjectRegistry::new();
        reg.register(spec(
            "proj-a",
            "/w/a",
            &["AGENTS.md"],
            &["docs/arch.md"],
        ))
        .expect("register");
        let mut items = Vec::new();
        for path in ["AGENTS.md", "docs/arch.md"] {
            let kind = if path.ends_with("AGENTS.md") {
                ContextSourceKind::ProjectInstructions
            } else {
                ContextSourceKind::ProjectKnowledge
            };
            reg.resolve("proj-a", kind, path).expect("declared");
            items.push(item(kind, path, "body"));
        }
        // 未声明路径不进入计划（边界在进入之前就拦）。
        assert_eq!(
            reg.resolve("proj-a", ContextSourceKind::ProjectKnowledge, "src/main.rs"),
            Err(KnowledgeDenial::NotDeclared)
        );
        let plan = plan_context(items, 1_000).expect("plan");
        assert_eq!(plan.items.len(), 2);
        let injected: String = plan
            .items
            .iter()
            .map(|i| {
                format!(
                    "[{}] {} @ {} ({} bytes)\n### {}\n{}\n",
                    i.kind.label(),
                    i.source_id,
                    i.source_version,
                    i.bytes(),
                    i.source_id,
                    i.content
                )
            })
            .collect();
        assert!(plan.view_matches_assembly(&injected), "{}", plan.view());
        assert!(plan.versions_verified());
    }

    /// 错误的 Display 全覆盖（诊断可读）。
    #[test]
    fn context_error_display_covers_all_variants() {
        for err in [
            ContextError::EmptyField("source_id"),
            ContextError::DuplicateDeclaration,
            ContextError::DuplicateProject("p".into()),
            ContextError::DuplicateSource("s".into()),
            ContextError::AbsolutePath,
            ContextError::PathEscape,
            ContextError::KindNotDeclarable,
            ContextError::KnowledgeDenied(KnowledgeDenial::NotDeclared),
        ] {
            assert!(err.to_string().starts_with("context:"), "{err:?}");
        }
        for d in [
            KnowledgeDenial::UnknownProject,
            KnowledgeDenial::InvalidPath,
            KnowledgeDenial::NotDeclared,
            KnowledgeDenial::CrossProject { owner: "a".into() },
        ] {
            assert!(d.to_string().starts_with("context:"), "{d:?}");
        }
        let _: &dyn std::error::Error = &ContextError::AbsolutePath;
    }
}
