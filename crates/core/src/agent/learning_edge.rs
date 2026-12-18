//! #208 M4（G1）：学习边——run 结果蒸馏回注（约束库 + 蒸馏器）。
//!
//! 依据 Hanako 模式 6（两条回路）：循环让单元变好，图决定单元与顺序，
//! **学习边让之后每一轮都变好**。落点在 splitter brief（soxbot 语境 =
//! 系统 prompt 的注入段，splitter = 主 agent），不在 worker prompt。
//!
//! 设计要点（#208 §3）：
//! - **蒸馏是 Code Node**（判据机械 ⇒ 是代码）：只从**结构化** settle 五元组
//!   抽取，源无结构即丢弃不猜（AC-4b）；
//! - **注入点不进缓存前缀**（ModeNotice 先例，ADR-043 #184）：层 6 之前、
//!   `/view-prompt` 可见、黄金快照零破坏；
//! - **防膨胀**：配额 N=8（超出报错非截断，AC-4）+ 连续 miss 超限 K=3 自动
//!   淘汰（AC-3，学习边自己的学习边）；
//! - **全链可审计**：journal 事件 + `/logs` 命中史（AC-5）+ `/view-prompt`（AC-6）。

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// brief 约束区配额（超出 ⇒ 注入报错，非静默截断——AC-4）。
pub const CONSTRAINT_QUOTA: usize = 8;
/// 连续 miss 淘汰阈值（学习边自己的学习边——AC-3）。
pub const MISS_LIMIT: u32 = 3;
/// 单条约束文本上限（蒸馏产出纪律：一句，≤200 字符）。
pub const CONSTRAINT_MAX: usize = 200;

/// 约束适用的任务形态（何时适用；#208 §3.1）。
///
/// 匹配键取 settle 已有结构（#202 留痕的设计决定：不引入新语义分类）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPattern {
    /// 涉及的工具名（如 `delegate` / `bash`；空 = 任意）。
    pub tool: String,
}

impl TaskPattern {
    /// 是否匹配一次工具调用。
    #[must_use]
    pub fn matches(&self, tool: &str) -> bool {
        self.tool.is_empty() || self.tool == tool
    }
}

/// 一条学习到的约束（#208 §3.1；全字段可序列化，持久化于
/// `<soxbot_home>/constraints.json`——跨会话存续，但不进 git 仓库）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnedConstraint {
    /// 稳定 id（`lc-` + 12 位 hash；同源去重键）。
    pub id: String,
    /// 任务形态（何时适用）。
    pub pattern: TaskPattern,
    /// 约正性指令，一句（≤[`CONSTRAINT_MAX`] 字符）。
    pub text: String,
    /// 源五元组引用（G3 联动，AC-6b：可追溯）。
    pub source_verdict: String,
    /// 连续未命中计数（衰减载体；超 [`MISS_LIMIT`] ⇒ 淘汰）。
    pub consecutive_misses: u32,
    /// 命中次数（`/logs` 命中史读数；同源再蒸馏 ⇒ 强化）。
    pub hits: u32,
    /// 创建/最近强化时间戳（ms）。
    pub born_ms: u64,
}

impl LearnedConstraint {
    /// `/logs` 单行命中史（AC-5 数据基础；稳定格式供测试双消费）。
    #[must_use]
    pub fn history_line(&self) -> String {
        format!(
            "{} [hits={} misses={} born={}ms] ({}): {}",
            self.id, self.hits, self.consecutive_misses, self.born_ms, self.pattern.tool, self.text
        )
    }
}

/// 约束生命周期动作（journal 事件载体；#208 §3.1 `ConstraintAction`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstraintAction {
    /// 新蒸馏入库（下一 run brief 生效）。
    Learned,
    /// 同源再蒸馏 ⇒ 强化既有约束（hits+1，miss 计数清零）。
    Reinforced,
    /// run 结算时约束被违反（`consecutive_misses += 1`）。
    Missed,
    /// 连续 miss 超限，自动移除（AC-3）。
    Expired,
}

impl ConstraintAction {
    /// journal 稳定串。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ConstraintAction::Learned => "learned",
            ConstraintAction::Reinforced => "reinforced",
            ConstraintAction::Missed => "missed",
            ConstraintAction::Expired => "expired",
        }
    }
}

/// 蒸馏产出（一次 settle 的机械抽取结果）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Distillation {
    /// 新约束（仅当可机械抽取时 Some）。
    pub constraint: Option<LearnedConstraint>,
    /// 丢弃原因（AC-4b：源无结构即丢弃，journal 记录）。
    pub discard_reason: Option<&'static str>,
}

/// 蒸馏失败/丢弃的机器可读原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscardReason {
    /// 源五元组无结构（REASON 为空——前置失败 Err 臂 attempt=0）。
    UnstructuredSource,
}

impl DiscardReason {
    /// journal 稳定串。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DiscardReason::UnstructuredSource => "unstructured-source",
        }
    }
}

/// 约束库错误（fail-loud 家族）。
#[derive(Debug)]
pub enum ConstraintError {
    /// 文件 IO 失败。
    Io {
        path: PathBuf,
        op: &'static str,
        source: String,
    },
    /// 存量文件损坏（不静默清空）。
    Corrupt { path: PathBuf, source: String },
    /// 配额满（AC-4：报错非截断）。
    QuotaExceeded { quota: usize },
}

impl fmt::Display for ConstraintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConstraintError::Io { path, op, source } => {
                write!(
                    f,
                    "constraint store {op} failed at {}: {source}",
                    path.display()
                )
            }
            ConstraintError::Corrupt { path, source } => {
                write!(
                    f,
                    "constraint store corrupt at {}: {source}",
                    path.display()
                )
            }
            ConstraintError::QuotaExceeded { quota } => {
                write!(
                    f,
                    "constraint quota exceeded ({quota}); consolidate or clear via /logs review"
                )
            }
        }
    }
}

impl std::error::Error for ConstraintError {}

/// 约束库（持久化于 `<soxbot_home>/constraints.json`；JSON 单文件，整存整取）。
///
/// 读失败 ⇒ 错误（损坏文件不静默清空——用户数据 fail-loud）；
/// 写失败 ⇒ 显式返回错误（fail-loud，不静默丢约束）。
#[derive(Debug)]
pub struct ConstraintStore {
    path: PathBuf,
    constraints: BTreeMap<String, LearnedConstraint>,
}

impl ConstraintStore {
    /// 打开（不存在 ⇒ 空库）。
    ///
    /// # Errors
    /// 存在但解析失败 ⇒ [`ConstraintError::Corrupt`]。
    pub fn open(path: PathBuf) -> Result<Self, ConstraintError> {
        let constraints = if path.exists() {
            let raw = std::fs::read_to_string(&path).map_err(|e| ConstraintError::Io {
                path: path.clone(),
                op: "read",
                source: e.to_string(),
            })?;
            let list: Vec<LearnedConstraint> =
                serde_json::from_str(&raw).map_err(|e| ConstraintError::Corrupt {
                    path: path.clone(),
                    source: e.to_string(),
                })?;
            let map: BTreeMap<String, LearnedConstraint> =
                list.into_iter().map(|c| (c.id.clone(), c)).collect();
            map
        } else {
            BTreeMap::new()
        };
        Ok(Self { path, constraints })
    }

    /// 内存库（测试用；`save` 为 no-op）。
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            path: PathBuf::new(),
            constraints: BTreeMap::new(),
        }
    }

    /// 约束数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.constraints.len()
    }

    /// 是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.constraints.is_empty()
    }

    /// 当前生效约束快照（brief 注入的候选集，按 id 序稳定）。
    #[must_use]
    pub fn active(&self) -> Vec<&LearnedConstraint> {
        self.constraints.values().collect()
    }

    /// `/logs` 命中史（AC-5；逐行稳定格式）。
    #[must_use]
    pub fn history(&self) -> String {
        if self.constraints.is_empty() {
            return "(no learned constraints)".to_string();
        }
        self.constraints
            .values()
            .map(LearnedConstraint::history_line)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// 蒸馏入库（同源去重：同 id 已有 ⇒ 强化 hits、清零 miss；配额满 ⇒ 报错）。
    ///
    /// # Errors
    /// 配额满（[`CONSTRAINT_QUOTA`]）⇒ [`ConstraintError::QuotaExceeded`]
    /// （AC-4：报错非截断）。
    pub fn learn(&mut self, c: LearnedConstraint) -> Result<ConstraintAction, ConstraintError> {
        if let Some(existing) = self.constraints.get_mut(&c.id) {
            existing.hits += 1;
            existing.consecutive_misses = 0;
            existing.born_ms = c.born_ms;
            return Ok(ConstraintAction::Reinforced);
        }
        if self.constraints.len() >= CONSTRAINT_QUOTA {
            return Err(ConstraintError::QuotaExceeded {
                quota: CONSTRAINT_QUOTA,
            });
        }
        self.constraints.insert(c.id.clone(), c);
        Ok(ConstraintAction::Learned)
    }

    /// 结算时判 miss（注入的约束被违反——AC-2）：`consecutive_misses += 1`；
    /// 连续超 [`MISS_LIMIT`] ⇒ 移除（AC-3）。
    #[must_use]
    pub fn miss(&mut self, id: &str) -> ConstraintAction {
        let Some(c) = self.constraints.get_mut(id) else {
            return ConstraintAction::Missed;
        };
        c.consecutive_misses += 1;
        if c.consecutive_misses >= MISS_LIMIT {
            self.constraints.remove(id);
            return ConstraintAction::Expired;
        }
        ConstraintAction::Missed
    }

    /// 结算时判定命中（机械判据，零模型输入——#209 L1）：
    ///
    /// - `Fail`/`Blocked` 且 `attempt >= 1` ⇒ 形态匹配的活跃约束记 **miss**
    ///   （约束未能阻止同形态复发）；
    /// - `Pass` ⇒ 形态匹配的活跃约束记 **hit**（`hits += 1`，衰减清零）。
    ///
    /// 返回 `(hit_ids, miss_outcomes)`：miss 项含 [`ConstraintAction::Expired`]
    /// （journal 落 `ConstraintExpired`，`/logs` 可见）。
    #[must_use]
    pub fn record_settle(
        &mut self,
        verdicts: &[crate::agent::verdict::UnitVerdict],
        tool: &str,
    ) -> (Vec<String>, Vec<(String, ConstraintAction)>) {
        use crate::agent::verdict::Verdict;
        let mut hits = Vec::new();
        let mut miss_outcomes = Vec::new();
        for v in verdicts {
            let matching: Vec<String> = self
                .constraints
                .values()
                .filter(|c| c.pattern.matches(tool))
                .map(|c| c.id.clone())
                .collect();
            match v.verdict {
                Verdict::Pass => {
                    for id in matching {
                        if let Some(c) = self.constraints.get_mut(&id) {
                            c.hits += 1;
                            c.consecutive_misses = 0;
                            hits.push(id);
                        }
                    }
                }
                Verdict::Fail | Verdict::Blocked => {
                    if v.attempt >= 1 {
                        for id in matching {
                            let action = self.miss(&id);
                            miss_outcomes.push((id, action));
                        }
                    }
                }
            }
        }
        (hits, miss_outcomes)
    }

    /// 按 id 移除（`/constraints` 审阅面的人工移除通道；M4 裁决留痕）。
    #[must_use]
    pub fn remove(&mut self, id: &str) -> bool {
        self.constraints.remove(id).is_some()
    }

    /// 改写文本（dream 复核通道的 `rewrite` 态；**保留原 id** —— D11/决策 3A）。
    ///
    /// 为什么不动 id：`constraint_id` 由 `(tool, text, unit)` 哈希得出，重算 id
    /// 会让同源再蒸馏产出一条**新 id 的重复约束**（占配额）。id 只当稳定标识。
    #[must_use]
    pub fn rewrite_text(&mut self, id: &str, text: &str) -> bool {
        let Some(c) = self.constraints.get_mut(id) else {
            return false;
        };
        c.text = text.to_string();
        true
    }

    /// 按 id 读一条（复核通道定位约束用；`None` = 已不存在）。
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&LearnedConstraint> {
        self.constraints.get(id)
    }

    /// 落盘（整存整取；内存库 no-op）。
    ///
    /// # Errors
    /// 序列化/写失败 ⇒ [`ConstraintError`]（fail-loud）。
    pub fn save(&self) -> Result<(), ConstraintError> {
        if self.path.as_os_str().is_empty() {
            return Ok(()); // 内存库不落盘
        }
        let list: Vec<&LearnedConstraint> = self.constraints.values().collect();
        let json = serde_json::to_string_pretty(&list).map_err(|e| ConstraintError::Io {
            path: self.path.clone(),
            op: "serialize",
            source: e.to_string(),
        })?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| ConstraintError::Io {
                path: dir.to_path_buf(),
                op: "mkdir",
                source: e.to_string(),
            })?;
        }
        std::fs::write(&self.path, json).map_err(|e| ConstraintError::Io {
            path: self.path.clone(),
            op: "write",
            source: e.to_string(),
        })?;
        Ok(())
    }

    /// 持久化路径（`/logs` 注记用；内存库为空路径）。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// 稳定 id 生成（`lc-` + 前 12 位 FNV-1a hash；同源 ⇒ 同 id，去重键）。
#[must_use]
pub fn constraint_id(pattern_tool: &str, text: &str, source: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut feed = |b: u8| {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    };
    for b in pattern_tool.as_bytes() {
        feed(*b);
    }
    feed(0);
    for b in text.as_bytes() {
        feed(*b);
    }
    feed(0);
    for b in source.as_bytes() {
        feed(*b);
    }
    format!("lc-{hash:012x}")
}

/// **蒸馏器（Code Node；#208 §3.2）**：从一次**失败**结算机械抽取约束。
///
/// 输入 = settle 五元组的结构化字段（pattern 取自实际工具调用，text 取
/// REASON 首句）；**不使用模型**、不做语义改写——源无结构即丢弃（AC-4b）。
///
/// 抽取规则（全机械，D 层测试钉死）：
/// 0. **只从失败单元学习**（`Fail` / `Blocked`）：`Pass` 无「哪里错了」的信号，
///    硬抽会产出无意义约束。★ 与 #208 §2 立案原文（「verdict=accepted 后蒸馏」）
///    的偏差已登记：代码侧 `Verdict` 只有 Pass/Fail/Blocked 三值（无 `accepted`），
///    且从成功结果逆向猜约束属生成式猜测，违反 Code Node 纪律。
/// 1. REASON 首行非空（settle 已保证非空合成）⇒ 作约束主体（截断至 200 字符）；
/// 2. REASON 为空（防御：`from_settlement` 之外的构造路径）⇒ 丢弃
///    （`unstructured-source`，AC-4b）。
#[must_use]
pub fn distill(verdict: &crate::agent::verdict::UnitVerdict, tool: &str) -> Distillation {
    use crate::agent::verdict::Verdict;
    if verdict.verdict == Verdict::Pass {
        return Distillation {
            constraint: None,
            discard_reason: None,
        };
    }
    let reason = verdict.reason.trim();
    if reason.is_empty() {
        return Distillation {
            constraint: None,
            discard_reason: Some(DiscardReason::UnstructuredSource.as_str()),
        };
    }
    let text = crate::agent::verdict::clamp_str(reason, CONSTRAINT_MAX);
    let constraint = LearnedConstraint {
        id: constraint_id(tool, &text, &verdict.unit),
        pattern: TaskPattern {
            tool: tool.to_string(),
        },
        text,
        source_verdict: format!(
            "unit={} verdict={} attempt={}",
            verdict.unit,
            verdict.verdict.as_str(),
            verdict.attempt
        ),
        consecutive_misses: 0,
        hits: 0,
        born_ms: now_ms(),
    };
    Distillation {
        constraint: Some(constraint),
        discard_reason: None,
    }
}

/// 当前毫秒时间戳（UNIX epoch；时钟异常 ⇒ 0，不影响正确性只影响排序显示）。
#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// **学习边 sink 的产出**（sink 内部处理后返回的事件列表；由 core settle 点
/// 统一派发 journal 事件——sink 闭包保持 `Fn` 形态，不捕获 `on_event`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstraintEvent {
    /// journal 事件 id 面（约束 id；丢弃面为单元 id）。
    pub id: String,
    /// 动作稳定串（`learned` / `reinforced` / `discarded` / `learn-failed`）。
    pub action: String,
    /// 丢弃/失败原因（AC-4b journal 记录）。
    pub reason: String,
}

/// **学习边 sink**（run → 约束库的解耦缝；#208 §3.2 回路的入口）。
///
/// core 的 delegate settle 点在结算后调用 [`ConstraintSink`]；实现方（runtime）
/// 负责：蒸馏 → learn/miss → 落盘，并返回待派发事件（core 统一 `on_event`）。
///
/// 形态选 `Fn`（非 `FnMut`）：与 `steer_source` 同款——core 侧持 `&dyn Fn` 不引入
/// 可变借用的生命周期纠缠；实现方内部用 `RefCell` 承载状态。
pub type ConstraintSink<'a> =
    dyn Fn(&[crate::agent::verdict::UnitVerdict], &str) -> Vec<ConstraintEvent> + 'a;

/// 约束区渲染（brief 注入段；稳定格式供 `/view-prompt` 与测试双消费）。
///
/// 格式（英文段——prompt 段全英文纪律；#203 先例）：
/// ```text
/// # Learned constraints (from past failed runs; obey unless outdated)
/// - lc-... (tool=delegate): ...
/// ```
///
/// 空集 ⇒ 空串（无注入段，前缀字节零影响）。
#[must_use]
pub fn constraints_section(cs: &[&LearnedConstraint]) -> String {
    if cs.is_empty() {
        return String::new();
    }
    let mut out =
        String::from("# Learned constraints (from past failed runs; obey unless outdated)\n");
    for c in cs {
        out.push_str(&format!(
            "- {} (tool={}): {}\n",
            c.id, c.pattern.tool, c.text
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    /// TC-L1-1：Fail 且 attempt≥1 ⇒ 形态匹配约束记 miss；连续 MISS_LIMIT ⇒ Expired。
    #[test]
    fn t_l1_fail_settle_misses_matching_constraint_then_expires() {
        let mut store = ConstraintStore::in_memory();
        let v = fail_verdict("always check encoding before parse");
        let c = distill(&v, "delegate").constraint.expect("distills");
        store.learn(c).expect("learn");
        // 前两次 miss：Missed
        for i in 1..=2 {
            let (hits, misses) = store.record_settle(&[fail_verdict("encoding again")], "delegate");
            assert!(hits.is_empty());
            assert_eq!(misses.len(), 1);
            assert_eq!(misses[0].1, ConstraintAction::Missed, "round {i}");
        }
        // 第三次：Expired（淘汰）
        let (hits, misses) = store.record_settle(&[fail_verdict("encoding again")], "delegate");
        assert!(hits.is_empty());
        assert_eq!(misses[0].1, ConstraintAction::Expired);
        assert!(
            store.is_empty(),
            "constraint removed after K consecutive misses"
        );
    }

    /// TC-L1-2：Pass ⇒ 形态匹配约束记 hit（衰减清零），不 miss。
    #[test]
    fn t_l1_pass_settle_hits_matching_constraint() {
        let mut store = ConstraintStore::in_memory();
        let v = fail_verdict("check encoding before parse");
        let c = distill(&v, "delegate").constraint.expect("distills");
        store.learn(c).expect("learn");
        let cid = store.active()[0].id.clone();
        store.miss(&cid); // 先记 1 次 miss
        let pass =
            UnitVerdict::from_settlement("sub-1".into(), true, StopReason::Completed, "ok", 1);
        let (hits, misses) = store.record_settle(&[pass], "delegate");
        assert_eq!(hits.len(), 1);
        assert!(misses.is_empty());
        let c0 = store.active()[0].clone();
        assert_eq!(c0.hits, 1);
        assert_eq!(c0.consecutive_misses, 0, "pass resets decay");
    }

    /// TC-L1-3：attempt=0 的失败不判 miss（首轮失败非约束复发）。
    #[test]
    fn t_l1_attempt0_failure_not_counted() {
        let mut store = ConstraintStore::in_memory();
        let c = distill(&fail_verdict("check encoding"), "delegate")
            .constraint
            .expect("distills");
        store.learn(c).expect("learn");
        let first =
            UnitVerdict::from_settlement("sub-1".into(), false, StopReason::Error, "encoding", 0);
        let (hits, misses) = store.record_settle(&[first], "delegate");
        assert!(hits.is_empty());
        assert!(
            misses.is_empty(),
            "attempt=0 failure is not a repeat violation"
        );
    }

    /// TC-L1-4：形态不匹配（tool 不同）不记 miss。
    #[test]
    fn t_l1_tool_mismatch_not_counted() {
        let mut store = ConstraintStore::in_memory();
        let c = distill(&fail_verdict("check encoding"), "delegate")
            .constraint
            .expect("distills");
        store.learn(c).expect("learn");
        let (hits, misses) = store.record_settle(&[fail_verdict("encoding")], "bash");
        assert!(hits.is_empty());
        assert!(misses.is_empty(), "pattern.tool mismatch ⇒ no miss");
    }

    /// TC-L1-5：Blocked 与 Fail 同判 miss（同属失败结算）。
    #[test]
    fn t_l1_blocked_settle_misses() {
        let mut store = ConstraintStore::in_memory();
        let c = distill(&fail_verdict("check encoding"), "delegate")
            .constraint
            .expect("distills");
        store.learn(c).expect("learn");
        let blocked =
            UnitVerdict::from_settlement("sub-1".into(), false, StopReason::Aborted, "blocked", 2);
        let (_, misses) = store.record_settle(&[blocked], "delegate");
        assert_eq!(misses.len(), 1);
        assert_eq!(misses[0].1, ConstraintAction::Missed);
    }

    use super::*;
    use crate::agent::report::StopReason;
    use crate::agent::verdict::{UnitVerdict, Verdict};

    fn fail_verdict(reason: &str) -> UnitVerdict {
        UnitVerdict::from_settlement("sub-1".into(), false, StopReason::Error, reason, 1)
    }

    /// TC-1-1：accepted（Pass）不蒸馏——学习边只从失败单元学习。
    #[test]
    fn t1_pass_settlement_yields_no_constraint() {
        let v =
            UnitVerdict::from_settlement("sub-1".into(), true, StopReason::Completed, "done", 1);
        let d = distill(&v, "delegate");
        assert!(d.constraint.is_none());
    }

    /// AC-4b：无结构源（空 reason）⇒ 丢弃并带机器可读原因。
    #[test]
    fn t2_unstructured_source_discarded_with_reason() {
        let mut v = fail_verdict("x");
        v.reason.clear();
        let d = distill(&v, "delegate");
        assert!(d.constraint.is_none());
        assert_eq!(d.discard_reason, Some("unstructured-source"));
    }

    /// TC-1-1/TC-1-2：失败结算 ⇒ 约束产出，源引用可追溯（AC-6b）。
    #[test]
    fn t3_fail_distills_constraint_with_source_ref() {
        let v = fail_verdict("first line\nsecond line");
        let d = distill(&v, "delegate");
        let c = d.constraint.expect("constraint");
        assert!(c.id.starts_with("lc-"));
        assert_eq!(c.pattern.tool, "delegate");
        assert_eq!(c.text, "first line");
        assert!(c.source_verdict.contains("unit=sub-1"));
        assert!(c.source_verdict.contains("verdict=fail"));
        assert!(c.source_verdict.contains("attempt=1"));
    }

    /// 同源（同 tool+text+unit）⇒ 同 id（去重键稳定）。
    #[test]
    fn t4_same_source_same_id() {
        let v = fail_verdict("boom");
        let a = distill(&v, "delegate").constraint.unwrap();
        let b = distill(&v, "delegate").constraint.unwrap();
        assert_eq!(a.id, b.id);
    }

    /// CJK 截断安全（与 verdict::clamp 同纪律）。
    #[test]
    fn t5_cjk_text_clamped_char_safe() {
        let zh = "证".repeat(CONSTRAINT_MAX + 50);
        let v = fail_verdict(&zh);
        let c = distill(&v, "delegate").constraint.unwrap();
        assert!(c.text.chars().count() <= CONSTRAINT_MAX + " [truncated]".len());
    }

    /// learn + 去重强化（同 id ⇒ Reinforced，hits 增长，miss 清零）。
    #[test]
    fn t6_learn_dedup_reinforces() {
        let mut store = ConstraintStore::in_memory();
        let v = fail_verdict("boom");
        let c = distill(&v, "delegate").constraint.unwrap();
        assert_eq!(store.learn(c.clone()).unwrap(), ConstraintAction::Learned);
        let mut again = c.clone();
        again.consecutive_misses = 2;
        again.born_ms += 100;
        assert_eq!(store.learn(again).unwrap(), ConstraintAction::Reinforced);
        assert_eq!(store.len(), 1);
        let got = store.active().pop().unwrap().clone();
        assert_eq!(got.hits, 1);
        assert_eq!(got.consecutive_misses, 0);
    }

    /// AC-4：配额满 ⇒ 报错（非静默截断）。
    #[test]
    fn t7_quota_full_errors_not_truncates() {
        let mut store = ConstraintStore::in_memory();
        for i in 0..CONSTRAINT_QUOTA {
            let v = fail_verdict(&format!("distinct failure {i}"));
            let c = distill(&v, "delegate").constraint.unwrap();
            store.learn(c).unwrap();
        }
        assert_eq!(store.len(), CONSTRAINT_QUOTA);
        let v = fail_verdict("yet another distinct failure");
        let c = distill(&v, "delegate").constraint.unwrap();
        let err = store.learn(c).unwrap_err();
        assert!(matches!(err, ConstraintError::QuotaExceeded { quota: 8 }));
        assert!(err.to_string().contains("quota exceeded"));
    }

    /// AC-3：连续 miss ≥ MISS_LIMIT ⇒ Expired（从库移除）。
    #[test]
    fn t8_miss_decay_expires() {
        let mut store = ConstraintStore::in_memory();
        let v = fail_verdict("boom");
        let c = distill(&v, "delegate").constraint.unwrap();
        let id = c.id.clone();
        store.learn(c).unwrap();
        assert_eq!(store.miss(&id), ConstraintAction::Missed);
        assert_eq!(store.miss(&id), ConstraintAction::Missed);
        assert_eq!(store.miss(&id), ConstraintAction::Expired);
        assert!(store.is_empty(), "超限后必须移除");
        // 未知 id ⇒ 记 Missed（防御），不 panic。
        assert_eq!(store.miss(&id), ConstraintAction::Missed);
    }

    /// AC-1：约束区渲染——含 id/pattern/text；空集 ⇒ 空串。
    #[test]
    fn t9_section_render_and_empty() {
        assert_eq!(constraints_section(&[]), "");
        let v = fail_verdict("boom");
        let c = distill(&v, "delegate").constraint.unwrap();
        let sec = constraints_section(&[&c]);
        assert!(sec.starts_with("# Learned constraints"));
        assert!(sec.contains(&c.id));
        assert!(sec.contains("tool=delegate"));
        assert!(sec.contains("boom"));
    }

    /// AC-5：`/logs` 命中史行稳定格式。
    #[test]
    fn t10_history_line_format() {
        let v = fail_verdict("boom");
        let c = distill(&v, "delegate").constraint.unwrap();
        let line = c.history_line();
        assert!(line.starts_with(&c.id));
        assert!(line.contains("hits=0"));
        assert!(line.contains("misses=0"));
        assert!(line.contains("(delegate): boom"));
    }

    /// 持久化 round-trip：save → open ⇒ 同内容（AC-4 之外的完整性）。
    #[test]
    fn t11_store_roundtrip() {
        let dir = std::env::temp_dir().join(format!("lc-test-{}", std::process::id()));
        let path = dir.join("constraints.json");
        let _ = std::fs::remove_file(&path);
        {
            let mut store = ConstraintStore::open(path.clone()).unwrap();
            let v = fail_verdict("persist me");
            store
                .learn(distill(&v, "delegate").constraint.unwrap())
                .unwrap();
            store.save().unwrap();
        }
        {
            let store = ConstraintStore::open(path.clone()).unwrap();
            assert_eq!(store.len(), 1);
            let c = store.active().pop().unwrap().clone();
            assert_eq!(c.text, "persist me");
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    /// 损坏文件 ⇒ Corrupt（fail-loud，不静默清空）。
    #[test]
    fn t12_corrupt_store_fails_loud() {
        let dir = std::env::temp_dir().join(format!("lc-bad-{}", std::process::id()));
        let path = dir.join("constraints.json");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(&path, "not json").unwrap();
        let err = ConstraintStore::open(path.clone()).unwrap_err();
        assert!(matches!(err, ConstraintError::Corrupt { .. }));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    /// TaskPattern 匹配：空 tool = 任意；否则精确匹配。
    #[test]
    fn t13_pattern_matching() {
        assert!(
            TaskPattern {
                tool: String::new()
            }
            .matches("bash")
        );
        assert!(
            TaskPattern {
                tool: "bash".into()
            }
            .matches("bash")
        );
        assert!(
            !TaskPattern {
                tool: "bash".into()
            }
            .matches("delegate")
        );
    }

    /// `remove`：存在 ⇒ true 且移除；不存在 ⇒ false（`/constraints` 人工移除通道）。
    #[test]
    fn t14_remove_reports_presence() {
        let mut store = ConstraintStore::in_memory();
        let v = fail_verdict("boom");
        let c = distill(&v, "delegate").constraint.unwrap();
        store.learn(c.clone()).unwrap();
        assert!(store.remove(&c.id), "存在的 id ⇒ true");
        assert!(store.is_empty());
        assert!(!store.remove(&c.id), "已移除的 id ⇒ false");
    }

    /// `save` 到不存在目录 ⇒ 自动建目录（mkdir 语义）；多约束渲染序稳定（id 序）。
    #[test]
    fn t15_save_creates_dirs_and_section_multi() {
        let dir = std::env::temp_dir().join(format!("lc-deep-{}", std::process::id()));
        let path = dir.join("a/b/constraints.json");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let mut store = ConstraintStore::open(path.clone()).unwrap();
            for i in 0..3 {
                let v = fail_verdict(&format!("failure {i}"));
                store
                    .learn(distill(&v, "delegate").constraint.unwrap())
                    .unwrap();
            }
            store.save().unwrap();
        }
        assert!(path.exists(), "嵌套目录自动创建");
        let store = ConstraintStore::open(path).unwrap();
        assert_eq!(store.len(), 3);
        let sec = constraints_section(&store.active());
        let ids: Vec<&str> = sec
            .lines()
            .filter(|l| l.starts_with("- lc-"))
            .map(|l| &l["- ".len().."lc-".len() + "-".len() + 2])
            .collect();
        assert_eq!(ids.len(), 3);
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted, "BTreeMap ⇒ id 序稳定渲染");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 内存库 `save` 为 no-op（无路径 ⇒ Ok）；`path()` 空（`/logs` 注记面防御）。
    #[test]
    fn t16_in_memory_save_noop() {
        let store = ConstraintStore::in_memory();
        assert!(store.save().is_ok());
        assert_eq!(store.path(), std::path::Path::new(""));
    }

    /// QuotaExceeded 恰好边界：第 N 条进、第 N+1 条拒（AC-4 精确口径）。
    #[test]
    fn t17_quota_exact_boundary() {
        let mut store = ConstraintStore::in_memory();
        for i in 0..CONSTRAINT_QUOTA {
            let v = fail_verdict(&format!("boundary failure {i}"));
            store
                .learn(distill(&v, "delegate").constraint.unwrap())
                .unwrap();
        }
        // 同源（已存在 id）不受配额拦截——强化路径优先于配额。
        let existing = {
            let v = fail_verdict("boundary failure 0");
            distill(&v, "delegate").constraint.unwrap()
        };
        assert_eq!(store.learn(existing).unwrap(), ConstraintAction::Reinforced);
        // 新 id 第 N+1 条 ⇒ 拒。
        let v = fail_verdict("boundary overflow");
        let err = store
            .learn(distill(&v, "delegate").constraint.unwrap())
            .unwrap_err();
        assert!(matches!(err, ConstraintError::QuotaExceeded { .. }));
    }

    /// miss 后再同源强化 ⇒ 计数清零（强化即修复——衰减不误伤仍在用的约束）。
    #[test]
    fn t18_reinforce_resets_misses() {
        let mut store = ConstraintStore::in_memory();
        let v = fail_verdict("boom");
        let c = distill(&v, "delegate").constraint.unwrap();
        let id = c.id.clone();
        store.learn(c).unwrap();
        store.miss(&id);
        store.miss(&id);
        // 同源再蒸馏 ⇒ misses 清零（离淘汰差一步也不会误杀）。
        let v2 = fail_verdict("boom");
        store
            .learn(distill(&v2, "delegate").constraint.unwrap())
            .unwrap();
        let got = store.active().pop().unwrap();
        assert_eq!(got.consecutive_misses, 0);
        assert_eq!(got.hits, 1);
    }

    /// `discard_reason` 为 None 且 constraint 为 Some（成功蒸馏的不变式）。
    #[test]
    fn t19_distill_invariant() {
        let v = fail_verdict("ok reason");
        let d = distill(&v, "delegate");
        assert!(d.constraint.is_some());
        assert!(d.discard_reason.is_none());
        // Blocked 同样蒸馏（升级语义也是可学的失败）。
        let b = UnitVerdict::from_settlement(
            "sub-2".into(),
            false,
            StopReason::Refusal,
            "refused to run",
            1,
        );
        let d2 = distill(&b, "delegate");
        assert!(d2.constraint.is_some());
        assert!(
            d2.constraint
                .unwrap()
                .source_verdict
                .contains("verdict=blocked")
        );
    }
}
