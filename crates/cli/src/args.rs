//! CLI 解析（裁定 #2：手写，零新依赖——子命令与旗标少）。
//!
//! #99-T2：`--approval-policy <auto|ask|deny|deny-readonly>` 与 `--no-approve`
//! 加入 `-p` 面；优先级链与告警见 core `policy_from_flags`（S3 决策 A）。
use soxbot_core::i18n::{Key, Lang};
use soxbot_runtime::ApprovalPolicy;

/// `runtime` 子命令（§4.3 CLI 面）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSub {
    Start,
    Status,
    Stop,
    Restart,
    Logs,
    /// `runtime dream [--apply] [--max-items N]`：约束库离线复核（P1 / plan-memory-dream）。
    ///
    /// 缺省**只出报告不写库**（默认 dry-run）；`--apply` 才落盘（写前备份）。
    Dream {
        /// `--apply`：复核结果写回 `constraints.json`（先备份 `.bak-<ts>`）。
        apply: bool,
        /// `--max-items N`：本次送模型复核的条目上限（缺省 = core 的
        /// [`soxbot_core::agent::memory_dream::DREAM_MAX_ITEMS`]；超上限截断并在报告标注）。
        max_items: Option<usize>,
    },
}

/// #176 T2：`auth <sub>`（凭据健康检查命令族；纯读面，不改任何状态）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthSub {
    /// `auth list`：逐 provider 报 api/baseUrl/凭据形态（$ENV 引用 / keychain:// / 无鉴权）。
    List,
    /// `auth check`：逐 provider 实际解析凭据；任一缺失 ⇒ exit 1，全健康 ⇒ exit 0。
    Check,
}

/// `models <sub>`（S5/Q15）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelsSub {
    /// `models sync [--url <u>] [--out <file>]`：拉目录生成候选片段（人工审阅合并）。
    Sync {
        /// 聚合平台目录地址（缺省 = models.json 单 provider 的 baseUrl + `/v1/models`）。
        url: Option<String>,
        /// 片段输出文件（缺省 = stdout；`--out` 不直接写 models.json）。
        out: Option<String>,
    },
}

/// `@path` 附件（#132 T4.1）。
///
/// ★ **业主裁定 (b)**：附件只从**裸位置参数**识别；`-p <goal>` 的值**永远**是字面文本。
/// 故 `soxbot -p "@a.md 总结"` **不会**被切成附件（否则 "a.md 总结" 整串会被当成路径吞掉）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// 原样路径（未解析/未校验——沙箱与读取属组装侧，避免两处判定漂移）。
    pub path: String,
}

/// 一个**位置参数**的分类（#132 T4.1）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Positional {
    /// `@path` ⇒ 附件。
    Attachment(Attachment),
    /// `@@x` ⇒ 字面量 `@x`（转义）；进**文本段**。
    Literal(String),
}

/// 把一个位置 token 折进 [`FirstArgs`]（非位置 token 静默忽略——调用方已判过）。
fn fold_positional(into: &mut FirstArgs, token: &str) {
    match classify_positional(token) {
        Some(Positional::Attachment(a)) => into.attachments.push(a),
        Some(Positional::Literal(s)) => into.literals.push(s),
        None => {}
    }
}

/// 裸位置参数的**附件前缀**（#133 T6.6）。
///
/// 帮助面（`help.rs`）与解析器（本函数）**共用同一常量**：帮助若漏写这一面，
/// `help_covers_first_input_face` 断言即红 —— 防「实现了但帮助里没有」。
pub const ATTACHMENT_PREFIX: char = '@';

/// 分类一个**位置** token（#132 T4.1）。
///
/// `None` ⇒ 既不是附件也不是转义文本（调用方按既有「未知参数」处理，行为不变）。
/// 孤立 `@` 也归 `None`（**不猜**路径）。
#[must_use]
pub fn classify_positional(token: &str) -> Option<Positional> {
    if let Some(rest) = token.strip_prefix("@@") {
        return Some(Positional::Literal(format!("@{rest}")));
    }
    match token.strip_prefix(ATTACHMENT_PREFIX) {
        Some(p) if !p.is_empty() => Some(Positional::Attachment(Attachment {
            path: p.to_string(),
        })),
        _ => None,
    }
}

/// 首轮消息的附件与转义文本（#132 T4.1）。
///
/// **顺序语义的真源**：`attachments` 与 `literals` 都按**出现序**保存
/// （组装侧据此拼首轮消息，见 `soxbot_runtime::run::assemble_first_message`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FirstArgs {
    /// `@path` 附件（出现序）。
    pub attachments: Vec<Attachment>,
    /// `@@x` 还原后的位置文本（出现序）。
    pub literals: Vec<String>,
}

/// 解析结果（T9 面；执行循环由 `-p` / TUI 各自承接）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `--init [--force]`：生成/覆写配置（幂等基线不变）。
    Init { force: bool },
    /// `onboard`：首次引导（选供应商 → 填 key/登录 → 选默认模型 → 写 models.json / config.json）。
    Onboard,
    /// `doctor [--export]`：环境自检 + 诊断包（#107-T4）。
    Doctor { export: bool },
    /// `--print-config-schema`：导出 config.json 全量 schema（#101-T4 AC-3）。
    PrintConfigSchema,
    /// `-p "<goal>"` [-a] [--no-approve] [--approval-policy <v>] [--role <name>]：非交互执行。
    RunPrint {
        goal: String,
        policy: ApprovalPolicy,
        role: Option<String>,
        /// 技能面旗（#107-T5）。
        skills: SkillFlags,
        /// MCP 旗面（#108-T3）。
        mcp: McpFlags,
        /// 输出面（#108-T4；缺省 json=现行为零变化）。
        mode: RunMode,
        /// 模型面旗（#124 CLI-3）。
        models: ModelFlags,
        /// 会话面旗（#124 CLI-4）。
        session: SessionFlags,
        /// 系统提示面旗（#124 CLI-5）。
        prompt: PromptFlags,
        /// 工具选择面旗（#124 CLI-6）。
        tools: ToolFlags,
        /// 界面与进程态旗（#124 CLI-7）。
        ui: UiFlags,
        /// daemon 连接面旗（#194 CLI-8）。
        runtime: RuntimeFlags,
        /// 首轮消息附件与转义文本（#132 T4.1）。
        first: FirstArgs,
        /// 解析期告警（#169 T3：**只收集、不渲染**——语种在 `Config::load` 之后才定）。
        warnings: Vec<ParseWarning>,
    },
    /// `runtime <sub>`。
    Runtime(RuntimeSub),
    /// `auth <list|check>`（#176 T2：可编程凭据健康检查；脚本可判 exit code）。
    Auth(AuthSub),
    /// `models sync [--url <u>] [--out <file>]`（S5/Q15：拉目录生成候选片段，人工审阅合并；
    /// 无网络 fail-closed，不写 models.json）。无 `--url` 时从 models.json 单 provider
    /// 的 baseUrl 拼 `/v1/models`；多 provider 时空缺需显式指定。
    Models(ModelsSub),
    /// `config <get|set|list|path|edit>`（#107-T1；操作逻辑居 runtime::config_ops——cli 零新依赖）。
    Config(ConfigAction),
    /// `install <source>`（#107-T2/T3；三源执行居 runtime::installer）。
    Install { source: String },
    /// `update <--all|--skills|--models|--self>`（#107-T3）。
    Update { target: UpdateTarget },
    /// 默认（无参）/ `--role <name>` / `--no-skills` / `--skill <path>`：启动 TUI。
    Tui {
        role: Option<String>,
        /// 技能面旗（#107-T5）。
        skills: SkillFlags,
        /// MCP 旗面（#108-T3）。
        mcp: McpFlags,
        /// 模型面旗（#124 CLI-3）。
        models: ModelFlags,
        /// 会话面旗（#124 CLI-4）。
        session: SessionFlags,
        /// 系统提示面旗（#124 CLI-5）。
        prompt: PromptFlags,
        /// 工具选择面旗（#124 CLI-6）。
        tools: ToolFlags,
        /// 界面与进程态旗（#124 CLI-7）。
        ui: UiFlags,
        /// **#232 M4**：执行核位置（缺省 in-process = 零行为变化）。
        runtime_mode: TuiRuntimeMode,
        /// 解析期告警（#169 T3：**只收集、不渲染**——语种在 `Config::load` 之后才定）。
        warnings: Vec<ParseWarning>,
    },
    /// `--list-models [search]`（#124 CLI-3）：列出 models.json 可用模型并退出。
    ListModels { search: Option<String> },
    /// `--version` / `-V` / `-v`。
    Version,
    /// `--render-gallery [--color]`：渲染画廊（**诊断工具面**）——把文档管道的每种
    /// 段落用内置 mock 数据真实渲染一遍，供人眼逐节验证 + e2e 机械断言（业主 2026-10-28）。
    /// `--color` = 测试模式豁免：强制置位样式开关出 ANSI 档（默认输出零 ANSI，降级红线）。
    RenderGallery { color: bool },
    /// `project [status|policy]`：Project Harness 只读诊断（#229 T10）。
    Project(ProjectAction),
    /// `-h` / `--help`（`topic=None` 为总览；`Some(name)` 为子命令帮助）。
    Help { topic: Option<String> },
}

/// `project` 子命令动作（#229 T10：**只读**诊断面，不落盘、不改状态）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectAction {
    /// 默认：Project Harness 判定层现状总览（T3–T9 的判据与默认阈值）。
    Status,
    /// 策略继承矩阵：四层 × 四类，默认栈的生效结果与来源（AC-8 provenance）。
    Policy,
}

/// `config` 子命令动作（#107-T1 S4 定稿：get/set/list/path/edit）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigAction {
    /// 读取点路径叶值（JSON 形输出；schema 外键 fail-closed）。
    Get(String),
    /// 写入点路径（JSON 字面量优先，失败按字面字符串）；先复验后原子落盘。
    Set(String, String),
    /// 全量键值平铺 + 警告段。
    List,
    /// 打印 config.json 绝对路径。
    Path,
    /// `$EDITOR` 编辑后复验（未设 EDITOR 诚实拒）。
    Edit,
}

/// `update` 目标（#107-T3：--all|--skills|--models|--self；缺目标 fail-closed）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateTarget {
    /// 全部：skills 重拉 + models 回显 + self 回显。
    All,
    /// 按 registry 重拉已安装技能。
    Skills,
    /// models.json 诚实回显（不覆写）。
    Models,
    /// self：版本 + 升级指引，零下载零执行。
    SelfUp,
}

/// 解析错误（**按语言**渲染见 [`ArgsError::message`]）。
///
/// # 为什么**没有** `Display`
///
/// 文案必须**按语言**给出（Epic #169）：`Display` 只有一个签名、拿不到语言 ⇒ 它要么写死
/// 一种语种（= 第二处真源，必然与目录漂移），要么让调用方误以为「打印 #{} 就对了」。
/// 故**刻意不实现** `Display`，由编译器强制每个消费点显式选语言（失败即编译错）。
///
/// # 载荷口径（本片的结构收紧）
///
/// 变体里的 `String` 一律是**不翻译的原样值**（裸 token / 子命令名 / 用户输入的值）；
/// 「一句话 + 参数」的形态由 [`ArgsError::Invalid`] 承载（目录键 + 参数列表）。
/// 此前这两种形态混在同一个 `String` 里，实测已产出畸形报文：
///
/// ```text
/// $ soxbot install
/// soxbot: 未知参数：install 需要源（path:|git:|npm:）——运行 `soxbot --help` 查看全部选项
/// ```
///
/// （`install 需要源…` 是**成句文案**，却被当成「未知参数名」拼进了模板。）结构分开后，
/// 这类报文在**类型层面**不可能再出现。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgsError {
    /// 未知参数（载荷 = **原样 token**，不翻译）。
    UnknownFlag(String),
    MissingGoal,
    MissingRuntimeSub,
    /// 未知 `runtime` 子命令（载荷 = 原样子命令名）。
    UnknownRuntimeSub(String),
    /// `auth` 缺子命令（#176 T2）。
    MissingAuthSub,
    /// `models` 缺子命令（S5/Q15）。
    MissingModelsSub,
    /// 未知 `auth` 子命令（载荷 = 原样子命令名；#176 T2）。
    UnknownAuthSub(String),
    /// `--approval-policy` 缺值。
    MissingPolicyValue,
    /// `--approval-policy` 值非法（载荷 = 原样值；值域：auto|ask|deny|deny-readonly）。
    UnknownPolicyValue(String),
    /// `--max-items` 值非法（载荷 = 原样值；须为正整数；#P1 runtime dream）。
    BadMaxItems(String),
    /// `--thinking` / `--model <..:level>` 档位非法（载荷 = 原样值）。
    BadThinkingLevel(String),
    /// 旗标**已识别但取值/组合非法**（与「未知参数」区分：文案不得误报为未知旗）。
    ///
    /// 载荷 = **目录键 + 渲染参数**（按语言取词后 `render`）。
    Invalid(Key, Vec<String>),
}

impl ArgsError {
    /// 按语言渲染可操作报文（**唯一渲染入口**）。
    ///
    /// # Panics
    ///
    /// [`ArgsError::Invalid`] 的参数个数与键的占位符数不符时 panic（AC-6：宁可响亮失败，
    /// 也不静默把 `{}` 留在界面上）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            ArgsError::UnknownFlag(tok) => Key::ErrUnknownFlag.render(lang, &[tok]),
            ArgsError::MissingGoal => Key::ErrMissingGoal.get(lang).to_string(),
            ArgsError::MissingRuntimeSub => Key::ErrMissingRuntimeSub.get(lang).to_string(),
            ArgsError::UnknownRuntimeSub(sub) => Key::ErrUnknownRuntimeSub.render(lang, &[sub]),
            ArgsError::MissingAuthSub => Key::ErrMissingAuthSub.get(lang).to_string(),
            ArgsError::MissingModelsSub => Key::ErrModelsNeedsSub.get(lang).to_string(),
            ArgsError::UnknownAuthSub(sub) => Key::ErrUnknownAuthSub.render(lang, &[sub]),
            ArgsError::MissingPolicyValue => Key::ErrMissingPolicyValue.get(lang).to_string(),
            ArgsError::UnknownPolicyValue(v) => Key::ErrUnknownPolicyValue.render(lang, &[v]),
            ArgsError::BadMaxItems(v) => Key::ErrBadMaxItems.render(lang, &[v]),
            ArgsError::BadThinkingLevel(v) => {
                let levels = THINKING_LEVELS.join("|");
                Key::ErrBadThinkingLevel.render(lang, &[v, &levels])
            }
            ArgsError::Invalid(key, args) => {
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                key.render(lang, &refs)
            }
        }
    }
}

/// 解析期告警（**只收集、不渲染**；Epic #169 T3）。
///
/// # 为什么不在解析器里直接 `eprintln`
///
/// 语种要到 `config.lang` 读出来才定，而**解析发生在 `Config::load` 之前**——
/// `--init` 前的首次运行根本没有 `config.json`（也是 `--help` 刻意不读 config 的同一条理由）。
/// 在解析期打印就得自己付一次平台探测（macOS `defaults read` 实测 **5–8 ms**，比
/// `--version` 全程 2.5 ms 还慢），且在单测里 spawn 子进程（引入 flaky 面）。
/// 故：**解析器只收集，`main` 在读出 config 后按语言渲染**。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseWarning {
    /// 旗标重复给值（取先出现者）。
    FlagRepeated {
        /// 旗标名（原样，不翻译）。
        flag: String,
        /// 被忽略的值（原样——可能是用户的任意输入）。
        value: String,
    },
    /// 审批策略归并告警（**目录键**直接承载——`core::tools::approval` 与本层同口径）。
    ///
    /// ★ 为什么不是「本层加前缀 + core 给正文」的字符串拼接：那样 en/ja 下会产出
    ///   `warning: --approval-policy 已显式给出…` 这种**半翻译**（英文壳 + 中文芯），
    ///   比不翻更糟。故正文也进目录，此处只携带键。
    Policy(Key),
}

impl ParseWarning {
    /// 按语言渲染（与 [`ArgsError::message`] 同口径的**唯一渲染入口**）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            ParseWarning::FlagRepeated { flag, value } => {
                Key::WarnFlagRepeated.render(lang, &[flag, value])
            }
            ParseWarning::Policy(key) => key.get(lang).to_string(),
        }
    }
}

/// 解析参数（裁定 #2；第一个主 token 决定模式）。
/// 技能面旗（#107-T5 S4：`--skill <path>` 可重复=附加根；`--no-skills`=禁用发现）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillFlags {
    /// `--no-skills`：SkillRoots 全空（发现禁用）。
    pub no_skills: bool,
    /// 附加根清单（追加于 user/workspace 之后）。
    pub extra: Vec<String>,
}

/// 输出面（#108-T4 S4：`--mode <json|rpc>` 仅 -p 面；`--mode tui` 仅 TUI 入口；
/// 与口互斥 fail-closed；缺省 json=现行为零变化）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RunMode {
    /// 事件流 stdout + 契约（现 RunPrint 投影语义——锁定）。
    #[default]
    Json,
    /// daemon 同源 envelope 帧（`[u32 BE length][protobuf]`·`soxbot_protocol::frame`）。
    Rpc,
}

/// 运行面旗面（#194 CLI-8：`--runtime auto|spawn|attach` + `--runtime-url`）。
///
/// 只在 `-p` 面暴露；缺省 `Auto` ⇒ socket 可达即 attach，不可达走既有本地路径（零配置不变）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeFlags {
    /// `--runtime <auto|spawn|attach>`：缺省 `Auto`。
    pub mode: RuntimeAttachMode,
    /// `--runtime-url <socket|host:port>`：attach 目标；缺省 ⇒ 缺省 socket。
    pub url: Option<String>,
}

/// daemon 连接模式（#194 CLI-8）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RuntimeAttachMode {
    /// 缺省：socket 可达 ⇒ attach；不可达 ⇒ 本地路径。
    #[default]
    Auto,
    /// 显式要求 spawn 子进程 daemon，再转 attach。
    Spawn,
    /// 显式要求 attach；不可达 ⇒ fail-loud，不静默回落。
    Attach,
}

/// MCP 旗面（#108-T3 S4：`--mcp <name=path>` 可重复=多 server；`--no-mcp`=整体禁用；
/// 二者互斥 fail-closed；name 走 F4 值域）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpFlags {
    /// `--no-mcp`：MCP 面整体禁用（发现+桥接全跳）。
    pub no_mcp: bool,
    /// server 规格（`name=path` 原样保存；spawn 与握手在消费侧——cmd 层）。
    pub servers: Vec<String>,
}

/// `--mcp <name=path>` 值校验并入列（#108-T3：`=` 必需·两端非空·name 走 F4 值域·
/// 与 `--no-mcp` 互斥 fail-closed）。
fn mcp_push(mcp: &mut McpFlags, val: &str) -> Result<(), ArgsError> {
    if mcp.no_mcp {
        return Err(ArgsError::Invalid(Key::ErrMcpConflictMcpFirst, vec![]));
    }
    let Some((name, path)) = val.split_once('=') else {
        return Err(ArgsError::Invalid(
            Key::ErrMcpNeedsNamePath,
            vec![val.to_string()],
        ));
    };
    if name.is_empty() || path.is_empty() {
        return Err(ArgsError::Invalid(
            Key::ErrMcpEmptyPart,
            vec![val.to_string()],
        ));
    }
    if !soxbot_core::provider::keychain::valid_credential_part(name) {
        return Err(ArgsError::Invalid(
            Key::ErrMcpNameDomain,
            vec![name.to_string()],
        ));
    }
    mcp.servers.push(val.to_string());
    Ok(())
}

/// `--no-mcp` 置位（与已列 server 互斥 fail-closed）。
fn mcp_disable(mcp: &mut McpFlags) -> Result<(), ArgsError> {
    if !mcp.servers.is_empty() {
        return Err(ArgsError::Invalid(Key::ErrMcpConflictNoMcpFirst, vec![]));
    }
    mcp.no_mcp = true;
    Ok(())
}

// ───────────────────────── #124 CLI-4：会话面旗 ─────────────────────────

/// 全部会话旗字面量（不含 `=` 形）——入口判定 + 帮助防漂移断言用。
pub const SESSION_FLAG_NAMES: &[&str] = &[
    "-c",
    "--continue",
    "-r",
    "--resume",
    "--session",
    "--fork",
    "--new",
    "-n",
    "--name",
    "--session-dir",
    "--no-session",
];

/// 取值型会话旗（其余会话旗均不吃值）。
const SESSION_OPT_NAMES: &[&str] = &["--session", "--fork", "-n", "--name", "--session-dir"];

/// 会话面旗（#124 CLI-4）：`-p` 面与 TUI 入口共用。
///
/// 语义与冲突规则**单一真源**在 [`SessionFlags::plan`]——解析期即跑（fail-loud），
/// 不把非法组合留到运行期。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionFlags {
    /// `-c` / `--continue`：恢复**最近活跃**会话。
    pub continue_last: bool,
    /// `-r` / `--resume [<id>]`：`Some(None)` = 无参（TUI 弹选择器）；`Some(Some(v))` = 指定会话。
    pub resume: Option<Option<String>>,
    /// `--session <id|path>`：显式指定会话。
    pub session: Option<String>,
    /// `--fork <id|path>`：从指定会话**分叉**出新会话。
    pub fork: Option<String>,
    /// `--new`：强制新建。
    pub new: bool,
    /// `-n` / `--name <title>`：新建会话的标题。
    pub name: Option<String>,
    /// `--session-dir <dir>`：会话目录覆盖（缺省 `<SOXBOT_HOME>/sessions`）。
    pub session_dir: Option<String>,
    /// `--no-session`：**不落盘**（不建 journal、不写索引）。
    pub no_session: bool,
}

/// 会话引用（`--session` / `--fork` / `-r <v>` 的值解析结果）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRef {
    /// 会话 ID。
    pub id: String,
    /// 值自带目录（`<dir>/<id>.jsonl` 形）时给出；否则 `None`（用 `--session-dir` 或缺省）。
    pub dir: Option<String>,
}

/// 会话选择（**互斥**，由 [`SessionFlags::plan`] 机械决定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionChoice {
    /// 无会话旗：`-p` = 新建；TUI = 首轮新建（**现状零变化**）。
    Auto,
    /// `--new`：显式新建。
    New,
    /// `-c` / `--continue`：恢复最近活跃会话（**无活跃会话 ⇒ fail-loud**，不静默新建）。
    Continue,
    /// `-r`（无参）：TUI 弹选择器；`-p` 面无交互 ⇒ **fail-loud**。
    Picker,
    /// 恢复指定会话。
    Resume(SessionRef),
    /// 从指定会话分叉。
    Fork(SessionRef),
    /// `--no-session`：不落盘。
    NoSession,
}

/// 归并后的会话计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionPlan {
    /// 互斥的会话选择。
    pub choice: SessionChoice,
    /// `--session-dir`（全局覆盖；`None` = 缺省 `<SOXBOT_HOME>/sessions`）。
    pub dir: Option<String>,
    /// `-n` / `--name`（仅对新建/fork 有意义）。
    pub name: Option<String>,
}

/// 值形解析：`<dir>/<id>.jsonl` ⇒ `(Some(dir), id)`；其余 ⇒ `(None, 原值)`。
///
/// **纯逻辑、零 IO**——目录/会话存不存在由消费侧 fail-loud（`SessionStore`）。
fn parse_session_ref(v: &str) -> Result<SessionRef, ArgsError> {
    if v.is_empty() {
        return Err(ArgsError::Invalid(Key::ErrSessionRefEmpty, vec![]));
    }
    if let Some(stem) = v.strip_suffix(".jsonl") {
        let (dir, id) = match stem.rsplit_once('/') {
            Some((d, i)) => (Some(d.to_string()), i.to_string()),
            None => (None, stem.to_string()),
        };
        if id.is_empty() {
            return Err(ArgsError::Invalid(
                Key::ErrSessionPathMissingId,
                vec![v.to_string()],
            ));
        }
        return Ok(SessionRef { id, dir });
    }
    Ok(SessionRef {
        id: v.to_string(),
        dir: None,
    })
}

impl SessionFlags {
    /// 机械归并 + 冲突校验（**单一真源**；两个 parse 循环末各跑一次）。
    ///
    /// 规则：五选一互斥（`-c` / `-r` / `--session` / `--fork` / `--new`）；
    /// `--no-session` 与一切会话选择旗 + `-n` + `--session-dir` 互斥；
    /// `-n` 只对**新建**有意义（既有会话改名走 TUI `/name`）。
    pub fn plan(&self) -> Result<SessionPlan, ArgsError> {
        let selects = [
            ("-c/--continue", self.continue_last),
            ("-r/--resume", self.resume.is_some()),
            ("--session", self.session.is_some()),
            ("--fork", self.fork.is_some()),
            ("--new", self.new),
        ];
        let given: Vec<&str> = selects
            .iter()
            .filter(|(_, on)| *on)
            .map(|(n, _)| *n)
            .collect();
        if given.len() > 1 {
            return Err(ArgsError::Invalid(
                Key::ErrSessionSelectorsConflict,
                vec![given.join(" + ")],
            ));
        }
        if self.no_session {
            let mut bad: Vec<&str> = given.clone();
            if self.name.is_some() {
                bad.push("-n/--name");
            }
            if self.session_dir.is_some() {
                bad.push("--session-dir");
            }
            if !bad.is_empty() {
                return Err(ArgsError::Invalid(
                    Key::ErrNoSessionConflict,
                    vec![bad.join(" + ")],
                ));
            }
            return Ok(SessionPlan {
                choice: SessionChoice::NoSession,
                dir: None,
                name: None,
            });
        }
        if self.name.is_some()
            && (self.continue_last
                || self.resume.is_some()
                || self.session.is_some()
                || self.fork.is_some())
        {
            return Err(ArgsError::Invalid(Key::ErrNameNeedsNewSession, vec![]));
        }
        let choice = if self.new {
            SessionChoice::New
        } else if self.continue_last {
            SessionChoice::Continue
        } else if let Some(v) = &self.session {
            SessionChoice::Resume(parse_session_ref(v)?)
        } else if let Some(r) = &self.resume {
            match r {
                Some(v) => SessionChoice::Resume(parse_session_ref(v)?),
                None => SessionChoice::Picker,
            }
        } else if let Some(v) = &self.fork {
            SessionChoice::Fork(parse_session_ref(v)?)
        } else {
            SessionChoice::Auto
        };
        Ok(SessionPlan {
            choice,
            dir: self.session_dir.clone(),
            name: self.name.clone(),
        })
    }
}

/// 会话旗赋值（不吃值的旗 `value=None`；取值型由调用侧先取好）。
fn session_flag_set(
    flag: &str,
    value: Option<&str>,
    s: &mut SessionFlags,
) -> Result<(), ArgsError> {
    let need = |v: Option<&str>| -> Result<String, ArgsError> {
        v.filter(|x| !x.is_empty())
            .map(str::to_string)
            .ok_or_else(|| ArgsError::Invalid(Key::ErrFlagNeedsValue, vec![flag.to_string()]))
    };
    match flag {
        "-c" | "--continue" => s.continue_last = true,
        "--new" => s.new = true,
        "--no-session" => s.no_session = true,
        "--session" => s.session = Some(need(value)?),
        "--fork" => s.fork = Some(need(value)?),
        "-n" | "--name" => s.name = Some(need(value)?),
        "--session-dir" => s.session_dir = Some(need(value)?),
        other => return Err(ArgsError::UnknownFlag(other.to_string())),
    }
    Ok(())
}

/// 会话旗的 `--flag=value` 形分发（两个 parse 循环共用）。`Ok(true)` = 已处理。
///
/// 注：[`split_eq`] 只认 `--` 长形 ⇒ `-r=`/`-n=` **不是**合法形。
fn session_eq(t: &str, s: &mut SessionFlags) -> Result<bool, ArgsError> {
    let Some((name, val)) = split_eq(t) else {
        return Ok(false);
    };
    if name == "--resume" {
        if val.is_empty() {
            return Err(ArgsError::Invalid(Key::ErrResumeValueEmpty, vec![]));
        }
        s.resume = Some(Some(val.to_string()));
        return Ok(true);
    }
    if SESSION_OPT_NAMES.contains(&name) {
        session_flag_set(name, Some(val), s)?;
        return Ok(true);
    }
    Ok(false)
}

// ───────────────────────── #124 CLI-3：模型面旗 ─────────────────────────

/// 思考档位值域（#124 CLI-3；与 pi 1.0.2 对齐：`off, minimal, low, medium, high, xhigh, max`）。
///
/// ✅ **已端到端接线**（[Issue #126]，[ADR-022]）：值域单一真源在
/// `soxbot_core::provider::thinking::THINKING_LEVELS`（本常量与其同源，防两处漂移）；
/// 编码/归并/失败语义见 ADR-022（openai 面透传 / anthropic 面预算表 + 装不下 fail-loud）。
pub const THINKING_LEVELS: &[&str] = &soxbot_core::provider::thinking::THINKING_LEVELS;

/// 模型面旗（#124 CLI-3）：`-p` 面与 TUI 入口共用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelFlags {
    /// `--provider <name>`（**需与 `--model` 同用**——与 pi 同语义：provider 限定 `--model` 搜索面）。
    pub provider: Option<String>,
    /// `--model <pattern|provider/id[:thinking]>`。
    pub model: Option<String>,
    /// `--thinking <off|minimal|low|medium|high|xhigh|max>`。
    pub thinking: Option<String>,
    /// `--api-key <key>`（**仅内存**；仅影响本次进程，禁落盘/日志）。
    pub api_key: Option<String>,
    /// `--models <patterns>`（逗号分隔，`*` 通配）——限定本会话可选模型集。
    pub models: Option<String>,
    /// `--advisor <provider/model>`（#151；单会话，不写回 config；优先于 `config.advisorModel`）。
    pub advisor: Option<String>,
}

/// 归并后的模型目标（`--provider` + `--model` + `--thinking` 三源合一）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelTarget {
    /// `None` = 沿用 `config.defaultProvider`。
    pub provider: Option<String>,
    /// 空 = 沿用 `config.defaultModel`。
    pub model: String,
    /// `None` = 沿用 `config.defaultThinkingLevel`。
    pub thinking: Option<String>,
    /// **backlog-model-auto-toggle S5（D10）**：`--model auto` —— 开启意图路由的旗标
    ///（不是模型名：`model` 为空、不写 `defaultModel`，只把 `decision.enabled` 翻成 true）。
    ///
    /// **只在启动时应用一次（D12），不每轮重放**：TUI 里之后 `/model <具体模型>` 写盘
    /// `decision.enabled=false` ⇒ 下一轮热读后路由真的关掉，旗标不抢回。
    /// （与 `--offline` 的「每轮重放」不同款：那是一个会话级意图，而 auto 是用户
    /// 可随时在 TUI 里推翻的开关。）
    pub auto: bool,
}

impl ModelFlags {
    /// 归并 `--provider` / `--model` / `--thinking`（#124 CLI-3）。
    ///
    /// - `--provider` 单独出现 ⇒ **fail-loud**（与 pi 同：「Provider to search for --model」）。
    /// - `--model` 内嵌 provider/档位与显式旗**不一致** ⇒ fail-loud（不静默取任一侧）。
    pub fn target(&self) -> Result<ModelTarget, ArgsError> {
        // `--models` 自身合法性：模式段全空（如 ","/" , "）⇒ fail-loud（不当作「全通过」）。
        if let Some(pats) = &self.models
            && pats.split(',').all(|p| p.trim().is_empty())
        {
            return Err(ArgsError::Invalid(Key::ErrModelsEmpty, vec![]));
        }
        let Some(raw) = self.model.as_deref() else {
            if self.provider.is_some() {
                return Err(ArgsError::Invalid(Key::ErrProviderNeedsModel, vec![]));
            }
            return Ok(ModelTarget {
                provider: None,
                model: String::new(),
                thinking: self.thinking.clone(),
                auto: false,
            });
        };
        // **backlog-model-auto-toggle S5（D10/D13）**：`--model auto` 是开路由旗标。
        // 保留字优先于同名真实模型（D2）；`--provider` 同用 ⇒ 拒绝（auto 没有 provider 语义）。
        if raw.trim() == soxbot_runtime::config::AUTO_MODEL {
            if self.provider.is_some() {
                return Err(ArgsError::Invalid(
                    Key::ErrModelAutoWithProvider,
                    vec![soxbot_runtime::config::AUTO_MODEL.to_string()],
                ));
            }
            // `--models` 白名单对 auto 跳过（TC-MAT-5-4：auto 不是模型，不参与白名单匹配）。
            return Ok(ModelTarget {
                provider: None,
                model: String::new(),
                thinking: self.thinking.clone(),
                auto: true,
            });
        }
        let (inline_provider, model, inline_thinking) = split_model_spec(raw);
        let provider = match (self.provider.as_deref(), inline_provider) {
            (Some(p), Some(q)) if p != q => {
                return Err(ArgsError::Invalid(
                    Key::ErrProviderConflictInline,
                    vec![p.to_string(), q.to_string()],
                ));
            }
            (Some(p), _) => Some(p.to_string()),
            (None, q) => q,
        };
        let thinking = match (self.thinking.as_deref(), inline_thinking) {
            (Some(a), Some(b)) if a != b => {
                return Err(ArgsError::Invalid(
                    Key::ErrThinkingConflictInline,
                    vec![a.to_string(), b.to_string()],
                ));
            }
            (Some(a), _) => Some(a.to_string()),
            (None, b) => b,
        };
        // `--models` 白名单：`--model` 必须命中（不静默截到集外——fail-loud）。
        if let Some(pats) = &self.models
            && !model_pattern_match(pats, model)
        {
            return Err(ArgsError::Invalid(
                Key::ErrModelNotInPatterns,
                vec![model.to_string(), pats.to_string()],
            ));
        }
        Ok(ModelTarget {
            provider,
            model: model.to_string(),
            thinking,
            auto: false,
        })
    }
}

/// `provider/id[:thinking]` 拆解（#124 CLI-3）。
///
/// 尾部 `:<level>` **仅在 level 属值域时**切出——避免误伤含 `:` 的模型名。
/// 首个 `/` 前为 provider（两端非空才算，否则整体当模型名）。
fn split_model_spec(spec: &str) -> (Option<String>, &str, Option<String>) {
    let (head, thinking) = match spec.rsplit_once(':') {
        Some((h, lvl)) if THINKING_LEVELS.contains(&lvl) => (h, Some(lvl.to_string())),
        _ => (spec, None),
    };
    match head.split_once('/') {
        Some((p, m)) if !p.is_empty() && !m.is_empty() => (Some(p.to_string()), m, thinking),
        _ => (None, head, thinking),
    }
}

/// 模型面旗名（两条解析路径共用，防两处漂移）。
/// **#124 CLI-7 ①(a)**：`--tui-mode` 取值白名单。
///
/// 其它值 **fail-loud**（不静默落 `regular`——静默会让人以为 `fullscreen` 生效了）。
const TUI_MODE_NAMES: &[&str] = &["regular", "fullscreen"];

/// **#169 T3**：开终端 / 读 config **之前**的轻量窥视——只读 `config.json` 的 `lang`。
///
/// 为什么需要：解析期告警要**按生效语言**渲染，而告警必须在 config 的**完整校验之前**
/// 就打印出去——配置缺失/损坏时告警不得被静默吞掉（旧实现于解析期打印，正是这个语义；
/// 本轮 A/B 实测过：把打印挪到 config 之后，`--role a --role b` 的告警在无 config 时消失）。
///
/// 窥视**不校验、不报错**：读不到 / 坏 JSON / 无该键 / 非字符串 ⇒ `None`
/// （真校验仍由随后的 `Config::load` 负责；`None` 时回落 locale 判定链）。
#[must_use]
pub fn peek_lang(root: &std::path::Path) -> Option<String> {
    let txt = std::fs::read_to_string(root.join("config.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
    v.get("lang")?.as_str().map(str::to_string)
}

/// `--tui-mode` 写槽 + 白名单校验（两面共用，防某一面漏校验）。
/// **#142 DOC-6**：开终端**之前**的轻量窥视——只读 `config.json` 的 `tuiMode`。
///
/// 为什么要窥视而不是直接 `Config::load`：**模式决定终端进入方式**（全屏要进备用屏），
/// 而 config 的**完整校验/报错路径**必须在终端之后（既有契约：无 tty 时报「终端初始化失败」
/// 并 exit 1，config 失败的报错路径则先还原终端）。窥视**不校验、不报错**：读不到 / 坏 JSON /
/// 无该键 / 非字符串 ⇒ `None`（真校验仍由随后的 `Config::load` 负责）。
#[must_use]
pub fn peek_tui_mode(root: &std::path::Path) -> Option<String> {
    let txt = std::fs::read_to_string(root.join("config.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
    v.get("tuiMode")?.as_str().map(str::to_string)
}

/// **#142 DOC-6 / #166-block / D-60**：渲染模式缺省。
///
/// 历史（三次裁定，前两次都翻回 `regular`）：
/// - DOC-6（#148）照 pi `getTuiMode()` 翻成 `fullscreen`；**业主 2026-10-08 实机裁定改回
///   `regular`**——理由：备用屏没有原生回滚缓冲 ⇒ 系统滚轮/搜索/复制都到不了屏上历史，
///   而自绘滚动不跟手（macOS 上每个滚轮事件 1 行）+ 长会话全量重渲染。
/// - #166-block（66f599b）曾临时翻 `fullscreen`（块驱动统一的过渡态）；**业主 2026-10-18
///   再裁定改回 `regular`**——块驱动统一后全屏滚动仍不跟手。
/// - **业主 2026-10-21 裁定翻成 `fullscreen`（ADR-024 D-60）**：两条否决理由**均已消解**——
///   ①「无法检索转录」⇒ `ctrl+shift+f` 屏内搜索已落地（D-31/D-56）；②「滚动不跟手」⇒ P1
///   后滚轮每事件 **0.5–2.5 ms**（原 164 ms）；另选中即复制（OSC 52）已对齐。总账 §5.1 预设的
///   翻转触发点（backlog#2 落地 + PTY 验证通过）已满足 ⇒ 与 pi / codex 缺省一致。
///
/// `regular` 降为**显式 opt-in**（`--tui-mode regular` / `config.tuiMode`）；两档均走块驱动
/// 文档管线（regular 走 commit/draw + 终端原生 scrollback，fullscreen 走 TuiDocument + `leave_dump`）。
/// 缺省取向只影响进不进备用屏；**回退**：把本常量改回 `"regular"` 一行即可。
pub const TUI_MODE_DEFAULT: &str = "fullscreen";

fn tui_mode_set(flag: &str, raw: &str, ui: &mut UiFlags) -> Result<(), ArgsError> {
    if !TUI_MODE_NAMES.contains(&raw) {
        return Err(ArgsError::Invalid(
            Key::ErrTuiModeUnknown,
            vec![flag.to_string(), raw.to_string()],
        ));
    }
    ui.tui_mode = Some(raw.to_string());
    Ok(())
}

const MODEL_FLAG_NAMES: &[&str] = &[
    "--provider",
    "--model",
    "--thinking",
    "--api-key",
    "--models",
    "--advisor",
];

/// `--flag=value` 拆解（仅长形旗）。
fn split_eq(t: &str) -> Option<(&str, &str)> {
    let (f, v) = t.split_once('=')?;
    if f.starts_with("--") {
        Some((f, v))
    } else {
        None
    }
}

/// 模型面旗赋值（`--flag=value` 与 `--flag value` 两形共用；重复取先出现者 + 告警）。
fn model_flag_set(
    flag: &str,
    value: &str,
    m: &mut ModelFlags,
    warnings: &mut Vec<ParseWarning>,
) -> Result<(), ArgsError> {
    let slot = match flag {
        "--provider" => &mut m.provider,
        "--model" => &mut m.model,
        "--thinking" => &mut m.thinking,
        "--api-key" => &mut m.api_key,
        "--advisor" => &mut m.advisor,
        "--models" => &mut m.models,
        other => return Err(ArgsError::UnknownFlag(other.to_string())),
    };
    if flag == "--thinking" && !THINKING_LEVELS.contains(&value) {
        return Err(ArgsError::BadThinkingLevel(value.to_string()));
    }
    if slot.is_some() {
        warnings.push(ParseWarning::FlagRepeated {
            flag: flag.to_string(),
            value: value.to_string(),
        });
        return Ok(());
    }
    *slot = Some(value.to_string());
    Ok(())
}

/// `--models <patterns>` 模式匹配（#124 CLI-3）：逗号分隔多模式；`*` 通配；大小写不敏感。
/// 模式段全空（如 `","`）⇒ `false`（不当作「全通过」——防静默放大可选面）。
#[must_use]
pub fn model_pattern_match(patterns: &str, model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    patterns
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .any(|p| glob_match(&p.to_ascii_lowercase(), &m))
}

/// 极简 glob：仅 `*`（零或多字符）——**手写，零新依赖**（裁定 #2）。
fn glob_match(pat: &str, s: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = s.chars().collect();
    let (mut i, mut j) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while j < t.len() {
        if i < p.len() && p[i] == t[j] {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = i;
            mark = j;
            i += 1;
        } else if star != usize::MAX {
            i = star + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == '*' {
        i += 1;
    }
    i == p.len()
}

/// TUI 入口旗解析（#107-T5）：首 token 已定为 TUI 面；旗可任意组合，未知旗一律拒
/// （行为收紧登记：旧版 `--role` 后的未知旗被静默吞）。
/// 系统提示面旗（#124 CLI-5；口径对齐 pi 的 `--system-prompt`/`--append-system-prompt`/`-nc`）。
///
/// ★ 这里只存**原样值**：`text|path` 解析（含 `@path` 的 fail-loud）属**CLI 侧 IO**，
///   由 `soxbot_runtime::run::resolve_prompt_value` 落地——解析器不做文件读取。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptFlags {
    /// `--system-prompt <文本|路径>`：**覆盖** base system prompt。
    pub system_prompt: Option<String>,
    /// `--append-system-prompt <文本|路径>`：追加到 base system prompt 之后。
    pub append_system_prompt: Option<String>,
    /// `-nc` / `--no-context-files`：**不发现** `AGENTS.md` 家族上下文文件。
    pub no_context_files: bool,
}

/// 工具选择面旗（#124 CLI-6；口径对齐 pi 的 `-t/--tools` / `-xt/--exclude-tools` /
/// `-nt/--no-tools` / `-nbt/--no-builtin-tools`）。
///
/// ★ 名字合法性在**解析期** fail-loud（[`soxbot_core::tools::registry::cli_name_known`]）：
///   未知名字静默忽略 = 用户以为限制住了工具，其实**一点没限制**。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolFlags {
    /// `-t` / `--tools <csv>`：名字白名单（**替换**缺省选择）。
    /// 重复给出 ⇒ **并集**（`-t a -t b` ≡ `-t a,b`）。
    pub tools: Option<Vec<String>>,
    /// `-xt` / `--exclude-tools <csv>`：名字黑名单（**最后生效**，压过一切白名单）；重复 ⇒ 并集。
    pub exclude: Vec<String>,
    /// `-nt` / `--no-tools`：全禁（含 MCP 动态工具）。
    pub no_tools: bool,
    /// `-nbt` / `--no-builtin-tools`：禁 native 内置、**保留** MCP 动态工具。
    pub no_builtin: bool,
}

/// 逗号分隔工具名 → 逐名**校验**并入集：未知名字 fail-loud；空名单 fail-loud（不静默全禁）。
fn tool_names_push(flag: &str, raw: &str, out: &mut Vec<String>) -> Result<(), ArgsError> {
    let mut any = false;
    for part in raw.split(',') {
        let n = part.trim();
        if n.is_empty() {
            continue;
        }
        if !soxbot_core::tools::registry::cli_name_known(n) {
            return Err(ArgsError::Invalid(
                Key::ErrToolUnknown,
                vec![
                    flag.to_string(),
                    n.to_string(),
                    soxbot_core::tools::registry::tool_names().join(" / "),
                ],
            ));
        }
        out.push(n.to_string());
        any = true;
    }
    if !any {
        return Err(ArgsError::Invalid(
            Key::ErrToolsEmpty,
            vec![flag.to_string()],
        ));
    }
    Ok(())
}

/// 界面与进程态旗（#124 CLI-7；口径对齐 pi 的 `--theme` / `--no-themes` /
/// `--verbose` / `--offline`）。
///
/// ★ **如实登记的差异**：pi 的 `--theme` 收**路径**（加载主题文件/目录）、
///   `--use-theme <name[/name]>` 才是按名选择；本仓 `--theme` 收**名字**
///   （`dark` / `light` / `system` / `themes/<name>.json` 的 `<name>`，与
///   `config.theme`、`/theme` 同一词汇表）——见 `cli-surface.md` §6.3。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiFlags {
    /// `--theme <名称>`：覆盖 `config.theme`（启动期生效；TUI 内仍可用 `/theme` 热切）。
    pub theme: Option<String>,
    /// `--use-theme <名称>`：**`--theme` 的别名**（业主 #124 CLI-7 裁定 ②(a)）。
    /// 对齐 pi：pi 侧 `--theme` 收**路径**、`--use-theme` 收**名字**；本仓 `--theme` 本就收名字
    /// ⇒ 二者写**同一槽**（见 [`UiFlags::theme_name`]）。
    pub use_theme: Option<String>,
    /// `--no-themes`：忽略 `config.theme` 且**不读** `themes/` 目录（显式 `--theme` 仍生效）。
    pub no_themes: bool,
    /// `--verbose`：启动期把**解析后的关键状态**打到 stderr（人读；不改行为）。
    pub verbose: bool,
    /// `--offline`：本进程**强制** `net.enabled=false`（≡ 关掉 net 组工具）。
    pub offline: bool,
    /// **#124 CLI-7 ①(a)** `--tui-mode <regular|fullscreen>`：渲染模式。
    /// 解析期**白名单校验**（其它值 fail-loud）；缺省 `None` ⇒ `fullscreen`（ADR-024 D-60）。
    /// 存原样**字符串**：本结构属 CLI 解析层，不引入渲染层类型（映射在 bin 侧一行）。
    pub tui_mode: Option<String>,
    /// **#196 M3（Q3A+flag）**：`--dangerously-bypass`——沙盒放宽（fs/search/git
    /// 三组放行任意路径；bash 本就不校验——裁定 C）。**仅显式旗标启用**：
    /// 缺省 `false` 零变化；启动时打印横幅警告（防误触）。不进 Config、不落盘。
    pub dangerously_bypass: bool,
}

impl UiFlags {
    /// 解析后的主题名（`--theme` / `--use-theme` 同一槽）。
    ///
    /// 两者**同给且不一致** ⇒ **fail-loud**（不静默择一——静默择一会让人以为另一个旗生效了）。
    pub fn theme_name(&self) -> Result<Option<&str>, ArgsError> {
        match (&self.theme, &self.use_theme) {
            (Some(a), Some(b)) if a != b => Err(ArgsError::Invalid(
                Key::ErrThemeAliasConflict,
                vec![a.to_string(), b.to_string()],
            )),
            (Some(a), _) => Ok(Some(a)),
            (None, Some(b)) => Ok(Some(b)),
            (None, None) => Ok(None),
        }
    }

    /// 本次**生效**的主题名（纯逻辑，供 bin 侧一行调用——启动路径不重复实现口径）：
    /// `--theme`/`--use-theme` > （`--no-themes` ⇒ `system`）> `config.theme` > `system`。
    pub fn effective_theme(&self, cfg_theme: Option<&str>) -> Result<String, ArgsError> {
        Ok(match (self.theme_name()?, self.no_themes) {
            (Some(t), _) => t.to_string(),
            (None, true) => "system".to_string(),
            (None, false) => cfg_theme.unwrap_or("system").to_string(),
        })
    }

    /// **#124 CLI-7 ①(a)**：生效渲染模式名（解析期已白名单校验 ⇒ 缺省 `fullscreen`）。
    /// **#142 DOC-6 / D-60**：渲染模式**生效名**——`--tui-mode` > `config.tuiMode` > 缺省 `fullscreen`；
    /// **缺省与未知值一律落 [`TUI_MODE_DEFAULT`]**（业主 2026-10-21 裁定 A）：口径统一——
    /// 「不知道你要什么，就按缺省来」。注意 `--tui-mode 乱写` 是**解析期 fail-loud**（报错退出），
    /// 走不到这里；只有 **config.tuiMode 的未知值**静默回落到缺省。
    /// 历史：2026-10-08 / 2026-10-18 两次业主裁定缺省 `regular` 时，未知值也落 `regular`
    /// （当时理由是「备用屏是退化方向，配置写错不得静默切进去」）；缺省本身翻转后该理由的前提
    /// 不再成立 ⇒ 改为「未知值 = 缺省值」。
    #[must_use]
    pub fn tui_mode_effective(&self, from_config: Option<&str>) -> &'static str {
        match self.tui_mode.as_deref().or(from_config) {
            Some("fullscreen") => "fullscreen",
            Some("regular") => "regular",
            // 缺省与未知值一律落 `TUI_MODE_DEFAULT`（D-60 裁定 A）：不静默择一个「第三种」
            // 语义——未知值就是「没说要什么」⇒ 跟缺省一致。
            _ => TUI_MODE_DEFAULT,
        }
    }

    pub fn tui_mode_name(&self) -> &str {
        self.tui_mode.as_deref().unwrap_or(TUI_MODE_DEFAULT)
    }

    /// 是否给了**只影响 TUI** 的旗（`-p` 面据此如实提示「本次不生效」，不静默）。
    pub fn touches_ui_only(&self) -> bool {
        self.theme.is_some()
            || self.use_theme.is_some()
            || self.no_themes
            || self.tui_mode.is_some()
    }
}

/// TUI 入口旗集合（#107-T5 / #108-T3 / #124 CLI-3 / #124 CLI-4）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TuiFlags {
    /// `--role <name>`。
    pub role: Option<String>,
    /// 技能面旗。
    pub skills: SkillFlags,
    /// MCP 旗面。
    pub mcp: McpFlags,
    /// 模型面旗（#124 CLI-3）。
    pub models: ModelFlags,
    /// 会话面旗（#124 CLI-4）。
    pub session: SessionFlags,
    /// 系统提示面旗（#124 CLI-5）。
    pub prompt: PromptFlags,
    /// 工具选择面旗（#124 CLI-6）。
    pub tools: ToolFlags,
    /// 界面与进程态旗（#124 CLI-7）。
    pub ui: UiFlags,
    /// **#232 M4**：执行核位置（`in-process` 缺省 / `protocol` 走 daemon）。
    ///
    /// 缺省 `InProcess` ⇒ **零行为变化**（TUI 仍进程内直调 `run_once_in_session`）。
    /// `Protocol` ⇒ TUI 作为协议客户端（执行核在 daemon 进程内）。
    pub runtime_mode: TuiRuntimeMode,
    /// 解析期告警（#169 T3：**只收集、不渲染**）。
    pub warnings: Vec<ParseWarning>,
}

/// **#232 M4**：TUI 的执行核位置（Issue §4.6 的回退口）。
///
/// * `InProcess`（缺省）——今天的行为：TUI 进程内直调 `run_once_in_session`；
/// * `Protocol`——执行核在 daemon 进程内，TUI 经协议发 `RunStart` 收事件流。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TuiRuntimeMode {
    /// 缺省：进程内直驱（零行为变化 + 回退口）。
    #[default]
    InProcess,
    /// 经协议（`--runtime-mode protocol`）。
    Protocol,
}

fn parse_tui_flags(
    first: &str,
    it: &mut std::iter::Peekable<std::slice::Iter<'_, String>>,
) -> Result<TuiFlags, ArgsError> {
    let mut role: Option<String> = None;
    let mut flags = SkillFlags::default();
    let mut mcp = McpFlags::default();
    let mut models = ModelFlags::default();
    let mut session = SessionFlags::default();
    let mut prompt = PromptFlags::default();
    let mut tools = ToolFlags::default();
    let mut ui = UiFlags::default();
    let mut runtime_mode = TuiRuntimeMode::InProcess;
    let mut warnings: Vec<ParseWarning> = Vec::new();
    let mut tokens: Vec<String> = vec![first.to_string()];
    tokens.extend(it.cloned());
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].clone();
        match t.as_str() {
            "--role" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(
                        Key::ErrFlagNeedsValue,
                        vec!["--role".to_string()],
                    ));
                };
                role = Some(v.clone());
            }
            s if s.starts_with("--role=") => role = Some(s["--role=".len()..].to_string()),
            // **#232 M4**：执行核位置（缺省 in-process = 零行为变化）。
            "--runtime-mode" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(
                        Key::ErrFlagNeedsValue,
                        vec!["--runtime-mode".to_string()],
                    ));
                };
                runtime_mode = match v.as_str() {
                    "in-process" => TuiRuntimeMode::InProcess,
                    "protocol" => TuiRuntimeMode::Protocol,
                    other => {
                        return Err(ArgsError::Invalid(
                            Key::ErrFlagNeedsValue,
                            vec![format!("--runtime-mode {other}（in-process|protocol）")],
                        ));
                    }
                };
            }
            "--no-skills" => flags.no_skills = true,
            "--skill" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(
                        Key::ErrFlagNeedsValue,
                        vec!["--skill".to_string()],
                    ));
                };
                flags.extra.push(v.clone());
            }
            s if s.starts_with("--skill=") => {
                flags.extra.push(s["--skill=".len()..].to_string());
            }
            "--mcp" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(
                        Key::ErrFlagNeedsValue,
                        vec!["--mcp".to_string()],
                    ));
                };
                mcp_push(&mut mcp, v)?;
            }
            s if s.starts_with("--mcp=") => mcp_push(&mut mcp, &s["--mcp=".len()..])?,
            "--no-mcp" => mcp_disable(&mut mcp)?,
            "--system-prompt" | "--append-system-prompt" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(Key::ErrFlagNeedsValue, vec![t.clone()]));
                };
                if t == "--system-prompt" {
                    prompt.system_prompt = Some(v.clone());
                } else {
                    prompt.append_system_prompt = Some(v.clone());
                }
            }
            s if s.starts_with("--system-prompt=") => {
                prompt.system_prompt = Some(s["--system-prompt=".len()..].to_string());
            }
            s if s.starts_with("--append-system-prompt=") => {
                prompt.append_system_prompt =
                    Some(s["--append-system-prompt=".len()..].to_string());
            }
            "-nc" | "--no-context-files" => prompt.no_context_files = true,
            "-t" | "--tools" | "-xt" | "--exclude-tools" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(Key::ErrFlagNeedsValue, vec![t.clone()]));
                };
                let list = if t == "-t" || t == "--tools" {
                    tools.tools.get_or_insert_with(Vec::new)
                } else {
                    &mut tools.exclude
                };
                tool_names_push(&t, v, list)?;
            }
            s if s.starts_with("--tools=") => {
                let list = tools.tools.get_or_insert_with(Vec::new);
                tool_names_push("--tools", &s["--tools=".len()..], list)?;
            }
            s if s.starts_with("--exclude-tools=") => {
                tool_names_push(
                    "--exclude-tools",
                    &s["--exclude-tools=".len()..],
                    &mut tools.exclude,
                )?;
            }
            "-nt" | "--no-tools" => tools.no_tools = true,
            "-nbt" | "--no-builtin-tools" => tools.no_builtin = true,
            "--theme" | "--use-theme" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(Key::ErrFlagNeedsValue, vec![t.clone()]));
                };
                match t.as_str() {
                    "--theme" => ui.theme = Some(v.clone()),
                    _ => ui.use_theme = Some(v.clone()),
                }
            }
            s if s.starts_with("--theme=") => {
                ui.theme = Some(s["--theme=".len()..].to_string());
            }
            s if s.starts_with("--use-theme=") => {
                ui.use_theme = Some(s["--use-theme=".len()..].to_string());
            }
            "--tui-mode" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(
                        Key::ErrFlagNeedsValue,
                        vec!["--tui-mode".to_string()],
                    ));
                };
                tui_mode_set("--tui-mode", v, &mut ui)?;
            }
            s if s.starts_with("--tui-mode=") => {
                tui_mode_set("--tui-mode", &s["--tui-mode=".len()..], &mut ui)?;
            }
            // **#232 M4**：`--runtime-mode=<v>` 等号形（与空格形同语义）。
            s if s.starts_with("--runtime-mode=") => {
                runtime_mode = match &s["--runtime-mode=".len()..] {
                    "in-process" => TuiRuntimeMode::InProcess,
                    "protocol" => TuiRuntimeMode::Protocol,
                    other => {
                        return Err(ArgsError::Invalid(
                            Key::ErrFlagNeedsValue,
                            vec![format!("--runtime-mode {other}（in-process|protocol）")],
                        ));
                    }
                };
            }
            "--no-themes" => ui.no_themes = true,
            "--verbose" => ui.verbose = true,
            "--offline" => ui.offline = true,
            // #196 M3：TUI 面 `--dangerously-bypass`（与 -p 面同源；缺省 false 零变化）。
            "--dangerously-bypass" => ui.dangerously_bypass = true,
            "-c" | "--continue" | "--new" | "--no-session" => {
                session_flag_set(&t, None, &mut session)?;
            }
            "-r" | "--resume" => {
                // 可选值：下一 token **存在且非旗形**才算值（与 `--list-models` 同口径）。
                let takes = tokens.get(i + 1).is_some_and(|n| !n.starts_with('-'));
                session.resume = Some(if takes {
                    i += 1;
                    tokens.get(i).cloned()
                } else {
                    None
                });
            }
            _ if SESSION_OPT_NAMES.contains(&t.as_str()) => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(Key::ErrFlagNeedsValue, vec![t.clone()]));
                };
                session_flag_set(&t, Some(v), &mut session)?;
            }
            "--mode" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::Invalid(
                        Key::ErrFlagNeedsValue,
                        vec!["--mode".to_string()],
                    ));
                };
                if v != "tui" {
                    return Err(ArgsError::Invalid(
                        Key::ErrModeOnlyPrintFace,
                        vec![v.to_string()],
                    ));
                }
            }
            s if s.starts_with("--mode=") => {
                let raw = &s["--mode=".len()..];
                if raw != "tui" {
                    return Err(ArgsError::Invalid(
                        Key::ErrModeOnlyPrintFace,
                        vec![raw.to_string()],
                    ));
                }
            }
            other => {
                if session_eq(other, &mut session)? {
                    // #124 CLI-4：会话旗 `--flag=value` 形已处理。
                } else if let Some((f, val)) = split_eq(other)
                    && MODEL_FLAG_NAMES.contains(&f)
                {
                    model_flag_set(f, val, &mut models, &mut warnings)?;
                } else if MODEL_FLAG_NAMES.contains(&other) {
                    i += 1;
                    let Some(val) = tokens.get(i) else {
                        return Err(ArgsError::Invalid(
                            Key::ErrFlagNeedsValue,
                            vec![other.to_string()],
                        ));
                    };
                    model_flag_set(other, val, &mut models, &mut warnings)?;
                } else {
                    return Err(ArgsError::UnknownFlag(other.to_string()));
                }
            }
        }
        i += 1;
    }
    // #124 CLI-3：归并校验前移（--provider 单独出现 / 与内嵌 provider·档位冲突 ⇒ fail-loud）。
    let _ = models.target()?;
    // #124 CLI-4：会话旗冲突校验同样前移（互斥组合在解析期就炸）。
    let _ = session.plan()?;
    Ok(TuiFlags {
        role,
        skills: flags,
        mcp,
        models,
        session,
        prompt,
        tools,
        ui,
        runtime_mode,
        warnings,
    })
}

pub fn parse_args<I>(args: I) -> Result<Command, ArgsError>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let argv: Vec<String> = args.into_iter().map(|a| a.as_ref().to_string()).collect();
    // 帮助优先（#124 CLI-2）：任一位置出现 -h/--help ⇒ 帮助（子命令面给该子命令的帮助）。
    if argv.iter().any(|a| a == "-h" || a == "--help") {
        let topic = match argv.first().map(String::as_str) {
            Some("runtime") => Some("runtime"),
            Some("doctor") => Some("doctor"),
            Some("project") => Some("project"),
            Some("config") => Some("config"),
            Some("install") => Some("install"),
            Some("update") => Some("update"),
            Some("onboard") => Some("onboard"),
            Some("--init") => Some("init"),
            _ => None,
        };
        return Ok(Command::Help {
            topic: topic.map(str::to_string),
        });
    }
    // #132 T4.1：先摘掉**前导位置参数**（`@path` / `@@literal`），再按第一个非位置 token 分派。
    // ★ 仅当后面跟 `-p`/`--print` 时它们才是首轮消息附件；否则保持既有「未知参数」行为
    //   （否则 `soxbot @a.md` 会静默进 TUI —— 那是行为变化，不是本 Issue 目标）。
    let mut it = argv.iter().peekable();
    let mut leading: Vec<String> = Vec::new();
    let mut first = it.next();
    while let Some(t) = first {
        if classify_positional(t).is_some() {
            leading.push(t.clone());
            first = it.next();
        } else {
            break;
        }
    }
    if !leading.is_empty() && !matches!(first.map(String::as_str), Some("-p" | "--print")) {
        return Err(ArgsError::UnknownFlag(leading[0].clone()));
    }
    let Some(first) = first else {
        return Ok(Command::Tui {
            role: None,
            skills: SkillFlags::default(),
            mcp: McpFlags::default(),
            models: ModelFlags::default(),
            session: SessionFlags::default(),
            prompt: PromptFlags::default(),
            tools: ToolFlags::default(),
            ui: UiFlags::default(),
            runtime_mode: TuiRuntimeMode::InProcess,
            warnings: Vec::new(),
        }); // 无参 = 默认 TUI
    };
    // TUI 入口旗（#107-T5；#124 CLI-4 扩会话面）：可任意组合进 TUI。
    if matches!(
        first.as_str(),
        "--role"
            | "--no-skills"
            | "--skill"
            | "--mcp"
            | "--no-mcp"
            | "--mode"
            | "-c"
            | "--continue"
            | "-r"
            | "--resume"
            | "--new"
            | "--no-session"
            | "--session"
            | "--fork"
            | "-n"
            | "--name"
            | "--session-dir"
            | "-nc"
            | "--no-context-files"
            | "--system-prompt"
            | "--append-system-prompt"
            | "-t"
            | "--tools"
            | "-xt"
            | "--exclude-tools"
            | "-nt"
            | "--no-tools"
            | "-nbt"
            | "--no-builtin-tools"
            | "--theme"
            | "--use-theme"
            | "--no-themes"
            | "--verbose"
            | "--offline"
            | "--tui-mode"
            | "--dangerously-bypass"
            | "--runtime-mode"
    ) || MODEL_FLAG_NAMES.contains(&first.as_str())
        || first.starts_with("--role=")
        || first.starts_with("--skill=")
        || first.starts_with("--mcp=")
        || first.starts_with("--mode=")
        || first.starts_with("--system-prompt=")
        || first.starts_with("--append-system-prompt=")
        || first.starts_with("--tools=")
        || first.starts_with("--exclude-tools=")
        || first.starts_with("--theme=")
        || first.starts_with("--use-theme=")
        || first.starts_with("--tui-mode=")
        || first.starts_with("--runtime-mode=")
        || split_eq(first)
            .is_some_and(|(f, _)| MODEL_FLAG_NAMES.contains(&f) || SESSION_FLAG_NAMES.contains(&f))
    {
        let f = parse_tui_flags(first, &mut it)?;
        return Ok(Command::Tui {
            role: f.role,
            skills: f.skills,
            mcp: f.mcp,
            models: f.models,
            session: f.session,
            prompt: f.prompt,
            tools: f.tools,
            ui: f.ui,
            runtime_mode: f.runtime_mode,
            warnings: f.warnings,
        });
    }
    match first.as_str() {
        // **#124 CLI-8 附录**：`--` 只对**有位置参数**的面有意义（本仓 = `-p`）。
        // TUI 面无位置参数 ⇒ 显式 fail-loud，不静默吞掉（静默会让人以为「后面的旗被当文本了」）。
        "--" => Err(ArgsError::Invalid(Key::ErrDoubleDashOnlyPrintFace, vec![])),
        "--version" | "-V" | "-v" => Ok(Command::Version),
        "--render-gallery" => {
            let mut color = false;
            for extra in it.by_ref() {
                match extra.as_str() {
                    "--color" => color = true,
                    other => return Err(ArgsError::UnknownFlag(other.to_string())),
                }
            }
            Ok(Command::RenderGallery { color })
        }
        "--init" => {
            let mut force = false;
            for extra in it.by_ref() {
                match extra.as_str() {
                    "--force" => force = true,
                    other => return Err(ArgsError::UnknownFlag(other.to_string())),
                }
            }
            Ok(Command::Init { force })
        }
        "onboard" => {
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Onboard)
        }
        "project" => {
            // #229 T10：只读诊断子命令（默认 status；policy 看策略继承矩阵）。
            let action = match it.next().map(String::as_str) {
                None | Some("status") => ProjectAction::Status,
                Some("policy") => ProjectAction::Policy,
                Some(other) => return Err(ArgsError::UnknownFlag(other.to_string())),
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Project(action))
        }
        "doctor" => {
            let mut export = false;
            for extra in it.by_ref() {
                match extra.as_str() {
                    "--export" => export = true,
                    other => return Err(ArgsError::UnknownFlag(other.to_string())),
                }
            }
            Ok(Command::Doctor { export })
        }
        "--print-config-schema" => {
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::PrintConfigSchema)
        }
        // #124 CLI-3：列出 models.json 可用模型（可选 fuzzy search）后退出。
        "--list-models" => {
            let rest: Vec<String> = it.cloned().collect();
            // 首 token 非旗形 ⇒ 当 search；否则任何剩余 token（含旗形）都 **fail-loud**——
            // 不得静默吞掉（否则 `--list-models --provider x` 会当成无参调用而成功）。
            let (search, extra) = match rest.split_first() {
                Some((v, tail)) if !v.starts_with('-') => (Some(v.clone()), tail),
                _ => (None, rest.as_slice()),
            };
            if let Some(e) = extra.first() {
                return Err(ArgsError::UnknownFlag(e.clone()));
            }
            Ok(Command::ListModels { search })
        }
        "-p" | "--print" => {
            let Some(goal) = it.next() else {
                return Err(ArgsError::MissingGoal);
            };
            // **#124 CLI-8 附录 · `--`（结束选项解析）**：`-p -- <目标>` ⇒ 目标本体
            // 可以是**以 `-` 开头的字面文本**（否则 `-p --foo` 会被当未知旗拒掉）。
            let goal = if goal == "--" {
                match it.next() {
                    Some(g) => g,
                    None => return Err(ArgsError::MissingGoal),
                }
            } else {
                goal
            };
            let mut auto_approve = false;
            let mut no_approve = false;
            // 同旗标重复给值 ⇒ 取先出现者 + 告警（S3 决策 A 的「同级」语义）。
            let mut explicit: Option<ApprovalPolicy> = None;
            let mut role: Option<String> = None;
            let mut skills = SkillFlags::default();
            let mut mcp = McpFlags::default();
            let mut out_mode = RunMode::Json;
            let mut models = ModelFlags::default();
            // #124 CLI-4：会话面旗。
            let mut session = SessionFlags::default();
            // #132 T4.1：附件/转义文本（前导位置参数 + `-p` 之后出现的都收）。
            let mut first_args = FirstArgs::default();
            // #124 CLI-5：系统提示面旗。
            let mut prompt = PromptFlags::default();
            // #124 CLI-6：工具选择面旗。
            let mut tools = ToolFlags::default();
            // #124 CLI-7：界面与进程态旗。
            let mut ui = UiFlags::default();
            // #194 CLI-8：daemon 连接面旗。
            let mut runtime = RuntimeFlags::default();
            // #169 T3：解析期告警（只收集、不渲染——语种在 config 读出后才定）。
            let mut warnings: Vec<ParseWarning> = Vec::new();
            for t in &leading {
                fold_positional(&mut first_args, t);
            }
            while let Some(rest) = it.next() {
                match rest.as_str() {
                    "--system-prompt" | "--append-system-prompt" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec![rest.clone()],
                            ));
                        };
                        if rest == "--system-prompt" {
                            prompt.system_prompt = Some(v.clone());
                        } else {
                            prompt.append_system_prompt = Some(v.clone());
                        }
                    }
                    s if s.starts_with("--system-prompt=") => {
                        prompt.system_prompt = Some(s["--system-prompt=".len()..].to_string());
                    }
                    s if s.starts_with("--append-system-prompt=") => {
                        prompt.append_system_prompt =
                            Some(s["--append-system-prompt=".len()..].to_string());
                    }
                    "-nc" | "--no-context-files" => prompt.no_context_files = true,
                    "-t" | "--tools" | "-xt" | "--exclude-tools" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec![rest.clone()],
                            ));
                        };
                        let list = if rest == "-t" || rest == "--tools" {
                            tools.tools.get_or_insert_with(Vec::new)
                        } else {
                            &mut tools.exclude
                        };
                        tool_names_push(rest, v, list)?;
                    }
                    s if s.starts_with("--tools=") => {
                        let list = tools.tools.get_or_insert_with(Vec::new);
                        tool_names_push("--tools", &s["--tools=".len()..], list)?;
                    }
                    s if s.starts_with("--exclude-tools=") => {
                        tool_names_push(
                            "--exclude-tools",
                            &s["--exclude-tools=".len()..],
                            &mut tools.exclude,
                        )?;
                    }
                    "-nt" | "--no-tools" => tools.no_tools = true,
                    "-nbt" | "--no-builtin-tools" => tools.no_builtin = true,
                    "--theme" | "--use-theme" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec![rest.clone()],
                            ));
                        };
                        match rest.as_str() {
                            "--theme" => ui.theme = Some(v.clone()),
                            _ => ui.use_theme = Some(v.clone()),
                        }
                    }
                    s if s.starts_with("--theme=") => {
                        ui.theme = Some(s["--theme=".len()..].to_string());
                    }
                    s if s.starts_with("--use-theme=") => {
                        ui.use_theme = Some(s["--use-theme=".len()..].to_string());
                    }
                    "--tui-mode" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec!["--tui-mode".to_string()],
                            ));
                        };
                        tui_mode_set("--tui-mode", v, &mut ui)?;
                    }
                    s if s.starts_with("--tui-mode=") => {
                        tui_mode_set("--tui-mode", &s["--tui-mode=".len()..], &mut ui)?;
                    }
                    "--no-themes" => ui.no_themes = true,
                    "--verbose" => ui.verbose = true,
                    "--offline" => ui.offline = true,
                    // #196 M3：`-p` 面 `--dangerously-bypass`（同 TUI 面，Q3A）。
                    "--dangerously-bypass" => ui.dangerously_bypass = true,
                    "--runtime" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec!["--runtime".to_string()],
                            ));
                        };
                        runtime.mode = match v.as_str() {
                            "auto" => RuntimeAttachMode::Auto,
                            "spawn" => RuntimeAttachMode::Spawn,
                            "attach" => RuntimeAttachMode::Attach,
                            other => {
                                return Err(ArgsError::Invalid(
                                    Key::ErrFlagNeedsValue,
                                    vec![format!("--runtime {other}（auto|spawn|attach）")],
                                ));
                            }
                        };
                    }
                    s if s.starts_with("--runtime=") => {
                        let v = &s["--runtime=".len()..];
                        runtime.mode = match v {
                            "auto" => RuntimeAttachMode::Auto,
                            "spawn" => RuntimeAttachMode::Spawn,
                            "attach" => RuntimeAttachMode::Attach,
                            other => {
                                return Err(ArgsError::Invalid(
                                    Key::ErrFlagNeedsValue,
                                    vec![format!("--runtime {other}（auto|spawn|attach）")],
                                ));
                            }
                        };
                    }
                    "--runtime-url" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec!["--runtime-url".to_string()],
                            ));
                        };
                        runtime.url = Some(v.clone());
                    }
                    s if s.starts_with("--runtime-url=") => {
                        runtime.url = Some(s["--runtime-url=".len()..].to_string());
                    }
                    "-a" => auto_approve = true,
                    "--no-approve" => no_approve = true,
                    "--no-skills" => skills.no_skills = true,
                    "--skill" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec!["--skill".to_string()],
                            ));
                        };
                        skills.extra.push(v.clone());
                    }
                    "--mcp" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec!["--mcp".to_string()],
                            ));
                        };
                        mcp_push(&mut mcp, v)?;
                    }
                    v if v.starts_with("--mcp=") => {
                        mcp_push(&mut mcp, &v["--mcp=".len()..])?;
                    }
                    "--no-mcp" => mcp_disable(&mut mcp)?,
                    "-c" | "--continue" | "--new" | "--no-session" => {
                        session_flag_set(rest, None, &mut session)?;
                    }
                    "-r" | "--resume" => {
                        // 可选值：下一 token 存在且非旗形才算值。
                        let takes = it.peek().is_some_and(|n| !n.starts_with('-'));
                        let v = if takes { it.next().cloned() } else { None };
                        session.resume = Some(v);
                    }
                    _ if SESSION_OPT_NAMES.contains(&rest.as_str()) => {
                        let name = rest.to_string();
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec![name.clone()],
                            ));
                        };
                        session_flag_set(&name, Some(v), &mut session)?;
                    }
                    "--mode" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec!["--mode".to_string()],
                            ));
                        };
                        out_mode = match v.as_str() {
                            "json" => RunMode::Json,
                            "rpc" => RunMode::Rpc,
                            "tui" => {
                                return Err(ArgsError::Invalid(Key::ErrModeTuiOnPrintFace, vec![]));
                            }
                            other => {
                                return Err(ArgsError::Invalid(
                                    Key::ErrModeUnknownOnPrintFace,
                                    vec![other.to_string()],
                                ));
                            }
                        };
                    }
                    v if v.starts_with("--mode=") => {
                        let raw = &v["--mode=".len()..];
                        out_mode = match raw {
                            "json" => RunMode::Json,
                            "rpc" => RunMode::Rpc,
                            "tui" => {
                                return Err(ArgsError::Invalid(Key::ErrModeTuiOnPrintFace, vec![]));
                            }
                            other => {
                                return Err(ArgsError::Invalid(
                                    Key::ErrModeUnknownOnPrintFace,
                                    vec![other.to_string()],
                                ));
                            }
                        };
                    }
                    "--role" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::Invalid(
                                Key::ErrFlagNeedsValue,
                                vec!["--role".to_string()],
                            ));
                        };
                        if role.is_some() {
                            warnings.push(ParseWarning::FlagRepeated {
                                flag: "--role".to_string(),
                                value: v.clone(),
                            });
                        } else {
                            role = Some(v.to_string());
                        }
                    }
                    v if v.starts_with("--role=") => {
                        let value = v["--role=".len()..].to_string();
                        if role.is_some() {
                            warnings.push(ParseWarning::FlagRepeated {
                                flag: "--role".to_string(),
                                value: value.clone(),
                            });
                        } else {
                            role = Some(value);
                        }
                    }
                    "--approval-policy" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::MissingPolicyValue);
                        };
                        let Some(p) = ApprovalPolicy::parse(v) else {
                            return Err(ArgsError::UnknownPolicyValue(v.clone()));
                        };
                        if explicit.is_some() {
                            warnings.push(ParseWarning::FlagRepeated {
                                flag: "--approval-policy".to_string(),
                                value: v.clone(),
                            });
                        } else {
                            explicit = Some(p);
                        }
                    }
                    v if v.starts_with("--approval-policy=") => {
                        let value = &v["--approval-policy=".len()..];
                        let Some(p) = ApprovalPolicy::parse(value) else {
                            return Err(ArgsError::UnknownPolicyValue(value.into()));
                        };
                        if explicit.is_some() {
                            warnings.push(ParseWarning::FlagRepeated {
                                flag: "--approval-policy".to_string(),
                                value: value.to_string(),
                            });
                        } else {
                            explicit = Some(p);
                        }
                    }
                    // **#124 CLI-8 附录 · `--`**：其后 token **一律字面**——不再当旗
                    // （可传以 `-` 开头的提示词），也不按 `@` 解释成附件（`--` 之后无转义必要）。
                    "--" => {
                        for lit in it.by_ref() {
                            first_args.literals.push(lit.clone());
                        }
                    }
                    other => {
                        if session_eq(other, &mut session)? {
                            // #124 CLI-4：会话旗 `--flag=value` 形已处理。
                        } else if let Some((f, val)) = split_eq(other)
                            && MODEL_FLAG_NAMES.contains(&f)
                        {
                            model_flag_set(f, val, &mut models, &mut warnings)?;
                        } else if MODEL_FLAG_NAMES.contains(&other) {
                            let Some(val) = it.next() else {
                                return Err(ArgsError::Invalid(
                                    Key::ErrFlagNeedsValue,
                                    vec![other.to_string()],
                                ));
                            };
                            model_flag_set(other, val, &mut models, &mut warnings)?;
                        } else if classify_positional(other).is_some() {
                            // #132 T4.1：`-p` 之后也接受位置附件（顺序 = 出现序）。
                            fold_positional(&mut first_args, other);
                        } else {
                            return Err(ArgsError::UnknownFlag(other.to_string()));
                        }
                    }
                }
            }
            // ADR-027（业主裁定「对齐 pi」）：不给审批旗标 ⇒ 缺省 `auto`（不逐条审批）。
            // 严格模式由 `--no-approve` / `--approval-policy deny` **显式**给出。
            let (mode, policy_warnings) = soxbot_core::tools::approval::policy_from_flags(
                explicit.map(ApprovalPolicy::to_mode),
                auto_approve,
                no_approve,
            );
            for w in policy_warnings {
                warnings.push(ParseWarning::Policy(w));
            }
            Ok(Command::RunPrint {
                goal: goal.clone(),
                policy: ApprovalPolicy::from_mode(mode),
                role,
                skills,
                mcp,
                mode: out_mode,
                models: {
                    // #124 CLI-3：归并校验（同 parse_tui_flags）——错误尽早暴露。
                    let _ = models.target()?;
                    models
                },
                session: {
                    // #124 CLI-4：会话旗冲突校验（同 parse_tui_flags）——错误尽早暴露。
                    let _ = session.plan()?;
                    session
                },
                prompt,
                tools,
                ui,
                runtime,
                first: first_args,
                warnings,
            })
        }
        "runtime" => {
            let Some(sub) = it.next() else {
                return Err(ArgsError::MissingRuntimeSub);
            };
            let sub = match sub.as_str() {
                "start" => RuntimeSub::Start,
                "status" => RuntimeSub::Status,
                "stop" => RuntimeSub::Stop,
                "restart" => RuntimeSub::Restart,
                "logs" => RuntimeSub::Logs,
                // P1 / plan-memory-dream：`runtime dream [--apply] [--max-items N]`。
                // ★ 旗面只收 `--apply` / `--max-items <N>` / `--max-items=N` 三形；
                //   其余 token 一律「未知参数」（不静默吞——与 models sync 同纪律）。
                "dream" => {
                    let mut apply = false;
                    let mut max_items: Option<usize> = None;
                    while let Some(flag) = it.next() {
                        if flag == "--apply" {
                            apply = true;
                            continue;
                        }
                        let (name, inline) = match split_eq(flag) {
                            Some((n, v)) => (n.to_string(), Some(v.to_string())),
                            None => (flag.clone(), None),
                        };
                        if name == "--max-items" {
                            let raw = match inline {
                                Some(v) => v,
                                None => it.next().cloned().unwrap_or_else(String::new),
                            };
                            if raw.trim().is_empty() {
                                return Err(ArgsError::Invalid(
                                    Key::ErrFlagNeedsValue,
                                    vec!["--max-items".to_string()],
                                ));
                            }
                            let Ok(n) = raw.parse::<usize>() else {
                                return Err(ArgsError::BadMaxItems(raw.clone()));
                            };
                            if max_items.is_some() {
                                return Err(ArgsError::BadMaxItems(raw.clone()));
                            }
                            max_items = Some(n);
                            continue;
                        }
                        return Err(ArgsError::UnknownFlag(flag.clone()));
                    }
                    RuntimeSub::Dream { apply, max_items }
                }
                other => return Err(ArgsError::UnknownRuntimeSub(other.to_string())),
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Runtime(sub))
        }
        // #176 T2：`auth list|check`（可编程凭据健康检查，脚本走 exit code）。
        "auth" => {
            let Some(sub) = it.next() else {
                return Err(ArgsError::MissingAuthSub);
            };
            let sub = match sub.as_str() {
                "list" => AuthSub::List,
                "check" => AuthSub::Check,
                other => return Err(ArgsError::UnknownAuthSub(other.to_string())),
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Auth(sub))
        }
        "models" => {
            let Some(sub) = it.next() else {
                return Err(ArgsError::MissingModelsSub);
            };
            match sub.as_str() {
                "sync" => {
                    let mut url: Option<String> = None;
                    let mut out: Option<String> = None;
                    while let Some(flag) = it.next() {
                        match flag.as_str() {
                            "--url" => {
                                let Some(v) = it.next() else {
                                    return Err(ArgsError::UnknownFlag(
                                        "--url needs a value".into(),
                                    ));
                                };
                                url = Some(v.clone());
                            }
                            "--out" => {
                                let Some(v) = it.next() else {
                                    return Err(ArgsError::UnknownFlag(
                                        "--out needs a value".into(),
                                    ));
                                };
                                out = Some(v.clone());
                            }
                            other => return Err(ArgsError::UnknownFlag(other.to_string())),
                        }
                    }
                    Ok(Command::Models(ModelsSub::Sync { url, out }))
                }
                other => Err(ArgsError::UnknownFlag(other.to_string())),
            }
        }
        "install" => {
            let Some(source) = it.next() else {
                return Err(ArgsError::Invalid(Key::ErrInstallNeedsSource, vec![]));
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Install {
                source: source.clone(),
            })
        }
        "update" => {
            let Some(flag) = it.next() else {
                return Err(ArgsError::Invalid(Key::ErrUpdateNeedsTarget, vec![]));
            };
            let target = match flag.as_str() {
                "--all" => UpdateTarget::All,
                "--skills" => UpdateTarget::Skills,
                "--models" => UpdateTarget::Models,
                "--self" => UpdateTarget::SelfUp,
                // S5/D8=B：`update skills`（无横线）与 `--skills` **同义**——同一函数。
                // 只接受**这一个**无横线形态：其余无横线目标仍 fail-closed（不猜用户意图）。
                "skills" => UpdateTarget::Skills,
                other => {
                    return Err(ArgsError::Invalid(
                        Key::ErrUpdateTargetUnknown,
                        vec![other.to_string()],
                    ));
                }
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Update { target })
        }
        "config" => {
            let Some(sub) = it.next() else {
                return Err(ArgsError::Invalid(Key::ErrConfigNeedsSubcommand, vec![]));
            };
            let action = match sub.as_str() {
                "get" => {
                    let Some(key) = it.next() else {
                        return Err(ArgsError::Invalid(Key::ErrConfigGetNeedsKey, vec![]));
                    };
                    ConfigAction::Get(key.clone())
                }
                "set" => {
                    let Some(key) = it.next() else {
                        return Err(ArgsError::Invalid(Key::ErrConfigSetNeedsKey, vec![]));
                    };
                    let Some(value) = it.next() else {
                        return Err(ArgsError::Invalid(Key::ErrConfigSetNeedsValue, vec![]));
                    };
                    ConfigAction::Set(key.clone(), value.clone())
                }
                "list" => ConfigAction::List,
                "path" => ConfigAction::Path,
                "edit" => ConfigAction::Edit,
                other => {
                    return Err(ArgsError::Invalid(
                        Key::ErrConfigSubUnknown,
                        vec![other.to_string()],
                    ));
                }
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Config(action))
        }
        other => Err(ArgsError::UnknownFlag(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #106-T7：dispatch 臂矩阵——version/init/schema/policy/runtime/负例（进程内）。
    #[test]
    fn dispatch_arms_matrix() {
        use soxbot_runtime::ApprovalPolicy;
        assert_eq!(parse_args(["--version"]), Ok(Command::Version));
        assert_eq!(parse_args(["-V"]), Ok(Command::Version));
        assert_eq!(parse_args(["--init"]), Ok(Command::Init { force: false }));
        assert_eq!(
            parse_args(["--init", "多余"]),
            Err(ArgsError::UnknownFlag("多余".into()))
        );
        assert_eq!(
            parse_args(["--print-config-schema"]),
            Ok(Command::PrintConfigSchema)
        );
        assert_eq!(
            parse_args(["--print-config-schema", "多余"]),
            Err(ArgsError::UnknownFlag("多余".into()))
        );
        assert_eq!(parse_args(["-p"]), Err(ArgsError::MissingGoal));
        assert_eq!(
            parse_args(["-p", "目标", "-a"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["-p", "目标", "--no-approve"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Deny,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["-p", "目标", "--approval-policy"]),
            Err(ArgsError::MissingPolicyValue)
        );
        assert_eq!(
            parse_args(["--init", "--force"]),
            Ok(Command::Init { force: true })
        );
        assert_eq!(
            parse_args(["--init", "--from-pi"]),
            Err(ArgsError::UnknownFlag("--from-pi".into()))
        );
        assert_eq!(
            parse_args(["doctor"]),
            Ok(Command::Doctor { export: false })
        );
        // #229 T10：`project [status|policy]` 只读诊断子命令。
        assert_eq!(
            parse_args(["project"]),
            Ok(Command::Project(ProjectAction::Status))
        );
        assert_eq!(
            parse_args(["project", "status"]),
            Ok(Command::Project(ProjectAction::Status))
        );
        assert_eq!(
            parse_args(["project", "policy"]),
            Ok(Command::Project(ProjectAction::Policy))
        );
        assert_eq!(
            parse_args(["project", "bogus"]),
            Err(ArgsError::UnknownFlag("bogus".into()))
        );
        assert_eq!(
            parse_args(["project", "status", "extra"]),
            Err(ArgsError::UnknownFlag("extra".into()))
        );
        // `--help` 主题映射到 project（子命令帮助）。
        assert_eq!(
            parse_args(["project", "--help"]),
            Ok(Command::Help {
                topic: Some("project".into())
            })
        );
        assert_eq!(parse_args(["onboard"]), Ok(Command::Onboard));
        assert_eq!(
            parse_args(["onboard", "--wat"]),
            Err(ArgsError::UnknownFlag("--wat".into()))
        );
        assert_eq!(
            parse_args(["doctor", "--export"]),
            Ok(Command::Doctor { export: true })
        );
        assert_eq!(
            parse_args(["--wat"]),
            Err(ArgsError::UnknownFlag("--wat".into()))
        );
    }

    /// **#124 CLI-5**：系统提示面旗解析——TUI 面 / `-p` 面同源，含等号形、缺值拒、`-nc`。
    #[test]
    fn cli5_prompt_flags_parse() {
        let cmd = parse_args(["--system-prompt", "覆盖文本", "-nc"]).expect("解析");
        let Command::Tui { prompt, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(prompt.system_prompt.as_deref(), Some("覆盖文本"));
        assert!(prompt.no_context_files);
        assert_eq!(prompt.append_system_prompt, None);
        // 等号形 + 追加（`@路径` 原样保留 ⇒ 解析层不读文件）
        let cmd = parse_args(["--append-system-prompt=@/tmp/x.md"]).expect("解析");
        let Command::Tui { prompt, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(prompt.append_system_prompt.as_deref(), Some("@/tmp/x.md"));
        // `-p` 面同源
        let cmd = parse_args(["-p", "目标", "--system-prompt", "S"]).expect("解析");
        let Command::RunPrint { prompt, .. } = cmd else {
            panic!("应 RunPrint")
        };
        assert_eq!(prompt.system_prompt.as_deref(), Some("S"));
        // 缺值 ⇒ 拒（fail-loud，不静默吞）
        assert!(parse_args(["--system-prompt"]).is_err());
        assert!(parse_args(["-p", "目标", "--append-system-prompt"]).is_err());
    }

    /// **#124 CLI-6**：工具选择面旗解析——两面同源、逗号分隔、重复取并集、未知名字/空名单拒。
    #[test]
    fn cli6_tool_flags_parse() {
        // TUI 面：逗号分隔 + 空白容忍；`-nt` 空值旗
        let cmd = parse_args(["--tools", "fs_read, bash", "-nt"]).expect("解析");
        let Command::Tui { tools, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(
            tools.tools.as_deref(),
            Some(["fs_read".to_string(), "bash".to_string()].as_slice())
        );
        assert!(tools.no_tools && !tools.no_builtin);
        // `-p` 面同源：等号形 + `-nbt`
        let cmd = parse_args(["-p", "目标", "--exclude-tools=web", "-nbt"]).expect("解析");
        let Command::RunPrint { tools, .. } = cmd else {
            panic!("应 RunPrint")
        };
        assert_eq!(tools.exclude, vec!["web".to_string()]);
        assert!(tools.no_builtin && !tools.no_tools);
        // 重复 ⇒ 并集（`-t a -t b` ≡ `-t a,b`）
        let cmd = parse_args(["-t", "fs_read", "-t", "bash"]).expect("解析");
        let Command::Tui { tools, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(
            tools.tools.as_deref(),
            Some(["fs_read".to_string(), "bash".to_string()].as_slice())
        );
        // `mcp_` 前缀 = 动态组，可作名字
        let cmd = parse_args(["-t", "mcp_anything"]).expect("解析");
        let Command::Tui { tools, .. } = cmd else {
            panic!("应 TUI")
        };
        assert!(tools.tools.is_some());
        // 未知名字 / 空名单 ⇒ 拒（fail-loud：不静默当成「限制住了」）
        assert!(parse_args(["-t", "no_such_tool_xyz"]).is_err());
        assert!(parse_args(["-t", ""]).is_err());
        assert!(parse_args(["-p", "目标", "--tools", "no_such_tool_xyz"]).is_err());
        // 缺值 ⇒ 拒
        assert!(parse_args(["-xt"]).is_err());
        // 等号形（两面各一遍 ⇒ 两条臂都要走到）
        let cmd = parse_args(["--tools=fs_read,git"]).expect("解析");
        let Command::Tui { tools, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(tools.tools.as_ref().map(Vec::len), Some(2));
        let cmd = parse_args(["--exclude-tools=web"]).expect("解析");
        let Command::Tui { tools, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(tools.exclude, vec!["web".to_string()]);
        let cmd = parse_args(["-p", "目标", "--tools=git"]).expect("解析");
        let Command::RunPrint { tools, .. } = cmd else {
            panic!("应 RunPrint")
        };
        assert_eq!(tools.tools.as_deref(), Some(["git".to_string()].as_slice()));
        // `-xt` 带值（TUI 面）
        let cmd = parse_args(["-xt", "web,fetch"]).expect("解析");
        let Command::Tui { tools, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(tools.exclude.len(), 2);
    }

    /// **#124 CLI-7**：界面与进程态旗——两面同源、`--theme` 等号形、开关形、缺值拒。
    #[test]
    fn cli7_ui_flags_parse() {
        let cmd = parse_args(["--theme", "light", "--verbose", "--offline"]).expect("解析");
        let Command::Tui { ui, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(ui.theme.as_deref(), Some("light"));
        assert!(ui.verbose && ui.offline && !ui.no_themes);
        let cmd = parse_args(["--theme=mine", "--no-themes"]).expect("解析");
        let Command::Tui { ui, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(ui.theme.as_deref(), Some("mine"));
        assert!(ui.no_themes);
        // `-p` 面同源
        let cmd = parse_args(["-p", "目标", "--offline", "--verbose"]).expect("解析");
        let Command::RunPrint { ui, .. } = cmd else {
            panic!("应 RunPrint")
        };
        assert!(ui.offline && ui.verbose && ui.theme.is_none());
        // 缺值 ⇒ 拒
        assert!(parse_args(["--theme"]).is_err());
    }

    /// **#232 M4（TC-AC7-1）**：`--runtime-mode` 解析——缺省 `InProcess`（零行为变化），
    /// `protocol` 显式开启；未知值 fail-loud（不静默回落）。
    #[test]
    fn tc_ac7_1_runtime_mode_parses_and_defaults_to_in_process() {
        // 缺省：InProcess（**零行为变化**——TUI 仍进程内直驱）。
        let Command::Tui { runtime_mode, .. } = parse_args(Vec::<String>::new()).expect("解析")
        else {
            panic!("应 TUI")
        };
        assert_eq!(runtime_mode, TuiRuntimeMode::InProcess);

        // 显式 protocol（空格形 + 等号形都要认）。
        let Command::Tui { runtime_mode, .. } =
            parse_args(["--runtime-mode", "protocol"]).expect("解析")
        else {
            panic!("应 TUI")
        };
        assert_eq!(runtime_mode, TuiRuntimeMode::Protocol);
        let Command::Tui { runtime_mode, .. } = parse_args(["--runtime-mode=protocol"]).expect("解析")
        else {
            panic!("应 TUI")
        };
        assert_eq!(runtime_mode, TuiRuntimeMode::Protocol);

        // 显式 in-process（回退口）。
        let Command::Tui { runtime_mode, .. } =
            parse_args(["--runtime-mode", "in-process"]).expect("解析")
        else {
            panic!("应 TUI")
        };
        assert_eq!(runtime_mode, TuiRuntimeMode::InProcess);

        // 未知值 / 缺值 ⇒ fail-loud（不静默回落 in-process）。
        assert!(parse_args(["--runtime-mode", "bogus"]).is_err());
        assert!(parse_args(["--runtime-mode"]).is_err());
    }

    /// **#196 M3（Q3A）**：`--dangerously-bypass` 两面同源；缺省 `false`（零变化）。
    #[test]
    fn cli196_dangerously_bypass_parses_on_both_faces() {
        // 缺省：两面都 false——沙盒放宽必须**显式**启用。
        let Command::Tui { ui, .. } = parse_args(Vec::<String>::new()).expect("解析") else {
            panic!("应 TUI")
        };
        assert!(!ui.dangerously_bypass);
        let Command::RunPrint { ui, .. } = parse_args(["-p", "目标"]).expect("解析") else {
            panic!("应 RunPrint")
        };
        assert!(!ui.dangerously_bypass);
        // `-p` 面显式给出 ⇒ true（可与既有旗组合）。
        let Command::RunPrint { ui, .. } =
            parse_args(["-p", "目标", "--dangerously-bypass", "--offline"]).expect("解析")
        else {
            panic!("应 RunPrint")
        };
        assert!(ui.dangerously_bypass && ui.offline);
        // TUI 首旗面同样接受。
        let Command::Tui { ui, .. } = parse_args(["--dangerously-bypass"]).expect("解析") else {
            panic!("应 TUI")
        };
        assert!(ui.dangerously_bypass);
    }

    /// **#196 M3**：旗名进了首旗白名单（否则 TUI 面会误判 `UnknownFlag`）。
    #[test]
    fn cli196_dangerously_bypass_is_known_first_flag() {
        // 与别的 TUI 旗组合 ⇒ 仍走 TUI 解析臂（不进 UnknownFlag 分支）。
        let Command::Tui { ui, role, .. } =
            parse_args(["--dangerously-bypass", "--role", "x"]).expect("解析")
        else {
            panic!("应 TUI")
        };
        assert!(ui.dangerously_bypass);
        assert_eq!(role.as_deref(), Some("x"));
        assert!(parse_args(["-p", "目标", "--theme"]).is_err());
    }

    /// **#124 CLI-7 ②(a)**：`--use-theme` = `--theme` 的**别名**（同一槽）；同给且不一致 ⇒ 拒。
    #[test]
    fn cli7b_use_theme_is_alias_with_conflict_check() {
        let cmd = parse_args(["--use-theme", "light"]).expect("解析");
        let Command::Tui { ui, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(ui.theme_name().expect("ok"), Some("light"));
        assert!(ui.theme.is_none() && ui.use_theme.is_some());
        // 两面同源（等号形 + `-p` 面）
        let cmd = parse_args(["--use-theme=mine"]).expect("解析");
        let Command::Tui { ui, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(ui.theme_name().expect("ok"), Some("mine"));
        let cmd = parse_args(["-p", "目标", "--use-theme", "dark"]).expect("解析");
        let Command::RunPrint { ui, .. } = cmd else {
            panic!("应 RunPrint")
        };
        assert_eq!(ui.theme_name().expect("ok"), Some("dark"));
        // 一致 ⇒ 允许（冗余但无害）
        let cmd = parse_args(["--theme", "dark", "--use-theme", "dark"]).expect("解析");
        let Command::Tui { ui, .. } = cmd else {
            panic!("应 TUI")
        };
        assert_eq!(ui.theme_name().expect("ok"), Some("dark"));
        // 不一致 ⇒ fail-loud（不静默择一）
        let cmd = parse_args(["--theme", "dark", "--use-theme", "light"]).expect("解析");
        let Command::Tui { ui, .. } = cmd else {
            panic!("应 TUI")
        };
        let e = ui.theme_name().expect_err("应拒");
        assert!(
            e.message(Lang::Zh).contains("--theme") && e.message(Lang::Zh).contains("--use-theme"),
            "{e:?}"
        );
        // 缺值 ⇒ 拒
        assert!(parse_args(["--use-theme"]).is_err());
    }

    /// **#124 CLI-7 补测**：两面（TUI / `-p`）**逐旗**解析覆盖——表驱动 + 面作用域。
    ///
    /// 目的有二：① 防「加了臂但某面漏接」（两面同源是 CLI-7 的硬要求）；
    /// ② 覆盖率门禁下限 95%，实测**卡在 94.99/95.00 抖动**（见 #124 台账）——
    ///    **不许靠调阈值或 `coverage-ignore.yml` 抹平**，只能加真实覆盖面。
    ///
    /// 作用域事实（本测试同时把这层事实**钉住**）：`--mode` 两面**不同值**（TUI 只收 `tui`、
    /// `-p` 收 `json|rpc`）；`-a` / `--no-approve` / `--approval-policy` 属 **`-p` 面专属**。
    #[test]
    fn cli7d_every_flag_parses_on_the_right_faces() {
        let cases: Vec<(Vec<&str>, &str)> = vec![
            (vec!["--role", "r"], "both"),
            (vec!["--skill", "s"], "both"),
            (vec!["--no-skills"], "both"),
            (vec!["--mcp", "srv=cmd"], "both"),
            (vec!["--no-mcp"], "both"),
            (vec!["--theme", "dark"], "both"),
            (vec!["--use-theme", "dark"], "both"),
            (vec!["--no-themes"], "both"),
            (vec!["--verbose"], "both"),
            (vec!["--offline"], "both"),
            (vec!["-t", "bash"], "both"),
            (vec!["-xt", "bash"], "both"),
            (vec!["-nt"], "both"),
            (vec!["-nbt"], "both"),
            (vec!["-c"], "both"),
            (vec!["--new"], "both"),
            (vec!["--no-session"], "both"),
            (vec!["--name", "n"], "both"),
            (vec!["--session-dir", "/tmp/x"], "both"),
            (vec!["--system-prompt", "sp"], "both"),
            (vec!["--append-system-prompt", "asp"], "both"),
            (vec!["-nc"], "both"),
            // `--provider` / `--thinking` 单独出现是 **fail-loud**（#124 CLI-3）⇒ 与 `--model` 同给。
            (vec!["--provider", "p", "--model", "m"], "both"),
            (vec!["--thinking", "low", "--model", "m"], "both"),
            (vec!["--model", "m"], "both"),
            (vec!["--api-key", "k"], "both"),
            (vec!["--models", "a"], "both"),
            (vec!["--tui-mode", "regular"], "both"),
            (vec!["--tui-mode", "fullscreen"], "both"),
            (vec!["--mode", "tui"], "tui"),
            (vec!["--mode", "json"], "p"),
            (vec!["--mode=rpc"], "p"),
            (vec!["-a"], "p"),
            (vec!["--no-approve"], "p"),
            (vec!["--approval-policy", "auto"], "p"),
        ];
        for (c, scope) in &cases {
            if *scope != "p" {
                assert!(parse_args(c.iter().copied()).is_ok(), "TUI 面拒了 {c:?}");
            }
            if *scope != "tui" {
                let mut v = vec!["-p", "goal"];
                v.extend(c.iter().copied());
                assert!(parse_args(v.iter().copied()).is_ok(), "-p 面拒了 {c:?}");
            }
        }
        // 面外**必须拒**（防「哪面都收」的软弱实现）
        assert!(parse_args(["--mode", "json"]).is_err(), "TUI 面只收 tui");
        assert!(parse_args(["-a"]).is_err(), "审批旗属 -p 面专属");
        // `--tui-mode` 白名单：其它值 fail-loud（两面同源校验），缺省 = fullscreen（D-60 业主 2026-10-21 裁定）
        assert_eq!(UiFlags::default().tui_mode_name(), "fullscreen");
        for bad in ["", "full", "FULLSCREEN"] {
            assert!(
                parse_args([format!("--tui-mode={bad}")]).is_err(),
                "{bad} 应拒"
            );
            assert!(
                parse_args(["-p", "g", "--tui-mode", bad]).is_err(),
                "-p 面 {bad} 应拒"
            );
        }
        assert!(parse_args(["--tui-mode"]).is_err(), "缺值应拒");
        let Command::Tui { ui, .. } = parse_args(["--tui-mode=fullscreen"]).expect("等号形应解析")
        else {
            panic!("应 TUI")
        };
        assert_eq!(ui.tui_mode_name(), "fullscreen");
        // #142 DOC-6 / D-60：生效名归并 = CLI > config > 缺省 **fullscreen**（见常量注释）。
        assert_eq!(
            ui.tui_mode_effective(None),
            "fullscreen",
            "CLI 显式 fullscreen"
        );
        assert_eq!(
            ui.tui_mode_effective(Some("regular")),
            "fullscreen",
            "CLI 优先于 config"
        );
        let d = UiFlags::default();
        assert_eq!(
            d.tui_mode_effective(None),
            "fullscreen",
            "缺省 = 备用屏（D-60：触发点已满足 ⇒ 与 pi/codex 对齐）"
        );
        assert_eq!(
            d.tui_mode_effective(Some("regular")),
            "regular",
            "config 可显式回 inline 主屏"
        );
        assert_eq!(
            d.tui_mode_effective(Some("乱写")),
            "fullscreen",
            "未知值 ⇒ 落缺省值（D-60 裁定 A：未知值 = 「没说要什么」）"
        );
        assert_eq!(
            ui.tui_mode_effective(Some("乱写")),
            "fullscreen",
            "CLI 显式值必须被尊重（未知值只在缺省时才落缺省）"
        );

        // 窥视：读不到 / 坏 JSON / 无键 / 非字符串 ⇒ None；有值 ⇒ 取到。
        let tmp = tempfile::tempdir().expect("tmpdir");
        assert!(peek_tui_mode(tmp.path()).is_none(), "无 config.json ⇒ None");
        std::fs::write(tmp.path().join("config.json"), b"{not json").expect("写");
        assert!(
            peek_tui_mode(tmp.path()).is_none(),
            "坏 JSON ⇒ None（不报错）"
        );
        std::fs::write(tmp.path().join("config.json"), br#"{"defaultModel":"m"}"#).expect("写");
        assert!(peek_tui_mode(tmp.path()).is_none(), "无 tuiMode 键 ⇒ None");
        std::fs::write(tmp.path().join("config.json"), br#"{"tuiMode":42}"#).expect("写");
        assert!(peek_tui_mode(tmp.path()).is_none(), "非字符串 ⇒ None");
        std::fs::write(tmp.path().join("config.json"), br#"{"tuiMode":"regular"}"#).expect("写");
        assert_eq!(peek_tui_mode(tmp.path()).as_deref(), Some("regular"));
        // 会话旗的可选值形（`-r` 后无值 ⇒ 仍成功，`Some(None)` = 「最近一个」）
        assert!(matches!(
            parse_args(["-r"]).expect("应解析"),
            Command::Tui { session, .. } if session.resume == Some(None)
        ));
        // 等号形：新增旗都要认（`=` 形曾是最易漏的臂）
        for (eq, want_theme, want_use) in [
            ("--theme=light", "light", ""),
            ("--use-theme=light", "", "light"),
            ("--tools=bash", "", ""),
            ("--exclude-tools=bash", "", ""),
            ("--system-prompt=sp", "", ""),
            ("--append-system-prompt=asp", "", ""),
        ] {
            let cmd = parse_args([eq]).expect("等号形应解析");
            let Command::Tui { ui, .. } = cmd else {
                panic!("应 TUI")
            };
            assert_eq!(ui.theme.as_deref().unwrap_or(""), want_theme, "{eq}");
            assert_eq!(ui.use_theme.as_deref().unwrap_or(""), want_use, "{eq}");
        }
    }

    /// **#124 CLI-8 附录**：`--`（结束选项解析）——`-p -- <目标>` 目标可字面以 `-` 开头；
    /// `-p <目标> -- <文本…>` 之后一律字面（不当旗）；TUI 面显式拒。
    #[test]
    fn cli8_double_dash_ends_option_parsing() {
        // ① 目标本体以 `-` 开头（否则会被当未知旗）
        let Command::RunPrint { goal, first, .. } =
            parse_args(["-p", "--", "--foo"]).expect("应解析")
        else {
            panic!("应 RunPrint")
        };
        assert_eq!(goal, "--foo");
        assert!(first.literals.is_empty());
        // ② `--` 之后的 token 全部落字面（含以 `-` 开头的、含纯词）
        let Command::RunPrint { goal, first, .. } =
            parse_args(["-p", "g", "--", "--bar", "纯词", "-x"]).expect("应解析")
        else {
            panic!("应 RunPrint")
        };
        assert_eq!(goal, "g");
        assert_eq!(first.literals, ["--bar", "纯词", "-x"]);
        // ③ `-p --` 后无目标 ⇒ 报缺目标（不静默取空串）
        assert!(matches!(
            parse_args(["-p", "--"]).expect_err("应拒"),
            ArgsError::MissingGoal
        ));
        // ④ TUI 面无位置参数 ⇒ 显式拒（不静默吞）
        let e = parse_args(["--"]).expect_err("应拒");
        assert!(e.message(Lang::Zh).contains("-p 面有效"), "{e:?}");
        // ⑤ 「目标槽」本就吃字面 ⇒ `-p --foo` 一直合法（goal = `--foo`）；
        //    故 `--` 的**增量价值**在：显式分隔符 + **旗之后**的整段字面文本（②）。
        let Command::RunPrint { goal, .. } = parse_args(["-p", "--foo"]).expect("应解析") else {
            panic!("应 RunPrint")
        };
        assert_eq!(goal, "--foo", "目标槽天然吃字面（既有行为，未变）");
        // ⑥ 未给 `--` 时，`-p g` 之后的**未知旗**仍按旗报错（不被当文本吞掉）
        assert!(
            parse_args(["-p", "g", "--nope"]).is_err(),
            "未给 -- 时仍解析旗"
        );
    }

    /// **#124 CLI-7 补测（fail-loud 面）**：缺值 / 未知值 / 非法组合**必须**报错——
    /// 表驱动覆盖两面（TUI / `-p`）的错误路径（顺带把覆盖面补到阈值之上留余量，
    /// 见 #135：coverage 曾在 95% 边界随机红；**补测**、不调阈值）。
    #[test]
    fn cli7d_bad_flag_forms_fail_loud_on_both_faces() {
        // `-p` 面要用自己的取值口径（部分旗两面语义不同），故分别列表。
        let tui_bad: Vec<Vec<&str>> = vec![
            vec!["--role"],
            vec!["--skill"],
            vec!["--mcp"],
            vec!["--mcp", "bad"],
            vec!["--system-prompt"],
            vec!["--append-system-prompt"],
            vec!["-t"],
            vec!["-xt"],
            vec!["--session-dir"],
            vec!["--name"],
            vec!["--session"],
            vec!["--fork"],
            vec!["--theme"],
            vec!["--use-theme"],
            vec!["--tui-mode"],
            vec!["--mode"],
            vec!["--mode", "json"],
            vec!["--model"],
            vec!["--provider"],
            vec!["--thinking"],
            vec!["--api-key"],
            vec!["--models"],
            vec!["--provider", "p"],
            vec!["--unknown-flag"],
            vec!["--init", "--bogus"],
            vec!["runtime"],
            vec!["runtime", "bogus"],
            vec!["@file.md"],
        ];
        for c in &tui_bad {
            assert!(parse_args(c.iter().copied()).is_err(), "TUI 面应与拒 {c:?}");
        }
        let p_bad: Vec<Vec<&str>> = vec![
            vec!["-p"],
            vec!["-p", "g", "--role"],
            vec!["-p", "g", "--skill"],
            vec!["-p", "g", "--mcp"],
            vec!["-p", "g", "--mcp", "bad"],
            vec!["-p", "g", "--system-prompt"],
            vec!["-p", "g", "--append-system-prompt"],
            vec!["-p", "g", "-t"],
            vec!["-p", "g", "-xt"],
            vec!["-p", "g", "--session-dir"],
            vec!["-p", "g", "--name"],
            vec!["-p", "g", "--session"],
            vec!["-p", "g", "--fork"],
            vec!["-p", "g", "--theme"],
            vec!["-p", "g", "--use-theme"],
            vec!["-p", "g", "--tui-mode"],
            vec!["-p", "g", "--tui-mode", "full"],
            vec!["-p", "g", "--mode"],
            vec!["-p", "g", "--mode", "tui"],
            vec!["-p", "g", "--approval-policy"],
            vec!["-p", "g", "--approval-policy", "bogus"],
            vec!["-p", "g", "--thinking", "bogus", "--model", "m"],
            vec!["-p", "g", "--provider", "p"],
            vec!["-p", "g", "--unknown-flag"],
        ];
        for c in &p_bad {
            assert!(parse_args(c.iter().copied()).is_err(), "-p 面应与拒 {c:?}");
        }
    }

    /// **#124 CLI-7**：生效主题名四级优先（旗 > `--no-themes` ⇒ system > config > system）。
    #[test]
    fn cli7c_effective_theme_precedence() {
        let tui = |args: &[&str]| {
            let cmd = parse_args(args).expect("解析");
            match cmd {
                Command::Tui { ui, .. } => ui,
                _ => panic!("应 TUI"),
            }
        };
        // 旗压过 config
        assert_eq!(
            tui(&["--theme", "light"])
                .effective_theme(Some("mine"))
                .unwrap(),
            "light"
        );
        assert_eq!(
            tui(&["--use-theme", "light"])
                .effective_theme(Some("mine"))
                .unwrap(),
            "light"
        );
        // `--no-themes` ⇒ system（**不问** config）
        assert_eq!(
            tui(&["--no-themes"]).effective_theme(Some("mine")).unwrap(),
            "system"
        );
        // 缺省 ⇒ config；config 也缺 ⇒ system
        assert_eq!(tui(&[]).effective_theme(Some("mine")).unwrap(), "mine");
        assert_eq!(tui(&[]).effective_theme(None).unwrap(), "system");
        // 冲突 ⇒ 经 effective_theme 一路传出来（fail-loud 不在 bin 侧另写一份）
        assert!(
            tui(&["--theme", "a", "--use-theme", "b"])
                .effective_theme(None)
                .is_err()
        );
        // 「只影响 TUI」判定
        assert!(!tui(&[]).touches_ui_only());
        assert!(tui(&["--theme", "dark"]).touches_ui_only());
        assert!(tui(&["--use-theme", "dark"]).touches_ui_only());
        assert!(tui(&["--no-themes"]).touches_ui_only());
        assert!(!tui(&["--verbose"]).touches_ui_only());
    }

    /// #107-T5 TC-D2-7：TUI 技能旗面——可重复附加根/禁用发现/等号形/缺值拒/收紧登记。
    #[test]
    fn tui_skill_flags_matrix() {
        assert_eq!(
            parse_args(["--skill", "a", "--skill", "b"]),
            Ok(Command::Tui {
                role: None,
                skills: SkillFlags {
                    no_skills: false,
                    extra: vec!["a".into(), "b".into()],
                },
                mcp: McpFlags::default(),
                models: ModelFlags::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime_mode: TuiRuntimeMode::InProcess,
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["--skill=dir"]),
            Ok(Command::Tui {
                role: None,
                skills: SkillFlags {
                    no_skills: false,
                    extra: vec!["dir".into()],
                },
                mcp: McpFlags::default(),
                models: ModelFlags::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime_mode: TuiRuntimeMode::InProcess,
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["--no-skills", "--role", "r"]),
            Ok(Command::Tui {
                role: Some("r".into()),
                skills: SkillFlags {
                    no_skills: true,
                    extra: vec![],
                },
                mcp: McpFlags::default(),
                models: ModelFlags::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime_mode: TuiRuntimeMode::InProcess,
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["--skill"]),
            Err(ArgsError::Invalid(
                Key::ErrFlagNeedsValue,
                vec!["--skill".to_string()],
            ))
        );
        // 行为收紧（登记 #107）：TUI 旗循环内未知旗一律拒（旧版静默吞）。
        assert_eq!(
            parse_args(["--role", "r", "--wat"]),
            Err(ArgsError::UnknownFlag("--wat".into()))
        );
        assert_eq!(
            parse_args(["-p", "目标", "--skill", "d", "--no-skills"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags {
                    no_skills: true,
                    extra: vec!["d".into()],
                },
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
    }

    /// #107-T1：config 子命令解析面——五动作 + 负例（缺子命令/未知/缺键/缺值/多余参）。
    #[test]
    fn config_action_parse_matrix() {
        assert_eq!(
            parse_args(["config", "get", "defaultModel"]),
            Ok(Command::Config(ConfigAction::Get("defaultModel".into())))
        );
        assert_eq!(
            parse_args(["config", "set", "defaultModel", "gpt-x"]),
            Ok(Command::Config(ConfigAction::Set(
                "defaultModel".into(),
                "gpt-x".into()
            )))
        );
        assert_eq!(
            parse_args(["config", "list"]),
            Ok(Command::Config(ConfigAction::List))
        );
        assert_eq!(
            parse_args(["config", "path"]),
            Ok(Command::Config(ConfigAction::Path))
        );
        assert_eq!(
            parse_args(["config", "edit"]),
            Ok(Command::Config(ConfigAction::Edit))
        );
        assert!(
            parse_args(["config"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("需要子命令")
        );
        assert!(
            parse_args(["config", "wat"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("子命令未知")
        );
        assert!(
            parse_args(["config", "get"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("需要键名")
        );
        assert!(
            parse_args(["config", "set", "k"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("需要值")
        );
        assert!(
            parse_args(["config", "list", "多余"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("多余")
        );
    }

    /// #107-T2：install 源解析面——path 源 + 缺源/多余参负例（git/npm 值域在 installer 测）。
    #[test]
    fn install_source_parse_matrix() {
        assert_eq!(
            parse_args(["install", "path:/tmp/sk"]),
            Ok(Command::Install {
                source: "path:/tmp/sk".into()
            })
        );
        assert!(
            parse_args(["install"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("需要源")
        );
        assert!(
            parse_args(["install", "path:/x", "多余"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("多余")
        );
    }

    /// #107-T3：update 目标解析——四 flag + 缺目标/未知/多余参负例。
    #[test]
    fn update_target_parse_matrix() {
        assert_eq!(
            parse_args(["update", "--skills"]),
            Ok(Command::Update {
                target: UpdateTarget::Skills
            })
        );
        assert_eq!(
            parse_args(["update", "--all"]),
            Ok(Command::Update {
                target: UpdateTarget::All
            })
        );
        assert!(
            parse_args(["update"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("需要目标")
        );
        assert!(
            parse_args(["update", "--wat"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("目标未知")
        );
        assert!(
            parse_args(["update", "--self", "多余"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("多余")
        );
    }

    /// S5/D8=B：`update skills`（无横线）与 `--skills` 同义——同一 `UpdateTarget`。
    /// 只接受这一个无横线形态；其余无横线目标仍 fail-closed。
    #[test]
    fn s5_update_skills_bare_form_is_alias_of_flag() {
        assert_eq!(
            parse_args(["update", "skills"]),
            Ok(Command::Update {
                target: UpdateTarget::Skills
            }),
            "`update skills` 必须与 `--skills` 等价"
        );
        assert_eq!(
            parse_args(["update", "skills"]),
            parse_args(["update", "--skills"]),
            "两种形态必须落到同一个目标"
        );
        // 其余无横线目标**不得**被猜——仍报未知。
        for bare in ["all", "models", "self"] {
            assert!(
                parse_args(["update", bare]).is_err(),
                "`update {bare}` 必须 fail-closed"
            );
        }
    }

    /// #106-T6：--role 解析面——裸启 / 等号形 / -p 循环内首值优先 / 缺值 fail-closed。
    #[test]
    fn role_flag_parse_matrix() {
        assert_eq!(
            parse_args(["--role", "architect"]),
            Ok(Command::Tui {
                role: Some("architect".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                models: ModelFlags::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime_mode: TuiRuntimeMode::InProcess,
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["--role=architect"]),
            Ok(Command::Tui {
                role: Some("architect".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                models: ModelFlags::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime_mode: TuiRuntimeMode::InProcess,
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["--role"]),
            Err(ArgsError::Invalid(
                Key::ErrFlagNeedsValue,
                vec!["--role".to_string()],
            ))
        );
        assert_eq!(
            parse_args(["-p", "目标", "--role", "architect"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Auto,
                role: Some("architect".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
    }

    /// #106-T6：-p 循环内 --role 重复给值 ⇒ 首值优先（S3 同级语义）。
    #[test]
    fn role_flag_duplicate_first_wins() {
        // #169 T3：告警改用**结构**承载（`warnings` 字段），断言随之加强——
        // 原来只走 stderr（断言不到），现在能直接核「哪个旗、忽略了哪个值」。
        for argv in [
            vec!["-p", "目标", "--role", "a", "--role", "b"],
            vec!["-p", "目标", "--role=a", "--role", "b"],
        ] {
            let cmd = parse_args(&argv).expect("重复给值应解析成功（取先）");
            let Command::RunPrint { role, warnings, .. } = cmd else {
                panic!("应 RunPrint");
            };
            assert_eq!(role.as_deref(), Some("a"), "取先出现者");
            assert_eq!(
                warnings,
                vec![ParseWarning::FlagRepeated {
                    flag: "--role".into(),
                    value: "b".into(),
                }],
                "{argv:?}"
            );
        }
    }

    /// 全矩阵：主路径（裁定 #2）。
    #[test]
    fn primary_paths_parse() {
        assert_eq!(parse_args(["--init"]), Ok(Command::Init { force: false }));
        assert_eq!(
            parse_args(["-p", "修复登录 bug"]),
            Ok(Command::RunPrint {
                goal: "修复登录 bug".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["-p", "跑测试", "-a"]),
            Ok(Command::RunPrint {
                goal: "跑测试".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["-p", "任务", "--no-approve"]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::Deny,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["-p", "任务", "--approval-policy", "deny-readonly"]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::DenyReadonly,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
        assert_eq!(
            parse_args(["-p", "任务", "--approval-policy=auto"]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime: RuntimeFlags::default(),
                warnings: Vec::new(),
            })
        );
        // 显式策略级联覆盖 -a（决策 A）——**且必须带告警**（#169 T3：告警改结构承载，
        // 这里顺带把「静默覆盖」这条失效形态钉死：无告警即红）。
        let cmd = parse_args(["-p", "任务", "-a", "--approval-policy", "deny"]).expect("解析");
        let Command::RunPrint {
            policy,
            warnings,
            role,
            ..
        } = cmd
        else {
            panic!("应 RunPrint");
        };
        assert_eq!(policy, ApprovalPolicy::Deny, "显式策略覆盖 -a");
        assert!(role.is_none());
        assert_eq!(warnings.len(), 1, "覆盖必须有告警：{warnings:?}");
        // 告警携带**目录键**（不是提前拼好的字符串）⇒ 三语各自渲染，不会半翻译。
        assert_eq!(
            warnings,
            vec![ParseWarning::Policy(
                Key::WarnPolicyExplicitOverridesApprove
            )]
        );
        let rendered = warnings[0].message(Lang::En);
        assert!(
            rendered.contains("-a")
                && !rendered
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
            "en 面须为纯英文且点名被覆盖的旗：{rendered}"
        );
        assert!(matches!(
            parse_args(["-p", "任务", "--approval-policy", "yolo"]),
            Err(ArgsError::UnknownPolicyValue(_))
        ));
        assert!(matches!(
            parse_args(["-p", "任务", "--approval-policy"]),
            Err(ArgsError::MissingPolicyValue)
        ));
        // 重复给值：取先出现者 + **结构告警**（#169 T3 起可断言；原注释写「警告走 stderr」）。
        let cmd = parse_args([
            "-p",
            "任务",
            "--approval-policy",
            "auto",
            "--approval-policy",
            "deny",
        ])
        .expect("重复取先应成");
        let Command::RunPrint {
            policy, warnings, ..
        } = cmd
        else {
            panic!("应 RunPrint");
        };
        assert_eq!(policy, ApprovalPolicy::Auto, "取先出现者");
        assert_eq!(
            warnings,
            vec![ParseWarning::FlagRepeated {
                flag: "--approval-policy".into(),
                value: "deny".into(),
            }]
        );
        // 错误 Display 文案（面板可读性；各行覆盖）。
        assert!(
            parse_args(["-p"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("需要一个目标")
        );
        assert!(
            parse_args(["runtime"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("runtime 需要子命令")
        );
        assert!(
            parse_args(["runtime", "wat"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("未知 runtime 子命令")
        );
        assert!(
            parse_args(["-p", "x", "--wat"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("未知参数")
        );
        assert!(
            parse_args(["-p", "x", "--approval-policy"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("缺值")
        );
        assert!(
            parse_args(["-p", "x", "--approval-policy=oops"])
                .unwrap_err()
                .message(Lang::Zh)
                .contains("值非法")
        );
        // = 形式重复：取先出现者 + 结构告警（与空格形同口径，#169 T3 起可断言）。
        let cmd = parse_args([
            "-p",
            "任务",
            "--approval-policy=auto",
            "--approval-policy=deny",
        ])
        .expect("= 形重复取先应成");
        let Command::RunPrint {
            policy, warnings, ..
        } = cmd
        else {
            panic!("应 RunPrint");
        };
        assert_eq!(policy, ApprovalPolicy::Auto, "取先出现者");
        assert_eq!(
            warnings,
            vec![ParseWarning::FlagRepeated {
                flag: "--approval-policy".into(),
                value: "deny".into(),
            }]
        );
        // runtime 子命令多余参数 ⇒ UnknownFlag。
        assert!(matches!(
            parse_args(["runtime", "start", "extra"]),
            Err(ArgsError::UnknownFlag(_))
        ));
        // = 形式非法值。
        assert!(matches!(
            parse_args(["-p", "任务", "--approval-policy=oops"]),
            Err(ArgsError::UnknownPolicyValue(_))
        ));
        assert_eq!(
            parse_args(["runtime", "start"]),
            Ok(Command::Runtime(RuntimeSub::Start))
        );
        assert_eq!(
            parse_args(["runtime", "status"]),
            Ok(Command::Runtime(RuntimeSub::Status))
        );
        assert_eq!(
            parse_args(Vec::<String>::new()),
            Ok(Command::Tui {
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                models: ModelFlags::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
                runtime_mode: TuiRuntimeMode::InProcess,
                warnings: Vec::new(),
            }),
            "无参 = 默认 TUI"
        );
        assert_eq!(parse_args(["--version"]), Ok(Command::Version));
        assert_eq!(parse_args(["-V"]), Ok(Command::Version));
    }

    /// runtime 五子命令全解析（stop/restart/logs 语义归 T10，解析先行）。
    #[test]
    fn runtime_all_subs_parse() {
        for (lit, want) in [
            ("start", RuntimeSub::Start),
            ("status", RuntimeSub::Status),
            ("stop", RuntimeSub::Stop),
            ("restart", RuntimeSub::Restart),
            ("logs", RuntimeSub::Logs),
        ] {
            assert_eq!(
                parse_args(["runtime", lit]),
                Ok(Command::Runtime(want)),
                "{lit}"
            );
        }
    }

    /// P1 / plan-memory-dream：`runtime dream` 旗面解析（缺省 dry-run；`--apply`；
    /// `--max-items <N>` 与 `--max-items=<N>`；非法值/缺值 fail-loud）。
    #[test]
    fn runtime_dream_flags_parse() {
        // 缺省 = 只出报告（apply=false、max_items=None ⇒ 消费侧取 core 缺省）。
        assert_eq!(
            parse_args(["runtime", "dream"]),
            Ok(Command::Runtime(RuntimeSub::Dream {
                apply: false,
                max_items: None
            }))
        );
        assert_eq!(
            parse_args(["runtime", "dream", "--apply"]),
            Ok(Command::Runtime(RuntimeSub::Dream {
                apply: true,
                max_items: None
            }))
        );
        assert_eq!(
            parse_args(["runtime", "dream", "--max-items", "5"]),
            Ok(Command::Runtime(RuntimeSub::Dream {
                apply: false,
                max_items: Some(5)
            }))
        );
        assert_eq!(
            parse_args(["runtime", "dream", "--max-items=5", "--apply"]),
            Ok(Command::Runtime(RuntimeSub::Dream {
                apply: true,
                max_items: Some(5)
            }))
        );
        // 非法值 fail-loud（不静默当缺省）。
        assert!(matches!(
            parse_args(["runtime", "dream", "--max-items", "abc"]),
            Err(ArgsError::BadMaxItems(ref s)) if s == "abc"
        ));
        // 缺值 fail-loud。
        assert!(matches!(
            parse_args(["runtime", "dream", "--max-items"]),
            Err(ArgsError::Invalid(Key::ErrFlagNeedsValue, _))
        ));
        // 未知旗不吞。
        assert!(matches!(
            parse_args(["runtime", "dream", "--force"]),
            Err(ArgsError::UnknownFlag(ref s)) if s == "--force"
        ));
    }

    /// 负例：未知 flag / -p 缺 goal / runtime 缺 sub / 未知 sub / --init 多参。
    #[test]
    fn negatives_are_actionable() {
        let e = parse_args(["--wat"]).expect_err("未知 flag");
        assert!(matches!(e, ArgsError::UnknownFlag(ref a) if a == "--wat"));
        assert!(e.message(Lang::Zh).contains("--help"), "{e:?}");
        let e = parse_args(["-p"]).expect_err("缺 goal");
        assert_eq!(e, ArgsError::MissingGoal);
        let e = parse_args(["runtime"]).expect_err("缺 sub");
        assert_eq!(e, ArgsError::MissingRuntimeSub);
        let e = parse_args(["runtime", "dance"]).expect_err("未知 sub");
        assert!(matches!(e, ArgsError::UnknownRuntimeSub(ref s) if s == "dance"));
        let e = parse_args(["--init", "extra"]).expect_err("--init 不收参数");
        assert!(matches!(e, ArgsError::UnknownFlag(_)));
    }

    /// #108-T3 TC-D3-3/4：--mcp 旗面矩阵——形/可重复/互斥双向/F4 name/缺值缺形。
    /// #108-T8：mcp_push/mcp_disable 错误臂矩阵（互斥双向·缺 =·空段·F4 值域·超长）。
    #[test]
    fn t8_mcp_push_error_arms_matrix() {
        // 缺 =。
        let e = parse_args(["--mcp", "a"]).expect_err("缺 = 拒");
        assert!(e.message(Lang::Zh).contains("name=path"), "{e:?}");
        // 空 name。
        let e = parse_args(["--mcp", "=p"]).expect_err("空 name 拒");
        assert!(e.message(Lang::Zh).contains("均不得为空"), "{e:?}");
        // 空 path。
        let e = parse_args(["--mcp", "a="]).expect_err("空 path 拒");
        assert!(e.message(Lang::Zh).contains("均不得为空"), "{e:?}");
        // F4 值域（空格 + 非法字符）。
        let e = parse_args(["--mcp", "bad name=/p"]).expect_err("F4 拒");
        assert!(e.message(Lang::Zh).contains("值域违规"), "{e:?}");
        // 超长 name（>128）。
        let long = format!("{}=/p", "x".repeat(129));
        let e = parse_args(["--mcp", long.as_str()]).expect_err("超长拒");
        assert!(e.message(Lang::Zh).contains("值域违规"), "{e:?}");
        // 互斥：先 --mcp 后 --no-mcp。
        let e = parse_args(["--mcp", "a=/p", "--no-mcp"]).expect_err("互斥拒");
        assert!(
            e.message(Lang::Zh).contains("--no-mcp 与 --mcp 互斥"),
            "{e:?}"
        );
        // 互斥：先 --no-mcp 后 --mcp。
        let e = parse_args(["--no-mcp", "--mcp", "a=/p"]).expect_err("互斥拒");
        assert!(
            e.message(Lang::Zh).contains("--mcp 与 --no-mcp 互斥"),
            "{e:?}"
        );
    }

    /// #108-T8：缺值/未知旗/=-形/-重复 七臂矩阵（双面）。
    #[test]
    fn t8_missing_value_and_unknown_flag_arms() {
        // TUI 面：--mode 缺值 + 未知旗。
        let e = parse_args(["--mode"]).expect_err("--mode 缺值拒");
        assert!(e.message(Lang::Zh).contains("--mode 缺值"), "{e:?}");
        let e = parse_args(["--bogus"]).expect_err("TUI 面未知旗拒");
        assert!(e.message(Lang::Zh).contains("--bogus"), "{e:?}");
        // -p 面：--skill/--mcp/--role 缺值。
        let e = parse_args(["-p", "x", "--skill"]).expect_err("--skill 缺值拒");
        assert!(e.message(Lang::Zh).contains("--skill 缺值"), "{e:?}");
        let e = parse_args(["-p", "x", "--mcp"]).expect_err("--mcp 缺值拒");
        assert!(e.message(Lang::Zh).contains("--mcp 缺值"), "{e:?}");
        let e = parse_args(["-p", "x", "--role"]).expect_err("--role 缺值拒");
        assert!(e.message(Lang::Zh).contains("--role 缺值"), "{e:?}");
        // -p 面：--mcp= 形（mcp_push 经 = 值）。
        let e = parse_args(["-p", "x", "--mcp=bad name=/p"]).expect_err("=-形 F4 拒");
        assert!(e.message(Lang::Zh).contains("值域违规"), "{e:?}");
        // -p 面：--role 重复给值（eprintln 警告 + 取先）。
        let cmd = parse_args(["-p", "x", "--role", "甲", "--role", "乙"]).expect("重复取先应成");
        let Command::RunPrint { role, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(role.as_deref(), Some("甲"), "取先出现者");
        // doctor 子命令未知附加旗。
        let e = parse_args(["doctor", "--bogus"]).expect_err("doctor extras 拒");
        assert!(e.message(Lang::Zh).contains("--bogus"), "{e:?}");
        // TUI 面：--mode 整体不收（实错信息=仅 -p 面）。
        let e = parse_args(["--mode", "bogus"]).expect_err("TUI 面 --mode 拒");
        assert!(e.message(Lang::Zh).contains("仅 -p 面"), "{e:?}");
        // -p 面：--mode= 形未知值（与空格形分臂）。
        let e = parse_args(["-p", "x", "--mode=bogus"]).expect_err("=-形 --mode 拒");
        assert!(e.message(Lang::Zh).contains("--mode 未知值"), "{e:?}");
        // = 形 --role 重复给值（警告 + 取先）。
        // TUI 面 =-形：重复时后值覆盖（与 -p 面「取先+警告」不同语义——分臂实证）。
        let cmd = parse_args(["--role=丙", "--role=丁"]).expect("=-形重复应成");
        let Command::Tui { role, .. } = cmd else {
            panic!("应 Tui");
        };
        assert_eq!(role.as_deref(), Some("丁"), "TUI =-形后值覆盖");
        // -p 面 =-形重复：警告 + 取先（403 警告臂）。
        let cmd = parse_args(["-p", "x", "--role=戊", "--role=己"]).expect("-p =-形重复应成");
        let Command::RunPrint { role, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(role.as_deref(), Some("戊"), "-p =-形取先");
    }

    /// #108-R6 补测：--mode 旗面双口错误分支（TUI 面仅收 tui；-p 面未知值拒）。
    #[test]
    fn t_r6_mode_face_rejections() {
        let e = parse_args(["--mode=json"]).expect_err("TUI 面拒非 tui");
        assert!(
            matches!(e, ArgsError::Invalid(Key::ErrModeOnlyPrintFace, _)),
            "{e:?}"
        );
        let e = parse_args(["-p", "目标", "--mode", "bogus"]).expect_err("-p 面未知值拒");
        assert!(
            matches!(e, ArgsError::Invalid(Key::ErrModeUnknownOnPrintFace, _)),
            "{e:?}"
        );
    }

    #[test]
    fn t3_mcp_flags_matrix() {
        use crate::args::parse_args;
        // TUI 入口：--mcp 可重复 + = 形。
        let cmd = parse_args(["--mcp", "a=/x", "--mcp=b=/y"]).expect("应成");
        let Command::Tui { mcp, .. } = cmd else {
            panic!("应 TUI");
        };
        assert_eq!(mcp.servers, vec!["a=/x".to_string(), "b=/y".to_string()]);
        assert!(!mcp.no_mcp);
        // -p 口。
        let cmd = parse_args(["-p", "目标", "--mcp", "s=/p"]).expect("应成");
        let Command::RunPrint { mcp, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(mcp.servers.len(), 1);
        // --no-mcp 单用。
        let cmd = parse_args(["--no-mcp"]).expect("应成");
        let Command::Tui { mcp, .. } = cmd else {
            panic!("应 TUI");
        };
        assert!(mcp.no_mcp);
        assert!(mcp.servers.is_empty());
        // 互斥双向 fail-closed。
        assert!(parse_args(["--mcp", "a=/x", "--no-mcp"]).is_err());
        assert!(parse_args(["--no-mcp", "--mcp", "a=/x"]).is_err());
        // F4 name 值域（空格/中文/空 name）。
        assert!(parse_args(["--mcp", "a b=/x"]).is_err());
        assert!(parse_args(["--mcp", "坏=/x"]).is_err());
        assert!(parse_args(["--mcp", "=/x"]).is_err());
        // 缺 = / 缺值 / 空 path。
        assert!(parse_args(["--mcp", "/x"]).is_err());
        assert!(parse_args(["--mcp"]).is_err());
        assert!(parse_args(["--mcp", "a="]).is_err());
        // 未知旗仍拒（收紧面延续）。
        assert!(parse_args(["-p", "x", "--mcpa=b"]).is_err());
    }

    /// #108-T4 TC-D3-5：--mode 矩阵——json/rpc 缺省/互斥口/TUI 面限定。
    #[test]
    fn t4_mode_flags_matrix() {
        use crate::args::{RunMode, parse_args};
        // 缺省 json（现行为零变化）。
        let cmd = parse_args(["-p", "目标"]).expect("应成");
        let Command::RunPrint { mode, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(mode, RunMode::Json);
        // 显式 json/rpc。
        let cmd = parse_args(["-p", "目标", "--mode", "json"]).expect("应成");
        let Command::RunPrint { mode, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(mode, RunMode::Json);
        let cmd = parse_args(["-p", "目标", "--mode=rpc"]).expect("应成");
        let Command::RunPrint { mode, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(mode, RunMode::Rpc);
        // --mode tui 与 -p 互斥。
        assert!(parse_args(["-p", "目标", "--mode", "tui"]).is_err());
        assert!(parse_args(["-p", "目标", "--mode=tui"]).is_err());
        // 未知值拒。
        assert!(parse_args(["-p", "目标", "--mode", "yaml"]).is_err());
        assert!(parse_args(["-p", "目标", "--mode"]).is_err());
        // TUI 入口：--mode tui 成；json/rpc 拒。
        let cmd = parse_args(["--mode", "tui"]).expect("应成");
        assert!(matches!(cmd, Command::Tui { .. }));
        assert!(parse_args(["--mode", "json"]).is_err());
        assert!(parse_args(["--mode", "rpc"]).is_err());
    }

    // ─────────────── #124 CLI-3：模型面旗 ───────────────

    /// 从 `-p` 面取出归并后的模型目标。
    fn target_of(argv: &[&str]) -> Result<ModelTarget, ArgsError> {
        let mut v = vec!["-p", "目标"];
        v.extend_from_slice(argv);
        let Command::RunPrint { models, .. } = parse_args(v)? else {
            panic!("应 RunPrint");
        };
        models.target()
    }

    /// `--model` 拆解矩阵：内嵌 provider / 档位 / 二者 / 不切情形。
    #[test]
    fn cli3_model_spec_matrix() {
        for (spec, wp, wm, wt) in [
            ("glm-5.3", None, "glm-5.3", None),
            ("jingyuan/glm-5.3", Some("jingyuan"), "glm-5.3", None),
            ("glm-5.3:high", None, "glm-5.3", Some("high")),
            (
                "jingyuan/glm-5.3:max",
                Some("jingyuan"),
                "glm-5.3",
                Some("max"),
            ),
            // 非档位后缀 ⇒ **不当档位切**（避免误伤含 `:` 的模型名）。
            ("weird:name", None, "weird:name", None),
            // 空 provider / 空 id ⇒ 不切 provider（退化为整串模型名）。
            ("/glm", None, "/glm", None),
            ("jingyuan/", None, "jingyuan/", None),
        ] {
            let t = target_of(&["--model", spec]).expect("应成");
            assert_eq!(t.provider.as_deref(), wp, "{spec} provider");
            assert_eq!(t.model, wm, "{spec} model");
            assert_eq!(t.thinking.as_deref(), wt, "{spec} thinking");
        }
    }

    /// `--provider` 与 `--model` 的一致性（含 TUI 入口与 `=` 形式）。
    #[test]
    fn cli3_provider_consistency() {
        // 单独 `--provider` ⇒ fail-loud（与 pi 同：「需与 --model 同用」）。
        let e = target_of(&["--provider", "jingyuan"]).expect_err("应拒");
        assert!(e.message(Lang::Zh).contains("需与 --model 同用"), "{e:?}");
        // 与内嵌 provider 一致 ⇒ 成。
        let t = target_of(&["--provider", "jingyuan", "--model", "jingyuan/glm"]).expect("应成");
        assert_eq!(t.provider.as_deref(), Some("jingyuan"));
        assert_eq!(t.model, "glm");
        // 冲突 ⇒ fail-loud（不静默取任一侧）。
        let e = target_of(&["--provider", "a", "--model", "b/m"]).expect_err("应拒");
        assert!(e.message(Lang::Zh).contains("冲突"), "{e:?}");
        // `=` 形式。
        let t = target_of(&[
            "--provider=jingyuan",
            "--model=jingyuan/m",
            "--thinking=low",
        ])
        .expect("应成");
        assert_eq!(t.thinking.as_deref(), Some("low"));
        // TUI 入口同样接受模型面旗。
        let cmd = parse_args(["--model", "jingyuan/m", "--api-key", "sk-x"]).expect("应成");
        let Command::Tui { models, .. } = cmd else {
            panic!("应 Tui");
        };
        assert_eq!(models.model.as_deref(), Some("jingyuan/m"));
        assert_eq!(models.api_key.as_deref(), Some("sk-x"));
    }

    /// `--thinking` / `--model ..:档位` 值域 + 冲突。
    #[test]
    fn cli3_thinking_value_domain() {
        for lvl in THINKING_LEVELS {
            let t = target_of(&["--thinking", lvl]).expect("值域内应成");
            assert_eq!(t.thinking.as_deref(), Some(*lvl));
        }
        let e = target_of(&["--thinking", "bogus"]).expect_err("值域外应拒");
        assert!(matches!(e, ArgsError::BadThinkingLevel(ref s) if s == "bogus"));
        assert!(e.message(Lang::Zh).contains("xhigh"), "文案应列值域：{e:?}");
        // 显式旗与内嵌档位冲突 ⇒ fail-loud。
        let e = target_of(&["--thinking", "high", "--model", "m:low"]).expect_err("应拒");
        assert!(e.message(Lang::Zh).contains("冲突"), "{e:?}");
        // 一致 ⇒ 成。
        let t = target_of(&["--thinking", "high", "--model", "m:high"]).expect("应成");
        assert_eq!(t.thinking.as_deref(), Some("high"));
    }

    /// **TC-MAT-5-3**：`--provider x --model auto` ⇒ `ArgsError`（D13：`auto` 没有
    /// provider 语义，fail-loud 拒绝）。
    #[test]
    fn mat_5_3_provider_with_model_auto_is_rejected() {
        let e = target_of(&["--provider", "jingyuan", "--model", "auto"]).expect_err("应拒");
        assert!(
            e.message(Lang::Zh).contains("不能与 --model auto 同用"),
            "{e:?}"
        );
        // `--model auto` 单独 ⇒ 成，且 `auto=true`、`model` 为空（不写 defaultModel）。
        let t = target_of(&["--model", "auto"]).expect("应成");
        assert!(t.auto, "auto 旗标置位：{t:?}");
        assert!(
            t.model.is_empty(),
            "auto 不是模型名（不写 defaultModel）：{t:?}"
        );
        assert_eq!(t.provider, None);
        // 普通模型不受影响。
        let t = target_of(&["--model", "glm-5.3"]).expect("应成");
        assert!(!t.auto);
        assert_eq!(t.model, "glm-5.3");
    }

    /// **TC-MAT-5-4**：`--model auto --models '*glm*'` ⇒ 不因白名单报错（auto 不是模型，
    /// 不参与白名单匹配）。
    #[test]
    fn mat_5_4_model_auto_skips_models_whitelist() {
        let t = target_of(&["--model", "auto", "--models", "*glm*"]).expect("不得因白名单报错");
        assert!(t.auto, "{t:?}");
        assert!(t.model.is_empty());
        // 对照：具体模型仍受白名单约束（不回归）。
        let e = target_of(&["--model", "gpt-4o", "--models", "*glm*"]).expect_err("应拒");
        assert!(e.message(Lang::Zh).contains("不匹配"), "{e:?}");
    }

    /// `--models` 白名单：命中成 / 不命中 fail-loud / 空清单 fail-loud。
    #[test]
    fn cli3_models_whitelist() {
        let t = target_of(&["--model", "jingyuan/glm-5.3", "--models", "*glm*"]).expect("命中应成");
        assert_eq!(t.model, "glm-5.3");
        let e = target_of(&["--model", "jingyuan/gpt-4o", "--models", "*glm*,*sonnet*"])
            .expect_err("不命中应拒");
        assert!(e.message(Lang::Zh).contains("不匹配"), "{e:?}");
        let e = target_of(&["--models", " , "]).expect_err("空清单应拒");
        assert!(e.message(Lang::Zh).contains("清单为空"), "{e:?}");
        // `--models` 单独出现（无 --model）合法：只约束会话，不得报错。
        let t = target_of(&["--models", "*glm*"]).expect("应成");
        assert!(t.model.is_empty());
    }

    /// 手写 glob：`*` 通配 / 大小写不敏感 / 多模式逗号分隔。
    #[test]
    fn cli3_glob_match_matrix() {
        for (pat, m, want) in [
            ("*glm*", "jingyuan/glm-5.3", true),
            ("*GLM*", "jingyuan/glm-5.3", true),
            ("glm-5.3", "glm-5.3", true),
            ("glm", "glm-5.3", false),
            ("*", "anything", true),
            ("a*b*c", "axxbyyc", true),
            ("a*b*c", "axxc", false),
            (" *sonnet* , *glm* ", "glm-5.3", true),
        ] {
            assert_eq!(model_pattern_match(pat, m), want, "{pat} vs {m}");
        }
    }

    /// `--list-models`：可选 search；多余位置参数 fail-loud。
    #[test]
    fn cli3_list_models_parse() {
        assert_eq!(
            parse_args(["--list-models"]),
            Ok(Command::ListModels { search: None })
        );
        assert_eq!(
            parse_args(["--list-models", "glm"]),
            Ok(Command::ListModels {
                search: Some("glm".into())
            })
        );
        // 多余参数 ⇒ 拒（不静默吞）。
        assert!(parse_args(["--list-models", "a", "b"]).is_err());
    }

    /// 模型面旗缺值 ⇒ 拒（逐旗）。
    #[test]
    fn cli3_model_flags_require_value() {
        for f in MODEL_FLAG_NAMES {
            let e = target_of(&[f]).expect_err("缺值应拒");
            assert!(e.message(Lang::Zh).contains("缺值"), "{f}: {e:?}");
        }
    }

    /// 重复给值 ⇒ 取先出现者（与 `-p` 面其余旗标同纪律），两形均覆盖。
    #[test]
    fn cli3_model_flags_duplicate_takes_first() {
        // `--flag value` 形。
        let t = target_of(&["--model", "first", "--model", "second"]).expect("应成");
        assert_eq!(t.model, "first");
        let t = target_of(&["--thinking", "low", "--thinking", "high"]).expect("应成");
        assert_eq!(t.thinking.as_deref(), Some("low"));
        // `--flag=value` 形。
        let t = target_of(&["--model=first", "--model=second"]).expect("应成");
        assert_eq!(t.model, "first");
        // TUI 面：`--api-key` / `--models` / `--provider` 重复。
        let cmd = parse_args(["--api-key", "k1", "--api-key=k2"]).expect("应成");
        let Command::Tui { models, .. } = cmd else {
            panic!("应 Tui")
        };
        assert_eq!(models.api_key.as_deref(), Some("k1"));
        let cmd = parse_args(["--models", "*a*", "--models=*b*"]).expect("应成");
        let Command::Tui { models, .. } = cmd else {
            panic!("应 Tui")
        };
        assert_eq!(models.models.as_deref(), Some("*a*"));
        let t = target_of(&[
            "--provider",
            "jingyuan",
            "--provider",
            "other",
            "--model",
            "m",
        ])
        .expect("应成");
        assert_eq!(t.provider.as_deref(), Some("jingyuan"));
    }

    /// 空取值 / `--` 形参数 / 异常形状的降级语义。
    #[test]
    fn cli3_degenerate_shapes() {
        // `--model=`（空模型名）：不 panic；归并为空模型（下游按 config 缺省走）。
        let t = target_of(&["--model="]).expect("应成");
        assert!(t.model.is_empty());
        assert!(t.provider.is_none());
        // `--list-models` 后跟旗标形 token ⇒ **不当 search**，且剩余 ⇒ fail-loud。
        assert!(parse_args(["--list-models", "--provider"]).is_err());
        // 非长形（无 `--` 前缀）的 `=` 不入 `split_eq` 分支。
        assert!(parse_args(["-p", "目标", "-a=1"]).is_err());
        // `Invalid` 变体文案**不得**带「未知参数」前缀（与 UnknownFlag 区分）。
        // `Invalid` 是**结构化**的（键 + 参数）⇒ 文案按语言取（不再是裸字符串）。
        let e = ArgsError::Invalid(Key::ErrThemeAliasConflict, vec!["a".into(), "b".into()]);
        assert!(
            e.message(Lang::Zh).contains("--theme"),
            "{}",
            e.message(Lang::Zh)
        );
    }

    /// glob 回滚分支（`star != usize::MAX`）与引号/边界形状。
    #[test]
    fn cli3_glob_backtracking() {
        for (pat, m, want) in [
            ("a*b*c", "aXXbYYc", true),
            ("a*b*c", "aXXbYY", false),
            ("ab*", "ab", true),
            ("*ab", "xab", true),
            ("*ab", "abx", false),
            ("**a**", "a", true),
            ("abc", "abc", true),
            ("abc", "abd", false),
        ] {
            assert_eq!(model_pattern_match(pat, m), want, "{pat} vs {m}");
        }
    }

    // ─────────────── #124 CLI-4：会话面旗 ───────────────

    /// 取 `-p` 面的会话计划（`-p` 面与 TUI 面共用 `SessionFlags::plan`）。
    fn plan_of(argv: &[&str]) -> Result<SessionPlan, ArgsError> {
        let cmd = parse_args(argv)?;
        let session = match cmd {
            Command::RunPrint { session, .. } | Command::Tui { session, .. } => session,
            other => panic!("应 RunPrint/Tui，得：{other:?}"),
        };
        session.plan()
    }

    #[test]
    fn cli4_session_choice_matrix() {
        use SessionChoice as C;
        // 无旗 ⇒ Auto（现状零变化）。
        assert_eq!(plan_of(&["-p", "x"]).unwrap().choice, C::Auto);
        // --new。
        assert_eq!(plan_of(&["-p", "x", "--new"]).unwrap().choice, C::New);
        // -c / --continue。
        for f in ["-c", "--continue"] {
            assert_eq!(plan_of(&["-p", "x", f]).unwrap().choice, C::Continue, "{f}");
        }
        // -r 裸 ⇒ Picker；-r <id> / --resume=<id> ⇒ Resume。
        assert_eq!(plan_of(&["-p", "x", "-r"]).unwrap().choice, C::Picker);
        assert_eq!(plan_of(&["-p", "x", "--resume"]).unwrap().choice, C::Picker);
        assert_eq!(
            plan_of(&["-p", "x", "-r", "abc"]).unwrap().choice,
            C::Resume(SessionRef {
                id: "abc".into(),
                dir: None
            })
        );
        assert_eq!(
            plan_of(&["-p", "x", "--resume=abc"]).unwrap().choice,
            C::Resume(SessionRef {
                id: "abc".into(),
                dir: None
            })
        );
        // `-r` 后跟旗形 ⇒ 不当值（裸形式）；裸 Picker 与 --new 互斥。
        assert!(plan_of(&["-p", "x", "-r", "--new"]).is_err());
        // --session / --fork。
        assert_eq!(
            plan_of(&["-p", "x", "--session", "abc"]).unwrap().choice,
            C::Resume(SessionRef {
                id: "abc".into(),
                dir: None
            })
        );
        assert_eq!(
            plan_of(&["-p", "x", "--fork", "abc"]).unwrap().choice,
            C::Fork(SessionRef {
                id: "abc".into(),
                dir: None
            })
        );
        // --no-session。
        assert_eq!(
            plan_of(&["-p", "x", "--no-session"]).unwrap().choice,
            C::NoSession
        );
    }

    #[test]
    fn cli4_session_path_form_carries_dir() {
        let p = plan_of(&["-p", "x", "--session", "/tmp/a/b/sid1.jsonl"]).unwrap();
        assert_eq!(
            p.choice,
            SessionChoice::Resume(SessionRef {
                id: "sid1".into(),
                dir: Some("/tmp/a/b".into())
            })
        );
        // 有目录无 ID ⇒ 拒。
        assert!(plan_of(&["-p", "x", "--session", "/tmp/a.b/.jsonl"]).is_err());
        // 空值 ⇒ 拒。
        assert!(plan_of(&["-p", "x", "--session", ""]).is_err());
        assert!(plan_of(&["-p", "x", "--resume="]).is_err());
    }

    #[test]
    fn cli4_session_conflicts_fail_loud() {
        // 五选一互斥。
        for argv in [
            vec!["-p", "x", "-c", "--new"],
            vec!["-p", "x", "-c", "--session", "a"],
            vec!["-p", "x", "--session", "a", "--fork", "b"],
            vec!["-p", "x", "-r", "--fork", "b"],
            vec!["-p", "x", "--new", "--fork", "b"],
        ] {
            assert!(plan_of(&argv).is_err(), "应互斥拒：{argv:?}");
        }
        // --no-session 与一切会话选择旗 + -n + --session-dir 互斥。
        for argv in [
            vec!["-p", "x", "--no-session", "-c"],
            vec!["-p", "x", "--no-session", "--session", "a"],
            vec!["-p", "x", "--no-session", "-n", "t"],
            vec!["-p", "x", "--no-session", "--session-dir", "/tmp"],
        ] {
            assert!(plan_of(&argv).is_err(), "应互斥拒：{argv:?}");
        }
        // -n 只对新建有效。
        for argv in [
            vec!["-p", "x", "-n", "t", "-c"],
            vec!["-p", "x", "-n", "t", "--session", "a"],
            vec!["-p", "x", "-n", "t", "--fork", "a"],
        ] {
            assert!(plan_of(&argv).is_err(), "应拒：{argv:?}");
        }
        // -n 与 --new 可共存。
        let p = plan_of(&["-p", "x", "--new", "-n", "我的会话"]).unwrap();
        assert_eq!(p.choice, SessionChoice::New);
        assert_eq!(p.name.as_deref(), Some("我的会话"));
        // -n 单独（Auto）也可。
        let p = plan_of(&["-p", "x", "-n", "t"]).unwrap();
        assert_eq!(p.choice, SessionChoice::Auto);
        assert_eq!(p.name.as_deref(), Some("t"));
    }

    #[test]
    fn cli4_session_dir_and_tui_entry() {
        let p = plan_of(&["-p", "x", "--session-dir", "/tmp/s"]).unwrap();
        assert_eq!(p.dir.as_deref(), Some("/tmp/s"));
        // TUI 入口同样接受会话旗（首 token 判定收录）。
        assert_eq!(
            plan_of(&["--continue"]).unwrap().choice,
            SessionChoice::Continue
        );
        assert_eq!(plan_of(&["--new"]).unwrap().choice, SessionChoice::New);
        assert_eq!(
            plan_of(&["--no-session"]).unwrap().choice,
            SessionChoice::NoSession
        );
        assert_eq!(
            plan_of(&["-n", "t", "--new"]).unwrap().name.as_deref(),
            Some("t")
        );
        // 未知会话旗仍拒。
        assert!(parse_args(["--sessions"]).is_err());
        assert!(parse_args(["--fork"]).is_err(), "--fork 缺值应拒");
        assert!(
            parse_args(["--session-dir"]).is_err(),
            "--session-dir 缺值应拒"
        );
    }

    /// #124 CLI-4：`=` 形全覆盖（会话旗）+ `session_flag_set` 未知旗拒。
    #[test]
    fn cli4_session_eq_forms_and_unknown() {
        use SessionChoice as C;
        assert_eq!(
            plan_of(&["-p", "x", "--session=abc"]).unwrap().choice,
            C::Resume(SessionRef {
                id: "abc".into(),
                dir: None
            })
        );
        assert_eq!(
            plan_of(&["-p", "x", "--fork=abc"]).unwrap().choice,
            C::Fork(SessionRef {
                id: "abc".into(),
                dir: None
            })
        );
        let p = plan_of(&["-p", "x", "--new", "--name=标题"]).unwrap();
        assert_eq!(p.choice, C::New);
        assert_eq!(p.name.as_deref(), Some("标题"));
        let p = plan_of(&["-p", "x", "--session-dir=/tmp/sd"]).unwrap();
        assert_eq!(p.dir.as_deref(), Some("/tmp/sd"));
        // `=` 形空值 ⇒ 拒（need() 分支）。
        for bad in ["--session=", "--fork=", "--name=", "--session-dir="] {
            assert!(plan_of(&["-p", "x", bad]).is_err(), "{bad} 空值应拒");
        }
        // session_flag_set 未知旗 ⇒ UnknownFlag（不经 parse_args，直调）。
        let mut s = SessionFlags::default();
        assert!(session_flag_set("--bogus", None, &mut s).is_err());
        // session_eq 对非会话 `=` 形透传 false（交给模型旗面）。
        assert!(!session_eq("--model=x", &mut s).unwrap());
        assert!(!session_eq("--role=x", &mut s).unwrap());
    }

    /// #124 CLI-4：`-p` 面与 TUI 面共享同一 plan（同 argv 同结果）。
    #[test]
    fn cli4_two_faces_same_plan() {
        let a = parse_args(["-p", "x", "--new", "-n", "T"]).unwrap();
        let b = parse_args(["--new", "-n", "T"]).unwrap();
        let sa = match a {
            Command::RunPrint { session, .. } => session,
            o => panic!("{o:?}"),
        };
        let sb = match b {
            Command::Tui { session, .. } => session,
            o => panic!("{o:?}"),
        };
        assert_eq!(sa, sb);
        assert_eq!(sa.plan().unwrap(), sb.plan().unwrap());
    }

    /// #124 CLI-4：`parse_session_ref` 相对路径形 / 深层路径 / 尾斜杠边界。
    #[test]
    fn cli4_session_ref_shapes() {
        for (v, id, dir) in [
            ("a/b/sid.jsonl", "sid", Some("a/b")),
            ("sid.jsonl", "sid", None),
            ("/deep/x/y/z.jsonl", "z", Some("/deep/x/y")),
        ] {
            let p = plan_of(&["-p", "x", "--session", v]).unwrap();
            assert_eq!(
                p.choice,
                SessionChoice::Resume(SessionRef {
                    id: id.into(),
                    dir: dir.map(|d| d.to_string())
                }),
                "{v}"
            );
        }
        // `.jsonl` 结尾但 ID 为空 ⇒ 拒。
        assert!(plan_of(&["-p", "x", "--session", ".jsonl"]).is_err());
        assert!(plan_of(&["-p", "x", "--session", "/tmp/.jsonl"]).is_err());
    }

    /// #124 CLI-4：三旗同上 ⇒ 互斥错误列出全部；`--no-session` 单独 OK。
    #[test]
    fn cli4_session_conflict_message_lists_all() {
        let e = plan_of(&["-p", "x", "-c", "--session", "a", "--fork", "b"]).unwrap_err();
        let msg = e.message(Lang::Zh);
        assert!(msg.contains("互斥"), "{msg}");
        assert!(msg.contains("-c/--continue"), "{msg}");
        assert!(msg.contains("--session"), "{msg}");
        assert!(msg.contains("--fork"), "{msg}");
        // --no-session 单独：choice=NoSession，name/dir 皆 None。
        let p = plan_of(&["-p", "x", "--no-session"]).unwrap();
        assert_eq!(p.choice, SessionChoice::NoSession);
        assert!(p.name.is_none() && p.dir.is_none());
        // -n 与 --session-dir 可共存（都只对新建有意义）。
        let p = plan_of(&["-p", "x", "-n", "T", "--session-dir", "/s"]).unwrap();
        assert_eq!(p.name.as_deref(), Some("T"));
        assert_eq!(p.dir.as_deref(), Some("/s"));
    }

    /// #132 T4.1：位置 token 分类（`@path` / `@@` 转义 / 其余不算）。
    #[test]
    fn t132_classify_positional() {
        assert_eq!(
            classify_positional("@a.md"),
            Some(Positional::Attachment(Attachment {
                path: "a.md".into()
            }))
        );
        assert_eq!(
            classify_positional("@../x.png"),
            Some(Positional::Attachment(Attachment {
                path: "../x.png".into()
            }))
        );
        assert_eq!(
            classify_positional("@@a.md"),
            Some(Positional::Literal("@a.md".into()))
        );
        assert_eq!(classify_positional("@"), None, "孤立 @ 不猜路径");
        assert_eq!(classify_positional("plain"), None);
        assert_eq!(classify_positional("-p"), None, "旗标不参与");
        assert_eq!(classify_positional(""), None);
    }

    /// #132 T4.1 / AC-1、AC-4：`@file` 按**出现序**收集；`-p` 前后都接受。
    #[test]
    fn t132_at_file_collected_in_order() {
        match parse_args(["-p", "总结", "@a.md", "@b.png"]).expect("解析") {
            Command::RunPrint { first, goal, .. } => {
                assert_eq!(goal, "总结");
                let paths: Vec<&str> = first.attachments.iter().map(|a| a.path.as_str()).collect();
                assert_eq!(paths, ["a.md", "b.png"], "顺序 = 出现序");
                assert!(first.literals.is_empty());
            }
            other => panic!("{other:?}"),
        }
        // AC-1 的写法：位置附件在 `-p` **之前**。
        match parse_args(["@spec.md", "-p", "总结"]).expect("解析") {
            Command::RunPrint { first, goal, .. } => {
                assert_eq!(goal, "总结");
                assert_eq!(first.attachments[0].path, "spec.md");
            }
            other => panic!("{other:?}"),
        }
        // `@@` 转义 ⇒ 进文本段（不触发读文件）。
        match parse_args(["@@lit", "-p", "x"]).expect("解析") {
            Command::RunPrint { first, .. } => {
                assert_eq!(first.literals, ["@lit"]);
                assert!(first.attachments.is_empty());
            }
            other => panic!("{other:?}"),
        }
    }

    /// #132 业主裁定 **(b)** / AC-9：**`-p` 的值永远是字面文本**，绝不被切成附件。
    #[test]
    fn t132_goal_value_is_never_treated_as_attachment() {
        match parse_args(["-p", "@a.md 总结"]).expect("解析") {
            Command::RunPrint { first, goal, .. } => {
                assert_eq!(goal, "@a.md 总结", "整串保持字面（不被 token 切分）");
                assert!(first.attachments.is_empty(), "不得切成附件");
                assert!(first.literals.is_empty());
            }
            other => panic!("{other:?}"),
        }
    }

    /// #132：`@x` 后面**不跟** `-p` ⇒ 仍是「未知参数」（不静默进 TUI —— 行为不回归）。
    #[test]
    fn t132_leading_at_without_print_is_still_unknown() {
        assert_eq!(
            parse_args(["@a.md"]),
            Err(ArgsError::UnknownFlag("@a.md".into()))
        );
        assert_eq!(
            parse_args(["@a.md", "doctor"]),
            Err(ArgsError::UnknownFlag("@a.md".into()))
        );
    }

    // ═══════════════ Epic #169 T3（第二片）：错误/告警的语言与结构 ═══════════════

    /// **AC-3**：判定链驱动取词——同一错误在三语下渲染出三种语种，且**无串味**。
    ///
    /// ★ 为什么用「整体渲染串」而不是逐条断言：逐条只能证明「这条翻对了」，
    ///   证明不了「不会漏掉某条路径」——本测试要求**每条错误变体**都随语言变化。
    #[test]
    fn t169_error_messages_follow_the_language() {
        let cases: Vec<ArgsError> = vec![
            ArgsError::UnknownFlag("--wat".into()),
            ArgsError::MissingGoal,
            ArgsError::MissingRuntimeSub,
            ArgsError::UnknownRuntimeSub("dance".into()),
            ArgsError::MissingPolicyValue,
            ArgsError::UnknownPolicyValue("yolo".into()),
            ArgsError::BadThinkingLevel("bogus".into()),
            ArgsError::Invalid(Key::ErrMcpConflictMcpFirst, vec![]),
            ArgsError::Invalid(Key::ErrFlagNeedsValue, vec!["--role".into()]),
            ArgsError::Invalid(
                Key::ErrToolUnknown,
                vec!["-t".into(), "nope".into(), "bash".into()],
            ),
        ];
        for e in &cases {
            let zh = e.message(Lang::Zh);
            let en = e.message(Lang::En);
            let ja = e.message(Lang::Ja);
            assert_ne!(zh, en, "同一条错误 zh/en 相同（疑似未接目录）：{e:?}");
            assert_ne!(zh, ja, "同一条错误 zh/ja 相同（疑似未接目录）：{e:?}");
            // 占位符必须被真实替换——**任何**语言下都不得残留。
            for (tag, m) in [("zh", &zh), ("en", &en), ("ja", &ja)] {
                assert!(!m.contains("{}"), "{tag} 面残留占位符：{m}（{e:?}）");
            }
        }
    }

    /// **en 面不得含 CJK**（本片新增 42 键，与 `messages.rs` 的那条守卫同口径）。
    ///
    /// 为什么在**这里**再断一遍：`messages.rs` 的守卫遍历的是**表里的键**，
    /// 而「某个 `ArgsError` 变体忘了接目录、退回硬编码中文」是**另一个**失效形态——
    /// 那条守卫看不见它。本测试从**变体**侧出发，两条互补。
    #[test]
    fn t169_error_messages_have_no_cjk_in_english() {
        let is_cjk = |c: char| matches!(c as u32, 0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff);
        for e in [
            ArgsError::UnknownFlag("--wat".into()),
            ArgsError::MissingGoal,
            ArgsError::MissingRuntimeSub,
            ArgsError::UnknownRuntimeSub("dance".into()),
            ArgsError::MissingPolicyValue,
            ArgsError::UnknownPolicyValue("yolo".into()),
            ArgsError::BadThinkingLevel("bogus".into()),
            ArgsError::Invalid(Key::ErrDoubleDashOnlyPrintFace, vec![]),
            ArgsError::Invalid(Key::ErrInstallNeedsSource, vec![]),
            ArgsError::Invalid(Key::ErrConfigSubUnknown, vec!["x".into()]),
        ] {
            let en = e.message(Lang::En);
            if let Some(c) = en.chars().find(|c| is_cjk(*c)) {
                panic!("en 面含 CJK 字符 {c:?}（疑似漏译）：{en}（{e:?}）");
            }
        }
    }

    /// **结构收紧（本片核心）**：成句文案**不得**再走 `UnknownFlag`。
    ///
    /// 失效形态（旧实现在 `install` / `update` / `config` 上确实发生过）：
    /// 把一句说明当「裸旗名」传进 `UnknownFlag` ⇒ 渲染成
    /// `未知参数：install 需要源（…）——运行 --help …`（畸形报文）。
    ///
    /// ★ **变异验证**：把任一 `Invalid` 改回 `UnknownFlag("install 需要源…")` ⇒ 本测试红。
    #[test]
    fn t169_sentences_never_ride_unknown_flag() {
        for (argv, want) in [
            (vec!["install"], Key::ErrInstallNeedsSource),
            (vec!["update"], Key::ErrUpdateNeedsTarget),
            (vec!["config"], Key::ErrConfigNeedsSubcommand),
            (vec!["config", "get"], Key::ErrConfigGetNeedsKey),
            (vec!["config", "set", "k"], Key::ErrConfigSetNeedsValue),
            (vec!["--"], Key::ErrDoubleDashOnlyPrintFace),
        ] {
            let e = parse_args(&argv).expect_err("应拒");
            assert!(
                matches!(e, ArgsError::Invalid(k, _) if k == want),
                "{argv:?} 应是结构化 Invalid({want:?})，实得 {e:?}"
            );
            // 且渲染结果**不得**带「未知参数」前缀（那是裸旗名专用模板）。
            let zh = e.message(Lang::Zh);
            assert!(!zh.contains("未知参数"), "成句文案误用裸旗名模板：{zh}");
        }
    }

    /// **AC-10 护栏（本片）**：`lang=zh` 的**裸旗名**报文与改动前逐字相同。
    ///
    /// 只钉「裸旗名」这一类——其余类的 `lang=zh` 输出在本片**有意**变化（去掉了误挂的
    /// 「未知参数…——运行 --help」尾巴），那些变化已在台账逐条登记（A/B 实测 27 例）。
    #[test]
    fn t169_zh_bare_flag_message_is_frozen() {
        let e = ArgsError::UnknownFlag("--wat".into());
        assert_eq!(
            e.message(Lang::Zh),
            "未知参数：--wat——运行 `soxbot --help` 查看全部选项"
        );
        let e = ArgsError::MissingGoal;
        assert_eq!(
            e.message(Lang::Zh),
            "-p 需要一个目标参数：soxbot -p \"<目标>\" [-a]"
        );
        let e = ArgsError::UnknownRuntimeSub("dance".into());
        assert_eq!(
            e.message(Lang::Zh),
            "未知 runtime 子命令：dance——可用：start | status | stop | restart | logs | dream"
        );
        let e = ArgsError::BadMaxItems("-3".into());
        assert_eq!(e.message(Lang::Zh), "--max-items 值非法：-3——须为正整数");
    }

    /// 告警也随语言（`FlagRepeated` / `Policy` 两类）。
    #[test]
    fn t169_warnings_follow_the_language() {
        let w = ParseWarning::FlagRepeated {
            flag: "--role".into(),
            value: "b".into(),
        };
        let zh = w.message(Lang::Zh);
        let en = w.message(Lang::En);
        let ja = w.message(Lang::Ja);
        assert!(zh.contains("--role") && zh.contains('b'), "{zh}");
        assert!(
            en.contains("--role") && en.contains('b') && !en.contains("重复"),
            "{en}"
        );
        assert_ne!(zh, en);
        assert_ne!(zh, ja);
        for m in [&zh, &en, &ja] {
            assert!(!m.contains("{}"), "残留占位符：{m}");
        }
        // Policy：**目录键直接承载**（不是提前拼好的字符串）⇒ 三语各自渲染。
        let p = ParseWarning::Policy(Key::WarnPolicyExplicitOverridesApprove);
        let en = p.message(Lang::En);
        assert!(
            !en.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
            "en 面须为纯英文（不得半翻译）：{en}"
        );
        assert_ne!(p.message(Lang::Zh), en);
    }

    /// `peek_lang`：读不到 / 坏 JSON / 无该键 / 非字符串 ⇒ `None`（**不 fail-loud**）。
    ///
    /// 这是「打印一条错误」的辅助 ⇒ 在错误路径上**不得再造错误**。
    #[test]
    fn t169_peek_lang_never_fails_loud() {
        let tmp = std::env::temp_dir().join(format!("soxbot-peek-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("tmpdir");
        // ① 无 config.json。
        assert_eq!(peek_lang(&tmp), None);
        // ② 坏 JSON。
        std::fs::write(tmp.join("config.json"), "{ not json").expect("w");
        assert_eq!(peek_lang(&tmp), None);
        // ③ 无 lang 键。
        std::fs::write(tmp.join("config.json"), "{\"theme\":\"dark\"}").expect("w");
        assert_eq!(peek_lang(&tmp), None);
        // ④ lang 非字符串。
        std::fs::write(tmp.join("config.json"), "{\"lang\":123}").expect("w");
        assert_eq!(peek_lang(&tmp), None);
        // ⑤ 正常值。
        std::fs::write(tmp.join("config.json"), "{\"lang\":\"ja\"}").expect("w");
        assert_eq!(peek_lang(&tmp), Some("ja".to_string()));
        let _ = std::fs::remove_dir_all(&tmp);
    }
    /// **AC-9 补覆盖**：本片把两处 `Invalid` 文案接进目录后，逐条确认它们**可达性**。
    ///
    /// ★ 结论（**诚实登记**）：`ErrSessionRefEmpty` 从 **CLI 入口不可达** ——
    ///   `--session` / `--fork` 的值都先过 `session_flag_set` 的 `need()`，空值在那里就被
    ///   `ErrFlagNeedsValue` 拦下，`parse_session_ref` 永远拿不到空串。
    ///   该分支在改动前（HEAD）就**同样未被覆盖**（A/B 实证：基线 coverage 与我的一致），
    ///   故不是本片引入；这里**直接调用**把它覆盖掉（比留着死分支好），并在注释里留痕，
    ///   免得后人误以为「CLI 上能触发」。
    #[test]
    fn t169_new_invalid_arms_are_reachable() {
        // ① 直接调用（CLI 不可达，见上）：覆盖 `ErrSessionRefEmpty` 分支。
        let e = parse_session_ref("").expect_err("空引用应拒");
        assert!(
            matches!(e, ArgsError::Invalid(Key::ErrSessionRefEmpty, _)),
            "{e:?}"
        );
        // ② CLI 入口：空 `--session` 被**上游** `need()` 拦下（这就是 ① 不可达的原因）。
        let e = parse_args(["--session", ""]).expect_err("空会话引用应拒");
        assert!(
            matches!(e, ArgsError::Invalid(Key::ErrFlagNeedsValue, _)),
            "空值应由 need() 拦下：{e:?}"
        );
        // ③ `config set` 缺键 ⇒ ErrConfigSetNeedsKey（CLI 可达）。
        let e = parse_args(["config", "set"]).expect_err("缺键应拒");
        assert!(
            matches!(e, ArgsError::Invalid(Key::ErrConfigSetNeedsKey, _)),
            "{e:?}"
        );
        // ④ 三个键都按语言渲染（钉住「新臂也接了目录」）。
        for e in [
            ArgsError::Invalid(Key::ErrSessionRefEmpty, vec![]),
            ArgsError::Invalid(Key::ErrConfigSetNeedsKey, vec![]),
            ArgsError::Invalid(Key::ErrFlagNeedsValue, vec!["--session".into()]),
        ] {
            assert_ne!(e.message(Lang::Zh), e.message(Lang::En), "{e:?}");
        }
    }

    /// TC-DRC-AC1-2：`--runtime` / `--runtime-url` 解析矩阵（#194 CLI-8）。
    #[test]
    fn runtime_flags_parse_matrix() {
        // 缺省 = Auto / 无 url。
        let c = parse_args(["-p", "目标"]).expect("解析");
        let Command::RunPrint { runtime, .. } = c else {
            panic!("应为 RunPrint");
        };
        assert_eq!(runtime.mode, RuntimeAttachMode::Auto);
        assert_eq!(runtime.url, None);
        // 三值 + 等号形 + url 两形。
        for (raw, want) in [
            ("auto", RuntimeAttachMode::Auto),
            ("spawn", RuntimeAttachMode::Spawn),
            ("attach", RuntimeAttachMode::Attach),
        ] {
            let c = parse_args(["-p", "目标", "--runtime", raw]).expect("解析");
            let Command::RunPrint { runtime, .. } = c else {
                panic!("应为 RunPrint");
            };
            assert_eq!(runtime.mode, want, "{raw}");
        }
        let c = parse_args(["-p", "目标", "--runtime=spawn"]).expect("解析");
        let Command::RunPrint { runtime, .. } = c else {
            panic!("应为 RunPrint");
        };
        assert_eq!(runtime.mode, RuntimeAttachMode::Spawn);
        let c = parse_args(["-p", "目标", "--runtime-url", "/tmp/s.sock"]).expect("解析");
        let Command::RunPrint { runtime, .. } = c else {
            panic!("应为 RunPrint");
        };
        assert_eq!(runtime.url.as_deref(), Some("/tmp/s.sock"));
        let c = parse_args(["-p", "目标", "--runtime-url=/x.sock"]).expect("解析");
        let Command::RunPrint { runtime, .. } = c else {
            panic!("应为 RunPrint");
        };
        assert_eq!(runtime.url.as_deref(), Some("/x.sock"));
        // 负例：未知值 / 缺值。
        assert!(parse_args(["-p", "目标", "--runtime", "bogus"]).is_err());
        assert!(parse_args(["-p", "目标", "--runtime"]).is_err());
        assert!(parse_args(["-p", "目标", "--runtime-url"]).is_err());
    }
}
