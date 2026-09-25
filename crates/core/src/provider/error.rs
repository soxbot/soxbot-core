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
        }
    }
}

impl std::error::Error for ProviderError {}
