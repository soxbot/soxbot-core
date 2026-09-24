//! 最小交付契约（Epic #3 §4.8，T10）：① 一句话结论 ② 产物绝对路径
//! ③ 未完成/风险——**每次 Run 结束（含失败）必然输出**（"失败也要交付"）。
//!
//! 纯格式化：消费 T12 的 [`RunReport`]，零 IO；打印由调用方（cli/TUI）完成。
//!
//! ── M1b 扩展（Issue #99 §4.1/§4.3，T1）──
//!
//! 本模块同时承载 **9 态全链词汇**（[`AgentState`]）与 **M1b 新增 journal 事件契约**
//! （[`AgentEvent`]）：状态枚举 + `Queued`/`WaitingInput`/`AskUser` 事件扩展，
//! 全部 **append-only**（不改既有 ①②③ 契约与事件，`CURRENT_SCHEMA_VERSION` 不递增）。
//! 这是 AC-7「9 态全链一致」的 core 侧锚点：TUI 渲染（shell-tui，依赖白名单不经
//! core）、journal 记录（[`crate::session::journal`]）、conformance（T6）共用同一套
//! 小写状态名与事件 kind。

use super::events::RunOutcome;
use super::report::RunReport;

/// 单条契约行前缀（§4.8 逐字 3 项）。
pub const MARKERS: [&str; 3] = ["① 结论：", "② 产物：", "③ 未完成/风险："];

/// 从 RunReport 构建契约行（每行一条；②③ 可多行，空 ⇒ 占位符）。
#[must_use]
pub fn build_contract(report: &RunReport) -> Vec<String> {
    // ① 一句话结论：成功=final_text 首行；失败=失败原因；取消=已取消说明。
    let conclusion = match &report.outcome {
        RunOutcome::Succeeded => {
            let first = report.final_text.lines().next().unwrap_or("").trim();
            if first.is_empty() {
                "（无文本输出）".to_string()
            } else {
                first.to_string()
            }
        }
        RunOutcome::Failed(reason) => format!("Run 失败：{reason}"),
        RunOutcome::Cancelled => "Run 已取消（已产出部分保留）".to_string(),
    };
    let mut lines = vec![format!("{}{}", MARKERS[0], conclusion)];

    // ② 产物绝对路径（失败/取消同样保留——已产出部分不丢）。
    if report.artifacts.is_empty() {
        lines.push(format!("{}（无产物）", MARKERS[1]));
    } else {
        for a in &report.artifacts {
            lines.push(format!("{}{}", MARKERS[1], a.display()));
        }
    }

    // ③ 未完成/风险：机械风险（审批拒绝/失败原因/取消）——不静默（§4.6）。
    let mut risks: Vec<String> = Vec::new();
    if let Some(f) = &report.failure {
        risks.push(format!("失败原因：{f}"));
    }
    for d in &report.bash_denials {
        risks.push(format!("bash 审批被拒：{d}"));
    }
    if matches!(report.outcome, RunOutcome::Cancelled) {
        risks.push("本次 Run 被用户取消".to_string());
    }
    if risks.is_empty() {
        lines.push(format!("{}（无）", MARKERS[2]));
    } else {
        for r in &risks {
            lines.push(format!("{}{}", MARKERS[2], r));
        }
    }
    lines
}

/// 契约文本（行拼接；cli `-p` 与 TUI 的最终输出形状）。
#[must_use]
pub fn format_contract(report: &RunReport) -> String {
    let mut out = String::from("── 交付契约 ──\n");
    for line in build_contract(report) {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

// ═══════════════════════════════════════════════════════════════════════
// M1b 9 态全链词汇（Issue #99 §4.1 stateDiagram · AC-7 锚点 · T1）
// ═══════════════════════════════════════════════════════════════════════

/// 全链 9 态（M1a 7 态 + M1b `Queued`/`WaitingInput`——§4.1 stateDiagram）。
///
/// ★ **两套词汇防混用（§4.3 注记）**：本枚举是 **TUI/全链显示词汇**；
///   [`crate::session::model::RunState`]（`queued/running/completed/...`）是
///   **daemon 运行队列词汇**。二者语义不同、互不映射：`queued` 在这里指
///   「TUI 旁路显示的排队态」，在 `RunState` 里指「daemon 待执行的 Run」。
///
/// ★ `Queued` 是**旁路显示态**（[`AgentState::is_bypass`]）：运行态提交输入 →
///   入队显示；**不进主迁移表**（§4.1：M1a 18 边零改动，主链不被排队扰动）。
///   迁移表本体在 `shell-tui::state`（23 边，依赖白名单不经 core）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    /// 待命（等待用户输入）。
    Idle,
    /// 思考中（模型流式输出）。
    Thinking,
    /// 执行工具。
    Tool,
    /// 等待审批（bash）。澄清问题**不走本态**（决策 A-2：审批等待仍独立呈现）。
    Approval,
    /// 写产物。
    Producing,
    /// 完成（短暂展示后回 idle）。
    Done,
    /// 失败/取消。
    Failed,
    /// 排队（**旁路显示态**：运行态提交输入 → 入队；清除时机 = 进入运行态，不变）。
    Queued,
    /// 澄清问题挂起（决策 A-2：1–3 问；回答/跳过 → thinking；Esc → failed）。
    WaitingInput,
}

impl AgentState {
    /// 全链统一小写名（journal/conformance 的机械判据；`waiting_input` 用下划线）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Thinking => "thinking",
            Self::Tool => "tool",
            Self::Approval => "approval",
            Self::Producing => "producing",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Queued => "queued",
            Self::WaitingInput => "waiting_input",
        }
    }

    /// 从小写名解析（conformance/回放路径）；未知值报错不猜测。
    ///
    /// 负例判据：daemon 词汇（如 `"running"`）与连字符形式（如 `"waiting-input"`）
    /// **都必须拒绝**——防两套词汇混用（§4.3）。
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "idle" => Ok(Self::Idle),
            "thinking" => Ok(Self::Thinking),
            "tool" => Ok(Self::Tool),
            "approval" => Ok(Self::Approval),
            "producing" => Ok(Self::Producing),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            "queued" => Ok(Self::Queued),
            "waiting_input" => Ok(Self::WaitingInput),
            other => Err(format!(
                "未知全链状态 {other:?}（合法：idle/thinking/tool/approval/producing/done/failed/queued/waiting_input）"
            )),
        }
    }

    /// 是否为**旁路显示态**（不进主迁移表；§4.1 唯 `Queued`）。
    #[must_use]
    pub fn is_bypass(self) -> bool {
        matches!(self, Self::Queued)
    }
}

/// 全部 9 态的稳定小写名集合（白名单单一来源；conformance 逐名核对用）。
#[must_use]
pub fn agent_state_names() -> [&'static str; 9] {
    [
        AgentState::Idle.as_str(),
        AgentState::Thinking.as_str(),
        AgentState::Tool.as_str(),
        AgentState::Approval.as_str(),
        AgentState::Producing.as_str(),
        AgentState::Done.as_str(),
        AgentState::Failed.as_str(),
        AgentState::Queued.as_str(),
        AgentState::WaitingInput.as_str(),
    ]
}

// ═══════════════════════════════════════════════════════════════════════
// M1b 新增 journal 事件契约（Issue #99 §4.3 · append-only · T1）
// ═══════════════════════════════════════════════════════════════════════

/// journal 事件 kind：入队（旁路显示态 `queued` 的记录；载体 [`JournalLine::Event`](crate::session::model::JournalLine::Event)）。
pub const EVENT_QUEUED: &str = "queued";

/// journal 事件 kind：澄清问题（agent 发问 1–3 问，驱动 waiting-input——A-2）。
pub const EVENT_ASK_USER: &str = "ask_user";

/// journal 事件 kind：进入 waiting-input（挂起问题数 1–3）。
pub const EVENT_WAITING_INPUT: &str = "waiting_input";

/// 澄清问题数上限（§4.2/A-2：**1–3 问**；0 或 ≥4 = 契约违例）。
pub const MAX_QUESTIONS: usize = 3;

/// M1b 新增事件（§4.3：`JournalLine::Event` payload 新变体，**append-only**；
/// 旧会话天然不含这三类事件——缺省映射表，回放无需缺省映射）。
///
/// 校验规则（fail-closed，构造/解码两侧同闸）：
/// - [`AgentEvent::Queued`]：`position ≥ 1`（「第 N 位」1-based）；
/// - [`AgentEvent::AskUser`]：恰 1..=[`MAX_QUESTIONS`] 问且每问非空白；
/// - [`AgentEvent::WaitingInput`]：挂起问题数 ∈ 1..=[`MAX_QUESTIONS`]。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentEvent {
    /// 入队（position = 第 N 位，≥1）。
    Queued { position: u64 },
    /// 澄清问题（1–3 问）。
    AskUser { questions: Vec<String> },
    /// 进入 waiting-input（挂起问题数 1–3）。
    WaitingInput { questions: usize },
}

impl AgentEvent {
    /// 编码为 journal 载体 `(kind, payload)`（写入侧；契约违例 ⇒ `Err`）。
    pub fn to_journal(&self) -> Result<(&'static str, serde_json::Value), String> {
        match self {
            Self::Queued { position } => {
                if *position == 0 {
                    return Err("queued 事件 position 必须 ≥ 1（第 N 位 1-based）".to_string());
                }
                Ok((EVENT_QUEUED, serde_json::json!({ "position": position })))
            }
            Self::AskUser { questions } => {
                Self::validate_questions(questions)?;
                Ok((
                    EVENT_ASK_USER,
                    serde_json::json!({ "questions": questions }),
                ))
            }
            Self::WaitingInput { questions } => {
                Self::validate_question_count(*questions)?;
                Ok((
                    EVENT_WAITING_INPUT,
                    serde_json::json!({ "questions": questions }),
                ))
            }
        }
    }

    /// 从 journal 载体 `(kind, payload)` 解码（回放/conformance 读侧；fail-closed）。
    ///
    /// 非 M1b 契约的 kind（如既有 `tool.call.started`）⇒ `Err`——调用方按 kind 分流，
    /// 不把无关事件喂进来。
    pub fn from_journal(kind: &str, payload: &serde_json::Value) -> Result<Self, String> {
        match kind {
            EVENT_QUEUED => {
                let position = payload
                    .get("position")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or_else(|| format!("{EVENT_QUEUED} payload 缺 position(u64)：{payload}"))?;
                let ev = Self::Queued { position };
                ev.to_journal()?;
                Ok(ev)
            }
            EVENT_ASK_USER => {
                let ev = Self::AskUser {
                    questions: parse_questions(payload)?,
                };
                ev.to_journal()?;
                Ok(ev)
            }
            EVENT_WAITING_INPUT => {
                let questions = payload
                    .get("questions")
                    .and_then(serde_json::Value::as_u64)
                    .ok_or_else(|| {
                        format!("{EVENT_WAITING_INPUT} payload 缺 questions(u64)：{payload}")
                    })?
                    .try_into()
                    .map_err(|_| format!("{EVENT_WAITING_INPUT} questions 溢出：{payload}"))?;
                let ev = Self::WaitingInput { questions };
                ev.to_journal()?;
                Ok(ev)
            }
            other => Err(format!(
                "kind {other:?} 不属于 M1b 事件契约（合法：{EVENT_QUEUED}/{EVENT_ASK_USER}/{EVENT_WAITING_INPUT}）"
            )),
        }
    }

    fn validate_questions(questions: &[String]) -> Result<(), String> {
        Self::validate_question_count(questions.len())?;
        if let Some(i) = questions.iter().position(|q| q.trim().is_empty()) {
            return Err(format!(
                "澄清问题第 {} 问为空白（1–{MAX_QUESTIONS} 问且非空）",
                i + 1
            ));
        }
        Ok(())
    }

    fn validate_question_count(n: usize) -> Result<(), String> {
        if n == 0 || n > MAX_QUESTIONS {
            return Err(format!(
                "澄清问题数必须为 1–{MAX_QUESTIONS}（A-2），实际 {n}"
            ));
        }
        Ok(())
    }
}

/// 从 `ask_user` payload 解出问题列表（读侧共用；形状不符 fail-closed）。
fn parse_questions(payload: &serde_json::Value) -> Result<Vec<String>, String> {
    payload
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("{EVENT_ASK_USER} payload 缺 questions 数组：{payload}"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("{EVENT_ASK_USER} questions 含非字符串项：{v}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn report(
        outcome: RunOutcome,
        final_text: &str,
        artifacts: Vec<&str>,
        denials: Vec<&str>,
        failure: Option<&str>,
    ) -> RunReport {
        RunReport {
            outcome,
            final_text: final_text.to_string(),
            rounds: 1,
            artifacts: artifacts.into_iter().map(PathBuf::from).collect(),
            tool_calls_executed: 0,
            bash_denials: denials.into_iter().map(String::from).collect(),
            failure: failure.map(String::from),
        }
    }

    /// TC-AC8-1：成功 Run ⇒ 3 项齐全（①=首行、②=路径逐行、③=（无））。
    #[test]
    fn tc_ac8_1_success_contract_complete() {
        let r = report(
            RunOutcome::Succeeded,
            "已修复登录 bug\n更多细节……",
            vec!["/tmp/proj/src/login.rs"],
            vec![],
            None,
        );
        let lines = build_contract(&r);
        assert_eq!(lines[0], "① 结论：已修复登录 bug", "一句话=首行");
        assert_eq!(lines[1], "② 产物：/tmp/proj/src/login.rs");
        assert_eq!(lines[2], "③ 未完成/风险：（无）");
    }

    /// TC-AC8-2（失败）：3 项齐全 + 失败原因在 ①③、产物保留。
    #[test]
    fn tc_ac8_2_failed_contract_still_delivers() {
        let r = report(
            RunOutcome::Failed("模型超时".into()),
            "部分产出",
            vec!["/tmp/a.txt"],
            vec!["`curl x`——被拒绝"],
            Some("模型超时"),
        );
        let lines = build_contract(&r);
        assert_eq!(lines[0], "① 结论：Run 失败：模型超时");
        assert_eq!(lines[1], "② 产物：/tmp/a.txt", "已产出产物保留");
        assert_eq!(lines[2], "③ 未完成/风险：失败原因：模型超时");
        assert_eq!(lines[3], "③ 未完成/风险：bash 审批被拒：`curl x`——被拒绝");
    }

    /// TC-AC8-2（取消）：3 项齐全 + 取消说明 + 部分产物保留。
    #[test]
    fn tc_ac8_2_cancelled_contract_complete() {
        let r = report(
            RunOutcome::Cancelled,
            "部分产出",
            vec!["/tmp/b.txt", "/tmp/c.txt"],
            vec![],
            None,
        );
        let lines = build_contract(&r);
        assert_eq!(lines[0], "① 结论：Run 已取消（已产出部分保留）");
        assert_eq!(lines[1], "② 产物：/tmp/b.txt");
        assert_eq!(lines[2], "② 产物：/tmp/c.txt");
        assert!(lines.iter().any(|l| l.contains("被用户取消")));
    }

    /// 边界：空文本/无产物/无风险 ⇒ 占位符（不静默缺项）。
    #[test]
    fn empty_slots_get_placeholders() {
        let r = report(RunOutcome::Succeeded, "", vec![], vec![], None);
        let lines = build_contract(&r);
        assert_eq!(lines[0], "① 结论：（无文本输出）");
        assert_eq!(lines[1], "② 产物：（无产物）");
        assert_eq!(lines[2], "③ 未完成/风险：（无）");
    }

    /// 多行 final_text 只取首行（"一句话"纪律）。
    #[test]
    fn conclusion_takes_first_line_only() {
        let r = report(
            RunOutcome::Succeeded,
            "第一行\n第二行\n第三行",
            vec![],
            vec![],
            None,
        );
        assert_eq!(build_contract(&r)[0], "① 结论：第一行");
    }

    /// format_contract：标题 + 行拼接（cli 输出形状）。
    #[test]
    fn format_contract_shape() {
        let r = report(RunOutcome::Succeeded, "完成", vec![], vec![], None);
        let text = format_contract(&r);
        assert!(text.starts_with("── 交付契约 ──\n"), "{text}");
        assert!(text.contains("① 结论：完成"));
        assert!(text.ends_with('\n'));
    }
}
