//! RunEvent → TUI 动作映射（#94，纯逻辑可测）：7 态机的运行事件翻译层。

use soxbot_core::agent::RunEvent;
use soxbot_core::i18n::Key;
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
    /// 后台任务事件（不混入 scrollback；维护任务列表 + 渲染摘要行）。
    BgTask(BgTaskEvent),
    /// **ADR-033 D1**：subagent 生命周期事件（维护状态区树；同样不混入 scrollback）。
    Subagent(SubagentEvent),
}

/// Subagent UI 事件（从 RunEvent 翻译，驱动状态区树的增删改）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentEvent {
    /// 派生开始（树新增一个节点）。
    Started {
        id: String,
        role: Option<String>,
        goal: String,
        /// **状态区显示（业主 2B 裁定）**：子代理生效模型名（None = 未知）。
        model: Option<String>,
    },
    /// 子代理当前在跑什么工具（就地更新节点的 detail 段）。
    Progress {
        id: String,
        tool: String,
        /// 该工具自带的超时预算（与 runtime 看护线程的宽限窗同口径：
        /// 子代理在跑一个给了 600s 预算的命令时，300s 的「无进展」不该报卡住）。
        timeout_secs: Option<u64>,
    },
    /// 子代理活性心跳（业主 2026-12）：子 Run 仍有任意进展（轮次/正文增量/工具）。
    ///
    /// 状态区据此刷新「最近活动」并复位巡检 idle 计时——与 runtime 看护线程的
    /// 进展判定同源（同一份 `last_activity`），避免「纯思考时 TUI 误报卡住」。
    Heartbeat { id: String },
    /// 结束（就地更新为终态；终态项由上层延迟清理）。
    Finished {
        id: String,
        ok: bool,
        duration_ms: u64,
    },
}

/// 后台任务 UI 事件（从 RunEvent 翻译，驱动 TUI 任务列表更新）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BgTaskEvent {
    Queued {
        task_id: String,
        command: String,
    },
    Started {
        task_id: String,
        command: String,
    },
    Finished {
        task_id: String,
        exit_code: i32,
        summary: String,
        /// **S2（#bg-governance）**：死因 + 资源摘要（通知行用）。
        death_cause: soxbot_core::agent::bg_registry::DeathCause,
        peak_rss_kb: u64,
        elapsed_ms: u64,
    },
    Orphaned {
        task_id: String,
        command: String,
    },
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
            cache_read,
            cache_write,
        } => UiAction::Transition(TuiEvent::Usage {
            used: *used,
            limit: *limit,
            input: *input,
            output: *output,
            cache_read: *cache_read,
            cache_write: *cache_write,
        }),
        // #166：流中断重试——Push 中断标记行（不迁移 7 态；正文已在流式区，
        // 标记行告诉用户"这段是中断的半截，正在重试"）。
        // #169 T4-C：载荷是结构化错误体 ⇒ 按**生效语言**取词（旧形态 `reason` 已是中文串）。
        RunEvent::StreamInterrupted { reason, .. } => {
            UiAction::Push(Key::TuiStreamInterrupted.render(
                crate::tui_style::lang(),
                &[&reason.message(crate::tui_style::lang())],
            ))
        }
        // #152 T3：重试事件——Push 提示行（不迁移 7 态；禁止静默重试，AC-6）。
        // #169 T4-C：同上，按生效语言渲染。
        RunEvent::Retrying { attempt, reason } => UiAction::Push(Key::TuiRetrying.render(
            crate::tui_style::lang(),
            &[
                &attempt.to_string(),
                &reason.message(crate::tui_style::lang()),
            ],
        )),
        // B3（#180）：降档重试——Push 台账行（`note` 已是 zh 恒定机器面文本；
        // 与 Retrying 同组不迁移 7 态，禁止静默降档，ADR-018）。
        RunEvent::ThinkingDegraded { note, .. } => UiAction::Push(note.clone()),
        RunEvent::Finished(outcome) => UiAction::Transition(match outcome {
            soxbot_core::agent::RunOutcome::Succeeded => TuiEvent::RunCompleted,
            soxbot_core::agent::RunOutcome::Failed(_)
            | soxbot_core::agent::RunOutcome::Cancelled => TuiEvent::RunFailed,
        }),
        RunEvent::RoundStarted(_) => UiAction::Ignored,
        // #112-P0：思考流与工具成败从无渲染（Ignored）变为推送臂——业主 F4：
        // thinking / 工具成败需可区分；样式包裹在 tui_session 推送出口（tui_style）。
        RunEvent::ReasoningDelta(t) => UiAction::Push(t.clone()),
        // #136 TUI-4：工具**不再**只推一行「工具 x 成功/失败」——调用摘要 + 结果
        // 预览 + 三态背景由 `tool_render` 渲染成块（会话层用 `ToolStarted` 的 args
        // 与 `ToolFinished` 的 summary/耗时建**活块**）。此处保持 7 态不变（不迁移）。
        RunEvent::ToolFinished { .. } => UiAction::Ignored,
        // #151 T3（待渲染）：顾问完成事件——T2 先 Ignored，T3 改 Advising 行渲染。
        RunEvent::AdvisingFinished { .. } => UiAction::Ignored,
        // #197 T4：意图路由判定——**不迁移 7 态、不入 scrollback**。
        // 呈现面走两条不改历史流的通道：① journal `intent-route` 行（审计/回放）；
        // ② `push_event_line_raw` 的瞬时限时行（footer 上方，3 条上限，自动过期）。
        // 与 `Retrying`/`ThinkingDegraded` 同组：判定是过程信息，不是正文。
        RunEvent::IntentRouted { .. } => UiAction::Ignored,
        // decision-model S3：装配失败 warning——同 IntentRouted 过程信息组（Ignored；
        // 呈现由 tui_session 瞬时行通道负责）。
        RunEvent::IntentRoutedDisabled { .. } => UiAction::Ignored,
        // #211 A3：审批辅助建议——旁路观测事件，瞬时行走 push_event_line_raw。
        RunEvent::ApprovalAdvised { .. } => UiAction::Ignored,
        // #201 S1：工具集变化——瞬时行走 `push_event_line_raw`（同 IntentRouted：
        // 不迁 7 态、不入 scrollback，呈现由 tui_session 瞬时行通道负责）。
        RunEvent::ToolsetChanged { .. } => UiAction::Ignored,
        // #201 S2：粘性原因——过程信息（结算面而非正文），暂不上屏（journal
        // `run.stop_reason` 是消费面；TUI 呈现待后续需要时再接）。
        RunEvent::StopReason { .. } => UiAction::Ignored,
        // `intent-cache-echo` S2（D3=A）：生效模型回显——**瞬时行**通道消费
        //（`push_event_line_raw`：不迁 7 态、不入 scrollback；与 IntentRouted 同组，
        // 判定/生效模型是过程信息，不是正文）。
        RunEvent::EffectiveModel { .. } => UiAction::Ignored,
        // #207 M3：单元退回五元组——过程信息（结算面；journal `DelegateVerdict`
        // 行 + tool_result 的 [VERDICT] 段是消费面；不迁 7 态、不入 scrollback——
        // 失败信息已随 ToolFinished(ok=false) 呈现，避免双写）。
        RunEvent::DelegateVerdict { .. } => UiAction::Ignored,
        // #208 M4：学习边约束事件——过程信息（journal `ConstraintLifecycle` 行 +
        // `/view-prompt` 的约束段是消费面；不迁 7 态、不入 scrollback——零介入
        // 裁决要求默认静默，`/logs` 与 `/view-prompt` 可查即可）。
        RunEvent::ConstraintLifecycle { .. } => UiAction::Ignored,
        // **#232 M4**：产物登记——TUI 不在 scrollback 里另起一行（产物已由工具块
        // 的 `ToolFinished` 摘要呈现）；这是给协议/审计面的信号。
        RunEvent::ArtifactCreated { .. } => UiAction::Ignored,
        // #201 S4：准入拒绝走 tui_session 瞬时行通道（同 ToolsetChanged 判例）。
        RunEvent::PreStepRejected { .. } => UiAction::Ignored,
        // #100-T6：节点生命周期 ⇒ 节点计数（不迁移 7 态——计数属旁路信息）。
        RunEvent::NodeStarted { done, total, .. } | RunEvent::NodeFinished { done, total, .. } => {
            UiAction::Transition(TuiEvent::NodeProgress {
                done: *done,
                total: *total,
            })
        }
        // ADR-031 D9：后台任务事件 → BgTask 动作（不混入 scrollback）。
        RunEvent::BackgroundTaskQueued { task_id, command } => {
            UiAction::BgTask(BgTaskEvent::Queued {
                task_id: task_id.clone(),
                command: command.clone(),
            })
        }
        RunEvent::BackgroundTaskStarted { task_id, command } => {
            UiAction::BgTask(BgTaskEvent::Started {
                task_id: task_id.clone(),
                command: command.clone(),
            })
        }
        RunEvent::BackgroundTaskFinished {
            task_id,
            exit_code,
            summary,
            death_cause,
            peak_rss_kb,
            elapsed_ms,
        } => UiAction::BgTask(BgTaskEvent::Finished {
            task_id: task_id.clone(),
            exit_code: *exit_code,
            summary: summary.clone(),
            death_cause: *death_cause,
            peak_rss_kb: *peak_rss_kb,
            elapsed_ms: *elapsed_ms,
        }),
        RunEvent::BackgroundTaskOrphaned { task_id, command } => {
            UiAction::BgTask(BgTaskEvent::Orphaned {
                task_id: task_id.clone(),
                command: command.clone(),
            })
        }
        // #171 T1：steer 插话注入——Push 提示行（插话正文随模型响应自然呈现；
        // 提示行让用户知道"这条插话已在下一轮生效"）。
        RunEvent::SteerInjected { text } => {
            UiAction::Push(Key::TuiSteerInjected.render(crate::tui_style::lang(), &[text]))
        }
        // ADR-032：压缩完成事件——Push 提示行（M3 footer 接入；M1 先提示）。
        // #169 T4：文案入表（数字载荷原样）；与 `tui_session` 的异步压缩行**同链**
        // （§23.2：同一链必须一起翻，否则只翻一半）。
        RunEvent::Compacted {
            est_before,
            est_after,
            kept_messages,
            ..
        } => UiAction::Push(soxbot_core::i18n::Key::CompactDoneBrief.render(
            crate::tui_style::lang(),
            &[
                &est_before.to_string(),
                &est_after.to_string(),
                &kept_messages.to_string(),
            ],
        )),
        // #169 T4：能力降级提示（ADR-018 不静默）。
        //
        // ★ 这里修的是一个**既有真缺陷**：`Plan.notices` 从 #77 起就产出，但生产路径
        //   从未消费（`run.rs` 只读 `use_reasoning`/`use_tools`）⇒ `supportsTools: false`
        //   的模型**静默**变成纯文本对话。本臂把提示真正推给用户。
        //   载荷是结构化 `Notice`（键 + 原样模型名），按**生效语言**渲染
        //   （`tui_style::lang()`，与渲染层其余取词同源）。
        RunEvent::Notices { notices } => {
            let lang = crate::tui_style::lang();
            let mut lines = String::new();
            for n in notices {
                lines.push_str("⚠ ");
                lines.push_str(&n.render(lang));
                lines.push('\n');
            }
            UiAction::Push(lines)
        }
        // 业主方案 C（2026-11-06）：重试组三事件**保留 transcript 提示行**（Push，
        // 禁止静默重试 AC-6 的台账面），current events 合并行由 tui_session 的
        // 主循环分发前判定（合并口径需跨事件累积状态，翻译层是无状态纯函数）。
        // （下方 StreamInterrupted / Retrying / ThinkingDegraded 三臂语义不变。）
        // ADR-033 D1：subagent 生命周期 ⇒ 状态区树（不混入 scrollback——树是活状态，
        // 历史留在 transcript 的 `delegate` 工具块里）。
        RunEvent::SubagentStarted {
            id,
            role,
            goal,
            model,
            ..
        } => UiAction::Subagent(SubagentEvent::Started {
            id: id.clone(),
            role: role.clone(),
            goal: goal.clone(),
            model: model.clone(),
        }),
        RunEvent::SubagentProgress {
            id,
            tool,
            timeout_secs,
        } => UiAction::Subagent(SubagentEvent::Progress {
            id: id.clone(),
            tool: tool.clone(),
            timeout_secs: *timeout_secs,
        }),
        RunEvent::SubagentHeartbeat { id } => UiAction::Subagent(SubagentEvent::Heartbeat {
            id: id.clone(),
        }),
        RunEvent::SubagentFinished {
            id,
            ok,
            duration_ms,
        } => UiAction::Subagent(SubagentEvent::Finished {
            id: id.clone(),
            ok: *ok,
            duration_ms: *duration_ms,
        }),
        // 模型循环检测（业主 2026-11 Q7A）：Push 提示行（先提醒、再中止）。
        RunEvent::LoopGuard {
            signature,
            repeat_count,
            aborting,
        } => {
            let lang = crate::tui_style::lang();
            let key = if *aborting {
                Key::AgLoopAbort
            } else {
                Key::AgLoopRemind
            };
            UiAction::Push(key.render(
                lang,
                &[&repeat_count.to_string(), signature.as_str()],
            ))
        }
        // 超时预算升级（业主 2026-12）：Push 提示行（禁止静默放大预算，ADR-018）。
        RunEvent::TimeoutEscalated {
            unit,
            attempt,
            timeout_secs,
            exhausted,
        } => {
            let lang = crate::tui_style::lang();
            let key = if *exhausted {
                Key::AgTimeoutExhausted
            } else {
                Key::AgTimeoutEscalated
            };
            UiAction::Push(key.render(
                lang,
                &[unit.as_str(), &attempt.to_string(), &timeout_secs.to_string()],
            ))
        }
        // 运行级自动续跑（业主 2026-11 Q6A）：Push 提示行（禁止静默重试，ADR-018）。
        RunEvent::GuardianRestart {
            attempt,
            backoff_secs,
        } => {
            let lang = crate::tui_style::lang();
            if *attempt == 0 {
                UiAction::Push(Key::AgGuardianPaused.render(lang, &["3"]))
            } else {
                UiAction::Push(Key::AgGuardianRestart.render(
                    lang,
                    &[
                        &attempt.to_string(),
                        &soxbot_core::agent::MAX_RESTARTS.to_string(),
                        &backoff_secs.to_string(),
                    ],
                ))
            }
        }
        // 「中途叙述即停工」续跑：模型做过工具调用后只给了叙述、没带交付契约，
        // 主循环已注入提醒并续跑——Push 提示行（禁止静默，ADR-018）。与
        // `GuardianRestart` 不同源：此处是轮内未交付续跑（无退避、上限来自事件
        // 载荷 `max`），不得借用「错误续跑 n/3（0s 后重试）」文案。
        RunEvent::ContinueNoContract { attempt, max } => {
            let lang = crate::tui_style::lang();
            UiAction::Push(Key::AgContinueNoContractNotice.render(
                lang,
                &[&attempt.to_string(), &max.to_string()],
            ))
        }
        // **S4（longrun-stability）**：看门狗判「本轮卡住」（两轴文案不同——
        // 无进展可以续跑，墙钟预算耗尽不续跑；不区分就会误导业主）。
        RunEvent::RunStallDetected { axis, secs } => {
            let lang = crate::tui_style::lang();
            let key = match axis {
                soxbot_core::agent::StallAxis::Idle => Key::AgRunStallIdle,
                soxbot_core::agent::StallAxis::Wall => Key::AgRunStallWall,
            };
            UiAction::Push(key.render(lang, &[&secs.to_string()]))
        }
        // **S4**：账本用尽续跑预算 ⇒ 诚实暂停（旧实现静默 return，业主分不清
        // 「暂停」与「挂死」）。
        RunEvent::GuardianPaused { attempts } => {
            let lang = crate::tui_style::lang();
            UiAction::Push(Key::AgGuardianPauseNotice.render(lang, &[&attempts.to_string()]))
        }
        // **S9（安全 L4 / AC5）**：安全事件当场可见（Q4=A 的「当场可见」那一半；
        // 另一半是 journal `security.event` 落盘）。
        //
        // 类目 / 裁决用**稳定短名**（不译）：它们是机器面标识，翻译会让 `grep` 与
        // 审计对不上号；只有整句外壳按生效语言渲染。
        RunEvent::SecurityEvent {
            class,
            subject,
            decision,
            reason,
            ..
        } => {
            let lang = crate::tui_style::lang();
            UiAction::Push(Key::AgSecurityEvent.render(
                lang,
                &[
                    class.as_str(),
                    decision.as_str(),
                    subject.as_str(),
                    reason.as_str(),
                ],
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR-033 D1：subagent 三事件各自翻译成对应的 Subagent 动作（不混入 scrollback）。
    #[test]
    fn bg_task_events_translate_to_bg_actions() {
        let st = TuiState::Tool;
        assert_eq!(
            translate_run_event(
                &RunEvent::BackgroundTaskQueued {
                    task_id: "bg-1".into(),
                    command: "make".into(),
                },
                &st,
            ),
            UiAction::BgTask(BgTaskEvent::Queued {
                task_id: "bg-1".into(),
                command: "make".into(),
            })
        );
        assert_eq!(
            translate_run_event(
                &RunEvent::BackgroundTaskStarted {
                    task_id: "bg-1".into(),
                    command: "make".into(),
                },
                &st,
            ),
            UiAction::BgTask(BgTaskEvent::Started {
                task_id: "bg-1".into(),
                command: "make".into(),
            })
        );
        assert_eq!(
            translate_run_event(
                &RunEvent::BackgroundTaskFinished {
                    task_id: "bg-1".into(),
                    exit_code: 2,
                    summary: "boom".into(),
                    death_cause: soxbot_core::agent::bg_registry::DeathCause::Exit(2),
                    peak_rss_kb: 0,
                    elapsed_ms: 0,
                },
                &st,
            ),
            UiAction::BgTask(BgTaskEvent::Finished {
                task_id: "bg-1".into(),
                exit_code: 2,
                summary: "boom".into(),
                death_cause: soxbot_core::agent::bg_registry::DeathCause::Exit(2),
                peak_rss_kb: 0,
                elapsed_ms: 0,
            })
        );
        assert_eq!(
            translate_run_event(
                &RunEvent::BackgroundTaskOrphaned {
                    task_id: "bg-1".into(),
                    command: "make".into(),
                },
                &st,
            ),
            UiAction::BgTask(BgTaskEvent::Orphaned {
                task_id: "bg-1".into(),
                command: "make".into(),
            })
        );
    }

    /// ADR-033 D1：subagent 三事件各自翻译成对应的 Subagent 动作（不混入 scrollback）。
    #[test]
    fn subagent_events_translate_to_tree_actions() {
        let st = TuiState::Tool;
        let started = translate_run_event(
            &RunEvent::SubagentStarted {
                id: "sub-1".into(),
                role: Some("reviewer".into()),
                goal: "review the diff".into(),
                parent_id: "sess-p".into(),
                model: Some("deepseek-v4.1-flash".into()),
            },
            &st,
        );
        assert_eq!(
            started,
            UiAction::Subagent(SubagentEvent::Started {
                id: "sub-1".into(),
                role: Some("reviewer".into()),
                goal: "review the diff".into(),
                model: Some("deepseek-v4.1-flash".into()),
            })
        );

        let prog = translate_run_event(
            &RunEvent::SubagentProgress {
                id: "sub-1".into(),
                tool: "fs_read".into(),
                timeout_secs: None,
            },
            &st,
        );
        assert_eq!(
            prog,
            UiAction::Subagent(SubagentEvent::Progress {
                id: "sub-1".into(),
                tool: "fs_read".into(),
                timeout_secs: None,
            })
        );

        let fin = translate_run_event(
            &RunEvent::SubagentFinished {
                id: "sub-1".into(),
                ok: true,
                duration_ms: 1234,
            },
            &st,
        );
        assert_eq!(
            fin,
            UiAction::Subagent(SubagentEvent::Finished {
                id: "sub-1".into(),
                ok: true,
                duration_ms: 1234,
            })
        );

        // **业主 2026-12**：活性心跳 → Heartbeat 动作（只刷新活动计时，不入 scrollback）。
        let hb = translate_run_event(
            &RunEvent::SubagentHeartbeat {
                id: "sub-1".into(),
            },
            &st,
        );
        assert_eq!(
            hb,
            UiAction::Subagent(SubagentEvent::Heartbeat {
                id: "sub-1".into(),
            })
        );
    }

    /// **模型循环检测（业主 2026-11 Q7A）**：`LoopGuard` 两态各自 Push 提示行——
    /// 提醒型与中止型文本不同、均含重复次数与签名；三语各不相同（防半翻译）。
    #[test]
    fn loop_guard_events_push_distinct_lines() {
        let _g = crate::tui_style::test_lock_globals(); // 本测试 set_lang ⇒ 必须持锁
        let st = TuiState::Tool;
        let remind = translate_run_event(
            &RunEvent::LoopGuard {
                signature: "bash {}".into(),
                repeat_count: 3,
                aborting: false,
            },
            &st,
        );
        let abort = translate_run_event(
            &RunEvent::LoopGuard {
                signature: "bash {}".into(),
                repeat_count: 5,
                aborting: true,
            },
            &st,
        );
        let (UiAction::Push(a), UiAction::Push(b)) = (&remind, &abort) else {
            panic!("期望 Push：{remind:?} / {abort:?}");
        };
        assert_ne!(a, b, "提醒与中止必须是不同文案");
        assert!(a.contains('3') && b.contains('5'), "须含重复次数：{a} / {b}");
        assert!(a.contains("bash {}"), "须含签名：{a}");
        // 三语渲染都不为空且互不相同。
        let mut seen = Vec::new();
        for lang in [
            soxbot_core::i18n::Lang::Zh,
            soxbot_core::i18n::Lang::En,
            soxbot_core::i18n::Lang::Ja,
        ] {
            crate::tui_style::set_lang(lang);
            let UiAction::Push(line) = translate_run_event(
                &RunEvent::LoopGuard {
                    signature: "s".into(),
                    repeat_count: 3,
                    aborting: false,
                },
                &st,
            ) else {
                panic!("期望 Push");
            };
            assert!(!line.is_empty(), "{lang} 文案为空");
            seen.push(line);
        }
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        assert_eq!(seen.len(), 3);
        assert_ne!(seen[0], seen[1]);
        assert_ne!(seen[1], seen[2]);
    }

    /// **运行级自动续跑（业主 2026-11 Q6A）**：`GuardianRestart` 两臂——
    /// `attempt>0` = 续跑提示（含次数/上限/退避），`attempt==0` = 暂停提示（含次数）。
    #[test]
    fn guardian_restart_events_push_restart_and_pause_lines() {
        let _g = crate::tui_style::test_lock_globals(); // 本测试 set_lang ⇒ 必须持锁
        let st = TuiState::Tool;
        let restart = translate_run_event(
            &RunEvent::GuardianRestart {
                attempt: 2,
                backoff_secs: 4,
            },
            &st,
        );
        let pause = translate_run_event(
            &RunEvent::GuardianRestart {
                attempt: 0,
                backoff_secs: 0,
            },
            &st,
        );
        let (UiAction::Push(a), UiAction::Push(b)) = (&restart, &pause) else {
            panic!("期望 Push：{restart:?} / {pause:?}");
        };
        assert_ne!(a, b, "续跑与暂停必须是不同文案");
        assert!(a.contains('2') && a.contains('3') && a.contains('4'), "{a}");
        assert!(!b.is_empty(), "{b}");
        // 三语渲染非空。
        for lang in [
            soxbot_core::i18n::Lang::Zh,
            soxbot_core::i18n::Lang::En,
            soxbot_core::i18n::Lang::Ja,
        ] {
            crate::tui_style::set_lang(lang);
            let UiAction::Push(line) = translate_run_event(
                &RunEvent::GuardianRestart {
                    attempt: 1,
                    backoff_secs: 2,
                },
                &st,
            ) else {
                panic!("期望 Push");
            };
            assert!(!line.is_empty(), "{lang}");
        }
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
    }

    /// **「中途叙述即停工」续跑呈现**：`ContinueNoContract` 必须与
    /// `GuardianRestart` 文案严格区分——前者是轮内未交付续跑（不含退避秒数、
    /// 不含 `MAX_RESTARTS` 上限语义），后者是整轮错误后的续跑。共用文案会把
    /// 未交付误报成「错误续跑 n/3（0s 后重试）」。
    #[test]
    fn continue_no_contract_pushes_distinct_notice_from_guardian_restart() {
        let _g = crate::tui_style::test_lock_globals(); // 本测试 set_lang ⇒ 必须持锁
        let st = TuiState::Tool;
        let notice = translate_run_event(
            &RunEvent::ContinueNoContract {
                attempt: 1,
                max: 3,
            },
            &st,
        );
        let restart = translate_run_event(
            &RunEvent::GuardianRestart {
                attempt: 1,
                backoff_secs: 0,
            },
            &st,
        );
        let (UiAction::Push(a), UiAction::Push(b)) = (&notice, &restart) else {
            panic!("期望 Push：{notice:?} / {restart:?}");
        };
        assert_ne!(a, b, "未交付续跑与错误续跑文案不得相同");
        assert!(a.contains('1') && a.contains('3'), "含 attempt/max：{a}");
        assert!(
            !a.contains("0s") && !a.contains("(0s"),
            "未交付续跑无退避，不得冒充错误续跑的 0s 形态：{a}"
        );
        // 三语渲染非空且互不相同（防半翻译 / 占位符残留）。
        let mut seen = Vec::new();
        for lang in [
            soxbot_core::i18n::Lang::Zh,
            soxbot_core::i18n::Lang::En,
            soxbot_core::i18n::Lang::Ja,
        ] {
            crate::tui_style::set_lang(lang);
            let UiAction::Push(line) = translate_run_event(
                &RunEvent::ContinueNoContract {
                    attempt: 2,
                    max: 3,
                },
                &st,
            ) else {
                panic!("期望 Push");
            };
            assert!(!line.is_empty(), "{lang} 文案为空");
            assert!(!line.contains("{}"), "占位符未替换：{line}");
            seen.push(line);
        }
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        assert_eq!(seen.len(), 3);
        assert_ne!(seen[0], seen[1]);
        assert_ne!(seen[1], seen[2]);
    }

    /// **S4 验收②**：`RunStallDetected` 两轴文案不同（无进展可续跑 / 墙钟不续跑），
    /// `GuardianPaused` 单独一条（耗尽暂停）——三者三语都不为空。
    #[test]
    fn s4_stall_and_pause_events_push_distinct_lines() {
        let _g = crate::tui_style::test_lock_globals();
        let st = TuiState::Tool;
        let idle = translate_run_event(
            &RunEvent::RunStallDetected {
                axis: soxbot_core::agent::StallAxis::Idle,
                secs: 300,
            },
            &st,
        );
        let wall = translate_run_event(
            &RunEvent::RunStallDetected {
                axis: soxbot_core::agent::StallAxis::Wall,
                secs: 3600,
            },
            &st,
        );
        let paused = translate_run_event(&RunEvent::GuardianPaused { attempts: 3 }, &st);
        let (UiAction::Push(a), UiAction::Push(b), UiAction::Push(c)) = (&idle, &wall, &paused)
        else {
            panic!("期望 Push：{idle:?} / {wall:?} / {paused:?}");
        };
        assert_ne!(a, b, "无进展与墙钟必须不同（前者可续跑、后者不续跑）");
        assert!(a.contains("300") && b.contains("3600"), "{a} / {b}");
        assert_ne!(b, c, "墙钟与暂停必须不同");
        assert!(c.contains('3'), "暂停文案须含次数：{c}");
        // 三语渲染非空（防半翻译）。
        for lang in [
            soxbot_core::i18n::Lang::Zh,
            soxbot_core::i18n::Lang::En,
            soxbot_core::i18n::Lang::Ja,
        ] {
            crate::tui_style::set_lang(lang);
            for ev in [
                RunEvent::RunStallDetected {
                    axis: soxbot_core::agent::StallAxis::Idle,
                    secs: 1,
                },
                RunEvent::RunStallDetected {
                    axis: soxbot_core::agent::StallAxis::Wall,
                    secs: 1,
                },
                RunEvent::GuardianPaused { attempts: 1 },
            ] {
                let UiAction::Push(line) = translate_run_event(&ev, &st) else {
                    panic!("期望 Push");
                };
                assert!(!line.is_empty(), "{lang}");
                assert!(!line.contains("{}"), "占位符未替换：{line}");
            }
        }
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
    }

    /// **超时预算升级（业主 2026-12）**：`TimeoutEscalated` 两态各自 Push 提示行——
    /// 升级型与用尽型文本不同、均含单元名与秒数；三语渲染都不为空。
    #[test]
    fn timeout_escalated_events_push_distinct_lines() {
        let _g = crate::tui_style::test_lock_globals(); // 本测试 set_lang ⇒ 必须持锁
        let st = TuiState::Tool;
        let esc = translate_run_event(
            &RunEvent::TimeoutEscalated {
                unit: "bash".into(),
                attempt: 2,
                timeout_secs: 600,
                exhausted: false,
            },
            &st,
        );
        let exhausted = translate_run_event(
            &RunEvent::TimeoutEscalated {
                unit: "bash".into(),
                attempt: 3,
                timeout_secs: 1200,
                exhausted: true,
            },
            &st,
        );
        let (UiAction::Push(a), UiAction::Push(b)) = (&esc, &exhausted) else {
            panic!("期望 Push：{esc:?} / {exhausted:?}");
        };
        assert_ne!(a, b, "升级与用尽必须是不同文案");
        assert!(a.contains("bash") && a.contains("600"), "{a}");
        assert!(b.contains("bash") && b.contains("1200"), "{b}");
        // 三语渲染非空且互不相同。
        let mut seen = Vec::new();
        for lang in [
            soxbot_core::i18n::Lang::Zh,
            soxbot_core::i18n::Lang::En,
            soxbot_core::i18n::Lang::Ja,
        ] {
            crate::tui_style::set_lang(lang);
            let UiAction::Push(line) = translate_run_event(
                &RunEvent::TimeoutEscalated {
                    unit: "bash".into(),
                    attempt: 2,
                    timeout_secs: 600,
                    exhausted: false,
                },
                &st,
            ) else {
                panic!("期望 Push");
            };
            assert!(!line.is_empty(), "{lang} 文案为空");
            seen.push(line);
        }
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
        assert_eq!(seen.len(), 3);
        assert_ne!(seen[0], seen[1]);
        assert_ne!(seen[1], seen[2]);
    }

    /// 子代理事件**不得**推动 7 态状态机（它们是旁路观测面，不是 Run 生命周期）。
    #[test]
    fn subagent_events_do_not_transition_state() {
        let st = TuiState::Thinking;
        for ev in [
            RunEvent::SubagentStarted {
                id: "x".into(),
                role: None,
                goal: "g".into(),
                parent_id: String::new(),
                model: None,
            },
            RunEvent::SubagentProgress {
                id: "x".into(),
                tool: "t".into(),
                timeout_secs: None,
            },
            RunEvent::SubagentFinished {
                id: "x".into(),
                ok: false,
                duration_ms: 0,
            },
        ] {
            match translate_run_event(&ev, &st) {
                UiAction::Subagent(_) => {}
                other => panic!("不应产生 {other:?}"),
            }
        }
    }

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

    /// #152 T3（AC-6）：Retrying ⇒ 提示行入流（不迁移 7 态；禁止静默重试）。
    ///
    /// ★ 必须持全局锁：断言的是 **zh 面**文案，而渲染经 `tui_style::lang()`
    /// （全局态）。#169 T5-C 的守卫测试会用 `Lang::Ja`/`En` 渲染，并发改全局态
    /// ⇒ 实测在 llvm-cov 全量并发下渲染出日文（`⟳ 2 回目の再試行：…`）导致红。
    #[test]
    fn retrying_translates_to_push_line() {
        let _g = crate::tui_style::test_lock_globals();
        let a = translate_run_event(
            &RunEvent::Retrying {
                attempt: 2,
                reason: soxbot_core::provider::ProviderError::Timeout {
                    phase: soxbot_core::provider::TimeoutPhase::Idle,
                    elapsed: std::time::Duration::from_secs(60),
                },
            },
            &TuiState::Thinking,
        );
        match a {
            UiAction::Push(line) => {
                assert!(line.contains("第 2 次重试"), "{line}");
                assert!(line.contains("T_idle"), "{line}");
            }
            other => panic!("期望 Push，得到 {other:?}"),
        }
    }

    /// B3（#180）：降档事件 ⇒ 台账行入流（`note` 原样透传；不迁移 7 态）。
    #[test]
    fn thinking_degraded_translates_to_push_note() {
        let a = translate_run_event(
            &RunEvent::ThinkingDegraded {
                from: "high".into(),
                to: "medium".into(),
                note: "降档行".into(),
            },
            &TuiState::Thinking,
        );
        assert_eq!(a, UiAction::Push("降档行".into()));
    }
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
                    cache_read: 0,
                    cache_write: 0,
                },
                &TuiState::Thinking
            ),
            UiAction::Transition(TuiEvent::Usage {
                used: 1,
                limit: 2,
                input: 1,
                output: 0,
                cache_read: 0,
                cache_write: 0,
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
        // #136 TUI-4：工具结束不推文本行（块渲染接管），也不迁移 7 态。
        for ok in [true, false] {
            assert_eq!(
                translate_run_event(
                    &RunEvent::ToolFinished {
                        name: "x".into(),
                        ok,
                        summary: "s".into(),
                        duration_ms: 7
                    },
                    &TuiState::Tool
                ),
                UiAction::Ignored
            );
        }
    }

    /// #169 T4：能力降级提示按**生效语言**渲染（不得恒中文），且模型名原样。
    ///
    /// ★ 变异验证：把 `n.render(lang)` 改成 `n.render(Lang::Zh)` ⇒ 本条红。
    ///
    /// ★★ **必须持全局态锁**：本测试改 `tui_style::LANG`（进程级静态）。不持锁就会在
    ///   并行测试里插进别人的断言之间 ⇒ 随机红（#136 TUI-2 已立的纪律；本测试首版
    ///   漏了，自查时补上）。`test_lock_globals()` 取锁即把全局态复位到基线，
    ///   因此**不需要**在末尾手工还原。
    #[test]
    fn t4_notices_render_in_the_active_language() {
        use soxbot_core::i18n::Lang;
        use soxbot_core::provider::capability::Notice;

        let _g = crate::tui_style::test_lock_globals();

        let ev = RunEvent::Notices {
            notices: vec![Notice::ToolsDowngraded {
                model: "glm-4.6".into(),
            }],
        };
        // 三个语种各测一遍：`tui_style` 是全局态，测试里显式置位再断言。
        for (lang, marker) in [
            (Lang::Zh, "不支持工具"),
            (Lang::En, "does not support tool calling"),
            (Lang::Ja, "ツール呼び出しに未対応"),
        ] {
            crate::tui_style::set_lang(lang);
            let a = translate_run_event(&ev, &TuiState::Thinking);
            let UiAction::Push(line) = a else {
                panic!("期望 Push，得到 {a:?}");
            };
            assert!(line.contains(marker), "{lang}: {line}");
            assert!(line.contains("glm-4.6"), "载荷必须原样：{line}");
            // 不得串味：en 面不得含汉字。
            if lang == Lang::En {
                assert!(
                    !line.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                    "en 面不得含汉字：{line}"
                );
            }
        }
    }

    /// T4：压缩完成行（`Compacted`）三语渲染 + 数字载荷原样。
    ///
    /// # 为什么必须测「三面」而不是只测 zh
    ///
    /// 这条行有两个消费点（本臂的 `📦 已压缩` 与 `tui_session` 的 `✔ 上下文已压缩`），
    /// 本片按 §23.2 同链一起翻。只测 zh 的话，en/ja 面可以是任意中文占位而全绿 ——
    /// 那是「守卫看着有，实际恒真」。故三语逐个断言关键词 + 数字。
    #[test]
    fn t4_compact_brief_follows_active_language() {
        use soxbot_core::i18n::Lang;

        let _g = crate::tui_style::test_lock_globals();

        let ev = RunEvent::Compacted {
            est_before: 1200,
            est_after: 300,
            kept_messages: 7,
            compact_cost_tokens: 42,
        };
        for (lang, markers) in [
            (Lang::Zh, vec!["已压缩", "1200", "300", "7"]),
            (Lang::En, vec!["compacted", "1200", "300", "7"]),
            (Lang::Ja, vec!["圧縮", "1200", "300", "7"]),
        ] {
            crate::tui_style::set_lang(lang);
            let a = translate_run_event(&ev, &TuiState::Thinking);
            let UiAction::Push(line) = a else {
                panic!("期望 Push，得到 {a:?}");
            };
            for m in markers {
                assert!(line.contains(m), "{lang} 缺 {m}：{line}");
            }
            if lang == Lang::En {
                assert!(
                    !line.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                    "en 面不得含汉字：{line}"
                );
                assert!(!line.contains('：'), "en 面不得含全角冒号：{line}");
            }
        }
        crate::tui_style::set_lang(Lang::Zh);
    }

    /// #169 T4-C：重试/流中断行的载荷是**结构化错误体**，三语可取词、en 面无 CJK。
    ///
    /// # 本条为什么必须存在
    ///
    /// 旧形态 `reason: String` 在流失败那一刻就铸成中文 ⇒ 呈现层只能原样透传。
    /// 改成载荷 `ProviderError` 之后，**若呈现层忘了走 `message(lang)`**（例如图省事写
    /// `reason.to_string()`），en 面会立刻混入中文——本条就是那道拦截。
    ///
    /// ★ 变异验证：把 `reason.message(...)` 改回 `reason.to_string()` ⇒ 本条在 En/Ja 红。
    #[test]
    fn t4c_retry_lines_follow_active_language() {
        use soxbot_core::i18n::Lang;
        let _g = crate::tui_style::test_lock_globals();
        let timeout = soxbot_core::provider::ProviderError::Timeout {
            phase: soxbot_core::provider::TimeoutPhase::Idle,
            elapsed: std::time::Duration::from_secs(60),
        };
        let evs = [
            RunEvent::Retrying {
                attempt: 2,
                reason: timeout.clone(),
            },
            RunEvent::StreamInterrupted {
                partial_text: "半截".to_string(),
                reason: timeout.clone(),
            },
        ];
        for ev in &evs {
            for (lang, marker) in [
                (Lang::Zh, "重试"),
                (Lang::En, "retry"),
                (Lang::Ja, "再試行"),
            ] {
                crate::tui_style::set_lang(lang);
                let a = translate_run_event(ev, &TuiState::Thinking);
                let UiAction::Push(line) = a else {
                    panic!("期望 Push，得到 {a:?}");
                };
                if matches!(ev, RunEvent::Retrying { .. }) {
                    assert!(line.contains(marker), "{lang} 缺 {marker}：{line}");
                }
                if lang == Lang::En {
                    assert!(
                        !line.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                        "en 面不得含汉字（半翻译）：{line}"
                    );
                    assert!(!line.contains('：'), "en 面不得含全角冒号：{line}");
                }
            }
        }
        crate::tui_style::set_lang(Lang::Zh);
    }
    /// **S9 验收 AC5**：安全事件当场可见——三语都不为空，且**类目/裁决用稳定短名**
    /// （不译：翻译会让 `grep` 与审计对不上号）。
    #[test]
    fn s9_security_event_renders_three_langs_with_stable_tokens() {
        let _g = crate::tui_style::test_lock_globals();
        let ev = RunEvent::SecurityEvent {
            class: soxbot_core::agent::SecurityClass::SensitiveOutbound,
            subject: "evil.example".into(),
            decision: soxbot_core::agent::SecurityDecision::Denied,
            reason: "sensitive-outbound".into(),
            hash: Some("deadbeef".into()),
        };
        let st = TuiState::Producing;
        for lang in [
            soxbot_core::i18n::Lang::Zh,
            soxbot_core::i18n::Lang::En,
            soxbot_core::i18n::Lang::Ja,
        ] {
            crate::tui_style::set_lang(lang);
            let UiAction::Push(line) = translate_run_event(&ev, &st) else {
                panic!("安全事件必须 Push 一行：{lang:?}");
            };
            assert!(!line.is_empty(), "三语都不为空：{lang:?}");
            // 稳定短名**不译**（机器面锚点）。
            assert!(
                line.contains("sensitive_outbound"),
                "类目短名必须原样出现：{lang:?} → {line}"
            );
            assert!(
                line.contains("denied"),
                "裁决短名必须原样出现：{lang:?} → {line}"
            );
            assert!(
                line.contains("evil.example"),
                "对象（host）必须出现：{lang:?} → {line}"
            );
            assert!(
                line.contains("sensitive-outbound"),
                "原因键必须出现：{lang:?} → {line}"
            );
        }
        crate::tui_style::set_lang(soxbot_core::i18n::Lang::Zh);
    }
}
