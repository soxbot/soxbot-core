//! RunReport（裁定 #7）：T10 最小交付契约 3 项的原料。
//!
//! 契约映射（T10 消费）：① 一句话结论 ← `final_text`；② 产物绝对路径 ←
//! `artifacts`；③ 未完成/风险 ← `bash_denials` + `failure`（§4.6/§4.8：
//! 失败也要交付、拒绝不静默）。

use std::path::PathBuf;

use super::events::RunOutcome;

/// 一次 Run 的完整报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub outcome: RunOutcome,
    /// 累计正文（各轮 TextDelta 拼接；取消时为已产出部分）。
    pub final_text: String,
    /// 实际发生的轮次数（含最后一轮）。
    pub rounds: usize,
    /// fs_write/fs_edit 成功产物的绝对路径（契约②）。
    pub artifacts: Vec<PathBuf>,
    /// 实际执行的工具调用次数（含失败的）。
    pub tool_calls_executed: usize,
    /// bash 审批拒绝快照（契约③原料——§4.6 拒绝不静默）。
    pub bash_denials: Vec<String>,
    /// 循环级失败原因（provider/轮次上限/截断/协议）。
    pub failure: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 报告默认构造与字段可达（T10 消费形状）。
    #[test]
    fn report_fields_reachable() {
        let r = RunReport {
            outcome: RunOutcome::Succeeded,
            final_text: "完成".into(),
            rounds: 2,
            artifacts: vec!["/tmp/x".into()],
            tool_calls_executed: 3,
            bash_denials: vec!["拒绝".into()],
            failure: None,
        };
        assert_eq!(r.artifacts.len(), 1);
        assert!(r.failure.is_none());
    }
}
