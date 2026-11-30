//! 7 态状态机（Epic #3 §4.7）：M1a = `idle/thinking/tool/approval/producing/done/failed`。
//!
//! 迁移表**严格按 §4.7 图 12 条边**逐条登记（裁定 #1），另补 2 条取消边
//! （tool→failed、approval→failed——Esc 级联取消，裁定 #2）。非法迁移报错，
//! 状态机是 UI 显示的总闸。
//!
//! ```text
//! idle → thinking → tool → approval（允许回 tool / 拒绝回 thinking）
//!                  ↘ producing → done
//! thinking/producing/tool/approval → failed → idle
//! done → idle
//! ```

use crate::event::TuiEvent;

/// TUI 状态（M1a 恰 7 态；queued/waiting-input 属 M1b——§4.7 统一口径）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiState {
    /// 待命（等待用户输入）。
    Idle,
    /// 思考中（模型流式输出）。
    Thinking,
    /// 执行工具。
    Tool,
    /// 等待审批（bash）。
    Approval,
    /// 写产物。
    Producing,
    /// 完成（短暂展示后经 AckReturn/UserSubmitted 回 idle）。
    Done,
    /// 失败/取消（同上回 idle）。
    Failed,
}

/// 非法迁移：状态机拒绝并给出「从哪来 × 收到什么」。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IllegalTransition {
    pub from: TuiState,
    pub event: TuiEvent,
}

impl std::fmt::Display for IllegalTransition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // **T6-1 判定**：诊断面（与 panic!/expect 同类）——生产路径对此 Err 一律忽略
        //（调用方仅测试断言它），非用户可见文案 ⇒ 不进三语文案表，单语英文
        //（与 `panic!` 消息同口径）。
        write!(
            f,
            "illegal transition: event {:?} rejected in state {:?} (§4.7 table)",
            self.event, self.from
        )
    }
}

/// 状态机：当前态 + 排队/用量两条**旁路提示**（不改变状态，裁定 #4/#5）。
#[derive(Debug, Clone)]
pub struct StateMachine {
    state: TuiState,
    /// 排队提示行（Some 时渲染层显示；进入非 Idle 运行态时清除）。
    pub queued_notice: Option<usize>,
    /// 最近一次用量上报（渲染层显示用量行）。
    pub usage: Option<(u64, u64)>,
    /// 累计真实 input/output token（#136 TUI-2：footer 计数段；`(0,0)` = 无真值）。
    pub usage_tokens: (u64, u64),
    /// 累计真实缓存分项 token（#198 T2：`(cache_read, cache_write)`；`(0,0)`=无真值）。
    pub usage_cache_tokens: (u64, u64),
    /// 节点进度（#100-T6；None = 无编排/单节点）。
    pub node_progress: Option<(usize, usize)>,
}

impl StateMachine {
    /// 初始态 idle。
    pub fn new() -> Self {
        Self {
            state: TuiState::Idle,
            queued_notice: None,
            usage: None,
            usage_tokens: (0, 0),
            usage_cache_tokens: (0, 0),
            node_progress: None,
        }
    }

    /// 当前态。
    pub fn state(&self) -> TuiState {
        self.state
    }

    /// 驱动：非法迁移返回 `IllegalTransition`（调用方决定如何呈现）。
    pub fn handle(&mut self, event: TuiEvent) -> Result<(), IllegalTransition> {
        // 旁路事件（裁定 #4/#5）：不改变状态。
        match event {
            TuiEvent::Queued { position } => {
                self.queued_notice = Some(position);
                return Ok(());
            }
            TuiEvent::Usage {
                used,
                limit,
                input,
                output,
                cache_read,
                cache_write,
            } => {
                self.usage = Some((used, limit));
                // #136 TUI-2：计数段**只认真实值**（`0` = 该 provider 没给 usage ⇒
                // 呈现层不显示该段；不估算 split、不造数）。
                self.usage_tokens = (input, output);
                // #198 T2：缓存分项同链入状态机（成本计价用）。
                self.usage_cache_tokens = (cache_read, cache_write);
                return Ok(());
            }
            TuiEvent::NodeProgress { done, total } => {
                self.node_progress = Some((done, total));
                return Ok(());
            }
            _ => {}
        }
        let next = self.transition(self.state, event.clone())?;
        // 进入运行态即清除排队提示（排队已结束）。
        if matches!(
            next,
            TuiState::Thinking | TuiState::Tool | TuiState::Approval | TuiState::Producing
        ) {
            self.queued_notice = None;
        }
        // 新 Run 启动即清上一轮节点进度（T6：计数属于单次 Run）。
        if next == TuiState::Thinking && self.state == TuiState::Idle {
            self.node_progress = None;
        }
        self.state = next;
        Ok(())
    }

    /// §4.7 迁移表（12 条边 + 2 条取消边 + 2 条回 idle 边 + 2 跳回 thinking）。
    fn transition(&self, from: TuiState, event: TuiEvent) -> Result<TuiState, IllegalTransition> {
        use TuiEvent::*;
        use TuiState::*;
        let next = match (from, event.clone()) {
            // §4.7 原图 12 条边
            (Idle, UserSubmitted) => Thinking, // idle --> thinking: 用户输入
            (Thinking, ToolCalled) => Tool,    // thinking --> tool: 需要工具
            (Tool, ApprovalRequired) => Approval, // tool --> approval: 命中审批（bash）
            (Approval, ApprovalAllowed) => Tool, // approval --> tool: 允许
            (Approval, ApprovalDenied) => Thinking, // approval --> thinking: 拒绝（换方案）
            (Tool, ProducingStarted) => Producing, // tool --> producing: 写产物
            (Producing, RunCompleted) => Done, // producing --> done
            (Thinking, RunCompleted) => Done,  // thinking --> done: 完成
            (Thinking, RunFailed) => Failed,   // thinking --> failed: 失败
            (Producing, RunFailed) => Failed,  // producing --> failed
            (Done, AckReturn) => Idle,         // done --> idle
            (Failed, AckReturn) => Idle,       // failed --> idle
            // 裁定 #2：Esc 级联取消（§4.9「已产出部分保留」）——补 4 条运行态取消边
            (Thinking, Cancelled) => Failed,
            (Tool, Cancelled) => Failed,
            (Approval, Cancelled) => Failed,
            (Producing, Cancelled) => Failed,
            // 裁定 #3：done/failed 两通道回 idle
            (Done, UserSubmitted) => Idle, // 第一跳（下一行走 Idle+UserSubmitted→Thinking）
            (Failed, UserSubmitted) => Idle,
            _ => return Err(IllegalTransition { from, event }),
        };
        Ok(next)
    }
}

impl Default for StateMachine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §4.7 图 12 条边逐条达成（TC-AC6-1 机测代理：迁移面全覆盖）。
    #[test]
    fn s4_7_diagram_edges_all_reachable() {
        let cases: &[(TuiState, TuiEvent, TuiState)] = &[
            (TuiState::Idle, TuiEvent::UserSubmitted, TuiState::Thinking),
            (TuiState::Thinking, TuiEvent::ToolCalled, TuiState::Tool),
            (
                TuiState::Tool,
                TuiEvent::ApprovalRequired,
                TuiState::Approval,
            ),
            (
                TuiState::Approval,
                TuiEvent::ApprovalAllowed,
                TuiState::Tool,
            ),
            (
                TuiState::Approval,
                TuiEvent::ApprovalDenied,
                TuiState::Thinking,
            ),
            (
                TuiState::Tool,
                TuiEvent::ProducingStarted,
                TuiState::Producing,
            ),
            (TuiState::Producing, TuiEvent::RunCompleted, TuiState::Done),
            (TuiState::Thinking, TuiEvent::RunCompleted, TuiState::Done),
            (TuiState::Thinking, TuiEvent::RunFailed, TuiState::Failed),
            (TuiState::Producing, TuiEvent::RunFailed, TuiState::Failed),
            (TuiState::Done, TuiEvent::AckReturn, TuiState::Idle),
            (TuiState::Failed, TuiEvent::AckReturn, TuiState::Idle),
        ];
        for (from, event, want) in cases {
            let m = StateMachine::new();
            // 从 new() 强制置为 from：直接走 handle 不便，故构造后逐段推进不可行——
            // 这里用 transition 语义等价验证：handle 前先通过合法路径不可达任意态，
            // 因此测试直接断言 transition 表（私有方法经模块内可见性访问）。
            let got = m.transition(*from, event.clone()).expect("合法边");
            assert_eq!(got, *want, "边 {:?} --{:?}--> 应达 {:?}", from, event, want);
        }
    }

    /// 全生命周期走查：idle→thinking→tool→approval→允许→producing→done→idle。
    #[test]
    fn full_happy_path_walkthrough() {
        let mut m = StateMachine::new();
        m.handle(TuiEvent::UserSubmitted).expect("1");
        assert_eq!(m.state(), TuiState::Thinking);
        m.handle(TuiEvent::ToolCalled).expect("2");
        m.handle(TuiEvent::ApprovalRequired).expect("3");
        assert_eq!(m.state(), TuiState::Approval);
        m.handle(TuiEvent::ApprovalAllowed).expect("4");
        m.handle(TuiEvent::ProducingStarted).expect("5");
        m.handle(TuiEvent::RunCompleted).expect("6");
        assert_eq!(m.state(), TuiState::Done);
        m.handle(TuiEvent::AckReturn).expect("7");
        assert_eq!(m.state(), TuiState::Idle);
    }

    /// 审批拒绝走「换方案」：approval→thinking→done→idle。
    #[test]
    fn approval_denied_returns_to_thinking() {
        let mut m = StateMachine::new();
        m.handle(TuiEvent::UserSubmitted).expect("1");
        m.handle(TuiEvent::ToolCalled).expect("2");
        m.handle(TuiEvent::ApprovalRequired).expect("3");
        m.handle(TuiEvent::ApprovalDenied).expect("4");
        assert_eq!(m.state(), TuiState::Thinking);
        m.handle(TuiEvent::RunCompleted).expect("5");
        m.handle(TuiEvent::AckReturn).expect("6");
        assert_eq!(m.state(), TuiState::Idle);
    }

    /// TC-AC6-2 机测代理：Esc（Cancelled）从 4 个运行态均达 failed，
    /// 再经 AckReturn 回 idle。
    #[test]
    fn tc_ac6_2_esc_cancels_from_any_running_state() {
        let paths: &[(Vec<TuiEvent>, TuiState)] = &[
            (vec![TuiEvent::UserSubmitted], TuiState::Thinking),
            (
                vec![TuiEvent::UserSubmitted, TuiEvent::ToolCalled],
                TuiState::Tool,
            ),
            (
                vec![
                    TuiEvent::UserSubmitted,
                    TuiEvent::ToolCalled,
                    TuiEvent::ApprovalRequired,
                ],
                TuiState::Approval,
            ),
            (
                vec![
                    TuiEvent::UserSubmitted,
                    TuiEvent::ToolCalled,
                    TuiEvent::ProducingStarted,
                ],
                TuiState::Producing,
            ),
        ];
        for (path, want_state) in paths {
            let mut m = StateMachine::new();
            for ev in path {
                m.handle(ev.clone()).expect("合法推进");
            }
            assert_eq!(&m.state(), want_state, "前置态");
            m.handle(TuiEvent::Cancelled).expect("Esc 必达 failed");
            assert_eq!(m.state(), TuiState::Failed);
            m.handle(TuiEvent::AckReturn).expect("回 idle");
            assert_eq!(m.state(), TuiState::Idle, "TC-AC6-2：取消后回到 idle");
        }
    }

    /// 裁定 #3：done/failed 下 UserSubmitted 两跳回 thinking（先落 idle）。
    #[test]
    fn user_submitted_from_done_and_failed_two_hop() {
        let mut m = StateMachine::new();
        m.handle(TuiEvent::UserSubmitted).expect("1");
        m.handle(TuiEvent::RunCompleted).expect("2");
        m.handle(TuiEvent::UserSubmitted).expect("两跳第一段");
        assert_eq!(m.state(), TuiState::Idle);
        m.handle(TuiEvent::UserSubmitted).expect("第二段");
        assert_eq!(m.state(), TuiState::Thinking);
        // failed 同理
        m.handle(TuiEvent::Cancelled).expect("3");
        assert_eq!(m.state(), TuiState::Failed);
        m.handle(TuiEvent::UserSubmitted).expect("两跳第一段");
        assert_eq!(m.state(), TuiState::Idle);
    }

    /// 非法迁移负例（裁定 #1）：至少 6 例必报错且不改变状态。
    #[test]
    fn illegal_transitions_rejected_and_state_unchanged() {
        let cases: &[(TuiState, TuiEvent)] = &[
            (TuiState::Idle, TuiEvent::ToolCalled),   // idle 不能直达 tool
            (TuiState::Idle, TuiEvent::RunCompleted), // idle 无 Run
            (TuiState::Tool, TuiEvent::RunCompleted), // tool 必须经 producing 到 done
            (TuiState::Approval, TuiEvent::ProducingStarted), // approval 不能直达 producing
            (TuiState::Thinking, TuiEvent::ApprovalRequired), // 审批必须经 tool
            (TuiState::Done, TuiEvent::ToolCalled),   // done 只能回 idle
            (TuiState::Idle, TuiEvent::Cancelled),    // idle 无可取消
        ];
        for (from, event) in cases {
            let m = StateMachine::new();
            let err = m
                .transition(*from, event.clone())
                .expect_err("非法迁移必拒");
            assert_eq!(err.from, *from);
            assert_eq!(err.event, *event);
        }
    }

    /// IllegalTransition 的 Display 可读（含 from/event 语义）。
    #[test]
    fn illegal_transition_display_is_actionable() {
        let e = IllegalTransition {
            from: TuiState::Idle,
            event: TuiEvent::ToolCalled,
        };
        let s = e.to_string();
        // **T6-1 判定**：诊断面单语英文（Display 与 panic!/expect 同类，生产路径忽略
        // Err；三语文案表只收**用户可见**面）。断言钉住语义可读性（from/event 都在）。
        assert!(s.contains("illegal transition"), "{s}");
        assert!(s.contains("Idle"), "{s}");
        assert!(s.contains("ToolCalled"), "{s}");
    }

    /// handle() 对非法迁移同样拒绝且状态保持不变。
    #[test]
    fn handle_rejects_illegal_without_state_change() {
        let mut m = StateMachine::new();
        let err = m
            .handle(TuiEvent::ToolCalled)
            .expect_err("idle 收 ToolCalled");
        assert_eq!(err.from, TuiState::Idle);
        assert_eq!(m.state(), TuiState::Idle, "拒绝后状态不变");
    }

    /// 裁定 #4：Queued 旁路——状态机不变 + 排队提示置位 + 进运行态清除（TC-AC11-2 承接）。
    #[test]
    fn queued_notice_is_bypass_and_cleared_on_run() {
        let mut m = StateMachine::new();
        m.handle(TuiEvent::Queued { position: 2 }).expect("排队");
        assert_eq!(m.state(), TuiState::Idle, "排队不设独立状态");
        assert_eq!(m.queued_notice, Some(2));
        m.handle(TuiEvent::UserSubmitted).expect("开跑");
        assert_eq!(m.state(), TuiState::Thinking);
        assert_eq!(m.queued_notice, None, "进入运行态即清除排队提示");
    }

    /// 裁定 #5：Usage 旁路——状态机不变 + 用量记录。
    #[test]
    fn usage_notice_is_bypass() {
        let mut m = StateMachine::new();
        m.handle(TuiEvent::Usage {
            used: 38_200,
            limit: 128_000,
            input: 30_000,
            output: 8_200,
            cache_read: 0,
            cache_write: 0,
        })
        .expect("用量");
        assert_eq!(m.state(), TuiState::Idle);
        assert_eq!(m.usage, Some((38_200, 128_000)));
        assert_eq!(m.usage_tokens, (30_000, 8_200), "计数分项入状态机");
    }
}
