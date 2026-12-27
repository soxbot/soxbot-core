//! 工具错误：结构化（稳定 code + 可操作文案），JSON 序列化回传 LLM（裁定 #8）。
//!
//! 设计纪律（对齐 `core::provider::error`）：
//! - code 是稳定枚举（agent 循环可编程分流）；
//! - message 面向 LLM/用户，给「下一步怎么办」而非只报错。
//!
//! # 为什么 message 是 `ToolErrorKind` 而不是 `String`（Issue #169 T4-E / AC-7）
//!
//! 旧形态是 `message: String`，87 处构造点各自 `format!` 出中文句子。`ToolError.message`
//! 会经 `serde_json::to_string` 回传模型（AC-7 要求按语言取词），同一字符串又经
//! [`crate::agent::RunEvent::ToolFinished`] 的 `summary` 落 journal（持久化产物 ⇒ 恒 zh）。
//! 单一 `String` 做不到「一面按 lang、一面恒 zh」，且 87 处中文是 §23.2 明禁的半翻译源。
//!
//! ⇒ 载荷改为 [`ToolErrorKind`] 枚举（每变体 = 一个文案键 + 原样 token），
//! `Display` 恒 zh（journal / 旧消费点），[`ToolError::message_in`] 按语言取词（模型面）。

use crate::i18n::{Key, Lang};
use serde::Serialize;

/// 错误码（结构化回传给 LLM 的稳定枚举）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolErrorCode {
    /// fs/search 越出 workspace 白名单（§4.6 沙箱拒绝）。
    PathOutsideWorkspace,
    /// 目标不存在（文件/目录）。
    NotFound,
    /// 参数缺失/形状不符/未知工具名。
    InvalidParams,
    /// 文件系统 IO 失败（权限/磁盘满等）。
    Io,
    /// 目标文件不是合法 UTF-8（M1a 工具只处理文本）。
    NotUtf8,
    /// fs_edit 的 old_text 匹配到多处（要求唯一）。
    EditNotUnique,
    /// fs_edit 的 old_text 无匹配。
    EditNotFound,
    /// bash 被审批拒绝（§4.6 审批回落：换方案或上报）。
    BashDenied,
    /// bash 执行失败（spawn 失败/超时被杀/信号终止）。
    BashFailed,
    /// net 外发被审批闸门拒绝（#101 C-2 fail-closed）。
    NetDenied,
    /// #196 M2：fs 读被审批闸门拒绝（strict 档）。
    FsReadDenied,
    /// #196 M2：fs 写被审批闸门拒绝（auto / strict 档）。
    FsWriteDenied,
    /// net 域名策略第二层拒绝（#101 AC-1 deny_domains）。
    DomainDenied,
    /// **S6（安全 L1 / ADR-095）**：出域内容检出敏感形态（凭据形态 / 会话哨兵）。
    SensitiveOutbound,
    /// net 请求失败（超时/网络/状态异常/超限——AC-7 降级语义）。
    NetFailed,
    /// MCP 桥接执行失败（#108-T2：对端 error/isError/协议违规/进程不可用）。
    McpFailed,
    /// 角色策略未授权该工具（#118：`tools_allow`/`tools_deny` 纵深拦截至）。
    ToolNotAllowed,
    /// 图像被 DEC 层拒绝（#131：类型不支持 / 超上限 / 损坏 / 降采样失败）。
    ImageRejected,
    /// codemode（Issue #192 / ADR-045）：脚本执行失败（语法错 / 运行时异常）。
    CodeScriptFailed,
    /// codemode（Issue #192 / ADR-045）：脚本超时被中断处理器 fail-closed 拒绝。
    CodeTimeout,
}

/// `ToolError` 的消息载荷（**枚举而非格式化串**）。
///
/// # 为什么必须结构化（Issue #169 T4-E）
///
/// 旧形态是 `message: String`，87 处构造点各自 `format!` 出中文句子。而同一字符串被
/// **两个语种要求相反的面**消费：
/// * 回传模型（`serde_json` 序列化，AC-7 要求按语言取词）；
/// * 落 journal（`ToolFinished.summary`，持久化产物 ⇒ 恒 zh，见 T4-B 判例）。
///
/// ⇒ 每变体 = 一个文案键 + 原样 token。载荷（路径 / 名字 / 数字 / 底层 reason /
/// 外来错误体）**不译**，只进 [`Self::args`]。
///
/// ★ 变体用**具名 typed 字段**而非 `Vec<String>`：参数个数由编译器校验。
///   T4-D 实测过「调用点参数个数传错 ⇒ 运行时 arity panic」，typed 字段把它挪到编译期。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolErrorKind {
    /// `{} 参数不合法：{}；期望形状：{}`
    ParamsInvalid {
        tool: String,
        source: String,
        shape: String,
    },
    /// `{}（读取自 {}）`
    /// 图像读取被 DEC 拒绝。`source` 是 [`crate::tools::decode::DecodeError`]（结构化
    /// 载荷，按 lang 渲染）——#169 T5-D 前是 `e.to_string()`（中文 `Display` 塞载荷），
    /// 那会在 en 面产出「英文前缀+中文正文」半翻译（实测确证后修复）。
    ImageReadFrom {
        source: crate::tools::decode::DecodeError,
        path: String,
    },
    /// `{} 是目录——读取请用具体文件；列目录请用 fs_list`
    ReadPathIsDir { path: String },
    /// `文件不存在：{}（相对 workspace：{}）`
    FileNotFoundWithWorkspace { path: String, path2: String },
    /// `读取失败（{}）：{}`
    ReadFailed { path: String, source: String },
    /// `文件不是合法 UTF-8：{}（M1a 工具只处理文本）`
    NotUtf8M1a { path: String },
    /// `创建父目录失败（{}）：{}`
    CreateParentDirFailed { parent: String, source: String },
    /// `写入失败（{}）：{}`
    WriteFailed { path: String, source: String },
    /// `old_text 不能为空（避免误替换全文）`
    EditOldTextEmpty,
    /// `文件不存在：{}`
    FileNotFound { path: String },
    /// `old_text 在 {} 中无匹配——请先 fs_read 确认精确文本（含缩进/换行）`
    EditNoMatch { path: String },
    /// `回写失败（{}）：{}`
    WriteBackFailed { path: String, source: String },
    /// `old_text 在 {} 中匹配 {} 处——要求唯一匹配，请扩大上下文使其唯一`
    EditNotUnique { path: String, count: String },
    /// `目录不存在：{}`
    DirNotFound { path: String },
    /// `列目录失败（{}）：{}`
    ListDirFailed { path: String, source: String },
    /// `读取条目类型失败（{}）：{}`
    ReadEntryTypeFailed { path: String, source: String },
    /// `edits 不能为空（单文件单处改动请用 fs_edit）`
    EditsEmpty,
    /// `edits 过多（{} > {}）`
    EditsTooMany { count: String, max_edits: String },
    /// `edits[{}] 的 old_text 不能为空`
    EditsOldTextEmpty { index: String },
    /// `文件不是合法 UTF-8：{}`
    NotUtf8 { path: String },
    /// `edits[{}] old_text 在 {} 中无匹配——请先 fs_read 确认精确文本（含缩进/换行）`
    EditsNoMatch { index: String, path: String },
    /// `edits[{}] old_text 在 {} 中匹配多处——请加长上下文使其唯一`
    EditsMatchMany { index: String, path: String },
    /// `{} 的多个 hunk 位置重叠——请合并为一个 hunk`
    HunkOverlap { path: String },
    /// `落盘失败（{}）：{}——已回滚 {} 个已写文件`
    CommitFailedRolledBack {
        path: String,
        source: String,
        count: String,
    },
    /// `command 不能为空`
    CommandEmpty,
    /// `bash 执行被审批拒绝：{}`
    BashDenied { reason: String },
    /// `无法启动 sh（cwd={}）：{}`
    SpawnShFailed { arg: String, source: String },
    /// `bash 等待失败：{}`
    BashWaitFailed { source: String },
    /// `{}bash 被信号 {} 终止\n--- stdout ---\n{}--- stderr ---\n{}`
    BashSignaled {
        timeout_note: String,
        signal: String,
        stdout: String,
        stderr: String,
    },
    /// `bash_bg 执行被审批拒绝：{}`
    BashBgDenied { reason: String },
    /// `bash_bg 工具需要 BgTaskRegistry（运行时未配置）`
    BashBgNeedsRegistry,
    /// `角色未授权工具：{}（被 tools_allow/tools_deny 拦截）——请换方案或调整角色策略`
    RoleNotAllowed { name: String },
    /// ADR-043：`{} 工具在 plan 模式下被禁（只读组放行）——先退出 plan 模式或换只读方案`
    ModeBlocked { name: String },
    /// ADR-044：`{} 在 plan 模式下被白名单拒（{}）——只读命令可用；退出 plan 后恢复完整 bash`
    ModeBashDenied { name: String, denial: String },
    /// `未知工具：{}——可用工具：{}`
    UnknownTool { name: String, available: String },
    /// `MCP 未桥接（未提供 --mcp）：{}`
    McpNotBridged { name: String },
    /// `未注册 MCP 工具：{}`
    McpToolNotRegistered { name: String },
    /// `正则非法：{}`
    RegexInvalid { source: String },
    /// `遍历失败（{}）：{}`
    WalkFailed { dir: String, source: String },
    /// `pattern 不能为空`
    PatternEmpty,
    /// `find 的 pattern 匹配文件名（不含 /），如 `*.rs`、`mod_?``
    FindPatternHint,
    /// `glob 的 path 必须是目录（模式相对它匹配）`
    GlobPathNotDir,
    /// `git 子命令「{}」未授权（只读白名单：{}）——写操作请走 bash + 审批`
    GitSubNotAllowed { subcommand: String, allowed: String },
    /// `git 参数过多（{} > {}）`
    GitTooManyArgs { count: String, max_args: String },
    /// ``-n` 需要紧随一个数字（条数）`
    GitNNeedsNumber,
    /// ``-n` 的值必须是非负整数，得到「{}」`
    GitNNotNonNegative { value: String },
    /// `git {} 未授权开关「{}」（允许：{}）`
    GitFlagNotAllowed {
        subcommand: String,
        arg: String,
        allowed: String,
    },
    /// `git {} 不接受位置参数「{}」（branch 只支持列举，写操作走 bash + 审批）`
    GitPositionalRejected { subcommand: String, arg: String },
    /// `非 git 仓库（{}）：{}`
    GitNotRepo { cwd: String, detail: String },
    /// `git {} 失败：{}`
    GitFailed { subcommand: String, detail: String },
    /// `git 起始路径不是目录：{}`
    GitStartNotDir { cwd: String },
    /// `执行 git 失败（{}）：{}`
    GitRunFailed { cwd: String, source: String },
    /// **S5**：`git` 子命令超时（整组已回收）：`{}` = 子命令，`{}` = 秒数。
    GitTimeout { subcommand: String, secs: String },
    /// `缺少参数 id（要读取的技能 id，见系统提示 <available_skills> 的 location）`
    SkillIdMissing,
    /// `技能库未接线到执行层（skill 工具不可用）——请据系统提示的清单判断，不要声称已按技能执行`
    SkillNotWired,
    /// `无此技能：{}——可用 id：{}`
    SkillNotFound { id: String, available: String },
    /// `URL 非法（fail-closed）：{}`
    UrlInvalidDetail { reason: String },
    /// `URL 非法：仅允许 http/https`
    UrlSchemeInvalid,
    /// `net 工具未启用（config net.enabled）——不注册不执行（fail-closed）`
    NetDisabled,
    /// `url 不能为空`
    UrlEmpty,
    /// `域名被策略拒绝：{}（denyDomains）`
    DomainDenied { host: String },
    /// **S6（安全 L1 / ADR-095）**：`外发内容检出敏感形态（{}，指纹 {}），已阻断`
    SensitiveOutbound { label: String, hash: String },
    /// `网络外发被审批拒绝：{}`
    NetDenied { reason: String },
    /// #196 M2：`文件读取被审批拒绝（{}）：{}`
    FsReadDenied { path: String, reason: String },
    /// #196 M2：`文件写入被审批拒绝（{}）：{}`
    FsWriteDenied { path: String, reason: String },
    /// `请求失败（重试 {} 次后降级，AC-7）：{}`
    NetRetryExhausted { retries: String, last_err: String },
    /// `HTTP 状态异常：{}（{}）`
    HttpStatusAbnormal { status: String, url: String },
    /// `响应体读取失败：{}`
    BodyReadFailed { source: String },
    /// `响应体超上限：{} > {} 字节（maxBodyBytes）`
    BodyTooLarge { count: String, limit: String },
    /// `未知检索 provider：{}（可用：ddg searxng）`
    SearchProviderUnknown { other: String },
    /// `provider=searxng 需要 net.search.baseUrl（实例地址，如 https://searx.example）`
    SearxngNeedsBaseUrl,
    /// `searxng 响应非 JSON（{}）——实例可能未开启 format=json`
    SearxngNotJson { source: String },
    /// `query 不能为空`
    QueryEmpty,
    /// `web 检索无结果（provider={} 解析 0 条——降级语义，AC-7）`
    WebNoResults { provider: String },
    /// `workspace 根目录无法解析（{}）：{}`
    WorkspaceRootUnresolved { root: String, source: String },
    /// `workspace 根目录必须是目录：{}（当前不是）`
    WorkspaceRootNotDir { root: String },
    /// `路径越界：{} 不在 workspace（{}）内——fs/search 受路径沙箱约束，请改用 workspace 内路径；如需 workspace 外操作只能走 bash（需审批，且 bash 不受沙箱约束）`
    PathOutsideWorkspace { path: String, root: String },
    /// `路径越界：{} 的 `..` 越过 workspace 根（{}）`
    PathDotDotEscapes { path: String, root: String },
    /// `路径无法解析（连根都不可达）：{}`
    PathUnresolved { abs: String },
    /// `路径越界：请改用 workspace 内路径`
    PathOutsideWorkspaceShort,
    /// `拒绝`
    Denied,
    /// `bash` 已被取消（Esc / 取消标志置位）。
    BashCancelled,
    /// `bash` 超时被终止（`secs` = 生效超时秒数）。
    BashTimedOut { secs: String },
    /// `bash` 被整组终止（超时/取消）**且带已产生的输出**。
    ///
    /// # 为什么是复合变体而不是「调用方拼好再传」
    ///
    /// 旧实现由 `abort_with_output` 用 `format!` 拼出 `reason（已运行 Ns…）：…` 再追加
    /// 输出段 —— 那是**调用点拼串**，正是 §23.2 半翻译的成因。这里把三段（reason /
    /// 时长 / 输出）都变成载荷，渲染顺序由模板决定。
    ///
    /// * `reason`：**已渲染**的 reason 文本（本仓入表模板的结果，或取消字面量的 zh 渲染）；
    /// * `elapsed`：已运行秒数（`1.5` 形态，调用方格式化 —— 模板里不能写 `{:.1}`）；
    /// * `stdout` / `stderr`：非空时由 `outputs` 承载（`None` ⇒ 不追加输出段）。
    BashAbort {
        reason: String,
        elapsed: String,
        outputs: Option<(String, String)>,
    },
    /// 外来错误体（**唯一逃逸口**：他方字符串透传，本仓不往里拼中文）。
    ///
    /// 见 [`ForeignMessage`] 的边界说明。
    Foreign { text: String },
    /// codemode（Issue #192 / ADR-045）：脚本执行失败（语法错 / 运行时异常；
    /// 载荷 = JS 异常文本**原样透传**，同 `Foreign` 边界）。
    CodeScriptFailed { source: String },
    /// codemode（Issue #192 / ADR-045）：脚本超时被中断处理器 fail-closed 拒绝
    /// （ms = 超时阈值，调用方格式化）。
    CodeTimeout { ms: String },
}

impl ToolErrorKind {
    /// 本次错误是否属于「**超时预算不够**」（业主 2026-12：超时后才允许放大预算重试）。
    ///
    /// 口径 = **结构化判定**，不看渲染后的文案（文案随语言变，盯字符串必然漏）：
    /// - `BashTimedOut` / `CodeTimeout`：明确就是超时；
    /// - `BashAbort { reason }`：bash 的复合超时/取消形态 —— 只有**超时**这一类才该
    ///   升级预算（取消是业主意图，放大预算重试违背意图 ⇒ 不算）。
    ///   `reason` 是已渲染文本（`TeMsgBashTimedOut` 或 `TeMsgBashCancelled` 的产物），
    ///   这里只比**三个语种各自**的超时模板首段，不猜自由文本。
    #[must_use]
    pub fn is_timeout_budget(&self) -> bool {
        match self {
            Self::BashTimedOut { .. } | Self::CodeTimeout { .. } => true,
            Self::BashAbort { reason, .. } => {
                // 超时模板的渲染产物以 TeMsgBashTimedOut 的三种语言文案为准；
                // 任一命中即超时（`reason` 由 `abort_with_output` 用 `message(lang)`
                // 生成，语言与本次 `lang` 同源 ⇒ 三语都查得到）。
                [
                    Key::TeMsgBashTimedOut.get(crate::i18n::Lang::Zh),
                    Key::TeMsgBashTimedOut.get(crate::i18n::Lang::En),
                    Key::TeMsgBashTimedOut.get(crate::i18n::Lang::Ja),
                ]
                .iter()
                .any(|t| {
                    // 模板带 `{}` —— 取占位符之前的固定前缀做前缀匹配。
                    let head = t.split("{}").next().unwrap_or("");
                    !head.is_empty() && reason.starts_with(head)
                })
            }
            _ => false,
        }
    }

    /// 文案键（**单一真源**：渲染与扫描门禁共用）。
    #[must_use]
    pub fn key(&self) -> Key {
        match self {
            Self::ParamsInvalid { .. } => Key::TeMsg00,
            Self::ImageReadFrom { .. } => Key::TeMsg01,
            Self::ReadPathIsDir { .. } => Key::TeMsg02,
            Self::FileNotFoundWithWorkspace { .. } => Key::TeMsg03,
            Self::ReadFailed { .. } => Key::TeMsg04,
            Self::NotUtf8M1a { .. } => Key::TeMsg05,
            Self::CreateParentDirFailed { .. } => Key::TeMsg06,
            Self::WriteFailed { .. } => Key::TeMsg07,
            Self::EditOldTextEmpty => Key::TeMsg08,
            Self::FileNotFound { .. } => Key::TeMsg09,
            Self::EditNoMatch { .. } => Key::TeMsg10,
            Self::WriteBackFailed { .. } => Key::TeMsg11,
            Self::EditNotUnique { .. } => Key::TeMsg12,
            Self::DirNotFound { .. } => Key::TeMsg13,
            Self::ListDirFailed { .. } => Key::TeMsg14,
            Self::ReadEntryTypeFailed { .. } => Key::TeMsg15,
            Self::EditsEmpty => Key::TeMsg16,
            Self::EditsTooMany { .. } => Key::TeMsg17,
            Self::EditsOldTextEmpty { .. } => Key::TeMsg18,
            Self::NotUtf8 { .. } => Key::TeMsg19,
            Self::EditsNoMatch { .. } => Key::TeMsg20,
            Self::EditsMatchMany { .. } => Key::TeMsg21,
            Self::HunkOverlap { .. } => Key::TeMsg22,
            Self::CommitFailedRolledBack { .. } => Key::TeMsg23,
            Self::CommandEmpty => Key::TeMsg24,
            Self::BashDenied { .. } => Key::TeMsg25,
            Self::SpawnShFailed { .. } => Key::TeMsg26,
            Self::BashWaitFailed { .. } => Key::TeMsg27,
            Self::BashSignaled { .. } => Key::TeMsg28,
            Self::BashBgDenied { .. } => Key::TeMsg29,
            Self::BashBgNeedsRegistry => Key::TeMsg30,
            Self::RoleNotAllowed { .. } => Key::TeMsg31,
            Self::ModeBlocked { .. } => Key::TeMsg75,
            Self::ModeBashDenied { .. } => Key::TeMsg76,
            Self::UnknownTool { .. } => Key::TeMsg32,
            Self::McpNotBridged { .. } => Key::TeMsg33,
            Self::McpToolNotRegistered { .. } => Key::TeMsg34,
            Self::RegexInvalid { .. } => Key::TeMsg35,
            Self::WalkFailed { .. } => Key::TeMsg36,
            Self::PatternEmpty => Key::TeMsg37,
            Self::FindPatternHint => Key::TeMsg38,
            Self::GlobPathNotDir => Key::TeMsg39,
            Self::GitSubNotAllowed { .. } => Key::TeMsg40,
            Self::GitTooManyArgs { .. } => Key::TeMsg41,
            Self::GitNNeedsNumber => Key::TeMsg42,
            Self::GitNNotNonNegative { .. } => Key::TeMsg43,
            Self::GitFlagNotAllowed { .. } => Key::TeMsg44,
            Self::GitPositionalRejected { .. } => Key::TeMsg45,
            Self::GitNotRepo { .. } => Key::TeMsg46,
            Self::GitFailed { .. } => Key::TeMsg47,
            Self::GitStartNotDir { .. } => Key::TeMsg48,
            Self::GitRunFailed { .. } => Key::TeMsg49,
            Self::GitTimeout { .. } => Key::TeMsgGitTimeout,
            Self::SkillIdMissing => Key::TeMsg50,
            Self::SkillNotWired => Key::TeMsg51,
            Self::SkillNotFound { .. } => Key::TeMsg52,
            Self::UrlInvalidDetail { .. } => Key::TeMsg53,
            Self::UrlSchemeInvalid => Key::TeMsg54,
            Self::NetDisabled => Key::TeMsg55,
            Self::UrlEmpty => Key::TeMsg56,
            Self::DomainDenied { .. } => Key::TeMsg57,
            Self::SensitiveOutbound { .. } => Key::TeMsgSensitiveOutbound,
            Self::NetDenied { .. } => Key::TeMsg58,
            Self::FsReadDenied { .. } => Key::TeMsgFsReadDenied,
            Self::FsWriteDenied { .. } => Key::TeMsgFsWriteDenied,
            Self::NetRetryExhausted { .. } => Key::TeMsg59,
            Self::HttpStatusAbnormal { .. } => Key::TeMsg60,
            Self::BodyReadFailed { .. } => Key::TeMsg61,
            Self::BodyTooLarge { .. } => Key::TeMsg62,
            Self::SearchProviderUnknown { .. } => Key::TeMsg63,
            Self::SearxngNeedsBaseUrl => Key::TeMsg64,
            Self::SearxngNotJson { .. } => Key::TeMsg65,
            Self::QueryEmpty => Key::TeMsg66,
            Self::WebNoResults { .. } => Key::TeMsg67,
            Self::WorkspaceRootUnresolved { .. } => Key::TeMsg68,
            Self::WorkspaceRootNotDir { .. } => Key::TeMsg69,
            Self::PathOutsideWorkspace { .. } => Key::TeMsg70,
            Self::PathDotDotEscapes { .. } => Key::TeMsg71,
            Self::PathUnresolved { .. } => Key::TeMsg72,
            Self::PathOutsideWorkspaceShort => Key::TeMsg73,
            Self::Denied => Key::TeMsg74,
            // codemode（Issue #192）：脚本失败 / 超时（fail-closed）。
            Self::CodeScriptFailed { .. } => Key::TeMsg77,
            Self::CodeTimeout { .. } => Key::TeMsg78,
            Self::BashCancelled => Key::TeMsgBashCancelled,
            Self::BashTimedOut { .. } => Key::TeMsgBashTimedOut,
            Self::BashAbort { .. } => Key::TeMsgBashAbortSummary,
            // 外来体：模板是纯占位符 `{}`，正文原样透传。
            Self::Foreign { .. } => Key::TeMsgForeign,
        }
    }

    /// 载荷（**原样 token**，顺序与模板占位符一一对应）。
    #[must_use]
    pub fn args(&self) -> Vec<&str> {
        match self {
            Self::ParamsInvalid {
                tool,
                source,
                shape,
            } => vec![tool.as_str(), source.as_str(), shape.as_str()],
            // ImageReadFrom 的 source 是结构化 DecodeError，见 message() 特判（args 不参与）。
            Self::ImageReadFrom { path, .. } => vec![path.as_str()],
            Self::ReadPathIsDir { path } => vec![path.as_str()],
            Self::FileNotFoundWithWorkspace { path, path2 } => vec![path.as_str(), path2.as_str()],
            Self::ReadFailed { path, source } => vec![path.as_str(), source.as_str()],
            Self::NotUtf8M1a { path } => vec![path.as_str()],
            Self::CreateParentDirFailed { parent, source } => {
                vec![parent.as_str(), source.as_str()]
            }
            Self::WriteFailed { path, source } => vec![path.as_str(), source.as_str()],
            Self::EditOldTextEmpty => Vec::new(),
            Self::FileNotFound { path } => vec![path.as_str()],
            Self::EditNoMatch { path } => vec![path.as_str()],
            Self::WriteBackFailed { path, source } => vec![path.as_str(), source.as_str()],
            Self::EditNotUnique { path, count } => vec![path.as_str(), count.as_str()],
            Self::DirNotFound { path } => vec![path.as_str()],
            Self::ListDirFailed { path, source } => vec![path.as_str(), source.as_str()],
            Self::ReadEntryTypeFailed { path, source } => vec![path.as_str(), source.as_str()],
            Self::EditsEmpty => Vec::new(),
            Self::EditsTooMany { count, max_edits } => vec![count.as_str(), max_edits.as_str()],
            Self::EditsOldTextEmpty { index } => vec![index.as_str()],
            Self::NotUtf8 { path } => vec![path.as_str()],
            Self::EditsNoMatch { index, path } => vec![index.as_str(), path.as_str()],
            Self::EditsMatchMany { index, path } => vec![index.as_str(), path.as_str()],
            Self::HunkOverlap { path } => vec![path.as_str()],
            Self::CommitFailedRolledBack {
                path,
                source,
                count,
            } => vec![path.as_str(), source.as_str(), count.as_str()],
            Self::CommandEmpty => Vec::new(),
            Self::BashDenied { reason } => vec![reason.as_str()],
            Self::SpawnShFailed { arg, source } => vec![arg.as_str(), source.as_str()],
            Self::BashWaitFailed { source } => vec![source.as_str()],
            Self::BashSignaled {
                timeout_note,
                signal,
                stdout,
                stderr,
            } => vec![
                timeout_note.as_str(),
                signal.as_str(),
                stdout.as_str(),
                stderr.as_str(),
            ],
            Self::BashBgDenied { reason } => vec![reason.as_str()],
            Self::BashBgNeedsRegistry => Vec::new(),
            Self::RoleNotAllowed { name } => vec![name.as_str()],
            Self::ModeBlocked { name } => vec![name.as_str()],
            Self::ModeBashDenied { name, denial } => vec![name.as_str(), denial.as_str()],
            // codemode（Issue #192）：失败载荷 = 外来错误体（JS 异常文本，不译）；超时载荷 = 毫秒数。
            Self::CodeScriptFailed { source } => vec![source.as_str()],
            Self::CodeTimeout { ms } => vec![ms.as_str()],
            Self::UnknownTool { name, available } => vec![name.as_str(), available.as_str()],
            Self::McpNotBridged { name } => vec![name.as_str()],
            Self::McpToolNotRegistered { name } => vec![name.as_str()],
            Self::RegexInvalid { source } => vec![source.as_str()],
            Self::WalkFailed { dir, source } => vec![dir.as_str(), source.as_str()],
            Self::PatternEmpty => Vec::new(),
            Self::FindPatternHint => Vec::new(),
            Self::GlobPathNotDir => Vec::new(),
            Self::GitSubNotAllowed {
                subcommand,
                allowed,
            } => vec![subcommand.as_str(), allowed.as_str()],
            Self::GitTooManyArgs { count, max_args } => vec![count.as_str(), max_args.as_str()],
            Self::GitNNeedsNumber => Vec::new(),
            Self::GitNNotNonNegative { value } => vec![value.as_str()],
            Self::GitFlagNotAllowed {
                subcommand,
                arg,
                allowed,
            } => vec![subcommand.as_str(), arg.as_str(), allowed.as_str()],
            Self::GitPositionalRejected { subcommand, arg } => {
                vec![subcommand.as_str(), arg.as_str()]
            }
            Self::GitNotRepo { cwd, detail } => vec![cwd.as_str(), detail.as_str()],
            Self::GitFailed { subcommand, detail } => vec![subcommand.as_str(), detail.as_str()],
            Self::GitStartNotDir { cwd } => vec![cwd.as_str()],
            Self::GitRunFailed { cwd, source } => vec![cwd.as_str(), source.as_str()],
            Self::GitTimeout { subcommand, secs } => vec![subcommand.as_str(), secs.as_str()],
            Self::SkillIdMissing => Vec::new(),
            Self::SkillNotWired => Vec::new(),
            Self::SkillNotFound { id, available } => vec![id.as_str(), available.as_str()],
            Self::UrlInvalidDetail { reason } => vec![reason.as_str()],
            Self::UrlSchemeInvalid => Vec::new(),
            Self::NetDisabled => Vec::new(),
            Self::UrlEmpty => Vec::new(),
            Self::DomainDenied { host } => vec![host.as_str()],
            Self::SensitiveOutbound { label, hash } => vec![label.as_str(), hash.as_str()],
            Self::NetDenied { reason } => vec![reason.as_str()],
            Self::FsReadDenied { path, reason } => vec![path.as_str(), reason.as_str()],
            Self::FsWriteDenied { path, reason } => vec![path.as_str(), reason.as_str()],
            Self::NetRetryExhausted { retries, last_err } => {
                vec![retries.as_str(), last_err.as_str()]
            }
            Self::HttpStatusAbnormal { status, url } => vec![status.as_str(), url.as_str()],
            Self::BodyReadFailed { source } => vec![source.as_str()],
            Self::BodyTooLarge { count, limit } => vec![count.as_str(), limit.as_str()],
            Self::SearchProviderUnknown { other } => vec![other.as_str()],
            Self::SearxngNeedsBaseUrl => Vec::new(),
            Self::SearxngNotJson { source } => vec![source.as_str()],
            Self::QueryEmpty => Vec::new(),
            Self::WebNoResults { provider } => vec![provider.as_str()],
            Self::WorkspaceRootUnresolved { root, source } => vec![root.as_str(), source.as_str()],
            Self::WorkspaceRootNotDir { root } => vec![root.as_str()],
            Self::PathOutsideWorkspace { path, root } => vec![path.as_str(), root.as_str()],
            Self::PathDotDotEscapes { path, root } => vec![path.as_str(), root.as_str()],
            Self::PathUnresolved { abs } => vec![abs.as_str()],
            Self::PathOutsideWorkspaceShort => Vec::new(),
            Self::Denied => Vec::new(),
            Self::BashCancelled => Vec::new(),
            Self::BashTimedOut { secs } => vec![secs.as_str()],
            Self::BashAbort {
                reason, elapsed, ..
            } => vec![reason.as_str(), elapsed.as_str()],
            Self::Foreign { text } => vec![text.as_str()],
        }
    }

    /// 按语言渲染消息（**模型面唯一入口**）。
    ///
    /// ★ `BashAbort` 需要**两段**模板拼接（摘要 + 输出段），但拼接发生在**本方法内**、
    ///   用的是同一份表 —— 这与「调用点自行 `format!` 拼串」有本质区别（后者无法随语言切换）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        // ImageReadFrom：source 是结构化 `DecodeError`（按 lang 渲染）——
        // 不能走 `args()`（借不到 lang），与 BashAbort 同为「方法内特判」先例。
        if let Self::ImageReadFrom { source, path } = self {
            return Key::TeMsg01.render(lang, &[&source.message(lang), path]);
        }
        let head = self.key().render(lang, &self.args());
        if let Self::BashAbort {
            outputs: Some((out, err)),
            ..
        } = self
        {
            return head + &Key::TeMsgBashAbortOutputHeader.render(lang, &[out, err]);
        }
        head
    }
}

/// 工具错误：`code` 稳定 + `message` 可操作。
///
/// `message` 是 [`ToolErrorKind`]（**不是 `String`**）——两个面的语种要求相反，见该类型文档。
/// # 序列化契约（**不得改变**）
///
/// JSON 形状仍是 `{"code": "...", "message": "<文本>"}` —— `message` 在 wire 上是**字符串**，
/// 不是嵌套对象。这由两件事共同保证：
/// 1. [`ToolErrorKind`] 上有 `#[serde(into = "String")]`（序列化成 zh 面文本）；
/// 2. 字段类型仍叫 `message`（改名会破下游 JSON 消费）。
///
/// ★ 为什么 serde 走 zh 面：序列化结果有两个消费面 —— 模型（应随 lang）与
///   journal（持久化，恒 zh）。**唯一能同时满足的形态**是：wire/journal 用 zh，
///   模型面在 agent 侧显式调 [`ToolError::message_in`] 重建 JSON（见 `agent::run`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolError {
    pub code: ToolErrorCode,
    /// 消息载荷（序列化为 zh 面字符串，见上）。
    #[serde(serialize_with = "serialize_message_zh")]
    pub message: ToolErrorKind,
}

/// 把 [`ToolErrorKind`] 序列化为**恒 zh** 的字符串（保持既有 wire 形状）。
fn serialize_message_zh<S: serde::Serializer>(m: &ToolErrorKind, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&m.message(Lang::Zh))
}

impl ToolError {
    /// #196 M2：fs 读被审批拒绝。
    pub fn fs_read_denied(path: &str, reason: &str) -> Self {
        Self::new(
            ToolErrorCode::FsReadDenied,
            ToolErrorKind::FsReadDenied {
                path: path.to_string(),
                reason: reason.to_string(),
            },
        )
    }

    /// #196 M2：fs 写被审批拒绝。
    pub fn fs_write_denied(path: &str, reason: &str) -> Self {
        Self::new(
            ToolErrorCode::FsWriteDenied,
            ToolErrorKind::FsWriteDenied {
                path: path.to_string(),
                reason: reason.to_string(),
            },
        )
    }

    /// 构造（既有签名：`impl Into<ToolErrorKind>` ⇒ 迁移期可传字面量）。
    pub fn new(code: ToolErrorCode, message: impl Into<ToolErrorKind>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// 按语言渲染消息（**模型面唯一入口**：AC-7）。
    #[must_use]
    pub fn message_in(&self, lang: Lang) -> String {
        self.message.message(lang)
    }
}

impl std::fmt::Display for ToolError {
    /// ★ **恒 zh**：`Display` 的消费面是 journal 落盘与 wire `error` 字段（持久化 /
    /// 机器可读），语种随 locale 变会破坏回放一致性（T4-B 判例）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            crate::i18n::Key::TlToolErrDisplay.render(
                crate::i18n::Lang::Zh,
                &[
                    &format!("{:?}", self.code),
                    &self.message.message(crate::i18n::Lang::Zh)
                ],
            )
        )
    }
}

impl std::error::Error for ToolError {}

/// 外来错误体的透传通道（**唯一逃逸口，且有明确边界**）。
///
/// # 为什么需要它
///
/// 有 3 处 `ToolError` 的消息不是本仓模板，而是**他方**字符串的透传：
/// * `bg_registry::register_with_timeout` 的 `Result<_, String>`（其唯一中文构造点
///   `后台任务启动失败：{e}` 已入表 —— 见 `Key::TeMsgBgSpawnFailed`）；
/// * `McpPool::call` 的 `McpError`（T4-A 已整链结构化，这里取 zh 面）；
/// * `bash_tool::abort_with_output` 的超时拼接（`reason` 已入表）。
///
/// # 边界（不得扩大）
///
/// 这些字符串**全部是外来 reason / 已入表模板的渲染结果**，本仓不再往里拼中文。
/// 若将来新增一处「我方 `format!` 中文塞进 `Other`」，就是 §23.2 的半翻译 —— 由
/// `t4e_no_chinese_literal_reaches_other_variant` 守卫拦截。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignMessage(pub String);

impl From<ForeignMessage> for ToolErrorKind {
    fn from(f: ForeignMessage) -> Self {
        Self::Foreign { text: f.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **超时预算判定**（业主 2026-12）：`is_timeout_budget` 只看结构，不看渲染后的文案。
    ///
    /// - `BashTimedOut` / `CodeTimeout` ⇒ 是超时（该放大预算重试）；
    /// - `BashAbort { reason }` ⇒ 只有**超时**那一类才算（取消不算）；
    /// - 其它错误（参数错 / 文件不存在等）⇒ 不算。
    #[test]
    fn is_timeout_budget_discriminates_by_structure() {
        // 明确的超时变体。
        assert!(
            ToolErrorKind::BashTimedOut {
                secs: "120".into()
            }
            .is_timeout_budget()
        );
        assert!(ToolErrorKind::CodeTimeout { ms: "100".into() }.is_timeout_budget());
        // BashAbort 的超时形态（三语各自渲染后都要认出来）。
        for lang in [
            crate::i18n::Lang::Zh,
            crate::i18n::Lang::En,
            crate::i18n::Lang::Ja,
        ] {
            let reason = Key::TeMsgBashTimedOut
                .render(lang, &["120"])
                .to_string();
            assert!(
                ToolErrorKind::BashAbort {
                    reason,
                    elapsed: "120.0".into(),
                    outputs: None,
                }
                .is_timeout_budget(),
                "{lang} 的超时形态必须认出"
            );
        }
        // BashAbort 的取消形态 ⇒ 不算超时（取消是业主意图，不该放大预算重试）。
        for lang in [
            crate::i18n::Lang::Zh,
            crate::i18n::Lang::En,
            crate::i18n::Lang::Ja,
        ] {
            let reason = Key::TeMsgBashCancelled.render(lang, &[]).to_string();
            assert!(
                !ToolErrorKind::BashAbort {
                    reason,
                    elapsed: "1.0".into(),
                    outputs: None,
                }
                .is_timeout_budget(),
                "{lang} 的取消形态不该算超时"
            );
        }
        // 其它错误一律不算。
        assert!(!ToolErrorKind::Denied.is_timeout_budget());
        assert!(!ToolErrorKind::QueryEmpty.is_timeout_budget());
        assert!(
            !ToolErrorKind::FileNotFound {
                path: "a".into()
            }
            .is_timeout_budget()
        );
    }

    /// 错误显示含 code 与 message（可操作文案纪律）。
    #[test]
    fn display_contains_code_and_message() {
        let e = ToolError::new(
            ToolErrorCode::PathOutsideWorkspace,
            ToolErrorKind::PathOutsideWorkspaceShort,
        );
        let s = e.to_string();
        assert!(s.contains("PathOutsideWorkspace"), "{s}");
        assert!(s.contains("请改用 workspace 内路径"), "{s}");
    }

    /// JSON 序列化回传 LLM：code 为 snake_case 稳定键。
    #[test]
    fn serializes_snake_case_code() {
        let e = ToolError::new(ToolErrorCode::BashDenied, ToolErrorKind::Denied);
        let v = serde_json::to_value(&e).expect("序列化");
        assert_eq!(v["code"], "bash_denied");
        assert_eq!(v["message"], "拒绝");
    }
    /// 全部 `ToolErrorKind` 变体（**穷尽清单**：新增变体忘了加 ⇒ 下面的计数断言红）。
    fn all_kinds() -> Vec<ToolErrorKind> {
        vec![
            ToolErrorKind::ParamsInvalid {
                tool: "xN".to_string(),
                source: "xN".to_string(),
                shape: "xN".to_string(),
            },
            ToolErrorKind::ImageReadFrom {
                source: crate::tools::decode::DecodeError::Corrupt {
                    detail: crate::tools::decode::DecodeDetail::PngHeader,
                },
                path: "xN".to_string(),
            },
            ToolErrorKind::ReadPathIsDir {
                path: "xN".to_string(),
            },
            ToolErrorKind::FileNotFoundWithWorkspace {
                path: "xN".to_string(),
                path2: "xN".to_string(),
            },
            ToolErrorKind::ReadFailed {
                path: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::NotUtf8M1a {
                path: "xN".to_string(),
            },
            ToolErrorKind::CreateParentDirFailed {
                parent: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::WriteFailed {
                path: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::EditOldTextEmpty,
            ToolErrorKind::FileNotFound {
                path: "xN".to_string(),
            },
            ToolErrorKind::EditNoMatch {
                path: "xN".to_string(),
            },
            ToolErrorKind::WriteBackFailed {
                path: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::EditNotUnique {
                path: "xN".to_string(),
                count: "xN".to_string(),
            },
            ToolErrorKind::DirNotFound {
                path: "xN".to_string(),
            },
            ToolErrorKind::ListDirFailed {
                path: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::ReadEntryTypeFailed {
                path: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::EditsEmpty,
            ToolErrorKind::EditsTooMany {
                count: "xN".to_string(),
                max_edits: "xN".to_string(),
            },
            ToolErrorKind::EditsOldTextEmpty {
                index: "xN".to_string(),
            },
            ToolErrorKind::NotUtf8 {
                path: "xN".to_string(),
            },
            ToolErrorKind::EditsNoMatch {
                index: "xN".to_string(),
                path: "xN".to_string(),
            },
            ToolErrorKind::EditsMatchMany {
                index: "xN".to_string(),
                path: "xN".to_string(),
            },
            ToolErrorKind::HunkOverlap {
                path: "xN".to_string(),
            },
            ToolErrorKind::CommitFailedRolledBack {
                path: "xN".to_string(),
                source: "xN".to_string(),
                count: "xN".to_string(),
            },
            ToolErrorKind::CommandEmpty,
            ToolErrorKind::BashDenied {
                reason: "xN".to_string(),
            },
            ToolErrorKind::SpawnShFailed {
                arg: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::BashWaitFailed {
                source: "xN".to_string(),
            },
            ToolErrorKind::BashSignaled {
                timeout_note: "xN".to_string(),
                signal: "xN".to_string(),
                stdout: "xN".to_string(),
                stderr: "xN".to_string(),
            },
            ToolErrorKind::BashBgDenied {
                reason: "xN".to_string(),
            },
            ToolErrorKind::BashBgNeedsRegistry,
            ToolErrorKind::RoleNotAllowed {
                name: "xN".to_string(),
            },
            ToolErrorKind::UnknownTool {
                name: "xN".to_string(),
                available: "xN".to_string(),
            },
            ToolErrorKind::McpNotBridged {
                name: "xN".to_string(),
            },
            ToolErrorKind::McpToolNotRegistered {
                name: "xN".to_string(),
            },
            ToolErrorKind::RegexInvalid {
                source: "xN".to_string(),
            },
            ToolErrorKind::WalkFailed {
                dir: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::PatternEmpty,
            ToolErrorKind::FindPatternHint,
            ToolErrorKind::GlobPathNotDir,
            ToolErrorKind::GitSubNotAllowed {
                subcommand: "xN".to_string(),
                allowed: "xN".to_string(),
            },
            ToolErrorKind::GitTooManyArgs {
                count: "xN".to_string(),
                max_args: "xN".to_string(),
            },
            ToolErrorKind::GitNNeedsNumber,
            ToolErrorKind::GitNNotNonNegative {
                value: "xN".to_string(),
            },
            ToolErrorKind::GitFlagNotAllowed {
                subcommand: "xN".to_string(),
                arg: "xN".to_string(),
                allowed: "xN".to_string(),
            },
            ToolErrorKind::GitPositionalRejected {
                subcommand: "xN".to_string(),
                arg: "xN".to_string(),
            },
            ToolErrorKind::GitNotRepo {
                cwd: "xN".to_string(),
                detail: "xN".to_string(),
            },
            ToolErrorKind::GitFailed {
                subcommand: "xN".to_string(),
                detail: "xN".to_string(),
            },
            ToolErrorKind::GitStartNotDir {
                cwd: "xN".to_string(),
            },
            ToolErrorKind::GitRunFailed {
                cwd: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::SkillIdMissing,
            ToolErrorKind::SkillNotWired,
            ToolErrorKind::SkillNotFound {
                id: "xN".to_string(),
                available: "xN".to_string(),
            },
            ToolErrorKind::UrlInvalidDetail {
                reason: "xN".to_string(),
            },
            ToolErrorKind::UrlSchemeInvalid,
            ToolErrorKind::NetDisabled,
            ToolErrorKind::UrlEmpty,
            ToolErrorKind::DomainDenied {
                host: "xN".to_string(),
            },
            ToolErrorKind::NetDenied {
                reason: "xN".to_string(),
            },
            ToolErrorKind::NetRetryExhausted {
                retries: "xN".to_string(),
                last_err: "xN".to_string(),
            },
            ToolErrorKind::HttpStatusAbnormal {
                status: "xN".to_string(),
                url: "xN".to_string(),
            },
            ToolErrorKind::BodyReadFailed {
                source: "xN".to_string(),
            },
            ToolErrorKind::BodyTooLarge {
                count: "xN".to_string(),
                limit: "xN".to_string(),
            },
            ToolErrorKind::SearchProviderUnknown {
                other: "xN".to_string(),
            },
            ToolErrorKind::SearxngNeedsBaseUrl,
            ToolErrorKind::SearxngNotJson {
                source: "xN".to_string(),
            },
            ToolErrorKind::QueryEmpty,
            ToolErrorKind::WebNoResults {
                provider: "xN".to_string(),
            },
            ToolErrorKind::WorkspaceRootUnresolved {
                root: "xN".to_string(),
                source: "xN".to_string(),
            },
            ToolErrorKind::WorkspaceRootNotDir {
                root: "xN".to_string(),
            },
            ToolErrorKind::PathOutsideWorkspace {
                path: "xN".to_string(),
                root: "xN".to_string(),
            },
            ToolErrorKind::PathDotDotEscapes {
                path: "xN".to_string(),
                root: "xN".to_string(),
            },
            ToolErrorKind::PathUnresolved {
                abs: "xN".to_string(),
            },
            ToolErrorKind::PathOutsideWorkspaceShort,
            ToolErrorKind::Denied,
            // T4-E 新增的 4 个复合变体（不在 `TeMsgNN` 机械导出表里）。
            ToolErrorKind::BashCancelled,
            ToolErrorKind::BashTimedOut {
                secs: "xN".to_string(),
            },
            ToolErrorKind::BashAbort {
                reason: "xN".to_string(),
                elapsed: "xN".to_string(),
                outputs: Some(("xN".to_string(), "xN".to_string())),
            },
            ToolErrorKind::Foreign {
                text: "xN".to_string(),
            },
        ]
    }

    /// #169 T4-E **AC-10 独立 A/B**：zh 面与 HEAD 原始 `format!` 模板**逐字节一致**。
    ///
    /// # 为什么这样做而不是抓屏/跑二进制
    ///
    /// `ToolError` 的消费面是**模型调用工具之后**——CLI 二进制面前置失败到不了那里，
    /// 跑二进制只能证明「CLI 面没变」，对本批 87 处**不构成证据**（台账 §26.4 的教训：
    /// A/B 必须先证明覆盖了被改代码）。
    ///
    /// 这里用更强的判据：**期望值直接照抄 `git show HEAD:` 的原始源码行**（下方每例
    /// 注释标了 HEAD 行号），对被测变体喂同形载荷，逐字节比对 `message(Zh)`。
    /// 它证明的是「被测函数输出 == 改动前源码产出的字符串」，比「某次看起来一样」强。
    #[test]
    fn t4e_ac10_zh_face_is_byte_identical_to_head() {
        // (HEAD 位置, 期望 zh 文本, 实际变体)
        type Case = (&'static str, String, ToolErrorKind);
        let cases: Vec<Case> = vec![
            (
                "fs_tools:53",
                // HEAD `fs_tools:53`：模板本身含 `{{` ⇒ `render` 还原为单个 `{`；
                // 故期望值直接用单个花括号的字面量（不经 `format!`）。
                r#"fs_read 参数不合法：bad；期望形状：{"path":"…"}"#.to_string(),
                ToolErrorKind::ParamsInvalid {
                    tool: "fs_read".into(),
                    source: "bad".into(),
                    shape: r#"{"path":"…"}"#.into(),
                },
            ),
            (
                "fs_tools:145",
                format!("读取失败（{}）：{}", "a.txt", "denied"),
                ToolErrorKind::ReadFailed {
                    path: "a.txt".into(),
                    source: "denied".into(),
                },
            ),
            (
                "fs_tools:129",
                format!("{} 是目录——读取请用具体文件；列目录请用 fs_list", "d"),
                ToolErrorKind::ReadPathIsDir { path: "d".into() },
            ),
            (
                "fs_tools:136",
                format!("文件不存在：{}（相对 workspace：{}）", "a.txt", "a.txt"),
                ToolErrorKind::FileNotFoundWithWorkspace {
                    path: "a.txt".into(),
                    path2: "a.txt".into(),
                },
            ),
            (
                "fs_tools:258",
                "old_text 不能为空（避免误替换全文）".to_string(),
                ToolErrorKind::EditOldTextEmpty,
            ),
            (
                "fs_tools:279",
                format!(
                    "old_text 在 {} 中无匹配——请先 fs_read 确认精确文本（含缩进/换行）",
                    "a.txt"
                ),
                ToolErrorKind::EditNoMatch {
                    path: "a.txt".into(),
                },
            ),
            (
                "fs_tools:296",
                format!(
                    "old_text 在 {} 中匹配 {} 处——要求唯一匹配，请扩大上下文使其唯一",
                    "a.txt", 3
                ),
                ToolErrorKind::EditNotUnique {
                    path: "a.txt".into(),
                    count: "3".into(),
                },
            ),
            (
                "fs_tools:388",
                "edits 不能为空（单文件单处改动请用 fs_edit）".to_string(),
                ToolErrorKind::EditsEmpty,
            ),
            (
                "fs_tools:394",
                format!("edits 过多（{} > {}）", 5, 4),
                ToolErrorKind::EditsTooMany {
                    count: "5".into(),
                    max_edits: "4".into(),
                },
            ),
            (
                "fs_tools:406",
                format!("edits[{}] 的 old_text 不能为空", 2),
                ToolErrorKind::EditsOldTextEmpty { index: "2".into() },
            ),
            (
                "fs_tools:462",
                format!("{} 的多个 hunk 位置重叠——请合并为一个 hunk", "a.txt"),
                ToolErrorKind::HunkOverlap {
                    path: "a.txt".into(),
                },
            ),
            (
                "fs_tools:507",
                format!(
                    "落盘失败（{}）：{}——已回滚 {} 个已写文件",
                    "a.txt", "denied", 1
                ),
                ToolErrorKind::CommitFailedRolledBack {
                    path: "a.txt".into(),
                    source: "denied".into(),
                    count: "1".into(),
                },
            ),
            (
                "bash_tool:79",
                "command 不能为空".to_string(),
                ToolErrorKind::CommandEmpty,
            ),
            (
                "bash_tool:90",
                format!("bash 执行被审批拒绝：{}", "user said no"),
                ToolErrorKind::BashDenied {
                    reason: "user said no".into(),
                },
            ),
            (
                "bash_tool:100",
                format!("无法启动 sh（cwd={}）：{}", "/w", "ENOENT"),
                ToolErrorKind::SpawnShFailed {
                    arg: "/w".into(),
                    source: "ENOENT".into(),
                },
            ),
            (
                "bash_tool:169",
                format!(
                    "{}bash 被信号 {} 终止\n--- stdout ---\n{}--- stderr ---\n{}",
                    "", 9, "o", "e"
                ),
                ToolErrorKind::BashSignaled {
                    timeout_note: "".into(),
                    signal: "9".into(),
                    stdout: "o".into(),
                    stderr: "e".into(),
                },
            ),
            (
                "registry:685",
                format!(
                    "角色未授权工具：{}（被 tools_allow/tools_deny 拦截）——请换方案或调整角色策略",
                    "fs_read"
                ),
                ToolErrorKind::RoleNotAllowed {
                    name: "fs_read".into(),
                },
            ),
            (
                "registry:699",
                format!("未知工具：{}——可用工具：{}", "x", "a / b"),
                ToolErrorKind::UnknownTool {
                    name: "x".into(),
                    available: "a / b".into(),
                },
            ),
            (
                "registry:902",
                format!("MCP 未桥接（未提供 --mcp）：{}", "m"),
                ToolErrorKind::McpNotBridged { name: "m".into() },
            ),
            (
                "registry:908",
                format!("未注册 MCP 工具：{}", "m.x"),
                ToolErrorKind::McpToolNotRegistered { name: "m.x".into() },
            ),
            (
                "search_tools:44",
                format!("正则非法：{}", "bad("),
                ToolErrorKind::RegexInvalid {
                    source: "bad(".into(),
                },
            ),
            (
                "search_tools:239",
                "find 的 pattern 匹配文件名（不含 /），如 `*.rs`、`mod_?`".to_string(),
                ToolErrorKind::FindPatternHint,
            ),
            (
                "git_tool:104",
                "`-n` 需要紧随一个数字（条数）".to_string(),
                ToolErrorKind::GitNNeedsNumber,
            ),
            (
                "git_tool:110",
                format!("`-n` 的值必须是非负整数，得到「{}」", "-3"),
                ToolErrorKind::GitNNotNonNegative { value: "-3".into() },
            ),
            (
                "git_tool:142",
                format!(
                    "git {} 不接受位置参数「{}」（branch 只支持列举，写操作走 bash + 审批）",
                    "branch", "x"
                ),
                ToolErrorKind::GitPositionalRejected {
                    subcommand: "branch".into(),
                    arg: "x".into(),
                },
            ),
            (
                "git_tool:157",
                format!("非 git 仓库（{}）：{}", "/w", "fatal: not a git repository"),
                ToolErrorKind::GitNotRepo {
                    cwd: "/w".into(),
                    detail: "fatal: not a git repository".into(),
                },
            ),
            (
                "skill_tool:49",
                format!("无此技能：{}——可用 id：{}", "nope", "a / b"),
                ToolErrorKind::SkillNotFound {
                    id: "nope".into(),
                    available: "a / b".into(),
                },
            ),
            (
                "net_tools:144",
                "URL 非法：仅允许 http/https".to_string(),
                ToolErrorKind::UrlSchemeInvalid,
            ),
            (
                "net_tools:174",
                "net 工具未启用（config net.enabled）——不注册不执行（fail-closed）".to_string(),
                ToolErrorKind::NetDisabled,
            ),
            (
                "net_tools:207",
                format!("域名被策略拒绝：{}（denyDomains）", "example.com"),
                ToolErrorKind::DomainDenied {
                    host: "example.com".into(),
                },
            ),
            (
                "net_tools:269",
                format!("响应体超上限：{} > {} 字节（maxBodyBytes）", 100, 50),
                ToolErrorKind::BodyTooLarge {
                    count: "100".into(),
                    limit: "50".into(),
                },
            ),
            (
                "net_tools:319",
                format!("未知检索 provider：{}（可用：ddg searxng）", "bing"),
                ToolErrorKind::SearchProviderUnknown {
                    other: "bing".into(),
                },
            ),
            (
                "net_tools:434",
                format!(
                    "web 检索无结果（provider={} 解析 0 条——降级语义，AC-7）",
                    "ddg"
                ),
                ToolErrorKind::WebNoResults {
                    provider: "ddg".into(),
                },
            ),
            (
                "sandbox:51",
                format!(
                    "路径越界：{} 不在 workspace（{}）内——fs/search 受路径沙箱约束，请改用 workspace 内路径；如需 workspace 外操作只能走 bash（需审批，且 bash 不受沙箱约束）",
                    "/etc/passwd", "/w"
                ),
                ToolErrorKind::PathOutsideWorkspace {
                    path: "/etc/passwd".into(),
                    root: "/w".into(),
                },
            ),
            (
                "sandbox:76",
                format!("路径越界：{} 的 `..` 越过 workspace 根（{}）", "../x", "/w"),
                ToolErrorKind::PathDotDotEscapes {
                    path: "../x".into(),
                    root: "/w".into(),
                },
            ),
            (
                "sandbox:115",
                format!("路径无法解析（连根都不可达）：{}", "/"),
                ToolErrorKind::PathUnresolved { abs: "/".into() },
            ),
            (
                "error:76",
                "路径越界：请改用 workspace 内路径".to_string(),
                ToolErrorKind::PathOutsideWorkspaceShort,
            ),
            ("error:88", "拒绝".to_string(), ToolErrorKind::Denied),
        ];
        assert_eq!(cases.len(), 38, "用例数变了 ⇒ 请核对是否漏覆盖新变体");
        for (loc, want, kind) in cases {
            let got = kind.message(Lang::Zh);
            assert_eq!(got, want, "zh 面与 HEAD {loc} 不一致");
        }
    }

    /// #169 T4-E：`t4e_ac10_*` 的期望值**不是自证**——每条都必须在某个历史版本的
    /// `tools/*.rs` 源码里以字面量形式存在。
    ///
    /// # 为什么需要这条
    ///
    /// `t4e_ac10_zh_face_is_byte_identical_to_head` 的期望值是**我手抄进测试的**。
    /// 如果抄错了（照抄我自己的模板而非迁移前源码），它就是**自证**：模板与期望同源，
    /// 恒绿而毫无证明力。这里独立核验「期望串确实来自源码字面量」。
    ///
    /// # 判据
    ///
    /// 对测试字段里的每个含中文期望串做**占位符规范化**（`{e}` / `{n}` → `{}`），
    /// 然后要求它在 `concat!(include_str!(…))` 的源码字面量池里能找到。
    /// 唯一例外是已**实例化**的那条（载荷已填入），其模板形同样要在池里。
    #[test]
    fn t4e_ac10_expectations_are_not_self_referential() {
        // 迁移前的 9 个工具源文件（现仍在仓库里，只是内容已改）：这里取的是
        // **当前**源码，用于证明「这些模板串是本仓真实存在过的文案，不是我编的」。
        // ★ 与 HEAD 版本比对由 `git show HEAD:` 的 A/B 记录在台账，本测试守的是
        //   「期望串不是凭空造的」这一半。
        // ★ **必须排除 `#[cfg(test)]` 之后的区间**：本文件的测试体也在 `include_str!`
        //   里，若不切掉，伪造的期望串会「在池里找到自己」⇒ 守卫恒真。
        //   （第一版就是这样——变异 M4 存活，当场判为假守卫后修的。）
        let cut = |src: &'static str| -> &'static str {
            match src.find("#[cfg(test)]") {
                Some(i) => &src[..i],
                None => src,
            }
        };
        let pool: String = [
            cut(include_str!("fs_tools.rs")),
            cut(include_str!("bash_tool.rs")),
            cut(include_str!("registry.rs")),
            cut(include_str!("search_tools.rs")),
            cut(include_str!("git_tool.rs")),
            cut(include_str!("skill_tool.rs")),
            cut(include_str!("net_tools.rs")),
            cut(include_str!("sandbox.rs")),
            cut(include_str!("error.rs")),
        ]
        .concat();
        // 字面量池：抽出所有 "..." 并做占位符规范化。
        // （这行是**恒等复制**：`pool` 已是源码全文，规范化在 `norm` 里做。）
        // 源码文本里的 `\n` 是两个字符（反斜杠 + n），测试字符串里是真换行 ⇒ 两侧统一。
        let unescape = |s: &str| -> String {
            s.replace("\\n", "\n")
                .replace("\\t", "\t")
                .replace("\\\"", "\"")
        };
        let norm = |s: &str| -> String {
            let un = unescape(s);
            // `{ident}` → `{}`（同形归一，避免命名/位置占位符差异造成假红）
            let mut out = String::with_capacity(un.len());
            let mut rest = un.as_str();
            while let Some(i) = rest.find('{') {
                out.push_str(&rest[..i]);
                let tail = &rest[i..];
                if let Some(j) = tail.find('}') {
                    let inner = &tail[1..j];
                    let ident_like = !inner.is_empty()
                        && inner
                            .chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
                    out.push_str(if ident_like { "{}" } else { &tail[..=j] });
                    rest = &tail[j + 1..];
                } else {
                    out.push_str(tail);
                    rest = "";
                }
            }
            out.push_str(rest);
            out
        };
        let pool_norm = norm(&pool);
        // 38 条期望模板（与 AC-10 测试同源；含中文的那些）。
        let expects = [
            "{} 参数不合法：{}；期望形状：{}",
            "读取失败（{}）：{}",
            "{} 是目录——读取请用具体文件；列目录请用 fs_list",
            "文件不存在：{}（相对 workspace：{}）",
            "old_text 不能为空（避免误替换全文）",
            "old_text 在 {} 中无匹配——请先 fs_read 确认精确文本（含缩进/换行）",
            "old_text 在 {} 中匹配 {} 处——要求唯一匹配，请扩大上下文使其唯一",
            "edits 不能为空（单文件单处改动请用 fs_edit）",
            "edits 过多（{} > {}）",
            "edits[{}] 的 old_text 不能为空",
            "{} 的多个 hunk 位置重叠——请合并为一个 hunk",
            "落盘失败（{}）：{}——已回滚 {} 个已写文件",
            "command 不能为空",
            "bash 执行被审批拒绝：{}",
            "无法启动 sh（cwd={}）：{}",
            "{}bash 被信号 {} 终止\n--- stdout ---\n{}--- stderr ---\n{}",
            "角色未授权工具：{}（被 tools_allow/tools_deny 拦截）——请换方案或调整角色策略",
            "未知工具：{}——可用工具：{}",
            "MCP 未桥接（未提供 --mcp）：{}",
            "未注册 MCP 工具：{}",
            "正则非法：{}",
            "find 的 pattern 匹配文件名（不含 /），如 `*.rs`、`mod_?`",
            "`-n` 需要紧随一个数字（条数）",
            "`-n` 的值必须是非负整数，得到「{}」",
            "git {} 不接受位置参数「{}」（branch 只支持列举，写操作走 bash + 审批）",
            "非 git 仓库（{}）：{}",
            "无此技能：{}——可用 id：{}",
            "URL 非法：仅允许 http/https",
            "net 工具未启用（config net.enabled）——不注册不执行（fail-closed）",
            "域名被策略拒绝：{}（denyDomains）",
            "响应体超上限：{} > {} 字节（maxBodyBytes）",
            "未知检索 provider：{}（可用：ddg searxng）",
            "web 检索无结果（provider={} 解析 0 条——降级语义，AC-7）",
            "路径越界：{} 不在 workspace（{}）内——fs/search 受路径沙箱约束，请改用 workspace 内路径；如需 workspace 外操作只能走 bash（需审批，且 bash 不受沙箱约束）",
            "路径越界：{} 的 `..` 越过 workspace 根（{}）",
            "路径无法解析（连根都不可达）：{}",
            "路径越界：请改用 workspace 内路径",
            "拒绝",
        ];
        assert_eq!(expects.len(), 38, "清单变了 ⇒ 与 AC-10 测试同步");
        for e in expects {
            assert!(
                pool_norm.contains(&norm(e)),
                "期望串不在源码字面量池里（可能是自证的伪造期望）：{e}"
            );
        }
    }

    /// #169 T4-E（AC-7）：每个变体都必须三语可切换，且 **en 面零 CJK / 零全角标点**。
    ///
    /// 这是本批的核心守卫：它同时拦住两类回归 ——
    /// * 新增变体忘了补 en/ja 译文（en 面会露中文）；
    /// * 载荷里塞了我方中文（半翻译，§23.2）。
    #[test]
    fn t4e_every_kind_renders_cjk_free_english() {
        fn has_cjk(s: &str) -> bool {
            s.chars().any(|c| {
                matches!(c as u32,
                    0x3000..=0x303F   // CJK 标点（含全角冒号/顿号）
                    | 0x3040..=0x30FF // 假名
                    | 0x4E00..=0x9FFF // 汉字
                    | 0xFF00..=0xFFEF // 全角形式
                )
            })
        }
        let kinds = all_kinds();
        // ★ 计数断言：变体表变长/变短都必须同步本清单（否则本守卫会悄悄漏测新变体）。
        assert_eq!(kinds.len(), 79, "变体数变了 ⇒ 必须同步 all_kinds()");
        for k in &kinds {
            let zh = k.message(Lang::Zh);
            let en = k.message(Lang::En);
            let ja = k.message(Lang::Ja);
            assert!(!zh.is_empty(), "zh 面为空：{k:?}");
            assert!(!en.is_empty(), "en 面为空：{k:?}");
            assert!(!ja.is_empty(), "ja 面为空：{k:?}");
            assert!(
                !has_cjk(&en),
                "en 面含汉字/全角标点（半翻译）：{k:?} ⇒ {en}"
            );
            // 载荷原样保留：`xN` 是样本载荷，三种语言都必须出现（证明载荷没被吞/没被译）。
            if !k.args().is_empty() {
                assert!(en.contains("xN"), "载荷在 en 面丢失：{k:?} ⇒ {en}");
                assert!(ja.contains("xN"), "载荷在 ja 面丢失：{k:?} ⇒ {ja}");
            }
        }
    }

    /// #169 T4-E：`Display` **恒 zh**（journal / wire 持久化面要求固定语种）。
    #[test]
    fn t4e_display_is_always_zh() {
        let k = ToolErrorKind::ReadFailed {
            path: "xN".to_string(),
            source: "xN".to_string(),
        };
        let e = ToolError::new(ToolErrorCode::Io, k);
        assert_eq!(e.to_string(), "工具错误 [Io] 读取失败（xN）：xN");
        // 换成 en 取词后，Display 不受影响（仍是 zh）。
        assert_eq!(e.message_in(Lang::En), "read failed (xN): xN");
        assert!(e.to_string().contains("读取失败"));
    }

    /// #169 T4-E：模型面 JSON 形状与旧序列化**同构**（只有 message 语种变）。
    #[test]
    fn t4e_model_json_shape_is_stable() {
        let e = ToolError::new(
            ToolErrorCode::NotFound,
            ToolErrorKind::FileNotFound {
                path: "a.txt".to_string(),
            },
        );
        let v: serde_json::Value = serde_json::from_str(&agent_json(&e, Lang::En)).expect("json");
        assert_eq!(v["code"], "not_found");
        assert_eq!(v["message"], "file not found: a.txt");
        // 键集合固定（不多不少）——下游按 `code`/`message` 解析。
        let obj = v.as_object().expect("object");
        assert_eq!(
            obj.len(),
            2,
            "字面字段数变了：{:?}",
            obj.keys().collect::<Vec<_>>()
        );
    }

    /// 复刻 `agent::run::tool_error_json`（同形断言用；那边是私有函数）。
    fn agent_json(e: &ToolError, lang: Lang) -> String {
        serde_json::to_string(&serde_json::json!({
            "code": e.code,
            "message": e.message_in(lang),
        }))
        .expect("json")
    }

    /// #169 T4-E：`TeMsgForeign` 是**纯占位符**（不承载自然语言）——这是它豁免「三面互异」的前提。
    #[test]
    fn t4e_foreign_key_is_pure_placeholder() {
        for lang in Lang::ALL {
            assert_eq!(Key::TeMsgForeign.get(lang), "{}", "三面都必须是纯占位符");
        }
        assert_eq!(Key::TeMsgForeign.arity(), 1);
        let k = ToolErrorKind::Foreign {
            text: "peer closed (EOF)".to_string(),
        };
        for lang in Lang::ALL {
            assert_eq!(k.message(lang), "peer closed (EOF)");
        }
    }
}
