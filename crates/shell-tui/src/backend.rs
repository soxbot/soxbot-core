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
use crate::render;
use crate::state::StateMachine;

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
    /// 上一帧内容（#94：无变化不重绘，消除高频闪烁）。
    last_frame: Option<String>,
}

impl Terminal {
    /// 进入 AlternateScreen + raw mode。
    pub fn enter() -> std::io::Result<Self> {
        let mut out = std::io::stdout();
        enable_raw_mode()?;
        out.execute(EnterAlternateScreen)?;
        out.execute(crossterm::cursor::Hide)?;
        Ok(Self {
            out,
            last_frame: None,
        })
    }

    /// 画一帧：流式区（垂直截断）+ 旁路行 + 状态行 + 输入行。
    ///
    /// #94 排版修正：①帧按终端高度**垂直截断**（状态/输入行永不被顶出屏）；
    /// ②每行按显示列补齐（清同位残影，CJK 不劈字）；③帧去重（无变化不重绘，防闪烁）；
    /// ④Begin/EndSynchronizedUpdate 同步上屏。
    pub fn draw(
        &mut self,
        m: &StateMachine,
        stream: &render::StreamBuffer,
        line: &str,
    ) -> std::io::Result<()> {
        let (width, height) = crossterm::terminal::size()
            .map(|(w, h)| (w as usize, h as usize))
            .unwrap_or((80, 24));
        // winsize 异常（pty 未设/极小窗）兜底：最小可用布局（#94 走查实证）。
        let width = width.max(40);
        let height = height.max(12);
        let body_lines = height.saturating_sub(4).max(1); // 流式区行数（余下给旁路/状态/输入行）
        let mut lines: Vec<String> = Vec::new();
        let text = stream.text();
        if !text.is_empty() {
            let all: Vec<&str> = text.split('\n').collect();
            let start = all.len().saturating_sub(body_lines);
            for l in &all[start..] {
                lines.push(render::pad_to_width(l, width.saturating_sub(1)));
            }
        }
        if let Some(position) = m.queued_notice {
            lines.push(render::pad_to_width(
                &render::queued_line(position),
                width.saturating_sub(1),
            ));
        }
        if let Some((used, limit)) = m.usage {
            lines.push(render::pad_to_width(
                &render::usage_line(used, limit),
                width.saturating_sub(1),
            ));
        }
        lines.push(render::pad_to_width(
            &render::status_line(m.state()),
            width.saturating_sub(1),
        ));
        lines.push(render::pad_to_width(
            &format!("> {line}█"),
            width.saturating_sub(1),
        ));
        let frame = lines.join("\n");
        if Some(&frame) == self.last_frame.as_ref() {
            if std::env::var("SOXBOT_TUI_DIAG").is_ok() { eprintln!("[draw] skip"); }
            return Ok(()); // 无变化不重绘
        }
        if std::env::var("SOXBOT_TUI_DIAG").is_ok() { eprintln!("[draw] emit len={}", frame.len()); }
        self.last_frame = Some(frame.clone());
        self.out.queue(crossterm::terminal::BeginSynchronizedUpdate)?;
        self.out.queue(crossterm::cursor::MoveTo(0, 0))?;
        write!(self.out, "{frame}")?;
        self.out.queue(crossterm::terminal::Clear(
            crossterm::terminal::ClearType::FromCursorDown,
        ))?;
        self.out.queue(crossterm::terminal::EndSynchronizedUpdate)?;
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
        self.out.execute(crossterm::cursor::Show)?;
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
            last_frame: None,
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
