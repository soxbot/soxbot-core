//! `ProviderError`：全部可操作文案（Issue #77；红线 R13 明文拒绝 fail-closed）。

use std::path::PathBuf;

/// Provider 层错误。
#[derive(Debug)]
pub enum ProviderError {
    /// models.json 结构/字段问题（解析失败、缺必填、未知 api/provider/model）。
    Config { what: String, path: PathBuf },
    /// **红线 R13**：apiKey 不是 `$ENV_VAR` 引用（疑似明文）——加载即拒绝。
    CredentialRefused { path: PathBuf, detail: String },
    /// `$ENV` 引用的变量不存在。
    EnvVarMissing { var: String, provider: String },
    /// keychain 存储不可用（#101-T3 fail-loud：锁定/权限/IO——不静默降级）。
    Keychain { detail: String },
    /// 阻断性能力校验失败（maxTokens / contextWindow 超限；不静默截断）。
    Capability { model: String, detail: String },
    /// 连接/传输失败。
    Network { url: String, detail: String },
    /// 远端返回非 2xx（含状态码与响应体摘要）。
    Api {
        status: u16,
        url: String,
        body_excerpt: String,
    },
    /// SSE 流解析失败（坏 JSON / 非法事件）。
    Sse { detail: String },
    /// 流活性看门狗判定超时（Issue #152 §6.2；`phase` 指明卡在哪个预算）。
    Timeout {
        phase: TimeoutPhase,
        elapsed: std::time::Duration,
    },
    /// 流载荷无效（#152 §6.4 R1-R3 命中；`head_excerpt` ≤300B UTF-8 安全截断）。
    InvalidPayload { url: String, head_excerpt: String },
    /// 流在未交付任何有效载荷前结束（#152 §6.4：EOF 且零有效）。
    EmptyResponse { url: String },
}

impl ProviderError {
    /// §6.5 重试分类（**纯分类，不负责重试本身**——调用方还须满足
    /// 「本轮有效载荷数为 0 且零工具副作用」前提，见 `agent/run.rs`）：
    ///
    /// - **可重试**：连接失败 / TLS / EOF（= `Network`）/ `T_first_byte` / `T_idle` /
    ///   429 / 5xx / `InvalidPayload` / `EmptyResponse`；
    /// - **不可重试**：`T_total`（剩余预算不足，退避也到不了点）/ `4xx`（非 429）/
    ///   内容策略拒绝 / 协议错误 / 已取消（不在本函数范围）。
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            // 连接失败 / TLS / EOF —— 连接未建立或裸断，零副作用。
            ProviderError::Network { .. }
            // T_first_byte / T_idle：预算到点但零交付（T_total 在调用侧排除）。
            | ProviderError::Timeout { phase: super::error::TimeoutPhase::FirstByte, .. }
            | ProviderError::Timeout { phase: super::error::TimeoutPhase::Idle, .. }
            // 坏载荷 / 空体：零有效交付（前提是本轮零有效载荷，调用侧保证）。
            | ProviderError::InvalidPayload { .. }
            | ProviderError::EmptyResponse { .. } => true,
            ProviderError::Timeout { phase: super::error::TimeoutPhase::Total, .. } => false,
            ProviderError::Api { status, .. } => *status == 429 || *status >= 500,
            // 配置/凭据/能力/SSE 协议错误：重试无意义（fail-loud）。
            ProviderError::Config { .. }
            | ProviderError::CredentialRefused { .. }
            | ProviderError::EnvVarMissing { .. }
            | ProviderError::Keychain { .. }
            | ProviderError::Capability { .. }
            | ProviderError::Sse { .. } => false,
        }
    }
}

/// 超时预算阶段（#152 §6.2/§6.7）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeoutPhase {
    /// `T_first_byte`：请求已发出但迟迟没有首字节（缺省 30s）。
    FirstByte,
    /// `T_idle`：流已开但迟迟没有下一个有效载荷（缺省 60s）。
    Idle,
    /// `T_total`：整轮流累计超总预算（缺省 300s；config 覆盖）。
    Total,
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProviderError::Config { what, path } => {
                write!(f, "模型配置无效（{}）：{what}", path.display())
            }
            ProviderError::CredentialRefused { path, detail } => write!(
                f,
                "凭据被拒绝（红线 R13）：{}：{detail}——apiKey 必须写 $ENV_VAR 引用，禁止明文",
                path.display()
            ),
            ProviderError::EnvVarMissing { var, provider } => write!(
                f,
                "环境变量 {var} 未设置（provider「{provider}」的 apiKey 引用它）——请先 export 或改用其他 provider"
            ),
            ProviderError::Keychain { detail } => {
                write!(f, "keychain 不可用（fail-loud）：{detail}")
            }
            ProviderError::Capability { model, detail } => {
                write!(f, "能力校验不通过（模型「{model}」）：{detail}")
            }
            ProviderError::Network { url, detail } => {
                write!(
                    f,
                    "网络请求失败（{url}）：{detail}——本地模型请确认 server 已启动"
                )
            }
            ProviderError::Api {
                status,
                url,
                body_excerpt,
            } => write!(f, "远端返回 HTTP {status}（{url}）：{body_excerpt}"),
            ProviderError::Sse { detail } => write!(f, "流式响应解析失败：{detail}"),
            ProviderError::Timeout { phase, elapsed } => write!(
                f,
                "{}——建议：本地模型确认 server 活着 / 云端确认网络与代理，或调大对应超时预算（0 关闭）",
                match phase {
                    TimeoutPhase::FirstByte =>
                        format!("首字节超时：{elapsed:?} 内未收到响应首字节（T_first_byte）"),
                    TimeoutPhase::Idle =>
                        format!("流空闲超时：{elapsed:?} 内没有下一个有效载荷（T_idle）"),
                    TimeoutPhase::Total =>
                        format!("整轮超时：流累计 {elapsed:?} 超总预算（T_total）"),
                }
            ),
            ProviderError::InvalidPayload { url, head_excerpt } => write!(
                f,
                "流载荷无效，已中止（{url}）：{head_excerpt}——建议：确认 provider/api 与 models.json 匹配；摘要见运行契约输出"
            ),
            ProviderError::EmptyResponse { url } => write!(
                f,
                "流式响应在交付任何有效内容前就结束了（{url}）——建议：本地模型查 server 日志；云端查配额/计费/内容过滤"
            ),
        }
    }
}

impl std::error::Error for ProviderError {}

/// 载荷摘要截断：**≤`max_bytes`（含省略号）**，不切坏 UTF-8 字符边界（#152 §6.7）。
///
/// - 未超限 ⇒ 原文（不加省略号）；
/// - 超限 ⇒ 在 `max_bytes - "…".len()` 内回退到字符边界，尾部加 `…`。
pub(crate) fn truncate_utf8_head(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let ellipsis = '…'.len_utf8();
    let Some(limit) = max_bytes.checked_sub(ellipsis) else {
        return String::new();
    };
    let mut end = limit;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 摘要 ≤300B：ASCII 超长截断 + 省略号；未超限不加省略号。
    #[test]
    fn tc_ac6_1_truncation_ascii() {
        let long = "a".repeat(1000);
        let cut = truncate_utf8_head(&long, 300);
        assert_eq!(cut.len(), 300);
        assert!(cut.ends_with('…'));
        let short = "abc";
        assert_eq!(truncate_utf8_head(short, 300), "abc");
        assert!(!truncate_utf8_head(short, 300).contains('…'));
    }

    /// UTF-8 安全：不切坏多字节字符；结果仍是合法 `&str`（构造成功即证）。
    #[test]
    fn tc_ac6_2_truncation_utf8_safe() {
        let s = "汉".repeat(200); // 每字 3B
        let cut = truncate_utf8_head(&s, 300);
        assert!(cut.len() <= 300);
        assert!(cut.ends_with('…'));
        // 300 - 1 = 299 不是字符边界 ⇒ 回退到 297（99 字 + 省略号 3B）。
        assert_eq!(cut.chars().count(), 100);
        // 恰好压边界：limit 恰为 3 的倍数时全长保留，省略号不挤掉字符。
        let cut2 = truncate_utf8_head(&s, 301);
        assert_eq!(cut2.len(), 300); // 99 字（297B）+ 省略号（3B）
    }

    /// max_bytes 极小（< 省略号字节数）⇒ 空串，不 panic。
    #[test]
    fn tc_ac6_3_truncation_tiny() {
        assert_eq!(truncate_utf8_head("hello", 1), "");
        assert_eq!(truncate_utf8_head("hello", 0), "");
    }

    /// 三个超时阶段的可操作文案（含阶段名 + 建议）。
    #[test]
    fn tc_ac6_4_timeout_display_actionable() {
        for (phase, marker) in [
            (TimeoutPhase::FirstByte, "首字节"),
            (TimeoutPhase::Idle, "空闲"),
            (TimeoutPhase::Total, "整轮"),
        ] {
            let e = ProviderError::Timeout {
                phase,
                elapsed: std::time::Duration::from_secs(60),
            };
            let t = e.to_string();
            assert!(t.contains(marker), "{phase:?} ⇒ {t}");
            assert!(t.contains("建议"), "{phase:?} ⇒ {t}");
        }
    }

    /// InvalidPayload / EmptyResponse 文案含 url；InvalidPayload 含摘要。
    #[test]
    fn tc_ac6_5_payload_error_display() {
        let e = ProviderError::InvalidPayload {
            url: "http://127.0.0.1:8080".into(),
            head_excerpt: "<html>…".into(),
        };
        let t = e.to_string();
        assert!(t.contains("127.0.0.1:8080") && t.contains("<html>"));
        let e2 = ProviderError::EmptyResponse {
            url: "http://x".into(),
        };
        assert!(e2.to_string().contains("http://x"));
    }
}
