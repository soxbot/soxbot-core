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

/// 已知事件白名单（F-7）：journal **生产写入点**产出的全部 kind 的单一真源。
///
/// #151 / #201 的教训：旧实现是「每次撞上一个未知 kind 就补一个」，从未做过**全集对账**
/// ⇒ 实测累积 31 个未登记 kind（`run.stall` / `round.started` / `delegate.spawned` …，
/// 见本批 backlog S11）。危害不是 fail-closed 返回错误，而是 `replay` 匹配落入
/// `unreachable!()` 而 **panic**。故本表改为全集对账（两条 `seam_*` 测试机械化守门）：
///
/// * `seam_journal_producers_are_all_whitelisted`：`make_journal_sink` 的 kind 表
///   与 `crates/**/src/**/*.rs` 里生产 `append_event` 的 kind 字面量都必须 ⊆ 本表；
/// * `seam_every_known_kind_replays_without_panic`：本表逐条喂给 `replay`，任一条在
///   match 里缺臂 ⇒ panic ⇒ 测试红（这是「白名单与 match 必须同步」的机械守门，
///   取代原先只靠注释声明的纪律）。
///
/// 顺序保持字典序，便于人眼对账。
const KNOWN_KINDS: &[&str] = &[
    "approval-assist",
    "advising.finished",
    "ask_user",
    "bg.task.finished",
    "bg.task.orphaned",
    "compact.params",
    "constraint.lifecycle",
    "context.compacted",
    "delegate.finished",
    "delegate.resumed",
    "delegate.spawn_started",
    "delegate.spawned",
    "delegate.verdict",
    "handover.received",
    "handover.sent",
    "intent-route",
    "node.finished",
    "node.started",
    "prestep.rejected",
    "queued",
    "round.started",
    "run.cancelled",
    "run.continue_no_contract",
    "run.failed",
    "run.finished",
    "run.started",
    "run.guardian_paused",
    "run.notices",
    "run.queue",
    "run.queued",
    "run.retrying",
    "run.stall",
    "run.stop_reason",
    "run.thinking_degraded",
    // 前置登记：本批 S9 将产出的安全事件行（尚未有写入点，先入表防后续漏登记）。
    "security.event",
    "shell_command",
    "steer.injected",
    "stream.interrupted",
    "subagent.finished",
    "subagent.started",
    "timeout.escalated",
    "tool.call.finished",
    "tool.call.started",
    "toolset.changed",
    "wait.completed",
    "waiting_input",
];

/// 回放白名单只读视图（接缝对拍与 RPC 侧共用；**勿在别处复制本表**）。
#[must_use]
pub fn known_kinds() -> &'static [&'static str] {
    KNOWN_KINDS
}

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
            // 「确认可读」臂：**逐条显式列出**（不用 `other` 兜底——见文件末
            // `unreachable!()` 的纪律说明）。含义是「本 kind 语义与 Run 记账无关，
            // 回放只确认读得懂，不重建状态」。
            //
            // ★ 逐个列出而非用通配：若有人把某 kind 加进 `KNOWN_KINDS` 却忘在本
            //   match 里出现，就会落 `unreachable!()` panic —— 这条失败是**期望的**
            //   （`seam_every_known_kind_replays_without_panic` 会先把它抓出来）。
            "run.stop_reason"
            | "advising.finished"
            | "tool.call.finished"
            | "approval-assist"
            | "bg.task.finished"
            | "bg.task.orphaned"
            | "compact.params"
            | "constraint.lifecycle"
            | "context.compacted"
            | "delegate.finished"
            | "delegate.resumed"
            | "delegate.spawn_started"
            | "delegate.spawned"
            | "delegate.verdict"
            | "handover.received"
            | "handover.sent"
            | "intent-route"
            | "prestep.rejected"
            | "round.started"
            | "run.cancelled"
            | "run.failed"
            | "run.finished"
            | "run.continue_no_contract"
            | "run.started"
            | "run.guardian_paused"
            | "run.notices"
            | "run.retrying"
            | "run.stall"
            | "run.thinking_degraded"
            | "security.event"
            | "shell_command"
            | "steer.injected"
            | "stream.interrupted"
            | "subagent.finished"
            | "subagent.started"
            | "timeout.escalated"
            | "toolset.changed"
            | "wait.completed" => {}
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

    /// **接缝①：白名单覆盖全部 journal 生产写入点**（S11 全集对账）。
    ///
    /// 判据两侧都从**真实代码**取，不手工抄表：
    /// * 左：`make_journal_sink` 的 `Some(("kind", …))` 字面量；
    /// * 右：全仓 `crates/**/src/**/*.rs` 里生产代码 `append_event(…, "kind", …)` 的
    ///   第 2 实参字面量。
    ///
    /// 两侧都**跳过 `#[cfg(test)]` 块**与注释/字符串内容——测试代码里的 kind 字面量
    /// 不构成生产事实（本文件自己的 `ev()` 构造与各测试夹具就在测试块内）。
    ///
    /// 为什么必须扫源码而不是只测 sink：`make_journal_sink` 之外还有 11 类 kind
    /// （`compact.params` / `delegate.spawned` / `intent-route` / `handover.sent` …）
    /// 由各调用点直写 journal，旧的「只测 sink」覆盖不到它们。
    #[test]
    fn seam_journal_producers_are_all_whitelisted() {
        let mut produced: Vec<String> = Vec::new();

        // 左：make_journal_sink 的 kind 字面量（取自 runtime 真实源码）。
        let run_src = include_str!("../../../runtime/src/run.rs");
        produced.extend(sink_kinds(run_src));

        // 右：全仓生产代码的 append_event 第 2 实参字面量。
        let mut scanned = 0usize;
        for (_path, src) in workspace_sources() {
            scanned += 1;
            produced.extend(append_event_kinds(&src));
        }
        assert!(scanned >= 160, "扫描面过小（{scanned} 个源文件），判据失效");
        assert!(!produced.is_empty(), "未扫到任何生产 kind ⇒ 扫描器失效");

        produced.sort();
        produced.dedup();

        let known: std::collections::BTreeSet<&str> = KNOWN_KINDS.iter().copied().collect();
        let missing: Vec<&String> = produced
            .iter()
            .filter(|k| !known.contains(k.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "journal 生产写入点产出了白名单外的 kind（回放会 panic）：{missing:?}\n\
             ⇒ 把下列 kind 登记进 KNOWN_KINDS 并在 replay 的 match 里加臂：{missing:?}"
        );
    }

    /// **接缝②：白名单每一条都能被 `replay` 读到（不 panic）**。
    ///
    /// 喂 `KNOWN_KINDS` 的**每一条**（`node.*` 需要合法负载，故给最小合法载荷）。
    /// 若某 kind 入了白名单却漏在 `replay` 的 match 里，就会落 `unreachable!()` panic
    /// ⇒ 本测试红。这取代了原先「白名单与 match 必须同步」只靠注释声明的纪律
    /// （#151 / #201 两次都是靠人撞上才发现）。
    #[test]
    fn seam_every_known_kind_replays_without_panic() {
        for kind in KNOWN_KINDS {
            let payload = match *kind {
                "node.started" => json!({ "node_id": "probe" }),
                "node.finished" => json!({ "node_id": "probe", "ok": true }),
                _ => json!({}),
            };
            let r = replay(&[ev(1, kind, payload)]);
            assert!(
                r.is_ok(),
                "白名单内的 kind `{kind}` 回放失败（match 缺臂或负载判据过严）：{:?}",
                r.err()
            );
        }
    }

    /// 「此处是代码（非注释、非字符串内容）」的字节位图。
    ///
    /// ★ **不改动原文偏移**：返回与 `src` 等长的 `Vec<bool>`，`true` 表示该字节位于
    ///   代码区。所有扫描都基于 `(src, mask)` 二元组——早期实现试图「把注释/字符串
    ///   替换成空格」再扫，但多字节字符被换成单字节后**字节偏移与原文错位**，随后任何
    ///   `&src[a..b]` 切片都会切在 char 边界外 panic（本仓实测踩过两次）。
    fn code_mask(src: &str) -> Vec<bool> {
        let b = src.as_bytes();
        let n = b.len();
        let mut code = vec![true; n];
        let mut i = 0;
        while i < n {
            if b[i] == b'/' && i + 1 < n && b[i + 1] == b'/' {
                while i < n && b[i] != b'\n' {
                    code[i] = false;
                    i += 1;
                }
            } else if b[i] == b'/' && i + 1 < n && b[i + 1] == b'*' {
                let mut j = i;
                while j + 1 < n && !(b[j] == b'*' && b[j + 1] == b'/') {
                    code[j] = false;
                    j += 1;
                }
                let end = (j + 2).min(n);
                for k in i..end {
                    code[k] = false;
                }
                i = end;
            } else if b[i] == b'"' {
                // 字符串内容为数据（非代码）；定界符本身也算数据。
                code[i] = false;
                i += 1;
                while i < n {
                    if b[i] == b'\\' {
                        code[i] = false;
                        if i + 1 < n {
                            code[i + 1] = false;
                        }
                        i += 2;
                        continue;
                    }
                    let is_close = b[i] == b'"';
                    code[i] = false;
                    i += 1;
                    if is_close {
                        break;
                    }
                }
            } else {
                i += 1;
            }
        }
        code
    }

    /// 在「代码区」内查子串首次出现（返回字节偏移）。
    fn find_code(hay: &str, mask: &[bool], needle: &str, from: usize) -> Option<usize> {
        let mut at = from;
        while let Some(pos) = hay[at..].find(needle) {
            let p = at + pos;
            if mask[p..p + needle.len()].iter().all(|c| *c) {
                return Some(p);
            }
            at = p + 1;
        }
        None
    }

    /// 从 `start` 起找 item 结束偏移（字节）：先遇代码区 `{` ⇒ 配平到对应 `}`；
    /// 先遇代码区 `;` ⇒ 到分号。
    fn item_end(src: &str, mask: &[bool], start: usize) -> usize {
        let b = src.as_bytes();
        let mut depth: isize = 0;
        let mut started = false;
        let mut i = start;
        while i < b.len() {
            if mask[i] {
                match b[i] {
                    b'{' => {
                        depth += 1;
                        started = true;
                    }
                    b'}' => {
                        depth -= 1;
                        if depth <= 0 && started {
                            return i + 1;
                        }
                    }
                    b';' if !started => return i + 1,
                    _ => {}
                }
            }
            i += 1;
        }
        b.len()
    }

    /// 剔除 `#[cfg(test)]` 块后的源码（用于 append_event 扫描）。
    fn strip_cfg_test(src: &str) -> String {
        let mask = code_mask(src);
        let mut cuts: Vec<(usize, usize)> = Vec::new();
        let mut from = 0usize;
        while let Some(at) = find_code(src, &mask, "#[cfg(test)]", from) {
            let end = item_end(src, &mask, at + "#[cfg(test)]".len());
            cuts.push((at, end));
            from = end.max(at + 1);
        }
        if cuts.is_empty() {
            return src.to_string();
        }
        let mut out = String::with_capacity(src.len());
        let mut last = 0usize;
        for (a, b) in cuts {
            out.push_str(&src[last..a]);
            last = b;
        }
        out.push_str(&src[last..]);
        out
    }

    /// `make_journal_sink` 体内 `Some(("kind", …))` 的 kind 字面量。
    fn sink_kinds(run_src: &str) -> Vec<String> {
        let mask = code_mask(run_src);
        let Some(at) = find_code(run_src, &mask, "fn make_journal_sink", 0) else {
            return Vec::new();
        };
        let Some(rel) = run_src[at..]
            .bytes()
            .enumerate()
            .find_map(|(o, c)| (c == b'{' && mask[at + o]).then_some(at + o))
        else {
            return Vec::new();
        };
        let end = item_end(run_src, &mask, rel);
        let body = &run_src[rel..end];
        let body_mask = &mask[rel..end];
        let mut out = Vec::new();
        // ★ 查找串只到 `Some((`（全为代码区字节）；**不能把 `"` 写进查找串**——
        //   引号被 `code_mask` 标为非代码区，`find_code` 会永远匹配不上（反向验证
        //   实测踩过：删掉一个 kind 后测试仍绿，说明本函数返回空集）。
        let mut from = 0usize;
        while let Some(p) = find_code(body, body_mask, "Some((", from) {
            let mut k = p + "Some((".len();
            while k < body.len() && (body.as_bytes()[k] as char).is_whitespace() {
                k += 1;
            }
            if body.as_bytes().get(k) != Some(&b'"') {
                from = p + 1;
                continue;
            }
            if let Some(q) = body[k + 1..].find('"') {
                out.push(body[k + 1..k + 1 + q].to_string());
                from = k + 1 + q + 1;
            } else {
                break;
            }
        }
        out
    }

    /// `append_event(` 的第 2 实参为字面量时取其 kind（只看代码区）。
    fn append_event_kinds(src: &str) -> Vec<String> {
        let stripped = strip_cfg_test(src);
        let mask = code_mask(&stripped);
        let b = stripped.as_bytes();
        let mut out = Vec::new();
        let mut from = 0usize;
        while let Some(at) = find_code(&stripped, &mask, "append_event(", from) {
            let after = at + "append_event(".len();
            let mut depth: isize = 1;
            let mut commas = 0usize;
            let mut i = after;
            let mut arg2 = None;
            while i < b.len() {
                if mask[i] {
                    match b[i] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        b',' if depth == 1 => {
                            commas += 1;
                            if commas == 1 {
                                let mut j = i + 1;
                                while j < b.len() && (b[j] as char).is_whitespace() {
                                    j += 1;
                                }
                                arg2 = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                i += 1;
            }
            let Some(s) = arg2 else {
                from = after;
                continue;
            };
            if b.get(s) == Some(&b'"')
                && let Some(q) = stripped[s + 1..].find('"')
            {
                out.push(stripped[s + 1..s + 1 + q].to_string());
            }
            from = s.max(after);
        }
        out
    }

    /// 工作区全部 `crates/**/src/**/*.rs` 源码（运行时读盘；扫描面即生产面）。
    fn workspace_sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
            let Ok(rd) = std::fs::read_dir(dir) else {
                return;
            };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                // **#223 M3**：判据用**归一化**后的路径——Windows 的分隔符是 `\`，
                // 原 `contains("/src/")` 在 Windows 上恒假 ⇒ 扫描面为 0、断言
                // 「扫描面过小（0 个源文件）」转红。
                } else if p.extension().is_some_and(|x| x == "rs")
                    && p.to_string_lossy().replace('\\', "/").contains("/src/")
                    && let Ok(s) = std::fs::read_to_string(&p)
                {
                    out.push((p.to_string_lossy().to_string(), s));
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates/core 的父目录")
            .to_path_buf();
        let mut out = Vec::new();
        walk(&root, &mut out);
        out
    }
}
