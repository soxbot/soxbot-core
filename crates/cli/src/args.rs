//! CLI 解析（裁定 #2：手写，零新依赖——子命令与旗标少）。
//!
//! #99-T2：`--approval-policy <auto|ask|deny|deny-readonly>` 与 `--no-approve`
//! 加入 `-p` 面；优先级链与告警见 core `policy_from_flags`（S3 决策 A）。
use soxbot_runtime::ApprovalPolicy;

/// `runtime` 子命令（§4.3 CLI 面）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSub {
    Start,
    Status,
    Stop,
    Restart,
    Logs,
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

/// 解析结果（T9 面；执行循环属 T12/T10）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `--init [--force] [--from-pi]`：生成/覆写/迁移配置（幂等基线不变）。
    Init { force: bool, from_pi: bool },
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
        /// 首轮消息附件与转义文本（#132 T4.1）。
        first: FirstArgs,
    },
    /// `runtime <sub>`。
    Runtime(RuntimeSub),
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
    },
    /// `--list-models [search]`（#124 CLI-3）：列出 models.json 可用模型并退出。
    ListModels { search: Option<String> },
    /// `--version` / `-V` / `-v`。
    Version,
    /// `-h` / `--help`（`topic=None` 为总览；`Some(name)` 为子命令帮助）。
    Help { topic: Option<String> },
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

/// 解析错误（可操作文案由 Display 给出）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgsError {
    UnknownFlag(String),
    MissingGoal,
    MissingRuntimeSub,
    UnknownRuntimeSub(String),
    /// `--approval-policy` 缺值。
    MissingPolicyValue,
    /// `--approval-policy` 值非法（值域：auto|ask|deny|deny-readonly）。
    UnknownPolicyValue(String),
    /// `--thinking` / `--model <..:level>` 档位非法（值域见 [`THINKING_LEVELS`]）。
    BadThinkingLevel(String),
    /// 旗标**已识别但取值/组合非法**（与「未知参数」区分：文案不得误报为未知旗）。
    Invalid(String),
}

impl std::fmt::Display for ArgsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArgsError::UnknownFlag(a) => {
                write!(f, "未知参数：{a}——运行 `soxbot --help` 查看全部选项")
            }
            ArgsError::MissingGoal => {
                write!(f, "-p 需要一个目标参数：soxbot -p \"<目标>\" [-a]")
            }
            ArgsError::MissingRuntimeSub => write!(
                f,
                "runtime 需要子命令：start | status | stop | restart | logs"
            ),
            ArgsError::UnknownRuntimeSub(s) => write!(
                f,
                "未知 runtime 子命令：{s}——可用：start | status | stop | restart | logs"
            ),
            ArgsError::MissingPolicyValue => {
                write!(
                    f,
                    "--approval-policy 缺值——可用：auto|ask|deny|deny-readonly"
                )
            }
            ArgsError::UnknownPolicyValue(v) => write!(
                f,
                "--approval-policy 值非法：{v}——可用：auto|ask|deny|deny-readonly"
            ),
            ArgsError::BadThinkingLevel(v) => write!(
                f,
                "--thinking 值非法：{v}——可用：{}",
                THINKING_LEVELS.join("|")
            ),
            ArgsError::Invalid(m) => write!(f, "{m}"),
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
        return Err(ArgsError::UnknownFlag("--mcp 与 --no-mcp 互斥".into()));
    }
    let Some((name, path)) = val.split_once('=') else {
        return Err(ArgsError::UnknownFlag(format!(
            "--mcp 需要 name=path 形：{val}"
        )));
    };
    if name.is_empty() || path.is_empty() {
        return Err(ArgsError::UnknownFlag(format!(
            "--mcp name/path 均不得为空：{val}"
        )));
    }
    if !soxbot_core::provider::keychain::valid_credential_part(name) {
        return Err(ArgsError::UnknownFlag(format!(
            "--mcp name 值域违规（F4：[A-Za-z0-9._-]{{1,128}}）：{name}"
        )));
    }
    mcp.servers.push(val.to_string());
    Ok(())
}

/// `--no-mcp` 置位（与已列 server 互斥 fail-closed）。
fn mcp_disable(mcp: &mut McpFlags) -> Result<(), ArgsError> {
    if !mcp.servers.is_empty() {
        return Err(ArgsError::UnknownFlag("--no-mcp 与 --mcp 互斥".into()));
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
        return Err(ArgsError::Invalid("会话引用不得为空".into()));
    }
    if let Some(stem) = v.strip_suffix(".jsonl") {
        let (dir, id) = match stem.rsplit_once('/') {
            Some((d, i)) => (Some(d.to_string()), i.to_string()),
            None => (None, stem.to_string()),
        };
        if id.is_empty() {
            return Err(ArgsError::Invalid(format!("会话路径缺 ID：{v}")));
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
            return Err(ArgsError::Invalid(format!(
                "会话选择旗互斥，给了：{}（一次只能选一个）",
                given.join(" + ")
            )));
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
                return Err(ArgsError::Invalid(format!(
                    "--no-session（不落盘）与 {} 互斥",
                    bad.join(" + ")
                )));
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
            return Err(ArgsError::Invalid(
                "-n/--name 只对新建会话有效（既有会话改名用 TUI `/name`）".into(),
            ));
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
            .ok_or_else(|| ArgsError::UnknownFlag(format!("{flag} 缺值")))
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
            return Err(ArgsError::Invalid(
                "--resume 值不得为空（要选择器就写裸 `-r`）".into(),
            ));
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
            return Err(ArgsError::Invalid(
                "--models 模式清单为空（至少一个非空模式，如 `*sonnet*`）".into(),
            ));
        }
        let Some(raw) = self.model.as_deref() else {
            if self.provider.is_some() {
                return Err(ArgsError::Invalid(
                    "--provider 需与 --model 同用（provider 限定 --model 的搜索面）".into(),
                ));
            }
            return Ok(ModelTarget {
                provider: None,
                model: String::new(),
                thinking: self.thinking.clone(),
            });
        };
        let (inline_provider, model, inline_thinking) = split_model_spec(raw);
        let provider = match (self.provider.as_deref(), inline_provider) {
            (Some(p), Some(q)) if p != q => {
                return Err(ArgsError::Invalid(format!(
                    "--provider {p} 与 --model 内嵌 provider {q} 冲突"
                )));
            }
            (Some(p), _) => Some(p.to_string()),
            (None, q) => q,
        };
        let thinking = match (self.thinking.as_deref(), inline_thinking) {
            (Some(a), Some(b)) if a != b => {
                return Err(ArgsError::Invalid(format!(
                    "--thinking {a} 与 --model 内嵌档位 {b} 冲突"
                )));
            }
            (Some(a), _) => Some(a.to_string()),
            (None, b) => b,
        };
        // `--models` 白名单：`--model` 必须命中（不静默截到集外——fail-loud）。
        if let Some(pats) = &self.models
            && !model_pattern_match(pats, model)
        {
            return Err(ArgsError::Invalid(format!(
                "--model {model} 不匹配 --models {pats} 限定的可选集"
            )));
        }
        Ok(ModelTarget {
            provider,
            model: model.to_string(),
            thinking,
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
        return Err(ArgsError::UnknownFlag(format!(
            "{flag} {raw} 不支持——可用：fullscreen（缺省，备用屏：自绘滚动 + ctrl+shift+f 屏内搜索；退出时 dump transcript 回主屏）/ \
             regular（inline 主屏：输出进终端原生 scrollback，终端原生搜索/复制/回滚）"
        )));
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
fn model_flag_set(flag: &str, value: &str, m: &mut ModelFlags) -> Result<(), ArgsError> {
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
        eprintln!("警告：{flag} 重复给值，取先出现者；忽略 {value}");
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
            return Err(ArgsError::Invalid(format!(
                "{flag} 含未知工具「{n}」——可用：{} （或 mcp_ 前缀的外部工具）",
                soxbot_core::tools::registry::tool_names().join(" / ")
            )));
        }
        out.push(n.to_string());
        any = true;
    }
    if !any {
        return Err(ArgsError::Invalid(format!(
            "{flag} 需要至少一个工具名（逗号分隔）"
        )));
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
}

impl UiFlags {
    /// 解析后的主题名（`--theme` / `--use-theme` 同一槽）。
    ///
    /// 两者**同给且不一致** ⇒ **fail-loud**（不静默择一——静默择一会让人以为另一个旗生效了）。
    pub fn theme_name(&self) -> Result<Option<&str>, String> {
        match (&self.theme, &self.use_theme) {
            (Some(a), Some(b)) if a != b => Err(format!(
                "--theme（{a}）与 --use-theme（{b}）不一致——二者写同一槽，只给一个"
            )),
            (Some(a), _) => Ok(Some(a)),
            (None, Some(b)) => Ok(Some(b)),
            (None, None) => Ok(None),
        }
    }

    /// 本次**生效**的主题名（纯逻辑，供 bin 侧一行调用——启动路径不重复实现口径）：
    /// `--theme`/`--use-theme` > （`--no-themes` ⇒ `system`）> `config.theme` > `system`。
    pub fn effective_theme(&self, cfg_theme: Option<&str>) -> Result<String, String> {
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
    let mut tokens: Vec<String> = vec![first.to_string()];
    tokens.extend(it.cloned());
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].clone();
        match t.as_str() {
            "--role" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag("--role 缺值".into()));
                };
                role = Some(v.clone());
            }
            s if s.starts_with("--role=") => role = Some(s["--role=".len()..].to_string()),
            "--no-skills" => flags.no_skills = true,
            "--skill" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag("--skill 缺值".into()));
                };
                flags.extra.push(v.clone());
            }
            s if s.starts_with("--skill=") => {
                flags.extra.push(s["--skill=".len()..].to_string());
            }
            "--mcp" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag("--mcp 缺值".into()));
                };
                mcp_push(&mut mcp, v)?;
            }
            s if s.starts_with("--mcp=") => mcp_push(&mut mcp, &s["--mcp=".len()..])?,
            "--no-mcp" => mcp_disable(&mut mcp)?,
            "--system-prompt" | "--append-system-prompt" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag(format!("{t} 缺值")));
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
                    return Err(ArgsError::UnknownFlag(format!("{t} 缺值")));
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
                    return Err(ArgsError::UnknownFlag(format!("{t} 缺值")));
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
                    return Err(ArgsError::UnknownFlag("--tui-mode 缺值".into()));
                };
                tui_mode_set("--tui-mode", v, &mut ui)?;
            }
            s if s.starts_with("--tui-mode=") => {
                tui_mode_set("--tui-mode", &s["--tui-mode=".len()..], &mut ui)?;
            }
            "--no-themes" => ui.no_themes = true,
            "--verbose" => ui.verbose = true,
            "--offline" => ui.offline = true,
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
                    return Err(ArgsError::UnknownFlag(format!("{t} 缺值")));
                };
                session_flag_set(&t, Some(v), &mut session)?;
            }
            "--mode" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag("--mode 缺值".into()));
                };
                if v != "tui" {
                    return Err(ArgsError::UnknownFlag(format!(
                        "--mode {v} 仅 -p 面（TUI 入口只收 tui）"
                    )));
                }
            }
            s if s.starts_with("--mode=") => {
                let raw = &s["--mode=".len()..];
                if raw != "tui" {
                    return Err(ArgsError::UnknownFlag(format!(
                        "--mode {raw} 仅 -p 面（TUI 入口只收 tui）"
                    )));
                }
            }
            other => {
                if session_eq(other, &mut session)? {
                    // #124 CLI-4：会话旗 `--flag=value` 形已处理。
                } else if let Some((f, val)) = split_eq(other)
                    && MODEL_FLAG_NAMES.contains(&f)
                {
                    model_flag_set(f, val, &mut models)?;
                } else if MODEL_FLAG_NAMES.contains(&other) {
                    i += 1;
                    let Some(val) = tokens.get(i) else {
                        return Err(ArgsError::UnknownFlag(format!("{other} 缺值")));
                    };
                    model_flag_set(other, val, &mut models)?;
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
            Some("config") => Some("config"),
            Some("install") => Some("install"),
            Some("update") => Some("update"),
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
        });
    }
    match first.as_str() {
        // **#124 CLI-8 附录**：`--` 只对**有位置参数**的面有意义（本仓 = `-p`）。
        // TUI 面无位置参数 ⇒ 显式 fail-loud，不静默吞掉（静默会让人以为「后面的旗被当文本了」）。
        "--" => Err(ArgsError::UnknownFlag(
            "--（结束选项解析）仅在 -p 面有效：TUI 面无位置参数。用法：soxbot -p -- <目标>".into(),
        )),
        "--version" | "-V" | "-v" => Ok(Command::Version),
        "--init" => {
            let mut force = false;
            let mut from_pi = false;
            for extra in it.by_ref() {
                match extra.as_str() {
                    "--force" => force = true,
                    "--from-pi" => from_pi = true,
                    other => return Err(ArgsError::UnknownFlag(other.to_string())),
                }
            }
            Ok(Command::Init { force, from_pi })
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
            for t in &leading {
                fold_positional(&mut first_args, t);
            }
            while let Some(rest) = it.next() {
                match rest.as_str() {
                    "--system-prompt" | "--append-system-prompt" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag(format!("{rest} 缺值")));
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
                            return Err(ArgsError::UnknownFlag(format!("{rest} 缺值")));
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
                            return Err(ArgsError::UnknownFlag(format!("{rest} 缺值")));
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
                            return Err(ArgsError::UnknownFlag("--tui-mode 缺值".into()));
                        };
                        tui_mode_set("--tui-mode", v, &mut ui)?;
                    }
                    s if s.starts_with("--tui-mode=") => {
                        tui_mode_set("--tui-mode", &s["--tui-mode=".len()..], &mut ui)?;
                    }
                    "--no-themes" => ui.no_themes = true,
                    "--verbose" => ui.verbose = true,
                    "--offline" => ui.offline = true,
                    "-a" => auto_approve = true,
                    "--no-approve" => no_approve = true,
                    "--no-skills" => skills.no_skills = true,
                    "--skill" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag("--skill 缺值".into()));
                        };
                        skills.extra.push(v.clone());
                    }
                    "--mcp" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag("--mcp 缺值".into()));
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
                            return Err(ArgsError::UnknownFlag(format!("{name} 缺值")));
                        };
                        session_flag_set(&name, Some(v), &mut session)?;
                    }
                    "--mode" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag("--mode 缺值".into()));
                        };
                        out_mode = match v.as_str() {
                            "json" => RunMode::Json,
                            "rpc" => RunMode::Rpc,
                            "tui" => {
                                return Err(ArgsError::UnknownFlag(
                                    "--mode tui 与 -p 互斥（-p 面只收 json|rpc）".into(),
                                ));
                            }
                            other => {
                                return Err(ArgsError::UnknownFlag(format!(
                                    "--mode 未知值：{other}（json|rpc）"
                                )));
                            }
                        };
                    }
                    v if v.starts_with("--mode=") => {
                        let raw = &v["--mode=".len()..];
                        out_mode = match raw {
                            "json" => RunMode::Json,
                            "rpc" => RunMode::Rpc,
                            "tui" => {
                                return Err(ArgsError::UnknownFlag(
                                    "--mode tui 与 -p 互斥（-p 面只收 json|rpc）".into(),
                                ));
                            }
                            other => {
                                return Err(ArgsError::UnknownFlag(format!(
                                    "--mode 未知值：{other}（json|rpc）"
                                )));
                            }
                        };
                    }
                    "--role" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag("--role 缺值".into()));
                        };
                        if role.is_some() {
                            eprintln!("警告：--role 重复给值，取先出现者；忽略 {v}");
                        } else {
                            role = Some(v.to_string());
                        }
                    }
                    v if v.starts_with("--role=") => {
                        let value = v["--role=".len()..].to_string();
                        if role.is_some() {
                            eprintln!("警告：--role 重复给值，取先出现者；忽略 {value}");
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
                            eprintln!("警告：--approval-policy 重复给值，取先出现者；忽略 {v}");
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
                            eprintln!("警告：--approval-policy 重复给值，取先出现者；忽略 {value}");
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
                            model_flag_set(f, val, &mut models)?;
                        } else if MODEL_FLAG_NAMES.contains(&other) {
                            let Some(val) = it.next() else {
                                return Err(ArgsError::UnknownFlag(format!("{other} 缺值")));
                            };
                            model_flag_set(other, val, &mut models)?;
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
            let (mode, warnings) = soxbot_core::tools::approval::policy_from_flags(
                explicit.map(ApprovalPolicy::to_mode),
                auto_approve,
                no_approve,
            );
            for w in &warnings {
                eprintln!("警告：{w}");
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
                first: first_args,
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
                other => return Err(ArgsError::UnknownRuntimeSub(other.to_string())),
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Runtime(sub))
        }
        "install" => {
            let Some(source) = it.next() else {
                return Err(ArgsError::UnknownFlag(
                    "install 需要源（path:|git:|npm:）".into(),
                ));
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
                return Err(ArgsError::UnknownFlag(
                    "update 需要目标：--all|--skills|--models|--self".into(),
                ));
            };
            let target = match flag.as_str() {
                "--all" => UpdateTarget::All,
                "--skills" => UpdateTarget::Skills,
                "--models" => UpdateTarget::Models,
                "--self" => UpdateTarget::SelfUp,
                other => {
                    return Err(ArgsError::UnknownFlag(format!(
                        "update 目标未知：{other}（可用 --all|--skills|--models|--self）"
                    )));
                }
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Update { target })
        }
        "config" => {
            let Some(sub) = it.next() else {
                return Err(ArgsError::UnknownFlag(
                    "config 需要子命令：get|set|list|path|edit".into(),
                ));
            };
            let action = match sub.as_str() {
                "get" => {
                    let Some(key) = it.next() else {
                        return Err(ArgsError::UnknownFlag("config get 需要键名".into()));
                    };
                    ConfigAction::Get(key.clone())
                }
                "set" => {
                    let Some(key) = it.next() else {
                        return Err(ArgsError::UnknownFlag("config set 需要键名".into()));
                    };
                    let Some(value) = it.next() else {
                        return Err(ArgsError::UnknownFlag("config set 需要值".into()));
                    };
                    ConfigAction::Set(key.clone(), value.clone())
                }
                "list" => ConfigAction::List,
                "path" => ConfigAction::Path,
                "edit" => ConfigAction::Edit,
                other => {
                    return Err(ArgsError::UnknownFlag(format!(
                        "config 子命令未知：{other}（可用 get|set|list|path|edit）"
                    )));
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
        assert_eq!(
            parse_args(["--init"]),
            Ok(Command::Init {
                force: false,
                from_pi: false,
            })
        );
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
            })
        );
        assert_eq!(
            parse_args(["-p", "目标", "--approval-policy"]),
            Err(ArgsError::MissingPolicyValue)
        );
        assert_eq!(
            parse_args(["--init", "--force"]),
            Ok(Command::Init {
                force: true,
                from_pi: false,
            })
        );
        assert_eq!(
            parse_args(["--init", "--from-pi"]),
            Ok(Command::Init {
                force: false,
                from_pi: true,
            })
        );
        assert_eq!(
            parse_args(["--init", "--force", "--from-pi"]),
            Ok(Command::Init {
                force: true,
                from_pi: true,
            })
        );
        assert_eq!(
            parse_args(["doctor"]),
            Ok(Command::Doctor { export: false })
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
        assert!(e.contains("--theme") && e.contains("--use-theme"), "{e}");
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
        assert!(format!("{e}").contains("-p 面有效"), "{e}");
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
            })
        );
        assert_eq!(
            parse_args(["--skill"]),
            Err(ArgsError::UnknownFlag("--skill 缺值".into()))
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
                .to_string()
                .contains("需要子命令")
        );
        assert!(
            parse_args(["config", "wat"])
                .unwrap_err()
                .to_string()
                .contains("子命令未知")
        );
        assert!(
            parse_args(["config", "get"])
                .unwrap_err()
                .to_string()
                .contains("需要键名")
        );
        assert!(
            parse_args(["config", "set", "k"])
                .unwrap_err()
                .to_string()
                .contains("需要值")
        );
        assert!(
            parse_args(["config", "list", "多余"])
                .unwrap_err()
                .to_string()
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
                .to_string()
                .contains("需要源")
        );
        assert!(
            parse_args(["install", "path:/x", "多余"])
                .unwrap_err()
                .to_string()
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
                .to_string()
                .contains("需要目标")
        );
        assert!(
            parse_args(["update", "--wat"])
                .unwrap_err()
                .to_string()
                .contains("目标未知")
        );
        assert!(
            parse_args(["update", "--self", "多余"])
                .unwrap_err()
                .to_string()
                .contains("多余")
        );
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
            })
        );
        assert_eq!(
            parse_args(["--role"]),
            Err(ArgsError::UnknownFlag("--role 缺值".into()))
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
            })
        );
    }

    /// #106-T6：-p 循环内 --role 重复给值 ⇒ 首值优先（S3 同级语义）。
    #[test]
    fn role_flag_duplicate_first_wins() {
        assert_eq!(
            parse_args(["-p", "目标", "--role", "a", "--role", "b"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Auto,
                role: Some("a".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
            })
        );
        assert_eq!(
            parse_args(["-p", "目标", "--role=a", "--role", "b"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Auto,
                role: Some("a".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
                models: ModelFlags::default(),
                first: FirstArgs::default(),
                session: SessionFlags::default(),
                prompt: PromptFlags::default(),
                tools: ToolFlags::default(),
                ui: UiFlags::default(),
            })
        );
    }

    /// 全矩阵：主路径（裁定 #2）。
    #[test]
    fn primary_paths_parse() {
        assert_eq!(
            parse_args(["--init"]),
            Ok(Command::Init {
                force: false,
                from_pi: false,
            })
        );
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
            })
        );
        // 显式策略级联覆盖 -a（决策 A）。
        assert_eq!(
            parse_args(["-p", "任务", "-a", "--approval-policy", "deny"]),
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
            })
        );
        assert!(matches!(
            parse_args(["-p", "任务", "--approval-policy", "yolo"]),
            Err(ArgsError::UnknownPolicyValue(_))
        ));
        assert!(matches!(
            parse_args(["-p", "任务", "--approval-policy"]),
            Err(ArgsError::MissingPolicyValue)
        ));
        // 重复给值：取先出现者（警告走 stderr，结果取 auto）。
        assert_eq!(
            parse_args([
                "-p",
                "任务",
                "--approval-policy",
                "auto",
                "--approval-policy",
                "deny"
            ]),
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
            })
        );
        // 错误 Display 文案（面板可读性；各行覆盖）。
        assert!(
            parse_args(["-p"])
                .unwrap_err()
                .to_string()
                .contains("需要一个目标")
        );
        assert!(
            parse_args(["runtime"])
                .unwrap_err()
                .to_string()
                .contains("runtime 需要子命令")
        );
        assert!(
            parse_args(["runtime", "wat"])
                .unwrap_err()
                .to_string()
                .contains("未知 runtime 子命令")
        );
        assert!(
            parse_args(["-p", "x", "--wat"])
                .unwrap_err()
                .to_string()
                .contains("未知参数")
        );
        assert!(
            parse_args(["-p", "x", "--approval-policy"])
                .unwrap_err()
                .to_string()
                .contains("缺值")
        );
        assert!(
            parse_args(["-p", "x", "--approval-policy=oops"])
                .unwrap_err()
                .to_string()
                .contains("值非法")
        );
        // = 形式重复：取先出现者（警告走 stderr）。
        assert_eq!(
            parse_args([
                "-p",
                "任务",
                "--approval-policy=auto",
                "--approval-policy=deny"
            ]),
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
            })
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

    /// 负例：未知 flag / -p 缺 goal / runtime 缺 sub / 未知 sub / --init 多参。
    #[test]
    fn negatives_are_actionable() {
        let e = parse_args(["--wat"]).expect_err("未知 flag");
        assert!(matches!(e, ArgsError::UnknownFlag(ref a) if a == "--wat"));
        assert!(e.to_string().contains("--help"), "{e}");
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
        assert!(format!("{e:?}").contains("name=path"), "{e:?}");
        // 空 name。
        let e = parse_args(["--mcp", "=p"]).expect_err("空 name 拒");
        assert!(format!("{e:?}").contains("均不得为空"), "{e:?}");
        // 空 path。
        let e = parse_args(["--mcp", "a="]).expect_err("空 path 拒");
        assert!(format!("{e:?}").contains("均不得为空"), "{e:?}");
        // F4 值域（空格 + 非法字符）。
        let e = parse_args(["--mcp", "bad name=/p"]).expect_err("F4 拒");
        assert!(format!("{e:?}").contains("值域违规"), "{e:?}");
        // 超长 name（>128）。
        let long = format!("{}=/p", "x".repeat(129));
        let e = parse_args(["--mcp", long.as_str()]).expect_err("超长拒");
        assert!(format!("{e:?}").contains("值域违规"), "{e:?}");
        // 互斥：先 --mcp 后 --no-mcp。
        let e = parse_args(["--mcp", "a=/p", "--no-mcp"]).expect_err("互斥拒");
        assert!(format!("{e:?}").contains("--no-mcp 与 --mcp 互斥"), "{e:?}");
        // 互斥：先 --no-mcp 后 --mcp。
        let e = parse_args(["--no-mcp", "--mcp", "a=/p"]).expect_err("互斥拒");
        assert!(format!("{e:?}").contains("--mcp 与 --no-mcp 互斥"), "{e:?}");
    }

    /// #108-T8：缺值/未知旗/=-形/-重复 七臂矩阵（双面）。
    #[test]
    fn t8_missing_value_and_unknown_flag_arms() {
        // TUI 面：--mode 缺值 + 未知旗。
        let e = parse_args(["--mode"]).expect_err("--mode 缺值拒");
        assert!(format!("{e:?}").contains("--mode 缺值"), "{e:?}");
        let e = parse_args(["--bogus"]).expect_err("TUI 面未知旗拒");
        assert!(format!("{e:?}").contains("--bogus"), "{e:?}");
        // -p 面：--skill/--mcp/--role 缺值。
        let e = parse_args(["-p", "x", "--skill"]).expect_err("--skill 缺值拒");
        assert!(format!("{e:?}").contains("--skill 缺值"), "{e:?}");
        let e = parse_args(["-p", "x", "--mcp"]).expect_err("--mcp 缺值拒");
        assert!(format!("{e:?}").contains("--mcp 缺值"), "{e:?}");
        let e = parse_args(["-p", "x", "--role"]).expect_err("--role 缺值拒");
        assert!(format!("{e:?}").contains("--role 缺值"), "{e:?}");
        // -p 面：--mcp= 形（mcp_push 经 = 值）。
        let e = parse_args(["-p", "x", "--mcp=bad name=/p"]).expect_err("=-形 F4 拒");
        assert!(format!("{e:?}").contains("值域违规"), "{e:?}");
        // -p 面：--role 重复给值（eprintln 警告 + 取先）。
        let cmd = parse_args(["-p", "x", "--role", "甲", "--role", "乙"]).expect("重复取先应成");
        let Command::RunPrint { role, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(role.as_deref(), Some("甲"), "取先出现者");
        // doctor 子命令未知附加旗。
        let e = parse_args(["doctor", "--bogus"]).expect_err("doctor extras 拒");
        assert!(format!("{e:?}").contains("--bogus"), "{e:?}");
        // TUI 面：--mode 整体不收（实错信息=仅 -p 面）。
        let e = parse_args(["--mode", "bogus"]).expect_err("TUI 面 --mode 拒");
        assert!(format!("{e:?}").contains("仅 -p 面"), "{e:?}");
        // -p 面：--mode= 形未知值（与空格形分臂）。
        let e = parse_args(["-p", "x", "--mode=bogus"]).expect_err("=-形 --mode 拒");
        assert!(format!("{e:?}").contains("--mode 未知值"), "{e:?}");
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
            matches!(e, ArgsError::UnknownFlag(ref m) if m.contains("仅 -p 面")),
            "{e:?}"
        );
        let e = parse_args(["-p", "目标", "--mode", "bogus"]).expect_err("-p 面未知值拒");
        assert!(
            matches!(e, ArgsError::UnknownFlag(ref m) if m.contains("未知值")),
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
        assert!(e.to_string().contains("需与 --model 同用"), "{e}");
        // 与内嵌 provider 一致 ⇒ 成。
        let t = target_of(&["--provider", "jingyuan", "--model", "jingyuan/glm"]).expect("应成");
        assert_eq!(t.provider.as_deref(), Some("jingyuan"));
        assert_eq!(t.model, "glm");
        // 冲突 ⇒ fail-loud（不静默取任一侧）。
        let e = target_of(&["--provider", "a", "--model", "b/m"]).expect_err("应拒");
        assert!(e.to_string().contains("冲突"), "{e}");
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
        assert!(e.to_string().contains("xhigh"), "文案应列值域：{e}");
        // 显式旗与内嵌档位冲突 ⇒ fail-loud。
        let e = target_of(&["--thinking", "high", "--model", "m:low"]).expect_err("应拒");
        assert!(e.to_string().contains("冲突"), "{e}");
        // 一致 ⇒ 成。
        let t = target_of(&["--thinking", "high", "--model", "m:high"]).expect("应成");
        assert_eq!(t.thinking.as_deref(), Some("high"));
    }

    /// `--models` 白名单：命中成 / 不命中 fail-loud / 空清单 fail-loud。
    #[test]
    fn cli3_models_whitelist() {
        let t = target_of(&["--model", "jingyuan/glm-5.3", "--models", "*glm*"]).expect("命中应成");
        assert_eq!(t.model, "glm-5.3");
        let e = target_of(&["--model", "jingyuan/gpt-4o", "--models", "*glm*,*sonnet*"])
            .expect_err("不命中应拒");
        assert!(e.to_string().contains("不匹配"), "{e}");
        let e = target_of(&["--models", " , "]).expect_err("空清单应拒");
        assert!(e.to_string().contains("清单为空"), "{e}");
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
            assert!(e.to_string().contains("缺值"), "{f}: {e}");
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
        let e = ArgsError::Invalid("测试".into());
        assert_eq!(e.to_string(), "测试");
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
        let msg = e.to_string();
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
}
