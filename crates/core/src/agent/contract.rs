//! 运行终态附注（原「最小交付契约 3 项」，2026-11 业主裁定 C 移除框架块）：
//! **干净成功 ⇒ 空串**（成功轮模型正文即结论，`-p` 面零尾巴、TUI 零重复块）；
//! **失败 / 取消 / 有风险 ⇒ 无标题、无 ①②③ 标记的平文行**（失败原因、已产出产物、
//! 重试台账、风险注记、审批拒绝——§4.6「拒绝/失败不得静默」由此承载）。
//!
//! 纯格式化：消费 T12 的 [`RunReport`]，零 IO；打印由调用方（cli/TUI）完成。
//! 恒 zh 判例不变（`-p` 输出与下游解析消费，语种不随 locale 变）。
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

/// 从 RunReport 构建终态附注行（每行一条；干净成功 ⇒ 空 vec）。
///
/// 行形状（无 ①②③ 标记、无标题；**只在有话可说时非空**——失败 / 取消 /
/// 风险注记 / 重试台账 / 审批拒绝 / 已产出产物，§4.6 不静默）：
/// - 失败：`失败原因：{reason}` + 已产出产物逐行；
/// - 取消：`Run 已取消（已产出部分保留）` + 已产出产物逐行；
/// - 成功但有台账（重试 / 风险注记 / 审批拒绝）：逐行平文，成功结论不重复。
#[must_use]
pub fn build_contract(report: &RunReport) -> Vec<String> {
    // 失败/取消：一句话定性（结论行）——失败原因/取消说明不静默（"失败也要交付"）。
    let mut lines: Vec<String> = Vec::new();
    match &report.outcome {
        RunOutcome::Succeeded => {}
        RunOutcome::Failed(reason) => {
            lines.push(crate::i18n::Key::CtrFailureReason.render(crate::i18n::Lang::Zh, &[reason]));
        }
        RunOutcome::Cancelled => {
            lines.push(
                crate::i18n::Key::CtrRunCancelled
                    .get(crate::i18n::Lang::Zh)
                    .to_string(),
            );
        }
    }

    // 已产出产物（失败/取消同样保留——已产出部分不丢；成功轮产物已在模型正文里，不重复）。
    if !matches!(report.outcome, RunOutcome::Succeeded) {
        for a in &report.artifacts {
            lines.push(
                crate::i18n::Key::CtrArtifactLine
                    .render(crate::i18n::Lang::Zh, &[&a.display().to_string()]),
            );
        }
    }

    // 机械风险：重试台账 / 风险注记 / 审批拒绝 / 取消说明——不静默（§4.6）。
    // #152 §6.5：必写最终重试次数与末次原因（AC-5；含重试后成功的回合——
    // 成功也不得静默，用户有权知道这一轮是重试出来的）。
    if report.retry_count > 0 {
        let reason = report
            .last_retry_reason
            .as_deref()
            .unwrap_or(crate::i18n::Key::CtrNoRetryRecord.get(crate::i18n::Lang::Zh));
        lines.push(crate::i18n::Key::CtrRetrySummary.render(
            crate::i18n::Lang::Zh,
            &[&report.retry_count.to_string(), reason],
        ));
        // #179 AC-3：退避累计耗时（>0 才写——0 表示重试发生在无退避路径）。
        if report.retry_elapsed_ms > 0 {
            lines.push(crate::i18n::Key::CtrRetryElapsed.render(
                crate::i18n::Lang::Zh,
                &[&report.retry_elapsed_ms.to_string()],
            ));
        }
    }
    // B3（#180）AC-4：降档台账（与重试分列——换参 ≠ 原样重发，ADR-041）；
    // 次数 > 0 才写（成功/失败均呈现——不静默）。
    if report.degrade_count > 0 {
        lines.push(
            crate::i18n::Key::CtrDegradeSummary
                .render(crate::i18n::Lang::Zh, &[&report.degrade_count.to_string()]),
        );
    }
    // #152 T5：交付风险注记（超预算/仅推理/已收部分载荷——§6.2/§6.4/§6.5）。
    for note in &report.risk_notes {
        lines.push(note.clone());
    }
    for d in &report.bash_denials {
        lines.push(crate::i18n::Key::CtrBashDenied.render(crate::i18n::Lang::Zh, &[d]));
    }
    // **S10（AC7）**：难逆操作被**放行**同样进契约第 3 项（§4.6「拒绝/放行不得静默」）。
    // 与上面的拒绝行分列：模板不同（`ApprContractReleasedLine` 带命中条目 + 途径），
    // 故不能走 `CtrBashDenied`（否则双重包装，plan F14）。
    for r in &report.released_ops {
        lines.push(crate::tools::approval::released_contract_line(r));
    }
    if matches!(report.outcome, RunOutcome::Cancelled) {
        lines.push(
            crate::i18n::Key::CtrRunCancelledByUser
                .get(crate::i18n::Lang::Zh)
                .to_string(),
        );
    }
    lines
}

/// 终态附注文本（行拼接；cli `-p` 与 TUI 的最终输出形状）。
/// **干净成功 ⇒ 空串**——调用方（`-p` 面 / TUI）对空串不打印、不上屏。
#[must_use]
pub fn format_contract(report: &RunReport) -> String {
    let mut out = String::new();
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
            other => Err(crate::i18n::Key::CtrUnknownState.render(
                crate::i18n::Lang::Zh,
                &[&format!("{other:?}", other = other)],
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
                    return Err(crate::i18n::Key::CtrQueuedPosZero
                        .get(crate::i18n::Lang::Zh)
                        .to_string());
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
                    .ok_or_else(|| {
                        crate::i18n::Key::CtrQueuedMissingPos
                            .render(crate::i18n::Lang::Zh, &[EVENT_QUEUED, &payload.to_string()])
                    })?;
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
                        crate::i18n::Key::CtrWaitingMissingQ
                            .render(crate::i18n::Lang::Zh, &[&payload.to_string()])
                    })?
                    .try_into()
                    .map_err(|_| {
                        crate::i18n::Key::CtrWaitingQOverflow
                            .render(crate::i18n::Lang::Zh, &[&payload.to_string()])
                    })?;
                let ev = Self::WaitingInput { questions };
                ev.to_journal()?;
                Ok(ev)
            }
            other => Err(crate::i18n::Key::CtrUnknownKind.render(
                crate::i18n::Lang::Zh,
                &[
                    &format!("{other:?}", other = other),
                    EVENT_QUEUED,
                    EVENT_ASK_USER,
                    EVENT_WAITING_INPUT,
                ],
            )),
        }
    }

    fn validate_questions(questions: &[String]) -> Result<(), String> {
        Self::validate_question_count(questions.len())?;
        if let Some(i) = questions.iter().position(|q| q.trim().is_empty()) {
            return Err(crate::i18n::Key::CtrBlankQuestion
                .render(crate::i18n::Lang::Zh, &[&(i + 1).to_string()]));
        }
        Ok(())
    }

    fn validate_question_count(n: usize) -> Result<(), String> {
        if n == 0 || n > MAX_QUESTIONS {
            return Err(
                crate::i18n::Key::CtrQuestionCount.render(crate::i18n::Lang::Zh, &[&n.to_string()])
            );
        }
        Ok(())
    }
}

/// 从 `ask_user` payload 解出问题列表（读侧共用；形状不符 fail-closed）。
fn parse_questions(payload: &serde_json::Value) -> Result<Vec<String>, String> {
    payload
        .get("questions")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            crate::i18n::Key::CtrAskMissingArr.render(
                crate::i18n::Lang::Zh,
                &[EVENT_ASK_USER, &payload.to_string()],
            )
        })?
        .iter()
        .map(|v| {
            v.as_str().map(str::to_string).ok_or_else(|| {
                crate::i18n::Key::CtrAskNonString
                    .render(crate::i18n::Lang::Zh, &[EVENT_ASK_USER, &v.to_string()])
            })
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
            final_answer: final_text.to_string(),
            rounds: 1,
            artifacts: artifacts.into_iter().map(PathBuf::from).collect(),
            tool_calls_executed: 0,
            bash_denials: denials.into_iter().map(String::from).collect(),
            released_ops: Vec::new(),
            failure: failure.map(String::from),
            stop_reason: crate::agent::report::StopReason::Completed,
            retry_count: 0,
            last_retry_reason: None,
            retry_elapsed_ms: 0,
            degrade_count: 0,
            risk_notes: Vec::new(),
            compact_cost_tokens: 0,
        }
    }

    /// TC-AC8-1：干净成功 ⇒ 契约为空（成功轮模型正文即结论，不重复上屏）。
    #[test]
    fn tc_ac8_1_clean_success_empty_contract() {
        let r = report(
            RunOutcome::Succeeded,
            "已修复登录 bug\n更多细节……",
            vec!["/tmp/proj/src/login.rs"],
            vec![],
            None,
        );
        assert!(build_contract(&r).is_empty(), "干净成功 ⇒ 空 vec");
        assert_eq!(format_contract(&r), "", "干净成功 ⇒ 空串（-p 零尾巴）");
    }

    /// 成功但有台账（重试 / 审批拒绝）⇒ 平文台账行，无成功结论重复。
    #[test]
    fn tc_ac8_1_success_with_ledger_keeps_lines() {
        let mut r = report(
            RunOutcome::Succeeded,
            "已修复",
            vec!["/tmp/proj/src/login.rs"],
            vec!["`curl x`——被拒绝"],
            None,
        );
        r.retry_count = 2;
        r.last_retry_reason = Some("首字节超时".into());
        let lines = build_contract(&r);
        assert!(
            lines.iter().all(|l| !l.contains("已修复")),
            "成功结论不得重复：{lines:?}"
        );
        assert!(lines.iter().any(|l| l.contains("重试 2 次")), "{lines:?}");
        assert!(
            lines.iter().any(|l| l.contains("bash 审批被拒")),
            "{lines:?}"
        );
        assert!(
            !lines.iter().any(|l| l.contains("已产出产物")),
            "成功轮产物不重复：{lines:?}"
        );
    }

    /// TC-AC8-2（失败）：失败原因在首行 + 已产出产物保留。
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
        assert_eq!(lines[0], "Run 失败：模型超时");
        assert_eq!(lines[1], "已产出产物：/tmp/a.txt", "已产出产物保留");
        assert!(lines.iter().any(|l| l.contains("bash 审批被拒：`curl x`")));
    }

    /// TC-AC8-2（取消）：取消说明 + 部分产物保留。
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
        assert_eq!(lines[0], "Run 已取消（已产出部分保留）");
        assert_eq!(lines[1], "已产出产物：/tmp/b.txt");
        assert_eq!(lines[2], "已产出产物：/tmp/c.txt");
        assert!(lines.iter().any(|l| l.contains("被用户取消")));
    }

    /// **#134 回归**：失败行的失败定性必须取**最终答复**（`final_answer`），不得取跨轮累加的 `final_text`。
    ///
    /// 构造真实 Run 的形状：`final_text` = 工具轮前言 + 最终答复（**无分隔符粘连**），
    /// `final_answer` = 仅最终答复。失败轮附注含失败原因行；若回归到用 `final_text`
    /// 拼结论，本测试即红（附注里混入工具轮前言）。
    #[test]
    fn t134_conclusion_uses_final_answer_not_preamble() {
        let r = report(
            RunOutcome::Failed("读取失败".into()),
            "我先读取文件。读取成功。\n文件内容：（原样）",
            vec![],
            vec![],
            Some("读取失败"),
        );
        let text = build_contract(&r).join("\n");
        assert!(
            !text.contains("我先读取文件"),
            "附注不得含工具轮前言：{text}"
        );
    }

    /// format_contract：行拼接（cli 输出形状）+ 末尾换行。
    #[test]
    fn format_contract_shape() {
        let r = report(
            RunOutcome::Failed("boom".into()),
            "",
            vec![],
            vec![],
            Some("boom"),
        );
        let text = format_contract(&r);
        assert!(text.starts_with("Run 失败：boom\n"), "{text}");
        assert!(text.ends_with('\n'));
        assert!(!text.contains("── 交付契约 ──"), "框架标题已移除：{text}");
    }

    // ═══ #152 T5：契约 ③ 渲染（AC-5/AC-7b/AC-11a/AC-11b）═══

    fn report_with_t5(
        outcome: RunOutcome,
        failure: Option<&str>,
        retry_count: u32,
        last_retry: Option<&str>,
        risk_notes: Vec<&str>,
    ) -> RunReport {
        RunReport {
            outcome,
            final_text: String::new(),
            final_answer: String::new(),
            rounds: 1,
            artifacts: Vec::new(),
            tool_calls_executed: 0,
            bash_denials: Vec::new(),
            released_ops: Vec::new(),
            failure: failure.map(String::from),
            stop_reason: crate::agent::report::StopReason::Completed,
            retry_count,
            last_retry_reason: last_retry.map(String::from),
            retry_elapsed_ms: 0,
            degrade_count: 0,
            risk_notes: risk_notes.into_iter().map(String::from).collect(),
            compact_cost_tokens: 0,
        }
    }

    /// TC-AC5 ③ 记重试次数：重试 2 次后成功 ⇒ ③ 含「重试 2 次」+ 末次原因
    ///（成功也不得静默——用户有权知道这轮是重试出来的；§6.5）。
    #[test]
    fn tc_t5_retry_count_in_contract_even_on_success() {
        let r = report_with_t5(
            RunOutcome::Succeeded,
            None,
            2,
            Some("首字节超时：30s 内未收到响应首字节（T_first_byte）"),
            vec![],
        );
        let lines = build_contract(&r);
        let hit = lines
            .iter()
            .find(|l| l.contains("重试 2 次"))
            .expect("③ 必含重试次数");
        assert!(hit.contains("末次原因：首字节超时"), "{hit}");
    }

    /// TC-AC11a ③ 写明「超预算」+ 已用时长（不得写成「仅推理」）。
    #[test]
    fn tc_t5_total_budget_note_in_contract() {
        let r = report_with_t5(
            RunOutcome::Failed("整轮超时：流累计 300s 超总预算（T_total）".into()),
            Some("整轮超时：流累计 300s 超总预算（T_total）"),
            0,
            None,
            vec!["本轮超预算：已用 300s（T_total）"],
        );
        let text = build_contract(&r).join("\n");
        assert!(text.contains("超预算"), "{text}");
        assert!(text.contains("已用 300s"), "{text}");
        assert!(!text.contains("仅推理"), "{text}");
    }

    /// TC-AC11b ③ 写明「仅推理、无正文」（不得写成「超预算」）。
    #[test]
    fn tc_t5_reasoning_only_in_contract() {
        let r = report_with_t5(
            RunOutcome::Failed("仅推理、无正文（模型在推理阶段即达 max_tokens 上限收尾）".into()),
            Some("仅推理、无正文（模型在推理阶段即达 max_tokens 上限收尾）"),
            0,
            None,
            vec![],
        );
        let text = build_contract(&r).join("\n");
        assert!(text.contains("仅推理、无正文"), "{text}");
        assert!(!text.contains("超预算"), "{text}");
    }

    /// TC-AC7b ③ 含「已收部分载荷，不重试」。
    #[test]
    fn tc_t5_payload_received_note_in_contract() {
        let r = report_with_t5(
            RunOutcome::Failed("对端异常断开".into()),
            Some("对端异常断开"),
            0,
            None,
            vec!["已收部分载荷，不重试（正文可能已上屏/已落盘）"],
        );
        let text = build_contract(&r).join("\n");
        assert!(text.contains("已收部分载荷，不重试"), "{text}");
    }

    /// 重试台账缺末次原因 ⇒ 占位「（无记录）」（不静默缺项）。
    #[test]
    fn tc_t5_retry_without_last_reason_uses_placeholder() {
        let r = report_with_t5(
            RunOutcome::Failed("网络错误".into()),
            Some("网络错误"),
            1,
            None,
            vec![],
        );
        let text = build_contract(&r).join("\n");
        assert!(text.contains("重试 1 次"), "{text}");
        assert!(text.contains("（无记录）"), "{text}");
    }

    /// TC-AC5 退避耗尽：重试 3 次仍失败 ⇒ ③ 同时含失败原因与重试台账。
    #[test]
    fn tc_t5_retry_exhausted_contract_has_both() {
        let r = report_with_t5(
            RunOutcome::Failed("网络请求失败（u）：脚本耗尽".into()),
            Some("网络请求失败（u）：脚本耗尽"),
            3,
            Some("网络请求失败（u）：脚本耗尽"),
            vec![],
        );
        let text = build_contract(&r).join("\n");
        assert!(text.contains("Run 失败："), "{text}");
        assert!(text.contains("重试 3 次"), "{text}");
    }
}

#[cfg(test)]
mod m1b_state_event_tests {
    use super::*;

    /// TC-A7-1（T1/T6）：9 态词汇全链一致——as_str/parse 往返 + 负例拒绝。
    #[test]
    fn agent_state_round_trip_and_rejects() {
        let names = agent_state_names();
        assert_eq!(names.len(), 9);
        let expected = [
            "idle",
            "thinking",
            "tool",
            "approval",
            "producing",
            "done",
            "failed",
            "queued",
            "waiting_input",
        ];
        assert_eq!(names, expected);
        for name in expected {
            let st = AgentState::parse(name).expect("合法名应可解析");
            assert_eq!(st.as_str(), name, "往返一致：{name}");
        }
        // 负例：daemon 词汇 / 连字符 / 未知——一律拒绝（防两套词汇混用）。
        for bad in ["running", "waiting-input", "queued ", "", "IDLE"] {
            assert!(AgentState::parse(bad).is_err(), "{bad:?} 应被拒绝");
        }
        // 旁路态判定：唯 queued。
        assert!(AgentState::Queued.is_bypass());
        assert!(!AgentState::Idle.is_bypass());
        assert!(!AgentState::WaitingInput.is_bypass());
    }

    /// TC-A7-1（T1/T6）：事件契约 to_journal/from_journal 双向 + fail-closed 负例。
    #[test]
    fn agent_event_journal_round_trip_and_rejects() {
        // queued：合法/position=0 拒。
        let q = AgentEvent::Queued { position: 2 };
        let (kind, payload) = q.to_journal().expect("queued 合法");
        assert_eq!(kind, EVENT_QUEUED);
        assert_eq!(payload["position"], 2);
        assert_eq!(
            AgentEvent::from_journal(kind, &payload).expect("queued 回读"),
            q
        );
        assert!(AgentEvent::Queued { position: 0 }.to_journal().is_err());
        // ask_user：1–3 问合法；0/4 问/空白问拒。
        let a = AgentEvent::AskUser {
            questions: vec!["继续用 rx 版本吗？".into()],
        };
        let (kind, payload) = a.to_journal().expect("ask 合法");
        assert_eq!(kind, EVENT_ASK_USER);
        assert_eq!(AgentEvent::from_journal(kind, &payload).expect("回读"), a);
        assert!(
            AgentEvent::AskUser { questions: vec![] }
                .to_journal()
                .is_err()
        );
        assert!(
            AgentEvent::AskUser {
                questions: ["1".into(), "2".into(), "3".into(), "4".into()].to_vec()
            }
            .to_journal()
            .is_err()
        );
        assert!(
            AgentEvent::AskUser {
                questions: vec!["   ".into()]
            }
            .to_journal()
            .is_err()
        );
        // waiting_input：计数 1–3；0/4 拒。
        let w = AgentEvent::WaitingInput { questions: 3 };
        let (kind, payload) = w.to_journal().expect("waiting 合法");
        assert_eq!(kind, EVENT_WAITING_INPUT);
        assert_eq!(AgentEvent::from_journal(kind, &payload).expect("回读"), w);
        assert!(
            AgentEvent::WaitingInput { questions: 0 }
                .to_journal()
                .is_err()
        );
        // from_journal 负例：缺字段 / 未知 kind / 非字符串问题项。
        assert!(AgentEvent::from_journal(EVENT_QUEUED, &serde_json::json!({})).is_err());
        assert!(AgentEvent::from_journal(EVENT_ASK_USER, &serde_json::json!({})).is_err());
        assert!(
            AgentEvent::from_journal(EVENT_ASK_USER, &serde_json::json!({ "questions": [1, 2] }))
                .is_err()
        );
        assert!(AgentEvent::from_journal("tool.call.started", &serde_json::json!({})).is_err());
        assert!(
            AgentEvent::from_journal(EVENT_WAITING_INPUT, &serde_json::json!({ "questions": 9 }))
                .is_err()
        );
    }
}
