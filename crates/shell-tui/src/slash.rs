//! 斜杠命令解析（§4.7 子集 12 个，裁定 #6）：输入行 → `SlashAction`。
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
        }
    }
}

/// 解析结果：非斜杠输入 = 普通对话文本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedInput {
    /// 斜杠命令。
    Command(SlashAction),
    /// 普通对话文本（trim 后非空）。
    Text(String),
    /// 空输入（纯空白）——调用方直接忽略。
    Empty,
}

/// 12 命令清单（提示用）。
pub const COMMANDS: [&str; 12] = [
    "/new",
    "/resume",
    "/model",
    "/thinking",
    "/settings",
    "/compact",
    "/copy",
    "/quit",
    "/status",
    "/logs",
    "/reload",
    "/view-prompt",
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
        other => {
            return Err(format!(
                "未知命令：{other}——可用：{}（Esc 取消；输入直接回车为对话）",
                COMMANDS.join(" ")
            ));
        }
    };
    Ok(ParsedInput::Command(action))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12 命令全解析（裁定 #6）。
    #[test]
    fn all_twelve_commands_parse() {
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
        ];
        for (action, lit) in want {
            assert_eq!(
                parse(lit).expect("命令"),
                ParsedInput::Command(action.clone())
            );
            assert_eq!(action.as_str(), lit);
        }
        assert_eq!(COMMANDS.len(), 12);
    }

    /// 容错：前后空白与尾随参数（取首个词）。
    #[test]
    fn whitespace_and_args_tolerated() {
        assert_eq!(
            parse("  /quit  ").expect("空白容错"),
            ParsedInput::Command(SlashAction::Quit)
        );
        assert_eq!(
            parse("/model sonnet").expect("带参数"),
            ParsedInput::Command(SlashAction::Model)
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
