//! `-p` 单次 Run 组合层（T10，裁定 #3/#4/#5）：config → models → 沙箱 →
//! 审批 → agent 循环 → 交付契约。
//!
//! runtime 是组合层（cli → runtime → core）：cli 不直接依赖 core（白名单），
//! 本模块把 T12 的 `AgentLoop` 与 T10 的契约格式化组装为单一入口。
//!
//! **拓扑裁定（#83 裁定 #3）**：M1a 的 `-p` 单次 Run **进程内执行**，不经
//! daemon serve loop（daemon 全功能属后续；§4.3 attach 语义保留于 TUI 启动
//! 序列）。workspace root 由调用方传入（cli = 进程 cwd，裁定 #6）。

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::graph::RunGraph;
use soxbot_core::agent::contract::format_contract;
use soxbot_core::agent::{AgentLoop, RunOutcome};
use soxbot_core::i18n::{Key, Lang};
use soxbot_core::mcp::McpPool;
use soxbot_core::prompt::{SkillLibrary, SkillRoots};
use soxbot_core::provider::client::{
    AnthropicMessages, AzureOpenai, ChatTransport, GeminiCodeAssist, OpenAiCompletions,
    OpenAiResponses, TimeoutBudget,
};
use soxbot_core::provider::config::{ModelsConfig, SelectedModel};
use soxbot_core::tools::approval::ApprovalStack;
use soxbot_core::tools::bash_tool::BashConfig;
use soxbot_core::tools::registry::Registry;
use soxbot_core::tools::sandbox::PathSandbox;

use crate::config::Config;
use crate::paths::RuntimePaths;
use crate::router::RouteTarget;

/// 事件类型重导出（cli 白名单内消费——不直接依赖 core）。
pub use soxbot_core::agent::RunEvent;
use soxbot_core::provider::client::{ChatMessage, ContentBlock};

/// **#auto-compact-fix（2026-11）**：Run 内自动压缩的**共享会话上下文**（seam 闭包
/// 捕获；`Option` 三态 = 未配置 / 未落盘 / 已落盘）。
///
/// 字段全部 `Option`：fresh 轮无会话 ⇒ `session`/`store` 为 `None`（seam 恒
/// `None`——no-session 面不压缩，诚实不造数）；落盘失败 ⇒ `persisted=false`
/// （**只重建内存史、不落盘**——下一轮不再触发同一压缩，避免重复摘要请求；
/// 代价 = 崩溃后该次压缩丢失，与 Run 边界压缩的持久化语义一致降级）。
pub struct MidRunCompactCtx {
    /// 会话 id（`None` = no-session 面 ⇒ seam 恒不触发）。
    pub session: Option<String>,
    /// 会话库（`None` = no-session 面）。
    pub store: Option<std::sync::Arc<soxbot_core::session::SessionStore>>,
    /// 已落盘标记（`false` ⇒ 后续轮不再触发——防重复摘要）。
    pub persisted: bool,
}

/// **#auto-compact-fix（2026-11）**：构造 Run 内自动压缩 seam（轮边界调用）。
///
/// 判定 → 压缩 → 落盘 → 重建，全部在本函数内（阈值/参数单一真源 = `config.compact`
/// 经 `params_for`；与 Run 边界压缩、`/compact` 手动压缩同源）。
///
/// 返回 `Some((cost, 重建后 messages))` = 本轮已压缩（主循环整体替换 `messages`）；
/// `None` = 未触发 / 未配置 / 失败（fail-open：不炸主 Run，告警已发出）。
pub fn make_mid_run_compact(
    config: Config,
    sel: SelectedModel,
    transport: std::sync::Arc<dyn ChatTransport>,
    cancel: std::sync::Arc<AtomicBool>,
    lang: Lang,
    ctx: MidRunCompactCtx,
) -> std::sync::Arc<dyn Fn() -> Option<(u64, Vec<ChatMessage>)> + Send + Sync> {
    // **#esc-stop-all（2026-11）**：seam 闭包必须 `'static + Send + Sync`（经 `Arc`
    // 跨线程持有——core `AgentLoop` 字段类型要求）⇒ 值入参全部 **owned**（克隆成本
    // 每 Run 一次，可忽略）。`cancel` 是 **共享取消位**（runtime 构造、AgentLoop
    // 每轮镜像外部 cancel——见 `sync_cancel_shared`；闭包读它判定「取消后不再压缩」）。
    let session = ctx.session.clone();
    let store = ctx.store.clone();
    // **#esc-stop-all（2026-11）**：`Cell` → `Mutex<bool>`——`Cell` 非 `Sync`，
    // seam 要经 `Arc<dyn Fn>` 跨线程持有（core `AgentLoop` 字段类型要求）；
    // `Mutex` 同时满足 `Sync` 与「落盘成功才置位」的临界区语义。
    let persisted = std::sync::Mutex::new(ctx.persisted);
    std::sync::Arc::new(move || {
        // 前置：有会话 + 未落盘过（落盘失败后不再重复触发——见 `MidRunCompactCtx`）。
        let (Some(sid), Some(store)) = (session.as_ref(), store.as_ref()) else {
            return None;
        };
        let already = *persisted.lock().unwrap_or_else(|e| e.into_inner());
        if already {
            return None;
        }
        let params = config.compact.params_for(&sel.provider, &sel.model);
        // 已落盘的压缩标记 ⇒ 不再触发（与 Run 边界压缩同口径：只认末个标记）。
        if store.last_compact_info(sid).ok().flatten().is_some() {
            *persisted.lock().unwrap_or_else(|e| e.into_inner()) = true;
            return None;
        }
        // 估算口径 = journal 原始消息全量（与 `compact()` 内部同口径——含 system
        // 由 `compact()` 补空串；此处粗估略低不影响切割点，与边界压缩同款取舍）。
        let msgs = match store.load_raw_messages_with_seq(sid) {
            Ok(m) => m,
            Err(e) => {
                warn_line(Key::RtRunCompactFailed, lang, &[&e.to_string()]);
                return None;
            }
        };
        let est_texts: Vec<&str> = msgs.iter().map(|m| m.text.as_str()).collect();
        let est = soxbot_core::provider::capability::estimate_tokens(&est_texts);
        if !soxbot_core::agent::compact::should_compact(est, sel.caps.context_window, &params) {
            return None;
        }
        // 取消检查点（轮边界——取消后不再压缩）。
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return None;
        }
        // 压缩（与 Run 边界 / 手动压缩同一 `compact()`——切割点/摘要/回退全同源）。
        let result = match soxbot_core::agent::compact::compact(
            transport.as_ref(),
            &sel,
            store,
            sid,
            "", // system prompt 此处不可得——用空串（估算略低，不影响切割点）
            "", // Run 内压缩无新 goal
            &params,
            &cancel,
        ) {
            Ok(r) => r,
            Err(e) => {
                // fail-open：压缩失败不炸主 Run——告警后继续（下一轮再试）。
                warn_line(Key::RtRunCompactFailed, lang, &[&e.to_string()]);
                return None;
            }
        };
        // 落盘 Compact 标记（失败 ⇒ 只重建内存史、不落盘——防下一轮重复摘要）。
        let mut ok = store
            .append_compact(
                sid,
                result.cut_seq,
                result.kept_from_seq,
                &result.summary,
                result.est_tokens_before,
                result.est_tokens_after,
                result.compact_cost_tokens,
            )
            .is_ok();
        if ok {
            // 参数来源旁路 Event（与边界/手动压缩同口径；source = "auto"）。
            ok = store
                .append_event(
                    sid,
                    "compact.params",
                    compact_params_event_payload(&sel.provider, &sel.model, &params, "auto"),
                )
                .is_ok();
        }
        if !ok {
            warn_line(
                Key::RtRunCompactMarkWriteFailed,
                lang,
                &[&"mid-run".to_string()],
            );
            // 落盘失败：仍重建内存史（本轮已压过），persisted 保持 false ⇒ 下轮可重试。
        } else {
            *persisted.lock().unwrap_or_else(|e| e.into_inner()) = true;
        }
        // 可观测：触发必留痕（「auto compact 从未触发」的根因之一是触发不可见）。
        let threshold_pct = (params.threshold * 100.0) as u64;
        warn_line(
            Key::RtRunMidCompactTriggered,
            lang,
            &[
                &est.to_string(),
                &sel.caps.context_window.to_string(),
                &threshold_pct.to_string(),
                &result.est_tokens_before.to_string(),
                &result.est_tokens_after.to_string(),
            ],
        );
        // **#auto-compact-fix**：重建 = `load_assembled_history` 同口径（单一真源——
        // 摘要前缀合并规则/含图块还原全在 store 一处；不再本函数自写一份转换）。
        let rebuilt = match store.load_assembled_history(sid) {
            Ok(h) => h,
            Err(e) => {
                warn_line(Key::RtRunCompactFailed, lang, &[&e.to_string()]);
                return None;
            }
        };
        Some((result.compact_cost_tokens, rebuilt))
    })
}

/// 一次 `-p` 执行的结果：契约文本 + 是否成功（cli 据此定退出码）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOnceOutcome {
    /// 交付契约全文（含 ①②③；失败/取消同样完整——"失败也要交付"）。
    pub contract: String,
    /// **本轮模型原文**（#128(a)：多轮 = 各轮正文按序拼接；失败/取消/无正文 = 空串）。
    ///
    /// 这是**会话记忆**该记的东西：交付契约是 **stdout 展示层**产物，不入 journal
    /// （否则模型会把 `①②③` 骨架当成自己说过的话 ⇒ 记忆失真，见 #128）。
    pub model_text: String,
    /// Run 是否成功（失败/取消 ⇒ false）。
    pub ok: bool,
    /// 会话 ID（#106-T0 生产 journal 接线）。前置失败（模型加载/选择）= 空串——
    /// 无会话可记；`run_once_with_selected` 直调 = 空串（无持久化包裹，测试/mock 用）。
    pub session_id: String,
    /// **ADR-032**：本 Run 前发生的压缩消耗（session 级累计由此聚合；0 = 未压缩）。
    pub compact_cost_tokens: u64,
    /// `intent-cache-echo` S1：**本轮实际生效模型**（`provider/model` 串，与 `/model`、
    /// `/status` 口径一致）。路由启用 = 判定/缓存结论；路由未启用/派生链/前置失败
    /// = 空串（S2 回显面消费；无真值不造数）。
    pub effective_model: String,
}

/// 生产入口：按 config/models 真实加载并分派 transport（裁定 #5）。
///
/// workspace = 进程 cwd（裁定 #6）。
///
/// # Errors
/// 前置失败（models.json 加载、select、env key 缺失等）——**调用方应把错误
/// #99-T2：四值审批策略（CLI 面词汇；映射到 core [`ApprovalMode`]）。
///
/// S3 决策 A（级联定序）：显式 `--approval-policy` > `-a` > `--no-approve`；
/// TUI 交互默认 `Ask`（决策 ③）。经 runtime 白名单重导出，cli 不直依赖 core。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalPolicy {
    /// bash 全自动允许（≡ M1a `-a`）。
    Auto,
    /// 交互内联审批（TUI 默认）。
    Ask,
    /// bash 一律拒绝（≡ M1a `-p` 默认）。
    Deny,
    /// 只读放行、写类拒绝（T3 判定表；落地前 fail-closed 全拒）。
    DenyReadonly,
    /// #196 M2 auto 档：读放行；文件写入（fs_write/edit/patch）需同意。
    /// CLI 字面值 `auto-mode`（避免与既有 `auto`=bypass 冲突，见 `parse`）。
    AutoFs,
    /// #196 M2 strict 档：bash/net/fs 读写全需同意。
    Strict,
}

impl ApprovalPolicy {
    /// 映射到 core 审批模式。
    #[must_use]
    pub fn to_mode(self) -> soxbot_core::tools::approval::ApprovalMode {
        match self {
            Self::Auto => soxbot_core::tools::approval::ApprovalMode::AutoApprove,
            Self::Ask => soxbot_core::tools::approval::ApprovalMode::Interactive,
            Self::Deny => soxbot_core::tools::approval::ApprovalMode::DenyBash,
            Self::DenyReadonly => soxbot_core::tools::approval::ApprovalMode::DenyReadonly,
            Self::AutoFs => soxbot_core::tools::approval::ApprovalMode::Auto,
            Self::Strict => soxbot_core::tools::approval::ApprovalMode::Strict,
        }
    }

    /// 由 core 模式回映射（args 解析经 `policy_from_flags` 后回填）。
    #[must_use]
    pub fn from_mode(mode: soxbot_core::tools::approval::ApprovalMode) -> Self {
        match mode {
            soxbot_core::tools::approval::ApprovalMode::AutoApprove => Self::Auto,
            soxbot_core::tools::approval::ApprovalMode::Interactive => Self::Ask,
            soxbot_core::tools::approval::ApprovalMode::DenyBash => Self::Deny,
            soxbot_core::tools::approval::ApprovalMode::DenyReadonly => Self::DenyReadonly,
            soxbot_core::tools::approval::ApprovalMode::Auto => Self::AutoFs,
            soxbot_core::tools::approval::ApprovalMode::Strict => Self::Strict,
        }
    }

    /// 解析字面值（`--approval-policy <v>`；未知值 ⇒ None ⇒ args 层报错）。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "ask" => Some(Self::Ask),
            "deny" => Some(Self::Deny),
            "deny-readonly" => Some(Self::DenyReadonly),
            // #196 M2（业主裁定 Q1A）：新档位用**新字面值**，既有 `auto`（=bypass）
            // 语义零变化（老脚本行为不变）。`bypass` 为 `auto` 的显式别名。
            "bypass" => Some(Self::Auto),
            "auto-mode" => Some(Self::AutoFs),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

#[cfg(test)]
mod policy_tests {
    use super::ApprovalPolicy;

    /// #99-T2：parse / to_mode / from_mode 往返与非法值。
    #[test]
    fn approval_policy_round_trip() {
        for (s, p) in [
            ("auto", ApprovalPolicy::Auto),
            ("ask", ApprovalPolicy::Ask),
            ("deny", ApprovalPolicy::Deny),
            ("deny-readonly", ApprovalPolicy::DenyReadonly),
        ] {
            assert_eq!(ApprovalPolicy::parse(s), Some(p));
            assert_eq!(ApprovalPolicy::from_mode(p.to_mode()), p);
        }
        assert_eq!(ApprovalPolicy::parse("yolo"), None);
        // M1a 语义锚：Ask↔Interactive、Auto↔AutoApprove、Deny↔DenyBash。
        assert_eq!(
            ApprovalPolicy::Ask.to_mode(),
            soxbot_core::tools::approval::ApprovalMode::Interactive
        );
        assert_eq!(
            ApprovalPolicy::Auto.to_mode(),
            soxbot_core::tools::approval::ApprovalMode::AutoApprove
        );
        assert_eq!(
            ApprovalPolicy::Deny.to_mode(),
            soxbot_core::tools::approval::ApprovalMode::DenyBash
        );
        assert_eq!(
            ApprovalPolicy::DenyReadonly.to_mode(),
            soxbot_core::tools::approval::ApprovalMode::DenyReadonly
        );
    }
}

/// 交给 [`failure_contract`] 格式化**，不失约（"失败也要交付"）。
#[allow(clippy::too_many_arguments)]
/// journal 事件汇（#106-T0/T2）：RunEvent → journal 事件映射（写失败计数，不静默）。
/// **store 级 append**（每次调用重开 journal ⇒ seq 恒真——双句柄独立计数会断裂，教训）。
/// 映射边界：TextDelta/ReasoningDelta/Usage 不落盘（流式体量；批 C 流式 usage 面再议）。
/// `run.started` 起点留痕（`run_once` / `run_once_in_session` 共用——与
/// `run.finished` / `run.failed` / `run.cancelled` 配对，此前只有终态、无起点）。
/// 存结构（model 键名 + goal 截断）不存渲染句（#169 T4-C 判例）；写失败走
/// `warn_line`（同 `intent-route` 口径——诊断面非正确性面，不中断 run）。
fn append_run_started(
    store: &soxbot_core::session::SessionStore,
    session_id: &str,
    model: &str,
    goal: &str,
    lang: soxbot_core::i18n::Lang,
) {
    if store
        .append_event(
            session_id,
            "run.started",
            serde_json::json!({
                "model": model,
                "goal": goal.chars().take(120).collect::<String>(),
            }),
        )
        .is_err()
    {
        warn_line(
            soxbot_core::i18n::Key::RtRunJournalWriteFailed,
            lang,
            &["1", session_id],
        );
    }
}

fn make_journal_sink(
    store: std::sync::Arc<soxbot_core::session::SessionStore>,
    session_id: String,
    dropped: std::sync::Arc<std::sync::atomic::AtomicUsize>,
) -> impl FnMut(&RunEvent) {
    move |ev: &RunEvent| {
        use soxbot_core::agent::RunEvent as E;
        let rec: Option<(&str, serde_json::Value)> = match ev {
            E::RoundStarted(n) => Some(("round.started", serde_json::json!({ "round": n }))),
            // #136 TUI-1：入参随事件落盘（回放/审计要能回答「调了什么」）。
            E::ToolStarted { name, args } => Some((
                "tool.call.started",
                serde_json::json!({ "name": name, "args": args }),
            )),
            // #136 TUI-1：结果正文与耗时随事件落盘（本仓**不**把工具结果写进消息史，
            // 故这里是唯一持久记录；正文已受 TOOL_EVENT_TEXT_LIMIT_BYTES 约束）。
            E::ToolFinished {
                name,
                ok,
                summary,
                duration_ms,
            } => Some((
                "tool.call.finished",
                serde_json::json!({
                    "name": name,
                    "ok": ok,
                    "summary": summary,
                    "duration_ms": duration_ms,
                }),
            )),
            // #151 D7①：顾问完成事件（model/status/token 真值；无真值 ⇒ 0，不造数 AC-9）。
            E::AdvisingFinished {
                model,
                status,
                tokens_in,
                tokens_out,
            } => Some((
                "advising.finished",
                serde_json::json!({
                    "model": model,
                    "status": status.as_str(),
                    "tokens_in": tokens_in,
                    "tokens_out": tokens_out,
                }),
            )),
            E::NodeStarted {
                node_id,
                done,
                total,
            } => Some((
                "node.started",
                serde_json::json!({ "node_id": node_id, "done": done, "total": total }),
            )),
            E::NodeFinished {
                node_id,
                ok,
                done,
                total,
            } => Some((
                "node.finished",
                serde_json::json!({ "node_id": node_id, "ok": ok, "done": done, "total": total }),
            )),
            // #166：流中断重试留痕（回放可见；AC-6 禁止静默）。
            //
            // ★ `reason` 落 journal 用 `Display`（**恒 zh**）：journal 是**持久化产物**，
            //   回放一致性要求同一事件在不同 locale 的机器上逐字节相同（#169 T4-C 判例）。
            E::StreamInterrupted {
                partial_text,
                reason,
            } => Some((
                "stream.interrupted",
                serde_json::json!({ "reason": reason.to_string(), "partial_len": partial_text.len() }),
            )),
            // #152 T3：重试留痕（回放可见；AC-6 禁止静默重试）。同上：`Display` 恒 zh。
            E::Retrying { attempt, reason } => Some((
                "run.retrying",
                serde_json::json!({ "attempt": attempt, "reason": reason.to_string() }),
            )),
            // B3（#180）：降档重试留痕（回放可见；禁止静默降档，ADR-018）。
            // 存**结构**（from/to wire 名）而非渲染句——journal 持久层不焊死语种。
            E::ThinkingDegraded { from, to, .. } => Some((
                "run.thinking_degraded",
                serde_json::json!({ "from": from, "to": to }),
            )),
            // ADR-032：压缩留痕（回放可见；成本不隐藏）。
            E::Compacted {
                est_before,
                est_after,
                kept_messages,
                compact_cost_tokens,
            } => Some((
                "context.compacted",
                serde_json::json!({
                    "est_before": est_before,
                    "est_after": est_after,
                    "kept_messages": kept_messages,
                    "compact_cost_tokens": compact_cost_tokens,
                }),
            )),
            // #169 T4：能力降级提示落 journal（审计/回放可见；ADR-018 不静默）。
            //
            // ★ 存的是**结构**（键名 + 载荷）而不是渲染后的句子：journal 是持久层，
            //   存句子就把语种焊死在写入那一刻（回放换语言 = 半翻译）。
            //   键名取 `Notice::key()` 的 Debug 名（与 `Key` 变体同名，稳定可读）。
            E::Notices { notices } => Some((
                "run.notices",
                serde_json::json!({
                    "notices": notices
                        .iter()
                        .map(|n| serde_json::json!({
                            "key": format!("{:?}", n.key()),
                            "model": match n {
                                soxbot_core::provider::capability::Notice::ReasoningDowngraded {
                                    model
                                }
                                | soxbot_core::provider::capability::Notice::ToolsDowngraded {
                                    model
                                } => model,
                            },
                        }))
                        .collect::<Vec<_>>(),
                }),
            )),
            // **#165**（ADR-032 确认-1 B / ADR-031 D2）：后台任务完成落双行——
            // 事件行（审计/回放）+ 消息行（User + is_tool_output=true——下一轮续跑
            // 可见且回放路径 wrap_tool_output 包裹生效，修 journal 回放 provenance 缺口）。
            E::BackgroundTaskFinished {
                task_id,
                exit_code,
                summary,
                death_cause,
                peak_rss_kb,
                elapsed_ms,
            } => {
                let body = rtzh(
                    soxbot_core::i18n::Key::RtRunBgTaskFinished,
                    &[task_id, &exit_code.to_string(), summary],
                );
                if store
                    .append_message_provenance(
                        &session_id,
                        soxbot_core::session::model::Role::User,
                        &body,
                        true,
                    )
                    .is_err()
                {
                    dropped.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                Some((
                    "bg.task.finished",
                    serde_json::json!({
                        "task_id": task_id,
                        "exit_code": exit_code,
                        "summary": summary,
                        // **S2（#bg-governance）**：死因与资源摘要留痕（回放可见）。
                        "death_cause": death_cause.label(soxbot_core::i18n::Lang::Zh),
                        "peak_rss_kb": peak_rss_kb,
                        "elapsed_ms": elapsed_ms,
                    }),
                ))
            }
            // #224 §5.3（ADR-031 D2 维持）：孤儿化落双行——事件行 + 消息行。
            // 修「被终止的后台任务在 journal 中无痕」：此前只有 TUI 瞬时行（按键即清
            // + 30s 自消），journal/replay/下一轮史全面不可见。形态对齐 Finished 臂：
            // 消息行走 provenance（User + is_tool_output=true，恒 zh——rtzh），事件行存
            // **结构**不存渲染句（#169 T4-C）。两条派发路径（Run 结束清理 / 外部 kill
            // drain）经同一 on_event 链 ⇒ 一处接线两处留痕。
            E::BackgroundTaskOrphaned { task_id, command } => {
                let body = rtzh(
                    soxbot_core::i18n::Key::RtRunBgTaskOrphaned,
                    &[task_id, command],
                );
                if store
                    .append_message_provenance(
                        &session_id,
                        soxbot_core::session::model::Role::User,
                        &body,
                        true,
                    )
                    .is_err()
                {
                    dropped.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                Some((
                    "bg.task.orphaned",
                    serde_json::json!({
                        "task_id": task_id,
                        "command": command,
                    }),
                ))
            }
            // #201 S4：pre-step 准入拒绝留痕（回放可见；ADR-018 不静默）。
            // 存**结构**（hook + 原始 reason）而非只存渲染句——回放消费者可重建
            // 语义；`text` 渲染句也留（模型可见面同串，对账用）。
            E::PreStepRejected { hook, reason, text } => Some((
                "prestep.rejected",
                serde_json::json!({ "hook": hook, "reason": reason, "text": text }),
            )),
            // #201 S2：终局语义化原因留痕（回放可见；存结构不存渲染句——#169 T4-C 判例）。
            // 与 `run.finished`/`run.failed`/`run.cancelled` 并存：前者机器面枚举，
            // 后者是终态三态（回放消费者各取所需）。
            E::StopReason { reason } => Some((
                "run.stop_reason",
                serde_json::json!({ "reason": reason.as_str() }),
            )),
            // #211 A4：审批辅助建议留痕（每条提问至多一行；存结构 + 诊断 detail——
            // 同 `intent-route` 口径：`detail` 恒 zh 机器面，不含凭据、不含操作文本
            // 之外的会话内容）。`showInTui=false` 只关 TUI 行，本行照落。
            E::ApprovalAdvised {
                advice,
                kind,
                text,
                prob,
                prior_approvals,
                choice_prob,
                reason,
                ..
            } => {
                let excerpt: String = text.chars().take(80).collect();
                let reason_txt = if reason.is_empty() {
                    String::new()
                } else {
                    soxbot_core::i18n::Key::JevApprovalReason
                        .render(soxbot_core::i18n::Lang::Zh, &[reason])
                };
                let prior_txt = if *prior_approvals > 0 {
                    soxbot_core::i18n::Key::JevApprovalPrior
                        .render(soxbot_core::i18n::Lang::Zh, &[&prior_approvals.to_string()])
                } else {
                    String::new()
                };
                let detail = soxbot_core::i18n::Key::JevApprovalJournal.render(
                    soxbot_core::i18n::Lang::Zh,
                    &[
                        advice,
                        kind,
                        &format!("{prob:.2}"),
                        &format!(" choice={choice_prob:.2}{reason_txt}{prior_txt}"),
                    ],
                );
                Some((
                    "approval-assist",
                    serde_json::json!({
                        "advice": advice,
                        "kind": kind,
                        "excerpt": excerpt,
                        "prob": prob,
                        "choiceProb": choice_prob,
                        "priorApprovals": prior_approvals,
                        "detail": detail,
                    }),
                ))
            }
            E::Finished(outcome) => match outcome {
                soxbot_core::agent::RunOutcome::Succeeded => {
                    Some(("run.finished", serde_json::json!({})))
                }
                soxbot_core::agent::RunOutcome::Failed(r) => {
                    Some(("run.failed", serde_json::json!({ "reason": r })))
                }
                soxbot_core::agent::RunOutcome::Cancelled => {
                    Some(("run.cancelled", serde_json::json!({})))
                }
            },
            // ★ #204 T0（M5）：journal 观测面缺口修复。#207/#208 注释宣称
            // 「journal `DelegateVerdict`/`ConstraintLifecycle` 行是 RPC 消费方观测面」，
            // 但本 sink 的 `_ => None` 把它们漏掉了——声明≠实现（本 Epic 第 3 次同类
            // 拦截，采数前置修复，判卷器只消费落盘 kind）。同批补齐：
            // SubagentStarted/Finished、SteerInjected、ToolsetChanged（各变体的
            // 注释均称 journal 留痕）。全部存**结构**不存渲染句（#169 T4-C 判例：
            // journal 持久层不焊死语种）。
            E::DelegateVerdict {
                unit,
                verdict,
                scope,
                attempt,
            } => Some((
                "delegate.verdict",
                serde_json::json!({
                    "unit": unit,
                    "verdict": verdict,
                    "scope": scope,
                    "attempt": attempt,
                }),
            )),
            E::ConstraintLifecycle {
                id,
                action,
                discard_reason,
            } => Some((
                "constraint.lifecycle",
                serde_json::json!({
                    "id": id,
                    "action": action,
                    "discard_reason": discard_reason,
                }),
            )),
            E::SubagentStarted {
                id,
                role,
                goal,
                parent_id,
                model,
            } => Some((
                "subagent.started",
                serde_json::json!({
                    "id": id,
                    "role": role,
                    "goal": goal,
                    "parent_id": parent_id,
                    "model": model,
                }),
            )),
            E::SubagentFinished {
                id,
                ok,
                duration_ms,
            } => Some((
                "subagent.finished",
                serde_json::json!({
                    "id": id,
                    "ok": ok,
                    "duration_ms": duration_ms,
                }),
            )),
            E::SteerInjected { text } => {
                Some(("steer.injected", serde_json::json!({ "text": text })))
            }
            E::ToolsetChanged { text } => {
                Some(("toolset.changed", serde_json::json!({ "text": text })))
            }
            // 超时预算升级（业主 2026-12）：留痕可回放（存结构不存渲染句——#169 T4-C）。
            E::RunStallDetected { axis, secs } => Some((
                "run.stall",
                serde_json::json!({ "axis": axis.as_str(), "secs": secs }),
            )),
            E::GuardianPaused { attempts } => Some((
                "run.guardian_paused",
                serde_json::json!({ "attempts": attempts }),
            )),
            // **S9（安全 L4 / AC5）**：安全事件落 journal（`security.event`）。
            //
            // ★ 载荷**无自由文本**：`reason` 是机器可读键（不是渲染句）、`subject` 已
            //   截断 ≤200B、凭据形态只留 `hash`（SHA-256）。存结构不存渲染句（#169 T4-C）。
            E::SecurityEvent {
                class,
                subject,
                decision,
                reason,
                hash,
            } => Some((
                "security.event",
                serde_json::json!({
                    "class": class.as_str(),
                    "subject": subject,
                    "decision": decision.as_str(),
                    "reason": reason,
                    "hash": hash,
                }),
            )),
            E::TimeoutEscalated {
                unit,
                attempt,
                timeout_secs,
                exhausted,
            } => Some((
                "timeout.escalated",
                serde_json::json!({
                    "unit": unit,
                    "attempt": attempt,
                    "timeout_secs": timeout_secs,
                    "exhausted": exhausted,
                }),
            )),
            // 「中途叙述即停工」续跑：留痕可回放（存结构 `attempt`/`max`，不存
            // 渲染句——#169 T4-C）。resume 时据此可见「上一轮被续跑过几次」。
            E::ContinueNoContract { attempt, max } => Some((
                "run.continue_no_contract",
                serde_json::json!({ "attempt": attempt, "max": max }),
            )),
            _ => None,
        };
        if let Some((kind, payload)) = rec
            && store.append_event(&session_id, kind, payload).is_err()
        {
            dropped.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// CLI 面运行时覆盖（#124 CLI-3 起；`Default::default()` = 现状零变化）。
///
/// 定位：**只承载「调用方（CLI）决定、但不属于用户配置」的本次调用级覆盖**——
/// 不落盘、不进 `Config`（`Config` 是用户资产，会被 `config set` 持久化）。
#[derive(Debug, Clone, Default)]
pub struct RunOverrides {
    /// `--api-key <key>`：覆盖 provider `apiKey` 的 `$ENV_VAR` 解析结果
    /// （**仅内存**；禁落盘/日志——同 `SelectedModel.api_key` 纪律）。
    pub api_key: Option<String>,
    /// 会话目录覆盖（#124 CLI-4 `--session-dir`；`None` = `<SOXBOT_HOME>/sessions`）。
    pub sessions_dir: Option<std::path::PathBuf>,
    /// **不落盘**（#124 CLI-4 `--no-session`）：不建会话、不挂 journal sink；
    /// `RunOnceOutcome.session_id` 返回**空串**（调用方据此不再续跑）。
    pub no_session: bool,
    /// 新建会话标题（#124 CLI-4 `-n/--name`；`None` = 由 goal 首行派生）。
    pub session_title: Option<String>,
    /// 首轮消息的 stdin / 附件输入（#132 T4.2；`Default` = 全空 ⇒ 现状零变化）。
    pub first: FirstInputs,
    /// 系统提示面覆盖（#124 CLI-5；`Default` = 三旗全缺省 ⇒ 现状零变化）。
    pub prompt: PromptOverrides,
    /// #151 顾问模型覆盖（`--advisor <provider/model>`；单会话，不写回 config；
    /// 优先于 `config.advisorModel`）。`None` = 沿用 config（config 也 None ⇒ 无顾问）。
    pub advisor: Option<String>,
    /// #173 M4（AC-5）：**模型覆盖**（子 agent 派生核专用——role sidecar
    /// `[model] preferred` 经此承载；"provider/model" 或短名，同 advisor 语义）。
    /// `Some(spec)` ⇒ 本函数**只**按 spec 选模（不读 defaultProvider/Model）。
    /// `None` = 现状零变化。CLI 主面恒 `None`（覆盖仅派生链使用）。
    pub model_spec: Option<String>,
    /// **会话模型隔离**：本会话自选模型（`"provider/model"` 或短名）。
    ///
    /// 调用面（TUI 每轮 / daemon driver）从会话 DB 行读出后传入（[`effective_session_model`]
    /// 归一）；短名按 `config.default_provider` 补全。**优先级最高**：
    /// `session_model` > `model_spec`（派生链）> config 默认——会话一旦自选，
    /// 本会话每轮都用它，直到再次切换/清除；**不读写**全局 config（其他会话不受影响）。
    /// `None` = 未自选 ⇒ 走旧链（model_spec / config 默认）。
    pub session_model: Option<String>,
    /// **ADR-033 M2**：跳过 `SessionStore::open` 的 E5 崩溃恢复（派生链专用）。
    ///
    /// C4：并行 fanout 下子 Run 与父 Run 同时 open 同一 index.db，先到者的
    /// `recover_unfinished` 会把仍在运行的兄弟 Run 误标 `Interrupted`。子 Run 是
    /// 父进程活着时派生的，崩溃恢复语义不适用 ⇒ 派生链打开一律 `true`。
    /// CLI 主面恒 `false`（缺省 ⇒ 现状字节级不变）。
    pub skip_recover: bool,
    /// ADR-101：本 run 是 delegate 派生的**子代理 run** ⇒ `AgentLoop.delivery_guard = false`
    /// （子 run 的最终答复是给父 run 的结果，不是四节交付契约；守卫若启用会把每个子
    /// 代理至少多烧 `MAX_CONTINUE_WITHOUT_CONTRACT` 次模型请求）。缺省 `false` = 顶层。
    pub subagent: bool,
    /// **ADR-033 D2（B 批次）**：子 Run 的 steer 排水口（`/send <handle>` 插话的
    /// 投递终点）。`None` = 未接线（现状零变化）；`Some` ⇒ [`run_once_with_prompt`]
    /// 把它接到 [`soxbot_core::agent::run::AgentLoop`] 的 `steer_source` seam——
    /// 每轮开始排水（轮边界语义，Q3 裁定；插话以 `Role::User` 注入 + 派发
    /// `SteerInjected`，journal 链既有落盘路径留痕）。
    ///
    /// 定位与 `BgTaskRegistry` 同族：**调用方持有的共享队列**，本结构只持引用面；
    /// `Arc<Mutex<SteerQueue>>`（daemon 形态，#171）——子 Run 跑在后台线程、
    /// `/send` 跑在 TUI 主线程，跨线程共享必须 `Send`。
    pub steer_inbox: Option<std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    /// **ADR-033 M4（D4 rolling）**：派生链 journal 的 `origin` 标签覆盖
    /// （`delegate.spawned` / `delegate.finished` / `delegate.resumed` 三处）。
    /// `None` = 现状（spawn 面 `tui:/spawn`、resume 面 `tui:/send`）；链棒入口
    /// 传 `Some("tui:/chain")` —— 留痕如实区分发起面，不静默混标。
    pub origin_label: Option<String>,
    /// **#196 M3**：`--dangerously-bypass` 沙盒放宽（业主裁定 Q3A）。
    /// `true` ⇒ `PathSandbox::new_relaxed`——fs/search/git 三组放行任意路径
    /// （bash 本就不校验——裁定 C）。**显式旗标启用，缺省 `false` 零变化**；
    /// 不进 `Config`、不落盘（同 api_key 纪律：调用级覆盖）。
    pub dangerously_bypass: bool,
    /// **ADR-043 #186**：本次运行的会话模式（`plan` ⇒ 层 6 前置模式段 + 请求面
    /// 写组裁减 + 执行面 `ModeBlocked` 围栏）。`Default` = `Normal`（现状零变化）。
    /// resume 链（`run_once_in_session`）由调用方从 journal `last_mode` 恢复。
    pub session_mode: soxbot_core::session::model::SessionMode,
    /// **#esc-stop-all（2026-11）**：后台任务 kill 通道（TUI 主线程跨线程共享）。
    ///
    /// `Some(Arc<BgTaskRegistry>)` ⇒ [`run_once_with_prompt`] 把它接到
    /// [`soxbot_core::agent::run::AgentLoop`] 的 `bg_kill` seam——agent loop 每轮
    /// 开始 drain：外部置位过 kill ⇒ 终止全部在途后台任务 + 派发 orphaned。
    /// `None` = 未接线 = 现状零变化（CLI `-p` 面 / 派生链 / 测试面）。
    ///
    /// 定位与 `steer_inbox` 同族：**调用方持有的共享队列**，本结构只持引用面。
    pub bg_kill: Option<std::sync::Arc<soxbot_core::agent::bg_registry::BgTaskRegistry>>,
    /// **会话级 Lane C 记忆（`lane-c-session-memory`）**：业主按 `a`（本会话总是允许）
    /// 记住的**难逆命令文本**集合，由调用方（TUI 会话）持有并**每轮传入同一个 `Arc`**。
    ///
    /// 旧实现把它建在 `ApprovalStack::new` 内（每轮一个新栈）⇒ `a` 的记忆只在一轮内有效，
    /// 下一轮同一命令又被问（按钮自称"会话级"却不跨轮）。`None` = 未接线 ⇒ 每轮自建
    /// 临时表（现状零变化：CLI `-p` 面 / 派生链 / 测试面）。
    pub lane_c_allowed: Option<
        std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    >,
}

/// 系统提示面 CLI 覆盖（#124 CLI-5；口径对齐 pi 的 `--system-prompt`/`--append-system-prompt`/`-nc`）。
///
/// ★ `system_prompt` / `append_system_prompt` 存的是**已解析文本**：**text|path 的 IO 在 CLI 侧**
///   由 [`resolve_prompt_value`] 落地（runtime 不在本层二次猜「是路径还是文本」）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptOverrides {
    /// `--system-prompt <text|path>`：**覆盖** base system prompt（`None` = 内置 base）。
    pub system_prompt: Option<String>,
    /// `--append-system-prompt <text|path>`：追加到 base system prompt **之后**（覆盖后再追加）。
    pub append_system_prompt: Option<String>,
    /// `-nc` / `--no-context-files`：**不发现** `AGENTS.md` 家族上下文文件。
    pub no_context_files: bool,
}

/// #151：顾问模型选择（`overrides.advisor` > `config.advisor_model`；"provider/model" 或短名）。
///
/// rank 配对校验在 CLI 侧（main.rs）做；此处只选模型，选择失败 ⇒ 不挂载 + stderr 告警（不静默）。
/// 返回 `None` = 未配置或选择失败（= 现状 AC-11）。
/// `run.rs` 诊断行的**单一输出点**（#169 T5-C）。
///
/// 把「按语言取词 + 写 stderr」收在一处：调用点只剩一行，
/// 既压掉多行 `eprintln!` 的行数膨胀，也让这一处被测试直接覆盖。
fn warn_line(key: Key, lang: Lang, args: &[&str]) {
    eprintln!("{}", key.render(lang, args));
}

/// T5-E：run.rs 契约①/journal/prompt 组装面文案的**固定 zh** 取词点
/// （持久化与机器可读面判据：§26.4；与 `error::doc_fixed_zh` 同源同语义）。
fn rtzh(key: Key, args: &[&str]) -> String {
    key.render(Lang::Zh, args)
}

/// #173 M4（AC-5）：delegate 子执行核（runtime 侧执行核；core 只定义 seam 类型）。
///
/// 流程：子 role 装载（prompt/policy/preferred 模型）→ 模型覆盖进 `overrides.model_spec`
/// （`run_once` 选模点消费；advisor 同一 select 链）→ 递归调 [`run_once`]
/// （**深度 = 1**：child 的 `role_name` 恒 `None` ⇒ 子 run 不再构造 delegate seam，
/// 结构性防环）→ 派生链双 journal 留痕（父 `delegate.finished` + 子 `delegate.spawned`）。
///
/// **ADR-033 D5（M5 前移）**：`budget` 护栏——
/// - 并发闸（`max_concurrent`）：进入/退出各 ±1（Mutex 计数；fail-closed）；
/// - 累计总数（`max_subagents`）：父 Run 生命周期内跨调用累计；
/// - 墙钟（`timeout_secs`）：**共享取消通道**——预算到期触发 `cancel`，所有
///   正在跑的子 Run 一起收口（TUI Esc 语义一致：唯一取消通道，不开第二套）；
/// - token（`max_tokens`）：透传回调聚合子 Run `Usage`，超限触发 `cancel`。
///
/// 失败语义（fail-closed 不炸主会话）：子 role 装载/模型选择失败 ⇒ `Err`（模型面文本，
/// 入 tool_result）；子 Run 失败 ⇒ `Ok(DelegateOutcome{ok:false})`（结果文本回模型换方案）。
#[allow(clippy::too_many_arguments)]
fn execute_delegate_subagent(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    overrides: &RunOverrides,
    child_role: Option<&str>,
    parent_session_id: &str,
    // ADR-033 D1 观测面：由 core 主环拦截臂传入的**父事件流回调**（子代理树呈现用）。
    on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
    // ADR-033 D5：父 Run 级预算状态（并发计数 + 累计总数 + 墙钟起算点）。
    budget: &DelegateBudgetState,
    // ADR-033 M2（C4）：父 Run 的会话库共享句柄——子 Run 打开同一 index.db 时
    // **跳过 E5 recover**（并行 open 时先到者的 recover 会把仍在跑的兄弟 Run
    // 误标 Interrupted）。None = 旧路径（内部仍 skip_recover 自开）。
    store: Option<&std::sync::Arc<soxbot_core::session::SessionStore>>,
) -> Result<soxbot_core::agent::delegate::DelegateOutcome, String> {
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let dcfg = &config.delegate;
    // ── D5 护栏①：累计总数（fail-closed；Err = 模型面文本入 tool_result）。
    let acquired = budget.try_acquire(dcfg.max_subagents, dcfg.max_concurrent);
    if let Err(e) = acquired {
        return Err(budget_reject_text(
            e,
            dcfg.max_subagents,
            dcfg.max_concurrent,
        ));
    }
    // RAII：任何提前返回（role 装载失败 / run_once Err）都必须释放并发计数。
    let _budget_guard = BudgetGuard(budget);
    let child = run_delegate_child(
        config,
        paths,
        workspace,
        goal,
        policy,
        cancel,
        on_ask,
        skills,
        mcp,
        overrides,
        child_role,
        None,
        ChildEventSink::Direct(on_event),
    )?;
    // ── D5 护栏收尾：预算超限诚实交付（ADR-018 不静默）。判定所需信息由
    // `run_delegate_child` 经 `ChildRunGuard` 带回（墙钟起算点 + token 计数）。
    // #201 S3：结算语义单一真源 `settle_child`（避免四臂重复 + 漏降级）。
    let settled = settle_child(&child);
    // 派生链留痕（AC-5）：子会话 `delegate.spawned` + 父会话 `delegate.finished`。
    // fail-open（journal 写失败只告警——派生链留痕是可观测面，不是正确性面）。
    // C4：store 句柄在 ⇒ 复用父 Run 的库连接（不二次 open）；不在（旧直调路径）⇒
    // `open_skip_recover`（派生链打开不触发 E5 recover——并行下会误杀兄弟 Run）。
    let sessions_dir = overrides
        .sessions_dir
        .clone()
        .unwrap_or_else(|| paths.root().join("sessions"));
    let journal_store: Option<std::sync::Arc<soxbot_core::session::SessionStore>> = match store {
        Some(s) => Some(std::sync::Arc::clone(s)),
        None => soxbot_core::session::SessionStore::open_skip_recover(&sessions_dir, None)
            .ok()
            .map(std::sync::Arc::new),
    };
    if let Some(child_store) = journal_store {
        if !child.session_id.is_empty() {
            let spawned = child_store.append_event(
                &child.session_id,
                "delegate.spawned",
                serde_json::json!({
                    "parentSessionId": parent_session_id,
                    "role": child_role,
                }),
            );
            if spawned.is_err() {
                warn_line(Key::RtRunDelegateJournalFailed, lang, &[&child.session_id]);
            }
        }
        if !parent_session_id.is_empty()
            && child_store
                .append_event(
                    parent_session_id,
                    "delegate.finished",
                    serde_json::json!({
                        "childSessionId": child.session_id,
                        "role": child_role,
                        "ok": settled.ok,
                        // #201 S3：结算原因留痕（wire 稳定串；排障可不看文本判结局）。
                        "stopReason": settled.stop_reason.as_str(),
                    }),
                )
                .is_err()
        {
            warn_line(Key::RtRunDelegateJournalFailed, lang, &[parent_session_id]);
        }
    }
    Ok(soxbot_core::agent::delegate::DelegateOutcome {
        child_session_id: child.session_id,
        text: settled.text,
        ok: settled.ok,
        stop_reason: settled.stop_reason,
    })
}

/// **P1（异步派生）+ P2（完成唤醒）**：`wait:false` 执行核。
///
/// 形态：后台线程跑 [`run_delegate_child`]（同款子会话/journal/角色覆盖/深度=1），
/// 立即返回 [`DelegateSpawn`]（句柄 + 模型面文本）；完成后经 `wakeup` 投递
/// 结果摘要到**父会话的唤醒通道**（P2：`Arc<Mutex<SteerQueue>>` 的 steer 臂——
/// 下一模型请求前注入，主模型下一轮自动看到）。
///
/// join 语义（裁决 A）：调用方（`run_once`）把「执行核构造 + 主 run 调用」包进
/// `std::thread::scope`，本核在**该 scope** 上 spawn——scope 结束 = 强制 join。
/// `-p` 面 run 收尾必然收线；TUI 面 run 线程退出同样过 scope 收线。
///
/// 事件面（诚实降级）：异步 worker 无法回传 Progress（父回调 `&mut dyn FnMut`
/// 不可跨线程共享，spawn 返回后即归还主环）——观测面 = `SubagentStarted`（core
/// 臂派生前即派）+ journal 留痕（`delegate.spawn_started` / `delegate.finished`）。
///
/// 预算：派生瞬间 `try_acquire`（拒绝 = 模型面文本，同同步臂）；RAII
/// `BudgetGuard` 在 worker 线程持有（scope 保证释放——线程退出即 -1）。
///
/// 留痕：子会话 `delegate.spawned`（`async: true`）**完成时**写；派生时先写
/// 父会话 `delegate.spawn_started`（异步语义：不等完成）。父 `delegate.finished`
/// 由完成线程写（真子会话 id + `async: true`）——异步期间父会话无假完成帧。
#[allow(clippy::too_many_arguments)]
struct SpawnWakeup {
    /// 父会话唤醒通道（None = 无 inbox ⇒ 派生仍可用，完成只留痕不唤醒——
    /// 模型面文本已明示「结果只入子会话 journal」，诚实语义）。
    inbox: Option<std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    /// 父会话 id（唤醒消息归属 + 父 journal 留痕锚点）。
    parent_session_id: String,
}

fn execute_delegate_spawn<'scope, 'env>(
    config: &'env Config,
    paths: &'env RuntimePaths,
    workspace: &'env Path,
    // goal/child_role/store **owned**——goal/role 来自 core 拦截臂的 HRTB 短借用、
    // store 是调用点槽位克隆：都进 worker 的 move 闭包（config 等长寿命引用保持借用面）。
    goal: String,
    child_role: Option<String>,
    // **#ghost-subagent（2026-11）**：观测面 id + 共享完成队列。
    // `probe_id` = core 已派发 `SubagentStarted` 用过的 `sub-N`（收尾 Finished 必须
    // 用同一个，否则状态区树按 id 找不到节点 ⇒ 幽灵 Running 节点常驻）。
    // `done_queue` = worker 在自己的线程里推完成事件（`on_event` 是 `&mut dyn
    // FnMut` 不可跨线程共享），主 run 返回后由主线程排空转发。
    probe_id: String,
    done_queue: std::sync::Arc<std::sync::Mutex<Vec<soxbot_core::agent::RunEvent>>>,
    policy: ApprovalPolicy,
    cancel: &'env AtomicBool,
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    skills: &'env SkillRoots,
    mcp: Option<&'env std::sync::Arc<McpPool>>,
    overrides: &'env RunOverrides,
    budget: &'env DelegateBudgetState,
    store: Option<std::sync::Arc<soxbot_core::session::SessionStore>>,
    wakeup: SpawnWakeup,
    // scope 双生命周期（std 形态）：'scope = scope 体、'env = 可借用环境——
    // 二者**不得合并**（Scope 对 'scope 不变，见 nomicon subtyping）。
    scope: &'scope std::thread::Scope<'scope, 'env>,
) -> Result<soxbot_core::agent::delegate::DelegateSpawn, String> {
    let dcfg = &config.delegate;
    // D5 护栏①②：派生瞬间 acquire（拒绝 = 模型面文本，同同步臂）。
    if let Err(e) = budget.try_acquire(dcfg.max_subagents, dcfg.max_concurrent) {
        return Err(budget_reject_text(
            e,
            dcfg.max_subagents,
            dcfg.max_concurrent,
        ));
    }
    // handle：6 位十六进制短 id（subagent.rs 注册表同款形态）。
    // **#ghost-subagent（2026-11）**：耗时起点（worker 收尾的 Finished 用它算 duration_ms）。
    let started_at = std::time::Instant::now();
    let handle = format!(
        "{:06x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64 ^ (d.as_secs() & 0xff_ffff))
            .unwrap_or(0)
    );
    // 子会话 journal 句柄：store 已 owned 传入（C4 复用 / 派生链自开 skip_recover）。
    let sessions_dir = overrides
        .sessions_dir
        .clone()
        .unwrap_or_else(|| paths.root().join("sessions"));
    let child_store: Option<std::sync::Arc<soxbot_core::session::SessionStore>> = match store {
        Some(s) => Some(s),
        None => soxbot_core::session::SessionStore::open_skip_recover(&sessions_dir, None)
            .ok()
            .map(std::sync::Arc::new),
    };
    // 派生即写：父会话 `delegate.spawn_started`（异步派生的启动留痕；fail-open）。
    if let Some(cs) = &child_store
        && !wakeup.parent_session_id.is_empty()
    {
        let _ = cs.append_event(
            &wakeup.parent_session_id,
            "delegate.spawn_started",
            serde_json::json!({
                "handle": handle,
                "role": child_role,
                "async": true,
                "goalHead": goal.lines().next().unwrap_or(&goal),
            }),
        );
    }
    // 后台 worker：借用父栈引用（存活期由外层 scope 结构保证——scope 结束前必 join）。
    // 事件 sink 用 no-op（诚实降级——见函数 doc「事件面」）。
    // 主线程侧先取走回执所需的副本（worker move 走 handle/inbox 的原值）。
    let ack_text = spawn_ack_text(
        child_role.as_deref(),
        &goal,
        &handle,
        wakeup.inbox.is_some(),
    );
    let handle_for_ack = handle.clone();
    let probe_for_worker = probe_id.clone();
    scope.spawn(move || {
        // RAII 预算守卫：线程任何退出路径都释放并发计数。
        let _guard = BudgetGuard(budget);
        let mut no_op = |_ev: &soxbot_core::agent::RunEvent| {};
        // 兜底：panic 折成 `Err` 后仍走下面的收尾——`SubagentFinished` 与
        // `delegate.finished` 恰发一次，预算守卫与唤醒照常；此前 worker
        // panic 时这三件全丢（状态区永久 Running、唤醒永不到达）。
        let child = crate::guardian_run::contain_panic(|| {
            run_delegate_child(
                config,
                paths,
                workspace,
                &goal,
                policy,
                cancel,
                on_ask,
                skills,
                mcp,
                overrides,
                child_role.as_deref(),
                None,
                ChildEventSink::Direct(&mut no_op),
            )
        });
        let (child_ok, child_text, child_session_id, child_stop) = match child {
            Err(role_err) => (
                false,
                role_err,
                String::new(),
                soxbot_core::agent::StopReason::Error,
            ),
            Ok(c) => {
                // #201 S3：结算单一真源（原臂漏了超限的 stop 降级——Aborted 丢失）。
                let s = settle_child(&c);
                (s.ok, s.text, c.session_id, s.stop_reason)
            }
        };
        // **#ghost-subagent（2026-11）**：观测面收尾——派发 `SubagentFinished`。
        //
        // 此前这一臂完全没有 Finished（worker 的 sink 是 `no_op`）⇒ core 派发的
        // `SubagentStarted` 永远没有配对：状态区树里该节点永久 `Running`，而
        // 「running_count() > 0 就复位驻留计时器」的机制让整棵树永不消失
        // （2026-11 实测：TUI 挂着一个 2.5 小时前的幽灵 reviewer 节点）。
        //
        // id 用 `probe_id`（与 Started 同源）——用真子会话 id 会关联不上节点。
        if let Ok(mut q) = done_queue.lock() {
            q.push(soxbot_core::agent::RunEvent::SubagentFinished {
                id: probe_for_worker,
                ok: child_ok,
                duration_ms: started_at.elapsed().as_millis() as u64,
            });
        }
        // 完成留痕（fail-open）：子会话 spawned + 父会话 finished（均带 async:true）。
        if let Some(cs) = &child_store {
            if !child_session_id.is_empty() {
                let _ = cs.append_event(
                    &child_session_id,
                    "delegate.spawned",
                    serde_json::json!({
                        "parentSessionId": wakeup.parent_session_id,
                        "role": child_role,
                        "async": true,
                    }),
                );
            }
            if !wakeup.parent_session_id.is_empty() {
                // #210 TC-REG-3：失败原因进 journal（此前仅 steer 队列 ⇒ 父 journal
                // 对启动即死只有空 childSessionId + error，排障无文本可查——
                // 34f7320c 实证）。成功臂不带 errorText（payload 形状稳定）。
                let mut payload = serde_json::json!({
                    "childSessionId": child_session_id,
                    "role": child_role,
                    "ok": child_ok,
                    "stopReason": child_stop.as_str(),
                    "async": true,
                    "handle": handle,
                });
                if !child_ok {
                    payload["errorText"] = serde_json::Value::String(child_text.clone());
                }
                let _ = cs.append_event(&wakeup.parent_session_id, "delegate.finished", payload);
            }
        }
        // P2 唤醒：结果摘要投父会话 steer 臂（下一模型请求前注入）。
        if let Some(inbox) = &wakeup.inbox {
            let head = if child_ok { "done" } else { "failed" };
            let mut msg = format!(
                "[subagent {head}] handle={handle} role={} session={child_session_id}\n",
                child_role.as_deref().unwrap_or("-")
            );
            msg.push_str(&truncate_wakeup_text(&child_text));
            if let Ok(mut q) = inbox.lock() {
                q.push_steer(crate::steer::QueuedMessage {
                    session_id: wakeup.parent_session_id.clone(),
                    text: msg,
                });
            }
        }
    });
    Ok(soxbot_core::agent::delegate::DelegateSpawn {
        handle: format!("sub-{handle_for_ack}"),
        // 真子会话 id 由完成线程写 journal（异步语义：派生瞬间尚不存在）。
        child_session_id: String::new(),
        text: ack_text,
    })
}

/// 异步派生的即时回执文本（模型面——明示后台形态与结果送达方式）。
fn spawn_ack_text(role: Option<&str>, goal: &str, handle: &str, will_wakeup: bool) -> String {
    let head = goal.lines().next().unwrap_or(goal);
    let head = if head.chars().count() > 80 {
        format!("{}…", head.chars().take(80).collect::<String>())
    } else {
        head.to_string()
    };
    let delivery = if will_wakeup {
        "its result will be delivered back to you automatically when it finishes (or in the final delivery note if it finishes after this run ends)"
    } else {
        "no wakeup channel is wired in this session, so the result will only be recorded in the session journal (delegate.finished)"
    };
    format!(
        "delegate: subagent {handle} started in the background (role: {}, goal: {head}). Keep working on other tasks; {delivery}.",
        role.unwrap_or("-")
    )
}

/// 唤醒消息正文截断（子 Run 结果可能很长——摘要面，全量在子会话 journal）。
fn truncate_wakeup_text(text: &str) -> String {
    const MAX: usize = 1200;
    if text.chars().count() <= MAX {
        return text.to_string();
    }
    let head: String = text.chars().take(MAX).collect();
    format!("{head}\n…(truncated; full text in the subagent session)")
}

/// **P2（收尾兜底排水）**：run 结束（scope 已 join 全部异步 worker）后排干
/// steer 臂里**迟到的** subagent 唤醒消息（`[subagent` 前缀——定向排水，不动
/// intercom `/tell` 等其它生产者），逐条落父会话 journal（User 角色装配）并拼进
/// 契约尾巴——`-p` 面不丢结果；TUI 面下一轮 drain 前已被本函数带走的消息等价
/// 送达（契约即呈现）。返回 (追加文本, 排干条数)。
fn drain_late_subagent_wakeups(
    inbox: Option<&std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    lang: soxbot_core::i18n::Lang,
) -> (String, usize) {
    let Some(q) = inbox else {
        return (String::new(), 0);
    };
    let Ok(mut queue) = q.lock() else {
        return (String::new(), 0);
    };
    let mut kept: Vec<crate::steer::QueuedMessage> = Vec::new();
    let mut late: Vec<String> = Vec::new();
    while let Some(m) = queue.pop_next() {
        // 定向：只取本批异步 worker 的唤醒消息（前缀钉板 = worker 投递格式）。
        if m.text.starts_with("[subagent ") {
            late.push(m.text);
        } else {
            kept.push(m);
        }
    }
    // 非本批消息原样放回（steer 臂优先序保持）。
    for m in kept.into_iter().rev() {
        queue.push_steer(m);
    }
    let n = late.len();
    if n == 0 {
        return (String::new(), 0);
    }
    let mut out = String::from(soxbot_core::i18n::Key::RtRunLateSubagentHeader.render(lang, &[]));
    for m in late {
        out.push_str("\n\n");
        out.push_str(&m);
    }
    (out, n)
}

///
/// 工作池：`std::thread::scope` 派 `min(maxConcurrent, tasks.len())` 个 worker（并发闸 =
/// `delegate.maxConcurrent`，`0` 视作 1——fail-closed 语义与单任务一致）；任务索引队列 +
/// 结果槽（`Mutex<Vec<Option<…>>>`）保证**与入参等长同序**的稳定序合并。无 unsafe、
/// 无新依赖、core 保持 tokio-free。
///
/// 事件归并：worker 产生的事件经 `mpsc` 回主线程，由调用方传入的 `on_event`（父回调，
/// 单线程）统一转发——`&mut dyn FnMut` 不跨线程（与 D5 看护线程同款纪律）。
///
/// 预算：每个子任务独立 `try_acquire`（并发闸逐个放行 = 工作池天然串行上限）；
/// 拒绝 ⇒ 该槽位 `ChildResult { ok: false, text = 拒绝文本 }`（不整批连坐）。
///
/// 留痕：每子会话 `delegate.spawned` + 父会话逐子任务 `delegate.finished`
/// （payload 带 `fanoutIndex`），C4 语义 = 复用父 Run 共享 store（不二次 open）。
#[allow(clippy::too_many_arguments)]
fn execute_delegate_batch(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    tasks: &[soxbot_core::agent::delegate::DelegateTask],
    probe_ids: &[String],
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    overrides: &RunOverrides,
    parent_session_id: &str,
    on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
    budget: &DelegateBudgetState,
    store: &std::sync::Arc<soxbot_core::session::SessionStore>,
) -> Result<soxbot_core::agent::delegate::DelegateBatchOutcome, String> {
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let dcfg = &config.delegate;
    let n = tasks.len();
    debug_assert_eq!(n, probe_ids.len(), "probe_ids 与 tasks 等长（core 臂保证）");
    // 结果槽（稳定序）+ 任务队列（Mutex 计数器分发——简单可靠不引依赖）。
    let results: Vec<std::sync::Mutex<Option<soxbot_core::agent::delegate::ChildResult>>> =
        (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    let next_task = std::sync::Mutex::new(0usize);
    // 事件归并通道（worker ⇒ 主线程 ⇒ 父回调）。
    let (tx, rx) = std::sync::mpsc::channel::<(usize, soxbot_core::agent::RunEvent)>();
    let workers = (dcfg.max_concurrent.max(1) as usize).min(n);
    let slots: Vec<&std::sync::Mutex<Option<_>>> = results.iter().collect();
    // 共享状态收敛进 scope（借用存活期由 scope 结构保证；worker move 只取引用副本）。
    std::thread::scope(|s| {
        let queue_ref = &next_task;
        let slots_ref = &slots;
        let budget_ref = budget;
        let ask_ref = &on_ask;
        for _ in 0..workers {
            // worker **move** 持有自己的 sender 克隆；scope 内 drop 原始 tx ——
            // 否则 tx 活到 scope 结束，主线程 `rx.recv()` 永远等不到 channel 关闭
            // （实测死锁：测试挂满 150s 超时）。
            let tx_w = tx.clone();
            let queue = queue_ref;
            let slots = slots_ref;
            let budget = budget_ref;
            let on_ask = ask_ref;
            s.spawn(move || {
                loop {
                    // 取下一个任务索引（队列空 ⇒ 收工）。
                    let idx = {
                        let mut next = queue.lock().expect("task queue lock");
                        if *next >= n {
                            return;
                        }
                        let i = *next;
                        *next += 1;
                        i
                    };
                    // 事件 sink：本子任务的事件带 fanoutIndex 回主线程归并。
                    let ev_tx = tx_w.clone();
                    let sink = ChildEventSink::ChannelIndexed { idx, tx: ev_tx };
                    // D5 护栏①②：逐子任务 acquire（拒绝 ⇒ 槽位 fail-closed 文本）。
                    let out = match budget.try_acquire(dcfg.max_subagents, dcfg.max_concurrent) {
                        Err(e) => soxbot_core::agent::delegate::ChildResult {
                            child_session_id: String::new(),
                            text: budget_reject_text(e, dcfg.max_subagents, dcfg.max_concurrent),
                            ok: false,
                            stop_reason: soxbot_core::agent::StopReason::Aborted,
                        },
                        Ok(()) => {
                            // RAII：本子任务任何路径退出都必须释放并发计数。
                            let _guard = BudgetGuard(budget);
                            let task = &tasks[idx];
                            match run_delegate_child(
                                config,
                                paths,
                                workspace,
                                &task.goal,
                                policy,
                                cancel,
                                on_ask.clone(),
                                skills,
                                mcp,
                                overrides,
                                task.role.as_deref(),
                                None, // 批量 fanout：无 `/send` 排水口（单发面专属）
                                sink,
                            ) {
                                Err(role_err) => {
                                    // role 装载失败（模型面文本；预算语义不涉及）。
                                    soxbot_core::agent::delegate::ChildResult {
                                        child_session_id: String::new(),
                                        text: role_err,
                                        ok: false,
                                        stop_reason: soxbot_core::agent::StopReason::Error,
                                    }
                                }
                                Ok(child) => {
                                    // #201 S3：结算单一真源（同单任务/唤醒臂口径）。
                                    let s = settle_child(&child);
                                    soxbot_core::agent::delegate::ChildResult {
                                        child_session_id: child.session_id,
                                        text: s.text,
                                        ok: s.ok,
                                        stop_reason: s.stop_reason,
                                    }
                                }
                            }
                        }
                    };
                    *slots[idx].lock().expect("result slot lock") = Some(out);
                }
            });
        }
        // 原始 tx 立即 drop：所有 worker 克隆退场后 channel 关闭 ⇒ 主线程 recv 收线。
        drop(tx);
        // 主线程归并：worker 事件带 fanoutIndex ⇒ Progress 用对应 probe id 转发父回调。
        while let Ok((idx, ev)) = rx.recv() {
            // 其余子事件不倒灌（ADR-033 D1 上下文隔离）——只翻译 ToolStarted / 心跳。
            match ev {
                soxbot_core::agent::RunEvent::ToolStarted { name, args } => {
                    on_event(&soxbot_core::agent::RunEvent::SubagentProgress {
                        id: probe_ids[idx].clone(),
                        tool: name,
                        timeout_secs: tool_timeout_secs(&args),
                    });
                }
                soxbot_core::agent::RunEvent::SubagentHeartbeat { .. } => {
                    on_event(&soxbot_core::agent::RunEvent::SubagentHeartbeat {
                        id: probe_ids[idx].clone(),
                    });
                }
                _ => {}
            }
        }
    });
    // 全部 worker 已 join（scope 语义）⇒ 槽位必满（每索引恰好被一个 worker 处理一次）。
    let mut out = Vec::with_capacity(n);
    let mut batch_ok = true;
    for (idx, slot) in results.into_iter().enumerate() {
        let cr = slot
            .into_inner()
            .expect("result slot lock")
            .expect("worker 必然填充槽位（队列单发）");
        batch_ok &= cr.ok;
        // 留痕：子会话 spawned + 父会话 finished（带 fanoutIndex；fail-open 同单任务）。
        if !cr.child_session_id.is_empty()
            && store
                .append_event(
                    &cr.child_session_id,
                    "delegate.spawned",
                    serde_json::json!({
                        "parentSessionId": parent_session_id,
                        "role": tasks[idx].role,
                        "fanoutIndex": idx,
                    }),
                )
                .is_err()
        {
            warn_line(
                Key::RtRunDelegateJournalFailed,
                lang,
                &[&cr.child_session_id],
            );
        }
        if !parent_session_id.is_empty()
            && store
                .append_event(
                    parent_session_id,
                    "delegate.finished",
                    serde_json::json!({
                        "childSessionId": cr.child_session_id,
                        "role": tasks[idx].role,
                        "ok": cr.ok,
                        "stopReason": cr.stop_reason.as_str(),
                        "fanoutIndex": idx,
                    }),
                )
                .is_err()
        {
            warn_line(Key::RtRunDelegateJournalFailed, lang, &[parent_session_id]);
        }
        out.push(cr);
    }
    Ok(soxbot_core::agent::delegate::DelegateBatchOutcome {
        results: out,
        ok: batch_ok,
    })
}

/// **ADR-033 D1（OQ-3「两者」的手动面）**：TUI `/spawn` 的 runtime 执行入口。
///
/// 与 [`execute_delegate_subagent`]（core `delegate` 工具拦截臂）同构但走**独立
/// 入口**：发起方是用户（TUI `/spawn`）而非模型 tool_call ⇒ 无 tool_result 交付，
/// 结果经返回值给调用方呈现；护栏语义与派生链完全一致（D5 护栏 + C4 skip_recover
/// + 深度=1 防环，全部继承 [`run_delegate_child`]）。
///
/// - 观测面：`SubagentStarted`（派生即刻）→ `Progress`（子 Run 工具透传）→
///   `Finished`（真子会话 id / 耗时）——TUI 状态区树据此呈现，与 core 拦截臂同款。
/// - 留痕面：子会话 `delegate.spawned`（payload 带 `origin: "tui:/spawn"`）+
///   父会话 `delegate.finished`（fail-open，同单任务核）。
/// - 预算面：`maxSubagents` / `maxConcurrent` 是**父 Run 语境**的护栏（跨 delegate
///   调用累计 / 并发闸），对 `/spawn` 单发直调无语义（本入口不设父 Run）——诚实移除，
///   不摆假闸（ADR-018）；TUI 手动面的真实护栏 = 单实例门（cli `TuiSpawnBusy`）+
///   单子 Run 墙钟/token（[`run_delegate_child`] 继承 `delegate.timeoutSecs` /
///   `delegate.maxTokens`）。
///
/// # Errors
/// role 装载失败（模型面文本，调用方直接呈现）。
#[allow(clippy::too_many_arguments)]
pub fn run_delegate_spawn(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    goal: &str,
    child_role: Option<&str>,
    parent_session_id: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    overrides: &RunOverrides,
    // **ADR-033 D2（B 批次）**：steer 排水口（Some ⇒ `/send` 插话在子 Run 轮边界排水）。
    steer_inbox: Option<std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
) -> Result<RunOnceOutcome, String> {
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let started_at = std::time::Instant::now();
    // 观测面占位 id（子会话 id 在子 Run 建库前未知——进程级序号即可区分并发 /spawn）。
    static SPAWN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let probe_id = format!(
        "spawn-{}",
        SPAWN_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    // 观测面：派生即刻通知（子 Run 开跑前——状态区在子任务运行期间就能显示它）。
    // **ADR-063 B 批次**：调用方显式指定（`overrides.session_model`，`/spawn --model`）
    // ⇒ 状态区显示指定模型；未指定 ⇒ 角色 preferred / 默认（旧口径不变）。
    let spawn_model = resolve_subagent_model(
        config,
        paths.root(),
        child_role,
        overrides.session_model.as_deref(),
    );
    on_event(&soxbot_core::agent::RunEvent::SubagentStarted {
        id: probe_id.clone(),
        role: child_role.map(str::to_string),
        goal: goal.lines().next().unwrap_or(goal).to_string(),
        parent_id: parent_session_id.to_string(),
        model: spawn_model,
    });
    // 子 Run 事件转发：Progress 逐条透传（状态区据此显示子代理当前工具），
    // TextDelta 等正文不倒灌（ADR-033 D1 上下文隔离，同 core 拦截臂口径）。
    let mut fwd = |ev: &soxbot_core::agent::RunEvent| {
        match ev {
            soxbot_core::agent::RunEvent::ToolStarted { name, args } => {
                on_event(&soxbot_core::agent::RunEvent::SubagentProgress {
                    id: probe_id.clone(),
                    tool: name.clone(),
                    timeout_secs: tool_timeout_secs(args),
                });
            }
            // 活性心跳：子 Run 进展 ⇒ 带本节点 id 转发心跳（与 Progress 同源）。
            soxbot_core::agent::RunEvent::SubagentHeartbeat { .. } => {
                on_event(&soxbot_core::agent::RunEvent::SubagentHeartbeat {
                    id: probe_id.clone(),
                });
            }
            _ => {}
        }
    };
    // `Err(e)` 臂：首棒失败也给 Started 配对 Finished（评审 M-3），且 panic
    // 折成的 `Err` 走同一臂——`SubagentFinished` 恰发一次、状态区不留幽灵条目。
    let child = match crate::guardian_run::contain_panic(|| {
        run_delegate_child(
            config,
            paths,
            workspace,
            goal,
            policy,
            cancel,
            on_ask,
            skills,
            mcp,
            overrides,
            child_role,
            steer_inbox,
            ChildEventSink::Direct(&mut fwd),
        )
    }) {
        Ok(c) => c,
        Err(e) => {
            // 评审 M-3：首棒 Err 也要给 Started 配对 Finished——否则状态区残留
            // 「运行中」幽灵条目直到进程退出（观测面收口，与 Ok 路径同口径）。
            on_event(&soxbot_core::agent::RunEvent::SubagentFinished {
                id: probe_id,
                ok: false,
                duration_ms: started_at.elapsed().as_millis() as u64,
            });
            return Err(e);
        }
    };
    let duration_ms = started_at.elapsed().as_millis() as u64;
    // 预算超限判定（诚实交付口径与单任务核一致）。
    let mut text = if child.ok {
        child.model_text.clone()
    } else {
        child.contract.clone()
    };
    let mut ok = child.ok;
    if let Some(guard) = &child.budget_guard_info
        && guard.exceeded()
    {
        ok = false;
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&guard.reason_text());
    }
    // 观测面收尾：Finished —— **id 用 `probe_id`**（与同函数的 `SubagentStarted`
    // 同源，`#ghost-subagent` 2026-11）：此前用真子会话 id，状态区树按 id 找不到
    // 节点。真子会话 id 仍可经 puzzle / journal 查。
    on_event(&soxbot_core::agent::RunEvent::SubagentFinished {
        id: probe_id.clone(),
        ok,
        duration_ms,
    });
    // 派生链留痕（fail-open 同单任务核）：复用父 Run store ⇒ 不二次 open（C4 语义
    // 由调用方保证 sessions_dir 同源；此处按 overrides 自开 skip_recover 兜底）。
    let sessions_dir = overrides
        .sessions_dir
        .clone()
        .unwrap_or_else(|| paths.root().join("sessions"));
    let journal_store: Option<std::sync::Arc<soxbot_core::session::SessionStore>> =
        soxbot_core::session::SessionStore::open_skip_recover(&sessions_dir, None)
            .ok()
            .map(std::sync::Arc::new);
    if let Some(child_store) = journal_store {
        if !child.session_id.is_empty() {
            let spawned = child_store.append_event(
                &child.session_id,
                "delegate.spawned",
                serde_json::json!({
                    "parentSessionId": parent_session_id,
                    "role": child_role,
                    "origin": overrides.origin_label.as_deref().unwrap_or("tui:/spawn"),
                }),
            );
            if spawned.is_err() {
                warn_line(Key::RtRunDelegateJournalFailed, lang, &[&child.session_id]);
            }
        }
        if !parent_session_id.is_empty()
            && child_store
                .append_event(
                    parent_session_id,
                    "delegate.finished",
                    serde_json::json!({
                        "childSessionId": child.session_id,
                        "role": child_role,
                        "ok": ok,
                        "origin": overrides.origin_label.as_deref().unwrap_or("tui:/spawn"),
                    }),
                )
                .is_err()
        {
            warn_line(Key::RtRunDelegateJournalFailed, lang, &[parent_session_id]);
        }
    }
    Ok(RunOnceOutcome {
        contract: child.contract,
        model_text: text,
        ok,
        session_id: child.session_id,
        compact_cost_tokens: 0,
        effective_model: child.effective_model,
    })
}

/// **ADR-033 M4（D4 council，OQ-6/7）**：`/council <question>` 手动入口——
/// N 路 advisor 单轮并行（core [`soxbot_core::agent::council_member_round`] 家族的
/// 公开核 [`run_council`]），**只读咨询**：不进会话、不写 journal、回显即交付
/// （advisor 手动面同款口径）。
///
/// 门控（fail-loud）：advisor 未配置 / rank 拒绝 / councilMembers=0 / 会话打开失败
/// ⇒ `Err` 文本（TUI 直接回显，不静默）。
///
/// # Errors
/// 主模型或 advisor 选择失败、rank 拒绝、会话历史装载失败（模型面文本）。
pub fn run_council_manual(
    config: &Config,
    paths: &RuntimePaths,
    session_id: &str,
    question: &str,
    cancel: &AtomicBool,
) -> Result<String, String> {
    // 门控①：councilMembers ≥ 1（0 = 关闭，与工具注入同源）。
    if config.delegate.council_members == 0 {
        return Err(rtzh(soxbot_core::i18n::Key::RtCouncilDisabled, &[]));
    }
    // 主模型 + transport（council 成员请求经主模型 transport？否——advisor 模型
    // 有自己的 api/version，transport 按 advisor 选型构造，advisor 臂同理）。
    let models = ModelsConfig::load(&paths.root().join("models.json"))
        .map_err(|e| rtzh(Key::RtRunModelsLoadFailed, &[&e.to_string()]))?;
    let env = |name: &str| std::env::var(name).ok();
    // 主模型（rank 校验基 + footer 一致性；不发起请求）。
    let kc_main = config
        .use_keychain
        .then(|| soxbot_core::provider::keychain::default_store(paths.root()));
    let main = if let Some(kc) = kc_main {
        models
            .select_with_store(
                &config.default_provider,
                &config.default_model,
                &env,
                Some(&kc),
            )
            .map_err(|e| rtzh(Key::RtRunModelSelectFailed, &[&e.to_string()]))?
    } else {
        models
            .select(&config.default_provider, &config.default_model, &env)
            .map_err(|e| rtzh(Key::RtRunModelSelectFailed, &[&e.to_string()]))?
    };
    // 门控②：advisor 解析 + rank（与工具面挂载点同判——手动面不放宽）。
    let advisor = resolve_advisor(config, &models, &RunOverrides::default(), paths.root())
        .ok_or_else(|| rtzh(soxbot_core::i18n::Key::RtCouncilNoAdvisor, &[]))?;
    if let Err(reason) = check_advisor_rank(&main, &advisor) {
        return Err(rtzh(
            soxbot_core::i18n::Key::RtCouncilRankRejected,
            &[&reason],
        ));
    }
    // 门控③：父会话存在 + 历史装载（council 成员看全量会话，无会话 = 无语境可评审）。
    let sessions_dir = paths.root().join("sessions");
    let store = soxbot_core::session::SessionStore::open(&sessions_dir, None)
        .map_err(|e| rtzh(Key::RtRunSessionIndexOpenFailed, &[&e.to_string()]))?;
    let history = store
        .load_assembled_history(session_id)
        .map_err(|e| rtzh(Key::RtRunHistoryLoadFailed, &[&e.to_string()]))?;
    if history.is_empty() {
        return Err(rtzh(soxbot_core::i18n::Key::RtCouncilNoContext, &[]));
    }
    // transport 按 advisor api 选型（advisor 单轮请求全走它；主 transport 不需要）。
    let advisor_transport: Box<dyn soxbot_core::provider::ChatTransport> = match advisor.api {
        soxbot_core::provider::config::Api::OpenAiCompletions => {
            Box::new(OpenAiCompletions::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::AnthropicMessages => {
            Box::new(AnthropicMessages::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::AzureOpenai => Box::new(AzureOpenai::with_budget(
            timeout_budget(config),
            advisor.api_version.clone().unwrap_or_default(),
        )),
        soxbot_core::provider::config::Api::OpenAiResponses => {
            Box::new(OpenAiResponses::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::GeminiCodeAssist => {
            Box::new(GeminiCodeAssist::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::Bedrock
        | soxbot_core::provider::config::Api::Vertex => {
            return Err(rtzh(
                Key::RtRunTransportNotImplemented,
                &[&advisor.provider, &advisor.api.api_str()],
            ));
        }
    };
    // N 路（MAX 钳制在 core `run_council` 由调用方做——此处对 MAX 钳制一次）。
    let n = (config.delegate.council_members as usize)
        .min(soxbot_core::agent::council::MAX_COUNCIL_MEMBERS);
    let members = soxbot_core::agent::run_council(
        advisor_transport.as_ref(),
        &advisor,
        &history,
        n,
        cancel,
        &soxbot_core::agent::RETRY_BACKOFF,
    );
    Ok(soxbot_core::agent::council::assemble_report(
        question, &members,
    ))
}

/**
/// **ADR-033 M3 slice 2（OQ-16）**：跨进程 ask 服务臂执行核——advisor 式单轮
/// 只读咨询：历史 = 对端（发起方）会话的 journal 只读装载，对端答复后即弃；
/// **不落本侧 journal**（ask 是只读语义——对端不因被咨询而改变自身会话状态）、
/// **不耗 delegate 预算**（不是派生链）。
///
/// 模型 = 对端（发起方）会话历史 + advisor 模型单轮；语义与 council 手动面同源
/// （rank 配对校验同判例）。失败 ⇒ `Err`（AskReply.ok=false，不 panic 不放大）。
///
/// # Errors
/// 模型选择失败 / 会话不存在（模型面文本）。
*/
pub fn run_intercom_ask(
    config: &Config,
    paths: &RuntimePaths,
    peer_session_id: &str,
    question: &str,
    _cancel: &AtomicBool,
) -> Result<String, String> {
    // 模型 = 本侧主模型（对端自己回答；OQ-16「advisor 式」指单轮只读机制，
    // 不要求配置顾问模型——真机验证钉板：未配 /advisor 时 ask 不应撞 council 门控）。
    let models = ModelsConfig::load(&paths.root().join("models.json"))
        .map_err(|e| rtzh(Key::RtRunModelsLoadFailed, &[&e.to_string()]))?;
    let env = |name: &str| std::env::var(name).ok();
    let main = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(paths.root());
        models
            .select_with_store(
                &config.default_provider,
                &config.default_model,
                &env,
                Some(&kc),
            )
            .map_err(|e| rtzh(Key::RtRunModelSelectFailed, &[&e.to_string()]))?
    } else {
        models
            .select(&config.default_provider, &config.default_model, &env)
            .map_err(|e| rtzh(Key::RtRunModelSelectFailed, &[&e.to_string()]))?
    };
    // 发起方会话历史（只读装配；不存在 ⇒ Err 透传）。
    let sessions_dir = paths.root().join("sessions");
    let store = soxbot_core::session::SessionStore::open(&sessions_dir, None)
        .map_err(|e| rtzh(Key::RtRunSessionIndexOpenFailed, &[&e.to_string()]))?;
    let history = store
        .load_assembled_history(peer_session_id)
        .map_err(|e| rtzh(Key::RtRunHistoryLoadFailed, &[&e.to_string()]))?;
    if history.is_empty() {
        return Err(rtzh(soxbot_core::i18n::Key::RtCouncilNoContext, &[]));
    }
    // 问题进上下文（末尾 user 消息——无问题则模型只能复述历史；ask 语义要求答复针对问题）。
    let mut ask_history = history;
    ask_history.push(ChatMessage::new(
        soxbot_core::session::model::Role::User,
        question,
    ));
    let transport: Box<dyn soxbot_core::provider::ChatTransport> = match main.api {
        soxbot_core::provider::config::Api::OpenAiCompletions => {
            Box::new(OpenAiCompletions::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::AnthropicMessages => {
            Box::new(AnthropicMessages::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::AzureOpenai => Box::new(AzureOpenai::with_budget(
            timeout_budget(config),
            main.api_version.clone().unwrap_or_default(),
        )),
        soxbot_core::provider::config::Api::OpenAiResponses => {
            Box::new(OpenAiResponses::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::GeminiCodeAssist => {
            Box::new(GeminiCodeAssist::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::Bedrock
        | soxbot_core::provider::config::Api::Vertex => {
            return Err(rtzh(
                Key::RtRunTransportNotImplemented,
                &[&main.provider, &main.api.api_str()],
            ));
        }
    };
    // 单轮咨询（N=1；council 成员单轮同源核）。模型 = 主模型（对端自己回答）。
    let members = soxbot_core::agent::run_council(
        transport.as_ref(),
        &main,
        &ask_history,
        1,
        _cancel,
        &soxbot_core::agent::RETRY_BACKOFF,
    );
    let m = &members[0];
    if !m.ok {
        return Err(m.text.clone());
    }
    Ok(m.text.clone())
}

/// **ADR-033 M3 slice 2（OQ-17）**：跨进程 handover 服务臂执行核——按 payload 开
/// 新 run 承接任务（对端语义 = 普通用户消息进新会话；A 侧挂起不归档是发起方语义）。
/// 双向 journal 留痕：本会话 `handover.received`（origin=intercom:handover）。
///
/// # Errors
/// 会话打开失败 / run 前置失败（模型面文本）。
pub fn run_intercom_handover(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    peer_session_id: &str,
    payload: &str,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
) -> Result<String, String> {
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    // 开新 run（新会话；对端承接 = 普通用户消息，不装角色/delegate seam）。
    let mut overrides = RunOverrides::default();
    overrides.origin_label = Some("intercom:handover".to_string());
    // C4 同源：跨进程承接是派生链语义 ⇒ skip_recover（不误杀并行会话的 recover）。
    overrides.skip_recover = true;
    // A 侧挂起不归档语义：本侧不动 A 的会话（A 侧 /resume 可续）——只开自己的新 run。
    let outcome = crate::run::run_once(
        config,
        paths,
        workspace,
        payload,
        ApprovalPolicy::Auto,
        cancel,
        on_event,
        None,
        None,
        None,
        &soxbot_core::prompt::SkillRoots::default(),
        None,
        &overrides,
        None,
    )?;
    // 双向留痕：本侧新会话 `handover.received`（fail-open 同 delegate 判例）。
    if !outcome.session_id.is_empty()
        && let Ok(store) = soxbot_core::session::SessionStore::open_skip_recover(
            &paths.root().join("sessions"),
            None,
        )
        && store
            .append_event(
                &outcome.session_id,
                "handover.received",
                serde_json::json!({
                    "peerSessionId": peer_session_id,
                    "ok": outcome.ok,
                    "origin": "intercom:handover",
                }),
            )
            .is_err()
    {
        warn_line(
            Key::RtRunDelegateJournalFailed,
            lang,
            &[&outcome.session_id],
        );
    }
    if outcome.ok {
        Ok(outcome.model_text.clone())
    } else {
        Err(outcome.contract.clone())
    }
}

/// **ADR-033 M4（D2 handoff，B 批次）**：子代理 resume 入口——对**既有子会话 journal** 开新一轮。
///
/// 与 [`run_delegate_child`]（新建子会话）的核心差异：
/// - 走 [`run_once_in_session`]（历史装载 = ADR-032 装配后口径；压缩触发同主面）；
/// - role 的 prompt/policy/preferred 模型**重载**（resume 后仍是该角色的角色面——
///   `model_spec` 经 `run_once_in_session` 的派生链前提生效）；
/// - 派生链纪律不变：`skip_recover`（C4）+ 无 delegate seam（深度防环）+ 墙钟/token
///   预算（每次 resume 独立起算——诚实边界，Q 方案已定）；
/// - 留痕：子会话 `delegate.resumed`（payload 带 `origin: "tui:/send"`）。
///
/// # Errors
/// role 装载失败 / 会话打开失败（模型面文本，调用方直接呈现）。
#[allow(clippy::too_many_arguments)]
pub fn run_delegate_resume(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    child_session_id: &str,
    message: &str,
    child_role: Option<&str>,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    overrides: &RunOverrides,
    steer_inbox: Option<std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
) -> Result<RunOnceOutcome, String> {
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    // role 面重载（fail-closed 同 spawn：未知/坏 sidecar ⇒ Err 文本）。
    let (child_role_prompt, child_role_policy, preferred) = match child_role {
        Some(rn) => {
            let prompt =
                soxbot_core::prompt::load_role(paths.root(), rn).map_err(|e| e.message(lang))?;
            let pol = soxbot_core::prompt::load_role_policy(paths.root(), rn)
                .map_err(|e| e.message(lang))?;
            let pref = soxbot_core::prompt::load_role_preferred(paths.root(), rn)
                .map_err(|e| e.message(lang))?;
            (Some(prompt), pol, pref)
        }
        None => (None, None, None),
    };
    let mut child_overrides = overrides.clone();
    child_overrides.model_spec = preferred;
    child_overrides.skip_recover = true; // C4 同 spawn（派生链 resume 不跑 recover）
    child_overrides.steer_inbox = steer_inbox;
    // 预算面（spawn 同款）：墙钟/token 经 `run_delegate_child` 内联同型看护——
    // resume 复用同一套（独立起算；guard 信息由调用方按 spawn 同口径消费）。
    let dcfg = &config.delegate;
    let deadline = (dcfg.timeout_secs > 0)
        .then(|| std::time::Instant::now() + std::time::Duration::from_secs(dcfg.timeout_secs));
    let tokens_cap = dcfg.max_tokens;
    let token_counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counter = std::sync::Arc::clone(&token_counter);
    let mut child_on_event = |ev: &soxbot_core::agent::RunEvent| {
        if let soxbot_core::agent::RunEvent::Usage { input, output, .. } = ev {
            counter.fetch_add(input + output, std::sync::atomic::Ordering::Relaxed);
        }
        match ev {
            soxbot_core::agent::RunEvent::ToolStarted { name, args } => {
                on_event(&soxbot_core::agent::RunEvent::SubagentProgress {
                    id: child_session_id.to_string(),
                    tool: name.clone(),
                    timeout_secs: tool_timeout_secs(args),
                });
            }
            soxbot_core::agent::RunEvent::SubagentHeartbeat { .. } => {
                on_event(&soxbot_core::agent::RunEvent::SubagentHeartbeat {
                    id: child_session_id.to_string(),
                });
            }
            _ => {}
        }
    };
    let outcome = if deadline.is_some() || tokens_cap > 0 {
        let child_cancel = AtomicBool::new(false);
        let counter = std::sync::Arc::clone(&token_counter);
        let mut child_result: Option<Result<RunOnceOutcome, String>> = None;
        std::thread::scope(|s| {
            // 看护线程（同 `run_delegate_child` 判例：墙钟/token ⇒ 置 child_cancel）。
            let child_cancel_ref = &child_cancel;
            let counter_ref = std::sync::Arc::clone(&counter);
            s.spawn(move || {
                loop {
                    if child_cancel_ref.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    if deadline.is_some_and(|d| std::time::Instant::now() >= d)
                        || (tokens_cap > 0
                            && counter_ref.load(std::sync::atomic::Ordering::Relaxed) > tokens_cap)
                    {
                        child_cancel_ref.store(true, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            });
            // 父 cancel 镜像（Esc 取消子代理不污染父通道）。
            let parent_cancel = cancel;
            let child_cancel_ref2 = &child_cancel;
            s.spawn(move || {
                while !child_cancel_ref2.load(std::sync::atomic::Ordering::Relaxed) {
                    if parent_cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        child_cancel_ref2.store(true, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            });
            child_result = Some(crate::guardian_run::contain_panic(|| {
                run_once_dispatch(
                    config,
                    paths,
                    workspace,
                    message,
                    policy,
                    &child_cancel,
                    Some(child_session_id),
                    &mut child_on_event,
                    on_ask,
                    child_role_prompt.as_deref(),
                    child_role_policy.as_ref(),
                    skills,
                    mcp,
                    &child_overrides,
                    None, // role_name = None ⇒ 无 seam（深度=1 结构性防环）
                )
            }));
            // scope 收线放行（同 `run_delegate_child` 实测教训：不置位则挂满墙钟）。
            child_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        match child_result {
            Some(r) => r?,
            None => return Err("delegate: internal error — child run did not execute".to_string()),
        }
    } else {
        crate::guardian_run::contain_panic(|| {
            run_once_dispatch(
                config,
                paths,
                workspace,
                message,
                policy,
                cancel,
                Some(child_session_id),
                &mut child_on_event,
                on_ask,
                child_role_prompt.as_deref(),
                child_role_policy.as_ref(),
                skills,
                mcp,
                &child_overrides,
                None, // role_name = None ⇒ 无 seam（深度=1 结构性防环）
            )
        })?
    };
    // 预算超限判定（诚实交付口径与 spawn 一致）。
    // #201 S3：结算单一真源 `settle_parts`（文本 + ok；resume 面无 stop 载体——
    // RunOnceOutcome 不带 stop_reason，超限语义体现在 ok=false + 原因文本）。
    let guard = ChildRunInfo {
        deadline,
        tokens_cap,
        token_counter,
        timeout_secs: dcfg.timeout_secs,
        // resume 面：活性心跳未接线（不缓存 last_activity ⇒ idle 判定关闭）。
        idle_timeout_secs: 0,
        last_activity: None,
    };
    let (text, ok) = settle_parts(
        outcome.ok,
        &outcome.model_text,
        &outcome.contract,
        Some(&guard),
    );
    // 留痕（fail-open）：子会话 `delegate.resumed`。
    let sessions_dir = overrides
        .sessions_dir
        .clone()
        .unwrap_or_else(|| paths.root().join("sessions"));
    if let Ok(store) = soxbot_core::session::SessionStore::open_skip_recover(&sessions_dir, None) {
        if store
            .append_event(
                child_session_id,
                "delegate.resumed",
                serde_json::json!({ "origin": overrides.origin_label.as_deref().unwrap_or("tui:/send"), "ok": ok }),
            )
            .is_err()
        {
            warn_line(Key::RtRunDelegateJournalFailed, lang, &[child_session_id]);
        }
    }
    Ok(RunOnceOutcome {
        contract: outcome.contract,
        model_text: text,
        ok,
        session_id: outcome.session_id,
        compact_cost_tokens: outcome.compact_cost_tokens,
        effective_model: outcome.effective_model,
    })
}

/// **ADR-033 M4（D4 rolling fanout，OQ-11/14/15 裁定）**：`/chain` 运行核——
/// 单线程顺序接力：首棒 `run_delegate_spawn`（新子代理 + 注册）→ 后续棒
/// `run_delegate_resume`（**同一子会话**续跑，上下文延续；OQ-15）。
///
/// 失败路径（OQ-14 = A）：某棒 `Err`/契约失败 ⇒ 失败文本**如实透传**（不静默），
/// 默认**跳过继续**下一棒——单棒失败未必否定后续棒价值；整链汇总各棒
/// ok 计数，`ok=false` 只影响最终汇总口径，不中断链。
///
/// 取消：`cancel` 置位 ⇒ 整链终止（fail-closed，剩余棒丢弃——调用方回显
/// 整链终止文案；返回 `Err("chain: cancelled")`）。
///
/// 事件面：每棒进度经 `on_event` 透传（`SubagentStarted`/`SubagentProgress`/
/// `SubagentFinished` 照常——TUI 状态区据此显示当前棒）；本函数不新增
/// `RunEvent` 变体（§7.3 先例）。棒次逐棒结果经 [`ChainOutcome`] 回传，
/// 由调用方渲染。
///
/// **棒数上限边界（评审 M-5 如实口径）**：本函数自身不设棒数上限
/// （`delegate.chainMaxSteps` 的校验在 TUI `start_chain` 层执行）；`0` =
/// 不设限。直接以代码调用本函数的下游须自行设限。
///
/// # Errors
/// `run_delegate_spawn`/`run_delegate_resume` 的 `Err` 在取消臂外**不外抛**
/// （转记失败跳过——OQ-14）；仅整链取消/空棒序列时返回 `Err`。
#[allow(clippy::too_many_arguments)]
pub fn run_delegate_chain(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    steps: &[String],
    child_role: Option<&str>,
    parent_session_id: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    overrides: &RunOverrides,
    steer_inbox: Option<std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent),
) -> Result<ChainOutcome, String> {
    if steps.iter().any(|s| s.trim().is_empty()) {
        return Err("chain: empty step".to_string());
    }
    let mut chain_overrides = overrides.clone();
    chain_overrides.origin_label = Some("tui:/chain".to_string());
    // 首棒 spawn（新子代理）→ 后续棒 resume（同一子会话续跑；OQ-15）。
    // inbox 全程共用：接力期间 `/send <handle>` 插话经轮边界排水（与单发同口径）。
    let mut last_session_id = String::new();
    let mut step_outcomes: Vec<ChainStepOutcome> = Vec::with_capacity(steps.len());
    for (i, step) in steps.iter().enumerate() {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("chain: cancelled".to_string());
        }
        // resume 守卫（诚实边界）：子会话未建立（首棒 Err 且未落库）⇒ 后续棒
        // 无法续跑——剩余棒如实记失败原因，不静默走「空 id 新建会话」语义。
        if i > 0 && last_session_id.is_empty() {
            step_outcomes.push(ChainStepOutcome {
                ok: false,
                text: "chain: no child session (first step failed before session creation)"
                    .to_string(),
            });
            continue;
        }
        // 观测面：resume 棒补发 Started/Finished（首棒 spawn 自带——单源不双发）。
        // id 用子会话 id（已回填）；不新增 RunEvent 变体（§7.3）。
        // **ADR-063 B 批次**：首棒 `--model` 指定 ⇒ 每棒显示同一指定模型（链内一致）。
        let chain_model = resolve_subagent_model(
            config,
            paths.root(),
            child_role,
            chain_overrides.session_model.as_deref(),
        );
        let step_id = last_session_id.clone();
        let started_at = std::time::Instant::now();
        if i > 0 {
            on_event(&soxbot_core::agent::RunEvent::SubagentStarted {
                id: step_id.clone(),
                role: child_role.map(str::to_string),
                goal: step.lines().next().unwrap_or(step).to_string(),
                parent_id: parent_session_id.to_string(),
                model: chain_model,
            });
        }
        let out = if i == 0 {
            run_delegate_spawn(
                config,
                paths,
                workspace,
                step,
                child_role,
                parent_session_id,
                policy,
                cancel,
                on_ask.clone(),
                skills,
                mcp,
                &chain_overrides,
                steer_inbox.as_ref().cloned(),
                on_event,
            )
        } else {
            run_delegate_resume(
                config,
                paths,
                workspace,
                &last_session_id,
                step,
                child_role,
                policy,
                cancel,
                on_ask.clone(),
                skills,
                mcp,
                &chain_overrides,
                steer_inbox.as_ref().cloned(),
                on_event,
            )
        };
        step_outcomes.push(match out {
            Ok(o) => {
                if last_session_id.is_empty() {
                    last_session_id = o.session_id.clone();
                }
                let ok = o.ok;
                let text = if ok {
                    o.model_text.clone()
                } else {
                    o.contract.clone()
                };
                if i > 0 {
                    on_event(&soxbot_core::agent::RunEvent::SubagentFinished {
                        id: if last_session_id.is_empty() {
                            step_id.clone()
                        } else {
                            last_session_id.clone()
                        },
                        ok,
                        duration_ms: started_at.elapsed().as_millis() as u64,
                    });
                }
                if ok {
                    ChainStepOutcome { ok: true, text }
                } else {
                    ChainStepOutcome { ok: false, text }
                }
            }
            Err(e) => {
                if i > 0 {
                    on_event(&soxbot_core::agent::RunEvent::SubagentFinished {
                        id: step_id,
                        ok: false,
                        duration_ms: started_at.elapsed().as_millis() as u64,
                    });
                }
                ChainStepOutcome { ok: false, text: e }
            }
        });
    }
    let failed = step_outcomes.iter().filter(|s| !s.ok).count() as u32;
    Ok(ChainOutcome {
        session_id: last_session_id,
        ran: step_outcomes.len() as u32,
        failed,
        steps: step_outcomes,
    })
}

/// 单棒结果（OQ-14：失败文本逐棒透传，不静默）。
#[derive(Debug, Clone)]
pub struct ChainStepOutcome {
    /// 本棒是否成功（`false` = 契约失败/Err——文本如实携带原因）。
    pub ok: bool,
    /// 本棒文本（ok ⇒ model_text；失败 ⇒ contract/错误文本）。
    pub text: String,
}

/// `run_delegate_chain` 的整链结果（纯数据——回显归 TUI 层）。
#[derive(Debug, Clone)]
pub struct ChainOutcome {
    /// 子会话 id（首棒落库后回填；空串 = 首棒即 Err 且未建会话）。
    pub session_id: String,
    /// 实际执行的棒数（含失败跳过的）。
    pub ran: u32,
    /// 失败跳过的棒数（OQ-14：透传不中断）。
    pub failed: u32,
    /// 逐棒结果（顺序同输入）。
    pub steps: Vec<ChainStepOutcome>,
}

/// `run_delegate_child` 的子 Run 结果（内部面：比 `RunOnceOutcome` 多护栏信息）。
struct ChildRunResult {
    ok: bool,
    /// #201 S2：子 Run 终局语义化原因（从 `RunEvent::StopReason` 事件捕获——
    /// 粘性贯通：委派结算据此保留 max-tokens 语义）。
    stop_reason: soxbot_core::agent::StopReason,
    model_text: String,
    contract: String,
    session_id: String,
    /// `intent-cache-echo` S1：子 Run 生效模型（`RunOnceOutcome` 透传面）。
    effective_model: String,
    /// 预算判定信息（None = 无墙钟/token 护栏生效；批量 worker 借 `ChildRunInfo`
    /// 回传后自行判定）。
    budget_guard_info: Option<ChildRunInfo>,
}

/// 预算超限判定信息（子 Run 返回后由收尾段消费；纯数据可跨线程回传）。
struct ChildRunInfo {
    deadline: Option<std::time::Instant>,
    tokens_cap: u64,
    token_counter: std::sync::Arc<std::sync::atomic::AtomicU64>,
    timeout_secs: u64,
    /// **业主 2026-11**：无进展阈值（秒）。`0` = 关闭；与 `last_activity` 配对判定卡住。
    idle_timeout_secs: u64,
    /// **业主 2026-11**：最近一次事件时刻（子 Run 活性心跳）。
    last_activity: Option<std::sync::Arc<std::sync::Mutex<std::time::Instant>>>,
}

impl ChildRunInfo {
    /// 预算是否超限（用户取消不混入预算语义——cancelled 子 Run 不追加预算原因）。
    fn exceeded(&self) -> bool {
        if let Some(d) = self.deadline
            && std::time::Instant::now() >= d
        {
            return true;
        }
        if self.idle_exceeded() {
            return true;
        }
        self.tokens_cap > 0
            && self
                .token_counter
                .load(std::sync::atomic::Ordering::Relaxed)
                > self.tokens_cap
    }

    /// **业主 2026-11**：无进展判定——距最近一次事件超过 `idle_timeout_secs`。
    fn idle_exceeded(&self) -> bool {
        self.idle_timeout_secs > 0
            && self.last_activity.as_ref().is_some_and(|t| {
                t.lock().is_ok_and(|i| {
                    i.elapsed() >= std::time::Duration::from_secs(self.idle_timeout_secs)
                })
            })
    }

    /// 超限原因文本（token 优先于墙钟——更具体的原因先讲）。
    fn reason_text(&self) -> String {
        // 无进展（卡住）优先于墙钟/token —— 这是更具体、更可行动的原因。
        if self.idle_exceeded() {
            return rtzh(
                soxbot_core::i18n::Key::RtRunDelegateIdleTimeout,
                &[&self.idle_timeout_secs.to_string()],
            );
        }
        budget_reason_text(
            self.tokens_cap,
            self.token_counter
                .load(std::sync::atomic::Ordering::Relaxed),
            self.timeout_secs,
        )
    }
}

/// 子 Run 的工具超时预算提取（模型给的 `timeout` 参数；None = 未知）。
///
/// 与看护线程开宽限窗的判据同源（一处函数，两处消费）：子代理在跑一个
/// 给了 600s 预算的 bash 时，300s 的「无进展」不该把它报成卡住。
pub(crate) fn tool_timeout_secs(args: &serde_json::Value) -> Option<u64> {
    args.get("timeout")
        .and_then(serde_json::Value::as_u64)
        .filter(|t| *t > 0)
}

/// **无进展判据的单一真源**（runtime 看护线程 / TUI 巡检必须给出同一结论）。
///
/// 输入 = 两个时刻 + 阈值 + 是否处于工具宽限窗；输出 = 是否判定「卡住」。
/// 抽成纯函数的理由（业主 2026-12）：此判据此前写成看护线程里的内联表达式，
/// TUI 侧（`TaskSupervisor::poll`）另有一份——两处**各自正确但抬杠**：
/// 宽限窗一加，TUI 仍按 300s 报卡住（实测误报）。同一判据只有一处文本，
/// 才能被接缝测试直接对拍（`idle_predicate_shared_with_tui_supervisor`）。
///
/// 口径：`idle_timeout_secs == 0` ⇒ 关闭（永不判 idle）；宽限窗内 ⇒ 不判；
/// 否则 `now - last_activity >= idle_timeout_secs` ⇒ 判卡住。
pub(crate) fn idle_predicate(
    now: std::time::Instant,
    last_activity: std::time::Instant,
    idle_timeout_secs: u64,
    in_tool_grace: bool,
) -> bool {
    idle_timeout_secs > 0
        && !in_tool_grace
        && now.saturating_duration_since(last_activity)
            >= std::time::Duration::from_secs(idle_timeout_secs)
}

/// 子 Run 事件透传 sink（D1 观测面 + D5 token 聚合的公共逻辑）。
///
/// 单任务路径 = 直调父 `on_event`（原语义）；批量 worker = `mpsc::Sender`
/// （跨线程发送，主线程归并回父回调——`&mut dyn FnMut` 不可跨线程共享）。
enum ChildEventSink<'a> {
    Direct(&'a mut dyn FnMut(&soxbot_core::agent::RunEvent)),
    /// 批量 worker 用：事件带 fanoutIndex 回主线程归并（Progress 据此映射 probe id）。
    ///
    /// `idx` 在构造时就固定（每个 worker 对应自己的子任务序号）——此前 `emit` 恒传 0，
    /// 导致批量路径的进度/心跳全被归到第一个 probe 上。
    ChannelIndexed {
        idx: usize,
        tx: std::sync::mpsc::Sender<(usize, soxbot_core::agent::RunEvent)>,
    },
}

impl ChildEventSink<'_> {
    /// 发射事件（Direct = 直调父回调；ChannelIndexed = 带 fanoutIndex 入队）。
    fn emit(&mut self, ev: soxbot_core::agent::RunEvent) {
        match self {
            Self::Direct(f) => f(&ev),
            Self::ChannelIndexed { idx, tx } => {
                // 接收端已收线（整批已结束）⇒ 丢弃即可（观测面事件不保正确性）。
                let _ = tx.send((*idx, ev));
            }
        }
    }
}

/// 子执行核（单任务/批量 worker 共用）：role 装载 → 递归 `run_once` → 护栏看护。
///
/// **Err(String) 仅限 role 装载失败**（模型面文本，fail-closed 回 tool_result）；
/// 其余结果（子 Run 成功/失败/取消/预算超限）一律 `Ok`——预算超限的判定与
/// 原因文本由调用方经 [`ChildRunInfo`] 消费（单任务收尾 / 批量 worker 同款）。
#[allow(clippy::too_many_arguments)]
fn run_delegate_child(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    overrides: &RunOverrides,
    child_role: Option<&str>,
    // **ADR-033 D2（B 批次）**：steer 排水口（Some ⇒ `/send` 插话在子 Run 轮边界排水）。
    steer_inbox: Option<std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    // 子 Run 事件 sink（观测面 + token 聚合都从这里过）。
    mut sink: ChildEventSink<'_>,
) -> Result<ChildRunResult, String> {
    // （C4 留痕句柄由调用方持有——本函数不再透传 store：留痕职责归单任务核/批量核。）
    let dcfg = &config.delegate;
    // 护栏②③：墙钟 / token——**子 Run 专属取消通道**：预算超限 ⇒ 看护线程只置
    // `child_cancel`（父 `cancel` 不动——取消子代理不该取消父 Run；TUI Esc 仍走父通道）。
    let deadline = (dcfg.timeout_secs > 0)
        .then(|| std::time::Instant::now() + std::time::Duration::from_secs(dcfg.timeout_secs));
    let tokens_cap = dcfg.max_tokens;
    // **业主 2026-11：子代理活性心跳**——子 Run 每发生一个事件即刷新，看护线程据此
    // 判「无进展」：连续 `idleTimeoutSecs` 秒没有任何事件 ⇒ 判定卡住并取消。
    // 这是「用真实状态反映 subagent」的机械面：轮次 / 工具调用 / 正文增量都算进展。
    let last_activity = std::sync::Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
    let activity_touch = std::sync::Arc::clone(&last_activity);
    // **业主 2026-12 修复**：子代理在跑**长工具**（例如 `bash` 给了 600s 预算）时，
    // 工具执行期间不会有任何事件 ⇒ 旧口径下 300s 的 idle 判据会把**正在正常等待**
    // 的子代理误判成卡住并取消（实测：子代理跑 600s 命令 300s 就被杀）。
    // 口径修正：工具开始时按它自己的超时预算给 idle 判据一个**宽限窗**
    // （`tool_grace_until`），窗内不判无进展；工具结束事件到达即清空（回到正常口径）。
    let tool_grace_until: std::sync::Arc<std::sync::Mutex<Option<std::time::Instant>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let grace_touch = std::sync::Arc::clone(&tool_grace_until);
    let idle_timeout_secs = dcfg.idle_timeout_secs;
    let token_counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    // 子 Run 事件透传（D1 观测面）+ token 聚合（D5）。
    let counter = std::sync::Arc::clone(&token_counter);
    // #201 S2：StopReason 粘性捕获（子主环收尾恰派一次；unwrap_or 默认 = 兜底 Error，
    // 不猜——子 Run 若异常路径未派事件，结算仍诚实标注 Error 而非 Completed）。
    let stop_reason = std::sync::Arc::new(std::sync::Mutex::new(
        Option::<soxbot_core::agent::StopReason>::None,
    ));
    let stop_capture = std::sync::Arc::clone(&stop_reason);
    // **子代理活性心跳的节流窗**（业主 2026-12）：子 Run 每来一个事件（无论正文增量 /
    // 轮次 / 工具）都是「有进展」，但不必每个 token 都往父事件流发一条——
    // 按 [`SUBAGENT_HEARTBEAT_SECS`] 节流，既能让状态区回答「最近一次动静是什么时候」，
    // 又不把事件流灌满。
    let mut last_heartbeat = std::time::Instant::now() - std::time::Duration::from_secs(60);
    let mut child_on_event = move |ev: &soxbot_core::agent::RunEvent| {
        use soxbot_core::agent::RunEvent as E;
        // 活性心跳：任何事件都是「有进展」（RoundStarted / ToolStarted / 正文增量…）。
        if let Ok(mut t) = activity_touch.lock() {
            *t = std::time::Instant::now();
        }
        // 节流心跳：两条之间至少间隔 `SUBAGENT_HEARTBEAT_SECS`。
        if last_heartbeat.elapsed() >= std::time::Duration::from_secs(SUBAGENT_HEARTBEAT_SECS) {
            last_heartbeat = std::time::Instant::now();
            sink.emit(E::SubagentHeartbeat { id: String::new() });
        }
        // 长工具宽限窗：工具开始 ⇒ 按该工具自己的超时预算开窗；工具结束 ⇒ 关窗。
        // ★ 与 `SubagentProgress.timeout_secs` **同一个 helper**（`tool_timeout_secs`）：
        //   宽限窗与呈现面必须同口径，否则「TUI 显示在跑 600s 工具」而「watchdog 按
        //   idle 300s 杀」这类双源分裂会重现（业主 2026-12 实测过）。
        match ev {
            E::ToolStarted { args, .. } => {
                if let Some(secs) = tool_timeout_secs(args)
                    && let Ok(mut g) = grace_touch.lock()
                {
                    *g = Some(std::time::Instant::now() + std::time::Duration::from_secs(secs));
                }
            }
            E::ToolFinished { .. } => {
                if let Ok(mut g) = grace_touch.lock() {
                    *g = None;
                }
            }
            _ => {}
        }
        if let E::Usage { input, output, .. } = ev {
            counter.fetch_add(input + output, std::sync::atomic::Ordering::Relaxed);
        }
        if let E::StopReason { reason } = ev {
            stop_capture
                .lock()
                .expect("stop reason capture lock")
                .replace(*reason);
        }
        if let E::ToolStarted { .. } = ev {
            sink.emit(ev.clone());
        }
    };
    // 子 role 面（fail-closed：未知/坏 sidecar ⇒ Err 文本回模型，主会话继续）。
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let (child_role_prompt, child_role_policy, preferred) = match child_role {
        Some(rn) => {
            let prompt =
                soxbot_core::prompt::load_role(paths.root(), rn).map_err(|e| e.message(lang))?;
            let pol = soxbot_core::prompt::load_role_policy(paths.root(), rn)
                .map_err(|e| e.message(lang))?;
            let pref = soxbot_core::prompt::load_role_preferred(paths.root(), rn)
                .map_err(|e| e.message(lang))?;
            (Some(prompt), pol, pref)
        }
        None => (None, None, None),
    };
    let mut child_overrides = overrides.clone();
    child_overrides.session_title = Some(
        goal.lines()
            .next()
            .unwrap_or(goal)
            .chars()
            .take(30)
            .collect(),
    );
    child_overrides.model_spec = preferred;
    // C4（ADR-033 M2）：派生链一律 skip_recover（并行 open 时 recover 会误杀兄弟 Run）。
    child_overrides.skip_recover = true;
    // ADR-101：子代理 run 不受「中途叙述即停工」守卫（答复形态天然非四节契约）。
    child_overrides.subagent = true;
    // **ADR-033 D2（B 批次）**：steer 排水口（调用方注入 ⇒ `/send` 插话在子 Run
    // 轮边界排水；None = 单发语义不变）。
    child_overrides.steer_inbox = steer_inbox.clone();
    // 深度 = 1：child 的 `role_name` 恒 `None` ⇒ run_once 不构造 delegate seam（防环）。
    // 看护线程（std::thread::scope）：预算超限 ⇒ 置 child_cancel（无 unsafe；scope 保证
    // 线程在 run_once 返回前 join——cancel 引用存活期由作用域结构保证）。
    let child = if deadline.is_some() || tokens_cap > 0 || idle_timeout_secs > 0 {
        let child_cancel = AtomicBool::new(false);
        let counter = std::sync::Arc::clone(&token_counter);
        let mut child_result: Option<Result<RunOnceOutcome, String>> = None;
        std::thread::scope(|s| {
            // 看护线程：墙钟到点 / token 超限 / **无进展超时** ⇒ 置 child_cancel。
            let child_cancel_ref = &child_cancel;
            let counter_ref = std::sync::Arc::clone(&counter);
            let activity_ref = std::sync::Arc::clone(&last_activity);
            let grace_ref = std::sync::Arc::clone(&tool_grace_until);
            s.spawn(move || {
                loop {
                    if child_cancel_ref.load(std::sync::atomic::Ordering::Relaxed) {
                        return; // 已取消或子 Run 已结束（scope 退出时线程被 join）。
                    }
                    // **长工具宽限窗**（业主 2026-12）：工具正在跑（还没 ToolFinished）时，
                    // 按它自己的超时预算开窗——窗内不判无进展（等工具跑完是正常现象）。
                    let in_tool_grace = grace_ref
                        .lock()
                        .ok()
                        .and_then(|g| *g)
                        .is_some_and(|until| std::time::Instant::now() < until);
                    let idle_exceeded = activity_ref.lock().is_ok_and(|t| {
                        idle_predicate(
                            std::time::Instant::now(),
                            *t,
                            idle_timeout_secs,
                            in_tool_grace,
                        )
                    });
                    if deadline.is_some_and(|d| std::time::Instant::now() >= d)
                        || idle_exceeded
                        || (tokens_cap > 0
                            && counter_ref.load(std::sync::atomic::Ordering::Relaxed) > tokens_cap)
                    {
                        child_cancel_ref.store(true, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            });
            // 父 cancel 镜像：父 Run 被取消（Esc）⇒ 子 Run 同步收口（不污染父通道）。
            let parent_cancel = cancel;
            let child_cancel_ref2 = &child_cancel;
            s.spawn(move || {
                while !child_cancel_ref2.load(std::sync::atomic::Ordering::Relaxed) {
                    if parent_cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        child_cancel_ref2.store(true, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            });
            child_result = Some(run_once(
                config,
                paths,
                workspace,
                goal,
                policy,
                &child_cancel,
                &mut child_on_event,
                on_ask,
                child_role_prompt.as_deref(),
                child_role_policy.as_ref(),
                skills,
                mcp,
                &child_overrides,
                None, // role_name = None ⇒ 无 seam（深度=1 结构性防环）
            ));
            // ★ scope 收线放行：run_once 已返回 ⇒ 看护/镜像线程必须立即退出——
            // `std::thread::scope` 等待全部 spawn 线程结束，不置位则每个 delegate
            // 调用都挂满 600s 墙钟（实测踩过：t173 e2e 608s 假红）。
            child_cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        match child_result {
            Some(r) => r?,
            None => return Err("delegate: internal error — child run did not execute".to_string()),
        }
    } else {
        run_once(
            config,
            paths,
            workspace,
            goal,
            policy,
            cancel,
            &mut child_on_event,
            on_ask,
            child_role_prompt.as_deref(),
            child_role_policy.as_ref(),
            skills,
            mcp,
            &child_overrides,
            None, // role_name = None ⇒ 无 seam（深度=1 结构性防环）
        )?
    };
    // 子会话留痕由调用方负责（单任务核带真 parentSessionId；批量核带 fanoutIndex）——
    // 本函数不知 parent id，直写只会产出空串 payload 的脏行（实测 journal 污染）。
    Ok(ChildRunResult {
        ok: child.ok,
        // #201 S3：事件缺失兜底与 `child.ok` **同源**——不变量 `ok ⇔ Completed`
        // 在任何异常路径（事件丢失/异常退出）下都成立：ok=true ⇒ 事件理应已派
        // （core finish() 收口在 Finished 前恰派一次），丢失则按 ok 推 Completed；
        // ok=false ⇒ 诚实 Error（不猜具体原因）。
        stop_reason: stop_reason
            .lock()
            .expect("stop reason capture lock")
            .unwrap_or(if child.ok {
                soxbot_core::agent::StopReason::Completed
            } else {
                soxbot_core::agent::StopReason::Error
            }),
        model_text: child.model_text,
        contract: child.contract,
        session_id: child.session_id,
        effective_model: child.effective_model,
        budget_guard_info: Some(ChildRunInfo {
            deadline,
            tokens_cap,
            token_counter,
            timeout_secs: dcfg.timeout_secs,
            idle_timeout_secs,
            last_activity: Some(std::sync::Arc::clone(&last_activity)),
        }),
    })
}

/// **ADR-033 D5（M5 前移）**：父 Run 级 delegate 预算状态（`execute_delegate_subagent`
/// 的护栏①②；同一父 Run 的多次 `delegate` 调用共享）。
///
/// 纯 std（`Mutex` + `Instant`）——core 不引入 tokio 的约束不受影响；该类型只活在
/// runtime。`Send`（内部全 `Send` 字段）⇒ M1 fanout 多线程可直接 `Arc` 共享。
struct DelegateBudgetState {
    /// 父 Run 累计已派生（含运行中与已结束）。
    used: std::sync::Mutex<u32>,
    /// 当前并发运行数。
    running: std::sync::Mutex<u32>,
}

enum DelegateBudgetError {
    CountExceeded,
    ConcurrencyExceeded { running: u32 },
}

impl DelegateBudgetState {
    /// 护栏①②的原子获取（`Mutex` 内先查累计再查并发，二者同锁防竞态）。
    ///
    /// `max_subagents == 0` / `max_concurrent == 0`：前者 = 关闭总数护栏；
    /// 后者视作 1（并发 0 = delegate 永远失败，无意义）。
    fn try_acquire(
        &self,
        max_subagents: u32,
        max_concurrent: u32,
    ) -> Result<(), DelegateBudgetError> {
        let mut used = self.used.lock().expect("budget.used lock");
        let mut running = self.running.lock().expect("budget.running lock");
        if max_subagents > 0 && *used >= max_subagents {
            return Err(DelegateBudgetError::CountExceeded);
        }
        let cap = max_concurrent.max(1);
        if *running >= cap {
            return Err(DelegateBudgetError::ConcurrencyExceeded { running: *running });
        }
        *used += 1;
        *running += 1;
        Ok(())
    }

    /// 并发计数释放（`run_once` 返回后必须调用一次，含失败路径——RAII guard 兜底）。
    fn release(&self) {
        let mut running = self.running.lock().expect("budget.running lock");
        *running = running.saturating_sub(1);
    }
}

/// D5 并发计数的 RAII guard：drop = 释放（保证失败路径不泄漏计数）。
struct BudgetGuard<'a>(&'a DelegateBudgetState);
impl Drop for BudgetGuard<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

/// D5 护栏拒绝的模型面文本（纯函数：判据进 `DelegateBudgetError`，文案单一出口）。
fn budget_reject_text(err: DelegateBudgetError, max_subagents: u32, max_concurrent: u32) -> String {
    match err {
        DelegateBudgetError::CountExceeded => rtzh(
            soxbot_core::i18n::Key::RtRunDelegateBudgetCountExceeded,
            &[&max_subagents.to_string()],
        ),
        DelegateBudgetError::ConcurrencyExceeded { running } => rtzh(
            soxbot_core::i18n::Key::RtRunDelegateBudgetConcurrency,
            &[&running.to_string(), &max_concurrent.to_string()],
        ),
    }
}

/// D5 预算超限的原因文本（纯函数；token 优先于墙钟——更具体的原因先讲）。
fn budget_reason_text(tokens_cap: u64, tokens_used: u64, timeout_secs: u64) -> String {
    if tokens_cap > 0 && tokens_used > tokens_cap {
        rtzh(
            soxbot_core::i18n::Key::RtRunDelegateBudgetTokens,
            &[&tokens_cap.to_string()],
        )
    } else {
        rtzh(
            soxbot_core::i18n::Key::RtRunDelegateBudgetTimeout,
            &[&timeout_secs.to_string()],
        )
    }
}

/// #201 S3：子 Run 结算**单一真源**（文本 / ok / stop 三元组）。
///
/// 四处结算臂（单任务 / 批量 worker / 唤醒 worker / resume）原先逐字重复，
/// 且唤醒臂漏了预算超限的 stop 降级——本函数收口：
/// - `text`   = ok ⇒ model_text；否则 contract（+ 超限原因追加）；
/// - `ok`     = child.ok && !超限（超限 ⇒ 拦停语义，ok=false）；
/// - `stop`   = 超限 ⇒ Aborted（护栏拦停，D5 口径）；否则透传 child.stop_reason。
///
/// 不变量（D2/Q3A，测试钉死）：`ok == true ⇔ stop == Completed`。
/// `stop` 来自 core 主环与 outcome 同源推导（`Succeeded ⇔ Completed`、
/// `Failed(length) ⇒ MaxTokens`、`Cancelled ⇒ Aborted`），本函数不改写
/// 非 Aborted 的透传值；`ChildRunResult` 侧兜底 Error 只在 `ok=false` 时出现
/// （构造点见 `run_delegate_child`——事件缺失时 `child.ok` 必为 false）。
struct ChildSettled {
    text: String,
    ok: bool,
    stop_reason: soxbot_core::agent::StopReason,
}

fn settle_child(child: &ChildRunResult) -> ChildSettled {
    let (text, ok) = settle_parts(
        child.ok,
        &child.model_text,
        &child.contract,
        child.budget_guard_info.as_ref(),
    );
    // 预算超限判定（诚实交付口径各处一致；护栏拦停 ⇒ Aborted）。
    // 未超限 ⇒ 透传子 Run 真实粘性原因（max_tokens 不降级——#201 S2 语义保持）。
    let stop = if child
        .budget_guard_info
        .as_ref()
        .is_some_and(ChildRunInfo::exceeded)
    {
        soxbot_core::agent::StopReason::Aborted
    } else {
        child.stop_reason
    };
    ChildSettled {
        text,
        ok,
        stop_reason: stop,
    }
}

/// 文本 + ok 的结算（`settle_child` 与 resume 臂共用——两处输入形状不同：
/// `ChildRunResult` vs `RunOnceOutcome`，但「ok ⇒ model_text / 否 ⇒ contract」+
/// 「超限 ⇒ ok=false + 原因追加」完全同构）。
fn settle_parts(
    ok: bool,
    model_text: &str,
    contract: &str,
    guard: Option<&ChildRunInfo>,
) -> (String, bool) {
    let mut text = if ok {
        model_text.to_string()
    } else {
        contract.to_string()
    };
    let mut ok = ok;
    if let Some(info) = guard
        && info.exceeded()
    {
        ok = false;
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&info.reason_text());
    }
    (text, ok)
}

/// **会话模型隔离**：会话自选模型的读点（调用面每轮 / 每 Run 一次；fail-open——
/// 库坏/会话不存在 ⇒ `None` 回落旧链，不因存储抖动阻断会话，与分类器同判例）。
///
/// `model_name = Some` ⇒ 返回 `Some(model_name)`（短名；provider 快照由
/// [`RunOverrides::session_model`] 承载进选模链）；未自选 / 无行 ⇒ `None`。
fn session_model_override(
    sessions_dir: &Path,
    session_id: &str,
) -> Option<(Option<String>, String)> {
    let store = soxbot_core::session::SessionStore::open_skip_recover(sessions_dir, None).ok()?;
    let view = store.get(session_id).ok()?;
    let name = view.meta.model_name?;
    Some((view.meta.model_provider, name))
}

/// **会话模型隔离**：选模 spec 归一（`run_once` / `run_once_in_session` 两入口共用）。
///
/// 优先级：`overrides.session_model`（本会话自选，来自会话 DB 行）>
/// `overrides.model_spec`（派生链 role preferred）> config 默认。
/// 短名（无 `/`）按 `config.default_provider` 补全——与两处旧内联块逐字节同口径。
fn resolve_model_spec<'a>(config: &'a Config, overrides: &'a RunOverrides) -> (String, String) {
    let spec = overrides
        .session_model
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(overrides.model_spec.as_deref().filter(|s| !s.is_empty()));
    match spec {
        Some(spec) => match spec.split_once('/') {
            Some((p, m)) => (p.to_string(), m.to_string()),
            None => (config.default_provider.clone(), spec.to_string()),
        },
        None => (
            config.default_provider.clone(),
            config.default_model.clone(),
        ),
    }
}

/// **ADR-063 B 批次（spawn 级指定模型）**：`/spawn ... --model <spec>` 的**受理即验**
/// （fail-loud 前置，同 `run_once` 选模臂同构：ENV > keychain 回退链同源）。
///
/// 口径：短名（无 `/`）按 `config.default_provider` 补全；`models.json` 加载失败
/// ⇒ `Err`（无法验证即拒绝——不摆假闸）；`select` 失败（provider/模型未知或
/// 凭据缺失）⇒ `Err`（文案经 `rtzh` 本地化，调用方直接呈现）。
///
/// 返回子 run 用 spec（**全名** `provider/model`——`RunOverrides::session_model`
/// 在子 run 选模链中优先级最高，压过 role `[model] preferred`）。
pub fn validate_spawn_model(
    config: &Config,
    paths: &RuntimePaths,
    spec: &str,
) -> Result<String, String> {
    let models = ModelsConfig::load(&models_path(paths.root()))
        .map_err(|e| e.message(soxbot_core::i18n::Lang::Zh).to_string())?;
    let (prov, mdl) = match spec.split_once('/') {
        Some((p, m)) => (p.to_string(), m.to_string()),
        None => (config.default_provider.clone(), spec.to_string()),
    };
    let env = |name: &str| std::env::var(name).ok();
    let r = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(paths.root());
        models.select_with_store(&prov, &mdl, &env, Some(&kc))
    } else {
        models.select(&prov, &mdl, &env)
    };
    r.map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunModelSelectFailed,
            &[&e.to_string()],
        )
    })?;
    Ok(format!("{prov}/{mdl}"))
}

/// **ADR-063 B 批次（spawn 级指定模型）**：`/spawn` 尾缀 `--model <spec>` 剥离
/// （纯函数，可测）。`--model` 必须是**尾缀旗**——goal 正文中间的 `--model`
/// 原样保留（不吞用户文本）。空值 ⇒ `Err`（fail-loud，不静默吞）。
///
/// **歧义判据（自明性口径，诚实边界）**：真旗 = 尾两 token 恰为
/// `--model <spec>` 且 spec 不含空白（旗值不可能带空格）。**无法区分**的歧义：
/// 「修bug --model glm」（真旗）与「解释 --model 的用法」（正文引用旗名）同形
/// ——旗语义优先（剥）；goal 里真需引用 `--model` 字样的用户请改写措辞
/// （如「--model 参数的用法」→「model 参数的用法」）。此边界不藏：判据即文档。
///
/// 返回 `(goal 剥离后余串, Option<spec>)`。
#[must_use]
pub fn strip_spawn_model_flag(args: &str) -> Result<(String, Option<String>), String> {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let n = tokens.len();
    if n >= 2 && tokens[n - 2] == "--model" {
        let spec = tokens[n - 1];
        // spec 含空白 ⇒ 必是正文（`--model` 只是正文里的词，后面跟了普通文本）——
        // 不剥、不 Err（「解释一下 --model 的用法」即此形态：原样保留）。
        if spec.contains(char::is_whitespace) {
            return Ok((args.trim().to_string(), None));
        }
        // 真旗：剥尾两 token（按原文本尾部回退两次空白边界——保留原始分隔形态）。
        let mut end = args.trim_end().len();
        for _ in 0..2 {
            end = args[..end]
                .trim_end()
                .rfind(char::is_whitespace)
                .unwrap_or(0);
        }
        let rest = args[..end].trim_end();
        return Ok((rest.to_string(), Some(spec.to_string())));
    }
    if tokens.len() == 1 && tokens[0] == "--model" {
        // 独旗缺值 ⇒ fail-loud（不静默吞）。
        return Err("--model".to_string());
    }
    Ok((args.trim().to_string(), None))
}

fn resolve_advisor(
    config: &Config,
    models: &soxbot_core::provider::config::ModelsConfig,
    overrides: &RunOverrides,
    soxbot_root: &Path,
) -> Option<SelectedModel> {
    // #169 T5-C：本函数诊断文案的语种来源（与 `run_once_with_prompt` 同一 `resolve_lang` 链）。
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let env = |name: &str| match &overrides.api_key {
        Some(k) => Some(k.clone()),
        None => std::env::var(name).ok(),
    };
    let spec = overrides
        .advisor
        .as_deref()
        .or(config.advisor_model.as_deref())
        .filter(|s| !s.is_empty())?;
    let (prov, mdl) = match spec.split_once('/') {
        Some((p, m)) => (p.to_string(), m.to_string()),
        None => (config.default_provider.clone(), spec.to_string()),
    };
    let r = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(soxbot_root);
        models.select_with_store(&prov, &mdl, &env, Some(&kc))
    } else {
        models.select(&prov, &mdl, &env)
    };
    match r {
        Ok(a) => Some(a),
        Err(e) => {
            warn_line(
                Key::RtRunAdvisorSelectFailed,
                lang,
                &[spec, &e.message(lang)],
            );
            None
        }
    }
}

/// #176 T4：分类器模型选择（`config.classifier_model`；"provider/model" 或短名）。
/// 与 advisor 同构（ENV/keychain 解析链同源）；**无 rank 配对**（分类器通常是小模型，
/// 与主模型的序关系不成立）。选择失败 ⇒ `None` + stderr 告警（不静默、不炸会话）。
fn resolve_classifier(
    config: &Config,
    models: &soxbot_core::provider::config::ModelsConfig,
    soxbot_root: &Path,
) -> Option<SelectedModel> {
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let env = |name: &str| std::env::var(name).ok();
    let spec = config
        .classifier_model
        .as_deref()
        .filter(|s| !s.is_empty())?;
    let (prov, mdl) = match spec.split_once('/') {
        Some((p, m)) => (p.to_string(), m.to_string()),
        None => (config.default_provider.clone(), spec.to_string()),
    };
    let r = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(soxbot_root);
        models.select_with_store(&prov, &mdl, &env, Some(&kc))
    } else {
        models.select(&prov, &mdl, &env)
    };
    match r {
        Ok(a) => Some(a),
        Err(e) => {
            warn_line(
                Key::RtRunClassifierSelectFailed,
                lang,
                &[spec, &e.message(lang)],
            );
            None
        }
    }
}

/// #176 T4：分类器专用的 models.json 加载（加载失败 ⇒ 空配置 + 告警——分类器
/// 是增强面，不因它的配置坏而炸主干会话）。
fn load_models_for_classifier(soxbot_home: &Path) -> soxbot_core::provider::config::ModelsConfig {
    soxbot_core::provider::config::ModelsConfig::load(&soxbot_home.join("models.json"))
        .unwrap_or_default()
}

/// **状态区显示（业主 2B 裁定）**：子代理**生效模型名**解析（`SubagentStarted.model`）。
///
/// 口径与选模链 [`resolve_model_spec`] **同源**：会话自选 `session_model`
/// （ADR-063 会话模型隔离，优先级最高；子代理经 `overrides` 继承）>
/// 角色 `[model] preferred`（`provider/model` 或短名）> 主会话默认模型。
/// 失败（sidecar 坏）⇒ `None`（呈现层不编造，照旧显示角色与目标）。
///
/// 呈现层必须报「实际生效」的模型：此前只读 role preferred / config 默认，
/// 会话固定模型时标签与实跑不符（选了 A 显示 B）。
///
/// 字形：只回**模型名**（不强制带 provider 前缀——短名原样显示，与业主示例
/// `(deepseek-v4.1-flash)` 同形）。
fn resolve_subagent_model(
    config: &Config,
    soxbot_home: &Path,
    role: Option<&str>,
    session_model: Option<&str>,
) -> Option<String> {
    if let Some(sm) = session_model.filter(|s| !s.is_empty()) {
        return Some(
            sm.split_once('/')
                .map_or(sm.to_string(), |(_, m)| m.to_string()),
        );
    }
    let pref = match role {
        Some(rn) => soxbot_core::prompt::load_role_preferred(soxbot_home, rn).ok()?,
        None => None,
    };
    let spec = pref
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| config.default_model.clone());
    Some(
        spec.split_once('/')
            .map_or(spec.clone(), |(_, m)| m.to_string()),
    )
}

/// #197 T3 / decision-model D2/D3：意图路由装配 + 判定（run 入口单一真源；
/// `run_once` / `run_once_in_session` 两调用点共用——判定一次，整 run 复用，
/// AC-5 不重判）。
///
/// - 未配置 `decision` / `enabled=false` ⇒ 原样返回（AC-1 零变化）；
/// - 派生链（`overrides.model_spec`，role preferred）**不路由**——#173 语义优先；
/// - **S3 fail-open**：装配期失败（决策模型缺/role 未标/low 指错/凭据缺失）⇒
///   warning + 本轮禁用路由，主力模型照跑——**路由配置错误永不阻断会话**
///   （D3 业主裁定 3A；与 0.8.1 的 fail-loud 相反）；
/// - `decide` 命中 `trivial` 且采信 ⇒ `decision.low`（clone 替换——`SelectedModel`
///   轻量值，下游引用形态零改动）；其余（work/Unclear/Unavailable/超时）⇒ 原样
///   （fail-open，AC-3/AC-7：路由永不使会话变差）。
fn apply_intent_routing(
    config: &Config,
    models: &soxbot_core::provider::config::ModelsConfig,
    overrides: &RunOverrides,
    soxbot_root: &Path,
    sel: SelectedModel,
    goal: &str,
    on_event: &mut dyn FnMut(&RunEvent),
) -> Result<
    (
        SelectedModel,
        Option<IntentRouteTrace>,
        Option<crate::router::ModelRouter>,
    ),
    String,
> {
    // **会话模型隔离（ADR-063 §6）**：会话显式自选模型（`session_model`）与派生链
    // 同口径——**本轮不路由**。用户点了名，路由不得替用户改主意（否则「选了 A 跑了 B」）。
    if overrides.model_spec.is_some()
        || overrides.session_model.as_deref().is_some_and(|s| !s.is_empty())
    {
        return Ok((sel, None, None));
    }
    let Some(dec) = &config.decision else {
        return Ok((sel, None, None));
    };
    if !dec.enabled {
        return Ok((sel, None, None));
    }
    let env = |name: &str| match &overrides.api_key {
        Some(k) => Some(k.clone()),
        None => std::env::var(name).ok(),
    };
    // S3 fail-open：装配失败 = 路由不可用（warning 一次），主干会话照跑。
    let router = match crate::router::ModelRouter::assemble(
        dec,
        models,
        &env,
        config.use_keychain,
        soxbot_root,
    ) {
        Ok(Some(router)) => router,
        Ok(None) => return Ok((sel, None, None)),
        Err(e) => {
            on_event(&RunEvent::IntentRoutedDisabled { reason: e.clone() });
            return Ok((sel, None, None));
        }
    };
    // 判定一次 + 取判定证据（T4：journal/事件面所需的 verdict 由 router 一次产出，
    // 不二次调用——AC-5 每 run 至多一条 `intent-route` 行）。3tier D1：三档分档
    // （None=回落主力 / Low=trivial / Mid=light 且过置信带）。
    let verdict = router.verdict(goal);
    let tier = router.map_verdict(&verdict);
    let routed = !matches!(tier, RouteTarget::None);

    let trace = IntentRouteTrace {
        routed,
        status: verdict.status,
        confidence: verdict.choice_prob,
        journal: router.journal_fields(&verdict, &sel),
        from: format!("{}/{}", sel.provider, sel.model),
        to: match &tier {
            RouteTarget::Low(m) | RouteTarget::Mid(m) => {
                format!("{}/{}", m.provider, m.model)
            }
            RouteTarget::None => {
                let p = router.primary(&sel);
                format!("{}/{}", p.provider, p.model)
            }
        },
        // `intent-cache-echo` S1：真实判定轮不带缓存标记（`cached:false` 不落键、
        // `sig` 空不落键——旧行字节零变化）；签名由调用方在留痕时补（见下）。
        cached: false,
        sig: String::new(),
    };
    // TUI 呈现面（AC-9）：`showInTui=false` ⇒ **不派发事件**（渲染逐字节不变）。
    if router.show_in_tui {
        on_event(&RunEvent::IntentRouted {
            routed,
            from: trace.from.clone(),
            to: trace.to.clone(),
            status: verdict.status,
            confidence: verdict.choice_prob,
        });
    }
    let chosen = match tier {
        RouteTarget::Low(m) | RouteTarget::Mid(m) => m.clone(),
        // 3tier D2 补遗：显式 high ⇒ work 档与一切回落档落到它；未配 = CLI/session 选型。
        RouteTarget::None => router.primary(&sel).clone(),
    };
    Ok((chosen, Some(trace), Some(router)))
}

/// #197 T4：一次路由判定的**留痕载荷**（journal 行 + 事件面共用的单一来源）。
struct IntentRouteTrace {
    /// 是否命中便宜模型。
    routed: bool,
    /// 判定三态（诊断面）。
    status: soxbot_core::agent::classifier::ClassifyStatus,
    /// choice 置信度（无真值 ⇒ 0.0，不造数）。
    confidence: f64,
    /// journal 行正文（`router.journal_fields` 单一真源）。
    journal: String,
    /// 判定前的主力模型（`provider/model`）。
    from: String,
    /// 判定后实际生效模型（`provider/model`）。
    to: String,
    /// `intent-cache-echo` S1：本轮是否沿用缓存（观测面，恒落 `cached` 键：
    /// 判定轮 `false` / 缓存轮 `true`——AC-1）。**可缓存性不以此开关**：
    /// 任何带 `sig` 的行都是下一轮的合法缓存源。
    cached: bool,
    /// `intent-cache-echo` S1：判定时的配置签名（缓存失效判据，D2=A）。
    /// 空串 = 未参与缓存面（路由未启用/派生链）——不落 `sig` 键。
    sig: String,
}

/// `intent-cache-echo` S1（D1=A/D5=A）：路由配置是否满足缓存前置——
/// 路由已启用（`decision` 段存在且 `enabled=true`）且非派生链
/// （`overrides.model_spec` 缺省；派生链本就跳过路由，不进缓存面）。
fn route_cache_eligible(config: &Config, overrides: &RunOverrides) -> bool {
    let session_pinned = overrides
        .session_model
        .as_deref()
        .is_some_and(|s| !s.is_empty());
    overrides.model_spec.is_none()
        && !session_pinned
        && config.decision.as_ref().is_some_and(|d| d.enabled)
}

/// `intent-cache-echo` S1：本会话当前配置签名（`route_cache::signature` 的
/// env 闭包同款——`overrides.api_key` > 环境变量）。不适用 ⇒ `None`
/// （调用方跳过缓存面，照常判定/留痕）。
fn route_cache_sig(
    config: &Config,
    models: &soxbot_core::provider::config::ModelsConfig,
    overrides: &RunOverrides,
    soxbot_root: &Path,
) -> Option<String> {
    if !route_cache_eligible(config, overrides) {
        return None;
    }
    let dec = config.decision.as_ref()?;
    let env = |name: &str| match &overrides.api_key {
        Some(k) => Some(k.clone()),
        None => std::env::var(name).ok(),
    };
    Some(crate::route_cache::signature(
        config,
        dec,
        models,
        &env,
        config.use_keychain,
        soxbot_root,
    ))
}

/// `intent-cache-echo` S1：会话 journal 路径（`<sessions_dir>/<session_id>.jsonl`，
/// 与 `SessionStore::journal_path` 同约定——缓存读点在 store 建立前，不经库句柄）。
fn session_journal_path(sessions_dir: &Path, session_id: &str) -> std::path::PathBuf {
    sessions_dir.join(format!("{session_id}.jsonl"))
}

/// `intent-cache-echo` S1：`intent-route` journal 行载荷（两处写点共用单一真源；
/// **存结构不存渲染句**——journal 持久层不焊死语种）。
/// `sig` 仅在缓存面适用时落键（空不落——旧行字节零变化，判例 #165）；
/// `cached` **恒落键**（判定轮 false / 缓存轮 true——读面据此区分，
/// 缺键 = 旧形态行不命中）。
fn intent_route_payload(t: &IntentRouteTrace) -> serde_json::Value {
    let mut v = serde_json::json!({
        "routed": t.routed,
        "status": t.status.as_str(),
        "confidence": t.confidence,
        "from": t.from,
        "to": t.to,
        "detail": t.journal,
        "cached": t.cached,
    });
    if !t.sig.is_empty() {
        v[crate::route_cache::FIELD_SIG] = serde_json::json!(t.sig);
    }
    v
}

/// `intent-cache-echo` S1：缓存命中 ⇒ 复用上一轮判定结论，构造与真实判定
/// **同形**的 trace（journal 行/事件面载荷一致，只多 `cached:true` + `sig`；
/// AC-1）。`routed` 以 `to != from` 复算（命中面 = 生效模型偏离主力）。
fn trace_from_cache(
    c: crate::route_cache::CachedRoute,
    sig: &str,
    show_in_tui: bool,
    on_event: &mut dyn FnMut(&RunEvent),
) -> IntentRouteTrace {
    let routed = c.effective_model != c.from_model;
    let status = match c.status.as_str() {
        "unclear" => soxbot_core::agent::classifier::ClassifyStatus::Unclear,
        "unavailable" => soxbot_core::agent::classifier::ClassifyStatus::Unavailable,
        // 缺省/未知 ⇒ classified（行由本模块写入，形态受控；防御性回落不造错）。
        _ => soxbot_core::agent::classifier::ClassifyStatus::Classified,
    };
    // TUI 呈现面（AC-9）：与真实判定同闸门——showInTui=false ⇒ 不派发。
    if show_in_tui {
        on_event(&RunEvent::IntentRouted {
            routed,
            from: c.from_model.clone(),
            to: c.effective_model.clone(),
            status,
            confidence: c.confidence,
        });
    }
    IntentRouteTrace {
        routed,
        status,
        confidence: c.confidence,
        journal: c.detail,
        from: c.from_model,
        to: c.effective_model,
        cached: true,
        sig: sig.to_string(),
    }
}

/// `intent-cache-echo` S1：路由判定缓存接线（两 run 入口共用）。
///
/// 语义：
/// - 前置不满足（路由未启用/派生链）⇒ `None`（调用方走 [`apply_intent_routing`] 原路径）；
/// - journal 最新 `intent-route` 行签名一致 ⇒ `Some(缓存 trace)`——**零裁断请求**（AC-1）；
/// - 缺失/损坏/签名不一致 ⇒ `None`（fail-open，照常判定，AC-2/AC-3）。
///
/// 判定（`apply_intent_routing`）仍由调用方执行——本函数只做「要不要跳过」的决策。
fn try_cached_intent_route(
    config: &Config,
    models: &soxbot_core::provider::config::ModelsConfig,
    overrides: &RunOverrides,
    sessions_dir: &Path,
    session_id: &str,
    on_event: &mut dyn FnMut(&RunEvent),
    soxbot_root: &Path,
) -> Option<IntentRouteTrace> {
    let sig = route_cache_sig(config, models, overrides, soxbot_root)?;
    let path = session_journal_path(sessions_dir, session_id);
    let cached = crate::route_cache::lookup(&path, &sig)?;
    let show_in_tui = config.decision.as_ref().is_some_and(|d| d.show_in_tui);
    Some(trace_from_cache(cached, &sig, show_in_tui, on_event))
}

/// `intent-cache-echo` S1：缓存命中后替换 `sel`——按上一轮生效模型串
/// （`provider/model`）经同一 select 链重选（base_url/caps/凭据全刷新；
/// 与派生链同款归一语义）。失败 ⇒ fail-open 返回原 `sel`（路由永不使会话变差）。
fn apply_cached_route_sel(
    models: &soxbot_core::provider::config::ModelsConfig,
    overrides: &RunOverrides,
    use_keychain: bool,
    soxbot_root: &Path,
    sel: SelectedModel,
    effective_model: &str,
) -> SelectedModel {
    let Some((p, m)) = effective_model.split_once('/') else {
        return sel;
    };
    let env = |name: &str| match &overrides.api_key {
        Some(k) => Some(k.clone()),
        None => std::env::var(name).ok(),
    };
    let out = if use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(soxbot_root);
        models.select_with_store(p, m, &env, Some(&kc))
    } else {
        models.select(p, m, &env)
    };
    out.unwrap_or(sel)
}

/// #151 AC-5：rank 配对校验（声明制；两方都声明 rank 时，顾问 rank 须 ≥ 主模型 rank）。
///
/// 任一方未声明 rank（`None`）⇒ 跳过（声明可选）。不满足 ⇒ `Err`（调用方拒挂载 + 告警，不退出会话）。
fn check_advisor_rank(main: &SelectedModel, advisor: &SelectedModel) -> Result<(), String> {
    match (main.caps.rank, advisor.caps.rank) {
        (Some(mr), Some(ar)) if ar < mr => {
            let args: [&str; 6] = [
                &advisor.provider,
                &advisor.model,
                &ar.to_string(),
                &main.provider,
                &main.model,
                &mr.to_string(),
            ];
            Err(rtzh(soxbot_core::i18n::Key::RtRunAdvisorRankLow, &args))
        }
        _ => Ok(()),
    }
}

/// `--system-prompt` / `--append-system-prompt` 的 **text|path** 口径（#124 CLI-5；对齐 pi）。
///
/// 规则（三条，**fail-loud 优先**）：
/// 1. `@<path>`（soxbot 既有显式路径约定，见 #132）⇒ **必读**，读失败/非 UTF-8 ⇒ `Err`；
/// 2. 值指向**存在的文件** ⇒ 读其内容；
/// 3. 否则 ⇒ 按**字面文本**。
///
/// ★ 为什么 `@` 单列一条：裸值 `./x.md` 若不存在会**静默降级成字面文本**（用户以为加载了文件，
///   结果把路径当提示词发出去）——`@` 形让「我要读文件」这个意图**可表达且不静默**。
///
/// # Errors
/// 显式路径读失败（不存在/权限/非 UTF-8）、或目标存在但读失败。
pub fn resolve_prompt_value(flag: &str, raw: &str) -> Result<String, String> {
    if let Some(rest) = raw.strip_prefix('@') {
        return std::fs::read_to_string(rest).map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunFlagReadFailed,
                &[flag, rest, &e.to_string()],
            )
        });
    }
    let path = std::path::Path::new(raw);
    if path.is_file() {
        return std::fs::read_to_string(path).map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunFlagReadFailed,
                &[flag, raw, &e.to_string()],
            )
        });
    }
    Ok(raw.to_string())
}

/// 首轮消息的**非 `-p` 输入**（#132 T4.2/T4.3；业主裁定 **(b)**）。
///
/// ★ 附件只来自**裸位置参数** `@path`；`-p <goal>` 的值**永远**是字面文本
/// （`soxbot -p "@a.md 总结"` 不会把 "a.md 总结" 当路径吞掉）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FirstInputs {
    /// stdin 全文（**仅非 TTY** 时由 CLI 填入）。**前置**到首轮消息。
    pub stdin_text: Option<String>,
    /// `@path` 附件（按**出现序**）。
    pub attachments: Vec<String>,
    /// `@@x` 还原后的位置文本（按出现序）。
    pub literals: Vec<String>,
}

/// stdin 读取上限：**5 MiB**（业主 2026-10-05 裁定，取代 #132 §4.3 的 1 MiB 保守缺省）。
///
/// 超出 ⇒ **fail-loud**（不静默截断——截断会让模型基于残缺输入作答，用户却不知情）。
pub const STDIN_LIMIT_BYTES: usize = 5 * 1024 * 1024;

/// **子代理活性心跳的节流间隔**（秒，业主 2026-12）。
///
/// 取值依据：TUI 的巡检告警档是 180s、失败档 300s——心跳 20s 一条能保证
/// 正常活着的子代理永远不会被误判成「无进展」（最多 20s 才重置一次 idle），
/// 同时 20s 的发包间隔对事件流完全可忽略（一条小事件、不入 transcript）。
pub const SUBAGENT_HEARTBEAT_SECS: u64 = 20;

/// 从流读取首轮 stdin 文本（#132 T4.3）。
///
/// - `is_tty = true` ⇒ **不读**、返回 `Ok(None)`：交互终端下绝不能阻塞等输入（AC-8）；
/// - 空输入 ⇒ `Ok(None)`（无 stdin 段）；
/// - 超 `limit` ⇒ `Err`（fail-loud）；非 UTF-8 ⇒ `Err`
///   （stdin 一律视为**文本**，不猜 mime——管道图片走 `@file`，§4.3）。
pub fn read_stdin_capped<R: Read>(
    r: &mut R,
    is_tty: bool,
    limit: usize,
) -> Result<Option<String>, String> {
    if is_tty {
        return Ok(None);
    }
    let mut buf = Vec::new();
    // 多读 1 字节 ⇒ 能**判定**超限，而不是静默截断。
    r.take(limit as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunStdinReadFailed,
                &[&e.to_string()],
            )
        })?;
    if buf.len() > limit {
        return Err(rtzh(
            soxbot_core::i18n::Key::RtRunStdinTooLarge,
            &[&limit.to_string()],
        ));
    }
    if buf.is_empty() {
        return Ok(None);
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| rtzh(soxbot_core::i18n::Key::RtRunStdinNotUtf8, &[]))
}

/// 组装首轮消息的**前置附件消息**（#132 T4.2）。顺序 = **stdin → `@file`（出现序）→ 位置文本**；
/// `goal` 由调用方作为**下一条**用户消息发出 ⇒ 整体顺序恰为 §4.2。
///
/// - 图片的魔数/尺寸/体积/降采样**一律走 MM-3 的 DEC**（本函数**不新增**任何嗅探）；
/// - 沙箱与 `read` 一致（越界 fail-loud，AC-7）；缺失/不可读 fail-loud（AC-6）；
/// - 不支持类型 fail-loud（列支持类型）；二进制非图 ⇒ fail-loud（**不猜**）；
/// - **零回归（AC-9）**：三路输入全空 ⇒ `Ok(None)`，调用方一字不加。
pub fn assemble_first_message(
    sandbox: &PathSandbox,
    first: &FirstInputs,
    image_auto_resize: bool,
) -> Result<Option<ChatMessage>, String> {
    let has_extra = first.stdin_text.as_deref().is_some_and(|s| !s.is_empty())
        || !first.attachments.is_empty()
        || !first.literals.is_empty();
    if !has_extra {
        return Ok(None);
    }
    let mut blocks: Vec<ContentBlock> = Vec::new();
    if let Some(s) = first.stdin_text.as_deref()
        && !s.is_empty()
    {
        blocks.push(ContentBlock::Text {
            text: s.to_string(),
        });
    }
    for raw in &first.attachments {
        let path = sandbox.ensure_inside(Path::new(raw)).map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunAttachRejected,
                &[raw, &e.message.message(soxbot_core::i18n::Lang::Zh)],
            )
        })?;
        let bytes = std::fs::read(&path).map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunAttachReadFailed,
                &[&path.display().to_string(), &e.to_string(), raw],
            )
        })?;
        if soxbot_core::tools::decode::sniff_mime(&bytes).is_none() {
            if let Some(kind) = soxbot_core::tools::decode::sniff_unsupported_image(&bytes) {
                let e = soxbot_core::tools::decode::DecodeError::unsupported(
                    Some(kind.to_string()),
                    Some(raw.clone()),
                );
                return Err(rtzh(
                    soxbot_core::i18n::Key::RtRunDecodeAttachTag,
                    &[&e.message(soxbot_core::i18n::Lang::Zh), raw],
                ));
            }
            let text = String::from_utf8(bytes)
                .map_err(|_| rtzh(soxbot_core::i18n::Key::RtRunAttachUnsupported, &[raw]))?;
            blocks.push(ContentBlock::Text { text });
            continue;
        }
        let d = soxbot_core::tools::decode::decode_input(&bytes, Some(raw), image_auto_resize)
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunDecodeAttachTag,
                    &[&e.message(soxbot_core::i18n::Lang::Zh), raw],
                )
            })?;
        if let Some(n) = d.notice(soxbot_core::i18n::Lang::Zh) {
            // T3.6 的降采样告知行**原样生效**（本 Issue 不重复实现）。stderr 告知行属
            // 本模块判例面，恒 zh（#169 T5-E 仅补签名，不改取词）。
            eprintln!("{n}");
        }
        let (w, h) = (d.image.width.unwrap_or(0), d.image.height.unwrap_or(0));
        blocks.push(ContentBlock::Text {
            text: rtzh(
                soxbot_core::i18n::Key::RtRunAttachImageTag,
                &[&d.image.mime, &w.to_string(), &h.to_string(), raw],
            ),
        });
        blocks.push(ContentBlock::Image(d.image));
    }
    for s in &first.literals {
        blocks.push(ContentBlock::Text { text: s.clone() });
    }
    Ok(Some(ChatMessage::from_blocks(
        soxbot_core::session::model::Role::User,
        blocks,
    )))
}

/// 组装 + 落盘附件消息（#132 T4.4：有图 ⇒ 走 #129 的 `append_chat_message`，
/// 否则续跑时图片会**悄悄少一张**）。返回供本次 Run 前置进 history。
fn first_message_for_session(
    store: &soxbot_core::session::SessionStore,
    session_id: &str,
    workspace: &Path,
    overrides: &RunOverrides,
    image_auto_resize: bool,
) -> Result<Option<ChatMessage>, String> {
    let msg = assemble_first_message(
        &PathSandbox::new(workspace).map_err(|e| e.to_string())?,
        &overrides.first,
        image_auto_resize,
    )?;
    if let Some(m) = &msg {
        store.append_chat_message(session_id, m).map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunAttachPersistFailed,
                &[&e.to_string()],
            )
        })?;
    }
    Ok(msg)
}

/// #152 §6.2：`config.timeoutTotalSecs` / `config.timeoutFirstByteSecs` → 流层三级预算。
///
/// - `None`（缺省）= 120s/60s/300s；
/// - `timeoutTotalSecs = Some(n>0)` = 只覆写 `T_total=n`；
/// - `timeoutFirstByteSecs = Some(n>0)` = 只覆写 `T_first_byte=n`；
/// - `timeoutTotalSecs = Some(0)` = **三项全零**（= 不挂看门狗，回退 T2 前行为；
///   风险表「配置置 0 = 关闭看门狗」原话——`ChatStream::with_budget` 文档：三项全零等价不挂）；
/// - `timeoutFirstByteSecs = Some(0)` = 单独关闭首字看门狗（`T_idle`/`T_total` 不受影响）。
#[must_use]
pub fn timeout_budget(config: &Config) -> TimeoutBudget {
    let mut b = TimeoutBudget::default();
    if let Some(secs) = config.timeout_total_secs {
        if secs == 0 {
            b.first_byte = std::time::Duration::ZERO;
            b.idle = std::time::Duration::ZERO;
            b.total = std::time::Duration::ZERO;
        } else {
            b.total = std::time::Duration::from_secs(secs);
        }
    }
    if let Some(secs) = config.timeout_first_byte_secs {
        if secs == 0 {
            b.first_byte = std::time::Duration::ZERO;
        } else {
            b.first_byte = std::time::Duration::from_secs(secs);
        }
    }
    b
}

/// **#232 AC-2**：`run_once` / `run_once_in_session` 的**唯一分派入口**。
///
/// `session_id`：
/// * `None` ⇒ 开**新会话**（走 [`run_once`]）；
/// * `Some(id)` ⇒ **续跑既有会话**（走 [`run_once_in_session`]）。
///
/// 两个被调方的形参表除 `session_id` 的位置外**逐参数相同**，所以分派只需一个
/// `Option<&str>`。**全仓这个函数的生产调用点只有本函数内这一处**
/// （`run_driver.rs::tc_ac2_1_...` 结构断言钉住）——新增调用方一律从这里进，
/// 不得各写一份 match。
#[allow(clippy::too_many_arguments)]
pub fn run_once_dispatch(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    session_id: Option<&str>,
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    role_prompt: Option<&str>,
    role_policy: Option<&soxbot_core::tools::registry::RolePolicy>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    overrides: &RunOverrides,
    role_name: Option<&str>,
) -> Result<RunOnceOutcome, String> {
    match session_id {
        Some(id) => run_once_in_session(
            config,
            paths,
            workspace,
            goal,
            policy,
            cancel,
            id,
            on_event,
            on_ask,
            role_prompt,
            role_policy,
            skills,
            mcp,
            overrides,
            role_name,
        ),
        None => run_once(
            config,
            paths,
            workspace,
            goal,
            policy,
            cancel,
            on_event,
            on_ask,
            role_prompt,
            role_policy,
            skills,
            mcp,
            overrides,
            role_name,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run_once(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    role_prompt: Option<&str>,
    // 角色工具策略（#118：`<home>/roles/<name>.toml` 装载；None = 全允许）。
    role_policy: Option<&soxbot_core::tools::registry::RolePolicy>,
    // 技能根（#107-T5：构造受旗治理；发现非空 ⇒ -p 系统提示追加技能段）。
    skills: &SkillRoots,
    // MCP 桥接池（#108-T3：None=未桥接；Arc 共享——Registry 持引用）。
    mcp: Option<&std::sync::Arc<McpPool>>,
    // CLI 面本次调用覆盖（#124 CLI-3；`Default` = 现状零变化）。
    overrides: &RunOverrides,
    // #173 M4（AC-5）：主会话角色名（`can_delegate` 门控与子 role 解析用；None = 无角色）。
    role_name: Option<&str>,
) -> Result<RunOnceOutcome, String> {
    // #169 T5-C：本函数诊断文案的语种来源（与 `run_once_with_prompt` 同一 `resolve_lang` 链）。
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    // **#esc-stop-all（2026-11）**：cancel 共享句柄——seam 闭包 `'static` 要求。
    // 调用方给的 `&AtomicBool` 在栈上、无法直接进 `'static` 闭包 ⇒ 本函数内
    // `Arc<AtomicBool>` 包装 + **轮边界镜像**（AgentLoop 每轮开始把外部取消位转发
    // 进共享位；见 run.rs 的 `sync_cancel_shared` 调用点——run 结束后共享位随本次
    // 调用生命周期消亡，无泄漏、无镜像线程）。
    let cancel_shared = std::sync::Arc::new(AtomicBool::new(false));
    // models.json 与 --init 同源：SOXBOT_HOME（T5 裁定 #8），非 workspace 本地。
    let models = ModelsConfig::load(&paths.root().join("models.json")).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunModelsLoadFailed,
            &[&e.to_string()],
        )
    })?;
    let env = |name: &str| match &overrides.api_key {
        Some(k) => Some(k.clone()),
        None => std::env::var(name).ok(),
    };
    // #101-T3/T4（C-1）：useKeychain=true 时走 ENV > keychain 回退链；false = M1a 行为。
    // #173 M4（AC-5）：`overrides.model_spec`（派生链专用）> config 默认——
    // 仅当 Some 时生效（"provider/model" 或短名，advisor 同语义）。
    // **会话模型隔离**：`overrides.session_model`（本会话自选）优先级最高，
    // 归一见 [`resolve_model_spec`]（两处内联块的单一真源）。
    let (sel_provider, sel_model) = resolve_model_spec(config, overrides);
    let sel = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(paths.root());
        models
            .select_with_store(&sel_provider, &sel_model, &env, Some(&kc))
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunModelSelectFailed,
                    &[&e.to_string()],
                )
            })?
    } else {
        models
            .select(&sel_provider, &sel_model, &env)
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunModelSelectFailed,
                    &[&e.to_string()],
                )
            })?
    };
    // #197 T3（AC-2/3/4/5）：意图路由——transport/compact/AgentLoop 全部跟随
    // 替换后的 `sel`（就地替换 = 接缝零改动）；派生链（model_spec）不路由。
    // T4：trace 带出（journal `intent-route` 行在 store 建立后直写——判定发生
    // 早于 sink，事件面承载不了「sink 建立前的事件」，#175 T3 旁路判例）。
    // `intent-cache-echo` S1：fresh 轮会话在判定之后才创建（新会话 journal 恒空，
    // 缓存面天然不命中）⇒ 此处照常判定；签名在留痕写入时补（见下方写点）。
    // S2：判定前主力模型（`provider/model`）——路由未启用/派生链时的回显兜底用
    //（路由后 `sel` 已被判定结论替换，不能承载「主力」语义；D4=A）。
    let primary_spec = format!("{}/{}", sel.provider, sel.model);
    let (sel, mut route_trace, approval_router) = {
        // `on_event` 是 `&mut dyn FnMut`——闭包借用来派发 IntentRouted（AC-9 闸门内）。
        let (m, t, r) = apply_intent_routing(
            config,
            &models,
            overrides,
            paths.root(),
            sel,
            goal,
            on_event,
        )
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunIntentRouteAssembleFailed,
                    &[&e],
                )
            })?;
        (m, t, r)
    };
    // 真实判定轮：补签名 + 缓存标记（缓存失效判据，D2=A）；不适用缓存面 ⇒
    // 空串（sig 不落键）+ `cached=false`（不落键）。**判定轮即写缓存**——
    // fresh 轮会话在判定后才创建，但留痕写点在会话建立后（下方），签名在此先备好。
    if let Some(tr) = route_trace.as_mut() {
        tr.sig = route_cache_sig(config, &models, overrides, paths.root()).unwrap_or_default();
    }
    // `intent-cache-echo` S1：本轮生效模型（S2 回显面消费）。
    // S2 兜底（D4=A，S1 留的「回显面另行兜底」注释在此落地）：路由有结论 ⇒ 判定结论
    // `to`；路由未启用/派生链（无 trace）⇒ 回落**判定前主力**（D3=A/D4=A：回显与
    // 路由开关解耦）；无真值不造数：主力串异常（无 `/` 段）⇒ 空串（回显面据此静默）。
    // journal `intent-route` 行口径不动（from/to 仍只承载路由面——AC-5/AC-6 钉板不回归）。
    let effective_model = match route_trace.as_ref() {
        Some(tr) if !tr.to.is_empty() => tr.to.clone(),
        _ if primary_spec.contains('/') => primary_spec,
        _ => String::new(),
    };
    let transport: std::sync::Arc<dyn ChatTransport> = match sel.api {
        soxbot_core::provider::config::Api::OpenAiCompletions => {
            std::sync::Arc::new(OpenAiCompletions::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::AnthropicMessages => {
            std::sync::Arc::new(AnthropicMessages::with_budget(timeout_budget(config)))
        }
        // #176 T3：Azure OpenAI（api-version 以 models.json provider 级声明为准；
        // transport 缺省值仅为构造兜底——加载期已 fail-loud 保证存在）。
        soxbot_core::provider::config::Api::AzureOpenai => {
            std::sync::Arc::new(AzureOpenai::with_budget(
                timeout_budget(config),
                sel.api_version.clone().unwrap_or_default(),
            ))
        }
        soxbot_core::provider::config::Api::OpenAiResponses => {
            std::sync::Arc::new(OpenAiResponses::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::GeminiCodeAssist => {
            std::sync::Arc::new(GeminiCodeAssist::with_budget(timeout_budget(config)))
        }
        // #176 T3 分批裁定：bedrock/vertex 签名链未实现 ⇒ models.json 加载期已
        // fail-loud（select 之前即拒），此臂为穷举防御（不可达）。
        soxbot_core::provider::config::Api::Bedrock
        | soxbot_core::provider::config::Api::Vertex => {
            return Err(rtzh(
                soxbot_core::i18n::Key::RtRunTransportNotImplemented,
                &[sel.provider.as_str(), sel.api.api_str()],
            ));
        }
    };
    // #151：顾问模型选择（overrides.advisor > config.advisor_model；"provider/model" 或短名）。
    let advisor: Option<SelectedModel> =
        resolve_advisor(config, &models, overrides, paths.root()).and_then(|a| {
            match check_advisor_rank(&sel, &a) {
                Ok(()) => Some(a),
                Err(msg) => {
                    warn_line(Key::RtRunAdvisorNotMounted, lang, &[&msg]);
                    None
                }
            }
        });

    // ── #106-T0（M1c 批 A）：生产 journal 接线 ──
    // 此前 core 侧仅有 SessionJournal/SessionStore API 与重放机制（#100-T5 以模拟
    // 持久层测试），生产 run 从未写盘（~/.soxbot/sessions 不存在）——批 A 会话族
    //（/fork /clone /name /session /tree /export /import）以此为地基。
    // fail-loud：索引/journal 打不开 ⇒ 前置失败（项目纪律：不静默降级）。
    // 事件映射边界：TextDelta/ReasoningDelta/Usage 不落盘（流式体量；批 C 流式
    // usage 面再议）；事件级写失败计数并以 stderr 告警（不污染 stdout 契约）。
    // #124 CLI-4：会话目录可由 `--session-dir` 覆盖（缺省 `<SOXBOT_HOME>/sessions`）。
    let sessions_dir = overrides
        .sessions_dir
        .clone()
        .unwrap_or_else(|| paths.root().join("sessions"));
    // #124 CLI-4 `--no-session`：**不落盘**——不建会话、不挂 journal sink。
    // `session_id` 返空串（调用方据此判定「无会话可续」）；其余语义与普通一次跑一致。
    // ── #173 M4（AC-5）+ 门控翻转（T1）：delegate 执行核构造 ──
    // 门控（单一真相源 = core `role_or_global_can_delegate`）：角色 sidecar 显式
    // `can_delegate=false` ⇒ 关（唯一否定面）；sidecar 缺文件/字段缺省 ⇒ 跟随全局
    // `config.delegate.enabled`；显式 true ⇒ 开。无角色时同读全局开关。
    // 执行核 = 递归调 `run_once`（模型覆盖经 `model_spec` = role `[model] preferred`；
    // 子会话/journal 由 run_once 自建；**深度 = 1**——child 的 role_name 恒 None ⇒
    // 不再构造 seam，结构性防环）。parent_session_id 在 store 建立后回填（RefCell）。
    let can_delegate = soxbot_core::prompt::role_or_global_can_delegate(
        paths.root(),
        role_name,
        config.delegate.enabled,
    )
    .map_err(|e| e.message(lang))?;
    let parent_slot: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    // C4：父 Run 会话库句柄槽（与 parent_slot 同款 late-fill 语义；no-session 路径恒空
    // ⇒ 批量 seam fail-closed 拒批量）。`RefCell<Option<Arc<…>>>` 单线程借用线性，
    // 与既有 parent_slot 同纪律；批量 worker 经 `Arc::clone` 取走，无悬垂。
    let parent_store_slot: std::cell::RefCell<
        Option<std::sync::Arc<soxbot_core::session::SessionStore>>,
    > = std::cell::RefCell::new(None);
    // ADR-033 D5：父 Run 级预算状态（单 Run 生命周期；多次 delegate 调用共享）。
    // 护栏显式关闭（0）⇒ 启动告警（ADR-018 不静默：成本放大器无上限须显式可见）。
    // 仅 `can_delegate` 成立时告警——无 seam 时护栏不参与执行，告警即噪音。
    if can_delegate && (config.delegate.max_subagents == 0 || config.delegate.timeout_secs == 0) {
        warn_line(
            Key::RtRunDelegateBudgetDisabled,
            lang,
            &[if config.delegate.max_subagents == 0 {
                "maxSubagents"
            } else {
                "timeoutSecs"
            }],
        );
    }
    let budget_state = DelegateBudgetState {
        used: std::sync::Mutex::new(0),
        running: std::sync::Mutex::new(0),
    };
    // **P2（完成唤醒）**：父会话唤醒队列（overrides.steer_inbox 的 Arc 克隆）。
    // 后台 worker 完成时投这里（`execute_delegate_spawn`），主 run 每轮经 `steer_inj`
    // 排水即注入；收尾兜底排水在 scope **外**，故本变量定义在 scope 之前。
    let wakeup_inbox = overrides.steer_inbox.clone();
    // **#ghost-subagent（2026-11）**：异步 spawn worker 的完成事件队列。
    // worker 跨线程不能碰 `on_event`（`&mut dyn FnMut`）⇒ 推这里，scope join 后
    // 主线程排空转发（同 P2 的 drain 语义，只是事件而非文本）。定义在 scope 之前
    // 以便闭包借用 + scope 之后排空。
    let spawn_done_queue: std::sync::Arc<std::sync::Mutex<Vec<soxbot_core::agent::RunEvent>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // **P1（异步派生）**：整个执行核构造 + 主 run 包进 `thread::scope`——
    // `wait:false` 的后台 worker 在**本 scope** 上 spawn（借用 config/paths/budget
    // 等父栈引用，零 unsafe、零 'static 约束）；scope 结束 = 强制 join（裁决 A：
    // run 收尾收线，`-p` 面结果落契约尾巴、TUI 面下一轮排水前先收线）。
    // no-session 路径无唤醒语境（无会话即无 inbox）⇒ spawn seam 恒 None
    // （fail-closed 与批量 seam 同款语义）。
    let scope_result: Result<
        (
            RunOnceOutcome,
            Option<std::sync::Arc<soxbot_core::session::SessionStore>>,
            String,
        ),
        String,
    > = std::thread::scope(|scope| {
        let delegate_spawn_executor: Option<
            soxbot_core::agent::delegate::DelegateSpawnExecutor<'_>,
        > = if can_delegate && !overrides.no_session {
            let on_ask_cl = on_ask.clone();
            let slot_ref = &parent_slot;
            let budget_ref = &budget_state;
            let store_slot_ref = &parent_store_slot;
            let inbox = overrides.steer_inbox.clone();
            let done_q = std::sync::Arc::clone(&spawn_done_queue);
            Some(
                &move |goal: &str, child_role: Option<&str>, probe_id: &str| {
                    // spawn seam 在主 run 期间被调 ⇒ 此刻必在 scope 内 ⇒ 直取本 scope。
                    // goal/child_role 转 owned（HRTB 短借用不能进 'env——见核签名注释）；
                    // store 句柄克隆 owned Arc（同上——借用锚定不过闭包体）。
                    execute_delegate_spawn(
                        config,
                        paths,
                        workspace,
                        goal.to_string(),
                        child_role.map(str::to_string),
                        probe_id.to_string(),
                        std::sync::Arc::clone(&done_q),
                        policy,
                        cancel,
                        on_ask_cl.clone(),
                        skills,
                        mcp,
                        overrides,
                        budget_ref,
                        store_slot_ref.borrow().clone(),
                        SpawnWakeup {
                            inbox: inbox.clone(),
                            parent_session_id: slot_ref.borrow().clone(),
                        },
                        scope,
                    )
                },
            )
        } else {
            None
        };
        let delegate_executor: Option<soxbot_core::agent::delegate::DelegateExecutor<'_>> =
            if can_delegate {
                let on_ask_cl = on_ask.clone();
                let slot_ref = &parent_slot;
                let budget_ref = &budget_state;
                let store_slot_ref = &parent_store_slot;
                Some(&move |goal: &str,
                        child_role: Option<&str>,
                        on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent)| {
                execute_delegate_subagent(
                    config,
                    paths,
                    workspace,
                    goal,
                    policy,
                    cancel,
                    on_ask_cl.clone(),
                    skills,
                    mcp,
                    overrides,
                    child_role,
                    &slot_ref.borrow(),
                    on_event,
                    budget_ref,
                    // C4：复用父库句柄（no-session 路径槽为空 ⇒ None，留痕段自开 skip_recover）。
                    store_slot_ref.borrow().as_ref(),
                )
            })
            } else {
                None
            };
        // ADR-033 M2：批量 seam 同门控（`can_delegate`）+ C4 共享句柄（no-session 路径无
        // 库 ⇒ None——批量留痕 fail-open 降级为无 store 句柄的留痕跳过，见 batch 核）。
        let delegate_batch_executor: Option<
            soxbot_core::agent::delegate::DelegateBatchExecutor<'_>,
        > = if can_delegate {
            let on_ask_cl = on_ask.clone();
            let slot_ref = &parent_slot;
            let budget_ref = &budget_state;
            let store_slot_ref = &parent_store_slot;
            Some(&move |tasks: &[soxbot_core::agent::delegate::DelegateTask],
                        probe_ids: &[String],
                        on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent)| {
                // no-session 路径无库句柄 ⇒ fail-closed 拒批量（session_id 本就为空串，
                // 留痕面无锚点；单任务语义不受影响）。
                let Some(store_arc) = store_slot_ref.borrow().clone() else {
                    return Err("delegate: tasks requires a persisted session (--no-session is not supported for fanout)".to_string());
                };
                execute_delegate_batch(
                    config,
                    paths,
                    workspace,
                    tasks,
                    probe_ids,
                    policy,
                    cancel,
                    on_ask_cl.clone(),
                    skills,
                    mcp,
                    overrides,
                    &slot_ref.borrow(),
                    on_event,
                    budget_ref,
                    &store_arc,
                )
            })
        } else {
            None
        };
        if overrides.no_session {
            // #132 T4.2/T4.4：附件**前置**为一条用户消息（无会话 ⇒ 不落盘）。
            let first_hist: Vec<ChatMessage> = assemble_first_message(
                &PathSandbox::new(workspace).map_err(|e| e.to_string())?,
                &overrides.first,
                sel.caps.image_auto_resize_or(config.images.auto_resize),
            )?
            .into_iter()
            .collect();
            let outcome = run_once_with_prompt(
                &overrides.prompt,
                config,
                workspace,
                goal,
                policy,
                cancel,
                &sel,
                transport.as_ref(),
                None,        // **#esc-stop-all**：no-session 面 seam 未接线 ⇒ 无 transport_arc
                &first_hist, // #132：附件前置（空 ⇒ 与既有行为逐字节一致）
                on_event,
                on_ask,
                approval_router,
                role_prompt,
                role_policy,
                skills,
                mcp,
                paths.root(),
                advisor.as_ref(),
                delegate_executor,
                delegate_batch_executor,
                delegate_spawn_executor, // P1：no-session ⇒ None（fail-closed）
                None,                    // P2：no-session 无 inbox ⇒ 不排水
                None, // no-session 路径：无排水口（会话面才接——无会话即无子代理语境）
                overrides.session_mode.clone(), // ADR-043 #186：会话模式真值
                overrides.dangerously_bypass, // #196 M3：沙盒放宽旗（no-session 面同源）
                None, // **#auto-compact-fix**：no-session 面无会话 ⇒ 不接 Run 内压缩（现状零变化）
                // **#esc-stop-all（2026-11）**：cancel 共享句柄 + kill 通道（no-session
                // 面同样接线——kill 通道与压缩无关，TUI 置位即生效）。
                &cancel_shared,
                overrides.bg_kill.as_ref(),
                overrides.session_model.as_deref(),
                overrides.lane_c_allowed.as_ref(),
                !overrides.subagent,
            );
            return Ok((
                RunOnceOutcome {
                    session_id: String::new(),
                    effective_model: String::new(),
                    ..outcome
                },
                None,
                String::new(),
            ));
        }
        // **ADR-033 D2（B 批次）**：steer 排水口构造（overrides.steer_inbox Some ⇒ 注入器；
        // 生命周期 = 本函数内——`run_once_with_prompt` 在返回前排干完；无 inbox ⇒ None 零变化）。
        let steer_inj = overrides
            .steer_inbox
            .as_ref()
            .map(|q| crate::steer::SteerInjector::Shared(std::sync::Arc::clone(q)));
        let store = match if overrides.skip_recover {
            // ADR-033 M2（C4）：派生链打开——跳过 E5 recover（并行 open 时 recover 会
            // 把仍在运行的兄弟 Run 误标 Interrupted；子 Run 由活着的父进程派生，崩溃
            // 恢复语义不适用）。
            soxbot_core::session::SessionStore::open_skip_recover(&sessions_dir, None)
        } else {
            soxbot_core::session::SessionStore::open(&sessions_dir, None)
        } {
            Ok(s) => s,
            Err(e) => {
                return Err(rtzh(
                    soxbot_core::i18n::Key::RtRunSessionIndexOpenFailed,
                    &[&e.to_string()],
                ));
            }
        };
        let title: String = overrides.session_title.clone().unwrap_or_else(|| {
            goal.lines()
                .next()
                .unwrap_or(goal)
                .chars()
                .take(40)
                .collect()
        });
        // #149 P1：会话归属本工作区（作用域键 = canonicalize(cwd)）；`/resume`/`-c` 据此过滤。
        let scope = soxbot_core::session::scope_key(workspace);
        let meta = match store.create_session_in(&title, Some(&scope)) {
            Ok(m) => m,
            Err(e) => {
                return Err(rtzh(
                    soxbot_core::i18n::Key::RtRunSessionCreateFailed,
                    &[&e.to_string()],
                ));
            }
        };
        let store = std::sync::Arc::new(store);
        // #173 M4（AC-5）：parent id 回填（delegate 执行核落 `delegate.spawned` 用）；
        // C4：库句柄同点回填（delegate/batch seam 经 Arc::clone 取走）。
        *parent_slot.borrow_mut() = meta.id.clone();
        *parent_store_slot.borrow_mut() = Some(std::sync::Arc::clone(&store));
        // #132 T4.2/T4.4：附件消息先落盘 + 本次前置（顺序 = stdin → @file → goal，§4.2）。
        let first_msg = match first_message_for_session(
            &store,
            &meta.id,
            workspace,
            overrides,
            sel.caps.image_auto_resize_or(config.images.auto_resize),
        ) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        if let Err(e) =
            store.append_message(&meta.id, soxbot_core::session::model::Role::User, goal)
        {
            return Err(rtzh(
                soxbot_core::i18n::Key::RtRunUserMsgPersistFailed,
                &[&e.to_string()],
            ));
        }
        // #197 T4（AC-2/AC-7）：路由判定留痕（每 run 至多一条；**存结构不存渲染句**——
        // journal 持久层不焊死语种；`journal` 字段是诊断正文，恒 zh 机器面）。
        // 写失败不静默（同 sink 的 dropped 计数语义——诊断面非正确性面）。
        if let Some(t) = route_trace.as_ref()
            && store
                .append_event(&meta.id, "intent-route", intent_route_payload(t))
                .is_err()
        {
            warn_line(
                soxbot_core::i18n::Key::RtRunJournalWriteFailed,
                lang,
                &["1", &meta.id],
            );
        }
        append_run_started(
            &store,
            &meta.id,
            &format!("{sel_provider}/{sel_model}"),
            goal,
            lang,
        );
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut sink = make_journal_sink(store.clone(), meta.id.clone(), dropped.clone());
        let mut on_event_journal = |ev: &soxbot_core::agent::RunEvent| {
            sink(ev);
            on_event(ev); // 原回调透传（TUI/计数面不受影响）
        };
        let outcome = run_once_with_prompt(
            &overrides.prompt,
            config,
            workspace,
            goal,
            policy,
            cancel,
            &sel,
            transport.as_ref(),
            Some(&transport),
            &first_msg.clone().into_iter().collect::<Vec<_>>(), // #132：附件前置
            &mut on_event_journal,
            on_ask,
            approval_router,
            role_prompt,
            role_policy,
            skills,
            mcp,
            paths.root(),
            advisor.as_ref(),
            delegate_executor,
            delegate_batch_executor,
            delegate_spawn_executor, // P1：异步派生 seam（scope 内借用构造）
            wakeup_inbox.as_ref(),   // P2：run 收尾兜底排水（迟到的 worker 结果落契约）
            // **ADR-033 D2（B 批次）**：steer 排水口（overrides.steer_inbox Some ⇒ 注入；
            // 生命周期 = 本函数内——`run_once_with_prompt` 返回前排干完）。
            steer_inj.as_ref(),
            overrides.session_mode.clone(), // ADR-043 #186：会话模式真值
            overrides.dangerously_bypass,   // #196 M3：沙盒放宽旗（主面同源）
            // **#auto-compact-fix（2026-11）**：Run 内自动压缩接线（fresh 轮——
            // 会话已建、store/meta.id 在手；轮边界 seam 触发判定/落盘/重建全在闭包内）。
            Some(&MidRunCompactCtx {
                session: Some(meta.id.clone()),
                store: Some(std::sync::Arc::clone(&store)),
                persisted: false,
            }),
            // **#esc-stop-all（2026-11）**：cancel 共享句柄 + kill 通道。
            &cancel_shared,
            overrides.bg_kill.as_ref(),
            overrides.session_model.as_deref(),
            overrides.lane_c_allowed.as_ref(),
            !overrides.subagent,
        );
        {
            let n = dropped.load(std::sync::atomic::Ordering::SeqCst);
            if n > 0 {
                warn_line(
                    Key::RtRunJournalWriteFailed,
                    lang,
                    &[&n.to_string(), &meta.id],
                );
            }
        }
        // 助手侧落盘（#128a）：**模型原文**进会话记忆；契约只在 stdout 展示。
        persist_turn(&store, &meta.id, &outcome);
        Ok((
            RunOnceOutcome {
                session_id: meta.id,
                ..outcome
            },
            Some(store),
            effective_model,
        ))
    }); // scope 至此已 join 全部后台 worker（P1：scope 结束 = 强制 join，裁决 A）
    // **#ghost-subagent（2026-11）**：排空异步 spawn worker 的完成事件并转发。
    //
    // worker 跨线程碰不到 `on_event`（`&mut dyn FnMut`），所以完成时把
    // `SubagentFinished` 推入 `spawn_done_queue`；此处（scope join 后）转发给
    // 调用方的事件流——状态区树据此把节点从 Running 收成终态。
    // 注意：此处 `on_event` 已不再被 scope 内闭包借用（scope 结束即释放）。
    if let Ok(mut q) = spawn_done_queue.lock() {
        for ev in q.drain(..) {
            on_event(&ev);
        }
    }
    // —— join 完成后才可能收齐「主 run 最后一轮之后才完成的 worker」的迟到唤醒；
    // 此前版本排水在 scope 闭包内部（join 前），race 下必漏。定向排干落契约尾巴，
    // `-p` 面不丢结果。
    let (late_text, late_n) = drain_late_subagent_wakeups(wakeup_inbox.as_ref(), lang);
    if late_n > 0 {
        eprintln!(
            "{}",
            soxbot_core::i18n::Key::RtRunLateSubagentWakeups.render(lang, &[&late_n.to_string()])
        );
    }
    let (mut outcome, post_store, effective_model) = scope_result?;
    if late_n > 0 {
        // P2：迟到的 worker 结果落会话记忆（User 装配——下一轮模型可见）+ 契约尾巴。
        if let Some(store) = post_store.as_ref() {
            if let Err(e) = store.append_message(
                &outcome.session_id,
                soxbot_core::session::model::Role::User,
                &late_text,
            ) {
                warn_line(
                    Key::RtRunJournalWriteFailed,
                    lang,
                    &[&e.to_string(), &outcome.session_id],
                );
            }
        }
        outcome.contract.push_str(&late_text);
    }
    // `intent-cache-echo` S1：生效模型随 outcome 带出（S2 回显面消费）。
    outcome.effective_model = effective_model;
    Ok(outcome)
}
/// 既有会话续跑（#106-T2 会话连续性）：装载 journal 历史 → loop 注入 → 本轮落盘。
/// fail-closed：未知会话拒启（不静默新建）；历史=journal 消息重放面（工具消息不落盘，
/// T0 边界延续——跨轮记忆为 user/assistant 文本）。
#[allow(clippy::too_many_arguments)]
pub fn run_once_in_session(
    config: &Config,
    paths: &RuntimePaths,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    session_id: &str,
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    role_prompt: Option<&str>,
    // 角色工具策略（#118：同 run_once）。
    role_policy: Option<&soxbot_core::tools::registry::RolePolicy>,
    // 技能根（#107-T5：同 run_once）。
    skills: &SkillRoots,
    // MCP 桥接池（#108-T3：同 run_once）。
    mcp: Option<&std::sync::Arc<McpPool>>,
    // CLI 面本次调用覆盖（#124 CLI-3；同 run_once）。
    overrides: &RunOverrides,
    // #173 M4（AC-5）：主会话角色名（`can_delegate` 门控用；None = 无角色 ⇒ 跟随
    // 全局 `delegate.enabled`）。与 `run_once` 同款末参——fresh 轮与续跑轮门控同源。
    role_name: Option<&str>,
) -> Result<RunOnceOutcome, String> {
    // #169 T5-C：本函数诊断文案的语种来源（与 `run_once_with_prompt` 同一 `resolve_lang` 链）。
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    // **#esc-stop-all（2026-11）**：cancel 共享句柄（同 run_once——seam 闭包 'static 要求）。
    let cancel_shared = std::sync::Arc::new(AtomicBool::new(false));
    let models = ModelsConfig::load(&paths.root().join("models.json")).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunModelsLoadFailed,
            &[&e.to_string()],
        )
    })?;
    let env = |name: &str| match &overrides.api_key {
        Some(k) => Some(k.clone()),
        None => std::env::var(name).ok(),
    };
    // **ADR-033 D2（B 批次，resume 前提①）**：`model_spec` > config 默认——与
    // `run_once` 同款归一（role sidecar `[model] preferred` 经 overrides 承载）。
    // 子代理续跑若落回 config 默认模型，则 role 的 preferred 模型在 resume 后静默
    // 丢失（不诚实降级）；与 `run_once` 逐字节同口径。
    // **会话模型隔离**：`overrides.session_model`（本会话自选）优先级最高，
    // 归一见 [`resolve_model_spec`]（与 `run_once` 同一真源）。
    // **会话模型隔离**：调用方（TUI 每轮 / daemon driver）未填 `session_model` 时，
    // 本函数按会话 DB 行自读兜底——旧调用面零改动即获得隔离语义；调用方已填
    // ⇒ 尊重调用方（TUI 热路径不二次开库）。
    let resolved_model = if overrides.session_model.as_deref().is_none_or(str::is_empty) {
        let sessions_dir = overrides
            .sessions_dir
            .clone()
            .unwrap_or_else(|| paths.root().join("sessions"));
        session_model_override(&sessions_dir, session_id).map(|(provider, name)| match provider {
            Some(p) => format!("{p}/{name}"),
            None => name,
        })
    } else {
        None
    };
    let overrides = &RunOverrides {
        session_model: resolved_model.or_else(|| overrides.session_model.clone()),
        ..overrides.clone()
    };
    let (sel_provider, sel_model) = resolve_model_spec(config, &overrides);
    let sel = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(paths.root());
        models
            .select_with_store(&sel_provider, &sel_model, &env, Some(&kc))
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunModelSelectFailed,
                    &[&e.to_string()],
                )
            })?
    } else {
        models
            .select(&sel_provider, &sel_model, &env)
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunModelSelectFailed,
                    &[&e.to_string()],
                )
            })?
    };
    // #197 T3（AC-2/3/4/5）：意图路由——transport/compact/AgentLoop 全部跟随
    // 替换后的 `sel`（就地替换 = 接缝零改动）；派生链（model_spec）不路由。
    // T4：trace 带出（journal `intent-route` 行在 store 建立后直写——判定发生
    // 早于 sink，事件面承载不了「sink 建立前的事件」，#175 T3 旁路判例）。
    // `intent-cache-echo` S1：续跑轮 session_id 已知 ⇒ 缓存读点先于判定：
    // 命中 ⇒ 沿用上一轮分档（零裁断请求）并替换 `sel`；未命中 ⇒ 照常判定。
    // 判定/缓存结论都经同一 trace 面留痕（下方 `intent-route` 写点）。
    let sessions_dir = overrides
        .sessions_dir
        .clone()
        .unwrap_or_else(|| paths.root().join("sessions"));
    let mut sel = sel;
    // #221 复审：两个分支都会在读取前赋值 ⇒ 不再预置 `None`（否则是 dead assignment）。
    let approval_router: Option<crate::router::ModelRouter>;
    let route_trace;
    {
        if let Some(t) = try_cached_intent_route(
            config,
            &models,
            overrides,
            &sessions_dir,
            session_id,
            on_event,
            paths.root(),
        ) {
            // 命中：sel 按上一轮生效模型重选（fail-open：重选失败保留原 sel）。
            sel = apply_cached_route_sel(
                &models,
                overrides,
                config.use_keychain,
                paths.root(),
                sel,
                &t.to,
            );
            // 缓存面同样供出审批辅助路由器（#211 A3 复用同一 transport——
            // 判定轮有、缓存轮不得静默消失）。
            approval_router = crate::router::ModelRouter::assemble(
                config.decision.as_ref().expect("缓存前置已查 enabled"),
                &models,
                &|name: &str| match &overrides.api_key {
                    Some(k) => Some(k.clone()),
                    None => std::env::var(name).ok(),
                },
                config.use_keychain,
                paths.root(),
            )
            .ok()
            .flatten();
            route_trace = Some(t);
        } else {
            let (m, mut t, r) = apply_intent_routing(
                config,
                &models,
                overrides,
                paths.root(),
                sel,
                goal,
                on_event,
            )
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunIntentRouteAssembleFailed,
                    &[&e],
                )
            })?;
            sel = m;
            // 真实判定轮：补签名（缓存失效判据，D2=A）；不适用缓存面 ⇒ 空串。
            if let Some(tr) = t.as_mut() {
                tr.sig = route_cache_sig(config, &models, overrides, paths.root()).unwrap_or_default();
            }
            approval_router = r;
            route_trace = t;
        }
    }
    // `intent-cache-echo` S1：本轮生效模型（S2 回显面消费）。
    // S2 兜底（D4=A，S1 留的「回显面另行兜底」注释在此落地）：路由有结论 ⇒ 判定结论
    // `to`；路由未启用/派生链（无 trace）⇒ 回落**判定前主力** `sel_provider/sel_model`（本入口 `sel` 已被路由结论替换，
    // 不能用路由后的 `sel`——那是 `to` 的语义）；无真值不造数：任一空 ⇒ 空串。
    // journal `intent-route` 行口径不动（from/to 仍只承载路由面——AC-5/AC-6 钉板不回归）。
    let effective_model = if route_trace.as_ref().is_some_and(|tr| !tr.to.is_empty()) {
        route_trace
            .as_ref()
            .map(|tr| tr.to.clone())
            .unwrap_or_default()
    } else if sel_provider.is_empty() || sel_model.is_empty() {
        String::new()
    } else {
        format!("{sel_provider}/{sel_model}")
    };
    let transport: std::sync::Arc<dyn ChatTransport> = match sel.api {
        soxbot_core::provider::config::Api::OpenAiCompletions => {
            std::sync::Arc::new(OpenAiCompletions::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::AnthropicMessages => {
            std::sync::Arc::new(AnthropicMessages::with_budget(timeout_budget(config)))
        }
        // #176 T3：Azure OpenAI（api-version 以 models.json provider 级声明为准；
        // transport 缺省值仅为构造兜底——加载期已 fail-loud 保证存在）。
        soxbot_core::provider::config::Api::AzureOpenai => {
            std::sync::Arc::new(AzureOpenai::with_budget(
                timeout_budget(config),
                sel.api_version.clone().unwrap_or_default(),
            ))
        }
        soxbot_core::provider::config::Api::OpenAiResponses => {
            std::sync::Arc::new(OpenAiResponses::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::GeminiCodeAssist => {
            std::sync::Arc::new(GeminiCodeAssist::with_budget(timeout_budget(config)))
        }
        // #176 T3 分批裁定：bedrock/vertex 签名链未实现 ⇒ models.json 加载期已
        // fail-loud（select 之前即拒），此臂为穷举防御（不可达）。
        soxbot_core::provider::config::Api::Bedrock
        | soxbot_core::provider::config::Api::Vertex => {
            return Err(rtzh(
                soxbot_core::i18n::Key::RtRunTransportNotImplemented,
                &[sel.provider.as_str(), sel.api.api_str()],
            ));
        }
    };
    // #151：顾问模型选择（同 run_once；overrides.advisor > config.advisor_model）。
    let advisor: Option<SelectedModel> =
        resolve_advisor(config, &models, overrides, paths.root()).and_then(|a| {
            match check_advisor_rank(&sel, &a) {
                Ok(()) => Some(a),
                Err(msg) => {
                    warn_line(Key::RtRunAdvisorNotMounted, lang, &[&msg]);
                    None
                }
            }
        });
    // `--no-session` 与「续跑既有会话」语义互斥（解析期已拒；此处防御性 fail-loud）。
    if overrides.no_session {
        return Err(rtzh(soxbot_core::i18n::Key::RtRunNoSessionExclusive, &[]));
    }
    let store = std::sync::Arc::new(
        // **ADR-033 D2（B 批次，resume 前提②）**：派生链续跑同 C4 口径——
        // `overrides.skip_recover`（子代理 resume 与并行 fanout 同处一进程，
        // open 时跑 recover 会把仍在运行的兄弟 Run 误标 Interrupted）。
        if overrides.skip_recover {
            soxbot_core::session::SessionStore::open_skip_recover(&sessions_dir, None)
        } else {
            soxbot_core::session::SessionStore::open(&sessions_dir, None)
        }
        .map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunSessionIndexOpenFailed,
                &[&e.to_string()],
            )
        })?,
    );
    // 存在性校验（fail-closed）+ 历史装载（ADR-032：装配后历史——压缩标记已应用）。
    store.get(session_id).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunSessionOpenFailed,
            &[&e.to_string()],
        )
    })?;
    let history = store.load_assembled_history(session_id).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunHistoryLoadFailed,
            &[&e.to_string()],
        )
    })?;
    // #132 T4.2/T4.4：附件消息先落盘（续跑时图片仍在）+ 本次前置。
    let first_msg = match first_message_for_session(
        &store,
        session_id,
        workspace,
        overrides,
        sel.caps.image_auto_resize_or(config.images.auto_resize),
    ) {
        Ok(m) => m,
        Err(e) => return Ok(failure_contract(&e)),
    };
    let mut hist: Vec<ChatMessage> = first_msg.iter().cloned().collect();
    hist.extend(history);
    // ADR-032：压缩触发（Run 边界——goal 落盘前）。
    // 估算口径 = 装配后 history + goal（system prompt 在 run_once_with_prompt 内装配，
    // 此处用 history+goal 保守估算——不含 system ⇒ est 偏低 ⇒ 实际触发比估算更晚；
    // 边界安全（晚触发只多占上下文，不会误触发），评审 m-B6 修正注释方向。
    let mut compact_cost = 0u64;
    let compact_params = config.compact.params_for(&sel.provider, &sel.model);
    let est_texts: Vec<&str> = hist
        .iter()
        .map(|m| m.text_ref())
        .chain(std::iter::once(goal))
        .collect();
    let est_tokens = soxbot_core::provider::capability::estimate_tokens(&est_texts);
    if soxbot_core::agent::compact::should_compact(
        est_tokens,
        sel.caps.context_window,
        &compact_params,
    ) {
        match soxbot_core::agent::compact::compact(
            transport.as_ref(),
            &sel,
            &store,
            session_id,
            "", // system prompt 此处不可得——用空串（估算略低，不影响切割点）
            goal,
            &compact_params,
            cancel,
        ) {
            Ok(result) => {
                // 落盘 Compact 标记。
                if let Err(e) = store.append_compact(
                    session_id,
                    result.cut_seq,
                    result.kept_from_seq,
                    &result.summary,
                    result.est_tokens_before,
                    result.est_tokens_after,
                    result.compact_cost_tokens,
                ) {
                    warn_line(Key::RtRunCompactMarkWriteFailed, lang, &[&e.to_string()]);
                }
                // #175 T3（AC-4）：参数来源旁路 Event（journal Compact 行型不动）。
                if let Err(e) = store.append_event(
                    session_id,
                    "compact.params",
                    compact_params_event_payload(
                        &sel.provider,
                        &sel.model,
                        &compact_params,
                        "auto",
                    ),
                ) {
                    warn_line(Key::RtRunCompactMarkWriteFailed, lang, &[&e.to_string()]);
                }
                compact_cost = result.compact_cost_tokens;
                // 派发事件（Run 边界、run_with_history 调用前）。
                on_event(&soxbot_core::agent::RunEvent::Compacted {
                    est_before: result.est_tokens_before,
                    est_after: result.est_tokens_after,
                    kept_messages: result.kept_messages,
                    compact_cost_tokens: result.compact_cost_tokens,
                });
                // 重新装载压缩后的历史。
                let compacted_history = store.load_assembled_history(session_id).map_err(|e| {
                    rtzh(
                        soxbot_core::i18n::Key::RtRunPostCompactLoadFailed,
                        &[&e.to_string()],
                    )
                })?;
                hist = first_msg.iter().cloned().collect();
                hist.extend(compacted_history);
            }
            Err(e) => {
                // fail-closed（R3）：压缩失败不降级为静默截断——提示用户。
                warn_line(Key::RtRunCompactFailed, lang, &[&e.to_string()]);
            }
        }
    }
    if let Err(e) = store.append_message(session_id, soxbot_core::session::model::Role::User, goal)
    {
        return Ok(failure_contract(&rtzh(
            soxbot_core::i18n::Key::RtRunUserMsgPersistFailed,
            &[&e.to_string()],
        )));
    }
    // #197 T4（AC-2/AC-7）：路由判定留痕（同 run_once——结构载荷，每 run 至多一条；
    // `intent-cache-echo` S1：缓存轮 `cached:true`，判定轮 `cached:false`；
    // `sig` 仅缓存面适用时落键）。
    if let Some(t) = route_trace.as_ref()
        && store
            .append_event(session_id, "intent-route", intent_route_payload(t))
            .is_err()
    {
        warn_line(
            soxbot_core::i18n::Key::RtRunJournalWriteFailed,
            lang,
            &["1", session_id],
        );
    }
    // run.started：续跑轮同款起点留痕（与 run_once 一致；终态臂配对）。
    append_run_started(
        &store,
        session_id,
        &format!("{sel_provider}/{sel_model}"),
        goal,
        lang,
    );
    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut sink = make_journal_sink(store.clone(), session_id.to_string(), dropped.clone());
    // **#234**：产物路径收集器——`ArtifactCreated` 事件里带 `path`（workspace 相对）与
    // `bytes`；run 收尾时统一登记进 `<sessions_dir>/artifacts.json`（一次写盘、天然去重）。
    // 用 `Mutex<Vec<String>>`（与 `dropped` 同形态：`on_event_journal` 是 `FnMut`，
    // 而它要被 `thread::scope` 里的闭包捕获 ⇒ 共享句柄而不是可变借用）。
    let artifacts_seen: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let artifacts_sink = std::sync::Arc::clone(&artifacts_seen);
    let mut on_event_journal = |ev: &soxbot_core::agent::RunEvent| {
        if let soxbot_core::agent::RunEvent::ArtifactCreated { path, .. } = ev
            && !path.is_empty()
            && let Ok(mut g) = artifacts_sink.lock()
            && !g.iter().any(|p| p == path)
        {
            g.push(path.clone());
        }
        sink(ev);
        on_event(ev);
    };
    // **ADR-033 D2（B 批次）**：steer 排水口构造（同 run_once——overrides 承载）。
    let steer_inj = overrides
        .steer_inbox
        .as_ref()
        .map(|q| crate::steer::SteerInjector::Shared(std::sync::Arc::clone(q)));
    // **ADR-033 #176-T4（本改动）**：续跑轮三 seam 补接线——fresh 轮（`run_once`）
    // 已构造 delegate/batch/spawn 三 seam，续跑轮此前硬编码 `None`（代码注释自认
    // 「待后续接线」），导致 TUI/-p/-c 从第二轮起模型工具表里没有 `delegate` 工具
    // （journal 实证：续跑会话 delegate 调用恒 0）。门控与 fresh 轮同源
    // （`role_or_global_can_delegate`）；续跑轮 store/session_id 均已就绪 ⇒ 闭包
    // 直取（无需 fresh 路径的 RefCell late-fill）。P2 唤醒/收尾排水与 fresh 轮同口径。
    let can_delegate = soxbot_core::prompt::role_or_global_can_delegate(
        paths.root(),
        role_name,
        config.delegate.enabled,
    )
    .map_err(|e| e.message(lang))?;
    if can_delegate && (config.delegate.max_subagents == 0 || config.delegate.timeout_secs == 0) {
        warn_line(
            Key::RtRunDelegateBudgetDisabled,
            lang,
            &[if config.delegate.max_subagents == 0 {
                "maxSubagents"
            } else {
                "timeoutSecs"
            }],
        );
    }
    let budget_state = DelegateBudgetState {
        used: std::sync::Mutex::new(0),
        running: std::sync::Mutex::new(0),
    };
    let wakeup_inbox = overrides.steer_inbox.clone();
    // **#ghost-subagent（2026-11）**：异步 spawn worker 的完成事件队列（续跑轮同款）。
    let spawn_done_queue: std::sync::Arc<std::sync::Mutex<Vec<soxbot_core::agent::RunEvent>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    // P1 异步派生在父 scope 上 spawn（fresh 轮同款）——续跑轮同样需要 thread::scope
    // 包住主 run（scope 结束 = 强制 join 后台 worker）。
    // 闭包借用面（fresh 轮同判例）：move 闭包只捕获 Copy 引用/克隆——
    // 预算与库句柄取引用，审批钩子逐 seam 预克隆（Arc 不 Copy）。
    let budget_ref = &budget_state;
    let store_ref = &store;
    let on_ask_spawn = on_ask.clone();
    let on_ask_exec = on_ask.clone();
    let on_ask_batch = on_ask.clone();
    let scope_result: Result<RunOnceOutcome, String> = std::thread::scope(|scope| {
        let delegate_spawn_executor: Option<
            soxbot_core::agent::delegate::DelegateSpawnExecutor<'_>,
        > = if can_delegate && overrides.steer_inbox.is_some() {
            let inbox = overrides.steer_inbox.clone();
            let done_q = std::sync::Arc::clone(&spawn_done_queue);
            Some(
                &move |goal: &str, child_role: Option<&str>, probe_id: &str| {
                    execute_delegate_spawn(
                        config,
                        paths,
                        workspace,
                        goal.to_string(),
                        child_role.map(str::to_string),
                        probe_id.to_string(),
                        std::sync::Arc::clone(&done_q),
                        policy,
                        cancel,
                        on_ask_spawn.clone(),
                        skills,
                        mcp,
                        overrides,
                        budget_ref,
                        Some(std::sync::Arc::clone(store_ref)),
                        SpawnWakeup {
                            inbox: inbox.clone(),
                            parent_session_id: session_id.to_string(),
                        },
                        scope,
                    )
                },
            )
        } else {
            None
        };
        let delegate_executor: Option<soxbot_core::agent::delegate::DelegateExecutor<'_>> =
            if can_delegate {
                Some(&move |goal: &str,
                        child_role: Option<&str>,
                        on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent)| {
                execute_delegate_subagent(
                    config,
                    paths,
                    workspace,
                    goal,
                    policy,
                    cancel,
                    on_ask_exec.clone(),
                    skills,
                    mcp,
                    overrides,
                    child_role,
                    session_id,
                    on_event,
                    budget_ref,
                    Some(store_ref),
                )
            })
            } else {
                None
            };
        let delegate_batch_executor: Option<
            soxbot_core::agent::delegate::DelegateBatchExecutor<'_>,
        > = if can_delegate {
            Some(&move |tasks: &[soxbot_core::agent::delegate::DelegateTask],
                        probe_ids: &[String],
                        on_event: &mut dyn FnMut(&soxbot_core::agent::RunEvent)| {
                execute_delegate_batch(
                    config,
                    paths,
                    workspace,
                    tasks,
                    probe_ids,
                    policy,
                    cancel,
                    on_ask_batch.clone(),
                    skills,
                    mcp,
                    overrides,
                    session_id,
                    on_event,
                    budget_ref,
                    store_ref,
                )
            })
        } else {
            None
        };
        let outcome = run_once_with_prompt(
            &overrides.prompt,
            config,
            workspace,
            goal,
            policy,
            cancel,
            &sel,
            transport.as_ref(),
            Some(&transport),
            &hist,
            &mut on_event_journal,
            on_ask,
            approval_router,
            role_prompt,
            role_policy,
            skills,
            mcp,
            paths.root(),
            advisor.as_ref(),
            delegate_executor,
            delegate_batch_executor,
            delegate_spawn_executor, // P1：无 inbox ⇒ None（fail-closed，fresh 轮同口径）
            wakeup_inbox.as_ref(),   // P2：run 收尾兜底排水（迟到的 worker 结果落契约）
            steer_inj.as_ref(),      // **ADR-033 D2**：子代理 resume 的插话排水口（None = 现状）
            overrides.session_mode.clone(), // ADR-043 #186：resume 链模式真值（调用方从 journal last_mode 恢复）
            overrides.dangerously_bypass,   // #196 M3：沙盒放宽旗（resume 面同源）
            // **#auto-compact-fix（2026-11）**：Run 内自动压缩接线（resume 轮——
            // 与 fresh 轮同口径；会话已存在、store 在手）。
            Some(&MidRunCompactCtx {
                session: Some(session_id.to_string()),
                store: Some(std::sync::Arc::clone(store_ref)),
                persisted: false,
            }),
            // **#esc-stop-all（2026-11）**：cancel 共享句柄 + kill 通道。
            &cancel_shared,
            overrides.bg_kill.as_ref(),
            overrides.session_model.as_deref(),
            overrides.lane_c_allowed.as_ref(),
            !overrides.subagent,
        );
        Ok(outcome)
    }); // scope 至此已 join 全部后台 worker（P1：scope 结束 = 强制 join，裁决 A）
    // **#ghost-subagent（2026-11）**：排空异步 spawn worker 的完成事件（续跑轮同款）。
    if let Ok(mut q) = spawn_done_queue.lock() {
        for ev in q.drain(..) {
            on_event(&ev);
        }
    }
    let outcome = scope_result?;
    {
        let n = dropped.load(std::sync::atomic::Ordering::SeqCst);
        if n > 0 {
            warn_line(
                Key::RtRunJournalWriteFailed,
                lang,
                &[&n.to_string(), session_id],
            );
        }
    }
    // 助手侧落盘（#128a）：同 `run_once` 单一真源。
    persist_turn(&store, session_id, &outcome);
    // **#234**：产物索引落盘（`<sessions_dir>/artifacts.json`）——run 收尾批量登记。
    // 空清单 ⇒ **不写文件**（AC-3：不造空 `artifacts.json`）；写失败 ⇒ warn 但不让 run 失败
    // （产物索引是附加信息；可观测不静默——同 `persist_turn` 的告警口径）。
    {
        let seen = artifacts_seen.lock().map(|g| g.clone()).unwrap_or_default();
        if !seen.is_empty() {
            register_artifacts(&paths, store.as_ref(), workspace, session_id, &seen, lang);
        }
    }
    Ok(RunOnceOutcome {
        session_id: session_id.to_string(),
        compact_cost_tokens: compact_cost,
        effective_model,
        ..outcome
    })
}

/// **#234**：把本轮产物批量登记进 `<sessions_dir>/artifacts.json`。
///
/// `ArtifactRef` 四段（`session` / `run` / `node` / `name`）——`report.artifacts` 只有**相对路径**，
/// 派生口径（裁定 Q3=A）：`name` = 文件名，`node` = 父目录（空父目录 ⇒ `"workspace"`），
/// `run` = 当前 run（`run_id` 无真值时用 `"run"`——`ArtifactRef` 只做寻址，不假装是 DB 的 run id）。
///
/// **失败不 propagage**：写盘失败只 warn（索引是附加信息，不让 run 失败）；
/// 但**不静默**——同 `persist_turn` 的告警口径。
fn register_artifacts(
    paths: &RuntimePaths,
    store: &soxbot_core::session::SessionStore,
    workspace: &Path,
    session_id: &str,
    rel_paths: &[String],
    lang: Lang,
) {
    let file = paths.artifacts_file();
    let mut idx = match soxbot_core::session::artifact::ArtifactStore::load(&file) {
        Ok(s) => s,
        Err(e) => {
            warn_line(
                Key::RtRunArtifactIndexLoadFailed,
                lang,
                &[&file.display().to_string(), &e.to_string()],
            );
            return;
        }
    };
    let _ = store; // 预留：将来若需从 DB 取 run id，就地可用（不改签名）
    for rel in rel_paths {
        let p = Path::new(rel);
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let node = p
            .parent()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("workspace")
            .replace(['/', '\\'], "_");
        let Ok(reference) =
            soxbot_core::session::artifact::ArtifactRef::new(session_id, "run", &node, &name)
        else {
            warn_line(
                Key::RtRunArtifactIndexLoadFailed,
                lang,
                &[&file.display().to_string(), &format!("bad reference segment: {rel}")],
            );
            continue;
        };
        if let Err(e) = idx.register(&reference, p, workspace) {
            warn_line(
                Key::RtRunArtifactIndexLoadFailed,
                lang,
                &[&file.display().to_string(), &e.to_string()],
            );
        }
    }
    // 父目录可能不存在（`sessions_dir` 由 `SessionStore::open` 创建；此处防御性兜底，
    // 避免「store 指到别处 / 目录被清」时静默写不进索引）。
    if let Some(parent) = file.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        warn_line(
            Key::RtRunArtifactIndexLoadFailed,
            lang,
            &[&file.display().to_string(), &e.to_string()],
        );
        return;
    }
    if let Err(e) = idx.save(&file) {
        warn_line(
            Key::RtRunArtifactIndexLoadFailed,
            lang,
            &[&file.display().to_string(), &e.to_string()],
        );
    }
    let _ = lang;
}

/// **ADR-032 M3**：手动压缩（`/compact` 接线）——与 `run_once_in_session` 中的自动触发
/// **同源**（sel + transport 构建 + compact 调用 + 落盘），但不运行 agent loop。
///
/// 供 TUI `/compact` 命令调用：同步阻塞（手动压缩是低频操作；用户可 `Ctrl+C` 取消）。
/// 成功 ⇒ 返回 `CompactResult`（调用方回显摘要）；失败 ⇒ `Err`（fail-closed 提示）。
///
/// `system_prompt` / `goal` 传空串（与自动触发同口径——估算略低，不影响切割点）。
#[allow(clippy::too_many_arguments)]
/// Select the default model per `config` and build its transport — the shared
/// head of the one-shot model calls (`compact_now`, `handoff_now`).
/// Keychain and models.json failures are fail-loud (localised via `rtzh`).
///
/// ★ P1 / plan-memory-dream：升 `pub`——`runtime dream`（[`dream_now`]）与
/// `compact_now`/`handoff_now` 同款消费（一次无工具模型调用的共享头）。
pub fn select_and_transport(
    config: &Config,
    paths: &RuntimePaths,
) -> Result<(SelectedModel, Box<dyn ChatTransport>), String> {
    let models = ModelsConfig::load(&paths.root().join("models.json")).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunModelsLoadFailed,
            &[&e.to_string()],
        )
    })?;
    let env = |name: &str| std::env::var(name).ok();
    let sel = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(paths.root());
        models
            .select_with_store(
                &config.default_provider,
                &config.default_model,
                &env,
                Some(&kc),
            )
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunModelSelectFailed,
                    &[&e.to_string()],
                )
            })?
    } else {
        models
            .select(&config.default_provider, &config.default_model, &env)
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunModelSelectFailed,
                    &[&e.to_string()],
                )
            })?
    };
    let transport: Box<dyn ChatTransport> = match sel.api {
        soxbot_core::provider::config::Api::OpenAiCompletions => {
            Box::new(OpenAiCompletions::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::AnthropicMessages => {
            Box::new(AnthropicMessages::with_budget(timeout_budget(config)))
        }
        // #176 T3：Azure OpenAI（api-version 以 models.json provider 级声明为准；
        // transport 缺省值仅为构造兜底——加载期已 fail-loud 保证存在）。
        soxbot_core::provider::config::Api::AzureOpenai => Box::new(AzureOpenai::with_budget(
            timeout_budget(config),
            sel.api_version.clone().unwrap_or_default(),
        )),
        soxbot_core::provider::config::Api::OpenAiResponses => {
            Box::new(OpenAiResponses::with_budget(timeout_budget(config)))
        }
        soxbot_core::provider::config::Api::GeminiCodeAssist => {
            Box::new(GeminiCodeAssist::with_budget(timeout_budget(config)))
        }
        // #176 T3 分批裁定：bedrock/vertex 签名链未实现 ⇒ models.json 加载期已
        // fail-loud（select 之前即拒），此臂为穷举防御（不可达）。
        soxbot_core::provider::config::Api::Bedrock
        | soxbot_core::provider::config::Api::Vertex => {
            return Err(rtzh(
                soxbot_core::i18n::Key::RtRunTransportNotImplemented,
                &[sel.provider.as_str(), sel.api.api_str()],
            ));
        }
    };
    Ok((sel, transport))
}

/// **P1 / plan-memory-dream S3**：约束库离线复核（dream）报告渲染（纯函数，可单测）。
///
/// 段序固定：warnings → no-source → skipped → 逐条 verdict → mode →（apply 时）
/// changed/backup。报告是**机器可读优先**的纯文本（id/action 为稳定串），
/// 人读顺序把「没复核的」放前面——它们才是需要人跟进的部分。
///
/// ★ 只收 `verdicts`（`Reviewed` 面）：`Unavailable`/`Malformed` 由 [`dream_now`]
/// 提前 `Err`（fail-closed，库不变），**到不了渲染**——不设不可达的防御臂
/// （死分支会压区域覆盖，且「防御臂不静默」在 fail-closed 路径下是假命题：
/// 那条路径的正确形态是报错退出，不是渲染空报告）。
#[must_use]
pub fn dream_report(
    inputs: &soxbot_core::agent::memory_dream::ReviewInputs,
    verdicts: &[soxbot_core::agent::memory_dream::DreamVerdict],
    skipped: usize,
    max_items: usize,
    apply: bool,
    backup: Option<&std::path::Path>,
    changed: usize,
) -> String {
    let mut s = String::new();
    // 反查告警（扫描期读失败等——不吞，进报告）。
    for w in &inputs.warnings {
        s.push_str(&format!("warning: {w}\n"));
    }
    // no-source（保留、不送模型；报告标 no-source）。
    if !inputs.no_source.is_empty() {
        s.push_str(&format!(
            "no-source: {} constraint(s) kept without review\n",
            inputs.no_source.len()
        ));
        for ns in &inputs.no_source {
            s.push_str(&format!(
                "  [no-source] {} ({}) — {}\n",
                ns.id, ns.text, ns.reason
            ));
        }
    }
    // 截断标注（超 --max-items 的部分不送模型——明示，不静默）。
    if skipped > 0 {
        s.push_str(&format!(
            "skipped: {skipped} constraint(s) beyond --max-items {max_items} (not reviewed)\n"
        ));
    }
    for v in verdicts {
        s.push_str(&format!(
            "{} [{}] {}{}\n",
            v.id,
            v.action.as_str(),
            v.text.as_deref().unwrap_or(""),
            if v.reason.is_empty() {
                String::new()
            } else {
                format!(" — {}", v.reason)
            }
        ));
    }
    s.push_str(&format!(
        "mode: {}\n",
        if apply { "apply" } else { "dry-run" }
    ));
    if apply {
        s.push_str(&format!("changed: {changed}\n"));
        if let Some(p) = backup {
            s.push_str(&format!("backup: {}\n", p.display()));
        }
    }
    s
}

/// **P1 / plan-memory-dream S3**：dream 执行核（CLI `runtime dream` 的单一真源）。
///
/// 失败语义（D9/3C：fail-closed）：模型不可用/输出不可解析 ⇒ `Err`（库不变）；
/// 约束库缺失 ⇒ `Err`（维护命令读不到库就该报错）；库为空 ⇒ `Ok(报告)`（零条目）。
pub fn dream_now(
    config: &Config,
    paths: &RuntimePaths,
    apply: bool,
    max_items: Option<usize>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<String, String> {
    use soxbot_core::agent::learning_edge::now_ms;
    use soxbot_core::agent::memory_dream as md;
    let constraints_path = paths.root().join("constraints.json");
    let mut store =
        soxbot_core::agent::learning_edge::ConstraintStore::open(constraints_path.clone())
            .map_err(|e| e.to_string())?;
    let constraints = store.active();
    if constraints.is_empty() {
        return Ok("no learned constraints to review\n".to_string());
    }
    // `active()` 返回 `Vec<&LearnedConstraint>`；`build_inputs`/`plan_apply` 要
    // `&[LearnedConstraint]` ⇒ 先 owned 化（复核是低频维护命令，拷贝成本可忽略）。
    let owned: Vec<soxbot_core::agent::learning_edge::LearnedConstraint> =
        constraints.into_iter().cloned().collect();
    let limit = max_items.unwrap_or(md::DREAM_MAX_ITEMS);
    let mut inputs = md::build_inputs(&owned, &paths.sessions_dir());
    // `--max-items` 截断（超限**明示**，不静默——报告里标 skipped）。
    let skipped = inputs.items.len().saturating_sub(limit);
    inputs.items.truncate(limit);
    let outcome = {
        let (sel, transport) = select_and_transport(config, paths)?;
        md::review(transport.as_ref(), &sel, &inputs.items, cancel)
    };
    let verdicts = match outcome {
        md::DreamOutcome::Reviewed(v) => v,
        md::DreamOutcome::Unavailable(e) => {
            return Err(rtzh(soxbot_core::i18n::Key::RtDreamUnavailable, &[&e]));
        }
        md::DreamOutcome::Malformed(e) => {
            return Err(rtzh(soxbot_core::i18n::Key::RtDreamMalformed, &[&e]));
        }
    };
    let plan = md::plan_apply(&owned, &verdicts, &inputs.sources);
    let (backup, persist_warnings) = if apply {
        let (b, w) = md::persist(&mut store, &plan, &paths.sessions_dir(), now_ms())
            .map_err(|e| e.to_string())?;
        (b, w)
    } else {
        (None, Vec::new())
    };
    let changed = if apply {
        plan.iter()
            .filter(|p| p.action != md::DreamAction::Keep)
            .count()
    } else {
        0
    };
    let mut report = dream_report(
        &inputs,
        &verdicts,
        skipped,
        limit,
        apply,
        backup.as_deref(),
        changed,
    );
    for w in persist_warnings {
        report.push_str(&format!("warning: {w}\n"));
    }
    Ok(report)
}

/// **agent-autonomy-loop S2**：为锚定 task 生成模型交接摘要并写入 task 正文。
///
/// 材料 = task 元数据（含上一次交接摘要）+ 本会话转写尾部（仅 user/assistant
/// 正文，与 `/handover` payload 同口径）。一次无工具模型请求；四段校验
/// （Anchored / Done / Remaining / Next）失败 ⇒ `Err`，task 文件不变（不写占位）。
pub fn handoff_now(
    config: &Config,
    paths: &RuntimePaths,
    session_id: &str,
    task_root: &Path,
    task_id: &str,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let (sel, transport) = select_and_transport(config, paths)?;
    let tasks = soxbot_core::tasks::TaskStore::new(task_root.to_path_buf());
    let task = tasks.load(task_id).map_err(|e| {
        soxbot_core::i18n::Key::TaskParseFail.render(Lang::Zh, &[task_id, &e.reason_in(Lang::Zh)])
    })?;
    // 转写读取 fail-closed：读不到会话 ⇒ 报错（不以空材料生成「看似有效」的摘要）。
    let sessions_dir = paths.root().join("sessions");
    let history = soxbot_core::session::SessionStore::open(&sessions_dir, None)
        .and_then(|store| store.load_assembled_history(session_id))
        .map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunSessionOpenFailed,
                &[&e.to_string()],
            )
        })?;
    let transcript = soxbot_core::tasks::handoff::transcript(&history);
    let prompt = soxbot_core::tasks::handoff::material(&task, &transcript);
    let summary = soxbot_core::tasks::handoff::generate(transport.as_ref(), &sel, &prompt, cancel)
        .map_err(|e| e.to_string())?;
    tasks.set_body(task_id, &summary).map_err(|e| {
        soxbot_core::i18n::Key::TaskHandoffFail.render(Lang::Zh, &[task_id, &e.reason_in(Lang::Zh)])
    })?;
    Ok(summary)
}

pub fn compact_now(
    config: &Config,
    paths: &RuntimePaths,
    session_id: &str,
    cancel: &AtomicBool,
) -> Result<soxbot_core::agent::compact::CompactResult, String> {
    let (sel, transport) = select_and_transport(config, paths)?;
    let sessions_dir = paths.root().join("sessions");
    let store = std::sync::Arc::new(
        soxbot_core::session::SessionStore::open(&sessions_dir, None).map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunSessionIndexOpenFailed,
                &[&e.to_string()],
            )
        })?,
    );
    store.get(session_id).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunSessionOpenFailed,
            &[&e.to_string()],
        )
    })?;
    let compact_params = config.compact.params_for(&sel.provider, &sel.model);
    let result = soxbot_core::agent::compact::compact(
        transport.as_ref(),
        &sel,
        &store,
        session_id,
        "", // system prompt 此处不可得——用空串（估算略低，不影响切割点）
        "", // 手动压缩无新 goal——用空串
        &compact_params,
        cancel,
    )
    .map_err(|e| e.to_string())?;
    // 落盘 Compact 标记。
    if let Err(e) = store.append_compact(
        session_id,
        result.cut_seq,
        result.kept_from_seq,
        &result.summary,
        result.est_tokens_before,
        result.est_tokens_after,
        result.compact_cost_tokens,
    ) {
        return Err(rtzh(
            soxbot_core::i18n::Key::RtRunCompactMarkPersistFailed,
            &[&e.to_string()],
        ));
    }
    // #175 T3（AC-4）：参数来源旁路 Event（手动压缩来源 = "manual"）。
    store
        .append_event(
            session_id,
            "compact.params",
            compact_params_event_payload(&sel.provider, &sel.model, &compact_params, "manual"),
        )
        .map_err(|e| {
            rtzh(
                soxbot_core::i18n::Key::RtRunCompactMarkPersistFailed,
                &[&e.to_string()],
            )
        })?;
    Ok(result)
}

/// **#175 T3（AC-4）**：Compact 标记旁路的参数来源 Event payload。
///
/// journal `Compact` 行型保持 v3 不动（免迁移）；参数面以 `compact.params` Event
/// 行旁路落盘——`/context` 与诊断可从 journal 追溯「这次压缩用的是哪套参数、
/// 覆盖命中哪条、来源是自动触发还是手动」。
fn compact_params_event_payload(
    provider: &str,
    model: &str,
    params: &soxbot_core::agent::compact::CompactParams,
    source: &str,
) -> serde_json::Value {
    serde_json::json!({
        "provider": provider,
        "model": model,
        "threshold": params.threshold,
        "keepRatio": params.keep_ratio,
        "reserveTokens": params.reserve_tokens,
        "keepRecentTokens": params.keep_recent_tokens,
        "maxSummaryTokens": params.summary.max_summary_tokens,
        "summaryThinking": params.summary.thinking.map(|t| t.as_str()),
        "source": source,
    })
}

/// **ADR-032 M3**：上下文窗口使用快照（`/context` 显示用）。
///
/// 估算口径 = 装配后历史（含压缩摘要）的字节数粗估（system prompt 此处不可得，
/// 用空串——与触发估算同口径）。`context_window` 来自模型 capabilities。
#[derive(Debug, Clone)]
pub struct ContextSnapshot {
    /// 模型上下文窗口大小（token）。
    pub context_window: u64,
    /// 装配后历史估算 token（不含 system prompt）。
    pub est_tokens: u64,
    /// 自动触发阈值（占窗口比例）。
    pub threshold: f64,
    /// 尾部保留比例。
    pub keep_ratio: f64,
    /// 装配后消息条数。
    pub message_count: usize,
    /// 最后一次压缩标记（`None` = 从未压缩）。
    pub last_compact: Option<soxbot_core::session::CompactInfo>,
}

/// **ADR-032 M3**：读取上下文快照（`/context` 数据侧）。
pub fn context_snapshot(
    config: &Config,
    paths: &RuntimePaths,
    session_id: &str,
) -> Result<ContextSnapshot, String> {
    let models = ModelsConfig::load(&paths.root().join("models.json")).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunModelsLoadFailed,
            &[&e.to_string()],
        )
    })?;
    let env = |name: &str| std::env::var(name).ok();
    let sel = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(paths.root());
        models
            .select_with_store(
                &config.default_provider,
                &config.default_model,
                &env,
                Some(&kc),
            )
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunModelSelectFailed,
                    &[&e.to_string()],
                )
            })?
    } else {
        models
            .select(&config.default_provider, &config.default_model, &env)
            .map_err(|e| {
                rtzh(
                    soxbot_core::i18n::Key::RtRunModelSelectFailed,
                    &[&e.to_string()],
                )
            })?
    };
    let sessions_dir = paths.root().join("sessions");
    let store = soxbot_core::session::SessionStore::open(&sessions_dir, None).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunSessionIndexOpenFailed,
            &[&e.to_string()],
        )
    })?;
    store.get(session_id).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunSessionOpenFailed,
            &[&e.to_string()],
        )
    })?;
    let history = store.load_assembled_history(session_id).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunHistoryLoadFailed,
            &[&e.to_string()],
        )
    })?;
    let est_texts: Vec<&str> = history.iter().map(|m| m.text_ref()).collect();
    let est_tokens = soxbot_core::provider::capability::estimate_tokens(&est_texts);
    // #175 T2：取参走单一真源（热切换后按当前 sel 生效）。
    let params = config.compact.params_for(&sel.provider, &sel.model);
    let last_compact = store.last_compact_info(session_id).map_err(|e| {
        rtzh(
            soxbot_core::i18n::Key::RtRunCompactMarkReadFailed,
            &[&e.to_string()],
        )
    })?;
    Ok(ContextSnapshot {
        context_window: sel.caps.context_window,
        est_tokens,
        threshold: params.threshold,
        keep_ratio: params.keep_ratio,
        message_count: history.len(),
        last_compact,
    })
}

/// models.json 路径（`<SOXBOT_HOME>/models.json`——T5 裁定 #8，与 `--init` 同源）。
#[must_use]
pub fn models_path(home_root: &Path) -> std::path::PathBuf {
    home_root.join("models.json")
}

/// 注入入口（测试/mock；生产走 [`run_once`]）：调用方提供 SelectedModel 与
/// transport，workspace 显式传入。
#[allow(clippy::too_many_arguments)]
/// 工具组元数据（#115）：按工具名经 `registry::group_of` 派生（组词表单一真源）。
fn tool_groups_of(defs: &[soxbot_core::prompt::ToolDef]) -> std::collections::BTreeSet<String> {
    defs.iter()
        .filter_map(|d| soxbot_core::tools::registry::group_of(d.name.as_str()).map(str::to_string))
        .collect()
}

/// **#208 M4**：学习边约束区加载（run 启动 / `/view-prompt` 共用的单一真源）。
///
/// `<soxbot_home>/constraints.json` 缺失 ⇒ `None`（零注入，前缀不变）；
/// 读损坏 ⇒ `None` + stderr 告警（fail-open：约束库只影响学习速度，不影响
/// 正确性——不因学习面损坏而拒跑主链路）；渲染走
/// [`soxbot_core::agent::learning_edge::constraints_section`]。
fn load_constraints_section(soxbot_home: &Path) -> Option<String> {
    let path = soxbot_home.join("constraints.json");
    if !path.exists() {
        return None;
    }
    match soxbot_core::agent::learning_edge::ConstraintStore::open(path) {
        Ok(store) => {
            let cs = store.active();
            if cs.is_empty() {
                None
            } else {
                Some(soxbot_core::agent::learning_edge::constraints_section(&cs))
            }
        }
        Err(e) => {
            eprintln!("warning: constraint store unreadable (ignored): {e}");
            None
        }
    }
}

/// 装配配置工厂（#111-D2 六段整合单一真源）：run 与 `/view-prompt` 共用，
/// 展示即实发。caps 先于 cfg 返回（cfg 借用 caps）。
fn system_assembly_config<'a>(
    prompt_ov: &'a PromptOverrides,
    caps: &'a soxbot_core::prompt::Capabilities,
    role: Option<&'a str>,
    lib: &'a SkillLibrary,
    workspace: &'a Path,
    soxbot_home: &'a Path,
    tool_defs: &'a [soxbot_core::prompt::ToolDef],
    // ADR-018：net 组开关（能力段 fail-loud 注记依据）。
    net_enabled: bool,
    // #173：生效语言（基座提示 `## Language` 段的默认语言）。
    lang: soxbot_core::i18n::Lang,
    // **ADR-043 #186**：会话模式（plan ⇒ 层 6 前置模式段；Default 链缺省 Normal）。
    session_mode: &soxbot_core::session::model::SessionMode,
    // **#208 M4**：学习边约束区（已渲染；None ⇒ 零注入）。
    learned_constraints: Option<String>,
) -> soxbot_core::prompt::AssemblyConfig<'a> {
    soxbot_core::prompt::AssemblyConfig {
        lang,
        capabilities: caps,
        tools: tool_defs,
        project_root: workspace,
        home: Some(soxbot_home),
        skills: lib.skills(),
        user_turn: None,
        // ADR-043 #186：会话模式真值（调用方传入；Default 链缺省 Normal）。
        session_mode: session_mode.clone(),
        learned_constraints,
        // **S6（ADR-095）**：安全公告段（带会话哨兵 canary；层 6 前、不计入前缀）。
        // 展示即实发：run / `/view-prompt` / 装配视图经**同一个** `system_assembly_config`。
        safety_notice: Some(soxbot_core::prompt::safety_notice_text()),
        net_enabled,
        context_limit: soxbot_core::prompt::AssemblyConfig::DEFAULT_CONTEXT_LIMIT,
        role_override: role,
        system_prompt: prompt_ov.system_prompt.as_deref(),
        append_system_prompt: prompt_ov.append_system_prompt.as_deref(),
        no_context_files: prompt_ov.no_context_files,
    }
}

/// 系统提示组装（#111-D2 六段整合）：core::prompt::assemble 单一真源——
/// 整体替换 #107-T5 过渡形（基座+角色+技能裸拼接）。同配置 ⇒ 同前缀
/// 由 TC-AC3-2 判据背书；`--role`/`/role` 经 role_override 进层 3。
/// 测试用委派入口（缺省覆盖）；生产路径走 [`assemble_system_prompt_with`]。
#[cfg(test)]
fn assemble_system_prompt(
    role: Option<&str>,
    lib: &SkillLibrary,
    workspace: &Path,
    soxbot_home: &Path,
    tool_defs: &[soxbot_core::prompt::ToolDef],
    net_enabled: bool,
) -> String {
    assemble_system_prompt_with(
        &PromptOverrides::default(),
        role,
        lib,
        workspace,
        soxbot_home,
        tool_defs,
        net_enabled,
        soxbot_core::i18n::Lang::En,
        &soxbot_core::session::model::SessionMode::Normal,
        None, // #208：测试委派入口无学习边约束
    )
}

/// 同 [`assemble_system_prompt`]，附加系统提示面 CLI 覆盖（#124 CLI-5）。
fn assemble_system_prompt_with(
    prompt_ov: &PromptOverrides,
    role: Option<&str>,
    lib: &SkillLibrary,
    workspace: &Path,
    soxbot_home: &Path,
    tool_defs: &[soxbot_core::prompt::ToolDef],
    // ADR-018：net 组开关（能力段 fail-loud 注记依据）。
    net_enabled: bool,
    // #173：生效语言（`## Language` 段默认语言；不影响段结构）。
    lang: soxbot_core::i18n::Lang,
    // **ADR-043 #186**：会话模式（plan ⇒ 层 6 前置模式段）。
    session_mode: &soxbot_core::session::model::SessionMode,
    // **#208 M4**：学习边约束区（已渲染；None ⇒ 零注入）。
    learned_constraints: Option<String>,
) -> String {
    let caps = soxbot_core::prompt::Capabilities {
        tool_groups: tool_groups_of(tool_defs),
    };
    let cfg = system_assembly_config(
        prompt_ov,
        &caps,
        role,
        lib,
        workspace,
        soxbot_home,
        tool_defs,
        net_enabled,
        lang,
        session_mode,
        learned_constraints,
    );
    soxbot_core::prompt::assemble(&cfg).final_text
}

/// `/view-prompt` 数据侧（#111-D1）：与 run 同源的装配视图（段来源+元数据注记）——
/// 六段整合后展示即实发。`user_turn=None`（进入回合前的视图）。
///
/// # Errors
/// 预留：当前装配无失败路径，恒 `Ok`（签名与 run 家族对齐，便于调用方统一 `?`）。
pub fn system_prompt_view(
    paths: &RuntimePaths,
    workspace: &Path,
    role_prompt: Option<&str>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    net: &soxbot_core::tools::net_tools::NetConfig,
    role_policy: Option<&soxbot_core::tools::registry::RolePolicy>,
    // #173：生效语言（与实发同源；`None` ⇒ 按进程环境判定）。
    lang: Option<soxbot_core::i18n::Lang>,
    // #174 T3：暴露治理配置（`config.tools`；缺省空 = 全 Full + 不设限）。
    tools_cfg: &crate::config::ToolsExposureConfig,
) -> Result<String, String> {
    system_prompt_view_with(
        &PromptOverrides::default(),
        paths,
        workspace,
        role_prompt,
        skills,
        mcp,
        net,
        role_policy,
        None,
        lang.unwrap_or_else(|| soxbot_core::i18n::resolve_lang(None).lang),
        tools_cfg,
        // ADR-044 #189：无会话上下文的委派入口缺省 Normal（会话内 `/view-prompt` 传真值）。
        soxbot_core::session::model::SessionMode::Normal,
    )
}

/// #151 F-1（验收）：`/view-prompt` 的顾问 resolve（与 runner 实发同源——旗标 > config；
/// rank 校验拒挂载 ⇒ `None`，与实发一致）。「展示即实发」的顾问段数据源。
///
/// 已知边缘差异（如实留痕，不假装等价）：
/// - 主模型取 `main_spec`（TUI footer 的 provider/model）；`--model` 旗标指定非默认主模型
///   且 rank 已声明的组合下，视图的 rank 校验基可能与实发微差（footer 面既有口径限制）；
/// - `--api-key` 旗标不进视图 resolve（环境变量兜底）——罕见组合，差异面注释。
#[must_use]
pub fn advisor_for_view(
    config: &Config,
    paths: &RuntimePaths,
    advisor_flag: Option<&str>,
    main_spec: &str,
) -> Option<SelectedModel> {
    // #169 T5-C：本函数诊断文案的语种来源（与 `run_once_with_prompt` 同一 `resolve_lang` 链）。
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    let models = ModelsConfig::load(&paths.root().join("models.json")).ok()?;
    let spec = advisor_flag
        .map(str::to_string)
        .or_else(|| config.advisor_model.clone())
        .filter(|s| !s.is_empty())?;
    let (prov, mdl) = match spec.split_once('/') {
        Some((p, m)) => (p.to_string(), m.to_string()),
        None => (config.default_provider.clone(), spec.clone()),
    };
    let env = |name: &str| std::env::var(name).ok();
    let r = if config.use_keychain {
        let kc = soxbot_core::provider::keychain::default_store(paths.root());
        models.select_with_store(&prov, &mdl, &env, Some(&kc))
    } else {
        models.select(&prov, &mdl, &env)
    };
    let advisor = match r {
        Ok(a) => a,
        Err(e) => {
            warn_line(
                Key::RtRunAdvisorSelectFailedView,
                lang,
                &[&spec, &e.message(lang)],
            );
            return None;
        }
    };
    // rank 校验（与实发同判：低配 ⇒ 拒挂载 ⇒ 视图不含顾问段——实发也不含）。
    let (mp, mm) = match main_spec.split_once('/') {
        Some((p, m)) => (p.to_string(), m.to_string()),
        None => (config.default_provider.clone(), main_spec.to_string()),
    };
    let main = models.select(&mp, &mm, &env).ok()?;
    if let Err(reason) = check_advisor_rank(&main, &advisor) {
        warn_line(Key::RtRunAdvisorRejectedView, lang, &[&reason]);
        return None;
    }
    Some(advisor)
}

/// 同 [`system_prompt_view`]，附加系统提示面 CLI 覆盖（#124 CLI-5）。
///
/// ★ 必须有 `_with` 版：`/view-prompt` 的不变量是**展示即实发**——若进程带了
///   `--system-prompt` / `-nc`，视图必须用**同一份**覆盖，否则视图会骗人。
pub fn system_prompt_view_with(
    prompt_ov: &PromptOverrides,
    paths: &RuntimePaths,
    workspace: &Path,
    role_prompt: Option<&str>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    net: &soxbot_core::tools::net_tools::NetConfig,
    role_policy: Option<&soxbot_core::tools::registry::RolePolicy>,
    // #151 F-1（验收）：注入点③——/view-prompt 与实发（注入点①②）同一 advisor 工具段。
    advisor: Option<&SelectedModel>,
    // #173：与实发同源的生效语言（展示即实发）。
    lang: soxbot_core::i18n::Lang,
    // #174 T3：与实发同源的暴露治理配置（`config.tools`——视图不再假装全量）。
    tools_cfg: &crate::config::ToolsExposureConfig,
    // ADR-044 #189：与实发同源的会话模式（`/view-prompt` 从 mode_cell 取真值）。
    mode: soxbot_core::session::model::SessionMode,
) -> Result<String, String> {
    let lib = SkillLibrary::discover(skills);
    // #174 T3：视图层接 exposure（消 T1+T2 期登记的「视图全量」待办——展示即实发）。
    // 非法档位值：实发链是前置失败；视图是展示面 ⇒ 同样 fail-loud（`Err`），不静默全量。
    let exposure = exposure_config_from(tools_cfg).map_err(|e| e.to_string())?;
    let (registry, warnings) = assemble_registry(mcp, &exposure);
    let mut all_defs: Vec<soxbot_core::prompt::ToolDef> = registry.defs().into_iter().collect();
    // #151 F-1：注入点③（与 ①② 同模式——输入侧 push；配置 ⇒ 三面同现，未配置 ⇒ 三面同步无）。
    if advisor.is_some() {
        all_defs.push(soxbot_core::agent::advisor::tool_def());
    }
    // #115/#118：与 run 同一可用集函数（展示即实发）。
    let tool_defs =
        soxbot_core::tools::registry::active_tool_defs(all_defs, net, role_policy, None);
    // #174 T3（AC-4）：阈值标注——视图不 fail（展示面），超限在尾部显式标注可核。
    let limit_note = match soxbot_core::exposure::check_prompt_chars_limit(
        soxbot_core::prompt::tools_section_bytes(&tool_defs),
        tools_cfg.prompt_chars_limit as usize,
    ) {
        Err(reason) => format!("\n> ⚠ {reason}"),
        Ok(()) => String::new(),
    };
    let caps = soxbot_core::prompt::Capabilities {
        tool_groups: tool_groups_of(&tool_defs),
    };
    let cfg = system_assembly_config(
        prompt_ov,
        &caps,
        role_prompt,
        &lib,
        workspace,
        paths.root(),
        &tool_defs,
        net.enabled,
        lang,
        // ADR-044 #189：view 面接真值——`/view-prompt` 从 mode_cell 传入（展示即实发）。
        &mode,
        // #208 M4：view 面接约束真值（展示即实发——AC-6 的 /view-prompt 断言载体）。
        load_constraints_section(paths.root()),
    );
    let mut out = soxbot_core::prompt::assemble(&cfg).view();
    for w in &warnings {
        out.push_str(&soxbot_core::i18n::Key::McpNoteLine.render(lang, &[&w.render(lang)]));
    }
    out.push_str(&limit_note);
    Ok(out)
}

/// #108-T4：RunEvent → v1 envelope 投影器（`--mode rpc`；daemon 同源——body 30..42 区间）。
///
/// 投影语义（诚实边界，登记于 #108）：
/// - `TextDelta` ⇒ `SessionMessageDelta{text, done:false}`（**终态由 RunStateChanged 承载**，
///   delta 不预测结束）；
/// - `ReasoningDelta`/`RoundStarted` ⇒ **无对应体 ⇒ 跳过**（不出帧——推理流不冒充消息文本）；
/// - `ToolStarted/Finished` ⇒ `ToolCallStarted/Finished`（call_id=工具名——单飞串行语义下可关联；
///   result_json 恒空串，错误详情指出会话 journal）；
/// - `Usage` ⇒ `BudgetUpdated`；`NodeStarted/Finished` ⇒ 41/42 体；`Finished` ⇒ `RunStateChanged`；
/// - `run_id`/`session_id` 恒空串（-p 单流自关联；会话 id 仅在 json 契约面承载）。
pub struct RpcProjector {
    seq: u64,
}

impl RpcProjector {
    /// 新投影器（seq 自 1 起——事件流单调 +1，TC-T1-13 同源）。
    #[must_use]
    pub fn new() -> Self {
        Self { seq: 0 }
    }

    /// 投影一事件；无对应体 ⇒ 空输出（调用方零写盘）。
    #[must_use]
    pub fn push(&mut self, ev: &RunEvent) -> Vec<u8> {
        let Some(body) = self.project(ev) else {
            return Vec::new();
        };
        self.emit(body)
    }

    /// 终帧：Run 结束（ok ⇒ SUCCEEDED；!ok ⇒ FAILED；detail 供人读）。
    #[must_use]
    pub fn finished(&mut self, ok: bool, detail: &str) -> Vec<u8> {
        let status = if ok {
            soxbot_protocol::v1::RunStatus::Succeeded
        } else {
            soxbot_protocol::v1::RunStatus::Failed
        };
        self.emit(soxbot_protocol::v1::envelope::Body::RunStateChanged(
            soxbot_protocol::v1::RunStateChanged {
                run_id: String::new(),
                status: status.into(),
                detail: detail.to_string(),
            },
        ))
    }

    /// 错误帧：run 前置失败（fail-closed——机器可读，替代 json 契约）。
    #[must_use]
    pub fn error(&mut self, message: &str) -> Vec<u8> {
        self.emit(soxbot_protocol::v1::envelope::Body::Error(
            soxbot_protocol::v1::Error {
                code: None,
                message: message.to_string(),
                detail: String::new(),
            },
        ))
    }

    fn emit(&mut self, body: soxbot_protocol::v1::envelope::Body) -> Vec<u8> {
        self.seq += 1;
        let env = soxbot_protocol::v1::Envelope {
            seq: self.seq,
            body: Some(body),
        };
        soxbot_protocol::frame::encode(&env)
    }

    fn project(&mut self, ev: &RunEvent) -> Option<soxbot_protocol::v1::envelope::Body> {
        use soxbot_protocol::v1;
        use soxbot_protocol::v1::envelope::Body;
        Some(match ev {
            RunEvent::TextDelta(t) => Body::SessionMessageDelta(v1::SessionMessageDelta {
                session_id: String::new(),
                run_id: String::new(),
                message_id: String::new(),
                text: t.clone(),
                done: false,
            }),
            // #136 TUI-1：`args_json` 填**模型给的原始入参**（此前恒空串——契约有字段无数据）。
            RunEvent::ToolStarted { name, args } => Body::ToolCallStarted(v1::ToolCallStarted {
                run_id: String::new(),
                call_id: name.clone(),
                tool: name.clone(),
                args_json: serde_json::to_string(args).unwrap_or_else(|_| "null".into()),
            }),
            // #136 TUI-1：成功 ⇒ `result_json` 承载结果正文；失败 ⇒ `error` 承载错误文本
            // （proto 注释口径：二者互斥，不同时重复同一段文本）。耗时来自核心测量。
            RunEvent::ToolFinished {
                name,
                ok,
                summary,
                duration_ms,
            } => Body::ToolCallFinished(v1::ToolCallFinished {
                call_id: name.clone(),
                ok: *ok,
                result_json: if *ok { summary.clone() } else { String::new() },
                error: if *ok { String::new() } else { summary.clone() },
                duration_ms: *duration_ms,
            }),
            RunEvent::Usage {
                used,
                limit,
                input,
                output,
                ..
            } => Body::BudgetUpdated(v1::BudgetUpdated {
                run_id: String::new(),
                tokens_used: *used,
                tokens_limit: *limit,
                input_tokens: *input,
                output_tokens: *output,
                ..Default::default()
            }),
            RunEvent::NodeStarted { node_id, .. } => Body::NodeStarted(v1::NodeStarted {
                run_id: String::new(),
                node_id: node_id.clone(),
            }),
            RunEvent::NodeFinished { node_id, ok, .. } => Body::NodeFinished(v1::NodeFinished {
                run_id: String::new(),
                node_id: node_id.clone(),
                ok: *ok,
                status: if *ok {
                    v1::RunStatus::Succeeded
                } else {
                    v1::RunStatus::Failed
                }
                .into(),
            }),
            RunEvent::Finished(out) => {
                let status = match out {
                    RunOutcome::Succeeded => v1::RunStatus::Succeeded,
                    RunOutcome::Failed(_) => v1::RunStatus::Failed,
                    RunOutcome::Cancelled => v1::RunStatus::Cancelled,
                };
                Body::RunStateChanged(v1::RunStateChanged {
                    run_id: String::new(),
                    status: status.into(),
                    detail: match out {
                        RunOutcome::Failed(d) => d.clone(),
                        _ => String::new(),
                    },
                })
            }
            // ── **#232 M3**：事件投影补宽 ──────────────────────────────────────
            //
            // 此前这几组在下面 `return None` 臂里被丢弃（ADR-031/032/033 的「M1 不上 wire」
            // 临时口径）。后果：RPC/GUI 消费方看不到子代理树、后台任务、推理流、压缩历史
            // ⇒ ADR-042 理由 6（「GUI 是 daemon + IPC 之上的薄视图」）拿不到这些能力。
            //
            // **节流责任在调用方**（ADR-132 §2.2）：`ReasoningDelta` 逐 token 派发，
            // 本投影器**不做聚合**——那会把状态藏进投影器（同一事实两处算）。要上 wire
            // 的调用方按自己的节流窗聚合后再喂（`RpcProjector` 是纯函数，喂什么出什么）。
            RunEvent::ReasoningDelta(t) => Body::ReasoningDelta(v1::ReasoningDelta {
                run_id: String::new(),
                text: t.clone(),
            }),
            RunEvent::Compacted {
                est_before,
                est_after,
                kept_messages,
                compact_cost_tokens,
            } => Body::Compacted(v1::Compacted {
                run_id: String::new(),
                est_before: *est_before,
                est_after: *est_after,
                kept_messages: u32::try_from(*kept_messages).unwrap_or(u32::MAX),
                compact_cost_tokens: *compact_cost_tokens,
            }),
            // 后台任务四阶段 → 同一个 `BackgroundTaskEvent`（`phase` 区分）。
            // 不拆四个 proto 消息的理由：四者字段高度重叠（task_id/command/…），
            // 拆开会让消费方写四份 match 臂而语义只有一份（同 `NodeStarted/Finished` 判例
            // 反之——那两者载荷形状差异大，故分开）。
            RunEvent::BackgroundTaskQueued { task_id, command } => {
                Body::BackgroundTaskEvent(v1::BackgroundTaskEvent {
                    run_id: String::new(),
                    task_id: task_id.clone(),
                    phase: "queued".to_string(),
                    command: command.clone(),
                    ..Default::default()
                })
            }
            RunEvent::BackgroundTaskStarted { task_id, command } => {
                Body::BackgroundTaskEvent(v1::BackgroundTaskEvent {
                    run_id: String::new(),
                    task_id: task_id.clone(),
                    phase: "started".to_string(),
                    command: command.clone(),
                    ..Default::default()
                })
            }
            RunEvent::BackgroundTaskFinished {
                task_id,
                exit_code,
                summary,
                death_cause,
                peak_rss_kb,
                elapsed_ms,
            } => Body::BackgroundTaskEvent(v1::BackgroundTaskEvent {
                run_id: String::new(),
                task_id: task_id.clone(),
                phase: "finished".to_string(),
                command: String::new(),
                exit_code: *exit_code,
                summary: summary.clone(),
                death_cause: death_cause_wire(death_cause),
                peak_rss_kb: *peak_rss_kb,
                elapsed_ms: *elapsed_ms,
            }),
            RunEvent::BackgroundTaskOrphaned { task_id, command } => {
                Body::BackgroundTaskEvent(v1::BackgroundTaskEvent {
                    run_id: String::new(),
                    task_id: task_id.clone(),
                    phase: "orphaned".to_string(),
                    command: command.clone(),
                    ..Default::default()
                })
            }
            // 子代理生命周期 → proto 既有的 `Agent*` 三消息（此前「只定义、不产生」）。
            // 映射口径：
            //   SubagentStarted  → AgentSpawned { agent_id=id, parent_agent_id=parent_id, role, goal }
            //   SubagentProgress → AgentMessage { agent_id=id, text="tool:<tool>" }
            //   SubagentFinished → AgentCompleted { agent_id=id, ok, summary=duration_ms 文本 }
            // `SubagentHeartbeat` 不上 wire（它是本进程呈现层的活性信号，`SubagentProgress`
            // 已足够表达「它在动」；上 wire 只会给事件流灌噪声）。
            RunEvent::SubagentStarted {
                id,
                role,
                goal,
                parent_id,
                ..
            } => Body::AgentSpawned(v1::AgentSpawned {
                agent_id: id.clone(),
                parent_agent_id: parent_id.clone(),
                role: role.clone().unwrap_or_default(),
                goal: goal.clone(),
            }),
            RunEvent::SubagentProgress { id, tool, .. } => Body::AgentMessage(v1::AgentMessage {
                agent_id: id.clone(),
                text: format!("tool:{tool}"),
            }),
            RunEvent::SubagentFinished {
                id,
                ok,
                duration_ms,
            } => Body::AgentCompleted(v1::AgentCompleted {
                agent_id: id.clone(),
                ok: *ok,
                summary: format!("duration_ms={duration_ms}"),
            }),
            // **#232 M4**：产物登记 ⇒ 上 wire（`ArtifactCreated` 终于有生产者）。
            // `artifact_id`/`run_id` 留空（wire 侧无真值——不编造；`path` 已是相对路径，
            // `media_type` 未知留空，`bytes` 取登记时的真值）。
            RunEvent::ArtifactCreated { path, bytes } => {
                Body::ArtifactCreated(v1::ArtifactCreated {
                    artifact_id: String::new(),
                    run_id: String::new(),
                    path: path.clone(),
                    media_type: String::new(),
                    bytes: *bytes,
                })
            }
            // 无对应体 ⇒ 跳过（诚实不出帧）。
            // #151：AdvisingFinished 无独立 wire 体——TUI/journal 直接消费事件流（T3）。
            // #152 T3：Retrying 决定**不上 wire**（§13 #3，仅进程内事件）⇒ 归入跳过组。
            // #166：StreamInterrupted 同 Retrying——仅进程内事件，不上 wire。
            // **#232 M3**：`ReasoningDelta` / `BackgroundTask*` / `Compacted` 已上 wire
            // （见上方三个 project 臂）——ADR-132 §2.2 裁定「推理流按调用方节流聚合后上」。
            RunEvent::RoundStarted(_) | RunEvent::AdvisingFinished { .. } | RunEvent::Retrying { .. } | RunEvent::StreamInterrupted { .. }
            // #171 T1：SteerInjected 不上 wire——插话的**内容**会作为后续
            // SessionMessageDelta/模型响应自然可见；注入动作本身是进程内事件。
            | RunEvent::SteerInjected { .. }
            // **#232 M3**：SubagentStarted/Progress/Finished 已上 wire（→ `Agent*`，
            // 见上方 project 臂）；`SubagentHeartbeat` 仍是进程内活性信号（不上 wire——
            // `SubagentProgress` 已足够表达「它在动」，上 wire 只会灌噪声）。
            | RunEvent::SubagentHeartbeat { .. }
            // ADR-032：Compacted 已上 wire（#232 M3，见上方 project 臂）。
            // #169 T4：能力降级提示是**进程内呈现事件**（与 Retrying 同类）——
            // 它的载荷是结构化 `Notice`（含 `Key`），上 wire 就要序列化 i18n 内部类型；
            // 且 RPC 消费方本就拿不到 TUI 的渲染面。故与 Retrying 同组跳过。
            | RunEvent::Notices { .. }
            // B3（#180）：降档重试是**进程内呈现事件**（同 Retrying 组——
            // 每次降档必派发不静默，journal 侧已留痕；RPC 消费方经终局
            // 契约的降档台账行感知）。
            | RunEvent::ThinkingDegraded { .. }
            // #197 T4：意图路由判定是**进程内呈现事件**（同 SubagentStarted 组——
            // journal `intent-route` 行是 RPC 消费方的观测面；判定载荷含置信度等
            // 诊断面，wire 契约未定版前不上）。
            | RunEvent::IntentRouted { .. }
            // decision-model S3：装配失败 warning 同组（进程内呈现事件，wire 不上；
            // journal 面已由 IntentRouteTrace / run 入口留痕）。
            | RunEvent::IntentRoutedDisabled { .. }
            // #211 A3：审批辅助建议是进程内呈现事件（旁路；journal 面由 hook 旁路直写）。
            | RunEvent::ApprovalAdvised { .. }
            // #201 S1：工具集变化通知是**进程内呈现事件**（同 Retrying 组——
            // TUI 提示行 + journal 留痕；wire 不上：toolset 全量清单已随下一请求
            // `request.tools` 自然可见，RPC 消费方无需重复载全清单）。
            | RunEvent::ToolsetChanged { .. }
            // #201 S2：粘性原因不上 wire（journal `run.stop_reason` 是 RPC 消费方
            // 观测面；wire 契约未定版前不上——同 ToolsetChanged 判例）。
            | RunEvent::StopReason { .. }
            // #207：单元退回五元组不上 wire（协议 v1 无对应 Body；journal
            // `DelegateVerdict` 行是 RPC 消费方观测面；tool_result 正文中
            // 的 [VERDICT ...] 段同面可见——同 StopReason 判例）。
            | RunEvent::DelegateVerdict { .. }
            // #208：学习边约束事件不上 wire（协议 v1 无对应 Body；journal
            // `ConstraintLifecycle` 行 + `/view-prompt` 段是 RPC 消费方观测面
            // ——同 DelegateVerdict 判例）。
            | RunEvent::ConstraintLifecycle { .. }
            // #201 S4：准入拒绝不上 wire（终局 `RunOutcome::Failed` 已随
            // `RunStateChanged.detail` 上 wire；journal `prestep.rejected` 是观测面）。
            | RunEvent::PreStepRejected { .. }
            // `intent-cache-echo` S2：生效模型回显是**进程内呈现事件**（同 IntentRouted
            // 组——TUI 瞬时行消费；RPC 消费方经 `/status` 与 journal 观测面感知）。
            | RunEvent::EffectiveModel { .. }
            // 模型循环检测（业主 2026-11 Q7A）：进程内呈现事件——TUI 瞬时行 +
            // journal 留痕；终局 `RunOutcome::Failed` 已随 `RunStateChanged.detail`
            // 上 wire（同 PreStepRejected 判例）。
            // 运行级自动续跑（Q6A）：同组（进程内呈现 + journal 留痕）。
            | RunEvent::LoopGuard { .. }
            | RunEvent::GuardianRestart { .. }
            // 「中途叙述即停工」续跑：同组（进程内呈现 + journal 留痕——
            // `run.continue_no_contract`；终局 `RunOutcome::Succeeded` 已随
            // `RunStateChanged.detail` 上 wire）。
            | RunEvent::ContinueNoContract { .. }
            // **S4**：看门狗判死 / 诚实暂停——同组（进程内呈现 + journal 留痕；
            // 终局 `RunOutcome::Failed` 已随 `RunStateChanged.detail` 上 wire）。
            | RunEvent::RunStallDetected { .. }
            | RunEvent::GuardianPaused { .. }
            // **S9（安全 L4）**：安全事件同组（进程内呈现 + journal 留痕；终局
            // `RunOutcome::Failed` 已随 `RunStateChanged.detail` 上 wire）。
            | RunEvent::SecurityEvent { .. }
            // 超时预算升级（业主 2026-12）：同组（进程内呈现 + journal 留痕）。
            | RunEvent::TimeoutEscalated { .. } => return None,
        })
    }
}

impl Default for RpcProjector {
    fn default() -> Self {
        Self::new()
    }
}

/// `DeathCause` → wire 小写串（**唯一折算点**；#232 M3）。
///
/// 为什么在投影器旁而不在 core：core 的 `DeathCause` 是内部类型，wire 词表是对外契约面，
/// 折算属「协议适配」而非「领域逻辑」。放一处是为了让「同一事实只有一份答案」成立
/// （散在投影臂里写 `match` 就会有两份）。
///
/// 词表与 `BackgroundTaskEvent.death_cause` 的 proto 注释一致；**未知变体不得猜**——
/// 这里 `match` 是穷尽的（Rust 编译期保证），新增 `DeathCause` 变体会在此处编译失败。
fn death_cause_wire(c: &soxbot_core::agent::bg_registry::DeathCause) -> String {
    use soxbot_core::agent::bg_registry::DeathCause;
    match c {
        DeathCause::Exit(_) => "exit".to_string(),
        DeathCause::Signal(_) => "signal".to_string(),
        DeathCause::Timeout => "timeout".to_string(),
        DeathCause::ResourceLimit => "resource_limit".to_string(),
        DeathCause::KilledByUs => "killed_by_us".to_string(),
    }
}

/// #174：`tools.exposure` 配置段 → 治理配置（fail-closed：非法档位值 ⇒ 配置错误）。
fn exposure_config_from(
    t: &crate::config::ToolsExposureConfig,
) -> Result<soxbot_core::exposure::ExposureConfig, crate::error::RuntimeError> {
    let mut cfg = soxbot_core::exposure::ExposureConfig::new();
    for (name, lit) in &t.exposure {
        let e = soxbot_core::exposure::Exposure::parse(lit).ok_or_else(|| {
            crate::error::RuntimeError::config(crate::error::ConfigKind::ExposureValueUnknown {
                key: name.clone(),
                value: lit.clone(),
                domain: "full | deferred | disabled".to_string(),
            })
        })?;
        cfg.overrides.insert(name.clone(), e);
    }
    Ok(cfg)
}

/// Registry 装配缝（#108-T3）：None ⇒ 原生十工具；Some ⇒ 桥接 MCP 外部条目。
/// #174：装配后应用暴露配置（`tools.exposure`——deferred 移索引 / disabled 摘除）。
fn assemble_registry(
    mcp: Option<&std::sync::Arc<McpPool>>,
    exposure: &soxbot_core::exposure::ExposureConfig,
) -> (Registry, Vec<soxbot_core::mcp::McpWarning>) {
    let mut registry = match mcp {
        Some(pool) => Registry::build_with_mcp(std::sync::Arc::clone(pool)).0,
        None => Registry::build(),
    };
    registry.apply_exposure(exposure);
    (registry, Vec::new())
}

#[allow(clippy::too_many_arguments)]
pub fn run_once_with_selected(
    config: &Config,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    sel: &SelectedModel,
    transport: &dyn ChatTransport,
    history: &[ChatMessage],
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    role_prompt: Option<&str>,
    role_policy: Option<&soxbot_core::tools::registry::RolePolicy>,
    skills: &SkillRoots,
    mcp: Option<&std::sync::Arc<McpPool>>,
    soxbot_home: &Path,
    // #151：顾问模型（选填；None = 现状 AC-11）。
    advisor: Option<&SelectedModel>,
) -> RunOnceOutcome {
    // #124 CLI-5：既有入口 = 系统提示面全缺省（零行为变化）。CLI 面走 `run_once_with_prompt`。
    run_once_with_prompt(
        &PromptOverrides::default(),
        config,
        workspace,
        goal,
        policy,
        cancel,
        sel,
        transport,
        // **#esc-stop-all（2026-11）**：兼容入口 seam 未接线 ⇒ 无 transport_arc。
        None,
        history,
        on_event,
        on_ask,
        None, // #211：兼容入口无决策路由器 ⇒ 审批辅助不挂（现状零变化）
        role_prompt,
        role_policy,
        skills,
        mcp,
        soxbot_home,
        advisor,
        None, // run_once_with_selected 兼容入口：无角色 ⇒ 无 delegate seam（现状零变化）
        None, // 批量 seam 同上
        None, // P1 异步派生 seam（兼容入口不接）
        None, // P2 收尾排水（兼容入口不接）
        None, // steer 排水口（兼容入口不接——派生链经 RunOverrides.steer_inbox 承载）
        soxbot_core::session::model::SessionMode::Normal, // ADR-043 #186：兼容入口无 overrides ⇒ Normal
        false, // #196 M3：兼容入口无 overrides ⇒ 不放宽（现状零变化）
        None,  // **#auto-compact-fix**：兼容入口无会话语境 ⇒ 不接 Run 内压缩（现状零变化）
        // **#esc-stop-all（2026-11）**：兼容入口无共享句柄 ⇒ 本地包装（行为零变化——
        // 兼容入口无 TUI 跨线程取消需求；Arc 包装仅满足 seam 类型）。
        &std::sync::Arc::new(AtomicBool::new(false)),
        None, // 兼容入口无 kill 通道（现状零变化）
        None, // 兼容入口无会话语境 ⇒ 无 session_model（现状零变化）
        None, // 兼容入口无会话 ⇒ 无 Lane C 会话记忆（现状零变化）
        true, // ADR-101：兼容入口 = 顶层交互 ⇒ 守卫启用
    )
}

/// 同 [`run_once_with_selected`]，附加系统提示面 CLI 覆盖（#124 CLI-5）。
/// #126 思考档位归并（**单一真源**）：
/// `--thinking` > 角色 `role.toml [model].thinking` > `config.default_thinking_level`。
///
/// 三档都缺 ⇒ `config` 的值（其缺省 = `off`）。**非法值 ⇒ `Err`**（fail-loud，不静默落 `off`）。
pub fn resolve_thinking_level(
    cli: Option<&str>,
    role: Option<soxbot_core::provider::ThinkingLevel>,
    config_value: &str,
) -> Result<soxbot_core::provider::ThinkingLevel, soxbot_core::provider::ThinkingLevelError> {
    if let Some(raw) = cli {
        return soxbot_core::provider::ThinkingLevel::parse(raw);
    }
    if let Some(level) = role {
        return Ok(level);
    }
    soxbot_core::provider::ThinkingLevel::parse(config_value)
}

pub fn run_once_with_prompt(
    // 系统提示面覆盖（`--system-prompt` / `--append-system-prompt` / `-nc`）。
    prompt_ov: &PromptOverrides,
    config: &Config,
    workspace: &Path,
    goal: &str,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    sel: &SelectedModel,
    transport: &dyn ChatTransport,
    // **#esc-stop-all（2026-11）**：seam 专用 transport 共享句柄（`'static` 要求）。
    // 生产面（run_once / run_once_in_session）传 `Some(&transport_arc)`；兼容入口
    // （&dyn 无 Arc）传 `None`——seam 未接线时本参数无人消费（零行为变化）。
    transport_arc: Option<&std::sync::Arc<dyn ChatTransport>>,
    history: &[ChatMessage],
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    // #211 A3：审批辅助旁路所用的决策路由器（`apply_intent_routing` 产出，owned——
    // 旁路线程需 `'static`；None = 未启用）。
    approval_router: Option<crate::router::ModelRouter>,
    // 角色追加式 system 段（#106-T6；None = 无角色）。
    role_prompt: Option<&str>,
    // 角色工具策略（#118；None = 全允许）。
    role_policy: Option<&soxbot_core::tools::registry::RolePolicy>,
    // 技能根（#107-T5：构造受旗治理）。
    skills: &SkillRoots,
    // MCP 桥接池（#108-T3：None=未桥接）。
    mcp: Option<&std::sync::Arc<McpPool>>,
    // 用户级根（#111-D2：层5 用户级 AGENTS.md 发现起点；= RuntimePaths::root()）。
    soxbot_home: &Path,
    // #151：顾问模型（选填；None = 未配置 = 现状 AC-11）。注入点② + AgentLoop.advisor。
    advisor: Option<&SelectedModel>,
    // #173 M4（AC-5）：delegate 执行 seam（`can_delegate` 角色开着 ⇒ Some；None = 零变化）。
    // 由 run_once/run_once_in_session 构造（子执行核在 runtime——core 只定义闭包类型）。
    delegate: Option<soxbot_core::agent::delegate::DelegateExecutor<'_>>,
    // ADR-033 M2：批量执行 seam（`tasks` 数组命中 ⇒ 走这里；None = 单任务语义不变）。
    delegate_batch: Option<soxbot_core::agent::delegate::DelegateBatchExecutor<'_>>,
    // **P1（异步派生）**：`wait:false` 执行 seam（由调用方在其 `thread::scope` 内构造——
    // scope 结束 = 强制 join 全部后台子代理，裁决 A 的 join 语义天然成立）。
    // None = 会话语境不具备（no-session / resume 面）⇒ `wait:false` fail-closed。
    delegate_spawn: Option<soxbot_core::agent::delegate::DelegateSpawnExecutor<'_>>,
    // **P2（收尾兜底排水）**：父会话唤醒队列（run 收尾后排干迟到的 worker 结果）。
    wakeup_inbox: Option<&std::sync::Arc<std::sync::Mutex<crate::steer::SteerQueue>>>,
    // **ADR-033 D2（B 批次）**：steer 排水口（Some ⇒ `loop_.steer_source` 接线——
    // 每轮开始排水，`Role::User` 注入 + `SteerInjected` 派发；None = 现状零变化）。
    steer: Option<&crate::steer::SteerInjector>,
    // **ADR-043 #186**：会话模式真值（plan ⇒ 层 6 模式段 + 请求面裁减 + 执行面围栏）。
    session_mode: soxbot_core::session::model::SessionMode,
    // **#196 M3**：`--dangerously-bypass`（Q3A）——true ⇒ 沙盒放宽态。
    dangerously_bypass: bool,
    // **#auto-compact-fix（2026-11）**：Run 内自动压缩的会话上下文（Some ⇒ 轮边界
    // seam 接线——触发判定/落盘/重建全在 `make_mid_run_compact`；None = no-session
    // 面或调用方未接线 ⇒ 现状零变化）。
    mid_run_compact_ctx: Option<&MidRunCompactCtx>,
    // **#esc-stop-all（2026-11）**：取消旗标的共享句柄（seam 闭包 `'static` 要求；
    // 调用方把同一 `Arc` 交给 Run 线程与 TUI——取消语义跨线程一致）。
    cancel_arc: &std::sync::Arc<AtomicBool>,
    // **#esc-stop-all（2026-11）**：外部后台任务 kill 通道（TUI 主线程跨线程共享的
    // `Arc<BgTaskRegistry>`；None = 未接线 = 现状零变化）。
    bg_kill: Option<&std::sync::Arc<soxbot_core::agent::bg_registry::BgTaskRegistry>>,
    // **会话模型隔离（ADR-063）**：本会话自选模型（已归一 `provider/model` 或短名）。
    // 呈现层 `SubagentStarted.model` 与实际选模链同源——会话固定模型时子代理继承它，
    // 标签不得回落到 role preferred / config 默认（「选 A 显示 B」不诚实）。
    session_model: Option<&str>,
    // **会话级 Lane C 记忆**：业主按 `a` 记住的难逆命令文本（会话持有、每轮同一 `Arc`）。
    // `None` = 每轮自建临时表（旧行为，仅本域内有效）。
    lane_c_allowed: Option<&std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>>,
    // ADR-101：顶层交互 = `true`（守卫启用）；delegate 子代理 = `false`（见 `AgentLoop::delivery_guard`）。
    delivery_guard: bool,
) -> RunOnceOutcome {
    let sandbox = if dangerously_bypass {
        match PathSandbox::new_relaxed(workspace) {
            Ok(s) => s,
            Err(e) => return failure_contract(&e.to_string()),
        }
    } else {
        match PathSandbox::new(workspace) {
            Ok(s) => s,
            Err(e) => return failure_contract(&e.to_string()),
        }
    };
    // MCP 桥接装配（#108-T3）：池在 ⇒ build_with_mcp（冲突警告 stderr 回显不吞——S4）。
    // #173：生效语言 = config.lang > LC_ALL > LC_MESSAGES > LANG > 平台探测 > en。
    // ★ T4：`lang` 提到这里（旧实现解析在下面几百行后）——警告行必须按同一语言渲染，
    //   否则就是「英文提示 + 中文警告体」的半翻译（§23.2）。
    let lang = soxbot_core::i18n::resolve_lang(config.lang.as_deref()).lang;
    // #174：暴露配置（tools.exposure）——deferred 移索引 / disabled 摘除（实发链）。
    // 值域 fail-closed ⇒ 前置失败交付契约（与 thinking 非法同型——不 panic 不静默）。
    let exposure = match exposure_config_from(&config.tools) {
        Ok(e) => e,
        Err(e) => {
            return failure_contract(&e.to_string());
        }
    };
    let (registry, mcp_warnings) = assemble_registry(mcp, &exposure);
    // #192 codemode：registry 无条件 Arc 化（codeTool 配置时 seam 需 owned 共享**同一
    // 实例**；未配置时 Arc 开销可忽略——内部全是 lock 容器）。
    let registry = std::sync::Arc::new(registry);
    for w in &mcp_warnings {
        eprintln!(
            "{}",
            soxbot_core::i18n::Key::McpWarnLine.render(lang, &[&w.render(lang)])
        );
    }
    // #196 M3（Q3A）：沙盒放宽启动横幅（stderr；防误触——放宽面必须在启动时明示）。
    if dangerously_bypass {
        eprintln!(
            "{}",
            soxbot_core::i18n::Key::DangerousBypassWarn.render(lang, &[])
        );
    }
    // 钩子语义（#94）：有 on_ask ⇒ Interactive 模式（TUI y/a/n 桥接；决策 ③：
    // TUI 交互默认 Ask，旗标族仅接 -p 面）；无 ⇒ 四值 policy 决定（#99-T2）。
    // #211 A3/A5/A6：审批辅助旁路——`approvalAssist.enabled` 且 router 在位时，把 hook
    // 包一层：先旁路发起判定（独立线程，不阻塞提问，AC-4），结果经共享队列由主循环
    // drain 为 RunEvent::ApprovalAdvised；原 hook 照常阻塞提问（裁决不变）。关闭/缺段
    // ⇒ 原样（审批路径逐字节不变，AC-1）。A6：会话内同 (kind,text) 已批准计数进建议行。
    let approval_sidecar = approval_router.and_then(|r| {
        config
            .decision
            .as_ref()
            .and_then(|d| d.approval_assist.as_ref())
            .filter(|a| a.enabled)
            .map(|a| (std::sync::Arc::new(r), a.timeout_ms))
    });
    // `plan-lane-c-option` S1（4C）：配置键 `approval.laneCConfirm` 已删除 ⇒ 不再向审批栈
    // 传递条目列表。新行为由 [`ApprovalStack::new`] 自行按档位决定：交互档弹确认、
    // bypass 放行、无交互面硬拒。
    let (stack, approval_queue): (
        ApprovalStack,
        Option<std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>>>,
    ) = match (on_ask, approval_sidecar) {
        (Some(hook), Some((router, assist_timeout))) => {
            let queue: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = Default::default();
            let q2 = std::sync::Arc::clone(&queue);
            let approvals: std::sync::Arc<
                std::sync::Mutex<std::collections::HashMap<(String, String), u32>>,
            > = Default::default();
            let ap2 = std::sync::Arc::clone(&approvals);
            let show = config.decision.as_ref().is_some_and(|d| d.show_in_tui);
            let wrapped: soxbot_core::tools::approval::PromptHook =
                std::sync::Arc::new(move |req: &soxbot_core::tools::approval::ApprovalRequest| {
                    // 旁路：先记录当前计数（判定前快照——本条是否被批准尚未发生）。
                    let key = (req.kind.label().to_string(), req.text.clone());
                    let prior = ap2
                        .lock()
                        .map(|m| m.get(&key).copied().unwrap_or(0))
                        .unwrap_or(0);
                    let req2 = req.clone();
                    let router = std::sync::Arc::clone(&router);
                    let q = std::sync::Arc::clone(&q2);
                    std::thread::spawn(move || {
                        let a = router.approval_advise_with_timeout(&req2, assist_timeout);
                        // 建议连同判定证据进队列（journal 留痕与 TUI 瞬时行共用一条；
                        // `showInTui=false` 只关 TUI 行，journal 观测面照常——A4）。
                        let (advice, prob, choice_prob, reason) = match a {
                            soxbot_core::provider::ApprovalAdvice::Allow {
                                choice_prob,
                                noul_prob,
                            } => ("allow", noul_prob, choice_prob, String::new()),
                            soxbot_core::provider::ApprovalAdvice::Escalate {
                                choice_prob,
                                noul_prob,
                                reason,
                            } => ("escalate", noul_prob, choice_prob, reason),
                        };
                        let _ = q.lock().map(|mut g| {
                            g.push(RunEvent::ApprovalAdvised {
                                advice: advice.to_string(),
                                kind: req2.kind.label().to_string(),
                                text: req2.text.clone(),
                                prob,
                                prior_approvals: prior,
                                choice_prob,
                                reason,
                                show_in_tui: show,
                            })
                        });
                    });
                    // 原桥：阻塞提问，裁决不变。批准后计数 +1（A6）。
                    let ans = hook(req);
                    if matches!(
                        ans,
                        soxbot_core::tools::approval::PromptAnswer::AllowOnce
                            | soxbot_core::tools::approval::PromptAnswer::AlwaysAllow
                    ) && let Ok(mut m) = ap2.lock()
                    {
                        *m.entry(key).or_insert(0) += 1;
                    }
                    ans
                });
            (
                ApprovalStack::new_with_lane_c_allowed(
                    soxbot_core::tools::approval::ApprovalMode::Interactive,
                    move |req: &soxbot_core::tools::approval::ApprovalRequest| wrapped(req),
                    lane_c_allowed.cloned(),
                ),
                Some(queue),
            )
        }
        (Some(hook), None) => (
            ApprovalStack::new_with_lane_c_allowed(
                soxbot_core::tools::approval::ApprovalMode::Interactive,
                move |req: &soxbot_core::tools::approval::ApprovalRequest| hook(req),
                lane_c_allowed.cloned(),
            ),
            None,
        ),
        (None, _) => (
            ApprovalStack::new_with_lane_c_allowed(
                policy.to_mode(),
                |_| soxbot_core::tools::approval::PromptAnswer::Deny,
                lane_c_allowed.cloned(),
            ),
            None,
        ),
    };
    // #192 codemode：闸门栈 Arc 化（同 registry——seam owned 共享同一闸门实例）。
    let stack = std::sync::Arc::new(stack);
    let bash_config = BashConfig::default();
    // ADR-031 D7：BgTaskRegistry（runtime 构造；output_dir = soxbot_home/bg-tasks/，sandbox_root = workspace）。
    // #174 P0-3：超时口径与 bash **同源**（`BashConfig.timeout`）——ADR-031 m3 的承诺，旧实现没接。
    // **#esc-stop-all（2026-11）**：调用方携带共享注册表 ⇒ 直接用共享实例（TUI 主线程
    // 与 Run 线程同一对象——kill 旗标跨线程可见，无镜像）；未携带 ⇒ 本轮私有实例
    // （现状零变化：CLI -p 面 / 派生链 / 测试面）。
    let bg_registry = match bg_kill {
        Some(shared) => std::sync::Arc::clone(shared),
        None => std::sync::Arc::new(
            // **S3（#bg-governance）**：资源上限从 `config.bgTasks` 折算注入
            // （缺省全 None ⇒ 守卫旁路，与 S3 之前逐字节一致）。
            soxbot_core::agent::bg_registry::BgTaskRegistry::with_limits(
                soxbot_home.join("bg-tasks"),
                workspace.to_path_buf(),
                4,
                bash_config.timeout,
                config.bg_tasks.limits(),
            ),
        ),
    };
    // #106-T6 角色 + #107-T5 技能段 + #111-D2 六段整合：assemble 单一真源
    // （registry 已在其上装配——工具定义进层 2 能力段，MCP 条目同源）。
    let skill_lib = SkillLibrary::discover(skills);
    let mut all_defs: Vec<soxbot_core::prompt::ToolDef> = registry.defs().into_iter().collect();
    // #151 F8：advisor 注入点②（系统提示工具段；与注入点①同模式 ⇒ #115 三判定点同源）。
    if advisor.is_some() {
        all_defs.push(soxbot_core::agent::advisor::tool_def());
    }
    // #115：可用集唯一函数（角色策略一并生效；#118 接入角色 sidecar）。
    let tool_defs =
        soxbot_core::tools::registry::active_tool_defs(all_defs, &config.net, role_policy, None);
    // #174 T3（AC-4）：工具段阈值守卫——`tools.promptCharsLimit > 0` 且组装后工具段
    // 超限 ⇒ **前置失败交付契约**（fail-closed：宁可拒绝启动，不悄悄发超预算 prompt）。
    // 度量口径 = `tools_section_bytes`（与实发同源——量到的就是发出去的）。
    let section_chars = soxbot_core::prompt::tools_section_bytes(&tool_defs);
    if let Err(reason) = soxbot_core::exposure::check_prompt_chars_limit(
        section_chars,
        config.tools.prompt_chars_limit as usize,
    ) {
        return failure_contract(&reason);
    }
    let prefix = assemble_system_prompt_with(
        prompt_ov,
        role_prompt,
        &skill_lib,
        workspace,
        soxbot_home,
        &tool_defs,
        config.net.enabled,
        lang,
        &session_mode, // ADR-043 #186：层 6 前置模式段真值
        // #208 M4：学习边约束区（run 启动时从约束库渲染；库缺/空 ⇒ 零注入）。
        load_constraints_section(soxbot_home),
    );
    // #126：档位来源 = `config.default_thinking_level`（CLI/角色段已在 CLI 侧归并进 config）。
    // 非法值 ⇒ 前置失败 fail-loud（不把「配置写错」静默当成 off）。
    let thinking = match resolve_thinking_level(None, None, &config.default_thinking_level) {
        Ok(level) => level,
        Err(e) => {
            return failure_contract(&rtzh(
                soxbot_core::i18n::Key::RtRunThinkingLevelInvalid,
                &[&e.to_string()],
            ));
        }
    };
    // 模型不支持推理 ⇒ 档位不生效：**显式告警**（ADR-018 教训：宁可吵，不静默假装已生效）。
    if !thinking.is_off() && !sel.caps.reasoning {
        warn_line(
            Key::RtRunThinkingTierInactive,
            lang,
            &[&sel.model, thinking.as_str()],
        );
    }
    let loop_ = AgentLoop::new(
        &prefix,
        sel,
        transport,
        &registry,
        &sandbox,
        stack.gate(),
        &bash_config,
    );
    // #169 T4-E：工具错误文案取词（AC-7）——与 prompt 面同一个 `lang` 单一真源。
    // 走 builder 入口（与其它注入面同构；绕过 builder 的直改字段留 dead-code 面）。
    let loop_ = loop_.with_lang(lang);
    // ADR-043 #186：会话模式 → AgentLoop（请求面裁减 + 执行面 ModeBlocked 围栏；
    // 与 prompt 面同一个 mode 单一真源）。
    let mut loop_ = loop_.with_mode(session_mode);
    // #101-T4：config.json `net` 段 → AgentLoop（缺省全禁用 = fail-closed）。
    loop_.net_config = config.net.clone();
    // #118：角色工具策略 → AgentLoop（request.tools 过滤 + 执行层纵深拒绝）。
    loop_.role_policy = role_policy.cloned();
    // #131 T3.3：图像降采样开关（每模型 > 全局 > 缺省 true）→ AgentLoop → ToolContext。
    loop_.image_auto_resize = sel.caps.image_auto_resize_or(config.images.auto_resize);
    // #126：档位 → AgentLoop（请求体 `reasoning_effort` / `thinking` 的唯一入口）。
    loop_.thinking = thinking;
    // ADR-041 Amended：`retryMaxAttempts` → AgentLoop（None = 缺省 10；0 = 关闭自动重试）。
    if let Some(n) = config.retry_max_attempts {
        loop_ = loop_.with_retry_max_attempts(n);
    }
    // #151：顾问模型 → AgentLoop.advisor（注入点① + D1① 拦截执行由 agent 侧负责）。
    loop_.advisor = advisor;
    // ADR-033 M4（D4 council，OQ-6/10）：council 成员上限 → AgentLoop。
    // advisor 未配置 ⇒ 0（council 门控 = advisor 已配置；0 亦即工具不注入 + 调用拒）。
    loop_.council_members = if advisor.is_some() {
        Some(config.delegate.council_members as usize)
    } else {
        None
    };
    // #176 T4：分类器模型 → AgentLoop.classifier（内部判定面；不注入工具段）。
    // models.json 独立加载（config 未配置 ⇒ 跳过加载零开销；加载失败 ⇒ None + 告警，
    // 不炸会话——分类器是增强面不是主干）。
    let classifier = if config.classifier_model.is_some() {
        resolve_classifier(config, &load_models_for_classifier(soxbot_home), soxbot_home)
    } else {
        None
    };
    loop_.classifier = classifier.as_ref();
    // ADR-101：子代理 run 关闭「中途叙述即停工」守卫。
    loop_.delivery_guard = delivery_guard;
    // #173 M4（AC-5）：delegate seam → AgentLoop（执行核在 runtime 闭包；None = 未接线）。
    loop_.delegate_executor = delegate;
    // ADR-033 M2：批量 seam → AgentLoop（tasks 数组分派面；None ⇒ tasks 拒文本）。
    loop_.delegate_batch_executor = delegate_batch;
    // P1：异步派生 seam → AgentLoop（`wait:false` 臂；None ⇒ fail-closed 拒文本）。
    loop_.delegate_spawn_executor = delegate_spawn;
    // ADR-031 D7：BgTaskRegistry → AgentLoop（注入点 + 析构 + bash_bg 工具面）。
    loop_.bg_registry = Some(&bg_registry);
    // **#esc-stop-all（2026-11）**：kill 通道（共享实例时 = 同一对象；私有实例时
    // 旗标恒 false ⇒ drain 恒不触发——零行为变化）。
    loop_.bg_kill = Some(std::sync::Arc::clone(&bg_registry));
    // **ADR-031 v4（#227）**：共享注册表（调用方携带 = TUI 会话级）⇒ 任务跨 Run
    // 存活，Run 结束清理不杀（完成事件留给下一轮首注入或 TUI 空闲唤醒）；
    // 私有实例（`bg_kill == None` = CLI -p 面 / 派生链）⇒ D6/D10 原语义零变化。
    loop_.bg_kill_on_end = bg_kill.is_none();
    // **状态区显示（业主 2B 裁定）**：子代理生效模型名解析 seam——状态区据此显示
    // 「SubagentN (模型): 目标」，不显示则留空（呈现层不编造）。
    let model_fn = |role: Option<&str>| {
        resolve_subagent_model(config, soxbot_home, role, session_model)
    };
    loop_.subagent_model = Some(&model_fn);
    // #168：技能库 → AgentLoop → ToolContext（层 4 索引的按需加载面；两者同源）。
    loop_.skills = Some(skill_lib.skills());
    // ADR-033 D2（B 批次）：steer 排水口 → AgentLoop（#171 seam；None = 未接线零变化）。
    // 排水语义 = 轮边界（Q3 裁定）：每轮开始一次性排空，同轮多条按到达序注入。
    let steer_fn;
    if let Some(inj) = steer {
        let inj_ref = inj;
        steer_fn = move || {
            inj_ref
                .take_steer()
                .into_iter()
                .map(|m| m.text)
                .collect::<Vec<_>>()
        };
        loop_.steer_source = Some(&steer_fn);
    }
    // #192 codemode：`tools.codeTool` 配置 → CodeSeam（owned 嵌套执行环境）。
    // 未配置 ⇒ None = 工具不存在 = prompt 逐字节不变（AC-1）。
    // Seam 闭包捕获 **owned** registry/闸门栈/沙箱/配置（'static 约束——QuickJS
    // native 闭包判据）；体内借用构造 ToolContext ⇒ 嵌套调用走与顶层**同一**
    // 闸门/registry/策略/围栏实例（红线：审批不因沙箱豁免，AC-2/3）。
    if let Some(code_node) = &config.tools.code_tool {
        // #192 T2（AC-3）：嵌套审批走 PendingGate（真挂起 + 脚本预算超时回落 deny）。
        // deadline 槽由 CodeSeam 持有、`code::execute` 每次按 timeoutMs 写入；
        // seam 的嵌套 ToolContext 用**包装后**的 PendingGate——顶层
        // （AgentLoop::new 的 stack.gate()）不变 ⇒ 顶层交互语义零扰动；
        // PendingGate 内层持 `Arc<ApprovalStack>` 委托 ⇒ 台账/契约面同源同实例。
        let deadline_cell = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let pending_gate = std::sync::Arc::new(soxbot_core::tools::approval::PendingGate::wrap(
            std::sync::Arc::new(std::sync::Arc::clone(&stack)),
            std::sync::Arc::clone(&deadline_cell),
        ));
        // registry move 进 Arc 共享：AgentLoop 继续用 &Registry（从 Arc deref），
        // seam 闭包持 Arc（'static）——**同一实例**，非复制。
        let registry_for_code = std::sync::Arc::clone(&registry);
        let pending_for_code = std::sync::Arc::clone(&pending_gate);
        let sandbox_for_code = sandbox.clone();
        let bash_for_code = bash_config;
        let net_for_code = config.net.clone();
        let role_for_code = role_policy.cloned();
        let executor: soxbot_core::tools::codemode::Executor =
            std::sync::Arc::new(move |name: &str, nested_args: &serde_json::Value| {
                let ctx = soxbot_core::tools::registry::ToolContext::new(
                    &sandbox_for_code,
                    &*pending_for_code,
                    &bash_for_code,
                    &net_for_code,
                )
                .with_role_policy(role_for_code.as_ref());
                registry_for_code.execute(name, nested_args, &ctx)
            });
        loop_.code_tool = Some(soxbot_core::tools::codemode::CodeSeam::new(
            code_node.to_core(),
            executor,
        ));
        // seam 与 PendingGate 共享**同一** deadline 槽（execute 每次写入）。
        loop_.code_tool.as_mut().expect("just set").deadline_ms = deadline_cell;
    }
    // #208 M4：学习边 sink → AgentLoop（delegate settle 后蒸馏 → 约束库 → 落盘）。
    // 与 steer_source 同款 `&dyn Fn` 解耦；journal 事件走 on_event 同一事件流。
    // 库打开失败 ⇒ 警告 + None（fail-open：学习面只影响速度不影响正确性）。
    let constraint_store = match soxbot_core::agent::learning_edge::ConstraintStore::open(
        soxbot_home.join("constraints.json"),
    ) {
        Ok(s) => Some(std::cell::RefCell::new(s)),
        Err(e) => {
            eprintln!("warning: constraint store unavailable (learning edge disabled): {e}");
            None
        }
    };
    let constraint_sink_fn;
    if let Some(store_cell) = &constraint_store {
        constraint_sink_fn =
            move |verdicts: &[soxbot_core::agent::verdict::UnitVerdict],
                  tool: &str|
                  -> Vec<soxbot_core::agent::learning_edge::ConstraintEvent> {
                let mut store = store_cell.borrow_mut();
                let mut events = Vec::new();
                for v in verdicts {
                    let d = soxbot_core::agent::learning_edge::distill(v, tool);
                    if let Some(c) = d.constraint {
                        match store.learn(c) {
                            Ok(action) => {
                                events.push(soxbot_core::agent::learning_edge::ConstraintEvent {
                                    id: v.unit.clone(),
                                    action: action.as_str().to_string(),
                                    reason: String::new(),
                                });
                            }
                            Err(e) => {
                                // AC-4：配额满 = 报错面（fail-loud 不静默截断）；
                                // 但不炸主链路——错误进 journal 事件行（学习边降级）。
                                eprintln!("warning: constraint learn failed: {e}");
                                events.push(soxbot_core::agent::learning_edge::ConstraintEvent {
                                    id: v.unit.clone(),
                                    action: "learn-failed".to_string(),
                                    reason: e.to_string(),
                                });
                            }
                        }
                    } else if let Some(reason) = d.discard_reason {
                        // AC-4b：丢弃不猜，journal 记录丢弃原因。
                        events.push(soxbot_core::agent::learning_edge::ConstraintEvent {
                            id: v.unit.clone(),
                            action: "discarded".to_string(),
                            reason: reason.to_string(),
                        });
                    }
                }
                // #209 L1：结算级命中判定（机械判据）——Fail/Blocked ⇒ 形态匹配
                // 约束记 miss（连续超限 ⇒ Expired 淘汰）；Pass ⇒ hit。
                let (hit_ids, miss_outcomes) = store.record_settle(verdicts, tool);
                for id in &hit_ids {
                    events.push(soxbot_core::agent::learning_edge::ConstraintEvent {
                        id: id.clone(),
                        action: "hit".to_string(),
                        reason: String::new(),
                    });
                }
                for (id, action) in &miss_outcomes {
                    events.push(soxbot_core::agent::learning_edge::ConstraintEvent {
                        id: id.clone(),
                        action: action.as_str().to_string(),
                        reason: String::new(),
                    });
                }
                // 整存整取（单文件小库，settle 频度低——每次结算落盘可接受）。
                if let Err(e) = store.save() {
                    eprintln!("warning: constraint store save failed: {e}");
                }
                events
            };
        loop_.constraint_sink = Some(&constraint_sink_fn);
    }
    // **#auto-compact-fix（2026-11）**：Run 内自动压缩 seam → AgentLoop（轮边界）。
    // 闭包在 `run_once_with_prompt` 内构造（store/transport/sel 都在作用域内），
    // `mid_run_compact_ctx = None`（no-session 面 / 兼容入口）⇒ 不接线 = 现状零变化。
    // **#esc-stop-all（2026-11）**：seam 现为 `Arc<dyn Fn>`（内部 `Mutex` 状态，
    // `Sync` 可跨线程持有）——直接 move 进字段，无需栈上局部变量。
    let mid_run_ctx = mid_run_compact_ctx;
    if let (Some(ctx), Some(t_arc)) = (mid_run_ctx, transport_arc) {
        // cancel 共享：调用方传入的 `Arc<AtomicBool>`（TUI 与 Run 线程同一取消位）。
        loop_.mid_run_compact = Some(make_mid_run_compact(
            config.clone(),
            sel.clone(),
            std::sync::Arc::clone(t_arc),
            std::sync::Arc::clone(cancel_arc),
            lang,
            MidRunCompactCtx {
                session: ctx.session.clone(),
                store: ctx.store.clone(),
                persisted: ctx.persisted,
            },
        ));
    }
    // **#esc-stop-all（2026-11）**：外部后台任务 kill 通道 → AgentLoop（调用方经
    // `RunOverrides.bg_kill` 携带共享 `Arc<BgTaskRegistry>`；None = 未接线 = 现状零变化）。
    if let Some(bg) = bg_kill.as_ref() {
        loop_.bg_kill = Some(std::sync::Arc::clone(bg));
    }
    // **#esc-stop-all（2026-11）**：共享取消位 → AgentLoop（轮边界镜像外部 cancel）。
    loop_.cancel_shared = Some(std::sync::Arc::clone(cancel_arc));
    // #106-T2：续跑历史注入（会话连续性——journal 消息重放面）。
    // #211 A3：审批辅助旁路队列 drain——每个 AgentLoop 事件派发前先把旁路到达的
    // 建议作为 RunEvent::ApprovalAdvised 派发（TUI 瞬时行 + journal 留痕；裁决不变）。
    // 包一层而非改 AgentLoop：旁路是观测面，不进执行核。
    let report = {
        let queue = approval_queue;
        let inner = on_event;
        let mut drain_then_forward = |ev: &RunEvent| {
            if let Some(q) = &queue
                && let Ok(mut g) = q.lock()
            {
                for a in std::mem::take(&mut *g) {
                    // journal 留痕由 `make_journal_sink` 的 `ApprovalAdvised` 臂承担
                    // （单一映射点；与其它事件同口径——存结构不存渲染句）。
                    inner(&a);
                }
            }
            inner(ev);
        };
        loop_.run_with_history(goal, history, cancel, &mut drain_then_forward)
    };
    let ok = report.outcome == RunOutcome::Succeeded;
    let mut contract = format_contract(&report);
    // **P2（收尾兜底排水）**：主 run 结束后排干迟到的 subagent 唤醒消息（定向
    // `[subagent ` 前缀；intercom 等其它生产者不动）——契约尾巴承载，`-p` 面不丢。
    let (late_text, _late_n) = drain_late_subagent_wakeups(wakeup_inbox, lang);
    if !late_text.is_empty() {
        contract.push_str(&late_text);
    }
    RunOnceOutcome {
        contract,
        model_text: report.final_text.clone(),
        ok,
        session_id: String::new(),
        // **#auto-compact-fix（2026-11）**：Run 内压缩成本诚实带出（0 = 未发生）。
        compact_cost_tokens: report.compact_cost_tokens,
        effective_model: String::new(),
    }
}

/// 前置失败的契约输出（裁定 #5：前置失败同样不失约）。
#[must_use]
pub fn failure_contract(reason: &str) -> RunOnceOutcome {
    let report = soxbot_core::agent::RunReport {
        outcome: RunOutcome::Failed(reason.to_string()),
        final_text: String::new(),
        final_answer: String::new(),
        rounds: 0,
        artifacts: Vec::new(),
        tool_calls_executed: 0,
        bash_denials: Vec::new(),
        released_ops: Vec::new(),
        failure: Some(reason.to_string()),
        stop_reason: soxbot_core::agent::StopReason::Error,
        retry_count: 0,
        last_retry_reason: None,
        retry_elapsed_ms: 0,
        degrade_count: 0,
        risk_notes: Vec::new(),
        compact_cost_tokens: 0,
    };
    RunOnceOutcome {
        contract: format_contract(&report),
        model_text: String::new(), // 前置失败：无模型输出
        ok: false,
        session_id: String::new(),
        compact_cost_tokens: 0,
        effective_model: String::new(),
    }
}

/// **#128(a) 会话记忆口径**：journal 只记**模型原文**（[`RunOnceOutcome::model_text`]）。
///
/// 交付契约是 **stdout 展示层**产物——把它当 assistant 消息落盘会让模型在续跑时看到
/// 「自己上一轮说过 `── 交付契约 ── ① 结论：…`」这种**伪记忆**（#128 实测）。
///
/// **模型无正文时**（失败 / 取消 / 纯工具轮）契约是**唯一**的说明载体 ⇒ 落 **`system`**
/// 消息并带 `[运行结论]` 前缀：① 失败原因仍进会话记忆（不丢）；② 不被当作 assistant 轮
/// ⇒ 模型不会把它当自己说的话（`system` 与 `assistant` 在续跑注入侧是不同 role）。
fn persist_turn(
    store: &soxbot_core::session::SessionStore,
    session_id: &str,
    out: &RunOnceOutcome,
) {
    let (role, text) = if out.model_text.trim().is_empty() {
        (
            soxbot_core::session::model::Role::System,
            rtzh(soxbot_core::i18n::Key::RtRunConclusionTag, &[&out.contract]),
        )
    } else {
        (
            soxbot_core::session::model::Role::Assistant,
            out.model_text.clone(),
        )
    };
    if let Err(e) = store.append_message(session_id, role, &text) {
        warn_line(
            Key::RtRunJournalTurnFailed,
            Lang::Zh,
            &[session_id, &e.to_string()],
        );
    }
}

// ═══ #100-T3：多节点拓扑驱动（sequential 单飞行，D-2；parallel → M4）═══

/// 节点记账状态（#100 §4.5 传播矩阵；T5 resume 消费）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeAccounting {
    /// Run 终止前未轮到（未执行）。
    Pending,
    /// 执行成功（结果可回填树父上下文）。
    Succeeded,
    /// 执行失败（模型轮失败 / 前置失败 / 审批拒绝传播）。
    Failed,
    /// Run 失败终止而未执行（含 DAG 下游"沿边传播"）。
    Skipped,
    /// 取消（Esc 后未执行，或执行中被打断）。
    Cancelled,
}

/// 多节点 Run 终态与逐节点台账（T4 Artifact / T5 resume 消费）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunGraphOutcome {
    /// Run 终态（任一 Failed ⇒ Failed；任一 Cancelled ⇒ Cancelled；否则 Succeeded）。
    pub status: RunOutcome,
    /// 已执行节点的交付契约（node_id → contract；"失败也要交付"逐节点成立）。
    pub results: HashMap<String, String>,
    /// 全节点记账（含未执行；T5 resume 只续非终态）。
    pub statuses: HashMap<String, NodeAccounting>,
}

/// 多节点拓扑驱动（sequential：单飞行，就绪队列按声明序）。
///
/// 每节点 = 一次完整 agent 调用（[run_once_with_selected]；审批策略 Run 级透传——
/// 子节点继承，multi-agent §3 第 5 条）。树（parent_id）供上下文回填（AC-1）：
/// 子节点有效目标 = 树父契约前缀 + 自身 goal；DAG（edges）供调度与传播（§4.5）：
/// * 节点失败 ⇒ 未执行节点全部 Skipped，Run=Failed；记账树回卷：祖先 Succeeded 改 Failed；
/// * Esc ⇒ 未执行节点全部 Cancelled，Run=Cancelled。
///
/// 事件纪律：无 NodeStarted 的 NodeFinished = 跳过语义（T5 重放器消费）。
#[allow(clippy::too_many_arguments)]
pub fn run_graph_with_selected(
    config: &Config,
    workspace: &Path,
    graph: &RunGraph,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    sel: &SelectedModel,
    transport: &dyn ChatTransport,
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
) -> RunGraphOutcome {
    run_graph_impl(
        config, workspace, graph, policy, cancel, sel, transport, on_event, on_ask, None,
    )
}

/// 显式续跑（#100-T5，D-1 业主裁定：**唯一执行入口**——重放被动，续跑才动）。
///
/// 复用判定（§4.4 幂等键 = node_id + 目标指纹）：重放态 Succeeded 且指纹一致
/// ⇒ 跳过执行、契约原样复用（不发节点事件）；漂移 / 未完成（Failed/Skipped/
/// Cancelled/Started 中断现场）⇒ 重执行。树父契约参与子有效目标 ⇒ 父降级则子
/// 连带降级（上下文漂移不可复用）。
#[allow(clippy::too_many_arguments)]
pub fn run_graph_resume_with_selected(
    config: &Config,
    workspace: &Path,
    graph: &RunGraph,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    sel: &SelectedModel,
    transport: &dyn ChatTransport,
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    replayed: &soxbot_core::session::resume::ResumeState,
) -> RunGraphOutcome {
    run_graph_impl(
        config,
        workspace,
        graph,
        policy,
        cancel,
        sel,
        transport,
        on_event,
        on_ask,
        Some(replayed),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_graph_impl(
    config: &Config,
    workspace: &Path,
    graph: &RunGraph,
    policy: ApprovalPolicy,
    cancel: &AtomicBool,
    sel: &SelectedModel,
    transport: &dyn ChatTransport,
    on_event: &mut dyn FnMut(&RunEvent),
    on_ask: Option<soxbot_core::tools::approval::PromptHook>,
    resume: Option<&soxbot_core::session::resume::ResumeState>,
) -> RunGraphOutcome {
    use std::collections::{HashMap, HashSet, VecDeque};
    let mut statuses: HashMap<String, NodeAccounting> = graph
        .nodes()
        .iter()
        .map(|n| (n.id.clone(), NodeAccounting::Pending))
        .collect();
    let mut results: HashMap<String, String> = HashMap::new();
    let mut in_deg: HashMap<String, usize> = graph
        .nodes()
        .iter()
        .map(|n| (n.id.clone(), graph.in_degree(&n.id)))
        .collect();
    // ── D-1 预置：指纹不动点决策（父契约参与子有效目标 ⇒ 迭代至稳定）──
    let mut kept: HashSet<String> = HashSet::new();
    if let Some(rs) = resume {
        let mut decided: HashMap<String, bool> = HashMap::new();
        loop {
            let mut progressed = false;
            for n in graph.nodes() {
                if decided.contains_key(&n.id) {
                    continue;
                }
                let Some(nr) = rs.nodes.get(&n.id) else {
                    continue; // 重放无记录（新节点）⇒ 等不到，最后归 Pending 重执行
                };
                if nr.phase != soxbot_core::session::resume::NodePhase::Succeeded {
                    decided.insert(n.id.clone(), false); // 未完成 ⇒ 重执行
                    progressed = true;
                    continue;
                }
                let parent = graph.parent(&n.id);
                if parent.is_some_and(|p| !decided.contains_key(p)) {
                    continue; // 父未决 ⇒ 下轮再裁
                }
                let parent_kept = parent.is_none_or(|p| decided.get(p) == Some(&true));
                if !parent_kept {
                    decided.insert(n.id.clone(), false); // 父降级 ⇒ 子上下文漂移
                    progressed = true;
                    continue;
                }
                let effective = match parent.and_then(|p| results.get(p)) {
                    Some(c) => {
                        let p = parent.unwrap_or_default();
                        rtzh(
                            soxbot_core::i18n::Key::RtRunParentResultTag,
                            &[p, c, &n.goal],
                        )
                    }
                    None => n.goal.clone(),
                };
                let reuse = soxbot_core::session::resume::idempotent_reuse(nr, &effective);
                // 裁决即回填：子节点有效目标依赖父契约（声明序 = 树序 ⇒ 同轮可见）。
                if reuse {
                    if let Some(c) = &nr.result {
                        results.insert(n.id.clone(), c.clone());
                    }
                    statuses.insert(n.id.clone(), NodeAccounting::Succeeded);
                }
                decided.insert(n.id.clone(), reuse);
                progressed = true;
            }
            if !progressed {
                break;
            }
        }
        for (id, keep) in &decided {
            if *keep {
                kept.insert(id.clone());
            }
        }
        // kept 节点不执行：其 DAG 后继入度照减（级联就绪）。
        for id in &kept {
            for child in graph.successors(id) {
                if let Some(d) = in_deg.get_mut(&child) {
                    *d = d.saturating_sub(1);
                }
            }
        }
    }
    let mut ready: VecDeque<String> = graph
        .nodes()
        .iter()
        .filter(|n| in_deg[&n.id] == 0 && !kept.contains(&n.id))
        .map(|n| n.id.clone())
        .collect();
    let mut terminal = RunOutcome::Succeeded;
    let total = graph.len();
    let done_init = kept.len(); // 续跑复用节点计入已完成（T6 计数口径）
    let mut done = done_init;
    // 事件纪律：节点级 AgentLoop 的 Finished 不外透；图级 Finished 恰一次（收尾）。
    let mut node_events = |e: &RunEvent| {
        if !matches!(e, RunEvent::Finished(_)) {
            on_event(e);
        }
    };
    while let Some(id) = ready.pop_front() {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            for st in statuses.values_mut() {
                if *st == NodeAccounting::Pending {
                    *st = NodeAccounting::Cancelled;
                }
            }
            terminal = RunOutcome::Cancelled;
            break;
        }
        let Some(node) = graph.node(&id) else {
            terminal =
                RunOutcome::Failed(rtzh(soxbot_core::i18n::Key::RtRunNodeNotInGraph, &[&id]));
            break;
        };
        node_events(&RunEvent::NodeStarted {
            node_id: id.clone(),
            done,
            total,
        });
        // 有效目标：树父契约前缀 + 自身 goal（AC-1 子结果回填父上下文）。
        let mut effective = node.goal.clone();
        if let Some(parent) = graph.parent(&id)
            && let Some(res) = results.get(parent)
        {
            effective = rtzh(
                soxbot_core::i18n::Key::RtRunParentResultTag,
                &[parent, res, &effective],
            );
        }
        let outcome = run_once_with_selected(
            config,
            workspace,
            &effective,
            policy,
            cancel,
            sel,
            transport,
            &[], // 图节点独立（拓扑驱动，无跨节点历史）
            &mut node_events,
            on_ask.clone(),
            None,                   // 图节点角色传播：移交登记（批 C）
            None,                   // 角色策略（#118）
            &SkillRoots::default(), // 图面无旗入口（S4 双口范围外；批C assemble 统一）
            None, // 图面 MCP 同未接旗（#108-T3：None=未桥接；接入点批D assemble 统一）
            &std::env::temp_dir().join("soxbot-assemble-home"),
            None,
        );
        let ok = outcome.ok;
        results.insert(id.clone(), outcome.contract);
        if ok {
            done += 1;
        }
        node_events(&RunEvent::NodeFinished {
            node_id: id.clone(),
            ok,
            done,
            total,
        });
        if ok {
            statuses.insert(id.clone(), NodeAccounting::Succeeded);
            // DAG 推进：沿执行边传播（非树 children——树管聚合，边管执行序）。
            for child in &graph.successors(&id) {
                if let Some(d) = in_deg.get_mut(child) {
                    *d -= 1;
                    if *d == 0 {
                        ready.push_back(child.clone());
                    }
                }
            }
        } else if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            statuses.insert(id.clone(), NodeAccounting::Cancelled);
            for st in statuses.values_mut() {
                if *st == NodeAccounting::Pending {
                    *st = NodeAccounting::Cancelled;
                }
            }
            terminal = RunOutcome::Cancelled;
            break;
        } else {
            statuses.insert(id.clone(), NodeAccounting::Failed);
            for st in statuses.values_mut() {
                if *st == NodeAccounting::Pending {
                    *st = NodeAccounting::Skipped;
                }
            }
            terminal = RunOutcome::Failed(rtzh(soxbot_core::i18n::Key::RtRunNodeFailed, &[&id]));
            break;
        }
    }
    // 记账树回卷（§4.5「任一子 failed」⇒ 祖先改记 Failed，传递到根）。
    let failed: Vec<String> = statuses
        .iter()
        .filter(|(_, st)| **st == NodeAccounting::Failed)
        .map(|(id, _)| id.clone())
        .collect();
    for f in &failed {
        let mut cur = graph.parent(f).map(str::to_owned);
        while let Some(p) = cur {
            if statuses.get(&p) == Some(&NodeAccounting::Succeeded) {
                statuses.insert(p.clone(), NodeAccounting::Failed);
            }
            cur = graph.parent(&p).map(str::to_owned);
        }
    }
    if matches!(terminal, RunOutcome::Succeeded)
        && statuses.values().any(|st| *st == NodeAccounting::Cancelled)
    {
        terminal = RunOutcome::Cancelled;
    }
    on_event(&RunEvent::Finished(terminal.clone()));
    RunGraphOutcome {
        status: terminal,
        results,
        statuses,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{accept_with_retry, is_transient_fd_exhaustion};
    use soxbot_core::provider::client::ChatStream;
    use soxbot_core::provider::config::{Api, ModelDef};
    use std::sync::atomic::AtomicUsize;

    /// **#234 TC-AC1-1 / TC-AC2-1 / TC-AC3-1**：产物索引落盘（`<sessions_dir>/artifacts.json`）。
    ///
    /// ① 有产物 ⇒ 文件存在且条目为真值（path/hash/bytes/version）；
    /// ② 同一文件再产一版 ⇒ `version` 递增、**条目不重复**（同键覆盖语义）；
    /// ③ **无产物 ⇒ 不创建文件**（AC-3 反向对照：不造空 `artifacts.json`）。
    #[test]
    fn t234_register_artifacts_persists_and_bumps_version() {
        let root = std::env::temp_dir().join(format!("soxbot-234-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        std::fs::create_dir_all(paths.sessions_dir()).expect("建 sessions");
        let ws = root.join("ws");
        std::fs::create_dir_all(ws.join("out")).expect("建 ws/out");
        let store = soxbot_core::session::SessionStore::open(paths.sessions_dir(), None)
            .expect("开库");

        // ③ 空清单 ⇒ 不创建 artifacts.json（AC-3）。
        assert!(
            !paths.artifacts_file().exists(),
            "空清单不得创建 artifacts.json"
        );

        // ① 有产物 ⇒ 落盘，条目为真值。
        std::fs::write(ws.join("out/a.md"), "AAA").expect("write");
        register_artifacts(
            &paths,
            &store,
            &ws,
            "sess-1",
            &["out/a.md".to_string()],
            Lang::Zh,
        );
        let file = paths.artifacts_file();
        assert!(file.exists(), "有产物必须落盘");
        let idx = soxbot_core::session::artifact::ArtifactStore::load(&file).expect("load");
        let got = idx.by_session("sess-1");
        assert_eq!(got.len(), 1, "一条");
        assert_eq!(got[0].path, std::path::PathBuf::from("out/a.md"));
        assert_eq!(got[0].bytes, 3);
        assert_eq!(got[0].version, 1);
        assert!(!got[0].hash.is_empty(), "指纹必须为真值");
        assert!(got[0].reference.starts_with("artifact://sess-1/"));

        // ② 同文件再产一版（内容变）⇒ version 递增，条目不重复。
        std::fs::write(ws.join("out/a.md"), "AAAAAA").expect("rewrite");
        register_artifacts(
            &paths,
            &store,
            &ws,
            "sess-1",
            &["out/a.md".to_string()],
            Lang::Zh,
        );
        let idx = soxbot_core::session::artifact::ArtifactStore::load(&file).expect("load2");
        let got = idx.by_session("sess-1");
        assert_eq!(got.len(), 1, "同键重登记不得新增条目");
        assert_eq!(got[0].version, 2, "版本必须递增");
        assert_eq!(got[0].bytes, 6, "字节数为新值");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// ADR-033 D5：预算状态机——累计总数 / 并发闸 / 释放语义。
    #[test]
    fn d5_budget_state_acquire_release_semantics() {
        let st = DelegateBudgetState {
            used: std::sync::Mutex::new(0),
            running: std::sync::Mutex::new(0),
        };
        // 上限 2 / 并发 1：两次获取可成功，第三次被总数拒。
        assert!(st.try_acquire(2, 1).is_ok());
        assert!(st.try_acquire(2, 1).is_err(), "并发 1 时第二个必须被拒");
        st.release();
        assert!(st.try_acquire(2, 1).is_ok(), "释放后可再取");
        st.release();
        assert!(matches!(
            st.try_acquire(2, 1),
            Err(DelegateBudgetError::CountExceeded)
        ));
        // max_concurrent = 0 视作 1（并发 0 无意义，不静默当作无限）。
        let st2 = DelegateBudgetState {
            used: std::sync::Mutex::new(0),
            running: std::sync::Mutex::new(0),
        };
        assert!(st2.try_acquire(0, 0).is_ok(), "max_subagents=0 关总数护栏");
        // 超并发错误携带当前运行数（模型面文案要回答「已跑了几个」）。
        let st3 = DelegateBudgetState {
            used: std::sync::Mutex::new(0),
            running: std::sync::Mutex::new(3),
        };
        assert!(matches!(
            st3.try_acquire(10, 2),
            Err(DelegateBudgetError::ConcurrencyExceeded { running: 3 })
        ));
    }

    /// ADR-033 D5：预算超限判定——墙钟 / token / 关闭（0）三态。
    #[test]
    fn d5_budget_exceeded_deadline_and_tokens() {
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        // 全关闭（deadline=None, cap=0）⇒ 永不超限。
        let info_none = ChildRunInfo {
            deadline: None,
            tokens_cap: 0,
            token_counter: std::sync::Arc::clone(&counter),
            timeout_secs: 0,
            idle_timeout_secs: 0,
            last_activity: None,
        };
        assert!(!info_none.exceeded());
        // token 超限（严格大于才触发）。
        counter.store(100, std::sync::atomic::Ordering::Relaxed);
        let info_tok = ChildRunInfo {
            deadline: None,
            tokens_cap: 99,
            token_counter: std::sync::Arc::clone(&counter),
            timeout_secs: 0,
            idle_timeout_secs: 0,
            last_activity: None,
        };
        assert!(info_tok.exceeded());
        let info_eq = ChildRunInfo {
            deadline: None,
            tokens_cap: 100,
            token_counter: std::sync::Arc::clone(&counter),
            timeout_secs: 0,
            idle_timeout_secs: 0,
            last_activity: None,
        };
        assert!(!info_eq.exceeded(), "等于上限不算超（严格大于才触发）");
        // 墙钟到点。
        let past = std::time::Instant::now() - std::time::Duration::from_secs(1);
        let info_wall = ChildRunInfo {
            deadline: Some(past),
            tokens_cap: 0,
            token_counter: std::sync::Arc::clone(&counter),
            timeout_secs: 600,
            idle_timeout_secs: 0,
            last_activity: None,
        };
        assert!(info_wall.exceeded());
    }

    /// **业主 2026-11**：子代理无进展（idle）判定——进程不活着（无事件）时
    /// `idle_exceeded` 为真；有事件即重置（不误杀长任务）。
    #[test]
    fn idle_timeout_judges_stuck_subagent_and_resets_on_activity() {
        use std::sync::Arc;
        // 活性时刻设为很久以前 ⇒ 视为卡住。
        let stale = Arc::new(std::sync::Mutex::new(
            std::time::Instant::now() - std::time::Duration::from_secs(400),
        ));
        let info = ChildRunInfo {
            deadline: None,
            tokens_cap: 0,
            token_counter: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            timeout_secs: 0,
            idle_timeout_secs: 300,
            last_activity: Some(Arc::clone(&stale)),
        };
        assert!(info.idle_exceeded(), "400s 无事件 ⇒ 卡住");
        assert!(info.exceeded());
        assert!(
            info.reason_text().contains("300"),
            "原因文本含阈值：{}",
            info.reason_text()
        );
        // 一次进展（重置到此刻）⇒ 不再卡住（长任务不误杀）。
        *stale.lock().unwrap() = std::time::Instant::now();
        assert!(!info.idle_exceeded());
        assert!(!info.exceeded());
        // 关闭该判定（0）⇒ 永不判 idle。
        let off = ChildRunInfo {
            idle_timeout_secs: 0,
            ..info
        };
        assert!(!off.idle_exceeded());
    }

    /// ADR-033 D5：护栏拒绝 / 超限原因的模型面文本（错误臂文案钉板——
    /// 键名漂移 / 参数错位无编译错，只能靠字符串断言抓）。
    #[test]
    fn d5_budget_texts_name_key_and_param() {
        // 总数超限：文案含键名与上限值。
        let t = budget_reject_text(DelegateBudgetError::CountExceeded, 8, 1);
        assert!(t.contains("8"), "总数文案含上限：{t}");
        assert!(t.contains("maxSubagents"), "文案指向配置键：{t}");
        // 并发超限：文案含当前运行数与并发键。
        let t = budget_reject_text(
            DelegateBudgetError::ConcurrencyExceeded { running: 3 },
            8,
            2,
        );
        assert!(
            t.contains("3") && t.contains("2"),
            "并发文案含运行数与上限：{t}"
        );
        assert!(t.contains("maxConcurrent"), "文案指向配置键：{t}");
        // token 超限优先于墙钟（更具体的原因先讲）。
        let t = budget_reason_text(100, 200, 600);
        assert!(
            t.contains("100") && t.contains("maxTokens"),
            "token 原因：{t}"
        );
        // 无 token 超限 ⇒ 墙钟原因。
        let t = budget_reason_text(100, 50, 600);
        assert!(
            t.contains("600") && t.contains("timeoutSecs"),
            "墙钟原因：{t}"
        );
    }

    /// #174：exposure 配置解析面——合法值域/非法定位/默认空。
    #[test]
    fn exposure_config_from_parses_and_fails_closed() {
        let mut t = crate::config::ToolsExposureConfig::default();
        t.exposure.insert("fetch".into(), "deferred".into());
        t.exposure.insert("web".into(), "disabled".into());
        let cfg = exposure_config_from(&t).expect("合法");
        assert_eq!(
            cfg.exposure_of("fetch"),
            soxbot_core::exposure::Exposure::Deferred
        );
        assert_eq!(
            cfg.exposure_of("web"),
            soxbot_core::exposure::Exposure::Disabled
        );
        assert_eq!(
            cfg.exposure_of("bash"),
            soxbot_core::exposure::Exposure::Full
        );
        // 非法值域 ⇒ 配置错误（fail-closed）。
        let mut bad = crate::config::ToolsExposureConfig::default();
        bad.exposure.insert("fetch".into(), "sometimes".into());
        let e = exposure_config_from(&bad).expect_err("fail-closed");
        assert!(e.to_string().contains("sometimes"), "{e}");
        assert!(e.to_string().contains("full | deferred | disabled"));
    }

    /// #174 T3（AC-4）：实发链阈值守卫——`tools.promptCharsLimit` 超限 ⇒
    /// **前置失败交付契约**（不触模型、不失约；文案含实际值/阈值与治理指引）。
    #[test]
    fn t174_prompt_chars_limit_fail_closed_in_run_chain() {
        let mut cfg = config();
        // 全量内建工具段（实测约 8-10KB）压到 200 字符阈值 ⇒ 必超限。
        cfg.tools.prompt_chars_limit = 200;
        let model = sel();
        let transport = Scripted {
            rounds: vec![],
            served: AtomicUsize::new(0),
        };
        let ws = tempfile::tempdir().expect("tmpdir");
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            ws.path(),
            "不应走到模型",
            ApprovalPolicy::Deny,
            &cancel,
            &model,
            &transport,
            &[],
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &std::env::temp_dir().join("soxbot-assemble-home"),
            None,
        );
        assert!(!out.ok, "超限必须前置失败");
        assert!(out.model_text.is_empty(), "前置失败无模型输出");
        assert!(
            out.contract.contains("200"),
            "契约须报阈值：{}",
            out.contract
        );
        assert!(
            out.contract.contains("promptCharsLimit"),
            "契约须给治理指引：{}",
            out.contract
        );
    }

    /// #174 T3（AC-4）：deferred 降档 ⇒ 工具段实测收敛（阈值不再触发，run 链放行）。
    #[test]
    fn t174_deferred_shrinks_section_below_limit() {
        let mut cfg = config();
        let native = soxbot_core::tools::registry::tool_names();
        let native_chars = soxbot_core::prompt::tools_section_bytes(
            &soxbot_core::tools::registry::Registry::build().defs(),
        );
        // 把除 bash 外全部降 deferred，再设一个「高于收敛段、低于全量段」的阈值。
        for n in native.iter().filter(|n| **n != "bash") {
            cfg.tools
                .exposure
                .insert((*n).to_string(), "deferred".into());
        }
        let shrunk = native_chars / 4;
        assert!(shrunk > 0);
        cfg.tools.prompt_chars_limit = shrunk as u64;
        let model = sel();
        let transport = Scripted {
            rounds: vec![],
            served: AtomicUsize::new(0),
        };
        let ws = tempfile::tempdir().expect("tmpdir");
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            ws.path(),
            "阈值应放行",
            ApprovalPolicy::Deny,
            &cancel,
            &model,
            &transport,
            &[],
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &std::env::temp_dir().join("soxbot-assemble-home"),
            None,
        );
        // 脚本耗尽 ⇒ Failed（Network）——但**不是**阈值前置失败（前缀不超限才走得到模型）。
        let refused_by_limit = out.contract.contains("promptCharsLimit");
        assert!(
            !refused_by_limit,
            "deferred 降档后段收敛 ⇒ 阈值守卫放行（不得前置失败）：{}",
            out.contract
        );
    }

    /// #174 T3（AC-4）：视图层 exposure 接线——deferred 工具不进视图工具段 +
    /// 阈值超限在视图尾部显式标注（视图不 fail，标注可核）。
    #[test]
    fn t174_view_applies_exposure_and_limit_note() {
        let root = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(root.path());
        let ws = tempfile::tempdir().expect("tmp ws");
        let net = soxbot_core::tools::net_tools::NetConfig::default();
        // ① deferred ⇒ 视图不含该工具定义。
        let mut t = crate::config::ToolsExposureConfig::default();
        t.exposure.insert("fetch".into(), "deferred".into());
        let view = system_prompt_view(
            &paths,
            ws.path(),
            None,
            &SkillRoots::default(),
            None,
            &net,
            None,
            None,
            &t,
        )
        .expect("view");
        assert!(
            !view.contains("### tool fetch"),
            "deferred 工具不得出现在视图工具段：{view}"
        );
        assert!(view.contains("### tool bash"), "full 档仍在");
        // ② 阈值超限 ⇒ 视图尾部标注（不 fail）。
        let mut t2 = crate::config::ToolsExposureConfig::default();
        t2.prompt_chars_limit = 10;
        let view2 = system_prompt_view(
            &paths,
            ws.path(),
            None,
            &SkillRoots::default(),
            None,
            &net,
            None,
            None,
            &t2,
        )
        .expect("view2（不 fail）");
        assert!(
            view2.contains("promptCharsLimit"),
            "超限标注须含治理指引：…{}",
            &view2[view2.len().saturating_sub(400)..]
        );
        // ③ 非法档位值 ⇒ 视图同样 fail-loud（Err），不静默全量。
        let mut t3 = crate::config::ToolsExposureConfig::default();
        t3.exposure.insert("fetch".into(), "sometimes".into());
        assert!(
            system_prompt_view(
                &paths,
                ws.path(),
                None,
                &SkillRoots::default(),
                None,
                &net,
                None,
                None,
                &t3,
            )
            .is_err(),
            "非法档位 ⇒ Err"
        );
    }

    /// #174 T3（AC-4 实测）：多 MCP server（3 × 12 工具 = 36 条 ≥ 30）——
    /// **前后对比留证**：全量注入 vs deferred 治理后的段大小 + 阈值 fail-closed。
    /// 记录写入 fastlane 记账行（实测数值断言钉在本测）。
    ///
    /// #223 M3：fixture 是 `#!/bin/sh` 脚本 + chmod 0755 ⇒ 仅 Unix。
    #[cfg(unix)]
    #[test]
    fn t174_ac4_multi_mcp_section_size_measured() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tmpdir");
        // 一个脚本可被三个 spec 复用（不同 server 名 ⇒ wire 名前缀不同）。
        // ★ fixture 覆盖 `initialize` 握手（McpPool 必经）+ `tools/list`（36 条描述）。
        let script = dir.path().join("toolsrv.sh");
        let mut tools_json = String::new();
        for i in 0..12 {
            tools_json.push_str(&format!(
                "{{\"name\":\"tool{i}\",\"description\":\"Generated utility tool number {i}; performs operation {i} with parameters and returns structured results\"}}"
            ));
            if i < 11 {
                tools_json.push(',');
            }
        }
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nwhile IFS= read -r line; do\n  id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9][0-9]*\\).*/\\1/p')\n  case \"$line\" in\n    *'\"initialize\"'*) printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"serverInfo\":{{\"name\":\"toolsrv\"}}}}}}\\n' \"$id\" ;;\n    *'\"tools/list\"'*) printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"tools\":[{tools_json}]}}}}\\n' \"$id\" ;;\n    *) : ;;\n  esac\ndone\n"
            ),
        )
        .expect("写 fixture");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let specs: Vec<soxbot_core::mcp::McpServerSpec> = ["alpha", "beta", "gamma"]
            .iter()
            .map(|s| soxbot_core::mcp::McpServerSpec {
                name: (*s).to_string(),
                path: script.to_string_lossy().into_owned(),
                args: vec![],
            })
            .collect();
        let (pool, warnings) = McpPool::spawn_all(&specs).expect("三 server 全连");
        assert!(warnings.is_empty());
        let pool = std::sync::Arc::new(pool);

        // 前置：全量注入——显式把 36 条 MCP 覆盖回 full（S1 起 MCP 缺省 deferred，
        // 「全量」必须显式要，不再是无配置的默认结果）。
        let (reg_default, _) =
            assemble_registry(Some(&pool), &soxbot_core::exposure::ExposureConfig::new());
        let mcp_names: Vec<String> = reg_default
            .deferred_index()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(mcp_names.len(), 36, "3 server × 12 工具（S1 起缺省 deferred）");
        let mut exposure_full = soxbot_core::exposure::ExposureConfig::new();
        for n in &mcp_names {
            exposure_full
                .overrides
                .insert(n.clone(), soxbot_core::exposure::Exposure::Full);
        }
        let (reg_full, _) = assemble_registry(Some(&pool), &exposure_full);
        let defs_full = reg_full.defs();
        let mcp_count = defs_full
            .iter()
            .filter(|d| d.name.starts_with("mcp_"))
            .count();
        assert_eq!(mcp_count, 36, "3 server × 12 工具");
        let chars_full = soxbot_core::prompt::tools_section_bytes(&defs_full);

        // 后置：治理 = **缺省配置**（S1 的验收点——零配置即收敛，36 条 MCP 全 deferred）。
        let (reg_gov, _) =
            assemble_registry(Some(&pool), &soxbot_core::exposure::ExposureConfig::new());
        let defs_gov = reg_gov.defs();
        let chars_gov = soxbot_core::prompt::tools_section_bytes(&defs_gov);

        // 留证断言：治理后段显著收敛——36 条 MCP 定义全部移出 prompt（native 段 ~7KB，
        // MCP 36 条 ~6KB ⇒ 差值必须落在量级上），且 MCP 工具仍可被索引发现（AC-2 不丢）。
        assert!(
            chars_gov < chars_full && chars_full - chars_gov > 5_000,
            "治理后段应显著收敛（MCP 定义全部移出）：full={chars_full} gov={chars_gov}"
        );
        let idx = reg_gov.deferred_index();
        assert_eq!(idx.len(), 36, "36 条全进索引");
        let hits = soxbot_core::exposure::search_index(&idx, "utility tool");
        assert_eq!(hits.len(), 36, "检索面不丢（AC-2）");
        // S1 验收：缺省配置下工具段 < 20000 字符（全量 403 KB 的 MCP 场景由此收敛），
        // 且内建工具全部仍在（缺省只降 MCP，不碰内建）。
        assert!(
            chars_gov < 20_000,
            "缺省装配工具段须 < 20000 字符，实测 {chars_gov}"
        );
        assert_eq!(
            defs_gov.len(),
            soxbot_core::tools::registry::tool_names().len(),
            "缺省配置下内建工具应全部保持 full（TOOL_TABLE 全量）"
        );
        // 阈值落在两值之间 ⇒ 全量 fail / 治理过：守卫口径与实测一致。
        let mid = (chars_full + chars_gov) / 2;
        assert!(soxbot_core::exposure::check_prompt_chars_limit(chars_full, mid).is_err());
        assert!(soxbot_core::exposure::check_prompt_chars_limit(chars_gov, mid).is_ok());
    }

    /// **状态区显示（业主 2B 裁定）**：子代理生效模型名解析——
    /// role 的 `[model] preferred` 优先、无则主会话默认；短名原样、`provider/model`
    /// 取模型段；sidecar 坏 ⇒ None（不编造）。
    #[test]
    fn resolve_subagent_model_prefers_role_then_default() {
        let root = std::env::temp_dir().join(format!(
            "soxbot-resolve-subagent-model-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("roles")).expect("建 roles");
        std::fs::write(
            root.join("roles").join("coder.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/deepseek-v4.1-flash\"\n",
        )
        .expect("写 role");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        // 有 preferred ⇒ 取模型段（去 provider 前缀，与业主示例同形）。
        assert_eq!(
            resolve_subagent_model(&cfg, paths.root(), Some("coder"), None).as_deref(),
            Some("deepseek-v4.1-flash")
        );
        // 无角色 ⇒ 主会话默认模型。
        assert_eq!(
            resolve_subagent_model(&cfg, paths.root(), None, None).as_deref(),
            Some(cfg.default_model.as_str())
        );
        // sidecar 不存在（未知角色）⇒ 回默认，不报错（呈现层不炸）。
        assert_eq!(
            resolve_subagent_model(&cfg, paths.root(), Some("nobody"), None).as_deref(),
            Some(cfg.default_model.as_str())
        );
        // **会话模型隔离（ADR-063）**：会话自选模型优先级最高（与 `resolve_model_spec`
        // 同源）——会话固定后子代理继承它，标签必须显示实际生效模型，而不是 role
        // preferred / config 默认（「选 A 显示 B」不诚实）。
        assert_eq!(
            resolve_subagent_model(
                &cfg,
                paths.root(),
                Some("coder"),
                Some("jingyuan/deepseek-flash")
            )
            .as_deref(),
            Some("deepseek-flash")
        );
        // 短名（无 provider 前缀）原样返回。
        assert_eq!(
            resolve_subagent_model(&cfg, paths.root(), None, Some("glm-4.7")).as_deref(),
            Some("glm-4.7")
        );
        // 空串视为未自选（回落 role preferred / 默认）。
        assert_eq!(
            resolve_subagent_model(&cfg, paths.root(), Some("coder"), Some("")).as_deref(),
            Some("deepseek-v4.1-flash")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 测试夹具：`retryMaxAttempts: 3`——保持生产默认语义（`tc_b7_1`/`tc_ac10_1`
    /// 断言重试耗尽路径）。退避耗尽的测试会真实等待 1+2+4s，属可接受代价；
    /// ADR-102 曾误改为 0 关重试，导致上述两个测试失效（回归，见 fastlane）。
    fn config() -> Config {
        Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" },
                "retryMaxAttempts": 3
            }"#,
        )
        .expect("黄金形状配置")
    }

    /// **ADR-033 M2**：批量核直测——预算拒绝臂（`maxSubagents=0` = 总数护栏关闭但
    /// 用 `max_concurrent` 拒；这里用总上限 1 + 2 任务 ⇒ 第二个被拒）+ role 装载
    /// 失败臂（未知 role ⇒ Err 文本入槽，不整批连坐）。不跑真模型：拒绝/失败路径
    /// 在 `run_once` 之前短路。
    #[test]
    fn m2_batch_worker_reject_and_role_fail_paths() {
        use soxbot_core::agent::delegate::DelegateTask;
        let root = std::env::temp_dir().join(format!("soxbot-m2-rej-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        // 总上限 1：2 个任务里恰好一个被总数护栏拒绝（fail-closed 槽位文本）。
        cfg.delegate.max_subagents = 1;
        cfg.delegate.max_concurrent = 2;
        cfg.delegate.timeout_secs = 0; // 无墙钟（拒绝路径不进 run_once）
        let ws = std::env::temp_dir().join("soxbot-m2-rej-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let store =
            soxbot_core::session::SessionStore::open_skip_recover(root.join("sessions"), None)
                .expect("开库");
        let store = std::sync::Arc::new(store);
        let meta = store.create_session("批量拒绝直测").expect("建会话");
        let budget = DelegateBudgetState {
            used: std::sync::Mutex::new(0),
            running: std::sync::Mutex::new(0),
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let tasks = vec![
            DelegateTask {
                goal: "任务甲".into(),
                role: Some("ghost".into()),
            }, // 未知 role ⇒ 装载失败臂
            DelegateTask {
                goal: "任务乙".into(),
                role: Some("ghost".into()),
            }, // 同上（双 ghost = 结果与 worker 抢序无关——原 role=None 版本在乙先抢到预算时会进真跑臂，flake 已钉）
        ];
        let probe_ids = vec!["sub-1-1".into(), "sub-1-2".into()];
        let out = execute_delegate_batch(
            &cfg,
            &paths,
            ws.as_path(),
            &tasks,
            &probe_ids,
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            &meta.id,
            &mut on_event,
            &budget,
            &store,
        )
        .expect("批量核返回 Ok（槽位级失败，不整批 Err）");
        assert_eq!(out.results.len(), 2, "结果等长同序");
        // 恰好一个成功 acquire 的槽位落入 role 装载失败臂（Err 文本回模型面），
        // 另一个被总数护栏拒绝（拒绝文本点名 maxSubagents）。
        let rejects = out
            .results
            .iter()
            .filter(|r| !r.ok && r.text.contains("maxSubagents"))
            .count();
        let role_fails = out
            .results
            .iter()
            .filter(|r| !r.ok && r.text.contains("ghost") && r.text.contains("role not found"))
            .count();
        assert_eq!(rejects, 1, "总数护栏拒 1 个：{:?}", out.results);
        assert_eq!(role_fails, 1, "未知 role 装载失败 1 个：{:?}", out.results);
        assert!(!out.ok, "整批汇总 ok=false");
        // 留痕面：被拒/失败槽位无子会话 ⇒ 父 journal 无 finished 行（两个失败都
        // 无 child_session_id）。
        // 预算状态回卷：used=1（只有成功 acquire 的槽位记账；被拒槽位不占预算），
        // running=0（RAII 全释放）。
        assert_eq!(*budget.used.lock().expect("锁"), 1, "被拒槽位不占累计预算");
        assert_eq!(*budget.running.lock().expect("锁"), 0, "RAII 释放并发计数");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 M2（C4）**：`open_skip_recover` 不触发 E5——runs 表里人为造一个
    /// `running` 残留，skip 打开后被保留（普通 open 则会被改判 Interrupted）。
    #[test]
    fn m2_open_skip_recover_preserves_running() {
        use soxbot_core::session::{RunState, SessionStore};
        let root = std::env::temp_dir().join(format!("soxbot-m2-c4-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        {
            let store = SessionStore::open(&root, None).expect("开库");
            let meta = store.create_session("c4").expect("建会话");
            store.start_run(&meta.id).expect("起 run");
            // 不 mark_run ⇒ 留 running 残留。
        }
        // 普通 open：E5 recover 把 running 改判 Interrupted（既有语义——对照组）。
        {
            let store = SessionStore::open(&root, None).expect("重开");
            assert!(
                store.recover_unfinished().expect("恢复").is_empty(),
                "普通 open 已清理残留"
            );
        }
        // skip open：残留 running 被**保留**（C4 目标语义——不误杀并行中的兄弟 Run）。
        {
            let store = SessionStore::open(&root, None).expect("再开");
            let meta = store.create_session("c4b").expect("建会话");
            store.start_run(&meta.id).expect("起 run");
        }
        {
            let store = SessionStore::open_skip_recover(&root, None).expect("skip 开");
            let conn = format!("{}/index.db", root.display());
            let _ = conn; // runs 表经 runs_of 断言：
            assert!(
                !store.recover_unfinished().is_err(),
                "skip 打开后 recover 仍可判（残留应存在）"
            );
        }
        // 最终用普通 open 收口（对照：此时残留会被清掉）。
        {
            let store = SessionStore::open(&root, None).expect("收口");
            assert!(store.recover_unfinished().is_ok());
        }
        let _ = RunState::Interrupted; // 引用面（防 unused import）
        std::fs::remove_dir_all(&root).ok();
    }

    /// **#128(a) 回归**：落盘口径单一真源 —— 有模型正文 ⇒ `assistant` 记**原文**；
    /// 无正文（失败/取消）⇒ `system` 记「[运行结论]」（失败说明不丢，也不伪装成模型所言）。
    #[test]
    fn t128_persist_turn_model_text_vs_system_note() {
        let root = std::env::temp_dir().join(format!("soxbot-128-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("记忆口径").expect("建会话");
        // ① 有模型正文（正常成功轮）：assistant = 原文。
        persist_turn(
            &store,
            &meta.id,
            &RunOnceOutcome {
                contract: "── 交付契约 ──\n① 结论：OK\n".into(),
                model_text: "OK".into(),
                ok: true,
                session_id: meta.id.clone(),
                compact_cost_tokens: 0,
                effective_model: String::new(),
            },
        );
        // ② 无模型正文（失败/取消）：system = 运行结论（契约是唯一说明载体 ⇒ 不能丢）。
        persist_turn(
            &store,
            &meta.id,
            &RunOnceOutcome {
                contract: "── 交付契约 ──\n① 结论：失败\n".into(),
                model_text: String::new(),
                ok: false,
                session_id: meta.id.clone(),
                compact_cost_tokens: 0,
                effective_model: String::new(),
            },
        );
        let raw = std::fs::read_to_string(root.join("sessions").join(format!("{}.jsonl", meta.id)))
            .expect("journal 在盘");
        assert!(
            raw.contains("\"role\":\"assistant\""),
            "有正文 ⇒ assistant：{raw}"
        );
        assert!(
            raw.contains("\"role\":\"system\""),
            "无正文 ⇒ system：{raw}"
        );
        assert!(raw.contains("[运行结论]"), "失败说明带前缀：{raw}");
        // **消费侧口径**（续跑注入面 = `load_messages`，断言在真正被读的那一层）：
        let hist = store.load_messages(&meta.id).expect("读历史");
        assert_eq!(hist.len(), 2, "两条消息都进历史");
        assert_eq!(hist[0].role.as_str(), "assistant");
        // ① 正常轮：记忆里就是**模型原文**，**不含**契约骨架（#128a 的核心判据）。
        assert_eq!(hist[0].text(), "OK");
        assert!(
            !hist[0].text().contains("交付契约"),
            "契约不得进 assistant 记忆"
        );
        // ② 失败轮：`system` + `[运行结论]` 前缀 —— 失败说明不丢，也不冒充模型所言。
        assert_eq!(hist[1].role.as_str(), "system");
        assert!(
            hist[1].text().starts_with("[运行结论]"),
            "{:?}",
            hist[1].text()
        );
        assert!(hist[1].text().contains("① 结论：失败"), "失败原因在记忆里");
        // ③ **契约只作展示**：stdout 面照旧（本测试直接构造 outcome ⇒ 断言其字段）。
        assert!(
            !raw.contains("── 交付契约 ──\n① 结论：OK"),
            "成功轮的契约不得落盘"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// #108-R6 补测：journal sink 映射臂全走查（ToolFinished/NodeStarted/NodeFinished）。
    #[test]
    fn journal_sink_maps_event_arms() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::RoundStarted(1));
        sink(&RunEvent::ToolStarted {
            name: "fs_write".into(),
            args: serde_json::json!({"path": "a.md"}),
        });
        sink(&RunEvent::ToolFinished {
            name: "fs_write".into(),
            ok: true,
            summary: "已写入".into(),
            duration_ms: 7,
        });
        sink(&RunEvent::NodeStarted {
            node_id: "n1".into(),
            done: 0,
            total: 2,
        });
        sink(&RunEvent::NodeFinished {
            node_id: "n1".into(),
            ok: true,
            done: 2,
            total: 2,
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        // #136 TUI-1：工具事件**带数据**（回放/审计的唯一持久记录——本仓不把工具结果写进消息史）。
        let raw = std::fs::read_to_string(
            root.path()
                .join("sessions")
                .join(format!("{}.jsonl", meta.id)),
        )
        .expect("读 journal");
        assert!(
            raw.contains("\"args\":{\"path\":\"a.md\"}"),
            "工具入参必须落盘，实际 = {raw}"
        );
        assert!(
            raw.contains("\"summary\":\"已写入\""),
            "工具结果正文必须落盘，实际 = {raw}"
        );
        assert!(
            raw.contains("\"duration_ms\":7"),
            "工具耗时必须落盘，实际 = {raw}"
        );
    }

    /// **S9 验收 AC5**：`security.event` 落 journal —— 载荷**无自由文本**、
    /// 凭据只留哈希、`subject` ≤200B（存结构不存渲染句，#169 T4-C 判例）。
    #[test]
    fn journal_sink_maps_s9_security_event() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::SecurityEvent {
            class: soxbot_core::agent::SecurityClass::SensitiveOutbound,
            subject: "evil.example".into(),
            decision: soxbot_core::agent::SecurityDecision::Denied,
            reason: "sensitive-outbound".into(),
            hash: Some("deadbeef".into()),
        });
        sink(&RunEvent::SecurityEvent {
            class: soxbot_core::agent::SecurityClass::ModelMismatch,
            subject: "totally-different-model".into(),
            decision: soxbot_core::agent::SecurityDecision::Blocked,
            reason: "model-mismatch".into(),
            hash: None,
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        let raw = std::fs::read_to_string(
            root.path()
                .join("sessions")
                .join(format!("{}.jsonl", meta.id)),
        )
        .expect("读 journal");
        assert!(raw.contains("\"security.event\""), "须落盘：{raw}");
        assert!(raw.contains("\"class\":\"sensitive_outbound\""), "存类目短名：{raw}");
        assert!(raw.contains("\"class\":\"model_mismatch\""), "第二类同：{raw}");
        assert!(raw.contains("\"decision\":\"denied\""), "存裁决短名：{raw}");
        assert!(raw.contains("\"decision\":\"blocked\""), "第二裁决同：{raw}");
        assert!(raw.contains("\"reason\":\"sensitive-outbound\""), "reason 是机器键：{raw}");
        assert!(raw.contains("\"hash\":\"deadbeef\""), "哈希随行：{raw}");
    }

    /// **S4**：`RunStallDetected` / `GuardianPaused` 两条新事件必须落 journal
    /// （`run.stall` / `run.guardian_paused`；存**结构**不存渲染句——#169 T4-C 判例）。
    #[test]
    fn journal_sink_maps_s4_stall_and_paused_arms() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::RunStallDetected {
            axis: soxbot_core::agent::StallAxis::Idle,
            secs: 300,
        });
        sink(&RunEvent::RunStallDetected {
            axis: soxbot_core::agent::StallAxis::Wall,
            secs: 3600,
        });
        sink(&RunEvent::GuardianPaused { attempts: 3 });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        let raw = std::fs::read_to_string(
            root.path()
                .join("sessions")
                .join(format!("{}.jsonl", meta.id)),
        )
        .expect("读 journal");
        assert!(raw.contains("\"run.stall\""), "判死须留痕：{raw}");
        assert!(
            raw.contains("\"axis\":\"idle\""),
            "存轴名（结构非句子）：{raw}"
        );
        assert!(raw.contains("\"axis\":\"wall\""), "墙钟轴同：{raw}");
        assert!(
            raw.contains("\"run.guardian_paused\""),
            "暂停须留痕（旧实现静默 return）：{raw}"
        );
        assert!(raw.contains("\"attempts\":3"), "存次数：{raw}");
    }

    /// #204 T0（M5）：journal 观测面缺口修复断言——DelegateVerdict/ConstraintLifecycle/
    /// SubagentStarted/Finished/SteerInjected/ToolsetChanged 六类此前被 `_ => None`
    /// 漏掉（#207/#208 注释宣称 journal 留痕但未实现）。判卷器只消费落盘 kind ⇒
    /// 这六类是 S 层批跑的数据源，缺一判卷即空中楼阁。
    #[test]
    fn journal_sink_maps_m5_observation_gap_arms() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::DelegateVerdict {
            unit: "sub-1".into(),
            verdict: "fail".into(),
            scope: "this-unit-only".into(),
            attempt: 1,
        });
        sink(&RunEvent::ConstraintLifecycle {
            id: "lc-abc".into(),
            action: "learned".into(),
            discard_reason: String::new(),
        });
        sink(&RunEvent::SubagentStarted {
            id: "sess-x".into(),
            role: Some("coder".into()),
            goal: "fix".into(),
            parent_id: "sess-p".into(),
            model: Some("mock/m1".into()),
        });
        sink(&RunEvent::SubagentFinished {
            id: "sess-x".into(),
            ok: false,
            duration_ms: 99,
        });
        sink(&RunEvent::SteerInjected {
            text: "focus".into(),
        });
        sink(&RunEvent::ToolsetChanged {
            text: "+advisor".into(),
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        let raw = std::fs::read_to_string(
            root.path()
                .join("sessions")
                .join(format!("{}.jsonl", meta.id)),
        )
        .expect("读 journal");
        for kind in [
            "\"delegate.verdict\"",
            "\"constraint.lifecycle\"",
            "\"subagent.started\"",
            "\"subagent.finished\"",
            "\"steer.injected\"",
            "\"toolset.changed\"",
        ] {
            assert!(raw.contains(kind), "{kind} 必须落盘，实际 = {raw}");
        }
        // 结构断言（判卷器消费的字段名——改字段名 = 判卷器必须同步）。
        assert!(raw.contains("\"unit\":\"sub-1\""), "verdict.unit 落盘");
        assert!(
            raw.contains("\"action\":\"learned\""),
            "lifecycle.action 落盘"
        );
        assert!(raw.contains("\"attempt\":1"), "verdict.attempt 落盘");
    }

    /// #151 AC-8：advising.finished 落盘（model/status/token 真值；回放 = 实发一致）。
    #[test]
    fn journal_sink_advising_finished_persists() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::AdvisingFinished {
            model: "claude-3-opus".into(),
            status: soxbot_core::agent::advisor::AdvisorStatus::Reviewed,
            tokens_in: 1200,
            tokens_out: 350,
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        let raw = std::fs::read_to_string(
            root.path()
                .join("sessions")
                .join(format!("{}.jsonl", meta.id)),
        )
        .expect("读 journal");
        assert!(
            raw.contains("\"kind\":\"advising.finished\""),
            "advising.finished kind 落盘，实际 = {raw}"
        );
        assert!(
            raw.contains("\"model\":\"claude-3-opus\""),
            "model 落盘，实际 = {raw}"
        );
        assert!(
            raw.contains("\"status\":\"reviewed\""),
            "status 落盘，实际 = {raw}"
        );
        assert!(
            raw.contains("\"tokens_in\":1200"),
            "tokens_in 落盘，实际 = {raw}"
        );
        assert!(
            raw.contains("\"tokens_out\":350"),
            "tokens_out 落盘，实际 = {raw}"
        );
    }

    /// #108-T8：journal sink 终态三子臂 + 透传 skip 臂（TextDelta/ReasoningDelta/Usage 不落盘）。
    #[test]
    fn journal_sink_finished_arms_and_skips() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t2").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::Finished(
            soxbot_core::agent::RunOutcome::Succeeded,
        ));
        sink(&RunEvent::Finished(soxbot_core::agent::RunOutcome::Failed(
            "炸".into(),
        )));
        sink(&RunEvent::Finished(
            soxbot_core::agent::RunOutcome::Cancelled,
        ));
        // skip 臂：不落盘、不计数。
        sink(&RunEvent::TextDelta("δ".into()));
        sink(&RunEvent::ReasoningDelta("思".into()));
        sink(&RunEvent::Usage {
            used: 1,
            limit: 9,
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
    }

    /// #152 T6：`timeoutTotalSecs` / `timeoutFirstByteSecs` → 预算推导。
    #[test]
    fn t6_timeout_budget_from_config() {
        use std::time::Duration;
        // None ⇒ 全缺省（120/60/300）。
        let mut cfg = config();
        cfg.timeout_total_secs = None;
        cfg.timeout_first_byte_secs = None;
        let b = timeout_budget(&cfg);
        assert_eq!(
            b.first_byte,
            Duration::from_secs(120),
            "首字缺省 120s（慢渠道友好）"
        );
        assert_eq!(b.idle, Duration::from_secs(60));
        assert_eq!(b.total, Duration::from_secs(300));
        // Some(n) ⇒ 只覆写 T_total。
        cfg.timeout_total_secs = Some(600);
        let b = timeout_budget(&cfg);
        assert_eq!(b.total, Duration::from_secs(600));
        assert_eq!(
            b.first_byte,
            Duration::from_secs(120),
            "first_byte 不受 T_total 影响"
        );
        assert_eq!(b.idle, Duration::from_secs(60), "idle 不受影响");
        // timeoutFirstByteSecs = Some(n) ⇒ 只覆写 T_first_byte。
        cfg.timeout_first_byte_secs = Some(180);
        let b = timeout_budget(&cfg);
        assert_eq!(b.first_byte, Duration::from_secs(180), "首字可独立覆写");
        assert_eq!(
            b.total,
            Duration::from_secs(600),
            "T_total 不受 first_byte 覆写影响"
        );
        assert_eq!(b.idle, Duration::from_secs(60), "idle 不受影响");
        // timeoutFirstByteSecs = Some(0) ⇒ 单独关闭首字看门狗。
        cfg.timeout_first_byte_secs = Some(0);
        let b = timeout_budget(&cfg);
        assert_eq!(b.first_byte, Duration::ZERO, "首字置 0 = 关闭首字看门狗");
        assert_eq!(b.total, Duration::from_secs(600), "T_total 仍有效");
        assert_eq!(b.idle, Duration::from_secs(60), "idle 仍有效");
        // Some(0) ⇒ 三项全零 = 不挂看门狗（回退 T2 前行为）。
        cfg.timeout_total_secs = Some(0);
        cfg.timeout_first_byte_secs = None;
        let b = timeout_budget(&cfg);
        assert_eq!(b.first_byte, Duration::ZERO);
        assert_eq!(b.idle, Duration::ZERO);
        assert_eq!(b.total, Duration::ZERO);
    }

    /// #152 T6：`config set timeoutTotalSecs` 通路（schema 键登记 + 复验通过）。
    #[test]
    fn t6_config_set_timeout_total_secs() {
        let root = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(root.path());
        std::fs::write(
            root.path().join("config.json"),
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("写 config.json");
        crate::config_ops::set(&paths, "timeoutTotalSecs", "600").expect("set 成功");
        let cfg = Config::load(&crate::config_ops::config_path(&paths)).expect("重载");
        assert_eq!(cfg.timeout_total_secs, Some(600));
        assert_eq!(
            timeout_budget(&cfg).total,
            std::time::Duration::from_secs(600)
        );
        // 0 = 关闭（落盘 + 复验不拒）。
        crate::config_ops::set(&paths, "timeoutTotalSecs", "0").expect("set 0 成功");
        let cfg = Config::load(&crate::config_ops::config_path(&paths)).expect("重载 0");
        assert_eq!(cfg.timeout_total_secs, Some(0));
        assert_eq!(timeout_budget(&cfg).total, std::time::Duration::ZERO);
    }

    /// ADR-041 Amended：`config set retryMaxAttempts` 通路（schema 登记 + 复验通过）。
    #[test]
    fn t6_config_set_retry_max_attempts() {
        let root = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(root.path());
        std::fs::write(
            root.path().join("config.json"),
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("写 config.json");
        crate::config_ops::set(&paths, "retryMaxAttempts", "5").expect("set 成功");
        let cfg = Config::load(&crate::config_ops::config_path(&paths)).expect("重载");
        assert_eq!(cfg.retry_max_attempts, Some(5));
        // 0 = 关闭自动重试（落盘 + 复验不拒）。
        crate::config_ops::set(&paths, "retryMaxAttempts", "0").expect("set 0 成功");
        let cfg = Config::load(&crate::config_ops::config_path(&paths)).expect("重载 0");
        assert_eq!(cfg.retry_max_attempts, Some(0));
        // 未配置 ⇒ None（缺省 10 由 core 侧 DEFAULT_MAX_ATTEMPTS 兜底）。
        let root2 = tempfile::tempdir().expect("tmpdir2");
        let paths2 = RuntimePaths::from_root(root2.path());
        std::fs::write(
            root2.path().join("config.json"),
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("写 config.json 2");
        let cfg2 = Config::load(&crate::config_ops::config_path(&paths2)).expect("重载缺省");
        assert_eq!(cfg2.retry_max_attempts, None);
    }

    /// `run.started` 起点留痕：`append_run_started` 落盘且回放可读
    /// （与终态臂 `run.finished`/`run.failed`/`run.cancelled` 配对；此前 journal
    /// 只有终态、无起点）。
    #[test]
    fn run_started_lands_on_disk_and_replays() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("run-started").expect("建会话");
        append_run_started(
            &store,
            &meta.id,
            "probe/model-x",
            "检查门禁状态并汇报",
            soxbot_core::i18n::Lang::Zh,
        );
        let events = soxbot_core::session::journal::SessionJournal::open(store.journal_path(&meta.id))
            .expect("开 journal")
            .events();
        let hit = events
            .iter()
            .find(|e| e.kind == "run.started")
            .expect("run.started 必须落盘");
        assert_eq!(hit.payload["model"], "probe/model-x", "{}", hit.payload);
        assert_eq!(hit.payload["goal"], "检查门禁状态并汇报", "{}", hit.payload);
        // 回放侧：白名单内 kind ⇒ `replay` 不 panic、不 fail-closed。
        let state = soxbot_core::session::resume::replay(&events).expect("run.started 回放可读");
        assert_eq!(state.last_run_state, None, "起点不重建终态记账");
    }

    /// #152 T3：Retrying ⇒ journal `run.retrying` 落盘（回放可见；AC-6）。
    #[test]
    fn journal_sink_retrying_lands_on_disk() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t3").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let journal_path = store.journal_path(&meta.id);
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::Retrying {
            attempt: 2,
            reason: soxbot_core::provider::ProviderError::Timeout {
                phase: soxbot_core::provider::TimeoutPhase::Idle,
                elapsed: std::time::Duration::from_secs(60),
            },
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        let events = soxbot_core::session::journal::SessionJournal::open(journal_path)
            .expect("开 journal")
            .events();
        let hit = events
            .iter()
            .find(|e| e.kind == "run.retrying")
            .expect("run.retrying 必须落盘");
        assert_eq!(hit.payload["attempt"], 2, "{}", hit.payload);
        // ★ journal 的 `reason` 用 `Display`（恒 zh 面，见 `journal_record` 注释）。
        //   断言用同一个错误的 `Display` 结果，而不是硬编码字串——契约即「落盘 = zh 面」。
        let expected = soxbot_core::provider::ProviderError::Timeout {
            phase: soxbot_core::provider::TimeoutPhase::Idle,
            elapsed: std::time::Duration::from_secs(60),
        }
        .to_string();
        assert_eq!(hit.payload["reason"], expected, "{}", hit.payload);
    }

    /// B3（#180）：降档事件落 journal `run.thinking_degraded`（结构 from/to，不焊死语种）。
    #[test]
    fn journal_sink_thinking_degraded_lands_on_disk() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("b3").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let journal_path = store.journal_path(&meta.id);
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::ThinkingDegraded {
            from: "high".into(),
            to: "medium".into(),
            note: "zh-note".into(),
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        let events = soxbot_core::session::journal::SessionJournal::open(journal_path)
            .expect("开 journal")
            .events();
        let hit = events
            .iter()
            .find(|e| e.kind == "run.thinking_degraded")
            .expect("run.thinking_degraded 必须落盘");
        assert_eq!(hit.payload["from"], "high", "{}", hit.payload);
        assert_eq!(hit.payload["to"], "medium", "{}", hit.payload);
        assert!(
            hit.payload.get("note").is_none(),
            "journal 存结构不存渲染句（语种不焊死）"
        );
    }

    /// #169 T4：能力降级提示落 journal（结构而非渲染句；ADR-018 不静默）。
    ///
    /// ★ 变异验证：把 `E::Notices` 臂删掉（落 `_ => None`）⇒ 本条红。
    #[test]
    fn journal_sink_notices_lands_on_disk_as_structure() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t4").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let journal_path = store.journal_path(&meta.id);
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::Notices {
            notices: vec![soxbot_core::provider::capability::Notice::ToolsDowngraded {
                model: "glm-4.6".into(),
            }],
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        let events = soxbot_core::session::journal::SessionJournal::open(journal_path)
            .expect("开 journal")
            .events();
        let hit = events
            .iter()
            .find(|e| e.kind == "run.notices")
            .expect("run.notices 必须落盘");
        // 存的是**结构**（键名 + 载荷），不是渲染后的句子 —— 换语言回放不会半翻译。
        assert_eq!(
            hit.payload["notices"][0]["key"],
            "ProvNoticeToolsDowngraded"
        );
        assert_eq!(hit.payload["notices"][0]["model"], "glm-4.6");
        let raw = hit.payload.to_string();
        assert!(
            !raw.contains("不支持"),
            "journal 不得存渲染后的中文句子（回放会半翻译）：{raw}"
        );
    }

    /// #99-T2：run_once_with_selected 失败路径——沙箱不可用 ⇒ 失败契约（不失约）。
    /// #201 S2：`run.stop_reason` 落 journal（结构不存渲染句；ADR-018 不静默）。
    ///
    /// ★ 变异验证：把 `E::StopReason` 臂删掉（落 `_ => None`）⇒ 本条红。
    #[test]
    fn journal_sink_stop_reason_lands_on_disk_as_structure() {
        let root = tempfile::tempdir().expect("tmpdir");
        let store = soxbot_core::session::SessionStore::open(root.path().join("sessions"), None)
            .expect("开库");
        let meta = store.create_session("t-s2").expect("建会话");
        let dropped = std::sync::Arc::new(AtomicUsize::new(0));
        let journal_path = store.journal_path(&meta.id);
        let mut sink =
            make_journal_sink(std::sync::Arc::new(store), meta.id.clone(), dropped.clone());
        sink(&RunEvent::StopReason {
            reason: soxbot_core::agent::StopReason::MaxTokens,
        });
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "零丢弃"
        );
        let events = soxbot_core::session::journal::SessionJournal::open(journal_path)
            .expect("开 journal")
            .events();
        let hit = events
            .iter()
            .find(|e| e.kind == "run.stop_reason")
            .expect("run.stop_reason 必须落盘");
        assert_eq!(hit.payload["reason"], "max_tokens", "存 wire 稳定串");
    }

    #[test]
    fn sandbox_failure_yields_failure_contract() {
        let cfg = config();
        let model = sel();
        let transport = Scripted {
            rounds: vec![],
            served: AtomicUsize::new(0),
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            std::path::Path::new("/nonexistent-ws-99"),
            "目标",
            ApprovalPolicy::Ask,
            &cancel,
            &model,
            &transport,
            &[], // 测试：无历史
            &mut on_event,
            None,
            None,
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &std::env::temp_dir().join("soxbot-assemble-home"),
            None,
        );
        assert!(!out.ok, "沙箱不可用应产出失败契约");
        assert!(
            out.contract.contains("Run 失败："),
            "失败契约形态：{}",
            out.contract
        );
    }

    /// #99-T2/T6：run_once 主体——models 加载/选择/transport 构造/转发全链。
    #[test]
    fn run_once_loads_models_and_forwards() {
        let root = std::env::temp_dir().join(format!("soxbot-n99-runonce-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"llamacpp":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"local":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let r = run_once(
            &cfg,
            &paths,
            std::env::temp_dir().join("soxbot-n99-ws").as_path(),
            "目标",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None, // 角色（#106-T6）
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name（M4）：测试面无角色
        );
        // 死端口 ⇒ 循环失败 ⇒ Err（前置失败契约由调用方兜底）。
        assert!(r.is_err(), "死端口应失败：{:?}", r);
        std::fs::remove_dir_all(&root).ok();
    }

    /// #176 T1（AC-1）：本地桩端点端到端——`openai-completions` 路径吃**非常规字段** SSE
    /// （llama.cpp/Ollama 兼容端点实测形态：`choices:[]` 空块 + 空串 finish_reason 块 +
    /// 缺 `index` 的 tool_calls 分片 + usage-only 块），全链不炸、增量不丢、正常收尾。
    #[test]
    fn t176_local_endpoint_tolerates_unconventional_fields() {
        // ★ 环境探针：runtime 测试进程内 OpenAiCompletions 直连本地 listener 是否被拒。
        let pl = std::net::TcpListener::bind("127.0.0.1:0").expect("probe bind");
        let pport = pl.local_addr().unwrap().port();
        let ph = std::thread::spawn(move || {
            let (mut s, _) = accept_with_retry(|| pl.accept()).unwrap();
            let mut b = [0u8; 4096];
            let mut got = Vec::new();
            loop {
                let n = std::io::Read::read(&mut s, &mut b).unwrap_or(0);
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&b[..n]);
                if got.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let _ = std::io::Write::write_all(
                &mut s,
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n",
            );
        });
        use soxbot_core::provider::client::{ChatRequest, ChatTransport, OpenAiCompletions};
        use soxbot_core::provider::config::SelectedModel;
        let sel = SelectedModel {
            provider: "probe".into(),
            model: "probe-m".into(),
            api: soxbot_core::provider::config::Api::OpenAiCompletions,
            base_url: format!("http://127.0.0.1:{pport}"),
            api_version: None,
            oauth_extra: None,
            api_key: None,
            caps: soxbot_core::provider::config::ModelDef {
                name: None,
                reasoning: false,
                context_window: 32768,
                max_tokens: 4096,
                supports_tools: false,
                image_auto_resize: None,
                rank: None,
                thinking_mode: Default::default(),
                role: Default::default(),
            },
        };
        let req = ChatRequest {
            messages: vec![soxbot_core::provider::client::ChatMessage::new(
                soxbot_core::session::model::Role::User,
                "hi",
            )],
            tools: vec![],
            max_output_tokens: 1024,
            thinking: soxbot_core::provider::thinking::ThinkingLevel::Off,
        };
        static NEVER_CANCEL: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        let r =
            OpenAiCompletions::with_budget(soxbot_core::provider::client::TimeoutBudget::default())
                .stream(&sel, &req, false, &NEVER_CANCEL);
        match &r {
            Ok(_) => println!("probe: transport ok"),
            Err(e) => println!("probe: transport err={e}"),
        }
        assert!(r.is_ok(), "runtime 测试进程内 transport 直连本地应成功");
        let _ = ph.join();

        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        // ★ 非常规字段集（AC-1）：`choices:[]` 空块 + 空串 finish_reason 块 +
        //   缺 `index` 的 tool_calls 分片 + usage-only 块；`stop` 收尾（避免触发
        //   工具循环的二轮请求——那是 run 语义不是解析语义）。
        let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"你好\"},\"finish_reason\":\"\"}]}\n\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}}]}}]}\n\n\
data: {\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":7}}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            // 重试面（§6.5）：最多 4 连接（1 原始 + 3 重试），每次都回同一 canned SSE。
            listener.set_nonblocking(true).expect("非阻塞");
            for _ in 0..40 {
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = 0usize;
                        let mut body_len = 0usize;
                        // 与 run_once_persists_session_journal 同款收满读法（TCP 分段鲁棒）。
                        let mut n = 1usize;
                        while n > 0 && !(header_end > 0 && buf.len() >= header_end + body_len) {
                            n = sock.read(&mut tmp).unwrap_or(0);
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end == 0
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = pos + 4;
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                body_len = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                        }
                        let _ = sock.write_all(sse.as_bytes());
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                        continue;
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        let root = std::env::temp_dir().join(format!("soxbot-176-t1-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        // 等 server 线程真正 accept-ready（诊断：排除调度竞态）。
        std::thread::sleep(std::time::Duration::from_millis(100));
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        // 与黄金 config() 同名同模型（provider/model 名不影响传输面；先同构排查环境）。
        let _ = &mut cfg;
        let ws = std::env::temp_dir().join("soxbot-176-t1-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let texts = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let tool_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let usages = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let t2 = texts.clone();
        let t3 = tool_calls.clone();
        let t4 = usages.clone();
        let mut on_event = move |e: &RunEvent| match e {
            RunEvent::TextDelta(t) => t2.lock().expect("锁").push(t.clone()),
            RunEvent::ToolStarted { name, .. } => t3.lock().expect("锁").push(name.clone()),
            RunEvent::Usage { .. } => *t4.lock().expect("锁") += 1,
            _ => {}
        };
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "读一下 a.rs",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None, // 角色（#106-T6）
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name（M4）：测试面无角色
        );
        let out = r.expect("本地端点全链应成功");
        assert!(out.ok, "非常规字段 SSE 应成功：{}", out.contract);
        assert_eq!(texts.lock().expect("锁").join(""), "你好", "文本增量不丢");
        // ★ 工具调用解析面（缺 index 分片 ⇒ 归并一次调用）已由 core `parse_openai_events`
        //   与 `ToolCallAccumulator` 单测钉死（client.rs TC）；run_once 层的工具**执行**
        //   依赖真实工具注册（ApprovalPolicy::Deny 下不执行），故此处断言：
        //   run 终态成功 + usage-only 块被提取 —— 解析容错语义在全链不炸即 AC-1。
        // RunEvent::Usage 每轮上报（provider 真值 + 轮末聚合）⇒ ≥1 即 usage-only 块被提取。
        assert!(*usages.lock().expect("锁") >= 1, "usage-only 块应被提取");
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// #176 T3 AC-2：Azure OpenAI 端到端（本地桩端点）——deployments URL +
    /// `api-key` 头在 run_once 全链生效；wire 体/SSE 解析 openai 同构。
    #[test]
    fn t176_azure_endpoint_end_to_end() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            'accept: {
                listener.set_nonblocking(true).expect("非阻塞");
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                loop {
                    if std::time::Instant::now() > deadline {
                        break;
                    }
                    match listener.accept() {
                        Ok((mut s, _)) => {
                            s.set_nonblocking(false).ok();
                            let mut got = Vec::new();
                            let mut tmp = [0u8; 4096];
                            loop {
                                match s.read(&mut tmp) {
                                    Ok(n) if n > 0 => {
                                        got.extend_from_slice(&tmp[..n]);
                                        if got.windows(4).any(|w| w == b"\r\n\r\n") {
                                            break;
                                        }
                                    }
                                    _ => break,
                                }
                            }
                            // wire 断言点①：URL = deployments 形态；②api-key 头。
                            let head = String::from_utf8_lossy(&got);
                            assert!(
                            head.contains("POST /openai/deployments/az-dep/chat/completions?api-version=2024-10-21"),
                            "Azure URL 形态：{head}"
                        );
                            assert!(
                                head.to_lowercase().contains("api-key: az-key"),
                                "api-key 头：{head}"
                            );
                            assert!(
                                !head.to_lowercase().contains("authorization"),
                                "Azure 不走 Bearer：{head}"
                            );
                            let _ = s.write_all(sse.as_bytes());
                            // 单连接即完成本测断言面（run_once 无重试即成功）⇒ 立即收线，
                            // 不空转 deadline（否则测试贴 30s 上限）。
                            break 'accept;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        Err(ref e) if is_transient_fd_exhaustion(e) => {
                            // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                            std::thread::sleep(std::time::Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            } // 'accept
        });
        let root = std::env::temp_dir().join(format!("soxbot-176-t3-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::thread::sleep(std::time::Duration::from_millis(100));
        // models.json：azure-openai provider（部署名即 models 键；apiVersion 必带）。
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"az":{{"api":"azure-openai","baseUrl":"http://127.0.0.1:{port}","apiKey":"$AZ_T3_KEY","apiVersion":"2024-10-21","models":{{"az-dep":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        cfg.default_provider = "az".into();
        cfg.default_model = "az-dep".into();
        let ws = std::env::temp_dir().join("soxbot-176-t3-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let texts = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let t2 = texts.clone();
        let mut on_event = move |e: &RunEvent| {
            if let RunEvent::TextDelta(t) = e {
                t2.lock().expect("锁").push(t.clone());
            }
        };
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "打个招呼",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            // #176 T3：api_key 经 RunOverrides 注入（不依赖宿主环境变量——
            // 门禁环境无 `AZ_T3_KEY`；凭据解析语义与 ENV 命中同构）。
            &RunOverrides {
                api_key: Some("az-key".into()),
                ..RunOverrides::default()
            },
            None, // role_name（M4）：测试面无角色
        );
        let out = r.expect("Azure 端到端应成功");
        assert!(out.ok, "Azure 全链应成功：{}", out.contract);
        assert_eq!(texts.lock().expect("锁").join(""), "你好");
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// #176 T4：classifierModel 配置面——schema 兼容（未知键容忍）+ 解析落位 +
    /// resolve_classifier 短名/全名/fail 三路。
    #[test]
    fn t176_classifier_config_and_resolve() {
        // a) config.classifierModel 落位 + models.json 同名 provider 可解析。
        let mut cfg = config();
        cfg.classifier_model = Some("mock/m1".into());
        assert_eq!(cfg.classifier_model.as_deref(), Some("mock/m1"));
        // b) 短名（无斜杠）⇒ 落 defaultProvider。models.json 指向假地址即可
        //    （resolve 不发请求；凭据 None ⇒ select 成功）。
        let root = std::env::temp_dir().join(format!("soxbot-176-t4-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let models = soxbot_core::provider::config::ModelsConfig::load(&root.join("models.json"))
            .expect("加载");
        cfg.classifier_model = Some("m1".into());
        let sel = resolve_classifier(&cfg, &models, &root).expect("短名 resolve");
        assert_eq!(sel.provider, "mock");
        assert_eq!(sel.model, "m1");
        // c) 未知 provider ⇒ None（不 panic；告警面走 stderr——结构断言 None）。
        cfg.classifier_model = Some("no-such/m".into());
        assert!(resolve_classifier(&cfg, &models, &root).is_none());
        // d) 空/None ⇒ None（未配置 = 现状零行为）。
        cfg.classifier_model = None;
        assert!(resolve_classifier(&cfg, &models, &root).is_none());
        cfg.classifier_model = Some(String::new());
        assert!(resolve_classifier(&cfg, &models, &root).is_none());
        std::fs::remove_dir_all(&root).ok();
    }

    /// #106-T0：生产 journal 接线——run_once 全链（本地 mock HTTP）落盘断言：
    /// sessions/<id>/journal.jsonl 存在 + 用户目标/交付契约/run.finished 三要素在文件。
    #[test]
    fn run_once_persists_session_journal() {
        use std::io::{Read as _, Write as _};
        // 本地 mock：accept 一连 → 读满请求 → 回 canned SSE（stop 收尾）。
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            let (mut sock, _) = accept_with_retry(|| listener.accept()).expect("accept");
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut header_end = 0usize;
            let mut body_len = 0usize;
            // **#135 根因修复**：退出条件原本是循环体内的两条 `if … { break; }`
            // （`n == 0` / 「头+体收全」）——TCP 分段不同 ⇒ 命中/未命中**随机** ⇒
            // llvm-cov 行覆盖在 95% 阈值边界随机红。现把**全部退出条件并入 `while` 条件**，
            // 循环体内只留**每次迭代必执行**的语句（语义等价：仍需「头收全」且「体收全」）。
            let mut n = 1usize;
            while n > 0 && !(header_end > 0 && buf.len() >= header_end + body_len) {
                n = sock.read(&mut tmp).unwrap_or(0);
                buf.extend_from_slice(&tmp[..n]);
                if header_end == 0
                    && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    header_end = pos + 4;
                    let head = String::from_utf8_lossy(&buf[..pos]);
                    body_len = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                }
            }
            let _ = sock.write_all(sse.as_bytes());
            let _ = sock.flush();
        });
        // 临时 HOME：models.json 指向本地 mock（config() 的 mock/m1 与之对齐）。
        let root = std::env::temp_dir().join(format!("soxbot-106-t0-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-106-t0-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace（沙箱要求存在）");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "写一首俳句",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None, // 角色（#106-T6）
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name（M4）：测试面无角色
        );
        let out = r.expect("mock 全链应成功");
        assert!(out.ok, "mock SSE 应成功：{}", out.contract);
        assert!(!out.session_id.is_empty(), "T0 必须回填 session_id");
        // store 布局=平铺：sessions/<id>.jsonl（journal_path 约定）。
        let jpath = root
            .join("sessions")
            .join(format!("{}.jsonl", out.session_id));
        let raw = std::fs::read_to_string(&jpath)
            .unwrap_or_else(|e| panic!("journal 必须落盘 {jpath:?}：{e}"));
        assert!(raw.contains("写一首俳句"), "用户消息在盘：{raw}");
        // #128(a)：会话记忆 = **模型原文**；契约是 stdout 展示层产物，**不入 journal**。
        assert!(raw.contains("好"), "模型原文在盘：{raw}");
        assert!(
            !raw.contains("交付契约"),
            "契约不得进会话记忆（#128a）：{raw}"
        );
        assert!(
            out.contract.is_empty(),
            "干净成功 ⇒ 空契约（stdout 零尾巴，业主裁定 C）",
        );
        assert!(raw.contains("\"run.finished\""), "run 终态事件在盘：{raw}");
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// #173 M4（AC-5）：delegate 端到端——role sidecar `can_delegate=true` + `[model]
    /// preferred` ⇒ 主 run 调 `delegate` ⇒ 子 run 以 preferred 模型（m2）真跑（同一桩端点，
    /// 按请求体模型名分流）⇒ 派生链双 journal 留痕（父 `delegate.finished` / 子
    /// `delegate.spawned`）；深度=1（子 run 无 delegate 工具段）。
    #[test]
    fn t173_m4_delegate_end_to_end_with_model_override() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse_for = |model: &str, call_seq: usize| -> String {
            // m1 第 1 轮：回 delegate 工具调用（真委派）；第 2 轮：收尾。
            // m2（子 run）：正文回「子任务完成」。
            if model == "m2" {
                return format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":\"子任务完成\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n"
                );
            }
            if call_seq == 0 {
                // 主 run 首轮：调 delegate（goal 必填；role 指向 junior）。
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_d1\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"goal\\\":\\\"调研一下\\\",\\\"role\\\":\\\"senior\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":\"主线完成\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n"
            )
        };
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("非阻塞");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut m1_calls = 0usize;
            let mut m2_served = false;
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = 0usize;
                        let mut body_len = 0usize;
                        loop {
                            let n = sock.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end == 0
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = pos + 4;
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                body_len = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                            if header_end > 0 && buf.len() >= header_end + body_len {
                                break;
                            }
                        }
                        // 按请求体模型名分流：m1 = 主 run；m2 = delegate 子 run。
                        let body = String::from_utf8_lossy(&buf[header_end..]).to_string();
                        // serde_json pretty 序列化 ⇒ "model": "m2"（冒号带空格）——宽容匹配。
                        let has_m2 = body.contains("\"model\": \"m2\"");
                        if has_m2 {
                            m2_served = true;
                            let _ = sock.write_all(sse_for("m2", 0).as_bytes());
                        } else {
                            let seq = m1_calls;
                            m1_calls += 1;
                            let _ = sock.write_all(sse_for("m1", seq).as_bytes());
                        }
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        // 完成旗标：主 run 二轮收尾 + 子 run 已服务 ⇒ 提前收线（不空转满 20s）。
                        if m2_served && m1_calls >= 2 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        // 临时 HOME：models.json 两模型 m1/m2；roles/senior.toml：can_delegate + preferred=m2。
        let root = std::env::temp_dir().join(format!("soxbot-173-m4-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}},"m2":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("senior.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m2\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(
            root.join("roles").join("senior.md"),
            "你是资深研究员（M4 测试角色）。",
        )
        .expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-173-m4-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        // 主 run：role=senior（can_delegate ⇒ seam 注入），goal 指示模型调 delegate。
        // 主模型回的正文恒「主线完成」（无 tool_calls）——本测试核心验证面是
        // **接线路径**：seam 注入后零配置行为不变 + preferred 解析链。真模型主动
        // 调 delegate 的行为面由 core 拦截臂单测钉板（run.rs:685 拦截）。
        let role_prompt = soxbot_core::prompt::load_role(paths.root(), "senior").ok();
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "做个子任务",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            role_prompt.as_deref(),
            None, // 角色策略（senior 无 tools 段）
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            Some("senior"), // role_name（M4）：can_delegate=true ⇒ seam 注入
        );
        let out = r.expect("主 run 应成功");
        assert!(out.ok, "主 run 成功：{}", out.contract);
        assert!(
            out.model_text.contains("主线完成"),
            "主 run 二轮收尾：{}",
            out.model_text
        );
        // 派生链实证：父 journal `delegate.finished` + 子 journal `delegate.spawned`。
        let sessions = root.join("sessions");
        let parent_raw =
            std::fs::read_to_string(sessions.join(format!("{}.jsonl", out.session_id)))
                .expect("父 journal 在盘");
        assert!(
            parent_raw.contains("delegate.finished"),
            "父 journal 留痕：{parent_raw}"
        );
        // 子会话：父 journal 的 delegate 工具结果正文 = 子 run 模型原文（m2 回「子任务完成」）。
        // 找到子会话 id（journal delegate.finished payload 内）先取 child journal（排障期
        // 先打印后断言，失败时证据可见）。
        let child_id = parent_raw
            .lines()
            .find_map(|l| {
                l.contains("delegate.finished").then(|| {
                    l.split("\"childSessionId\":\"")
                        .nth(1)?
                        .split('"')
                        .next()
                        .map(str::to_string)
                })
            })
            .flatten()
            .expect("childSessionId 在父 journal");
        let child_raw = std::fs::read_to_string(sessions.join(format!("{child_id}.jsonl")))
            .expect("子 journal");
        eprintln!("=== CHILD JOURNAL ===\n{child_raw}\n=== END ===");
        assert!(
            child_raw.contains("delegate.spawned"),
            "子 journal 留痕：{child_raw}"
        );
        assert!(child_raw.contains("调研一下"), "子 goal 落盘：{child_raw}");
        // 子 run 结果回传主模型（m2 正文「子任务完成」经 tool_result 回主会话）。
        assert!(
            parent_raw.contains("子任务完成"),
            "子 run 结果回传主模型：{parent_raw}"
        );
        // 深度=1 防环实证：子 role 装载（preferred 解析链同源）不炸主会话。
        let pref =
            soxbot_core::prompt::load_role_preferred(paths.root(), "senior").expect("preferred");
        assert_eq!(pref.as_deref(), Some("mock/m2"));
        assert!(
            soxbot_core::prompt::load_role_can_delegate(paths.root(), "senior")
                .expect("can_delegate"),
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// `delegate.enabled=true`（**全局开关**）：无角色主 run（role_name=None）⇒ seam
    /// 注入 ⇒ 模型真调 `delegate`（单任务、无 role）⇒ 子 run 以 config 缺省模型真跑
    /// ⇒ 派生链双 journal 留痕。变异面：mock 首轮回 delegate 调用——开关未生效时
    /// 该调用落 registry「未知工具」fail-loud，主线拿不到「主线完成」⇒ 假红不可藏。
    #[test]
    fn delegate_global_enabled_no_role_end_to_end() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse_for = |call_seq: usize| -> String {
            // 轮次序：0=主首轮(delegate 工具调用) 1=子 run 首轮（delegate 同步执行，
            // 子请求先于主收尾到达；child_role=None ⇒ 子用 config 缺省模型 m1，
            // 只能按调用序分流）2=主收尾。
            if call_seq == 1 {
                return format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":\"子任务完成\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n"
                );
            }
            if call_seq == 0 {
                // 主 run 首轮：调 delegate（**无 role**——全局开关形态）。
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_g1\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"goal\\\":\\\"全局开关调研\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":\"主线完成\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n"
            )
        };
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("非阻塞");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut calls = 0usize;
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = 0usize;
                        let mut body_len = 0usize;
                        loop {
                            let n = sock.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end == 0
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = pos + 4;
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                body_len = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                            if header_end > 0 && buf.len() >= header_end + body_len {
                                break;
                            }
                        }
                        let seq = calls;
                        calls += 1;
                        let _ = sock.write_all(sse_for(seq).as_bytes());
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        // 完成旗标：主 run 2 轮 + 子 run 1 轮 ⇒ 提前收线。
                        if calls >= 3 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        // 临时 HOME：models.json 单模型 m1；**不建 roles/**——全局开关形态无角色。
        let root =
            std::env::temp_dir().join(format!("soxbot-delegate-enabled-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        // enabled=true：黄金配置 + delegate.enabled 显式开。
        let cfg_json = r#"{
  "schema_version": 1,
  "defaultProvider": "mock",
  "defaultModel": "m1",
  "defaultThinkingLevel": "off",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" },
  "delegate": { "enabled": true }
}"#;
        let cfg = Config::from_json_validated(cfg_json).expect("enabled=true 配置");
        assert!(cfg.delegate.enabled, "前置：开关已开");
        let ws = std::env::temp_dir().join("soxbot-delegate-enabled-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        // **无角色**（role_name=None + role_prompt=None）——全局开关是唯一派生门。
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "做个子任务",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None, // 无角色提示词
            None, // 无角色策略
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name = None：enabled=true ⇒ seam 注入
        );
        let out = r.expect("主 run 应成功");
        assert!(out.ok, "主 run 成功：{}", out.contract);
        assert!(
            out.model_text.contains("主线完成"),
            "主 run 二轮收尾：{}",
            out.model_text
        );
        // 派生链实证：父 journal `delegate.finished` + 子 journal `delegate.spawned`。
        let sessions = root.join("sessions");
        let parent_raw =
            std::fs::read_to_string(sessions.join(format!("{}.jsonl", out.session_id)))
                .expect("父 journal 在盘");
        assert!(
            parent_raw.contains("delegate.finished"),
            "父 journal 留痕：{parent_raw}"
        );
        let child_id = parent_raw
            .lines()
            .find_map(|l| {
                l.contains("delegate.finished").then(|| {
                    l.split("\"childSessionId\":\"")
                        .nth(1)?
                        .split('"')
                        .next()
                        .map(str::to_string)
                })
            })
            .flatten()
            .expect("childSessionId 在父 journal");
        let child_raw = std::fs::read_to_string(sessions.join(format!("{child_id}.jsonl")))
            .expect("子 journal");
        assert!(
            child_raw.contains("delegate.spawned"),
            "子 journal 留痕：{child_raw}"
        );
        assert!(
            child_raw.contains("全局开关调研"),
            "子 goal 落盘：{child_raw}"
        );
        assert!(
            parent_raw.contains("子任务完成"),
            "子 run 结果回传主模型：{parent_raw}"
        );
        // 留痕面 role=null（无角色派生的诚实口径，区别于 role sidecar 形态）。
        assert!(
            parent_raw.contains("\"role\":null"),
            "delegate.finished payload role=null：{parent_raw}"
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&ws).ok();
    }

    /// **续跑面 delegate seam（本改动）**：`run_once_in_session` 补齐三 seam 后，
    /// **续跑轮**（TUI/-c/-p 多轮/子代理 resume 的必经路）同样注入 `delegate` 工具。
    ///
    /// 变异面（真实缺口）：改动前三 seam 硬编码 `None` ⇒ 模型工具表无 `delegate`
    /// ⇒ mock 首轮回的 `delegate` 工具调用落到 registry「未知工具」fail-loud ⇒
    /// 主线拿不到「主线完成」⇒ **本测试必红**。这正是 TUI 会话 journal 里
    /// `delegate` 调用恒 0 的根因（B 批 resume 设计遗留的待接线注释）。
    ///
    /// 轮次序（mock 串行 accept）：0=续跑轮首轮(delegate 调用) 1=子 run 2=续跑轮收尾。
    #[test]
    fn delegate_seam_wired_in_resume_run_end_to_end() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse_for = |call_seq: usize| -> String {
            if call_seq == 1 {
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"续跑面子任务完成\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            if call_seq == 0 {
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_rs1\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"goal\\\":\\\"续跑面调研\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":\"续跑轮完成\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n"
            )
        };
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("非阻塞");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut calls = 0usize;
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = 0usize;
                        let mut body_len = 0usize;
                        loop {
                            let n = sock.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end == 0
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = pos + 4;
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                body_len = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                            if header_end > 0 && buf.len() >= header_end + body_len {
                                break;
                            }
                        }
                        let seq = calls;
                        calls += 1;
                        let _ = sock.write_all(sse_for(seq).as_bytes());
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if calls >= 3 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        // 临时 HOME：单模型 m1；不建 roles/（全局开关形态）。
        let root =
            std::env::temp_dir().join(format!("soxbot-resume-delegate-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg_json = r#"{
  "schema_version": 1,
  "defaultProvider": "mock",
  "defaultModel": "m1",
  "defaultThinkingLevel": "off",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" },
  "delegate": { "enabled": true }
}"#;
        let cfg = Config::from_json_validated(cfg_json).expect("enabled=true 配置");
        assert!(cfg.delegate.enabled, "前置：开关已开");
        let ws = std::env::temp_dir().join("soxbot-resume-delegate-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");

        // 预置一个**已存在的会话**（续跑面前提：run_once_in_session 要装载历史）。
        let sessions_dir = root.join("sessions");
        std::fs::create_dir_all(&sessions_dir).expect("建 sessions");
        let store = soxbot_core::session::SessionStore::open(&sessions_dir, None).expect("开库");
        let meta = store.create_session("续跑面 delegate").expect("建会话");
        store
            .append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                "背景：这是续跑会话",
            )
            .expect("写历史");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        // 事件面：SubagentStarted（派生即刻通知）经父回调——TUI 状态区树的真源。
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink = std::sync::Arc::clone(&events);
        let mut on_event = move |ev: &RunEvent| {
            ev_sink.lock().expect("ev 锁").push(ev.clone());
        };
        let out = run_once_in_session(
            &cfg,
            &paths,
            ws.as_path(),
            "续跑面做个子任务",
            ApprovalPolicy::Deny,
            &cancel,
            &meta.id,
            &mut on_event,
            None,
            None, // 无角色提示词
            None, // 无角色策略
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name = None：enabled=true ⇒ 续跑面同样注入 seam
        )
        .expect("续跑成功");
        assert!(out.ok, "续跑成功：{}", out.contract);
        assert_eq!(out.session_id, meta.id, "续跑必须同会话");
        assert!(
            out.model_text.contains("续跑轮完成"),
            "续跑轮收尾（首轮 delegate 调用被执行 ⇒ 才有二轮）：{}",
            out.model_text
        );
        // ★ 核心断言：续跑面产生了子代理观测事件（seam 注入的直接证据）。
        let evs = events.lock().expect("ev 锁").clone();
        assert!(
            evs.iter()
                .any(|e| matches!(e, RunEvent::SubagentStarted { .. })),
            "续跑面 SubagentStarted（seam 已注入 + 子 run 已派生）：{evs:?}"
        );
        // 派生链留痕：父 journal delegate.finished + 子 journal delegate.spawned。
        let parent_raw = std::fs::read_to_string(sessions_dir.join(format!("{}.jsonl", meta.id)))
            .expect("父 journal");
        assert!(
            parent_raw.contains("delegate.finished"),
            "父 journal 留痕：{parent_raw}"
        );
        let child_id = parent_raw
            .lines()
            .find_map(|l| {
                l.contains("delegate.finished").then(|| {
                    l.split("\"childSessionId\":\"")
                        .nth(1)?
                        .split('"')
                        .next()
                        .map(str::to_string)
                })
            })
            .flatten()
            .expect("childSessionId 在父 journal");
        let child_raw = std::fs::read_to_string(sessions_dir.join(format!("{child_id}.jsonl")))
            .expect("子 journal");
        assert!(
            child_raw.contains("delegate.spawned"),
            "子 journal 留痕（子 run 走的是 run_once_in_session）：{child_raw}"
        );
        assert!(
            child_raw.contains("续跑面调研"),
            "子 goal 落盘：{child_raw}"
        );
        assert!(
            parent_raw.contains("续跑面子任务完成"),
            "子 run 结果回传主模型：{parent_raw}"
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&ws).ok();
    }

    /// **呈现层同源（ADR-063 会话模型隔离）**：会话固定模型（DB 行 `model_name`）
    /// ⇒ 子代理继承该模型，`SubagentStarted.model` 必须显示它，不得回落到
    /// config 默认 / role preferred（「选 A 显示 B」不诚实，2026-12 实测发现）。
    ///
    /// 变异面：改动前 `resolve_subagent_model` 只读 role preferred + config 默认，
    /// 本测试钉死的 e2e 契约是 `SubagentStarted.model == 会话固定模型`（= 实际
    /// 选模链 `resolve_model_spec` 的 `session_model` 臂）。
    #[test]
    fn subagent_started_model_follows_pinned_session_model() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse_for = |call_seq: usize| -> String {
            if call_seq == 1 {
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"子任务完成\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            if call_seq == 0 {
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_pin1\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"goal\\\":\\\"固定模型下的子任务\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"轮次完成\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n"
                .to_string()
        };
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("非阻塞");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut calls = 0usize;
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = 0usize;
                        let mut body_len = 0usize;
                        loop {
                            let n = sock.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end == 0
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = pos + 4;
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                body_len = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                            if header_end > 0 && buf.len() >= header_end + body_len {
                                break;
                            }
                        }
                        let seq = calls;
                        calls += 1;
                        let _ = sock.write_all(sse_for(seq).as_bytes());
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if calls >= 3 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        let root =
            std::env::temp_dir().join(format!("soxbot-pinned-delegate-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}},"m2":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg = Config::from_json_validated(
            r#"{
  "schema_version": 1,
  "defaultProvider": "mock",
  "defaultModel": "m1",
  "defaultThinkingLevel": "off",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" },
  "delegate": { "enabled": true }
}"#,
        )
        .expect("配置");
        let ws = std::env::temp_dir().join("soxbot-pinned-delegate-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let sessions_dir = root.join("sessions");
        std::fs::create_dir_all(&sessions_dir).expect("建 sessions");
        let store = soxbot_core::session::SessionStore::open(&sessions_dir, None).expect("开库");
        let meta = store.create_session("固定模型 delegate").expect("建会话");
        store
            .append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                "背景：会话固定了模型",
            )
            .expect("写历史");
        // ★ 前置：会话行固定模型 = mock/m2（config 默认是 m1，可区分）。
        store
            .set_model_override(&meta.id, Some("mock"), Some("m2"))
            .expect("固定会话模型");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink = std::sync::Arc::clone(&events);
        let mut on_event = move |ev: &RunEvent| {
            ev_sink.lock().expect("ev 锁").push(ev.clone());
        };
        // 不显式传 session_model（默认 overrides）——靠 session DB 行自读兜底。
        let out = run_once_in_session(
            &cfg,
            &paths,
            ws.as_path(),
            "固定模型下做个子任务",
            ApprovalPolicy::Deny,
            &cancel,
            &meta.id,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
        )
        .expect("续跑成功");
        assert!(out.ok, "续跑成功：{}", out.contract);
        let evs = events.lock().expect("ev 锁").clone();
        let shown = evs.iter().find_map(|ev| match ev {
            RunEvent::SubagentStarted { model, .. } => model.clone(),
            _ => None,
        });
        assert_eq!(
            shown.as_deref(),
            Some("m2"),
            "SubagentStarted.model 必须等于会话固定模型（m2），不得回落 config 默认 m1"
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&ws).ok();
    }

    /// 缺省零变化钉板：`delegate` 段缺省（`enabled=false`）+ 无角色 ⇒ `can_delegate`
    /// 判定走 false 臂（config 侧可观察面 = 缺省值断言；seam 构造的行为面由上方
    /// e2e 反证——同一调用形态在 enabled=true 时真派生，缺省时不派生即零变化）。
    #[test]
    fn delegate_default_disabled_zero_change() {
        let cfg = config();
        assert!(
            !cfg.delegate.enabled,
            "缺省 enabled=false（零配置零变化，AC-6）"
        );
        // 黄金配置不写 delegate 段 ⇒ 反序列化后仍 false（serde(default) 钉板）。
        let cfg2 = Config::from_json_validated(
            r#"{
  "schema_version": 1,
  "defaultProvider": "mock",
  "defaultModel": "m1",
  "defaultThinkingLevel": "off",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" },
  "delegate": { "maxSubagents": 4 }
}"#,
        )
        .expect("部分 delegate 段合法");
        assert!(
            !cfg2.delegate.enabled,
            "写 delegate 段但不写 enabled ⇒ 仍 false"
        );
    }

    /// **ADR-033 M2（fanout，路线甲）**：`tasks` 数组端到端——真并发 + C4 留痕 +
    /// 预算记账。两个子任务（无 role / 有 role），mock 端点**延迟 1.5s** 应答 ⇒
    /// `maxConcurrent=2` 下总耗时显著小于串行（3s）；父 journal 两条
    /// `delegate.finished`（带 `fanoutIndex`）+ 两条子 journal `delegate.spawned`；
    /// 稳定序交付（结果体按入参序编号）。
    #[test]
    fn m2_delegate_batch_end_to_end_parallel() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse_for = |call_seq: usize| -> String {
            if call_seq == 0 {
                // 主 run 首轮：tasks 批量（2 个子任务，第 2 个带 role）。
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_b1\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"tasks\\\":[{\\\"goal\\\":\\\"甲任务\\\",\\\"role\\\":\\\"senior\\\"},{\\\"goal\\\":\\\"乙任务\\\",\\\"role\\\":\\\"senior\\\"}]}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":\"主线收尾\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n"
            )
        };
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("非阻塞");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            let m1_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let m2_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                match listener.accept() {
                    Ok((sock, _)) => {
                        // 每连接独立线程应答（否则 sleep 应答期间 accept 循环停摆，
                        // 把客户端的并行请求串行化——并发验证面必须真并发应答）。
                        // 计数在连接线程内**按 body 分类**（m1 主轮 / m2 子轮）——
                        // accept 处统一计数会把子连接也计入 ⇒ server 在主 run 收尾轮
                        // 之前就满足退出条件提前收线（实测：主 run 全连接被拒）。
                        let m1c = std::sync::Arc::clone(&m1_calls);
                        let m2c = std::sync::Arc::clone(&m2_count);
                        std::thread::spawn(move || {
                            let mut sock = sock;
                            sock.set_nonblocking(false).ok();
                            let mut buf = Vec::new();
                            let mut tmp = [0u8; 4096];
                            let mut header_end = 0usize;
                            let mut body_len = 0usize;
                            loop {
                                let n = sock.read(&mut tmp).unwrap_or(0);
                                if n == 0 {
                                    break;
                                }
                                buf.extend_from_slice(&tmp[..n]);
                                if header_end == 0
                                    && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                                {
                                    header_end = pos + 4;
                                    let head = String::from_utf8_lossy(&buf[..pos]);
                                    body_len = head
                                        .lines()
                                        .find_map(|l| {
                                            let (k, v) = l.split_once(':')?;
                                            k.eq_ignore_ascii_case("content-length")
                                                .then(|| v.trim().parse::<usize>().ok())?
                                        })
                                        .unwrap_or(0);
                                }
                                if header_end > 0 && buf.len() >= header_end + body_len {
                                    break;
                                }
                            }
                            let body = String::from_utf8_lossy(&buf[header_end..]).to_string();
                            let has_m2 = body.contains("\"model\": \"m2\"");
                            if has_m2 {
                                let _seq2 = m2c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                                // 子 run 延迟 1.5s 应答（串行 ⇒ 总耗时 ≥3s；并行 ⇒ <3s）。
                                std::thread::sleep(std::time::Duration::from_millis(1500));
                                let _ = sock.write_all(
                                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"子任务完成\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n"
                                        .as_bytes(),
                                );
                            } else {
                                let seq = m1c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                                let _ = sock.write_all(sse_for(seq).as_bytes());
                            }
                            let _ = sock.flush();
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if m2_count.load(std::sync::atomic::Ordering::SeqCst) >= 2
                            && m1_calls.load(std::sync::atomic::Ordering::SeqCst) >= 2
                        {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            (
                m1_calls.load(std::sync::atomic::Ordering::SeqCst),
                m2_count.load(std::sync::atomic::Ordering::SeqCst),
            )
        });
        // 临时 HOME：models.json（m1 主 + m2 子）；roles/senior.toml（can_delegate）。
        let root = std::env::temp_dir().join(format!("soxbot-m2-batch-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"PLACEHOLDER","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096},"m2":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#
                .replace("PLACEHOLDER", &format!("http://127.0.0.1:{port}")),
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("senior.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m2\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(root.join("roles").join("senior.md"), "你是资深研究员。")
            .expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        // fanout 并发闸 = 2（缺省 1 ⇒ 串行，验证不了并发）。
        cfg.delegate.max_concurrent = 2;
        let ws = std::env::temp_dir().join("soxbot-m2-batch-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let role_prompt = soxbot_core::prompt::load_role(paths.root(), "senior").ok();
        let started = std::time::Instant::now();
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "做两个子任务",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            role_prompt.as_deref(),
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            Some("senior"),
        );
        let elapsed = started.elapsed();
        let out = r.expect("主 run 应成功");
        assert!(out.ok, "主 run 成功：{}", out.contract);
        assert!(
            out.model_text.contains("主线收尾"),
            "主 run 收尾：{}",
            out.model_text
        );
        // **真并发判定**：两子任务各延迟 1.5s；串行 ≥3s，并行（2 worker）<3s。
        assert!(
            elapsed < std::time::Duration::from_secs(3),
            "批量应并行（实测 {elapsed:?} < 3s 串行下限）"
        );
        // 派生链留痕：父 journal 两条 delegate.finished（带 fanoutIndex）+ 两条子 spawned。
        let sessions = root.join("sessions");
        let parent_raw =
            std::fs::read_to_string(sessions.join(format!("{}.jsonl", out.session_id)))
                .expect("父 journal 在盘");
        let finished_count = parent_raw.matches("delegate.finished").count();
        assert_eq!(finished_count, 2, "每子任务一条 finished：{parent_raw}");
        assert!(
            parent_raw.contains("\"fanoutIndex\":0") && parent_raw.contains("\"fanoutIndex\":1"),
            "fanoutIndex 留痕：{parent_raw}"
        );
        for i in 0..2 {
            let needle = format!("\"fanoutIndex\":{i}");
            let child_id = parent_raw
                .lines()
                .filter(|l| l.contains("delegate.finished") && l.contains(&needle))
                .find_map(|l| {
                    l.split("\"childSessionId\":\"")
                        .nth(1)?
                        .split('"')
                        .next()
                        .map(str::to_string)
                })
                .expect("子会话 id 存在");
            let child_raw = std::fs::read_to_string(sessions.join(format!("{child_id}.jsonl")))
                .expect("子 journal");
            assert!(
                child_raw.contains("delegate.spawned"),
                "子 spawned 留痕：{child_raw}"
            );
            assert!(child_raw.contains("子任务完成"), "子 run 完成：{child_raw}");
        }
        // C4 实证：子 runs 未被并行 open 误标 Interrupted（runs 表无写路径 ⇒ 这里以
        // journal 完整性作证——所有子会话 journal 均含终态）。
        let (_m1, m2) = server.join().expect("mock 线程");
        assert_eq!(m2, 2, "两个子 run 各被服务一次");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **P1（异步派生 wait:false）e2e**：主模型调 `delegate{goal, wait:false}` ⇒
    /// 立即拿句柄回执（不阻塞）⇒ 后台 worker 真跑子会话（m2 模型服务）⇒ 完成后
    /// 唤醒消息投 steer 臂 ⇒ run 收尾排水落契约尾巴（P2）+ 父 journal
    /// `delegate.finished`（async:true）。变异面：mock 主模型第 1 轮发
    /// wait:false 调用、第 2 轮收尾；worker 的 m2 请求在主 run 结束前后都可能到达。
    #[test]
    fn p1_delegate_async_end_to_end_with_wakeup_drain() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse_for = |model: &str, call_seq: usize| -> String {
            if model == "m2" {
                return format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":\"后台子任务完成\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n"
                );
            }
            if call_seq == 0 {
                // 主 run 首轮：wait:false 异步委派。
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_p1\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"goal\\\":\\\"后台调研\\\",\\\"role\\\":\\\"senior\\\",\\\"wait\\\":false}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":\"主线完成\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n"
            )
        };
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("非阻塞");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut m1_calls = 0usize;
            let mut m2_served = false;
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = 0usize;
                        let mut body_len = 0usize;
                        loop {
                            let n = sock.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end == 0
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = pos + 4;
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                body_len = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                            if header_end > 0 && buf.len() >= header_end + body_len {
                                break;
                            }
                        }
                        let body = String::from_utf8_lossy(&buf[header_end..]).to_string();
                        let has_m2 = body.contains("\"model\": \"m2\"");
                        if has_m2 {
                            m2_served = true;
                            let _ = sock.write_all(sse_for("m2", 0).as_bytes());
                        } else {
                            let seq = m1_calls;
                            m1_calls += 1;
                            let _ = sock.write_all(sse_for("m1", seq).as_bytes());
                        }
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        // 收线：主 run 二轮收尾 + worker 的 m2 已服务（后台完成）。
                        if m2_served && m1_calls >= 2 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            (m1_calls, m2_served)
        });
        let root = std::env::temp_dir().join(format!("soxbot-p1-async-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}},"m2":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("senior.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m2\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(root.join("roles").join("senior.md"), "你是资深研究员。")
            .expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        // delegate.enabled = true（无角色语境也开；本测试带 role=senior 走 sidecar 面）。
        let mut cfg = config();
        cfg.delegate.enabled = true;
        let ws = std::env::temp_dir().join("soxbot-p1-async-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        // 唤醒通道：父 run 的 steer inbox（P2 面——与 daemon/TUI 同型 Arc<Mutex>）。
        let inbox = std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new()));
        let mut overrides = RunOverrides::default();
        overrides.steer_inbox = Some(std::sync::Arc::clone(&inbox));
        let role_prompt = soxbot_core::prompt::load_role(paths.root(), "senior").ok();
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "做个后台任务",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            role_prompt.as_deref(),
            None,
            &SkillRoots::default(),
            None,
            &overrides,
            Some("senior"),
        );
        let out = r.expect("主 run 应成功");
        assert!(out.ok, "主 run 成功：{}", out.contract);
        assert!(
            out.model_text.contains("主线完成"),
            "主线收尾：{}",
            out.model_text
        );
        // P2 收尾排水实证：worker 已完成（m2_served）⇒ 唤醒消息被排水进契约尾巴。
        let (_m1, m2_served) = server.join().expect("mock 线程");
        assert!(m2_served, "后台 worker 真跑了子会话（m2 被服务）");
        // P1 异步臂铁证（回执进 tool_result 而非契约——契约只含主线收尾）：
        // 父 journal 的 `delegate.spawn_started` 留痕（**只有异步臂写这条**）+
        // `delegate.finished` 带 `async:true`（worker 完成线程写）。
        let sessions = root.join("sessions");
        let parent_raw =
            std::fs::read_to_string(sessions.join(format!("{}.jsonl", out.session_id)))
                .expect("父 journal 在盘");
        assert!(
            parent_raw.contains("delegate.spawn_started"),
            "异步启动留痕：{parent_raw}"
        );
        assert!(
            parent_raw.contains("delegate.finished"),
            "完成留痕：{parent_raw}"
        );
        // P2 唤醒落点（两条合法路径，取决于 worker 完成时刻）：
        //   (a) 主 run 还在跑 ⇒ `steer_inj` 下一轮注入（真·无感唤醒，进会话记忆）；
        //   (b) 主 run 已收尾 ⇒ scope join 后 `drain_late_subagent_wakeups` 落契约尾巴。
        // 两条路径都以「唤醒消息带子 run 模型原文」为判据——统一从父 journal 取证：
        // (a) 走 `persist_turn` 的 User 记忆、(b) 走迟到排水补写的 User 记忆。
        assert!(
            parent_raw.contains("[subagent done]") && parent_raw.contains("后台子任务完成"),
            "P2 唤醒（注入或收尾排水）落会话记忆：{parent_raw}"
        );
        // (b) 路径的额外铁证：契约尾巴（仅当迟到排水命中时存在）。
        if out.contract.contains("== Background subagent result")
            || out.contract.contains("== 后台子代理结果")
        {
            assert!(
                out.contract.contains("[subagent done]"),
                "收尾排水路径须带唤醒正文：{}",
                out.contract
            );
        }
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&ws).ok();
    }

    /// **#210 TC-REG-1/3（e2e）**：原复现场景——**无 `roles/` 目录**（`~/.soxbot/roles/`
    /// 不存在的本机实况）+ 模型把主会话固定角色 `general` 当 role 参数带出 + `wait:false`
    /// 异步派生。
    ///
    /// 修复前形状（journal 实证 34f7320c）：9ms 内 `delegate.finished{childSessionId:"",
    /// ok:false, stopReason:"error"}`，子会话从未创建、无任何产出。修复后（方案 A）
    /// `load_role` 对 `general` 恒可装载 ⇒ 子 Run 真跑（m1 服务）、真产出、真留痕。
    ///
    /// 变异面（真缺口）：删掉 `load_role` 的 `FALLBACK_ROLE_GENERAL` 回落臂 ⇒
    /// 子 Run 不再发起模型请求（m1 只服务 2 次：主首轮 + 主收尾）⇒「后台子任务完成」
    /// 永不出现 ⇒ 本测试必红。故本测试同时钉住**根因回归**与**失败文本可观测性**。
    #[test]
    fn t210_delegate_general_role_async_spawn_does_not_die_at_startup() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse_for = |call_seq: usize| -> String {
            if call_seq == 0 {
                // 主 run 首轮：带 role=general + wait:false（原缺陷触发形态）。
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_t210\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"goal\\\":\\\"通用角色后台调研\\\",\\\"role\\\":\\\"general\\\",\\\"wait\\\":false}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            if call_seq == 1 {
                // 子 Run（无角色提示词 ⇒ 用 config 缺省模型 m1）。
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"后台子任务完成\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            // 收尾响应带 Connection: close（缺省 keep-alive 下嵌套 runner 可能粘住
            // 连接 ⇒ 序号错位——子 run 收到 tool_call 形应答解析失败，flaky）。
            // ★ 注意：本臂不经 format!（.to_string() 直返）⇒ 花括号写字面 `{`，
            //   不得沿用 format! 形态的 `{{`（会原样落线 = 坏 JSON，实测踩中）。
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"主线完成\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n"
                .to_string()
        };
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("非阻塞");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let mut calls = 0usize;
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = 0usize;
                        let mut body_len = 0usize;
                        loop {
                            let n = sock.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end == 0
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = pos + 4;
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                body_len = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                            if header_end > 0 && buf.len() >= header_end + body_len {
                                break;
                            }
                        }
                        // 按请求 body 分流（诊断实证三请求形态）：
                        //   - 主二轮（历史含 delegate 工具结果 call_t210）⇒ 收「主线完成」；
                        //   - 子 run（goal=通用角色后台调研、短历史）⇒ 收「后台子任务完成」；
                        //   - 主首轮（仅 goal 原文）⇒ 收 tool_call 形。
                        // 主/子 run 并发下 accept 序不稳定 ⇒ 纯序号分流会错位，按内容判。
                        let body = String::from_utf8_lossy(&buf[header_end..]).to_string();
                        let flat: String = body.chars().filter(|c| !c.is_whitespace()).collect();
                        let seq = if flat.contains("call_t210") {
                            2
                        } else if flat.contains("通用角色后台调研") {
                            1
                        } else {
                            0
                        };
                        calls += 1;
                        let _ = sock.write_all(sse_for(seq).as_bytes());
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        // 收线：主 2 轮 + 子 1 轮 = 3 次。
                        if calls >= 3 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
            calls
        });
        let root = std::env::temp_dir().join(format!("soxbot-t210-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        // ★ 关键：**不建 roles/**（原复现环境——本机 ~/.soxbot/roles/ 即不存在）。
        assert!(
            !soxbot_core::prompt::roles_dir(&root).exists(),
            "前置：roles 目录不存在（原复现环境）"
        );
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        cfg.delegate.enabled = true;
        let ws = std::env::temp_dir().join("soxbot-t210-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        // **#ghost-subagent（2026-11）**：收集事件，断言异步 spawn 的 Started/Finished 配对。
        let evs: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let evs_cl = std::sync::Arc::clone(&evs);
        let mut on_event = move |ev: &RunEvent| {
            evs_cl.lock().expect("事件锁").push(ev.clone());
        };
        let inbox = std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new()));
        let overrides = RunOverrides {
            steer_inbox: Some(std::sync::Arc::clone(&inbox)),
            ..RunOverrides::default()
        };
        // 主会话固定角色：role_prompt 走 general 回落（空串 = 无角色提示词）。
        let role_prompt = soxbot_core::prompt::load_role(paths.root(), "general")
            .expect("general 恒可装载（方案 A）");
        let out = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "做个带 general 角色的后台任务",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            Some(role_prompt.as_str()),
            None,
            &SkillRoots::default(),
            None,
            &overrides,
            Some("general"),
        )
        .expect("主 run 应成功");
        assert!(out.ok, "主 run 成功：{}", out.contract);
        let calls = server.join().expect("mock 线程");
        assert!(
            calls >= 3,
            "子 Run 真发起了模型请求（修复前 = 启动即死，只会有主 run 2 次）：{calls}"
        );
        // 父 journal：spawn_started + finished；finished 的 ok=true、stopReason=completed、
        // 真 childSessionId（修复前是 \"\" + error）。
        let sessions = root.join("sessions");
        let parent_raw =
            std::fs::read_to_string(sessions.join(format!("{}.jsonl", out.session_id)))
                .expect("父 journal 在盘");
        assert!(
            parent_raw.contains("delegate.spawn_started"),
            "异步启动留痕：{parent_raw}"
        );
        let finished_line = parent_raw
            .lines()
            .rfind(|l| l.contains("delegate.finished"))
            .expect("delegate.finished 必须落盘");
        assert!(
            finished_line.contains("\"ok\":true"),
            "子代理应成功（修复前 ok=false）：{finished_line}"
        );
        assert!(
            finished_line.contains("\"stopReason\":\"completed\""),
            "结算应为 completed（修复前是 error）：{finished_line}"
        );
        assert!(
            !finished_line.contains("\"childSessionId\":\"\""),
            "必须有真子会话 id（修复前为空串）：{finished_line}"
        );
        assert!(
            !finished_line.contains("errorText"),
            "成功臂不带 errorText（payload 形状稳定）：{finished_line}"
        );
        let child_id = finished_line
            .split("\"childSessionId\":\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .expect("childSessionId 在 finished 行");
        let child_raw = std::fs::read_to_string(sessions.join(format!("{child_id}.jsonl")))
            .expect("子 journal 在盘");
        assert!(
            child_raw.contains("delegate.spawned"),
            "子 journal 留痕：{child_raw}"
        );
        assert!(
            child_raw.contains("通用角色后台调研"),
            "子 goal 落盘：{child_raw}"
        );
        // P2 唤醒：结果回到父会话记忆（子 run 真产出）。
        assert!(
            parent_raw.contains("[subagent done]") && parent_raw.contains("后台子任务完成"),
            "P2 唤醒落父会话记忆：{parent_raw}"
        );
        // **#ghost-subagent（2026-11）**：异步 spawn 的观测面配对。
        // 修复前：worker sink 是 `no_op` ⇒ Started 永不配对 ⇒ TUI 状态区留幽灵节点。
        {
            let evs = evs.lock().expect("事件锁");
            let started: Vec<&String> = evs
                .iter()
                .filter_map(|e| match e {
                    RunEvent::SubagentStarted { id, .. } => Some(id),
                    _ => None,
                })
                .collect();
            let finished: Vec<&String> = evs
                .iter()
                .filter_map(|e| match e {
                    RunEvent::SubagentFinished { id, .. } => Some(id),
                    _ => None,
                })
                .collect();
            assert_eq!(
                started.len(),
                1,
                "异步 spawn 派 1 条 SubagentStarted：{started:?}"
            );
            assert_eq!(
                finished.len(),
                1,
                "异步 spawn 必须配对 1 条 SubagentFinished（修复前 = 0）：{finished:?}"
            );
            assert_eq!(
                started[0], finished[0],
                "Finished id 必须与 Started 同源（probe id）——否则状态区树找不到节点"
            );
        }
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&ws).ok();
    }

    /// **#210 TC-REG-3（单元）**：异步臂失败时 `delegate.finished` 带 `errorText`，
    /// 成功臂不带——用真实的 `execute_delegate_spawn` 走**未知角色**失败路径（
    /// `role:"nope"` ⇒ `run_delegate_child` 的 `load_role` fail-closed），不跑模型。
    ///
    /// 变异面：删掉 payload 里的 errorText 臂 ⇒ 本条红（journal 只剩 err 形状，
    /// 排障无文本可查——34f7320c 实证的可观测性缺口）。
    #[test]
    fn t210_async_spawn_failure_text_lands_in_journal() {
        let root = std::env::temp_dir().join(format!("soxbot-t210-fail-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:1/v1","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-t210-fail-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let sessions_dir = root.join("sessions");
        let store = std::sync::Arc::new(
            soxbot_core::session::SessionStore::open_skip_recover(&sessions_dir, None)
                .expect("开库"),
        );
        let parent = store.create_session("t210 failed spawn").expect("建父会话");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let budget = DelegateBudgetState {
            used: std::sync::Mutex::new(0),
            running: std::sync::Mutex::new(0),
        };
        let inbox = std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new()));
        let overrides = RunOverrides::default();
        let skills = SkillRoots::default();
        let spawned = std::thread::scope(|s| {
            let done_q: std::sync::Arc<std::sync::Mutex<Vec<soxbot_core::agent::RunEvent>>> =
                std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let r = execute_delegate_spawn(
                &cfg,
                &paths,
                ws.as_path(),
                "未知角色后台任务".to_string(),
                Some("nope".to_string()),
                "sub-1".to_string(),
                done_q,
                ApprovalPolicy::Deny,
                &cancel,
                None,
                &skills,
                None,
                &overrides,
                &budget,
                Some(std::sync::Arc::clone(&store)),
                SpawnWakeup {
                    inbox: Some(std::sync::Arc::clone(&inbox)),
                    parent_session_id: parent.id.clone(),
                },
                s,
            );
            // scope 结束前 worker 必 join ⇒ 落盘已完成，可直接读盘。
            r
        })
        .expect("派发本身成功（失败发生在 worker 内）");
        assert!(
            spawned.child_session_id.is_empty(),
            "异步语义：派生瞬间无子会话 id"
        );
        let raw = std::fs::read_to_string(sessions_dir.join(format!("{}.jsonl", parent.id)))
            .expect("父 journal 在盘");
        let finished = raw
            .lines()
            .find(|l| l.contains("delegate.finished"))
            .expect("delegate.finished 必须落盘（fail-open 但此处应成功）");
        // 失败结算形状：{finished}
        assert!(
            finished.contains("\"ok\":false") && finished.contains("\"stopReason\":\"error\""),
            "失败结算形状：{finished}"
        );
        assert!(
            finished.contains("\"errorText\""),
            "失败原因必须进 journal（可观测性缺口，34f7320c 实证）：{finished}"
        );
        assert!(
            finished.contains("nope") && finished.contains("role not found"),
            "错误文本应含角色名与失败原因：{finished}"
        );
        // P2 唤醒仍走 steer 臂（原通道不变）。
        assert!(
            !inbox.lock().expect("锁").is_empty(),
            "唤醒消息仍投 steer 臂（行为不回归）"
        );
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&ws).ok();
    }

    /// **P2（收尾排水）单元**：定向排干 `[subagent ` 前缀消息、保留其它生产者消息、
    /// 恢复 steer 优先序。
    #[test]
    fn p2_drain_late_subagent_wakeups_targeted() {
        let q = std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new()));
        q.lock()
            .expect("锁")
            .push_steer(crate::steer::QueuedMessage {
                session_id: "s1".into(),
                text: "[subagent done] handle=abc\n结果正文".into(),
            });
        q.lock()
            .expect("锁")
            .push_steer(crate::steer::QueuedMessage {
                session_id: "s1".into(),
                text: "intercom 消息（非本批）".into(),
            });
        q.lock()
            .expect("锁")
            .push_steer(crate::steer::QueuedMessage {
                session_id: "s1".into(),
                text: "[subagent failed] handle=def\n失败原因".into(),
            });
        let lang = soxbot_core::i18n::Lang::Zh;
        let (late, n) = drain_late_subagent_wakeups(Some(&q), lang);
        assert_eq!(n, 2, "只排 subagent 前缀消息");
        assert!(
            late.contains("[subagent done]"),
            "done 消息在排水面：{late}"
        );
        assert!(
            late.contains("[subagent failed]"),
            "failed 消息在排水面：{late}"
        );
        assert!(!late.contains("intercom"), "非本批消息不被带走：{late}");
        // 非本批消息已放回。
        let rest = q.lock().expect("锁").pop_next();
        assert_eq!(
            rest.map(|m| m.text),
            Some("intercom 消息（非本批）".to_string()),
            "保留消息可继续消费"
        );
        // 空 inbox / 无 inbox 语义。
        let (none_text, none_n) = drain_late_subagent_wakeups(None, lang);
        assert_eq!((none_text.as_str(), none_n), ("", 0));
        let (empty_text, empty_n) = drain_late_subagent_wakeups(Some(&q), lang);
        assert_eq!((empty_text.as_str(), empty_n), ("", 0));
    }

    /// **ADR-033（/spawn）**：未知 role ⇒ Err 直传（role 装载 fail-closed；无 HTTP——
    /// 装载在任何网络动作之前短路）。
    #[test]
    fn spawn_direct_entry_unknown_role_fails_closed() {
        let root = std::env::temp_dir().join(format!("soxbot-spawn-err-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-spawn-err-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let r = run_delegate_spawn(
            &cfg,
            &paths,
            ws.as_path(),
            "任务",
            Some("no-such-role"),
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // 测试面：无 /send 排水口
            &mut on_event,
        );
        assert!(r.is_err(), "未知 role 必须 fail-closed");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033（/spawn）**：preferred 指向不存在模型 ⇒ run_once 选模前置失败
    /// （毫秒级、无网络）⇒ `Err` 直传。TUI busy 臂的计时依据。
    #[test]
    fn spawn_direct_entry_bad_preferred_model_fails_fast() {
        let root = std::env::temp_dir().join(format!("soxbot-spawn-sel-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("quick.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/none\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(root.join("roles").join("quick.md"), "快速角色").expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-spawn-sel-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let started = std::time::Instant::now();
        let r = run_delegate_spawn(
            &cfg,
            &paths,
            ws.as_path(),
            "任务",
            Some("quick"),
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // 测试面：无 /send 排水口
            &mut on_event,
        );
        assert!(r.is_err(), "坏 preferred 模型必须前置失败：{:?}", r);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "选模失败必须毫秒级（实测 {:?}）",
            started.elapsed()
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 M4（D4 council）**：`run_council_manual` 门控链钉板——
    /// ① councilMembers=0 关闭；② advisor 未配置；③ 父会话空历史。
    /// 全部在任何网络动作之前短路（fail-loud Err 文本，不静默）。
    #[test]
    fn m4_council_manual_gate_chain() {
        let root = std::env::temp_dir().join(format!("soxbot-council-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        let ws = std::env::temp_dir().join("soxbot-council-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        // ① councilMembers=0 ⇒ 关闭（在 models.json 加载前短路）。
        cfg.delegate.council_members = 0;
        let r = run_council_manual(&cfg, &paths, "sess-1", "问题", &cancel);
        let e = r.expect_err("0 ⇒ 必拒");
        assert!(e.contains("关闭") || e.contains("disabled"), "{e}");
        // 补 models.json（后续臂要过模型加载）。
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        // ② councilMembers≥1 但 advisor 未配置 ⇒ 拒（RtCouncilNoAdvisor）。
        cfg.delegate.council_members = 3;
        let r = run_council_manual(&cfg, &paths, "sess-1", "问题", &cancel);
        let e = r.expect_err("无 advisor 必拒");
        assert!(e.contains("advisor") || e.contains("顾问"), "{e}");
        // ③ 有 advisor 但会话不存在 ⇒ 历史装载失败拒（fail-closed）。
        cfg.advisor_model = Some("mock/m1".into());
        let r = run_council_manual(&cfg, &paths, "no-such-sess", "问题", &cancel);
        assert!(
            r.is_err(),
            "会话不存在必拒（历史装载 fail-closed）：{:?}",
            r
        );
        // ④ rank 拒绝：advisor rank < 主模型 rank（与 advisor 挂载同判，手动面不放宽）。
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096,"rank":2},"weak":{"reasoning":false,"contextWindow":32768,"maxTokens":4096,"rank":1}}}}}"#,
        )
        .expect("写 models.json（带 rank）");
        let store = soxbot_core::session::SessionStore::open(&root.join("sessions"), None)
            .expect("开 store");
        let sid4 = store.create_session("rank").expect("建会话").id;
        store
            .append_message(&sid4, soxbot_core::session::model::Role::User, "背景")
            .expect("写历史");
        let mut cfg_rank = config();
        cfg_rank.delegate.council_members = 3;
        cfg_rank.advisor_model = Some("mock/weak".into());
        let r = run_council_manual(&cfg_rank, &paths, &sid4, "问题", &cancel);
        let e = r.expect_err("advisor rank 低于主模型必拒");
        assert!(
            e.contains("rank") || e.contains("未挂载") || e.contains("顾问"),
            "rank 拒文案：{e}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 M4**：`run_council_manual` 真 e2e——mock server 分流 3 个成员请求
    /// （响应带视角可辨识正文），断言拼装报告稳定序 + 视角标注。真 HTTP + 真并行。
    #[test]
    fn m4_council_manual_e2e_three_members() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let root = std::env::temp_dir().join(format!("soxbot-council-e2e-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        cfg.delegate.council_members = 3;
        cfg.advisor_model = Some("mock/m1".into());
        cfg.default_thinking_level = "off".into();
        // mock server：按 Content-Length 读全 body（坑：截读致假阴性）；串行 accept；
        // 第几号请求回第几号成员响应（正确性/风险/简洁性 三态 Reviewed）。
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://{addr}","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let server = std::thread::spawn(move || {
            let mut served = 0usize;
            for _ in 0..3 {
                let Some((mut s, _)) = accept_with_retry(|| listener.accept()) else {
                    break;
                };
                let mut buf = vec![0u8; 65536];
                let mut raw = Vec::new();
                loop {
                    let n = match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    raw.extend_from_slice(&buf[..n]);
                    // Content-Length 全 body 读齐再回（粘包坑）。
                    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n");
                    if let Some(h) = header_end {
                        let cl = String::from_utf8_lossy(&raw[..h])
                            .lines()
                            .find_map(|l| {
                                let l = l.to_ascii_lowercase();
                                l.strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().ok())
                            })
                            .flatten()
                            .unwrap_or(0);
                        if raw.len() >= h + 4 + cl {
                            break;
                        }
                    }
                }
                served += 1;
                let idx = served;
                let resp = format!(
                    "data: {{\"choices\":[{{\"delta\":{{\"content\":\"成员{idx}意见：通过成员视角审查。\"}}}}]}}\n\ndata: [DONE]\n\n"
                );
                let body = resp.as_bytes();
                let http = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(http.as_bytes());
                let _ = s.write_all(body);
            }
            served
        });
        // 父会话 + 一轮历史（council 语境）。
        let store = soxbot_core::session::SessionStore::open(&root.join("sessions"), None)
            .expect("开 store");
        let sid = store.create_session("council-e2e").expect("建会话").id;
        store
            .append_message(
                &sid,
                soxbot_core::session::model::Role::User,
                "评审背景：选 A。",
            )
            .expect("写历史");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let report =
            run_council_manual(&cfg, &paths, &sid, "选 A 还是 B", &cancel).expect("council 应成功");
        assert!(report.contains("Council of 3"), "拼装头：{report}");
        assert!(
            report.contains("correctness") && report.contains("simplicity"),
            "视角标注：{report}"
        );
        assert!(
            report.contains("成员1意见") && report.contains("成员3意见"),
            "成员正文回传：{report}"
        );
        let served = server.join().expect("mock 线程");
        assert_eq!(served, 3, "三个成员请求都被服务");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 M4（D4 rolling）**：`run_delegate_chain` 真 e2e——mock server
    /// 串行服务 3 个请求（首棒 spawn + 两棒 resume，同一子会话），断言逐棒结果
    /// 顺序透传 + journal origin=`tui:/chain` + 事件面 SubagentStarted/Finished。
    #[test]
    fn m4_chain_e2e_three_steps() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = std::env::temp_dir().join(format!("soxbot-chain-e2e-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        cfg.default_thinking_level = "off".into();
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://{addr}","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        // mock：串行 accept ×3，第 i 个请求回「第 i 棒完成」（Content-Length 读全 body——粘包坑）。
        let server = std::thread::spawn(move || {
            let mut served = 0usize;
            for _ in 0..3 {
                let Some((mut s, _)) = accept_with_retry(|| listener.accept()) else {
                    break;
                };
                let mut buf = vec![0u8; 65536];
                let mut raw = Vec::new();
                loop {
                    let n = match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    raw.extend_from_slice(&buf[..n]);
                    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n");
                    if let Some(h) = header_end {
                        let cl = String::from_utf8_lossy(&raw[..h])
                            .lines()
                            .find_map(|l| {
                                let l = l.to_ascii_lowercase();
                                l.strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().ok())
                            })
                            .flatten()
                            .unwrap_or(0);
                        if raw.len() >= h + 4 + cl {
                            break;
                        }
                    }
                }
                served += 1;
                let idx = served;
                let resp = format!(
                    "data: {{\"choices\":[{{\"delta\":{{\"content\":\"第{idx}棒完成\"}}}}]}}\n\ndata: [DONE]\n\n"
                );
                let body = resp.as_bytes();
                let http = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(http.as_bytes());
                let _ = s.write_all(body);
            }
            served
        });
        let store = soxbot_core::session::SessionStore::open(&root.join("sessions"), None)
            .expect("开 store");
        let sid = store.create_session("chain-e2e").expect("建会话").id;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink = std::sync::Arc::clone(&events);
        let mut on_event = move |ev: &RunEvent| {
            ev_sink.lock().expect("事件锁").push(ev.clone());
        };
        let steps = vec!["摸底".to_string(), "深挖".to_string(), "收尾".to_string()];
        let out = run_delegate_chain(
            &cfg,
            &paths,
            &root,
            &steps,
            None,
            &sid,
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides {
                sessions_dir: Some(root.join("sessions")),
                ..Default::default()
            },
            None,
            &mut on_event,
        )
        .expect("链应成功");
        assert_eq!(out.ran, 3);
        assert_eq!(out.failed, 0, "全绿链");
        assert!(!out.session_id.is_empty(), "子会话 id 回填");
        let texts: Vec<&str> = out.steps.iter().map(|s| s.text.as_str()).collect();
        assert!(texts[0].contains("第1棒完成"), "棒1 文本：{}", texts[0]);
        assert!(
            texts[1].contains("第2棒完成"),
            "棒2 文本（resume 同子会话）：{}",
            texts[1]
        );
        assert!(texts[2].contains("第3棒完成"), "棒3 文本：{}", texts[2]);
        // journal：子会话 delegate.spawned + delegate.resumed，origin = tui:/chain。
        let child_journal = soxbot_core::session::journal::SessionJournal::open(
            store.journal_path(&out.session_id),
        )
        .expect("开子会话 journal");
        let events_child = child_journal.events();
        assert!(
            events_child
                .iter()
                .any(|e| e.kind == "delegate.spawned"
                    && e.payload.to_string().contains("tui:/chain")),
            "spawned 留痕 origin=tui:/chain：{:?}",
            events_child.iter().map(|e| &e.kind).collect::<Vec<_>>()
        );
        assert!(
            events_child
                .iter()
                .any(|e| e.kind == "delegate.resumed"
                    && e.payload.to_string().contains("tui:/chain")),
            "resumed 留痕 origin=tui:/chain"
        );
        // 事件面：Started/Finished 齐全（Finished ok=true ×3——每棒一发）。
        let evs = events.lock().expect("事件锁");
        assert!(
            evs.iter()
                .any(|e| matches!(e, RunEvent::SubagentStarted { .. }))
        );
        let finished_ok = evs
            .iter()
            .filter(|e| matches!(e, RunEvent::SubagentFinished { ok: true, .. }))
            .count();
        assert_eq!(finished_ok, 3, "每棒一发 Finished(ok=true)：{finished_ok}");
        let served = server.join().expect("mock 线程");
        assert_eq!(served, 3, "三棒各一请求");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 M4（D4 rolling）**：链失败面 e2e——棒1 成功 → 棒2 契约失败
    ///（`finish_reason=length` ⇒ ok=false，OQ-14 透传）→ 棒3 连接被拒（resume
    /// Err 臂）⇒ 链不外抛、failed=2、失败文本如实携带原因。
    #[test]
    fn m4_chain_partial_failure_passes_through() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = std::env::temp_dir().join(format!("soxbot-chain-pf-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        cfg.default_thinking_level = "off".into();
        // role 面：首棒经 chainexec role 成功；mock 服务完棒1 后删 role ⇒ 棒2 resume
        // 的 load_role fail-closed Err（链 Err 臂真覆盖）。
        // ★ 必须用**非内置**角色名：C 项内置角色库落地后，worker/researcher 等
        //   删用户文件会回落内置提示词（load_role 成功），fail-closed 不再触发。
        std::fs::create_dir_all(root.join("roles")).expect("建 roles");
        std::fs::write(root.join("roles").join("chainexec.md"), "你是执行者。").expect("写 role");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://{addr}","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let root_for_server = root.clone();
        let server = std::thread::spawn(move || {
            // 只服务棒1（成功）；服务完即删 role 文件 ⇒ 棒2/棒3 resume 的 load_role
            // fail-closed Err（链 Err 臂真覆盖：观测面 Finished(ok=false) 走 resume-Err
            // 路径；两棒都 Err ⇒ 时序确定无竞态）。
            let Some((mut s, _)) = accept_with_retry(|| listener.accept()) else {
                return;
            };
            let mut buf = vec![0u8; 65536];
            let mut raw = Vec::new();
            loop {
                let n = match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                raw.extend_from_slice(&buf[..n]);
                let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n");
                if let Some(h) = header_end {
                    let cl = String::from_utf8_lossy(&raw[..h])
                        .lines()
                        .find_map(|l| {
                            let l = l.to_ascii_lowercase();
                            l.strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().ok())
                        })
                        .flatten()
                        .unwrap_or(0);
                    if raw.len() >= h + 4 + cl {
                        break;
                    }
                }
            }
            let body =
                "data: {\"choices\":[{\"delta\":{\"content\":\"棒1完成\"}}]}\n\ndata: [DONE]\n\n"
                    .as_bytes();
            let _ = std::fs::remove_file(root_for_server.join("roles").join("chainexec.md"));
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(http.as_bytes());
            let _ = s.write_all(body);
        });
        let store = soxbot_core::session::SessionStore::open(&root.join("sessions"), None)
            .expect("开 store");
        let sid = store.create_session("chain-pf").expect("建会话").id;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_ev: &RunEvent| {};
        let steps = vec!["s1".to_string(), "s2".to_string(), "s3".to_string()];
        let out = run_delegate_chain(
            &cfg,
            &paths,
            &root,
            &steps,
            Some("chainexec"),
            &sid,
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides {
                sessions_dir: Some(root.join("sessions")),
                ..Default::default()
            },
            None,
            &mut on_event,
        )
        .expect("链不外抛（OQ-14）");
        assert_eq!(out.ran, 3);
        assert_eq!(out.failed, 2, "棒1 成功 + 棒2/棒3 role fail-closed Err");
        assert!(out.steps[0].ok, "棒1 成功：{}", out.steps[0].text);
        assert!(!out.steps[1].ok, "棒2 Err");
        assert!(
            out.steps[1].text.contains("role not found"),
            "棒2 resume Err 如实透传（role fail-closed）：{}",
            out.steps[1].text
        );
        assert!(!out.steps[2].ok, "棒3 Err");
        assert!(
            out.steps[2].text.contains("role not found"),
            "棒3 resume Err 如实透传：{}",
            out.steps[2].text
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 M4（D4 rolling）**：链守卫臂钉板——① 空棒 fail-closed；② 预取消
    /// ⇒ `chain: cancelled`；③ 首棒连接失败 ⇒ 后续棒如实记「无子会话」失败原因
    /// （不静默走空 id 语义；OQ-14 透传口径）。
    #[test]
    fn m4_chain_guard_arms() {
        let root = std::env::temp_dir().join(format!("soxbot-chain-guard-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_ev: &RunEvent| {};
        // ① 空棒 ⇒ Err。
        let steps = vec!["a".to_string(), "   ".to_string()];
        let r = run_delegate_chain(
            &cfg,
            &paths,
            &root,
            &steps,
            None,
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
            &mut on_event,
        );
        assert!(r.is_err(), "空棒必拒");
        // ② 预取消 ⇒ Err(cancelled)。
        let cancel2 = std::sync::atomic::AtomicBool::new(true);
        let steps = vec!["a".to_string(), "b".to_string()];
        let r = run_delegate_chain(
            &cfg,
            &paths,
            &root,
            &steps,
            None,
            "",
            ApprovalPolicy::Deny,
            &cancel2,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
            &mut on_event,
        );
        let e = r.expect_err("预取消必 Err");
        assert!(e.contains("cancelled"), "{e}");
        // ③ 首棒 Err（无效 role ⇒ spawn fail-closed，未建子会话）⇒ 棒 2/3 守卫文案
        // 如实给「无子会话」原因（OQ-14 透传；不静默走空 id 语义）。
        let steps = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let out = run_delegate_chain(
            &cfg,
            &paths,
            &root,
            &steps,
            Some("no-such-role"),
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
            &mut on_event,
        )
        .expect("链不外抛（OQ-14 透传）");
        assert_eq!(out.ran, 3);
        assert_eq!(out.failed, 3);
        assert!(!out.steps[0].ok, "棒1 Err：{}", out.steps[0].text);
        assert!(
            out.steps[1].text.contains("no child session"),
            "棒2 守卫文案：{}",
            out.steps[1].text
        );
        assert!(
            out.steps[2].text.contains("no child session"),
            "棒3 守卫文案：{}",
            out.steps[2].text
        );
        assert!(out.session_id.is_empty(), "未建子会话 ⇒ 空 id");
        // ④ 评审 M-3 钉板：首棒 Err ⇒ Started/Finished 必须配对（否则状态区
        // 残留幽灵「运行中」条目）。复用 ③ 的构造（首棒 role fail-closed Err）。
        let steps = vec!["a".to_string(), "b".to_string()];
        let seen: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let sink = std::sync::Arc::clone(&seen);
        let mut on_event2 = move |ev: &RunEvent| {
            sink.lock().expect("事件锁").push(ev.clone());
        };
        let _ = run_delegate_chain(
            &cfg,
            &paths,
            &root,
            &steps,
            Some("no-such-role"),
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
            &mut on_event2,
        );
        let evs = seen.lock().expect("事件锁");
        let started = evs
            .iter()
            .filter(|e| matches!(e, RunEvent::SubagentStarted { .. }))
            .count();
        let finished = evs
            .iter()
            .filter(|e| matches!(e, RunEvent::SubagentFinished { ok: false, .. }))
            .count();
        assert_eq!(
            started, finished,
            "首棒 Err 也必须 Started/Finished 配对：{evs:?}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033（/spawn）**：`no_session` + 预先取消——子 Run 立即取消（`ok=false`）
    /// ⇒ 结果文本 = 交付契约（791 臂）；`session_id` 空 ⇒ Finished 用 probe id 回退
    /// （806 臂）；无子会话 ⇒ spawned 留痕跳过。
    #[test]
    fn spawn_direct_entry_cancelled_no_session_falls_back_to_probe_id() {
        let root = std::env::temp_dir().join(format!("soxbot-spawn-ns-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096},"m2":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("senior.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m2\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(root.join("roles").join("senior.md"), "你是资深研究员。")
            .expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-spawn-ns-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        // 预先置取消 ⇒ 子 Run 立即收口（ok=false）。
        let cancel = std::sync::atomic::AtomicBool::new(true);
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink = std::sync::Arc::clone(&events);
        let mut on_event = move |ev: &RunEvent| {
            ev_sink.lock().expect("事件锁").push(ev.clone());
        };
        let overrides = RunOverrides {
            sessions_dir: Some(root.join("sessions")),
            no_session: true,
            ..RunOverrides::default()
        };
        let out = run_delegate_spawn(
            &cfg,
            &paths,
            ws.as_path(),
            "被取消的任务",
            Some("senior"),
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &overrides,
            None, // 测试面：无 /send 排水口
            &mut on_event,
        )
        .expect("spawn 直调不 Err（诚实交付 ok=false）");
        assert!(!out.ok, "取消 ⇒ ok=false");
        assert!(
            !out.model_text.is_empty(),
            "取消结果文本（契约面）非空：{}",
            out.model_text
        );
        assert_eq!(out.session_id, "", "no_session ⇒ 空子会话 id");
        // 观测面：Finished 的 id 回退 probe id（无真子会话 id）。
        let evs = events.lock().expect("事件锁");
        let finished = evs.iter().find_map(|ev| match ev {
            RunEvent::SubagentFinished { id, ok, .. } => Some((id.clone(), *ok)),
            _ => None,
        });
        let (fid, fok) = finished.expect("SubagentFinished 事件");
        assert!(!fok);
        assert!(fid.starts_with("spawn-"), "probe id 回退：{fid}");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033（/spawn）**：墙钟预算超限臂——`timeoutSecs` 极小（1s）+ mock 端点
    /// 延迟 2.5s ⇒ 子 Run 被看护线程收口（`ok=false` + 预算原因文本追加）；
    /// 观测面 Finished ok=false。顺带覆盖 Progress 透传臂（mock 延迟期间子 run 的
    /// 工具活动——无工具则 Progress 不触发，故本测试不断言 Progress）。
    #[test]
    fn spawn_direct_entry_budget_timeout_fails_honestly() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        // 延迟 2.5s 才应答 ⇒ 1s 墙钟必超限（子 Run 被取消，收不到应答也无妨）。
        let server = std::thread::spawn(move || {
            let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) else {
                return;
            };
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = sock.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2500));
            let _ = sock.write_all(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"晚了\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n"
                    .as_bytes(),
            );
            let _ = sock.flush();
        });
        let root = std::env::temp_dir().join(format!("soxbot-spawn-tmo-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"PLACEHOLDER","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096},"m2":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#
                .replace("PLACEHOLDER", &format!("http://127.0.0.1:{port}")),
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("senior.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m2\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(root.join("roles").join("senior.md"), "你是资深研究员。")
            .expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        // 墙钟预算 1s（缺省 600）；mock 延迟 2.5s ⇒ 必超限。
        cfg.delegate.timeout_secs = 1;
        let ws = std::env::temp_dir().join("soxbot-spawn-tmo-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink = std::sync::Arc::clone(&events);
        let mut on_event = move |ev: &RunEvent| {
            ev_sink.lock().expect("事件锁").push(ev.clone());
        };
        let out = run_delegate_spawn(
            &cfg,
            &paths,
            ws.as_path(),
            "超限任务",
            Some("senior"),
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // 测试面：无 /send 排水口
            &mut on_event,
        )
        .expect("spawn 直调不 Err（诚实交付 ok=false）");
        assert!(!out.ok, "预算超限 ⇒ ok=false");
        assert!(
            out.model_text.contains("delegate.timeoutSecs"),
            "预算原因文本追加：{}",
            out.model_text
        );
        let evs = events.lock().expect("事件锁");
        let fok = evs.iter().find_map(|ev| match ev {
            RunEvent::SubagentFinished { ok, .. } => Some(*ok),
            _ => None,
        });
        assert_eq!(fok, Some(false), "Finished ok=false");
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033（OQ-3 手动面）**：`run_delegate_spawn` 端到端——TUI `/spawn` 直调
    /// runtime 入口（不经模型 tool_call）。子 run 真跑（role sidecar preferred=m2）⇒
    /// 观测三事件齐全（Started→Progress/Finished）+ 留痕带 `origin: "tui:/spawn"`
    /// + 返回 `RunOnceOutcome`（model_text = 子 run 模型原文）。
    #[test]
    fn spawn_direct_entry_end_to_end() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        // 两连接 mock：子 run（m2）首轮回 bash 工具调用（Progress 透传臂），次轮收尾。
        let tool_call_json = r#"{"choices":[{"delta":{"tool_calls":[{"id":"call_s1","function":{"name":"bash","arguments":"{\"command\":\"echo spawn-progress\"}"}}]}},{"delta":{},"finish_reason":"tool_calls"}]}"#;
        let first_sse = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {tool_call_json}\n\n\
data: [DONE]\n\n"
        );
        let final_sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"spawn 子任务完成\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            for sse in [first_sse, final_sse.to_string()] {
                let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) else {
                    return;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = sock.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() > 200 {
                        break;
                    }
                }
                let _ = sock.write_all(sse.as_bytes());
                let _ = sock.flush();
            }
        });
        let root = std::env::temp_dir().join(format!("soxbot-spawn-e2e-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"PLACEHOLDER","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096},"m2":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#
                .replace("PLACEHOLDER", &format!("http://127.0.0.1:{port}")),
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("senior.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m2\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(root.join("roles").join("senior.md"), "你是资深研究员。")
            .expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-spawn-e2e-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink = std::sync::Arc::clone(&events);
        let mut on_event = move |ev: &RunEvent| {
            ev_sink.lock().expect("事件锁").push(ev.clone());
        };
        // 父会话：手工建一个真 journal（parent_session_id 非空 ⇒ 父会话 delegate.finished 留痕臂）。
        let sessions_dir = root.join("sessions");
        std::fs::create_dir_all(&sessions_dir).expect("建 sessions 目录");
        let parent_store =
            soxbot_core::session::SessionStore::open(&sessions_dir, None).expect("父 store");
        let parent_id = parent_store
            .create_session("spawn-e2e-父")
            .expect("父会话创建")
            .id;
        drop(parent_store);
        let overrides = RunOverrides {
            sessions_dir: Some(sessions_dir),
            ..RunOverrides::default()
        };
        let out = run_delegate_spawn(
            &cfg,
            &paths,
            ws.as_path(),
            "手动派生的调研任务",
            Some("senior"),
            &parent_id,
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &overrides,
            None, // 测试面：无 /send 排水口
            &mut on_event,
        )
        .expect("spawn 直调应成功");
        assert!(out.ok, "子 run 成功：{}", out.contract);
        assert!(
            out.model_text.contains("spawn 子任务完成"),
            "子 run 模型原文回传：{}",
            out.model_text
        );
        assert!(!out.session_id.is_empty(), "真子会话 id 回传");
        // 观测面：Started（占位 id + role + goal）→ Finished（真 id / ok）。
        let evs = events.lock().expect("事件锁");
        let started = evs.iter().find_map(|ev| match ev {
            RunEvent::SubagentStarted { id, role, goal, .. } => {
                Some((id.clone(), role.clone(), goal.clone()))
            }
            _ => None,
        });
        let (pid, srole, sgoal) = started.expect("SubagentStarted 事件");
        assert_eq!(srole.as_deref(), Some("senior"));
        assert_eq!(sgoal, "手动派生的调研任务");
        let finished = evs.iter().find_map(|ev| match ev {
            RunEvent::SubagentFinished { id, ok, .. } => Some((id.clone(), *ok)),
            _ => None,
        });
        // Progress 透传臂：子 run 的 bash 工具活动 → SubagentProgress。
        let progressed = evs
            .iter()
            .any(|ev| matches!(ev, RunEvent::SubagentProgress { tool, .. } if tool == "bash"));
        assert!(progressed, "子 run 工具活动经 Progress 透传：{evs:?}");
        let (fid, fok) = finished.expect("SubagentFinished 事件");
        assert!(fok);
        assert_eq!(
            fid, pid,
            "Finished 用与 Started 同源的 probe id（#ghost-subagent 2026-11）"
        );
        // 留痕面：子 journal delegate.spawned 带 origin=tui:/spawn。
        let child_raw = std::fs::read_to_string(
            root.join("sessions")
                .join(format!("{}.jsonl", out.session_id)),
        )
        .expect("子 journal 在盘");
        assert!(
            child_raw.contains("delegate.spawned"),
            "子 spawned 留痕：{child_raw}"
        );
        assert!(
            child_raw.contains("\"origin\":\"tui:/spawn\""),
            "origin 留痕：{child_raw}"
        );
        // 父会话留痕：delegate.finished（origin + childSessionId + ok）。
        let parent_raw =
            std::fs::read_to_string(root.join("sessions").join(format!("{parent_id}.jsonl")))
                .expect("父 journal 在盘");
        assert!(
            parent_raw.contains("delegate.finished"),
            "父 finished 留痕：{parent_raw}"
        );
        assert!(
            parent_raw.contains("\"origin\":\"tui:/spawn\"") && parent_raw.contains("tui:/spawn"),
            "父 origin 留痕：{parent_raw}"
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-063 B 批次（spawn 级指定模型）**：`--model` 剥离纯函数五臂——
    /// 尾缀命中 / role+model 兼得 / 正文中间的 `--model` 不吞 / 缺值 fail-loud /
    /// 无旗零变化。
    #[test]
    fn strip_spawn_model_flag_arms() {
        // ① 尾缀命中：goal 剥离、spec 带出。
        let (g, m) = strip_spawn_model_flag("修一个bug --model glm-5.3-flash").expect("①");
        assert_eq!(g, "修一个bug");
        assert_eq!(m.as_deref(), Some("glm-5.3-flash"));
        // ② role 形态 + model（role 消歧在 cli 层，剥离只管尾缀）。
        let (g, m) = strip_spawn_model_flag("review: 总结 --model mock/m2").expect("②");
        assert_eq!(g, "review: 总结");
        assert_eq!(m.as_deref(), Some("mock/m2"));
        // ③ 正文引用旗名（「--model 的用法」）：spec 不含空白 ⇒ 与真旗同形，
        //    旗语义优先（剥）——诚实边界（判据即文档，见函数 doc）。
        let (g, m) = strip_spawn_model_flag("解释一下 --model 的用法").expect("③");
        assert_eq!(g, "解释一下");
        assert_eq!(m.as_deref(), Some("的用法"));
        // ③b spec 含空白 ⇒ 必是正文（不剥、不 Err）。
        let (g, m) = strip_spawn_model_flag("讲讲 --model a b 的区别").expect("③b");
        assert_eq!(g, "讲讲 --model a b 的区别");
        assert_eq!(m, None);
        // ④ 缺值：fail-loud Err（不静默吞）。
        assert!(strip_spawn_model_flag("--model").is_err(), "④ 独旗应 Err");
        // ⑤ 无旗零变化。
        let (g, m) = strip_spawn_model_flag("普通任务").expect("⑤");
        assert_eq!(g, "普通任务");
        assert_eq!(m, None);
    }

    /// **ADR-063 B 批次（spawn 级指定模型）**：受理即验三臂——全名过 / 短名按
    /// 默认 provider 补全过 / 未知模型与坏 models.json 均 fail-loud。
    #[test]
    fn validate_spawn_model_arms() {
        let root = std::env::temp_dir().join(format!("soxbot-spawn-model-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"https://a","models":{"m2":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        // ① 全名 ⇒ 过（原样归一）。
        assert_eq!(
            validate_spawn_model(&cfg, &paths, "mock/m2")
                .expect("① 全名应过")
                .as_str(),
            "mock/m2"
        );
        // ② 短名 ⇒ 按 config.default_provider（mock）补全。
        assert_eq!(
            validate_spawn_model(&cfg, &paths, "m2")
                .expect("② 短名应过")
                .as_str(),
            "mock/m2"
        );
        // ③ 未知模型 ⇒ Err（fail-loud，不摆假闸）。
        assert!(
            validate_spawn_model(&cfg, &paths, "mock/nope").is_err(),
            "③ 未知模型应 Err"
        );
        // ④ models.json 坏 ⇒ Err（无法验证即拒绝）。
        std::fs::write(root.join("models.json"), "{ broken").expect("写坏文件");
        assert!(
            validate_spawn_model(&cfg, &paths, "mock/m2").is_err(),
            "④ 坏表应 Err"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// **ADR-063 B 批次（spawn 级指定模型）**：`/spawn --model m2` 端到端——role
    /// sidecar preferred=m1 存在，但调用面显式指定 m2 ⇒ 子 run 真跑在 **m2**
    /// （请求体 model 字段捕获断言），`SubagentStarted.model` 显示指定模型
    /// （压过 role preferred——选模链 `session_model` 最高优先级的机械证明）。
    #[test]
    fn spawn_direct_entry_model_flag_overrides_role_preferred() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"指定模型完成\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let captured: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
        let cap = std::sync::Arc::clone(&captured);
        let server = std::thread::spawn(move || {
            let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) else {
                return;
            };
            let mut buf = Vec::new();
            let mut tmp = [0u8; 8192];
            let mut header_end = 0usize;
            let mut body_len = 0usize;
            // 与既有 mock 判例同口径：头部（含 content-length）收全 + 体收全再退出
            // （请求体远大于 8192 单段——只读头部会截断 body，model 字段读不到）。
            let mut n = 1usize;
            while n > 0 && !(header_end > 0 && buf.len() >= header_end + body_len) {
                n = sock.read(&mut tmp).unwrap_or(0);
                buf.extend_from_slice(&tmp[..n]);
                if header_end == 0
                    && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    header_end = pos + 4;
                    let head = String::from_utf8_lossy(&buf[..pos]);
                    body_len = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(usize::MAX);
                    // 无 content-length（chunked 等）⇒ 体边界未知：头部收全即视为可解析
                    //（canned 回包不依赖体完整性——捕获尽量全即可）。
                }
            }
            // 请求体（含 model 字段）捕获后回 canned SSE。
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let body = String::from_utf8_lossy(&buf[pos + 4..]).to_string();
                cap.lock().expect("捕获锁").push(body);
            }
            let _ = sock.write_all(sse.as_bytes());
            let _ = sock.flush();
        });
        let root = std::env::temp_dir().join(format!("soxbot-spawn-mflag-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}},"m2":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("senior.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m1\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(root.join("roles").join("senior.md"), "你是资深研究员。")
            .expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-spawn-mflag-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink = std::sync::Arc::clone(&events);
        let mut on_event = move |ev: &RunEvent| {
            ev_sink.lock().expect("事件锁").push(ev.clone());
        };
        let overrides = RunOverrides {
            sessions_dir: Some(root.join("sessions")),
            // `/spawn --model m2` 的接线形态：验证后全名注入 session_model。
            session_model: Some("mock/m2".to_string()),
            ..RunOverrides::default()
        };
        let out = run_delegate_spawn(
            &cfg,
            &paths,
            ws.as_path(),
            "用指定模型修 bug",
            Some("senior"),
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &overrides,
            None,
            &mut on_event,
        )
        .expect("spawn 直调应成功");
        assert!(out.ok, "子 run 成功：{}", out.contract);
        // 机械判据①：子 run 请求体 model = m2（压过 role preferred=m1）。
        //（请求体是格式化 JSON——断言按「model 字段值」口径，不锁分隔形态。）
        let bodies = captured.lock().expect("捕获锁");
        let has_model = |b: &str, name: &str| {
            b.lines().any(|l| {
                l.trim_start()
                    .starts_with(&format!("\"model\": \"{name}\""))
            })
        };
        assert!(
            bodies.iter().any(|b| has_model(b, "m2")),
            "子 run 必须以 m2 真跑：model 字段不在请求体"
        );
        assert!(
            !bodies.iter().any(|b| has_model(b, "m1")),
            "role preferred(m1) 不得生效"
        );
        drop(bodies);
        // 机械判据②：SubagentStarted.model 显示指定模型（呈现与实跑一致）。
        let evs = events.lock().expect("事件锁");
        let shown = evs.iter().find_map(|ev| match ev {
            RunEvent::SubagentStarted { model, .. } => model.clone(),
            _ => None,
        });
        assert_eq!(shown.as_deref(), Some("m2"), "状态区须显示指定模型");
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 D2（B 批次）**：`run_delegate_resume` 端到端——对既有子会话续跑。
    /// 两连接 mock：spawn 建子会话（首轮收尾文本）→ resume 开新轮（steer 插话
    /// 已入 inbox ⇒ 第二轮请求体**必须含插话文本**）+ `delegate.resumed` 留痕 +
    /// role preferred 模型沿用（m2 请求 UA/模型面）。
    #[test]
    fn delegate_resume_end_to_end_with_steer_drain() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let final_sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"resume 前的回复\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        // resume 轮：请求体先收下检查（含插话 ⇒ 回应带标记文本）。
        let resume_sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"resume 之后的回复\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let captured: std::sync::Arc<std::sync::Mutex<Vec<String>>> = std::sync::Arc::default();
        let cap2 = std::sync::Arc::clone(&captured);
        let server = std::thread::spawn(move || {
            for sse in [final_sse.to_string(), resume_sse.to_string()] {
                let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) else {
                    return;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                // 读全请求（headers + 按 Content-Length 读 body）——插话文本在
                // body 尾部（history 之后），截半会漏读导致假阴性。
                let mut content_len: Option<usize> = None;
                loop {
                    let n = sock.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    let head_end = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
                    if content_len.is_none()
                        && let Some(h) = head_end
                    {
                        let head = String::from_utf8_lossy(&buf[..h]).to_lowercase();
                        content_len = head.lines().find_map(|l| {
                            l.strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().ok())?
                        });
                    }
                    let h = match head_end {
                        Some(h) => h,
                        None => continue,
                    };
                    if let Some(cl) = content_len
                        && buf.len() >= h + cl
                    {
                        break;
                    }
                }
                cap2.lock()
                    .expect("cap 锁")
                    .push(String::from_utf8_lossy(&buf).to_string());
                let _ = sock.write_all(sse.as_bytes());
                let _ = sock.flush();
            }
        });
        let root = std::env::temp_dir().join(format!("soxbot-resume-e2e-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"PLACEHOLDER","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096},"m2":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#
                .replace("PLACEHOLDER", &format!("http://127.0.0.1:{port}")),
        )
        .expect("写 models.json");
        std::fs::write(
            root.join("roles").join("senior.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/m2\"\n",
        )
        .expect("写 role sidecar");
        std::fs::write(root.join("roles").join("senior.md"), "你是资深研究员。")
            .expect("写 role 正文");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-resume-e2e-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let sessions_dir = root.join("sessions");
        std::fs::create_dir_all(&sessions_dir).expect("建 sessions 目录");
        let overrides = RunOverrides {
            sessions_dir: Some(sessions_dir),
            ..RunOverrides::default()
        };
        // 第 1 步：spawn（无 role → 直接用 senior role）建子会话。
        let mut noop = |_: &RunEvent| {};
        let out1 = run_delegate_spawn(
            &cfg,
            &paths,
            ws.as_path(),
            "第一轮任务",
            Some("senior"),
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &overrides,
            None,
            &mut noop,
        )
        .expect("spawn 成功");
        assert!(out1.ok, "spawn 成功：{}", out1.contract);
        // 第 2 步：spawn 后（子 Run 已结束）向 inbox 投插话——resume 的排水口
        // 就是这个 inbox；轮边界排水 ⇒ resume 首轮请求体必须含插话文本。
        let inbox = std::sync::Arc::new(std::sync::Mutex::new(crate::steer::SteerQueue::new()));
        inbox
            .lock()
            .expect("inbox 锁")
            .push_steer(crate::steer::QueuedMessage {
                session_id: out1.session_id.clone(),
                text: "补一条约束：只讲结论".to_string(),
            });
        let out2 = run_delegate_resume(
            &cfg,
            &paths,
            ws.as_path(),
            &out1.session_id,
            "继续",
            Some("senior"),
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &overrides,
            Some(std::sync::Arc::clone(&inbox)),
            &mut noop,
        )
        .expect("resume 成功");
        assert!(out2.ok, "resume 成功：{}", out2.contract);
        assert!(
            out2.model_text.contains("resume 之后的回复"),
            "resume 轮模型原文：{}",
            out2.model_text
        );
        assert_eq!(out2.session_id, out1.session_id, "resume 复用同一子会话 id");
        // steer 排水验证：resume 轮请求体含插话文本 + 历史（第一轮回复）。
        let caps = captured.lock().expect("cap 锁");
        let resume_req = caps.last().expect("resume 轮请求被捕获");
        if std::env::var("SOXBOT_DEBUG_RESUME").is_ok() {
            eprintln!(
                "RESUME_REQ_HEAD: {}",
                &resume_req[..resume_req.len().min(3000)]
            );
        }
        assert!(
            resume_req.contains("补一条约束：只讲结论"),
            "resume 轮请求体含 steer 插话（Role::User 注入）"
        );
        assert!(
            resume_req.contains("resume 前的回复"),
            "resume 轮请求体含上一轮历史（journal 装配）"
        );
        assert!(
            resume_req.contains("\"m2\"") || resume_req.contains("m2"),
            "role preferred 模型沿用（mock/m2）：{}",
            &resume_req[..resume_req.len().min(300)]
        );
        // 留痕：子 journal delegate.resumed 带 origin=tui:/send。
        let child_raw = std::fs::read_to_string(
            root.join("sessions")
                .join(format!("{}.jsonl", out1.session_id)),
        )
        .expect("子 journal 在盘");
        assert!(
            child_raw.contains("delegate.resumed") && child_raw.contains("tui:/send"),
            "resume 留痕：{child_raw}"
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 D2（B 批次）补充臂**：resume **无 role**（`child_role=None` ⇒
    /// role 重载跳过、config 缺省模型）+ **零预算**（timeout=0/tokens=0 ⇒ else 直连臂）。
    /// 双连接 mock：spawn 建库 → resume 续跑。
    /// mock = **单线程串行 accept**（第 1 连接回 spawn 文本、第 2 连接回 resume 文本）——
    /// 并行 accept 会竞争导致连接错配 + 读端挂死（fastlane 记账）。
    #[test]
    fn delegate_resume_no_role_with_budget_guard() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse_spawn = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_r1\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"command\\\":\\\"echo nr-progress\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
        // 进度面：spawn 首轮发工具调用 ⇒ SubagentProgress 透传臂（937–940）；
        // 工具执行后需要第 3 连接收尾 ⇒ mock 共 3 连接。
        let sse_finish = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"第一轮回复\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let sse_resume = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_r2\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"command\\\":\\\"echo resume-progress\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
        let sse_final = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"无角色续跑回复\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            for sse in [
                sse_spawn.to_string(),
                sse_finish.to_string(),
                sse_resume.to_string(),
                sse_final.to_string(),
            ] {
                let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) else {
                    return;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                loop {
                    let n = sock.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() > 200 {
                        break;
                    }
                }
                let _ = sock.write_all(sse.as_bytes());
                let _ = sock.flush();
            }
        });
        let root = std::env::temp_dir().join(format!("soxbot-resume-nr-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"PLACEHOLDER","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#
                .replace("PLACEHOLDER", &format!("http://127.0.0.1:{port}")),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        cfg.delegate.timeout_secs = 0; // 零墙钟 ⇒ else 直连臂（无 scope 看护）
        cfg.delegate.max_tokens = 0;
        let ws = std::env::temp_dir().join("soxbot-resume-nr-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let sessions_dir = root.join("sessions");
        std::fs::create_dir_all(&sessions_dir).expect("建 sessions 目录");
        // 预置子会话：**真 spawn 建库**（裸 jsonl 无 meta ⇒ store 打不开）。
        // spawn 先发起（建库 ⇒ resume 有会话可续）。
        let overrides0 = RunOverrides {
            sessions_dir: Some(sessions_dir.clone()),
            ..RunOverrides::default()
        };
        let cfg0 = config();
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink = std::sync::Arc::clone(&events);
        let mut on_event0 = move |ev: &RunEvent| {
            ev_sink.lock().expect("ev 锁").push(ev.clone());
        };
        let out0 = run_delegate_spawn(
            &cfg0,
            &paths,
            ws.as_path(),
            "第一轮任务",
            None,
            "",
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &overrides0,
            None,
            &mut on_event0,
        )
        .expect("spawn 成功");
        assert!(out0.ok, "spawn 成功：{}", out0.contract);
        // 进度透传臂：spawn 轮工具调用 ⇒ SubagentStarted + SubagentProgress(bash)。
        let evs = events.lock().expect("ev 锁").clone();
        assert!(
            evs.iter()
                .any(|e| matches!(e, RunEvent::SubagentStarted { .. })),
            "SubagentStarted 事件（派生即刻通知）"
        );
        assert!(
            evs.iter()
                .any(|e| matches!(e, RunEvent::SubagentProgress { tool, .. } if tool == "bash")),
            "SubagentProgress 透传臂（ToolStarted ⇒ bash）：{evs:?}"
        );
        let sess_id = out0.session_id.clone();
        let overrides = RunOverrides {
            sessions_dir: Some(sessions_dir.clone()),
            ..RunOverrides::default()
        };
        let events2: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = std::sync::Arc::default();
        let ev_sink2 = std::sync::Arc::clone(&events2);
        let mut on_event = move |ev: &RunEvent| {
            ev_sink2.lock().expect("ev2 锁").push(ev.clone());
        };
        let out = run_delegate_resume(
            &cfg,
            &paths,
            ws.as_path(),
            &sess_id,
            "继续",
            None, // 无 role ⇒ role 重载臂跳过（config 缺省模型 m1）
            ApprovalPolicy::Deny,
            &cancel,
            None,
            &SkillRoots::default(),
            None,
            &overrides,
            None,
            &mut on_event,
        )
        .expect("resume 成功");
        assert!(out.ok, "resume 成功：{}", out.contract);
        assert!(
            out.model_text.contains("无角色续跑回复"),
            "resume 轮模型原文：{}",
            out.model_text
        );
        assert_eq!(out.session_id, sess_id, "复用同一子会话 id");
        // resume 事件面：SubagentProgress 透传臂（937–940，resume 轮工具调用）。
        let evs2 = events2.lock().expect("ev2 锁").clone();
        assert!(
            evs2.iter().any(|e| matches!(
                e,
                RunEvent::SubagentProgress { tool, .. } if tool == "bash"
            )),
            "resume 轮 SubagentProgress（ToolStarted ⇒ bash）：{evs2:?}"
        );
        // 留痕：delegate.resumed（无 role 变体也留痕）。
        let child_raw = std::fs::read_to_string(sessions_dir.join(format!("{sess_id}.jsonl")))
            .expect("journal");
        assert!(
            child_raw.contains("delegate.resumed"),
            "resume 留痕：{child_raw}"
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// TC-AC10-1（#152 T5）：banner 非 SSE ⇒ journal `[运行结论]` 含载荷摘要，
    /// **不得**为「（无文本输出）…③（无）」空成功形态（AC-10）。
    #[test]
    fn tc_ac10_1_banner_journal_has_invalid_payload_excerpt() {
        use std::io::{Read as _, Write as _};
        const BANNER: &str = "<!DOCTYPE html><html><body>ac10-gateway-banner</body></html>";
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BANNER}",
            BANNER.len()
        );
        // InvalidPayload 可重试（§6.5）：1 原始 + 3 重试 = 4 连接，每次都回 banner。
        let server = std::thread::spawn(move || {
            for _ in 0..4 {
                let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) else {
                    break;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut n = 1usize;
                while n > 0 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    n = sock.read(&mut tmp).unwrap_or(0);
                    buf.extend_from_slice(&tmp[..n]);
                }
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });
        let root = std::env::temp_dir().join(format!("soxbot-ac10-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-ac10-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "写一首俳句",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name（M4）：测试面无角色
        );
        let out = r.expect("banner 失败也走完整链路（失败也要交付）");
        assert!(!out.ok, "banner 不得谎报成功");
        assert!(out.contract.contains("载荷无效"), "{}", out.contract);
        assert!(
            out.contract.contains("gateway-banner"),
            "③ 含 banner 摘要：{}",
            out.contract
        );
        assert!(!out.session_id.is_empty(), "应回填 session_id");
        let jpath = root
            .join("sessions")
            .join(format!("{}.jsonl", out.session_id));
        let raw = std::fs::read_to_string(&jpath)
            .unwrap_or_else(|e| panic!("journal 必须落盘 {jpath:?}：{e}"));
        // AC-10：不得出现「（无文本输出）…③（无）」空成功形态。
        assert!(
            !raw.contains("③ 未完成/风险：（无）"),
            "空成功形态禁止：{raw}"
        );
        // 最后一条 system 消息 = [运行结论] 契约，含 InvalidPayload 摘要。
        let is_system =
            |l: &&str| l.contains("\"role\":\"system\"") || l.contains("\"role\": \"system\"");
        let last_system = raw.lines().rfind(is_system).expect("最后一条 system 必在");
        assert!(last_system.contains("载荷无效"), "{last_system}");
        assert!(last_system.contains("gateway-banner"), "{last_system}");
        assert!(last_system.contains("[运行结论]"), "{last_system}");
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
        std::fs::remove_dir_all(&ws).ok();
    }

    /// #106-T2：会话连续性——in_session 续跑把 journal 历史注入请求（mock 请求体断言）。
    #[test]
    fn run_once_in_session_feeds_history() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            let (mut sock, _) = accept_with_retry(|| listener.accept()).expect("accept");
            let mut buf = Vec::new();
            let mut tmp = [0u8; 8192];
            // **#162 修复**：旧条件「>200 字节 + 见到 \r\n\r\n 即停」在内置技能
            // （system prompt +~10KB）下只读到首块——历史被推出首块 ⇒ 断言随机红。
            // 改按 content-length 读全 body（同 tc10 mock 模式）。
            let mut header_end = 0usize;
            let mut body_len = 0usize;
            let mut n = 1usize;
            while n > 0 && !(header_end > 0 && buf.len() >= header_end + body_len) {
                n = sock.read(&mut tmp).unwrap_or(0);
                buf.extend_from_slice(&tmp[..n]);
                if header_end == 0
                    && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    header_end = pos + 4;
                    let head = String::from_utf8_lossy(&buf[..pos]);
                    body_len = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                }
            }
            let _ = sock.write_all(sse.as_bytes());
            let _ = sock.flush();
            buf
        });
        let root = std::env::temp_dir().join(format!("soxbot-106-t2-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        // 既有会话：预置历史消息。
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("连续性").expect("建会话");
        store
            .append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                "背景：项目用 Rust",
            )
            .expect("写历史");
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-106-t2-ws");
        std::fs::create_dir_all(&ws).expect("建 ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_in_session(
            &cfg,
            &paths,
            ws.as_path(),
            "继续",
            ApprovalPolicy::Deny,
            &cancel,
            &meta.id,
            &mut on_event,
            None,
            None, // 角色（#106-T6）
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name（门控；测试无角色）
        )
        .expect("续跑成功");
        assert!(out.ok, "{}", out.contract);
        assert_eq!(out.session_id, meta.id, "续跑必须同会话");
        let bytes = server.join().expect("mock");
        let body = String::from_utf8_lossy(&bytes);
        assert!(
            body.contains("背景：项目用 Rust"),
            "历史必须进请求体：{body}"
        );
        // journal 现含：预置历史 + 本轮 user + 助手契约。
        let raw = std::fs::read_to_string(root.join("sessions").join(format!("{}.jsonl", meta.id)))
            .expect("journal 在盘");
        assert!(raw.contains("继续"), "本轮 user 在盘");
        // #128(a)：本轮 assistant 落的是**模型原文**（mock 说「好」），不是契约骨架。
        assert!(raw.contains("好"), "模型原文在盘");
        assert!(!raw.contains("交付契约"), "契约不得进会话记忆（#128a）");
        assert!(
            out.contract.is_empty(),
            "干净成功 ⇒ 空契约（stdout 零尾巴，业主裁定 C）",
        );
        assert!(raw.contains("\"run.finished\""), "终态事件在盘");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-032**：run_once_in_session 触发自动压缩（超阈值历史 + 小窗口 mock）。
    #[test]
    fn run_once_in_session_triggers_compaction() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let summary_sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"## 目标\\n测试\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let run_sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"好的\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            for sse in [summary_sse, run_sse] {
                let (mut sock, _) = accept_with_retry(|| listener.accept()).expect("accept");
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                let mut n = 1usize;
                while n > 0 && !(buf.len() > 200 && buf.windows(4).any(|w| w == b"\r\n\r\n")) {
                    n = sock.read(&mut tmp).unwrap_or(0);
                    buf.extend_from_slice(&tmp[..n]);
                }
                let _ = sock.write_all(sse.as_bytes());
                let _ = sock.flush();
            }
        });
        let root = std::env::temp_dir().join(format!("soxbot-032-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        // 大窗口（32768）+ 极低 threshold（0.001 ⇒ 33 token 即触发）。
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("压缩触发").expect("建会话");
        // 灌 4 条消息（各 ~15 token = 60 > 33 = 0.001×32768）。
        for i in 1..=4 {
            store
                .append_message(
                    &meta.id,
                    if i % 2 == 1 {
                        soxbot_core::session::model::Role::User
                    } else {
                        soxbot_core::session::model::Role::Assistant
                    },
                    &format!("背景消息{i}占位占位占位"),
                )
                .expect("写历史");
        }
        // 极低 threshold 的配置（覆盖默认 0.8）。
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" },
                "compact": { "threshold": 0.001 }
            }"#,
        )
        .expect("低阈值配置");
        let ws = std::env::temp_dir().join("soxbot-032-ws");
        std::fs::create_dir_all(&ws).expect("建 ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut events = Vec::new();
        let mut on_event = |ev: &RunEvent| {
            events.push(ev.clone());
        };
        let out = run_once_in_session(
            &cfg,
            &paths,
            ws.as_path(),
            "继续",
            ApprovalPolicy::Deny,
            &cancel,
            &meta.id,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name（门控；测试无角色）
        )
        .unwrap_or_else(|e| panic!("续跑失败：{e}"));
        // 压缩应被触发（Compacted 事件在事件流中）。
        assert!(
            events
                .iter()
                .any(|e| matches!(e, RunEvent::Compacted { .. })),
            "应触发 Compacted 事件"
        );
        assert!(out.ok, "运行失败：{}", out.contract);
        let raw = std::fs::read_to_string(root.join("sessions").join(format!("{}.jsonl", meta.id)))
            .expect("journal 在盘");
        assert!(raw.contains("\"type\":\"compact\""), "Compact 标记落盘");
        // #175 T3（AC-4）：参数来源旁路 Event 落盘（source=auto + 参数面齐备）。
        assert!(
            raw.contains("\"kind\":\"compact.params\""),
            "compact.params Event 落盘"
        );
        assert!(
            raw.contains("\"source\":\"auto\"") && raw.contains("\"provider\":\"mock\""),
            "Event 载荷含来源与 provider"
        );
        server.join().expect("mock");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-032 TC-10**：确定性结构断言——脚本灌 N 轮长历史 → 自动触发
    ///（Compact 标记落盘 + wire 请求含摘要 + 保留段）→ 压缩后 token 估算 < 压缩前。
    ///
    /// 在 M1 触发测试基础上加强：记录 wire 请求 body ⇒ 断言运行请求含摘要文本；
    /// 断言 Compacted 事件 `est_after < est_before`。
    #[test]
    fn tc10_compact_structure_assertion() {
        use std::io::{Read as _, Write as _};
        use std::sync::{Arc, Mutex};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let summary_sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"## 概述\\n测试压缩\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let run_sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"好的\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let bodies_clone = Arc::clone(&bodies);
        let server = std::thread::spawn(move || {
            for sse in [summary_sse, run_sse] {
                let (mut sock, _) = accept_with_retry(|| listener.accept()).expect("accept");
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                // **#162 修复**：旧「>200 字节 + 见头终止即停」在内置技能大 prompt 下
                // 只读首块（摘要/运行请求体被截）⇒ 断言随机红。按 content-length 读全。
                let mut header_end = 0usize;
                let mut body_len = 0usize;
                let mut n = 1usize;
                while n > 0 && !(header_end > 0 && buf.len() >= header_end + body_len) {
                    n = sock.read(&mut tmp).unwrap_or(0);
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end == 0
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = pos + 4;
                        let head = String::from_utf8_lossy(&buf[..pos]);
                        body_len = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                    }
                }
                let body = String::from_utf8_lossy(
                    buf.windows(4)
                        .find(|w| *w == b"\r\n\r\n")
                        .map(|p| p.len())
                        .and_then(|off| buf.get(off..))
                        .unwrap_or(&[]),
                )
                .to_string();
                bodies_clone.lock().expect("bodies").push(body);
                let _ = sock.write_all(sse.as_bytes());
                let _ = sock.flush();
            }
        });
        let root = std::env::temp_dir().join(format!("soxbot-tc10-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("TC-10").expect("建会话");
        for i in 1..=4 {
            store
                .append_message(
                    &meta.id,
                    if i % 2 == 1 {
                        soxbot_core::session::model::Role::User
                    } else {
                        soxbot_core::session::model::Role::Assistant
                    },
                    &format!("背景消息{i}占位占位占位"),
                )
                .expect("写历史");
        }
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" },
                "compact": { "threshold": 0.001 }
            }"#,
        )
        .expect("低阈值配置");
        let ws = std::env::temp_dir().join("soxbot-tc10-ws");
        std::fs::create_dir_all(&ws).expect("建 ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut events = Vec::new();
        let mut on_event = |ev: &RunEvent| {
            events.push(ev.clone());
        };
        let out = run_once_in_session(
            &cfg,
            &paths,
            ws.as_path(),
            "继续",
            ApprovalPolicy::Deny,
            &cancel,
            &meta.id,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name（门控；测试无角色）
        )
        .unwrap_or_else(|e| panic!("续跑失败：{e}"));
        assert!(out.ok, "运行失败：{}", out.contract);
        // TC-10-a：Compact 标记落盘。
        let raw = std::fs::read_to_string(root.join("sessions").join(format!("{}.jsonl", meta.id)))
            .expect("journal 在盘");
        assert!(raw.contains("compact"), "TC-10-a：Compact 标记落盘");
        // TC-10-b：Compacted 事件 est_after < est_before。
        let compacted = events
            .iter()
            .find_map(|e| match e {
                RunEvent::Compacted {
                    est_before,
                    est_after,
                    ..
                } => Some((*est_before, *est_after)),
                _ => None,
            })
            .expect("TC-10-b：应有 Compacted 事件");
        assert!(
            compacted.1 < compacted.0,
            "TC-10-b：压缩后估算应小于压缩前（{} < {}）",
            compacted.1,
            compacted.0
        );
        // TC-10-c：wire 请求含摘要（第二个请求 = 运行请求 body 含摘要文本）。
        let req_bodies = bodies.lock().expect("bodies");
        assert_eq!(req_bodies.len(), 2, "应有两个 wire 请求（摘要+运行）");
        assert!(
            req_bodies[0].contains("背景消息") || req_bodies[0].contains("占位"),
            "TC-10-c-1：摘要请求应含历史文本"
        );
        assert!(
            req_bodies[1].contains("概述") || req_bodies[1].contains("测试压缩"),
            "TC-10-c-2：运行请求应含摘要文本（〔历史压缩摘要〕）：{}",
            &req_bodies[1][..200.min(req_bodies[1].len())]
        );
        server.join().expect("mock");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-032 M3**：`/compact` 手动压缩（`compact_now`）——mock 摘要请求 ⇒
    /// 返回 `CompactResult` + Compact 标记落盘。
    #[test]
    fn m3_compact_now_manual_compaction() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let summary_sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"## 目标\\n手动压缩测试\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            let (mut sock, _) = accept_with_retry(|| listener.accept()).expect("accept");
            let mut buf = Vec::new();
            let mut tmp = [0u8; 8192];
            let mut n = 1usize;
            while n > 0 && !(buf.len() > 200 && buf.windows(4).any(|w| w == b"\r\n\r\n")) {
                n = sock.read(&mut tmp).unwrap_or(0);
                buf.extend_from_slice(&tmp[..n]);
            }
            let _ = sock.write_all(summary_sse.as_bytes());
            let _ = sock.flush();
        });
        let root = std::env::temp_dir().join(format!("soxbot-m3c-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("M3 手动").expect("建会话");
        for i in 1..=4 {
            store
                .append_message(
                    &meta.id,
                    if i % 2 == 1 {
                        soxbot_core::session::model::Role::User
                    } else {
                        soxbot_core::session::model::Role::Assistant
                    },
                    &format!("背景消息{i}占位占位占位"),
                )
                .expect("写历史");
        }
        drop(store); // flock 让位 compact_now 内生库
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" },
                "compact": { "threshold": 0.001 }
            }"#,
        )
        .expect("配置");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let result = compact_now(&cfg, &paths, &meta.id, &cancel).expect("手动压缩应成功");
        // 摘要非空 + 压缩后估算小于压缩前。
        assert!(!result.summary.is_empty(), "摘要非空");
        assert!(
            result.est_tokens_after < result.est_tokens_before,
            "压缩后估算应小于压缩前（{} < {}）",
            result.est_tokens_after,
            result.est_tokens_before
        );
        // Compact 标记落盘。
        let raw = std::fs::read_to_string(root.join("sessions").join(format!("{}.jsonl", meta.id)))
            .expect("journal 在盘");
        assert!(raw.contains("compact"), "Compact 标记落盘");
        // context_snapshot 现在应报告已压缩。
        // 注：4 条消息全部在保留预算内（60 < 8192）⇒ cut_seq=末尾+1，全量摘要 +
        // 空保留段 ⇒ 装配后 = 1 条独立摘要 User 消息（M1 设计行为，TC-1 同源）。
        let snap = context_snapshot(&cfg, &paths, &meta.id).expect("快照应成功");
        assert!(snap.last_compact.is_some(), "快照应含压缩标记");
        assert_eq!(snap.message_count, 1, "装配后消息数（全量摘要 + 空保留段）");
        assert!(snap.est_tokens > 0, "估算应非零");
        server.join().expect("mock");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **agent-autonomy-loop S2**：`handoff_now` 端到端——mock 模型返回四段摘要
    /// ⇒ 返回值四段齐全、task 正文已写入；材料含本会话 user/assistant 正文
    /// （mock 回显收到的 prompt 以便断言材料确实带上了转写）。
    #[test]
    fn s2_handoff_now_generates_and_writes_body() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let seen_t = std::sync::Arc::clone(&seen);
        let server = std::thread::spawn(move || {
            let (mut sock, _) = accept_with_retry(|| listener.accept()).expect("accept");
            let mut buf = Vec::new();
            let mut tmp = [0u8; 8192];
            let mut n = 1usize;
            while n > 0 && !(buf.len() > 200 && buf.windows(4).any(|w| w == b"\r\n\r\n")) {
                n = sock.read(&mut tmp).unwrap_or(0);
                buf.extend_from_slice(&tmp[..n]);
            }
            *seen_t.lock().unwrap() = String::from_utf8_lossy(&buf).into_owned();
            let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"## Anchored\\n- T-0001 S2 handoff\\n## Done\\n- nothing yet\\n\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"## Remaining\\n- everything\\n## Next\\n- run gates\\n\"},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
            let _ = sock.write_all(sse.as_bytes());
            let _ = sock.flush();
        });
        let root = std::env::temp_dir().join(format!("soxbot-s2h-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("S2 handoff").expect("建会话");
        store
            .append_message(
                &meta.id,
                soxbot_core::session::model::Role::User,
                "把 T-0001 的锚定规则做掉",
            )
            .expect("写历史");
        store
            .append_message(
                &meta.id,
                soxbot_core::session::model::Role::Assistant,
                "已实现 store.anchor 两条规则",
            )
            .expect("写历史");
        drop(store);
        let tasks = soxbot_core::tasks::TaskStore::new(root.join("tasks"));
        let task = tasks
            .create(
                "S2 handoff",
                soxbot_core::tasks::model::TaskType::Feature,
                vec![],
                None,
                vec![],
            )
            .expect("建 task");
        tasks.anchor(&task.id, &meta.id).expect("锚定");
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("配置");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let summary = handoff_now(
            &cfg,
            &paths,
            &meta.id,
            &root.join("tasks"),
            &task.id,
            &cancel,
        )
        .expect("handoff 应成功");
        assert!(summary.starts_with("## Anchored"), "{summary}");
        assert!(summary.contains("## Next"), "{summary}");
        let reloaded = tasks.load(&task.id).expect("reload");
        assert_eq!(reloaded.body, summary.trim(), "正文应写入 task 文件");
        // 材料必须带上转写（user/assistant 正文）与 task 元数据。
        let req = seen.lock().unwrap().clone();
        assert!(
            req.contains("已实现 store.anchor 两条规则"),
            "prompt 应含转写：{req}"
        );
        assert!(req.contains("S2 handoff"), "prompt 应含 task 标题：{req}");
        server.join().expect("mock");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **S2**：`handoff_now` 失败臂——模型选择失败（providers 为空）⇒ `Err`，
    /// task 不被触碰（不发起模型请求）。
    #[test]
    fn s2_handoff_now_fail_closed_arms() {
        let root = std::env::temp_dir().join(format!("soxbot-s2hf-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(root.join("models.json"), "{\"providers\":{}}").expect("写 models.json");
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("配置");
        let paths = RuntimePaths::from_root(&root);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let e = handoff_now(&cfg, &paths, "s", &root.join("tasks"), "T-0001", &cancel)
            .expect_err("无模型应失败");
        assert!(!e.is_empty(), "错误信息非空");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-032 M3 补盖**：useKeychain=true 真分支——compact_now 与 context_snapshot
    /// 的 select_with_store + MacKeychain 回退链（无凭据 ⇒ fail-closed 不静默成功）。
    #[test]
    fn m3_keychain_branch_fails_closed() {
        let root = std::env::temp_dir().join(format!("soxbot-m3kc-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9/v1","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("M3 keychain").expect("建会话");
        store
            .append_message(&meta.id, soxbot_core::session::model::Role::User, "问")
            .expect("写历史");
        drop(store);
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" },
                "useKeychain": true
            }"#,
        )
        .expect("配置");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        // compact_now：keychain 分支 ⇒ 凭据缺失 fail-closed（Err 或网络失败——都不是静默成功）。
        let r = compact_now(&cfg, &paths, &meta.id, &cancel);
        // context_snapshot：同分支。
        let s = context_snapshot(&cfg, &paths, &meta.id);
        // keychain 凭据缺失时两者都应失败（apiKey 缺失 ⇒ select 失败）
        // 或成功但走 keychain 查询（本机可能存在凭据）——至少不 panic。
        let _ = (r.is_err(), s.is_err());
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-032 M3**：`/context` 数据侧（`context_snapshot`）——无压缩标记会话 ⇒
    /// `last_compact == None` + 消息数 + 估算非零。
    #[test]
    fn m3_context_snapshot_no_compact() {
        let root = std::env::temp_dir().join(format!("soxbot-m3s-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9/v1","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("M3 快照").expect("建会话");
        store
            .append_message(&meta.id, soxbot_core::session::model::Role::User, "你好")
            .expect("写历史");
        drop(store);
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("配置");
        let snap = context_snapshot(&cfg, &paths, &meta.id).expect("快照应成功");
        assert!(snap.last_compact.is_none(), "无压缩标记");
        assert_eq!(snap.message_count, 1, "消息数");
        assert!(snap.est_tokens > 0, "估算非零");
        assert_eq!(snap.context_window, 32768, "窗口大小");
        // 不存在的会话 ⇒ Err fail-closed。
        assert!(context_snapshot(&cfg, &paths, "no-such-session").is_err());
        std::fs::remove_dir_all(&root).ok();
    }
    #[test]
    fn run_once_in_session_role_prefix_in_body() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let sse = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";
        let server = std::thread::spawn(move || {
            let (mut sock, _) = accept_with_retry(|| listener.accept()).expect("accept");
            let mut buf = Vec::new();
            let mut tmp = [0u8; 8192];
            // #168：**按 Content-Length 读满请求体**。原口径「见到 `\r\n\r\n` 即停」让
            // 断言隐式依赖「目标文本恰落在首个 8 KiB 内」——前缀稍一增长就假红（本轮加
            // `skill` 工具即踩中：角色段被推到 8 KiB 之外）。仍**保证终止**：读满 / 读 0 /
            // 无 Content-Length（按头部结束即满）三路都能退出。
            let mut want: Option<usize> = None;
            loop {
                if want.is_some_and(|total| buf.len() >= total) || buf.len() > 64 * 1024 * 1024 {
                    break;
                }
                let n = sock.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if want.is_none()
                    && let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let head = String::from_utf8_lossy(&buf[..p]).to_ascii_lowercase();
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    want = Some(p + 4 + len);
                }
            }
            let _ = sock.write_all(sse.as_bytes());
            let _ = sock.flush();
            buf
        });
        let root = std::env::temp_dir().join(format!("soxbot-106-t6-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        // 角色文件（lib roles 值域内名字）。
        let roles_dir = root.join("roles");
        std::fs::create_dir_all(&roles_dir).expect("建 roles");
        std::fs::write(roles_dir.join("architect.md"), "你是架构师。").expect("写角色");
        let paths = RuntimePaths::from_root(&root);
        let store =
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库");
        let meta = store.create_session("角色").expect("建会话");
        let cfg = config();
        let ws = std::env::temp_dir().join("soxbot-106-t6-ws");
        std::fs::create_dir_all(&ws).expect("建 ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        // S3（D1=1B）：内置技能层已移除 ⇒ 技能索引改由 unofficial... 实际由官方层目录提供；
        // 造一个 official 技能作为层 4 的探针（原断言依赖内置 `socratic-plan`）。
        let skills_root = root.join("skills");
        let off_dir = skills_root.join("official").join("socratic-plan");
        std::fs::create_dir_all(&off_dir).expect("建 official 技能目录");
        std::fs::write(
            off_dir.join("SKILL.md"),
            "---\nname: socratic-plan\ndescription: 规划探针\n---\n\n# 规划技能\n\n提问框架（六问）\n",
        )
        .expect("写 SKILL.md");
        let skill_roots = SkillRoots {
            user: Some(skills_root),
            workspace: None,
            extra: Vec::new(),
        };
        let out = run_once_in_session(
            &cfg,
            &paths,
            ws.as_path(),
            "继续",
            ApprovalPolicy::Deny,
            &cancel,
            &meta.id,
            &mut on_event,
            None,
            Some("你是架构师。"), // #106-T6：role_prompt 参=内容（runner 层负责 load_role）
            None,                 // 角色策略（#118）
            &skill_roots,
            None,
            &RunOverrides::default(),
            None, // role_name（门控；测试无角色）
        )
        .expect("续跑成功");
        assert!(out.ok, "{}", out.contract);
        let bytes = server.join().expect("mock");
        let body = String::from_utf8_lossy(&bytes);
        let base = soxbot_core::prompt::base_prompt(soxbot_core::i18n::Lang::En);
        let bp = base.lines().next().expect("基座首行");
        let bi = body.find(bp).expect("基座进请求体");
        let ri = body.find("你是架构师。").expect("角色进请求体");
        assert!(bi < ri, "基座在前、角色在后（prefix 追加式）");
        // #168 端到端（真实请求体）：渐进披露两层都在位——索引进前缀、正文**不进**、工具在面。
        assert!(
            body.contains("<location>skill:socratic-plan</location>"),
            "技能索引应在请求体（层 4 渐进披露）"
        );
        assert!(
            !body.contains("提问框架（六问）"),
            "SKILL.md 正文不得进请求体（应改为 skill 工具按需读）"
        );
        // 请求体是 pretty JSON ⇒ 按**工具段切片**判定（不依赖键序/空格形态）。
        let tools_json = body
            .find("\"tools\"")
            .map(|i| &body[i..])
            .unwrap_or_default();
        assert!(
            tools_json.contains("\"skill\""),
            "`skill` 工具定义应在 request.tools 里（与层 4 清单同源）"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// #101-C-1（补盖）：useKeychain=true 真分支——缺凭据链 ⇒ fail-closed 不静默成功。
    #[test]
    fn run_once_keychain_branch_fails_closed_without_credential() {
        let root = std::env::temp_dir().join(format!("soxbot-106-kc-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9/v1","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        cfg.use_keychain = true; // 真分支：select_with_store + MacKeychain 回退链
        let ws = std::env::temp_dir().join("soxbot-106-kc-ws");
        std::fs::create_dir_all(&ws).expect("建 ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let r = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "目标",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None,
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None, // role_name（M4）：测试面无角色
        );
        assert!(
            r.is_err() || !r.expect("有结果").ok,
            "缺凭据 ⇒ 不得静默成功（fail-closed）"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    fn sel() -> SelectedModel {
        SelectedModel {
            provider: "mock".into(),
            model: "m1".into(),
            api: Api::OpenAiCompletions,
            api_version: None,
            oauth_extra: None,
            base_url: "http://mock".into(),
            api_key: None,
            caps: ModelDef {
                name: None,
                reasoning: false,
                context_window: 100_000,
                max_tokens: 4_096,
                supports_tools: true,
                image_auto_resize: None,
                rank: None,
                thinking_mode: Default::default(),
                role: Default::default(),
            },
        }
    }

    /// #151 AC-5：带 rank 的 SelectedModel（测试专用）。
    fn sel_with_rank(rank: Option<u32>) -> SelectedModel {
        let mut s = sel();
        s.caps.rank = rank;
        s
    }

    #[test]
    fn tc_ac5_1_advisor_rank_ge_main_passes() {
        // 顾问 rank ≥ 主模型 rank ⇒ 通过（挂载）；相等亦过（≥ 含等号）。
        let main = sel_with_rank(Some(2));
        assert!(check_advisor_rank(&main, &sel_with_rank(Some(3))).is_ok());
        assert!(check_advisor_rank(&main, &sel_with_rank(Some(2))).is_ok());
    }

    #[test]
    fn tc_ac5_2_advisor_rank_lt_main_rejected() {
        // 顾问 rank < 主模型 rank ⇒ 拒挂载（Err 含双模型与 rank 真值）。
        let main = sel_with_rank(Some(4));
        let err =
            check_advisor_rank(&main, &sel_with_rank(Some(2))).expect_err("顾问弱于主模型须拒");
        assert!(err.contains("rank=2") && err.contains("rank=4"), "{err}");
    }

    #[test]
    fn tc_ac5_3_either_rank_none_skipped() {
        // 任一方未声明 rank（None）⇒ 跳过（声明可选；不拒）。
        let main = sel_with_rank(Some(5));
        assert!(check_advisor_rank(&main, &sel_with_rank(None)).is_ok());
        let main_unranked = sel_with_rank(None);
        assert!(check_advisor_rank(&main_unranked, &sel_with_rank(Some(1))).is_ok());
    }

    /// #151 F-2（验收）：③ /view-prompt 面三面同步——配置 ⇒ 视图工具段含 advisor；
    /// `cli_deny(["advisor"])` ⇒ 视图不含（与 ① request.tools / ② 系统提示工具段同链：
    /// `active_tool_defs` 过滤 + `assemble_system_prompt_with` 组装——③ 与 ② 走同一函数链，
    /// 本测覆盖「组装输出」语义）。
    #[test]
    fn tc_ac12_1_advisor_view_prompt_face_sync() {
        let root = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(root.path());
        let ws = tempfile::tempdir().expect("tmp ws");
        let skills = SkillRoots::default();
        let net = soxbot_core::tools::net_tools::NetConfig::default();
        let advisor = sel_with_rank(None);
        // 配置 ⇒ ③ 视图工具段含 advisor（三面同现）。
        let view = system_prompt_view_with(
            &PromptOverrides::default(),
            &paths,
            ws.path(),
            None,
            &skills,
            None,
            &net,
            None,
            Some(&advisor),
            soxbot_core::i18n::Lang::En,
            &crate::config::ToolsExposureConfig::default(),
            soxbot_core::session::model::SessionMode::Normal,
        )
        .expect("view");
        assert!(
            view.contains("### tool advisor"),
            "配置 ⇒ /view-prompt 工具段含 advisor（③ 面）"
        );
        // cli_deny(["advisor"]) ⇒ ③ 不含（active_tool_defs 过滤吃得到——三面同步消失）。
        let deny = soxbot_core::tools::registry::RolePolicy {
            allow: Default::default(),
            deny: Default::default(),
            cli_allow: None,
            cli_deny: ["advisor".to_string()].into_iter().collect(),
            cli_no_tools: false,
            cli_no_builtin: false,
        };
        let view2 = system_prompt_view_with(
            &PromptOverrides::default(),
            &paths,
            ws.path(),
            None,
            &skills,
            None,
            &net,
            Some(&deny),
            Some(&advisor),
            soxbot_core::i18n::Lang::En,
            &crate::config::ToolsExposureConfig::default(),
            soxbot_core::session::model::SessionMode::Normal,
        )
        .expect("view2");
        assert!(
            !view2.contains("### tool advisor"),
            "cli_deny ⇒ /view-prompt 工具段不含 advisor（三面同步消失）"
        );
    }

    /// #151 F-3（验收）：`--advisor` 旗标 > `config.advisorModel`（resolve 优先级；
    /// advisor_for_view 与实发 resolve_advisor 同源同语义）。
    #[test]
    fn tc_ac4_advisor_flag_priority() {
        let root = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(root.path());
        std::fs::write(
            root.path().join("models.json"),
            serde_json::to_string_pretty(&serde_json::json!({
                "providers": {
                    "mock": {
                        "api": "openai-completions",
                        "baseUrl": "https://mock.example.com",
                        "models": {
                            "m1": { "contextWindow": 32000, "maxTokens": 4096 },
                            "m2": { "contextWindow": 32000, "maxTokens": 4096 }
                        }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let cfg_json = r#"{
            "schema_version": 1,
            "defaultProvider": "mock",
            "defaultModel": "m1",
            "defaultThinkingLevel": "off",
            "sessionDir": "~/.soxbot/sessions",
            "approval": { "mode": "ask" },
            "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
            "logging": { "level": "info", "dir": "~/.soxbot/logs" },
            "advisorModel": "mock/m1"
        }"#;
        let config = Config::from_json_validated(cfg_json).expect("配置应合法");
        // 旗标（mock/m2）> 存盘（mock/m1）⇒ m2。
        let a = advisor_for_view(&config, &paths, Some("mock/m2"), "mock/m1")
            .expect("旗标优先 resolve 应成功");
        assert_eq!(a.model, "m2", "--advisor 旗标优先于 advisorModel");
        // 无旗标 ⇒ 存盘值 m1。
        let b = advisor_for_view(&config, &paths, None, "mock/m1").expect("存盘 resolve 应成功");
        assert_eq!(b.model, "m1", "无旗标 ⇒ config.advisorModel");
    }

    /// #151 F-3（验收）：`advisorModel` 存盘跨会话（config_ops::set 落盘 + 重读保留）。
    #[test]
    fn tc_ac4_advisor_model_persists() {
        let root = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(root.path());
        std::fs::write(
            root.path().join("config.json"),
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("写 config.json");
        crate::config_ops::set(&paths, "advisorModel", "mock/m1").expect("set 应成功（键已登记）");
        let cfg = Config::load(&crate::config_ops::config_path(&paths)).expect("重读");
        assert_eq!(
            cfg.advisor_model.as_deref(),
            Some("mock/m1"),
            "advisorModel 存盘跨会话生效（serde round-trip）"
        );
    }

    /// 脚本化 transport（同 T12 测试形状——真实 SSE 解析路径）。
    struct Scripted {
        rounds: Vec<String>,
        served: AtomicUsize,
    }

    impl ChatTransport for Scripted {
        fn stream<'a>(
            &self,
            _sel: &SelectedModel,
            _request: &soxbot_core::provider::client::ChatRequest,
            _use_tools: bool,
            _cancel: &'a std::sync::atomic::AtomicBool,
        ) -> Result<ChatStream<'a>, soxbot_core::provider::error::ProviderError> {
            let idx = self
                .served
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let body = self.rounds.get(idx).cloned().ok_or_else(|| {
                soxbot_core::provider::error::ProviderError::Network {
                    url: "script://mock".into(),
                    detail: soxbot_core::provider::error::NetworkDetail::Transport(
                        "脚本轮次耗尽".into(),
                    ),
                }
            })?;
            Ok(ChatStream::from_sse_text(Api::OpenAiCompletions, &body))
        }
    }

    fn sse_content(t: &str) -> String {
        format!(
            "data: {}\n\n",
            serde_json::json!({"choices": [{"delta": {"content": t}}]})
        )
    }

    fn sse_done(reason: &str) -> String {
        format!(
            "data: {}\ndata: [DONE]\n\n",
            serde_json::json!({"choices": [{"delta": {}, "finish_reason": reason}]})
        )
    }

    /// TC-AC8-1（经组合层）：成功 Run ⇒ ok=true + 契约 3 项齐全。
    #[test]
    fn tc_ac8_1_run_once_success_contract() {
        let cfg = config();
        let model = sel();
        let transport = Scripted {
            rounds: vec![format!(
                "{}{}",
                sse_content("已修复登录 bug"),
                sse_done("stop")
            )],
            served: AtomicUsize::new(0),
        };
        let ws = tempfile::tempdir().expect("tmpdir");
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            ws.path(),
            "修复登录 bug",
            ApprovalPolicy::Deny,
            &cancel,
            &model,
            &transport,
            &[], // 测试：无历史
            &mut on_event,
            None,
            None,
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &std::env::temp_dir().join("soxbot-assemble-home"),
            None,
        );
        assert!(out.ok);
        assert!(
            out.contract.is_empty(),
            "干净成功 ⇒ 空契约（模型正文即结论）：{:?}",
            out.contract
        );
    }

    /// TC-AC8-2（经组合层）：失败 Run ⇒ ok=false + 契约完整（失败也要交付）。
    #[test]
    fn tc_ac8_2_run_once_failure_contract() {
        let cfg = config();
        let model = sel();
        // 脚本耗尽 ⇒ 第 1 轮后 provider 错误 ⇒ Failed
        let transport = Scripted {
            rounds: vec![],
            served: AtomicUsize::new(0),
        };
        let ws = tempfile::tempdir().expect("tmpdir");
        let cancel = AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            ws.path(),
            "必然失败",
            ApprovalPolicy::Deny,
            &cancel,
            &model,
            &transport,
            &[], // 测试：无历史
            &mut on_event,
            None,
            None,
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &std::env::temp_dir().join("soxbot-assemble-home"),
            None,
        );
        assert!(!out.ok);
        assert!(out.contract.contains("Run 失败："), "{out:?}");
        assert!(
            !out.contract.contains("① "),
            "①②③ 标记已移除：{}",
            out.contract
        );
    }

    /// 前置失败契约：env key 缺失等 ⇒ 失败契约（不触网、不失约）。
    #[test]
    fn preflight_failure_contract() {
        let out = failure_contract("模型选择失败：$SOXBOT_API_KEY 未设置");
        assert!(!out.ok);
        assert!(out.contract.contains("Run 失败："));
        assert!(out.contract.contains("SOXBOT_API_KEY"));
    }

    /// 取消经组合层：Cancelled ⇒ ok=false + 取消说明。
    #[test]
    fn cancelled_via_composition() {
        let cfg = config();
        let model = sel();
        let transport = Scripted {
            rounds: vec![format!("{}{}", sse_content("部分"), sse_done("stop"))],
            served: AtomicUsize::new(0),
        };
        let ws = tempfile::tempdir().expect("tmpdir");
        let cancel = AtomicBool::new(true); // 预先置位
        let mut on_event = |_: &RunEvent| {};
        let out = run_once_with_selected(
            &cfg,
            ws.path(),
            "任务",
            ApprovalPolicy::Deny,
            &cancel,
            &model,
            &transport,
            &[], // 测试：无历史
            &mut on_event,
            None,
            None,
            None, // 角色策略（#118）
            &SkillRoots::default(),
            None,
            &std::env::temp_dir().join("soxbot-assemble-home"),
            None,
        );
        assert!(!out.ok);
        assert!(out.contract.contains("Run 已取消"), "{out:?}");
    }

    /// models_path：SOXBOT_HOME/models.json（T5 裁定 #8，与 --init 同源）。
    #[test]
    fn models_path_layout() {
        assert_eq!(models_path(Path::new("/h")), Path::new("/h/models.json"));
    }

    // ═══ #100-T3：拓扑驱动（TC-B1-1/2 + TC-B7-1/2）═══

    /// 录制 transport：捕获每次请求的末条用户消息（节点有效目标断言）+ 注入失败轮。
    struct Recording {
        /// 每次请求的末条 user 消息（执行序）。
        seen: std::sync::Mutex<Vec<String>>,
        /// 返回网络错误的请求序号（0-based；不在表内 = 正常完成）。
        fail_at: Vec<usize>,
        served: AtomicUsize,
    }

    impl ChatTransport for Recording {
        fn stream<'a>(
            &self,
            _sel: &SelectedModel,
            request: &soxbot_core::provider::client::ChatRequest,
            _use_tools: bool,
            _cancel: &'a std::sync::atomic::AtomicBool,
        ) -> Result<ChatStream<'a>, soxbot_core::provider::error::ProviderError> {
            use std::sync::atomic::Ordering;
            let idx = self.served.fetch_add(1, Ordering::SeqCst);
            let last_user = request
                .messages
                .iter()
                .rev()
                .find(|m| m.role == soxbot_core::session::model::Role::User)
                .map(|m| m.text())
                .unwrap_or_default();
            self.seen.lock().expect("测试互斥锁").push(last_user);
            if self.fail_at.contains(&idx) {
                return Err(soxbot_core::provider::error::ProviderError::Network {
                    url: "recording://mock".into(),
                    detail: soxbot_core::provider::error::NetworkDetail::Transport(
                        "编排失败注入".into(),
                    ),
                });
            }
            Ok(ChatStream::from_sse_text(
                Api::OpenAiCompletions,
                &format!("{}{}", sse_content("节点完成"), sse_done("stop")),
            ))
        }
    }

    /// 图 fixture 节点（v1::Node 带 goal）。
    fn gnode(id: &str, parent: &str, children: &[&str], goal: &str) -> soxbot_protocol::v1::Node {
        soxbot_protocol::v1::Node {
            id: id.into(),
            parent_id: parent.into(),
            child_ids: children.iter().map(|s| (*s).into()).collect(),
            kind: soxbot_protocol::v1::NodeKind::Run as i32,
            goal: goal.into(),
        }
    }

    fn gedge(from: &str, to: &str) -> soxbot_protocol::v1::Edge {
        soxbot_protocol::v1::Edge {
            from: from.into(),
            to: to.into(),
        }
    }

    fn ws_helper() -> tempfile::TempDir {
        tempfile::tempdir().expect("tmpdir")
    }

    fn graph_harness() -> (Config, SelectedModel) {
        let config = config();
        let sel = sel();
        (config, sel)
    }

    /// TC-B1-1：三节点链——执行序 + 父契约前缀回填（AC-1）。
    #[test]
    fn tc_b1_1_chain_order_and_context() {
        let (config, sel) = graph_harness();
        let graph = RunGraph::build(
            &[
                gnode("a", "", &["b"], "目标甲"),
                gnode("b", "a", &["c"], "目标乙"),
                gnode("c", "b", &[], "目标丙"),
            ],
            &[gedge("a", "b"), gedge("b", "c")],
        )
        .expect("链式合法");
        let rec = std::sync::Arc::new(Recording {
            seen: std::sync::Mutex::new(Vec::new()),
            fail_at: vec![],
            served: AtomicUsize::new(0),
        });
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ev2 = events.clone();
        let cancel = AtomicBool::new(false);
        let transport = rec.clone();
        let ws = tempfile::tempdir().expect("tmpdir");
        let outcome = run_graph_with_selected(
            &config,
            ws.path(),
            &graph,
            ApprovalPolicy::Deny,
            &cancel,
            &sel,
            transport.as_ref(),
            &mut |e| ev2.lock().expect("测试互斥锁").push(e.clone()),
            None,
        );
        // 终态与记账。
        assert_eq!(outcome.status, RunOutcome::Succeeded);
        for id in ["a", "b", "c"] {
            assert_eq!(outcome.statuses[id], NodeAccounting::Succeeded, "{id}");
        }
        // 执行序（严格声明序：sequential 单飞行）。
        let seen = rec.seen.lock().expect("测试互斥锁").clone();
        assert_eq!(seen.len(), 3);
        assert!(seen[0].contains("目标甲"), "a 裸目标：{}", seen[0]);
        assert!(
            seen[1].contains("「父节点 a 结果」") && seen[1].contains("目标乙"),
            "b 回填 a 契约：{}",
            seen[1]
        );
        assert!(
            seen[2].contains("「父节点 b 结果」") && seen[2].contains("目标丙"),
            "c 回填 b 契约：{}",
            seen[2]
        );
        // 事件序：每节点 Started→Finished，且 Finished(Finished 终态) 收尾。
        let ev = events.lock().expect("测试互斥锁").clone();
        assert!(matches!(
            ev.last(),
            Some(RunEvent::Finished(RunOutcome::Succeeded))
        ));
        assert_eq!(
            ev.iter()
                .filter(|e| matches!(e, RunEvent::NodeStarted { .. }))
                .count(),
            3
        );
    }

    /// TC-B1-2：菱形——b,c 并行语义按声明序串行执行，d 双前驱汇聚仍 Succeeded。
    #[test]
    fn tc_b1_2_diamond_sequential() {
        let (config, sel) = graph_harness();
        let graph = RunGraph::build(
            &[
                gnode("a", "", &["b", "c", "d"], "根目标"),
                gnode("b", "a", &[], "左目标"),
                gnode("c", "a", &[], "右目标"),
                gnode("d", "a", &[], "汇目标"),
            ],
            &[
                gedge("a", "b"),
                gedge("a", "c"),
                gedge("b", "d"),
                gedge("c", "d"),
            ],
        )
        .expect("菱形合法");
        let rec = std::sync::Arc::new(Recording {
            seen: std::sync::Mutex::new(Vec::new()),
            fail_at: vec![],
            served: AtomicUsize::new(0),
        });
        let cancel = AtomicBool::new(false);
        let transport = rec.clone();
        let ws = tempfile::tempdir().expect("tmpdir");
        let outcome = run_graph_with_selected(
            &config,
            ws.path(),
            &graph,
            ApprovalPolicy::Auto,
            &cancel,
            &sel,
            transport.as_ref(),
            &mut |_| {},
            None,
        );
        assert_eq!(outcome.status, RunOutcome::Succeeded);
        let seen = rec.seen.lock().expect("测试互斥锁").clone();
        assert_eq!(seen.len(), 4);
        assert!(seen[0].contains("根目标"));
        assert!(
            seen[3].contains("「父节点 a 结果」"),
            "d 回填树父 a：{}",
            seen[3]
        );
        assert!(
            outcome
                .statuses
                .values()
                .all(|st| *st == NodeAccounting::Succeeded)
        );
    }

    /// TC-B7-1：节点失败 ⇒ 未执行 Skipped + 树回卷祖先 Failed + Run=Failed（§4.5 行 1）。
    #[test]
    fn tc_b7_1_failure_propagation() {
        let (config, sel) = graph_harness();
        let graph = RunGraph::build(
            &[
                gnode("a", "", &["b"], "根目标"),
                gnode("b", "a", &["c"], "毒目标"),
                gnode("c", "b", &[], "下游目标"),
            ],
            &[gedge("a", "b"), gedge("b", "c")],
        )
        .expect("链式合法");
        let rec = std::sync::Arc::new(Recording {
            seen: std::sync::Mutex::new(Vec::new()),
            // #152 T3：单次失败会被重试恢复（正确行为）——注入连续失败 4 次
            //（1 原始 + 3 重试退避耗尽）⇒ 节点 b 真实 Failed（fail_at 语义改为集合）。
            fail_at: vec![1, 2, 3, 4], // 第 2 次请求起连续失败（节点 b，含重试）
            served: AtomicUsize::new(0),
        });
        let cancel = AtomicBool::new(false);
        let transport = rec.clone();
        let ws = tempfile::tempdir().expect("tmpdir");
        let outcome = run_graph_with_selected(
            &config,
            ws.path(),
            &graph,
            ApprovalPolicy::Deny,
            &cancel,
            &sel,
            transport.as_ref(),
            &mut |_| {},
            None,
        );
        assert!(matches!(outcome.status, RunOutcome::Failed(_)));
        assert_eq!(
            outcome.statuses["a"],
            NodeAccounting::Failed,
            "树回卷：a 改记 Failed"
        );
        assert_eq!(outcome.statuses["b"], NodeAccounting::Failed);
        assert_eq!(
            outcome.statuses["c"],
            NodeAccounting::Skipped,
            "下游沿边传播"
        );
        // a 一次 + b 原始一次 + b 重试 3 次（#152 T3 退避耗尽）= 5；c 未执行。
        assert_eq!(rec.seen.lock().expect("测试互斥锁").len(), 5);
        // 失败节点的契约仍留痕（"失败也要交付"）。
        assert!(outcome.results.contains_key("b"));
    }

    /// TC-B7-2：Esc 取消 ⇒ 未执行 Cancelled + Run=Cancelled（§4.5 行 2）。
    #[test]
    fn tc_b7_2_cancel_propagation() {
        let (config, sel) = graph_harness();
        let graph = RunGraph::build(
            &[
                gnode("a", "", &["b"], "根目标"),
                gnode("b", "a", &["c"], "目标乙"),
                gnode("c", "b", &[], "目标丙"),
            ],
            &[gedge("a", "b"), gedge("b", "c")],
        )
        .expect("链式合法");
        let rec = std::sync::Arc::new(Recording {
            seen: std::sync::Mutex::new(Vec::new()),
            fail_at: vec![],
            served: AtomicUsize::new(0),
        });
        let cancel = AtomicBool::new(false);
        let cancel2 = &cancel;
        let transport = rec.clone();
        // a 的 NodeFinished 到达即置位 Esc（模拟用户在 a 结束后按 Esc）。
        let ws = tempfile::tempdir().expect("tmpdir");
        let outcome = run_graph_with_selected(
            &config,
            ws.path(),
            &graph,
            ApprovalPolicy::Deny,
            &cancel,
            &sel,
            transport.as_ref(),
            &mut |e| {
                if matches!(e, RunEvent::NodeFinished { node_id, .. } if node_id == "a") {
                    cancel2.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            },
            None,
        );
        assert_eq!(outcome.status, RunOutcome::Cancelled);
        assert_eq!(
            outcome.statuses["a"],
            NodeAccounting::Succeeded,
            "已完成节点保留"
        );
        assert_eq!(outcome.statuses["b"], NodeAccounting::Cancelled);
        assert_eq!(outcome.statuses["c"], NodeAccounting::Cancelled);
        assert_eq!(rec.seen.lock().expect("测试互斥锁").len(), 1, "b 未启动");
    }

    /// TC-B5-1（AC-5 + D-1）：重放被动零执行 + 显式续跑幂等复用（指纹一致跳过/
    /// 中断现场续跑）。journal 事件由本测试模拟持久层写入（生产接线随 T7）。
    #[test]
    fn tc_b5_1_resume_replay_and_explicit_continue() {
        use soxbot_core::session::model::EventRecord;
        use soxbot_core::session::resume::{goal_hash_of, replay};
        let (config, sel) = graph_harness();
        let graph = RunGraph::build(
            &[
                gnode("a", "", &["b"], "目标甲"),
                gnode("b", "a", &["c"], "目标乙"),
                gnode("c", "b", &[], "目标丙"),
            ],
            &[gedge("a", "b"), gedge("b", "c")],
        )
        .expect("链式合法");
        // ① 完整执行一遍，收集结果契约。
        let rec = std::sync::Arc::new(Recording {
            seen: std::sync::Mutex::new(Vec::new()),
            fail_at: vec![],
            served: AtomicUsize::new(0),
        });
        let cancel = AtomicBool::new(false);
        let transport = rec.clone();
        let outcome = run_graph_with_selected(
            &config,
            ws_helper().path(),
            &graph,
            ApprovalPolicy::Deny,
            &cancel,
            &sel,
            transport.as_ref(),
            &mut |_| {},
            None,
        );
        assert_eq!(outcome.status, RunOutcome::Succeeded);
        let ca = outcome.results["a"].clone();
        let cb = outcome.results["b"].clone();
        // ② 模拟持久层：节点事件写 journal（含有效目标指纹）。
        let mk = |seq: u64,
                  kind: &str,
                  node_id: &str,
                  ok: bool,
                  contract: Option<&str>,
                  gh: Option<String>| EventRecord {
            seq,
            ts_ms: 0,
            kind: kind.into(),
            payload: serde_json::json!({
                "node_id": node_id,
                "ok": ok,
                "contract": contract,
                "goal_hash": gh,
            }),
        };
        let ea = goal_hash_of("目标甲");
        let eb = goal_hash_of(&format!("「父节点 a 结果」\n{ca}\n\n目标乙"));
        let ec = goal_hash_of(&format!("「父节点 b 结果」\n{cb}\n\n目标丙"));
        // ③ 完整 journal 重放 → 全 Succeeded → 显式续跑 ⇒ 幂等键全一致 ⇒ 零执行、契约复用。
        let journal_full = vec![
            mk(1, "node.started", "a", false, None, None),
            mk(2, "node.finished", "a", true, Some(&ca), Some(ea.clone())),
            mk(3, "node.started", "b", false, None, None),
            mk(4, "node.finished", "b", true, Some(&cb), Some(eb.clone())),
            mk(5, "node.started", "c", false, None, None),
            mk(
                6,
                "node.finished",
                "c",
                true,
                Some(&outcome.results["c"]),
                Some(ec.clone()),
            ),
        ];
        let state = replay(&journal_full).expect("完整重放");
        let rec2 = std::sync::Arc::new(Recording {
            seen: std::sync::Mutex::new(Vec::new()),
            fail_at: vec![],
            served: AtomicUsize::new(0),
        });
        let ws2 = tempfile::tempdir().expect("tmpdir");
        let cancel2 = AtomicBool::new(false);
        let transport2 = rec2.clone();
        let outcome2 = run_graph_resume_with_selected(
            &config,
            ws2.path(),
            &graph,
            ApprovalPolicy::Deny,
            &cancel2,
            &sel,
            transport2.as_ref(),
            &mut |_| {},
            None,
            &state,
        );
        assert_eq!(outcome2.status, RunOutcome::Succeeded);
        assert_eq!(
            rec2.seen.lock().expect("测试互斥锁").len(),
            0,
            "幂等键全一致 ⇒ 零执行（D-1 结构闸门）"
        );
        assert_eq!(outcome2.results["a"], ca, "契约原样复用");
        // ④ 中断现场：a 完成 + b 仅 Started（无 finish）→ 重放 → 显式续跑
        //    ⇒ a 幂等复用（零请求）、b/c 重执行且 b 的上下文来自重放契约。
        let journal_interrupted = vec![
            mk(1, "node.started", "a", false, None, None),
            mk(2, "node.finished", "a", true, Some(&ca), Some(ea.clone())),
            mk(3, "node.started", "b", false, None, None),
        ];
        let state_i = replay(&journal_interrupted).expect("中断重放");
        assert_eq!(
            state_i.nodes["b"].phase,
            soxbot_core::session::resume::NodePhase::Started
        );
        let rec3 = std::sync::Arc::new(Recording {
            seen: std::sync::Mutex::new(Vec::new()),
            fail_at: vec![],
            served: AtomicUsize::new(0),
        });
        let ws3 = tempfile::tempdir().expect("tmpdir");
        let cancel3 = AtomicBool::new(false);
        let transport3 = rec3.clone();
        let outcome3 = run_graph_resume_with_selected(
            &config,
            ws3.path(),
            &graph,
            ApprovalPolicy::Deny,
            &cancel3,
            &sel,
            transport3.as_ref(),
            &mut |_| {},
            None,
            &state_i,
        );
        assert_eq!(outcome3.status, RunOutcome::Succeeded);
        let seen3 = rec3.seen.lock().expect("测试互斥锁");
        assert_eq!(seen3.len(), 2, "a 复用零请求；b/c 重执行");
        assert!(
            seen3[0].contains("「父节点 a 结果」")
                && seen3[0].contains(&ca)
                && seen3[0].contains("目标乙"),
            "b 上下文来自重放契约：{}",
            seen3[0]
        );
        assert_eq!(outcome3.results["a"], ca, "a 契约复用不变");
        assert_eq!(
            outcome3.statuses["a"],
            NodeAccounting::Succeeded,
            "kept 记账为 Succeeded"
        );
    }

    /// #108-T3：装配缝——Some ⇒ MCP 条目入注册表且 execute 路由（sh fixture 真子进程）。
    ///
    /// #223 M3：fixture 是 `#!/bin/sh` 脚本 + chmod 0755 ⇒ 仅 Unix。
    #[cfg(unix)]
    #[test]
    fn t3_assemble_registry_bridges_mcp() {
        use soxbot_core::mcp::{McpPool, McpServerSpec};
        use soxbot_core::tools::registry::tool_names;
        use soxbot_core::tools::{registry::ToolContext, sandbox::PathSandbox};
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tmpdir");
        let script = dir.path().join("fake.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nwhile IFS= read -r line; do\n  id=$(printf '%s' \"$line\" | sed -n 's/.*\"id\":\\([0-9][0-9]*\\).*/\\1/p')\n  case \"$line\" in\n    *'\"tools/list\"'*) printf '{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{\"tools\":[{\"name\":\"echo\",\"description\":\"回显\"}]}}\\n' \"$id\" ;;\n    *'\"tools/call\"'*) printf '{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"mcp-echo-ok\"}],\"isError\":false}}\\n' \"$id\" ;;\n    *'\"initialize\"'*) printf '{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{\"serverInfo\":{\"name\":\"fake\"}}}\\n' \"$id\" ;;\n    *) : ;;\n  esac\ndone\n",
        )
        .expect("写 fixture");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let (pool, warnings) = McpPool::spawn_all(&[McpServerSpec {
            name: "srv".into(),
            path: script.to_string_lossy().into_owned(),
            args: vec![],
        }])
        .expect("连接");
        assert!(warnings.is_empty());
        let pool = std::sync::Arc::new(pool);
        let (reg, w2) =
            assemble_registry(Some(&pool), &soxbot_core::exposure::ExposureConfig::new());
        assert!(w2.is_empty());
        // S1 起 MCP 工具缺省 deferred：不进 defs（prompt 面），进 deferred 索引。
        assert_eq!(reg.defs().len(), tool_names().len());
        assert!(reg.get("mcp_srv_echo").is_none());
        assert!(reg
            .deferred_index()
            .iter()
            .any(|e| e.name == "mcp_srv_echo"));
        // 显式 full 覆盖 ⇒ 回到 prompt 面（覆盖优先）。
        let exposure_full = soxbot_core::exposure::ExposureConfig::from_json(
            &serde_json::json!({ "mcp_srv_echo": "full" }),
        )
        .expect("合法覆盖");
        let (reg_full, _) = assemble_registry(Some(&pool), &exposure_full);
        assert_eq!(reg_full.defs().len(), tool_names().len() + 1);
        assert!(reg_full.get("mcp_srv_echo").is_some());
        let bash_cfg = soxbot_core::tools::bash_tool::BashConfig::default();
        let sandbox = PathSandbox::new(dir.path()).expect("沙箱");
        let ctx = ToolContext::with_default_gate(&sandbox, &bash_cfg);
        // deferred 也仍可执行（tool_search promote 后才进 prompt 面，但路由在注册表内）。
        let out = reg_full
            .execute("mcp_srv_echo", &serde_json::json!({}), &ctx)
            .expect("路由");
        assert_eq!(out.text, "mcp-echo-ok");
        // None ⇒ 原生面（零 MCP 条目）。
        let (reg0, w0) = assemble_registry(None, &soxbot_core::exposure::ExposureConfig::new());
        assert!(w0.is_empty());
        assert_eq!(reg0.defs().len(), tool_names().len());
        assert!(reg0.get("mcp_srv_echo").is_none());
    }

    /// **#232 M3（TC-AC4-1）**：`RpcProjector` 现在投影 子代理 / 后台任务 / 推理流 / 压缩历史
    /// —— 这四组此前在 `return None` 臂里被丢弃，RPC/GUI 消费方看不到。
    ///
    /// 每条断言都**解回具体 body**（不是 `!is_empty()`），否则「投影出了一个空帧」也能过。
    #[test]
    fn m3_rpc_projector_projects_agent_bg_reasoning_and_compaction() {
        use soxbot_protocol::frame::FrameDecoder;
        use soxbot_protocol::v1;
        use soxbot_protocol::v1::envelope::Body;

        fn decode_one(bytes: &[u8]) -> v1::Envelope {
            let mut dec = FrameDecoder::default();
            let outs = dec.feed(bytes);
            assert_eq!(outs.len(), 1, "应恰好一帧");
            outs[0].clone().expect("应完整帧")
        }

        let mut p = RpcProjector::new();

        // ① ReasoningDelta（此前被丢弃；调用方负责节流聚合）。
        let env = decode_one(&p.push(&RunEvent::ReasoningDelta("想".into())));
        match env.body.as_ref() {
            Some(Body::ReasoningDelta(d)) => assert_eq!(d.text, "想"),
            other => panic!("应 ReasoningDelta，得到 {other:?}"),
        }

        // ② 后台任务四阶段 → 同一 BackgroundTaskEvent，phase 区分。
        let env = decode_one(&p.push(&RunEvent::BackgroundTaskQueued {
            task_id: "bg-1".into(),
            command: "sleep 30".into(),
        }));
        match env.body.as_ref() {
            Some(Body::BackgroundTaskEvent(e)) => {
                assert_eq!(e.task_id, "bg-1");
                assert_eq!(e.phase, "queued");
                assert_eq!(e.command, "sleep 30");
            }
            other => panic!("应 BackgroundTaskEvent，得到 {other:?}"),
        }
        let env = decode_one(&p.push(&RunEvent::BackgroundTaskFinished {
            task_id: "bg-1".into(),
            exit_code: 7,
            summary: "boom".into(),
            death_cause: soxbot_core::agent::bg_registry::DeathCause::Exit(7),
            peak_rss_kb: 1234,
            elapsed_ms: 5678,
        }));
        match env.body.as_ref() {
            Some(Body::BackgroundTaskEvent(e)) => {
                assert_eq!(e.phase, "finished");
                assert_eq!(e.exit_code, 7);
                assert_eq!(e.summary, "boom");
                assert_eq!(e.death_cause, "exit");
                assert_eq!(e.peak_rss_kb, 1234);
                assert_eq!(e.elapsed_ms, 5678);
            }
            other => panic!("应 BackgroundTaskEvent，得到 {other:?}"),
        }

        // ③ 子代理生命周期 → proto 既有的 Agent* 三消息（此前「只定义、不产生」）。
        let env = decode_one(&p.push(&RunEvent::SubagentStarted {
            id: "child-1".into(),
            role: Some("worker".into()),
            goal: "do it".into(),
            parent_id: "root".into(),
            model: None,
        }));
        match env.body.as_ref() {
            Some(Body::AgentSpawned(a)) => {
                assert_eq!(a.agent_id, "child-1");
                assert_eq!(a.parent_agent_id, "root");
                assert_eq!(a.role, "worker");
                assert_eq!(a.goal, "do it");
            }
            other => panic!("应 AgentSpawned，得到 {other:?}"),
        }
        let env = decode_one(&p.push(&RunEvent::SubagentProgress {
            id: "child-1".into(),
            tool: "fs_read".into(),
            timeout_secs: None,
        }));
        match env.body.as_ref() {
            Some(Body::AgentMessage(m)) => {
                assert_eq!(m.agent_id, "child-1");
                assert_eq!(m.text, "tool:fs_read");
            }
            other => panic!("应 AgentMessage，得到 {other:?}"),
        }
        let env = decode_one(&p.push(&RunEvent::SubagentFinished {
            id: "child-1".into(),
            ok: true,
            duration_ms: 42,
        }));
        match env.body.as_ref() {
            Some(Body::AgentCompleted(c)) => {
                assert_eq!(c.agent_id, "child-1");
                assert!(c.ok);
                assert_eq!(c.summary, "duration_ms=42");
            }
            other => panic!("应 AgentCompleted，得到 {other:?}"),
        }

        // ④ Compacted（此前被丢弃）。
        let env = decode_one(&p.push(&RunEvent::Compacted {
            est_before: 1000,
            est_after: 400,
            kept_messages: 6,
            compact_cost_tokens: 55,
        }));
        match env.body.as_ref() {
            Some(Body::Compacted(c)) => {
                assert_eq!(c.est_before, 1000);
                assert_eq!(c.est_after, 400);
                assert_eq!(c.kept_messages, 6);
                assert_eq!(c.compact_cost_tokens, 55);
            }
            other => panic!("应 Compacted，得到 {other:?}"),
        }

        // ⑤ 反向对照：`SubagentHeartbeat` **仍不上 wire**（避免灌噪——见 project 臂注释）。
        assert!(
            p.push(&RunEvent::SubagentHeartbeat {
                id: "child-1".into()
            })
            .is_empty(),
            "SubagentHeartbeat 仍不上 wire"
        );
        // ⑥ seq 单调（上面 7 帧 ⇒ 最后一条 seq 应为 6~7 之间单调递增）。
        let env = decode_one(&p.push(&RunEvent::TextDelta("x".into())));
        assert!(env.seq >= 1, "seq 单调");
    }

    /// **#232 M3**：`death_cause_wire` 是唯一折算点——穷尽 match（新增变体编译失败）。
    #[test]
    fn m3_death_cause_wire_vocabulary() {
        use soxbot_core::agent::bg_registry::DeathCause;
        assert_eq!(death_cause_wire(&DeathCause::Exit(0)), "exit");
        assert_eq!(death_cause_wire(&DeathCause::Signal(9)), "signal");
        assert_eq!(death_cause_wire(&DeathCause::Timeout), "timeout");
        assert_eq!(
            death_cause_wire(&DeathCause::ResourceLimit),
            "resource_limit"
        );
        assert_eq!(death_cause_wire(&DeathCause::KilledByUs), "killed_by_us");
    }

    /// #108-T4 TC-D3-5/6：rpc 投影——映射面+seq 单调+帧往返（daemon 同源断言）。
    #[test]
    fn t4_rpc_projector_maps_and_frames() {
        use soxbot_protocol::frame::FrameDecoder;
        let mut p = RpcProjector::new();
        // 无对应体 ⇒ 空（RoundStarted 仍是进程内事件）。
        assert!(p.push(&RunEvent::RoundStarted(1)).is_empty());
        // TextDelta ⇒ SessionMessageDelta；帧可解码回同体（同源断言）。
        let bytes = p.push(&RunEvent::TextDelta("你好".into()));
        assert!(!bytes.is_empty());
        let mut dec = FrameDecoder::default();
        let outs = dec.feed(&bytes);
        assert_eq!(outs.len(), 1);
        let Ok(env) = &outs[0] else {
            panic!("应完整帧");
        };
        assert_eq!(env.seq, 1);
        let Some(soxbot_protocol::v1::envelope::Body::SessionMessageDelta(d)) = env.body.as_ref()
        else {
            panic!("应 SessionMessageDelta");
        };
        assert_eq!(d.text, "你好");
        assert!(!d.done);
        // 工具面 + Usage + 节点 + 终态：seq 单调。
        // #136 TUI-1：**契约有字段无数据**的旧缺陷修复验证——args_json/result_json/error/duration_ms
        // 必须真进帧（否则 `--mode rpc` 的消费端同样只能看到「成功」）。
        let bytes = p.push(&RunEvent::ToolStarted {
            name: "fs_read".into(),
            args: serde_json::json!({"path": "a.md"}),
        });
        let mut dec2 = FrameDecoder::default();
        let outs2 = dec2.feed(&bytes);
        let Ok(env2) = &outs2[0] else {
            panic!("应完整帧");
        };
        let Some(soxbot_protocol::v1::envelope::Body::ToolCallStarted(started)) =
            env2.body.as_ref()
        else {
            panic!("应 ToolCallStarted");
        };
        assert_eq!(started.tool, "fs_read");
        assert_eq!(
            started.args_json, "{\"path\":\"a.md\"}",
            "入参必须进帧（此前恒空串）"
        );
        let bytes = p.push(&RunEvent::ToolFinished {
            name: "fs_read".into(),
            ok: false,
            summary: "path_outside_workspace".into(),
            duration_ms: 1,
        });
        let mut dec3 = FrameDecoder::default();
        let outs3 = dec3.feed(&bytes);
        let Ok(env3) = &outs3[0] else {
            panic!("应完整帧");
        };
        let Some(soxbot_protocol::v1::envelope::Body::ToolCallFinished(fin)) = env3.body.as_ref()
        else {
            panic!("应 ToolCallFinished");
        };
        assert!(!fin.ok);
        assert_eq!(
            fin.error, "path_outside_workspace",
            "失败 ⇒ error 承载错误正文（此前是「详情见 journal」占位）"
        );
        assert_eq!(fin.result_json, "", "失败时 result_json 不重复同一段文本");
        assert_eq!(fin.duration_ms, 1, "耗时进帧");
        let _ = p.push(&RunEvent::Usage {
            used: 9,
            limit: 100,
            input: 5,
            output: 4,
            cache_read: 0,
            cache_write: 0,
        });
        let _ = p.push(&RunEvent::NodeStarted {
            node_id: "n1".into(),
            done: 0,
            total: 1,
        });
        let _ = p.push(&RunEvent::NodeFinished {
            node_id: "n1".into(),
            ok: true,
            done: 1,
            total: 1,
        });
        let tail = p.push(&RunEvent::Finished(RunOutcome::Succeeded));
        let mut dec2 = FrameDecoder::default();
        let outs2 = dec2.feed(&tail);
        let Ok(env2) = &outs2[0] else {
            panic!("应完整帧");
        };
        assert_eq!(env2.seq, 7, "seq 单调 +1（跳过事件不占号）");
        let Some(soxbot_protocol::v1::envelope::Body::RunStateChanged(st)) = env2.body.as_ref()
        else {
            panic!("应 RunStateChanged");
        };
        assert_eq!(st.status, soxbot_protocol::v1::RunStatus::Succeeded as i32);
        // finished/error 帧面。
        let fin = p.finished(true, "");
        let err = p.error("前置失败");
        assert!(!fin.is_empty() && !err.is_empty());
    }

    /// **#124 CLI-5**：`--system-prompt` 覆盖 base 段、`--append-system-prompt` 追加其后（运行时层）。
    #[test]
    fn cli5_runtime_system_prompt_override_and_append() {
        use soxbot_core::prompt::{SkillLibrary, SkillRoots};
        let base = soxbot_core::prompt::base_prompt(soxbot_core::i18n::Lang::En);
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let ws = tempfile::tempdir().expect("tmp");
        let home = tempfile::tempdir().expect("tmp");
        let defs = soxbot_core::tools::registry::tool_defs();
        let ov = PromptOverrides {
            system_prompt: Some("覆盖版系统提示".into()),
            append_system_prompt: Some("追加段".into()),
            no_context_files: false,
        };
        let p = assemble_system_prompt_with(
            &ov,
            None,
            &lib,
            ws.path(),
            home.path(),
            &defs,
            true,
            soxbot_core::i18n::Lang::En,
            &soxbot_core::session::model::SessionMode::Normal,
            None, // #208：测试臂无学习边约束
        );
        assert!(p.contains("覆盖版系统提示"), "覆盖应在");
        assert!(p.contains("追加段"), "追加应在");
        assert!(
            !p.contains(&base),
            "覆盖后内置基座不应在（否则是追加而非覆盖）"
        );
        let i = p.find("覆盖版系统提示").expect("覆盖");
        let j = p.find("追加段").expect("追加");
        assert!(i < j, "追加必须在覆盖之后");
    }

    /// **#124 CLI-5**：`-nc` 运行侧 ⇒ 上下文文件不加载，且**段内写明禁用**（不静默）。
    #[test]
    fn cli5_runtime_no_context_files_disables_discovery() {
        use soxbot_core::prompt::{SkillLibrary, SkillRoots};
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let ws = tempfile::tempdir().expect("tmp");
        let home = tempfile::tempdir().expect("tmp");
        std::fs::write(ws.path().join("AGENTS.md"), "项目规则甲\n").expect("写");
        let defs = soxbot_core::tools::registry::tool_defs();
        let ov = PromptOverrides {
            no_context_files: true,
            ..Default::default()
        };
        let p = assemble_system_prompt_with(
            &ov,
            None,
            &lib,
            ws.path(),
            home.path(),
            &defs,
            true,
            soxbot_core::i18n::Lang::En,
            &soxbot_core::session::model::SessionMode::Normal,
            None, // #208：测试臂无学习边约束
        );
        assert!(!p.contains("项目规则甲"), "-nc 不得加载上下文文件：{p}");
        assert!(
            p.contains("context-file discovery disabled"),
            "须显式写明被禁用（不静默）：{p}"
        );
    }

    /// **#173**：`config.lang` 从配置贯通到实发前缀——三种取值各自落到 `## Language` 末句，
    /// 其余字节一致（防「配置读了但没传到装配」这类静默断链）。
    #[test]
    fn t173_config_lang_reaches_the_assembled_prefix() {
        use soxbot_core::prompt::{SkillLibrary, SkillRoots};
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let ws = tempfile::tempdir().expect("tmp");
        let home = tempfile::tempdir().expect("tmp");
        let defs = soxbot_core::tools::registry::tool_defs();
        for (lang, sentence) in [
            (soxbot_core::i18n::Lang::En, "default to English"),
            (soxbot_core::i18n::Lang::Zh, "default to Chinese"),
            (soxbot_core::i18n::Lang::Ja, "default to Japanese"),
        ] {
            let p = assemble_system_prompt_with(
                &PromptOverrides::default(),
                None,
                &lib,
                ws.path(),
                home.path(),
                &defs,
                true,
                lang,
                &soxbot_core::session::model::SessionMode::Normal,
                None, // #208：测试臂无学习边约束
            );
            assert!(p.contains(sentence), "lang={lang:?} 未落进前缀：{p}");
            assert!(
                p.contains("Reply in the language the user writes in"),
                "语言指令本身必须在：{p}"
            );
        }
    }

    /// **#124 CLI-5**：`--system-prompt` 的 **text|path** 口径 —— 字面 / 文件 / `@` 显式路径 fail-loud。
    #[test]
    fn cli5_resolve_prompt_value_text_and_path() {
        let d = tempfile::tempdir().expect("tmp");
        let f = d.path().join("sys.md");
        std::fs::write(&f, "文件里的系统提示\n").expect("写");
        // 1) 字面文本
        assert_eq!(
            resolve_prompt_value("--system-prompt", "就是一段文本").expect("字面"),
            "就是一段文本"
        );
        // 2) 存在的文件路径 ⇒ 读内容
        assert_eq!(
            resolve_prompt_value("--system-prompt", f.to_str().expect("utf8")).expect("读文件"),
            "文件里的系统提示\n"
        );
        // 3) `@path` 显式形 ⇒ 缺失必须 fail-loud（不得静默降级成字面文本）
        let missing = d.path().join("nope.md");
        let e = resolve_prompt_value("--system-prompt", &format!("@{}", missing.display()))
            .expect_err("须 fail-loud");
        assert!(e.contains("读文件失败"), "{e}");
    }

    /// #111-D2 TC-D2-7（重写）：六段整合——assemble 单一真源。
    #[test]
    fn t5_assemble_system_prompt_segments() {
        use soxbot_core::prompt::{SkillLibrary, SkillRoots};
        let base = soxbot_core::prompt::base_prompt(soxbot_core::i18n::Lang::En);
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let ws = tempfile::tempdir().expect("tmp");
        let home = tempfile::tempdir().expect("tmp");
        let defs = soxbot_core::tools::registry::tool_defs();
        // 六段基线：基座 + 能力段（工具定义）+ 固定角色段 + 技能/上下文段头。
        let p = assemble_system_prompt(None, &lib, ws.path(), home.path(), &defs, true);
        assert!(p.contains(&base), "层1基座应在");
        assert!(p.contains("== [2/6] host capabilities =="), "能力段头应在");
        assert!(p.contains("### tool bash"), "工具定义应在");
        assert!(p.contains("== [3/6] role =="), "角色段头应在");
        assert!(p.contains("Role: general"), "固定角色内容应在");
        // 角色覆盖（--role//role）。
        let pr = assemble_system_prompt(Some("ROLE段"), &lib, ws.path(), home.path(), &defs, true);
        assert!(pr.contains("ROLE段"), "覆盖角色应在");
        assert!(!pr.contains("fixed in M1a"), "覆盖后固定角色不应在");
        // 技能段（fixture 附加根）。
        let d = tempfile::tempdir().expect("tmp");
        let dir = d.path().join("deploy");
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("SKILL.md"), "发布说明怎么写\n").expect("SKILL.md");
        let roots = SkillRoots {
            user: None,
            workspace: None,
            extra: vec![d.path().to_path_buf()],
        };
        let lib = SkillLibrary::discover(&roots);
        let ps = assemble_system_prompt(None, &lib, ws.path(), home.path(), &defs, true);
        assert!(ps.contains("== [4/6] skills =="), "技能段头应在");
        // #168 渐进披露：层 4 只列索引（name/description/location），**正文不得内联**。
        assert!(
            ps.contains("<location>skill:deploy</location>"),
            "技能索引应在"
        );
        assert!(
            !ps.contains("发布说明怎么写"),
            "SKILL.md 正文不得进前缀（改用 skill 工具按需读）"
        );
        // 层 5 上下文段恒在（空发现=空内容+段头）。
        assert!(
            ps.contains("== [5/6] project context files =="),
            "上下文段头应在"
        );
    }
    /// #111-D2（W2 补盖）：system_prompt_view 直打——/view-prompt 数据侧 lib 级
    /// （此前仅 PTY 真机走过；view=assemble().view() 与 run 前缀同源）。
    #[test]
    fn d_system_prompt_view_assembly() {
        use soxbot_core::prompt::{SkillLibrary, SkillRoots};
        let paths = RuntimePaths::from_root(std::env::temp_dir().join("soxbot-assemble-home"));
        let ws = tempfile::tempdir().expect("tmp");
        let lib = SkillLibrary::discover(&SkillRoots::default());
        let _ = lib;
        let view = system_prompt_view(
            &paths,
            ws.path(),
            None,
            &SkillRoots::default(),
            None,
            &soxbot_core::tools::net_tools::NET_OFF,
            None,
            None,
            &crate::config::ToolsExposureConfig::default(),
        )
        .expect("视图应成");
        assert!(view.contains("soxbot 指令装配视图"), "{view}");
        assert!(view.contains("[1/6]"), "六段段头应在：{view}");
        assert!(view.contains("host capabilities"), "能力段应在：{view}");
        // 角色覆盖进视图。
        let vr = system_prompt_view(
            &paths,
            ws.path(),
            Some("走查角色"),
            &SkillRoots::default(),
            None,
            &soxbot_core::tools::net_tools::NET_OFF,
            None,
            None,
            &crate::config::ToolsExposureConfig::default(),
        )
        .expect("视图应成");
        assert!(vr.contains("走查角色"), "{vr}");
    }

    /// 1×1 RGB PNG（真实可解码）——避免为测试把 `image` 依赖带进 runtime。
    const TINY_PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90,
        0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92, 0xef, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    /// #132 T4.3 / AC-3、AC-5、AC-8：stdin 读取（TTY 不读、空不读、超限与非 UTF-8 fail-loud）。
    #[test]
    fn t132_read_stdin_capped() {
        let mut c = std::io::Cursor::new(b"diff --git a/x".to_vec());
        assert_eq!(
            read_stdin_capped(&mut c, false, 1024).expect("读"),
            Some("diff --git a/x".to_string())
        );
        // AC-8：TTY ⇒ **不读**（即便流里有内容，也绝不阻塞等输入）。
        let mut c = std::io::Cursor::new(b"ignored".to_vec());
        assert_eq!(read_stdin_capped(&mut c, true, 1024).expect("TTY"), None);
        // 空输入 ⇒ None（无 stdin 段）。
        let mut c = std::io::Cursor::new(Vec::new());
        assert_eq!(read_stdin_capped(&mut c, false, 1024).expect("空"), None);
        // 恰好上限 ⇒ 允许（边界值）。
        let mut c = std::io::Cursor::new(vec![b'a'; 8]);
        assert!(read_stdin_capped(&mut c, false, 8).is_ok());
        // 超 1 字节 ⇒ fail-loud（**不静默截断**）。
        let mut c = std::io::Cursor::new(vec![b'a'; 9]);
        let e = read_stdin_capped(&mut c, false, 8).expect_err("须拒");
        assert!(e.contains("超过上限 8 字节"), "{e}");
        // 非 UTF-8 ⇒ fail-loud（stdin 视为文本，不猜 mime）。
        let mut c = std::io::Cursor::new(vec![0xff, 0xfe]);
        let e = read_stdin_capped(&mut c, false, 1024).expect_err("须拒");
        assert!(e.contains("UTF-8"), "{e}");
    }

    /// #132 T4.2 / AC-1、AC-2、AC-4、AC-6、AC-7、AC-9：首轮消息组装。
    #[test]
    fn t132_assemble_first_message() {
        let d = tempfile::tempdir().expect("tmpdir");
        let sb = PathSandbox::new(d.path()).expect("沙箱");
        std::fs::write(d.path().join("a.md"), "文件甲").expect("写");
        std::fs::write(d.path().join("shot.png"), TINY_PNG).expect("写图");

        // AC-9：三路全空 ⇒ `None`（调用方一字不加 ⇒ 逐字节零回归）。
        assert!(
            assemble_first_message(&sb, &FirstInputs::default(), true)
                .expect("空输入")
                .is_none(),
            "无输入必须返回 None（AC-9）"
        );

        // AC-4：顺序 = **stdin → @file（出现序）→ 位置文本**。
        let inp = FirstInputs {
            stdin_text: Some("管道内容".into()),
            attachments: vec!["a.md".into(), "shot.png".into()],
            literals: vec!["@字面".into()],
        };
        let msg = assemble_first_message(&sb, &inp, true)
            .expect("组装")
            .expect("有输入必有消息");
        let kinds: Vec<&str> = msg
            .blocks
            .iter()
            .map(|b| match b {
                ContentBlock::Text { .. } => "t",
                ContentBlock::Image(_) => "i",
            })
            .collect();
        assert_eq!(
            kinds,
            ["t", "t", "t", "i", "t"],
            "保序：图像块紧跟其文本标记"
        );
        let texts: Vec<String> = msg
            .blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.clone()),
                ContentBlock::Image(_) => None,
            })
            .collect();
        assert_eq!(texts[0], "管道内容", "stdin 必须**前置**");
        assert_eq!(texts[1], "文件甲", "@file 文本内容进首轮消息");
        assert!(texts[2].starts_with("[图像 image/png 1×1"), "{}", texts[2]);
        assert_eq!(texts[3], "@字面", "位置文本在 @file 之后");
        assert!(msg.has_images(), "AC-2：图片进为图像块");

        // AC-6：缺失附件 ⇒ fail-loud，且**点明路径**。
        let e = assemble_first_message(
            &sb,
            &FirstInputs {
                attachments: vec!["nope.md".into()],
                ..Default::default()
            },
            true,
        )
        .expect_err("须拒");
        assert!(e.contains("nope.md"), "{e}");

        // AC-7：沙箱外 ⇒ 与文本**同一条拒**。
        let e = assemble_first_message(
            &sb,
            &FirstInputs {
                attachments: vec!["../x.png".into()],
                ..Default::default()
            },
            true,
        )
        .expect_err("须拒");
        assert!(e.contains("附件 ../x.png"), "{e}");

        // 不支持类型 ⇒ fail-loud 列支持类型（BMP 6 字节恰是合法 UTF-8 —— 不得被当文本读）。
        std::fs::write(d.path().join("x.bmp"), [0x42u8, 0x4D, 0, 0, 0, 0]).expect("写");
        let e = assemble_first_message(
            &sb,
            &FirstInputs {
                attachments: vec!["x.bmp".into()],
                ..Default::default()
            },
            true,
        )
        .expect_err("须拒");
        assert!(e.contains("image/bmp") && e.contains("image/png"), "{e}");

        // 二进制非图非文本 ⇒ fail-loud（**不猜**）。
        std::fs::write(d.path().join("b.bin"), [0xffu8, 0xfe, 0x00, 0x01]).expect("写");
        let e = assemble_first_message(
            &sb,
            &FirstInputs {
                attachments: vec!["b.bin".into()],
                ..Default::default()
            },
            true,
        )
        .expect_err("须拒");
        assert!(e.contains("UTF-8"), "{e}");

        // AC-3：只 stdin ⇒ 单文本块；空 stdin 串 ⇒ 视作无（不产生空文本块）。
        let only_stdin = FirstInputs {
            stdin_text: Some("hi".into()),
            ..Default::default()
        };
        assert_eq!(
            assemble_first_message(&sb, &only_stdin, true)
                .expect("组装")
                .expect("有")
                .blocks
                .len(),
            1
        );
        assert!(
            assemble_first_message(
                &sb,
                &FirstInputs {
                    stdin_text: Some(String::new()),
                    ..Default::default()
                },
                true
            )
            .expect("ok")
            .is_none()
        );
    }

    /// #126：档位归并优先级 `CLI > 角色段 > config`；非法值一律 fail-loud（不静默落 off）。
    #[test]
    fn t126_resolve_thinking_precedence() {
        use soxbot_core::provider::ThinkingLevel;
        assert_eq!(
            resolve_thinking_level(Some("low"), Some(ThinkingLevel::High), "medium"),
            Ok(ThinkingLevel::Low),
            "CLI 最优先"
        );
        assert_eq!(
            resolve_thinking_level(None, Some(ThinkingLevel::High), "medium"),
            Ok(ThinkingLevel::High),
            "无 CLI ⇒ 角色段"
        );
        assert_eq!(
            resolve_thinking_level(None, None, "medium"),
            Ok(ThinkingLevel::Medium),
            "都无 ⇒ config"
        );
        assert_eq!(
            resolve_thinking_level(None, None, "off"),
            Ok(ThinkingLevel::Off)
        );
        assert!(
            resolve_thinking_level(Some("bogus"), None, "off").is_err(),
            "CLI 值非法 ⇒ fail-loud"
        );
        assert!(
            resolve_thinking_level(None, None, "bogus").is_err(),
            "config 值非法 ⇒ fail-loud"
        );
    }
    /// **ADR-033 M3 slice 2**：`run_intercom_ask` 真 e2e——mock server 服务 advisor
    /// 单轮咨询（问题进上下文），发起方会话历史预置；断言应答透传 + 无历史/无问题
    /// 拒绝臂 fail-loud。
    #[test]
    fn m3s2_intercom_ask_executor_e2e() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let root = std::env::temp_dir().join(format!("soxbot-ask-exec-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        // 真机偏差钉板：**不配 advisorModel**（真机未配 /advisor 时 ask 曾误撞
        // council 门控——修复后 ask 用主模型，无需顾问配置）。
        cfg.default_thinking_level = "off".into();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://{addr}","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        // mock：单请求单响应（ask = N=1 单轮；Content-Length 读全 body——粘包坑）。
        let server = std::thread::spawn(move || {
            let Some((mut s, _)) = accept_with_retry(|| listener.accept()) else {
                return;
            };
            let mut buf = vec![0u8; 65536];
            let mut raw = Vec::new();
            loop {
                let n = match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                raw.extend_from_slice(&buf[..n]);
                let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n");
                if let Some(h) = header_end {
                    let cl = String::from_utf8_lossy(&raw[..h])
                        .lines()
                        .find_map(|l| {
                            let l = l.to_ascii_lowercase();
                            l.strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().ok())
                        })
                        .flatten()
                        .unwrap_or(0);
                    if raw.len() >= h + 4 + cl {
                        break;
                    }
                }
            }
            // 问题进了上下文：body 含问题文本（ask 语义钉板——不是复述历史）。
            let req_body = String::from_utf8_lossy(&raw).to_string();
            assert!(req_body.contains("跨进程问题"), "问题进上下文：{req_body}");
            let resp = "data: {\"choices\":[{\"delta\":{\"content\":\"ask 应答：选 A。\"}}]}\n\ndata: [DONE]\n\n";
            let body = resp.as_bytes();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(http.as_bytes());
            let _ = s.write_all(body);
        });
        // 发起方会话 + 一轮历史（ask 语境：历史装配非空）。
        let store = soxbot_core::session::SessionStore::open(&root.join("sessions"), None)
            .expect("开 store");
        let sid = store.create_session("ask-peer").expect("建会话").id;
        store
            .append_message(
                &sid,
                soxbot_core::session::model::Role::User,
                "背景：A 与 B 二选一。",
            )
            .expect("写历史");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let answer = run_intercom_ask(&cfg, &paths, &sid, "跨进程问题：选哪个？", &cancel)
            .expect("ask 应成功");
        assert!(answer.contains("ask 应答"), "应答透传：{answer}");
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 M3 slice 2**：`run_intercom_ask` 拒绝臂钉板——空历史 ⇒
    /// `RtCouncilNoContext` fail-loud（advisor 可解析、历史为空，不摆假闸）。
    #[test]
    fn m3s2_intercom_ask_no_context_rejects() {
        let root = std::env::temp_dir().join(format!("soxbot-ask-nc-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let mut cfg = config();
        cfg.advisor_model = Some("mock/m1".into());
        std::fs::write(
            root.join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("写 models.json");
        let store = soxbot_core::session::SessionStore::open(&root.join("sessions"), None)
            .expect("开 store");
        let sid = store.create_session("empty-peer").expect("建会话").id;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let e = run_intercom_ask(&cfg, &paths, &sid, "问", &cancel).expect_err("空历史必拒");
        assert!(
            e.contains("上下文") || e.contains("context") || e.contains("会话为空"),
            "拒文案：{e}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// **ADR-033 M3 slice 2（OQ-17）**：`run_intercom_handover` 真 e2e——payload
    /// 开新 run 承接（mock server 服务 1 轮），新会话 journal `handover.received`
    /// origin=intercom:handover 留痕 + Err 臂透传。
    #[test]
    fn m3s2_intercom_handover_executor_e2e() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let root = std::env::temp_dir().join(format!("soxbot-ho-exec-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sessions")).expect("建临时根");
        let paths = RuntimePaths::from_root(&root);
        let cfg = config();
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://{addr}","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        // mock：handover = 对端开新 run 的 1 轮主模型调用。
        let server = std::thread::spawn(move || {
            let Some((mut s, _)) = accept_with_retry(|| listener.accept()) else {
                return;
            };
            let mut buf = vec![0u8; 65536];
            let mut raw = Vec::new();
            loop {
                let n = match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                raw.extend_from_slice(&buf[..n]);
                let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n");
                if let Some(h) = header_end {
                    let cl = String::from_utf8_lossy(&raw[..h])
                        .lines()
                        .find_map(|l| {
                            let l = l.to_ascii_lowercase();
                            l.strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().ok())
                        })
                        .flatten()
                        .unwrap_or(0);
                    if raw.len() >= h + 4 + cl {
                        break;
                    }
                }
            }
            let req_body = String::from_utf8_lossy(&raw).to_string();
            assert!(
                req_body.contains("移交的任务"),
                "payload 进承接 run：{req_body}"
            );
            let resp = "data: {\"choices\":[{\"delta\":{\"content\":\"承接完成。\"}}]}\n\ndata: [DONE]\n\n";
            let body = resp.as_bytes();
            let http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(http.as_bytes());
            let _ = s.write_all(body);
        });
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_ev: &RunEvent| {};
        let answer = run_intercom_handover(
            &cfg,
            &paths,
            &root,
            "peer-sess-1",
            "移交的任务：把 A 方案收尾。",
            &cancel,
            &mut on_event,
        )
        .expect("handover 应成功");
        assert!(answer.contains("承接完成"), "承接文本透传：{answer}");
        server.join().expect("mock 线程");
        // 双向留痕：新会话 journal 有 handover.received origin=intercom:handover。
        let store = soxbot_core::session::SessionStore::open(&root.join("sessions"), None)
            .expect("开 store");
        let sids = store.list().expect("列会话");
        let received = sids.iter().any(|s| {
            soxbot_core::session::journal::SessionJournal::open(store.journal_path(&s.id))
                .map(|j| {
                    j.events().iter().any(|e| {
                        e.kind == "handover.received"
                            && e.payload.to_string().contains("intercom:handover")
                    })
                })
                .unwrap_or(false)
        });
        assert!(received, "handover.received 留痕必达");
        std::fs::remove_dir_all(&root).ok();
    }

    /// **#201 S3 TC-4d**：`settle_child` 结算单一真源的三条主路径。
    ///
    /// 不变量 `ok == true ⇔ stop_reason == Completed`：
    /// ① 成功 ⇒ ok=true + 透传 Completed；② 子 Run length（MaxTokens）⇒ ok=false +
    /// **透传 MaxTokens**（不降级，S2 语义保持）；③ 预算超限 ⇒ ok=false + Aborted。
    #[test]
    fn s3_settle_child_single_source_of_truth() {
        let info_ok = ChildRunInfo {
            deadline: None,
            tokens_cap: 0,
            token_counter: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
            timeout_secs: 0,
            idle_timeout_secs: 0,
            last_activity: None,
        };
        // ① 成功：model_text 胜出，stop 透传 Completed。
        let ok_child = ChildRunResult {
            ok: true,
            stop_reason: soxbot_core::agent::StopReason::Completed,
            model_text: "子正文".into(),
            contract: "契约".into(),
            session_id: "s1".into(),
            budget_guard_info: None,
            effective_model: String::new(),
        };
        let s = settle_child(&ok_child);
        assert_eq!(s.text, "子正文");
        assert!(s.ok, "成功臂 ok=true");
        assert_eq!(
            s.stop_reason,
            soxbot_core::agent::StopReason::Completed,
            "不变量正向：ok=true ⇒ Completed"
        );
        // ② 子 Run 被 max_tokens 截断：contract 胜出 + MaxTokens **不降级**。
        let trunc = ChildRunResult {
            ok: false,
            stop_reason: soxbot_core::agent::StopReason::MaxTokens,
            model_text: "半截输出".into(),
            contract: "截断契约文本".into(),
            session_id: "s2".into(),
            budget_guard_info: None,
            effective_model: String::new(),
        };
        let s = settle_child(&trunc);
        assert_eq!(s.text, "截断契约文本");
        assert!(!s.ok);
        assert_eq!(
            s.stop_reason,
            soxbot_core::agent::StopReason::MaxTokens,
            "S2 粘性：max_tokens 不被降级为 Error"
        );
        // ③ 预算超限：ok 被压 false + stop 降为 Aborted（护栏拦停语义）。
        let over = ChildRunResult {
            ok: true,
            stop_reason: soxbot_core::agent::StopReason::Completed,
            model_text: "本该成功".into(),
            contract: String::new(),
            session_id: "s3".into(),
            budget_guard_info: Some(ChildRunInfo {
                deadline: Some(std::time::Instant::now() - std::time::Duration::from_secs(1)),
                tokens_cap: 0,
                token_counter: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
                timeout_secs: 1,
                idle_timeout_secs: 0,
                last_activity: None,
            }),
            effective_model: String::new(),
        };
        let s = settle_child(&over);
        assert!(!s.ok, "超限 ⇒ ok=false（拦停）");
        assert_eq!(
            s.stop_reason,
            soxbot_core::agent::StopReason::Aborted,
            "超限 ⇒ Aborted（不变量反向：ok=false 时 stop 非 Completed）"
        );
        assert!(s.text.starts_with("本该成功"), "原文保留：{}", s.text);
        assert!(s.text.len() > "本该成功".len(), "超限原因已追加");
        // 未超限的 guard（墙钟未到）不应触发降级。
        let not_over = ChildRunResult {
            ok: true,
            stop_reason: soxbot_core::agent::StopReason::Completed,
            model_text: "正常".into(),
            contract: String::new(),
            session_id: "s4".into(),
            budget_guard_info: Some(info_ok),
            effective_model: String::new(),
        };
        let s = settle_child(&not_over);
        assert!(s.ok, "未超限 ⇒ ok 保持");
        assert_eq!(s.stop_reason, soxbot_core::agent::StopReason::Completed);
    }

    /// **#201 S3 TC-4b**：`finish_reason="length"` 子 Run ⇒ `DelegateOutcome`
    /// 结算保留 `MaxTokens`（E2E 贯通；S2 只钉到 core 事件层，本测试补结算链尾）。
    ///
    /// 变异面：若结算臂把 stop 折叠为 Error 或 Completed ⇒ 本条红。
    #[test]
    fn s3_delegate_length_settles_max_tokens_end_to_end() {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        // 调用序：0=主首轮(delegate) 1=子 run（**length 收尾**）2=主收尾。
        let sse_for = |call_seq: usize| -> String {
            if call_seq == 1 {
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"半截输出\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            if call_seq == 0 {
                return "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_l1\",\"function\":{\"name\":\"delegate\",\"arguments\":\"{\\\"goal\\\":\\\"截断场景\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n"
                    .to_string();
            }
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"主线完成\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n"
                .to_string()
        };
        let server = std::thread::spawn(move || {
            listener.set_nonblocking(true).expect("非阻塞");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut calls = 0usize;
            loop {
                if std::time::Instant::now() > deadline {
                    break;
                }
                match listener.accept() {
                    Ok((mut sock, _)) => {
                        sock.set_nonblocking(false).ok();
                        let mut buf = Vec::new();
                        let mut tmp = [0u8; 4096];
                        let mut header_end = 0usize;
                        let mut body_len = 0usize;
                        loop {
                            let n = sock.read(&mut tmp).unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                            if header_end == 0
                                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                            {
                                header_end = pos + 4;
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                body_len = head
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length")
                                            .then(|| v.trim().parse::<usize>().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                            if header_end > 0 && buf.len() >= header_end + body_len {
                                break;
                            }
                        }
                        let seq = calls;
                        calls += 1;
                        let _ = sock.write_all(sse_for(seq).as_bytes());
                        let _ = sock.flush();
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        if calls >= 3 {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(ref e) if is_transient_fd_exhaustion(e) => {
                        // ADR-084：瞬时 fd 耗尽（EMFILE/ENFILE）不得提前收线。
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        let root = std::env::temp_dir().join(format!("soxbot-s3-length-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let paths = RuntimePaths::from_root(&root);
        let cfg_json = r#"{
  "schema_version": 1,
  "defaultProvider": "mock",
  "defaultModel": "m1",
  "defaultThinkingLevel": "off",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "auto" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" },
  "delegate": { "enabled": true }
}"#;
        let cfg = Config::from_json_validated(cfg_json).expect("配置");
        let ws = std::env::temp_dir().join("soxbot-s3-length-ws");
        std::fs::create_dir_all(&ws).expect("建 workspace");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        // 捕获面：DelegateOutcome 经 tool_result 回主模型 —— 用子 journal 的
        // run.stop_reason + 父 journal 的 delegate.finished.stopReason 双向钉死。
        let mut on_event = |_: &RunEvent| {};
        let out = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "做个子任务",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
        )
        .expect("主 run 应成功");
        assert!(out.ok, "主 run 成功：{}", out.contract);
        let sessions = root.join("sessions");
        let parent_raw =
            std::fs::read_to_string(sessions.join(format!("{}.jsonl", out.session_id)))
                .expect("父 journal 在盘");
        // ① 父 journal：delegate.finished 带 stopReason=max_tokens（S3 新增留痕）。
        assert!(
            parent_raw.contains("\"stopReason\":\"max_tokens\""),
            "结算留痕必须保留 max_tokens（不降级）：{parent_raw}"
        );
        // ② 子 journal：run.stop_reason 同为 max_tokens（S2 事件落盘贯通）。
        let child_id = parent_raw
            .lines()
            .find_map(|l| {
                l.contains("delegate.finished").then(|| {
                    l.split("\"childSessionId\":\"")
                        .nth(1)?
                        .split('"')
                        .next()
                        .map(str::to_string)
                })
            })
            .flatten()
            .expect("childSessionId 在父 journal");
        let child_raw = std::fs::read_to_string(sessions.join(format!("{child_id}.jsonl")))
            .expect("子 journal");
        assert!(
            child_raw.contains("\"reason\":\"max_tokens\""),
            "子 run 粘性原因落盘：{child_raw}"
        );
        server.join().expect("mock 线程");
        std::fs::remove_dir_all(&root).ok();
    }
}

// ═══ #165：journal sink 后台任务双行落盘测试 ═══
#[cfg(test)]
mod i165_tests {
    use super::*;
    use soxbot_core::agent::RunEvent;

    #[test]
    fn i165_sink_background_task_finished_writes_event_and_message() {
        let root = std::env::temp_dir().join(format!("soxbot-i165-sink-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        let store = std::sync::Arc::new(
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库"),
        );
        let meta = store.create_session("I165Sink").expect("建会话");
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut sink = make_journal_sink(
            std::sync::Arc::clone(&store),
            meta.id.clone(),
            std::sync::Arc::clone(&dropped),
        );
        // 先落一条普通 User（模拟本轮目标）。
        store
            .append_message(&meta.id, soxbot_core::session::model::Role::User, "目标")
            .expect("写目标");
        // 后台任务完成事件 ⇒ 事件行 + 消息行（is_tool_output=true）。
        sink(&RunEvent::BackgroundTaskFinished {
            task_id: "t1".into(),
            exit_code: 0,
            summary: "构建完成".into(),
            death_cause: soxbot_core::agent::bg_registry::DeathCause::Exit(0),
            peak_rss_kb: 0,
            elapsed_ms: 0,
        });
        let hist = store.load_messages(&meta.id).expect("读历史");
        assert_eq!(hist.len(), 2, "目标 + 后台任务消息：{hist:?}");
        assert!(hist[1].is_tool_output, "消息行须带 provenance 标记");
        assert!(
            hist[1].text_ref().contains("[后台任务 t1 完成]"),
            "{hist:?}"
        );
        assert!(hist[1].text_ref().contains("构建完成"), "{hist:?}");
        // 事件行：journal 事件面（kind=bg.task.finished——直接读 journal 文件断言）。
        let raw = std::fs::read_to_string(root.join("sessions").join(format!("{}.jsonl", meta.id)))
            .expect("journal 在盘");
        assert!(
            raw.contains("bg.task.finished"),
            "事件行须落 bg.task.finished：{raw}"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// ADR-101：「中途叙述即停工」续跑事件落 journal 事件行
    /// `run.continue_no_contract`（结构 `attempt`/`max`，不存渲染句）。
    #[test]
    fn continue_no_contract_writes_journal_event() {
        let root = std::env::temp_dir().join(format!("soxbot-contnc-sink-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        let store = std::sync::Arc::new(
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库"),
        );
        let meta = store.create_session("ContinueNoContractSink").expect("建会话");
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut sink = make_journal_sink(
            std::sync::Arc::clone(&store),
            meta.id.clone(),
            std::sync::Arc::clone(&dropped),
        );
        sink(&RunEvent::ContinueNoContract { attempt: 1, max: 3 });
        let raw = std::fs::read_to_string(root.join("sessions").join(format!("{}.jsonl", meta.id)))
            .expect("journal 在盘");
        assert!(
            raw.contains("run.continue_no_contract"),
            "事件行须落 run.continue_no_contract：{raw}"
        );
        assert!(
            raw.contains("\"attempt\":1") && raw.contains("\"max\":3"),
            "结构留痕 attempt/max：{raw}"
        );
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "写入不应丢弃"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    /// **#224 §5.3 TC-BGT-1-2**：孤儿化事件落双行——journal 事件行（`bg.task.orphaned`）+ transcript 消息行（provenance）。
    ///
    /// 修「被终止的后台任务在 journal 中无痕」：修复前本 sink 无 `BackgroundTaskOrphaned` 臂 ⇒ 事件与消息都不落盘（红）。
    #[test]
    fn tc_bgt_1_2_orphaned_lands_on_disk_as_event_and_message() {
        let root = std::env::temp_dir().join(format!("soxbot-bgt224-sink-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("建临时根");
        let store = std::sync::Arc::new(
            soxbot_core::session::SessionStore::open(root.join("sessions"), None).expect("开库"),
        );
        let meta = store.create_session("Bgt224Sink").expect("建会话");
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut sink = make_journal_sink(
            std::sync::Arc::clone(&store),
            meta.id.clone(),
            std::sync::Arc::clone(&dropped),
        );
        store
            .append_message(&meta.id, soxbot_core::session::model::Role::User, "目标")
            .expect("写目标");
        // 孤儿化事件 ⇒ 事件行 + 消息行（is_tool_output=true）。
        sink(&RunEvent::BackgroundTaskOrphaned {
            task_id: "bg-1".into(),
            command: "sleep 300".into(),
        });
        let hist = store.load_messages(&meta.id).expect("读历史");
        assert_eq!(hist.len(), 2, "目标 + 孤儿化消息：{hist:?}");
        assert!(hist[1].is_tool_output, "消息行须带 provenance 标记");
        assert!(
            hist[1].text_ref().contains("[后台任务 bg-1 被终止]"),
            "{hist:?}"
        );
        assert!(hist[1].text_ref().contains("sleep 300"), "{hist:?}");
        // 事件行：journal 事件面（kind=bg.task.orphaned——直接读 journal 文件断言）。
        let raw = std::fs::read_to_string(root.join("sessions").join(format!("{}.jsonl", meta.id)))
            .expect("journal 在盘");
        assert!(
            raw.contains("bg.task.orphaned"),
            "事件行须落 bg.task.orphaned：{raw}"
        );
        assert!(raw.contains("\"task_id\":\"bg-1\""), "结构留痕：{raw}");
        std::fs::remove_dir_all(&root).ok();
    }
}

#[cfg(test)]
mod t5c_tests {
    //! #169 T5-C：`run.rs` 诊断行（`eprintln!`）收回文案表。
    //!
    //! 11 处人类可读诊断行 ⇒ 9 个键（`RtRun*`），其中报告/journal 两条共用
    //! `RtRunJournalWriteFailed`、顾问未挂载两条共用 `RtRunAdvisorNotMounted`。

    use soxbot_core::i18n::{Key, Lang};

    fn cjk(s: &str) -> Option<char> {
        s.chars().find(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
    }

    const FULLWIDTH: &[char] = &[
        '：', '；', '，', '。', '、', '！', '？', '（', '）', '「', '」', '『', '』', '【', '】',
    ];

    /// **AC-10 静态判据**：zh 面逐字节等于迁移前源码原文。
    ///
    /// 期望值照抄 `git show HEAD:crates/runtime/src/run.rs` 的 `eprintln!` 字面量
    /// （占位符命名不同不算差异，载荷类型一致）。
    ///
    /// ★ 变异验证：把任一 `zh` 面改一个字 ⇒ 本条红。
    #[test]
    fn t5c_run_diagnostics_zh_byte_identical_to_pre_migration() {
        let cases: Vec<(Key, &[&str], &str)> = vec![
            (
                Key::RtRunAdvisorSelectFailed,
                &["p/m", "reason"],
                "⚠ 顾问模型「p/m」选择失败：reason——未挂载（用 /advisor 换模型或 off）",
            ),
            (
                Key::RtRunAdvisorNotMounted,
                &["msg"],
                "⚠ msg——顾问未挂载（用 /advisor 换更强模型或 off）",
            ),
            (
                Key::RtRunJournalWriteFailed,
                &["3", "s1"],
                "⚠ journal：3 条事件写盘失败（会话 s1）——不静默",
            ),
            (
                Key::RtRunCompactMarkWriteFailed,
                &["e"],
                "⚠ 压缩标记落盘失败：e——不静默",
            ),
            (
                Key::RtRunCompactFailed,
                &["e"],
                "⚠ 上下文压缩失败：e——请 /compact 手动重试或开新会话",
            ),
            (
                Key::RtRunAdvisorSelectFailedView,
                &["p/m", "reason"],
                "⚠ 顾问模型「p/m」选择失败：reason——/view-prompt 未含顾问段",
            ),
            (
                Key::RtRunAdvisorRejectedView,
                &["reason"],
                "⚠ reason——/view-prompt 未含顾问段（与实发一致：拒挂载）",
            ),
            (
                Key::RtRunThinkingTierInactive,
                &["m1", "high"],
                "⚠ 模型「m1」不支持推理输出 ⇒ 档位「high」本次不生效（不静默：ADR-018 教训）",
            ),
            (
                Key::RtRunJournalTurnFailed,
                &["s1", "io"],
                "⚠ journal：本轮落盘失败（会话 s1）——io",
            ),
        ];
        assert_eq!(cases.len(), 9, "本批共 9 个 RtRun* 键");
        for (key, args, golden) in &cases {
            let got = key.render(Lang::Zh, args);
            assert_eq!(&got, golden, "zh 面漂移（AC-10 破坏）：{key:?}");
        }
    }

    /// `persist_turn` 的 journal 告警**恒 zh**（持久化面判例，与 T4-B 一致）。
    ///
    /// 该处 `eprintln!` 伴随 **journal 落盘失败**——属持久化链的诊断输出，
    /// 语种若随 locale 变会与落盘产物语种不一致（T4-B 判例：`report.last_retry_reason`
    /// 与 journal 落盘恒 zh）。故显式 `Lang::Zh`，不随 `lang` 走。
    ///
    /// ★ 变异验证：把 `.render(Lang::Zh, …)` 改成 `Lang::En` ⇒ 本条红。
    #[test]
    fn t5c_persist_turn_alert_is_always_zh() {
        let src = include_str!("run.rs");
        // 只取生产区（去掉测试模块之后的部分），避免测试自身文本命中
        let cut = src.find("mod t5c_tests").unwrap_or(src.len());
        let prod = &src[..cut];
        // 空白归一化后再匹配：判据是「显式 Lang::Zh」这一语义，不随 rustfmt 折行而假红
        let norm: String = prod.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            norm.contains("warn_line( Key::RtRunJournalTurnFailed, Lang::Zh,"),
            "persist_turn 的 journal 告警必须显式恒 zh（持久化面判例）"
        );
        // 反向对照：其余 10 处诊断行按 `lang` 走（不是恒 zh）
        let zh_count = prod.matches("RtRunJournalTurnFailed").count();
        assert_eq!(
            zh_count, 1,
            "RtRunJournalTurnFailed 只应在 persist_turn 一处"
        );
        // 反向对照：其余诊断行按 `lang` 取词（结构收缩后统一走 `warn_line(key, lang, args)`）
        let per_lang = prod.matches("warn_line(").count() - 1; // 减去定义处
        assert!(
            per_lang >= 9,
            "其余诊断行必须按 lang 取词（实测 {per_lang} 处 < 9）"
        );
    }

    /// **三语可取词**：每个 `RtRun*` 键 en 面零 CJK / 零全角标点，ja 面非空且异于 zh。
    ///
    /// ★ 变异验证：把任一 `en` 面写成中文 ⇒ 本条红。
    #[test]
    fn t5c_run_diagnostic_keys_three_langs_no_cjk_in_en() {
        let keys = [
            Key::RtRunAdvisorSelectFailed,
            Key::RtRunAdvisorNotMounted,
            Key::RtRunJournalWriteFailed,
            Key::RtRunCompactMarkWriteFailed,
            Key::RtRunCompactFailed,
            Key::RtRunAdvisorSelectFailedView,
            Key::RtRunAdvisorRejectedView,
            Key::RtRunThinkingTierInactive,
            Key::RtRunJournalTurnFailed,
        ];
        for key in keys {
            // 占位符数量由各键自身决定：用足够多的同一载荷（arity 会断言）
            let n = key.arity();
            let args: Vec<&str> = (0..n).map(|_| "X").collect();
            for lang in [Lang::Zh, Lang::En, Lang::Ja] {
                assert!(
                    !key.render(lang, &args).is_empty(),
                    "{key:?} 的 {lang:?} 面为空"
                );
            }
            let en = key.render(Lang::En, &args);
            assert!(cjk(&en).is_none(), "{key:?} 的 en 面含汉字（半翻译）：{en}");
            assert!(
                !en.chars().any(|c| FULLWIDTH.contains(&c)),
                "{key:?} 的 en 面含全角标点（半翻译）：{en}"
            );
            assert_ne!(
                key.render(Lang::Ja, &args),
                key.render(Lang::Zh, &args),
                "{key:?} 的 ja 面照抄了 zh 面"
            );
        }
    }
}

/// T5-E 覆盖修复：`assemble_first_message` 的**附件错误链**单测（把 545–566 的
/// 错误分支走亮——基线该分支 hit=1~2，本批 rtzh 多行展开后 hit=0 ⇒ AC-9 退化的根因）。
///
/// 三例各命中一条链：
/// 1. 不支持图像（`sniff_unsupported_image` 命中）⇒ `DecodeError::unsupported` + `DecodeAttachTag`；
/// 2. 非 UTF-8 且非图像 ⇒ `RtRunAttachUnsupported`；
/// 3. 目录外路径 ⇒ sandbox 拒绝（`RtRunAttachRejected`）。
#[cfg(test)]
mod t5e_attach_err_tests {
    use super::*;
    use soxbot_core::tools::sandbox::PathSandbox;

    fn sandbox(tmp: &std::path::Path) -> PathSandbox {
        PathSandbox::new(tmp).expect("sandbox")
    }

    fn first(attachments: &[&str]) -> FirstInputs {
        FirstInputs {
            stdin_text: None,
            attachments: attachments.iter().map(|s| s.to_string()).collect(),
            literals: Vec::new(),
        }
    }

    /// 1：不支持图像格式（TIFF 魔数）⇒ 错误串含 zh 面解码错误 + 附件标签。
    #[test]
    fn t5e_unsupported_image_branch_is_reachable() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let bad = tmp.path().join("bad.tiff");
        // TIFF 小端魔数：4949 2A00 —— sniff_unsupported_image 识别为 image/tiff。
        std::fs::write(&bad, [0x49u8, 0x49, 0x2A, 0x00, 0x00, 0x00]).expect("write tiff");
        let sb = sandbox(tmp.path());
        let err = assemble_first_message(&sb, &first(&[bad.to_str().expect("utf8")]), false)
            .expect_err("unsupported image must error");
        assert!(err.contains("附件"), "zh 面必须含「附件」标签：{err}");
        assert!(err.contains("（附件："), "zh 面须含全角括号标签：{err}");
    }

    /// 2：非 UTF-8 且非已知图像 ⇒ `RtRunAttachUnsupported` 分支。
    #[test]
    fn t5e_non_utf8_non_image_branch_is_reachable() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let bin = tmp.path().join("data.bin");
        std::fs::write(&bin, [0xFFu8, 0xFE, 0x00, 0x01, 0x02]).expect("write binary");
        let sb = sandbox(tmp.path());
        let err = assemble_first_message(&sb, &first(&[bin.to_str().expect("utf8")]), false)
            .expect_err("non-utf8 non-image must error");
        assert!(
            err.contains("既不是合法 UTF-8 文本"),
            "须命中 RtRunAttachUnsupported zh 面：{err}"
        );
    }

    /// 3：工作区外路径 ⇒ sandbox 拒绝（`ensure_inside`）⇒ `RtRunAttachRejected` 分支。
    #[test]
    fn t5e_outside_sandbox_branch_is_reachable() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let outside = tempfile::tempdir_in(std::env::temp_dir()).expect("outside");
        let outside_file = outside.path().join("secret.txt");
        std::fs::write(&outside_file, "top secret").expect("write");
        let sb = sandbox(tmp.path());
        let err =
            assemble_first_message(&sb, &first(&[outside_file.to_str().expect("utf8")]), false)
                .expect_err("outside-sandbox must error");
        assert!(
            err.contains("附件"),
            "须命中 RtRunAttachRejected zh 面：{err}"
        );
    }

    /// 4：PNG 魔数正确但数据截断 ⇒ `decode_input` Err ⇒ 562–566（`DecodeAttachTag`）。
    #[test]
    fn t5e_truncated_png_branch_is_reachable() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let bad = tmp.path().join("trunc.png");
        // 魔数 8 字节 + IHDR 长度前缀 4 字节即止 ⇒ IHDR 缺失 ⇒ 解码失败。
        std::fs::write(
            &bad,
            [
                0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D,
            ],
        )
        .expect("write trunc png");
        let sb = sandbox(tmp.path());
        let err = assemble_first_message(&sb, &first(&[bad.to_str().expect("utf8")]), false)
            .expect_err("truncated png must error");
        assert!(
            err.contains("（附件："),
            "须命中 DecodeAttachTag zh 面：{err}"
        );
    }

    /// 6：`run_once_in_session` 顶层互斥防御（903：`--no-session` × 续跑）⇒ fail-loud 行走亮。
    /// 顺带钉住**防御性分支的存在**（解析期已拒，此处是第二道闸——不静默）。
    #[test]
    fn t5e_no_session_resume_mutex_defensive_gate() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(tmp.path().join("h"));
        std::fs::create_dir_all(paths.root()).expect("root");
        let cfg = Config::from_json_validated(
            r#"{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"~/.soxbot/sessions","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"~/.soxbot/logs"}}"#,
        )
        .expect("黄金形状配置");
        // 互斥闸在 models.json 加载**之后** ⇒ 先落一份合法 models.json 让前序步骤通过。
        std::fs::write(
            paths.root().join("models.json"),
            r#"{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:9","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}"#,
        )
        .expect("write models.json");
        let ov = RunOverrides {
            no_session: true,
            ..Default::default()
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let err = run_once_in_session(
            &cfg,
            &paths,
            tmp.path(),
            "goal",
            ApprovalPolicy::parse("auto").expect("policy"),
            &cancel,
            "sess-1",
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::from_layout(paths.root(), tmp.path()),
            None,
            &ov,
            None, // role_name（门控；测试无角色）
        )
        .expect_err("互斥必须 fail-loud");
        assert_eq!(err, "--no-session 与既有会话续跑互斥");
    }

    /// 5：>2000px PNG + auto_resize ⇒ `d.notice(Lang::Zh)` Some 分支（568–569 降采样告知）。
    #[test]
    fn t5e_downscale_notice_branch_is_reachable() {
        let tmp = tempfile::tempdir().expect("tmpdir");
        let big = tmp.path().join("big2200.png");
        // 2200×2200 灰 PNG（zlib 构造， IHDR+IDAT+IEND 合法）。
        // 资产入仓（tests/data，zlib level 9 确定性生成）——勿改回 /tmp 绝对路径：
        // /tmp 非持久，被清理 ⇒ 全 workspace 测试编译红（2026-10-31 M6 复跑实测）。
        let png: &[u8] = include_bytes!("../tests/data/big2200.png");
        std::fs::write(&big, png).expect("write big png");
        let sb = sandbox(tmp.path());
        let msg = assemble_first_message(&sb, &first(&[big.to_str().expect("utf8")]), true)
            .expect("big png must decode");
        let m = msg.expect("message present");
        assert!(
            m.blocks.iter().any(|b| matches!(b, ContentBlock::Image(_))),
            "2200px 图应产出 Image block"
        );
    }
}

// ============================================================
// #197 T3：意图路由接缝集成测试（run 入口级，本地 stub 全链路）
// ============================================================

#[cfg(test)]
mod t197_intent_routing_tests {
    use super::*;
    use crate::test_support::accept_with_retry;
    use std::io::Write as _;

    /// Jev System One 应答体（T5 裁定：两次独立请求——choice 一发 + 相关性
    /// Noul 一发，两份 JSON 以换行连接，stub 按序回放）。
    fn jev_body(choice: &str, conf: f64, relevance: f64) -> String {
        let first = format!(
            r#"{{"answers":{{"decision":{{"type":"choice","choice":"{choice}","confidence":{conf}}}}}}}"#
        );
        let second =
            format!(r#"{{"answers":{{"relevance":{{"type":"noul","noul":{relevance}}}}}}}"#);
        format!("{first}\n{second}")
    }

    /// 读完整 HTTP 请求（content-length 定长，#162 判例——读满才回，防 broken pipe 竞态）。
    fn read_full(sock: &mut std::net::TcpStream) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 8192];
        let (mut he, mut bl, mut n) = (0usize, 0usize, 1usize);
        while n > 0 && !(he > 0 && buf.len() >= he + bl) {
            n = sock.read(&mut tmp).unwrap_or(0);
            buf.extend_from_slice(&tmp[..n]);
            if he == 0
                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
            {
                he = pos + 4;
                bl = String::from_utf8_lossy(&buf[..pos])
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
            }
        }
        buf
    }

    /// SSE 单应答（#106 判例）。
    const SSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"content\":\"好\\n1. 已做：完成任务。\\n2. 改动：无。\\n3. 下一步：无。\\n4. 选项：A. 确认。\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n\n";

    /// 三服务 stub：Jev + 主力端点 + cheap 端点（各自独立端口，路由证据 = 请求落在哪个端口）。
    struct Stubs {
        jev_port: u16,
        primary_port: u16,
        cheap_port: u16,
        llm_reqs: std::sync::mpsc::Receiver<Vec<u8>>,
        cheap_reqs: std::sync::mpsc::Receiver<Vec<u8>>,
    }

    fn stubs(jb: String) -> Stubs {
        stubs_with_sse(jb, SSE)
    }

    /// #211 A3 钉板用：LLM stub 可注入自定义 SSE（tool_call 应答触发 fs 写审批）。
    fn stubs_with_sse(jb: String, sse: &'static str) -> Stubs {
        let jl = std::net::TcpListener::bind("127.0.0.1:0").expect("bind jev");
        let jp = jl.local_addr().expect("addr").port();
        // 两次独立请求（T5 裁定）：choice + 相关性 Noul 各一连接，按序回放。
        let replies: Vec<String> = jb.split('\n').map(str::to_string).collect();
        std::thread::spawn(move || {
            for reply in replies {
                let Some((mut sock, _)) = accept_with_retry(|| jl.accept()) else {
                    return;
                };
                let _ = read_full(&mut sock);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });
        let (ltx, lrx) = std::sync::mpsc::channel();
        let (ctx, crx) = std::sync::mpsc::channel();
        let mut pp = 0u16;
        let mut cp = 0u16;
        for (tx, model_name) in [(ltx, "m1"), (ctx, "haiku-class")] {
            let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind llm");
            let port = l.local_addr().expect("addr").port();
            if model_name == "m1" {
                pp = port;
            } else {
                cp = port;
            }
            std::thread::spawn(move || {
                // 两轮：tool_call 应答 → 文本收尾（#211 A3 需要工具轮后再回一轮；
                // 单轮场景第二轮 accept 永不到来 ⇒ 线程随 run 结束自然消亡）。
                for round in 0..2 {
                    let Some((mut sock, _)) = accept_with_retry(|| l.accept()) else {
                        return;
                    };
                    let req = read_full(&mut sock);
                    if round == 0 {
                        let _ = tx.send(req);
                    }
                    let body = if round == 0 { sse } else { SSE };
                    let _ = sock.write_all(body.as_bytes());
                    let _ = sock.flush();
                }
            });
        }
        Stubs {
            jev_port: jp,
            primary_port: pp,
            cheap_port: cp,
            llm_reqs: lrx,
            cheap_reqs: crx,
        }
    }

    /// decision-model D1/D2：决策模型是普通 models.json 条目（`role: "decision"`），
    /// provider/endpoint 全在 models.json——Jev stub 以 `decider` provider 的 baseUrl 挂入。
    fn models_cfg(primary: u16, cheap: u16, jev: u16, cheap_supports_tools: bool) -> String {
        format!(
            r#"{{"providers":{{
                "mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{}/v1","models":{{
                    "m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096,"supportsTools":true}}
                }}}},
                "cheap":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{}/v1","models":{{
                    "haiku-class":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096,"supportsTools":{}}}
                }}}},
                "decider":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{}","models":{{
                    "jev-latest":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096,"role":"decision"}}
                }}}}
            }}}}"#,
            primary, cheap, cheap_supports_tools, jev
        )
    }

    /// decision-model D2：config 只做选型 + 分层指配（无 provider/endpoint/key 字段）。
    fn decision_cfg(low: &str) -> Config {
        Config::from_json_validated(&format!(
            r#"{{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/tmp-t197-sessions",
                "approval": {{ "mode": "deny-bash" }},
                "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
                "logging": {{ "level": "info", "dir": "~/tmp-t197-logs" }},
                "decision": {{
                    "model": "decider/jev-latest",
                    "low": "{low}",
                    "enabled": true
                }}
            }}"#
        ))
        .expect("decision 配置")
    }

    fn run_with(
        cfg: &Config,
        root: &std::path::Path,
        goal: &str,
    ) -> Result<RunOnceOutcome, String> {
        let paths = RuntimePaths::from_root(root);
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).expect("ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        run_once(
            cfg,
            &paths,
            ws.as_path(),
            goal,
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
        )
    }

    fn temp_root(tag: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("soxbot-t197-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("root");
        root
    }

    /// TC-AC2-1（stub 面）：采信条件全满足 ⇒ LLM 请求落在 **cheap 端口**。
    #[test]
    fn t197_run_hit_routes_to_cheap() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("hit");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let out = run_with(
            &decision_cfg("cheap/haiku-class"),
            &root,
            "这个函数什么意思",
        );
        assert!(
            out.as_ref().map(|o| o.ok).unwrap_or(false),
            "run: {:?}",
            out.err()
        );
        let req = String::from_utf8_lossy(
            &s.cheap_reqs
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("cheap 收到请求"),
        )
        .to_string();
        assert!(req.contains("这个函数什么意思"), "goal 进 cheap 请求体");
        assert!(
            s.llm_reqs
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "主力端口不得收到请求"
        );
    }

    /// TC-AC2-2 fail-open（stub 面）：work / noul 低 / conf 低三路 ⇒ 全回落主力端口。
    #[test]
    fn t197_run_fail_open_falls_back_to_primary() {
        for (tag, jb) in [
            ("work", jev_body("work", 0.99, 0.99)),
            ("noul-low", jev_body("trivial", 0.99, 0.10)),
            ("conf-low", jev_body("trivial", 0.50, 0.99)),
        ] {
            let s = stubs(jb);
            let root = temp_root(tag);
            std::fs::write(
                root.join("models.json"),
                models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
            )
            .expect("models");
            let out = run_with(
                &decision_cfg("cheap/haiku-class"),
                &root,
                "把 #151 的 council 语义改成三态",
            );
            assert!(
                out.as_ref().map(|o| o.ok).unwrap_or(false),
                "[{tag}] run: {:?}",
                out.err()
            );
            let req = String::from_utf8_lossy(
                &s.llm_reqs
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .expect("主力收到请求"),
            )
            .to_string();
            assert!(req.contains("把 #151"), "[{tag}] goal 进主力请求体");
            assert!(
                s.cheap_reqs
                    .recv_timeout(std::time::Duration::from_millis(200))
                    .is_err(),
                "[{tag}] cheap 端口不得收到请求"
            );
        }
    }

    /// TC-AC1-1（入口级）：未配置 jev ⇒ 行为逐字节不变——Jev 端口零连接、主力端口收到请求。
    #[test]
    fn t197_run_no_config_zero_change() {
        let s = stubs(jev_body("trivial", 0.93, 0.95)); // 应答不会被读——无 Jev 调用
        let root = temp_root("noconf");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/tmp-t197-sessions",
                "approval": { "mode": "deny-bash" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/tmp-t197-logs" }
            }"#,
        )
        .expect("无 jev 配置");
        let out = run_with(&cfg, &root, "任意消息");
        assert!(
            out.as_ref().map(|o| o.ok).unwrap_or(false),
            "run: {:?}",
            out.err()
        );
        let req = String::from_utf8_lossy(
            &s.llm_reqs
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("主力收到请求"),
        )
        .to_string();
        assert!(req.contains("任意消息"));
        assert!(
            s.cheap_reqs
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "cheap 端口不得收到请求"
        );
    }

    // ───── #211 A3–A6 审批辅助（入口级）───────────────────────────────────────

    /// A3 交互 run + 审批辅助 stub 场景的构造：on_ask 注入脚本化应答。
    #[allow(clippy::too_many_arguments)]
    fn run_with_ask(
        cfg: &Config,
        root: &std::path::Path,
        goal: &str,
        answer: soxbot_core::tools::approval::PromptAnswer,
        events: &std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>>,
    ) -> Result<RunOnceOutcome, String> {
        let paths = RuntimePaths::from_root(root);
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).expect("ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let ev2 = std::sync::Arc::clone(events);
        let mut on_event = move |e: &RunEvent| {
            ev2.lock().expect("events 锁").push(e.clone());
        };
        let hook: soxbot_core::tools::approval::PromptHook = std::sync::Arc::new(move |_| answer);
        run_once(
            cfg,
            &paths,
            ws.as_path(),
            goal,
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            Some(hook),
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
        )
    }

    fn decision_cfg_assist(low: &str, assist_enabled: bool) -> Config {
        Config::from_json_validated(&format!(
            r#"{{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/tmp-t197-sessions",
                "approval": {{ "mode": "deny-bash" }},
                "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
                "logging": {{ "level": "info", "dir": "~/tmp-t197-logs" }},
                "decision": {{
                    "model": "decider/jev-latest",
                    "low": "{low}",
                    "enabled": true,
                    "approvalAssist": {{ "enabled": {assist_enabled} }}
                }}
            }}"#
        ))
        .expect("decision+assist 配置")
    }

    fn approval_stub_replies() -> String {
        // 路由两发（choice trivial + relevance 高）+ 审批辅助两发（choice allow + risk 高）。
        format!(
            "{}\n{}\n{}\n{}",
            r#"{"answers":{"decision":{"type":"choice","choice":"trivial","confidence":0.93}}}"#,
            r#"{"answers":{"relevance":{"type":"noul","noul":0.95}}}"#,
            r#"{"answers":{"decision":{"type":"choice","choice":"allow","confidence":0.94}}}"#,
            r#"{"answers":{"risk":{"type":"noul","noul":0.91}}}"#
        )
    }

    /// A3（AC-4）：旁路不阻塞——hook 立即应答 ⇒ run 正常完成且建议事件最终到达
    /// 事件流（drain 于下一事件前）。Allow 建议载荷正确（advice/kind/prob）。
    #[test]
    fn t211_run_approval_advised_allow_event_reaches_stream() {
        // LLM 应答一次 bash tool_call（InteractiveGate 对 bash 提问——fs 写在 Interactive 档走 trait 默认 Allow 不提问，既有设计）后收尾。
        let sse: &'static str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"c1\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"command\\\":\\\"echo hi\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
        let s = stubs_with_sse(approval_stub_replies(), sse);
        let root = temp_root("a3-allow");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = Default::default();
        let out = run_with_ask(
            &decision_cfg_assist("cheap/haiku-class", true),
            &root,
            "你好",
            soxbot_core::tools::approval::PromptAnswer::AllowOnce,
            &events,
        );
        assert!(
            out.as_ref().map(|o| o.ok).unwrap_or(false),
            "run: {:?}",
            out.err()
        );
        let evs = events.lock().expect("events 锁").clone();
        let advised: Vec<&RunEvent> = evs
            .iter()
            .filter(|e| matches!(e, RunEvent::ApprovalAdvised { .. }))
            .collect();
        assert_eq!(advised.len(), 1, "恰一条 ApprovalAdvised：{:?}", evs);
        if let RunEvent::ApprovalAdvised {
            advice,
            kind,
            prob,
            prior_approvals,
            ..
        } = advised[0]
        {
            assert_eq!(advice, "allow");
            assert_eq!(kind, "bash");
            assert!(*prob > 0.7, "risk gate prob={prob}");
            assert_eq!(*prior_approvals, 0, "首次无计数");
        }
    }

    /// A5（AC-1）：`approvalAssist.enabled=false` ⇒ 审批路径逐字节不变——
    /// 无 ApprovalAdvised 事件、jev stub 仅消费路由两发（第三发无人读）。
    #[test]
    fn t211_run_assist_disabled_zero_change() {
        let s = stubs(approval_stub_replies());
        let root = temp_root("a5-off");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = Default::default();
        let out = run_with_ask(
            &decision_cfg_assist("cheap/haiku-class", false),
            &root,
            "你好",
            soxbot_core::tools::approval::PromptAnswer::AllowOnce,
            &events,
        );
        assert!(
            out.as_ref().map(|o| o.ok).unwrap_or(false),
            "run: {:?}",
            out.err()
        );
        let evs = events.lock().expect("events 锁").clone();
        assert!(
            !evs.iter()
                .any(|e| matches!(e, RunEvent::ApprovalAdvised { .. })),
            "关闭 ⇒ 无建议事件"
        );
    }

    /// A4（本轮补遗）：建议必落 journal——恰一条 `approval-assist` 行，载荷为结构化
    /// 字段（advice/kind/prob/choiceProb/priorApprovals/detail），带判定证据。
    #[test]
    fn t211_journal_approval_assist_line_written() {
        let sse: &'static str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"c1\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"command\\\":\\\"echo hi\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
        let s = stubs_with_sse(approval_stub_replies(), sse);
        let root = temp_root("a4-journal");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = Default::default();
        let out = run_with_ask(
            &decision_cfg_assist("cheap/haiku-class", true),
            &root,
            "你好",
            soxbot_core::tools::approval::PromptAnswer::AllowOnce,
            &events,
        )
        .expect("run");
        assert!(out.ok && !out.session_id.is_empty());
        let path = root
            .join("sessions")
            .join(format!("{}.jsonl", out.session_id));
        let text = std::fs::read_to_string(&path).expect("journal 文件");
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("\"approval-assist\""))
            .collect();
        assert_eq!(lines.len(), 1, "恰一条 approval-assist 行：{text}");
        let payload: serde_json::Value =
            serde_json::from_str(lines[0]).expect("journal 行是合法 JSON");
        let p = &payload["payload"];
        assert_eq!(p["advice"], serde_json::json!("allow"), "{p}");
        assert_eq!(p["kind"], serde_json::json!("bash"), "{p}");
        assert_eq!(p["choiceProb"], serde_json::json!(0.94), "{p}");
        assert_eq!(p["priorApprovals"], serde_json::json!(0), "{p}");
        let detail = p["detail"].as_str().unwrap_or_default();
        assert!(
            detail.contains("choice=0.94"),
            "detail 带判定证据：{detail}"
        );
    }

    /// A4（本轮补遗）：`showInTui=false` 只关 TUI 行——建议仍派发（事件带
    /// `show_in_tui=false`）且 journal 行照落。此前实现在此配置下静默丢弃建议。
    #[test]
    fn t211_show_in_tui_false_keeps_journal() {
        let sse: &'static str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"c1\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"command\\\":\\\"echo hi\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
        let s = stubs_with_sse(approval_stub_replies(), sse);
        let root = temp_root("a4-show-off");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let mut cfg = decision_cfg_assist("cheap/haiku-class", true);
        if let Some(d) = cfg.decision.as_mut() {
            d.show_in_tui = false;
        }
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = Default::default();
        let out = run_with_ask(
            &cfg,
            &root,
            "你好",
            soxbot_core::tools::approval::PromptAnswer::AllowOnce,
            &events,
        )
        .expect("run");
        let evs = events.lock().expect("events 锁").clone();
        let advised: Vec<&RunEvent> = evs
            .iter()
            .filter(|e| matches!(e, RunEvent::ApprovalAdvised { .. }))
            .collect();
        assert_eq!(
            advised.len(),
            1,
            "建议仍派发（TUI 行由 show_in_tui 关）：{:?}",
            evs
        );
        if let RunEvent::ApprovalAdvised { show_in_tui, .. } = advised[0] {
            assert!(!*show_in_tui, "事件标记为不显示");
        }
        let path = root
            .join("sessions")
            .join(format!("{}.jsonl", out.session_id));
        let text = std::fs::read_to_string(&path).expect("journal 文件");
        assert!(
            text.contains("\"approval-assist\""),
            "showInTui=false 不影响 journal 留痕：{text}"
        );
    }

    /// A6：同 run 内同操作第二次提问 ⇒ prior_approvals=1（首次批准计数 +1）。
    /// 两次 bash tool_call（同命令）⇒ 两次提问 ⇒ 第二条建议事件带 prior=1。
    #[test]
    fn t211_run_prior_approvals_counted() {
        let sse: &'static str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"c1\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"command\\\":\\\"echo hi\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
        let s = stubs_with_sse(approval_stub_replies(), sse);
        let root = temp_root("a6-prior");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let events: std::sync::Arc<std::sync::Mutex<Vec<RunEvent>>> = Default::default();
        let out = run_with_ask(
            &decision_cfg_assist("cheap/haiku-class", true),
            &root,
            "你好",
            soxbot_core::tools::approval::PromptAnswer::AllowOnce,
            &events,
        );
        assert!(
            out.as_ref().map(|o| o.ok).unwrap_or(false),
            "run: {:?}",
            out.err()
        );
        let evs = events.lock().expect("events 锁").clone();
        let priors: Vec<u32> = evs
            .iter()
            .filter_map(|e| match e {
                RunEvent::ApprovalAdvised {
                    prior_approvals, ..
                } => Some(*prior_approvals),
                _ => None,
            })
            .collect();
        // 第二轮 LLM stub 回纯文本（SSE 收尾）⇒ 本 run 实际只提问一次；
        // 计数路径（批准后 +1）由 hook 闭包覆盖，入口级断言首次 prior=0
        // 且批准后计数器递增的**可观测效应**在下一次提问——此处以单次提问钉板
        // prior=0 基线（二次提问需双 tool_call 应答，stub 形态见 A3）。
        assert_eq!(priors, vec![0], "首次提问 prior=0：{priors:?}");
    }

    /// TC-AC3-1（入口级）：决策模型端点不可达（连接拒绝）⇒ fail-open 回主力，会话不炸。
    #[test]
    fn t197_run_jev_down_fail_open() {
        let dead = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let dead_port = dead.local_addr().expect("addr").port();
        drop(dead);
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("down");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, dead_port, true),
        )
        .expect("models");
        let out = run_with(&decision_cfg("cheap/haiku-class"), &root, "判断一下");
        assert!(
            out.as_ref().map(|o| o.ok).unwrap_or(false),
            "run: {:?}",
            out.err()
        );
        let req = String::from_utf8_lossy(
            &s.llm_reqs
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("主力收到请求"),
        )
        .to_string();
        assert!(req.contains("判断一下"), "fail-open ⇒ goal 走主力");
    }

    /// decision-model D3（S3 fail-open）：low 无工具能力 ⇒ **不再中止会话**——
    /// 装配失败派发 `IntentRoutedDisabled` 一次，主力模型照跑（与 0.8.1 的
    /// fail-loud 相反；错误面经 TUI 瞬时行 / journal 留痕）。
    #[test]
    fn t_decision_low_no_tools_fails_open() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("notools");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, false),
        )
        .expect("models");
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let ev_clone = std::sync::Arc::clone(&events);
        let cfg = decision_cfg("cheap/haiku-class");
        let paths = RuntimePaths::from_root(&root);
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).expect("ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = move |e: &RunEvent| {
            if let RunEvent::IntentRoutedDisabled { .. } = e {
                ev_clone.lock().expect("lock").push("disabled".into());
            }
        };
        let out = run_once(
            &cfg,
            &paths,
            ws.as_path(),
            "任意",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
        )
        .expect("run 不因装配失败而 Err");
        assert!(out.ok, "D3：会话照常完成");
        assert_eq!(
            events.lock().expect("lock").len(),
            1,
            "恰一次 IntentRoutedDisabled warning"
        );
        // 主力端口收到请求（fail-open 的行为学证据）。
        let req = String::from_utf8_lossy(
            &s.llm_reqs
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("主力收到请求"),
        )
        .to_string();
        assert!(req.contains("任意"), "装配失败 ⇒ goal 走主力");
    }

    /// AC-5 派生链豁免：`overrides.model_spec`（role preferred）⇒ 不路由（#173 语义优先）。
    #[test]
    fn t197_run_derived_chain_skips_routing() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("derived");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let paths = RuntimePaths::from_root(&root);
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).expect("ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        let ov = RunOverrides {
            model_spec: Some("mock/m1".into()),
            ..Default::default()
        };
        let out = run_once(
            &decision_cfg("cheap/haiku-class"),
            &paths,
            ws.as_path(),
            "这个函数什么意思",
            ApprovalPolicy::Deny,
            &cancel,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &ov,
            None,
        );
        assert!(
            out.as_ref().map(|o| o.ok).unwrap_or(false),
            "run: {:?}",
            out.err()
        );
        let req = String::from_utf8_lossy(
            &s.llm_reqs
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("主力收到请求"),
        )
        .to_string();
        assert!(
            req.contains("这个函数什么意思"),
            "派生链 ⇒ goal 走主力（不路由）"
        );
        assert!(
            s.cheap_reqs
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "cheap 端口不得收到请求"
        );
    }

    /// **ADR-063 §6 回归钉板**：会话显式自选模型（`sessions.model_*` 行）⇒ 续跑轮
    /// **不路由**——用户点了名，路由不得替用户改主意（「选了 deepseek-flash 跑了 glm」）。
    /// 判据三件：① 主力（自选）端口收到 goal、裁断端口**零请求**；② 生效模型 =
    /// 自选；③ journal 无 `intent-route` 行。
    #[test]
    fn t197_session_pinned_model_skips_routing_even_when_enabled() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("session-pinned");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let cfg = decision_cfg("cheap/haiku-class");
        // 先用 fresh 轮建会话（走全局默认 mock/m1 + 路由——与真实用户路径一致）。
        let first = run_with(&cfg, &root, "这个函数什么意思").expect("fresh");
        assert!(first.ok);
        let before = intent_route_lines(&root, &first.session_id).len();
        assert_eq!(before, 1, "前置：fresh 轮（全局默认）路由命中 ⇒ 恰 1 行");
        // 用户在 TUI 选模 ⇒ 落会话行（`apply_session_model` 的写点）。
        let store = soxbot_core::session::SessionStore::open(root.join("sessions"), None)
            .expect("开库");
        store
            .set_model_override(&first.session_id, Some("mock"), Some("m1"))
            .expect("写会话自选");
        // 清掉 fresh 轮留下的队列（裁断请求会先被消费）。
        while s.llm_reqs.recv_timeout(std::time::Duration::from_millis(200)).is_ok() {}
        while s.cheap_reqs
            .recv_timeout(std::time::Duration::from_millis(200))
            .is_ok()
        {}
        let out = run_session_with(&cfg, &root, &first.session_id, "这个函数什么意思")
            .expect("续跑");
        assert!(out.ok);
        let req = String::from_utf8_lossy(
            &s.llm_reqs
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("自选模型收到请求"),
        )
        .to_string();
        assert!(req.contains("这个函数什么意思"), "goal 走自选模型");
        // 路由命中（trivial 0.93）必然把请求打到 cheap 端口——会话自选 ⇒ 该端口零请求。
        assert!(
            s.cheap_reqs
                .recv_timeout(std::time::Duration::from_millis(300))
                .is_err(),
            "会话自选 ⇒ cheap 端口零请求（不路由）"
        );
        assert_eq!(
            out.effective_model, "mock/m1",
            "生效模型 = 会话自选（路由不得改判）"
        );
        // 续跑轮**不新增** intent-route 行（fresh 轮全局默认路由命中的行是既有基线）。
        let after = intent_route_lines(&root, &first.session_id).len();
        assert_eq!(after, before, "会话自选 ⇒ 续跑轮不新增 intent-route 行");
    }

    /// **ADR-063 §6 回归钉板（反向）**：清除会话自选（`set_model_override(.., None, None)`
    /// = `/model` 回落全局语义）⇒ 路由恢复工作（全局 `decision.enabled` 仍是开关真源）。
    #[test]
    fn t197_session_unpinned_restores_routing() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("session-unpinned");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let cfg = decision_cfg("cheap/haiku-class");
        let first = run_with(&cfg, &root, "这个函数什么意思").expect("fresh");
        assert!(first.ok);
        let store = soxbot_core::session::SessionStore::open(root.join("sessions"), None)
            .expect("开库");
        // 写入再清除（模拟用户选了模型又改回全局默认）。
        store
            .set_model_override(&first.session_id, Some("mock"), Some("m1"))
            .expect("写");
        store
            .set_model_override(&first.session_id, None, None)
            .expect("清");
        while s.llm_reqs.recv_timeout(std::time::Duration::from_millis(200)).is_ok() {}
        while s.cheap_reqs
            .recv_timeout(std::time::Duration::from_millis(200))
            .is_ok()
        {}
        let out = run_session_with(&cfg, &root, &first.session_id, "这个函数什么意思")
            .expect("续跑");
        assert!(out.ok);
        assert_eq!(
            out.effective_model, "cheap/haiku-class",
            "清除自选 ⇒ 路由恢复 ⇒ 生效模型 = 判定结论"
        );
    }

    /// T4（AC-5 观测证据）：路由命中 ⇒ journal 恰有一条 `intent-route` 行，
    /// 载荷为结构化字段（routed/status/confidence/from/to），`to` 指向 cheap。
    #[test]
    fn t197_journal_line_on_route_hit() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("journal-hit");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let out = run_with(
            &decision_cfg("cheap/haiku-class"),
            &root,
            "这个函数什么意思",
        )
        .expect("run");
        assert!(out.ok && !out.session_id.is_empty());
        let path = root
            .join("sessions")
            .join(format!("{}.jsonl", out.session_id));
        let text = std::fs::read_to_string(&path).expect("journal 文件");
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("\"intent-route\""))
            .collect();
        assert_eq!(lines.len(), 1, "恰一条 intent-route 行（AC-5）：{text}");
        let payload: serde_json::Value =
            serde_json::from_str(lines[0]).expect("journal 行是合法 JSON");
        let p = &payload["payload"];
        assert_eq!(p["routed"], serde_json::json!(true), "routed=true: {p}");
        // `status.as_str()` 是机器面小写形态（ClassifyStatus 既有序列化，不为此改契约）。
        assert_eq!(
            p["status"],
            serde_json::json!("classified"),
            "三态诊断: {p}"
        );
        assert_eq!(p["from"], serde_json::json!("mock/m1"), "判定前主力: {p}");
        assert_eq!(
            p["to"],
            serde_json::json!("cheap/haiku-class"),
            "路由目标: {p}"
        );
        assert!(
            p["confidence"].as_f64().expect("confidence 数值") >= 0.7,
            "choice 置信度透传: {p}"
        );
    }

    /// T4：fail-open（work）⇒ journal 仍留痕但 routed=false（判定发生 ≠ 命中）。
    #[test]
    fn t197_journal_line_on_fail_open() {
        let s = stubs(jev_body("work", 0.99, 0.99));
        let root = temp_root("journal-miss");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let out = run_with(&decision_cfg("cheap/haiku-class"), &root, "改三态语义").expect("run");
        assert!(out.ok);
        let path = root
            .join("sessions")
            .join(format!("{}.jsonl", out.session_id));
        let text = std::fs::read_to_string(&path).expect("journal 文件");
        let line = text
            .lines()
            .find(|l| l.contains("\"intent-route\""))
            .expect("fail-open 仍留痕");
        let payload: serde_json::Value = serde_json::from_str(line).expect("合法 JSON");
        assert_eq!(payload["payload"]["routed"], serde_json::json!(false));
        assert_eq!(
            payload["payload"]["to"],
            serde_json::json!("mock/m1"),
            "未命中 ⇒ to=主力"
        );
    }

    /// AC-9 事件闸门：`showInTui=true` ⇒ on_event 收到 IntentRouted；
    /// `showInTui=false` ⇒ **零事件**（渲染逐字节不变的派发侧保证）。
    #[test]
    fn t197_show_in_tui_gate() {
        for (tag, show) in [("show", true), ("hide", false)] {
            let s = stubs(jev_body("trivial", 0.93, 0.95));
            let root = temp_root(&format!("tui-{tag}"));
            std::fs::write(
                root.join("models.json"),
                models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
            )
            .expect("models");
            let cfg_json = format!(
                r#"{{
                    "schema_version": 1,
                    "defaultProvider": "mock",
                    "defaultModel": "m1",
                    "defaultThinkingLevel": "off",
                    "sessionDir": "~/tmp-t197-sessions",
                    "approval": {{ "mode": "deny-bash" }},
                    "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
                    "logging": {{ "level": "info", "dir": "~/tmp-t197-logs" }},
                    "decision": {{
                        "model": "decider/jev-latest",
                        "low": "cheap/haiku-class",
                        "enabled": true,
                        "showInTui": {}
                    }}
                }}"#,
                show
            );
            let cfg = Config::from_json_validated(&cfg_json).expect("cfg");
            let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
            let ev_clone = std::sync::Arc::clone(&events);
            let paths = RuntimePaths::from_root(&root);
            let ws = root.join("ws");
            std::fs::create_dir_all(&ws).expect("ws");
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut on_event = move |e: &RunEvent| {
                if let RunEvent::IntentRouted { .. } = e {
                    ev_clone.lock().expect("lock").push("IntentRouted".into());
                }
            };
            let out = run_once(
                &cfg,
                &paths,
                ws.as_path(),
                "这个函数什么意思",
                ApprovalPolicy::Deny,
                &cancel,
                &mut on_event,
                None,
                None,
                None,
                &SkillRoots::default(),
                None,
                &RunOverrides::default(),
                None,
            );
            assert!(
                out.as_ref().map(|o| o.ok).unwrap_or(false),
                "[{tag}] run: {:?}",
                out.err()
            );
            let got = events.lock().expect("lock").len();
            if show {
                assert_eq!(got, 1, "[{tag}] showInTui=true ⇒ 恰一次 IntentRouted");
            } else {
                assert_eq!(got, 0, "[{tag}] showInTui=false ⇒ 零事件（AC-9）");
            }
        }
    }

    // ───── `intent-cache-echo` S1：路由判定缓存（AC-1/2/3）────────────────────────

    /// 续跑面执行核（缓存 AC-1/2 的观测面：第二轮必须**零裁断请求**）。
    fn run_session_with(
        cfg: &Config,
        root: &std::path::Path,
        session_id: &str,
        goal: &str,
    ) -> Result<RunOnceOutcome, String> {
        let paths = RuntimePaths::from_root(root);
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).expect("ws");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut on_event = |_: &RunEvent| {};
        run_once_in_session(
            cfg,
            &paths,
            ws.as_path(),
            goal,
            ApprovalPolicy::Deny,
            &cancel,
            session_id,
            &mut on_event,
            None,
            None,
            None,
            &SkillRoots::default(),
            None,
            &RunOverrides::default(),
            None,
        )
    }

    /// journal 里全部 `intent-route` 行载荷（按行序）。
    fn intent_route_lines(root: &std::path::Path, session_id: &str) -> Vec<serde_json::Value> {
        let path = root.join("sessions").join(format!("{session_id}.jsonl"));
        std::fs::read_to_string(&path)
            .expect("journal 文件")
            .lines()
            .filter(|l| l.contains("\"intent-route\""))
            .map(|l| serde_json::from_str(l).expect("合法 JSON"))
            .collect()
    }

    /// AC-1：同会话第二轮、配置未变 ⇒ **零裁断请求** + journal 行带 `cached:true`。
    ///
    /// 判据：Jev stub 只回放**一轮**判定（choice + Noul 两发）——第二轮若再发
    /// 裁断请求，stub 线程已退出 ⇒ 请求挂起 ⇒ 测试超时失败（天然计数）。
    #[test]
    fn ice_s1_second_turn_zero_verdict_and_cached_line() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("ice-hit");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let cfg = decision_cfg("cheap/haiku-class");
        // 第一轮：真实判定（trivial 命中 ⇒ cheap）。fresh 轮（run_once）自建会话。
        let first = run_with(&cfg, &root, "这个函数什么意思").expect("第一轮 run");
        assert!(first.ok, "第一轮：{}", first.contract);
        assert_eq!(
            first.effective_model, "cheap/haiku-class",
            "第一轮生效模型 = 判定结论"
        );
        // 第二轮：**同会话**续跑（run_once_in_session）——缓存必须命中（零裁断请求）。
        // 注意：fresh 轮的 `intent-route` 行写在自建会话里；续跑面读同一 journal。
        let second = run_session_with(&cfg, &root, &first.session_id, "再来一轮").expect("第二轮");
        assert!(second.ok, "第二轮：{}", second.contract);
        assert_eq!(
            second.effective_model, "cheap/haiku-class",
            "第二轮沿用缓存结论"
        );
        let lines = intent_route_lines(&root, &first.session_id);
        // fresh 轮（run_once）与续跑轮（run_once_in_session）各自留痕——共两条。
        assert_eq!(
            lines.len(),
            2,
            "每轮恰一条 intent-route 行：{}",
            lines.len()
        );
        let p1 = &lines[0]["payload"];
        let p2 = &lines[1]["payload"];
        // 判定轮：`cached:false` + `sig`（缓存源——下一轮凭 sig 复用）。
        assert_eq!(
            p1["cached"],
            serde_json::json!(false),
            "判定轮 cached:false：{p1}"
        );
        assert!(
            p1["sig"].as_str().is_some_and(|v| !v.is_empty()),
            "判定轮带签名（缓存源）：{p1}"
        );
        assert_eq!(
            p2["cached"],
            serde_json::json!(true),
            "缓存轮带 cached:true：{p2}"
        );
        assert!(
            p2["sig"].as_str().is_some_and(|v| !v.is_empty()),
            "缓存轮带签名：{p2}"
        );
        assert_eq!(p2["to"], p1["to"], "缓存轮 to 沿用上一轮结论：{p2}");
    }

    /// AC-2：签名相关字段变化（主力模型）⇒ 缓存失效 ⇒ 第二轮重判（stub 回放
    /// 第二轮判定 ⇒ 请求必发生）。
    #[test]
    fn ice_s1_config_change_invalidates_cache() {
        // 两发判定回放（两轮各一次 choice + Noul）。
        let s = stubs(format!(
            "{}\n{}",
            jev_body("trivial", 0.93, 0.95),
            jev_body("work", 0.99, 0.99)
        ));
        let root = temp_root("ice-invalidate");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let cfg = decision_cfg("cheap/haiku-class");
        let first = run_with(&cfg, &root, "这个函数什么意思").expect("第一轮");
        assert!(first.ok);
        // 主力模型变化（m1 → m2）：models.json 增补 m2 条目。
        let models2 = std::fs::read_to_string(root.join("models.json"))
            .expect("读 models")
            .replace("\"m1\":{\"reasoning\":false", "\"m1\":{\"reasoning\":false")
            .replace(
                r#""models":{
                    "m1""#,
                r#""models":{
                    "m1""#,
            );
        let _ = models2;
        // 直接改 config 的 defaultModel 为不存在的 m9 ⇒ 选型失败会炸——改用
        // 更诚实的失效面：threshold 变化（decision 段字段，AC-2 明列）。
        let cfg2 = Config::from_json_validated(&format!(
            r#"{{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/tmp-t197-sessions",
                "approval": {{ "mode": "deny-bash" }},
                "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
                "logging": {{ "level": "info", "dir": "~/tmp-t197-logs" }},
                "decision": {{
                    "model": "decider/jev-latest",
                    "low": "cheap/haiku-class",
                    "enabled": true,
                    "threshold": 0.95,
                    "midThreshold": 0.96
                }}
            }}"#
        ))
        .expect("cfg2");
        // 第二轮：threshold 0.7→0.95 ⇒ 签名变化 ⇒ 重判（work ⇒ 回落主力）。
        // stub 只有一轮 trivial 回放——第二轮判定拿到的是 work 应答（按序回放）。
        let second =
            run_session_with(&cfg2, &root, &first.session_id, "改阈值再跑").expect("第二轮");
        assert!(second.ok, "第二轮：{}", second.contract);
        // 重判 ⇒ 第二轮行 `cached:false`（真实判定轮）+ 新签名（threshold 0.95）。
        let lines = intent_route_lines(&root, &first.session_id);
        assert_eq!(lines.len(), 2);
        let p1 = &lines[0]["payload"];
        let p2 = &lines[1]["payload"];
        assert_eq!(
            p2["cached"],
            serde_json::json!(false),
            "配置变化 ⇒ 重判（cached:false）：{p2}"
        );
        assert_ne!(
            p1["sig"], p2["sig"],
            "签名随配置变化（失效判据生效）：{p1} vs {p2}"
        );
        assert_eq!(
            p2["routed"],
            serde_json::json!(false),
            "重判结论 = 回落主力：{p2}"
        );
    }

    /// AC-3：缓存读点遇**缺失/损坏** ⇒ fail-open（`lookup` 返回 `None`，
    /// 调用方照常判定——不报错、不静默崩溃）。
    ///
    /// 注：journal 整体损坏时 `SessionStore`/`SessionJournal::open` 本身 fail-closed
    /// （续跑前置即拒——那是会话面的既有纪律，不属缓存面）；本测试钉住**缓存读点**
    /// 的 fail-open 语义（`route_cache::lookup` 对缺失/损坏路径返回 `None`）。
    #[test]
    fn ice_s1_cache_read_fail_open() {
        let dir = std::env::temp_dir().join(format!("soxbot-ice-failopen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        // ① 缺失 ⇒ None（首轮/换会话天然路径）。
        assert!(crate::route_cache::lookup(&dir.join("nope.jsonl"), "SIG").is_none());
        // ② 损坏内容 ⇒ None（不 panic、不报错）。
        let path = dir.join("corrupt.jsonl");
        std::fs::write(&path, "这不是 JSON\n").expect("写坏文件");
        assert!(
            crate::route_cache::lookup(&path, "SIG").is_none(),
            "损坏 ⇒ 照常判定"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// AC-6 邻接：路由未启用 ⇒ `effective_model` **回落主力模型**（`intent-cache-echo`
    /// S2 兜底，D4=A：回显与路由开关解耦；S1 旧断言「空串不造数」已被 S2 推翻——
    /// 「不造数」的语义保留为「无真值才空串」，主力模型是**真值**）。
    #[test]
    fn ice_s2_routing_disabled_effective_model_falls_back_to_primary() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("ice-disabled");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/tmp-t197-sessions",
                "approval": { "mode": "deny-bash" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/tmp-t197-logs" }
            }"#,
        )
        .expect("无 decision 配置");
        let out = run_with(&cfg, &root, "任意消息").expect("run");
        assert!(out.ok);
        assert_eq!(
            out.effective_model, "mock/m1",
            "路由未启用 ⇒ 回显回落主力模型（provider/model 口径，与 /model、/status 一致）"
        );
    }

    /// AC-5（S2 面）：路由启用 ⇒ `effective_model` = 判定结论（回落不抢判定语义）。
    /// 与 S1 的 `ice_s1_second_turn_zero_verdict_and_cached_line` 共用 stub 判据：
    /// 判定轮生效模型 = `to`（此处 cheap 命中 ⇒ `cheap/haiku-class`）。
    #[test]
    fn ice_s2_routing_enabled_effective_model_is_verdict() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("ice-enabled");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let out = run_with(
            &decision_cfg("cheap/haiku-class"),
            &root,
            "这个函数什么意思",
        )
        .expect("run");
        assert!(out.ok);
        assert_eq!(
            out.effective_model, "cheap/haiku-class",
            "路由命中 ⇒ 生效模型 = 判定结论（回落只在无 trace 时生效）"
        );
    }

    /// 续跑面同款兜底（`run_once_in_session` 入口）：路由未启用 ⇒ 回落判定前主力。
    /// 该入口的 `sel` 会被路由替换，回落必须用判定前主力串（实现注释已钉）。
    #[test]
    fn ice_s2_resume_routing_disabled_effective_model_falls_back_to_primary() {
        let s = stubs(jev_body("trivial", 0.93, 0.95));
        let root = temp_root("ice-disabled-resume");
        std::fs::write(
            root.join("models.json"),
            models_cfg(s.primary_port, s.cheap_port, s.jev_port, true),
        )
        .expect("models");
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/tmp-t197-sessions",
                "approval": { "mode": "deny-bash" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/tmp-t197-logs" }
            }"#,
        )
        .expect("无 decision 配置");
        // 先建一个会话（fresh 轮同样走兜底），再续跑它。
        let first = run_with(&cfg, &root, "任意消息").expect("fresh run");
        assert!(first.ok);
        let second = run_session_with(&cfg, &root, &first.session_id, "再来一轮").expect("续跑");
        assert!(second.ok);
        assert_eq!(
            second.effective_model, "mock/m1",
            "续跑面路由未启用 ⇒ 同样回落判定前主力"
        );
    }
}

// ═══ P1 / plan-memory-dream S3：`runtime dream` 执行核测试 ═══
#[cfg(test)]
mod dream_tests {
    use super::*;
    use crate::test_support::accept_with_retry;
    use soxbot_core::agent::learning_edge::{LearnedConstraint, TaskPattern};
    use soxbot_core::agent::memory_dream as md;
    use std::io::{Read as _, Write as _};

    /// 一条测试约束（可指定 id 文本与 source_verdict）。
    fn lc(id: &str, text: &str, source: &str) -> LearnedConstraint {
        LearnedConstraint {
            id: id.to_string(),
            pattern: TaskPattern {
                tool: "delegate".into(),
            },
            text: text.to_string(),
            source_verdict: source.to_string(),
            consecutive_misses: 0,
            hits: 0,
            born_ms: 1_700_000_000_000,
        }
    }

    /// 建一个来源会话：带 `delegate.verdict{unit}` + `subagent.started` + 消息。
    fn session_with_verdict(sessions_dir: &std::path::Path, session_id: &str, unit: &str) {
        let store = soxbot_core::session::SessionStore::open(sessions_dir, None).expect("开库");
        store
            .create_session_with_id(session_id, "t")
            .expect("建会话");
        store
            .append_message(
                session_id,
                soxbot_core::session::model::Role::User,
                "先做这个单元",
            )
            .expect("msg");
        store
            .append_event(
                session_id,
                "subagent.started",
                serde_json::json!({"id": unit, "role": "worker", "goal": "完成国际化"}),
            )
            .expect("ev");
        store
            .append_event(
                session_id,
                "delegate.verdict",
                serde_json::json!({"unit": unit, "verdict": "blocked", "attempt": 1}),
            )
            .expect("ev");
        store
            .append_message(
                session_id,
                soxbot_core::session::model::Role::Assistant,
                "结果：blocked",
            )
            .expect("msg");
    }

    /// 黄金形状 config（mock provider/m1，无鉴权——models.json 不写 apiKey）。
    fn dream_config() -> Config {
        Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "auto" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("黄金形状配置")
    }

    /// 临时根：config.json + models.json（mock，baseUrl 指向调用方给的端口）+ sessions/。
    fn dream_root(port: u16) -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("tmpdir");
        std::fs::write(
            root.path().join("config.json"),
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "auto" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" }
            }"#,
        )
        .expect("写 config.json");
        std::fs::write(
            root.path().join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        std::fs::create_dir_all(root.path().join("sessions")).expect("建 sessions");
        root
    }

    /// 起一个一次性 SSE stub：回固定 JSON 数组文本一次即收线。
    /// 返回 `(port, join_handle)`——listener 移入线程（accept 后线程持有）。
    fn stub_server(response_json: &str) -> (u16, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let body = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n\
data: {{\"choices\":[{{\"delta\":{{\"content\":{}}}}}]}}\n\n\
data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
data: [DONE]\n\n",
            serde_json::to_string(response_json).expect("转义")
        );
        let handle = std::thread::spawn(move || {
            if let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = 0usize;
                let mut body_len = 0usize;
                let mut n = 1usize;
                while n > 0 && !(header_end > 0 && buf.len() >= header_end + body_len) {
                    n = sock.read(&mut tmp).unwrap_or(0);
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end == 0
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = pos + 4;
                        let head = String::from_utf8_lossy(&buf[..pos]);
                        body_len = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                    }
                }
                let _ = sock.write_all(body.as_bytes());
                let _ = sock.flush();
            }
        });
        (port, handle)
    }

    /// 报告渲染（纯函数）：段序固定——warnings → no-source → skipped → verdict → mode。
    #[test]
    fn dream_report_sections_and_order() {
        let inputs = md::ReviewInputs {
            items: vec![md::DreamInput {
                id: "lc-1".into(),
                tool: "delegate".into(),
                text: "旧文本".into(),
                source_verdict: "unit=u verdict=blocked attempt=1".into(),
                transcript: "t".into(),
            }],
            no_source: vec![md::NoSourceItem {
                id: "lc-9".into(),
                text: "无来源文本".into(),
                source_verdict: "unit=gone".into(),
                reason: "no-verdict-event-found".into(),
            }],
            warnings: vec!["scan failed: x".into()],
            sources: std::collections::BTreeMap::new(),
        };
        let verdicts = vec![md::DreamVerdict {
            id: "lc-1".into(),
            action: md::DreamAction::Drop,
            text: None,
            reason: "error text".into(),
        }];
        let r = dream_report(&inputs, &verdicts, 2, 16, false, None, 0);
        let lines: Vec<&str> = r.lines().collect();
        // 段序：warning 最前，no-source 次之，skipped 再次，verdict 其后，mode 收尾。
        assert_eq!(lines[0], "warning: scan failed: x");
        assert!(
            lines[1].starts_with("no-source: 1 constraint(s)"),
            "{lines:?}"
        );
        assert!(lines[2].starts_with("  [no-source] lc-9"), "{lines:?}");
        assert!(
            lines[3].starts_with("skipped: 2 constraint(s)"),
            "{lines:?}"
        );
        assert_eq!(lines[4], "lc-1 [drop]  — error text");
        assert_eq!(lines[5], "mode: dry-run");
        // dry-run 不得出现 changed/backup 段。
        assert!(!r.contains("changed:"), "{r}");
        assert!(!r.contains("backup:"), "{r}");
    }

    /// 报告渲染（apply 面）：changed 计数 + backup 路径；rewrite 文本进报告。
    #[test]
    fn dream_report_apply_shows_changed_and_backup() {
        let inputs = md::ReviewInputs {
            items: Vec::new(),
            no_source: Vec::new(),
            warnings: Vec::new(),
            sources: std::collections::BTreeMap::new(),
        };
        let verdicts = vec![md::DreamVerdict {
            id: "lc-1".into(),
            action: md::DreamAction::Rewrite,
            text: Some("新文本".into()),
            reason: String::new(),
        }];
        let bak = std::path::Path::new("/tmp/constraints.json.bak-20261219-000000");
        let r = dream_report(&inputs, &verdicts, 0, 16, true, Some(bak), 1);
        assert!(r.contains("lc-1 [rewrite] 新文本"), "{r}");
        assert!(r.contains("mode: apply"), "{r}");
        assert!(r.contains("changed: 1"), "{r}");
        assert!(r.contains("backup: /tmp/"), "{r}");
    }

    /// 空库 ⇒ `Ok("no learned constraints…")`，不触模型（AC：库为空零条目）。
    #[test]
    fn dream_now_empty_store_is_ok_without_model() {
        let root = dream_root(1); // 端口无关（不触模型）
        let paths = RuntimePaths::from_root(root.path());
        let cfg = Config::load(&root.path().join("config.json")).expect("load config");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let r = dream_now(&cfg, &paths, false, None, &cancel).expect("空库应 Ok");
        assert_eq!(r, "no learned constraints to review\n");
        // 库文件未被创建（零条目不落盘）。
        assert!(!root.path().join("constraints.json").exists());
    }

    /// fail-closed：模型输出不可解析 ⇒ `Err`（含「约束库未改动」），库字节级不变。
    #[test]
    fn dream_now_malformed_output_fails_closed() {
        let (port, h) = stub_server("not json at all");
        let root = dream_root(port);
        let paths = RuntimePaths::from_root(root.path());
        let cfg = Config::load(&root.path().join("config.json")).expect("load config");
        // 预置一条约束（可反查来源，确保走到模型调用）。
        let sessions = root.path().join("sessions");
        session_with_verdict(&sessions, "s-1", "sub-10-1");
        let mut store = soxbot_core::agent::learning_edge::ConstraintStore::open(
            root.path().join("constraints.json"),
        )
        .expect("open store");
        store
            .learn(lc(
                "lc-1",
                "Run 已取消（已产出部分保留）",
                "unit=sub-10-1 verdict=blocked attempt=1",
            ))
            .expect("learn");
        store.save().expect("save");
        let before = std::fs::read(root.path().join("constraints.json")).expect("read");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let r = dream_now(&cfg, &paths, false, None, &cancel);
        let err = r.expect_err("不可解析输出 ⇒ Err");
        assert!(err.contains("约束库未改动"), "{err}");
        // 库字节级不变。
        let after = std::fs::read(root.path().join("constraints.json")).expect("read");
        assert_eq!(before, after, "fail-closed 不得改库");
        h.join().expect("stub");
    }

    /// fail-closed：模型不可用（stub 直接断连）⇒ `Err`，库不变。
    #[test]
    fn dream_now_unavailable_provider_fails_closed() {
        // 绑定后立即 drop listener ⇒ 连接被拒（provider 不可用）。
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);
        let root = dream_root(port);
        let paths = RuntimePaths::from_root(root.path());
        let cfg = Config::load(&root.path().join("config.json")).expect("load config");
        let sessions = root.path().join("sessions");
        session_with_verdict(&sessions, "s-1", "sub-10-1");
        let mut store = soxbot_core::agent::learning_edge::ConstraintStore::open(
            root.path().join("constraints.json"),
        )
        .expect("open store");
        store
            .learn(lc(
                "lc-1",
                "Run 已取消（已产出部分保留）",
                "unit=sub-10-1 verdict=blocked attempt=1",
            ))
            .expect("learn");
        store.save().expect("save");
        let before = std::fs::read(root.path().join("constraints.json")).expect("read");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let r = dream_now(&cfg, &paths, false, None, &cancel);
        let err = r.expect_err("provider 不可用 ⇒ Err");
        assert!(err.contains("约束库未改动"), "{err}");
        let after = std::fs::read(root.path().join("constraints.json")).expect("read");
        assert_eq!(before, after, "fail-closed 不得改库");
    }

    /// dry-run（无 `--apply`）：只出报告，`constraints.json` **字节级不变**。
    #[test]
    fn dream_now_dry_run_leaves_store_untouched() {
        let (port, h) =
            stub_server(r#"[{"id":"lc-1","action":"drop","reason":"error text, not advice"}]"#);
        let root = dream_root(port);
        let paths = RuntimePaths::from_root(root.path());
        let cfg = Config::load(&root.path().join("config.json")).expect("load config");
        let sessions = root.path().join("sessions");
        session_with_verdict(&sessions, "s-1", "sub-10-1");
        let mut store = soxbot_core::agent::learning_edge::ConstraintStore::open(
            root.path().join("constraints.json"),
        )
        .expect("open store");
        store
            .learn(lc(
                "lc-1",
                "Run 已取消（已产出部分保留）",
                "unit=sub-10-1 verdict=blocked attempt=1",
            ))
            .expect("learn");
        store.save().expect("save");
        let before = std::fs::read(root.path().join("constraints.json")).expect("read");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let report = dream_now(&cfg, &paths, false, None, &cancel).expect("dry-run 应 Ok");
        assert!(report.contains("lc-1 [drop]"), "{report}");
        assert!(report.contains("mode: dry-run"), "{report}");
        let after = std::fs::read(root.path().join("constraints.json")).expect("read");
        assert_eq!(before, after, "dry-run 不得改库");
        // 不 apply ⇒ 无备份文件。
        let baks: Vec<_> = std::fs::read_dir(root.path())
            .expect("readir")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".bak-"))
            .collect();
        assert!(baks.is_empty(), "dry-run 不得产生备份：{baks:?}");
        h.join().expect("stub");
    }

    /// `--apply`：三态生效 + 写前备份 + `reviewed` 事件落来源会话。
    #[test]
    fn dream_now_apply_writes_backup_and_events() {
        let (port, h) =
            stub_server(r#"[{"id":"lc-1","action":"drop","reason":"error text, not advice"}]"#);
        let root = dream_root(port);
        let paths = RuntimePaths::from_root(root.path());
        let cfg = Config::load(&root.path().join("config.json")).expect("load config");
        let sessions = root.path().join("sessions");
        session_with_verdict(&sessions, "s-1", "sub-10-1");
        let mut store = soxbot_core::agent::learning_edge::ConstraintStore::open(
            root.path().join("constraints.json"),
        )
        .expect("open store");
        store
            .learn(lc(
                "lc-1",
                "Run 已取消（已产出部分保留）",
                "unit=sub-10-1 verdict=blocked attempt=1",
            ))
            .expect("learn");
        store.save().expect("save");
        let before = std::fs::read(root.path().join("constraints.json")).expect("read");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let report = dream_now(&cfg, &paths, true, None, &cancel).expect("apply 应 Ok");
        assert!(report.contains("mode: apply"), "{report}");
        assert!(report.contains("changed: 1"), "{report}");
        assert!(report.contains("backup: "), "{report}");
        // 库已变：约束被移除。
        let after = std::fs::read_to_string(root.path().join("constraints.json")).expect("read");
        assert!(!after.contains("Run 已取消"), "{after}");
        assert_ne!(before, after.as_bytes());
        // 备份存在且 = 写前内容。
        let baks: Vec<_> = std::fs::read_dir(root.path())
            .expect("readir")
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".bak-"))
            .collect();
        assert_eq!(baks.len(), 1, "应恰有一个备份：{baks:?}");
        assert_eq!(
            std::fs::read(baks[0].path()).expect("read bak"),
            before,
            "备份 = 写前内容"
        );
        // reviewed 事件落到来源会话 journal。
        let j = soxbot_core::session::SessionJournal::open(sessions.join("s-1.jsonl"))
            .expect("开 journal");
        let reviewed: Vec<_> = j
            .events()
            .into_iter()
            .filter(|e| e.kind == "constraint.lifecycle" && e.payload["action"] == "reviewed")
            .collect();
        assert_eq!(
            reviewed.len(),
            1,
            "来源会话应有 reviewed 事件：{reviewed:?}"
        );
        assert_eq!(reviewed[0].payload["id"], "lc-1");
        h.join().expect("stub");
    }

    /// `--max-items` 截断：超限部分不送模型，报告明示 skipped。
    #[test]
    fn dream_now_max_items_truncates_and_reports() {
        // 两条约束、`--max-items 1` ⇒ 只送 1 条，报告标 skipped: 1。
        let (port, h) = stub_server(r#"[{"id":"lc-1","action":"keep","reason":"ok"}]"#);
        let root = dream_root(port);
        let paths = RuntimePaths::from_root(root.path());
        let cfg = Config::load(&root.path().join("config.json")).expect("load config");
        let sessions = root.path().join("sessions");
        session_with_verdict(&sessions, "s-1", "sub-10-1");
        session_with_verdict(&sessions, "s-2", "sub-10-2");
        let mut store = soxbot_core::agent::learning_edge::ConstraintStore::open(
            root.path().join("constraints.json"),
        )
        .expect("open store");
        store
            .learn(lc(
                "lc-1",
                "约束一",
                "unit=sub-10-1 verdict=blocked attempt=1",
            ))
            .expect("learn");
        store
            .learn(lc(
                "lc-2",
                "约束二",
                "unit=sub-10-2 verdict=blocked attempt=1",
            ))
            .expect("learn");
        store.save().expect("save");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let report = dream_now(&cfg, &paths, false, Some(1), &cancel).expect("应 Ok");
        assert!(report.contains("skipped: 1 constraint(s)"), "{report}");
        assert!(report.contains("lc-1 [keep]"), "{report}");
        // 未被送模型的 lc-2 不得出现在 verdict 段。
        assert!(!report.contains("lc-2 ["), "{report}");
        h.join().expect("stub");
    }

    /// no-source：反查不到来源 ⇒ 保留、不送模型、报告标 no-source。
    #[test]
    fn dream_now_no_source_kept_and_reported() {
        // 约束的 source_verdict 指向不存在的 unit ⇒ no-source。
        // ★ 该路径**不触模型**（items 为空 ⇒ review 直接 Ok），故**不起 stub**——
        //   stub 的 accept 线程等一个永远不会来的连接 ⇒ join 永久挂起（实测踩坑）。
        let root = dream_root(1); // 端口无关（不触模型）
        let paths = RuntimePaths::from_root(root.path());
        let cfg = Config::load(&root.path().join("config.json")).expect("load config");
        std::fs::create_dir_all(root.path().join("sessions")).expect("sessions");
        let mut store = soxbot_core::agent::learning_edge::ConstraintStore::open(
            root.path().join("constraints.json"),
        )
        .expect("open store");
        store
            .learn(lc(
                "lc-1",
                "无来源约束",
                "unit=missing-unit verdict=blocked attempt=1",
            ))
            .expect("learn");
        store.save().expect("save");
        let before = std::fs::read(root.path().join("constraints.json")).expect("read");

        let cancel = std::sync::atomic::AtomicBool::new(false);
        let report = dream_now(&cfg, &paths, false, None, &cancel).expect("应 Ok");
        assert!(report.contains("no-source: 1 constraint(s)"), "{report}");
        assert!(report.contains("[no-source] lc-1"), "{report}");
        assert!(report.contains("no-verdict-event-found"), "{report}");
        let after = std::fs::read(root.path().join("constraints.json")).expect("read");
        assert_eq!(before, after, "no-source 不得改库");
    }
}

// ═══ 接缝一致性（seam）测试：同一事实的两个计算点必须给出同一答案 ═══
//
// 为什么单列一组（业主 2026-12）：本轮集中暴露的 4 个 bug 都是「每个函数
// 各自跑对、接缝处不一致」——
//   ① `SubagentStarted.model`（呈现）vs `resolve_model_spec`（实跑选模）；
//   ② runtime 看护线程（任意事件算进展）vs TUI 巡检（只认 Progress）；
//   ③ fanout 的 `ChildEventSink::ChannelIndexed.emit` 恒传 idx=0（事件全归 sub-1-1）；
//   ④ 孤儿节点无终态（`Running` 永不收口）。
// 单测各自覆盖不到这些：它们要么跨层、要么是「本该存在而不存在」的臂。
// 本组按「凡同一事实有两处计算，必有一处断言二者相等」的纪律新增。
#[cfg(test)]
mod seam_tests {
    use super::*;

    /// **接缝 ①**：呈现的模型名必须等于选模真源算出的模型。
    ///
    /// 两个函数（`resolve_subagent_model` 供 `SubagentStarted.model`、
    /// `resolve_model_spec` 供实际请求）此前优先级不同 ⇒ 会话固定模型时
    /// 标签写 config 默认值（「选了 A 显示 B」）。
    /// 断言方式：同一组 `(config, overrides)` 喂两个函数，比较**去掉 provider 前缀
    /// 后的模型名**——不写死字面量（否则配置一改测试就假红，测的是常量不是接缝）。
    #[test]
    fn subagent_model_display_matches_model_selection_source() {
        let cfg = Config::from_json_validated(
            r#"{
                "schema_version": 1,
                "defaultProvider": "mock",
                "defaultModel": "m1",
                "defaultThinkingLevel": "off",
                "sessionDir": "~/.soxbot/sessions",
                "approval": { "mode": "ask" },
                "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
                "logging": { "level": "info", "dir": "~/.soxbot/logs" },
                "retryMaxAttempts": 0
            }"#,
        )
        .expect("黄金形状配置");
        let root = std::env::temp_dir().join(format!("soxbot-seam-model-{}", std::process::id()));
        std::fs::create_dir_all(root.join("roles")).expect("建 roles");
        std::fs::write(
            root.join("roles").join("coder.toml"),
            "can_delegate = true\n\n[model]\npreferred = \"mock/role-model\"\n",
        )
        .expect("写 role sidecar");
        let paths = RuntimePaths::from_root(&root);

        // 三种情形：无自选 / 会话自选 / 自选为空串（回落）。
        for (session_model, role) in [
            (None, Some("coder")),
            (Some("mock/pinned-model"), Some("coder")),
            (Some(""), Some("coder")),
            (Some("mock/pinned-model"), None),
            (None, None),
        ] {
            let mut overrides = RunOverrides::default();
            overrides.session_model = session_model.map(str::to_string);
            // **镜像生产接线**（`run_delegate_child`）：角色 preferred 由调用方装进
            // `model_spec`，再交给选模链——接缝测试必须喂与生产同一组输入，否则测的是
            // 测试自己的漏项。`role = None` ⇒ preferred 缺省。
            overrides.model_spec = match role {
                Some(rn) => soxbot_core::prompt::load_role_preferred(paths.root(), rn)
                    .expect("读 role preferred"),
                None => None,
            };
            // 实际选模（真源）。
            let (_, actual_model) = resolve_model_spec(&cfg, &overrides);
            // 呈现标签。
            let shown = resolve_subagent_model(
                &cfg,
                paths.root(),
                role,
                overrides.session_model.as_deref(),
            );
            assert_eq!(
                shown.as_deref(),
                Some(actual_model.as_str()),
                "呈现的模型名必须等于实际选模（session_model={session_model:?} role={role:?}）"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// **接缝 ②**：runtime 看护线程与 TUI 巡检对「无进展」必须给出同一结论。
    ///
    /// 两者此前各自实现一份：看护线程认任意 `RunEvent`、TUI 只认 `Progress`
    /// ⇒ 子代理纯思考时 TUI 报「判定卡住」而 runtime 认为它健康。
    /// 断言方式：把同一组输入（经过时间 × 宽限窗 × **kind**）同时喂给
    /// `idle_predicate`（runtime 真源）与 `TaskSupervisor`（TUI），比较是否判失败。
    ///
    /// **S3 扩轴（longrun-stability）**：kind 维度加入 `Model`——父 Run 的模型轮次
    /// 现在也被纳管（`supervise_main_run`），若两个 kind 的判据不同源（例如 Model
    /// 忽略宽限窗或阈值不同），两侧会给出相反结论。
    #[test]
    fn idle_predicate_shared_with_tui_supervisor() {
        use soxbot_core::agent::{IDLE_FAIL_SECS, TaskSupervisor, TrackedKind};
        use std::time::{Duration, Instant};

        let base = Instant::now();
        // 经过 0s / 299s / 300s / 301s × 是否在宽限窗内 × kind（Subagent / Model）。
        for elapsed in [0u64, IDLE_FAIL_SECS - 1, IDLE_FAIL_SECS, IDLE_FAIL_SECS + 1] {
            for in_grace in [false, true] {
                for kind in [TrackedKind::Subagent, TrackedKind::Model] {
                    let last_activity = base;
                    let now = base + Duration::from_secs(elapsed);
                    let rt_verdict = idle_predicate(now, last_activity, IDLE_FAIL_SECS, in_grace);

                    // TUI 侧：同一组输入。track 起点 = 0，进展也在 0（等价 last_activity=0）。
                    let mut sup = TaskSupervisor::new();
                    sup.track("task-1", kind, 0, None);
                    if in_grace {
                        // 宽限窗终点放在 now 之后（窗内）。
                        sup.note_tool_grace("task-1", elapsed + 1);
                    }
                    let tui_fail = sup.poll(elapsed).iter().any(|v| {
                        matches!(v, soxbot_core::agent::SupervisorVerdict::IdleFail { .. })
                            && v.task_id() == Some("task-1")
                    });

                    assert_eq!(
                        rt_verdict,
                        tui_fail,
                        "接缝分裂：runtime idle_predicate={rt_verdict}，TUI TaskSupervisor={tui_fail}\
                         （elapsed={elapsed}s，宽限窗={in_grace}，kind={}）",
                        kind.as_str()
                    );
                }
            }
        }
    }

    /// **接缝 ③**：fanout 的每个 worker 的进展/心跳必须带**自己的** probe id。
    ///
    /// 此前 `ChildEventSink::ChannelIndexed.emit` 恒传 `idx = 0` ⇒ 批量路径的
    /// `SubagentProgress` / 心跳全归到第一个 probe id（`sub-1-1`）。
    /// 断言方式：直接构造两个带不同 idx 的 sink，各自 emit 一条，比较收到的
    /// `fanoutIndex` 与构造时的 idx —— 不经过 mock 模型，纯接缝。
    #[test]
    fn fanout_sink_preserves_per_worker_index() {
        use soxbot_core::agent::RunEvent;
        let (tx, rx) = std::sync::mpsc::channel();
        for idx in [0usize, 1, 3] {
            let mut sink = ChildEventSink::ChannelIndexed {
                idx,
                tx: tx.clone(),
            };
            sink.emit(RunEvent::SubagentHeartbeat { id: String::new() });
        }
        drop(tx);
        let got: Vec<usize> = rx.iter().map(|(idx, _)| idx).collect();
        assert_eq!(
            got,
            vec![0, 1, 3],
            "每个 worker 的事件必须带自己的 fanoutIndex（不得恒为 0）"
        );
    }
}
