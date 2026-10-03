//! 输入行编辑（#94，纯逻辑）：单键 → 行缓冲变更/提交判定。
//!
//! backend 只回 `Key`；本模块把键应用到行缓冲并判定动作——单测在此层。

use crate::backend::Key;
use crate::slash;

/// 单键应用后的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditOutcome {
    /// 行内容已变（调用方重绘输入行）。
    Edited,
    /// Enter：携带解析结果（斜杠命令/对话文本/空）。
    Submitted(Result<slash::ParsedInput, String>),
    /// Esc：运行态取消 / 编辑态清行（调用方按状态解释）。
    Cancel,
    /// Ctrl+C：退出。
    Quit,
    /// 无实质动作（其他键）。
    None,
}

/// 把单键应用到行缓冲（#94 行编辑核心）。
pub fn apply_key(line: &mut String, key: Key) -> EditOutcome {
    match key {
        Key::Char(c) => {
            if !c.is_control() {
                line.push(c);
            }
            EditOutcome::Edited
        }
        Key::Backspace => {
            line.pop();
            EditOutcome::Edited
        }
        Key::Enter => {
            // 提交即消费行缓冲（submitted 文本不残留，#94 走查发现）。
            let out = EditOutcome::Submitted(slash::parse(line));
            line.clear();
            out
        }
        Key::Esc => {
            line.clear();
            EditOutcome::Cancel
        }
        Key::CtrlC => EditOutcome::Quit,
        Key::Other | Key::Resize => EditOutcome::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 字符入缓冲、Backspace 出缓冲、Enter 提交（CJK 逐字）。
    #[test]
    fn edit_cycle_cjk() {
        let mut line = String::new();
        for c in "你好".chars() {
            assert_eq!(apply_key(&mut line, Key::Char(c)), EditOutcome::Edited);
        }
        assert_eq!(line, "你好");
        assert_eq!(apply_key(&mut line, Key::Backspace), EditOutcome::Edited);
        assert_eq!(line, "你");
        line.push('好');
        match apply_key(&mut line, Key::Enter) {
            EditOutcome::Submitted(Ok(slash::ParsedInput::Text(t))) => assert_eq!(t, "你好"),
            other => panic!("{other:?}"),
        }
    }

    /// Esc 清行；控制字符不入缓冲；Other/Resize 无动作。
    #[test]
    fn esc_clears_and_control_ignored() {
        let mut line = String::from("x");
        assert_eq!(apply_key(&mut line, Key::Esc), EditOutcome::Cancel);
        assert!(line.is_empty());
        assert_eq!(
            apply_key(&mut line, Key::Char('\u{3}')),
            EditOutcome::Edited
        );
        assert!(line.is_empty(), "控制字符不得入缓冲");
        assert_eq!(apply_key(&mut line, Key::Other), EditOutcome::None);
        assert_eq!(apply_key(&mut line, Key::Resize), EditOutcome::None);
    }

    /// 斜杠命令经 Enter 解析为 Command；空行解析为 Empty。
    #[test]
    fn submit_parses_slash_and_empty() {
        let mut line = String::from("/quit");
        match apply_key(&mut line, Key::Enter) {
            EditOutcome::Submitted(Ok(slash::ParsedInput::Command(
                slash::SlashAction::Quit,
                _,
            ))) => {}
            other => panic!("{other:?}"),
        }
        let mut empty = String::from("   ");
        match apply_key(&mut empty, Key::Enter) {
            EditOutcome::Submitted(Ok(slash::ParsedInput::Empty)) => {}
            other => panic!("{other:?}"),
        }
    }
}
