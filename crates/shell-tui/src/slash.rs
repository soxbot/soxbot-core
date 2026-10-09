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
    // ── #150（技能命令面；业主裁定形状=甲）──
    /// 显式调用技能（`name` = **裸名**，不含 `skill:` 前缀与 `/`）。
    ///
    /// 存在性校验**不在此层**（`parse` 保持纯逻辑、不读盘）：由持 `SkillLibrary`
    /// 的上层 `find` 判定，未命中/歧义 ⇒ fail-loud（AC-3/AC-10/AC-11）。
    Skill { name: String },
}

impl SlashAction {
    /// 命令字面量（提示与测试用）。
    pub fn as_str(&self) -> &'static str {
        match self {
            SlashAction::New => "/new",
            SlashAction::Resume => "/resume",
            SlashAction::Model => "/model",
            SlashAction::Thinking => "/thinking",
            SlashAction::Settings => "/settings",
            SlashAction::Compact => "/compact",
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
            SlashAction::Skills => "/skills",
            SlashAction::Login => "/login",
            SlashAction::Logout => "/logout",
            SlashAction::Theme => "/theme",
            // 技能命令**无固定字面量**（形状 = 裸名或 `skill:`，取决于用户输入）
            // ⇒ 回显统一走 `Skill::as_str` 的通用形状。
            SlashAction::Skill { .. } => "/skill:",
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
    /// 空输入（纯空白）——调用方直接忽略。
    Empty,
}

/// 23 命令清单（提示用）。
/// **#149 P3**：`/` 命令**补全候选上限**——pi `autocompleteMaxVisible ?? 5`（编辑器补全）。
pub const COMPLETION_MAX: usize = 5;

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

/// **#149 P3/P4b**：`/` 开头的输入 ⇒ 候选（命令名阶段 = 前缀过滤 [`COMMANDS`]；
/// 参数阶段 = 交给 [`ArgCompletions`]）。
///
/// - 非 `/` 开头 / 空串 ⇒ **空**（不弹菜单）；
/// - **无空格** ⇒ 命令名阶段：`COMMANDS` 前缀过滤（`take(max)`）；
/// - **有空格** ⇒ 参数阶段：`/cmd <arg>`，参数候选全部来自注入的数据源，
///   [`complete_with`] 只负责按 `max` 截断（过滤口径归数据源）。
#[must_use]
pub fn complete_with(input: &str, max: usize, args: &dyn ArgCompletions) -> Vec<Candidate> {
    if input.is_empty() || !input.starts_with('/') || max == 0 {
        return Vec::new();
    }
    if let Some((cmd, rest)) = input.split_once(' ') {
        // 参数阶段：`/cmd <arg>`（`rest` 前导空白去掉；pi 传 argumentText）。
        let mut v = args.args_for(cmd, rest.trim_start());
        v.truncate(max);
        return v;
    }
    COMMANDS
        .iter()
        .filter(|(name, _)| name.starts_with(input))
        .take(max)
        .map(|(name, desc)| Candidate {
            insert: (*name).to_string(),
            label: (*name).to_string(),
            desc: Some((*desc).to_string()),
        })
        .collect()
}

/// **#149 P3**：`/` 开头的输入 ⇒ 命令候选（无参数补全数据源；兼容旧调用点）。
///
/// 真源 = [`COMMANDS`]（单一真源，不在别处再抄一份）；非 `/` 开头或空串 ⇒ **空**
/// （不弹菜单）；无匹配 ⇒ 空（如实，不硬塞）。
#[must_use]
pub fn complete(input: &str, max: usize) -> Vec<Candidate> {
    complete_with(input, max, &NoArgCompletions)
}

pub const COMMANDS: [(&str, &str); 28] = [
    ("/new", "新建会话"),
    ("/resume", "恢复历史会话（本工作区；Tab 切全部）"),
    ("/model", "切换模型"),
    ("/thinking", "思考档位"),
    ("/settings", "查看设置"),
    ("/compact", "压缩上下文"),
    ("/copy", "复制上一条回复"),
    ("/quit", "退出"),
    ("/status", "会话状态快照"),
    ("/logs", "日志路径"),
    ("/reload", "重载技能与提示"),
    ("/view-prompt", "查看实发提示"),
    ("/fork", "从某条消息分叉"),
    ("/clone", "克隆当前会话"),
    ("/name", "会话命名"),
    ("/session", "会话信息"),
    ("/tree", "会话树"),
    ("/export", "导出会话"),
    ("/import", "导入会话"),
    ("/runs", "运行记录"),
    ("/cancel", "取消当前运行"),
    ("/hotkeys", "快捷键"),
    ("/changelog", "变更日志"),
    ("/role", "切换角色"),
    ("/skills", "技能台账"),
    ("/login", "登录 provider"),
    ("/logout", "登出 provider"),
    ("/theme", "切换主题"),
];

/// 解析输入行（裁定 #6：trim 后空行 ⇒ Empty；`/` 开头按命令解析）。
pub fn parse(line: &str) -> Result<ParsedInput, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(ParsedInput::Empty);
    }
    if !trimmed.starts_with('/') {
        return Ok(ParsedInput::Text(trimmed.to_string()));
    }
    let cmd = trimmed.split_whitespace().next().unwrap_or(trimmed);
    // raw 余串：命令首词之后（trim），保留多词（/name 一课三改 /export 相对路径）。
    let args = trimmed[cmd.len()..].trim().to_string();
    let action = match cmd {
        "/new" => SlashAction::New,
        "/resume" => SlashAction::Resume,
        "/model" => SlashAction::Model,
        "/thinking" => SlashAction::Thinking,
        "/settings" => SlashAction::Settings,
        "/compact" => SlashAction::Compact,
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
        // `/` ⇒ 前 5 条（上限照 pi `autocompleteMaxVisible`）。
        let all = complete("/", COMPLETION_MAX);
        assert_eq!(all.len(), COMPLETION_MAX, "{all:?}");
        let names: Vec<String> = all.iter().map(|c| c.insert.clone()).collect();
        let want: Vec<String> = COMMANDS[..COMPLETION_MAX]
            .iter()
            .map(|(n, _)| (*n).to_string())
            .collect();
        assert_eq!(names, want);
        // **#149 P4-1**：候选带说明（pi 菜单 description）——首条 `/new` 有非空说明。
        assert!(all[0].desc.as_deref().is_some_and(|d| !d.is_empty()), "{all:?}");
        assert_eq!(all[0].label, all[0].insert);
        // 上限可调（0 ⇒ 空；大于全部 ⇒ 全给）。
        assert!(complete("/", 0).is_empty());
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
        let names = complete_with("/mo", COMPLETION_MAX, &Stub);
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].insert, "/model");
        // **空前缀（刚敲空格）⇒ 全给**（业主实测的缺口）。
        let all = complete_with("/model ", COMPLETION_MAX, &Stub);
        assert_eq!(all.len(), 3, "{all:?}");
        // `insert` = **整行结果**（Tab 接受后写进输入行）。
        assert_eq!(all[0].insert, "/model sonnet");
        assert_eq!(all[0].label, "sonnet");
        // 前缀过滤 + 上限截断。
        let one = complete_with("/model gp", COMPLETION_MAX, &Stub);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].insert, "/model gpt-5");
        let capped = complete_with("/model ", 2, &Stub);
        assert_eq!(capped.len(), 2, "上限截断：{capped:?}");
        // 无数据源命令 / 非斜杠输入 / `max=0` ⇒ 空。
        assert!(complete_with("/quit ", COMPLETION_MAX, &Stub).is_empty());
        assert!(complete_with("hello", COMPLETION_MAX, &Stub).is_empty());
        assert!(complete_with("/model ", 0, &Stub).is_empty());
        // 缺省源（[`NoArgCompletions`]）⇒ 带空格仍空（旧断言不破）。
        assert!(complete_with("/model ", COMPLETION_MAX, &NoArgCompletions).is_empty());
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
        ];
        for (action, lit) in want {
            assert_eq!(
                parse(lit).expect("命令"),
                ParsedInput::Command(action.clone(), String::new())
            );
            assert_eq!(action.as_str(), lit);
        }
        assert_eq!(COMMANDS.len(), 28);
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
        assert_eq!(parse("/demo 总结 report.md"), want("demo", "总结 report.md"));
        assert_eq!(
            parse("/skill:demo 总结 report.md"),
            want("demo", "总结 report.md")
        );
        // 空名：`/skill:` ⇒ name = ""（上层 find("") ⇒ NotFound，**不 panic**）。
        assert_eq!(parse("/skill:"), want("", ""));
        // 非 UTF-8 起始字符也不 panic（`/` 与 `skill:` 均 ASCII ⇒ 边界安全）。
        assert_eq!(parse("/技能"), want("技能", ""));
    }

    /// **#150 零回归（AC-12）**：内置命令仍走 step 2 精确命中，**不被**技能降级捕获。
    #[test]
    fn builtin_commands_keep_precedence_over_skill_fallback() {
        assert_eq!(parse("/model"), Ok(ParsedInput::Command(SlashAction::Model, String::new())));
        assert_eq!(parse("/skills"), Ok(ParsedInput::Command(SlashAction::Skills, String::new())));
        // 带参内置同样不被捕获（`/model` 命中的是**首词**，不是整行）。
        assert_eq!(
            parse("/model sonnet"),
            Ok(ParsedInput::Command(SlashAction::Model, "sonnet".into()))
        );
    }
}
