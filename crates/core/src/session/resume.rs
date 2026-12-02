//! 会话恢复重放器（#100-T5，AC-5/AC-6；D-1/F-7 业主裁定）。
//!
//! **职责边界**：从 journal 事件流**被动重建** Run 图记账（节点相位/结果/目标指纹）——
//! **绝不执行**（D-1：恢复态一致 ⇒ 停挂起 ⇒ 用户显式续跑；执行只发生在 runtime
//! 的显式续跑入口）。本模块纯函数式消费 `EventRecord`，无 IO、无副作用。
//!
//! **fail-closed 口径**（F-7 定稿）：已知事件集白名单（M1a 词汇 + M1b 节点生命周期）；
//! 遇未知 kind ⇒ `Err(UnknownEvent{kind, seq})`——**不静默跳过**；节点事件负载残缺
//! ⇒ `Err(BadPayload{...})`。前向兼容由 migrate 迁移路径承担（M1a 既有模式）。
//!
//! **幂等键**（§4.4）：会话内 `node_id + 目标指纹`——指纹为节点有效目标（树父契约
//! 前缀 + goal）的 FNV-1a 64 hex（与 [`crate::session::artifact`] 同源实现）。
//! 显式续跑时指纹一致 ⇒ 复用既有结果；漂移 ⇒ 重执行。

use std::collections::HashMap;
use std::fmt;

use super::artifact::fnv1a_hex;
use super::model::{EventRecord, RunState};

/// 节点相位（journal 重放视角；与 runtime `NodeAccounting` 语义对齐——
/// core 不依赖 runtime，此处独立定义，映射由 runtime 消费方承担）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodePhase {
    /// 已启动未终结（中断现场）。
    Started,
    /// 执行成功（结果可复用——幂等键一致时）。
    Succeeded,
    /// 执行失败（未完成 ⇒ 显式续跑时重执行）。
    Failed,
    /// 被传播跳过（未完成 ⇒ 续跑时按拓扑重推）。
    Skipped,
    /// 取消（未完成 ⇒ 续跑时重执行）。
    Cancelled,
}

/// 单节点重放记账。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeReplay {
    pub phase: NodePhase,
    /// 交付契约（Succeeded 才有；显式续跑的幂等复用原料）。
    pub result: Option<String>,
    /// 节点有效目标指纹（幂等键半边；None = 旧格式无指纹 ⇒ 续跑时重执行）。
    pub goal_hash: Option<String>,
}

/// 重放模式（AC-6）：无节点事件 = M1a 单节点 Run。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayMode {
    /// M1a 形态：无 `node.*` 事件（单节点 Run 语义）。
    SingleNode,
    /// M1b 形态：含节点生命周期事件。
    Graph,
}

/// 重放重建的会话 Run 状态（被动快照；执行决策归 runtime）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeState {
    pub mode: ReplayMode,
    /// 节点记账（Graph 模式；SingleNode 为空表）。
    pub nodes: HashMap<String, NodeReplay>,
    /// 最近一次 run.state 记账（若有）。
    pub last_run_state: Option<RunState>,
    /// 消费的事件数（诊断）。
    pub events_consumed: usize,
}

/// 重放错误（fail-closed；含定位元素）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeError {
    /// 未知事件 kind（F-7：不静默跳过）。
    UnknownEvent { kind: String, seq: u64 },
    /// 已知事件但负载残缺。
    BadPayload {
        kind: String,
        seq: u64,
        detail: String,
    },
}

impl ResumeError {
    /// 按语言渲染（唯一取词入口；zh 面与迁移前逐字节一致）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::UnknownEvent { kind, seq } => {
                Key::SesRsmUnknownKind.render(lang, &[&format!("{kind:?}"), &seq.to_string()])
            }
            Self::BadPayload { kind, seq, detail } => Key::SesRsmPayloadMalformed
                .render(lang, &[&format!("{kind:?}"), &seq.to_string(), detail]),
        }
    }
}

impl fmt::Display for ResumeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // 恒 zh（journal 面判例）。
        f.write_str(&self.message(crate::i18n::Lang::Zh))
    }
}

impl std::error::Error for ResumeError {}

/// 已知事件白名单（F-7）：M1a 既有词汇 + AgentEvent 三态 + M1b 节点生命周期。
///
/// #151：补登 `tool.call.finished`（既有遗漏——journal 由 runtime 写入但白名单未列）
/// 与 `advising.finished`（顾问完成事件），保 AC-8「回放 = 实发一致」。
const KNOWN_KINDS: &[&str] = &[
    "run.queued",
    "run.queue",
    "tool.call.started",
    "tool.call.finished",
    "advising.finished",
    // #201 S2：终局语义化原因（journal 由 runtime 写入——白名单同步，#151 遗漏判例）。
    "run.stop_reason",
    "queued",
    "ask_user",
    "waiting_input",
    "node.started",
    "node.finished",
];

/// 从 journal 事件流重建 Run 记账（被动；fail-closed）。
///
/// # Errors
/// 未知 kind（F-7）或节点事件负载残缺 ⇒ [`ResumeError`]。
pub fn replay(events: &[EventRecord]) -> Result<ResumeState, ResumeError> {
    let mut state = ResumeState {
        mode: ReplayMode::SingleNode,
        nodes: HashMap::new(),
        last_run_state: None,
        events_consumed: 0,
    };
    for ev in events {
        if !KNOWN_KINDS.contains(&ev.kind.as_str()) {
            return Err(ResumeError::UnknownEvent {
                kind: ev.kind.clone(),
                seq: ev.seq,
            });
        }
        state.events_consumed += 1;
        match ev.kind.as_str() {
            "node.started" => {
                state.mode = ReplayMode::Graph;
                let node_id = node_id_of(ev)?;
                state.nodes.insert(
                    node_id,
                    NodeReplay {
                        phase: NodePhase::Started,
                        result: None,
                        goal_hash: None,
                    },
                );
            }
            "node.finished" => {
                state.mode = ReplayMode::Graph;
                let node_id = node_id_of(ev)?;
                let ok = ev
                    .payload
                    .get("ok")
                    .and_then(serde_json::Value::as_bool)
                    .ok_or_else(|| {
                        bad(
                            ev,
                            crate::i18n::Key::SesRsmMissingOk.get(crate::i18n::Lang::Zh),
                        )
                    })?;
                let result = ev
                    .payload
                    .get("contract")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                let goal_hash = ev
                    .payload
                    .get("goal_hash")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                let status = ev.payload.get("status").and_then(serde_json::Value::as_str);
                // 相位判定：ok ⇒ Succeeded；否则按 status 细分（缺省 Failed）。
                // skipped 节点无 Started 先驱亦合法（跳过语义）。
                let phase = if ok {
                    NodePhase::Succeeded
                } else {
                    match status {
                        Some("skipped") => NodePhase::Skipped,
                        Some("cancelled") => NodePhase::Cancelled,
                        _ => NodePhase::Failed,
                    }
                };
                state.nodes.insert(
                    node_id,
                    NodeReplay {
                        phase,
                        result: if ok { result } else { None },
                        goal_hash,
                    },
                );
            }
            // #201 S2：确认可读（记账归既有路径——白名单只保证「读得懂」）。
            //
            // ★ 本臂修的是一个**既有缺陷**（非 #201 引入）：`tool.call.finished` /
            //   `advising.finished` 早已登记进 `KNOWN_KINDS`（#151 补登），却从未在
            //   本 match 中出现 ⇒ 一旦回放到这两类事件就落 `other =>` 的
            //   `unreachable!()` **panic**。此处一并归入「确认可读」臂。
            "run.stop_reason" | "advising.finished" | "tool.call.finished" => {}
            "run.queued" | "run.queue" | "tool.call.started" | "queued" | "ask_user"
            | "waiting_input" => {
                // M1a 词汇：重放器只确认可读，记账归既有 store.resume 消息回放路径。
                if ev.kind == "run.queued" || ev.kind == "run.queue" {
                    state.last_run_state = Some(RunState::Queued);
                }
            }
            other => {
                // 白名单穷尽 match：新增 kind 忘记登记 ⇒ 编译失败（与 #67 同纪律）。
                unreachable!("白名单未穷尽：{other}（KNOWN_KINDS 与 match 不同步）");
            }
        }
    }
    Ok(state)
}

/// 显式续跑的幂等判定（D-1/§4.4）：节点目标指纹一致 ⇒ 可复用既有结果。
///
/// `effective_goal` = 续跑时重算的节点有效目标（树父契约前缀 + goal）；
/// 旧格式无指纹（None）或指纹漂移 ⇒ false（重执行）。
#[must_use]
pub fn idempotent_reuse(replayed: &NodeReplay, effective_goal: &str) -> bool {
    replayed.phase == NodePhase::Succeeded
        && replayed.result.is_some()
        && replayed
            .goal_hash
            .as_deref()
            .is_some_and(|h| *h == fnv1a_hex(effective_goal.as_bytes()))
}

/// 节点有效目标指纹（驱动与重放器共用口径）。
#[must_use]
pub fn goal_hash_of(effective_goal: &str) -> String {
    fnv1a_hex(effective_goal.as_bytes())
}

fn node_id_of(ev: &EventRecord) -> Result<String, ResumeError> {
    ev.payload
        .get("node_id")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            bad(
                ev,
                crate::i18n::Key::SesRsmMissingNodeId.get(crate::i18n::Lang::Zh),
            )
        })
}

fn bad(ev: &EventRecord, detail: &str) -> ResumeError {
    ResumeError::BadPayload {
        kind: ev.kind.clone(),
        seq: ev.seq,
        detail: detail.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(seq: u64, kind: &str, payload: serde_json::Value) -> EventRecord {
        EventRecord {
            seq,
            ts_ms: 0,
            kind: kind.into(),
            payload,
        }
    }

    /// TC-B5-2（F-7）：未知 kind ⇒ fail-closed（含 kind 与 seq 定位）——不静默跳过。
    #[test]
    fn tc_b5_2_unknown_event_rejected() {
        let events = vec![
            ev(1, "node.started", json!({"node_id": "a"})),
            ev(2, "agent.spawned.v9", json!({"who": "x"})), // 未知
        ];
        assert_eq!(
            replay(&events),
            Err(ResumeError::UnknownEvent {
                kind: "agent.spawned.v9".into(),
                seq: 2,
            })
        );
        // 错误信息含 kind 与 seq（用户可定位）。
        let err = replay(&events).expect_err("必败").to_string();
        assert!(
            err.contains("agent.spawned.v9") && err.contains("2"),
            "{err}"
        );
        // 空流 = M1a 形态空快照（合法）。
        assert_eq!(replay(&[]).expect("空流合法").mode, ReplayMode::SingleNode);
    }

    /// **#201 S2**：`run.stop_reason` 在 KNOWN_KINDS 内 ⇒ 回放可达（不 fail-closed）；
    /// 并回归 `tool.call.finished` / `advising.finished`——两者 #151 已入白名单但
    /// 未在任何 match 臂中出现（回放会落 `unreachable!()` panic），本片一并修复。
    #[test]
    fn s2_stop_reason_and_prior_whitelisted_kinds_replay_without_panic() {
        let events = vec![
            ev(1, "run.queued", json!({"run_id": "r1"})),
            ev(2, "tool.call.finished", json!({"name": "bash", "ok": true})),
            ev(
                3,
                "advising.finished",
                json!({"model": "m", "status": "reviewed"}),
            ),
            ev(4, "run.stop_reason", json!({"reason": "max_tokens"})),
        ];
        let state = replay(&events).expect("白名单内事件全可读（不 panic 不 fail-closed）");
        assert_eq!(state.events_consumed, 4, "四条全部计入");
        assert_eq!(state.last_run_state, Some(RunState::Queued));
    }

    /// TC-B6-1（AC-6）：M1a 旧会话（无 node.* 事件）重放 = 单节点 Run，不炸不误判。
    #[test]
    fn tc_b6_1_m1a_journal_compat() {
        let events = vec![
            ev(1, "run.queued", json!({"run_id": "r1"})),
            ev(2, "tool.call.started", json!({"tool": "bash"})),
        ];
        let state = replay(&events).expect("M1a 词汇全可读");
        assert_eq!(state.mode, ReplayMode::SingleNode);
        assert!(state.nodes.is_empty(), "无节点事件 ⇒ 无节点记账");
        assert_eq!(state.last_run_state, Some(RunState::Queued));
        // 幂等判定对空记账恒 false（SingleNode 无可复用节点）。
    }

    /// M1b 节点生命周期重放：相位/结果/指纹全链 + 负载残缺 fail-closed。
    #[test]
    fn tc_b5_node_lifecycle_replay() {
        let events = vec![
            ev(1, "node.started", json!({"node_id": "a"})),
            ev(
                2,
                "node.finished",
                json!({"node_id": "a", "ok": true, "contract": "甲之契约", "goal_hash": "deadbeef"}),
            ),
            ev(3, "node.started", json!({"node_id": "b"})),
            ev(
                4,
                "node.finished",
                json!({"node_id": "b", "ok": false, "status": "skipped"}),
            ),
        ];
        let state = replay(&events).expect("重放");
        assert_eq!(state.mode, ReplayMode::Graph);
        let a = &state.nodes["a"];
        assert_eq!(a.phase, NodePhase::Succeeded);
        assert_eq!(a.result.as_deref(), Some("甲之契约"));
        assert_eq!(a.goal_hash.as_deref(), Some("deadbeef"));
        assert_eq!(state.nodes["b"].phase, NodePhase::Skipped);
        assert_eq!(state.nodes["b"].result, None);
        // 幂等判定：指纹一致 ⇒ 可复用；漂移/缺指纹/非 Succeeded ⇒ false。
        let same = NodeReplay {
            phase: NodePhase::Succeeded,
            result: Some("甲之契约".into()),
            goal_hash: Some(goal_hash_of("有效目标")),
        };
        assert!(idempotent_reuse(&same, "有效目标"));
        assert!(!idempotent_reuse(&same, "漂移目标"));
        assert!(!idempotent_reuse(
            &NodeReplay {
                goal_hash: None,
                ..same.clone()
            },
            "有效目标"
        ));
        // 负载残缺 ⇒ fail-closed。
        assert!(matches!(
            replay(&[ev(1, "node.started", json!({}))]),
            Err(ResumeError::BadPayload { .. })
        ));
        assert!(matches!(
            replay(&[ev(1, "node.finished", json!({"node_id": "a"}))]),
            Err(ResumeError::BadPayload { .. })
        ));
    }
}
