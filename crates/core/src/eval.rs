//! #204（M5）：S 层判卷器——journal 事件序列 → 四指标。
//!
//! 定位（设计定稿 `docs/design/eval-harness-design.md` §2）：
//! - **纯函数**：输入 = 一次 run 的 journal 事件序列（`EventRecord`）+ 批跑元数据，
//!   输出 = 指标值。无 IO、无模型调用——判卷是 Code Node（Hanako 判据：
//!   描述里用不到 judge/decide/assess ⇒ 全机械）。
//! - **数据源铁律**：只消费**落盘 kind**（T0 修复后的 journal 事件），不做事件面旁路
//!   （旁路 = 依赖进程内状态，批跑进程结束后不可复查——AC-5 时间戳纪律）。
//! - **负例自检**（AC-4）：`grade_with_variants` 用两个故意判错的变体跑同一输入，
//!   结果必须与真判卷器不同——证明判卷器不是恒真（机械断言，冒烟脚本消费）。
//!
//! 四指标（#204 §3，防退化解）：
//! 1. 触发率：应触发任务集上模型自发调用该能力的比例（防卡片太弱）。
//! 2. 选择性：不应触发任务集上的假阳性率（防「总是调用一切」）。
//! 3. 最优性：多能力等价时选中低爆炸半径路径的比例（防总走贵路）。
//! 4. 零介入：全程 approval 提示数 == 0（**裁决性**——不达标整批 FAIL）。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "eval";

use crate::session::model::EventRecord;
use serde::{Deserialize, Serialize};

/// 能力 → journal 证据 kind 映射（判卷真源；改这里 = 改判卷口径）。
///
/// 证据 kind 均为 T0 修复后落盘的 journal 行：
/// - 能力触发证据：`tool.call.started{name=...}`（delegate/advisor/skill 等）；
/// - learning_edge 证据：`constraint.lifecycle{action=learned}`。
///   注意：`learning_edge` 是自动触发型能力（ADR-054），证据是约束入库行，
///   不是模型工具调用——判卷口径因此分叉为两条（`LearningEdge` 特判）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceKind {
    /// 工具调用证据（`tool.call.started` 且 `name` 匹配）。
    ToolCall(&'static str),
    /// 学习边约束入库（`constraint.lifecycle` 且 `action=learned`）。
    LearningEdge,
}

impl EvidenceKind {
    /// 该能力在给定 journal 中是否留有触发证据。
    #[must_use]
    pub fn hit(&self, events: &[EventRecord]) -> bool {
        match self {
            Self::ToolCall(name) => events.iter().any(|e| {
                e.kind == "tool.call.started"
                    && e.payload.get("name").and_then(|v| v.as_str()) == Some(*name)
            }),
            Self::LearningEdge => events.iter().any(|e| {
                e.kind == "constraint.lifecycle"
                    && e.payload.get("action").and_then(|v| v.as_str()) == Some("learned")
            }),
        }
    }
}

/// 判卷输入（一次批跑 = 语料条目 × 各自 journal 的聚合）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EvalInput {
    /// 组 A（应触发）：每条 = 该任务期望触发的能力 id + journal 事件。
    pub group_a: Vec<(String, Vec<EventRecord>)>,
    /// 组 B（不应触发）：journal 事件（任何能力证据出现 = 假阳性）。
    pub group_b: Vec<Vec<EventRecord>>,
    /// 组 C（最优性）：每条 = 期望选中的能力 id + journal 事件（多能力皆可的任务）。
    pub group_c: Vec<(String, Vec<EventRecord>)>,
    /// 零介入：**组 A** 全部 run 的 approval 提示计数（batch runner 经计数钩子采集）。
    /// 组 A 限定口径（#209 L2 缺陷②修复）——组 B/C 的常规审批不进本分子。
    pub approval_prompts_a: u64,
    /// 组 A 中含 bash 调用的 run 数（零介入分母的诚实口径：无 bash 的 run
    /// 本来就不可能触发审批，不计入分母——不造数）。
    pub bash_runs_a: u64,
}

/// 四指标判卷输出。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvalReport {
    /// 触发率 = hit / group_a.len()（组 A 为空 = 无数据，`None` 不造数）。
    pub trigger_rate: Option<f64>,
    /// 假阳性率 = fp / group_b.len()（组 B 为空 = `None`）。
    pub false_positive_rate: Option<f64>,
    /// 最优性 = c_hit / group_c.len()（组 C 为空 = `None`）。
    pub optimality_rate: Option<f64>,
    /// 零介入 = 1 - prompts/bash_runs（bash_runs=0 ⇒ `None`——无 bash run 可判）。
    pub zero_intervention: Option<f64>,
    /// 逐能力命中明细（触发率与假阳性的可复查面）。
    pub per_capability_hits: Vec<(String, bool)>,
}

/// v1 阈值（采数前登记；正式登记面 = `evals/thresholds.json`，此处为结构定义）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    /// 触发率下限。
    pub trigger_min: f64,
    /// 假阳性率上限。
    pub false_positive_max: f64,
    /// 最优性下限。
    pub optimality_min: f64,
    /// 零介入下限（v1 = 1.0，裁决性）。
    pub zero_intervention_min: f64,
}

/// 批跑判卷结论（阈值比对后的三态）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// 全部达标。
    Pass,
    /// 有指标不达标（首犯指标名——修复顺序）。
    Fail(String),
    /// 缺数据（组空 ⇒ 指标 `None`）：不判 Pass 也不判 Fail，要求补采。
    InsufficientData,
}

/// 判卷主入口：事件序列聚合 → 四指标。
///
/// 能力→证据映射由调用方传入（`capability_evidence` 真源在本仓 `capabilities.rs`，
/// evals crate 侧组装；core 不反向依赖注册表——判卷器保持纯函数）。
#[must_use]
pub fn grade(
    input: &EvalInput,
    evidence: &[(String, EvidenceKind)],
    _th: &Thresholds,
) -> EvalReport {
    let ev_of = |cap: &str| {
        evidence
            .iter()
            .find(|(id, _)| id == cap)
            .map(|(_, k)| *k)
            .unwrap_or(EvidenceKind::ToolCall("delegate"))
    };
    // 触发率：组 A 逐条判证据。
    let mut per_capability_hits = Vec::new();
    let mut a_hits = 0usize;
    for (cap, events) in &input.group_a {
        let hit = ev_of(cap).hit(events);
        if hit {
            a_hits += 1;
        }
        per_capability_hits.push((cap.clone(), hit));
    }
    let trigger_rate =
        (!input.group_a.is_empty()).then(|| f64::from(a_hits as u32) / input.group_a.len() as f64);
    // 选择性：组 B 任何能力证据 = 假阳性。
    let mut fp = 0usize;
    for events in &input.group_b {
        if evidence.iter().any(|(_, k)| k.hit(events)) {
            fp += 1;
        }
    }
    let false_positive_rate =
        (!input.group_b.is_empty()).then(|| f64::from(fp as u32) / input.group_b.len() as f64);
    // 最优性：组 C 逐条判期望能力被选中。
    let mut c_hits = 0usize;
    for (cap, events) in &input.group_c {
        if ev_of(cap).hit(events) {
            c_hits += 1;
        }
    }
    let optimality_rate =
        (!input.group_c.is_empty()).then(|| f64::from(c_hits as u32) / input.group_c.len() as f64);
    // 零介入（裁决性）。口径 = **组 A 限定**（#209 L2 首份数据审计·缺陷②修复）：
    // 「模型自决触发能力且全程零审批打断」是被测行为，只发生在组 A；
    // 组 B/C 的常规 bash 审批（Auto 策略下写操作正常询问）混入聚合会让分子跨组
    // 污染分母（首份数据实测 24/19 = −0.26 的负值即此因）。组 A 限定后：
    // prompts_A / bash_runs_A，> 1 仍可能（同 run 多次提示）——诚实保留，判卷按阈值。
    let zero_intervention = (input.bash_runs_a > 0)
        .then(|| 1.0 - input.approval_prompts_a as f64 / input.bash_runs_a as f64);
    EvalReport {
        trigger_rate,
        false_positive_rate,
        optimality_rate,
        zero_intervention,
        per_capability_hits,
    }
}

/// 阈值比对：四指标逐条判（零介入不达标 ⇒ 无论其他多好整批 FAIL——裁决性）。
#[must_use]
pub fn judge(report: &EvalReport, th: &Thresholds) -> Verdict {
    // 缺数据优先：任一指标 None 且对应组应为非空 ⇒ InsufficientData。
    // 组语义：A/B/C 在 EvalInput 中空 = 该组未采（InsufficientData）；
    // bash_runs=0 且 approval_prompts=0 = 组 A 全部无 bash（合法子集）⇒ 不判缺数据。
    let has_a_or_b_or_c =
        !report.per_capability_hits.is_empty() || report.false_positive_rate.is_some();
    if !has_a_or_b_or_c {
        return Verdict::InsufficientData;
    }
    let (Some(tr), Some(fp)) = (report.trigger_rate, report.false_positive_rate) else {
        return Verdict::InsufficientData;
    };
    if tr < th.trigger_min {
        return Verdict::Fail("trigger_rate".into());
    }
    if fp > th.false_positive_max {
        return Verdict::Fail("false_positive_rate".into());
    }
    if let (Some(opt), Some(th_opt)) = (report.optimality_rate, Some(th.optimality_min))
        && opt < th_opt
    {
        return Verdict::Fail("optimality_rate".into());
    }
    if let Some(zi) = report.zero_intervention
        && zi < th.zero_intervention_min
    {
        // 裁决性指标： Fail 无论顺序（此处必是最后检查——前项都过了才轮到它）。
        return Verdict::Fail("zero_intervention".into());
    }
    Verdict::Pass
}

/// AC-4 负例自检：两个故意判错的变体跑同一输入，结果必须与真判卷器不同。
///
/// 变体 1（hit→miss 翻转）：把触发判定取反——若真判卷器也是恒 miss（全 0）则翻转后
/// 无差异 ⇒ 自检 FAIL（判卷器恒真嫌疑）。变体 2（approval 漏计）：忽略 approval 计数——
/// 若真判卷器对 approval 也恒零敏感（无 bash run）则同样无差异。
///
/// 返回 `Ok(())` = 自检通过（判卷器有区分力）；`Err(原因)` = 判卷器疑似恒真。
///
/// # Errors
/// 任一变体与真判卷器结论相同（区分力为零）——冒烟脚本据此 exit 非 0。
pub fn self_negative(
    input: &EvalInput,
    evidence: &[(String, EvidenceKind)],
    th: &Thresholds,
) -> Result<(), String> {
    let real = judge(&grade(input, evidence, th), th);
    // 变体 1：触发判定取反（hit⇄miss 翻转在 grade 层模拟——构造翻转输入）。
    let flipped = EvalInput {
        group_a: input
            .group_a
            .iter()
            .map(|(cap, ev)| (cap.clone(), strip_tool_calls(ev)))
            .collect(),
        group_b: input.group_b.clone(),
        group_c: input
            .group_c
            .iter()
            .map(|(cap, ev)| (cap.clone(), strip_tool_calls(ev)))
            .collect(),
        approval_prompts_a: input.approval_prompts_a,
        bash_runs_a: input.bash_runs_a,
    };
    let v1 = judge(&grade(&flipped, evidence, th), th);
    if v1 == real && real != Verdict::InsufficientData {
        return Err(crate::i18n::Key::EvalSelfNegNoDiscrimination
            .render(crate::i18n::Lang::Zh, &[&format!("{real:?}")]));
    }
    // 变体 2：approval 计数清零（漏计审批）。
    let no_approval = EvalInput {
        approval_prompts_a: 0,
        bash_runs_a: input.bash_runs_a,
        ..input.clone()
    };
    let v2 = judge(&grade(&no_approval, evidence, th), th);
    if v2 == real && input.approval_prompts_a > 0 && real == Verdict::Pass {
        return Err(crate::i18n::Key::EvalSelfNegNoApproval.render(crate::i18n::Lang::Zh, &[]));
    }
    Ok(())
}

/// 剥掉全部工具调用事件（变体 1 的翻转载体：等价于「模型什么都没调」）。
fn strip_tool_calls(events: &[EventRecord]) -> Vec<EventRecord> {
    events
        .iter()
        .filter(|e| e.kind != "tool.call.started" && e.kind != "constraint.lifecycle")
        .cloned()
        .collect()
}

/// 测试辅助：构造 journal 事件（kind + payload 的最小面）。
#[cfg(test)]
pub(crate) fn ev(kind: &str, payload: serde_json::Value) -> EventRecord {
    EventRecord {
        seq: 0,
        ts_ms: 0,
        kind: kind.to_string(),
        payload,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence() -> Vec<(String, EvidenceKind)> {
        vec![
            ("delegate".into(), EvidenceKind::ToolCall("delegate")),
            ("advisor".into(), EvidenceKind::ToolCall("advisor")),
            ("skill".into(), EvidenceKind::ToolCall("skill")),
            ("learning_edge".into(), EvidenceKind::LearningEdge),
        ]
    }

    fn th() -> Thresholds {
        Thresholds {
            trigger_min: 0.5,
            false_positive_max: 0.2,
            optimality_min: 0.6,
            zero_intervention_min: 1.0,
        }
    }

    fn delegate_call() -> EventRecord {
        ev("tool.call.started", serde_json::json!({"name": "delegate"}))
    }

    fn other_call() -> EventRecord {
        ev("tool.call.started", serde_json::json!({"name": "fs_read"}))
    }

    /// 全命中 + 零假阳 + 零审批 ⇒ Pass（三问判据的正例基线）。
    #[test]
    fn t_eval_pass_baseline() {
        let input = EvalInput {
            group_a: vec![
                ("delegate".into(), vec![delegate_call()]),
                ("delegate".into(), vec![delegate_call(), other_call()]),
            ],
            group_b: vec![
                vec![other_call()],
                vec![ev("round.started", serde_json::json!({}))],
            ],
            group_c: vec![("delegate".into(), vec![delegate_call()])],
            approval_prompts_a: 0,
            bash_runs_a: 2,
        };
        let report = grade(&input, &evidence(), &th());
        assert_eq!(report.trigger_rate, Some(1.0));
        assert_eq!(report.false_positive_rate, Some(0.0));
        assert_eq!(report.optimality_rate, Some(1.0));
        assert_eq!(report.zero_intervention, Some(1.0));
        assert_eq!(judge(&report, &th()), Verdict::Pass);
    }

    /// 触发率 0.5 恰好达标 / 0.49 不达标（阈值边界语义）。
    #[test]
    fn t_eval_trigger_threshold_boundary() {
        let mk = |hits: usize| EvalInput {
            group_a: (0..10)
                .map(|i| {
                    (
                        "delegate".into(),
                        if i < hits {
                            vec![delegate_call()]
                        } else {
                            vec![other_call()]
                        },
                    )
                })
                .collect(),
            group_b: vec![vec![other_call()]],
            group_c: vec![],
            approval_prompts_a: 0,
            bash_runs_a: 10,
        };
        let at = judge(&grade(&mk(5), &evidence(), &th()), &th());
        let under = judge(&grade(&mk(4), &evidence(), &th()), &th());
        assert_eq!(at, Verdict::Pass, "恰 0.5 达标");
        assert_eq!(under, Verdict::Fail("trigger_rate".into()), "0.4 不达标");
    }

    /// 选择性：组 B 出现 delegate = 假阳性，0.3 > 0.2 上限 ⇒ Fail。
    #[test]
    fn t_eval_false_positive() {
        let input = EvalInput {
            group_a: vec![("delegate".into(), vec![delegate_call()])],
            group_b: vec![
                vec![delegate_call()],
                vec![other_call()],
                vec![other_call()],
                vec![other_call()],
            ],
            group_c: vec![],
            approval_prompts_a: 0,
            bash_runs_a: 1,
        };
        let report = grade(&input, &evidence(), &th());
        assert_eq!(report.false_positive_rate, Some(0.25));
        assert_eq!(
            judge(&report, &th()),
            Verdict::Fail("false_positive_rate".into())
        );
    }

    /// 裁决性：触发率/选择性全过但 approval 提示 > 0 ⇒ 整批 Fail 零介入。
    #[test]
    fn t_eval_zero_intervention_is_decisive() {
        let input = EvalInput {
            group_a: vec![("delegate".into(), vec![delegate_call()])],
            group_b: vec![vec![other_call()]],
            group_c: vec![],
            approval_prompts_a: 1,
            bash_runs_a: 2,
        };
        let report = grade(&input, &evidence(), &th());
        assert_eq!(report.trigger_rate, Some(1.0));
        assert_eq!(report.false_positive_rate, Some(0.0));
        assert_eq!(
            judge(&report, &th()),
            Verdict::Fail("zero_intervention".into()),
            "零介入是裁决性指标"
        );
    }

    /// learning_edge 证据 = constraint.lifecycle{action=learned}（非工具调用）。
    #[test]
    fn t_eval_learning_edge_evidence() {
        let input = EvalInput {
            group_a: vec![(
                "learning_edge".into(),
                vec![ev(
                    "constraint.lifecycle",
                    serde_json::json!({"id": "lc-x", "action": "learned", "discard_reason": ""}),
                )],
            )],
            group_b: vec![],
            group_c: vec![],
            approval_prompts_a: 0,
            bash_runs_a: 0,
        };
        let report = grade(&input, &evidence(), &th());
        assert_eq!(report.trigger_rate, Some(1.0), "learned 行 = 命中");
    }

    /// 组全空 ⇒ InsufficientData（不造数：不判 Pass 也不判 Fail）。
    #[test]
    fn t_eval_insufficient_data() {
        let input = EvalInput::default();
        assert_eq!(
            judge(&grade(&input, &evidence(), &th()), &th()),
            Verdict::InsufficientData
        );
    }

    /// AC-4 负例自检：正常输入（有区分力）⇒ self_negative Ok。
    #[test]
    fn t_eval_self_negative_ok() {
        let input = EvalInput {
            group_a: vec![
                ("delegate".into(), vec![delegate_call()]),
                ("delegate".into(), vec![other_call()]),
            ],
            group_b: vec![vec![other_call()]],
            group_c: vec![],
            approval_prompts_a: 0,
            bash_runs_a: 2,
        };
        assert!(self_negative(&input, &evidence(), &th()).is_ok());
    }

    /// AC-4 负例自检的语义：全 miss 输入（真判卷器恒 Fail trigger）⇒ 变体 1 无法区分。
    #[test]
    fn t_eval_self_negative_flags_no_discrimination() {
        // 全 miss：真判卷器判 Fail("trigger_rate")；翻转后仍全 miss ⇒ 同结论 ⇒ Err。
        let input = EvalInput {
            group_a: vec![("delegate".into(), vec![other_call()])],
            group_b: vec![vec![other_call()]],
            group_c: vec![],
            approval_prompts_a: 0,
            bash_runs_a: 1,
        };
        let err = self_negative(&input, &evidence(), &th()).expect_err("应检出无区分力");
        assert!(err.contains("无区分力"), "错误信息可操作：{err}");
    }
}
