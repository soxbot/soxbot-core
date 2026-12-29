//! 斜杠命令解析：输入行 → `(SlashAction, args)`。
//!
//! M1a §4.7 子集 12 个（裁定 #6）；M1c 批 A（#106 S4）扩至 **23**（会话族/任务面/诊断面）。
//! 带参命令（/fork /name /cancel /export /import /resume 等）以 **raw 余串** 携带参数
//!（`Command(action, args)`，args=trim 后余串，可空）——多词标题/路径不丢真。
//!
//! TUI 内建处理 `/quit`；其余 Action 交上层 handler（T9/T12 接线，M1a 未接线
//! 命令回显提示）。未知命令 ⇒ 错误 + 可用清单。

/// 斜杠命令动作（§4.7 子集）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashAction {
    New,
    Resume,
    Model,
    Thinking,
    Settings,
    Compact,
    /// ADR-032 M3：上下文窗口使用快照（token 估算 / 窗口 / 阈值 / 压缩历史）。
    Context,
    Copy,
    Quit,
    Status,
    Logs,
    Reload,
    ViewPrompt,
    // ── M1c 批 A（#106 S4）新增 11 ──
    Fork,
    Clone,
    Name,
    Session,
    Tree,
    Export,
    Import,
    Runs,
    Cancel,
    Hotkeys,
    Changelog,
    Role,
    // ── M1c 批 B（#107-T5）──
    Skills,
    // ── M1c 批 B（#107-T6）──
    Login,
    Logout,
    // ── #112-P5b（业主裁决 pi 配色档 2）──
    Theme,
    // ── S6（skills-official）──
    /// **S6**：`/update skills`——官方技能层更新。
    ///
    /// 与 `soxbot update skills`（CLI）**同一条路径**（`runtime::installer::
    /// update_official_skills` 后 `update_skills` 重拉 registry），结束后由上层
    /// 重载 `SkillLibrary` ⇒ `/skills` 可见 official 条目。
    ///
    /// 参数 `skills` 是**子命令字**（同 `/skill copy` 形状，由上层校验）；
    /// 空/其它 ⇒ 上层回用法（fail-loud，不静默当无参处理）。
    Update,
    // ── #196 M2（审批档位；config 热生效）──
    /// 审批档位（`auto-mode`/`strict`/`bypass`；无参 ⇒ 显示当前档）。
    Policy,
    // ── #151（顾问工具；双模型协作第一轴）──
    /// 顾问模型（无参 ⇒ picker；`<provider/model>` ⇒ 设定+存盘；`off` ⇒ 关）。
    Advisor,
    // ── ADR-033（OQ-3「两者」的手动面；TUI 手动发起子代理）──
    /// 手动派生子代理（`[role:]goal`；role 存在性校验在上层，parse 保持纯逻辑）。
    Spawn,
    // ── agent-autonomy-loop S1（看板）──
    /// 看板视图（`/tasks`；无参 = 渲染整板）。
    Tasks,
    /// 任务写入命令面（`/task new|status|list`；参数解析在 core 的 `tasks::cmd`）。
    Task,
    // ── #150（技能命令面；业主裁定形状=甲）──
    /// 显式调用技能（`name` = **裸名**，不含 `skill:` 前缀与 `/`）。
    ///
    /// 存在性校验**不在此层**（`parse` 保持纯逻辑、不读盘）：由持 `SkillLibrary`
    /// 的上层 `find` 判定，未命中/歧义 ⇒ fail-loud（AC-3/AC-10/AC-11）。
    Skill {
        name: String,
    },
    /// **#163**：`/skill copy <id>`——内置技能复制到用户层变可改
    ///（`/skill <id>` 与 `/skill:copy <id>` 同入；id 在 args）。
    SkillCopy,
    /// **业主实测（2026-10-29，轻轨）**：未知命令（含空命令名 `/`、`/skill:`）——
    /// 不再降级成空名技能调用；上层 fail-loud 回显命令清单（AC-10 同款防误入）。
    Unknown,
    /// **ADR-033 D2（B 批次）**：`/send <handle> <msg>`——给子代理插话：
    /// `Running` ⇒ steer（轮边界排水）；`Idle` ⇒ resume（续跑）。
    SpawnSend,
    /// **ADR-033 D2（B 批次）**：`/wait [handle]`——等待子代理转入 `Idle`，
    /// 回显最后一条 assistant 文本（无参 = 最近一个）。
    SpawnWait,
    /// **ADR-033 D2（B 批次）**：`/subagents`——子代理列表（handle/状态/角色/插话深度）。
    Subagents,
    /// **ADR-033 M3（D3 传送）**：`/peers`——本机活跃 soxbot 会话列表
    ///（注册目录扫描 + pid 探活，剔除 stale 条目）。
    Peers,
    /// **ADR-033 M3（D3 传送）**：`/tell <session-id> <msg>`——跨会话插话：
    /// 连目标 socket → 握手 → `RunSteer`（busy 插话 / idle 自动开新 run 由目标端路由）。
    Tell,
    /// **ADR-033 M4（D4 rolling，OQ-11）**：`/chain <goal1> -> <goal2> -> ...`——
    /// rolling 接力链：同一子代理逐棒续跑（前棒完成触发后棒）；解析层只拆棒
    ///（`->` 分隔），校验（棒数/busy）在上层路由（同 `/spawn` 纪律）。
    Chain,
    /// **ADR-033 M4（D4 council，OQ-6/7）**：`/council <question>`——手动发起
    /// council 评审（N 个 advisor 视角并行单轮 + 主模型汇总）；advisor 未配置
    /// fail-loud（上层路由判定）。
    Council,
    /// **ADR-033 M3 slice 2（跨进程 ask）**：`/ask <session-id> <question>`——
    /// 单轮咨询对端会话（对端 advisor 式只读回答；同步等待，Esc 可取消）。
    Ask,
    /// **ADR-033 M3 slice 2（跨进程 handover）**：`/handover <session-id>`——
    /// 把本会话任务移交给对端（journal 尾部 50 条 + 摘要；破坏性，前置确认）。
    Handover,
    /// **ADR-043 #186**：会话模式切换——无参 ⇒ 进入 plan；`off` ⇒ 回 Normal。
    /// 持久化（journal `Mode` 行）与围栏在上层；parse 保持纯逻辑。
    Plan,
    /// **#195 M7（R2-3）**：`/attach [url]`——连接 daemon 监看 Run 事件流
    ///（`[attach]` 前缀行渲染进流区；无参 = 本机缺省 socket）。
    Attach,
    /// **#195 M7（R2-3）**：`/detach`——脱离监看（本地会话不受影响）。
    Detach,
    /// **#203（Epic #202 M1）**：`/cap`——列出已登记的双面能力（id / 显式面 / 工具面 /
    /// 人类专属 / 代价 / 爆炸半径）。注册表是唯一真相源
    /// （[`soxbot_core::capabilities::CAPABILITIES`]）。
    Cap,
    /// **#203（Epic #202 M1）**：`/verify <id|all>`——跑该能力声明的自检用例。
    ///
    /// **无对应自检 ⇒ FAIL 而非 SKIP**（fail-closed：防「新能力默认通过」，
    /// 否则本命令就是假的）。
    Verify,
    /// **#204（Epic #202 M5）**：`/eval smoke`——S 层判卷 harness 冒烟
    ///（fixture 语料，零 API 费）。真模型批跑（`batch`）是周期性动作，
    /// 不经本命令烧费（fail-loud 拒绝——防误触）。
    ///
    /// 判卷器真源 = `core::eval`；执行器 = `evals/` crate（不入 workspace，
    /// 进程隔离）。子进程跑 `soxbot-evals`，回显 stdout 摘要行。
    Eval,
    /// **agent-autonomy-loop S6**：`/goal <task-id...> [--iters N]`——锚定一组
    /// task + 预算（迭代数等），后续 `/loop` 在其上运转。参数解析保持纯逻辑。
    Goal,
    /// **agent-autonomy-loop S6**：`/loop`——每迭代：选下一个可做 task → 执行
    /// → L0 验证 → 看板流转；停止 = 全部 done 或预算耗尽（机械判定）。
    Loop,
    /// **S5（#bg-governance）**：`/bg [task_id]`——打开后台任务输出 viewer
    /// （滚动 / 搜索 / 分页）。无参 ⇒ 列出当前任务；带 id ⇒ 直接看该任务输出。
    Bg,
    /// **#231 W4（AC-4）**：`/project [status|policy]`——Project Harness 诊断视图
    ///（只读；与 `soxbot project status` 同一份判定面）。无参 ⇒ `status`。
    Project,
}

impl SlashAction {
    /// 命令字面量（提示与测试用）。
    pub fn as_str(&self) -> &'static str {
        match self {
            SlashAction::New => "/new",
            SlashAction::Resume => "/resume",
            SlashAction::Model => "/model",
            SlashAction::Policy => "/policy",
            SlashAction::Thinking => "/thinking",
            SlashAction::Settings => "/settings",
            SlashAction::Compact => "/compact",
            SlashAction::Context => "/context",
            SlashAction::Copy => "/copy",
            SlashAction::Quit => "/quit",
            SlashAction::Status => "/status",
            SlashAction::Logs => "/logs",
            SlashAction::Reload => "/reload",
            SlashAction::ViewPrompt => "/view-prompt",
            SlashAction::Fork => "/fork",
            SlashAction::Clone => "/clone",
            SlashAction::Name => "/name",
            SlashAction::Session => "/session",
            SlashAction::Tree => "/tree",
            SlashAction::Export => "/export",
            SlashAction::Import => "/import",
            SlashAction::Runs => "/runs",
            SlashAction::Cancel => "/cancel",
            SlashAction::Hotkeys => "/hotkeys",
            SlashAction::Changelog => "/changelog",
            SlashAction::Role => "/role",
            SlashAction::Plan => "/plan",
            SlashAction::Skills => "/skills",
            SlashAction::Login => "/login",
            SlashAction::Logout => "/logout",
            SlashAction::Theme => "/theme",
            SlashAction::Update => "/update",
            SlashAction::Spawn => "/spawn",
            SlashAction::SpawnSend => "/send",
            SlashAction::SpawnWait => "/wait",
            SlashAction::Subagents => "/subagents",
            SlashAction::Peers => "/peers",
            SlashAction::Tell => "/tell",
            SlashAction::Chain => "/chain",
            SlashAction::Council => "/council",
            SlashAction::Ask => "/ask",
            SlashAction::Handover => "/handover",
            SlashAction::Attach => "/attach",
            SlashAction::Detach => "/detach",
            SlashAction::Cap => "/cap",
            SlashAction::Verify => "/verify",
            SlashAction::Tasks => "/tasks",
            SlashAction::Task => "/task",
            SlashAction::Eval => "/eval",
            SlashAction::Goal => "/goal",
            SlashAction::Loop => "/loop",
            SlashAction::Bg => "/bg",
            SlashAction::Project => "/project",
            SlashAction::Advisor => "/advisor",
            // 技能命令**无固定字面量**（形状 = 裸名或 `skill:`，取决于用户输入）
            // ⇒ 回显统一走 `Skill::as_str` 的通用形状。
            SlashAction::Skill { .. } => "/skill:",
            SlashAction::SkillCopy => "/skill copy",
            SlashAction::Unknown => "<unknown>",
        }
    }
}

/// 解析结果：非斜杠输入 = 普通对话文本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedInput {
    /// 斜杠命令 + 参数（raw 余串，trim 后可空——/name 多词标题不丢真）。
    Command(SlashAction, String),
    /// 普通对话文本（trim 后非空）。
    Text(String),
    /// `!` 前缀——用户直接执行 shell 命令（#157：输出不进 LLM 上下文；
    /// 用户主动输入 = 已授权，不走审批；记 journal 可追溯）。
    Shell(String),
    /// 空输入（纯空白）——调用方直接忽略。
    Empty,
}

/// 23 命令清单（提示用）。
/// **业主需求（2026-11-06）**：候选**总数**上限（防失控兜底——动态候选（技能/自定义/
/// 模板/参数）理论上可无界，留一个宽松帽；渲染层滑窗只画 [`COMPLETION_VISIBLE`] 行）。
///
/// 历史：#149 P3 曾用本名钉 5（对齐 pi `autocompleteMaxVisible`）——现在 5 的语义
/// 移交 [`COMPLETION_VISIBLE`]（可见行数），本常量只管「最多给多少候选」。
pub const COMPLETION_MAX: usize = 200;

/// **业主需求（2026-11-06）**：补全菜单**可见行数**（pi `autocompleteMaxVisible = 5`
/// 的语义保留在此；候选超窗时渲染层滑窗滚动，↑/↓ 选中项恒可见）。
pub const COMPLETION_VISIBLE: usize = 5;

/// 补全候选项（**#149 P4-1**，对齐 pi `CombinedAutocompleteProvider` 的 item 形状）。
///
/// - `insert`：`Tab` 接受后写进输入行的**完整**文本（命令名阶段 = `/model`；
///   参数阶段 = `/model sonnet`）——上层 Tab 处理只做「清空输入行 + 写入 `insert`」，
///   故 `insert` **必须**是整行结果，不能只是被补的那一段；
/// - `label`：菜单显示名（通常 = `insert`；参数阶段只显示参数本身）；
/// - `desc`：菜单右侧说明（pi `description`；`None`/空 ⇒ 不显示）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// 接受后写进输入行的**完整**文本。
    pub insert: String,
    /// 菜单显示名。
    pub label: String,
    /// 右侧说明（可选）。
    pub desc: Option<String>,
}

/// **#149 P4b**：参数补全的**数据源**（`/cmd <arg>` 的候选）。
///
/// shell-tui 保持**无 IO**：命令名补全的真源是 [`COMMANDS`]（本模块），而参数候选
/// （模型名 / 主题名 / 思考档位 / 会话 id / 角色名）依赖运行期数据（`models.json` /
/// `themes/` / sessions 库 / 角色目录）⇒ 由 cli 侧实现本 trait 注入。
pub trait ArgCompletions {
    /// `cmd`（含 `/`，如 `/model`）+ 已输入的参数文本 ⇒ 候选（**可超上限**，
    /// 由 [`complete_with`] 按 `max` 截断）。
    ///
    /// `prefix` 为**空串**（`/model ` 刚敲空格）⇒ 应返回**全部**候选——这正是
    /// 「敲了空格就什么都不补」要修的点。过滤（前缀/模糊）由数据源决定（pi 的
    /// `getArgumentCompletions(argumentText)` 同权责）。
    fn args_for(&self, cmd: &str, prefix: &str) -> Vec<Candidate>;
}

/// 无参数补全的数据源（[`complete`] 的缺省；命令名阶段不触参数源）。
pub struct NoArgCompletions;

impl ArgCompletions for NoArgCompletions {
    fn args_for(&self, _cmd: &str, _prefix: &str) -> Vec<Candidate> {
        Vec::new()
    }
}

/// **#150 T3**：命令**名**阶段的动态候选数据源（`/` 菜单里除 [`COMMANDS`] 以外的候选）。
///
/// 既有命令名阶段只过滤静态 [`COMMANDS`]（编译期常量）——`ArgCompletions` 管的是
/// **参数**阶段（`/cmd <arg>`），两者互不覆盖。技能候选属命令**名**阶段 ⇒ 需要本接入面。
///
/// **`insert` 契约（硬不变量）**：返回的候选 `insert` **必须**是 Tab 后可直接提交的
/// **整行文本**且**以 `/` 开头**——`apply_completion` 对 `MenuSource::Slash` 是整行替换
/// 且不做语法修正，而 `slash::parse` 首步即拒非 `/` 输入（#150 NF-1）。
pub trait CommandCompletions {
    /// `prefix` = 已输入的**命令名前缀**（**含**前导 `/`，如 `/de`；与既有命令名
    /// 过滤同口径）。返回候选可**超过 `max`**，由 [`complete_with`] 截断。
    fn commands_for(&self, prefix: &str) -> Vec<Candidate>;
}

/// 无动态命令候选（[`complete`] 的缺省；既有调用点行为**逐字节不变**）。
pub struct NoCommandCompletions;

impl CommandCompletions for NoCommandCompletions {
    fn commands_for(&self, _prefix: &str) -> Vec<Candidate> {
        Vec::new()
    }
}

/// **#150 T3**：内置命令表 → 候选的**唯一**构造点（`insert` = `label` = 命令名）。
///
/// 抽出来是为了让「静态 [`COMMANDS`] 优先 + 动态候选追加」只在 [`complete_with`]
/// 一处成立：内置走本函数，技能走 [`CommandCompletions`]。
#[must_use]
fn builtin_candidates(prefix: &str) -> Vec<Candidate> {
    let lang = crate::strs::lang();
    COMMANDS
        .iter()
        .filter(|name| name.starts_with(prefix))
        .map(|name| Candidate {
            insert: (*name).to_string(),
            label: (*name).to_string(),
            desc: Some(crate::strs::command_desc(name, lang).to_string()),
        })
        .collect()
}

/// **#149 P3/P4b / #150 T3**：`/` 开头的输入 ⇒ 候选（命令名阶段 = 前缀过滤 [`COMMANDS`]
/// **+ 追加 [`CommandCompletions`] 的动态候选**；参数阶段 = 交给 [`ArgCompletions`]）。
///
/// - 非 `/` 开头 / 空串 ⇒ **空**（不弹菜单）；
/// - **无空格** ⇒ 命令名阶段：**内置优先**（`COMMANDS` 命中在前）+ 动态候选追加在后，
///   整体截断至 `max`——内置命中不因技能同名而被挤掉（#150 AC-6）；
/// - **有空格** ⇒ 参数阶段：`/cmd <arg>`，参数候选全部来自注入的数据源，
///   [`complete_with`] 只负责按 `max` 截断（过滤口径归数据源）。
///
/// **重复保护**：动态候选里与 `COMMANDS` **精确同名**的 `insert` 被丢弃（否则菜单
/// 会出现两条 Tab 结果相同的条目）；同名技能应由数据源自行改用 `/skill:<name>`
/// 形状（#150 §4.2 `insert` 规则），本函数**只**按 `insert` 字符串去重。
#[must_use]
pub fn complete_with(
    input: &str,
    max: usize,
    args: &dyn ArgCompletions,
    cmds: &dyn CommandCompletions,
) -> Vec<Candidate> {
    if input.is_empty() || !input.starts_with('/') || max == 0 {
        return Vec::new();
    }
    if let Some((cmd, rest)) = input.split_once(' ') {
        // 参数阶段：`/cmd <arg>`（`rest` 前导空白去掉；pi 传 argumentText）。
        let mut v = args.args_for(cmd, rest.trim_start());
        v.truncate(max);
        return v;
    }
    let mut v = builtin_candidates(input);
    for c in cmds.commands_for(input) {
        if !v.iter().any(|b| b.insert == c.insert) {
            v.push(c);
        }
    }
    v.truncate(max);
    v
}

/// **#149 P3**：`/` 开头的输入 ⇒ 命令候选（无注入数据源；兼容旧调用点）。
///
/// 真源 = [`COMMANDS`]（单一真源，不在别处再抄一份）；非 `/` 开头或空串 ⇒ **空**
/// （不弹菜单）；无匹配 ⇒ 空（如实，不硬塞）。
#[must_use]
pub fn complete(input: &str, max: usize) -> Vec<Candidate> {
    complete_with(input, max, &NoArgCompletions, &NoCommandCompletions)
}

/// **Epic #169 T6-1**：命令**名**表（单一真源）。描述不再内联——见 [`crate::strs::command_desc`]
///（三语；防漂移断言 `TC-T6-1-3` 钉住「名字集 == 描述表名集」）。
///
/// 为何拆开：描述是**用户可见文案**（要三语），名字是**机器标识**（Tab 补全的 `insert`、
/// 解析的真源，**不得**翻译）。二者生命周期不同：加命令改这里、改文案改 `strs`。
pub const COMMANDS: [&str; 53] = [
    "/new",
    "/policy",
    "/resume",
    "/model",
    "/advisor",
    "/thinking",
    "/settings",
    "/compact",
    "/context",
    "/copy",
    "/quit",
    "/status",
    "/logs",
    "/reload",
    "/view-prompt",
    "/fork",
    "/clone",
    "/name",
    "/session",
    "/tree",
    "/export",
    "/import",
    "/runs",
    "/cancel",
    "/hotkeys",
    "/changelog",
    "/role",
    "/skills",
    "/login",
    "/logout",
    "/theme",
    "/spawn",
    "/send",
    "/wait",
    "/subagents",
    "/peers",
    "/tell",
    "/chain",
    "/council",
    "/ask",
    "/handover",
    "/plan",
    "/attach",
    "/detach",
    "/cap",
    "/verify",
    "/task",
    "/tasks",
    "/goal",
    "/loop",
    "/bg",
    "/update",
    "/project",
];

/// 解析输入行（裁定 #6：trim 后空行 ⇒ Empty；`/` 开头按命令解析）。
pub fn parse(line: &str) -> Result<ParsedInput, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(ParsedInput::Empty);
    }
    // #157：`!` 前缀 ⇒ 直接 shell 执行（不进 LLM 上下文；Claude Code 惯例）。
    // 纯逻辑：只解析不执行；`!` 后余串 trim，空 ⇒ Empty（优雅降级）。
    if let Some(rest) = trimmed.strip_prefix('!') {
        let cmd = rest.trim();
        if cmd.is_empty() {
            return Ok(ParsedInput::Empty);
        }
        return Ok(ParsedInput::Shell(cmd.to_string()));
    }
    if !trimmed.starts_with('/') {
        return Ok(ParsedInput::Text(trimmed.to_string()));
    }
    let cmd = trimmed.split_whitespace().next().unwrap_or(trimmed);
    // **业主实测（2026-10-29，轻轨）**：空命令名不再是技能候选——`/`（补全菜单开着
    // 直接回车的旧交互残留）、`/foo bar`（带参打错命令名）、`/skill:`（pi 前缀空名）
    // 都曾落到 `Skill { name: "" }` ⇒ 上层 `find("")` 报「无此技能：（空 id）」，
    // 误导排查方向。现改 `SlashAction::Unknown`：上层按 fail-loud 回显命令清单。
    // 技能调用的合法入口（`/advisor`、`/skill:foo`、`/demo`）不受影响。
    if cmd == "/" || cmd == SKILL_CMD_PREFIX {
        return Ok(ParsedInput::Command(SlashAction::Unknown, String::new()));
    }
    // raw 余串：命令首词之后（trim），保留多词（/name 一课三改 /export 相对路径）。
    let args = trimmed[cmd.len()..].trim().to_string();
    // **#163**：`/skill copy <id>`——copy 为子命令字，id 剥离后传给上层；
    // `/skill copy` 无 id ⇒ 空 id（上层报用法）；
    // `/skill <其他>` ⇒ 旧降级路径不变（名 "skill" 的技能调用）。
    if cmd == "/skill" {
        if args == "copy" {
            return Ok(ParsedInput::Command(SlashAction::SkillCopy, String::new()));
        }
        if let Some(rest) = args.strip_prefix("copy ") {
            return Ok(ParsedInput::Command(
                SlashAction::SkillCopy,
                rest.trim().to_string(),
            ));
        }
        return Ok(ParsedInput::Command(
            SlashAction::Skill {
                name: "skill".to_string(),
            },
            args,
        ));
    }
    let action = match cmd {
        "/new" => SlashAction::New,
        "/resume" => SlashAction::Resume,
        "/model" => SlashAction::Model,
        "/policy" => SlashAction::Policy,
        "/advisor" => SlashAction::Advisor,
        "/thinking" => SlashAction::Thinking,
        "/settings" => SlashAction::Settings,
        "/compact" => SlashAction::Compact,
        "/context" => SlashAction::Context,
        "/copy" => SlashAction::Copy,
        "/quit" => SlashAction::Quit,
        "/status" => SlashAction::Status,
        "/logs" => SlashAction::Logs,
        "/reload" => SlashAction::Reload,
        "/view-prompt" => SlashAction::ViewPrompt,
        "/fork" => SlashAction::Fork,
        "/clone" => SlashAction::Clone,
        "/name" => SlashAction::Name,
        "/session" => SlashAction::Session,
        "/tree" => SlashAction::Tree,
        "/export" => SlashAction::Export,
        "/import" => SlashAction::Import,
        "/runs" => SlashAction::Runs,
        "/cancel" => SlashAction::Cancel,
        "/hotkeys" => SlashAction::Hotkeys,
        "/changelog" => SlashAction::Changelog,
        "/role" => SlashAction::Role,
        "/skills" => SlashAction::Skills,
        "/login" => SlashAction::Login,
        "/logout" => SlashAction::Logout,
        "/theme" => SlashAction::Theme,
        "/update" => SlashAction::Update,
        "/spawn" => SlashAction::Spawn,
        "/send" => SlashAction::SpawnSend,
        "/wait" => SlashAction::SpawnWait,
        "/subagents" => SlashAction::Subagents,
        "/peers" => SlashAction::Peers,
        "/tell" => SlashAction::Tell,
        "/chain" => SlashAction::Chain,
        "/council" => SlashAction::Council,
        "/ask" => SlashAction::Ask,
        "/handover" => SlashAction::Handover,
        "/plan" => SlashAction::Plan,
        "/attach" => SlashAction::Attach,
        "/detach" => SlashAction::Detach,
        "/cap" => SlashAction::Cap,
        "/goal" => SlashAction::Goal,
        "/loop" => SlashAction::Loop,
        "/bg" => SlashAction::Bg,
        "/project" => SlashAction::Project,
        "/verify" => SlashAction::Verify,
        "/tasks" => SlashAction::Tasks,
        "/task" => SlashAction::Task,
        "/eval" => SlashAction::Eval,
        other => return Ok(skill_or_unknown(other, args)),
    };
    Ok(ParsedInput::Command(action, args))
}

/// **#150**：未知命令的**降级路径** —— 产出技能候选（符号名让调用点一眼看懂「已不再是错误」）。
///
/// 提取规则（#150 §4.2 五步规则 step 3/4；`parse` 保持**纯逻辑不读盘**）：
///
/// - 首词以 **`/skill:`** 开头 ⇒ 取其后子串（pi 肌肉记忆兼容；`/skill:` 空名 ⇒ `""`，
///   交给上层 `find("")` ⇒ `NotFound`，优雅降级不崩溃）；
/// - 否则（必以 `/` 开头——step 0 已排除非 `/` 输入）⇒ 去前导 `/`；
///
/// 两者都是**字节切片**：`/` 与 `skill:` 均为 ASCII ⇒ 边界必为 char 边界，不 panic。
fn skill_or_unknown(cmd: &str, args: String) -> ParsedInput {
    let name = match cmd.strip_prefix(SKILL_CMD_PREFIX) {
        Some(rest) => rest,
        None => cmd.strip_prefix('/').unwrap_or(cmd),
    };
    // **业主实测（2026-10-29，轻轨）**：空名兜底（`parse` step 1 已拦 `/` 与 `/skill:`，
    // 理论到不了这里，防御性保留）⇒ `Unknown`：fail-loud 回显命令清单，不再伪造
    // 「无此技能：（空 id）」。**带参不拦**——技能调用带参合法（`/demo 总结 x.md`），
    // 打错的命令名（`/advisr x`）仍走技能降级，`find` 未命中时消息自带命令清单，同 fail-loud。
    if name.is_empty() {
        return ParsedInput::Command(SlashAction::Unknown, args);
    }
    // **#163**：`/skill:copy <id>`——`copy` 子命令优先于同名技能（若真有名为 copy 的
    // 技能，用裸名 `/copy` 调用即可，不破坏形状=甲）。
    if name == "copy" {
        return ParsedInput::Command(SlashAction::SkillCopy, args);
    }
    ParsedInput::Command(
        SlashAction::Skill {
            name: name.to_string(),
        },
        args,
    )
}

/// 技能命令的兼容前缀（pi 的 `skill:<name>` 形状；裸名亦可，业主裁定形状=甲）。
pub const SKILL_CMD_PREFIX: &str = "/skill:";

#[cfg(test)]
mod tests {
    use super::*;

    /// **#149 P3**：`/` 命令补全候选——前缀过滤 + 上限 + 空输入不弹。
    #[test]
    fn complete_filters_by_prefix_and_caps() {
        let _lock = crate::strs::test_lock_lang();
        // `/` ⇒ **全量 40 条**（业主需求 2026-11-06：不再截 5 条；截断交渲染层滑窗）。
        let all = complete("/", COMPLETION_MAX);
        assert_eq!(all.len(), COMMANDS.len(), "{all:?}");
        let names: Vec<String> = all.iter().map(|c| c.insert.clone()).collect();
        let want: Vec<String> = COMMANDS.iter().map(|n| (*n).to_string()).collect();
        assert_eq!(names, want);
        // **#149 P4-1**：候选带说明（pi 菜单 description）——首条 `/new` 有非空说明。
        assert!(
            all[0].desc.as_deref().is_some_and(|d| !d.is_empty()),
            "{all:?}"
        );
        assert_eq!(all[0].label, all[0].insert);
        // 上限可调（0 ⇒ 空；小于全部 ⇒ 截断；大于全部 ⇒ 全给）。
        assert!(complete("/", 0).is_empty());
        assert_eq!(complete("/", 5).len(), 5);
        assert_eq!(complete("/", 999).len(), COMMANDS.len());
        // 前缀过滤：唯一命中 / 无命中。
        let mo = complete("/mo", COMPLETION_MAX);
        assert_eq!(mo.len(), 1);
        assert_eq!(mo[0].insert, "/model");
        assert_eq!(mo[0].desc.as_deref(), Some("切换模型"));
        assert!(complete("/zzz", COMPLETION_MAX).is_empty());
        assert!(
            complete("/n", COMPLETION_MAX)
                .iter()
                .any(|c| c.insert == "/new")
        );
        // 非 `/` 开头 / 空串 ⇒ 不弹（不许把普通输入当命令）。
        assert!(complete("", COMPLETION_MAX).is_empty());
        assert!(complete("hello", COMPLETION_MAX).is_empty());
        assert!(complete(" /new", COMPLETION_MAX).is_empty());
        // 带参数的输入（前缀里有空格）⇒ **命令名阶段不再命中**；无数据源 ⇒ 仍空。
        assert!(complete("/resume --all", COMPLETION_MAX).is_empty());
    }

    /// **#149 P4b**：参数阶段补全——候选由 [`ArgCompletions`] 提供，`complete_with` 按 `max` 截断。
    #[test]
    fn complete_with_routes_args_to_source_and_caps() {
        let _lock = crate::strs::test_lock_lang();
        /// 测试数据源：按**前缀**过滤（空前缀 ⇒ 全给），`insert` = 整行结果。
        struct Stub;
        impl ArgCompletions for Stub {
            fn args_for(&self, cmd: &str, prefix: &str) -> Vec<Candidate> {
                let opts: &[&str] = match cmd {
                    "/model" => &["sonnet", "gpt-5", "gemini"],
                    "/theme" => &["dark", "light", "system"],
                    _ => &[],
                };
                opts.iter()
                    .filter(|o| prefix.is_empty() || o.starts_with(prefix))
                    .map(|o| Candidate {
                        insert: format!("{cmd} {o}"),
                        label: (*o).to_string(),
                        desc: None,
                    })
                    .collect()
            }
        }
        // 命令名阶段仍走 COMMANDS（数据源不被触）。
        let names = complete_with("/mo", COMPLETION_MAX, &Stub, &NoCommandCompletions);
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].insert, "/model");
        // **空前缀（刚敲空格）⇒ 全给**（业主实测的缺口）。
        let all = complete_with("/model ", COMPLETION_MAX, &Stub, &NoCommandCompletions);
        assert_eq!(all.len(), 3, "{all:?}");
        // `insert` = **整行结果**（Tab 接受后写进输入行）。
        assert_eq!(all[0].insert, "/model sonnet");
        assert_eq!(all[0].label, "sonnet");
        // 前缀过滤 + 上限截断。
        let one = complete_with("/model gp", COMPLETION_MAX, &Stub, &NoCommandCompletions);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].insert, "/model gpt-5");
        let capped = complete_with("/model ", 2, &Stub, &NoCommandCompletions);
        assert_eq!(capped.len(), 2, "上限截断：{capped:?}");
        // 无数据源命令 / 非斜杠输入 / `max=0` ⇒ 空。
        assert!(complete_with("/quit ", COMPLETION_MAX, &Stub, &NoCommandCompletions).is_empty());
        assert!(complete_with("hello", COMPLETION_MAX, &Stub, &NoCommandCompletions).is_empty());
        assert!(complete_with("/model ", 0, &Stub, &NoCommandCompletions).is_empty());
        // 缺省源（[`NoArgCompletions`]）⇒ 带空格仍空（旧断言不破）。
        assert!(
            complete_with(
                "/model ",
                COMPLETION_MAX,
                &NoArgCompletions,
                &NoCommandCompletions
            )
            .is_empty()
        );
    }

    /// **#150 T3 / AC-5 / AC-6**：命令名阶段的动态候选（技能）。
    ///
    /// 硬不变量：**内置优先**、**`insert` 必以 `/` 开头**、**Tab 后可达**（回灌 `parse`）。
    #[test]
    fn dynamic_command_candidates_are_prefixed_and_reachable() {
        let _lock = crate::strs::test_lock_lang();
        /// 手写数据源（真实实现在 cli 侧）。
        struct Stub;
        impl CommandCompletions for Stub {
            fn commands_for(&self, prefix: &str) -> Vec<Candidate> {
                let bare = prefix.strip_prefix('/').unwrap_or(prefix);
                [("demo", "/demo"), ("model", "/skill:model")]
                    .iter()
                    .filter(|(id, _)| id.starts_with(bare))
                    .map(|(id, insert)| Candidate {
                        insert: (*insert).to_string(),
                        label: (*insert).to_string(),
                        desc: Some(format!("技能 {id}")),
                    })
                    .collect()
            }
        }

        // ① 非撞名技能：`/de` ⇒ 内置 `/detach`（#195 新命令，内置优先）+ `/demo`（裸名）。
        let v = complete_with("/de", COMPLETION_MAX, &NoArgCompletions, &Stub);
        assert_eq!(v.len(), 2, "{v:?}");
        assert_eq!(v[0].insert, "/detach", "内置优先：{v:?}");
        assert_eq!(v[1].insert, "/demo");
        assert_eq!(v[1].label, "/demo", "label 恒等于 insert（定死的 N3F-1）");
        // **可达性（TC-AC5-2）**：Tab 写入的 `insert` **回灌 `parse`** 必须得技能。
        assert_eq!(
            parse(&v[1].insert),
            Ok(ParsedInput::Command(
                SlashAction::Skill {
                    name: "demo".into()
                },
                String::new()
            ))
        );

        // ② 撞名技能：内置 `/model` 仍在且**在首位**（内置优先，AC-6）。
        let v = complete_with("/mo", COMPLETION_MAX, &NoArgCompletions, &Stub);
        assert_eq!(v[0].insert, "/model", "内置优先：{v:?}");
        let sk = v
            .iter()
            .find(|c| c.insert.starts_with("/skill:"))
            .unwrap_or_else(|| unreachable!("技能候选仍在：{v:?}"));
        assert_eq!(sk.insert, "/skill:model");
        // **可达性（TC-AC6-2）**：不得出现「可见但不可达」（NF-1 的直接回归防护）。
        assert_eq!(
            parse(&sk.insert),
            Ok(ParsedInput::Command(
                SlashAction::Skill {
                    name: "model".into()
                },
                String::new()
            ))
        );

        // ③ 无技能候选（前缀不匹配/无技能）⇒ 菜单只余内置，不硬塞。
        assert!(complete_with("/zz", COMPLETION_MAX, &NoArgCompletions, &Stub).is_empty());
        // ④ 同名 `insert` 去重（动态源若给出与内置同形条 ⇒ 不出现两条）。
        struct DupStub;
        impl CommandCompletions for DupStub {
            fn commands_for(&self, _prefix: &str) -> Vec<Candidate> {
                vec![Candidate {
                    insert: "/model".into(),
                    label: "/model".into(),
                    desc: None,
                }]
            }
        }
        let v = complete_with("/model", COMPLETION_MAX, &NoArgCompletions, &DupStub);
        assert_eq!(v.len(), 1, "同形 insert 去重：{v:?}");
    }

    /// **#150 AC-12**：缺省数据源（旧调用点）行为**逐字节不变**。
    #[test]
    fn default_sources_keep_legacy_behaviour() {
        let _lock = crate::strs::test_lock_lang();
        assert_eq!(complete("/", COMPLETION_MAX), builtin_candidates("/"));
        assert!(
            complete_with(
                "/zz",
                COMPLETION_MAX,
                &NoArgCompletions,
                &NoCommandCompletions
            )
            .is_empty()
        );
    }

    /// 23 命令全解析（M1c 批 A 扩展）。
    #[test]
    fn all_commands_parse() {
        let want = [
            (SlashAction::New, "/new"),
            (SlashAction::Resume, "/resume"),
            (SlashAction::Model, "/model"),
            (SlashAction::Thinking, "/thinking"),
            (SlashAction::Settings, "/settings"),
            (SlashAction::Compact, "/compact"),
            (SlashAction::Context, "/context"),
            (SlashAction::Copy, "/copy"),
            (SlashAction::Quit, "/quit"),
            (SlashAction::Status, "/status"),
            (SlashAction::Logs, "/logs"),
            (SlashAction::Reload, "/reload"),
            (SlashAction::ViewPrompt, "/view-prompt"),
            (SlashAction::Fork, "/fork"),
            (SlashAction::Clone, "/clone"),
            (SlashAction::Name, "/name"),
            (SlashAction::Session, "/session"),
            (SlashAction::Tree, "/tree"),
            (SlashAction::Export, "/export"),
            (SlashAction::Import, "/import"),
            (SlashAction::Runs, "/runs"),
            (SlashAction::Cancel, "/cancel"),
            (SlashAction::Hotkeys, "/hotkeys"),
            (SlashAction::Changelog, "/changelog"),
            (SlashAction::Role, "/role"),
            (SlashAction::Skills, "/skills"),
            (SlashAction::Login, "/login"),
            (SlashAction::Logout, "/logout"),
            (SlashAction::Theme, "/theme"),
            (SlashAction::Update, "/update"),
            (SlashAction::Spawn, "/spawn"),
            (SlashAction::SpawnSend, "/send"),
            (SlashAction::SpawnWait, "/wait"),
            (SlashAction::Subagents, "/subagents"),
            (SlashAction::Peers, "/peers"),
            (SlashAction::Tell, "/tell"),
            (SlashAction::Chain, "/chain"),
            (SlashAction::Council, "/council"),
            (SlashAction::Ask, "/ask"),
            (SlashAction::Handover, "/handover"),
            (SlashAction::Plan, "/plan"),
            (SlashAction::Attach, "/attach"),
            (SlashAction::Detach, "/detach"),
            (SlashAction::Policy, "/policy"),
            // #203：双面能力注册表的人行面
            (SlashAction::Cap, "/cap"),
            (SlashAction::Verify, "/verify"),
            (SlashAction::Tasks, "/tasks"),
            (SlashAction::Task, "/task"),
            (SlashAction::Eval, "/eval"),
            (SlashAction::Goal, "/goal"),
            (SlashAction::Loop, "/loop"),
            (SlashAction::Bg, "/bg"),
            (SlashAction::Project, "/project"),
        ];
        for (action, lit) in want {
            assert_eq!(
                parse(lit).expect("命令"),
                ParsedInput::Command(action.clone(), String::new())
            );
            assert_eq!(action.as_str(), lit);
        }
        assert_eq!(COMMANDS.len(), 53);
        // `as_str` 非命令表臂（Advisor / Skill / SkillCopy / Unknown——回显路径）。
        assert_eq!(SlashAction::Advisor.as_str(), "/advisor");
        assert_eq!(
            SlashAction::Skill {
                name: "demo".into()
            }
            .as_str(),
            "/skill:"
        );
        assert_eq!(SlashAction::SkillCopy.as_str(), "/skill copy");
        assert_eq!(SlashAction::Unknown.as_str(), "<unknown>");
    }

    /// #157：`!` 前缀 ⇒ Shell（不进 LLM 上下文）；空 `!` ⇒ Empty。
    #[test]
    fn bang_prefix_parses_to_shell() {
        assert_eq!(
            parse("! ls -la").expect("shell"),
            ParsedInput::Shell("ls -la".to_string())
        );
        // 多空格 trim
        assert_eq!(
            parse("!   echo hi  ").expect("shell"),
            ParsedInput::Shell("echo hi".to_string())
        );
        // 纯 `!`（空命令）⇒ Empty（优雅降级）
        assert_eq!(parse("!").expect("empty"), ParsedInput::Empty);
        assert_eq!(parse("!   ").expect("empty"), ParsedInput::Empty);
        // 非 `!` 开头仍是 Text（零回归）
        assert!(matches!(
            parse("hello!").expect("text"),
            ParsedInput::Text(_)
        ));
        // `!` 开头但含管道/重定向——完整余串入 Shell（不拆词）
        assert_eq!(
            parse("! cat foo | grep bar").expect("shell"),
            ParsedInput::Shell("cat foo | grep bar".to_string())
        );
    }

    /// 带参命令：raw 余串保留多词（/name 标题 /export 相对路径）。
    #[test]
    fn args_carry_raw_remainder() {
        assert_eq!(
            parse("/fork 5").expect("fork"),
            ParsedInput::Command(SlashAction::Fork, "5".into())
        );
        assert_eq!(
            parse("/name 一课三改 v2").expect("name"),
            ParsedInput::Command(SlashAction::Name, "一课三改 v2".into())
        );
        assert_eq!(
            parse("/cancel run-42").expect("cancel"),
            ParsedInput::Command(SlashAction::Cancel, "run-42".into())
        );
        assert_eq!(
            parse("  /export  ./out/journal.jsonl  ").expect("export"),
            ParsedInput::Command(SlashAction::Export, "./out/journal.jsonl".into())
        );
    }

    /// 容错：前后空白与尾随参数（取首个词）。
    #[test]
    fn whitespace_and_args_tolerated() {
        assert_eq!(
            parse("  /quit  ").expect("空白容错"),
            ParsedInput::Command(SlashAction::Quit, String::new())
        );
        assert_eq!(
            parse("/model sonnet").expect("带参数"),
            ParsedInput::Command(SlashAction::Model, "sonnet".into())
        );
    }

    /// 普通文本与空输入分流。
    #[test]
    fn text_and_empty_branches() {
        assert_eq!(
            parse("帮我读一下 main.rs"),
            Ok(ParsedInput::Text("帮我读一下 main.rs".into()))
        );
        assert_eq!(parse("   "), Ok(ParsedInput::Empty));
        assert_eq!(parse(""), Ok(ParsedInput::Empty));
    }

    /// 未知命令 ⇒ 可操作错误（含可用清单）。
    ///
    /// **#150 迁移（NF-2）**：`parse` **不再**对未知 `/` 首词产出 `Err`——它们降级为
    /// [`SlashAction::Skill`]，由上层 `SkillLibrary::find` 判 NotFound/Ambiguous。
    /// 本测试改测**新契约**（形状与参数不丢），旧「含可用清单」断言迁至 `find` 层
    /// （`crates/core/src/prompt/skills.rs` 的 `find_unknown_lists_available`）。
    #[test]
    fn unknown_command_degrades_to_skill_candidate() {
        assert_eq!(
            parse("/nope"),
            Ok(ParsedInput::Command(
                SlashAction::Skill {
                    name: "nope".into()
                },
                String::new()
            ))
        );
        // 参数不丢（与命令同口径：raw 余串 trim）。
        assert_eq!(
            parse("/nope 带 参数"),
            Ok(ParsedInput::Command(
                SlashAction::Skill {
                    name: "nope".into()
                },
                "带 参数".into()
            ))
        );
    }

    /// **业主实测（2026-10-29，轻轨）**：空命令名（`/`、`/skill:`）⇒ `Unknown`，
    /// 不再降级成空名技能调用（旧行为会让上层报「无此技能：（空 id）」误导排查）。
    #[test]
    fn empty_command_name_is_unknown_not_skill() {
        assert_eq!(
            parse("/"),
            Ok(ParsedInput::Command(SlashAction::Unknown, String::new()))
        );
        assert_eq!(
            parse("/skill:"),
            Ok(ParsedInput::Command(SlashAction::Unknown, String::new()))
        );
        // 对照：非空未知名仍走技能降级（带参合法）。
        assert_eq!(
            parse("/advisr x"),
            Ok(ParsedInput::Command(
                SlashAction::Skill {
                    name: "advisr".into()
                },
                "x".into()
            ))
        );
    }

    /// **#150 AC-1/AC-4/AC-2**：裸名与 `skill:` 兼容形状⇒同一 `Skill{name}`；空名不 panic。
    #[test]
    fn skill_command_shapes_are_equivalent() {
        let want = |n: &str, a: &str| {
            Ok(ParsedInput::Command(
                SlashAction::Skill { name: n.into() },
                a.to_string(),
            ))
        };
        // 甲：裸名直呼。
        assert_eq!(parse("/demo"), want("demo", ""));
        // pi 肌肉记忆：`skill:` 形状亦命中，且**剥前缀**（name 不含 `skill:`）。
        assert_eq!(parse("/skill:demo"), want("demo", ""));
        // 两种形状带同一参数 ⇒ 完全等价（AC-4）。
        assert_eq!(
            parse("/demo 总结 report.md"),
            want("demo", "总结 report.md")
        );
        assert_eq!(
            parse("/skill:demo 总结 report.md"),
            want("demo", "总结 report.md")
        );
        // 空名（业主实测 2026-10-29）：`/` 与 `/skill:` ⇒ `Unknown`（不再伪造空名技能调用）。
        assert_eq!(
            parse("/skill:"),
            Ok(ParsedInput::Command(SlashAction::Unknown, String::new()))
        );
        assert_eq!(
            parse("/"),
            Ok(ParsedInput::Command(SlashAction::Unknown, String::new()))
        );
        // 非 UTF-8 起始字符也不 panic（`/` 与 `skill:` 均 ASCII ⇒ 边界安全）。
        assert_eq!(parse("/技能"), want("技能", ""));
    }

    /// 防御臂直测（421 行）：`skill_or_unknown` 空名 ⇒ `Unknown`（parse step 1 已拦
    /// `/` 与 `/skill:`——本臂理论不可达，但直调私有函数锚定防御语义不回归）。
    #[test]
    fn skill_or_unknown_empty_name_defensive_unknown() {
        assert_eq!(
            skill_or_unknown("/", String::new()),
            ParsedInput::Command(SlashAction::Unknown, String::new())
        );
        assert_eq!(
            skill_or_unknown("/skill:", String::new()),
            ParsedInput::Command(SlashAction::Unknown, String::new())
        );
        // 对照：带参不拦（带参技能调用合法——`/demo 总结 x.md`）。
        assert_eq!(
            skill_or_unknown("/demo", "总结 x.md".into()),
            ParsedInput::Command(
                SlashAction::Skill {
                    name: "demo".into()
                },
                "总结 x.md".into()
            )
        );
    }

    /// **#150 零回归（AC-12）**：内置命令仍走 step 2 精确命中，**不被**技能降级捕获。
    #[test]
    fn builtin_commands_keep_precedence_over_skill_fallback() {
        assert_eq!(
            parse("/model"),
            Ok(ParsedInput::Command(SlashAction::Model, String::new()))
        );
        assert_eq!(
            parse("/skills"),
            Ok(ParsedInput::Command(SlashAction::Skills, String::new()))
        );
        // 带参内置同样不被捕获（`/model` 命中的是**首词**，不是整行）。
        assert_eq!(
            parse("/model sonnet"),
            Ok(ParsedInput::Command(SlashAction::Model, "sonnet".into()))
        );
    }
}

// ═══ #163：/skill copy 解析层测试 ═══
#[cfg(test)]
mod i163_tests {
    use super::*;

    #[test]
    fn i163_parse_skill_copy_forms() {
        // 形状一：`/skill copy <id>`（显式 skill 命令字）。
        let p = parse("/skill copy socratic-plan").expect("parse");
        assert!(
            matches!(p, ParsedInput::Command(SlashAction::SkillCopy, ref a) if a == "socratic-plan"),
            "{p:?}"
        );
        // 形状二：`/skill:copy <id>`（pi 肌肉记忆前缀 + copy 子命令）。
        let p2 = parse("/skill:copy code-review").expect("parse");
        assert!(
            matches!(p2, ParsedInput::Command(SlashAction::SkillCopy, ref a) if a == "code-review"),
            "{p2:?}"
        );
        // 无参 ⇒ id 空（上层报用法，不 panic）。
        let p3 = parse("/skill copy").expect("parse");
        assert!(
            matches!(p3, ParsedInput::Command(SlashAction::SkillCopy, ref a) if a.is_empty()),
            "{p3:?}"
        );
        // `/skill <其他>` ⇒ 旧降级不变（名 "skill" 的技能调用）。
        let p4 = parse("/skill socratic-plan").expect("parse");
        assert!(
            matches!(p4, ParsedInput::Command(SlashAction::Skill { ref name }, ref a)
                if name == "skill" && a == "socratic-plan"),
            "{p4:?}"
        );
    }

    #[test]
    fn i163_parse_skill_invoke_not_swallowed() {
        // 普通 `/skill:<id>` 仍是技能调用（copy 之外的名字不被吞）。
        let p = parse("/skill:socratic-plan").expect("parse");
        assert!(
            matches!(p, ParsedInput::Command(SlashAction::Skill { ref name }, _) if name == "socratic-plan"),
            "{p:?}"
        );
    }
}
