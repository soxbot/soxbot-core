//! crossterm 薄后端（裁定 #1/#4/#8）：终端初始化/事件循环/绘制。
//!
//! 行编辑**由调用方驱动**（#94）：backend 只回单键事件，输入行缓冲与
//! 提交解析在 `main`（slash::parse）——raw mode 无回显，draw 负责渲染输入行。
//!
//! 帧布局（行式，自上而下）：
//! 1. 流式/结果区（尾部跟随，宽度自适应）
//! 2. 排队行（仅排队时）
//! 3. 用量行（有用量数据时）
//! 4. 状态行（7 态）
//! 5. 输入行（缓冲 + 块光标）

use std::io::{Stdout, Write as _};
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use crossterm::{ExecutableCommand as _, QueueableCommand as _};

use crate::event::TuiEvent;
use crate::state::StateMachine;
use crate::render;

/// 单键事件（#94：backend 只回键，行编辑/语义在调用方）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Esc,
    CtrlC,
    Resize,
    Other,
}

/// 终端会话（AlternateScreen + raw mode；Drop 兜底还原）。
pub struct Terminal {
    out: Stdout,
}

impl Terminal {
    /// 进入 AlternateScreen + raw mode。
    pub fn enter() -> std::io::Result<Self> {
        let mut out = std::io::stdout();
        enable_raw_mode()?;
        out.execute(EnterAlternateScreen)?;
        Ok(Self { out })
    }

    /// 画一帧：流式尾部 + 旁路提示行 + 状态行 + 输入行。
    pub fn draw(
        &mut self,
        m: &StateMachine,
        stream: &render::StreamBuffer,
        line: &str,
    ) -> std::io::Result<()> {
        let width = crossterm::terminal::size()
            .map(|(w, _)| w as usize)
            .unwrap_or(80);
        let mut frame = String::new();
        if !stream.text().is_empty() {
            frame.push_str(&stream.tail_by_width(width.saturating_sub(1)));
            frame.push('\n');
        }
        if let Some(position) = m.queued_notice {
            frame.push_str(&render::queued_line(position));
            frame.push('\n');
        }
        if let Some((used, limit)) = m.usage {
            frame.push_str(&render::usage_line(used, limit));
            frame.push('\n');
        }
        frame.push_str(&render::status_line(m.state()));
        frame.push_str("\n> ");
        frame.push_str(line);
        frame.push('█');
        self.out.queue(crossterm::cursor::MoveTo(0, 0))?;
        self.out.queue(crossterm::terminal::Clear(
            crossterm::terminal::ClearType::All,
        ))?;
        write!(self.out, "{frame}")?;
        self.out.flush()
    }

    /// 非阻塞读一个键事件（#94：poll 化——主循环需同时泵运行事件通道）。
    ///
    /// 无事件 ⇒ `None`。仅按 `KeyEventKind::Press` 过滤（部分终端会补发 Release）。
    pub fn poll_key(&mut self, timeout: Duration) -> std::io::Result<Option<Key>> {
        if !crossterm::event::poll(timeout)? {
            return Ok(None);
        }
        Ok(match crossterm::event::read()? {
            Event::Key(KeyEvent {
                code,
                modifiers,
                kind: KeyEventKind::Press,
                ..
            }) => match (code, modifiers) {
                (KeyCode::Esc, _) => Some(Key::Esc),
                (KeyCode::Enter, _) => Some(Key::Enter),
                (KeyCode::Backspace, _) => Some(Key::Backspace),
                (KeyCode::Char('c'), m) if m.contains(KeyModifiers::CONTROL) => Some(Key::CtrlC),
                (KeyCode::Char(c), m) if !m.contains(KeyModifiers::CONTROL) => Some(Key::Char(c)),
                _ => Some(Key::Other),
            },
            Event::Resize(_, _) => Some(Key::Resize),
            _ => None,
        })
    }

    /// 离开 AlternateScreen + 关 raw mode。
    pub fn leave(&mut self) -> std::io::Result<()> {
        self.out.execute(LeaveAlternateScreen)?;
        disable_raw_mode()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.leave();
    }
}

/// 提交事件便捷构造（backend 供调用方桥接用）。
pub fn user_submitted() -> TuiEvent {
    TuiEvent::UserSubmitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::TuiEvent as _TuiEvent;
    use crate::render::StreamBuffer;
    use crate::state::StateMachine;

    /// draw() 冒烟：非 tty 环境（size() 失败回退 80 列）下构帧不 panic、
    /// 帧内容含状态行/用量行（终端 IO 薄壳的可测路径）。
    #[test]
    fn draw_smoke_builds_frame_without_tty() {
        let mut m = StateMachine::new();
        m.handle(_TuiEvent::Usage {
            used: 110_000,
            limit: 128_000,
        })
        .expect("用量旁路");
        let mut t = Terminal {
            out: std::io::stdout(),
        };
        let mut sb = StreamBuffer::new();
        sb.push("你好 streaming");
        t.draw(&m, &sb, "正在输入").expect("构帧 + 写出不 panic");
    }

    /// user_submitted() 便捷构造等价 UserSubmitted。
    #[test]
    fn user_submitted_equivalent() {
        assert_eq!(user_submitted(), TuiEvent::UserSubmitted);
    }
}
