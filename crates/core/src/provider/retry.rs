//! 统一重试决策器（ADR-041 Amended；业主裁定 A/B/C/D 2026-11-19）。
//!
//! # 设计（单点判定）
//!
//! 四处调用面（主环 send / 主环流中途 / advisor+council / classifier）的
//! 「错误来了走哪条路径」只在本模块判定，调用面只消费 [`RetryEffect`]。
//! 原有守卫**原样保留**（ADR-041 既有裁决，不放宽）：
//!
//! - **零交付守卫**（AC-7b + #166 放宽）：已收有效载荷/半截工具调用 ⇒ 调用侧
//!   本来就不进决策器（守卫在调用面先行短路），决策器输入含 `got_payload`
//!   仅为防御性双保险；
//! - **禁静默**：重试必发 `Retrying` 事件（调用侧职责，不在本模块）。
//!
//! # 决策表（业主口径 + 工程修正）
//!
//! | 错误 | 决策 |
//! |---|---|
//! | 400/413 | `Fail(Diagnose)`——重发必败；诊断交付（请求过大给 `/compact` 建议） |
//! | 401/403 | `Pause(Credential)`——凭据被拒重发必败；暂停 + 告知重配 |
//! | 402 / 429-余额类 | `Pause(InsufficientBalance)`——暂停 + 告知充值 |
//! | 429-限流 | `Retry`（优先 `Retry-After`，封顶 120s） |
//! | 5xx / Network / 首字·空闲超时 / 坏载荷 / 空响应 | `Retry`（退避序列） |
//! | T_total 超时 / SSE 协议 / Config / Capability | `Fail`（确定性，重发无意义） |
//!
//! 429 方言 fail-safe（R1）：余额类认不出 ⇒ 回落「限流」走 Retry——**宁可多试，
//! 不可误停**。关键词表见 [`BALANCE_BODY_KEYS`]。

use std::time::Duration;

use super::error::{ProviderError, TimeoutPhase};

/// 重试上限缺省值（业主裁定 C：10 次预算，对齐 pi）。
pub const DEFAULT_MAX_ATTEMPTS: u32 = 10;

/// `Retry-After` 封顶（秒）：服务端节拍不可信时的护栏（R3）。
const RETRY_AFTER_CAP_SECS: u64 = 120;

/// 退避序列 X（业主裁定 B）：`1,2,4,8,16,32,60,60,60,60`——指数增长、60s 封顶；
/// 10 次总等待 ≈ 5.2 分钟。**单一真源**（#152 同判例：一行可改）。
///
/// ★ 调用面按 `attempts_used` **索引切片**而非硬编码长度：测试注入 3 元素
///   零退避切片时上限自动钳制（`effective_max_attempts`），生产行为不变。
pub const RETRY_BACKOFF: [Duration; 10] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
    Duration::from_secs(32),
    Duration::from_secs(60),
    Duration::from_secs(60),
    Duration::from_secs(60),
    Duration::from_secs(60),
];

/// 429 余额类 body 关键词表（跨 provider 方言；ASCII 全小写匹配——调用侧先把
/// excerpt 转小写）。命中 ⇒ `Pause(InsufficientBalance)`（余额不足重试无意义）。
///
/// 判序在限流词**之前**（`insufficient_quota` 同时含 "quota"——余额类优先，
/// 与 OpenAI 语义对齐：`insufficient_quota` = 配额/余额耗尽需充值）。
pub const BALANCE_BODY_KEYS: [&str; 12] = [
    "insufficient_quota",
    "quota_exceeded", // 部分渠道余额耗尽用词（与 rate_limit 区分靠判序）
    "billing",
    "balance",
    "insufficient_credit",
    "credit_balance",
    "payment_required",
    "exceeded your current quota",
    // 中文方言（\u 转义：i18n 棘轮只放行文案表内的 CJK 字面量，见 Epic #169 §4.2）。
    "\u{6b20}\u{8d39}",                 // 欠费
    "\u{4f59}\u{989d}\u{4e0d}\u{8db3}", // 余额不足
    "\u{8d26}\u{6237}\u{4f59}\u{989d}", // 账户余额
    "\u{5145}\u{503c}",                 // 充值
];

/// 429 限流类 body 关键词表（命中 ⇒ Retry）。
pub const RATE_LIMIT_BODY_KEYS: [&str; 8] = [
    "rate limit",
    "rate_limit",
    "ratelimit",
    "too many requests",
    "requests per",
    "tokens per",
    // 中文方言（\u 转义：同上）。
    "\u{901f}\u{7387}\u{9650}\u{5236}",                 // 速率限制
    "\u{8bf7}\u{6c42}\u{8fc7}\u{4e8e}\u{9891}\u{7e41}", // 请求过于频繁
];

/// 暂停原因（终局，但**用户可行动**——与 Failed 的区别：不是程序/请求的错）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseKind {
    /// 余额/配额耗尽——重试无意义，充值后继续。
    InsufficientBalance,
    /// 凭据被拒（401/403）——重配 key 后继续。
    Credential,
}

/// 决策效果（调用面按变体分流）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RetryEffect {
    /// 退避 `delay` 后原样重发（零交付守卫由调用侧前置保证）。
    Retry { delay: Duration },
    /// 终局暂停：原因明确、用户可行动（余额/凭据）。
    Pause { kind: PauseKind },
    /// 终局失败：确定性错误（400 诊断 / T_total / 协议 / 配置）。
    Fail,
}

/// 重试策略（单一真源；`AgentLoop` 持有，四处调用面共用）。
#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    /// 重试次数上限（不含首次请求；`0` = 关闭自动重试——与 `timeoutTotalSecs=0`
    /// 关看门狗同款语义）。配置键 `retryMaxAttempts`，缺省 10。
    pub max_attempts: u32,
    /// 退避序列（[`RETRY_BACKOFF`]；测试可注入短序列）。
    pub backoff: &'static [Duration],
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            backoff: &RETRY_BACKOFF,
        }
    }
}

impl RetryPolicy {
    /// 生效上限：配置值与退避序列长度取小——测试注入 3 元素序列时自动钳回 3，
    /// 既有测试（请求计数 == 4）零改动；生产 10 元素序列 ⇒ 上限 10。
    #[must_use]
    pub fn effective_max_attempts(&self) -> u32 {
        self.max_attempts.min(self.backoff.len() as u32)
    }

    /// **单点判定**：错误来了走哪条路径。
    ///
    /// - `attempts_used`：本逻辑请求已发生的重试次数（不含首次）；
    /// - `got_payload`：本轮已收有效载荷（调用侧守卫的防御性复述——true 时
    ///   恒 `Fail`，不重发：AC-7b）。
    #[must_use]
    pub fn decide(
        &self,
        err: &ProviderError,
        attempts_used: u32,
        got_payload: bool,
    ) -> RetryEffect {
        // 防御性双保险：已收载荷不重发（调用侧守卫已先行短路，此处兜底）。
        if got_payload {
            return RetryEffect::Fail;
        }
        // 预算检查不在此处前置——见下方两个 Retry 出口处的说明。
        match err {
            // ── 暂停类（用户可行动；重试无意义）──
            // 余额/配额耗尽：429 body 命中余额词，或显式 402。
            ProviderError::Api { status: 402, .. } => RetryEffect::Pause {
                kind: PauseKind::InsufficientBalance,
            },
            ProviderError::Api {
                status: 429,
                url: _,
                body_excerpt,
                retry_after,
            } => self.decide_429(body_excerpt, *retry_after, attempts_used),
            // 401/403 凭据被拒：重发必败（工程修正——业主原话把 401/403 归入
            // 「退避后重试」，方案讨论 D 已裁定归 Pause）。
            ProviderError::Api {
                status: 401 | 403, ..
            } => RetryEffect::Pause {
                kind: PauseKind::Credential,
            },
            // ── 确定性失败（重发必败/无意义）──
            // 400/413：请求本身有错。不盲重试（同请求重发得同错误）；诊断交付。
            // 其余 4xx（404/405/422 等）：同样确定性，fail-loud。
            ProviderError::Api {
                status: 400..=499, ..
            } => RetryEffect::Fail,
            // T_total：剩余预算不足，退避也到不了点（#152 §6.5 既有裁决）。
            ProviderError::Timeout {
                phase: TimeoutPhase::Total,
                ..
            } => RetryEffect::Fail,
            // ── 流内 error 对象（S1）──
            // 词表归类的结果直接映射到既有三条路径（不新造第四条）：
            // 瞬时/限流 ⇒ 退避重发；凭据/余额 ⇒ 暂停（用户可行动）；词表外 ⇒ Fail（不猜）。
            ProviderError::StreamError { kind, .. } => match kind {
                crate::provider::error::StreamErrorKind::Credential => RetryEffect::Pause {
                    kind: PauseKind::Credential,
                },
                crate::provider::error::StreamErrorKind::InsufficientBalance => {
                    RetryEffect::Pause {
                        kind: PauseKind::InsufficientBalance,
                    }
                }
                crate::provider::error::StreamErrorKind::Transient
                | crate::provider::error::StreamErrorKind::RateLimit => {
                    if attempts_used >= self.effective_max_attempts() {
                        return RetryEffect::Fail;
                    }
                    let idx = attempts_used as usize;
                    let delay = self
                        .backoff
                        .get(idx)
                        .copied()
                        .unwrap_or(Duration::from_secs(60));
                    RetryEffect::Retry { delay }
                }
                crate::provider::error::StreamErrorKind::Unknown => RetryEffect::Fail,
            },
            // SSE 协议 / 配置 / 凭据引用 / keychain / 能力：重试无意义。
            //
            // ★ `ModelMismatch`（S7 / ADR-096）：同一端点再发一次仍会回同一个错模型
            //   —— 重试只会白烧 10 次退避（实测 303 秒）。**S9 补**：S7 只把它写进了
            //   `ProviderError::is_retryable()`（那里返回 false），但生产路径走的是本
            //   决策表，而它当时落进 `_ => Retry` 兜底 ⇒ 两处对同一事实给了不同答案。
            //   接缝测试 `seam_is_retryable_agrees_with_decide` 钉住这两处必须一致。
            ProviderError::Sse { .. }
            | ProviderError::Cancelled
            | ProviderError::Config { .. }
            | ProviderError::ModelMismatch { .. }
            | ProviderError::CredentialRefused { .. }
            | ProviderError::EnvVarMissing { .. }
            | ProviderError::Keychain { .. }
            | ProviderError::Capability { .. } => RetryEffect::Fail,
            // ── 瞬时类：退避重发 ──
            // Network / 首字·空闲超时 / 坏载荷 / 空响应 / 5xx。
            //
            // ★ 预算耗尽（含 0 = 关闭重试）**只在真正的 Retry 出口检查**（本分支、
            //   StreamError 瞬时分支、`decide_429` 限流分支）。判定顺序为「先定性、
            //   后看预算」：401/403/402/余额 429 是终局判定而非重试，若预算检查前置，
            //   `retryMaxAttempts=0` 会把「凭据暂停」降级为确定性 Fail，用户拿不到
            //   API key 行动指引（ADR-041 §5 修订，见 ADR-102）。
            _ => {
                if attempts_used >= self.effective_max_attempts() {
                    return RetryEffect::Fail;
                }
                let idx = attempts_used as usize;
                let delay = self
                    .backoff
                    .get(idx)
                    .copied()
                    .unwrap_or(Duration::from_secs(60));
                RetryEffect::Retry { delay }
            }
        }
    }

    /// 429 细分：余额类 ⇒ Pause；限流类 ⇒ Retry（尊重 `Retry-After`，封顶 120s）；
    /// 方言认不出 ⇒ 回落 Retry（R1 fail-safe：宁可多试，不可误停）。
    #[must_use]
    fn decide_429(
        &self,
        body_excerpt: &str,
        retry_after: Option<u64>,
        attempts_used: u32,
    ) -> RetryEffect {
        let body = body_excerpt.to_lowercase();
        // 判序：余额词优先（`insufficient_quota` 含 "quota"，必须先于限流词判定）。
        if BALANCE_BODY_KEYS.iter().any(|k| body.contains(k)) {
            return RetryEffect::Pause {
                kind: PauseKind::InsufficientBalance,
            };
        }
        let _ = RATE_LIMIT_BODY_KEYS; // 限流词仅作文档锚点；未命中余额 ⇒ 默认限流
        if attempts_used >= self.effective_max_attempts() {
            return RetryEffect::Fail;
        }
        let delay = match retry_after {
            Some(secs) => Duration::from_secs(secs.min(RETRY_AFTER_CAP_SECS)),
            None => self
                .backoff
                .get(attempts_used as usize)
                .copied()
                .unwrap_or(Duration::from_secs(60)),
        };
        RetryEffect::Retry { delay }
    }
}

/// 400/413 诊断交付（不重发）：解析 body 给出可行动建议。
///
/// 返回追加在错误文案后的诊断行（i18n 三语；调用侧负责拼装与呈现）。
#[must_use]
pub fn diagnose_request_error(lang: crate::i18n::Lang, body_excerpt: &str) -> Option<String> {
    let body = body_excerpt.to_lowercase();
    let oversize = body.contains("request_too_large")
        || body.contains("request too large")
        || body.contains("payload too large")
        || body.contains("maximum request size")
        || body.contains("context_length_exceeded")
        || body.contains("maximum context length");
    let key = if oversize {
        crate::i18n::Key::AgDiagOversize
    } else {
        crate::i18n::Key::AgDiagBadRequest
    };
    Some(key.get(lang).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(status: u16, body: &str, retry_after: Option<u64>) -> ProviderError {
        ProviderError::Api {
            status,
            url: "u".into(),
            body_excerpt: body.into(),
            retry_after,
        }
    }

    fn policy() -> RetryPolicy {
        RetryPolicy::default()
    }

    /// **S9 接缝对拍（AGENTS.md §7）**：同一输入下，`ProviderError::is_retryable()`
    /// 与 `RetryPolicy::decide()` 必须给出**一致**的可重试结论。
    ///
    /// # 为什么需要这条
    ///
    /// S7 把 `ModelMismatch` 写进了 `is_retryable()`（返回 false），但生产路径走的是
    /// `decide()` —— 它当时落进 `_ => Retry` 兜底 ⇒ **同一事实两处答案相反**：
    /// 单测在 `is_retryable` 那边绿，实跑却退避重试 10 次（实测 303 秒）。
    /// 两处各自「正确」，接缝处互相抬杠 —— 正是本仓那条判例要防的形态。
    #[test]
    fn seam_is_retryable_agrees_with_decide() {
        let p = policy();
        let cases: Vec<(&str, ProviderError)> = vec![
            (
                "model-mismatch",
                ProviderError::ModelMismatch {
                    expected: "gpt-4o".into(),
                    got: "gpt-3.5".into(),
                },
            ),
            (
                "sse",
                ProviderError::Sse {
                    api: crate::provider::error::SseApi::OpenAi,
                    detail: "bad frame".into(),
                },
            ),
            (
                "network",
                ProviderError::Network {
                    url: "u".into(),
                    detail: crate::provider::error::NetworkDetail::Transport("eof".into()),
                },
            ),
            (
                "empty-response",
                ProviderError::EmptyResponse { url: "u".into() },
            ),
            ("api-429", api(429, "rate limit", None)),
            ("api-500", api(500, "server error", None)),
            ("api-400", api(400, "bad request", None)),
            (
                "stream-transient",
                ProviderError::StreamError {
                    api: crate::provider::error::SseApi::OpenAi,
                    kind: crate::provider::error::StreamErrorKind::Transient,
                    detail: "upstream_error".into(),
                },
            ),
            (
                "stream-unknown",
                ProviderError::StreamError {
                    api: crate::provider::error::SseApi::OpenAi,
                    kind: crate::provider::error::StreamErrorKind::Unknown,
                    detail: "weird".into(),
                },
            ),
        ];
        for (name, e) in cases {
            let by_flag = e.is_retryable();
            // decide 的三态里，只有 Retry 算「可重试」（Pause/Fail 都不是重发）。
            let by_table = matches!(p.decide(&e, 0, false), RetryEffect::Retry { .. });
            assert_eq!(
                by_flag, by_table,
                "{name}：is_retryable={by_flag} 与 decide={by_table} 必须一致"
            );
        }
    }

    /// StreamError::Unknown ⇒ Fail（词表外不猜；与 seam 对拍的另一侧）。
    #[test]
    fn stream_unknown_fails_without_retry() {
        let p = policy();
        let err = ProviderError::StreamError {
            api: crate::provider::error::SseApi::OpenAi,
            kind: crate::provider::error::StreamErrorKind::Unknown,
            detail: "unrecognized stream error".into(),
        };
        assert!(!err.is_retryable());
        assert_eq!(p.decide(&err, 0, false), RetryEffect::Fail);
    }

    /// **ADR-119**：流内瞬时/限流类在**预算耗尽**后必须 Fail（不是无限 Retry）。
    ///
    /// 这是 `StreamError` 分支里唯一没被覆盖的那条路：`attempts_used >= max_attempts`
    /// ⇒ Fail。判据对 Transient 与 RateLimit 两类各跑一遍（它们共用同一出口）。
    #[test]
    fn stream_transient_and_rate_limit_fail_when_budget_exhausted() {
        let p = policy();
        let used = p.effective_max_attempts();
        for kind in [
            crate::provider::error::StreamErrorKind::Transient,
            crate::provider::error::StreamErrorKind::RateLimit,
        ] {
            let err = ProviderError::StreamError {
                api: crate::provider::error::SseApi::OpenAi,
                kind,
                detail: "upstream busy".into(),
            };
            // 预算未耗尽 ⇒ 仍 Retry（同一条出口的另一侧，防「恒 Fail」假绿）。
            assert!(
                matches!(p.decide(&err, 0, false), RetryEffect::Retry { .. }),
                "{kind:?} 未耗尽预算时应 Retry"
            );
            // 预算耗尽 ⇒ Fail（不再退避）。
            assert_eq!(
                p.decide(&err, used, false),
                RetryEffect::Fail,
                "{kind:?} 预算耗尽后必须 Fail"
            );
        }
    }

    /// 400/413 ⇒ Fail（诊断交付，不重发）。
    #[test]
    fn bad_request_fails_with_diagnosis() {
        let p = policy();
        assert_eq!(
            p.decide(&api(400, "invalid body", None), 0, false),
            RetryEffect::Fail
        );
        assert_eq!(
            p.decide(&api(413, "payload too large", None), 0, false),
            RetryEffect::Fail
        );
    }

    /// 401/403 ⇒ Pause(Credential)；402 ⇒ Pause(Balance)。
    #[test]
    fn auth_and_billing_pause() {
        let p = policy();
        assert_eq!(
            p.decide(&api(401, "unauthorized", None), 0, false),
            RetryEffect::Pause {
                kind: PauseKind::Credential
            }
        );
        assert_eq!(
            p.decide(&api(403, "forbidden", None), 0, false),
            RetryEffect::Pause {
                kind: PauseKind::Credential
            }
        );
        assert_eq!(
            p.decide(&api(402, "payment", None), 0, false),
            RetryEffect::Pause {
                kind: PauseKind::InsufficientBalance
            }
        );
    }

    /// 429 余额类（多方言）⇒ Pause(Balance)；限流类与未知方言 ⇒ Retry。
    #[test]
    fn rate_limit_subclassification() {
        let p = policy();
        // 余额类（判序：insufficient_quota 含 quota，必须优先于限流回落）。
        for body in [
            "insufficient_quota: You exceeded your current quota",
            "billing_hard_limit_reached",
            "账户余额不足，请充值",
        ] {
            assert_eq!(
                p.decide(&api(429, body, None), 0, false),
                RetryEffect::Pause {
                    kind: PauseKind::InsufficientBalance
                },
                "余额类应暂停：{body}"
            );
        }
        // 限流类与未知方言 ⇒ Retry（fail-safe 宁可多试）。
        for body in ["rate limit exceeded, retry after 3s", "服务器繁忙"] {
            assert!(
                matches!(
                    p.decide(&api(429, body, None), 0, false),
                    RetryEffect::Retry { .. }
                ),
                "限流类应重试：{body}"
            );
        }
    }

    /// Retry-After 封顶 120s。
    #[test]
    fn retry_after_capped() {
        let p = policy();
        match p.decide(&api(429, "rate limit", Some(9999)), 0, false) {
            RetryEffect::Retry { delay } => {
                assert_eq!(delay, Duration::from_secs(120));
            }
            other => panic!("应 Retry，得到 {other:?}"),
        }
    }

    /// 5xx/Network/超时（非 T_total）⇒ Retry；预算耗尽与 got_payload ⇒ Fail。
    #[test]
    fn transient_and_budget() {
        let p = policy();
        assert!(matches!(
            p.decide(&api(503, "", None), 0, false),
            RetryEffect::Retry { .. }
        ));
        // 预算耗尽：attempts_used == effective_max_attempts ⇒ Fail。
        let used = p.effective_max_attempts();
        assert_eq!(
            p.decide(&api(503, "", None), used, false),
            RetryEffect::Fail
        );
        // max_attempts=0 ⇒ 关闭重试（同 timeoutTotalSecs=0 语义风格）。
        let off = RetryPolicy {
            max_attempts: 0,
            ..policy()
        };
        assert_eq!(off.decide(&api(503, "", None), 0, false), RetryEffect::Fail);
        // 已收载荷 ⇒ 恒 Fail（AC-7b 防御性兜底）。
        assert_eq!(p.decide(&api(503, "", None), 0, true), RetryEffect::Fail);
    }

    /// 生效上限钳制：3 元素测试序列 ⇒ 上限 3（既有测试零改动）。
    #[test]
    fn effective_max_clamped_to_backoff_len() {
        let short = RetryPolicy {
            backoff: &[Duration::ZERO, Duration::ZERO, Duration::ZERO],
            ..policy()
        };
        assert_eq!(short.effective_max_attempts(), 3);
        assert_eq!(policy().effective_max_attempts(), 10);
    }

    /// **ADR-102**：预算只约束 Retry 类；401/403/402/余额 429 是终局判定，
    /// 不受 `max_attempts=0` 或预算耗尽影响——否则用户拿不到凭据/余额的行动指引。
    #[test]
    fn budget_never_masks_pause() {
        let off = RetryPolicy {
            max_attempts: 0,
            ..policy()
        };
        let used = policy().effective_max_attempts();
        for (err, kind) in [
            (api(401, "", None), PauseKind::Credential),
            (api(403, "", None), PauseKind::Credential),
            (api(402, "", None), PauseKind::InsufficientBalance),
            (
                api(429, "insufficient_quota", None),
                PauseKind::InsufficientBalance,
            ),
        ] {
            assert_eq!(off.decide(&err, 0, false), RetryEffect::Pause { kind });
            assert_eq!(policy().decide(&err, used, false), RetryEffect::Pause { kind });
        }
        // 对照：同为 429 的限流类仍受预算约束。
        assert_eq!(off.decide(&api(429, "rate limit", None), 0, false), RetryEffect::Fail);
        // 已收载荷的防御兜底优先级不变。
        assert_eq!(off.decide(&api(401, "", None), 0, true), RetryEffect::Fail);
    }
}
