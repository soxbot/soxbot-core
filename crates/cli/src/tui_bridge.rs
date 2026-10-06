//! RunEvent → TUI 动作映射（#94，纯逻辑可测）：7 态机的运行事件翻译层。

use soxbot_core::agent::RunEvent;
use soxbot_shell_tui::event::TuiEvent;
use soxbot_shell_tui::state::TuiState;

/// 单个 RunEvent 翻译出的 UI 动作（按序执行）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    /// 追加文本到流式区。
    Push(String),
    /// 状态机迁移。
    Transition(TuiEvent),
    /// 无动作（不影响 7 态）。
    Ignored,
    /// 多动作按序执行（tool 态文本：先迁移再入流）。
    Multi(Vec<UiAction>),
}

/// 把运行事件翻译为 UI 动作（`state` 为当前 7 态，用于 tool→producing 判定）。
pub fn translate_run_event(ev: &RunEvent, state: &TuiState) -> UiAction {
    match ev {
        RunEvent::TextDelta(t) => {
            if *state == TuiState::Tool {
                UiAction::Multi(vec![
                    UiAction::Transition(TuiEvent::ProducingStarted),
                    UiAction::Push(t.clone()),
                ])
            } else {
                UiAction::Push(t.clone())
            }
        }
        RunEvent::ToolStarted { .. } => UiAction::Transition(TuiEvent::ToolCalled),
        RunEvent::Usage {
            used,
            limit,
            input,
            output,
        } => UiAction::Transition(TuiEvent::Usage {
            used: *used,
            limit: *limit,
            input: *input,
            output: *output,
        }),
        RunEvent::Finished(outcome) => UiAction::Transition(match outcome {
            soxbot_core::agent::RunOutcome::Succeeded => TuiEvent::RunCompleted,
            soxbot_core::agent::RunOutcome::Failed(_)
            | soxbot_core::agent::RunOutcome::Cancelled => TuiEvent::RunFailed,
        }),
        RunEvent::RoundStarted(_) => UiAction::Ignored,
        // #112-P0：思考流与工具成败从无渲染（Ignored）变为推送臂——业主 F4：
        // thinking / 工具成败需可区分；样式包裹在 tui_session 推送出口（tui_style）。
        RunEvent::ReasoningDelta(t) => UiAction::Push(t.clone()),
        RunEvent::ToolFinished { name, ok, .. } => {
            UiAction::Push(format!("工具 {name} {}", if *ok { "成功" } else { "失败" }))
        }
        // #100-T6：节点生命周期 ⇒ 节点计数（不迁移 7 态——计数属旁路信息）。
        RunEvent::NodeStarted { done, total, .. } | RunEvent::NodeFinished { done, total, .. } => {
            UiAction::Transition(TuiEvent::NodeProgress {
                done: *done,
                total: *total,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-B10-1（#100-T6）：节点事件 ⇒ NodeProgress 迁移（不迁移 7 态——旁路信息）。
    #[test]
    fn node_events_translate_to_progress() {
        let st = TuiState::Thinking;
        let a = translate_run_event(
            &RunEvent::NodeFinished {
                node_id: "b".into(),
                ok: true,
                done: 2,
                total: 4,
            },
            &st,
        );
        assert_eq!(
            a,
            UiAction::Transition(TuiEvent::NodeProgress { done: 2, total: 4 })
        );
        let a2 = translate_run_event(
            &RunEvent::NodeStarted {
                node_id: "c".into(),
                done: 2,
                total: 4,
            },
            &st,
        );
        assert_eq!(
            a2,
            UiAction::Transition(TuiEvent::NodeProgress { done: 2, total: 4 })
        );
    }

    /// 文本增量：tool 态先产生产出迁移再入流（两动作按序）。
    #[test]
    fn text_delta_in_tool_state_yields_produce_then_push() {
        let a = translate_run_event(&RunEvent::TextDelta("hi".into()), &TuiState::Tool);
        match a {
            UiAction::Multi(v) => {
                assert_eq!(v.len(), 2);
                assert_eq!(v[0], UiAction::Transition(TuiEvent::ProducingStarted));
                assert_eq!(v[1], UiAction::Push("hi".into()));
            }
            other => panic!("{other:?}"),
        }
    }

    /// 文本增量：非 tool 态只入流（thinking 流式不迁移）。
    #[test]
    fn text_delta_in_thinking_state_pushes_only() {
        let a = translate_run_event(&RunEvent::TextDelta("hi".into()), &TuiState::Thinking);
        assert_eq!(a, UiAction::Push("hi".into()));
    }

    /// 工具/用量/完成/推理各事件映射正确。
    #[test]
    fn tool_usage_finished_and_ignored_map() {
        assert_eq!(
            translate_run_event(
                &RunEvent::ToolStarted {
                    name: "x".into(),
                    args: serde_json::Value::Null
                },
                &TuiState::Thinking
            ),
            UiAction::Transition(TuiEvent::ToolCalled)
        );
        assert_eq!(
            translate_run_event(
                &RunEvent::Usage {
                    used: 1,
                    limit: 2,
                    input: 1,
                    output: 0,
                },
                &TuiState::Thinking
            ),
            UiAction::Transition(TuiEvent::Usage {
                used: 1,
                limit: 2,
                input: 1,
                output: 0,
            })
        );
        assert_eq!(
            translate_run_event(
                &RunEvent::Finished(soxbot_core::agent::RunOutcome::Succeeded),
                &TuiState::Producing
            ),
            UiAction::Transition(TuiEvent::RunCompleted)
        );
        assert_eq!(
            translate_run_event(
                &RunEvent::Finished(soxbot_core::agent::RunOutcome::Cancelled),
                &TuiState::Producing
            ),
            UiAction::Transition(TuiEvent::RunFailed)
        );
        assert_eq!(
            translate_run_event(&RunEvent::ReasoningDelta("r".into()), &TuiState::Thinking),
            UiAction::Push("r".into())
        );
        assert_eq!(
            translate_run_event(&RunEvent::RoundStarted(1), &TuiState::Thinking),
            UiAction::Ignored
        );
        assert_eq!(
            translate_run_event(
                &RunEvent::ToolFinished {
                    name: "x".into(),
                    ok: true,
                    summary: String::new(),
                    duration_ms: 0
                },
                &TuiState::Tool
            ),
            UiAction::Push("工具 x 成功".into())
        );
        // #112-P0：工具失败也渲染（原 Ignored——业主 F4：工具成败需可区分）。
        assert_eq!(
            translate_run_event(
                &RunEvent::ToolFinished {
                    name: "y".into(),
                    ok: false,
                    summary: String::new(),
                    duration_ms: 0
                },
                &TuiState::Tool
            ),
            UiAction::Push("工具 y 失败".into())
        );
    }
}
