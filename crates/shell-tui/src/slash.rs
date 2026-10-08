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
/// - `insert`：`Tab` 接受后写进输入行的文本；
/// - `label`：菜单显示名（与 `insert` 通常相同；`@path`/参数补全可能只显示尾段）；
/// - `desc`：菜单右侧说明（pi `description`；`None`/空 ⇒ 不显示）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// 接受后写进输入行的文本。
    pub insert: String,
    /// 菜单显示名。
    pub label: String,
    /// 右侧说明（可选）。
    pub desc: Option<String>,
}

/// **#149 P3**：`/` 开头的输入 ⇒ 命令候选（前缀过滤，最多 `max` 条）。
///
/// 真源 = [`COMMANDS`]（单一真源，不在别处再抄一份）；非 `/` 开头或空串 ⇒ **空**
/// （不弹菜单）；无匹配 ⇒ 空（如实，不硬塞）。
#[must_use]
pub fn complete(input: &str, max: usize) -> Vec<Candidate> {
    if input.is_empty() || !input.starts_with('/') || max == 0 {
        return Vec::new();
    }
    // 带空格 ⇒ 已进入「命令 + 参数」形态：P4-1 阶段不补（参数补全见 #149 P4b）。
    if input.contains(' ') {
        return Vec::new();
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
        other => {
            return Err(format!(
                "未知命令：{other}——可用：{}（Esc 取消；输入直接回车为对话）",
                COMMANDS
                    .iter()
                    .map(|(n, _)| *n)
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
        }
    };
    Ok(ParsedInput::Command(action, args))
}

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
        // 带参数的输入（前缀里有空格）⇒ 无匹配（命令不再「半匹配」）。
        assert!(complete("/resume --all", COMPLETION_MAX).is_empty());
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
    #[test]
    fn unknown_command_is_actionable() {
        let err = parse("/nope").expect_err("未知命令");
        assert!(err.contains("/nope"), "{err}");
        assert!(err.contains("/new"), "{err}");
        assert!(err.contains("/view-prompt"), "{err}");
    }
}
