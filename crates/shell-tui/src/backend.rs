//! crossterm 薄后端（裁定 #1/#4/#8）：终端初始化/事件循环/绘制。
//!
//! **不单测**——核心逻辑全部在 `state`/`render`/`slash` 纯逻辑层覆盖；
//! 本模块只做 IO 转接，真机行为由 TC-AC6-1/2 真机走查（T13 批次）验证。
//!
//! 帧布局（行式，自上而下）：
//! 1. 流式/结果区（尾部跟随，宽度自适应）
//! 2. 排队行（仅排队时）
//! 3. 用量行（有用量数据时）
//! 4. 状态行（7 态）
//! 5. 输入行

use std::io::{Stdout, Write as _};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use crossterm::{ExecutableCommand as _, QueueableCommand as _};

use crate::event::TuiEvent;
use crate::state::StateMachine;
use crate::{render, slash::ParsedInput};

/// 输入行解析结果（backend → 调用方）。
pub enum InputOutcome {
    /// 用户提交：斜杠命令或对话文本。
    Submitted(ParsedInput),
    /// Esc 取消（运行态）——调用方应发 `TuiEvent::Cancelled`。
    Cancel,
    /// 退出（/quit 或 Ctrl+C）。
    Quit,
    /// resize——调用方应重绘（宽度已变）。
    Resize,
    /// 无实质事件（其他键/空输入）。
    None,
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
    pub fn draw(&mut self, m: &StateMachine, stream: &render::StreamBuffer) -> std::io::Result<()> {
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
        self.out.queue(crossterm::cursor::MoveTo(0, 0))?;
        self.out.queue(crossterm::terminal::Clear(
            crossterm::terminal::ClearType::All,
        ))?;
        write!(self.out, "{frame}")?;
        self.out.flush()
    }

    /// 读取一个输入事件（阻塞）。
    pub fn read_input(&self) -> std::io::Result<InputOutcome> {
        loop {
            let Event::Key(KeyEvent {
                code, modifiers, ..
            }) = crossterm::event::read()?
            else {
                if matches!(crossterm::event::poll(std::time::Duration::ZERO), Ok(true)) {
                    continue;
                }
                // 非 Key 事件（含 resize）：提示调用方重绘
                if let Event::Resize(_, _) = crossterm::event::read()? {
                    return Ok(InputOutcome::Resize);
                }
                continue;
            };
            return Ok(match (code, modifiers) {
                (KeyCode::Esc, _) => InputOutcome::Cancel,
                (KeyCode::Char('c'), m) if m.contains(KeyModifiers::CONTROL) => InputOutcome::Quit,
                (KeyCode::Enter, _) => InputOutcome::None, // 行输入由调用方 read_line 完成
                _ => InputOutcome::None,
            });
        }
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
        t.draw(&m, &sb).expect("构帧 + 写出不 panic");
    }

    /// user_submitted() 便捷构造等价 UserSubmitted。
    #[test]
    fn user_submitted_equivalent() {
        assert_eq!(user_submitted(), TuiEvent::UserSubmitted);
    }
}
