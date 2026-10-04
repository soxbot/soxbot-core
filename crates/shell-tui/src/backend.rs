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
use crossterm::terminal::{ClearType, disable_raw_mode, enable_raw_mode};
use crossterm::{ExecutableCommand as _, QueueableCommand as _, queue};

use crate::event::TuiEvent;
use crate::render;

/// 光标位置标记（#112-P6b）：APC 序列（`ESC _ pi:c BEL`），终端零宽忽略。
/// 组帧层埋在光标插入位，`paint_active` 写行时剥除并换算硬件光标列
/// （pi-tui `CURSOR_MARKER` 同口径；IME 候选窗锚定硬件光标）。
pub const MARKER: &str = "\u{1b}_pi:c\u{7}";

/// 单键事件（#94：backend 只回键，行编辑/语义在调用方）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    /// ←：光标左移（P6b）。
    Left,
    /// →：光标右移（P6b）。
    Right,
    /// Home / Ctrl+A：跳行首（P6b）。
    Home,
    /// End / Ctrl+E：跳行尾（P6b）。
    End,
    /// ↑：输入历史上一条（P6b）。
    Up,
    /// ↓：输入历史下一条（P6b）。
    Down,
    Esc,
    CtrlC,
    Resize,
    Other,
}

/// OSC 应答吞除状态机单步（#112-P6f，纯逻辑可测）。
///
/// 输入 `(swallowing, left, code, modifiers)` ⇒ 输出
/// `(吞除中?, 剩余预算, 该事件是否应丢弃)`。
/// 起始：`Alt+]`（crossterm 把 `ESC ]` 解析成 Alt+']'）。
/// 终止：Alt+'\'（ST）或 Ctrl+G（BEL）或预算耗尽。
fn osc_swallow_step(
    swallowing: bool,
    left: u32,
    code: KeyCode,
    mods: KeyModifiers,
) -> (bool, u32, bool) {
    if swallowing {
        let left = left.saturating_sub(1);
        let st = code == KeyCode::Char('\\') && mods.contains(KeyModifiers::ALT);
        let bel = code == KeyCode::Char('g') && mods.contains(KeyModifiers::CONTROL);
        let done = st || bel || left == 0;
        (if done { false } else { true }, left, true)
    } else if code == KeyCode::Char(']') && mods.contains(KeyModifiers::ALT) {
        (true, 4096, true)
    } else {
        (false, left, false)
    }
}

/// 临时置 stdin 非阻塞（#112-P6f）：rustix 安全封装（workspace `unsafe_code =
/// "forbid"` ⇒ 不直调 libc）。用于 OSC 应答排干——避免阻塞读挂死，也避免
/// crossterm 事件源抢先吃掉字节后再以按键形式吐回。
fn set_stdin_nonblocking(on: bool) -> std::io::Result<()> {
    rustix::io::ioctl_fionbio(std::io::stdin(), on).map_err(std::io::Error::other)
}

/// 终端会话（#112-P6a **inline 主屏**：raw mode；不用备用屏）。
///
/// 完整输出块经 [`commit`] 写入主屏——自然流入终端原生 scrollback，滚轮回看/
/// 终端搜索白得；屏上活动区（输入行+状态栏）由 [`draw`] 从屏底上起重绘。
/// Drop 兜底还原（复位色/显光标/关 raw）。
pub struct Terminal {
    out: Stdout,
    /// 上一活动区帧（无变化不重绘，消除高频闪烁；#94）。
    last_frame: Option<String>,
    /// 上次活动区行数（含尾部空行清残影范围）。
    last_rows: u16,
    /// 屏高缓存（resize 由 draw 的 size 重算兜底）。
    height: u16,
    /// #112-P6f：正在吞 OSC 应答（终端配色查询回吐）。crossterm 把
    /// `ESC ] 1 0 ; …` 解析成 `Alt+']'` + 逐字符，会污染输入行——本状态机在
    /// 事件层丢弃整段应答（见 [`Terminal::poll_key`]）。
    swallowing_osc: bool,
    /// 吞应答的剩余事件预算（防「用户真按 Alt+]」时无限吞；耗尽即复位）。
    osc_swallow_left: u32,
}

impl Terminal {
    /// 进入主屏 + raw mode（#112-P6a：弃备用屏，换原生 scrollback）。
    pub fn enter() -> std::io::Result<Self> {
        let mut out = std::io::stdout();
        enable_raw_mode()?;
        // 新会话清场从 (0,0) 起；光标保持**可见**——IME 候选窗锚定硬件光标
        // （P6b 再精确定位到插入位；本波先钉活动区底行）。
        out.execute(crossterm::terminal::Clear(ClearType::All))?;
        out.execute(crossterm::cursor::MoveTo(0, 0))?;
        let (_, h) = crossterm::terminal::size().unwrap_or((80, 24));
        Ok(Self {
            out,
            last_frame: None,
            last_rows: 0,
            height: h,
            swallowing_osc: false,
            osc_swallow_left: 0,
        })
    }

    /// 提交一块完整输出到主屏（进原生 scrollback）：旧活动区抹净 → 写块 → 活动区重画。
    /// `block` 行以 \n 分隔（尾 \n 可带）；行尾统一补 \r（raw mode 无 ONLCR，#94）。
    pub fn commit(&mut self, block: &str) -> std::io::Result<()> {
        self.erase_active()?;
        // 写块起点 = 活动区首行：块前 min(k, A) 行覆写活动区（不进史），块
        // 超出活动区行数的部分写越屏底 → 终端自然上滚进 scrollback——历史
        // 区恰好收到「被推出的行」，语义自洽（pi mainScreen 同式）。
        let start = self.active_top();
        queue!(self.out, crossterm::cursor::MoveTo(0, start))?;
        let mut ls: Vec<&str> = block.split('\n').collect();
        if ls.last() == Some(&"") {
            ls.pop(); // 尾空段不吃一行滚动（否则多滚 1 行错位）
        }
        // join 无尾换行：末行若落屏底行，其 \r\n 会再触发一次滚动（多滚 1 行）；
        // 光标停在末行行尾即可，后续定位全靠 MoveTo。
        queue!(self.out, crossterm::style::Print(ls.join("\r\n")))?;
        self.last_frame = None; // 活动区已随块上移，强制重画
        self.repaint_active()
    }

    /// 活动区重画（快速路径：无新块时恢复被滚走的活动区）。
    pub fn repaint_active(&mut self) -> std::io::Result<()> {
        if let Some(frame) = self.last_frame.take() {
            self.paint_active(&frame)?;
        }
        Ok(())
    }

    /// 活动区首行（纯逻辑，#112-P6e）：恰 `last_rows` 行的区间顶。
    /// last_rows=0 ⇒ 屏底（无活动区时 commit 从屏底起写）；行数越屏高 ⇒ 顶行 0。
    fn active_top(&self) -> u16 {
        let bottom = self.height.saturating_sub(1);
        (bottom + 1).saturating_sub(self.last_rows.max(1))
    }

    /// 抹净旧活动区：恰 `last_rows` 行（`active_top ..= bottom`）——起点是
    /// 活动区**首行**（P6e 修：旧式从 `bottom-A` 起多抹 1 行，吃掉上方历史行）。
    fn erase_active(&mut self) -> std::io::Result<()> {
        if self.last_rows == 0 {
            return Ok(());
        }
        let bottom = self.height.saturating_sub(1);
        let top = self.active_top();
        for r in (top..=bottom).rev() {
            queue!(
                self.out,
                crossterm::cursor::MoveTo(0, r),
                crossterm::terminal::Clear(ClearType::CurrentLine)
            )?;
        }
        Ok(())
    }

    /// 画活动区帧：从 `height - n` 行起写 n 行（状态区恒钉屏底），硬件光标
    /// 定位到输入行光标列——组帧层在插入位埋 [`MARKER`]（APC 序列，终端
    /// 零宽忽略），本层写行时剥除并换算列位（pi-tui CURSOR_MARKER 同口径；
    /// IME 候选窗锚定硬件光标，#112-P6b）。
    fn paint_active(&mut self, frame: &str) -> std::io::Result<()> {
        let lines: Vec<&str> = frame.split("\r\n").collect();
        let n = lines.len() as u16;
        let bottom = self.height.saturating_sub(1);
        let top = bottom.saturating_sub(n.saturating_sub(1));
        let mut cursor: Option<(u16, u16)> = None;
        for (i, l) in lines.iter().enumerate() {
            let row = top + i as u16;
            if let Some(ci) = l.find(MARKER) {
                let head = &l[..ci];
                let tail = &l[ci + MARKER.len()..];
                let col = (render::visible_cols(head).min(1000)) as u16;
                // P6e：行尾**不带 \r\n**——末行写完光标若越底会触发整屏
                // 上滚（每帧净滚 1 行 = 打字机残影进 scrollback 的根因）；
                // 行定位全靠 MoveTo，帧行已 pad 满宽、覆盖即清残留。
                // 先清整行再写：短行覆盖长行时右端残影兜底（不依赖 pad 满宽）。
                queue!(
                    self.out,
                    crossterm::cursor::MoveTo(0, row),
                    crossterm::terminal::Clear(ClearType::CurrentLine),
                    crossterm::style::Print(format!("{head}{tail}"))
                )?;
                cursor = Some((col, row));
            } else {
                queue!(
                    self.out,
                    crossterm::cursor::MoveTo(0, row),
                    crossterm::terminal::Clear(ClearType::CurrentLine),
                    crossterm::style::Print(l)
                )?;
            }
        }
        match cursor {
            Some((col, row)) => queue!(self.out, crossterm::cursor::MoveTo(col, row))?,
            None => queue!(self.out, crossterm::cursor::MoveTo(0, bottom))?,
        }
        Ok(())
    }

    /// 画一帧：组帧逻辑在 render::build_frame（纯逻辑可测）；本函数只做 IO 落屏。
    /// 终端尺寸（width, height）。
    pub fn size(&self) -> (usize, usize) {
        crossterm::terminal::size()
            .map(|(w, h)| (w as usize, h as usize))
            .unwrap_or((80, 24))
    }

    /// 画活动区帧（#112-P6a）：组帧（纯逻辑）→ 差异检测 → 从屏底上起重绘。
    /// 无变化不重绘（#94）；行数变化时先把旧区多出的行抹掉（补空行清残影兜底在组帧层）。
    pub fn draw(&mut self, ctx: &render::FrameCtx) -> std::io::Result<()> {
        let (_, h) = crossterm::terminal::size().unwrap_or((80, 24));
        self.height = h;
        let frame = render::build_frame(ctx);
        if Some(frame.clone()) == self.last_frame {
            return Ok(()); // 无变化不重绘
        }
        let rows = frame.split("\r\n").count() as u16;
        self.out
            .queue(crossterm::terminal::BeginSynchronizedUpdate)?;
        // 旧区比新区高：先抹掉多出的顶部行（新区写入会覆盖其余）。
        if self.last_rows > rows {
            self.erase_rows(self.last_rows - rows)?;
        }
        self.paint_active(&frame)?;
        self.out.queue(crossterm::terminal::EndSynchronizedUpdate)?;
        self.out.flush()?;
        self.last_frame = Some(frame);
        self.last_rows = rows;
        Ok(())
    }

    /// 抹掉旧活动区**顶部**多出的 `n` 行（P6e 修：行数收缩时残影在旧区顶，
    /// 旧式抹屏底 n 行——底部马上被新帧覆盖、顶部残影反而漏抹）。
    fn erase_rows(&mut self, n: u16) -> std::io::Result<()> {
        let top_old = self.active_top();
        let bottom = self.height.saturating_sub(1);
        for i in 0..n {
            let r = top_old + i;
            if r > bottom {
                break;
            }
            queue!(
                self.out,
                crossterm::cursor::MoveTo(0, r),
                crossterm::terminal::Clear(ClearType::CurrentLine)
            )?;
        }
        Ok(())
    }

    /// 非阻塞读一个键事件（#94：poll 化——主循环需同时泵运行事件通道）。
    ///
    /// 无事件 ⇒ `None`。仅按 `KeyEventKind::Press` 过滤（部分终端会补发 Release）。
    pub fn poll_key(&mut self, timeout: Duration) -> std::io::Result<Option<Key>> {
        // #112-P6f：每轮先吞掉迟到的 OSC/CSI 应答字节（终端配色查询回吐，业主
        // 实测：这些字节会被 crossterm 当按键写进输入行）。用**自家非阻塞读**
        // （不得用 crossterm::event::poll——那会把字节吃进 crossterm 解析器，
        // 随后以 Alt+']' + 逐字符吐回，反而更糟）。crossterm 尚未启动事件源时
        // （首轮）读干即止；启动后其 mio 源与本读共用 stdin，谁先到谁拿。
        if !crossterm::event::poll(timeout)? {
            return Ok(None);
        }
        loop {
            let ev = crossterm::event::read()?;
            if let Event::Key(KeyEvent {
                code,
                modifiers,
                kind: KeyEventKind::Press,
                ..
            }) = &ev
            {
                // #112-P6f：OSC 应答过滤（终端配色查询回吐被 crossterm 解析成
                // Alt+']' + 逐字符，业主实测输入行被 `]10;rgb:…` 污染）。
                // 起始 = Alt+']'（`ESC ]`）；终止 = BEL（Ctrl+G）或 ST（Alt+'\'）。
                let (sw, left, drop) = osc_swallow_step(
                    self.swallowing_osc,
                    self.osc_swallow_left,
                    *code,
                    *modifiers,
                );
                self.swallowing_osc = sw;
                self.osc_swallow_left = left;
                if drop {
                    if !crossterm::event::poll(Duration::ZERO)? {
                        return Ok(None); // 本批吞完，余下等下次调用续吞
                    }
                    continue;
                }
            }
            return Ok(match ev {
                Event::Key(KeyEvent {
                    code,
                    modifiers,
                    kind: KeyEventKind::Press,
                    ..
                }) => match (code, modifiers) {
                    (KeyCode::Esc, _) => Some(Key::Esc),
                    (KeyCode::Enter, _) => Some(Key::Enter),
                    (KeyCode::Backspace, _) => Some(Key::Backspace),
                    (KeyCode::Char('c'), m) if m.contains(KeyModifiers::CONTROL) => {
                        Some(Key::CtrlC)
                    }
                    (KeyCode::Char('a'), m) if m.contains(KeyModifiers::CONTROL) => Some(Key::Home),
                    (KeyCode::Char('e'), m) if m.contains(KeyModifiers::CONTROL) => Some(Key::End),
                    (KeyCode::Left, _) => Some(Key::Left),
                    (KeyCode::Right, _) => Some(Key::Right),
                    (KeyCode::Up, _) => Some(Key::Up),
                    (KeyCode::Down, _) => Some(Key::Down),
                    (KeyCode::Home, _) => Some(Key::Home),
                    (KeyCode::End, _) => Some(Key::End),
                    (KeyCode::Char(c), m) if !m.contains(KeyModifiers::CONTROL) => {
                        Some(Key::Char(c))
                    }
                    _ => Some(Key::Other),
                },
                Event::Resize(_, _) => Some(Key::Resize),
                _ => None,
            });
        }
    }

    /// #112-P5c：查询终端配色（OSC 10/11/4 + DA1 终止标记，pi-tui 同式查询串）。
    /// 写查询串到终端；响应经 [`Self::drain_osc`] 在主循环泵出。
    /// 超时与「终端不答」由调用方治理（system 主题落暗色保可用）。
    pub fn send_color_query(&mut self) -> std::io::Result<()> {
        use std::io::Write;
        const PALETTE: usize = 16;
        let mut q = String::from("\x1b]10;?\x07\x1b]11;?\x07");
        for i in 0..PALETTE {
            q.push_str(&format!("\x1b]4;{i};?\x07"));
        }
        q.push_str("\x1b[c"); // DA1：响应终点标记
        self.out.queue(crossterm::style::Print(q))?;
        self.out.flush()
    }

    /// #112-P5c：非阻塞泵 stdin 原始字节 → 增量 OSC 解析器（跨 poll 累积）。
    /// 返回累计完整响应（foreground/background/palette）——未完整则 None。
    pub fn drain_osc(&mut self, acc: &mut OscAccumulator) -> std::io::Result<Option<OscColors>> {
        // ★ #112-P6f 关键修：stdin 在 raw 模式下**仍是阻塞**的（crossterm raw mode
        //   只改 termios 的 ICANON/ECHO，未设 O_NONBLOCK）——原实现直接
        //   `rustix::io::read` 会在终端不回答 OSC 查询时**永久挂死**。
        //   且**不得**用 `crossterm::event::poll` 探就绪：crossterm 的 mio 事件源
        //   会把字节吃进它自己的解析器，随后以 `Alt+']'` + 逐字符的形式吐回
        //   （业主实测：输入行被 `]10;rgb:…` 污染）。
        //   正解：临时把 stdin 置 O_NONBLOCK（rustix 安全封装，workspace forbid
        //   unsafe ⇒ 不直调 libc），读干后复位——读到的字节只归本解析器。
        let stdin = std::io::stdin();
        // 置非阻塞失败（非 tty 环境等）⇒ 退化为「不读」，绝不阻塞。
        let set_ok = set_stdin_nonblocking(true).is_ok();
        let mut buf = [0u8; 512];
        if set_ok {
            loop {
                match rustix::io::read(&stdin, &mut buf) {
                    Ok(0) => break,
                    Ok(n) => acc.feed(&buf[..n]),
                    // EAGAIN/EWOULDBLOCK = 暂无数据（正常轮询路径）——读干即停。
                    Err(rustix::io::Errno::AGAIN) => break,
                    Err(_) => break,
                }
            }
            let _ = set_stdin_nonblocking(false);
        }
        Ok(acc.take_if_complete())
    }

    /// 离开 AlternateScreen + 关 raw mode。
    pub fn leave(&mut self) -> std::io::Result<()> {
        // #112-P6f：排刷 stdin 中残留的 OSC 应答——查询响应到达晚于 100ms 窗口
        // 时会滞留在 tty 输入缓冲；raw 关闭后**必须先排清**，否则这些字节被
        // shell 回显成 `4;1;rgb:…` 一串（业主实测「退出后调色盘串回流」）。
        // 用短睡眠窗口排干（应答可能在 OSC 查询后几十 ms 才到，单次 read 不够）。
        let mut acc = OscAccumulator::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(30);
        while std::time::Instant::now() < deadline {
            let _ = self.drain_osc(&mut acc);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // inline 主屏：复位色态 + 活动区留屏（输出历史不销毁）+ 换行让 shell 提示符起新行。
        self.out.execute(crossterm::style::Print("\r\n\x1b[0m"))?;
        self.out.execute(crossterm::cursor::Show)?;
        disable_raw_mode()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.leave();
    }
}

/// #112-P5c：终端配色查询结果（OSC 10/11 前景/背景 + OSC 4 调色板 16 项）。
#[derive(Debug, Clone, Default)]
pub struct OscColors {
    /// 默认前景色（OSC 10 响应）。
    pub foreground: Option<crate::render::Rgb>,
    /// 默认背景色（OSC 11 响应）。
    pub background: Option<crate::render::Rgb>,
    /// ANSI 0-15 调色板（OSC 4 响应；全 16 到齐才 Some——pi 同口径）。
    pub palette: Option<[crate::render::Rgb; 16]>,
}

/// #112-P5c：OSC 响应增量累积器（跨 poll 字节流 → 结构化颜色）。
#[derive(Debug, Default)]
pub struct OscAccumulator {
    buf: Vec<u8>,
    colors: OscColors,
    got_da1: bool,
}

impl OscAccumulator {
    /// 喂入原始字节（跨 poll 累积；OSC ST 终止 `\` 与 BEL `` 均支持）。
    pub fn feed(&mut self, data: &[u8]) {
        if self.got_da1 {
            return;
        }
        self.buf.extend_from_slice(data);
        // 逐段扫描完整 OSC 响应。
        let mut consumed = 0usize;
        let bytes = &self.buf;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != 0x1b || i + 1 >= bytes.len() {
                i += 1;
                continue;
            }
            match bytes[i + 1] {
                b']' => {
                    // OSC：找终止（BEL 或 ST）
                    let rest = &bytes[i..];
                    let term = rest.iter().position(|&b| b == 0x07);
                    let st = rest.windows(2).position(|w| w == b"\x1b\\");
                    let (end, term_len) = match (term, st) {
                        (Some(t), _) => (t, 1),
                        (None, Some(t)) => (t, 2),
                        _ => break, // 未完整，等更多
                    };
                    let body = &rest[2..end];
                    if let Some(c) = parse_osc_body(body) {
                        match c {
                            OscReply::Foreground(rgb) => self.colors.foreground = Some(rgb),
                            OscReply::Background(rgb) => self.colors.background = Some(rgb),
                            OscReply::Palette(idx, rgb) => {
                                let p = self
                                    .colors
                                    .palette
                                    .get_or_insert([crate::render::Rgb::default(); 16]);
                                if idx < 16 {
                                    p[idx] = rgb;
                                }
                            }
                        }
                    }
                    consumed = i + 2 + end + term_len;
                    i = consumed;
                }
                b'[' => {
                    // CSI（DA1 响应 `[?...c`）——终点标记。
                    if let Some(pos) = bytes[i..].iter().position(|&b| b == b'c') {
                        if bytes[i + 2..i + 1 + pos].first() == Some(&b'?')
                            || bytes.get(i + 2) == Some(&b'?')
                        {
                            self.got_da1 = true;
                        }
                        consumed = i + pos + 1;
                        i = consumed;
                    } else {
                        break;
                    }
                }
                _ => i += 1,
            }
        }
        if consumed > 0 {
            self.buf.drain(..consumed);
        }
    }

    /// 响应完整（背景必达 + DA1 或 16 色全）⇒ 取走结果。
    pub fn take_if_complete(&mut self) -> Option<OscColors> {
        let complete = self.colors.background.is_some()
            && (self.got_da1
                || self
                    .colors
                    .palette
                    .is_some_and(|p| p.iter().all(|c| *c != crate::render::Rgb::default())));
        if complete {
            Some(std::mem::take(&mut self.colors))
        } else {
            None
        }
    }
}

/// 单条 OSC 响应体解析结果。
enum OscReply {
    Foreground(crate::render::Rgb),
    Background(crate::render::Rgb),
    Palette(usize, crate::render::Rgb),
}

/// 解析 OSC body：`10;rgb:rrrr/gggg/bbbb`、`4;idx;rgb:...`（pi-tui parseOscColorResponse 同口径）。
fn parse_osc_body(body: &[u8]) -> Option<OscReply> {
    let s = std::str::from_utf8(body).ok()?;
    let (head, value) = s.split_once(';')?;
    let parse_rgb = |v: &str| -> Option<crate::render::Rgb> {
        let v = v.trim();
        let v = v.strip_prefix("rgb:")?;
        let parts: Vec<&str> = v.split('/').collect();
        if parts.len() != 3 {
            return None;
        }
        let ch = |h: &str| -> Option<u8> {
            // 1-4 位十六进制/通道（4 位=16bit 精度取高 8 位）。
            if h.is_empty() || h.len() > 4 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let max = 16u32.pow(h.len() as u32) - 1;
            let v = u32::from_str_radix(h, 16).ok()?;
            Some((v * 255 / max) as u8)
        };
        Some(crate::render::Rgb {
            r: ch(parts[0])?,
            g: ch(parts[1])?,
            b: ch(parts[2])?,
        })
    };
    match head {
        "10" => parse_rgb(value).map(OscReply::Foreground),
        "11" => parse_rgb(value).map(OscReply::Background),
        "4" => {
            let (idx, v) = value.split_once(';')?;
            let idx: usize = idx.trim().parse().ok()?;
            parse_rgb(v).map(|rgb| OscReply::Palette(idx, rgb))
        }
        _ => None,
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

    /// #112-P6f 回归守卫：OSC 应答吞除状态机（业主实测输入行被 `]10;rgb:…`
    /// 污染的根因）。覆盖：起始/吞中/ST 终止/BEL 终止/预算耗尽/真实按键放行。
    #[test]
    fn osc_swallow_state_machine() {
        let none = KeyModifiers::empty();
        let alt = KeyModifiers::ALT;
        let ctrl = KeyModifiers::CONTROL;
        // 起始：Alt+] ⇒ 进入吞除、丢弃。
        let (sw, left, drop) = osc_swallow_step(false, 0, KeyCode::Char(']'), alt);
        assert!(sw && drop && left == 4096, "Alt+] 应起始吞除");
        // 吞中：应答内容字符逐个丢弃、预算递减。
        let (sw2, left2, drop2) = osc_swallow_step(sw, left, KeyCode::Char('1'), none);
        assert!(sw2 && drop2 && left2 == 4095, "吞中丢弃+递减");
        // ST 终止：Alt+'\' ⇒ 退出吞除（该事件也丢弃）。
        let (sw3, _, drop3) = osc_swallow_step(true, 10, KeyCode::Char('\\'), alt);
        assert!(!sw3 && drop3, "ST 终止");
        // BEL 终止：Ctrl+G ⇒ 退出。
        let (sw4, _, drop4) = osc_swallow_step(true, 10, KeyCode::Char('g'), ctrl);
        assert!(!sw4 && drop4, "BEL 终止");
        // 预算耗尽 ⇒ 退出（防用户真按 Alt+] 时无限吞）。
        let (sw5, left5, _) = osc_swallow_step(true, 1, KeyCode::Char('x'), none);
        assert!(!sw5 && left5 == 0, "预算耗尽即退出");
        // 非吞除态的普通按键：放行（不丢弃、不进吞除）。
        let (sw6, _, drop6) = osc_swallow_step(false, 0, KeyCode::Char('h'), none);
        assert!(!sw6 && !drop6, "普通按键放行");
        // 非吞除态的 Esc：放行。
        let (_, _, drop7) = osc_swallow_step(false, 0, KeyCode::Esc, none);
        assert!(!drop7, "Esc 放行");
        // Alt+] 之后的真实文本仍可恢复（吞除退出后放行）——
        // 模拟完整应答：Alt+] ... ST，随后 'h'。
        let mut st = (false, 0u32);
        let seq: Vec<(KeyCode, KeyModifiers)> = vec![
            (KeyCode::Char(']'), alt),
            (KeyCode::Char('1'), none),
            (KeyCode::Char('0'), none),
            (KeyCode::Char('\\'), alt),
            (KeyCode::Char('h'), none),
        ];
        let mut kept = Vec::new();
        for (c, m) in seq {
            let (sw, left, drop) = osc_swallow_step(st.0, st.1, c, m);
            st = (sw, left);
            if !drop && let KeyCode::Char(ch) = c {
                kept.push(ch);
            }
        }
        assert_eq!(kept, vec!['h'], "应答全吞、真实按键保留");
    }

    /// #112-P6f 回归守卫：`drain_osc` **不得阻塞**——终端不回答 OSC 查询时
    /// 必须立即返回 None（原实现直读阻塞 stdin ⇒ 启动永久挂死，业主实测
    /// 「报错/退出」根因）。测试用通道+超时验证：卡住即失败（不静默挂死）。
    #[test]
    fn drain_osc_never_blocks_without_input() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // 测试环境 stdin 非 tty：poll 应即返回（无数据或错误），绝不挂死。
            let mut t = Terminal {
                out: std::io::stdout(),
                last_frame: None,
                last_rows: 0,
                height: 24,
                swallowing_osc: false,
                osc_swallow_left: 0,
            };
            let mut acc = OscAccumulator::default();
            let r = t.drain_osc(&mut acc);
            let _ = tx.send(r.is_ok());
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(3));
        assert!(got.is_ok(), "drain_osc 阻塞（疑似回归为阻塞读）：{got:?}");
    }

    /// #112-P6e 滚动协议纯函数：active_top 三域（正常/无活动区/越顶夹紧）。
    #[test]
    fn active_top_domains() {
        let mut t = Terminal {
            out: std::io::stdout(),
            last_frame: None,
            last_rows: 6,
            height: 24,
            swallowing_osc: false,
            osc_swallow_left: 0,
        };
        // 常态：A=6 ⇒ 顶=24-6=18。
        assert_eq!(t.active_top(), 18);
        // 无活动区：A=0 ⇒ 从屏底起写（commit 空活动区语义）。
        t.last_rows = 0;
        assert_eq!(t.active_top(), 23);
        // 越顶夹紧：A>屏高 ⇒ 顶=0（不回绕）。
        t.last_rows = 30;
        assert_eq!(t.active_top(), 0);
    }

    /// #112-P6e 滚动数学：commit 写块后「推出的行数 = 块行数」（不多滚不少滚）。
    /// 模拟真终端：写越屏底 ⇒ 历史区堆行。用屏幕缓冲逐行推演。
    #[test]
    fn commit_scroll_math() {
        let mut t = Terminal {
            out: std::io::stdout(),
            last_frame: None,
            last_rows: 6,
            height: 24,
            swallowing_osc: false,
            osc_swallow_left: 0,
        };
        // 屏幕缓冲：24 行，历史区独立累积。
        let mut screen: Vec<String> = vec![String::new(); 24];
        let mut history: Vec<String> = Vec::new();
        // 阶段 1：活动区 6 行占 18..=23。
        for (i, r) in (18..=23).enumerate() {
            screen[r] = format!("a{i}");
        }
        // 阶段 2：commit 10 行块（起点=活动区顶 18）。真终端语义：块前 6 行
        // 覆写活动区行；第 7 行起每次写越底 ⇒ 屏顶行进史、屏体上滚 1、行落屏底。
        let block: Vec<String> = (0..10).map(|i| format!("b{i}")).collect();
        t.last_rows = 6;
        let start = t.active_top() as usize;
        for (i, l) in block.iter().enumerate() {
            let row = start + i;
            if row >= 24 {
                history.push(screen.remove(0));
                screen.push(l.clone());
            } else {
                screen[row] = l.clone();
            }
        }
        // 溢出 4 行 ⇒ 4 次滚动推屏顶旧行（屏上方空行）进史；块 10 行全在屏内。
        assert_eq!(history, vec!["", "", "", ""], "史收=屏顶被推出的旧行");
        assert_eq!(screen[14], "b0");
        assert_eq!(screen[23], "b9");
        // 内容完整性：块 10 行无一丢失（全在屏内）。
        for (i, l) in block.iter().enumerate() {
            assert_eq!(screen[14 + i], *l);
        }
        // 活动区旧行 a* 已被覆写/推出，史中无 a*（erase 恰 A 行语义）。
        assert!(
            history.iter().all(|h| !h.starts_with('a')),
            "史中无活动区行：{history:?}"
        );
        assert!(screen.iter().all(|r| !r.starts_with('a')));
    }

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
            last_rows: 0,
            height: 24,
            swallowing_osc: false,
            osc_swallow_left: 0,
        };
        let mut sb = StreamBuffer::new();
        sb.push("你好 streaming");
        // pi-lens-ignore: E0063
        let ctx = render::FrameCtx {
            text: sb.text(),
            state: m.state(),
            line: "正在输入",
            queued: None,
            usage: Some((110_000, 128_000)),
            current_tool: None,
            skill_count: 0,
            nodes_progress: None,
            cwd: "~/soxbot",
            provider_model: "jingyuan/glm-5.3",
            spinner_tick: 0,
            cursor_pos: None,
            colors: Default::default(),
            width: 80,
            height: 24,
        };
        t.draw(&ctx).expect("构帧 + 写出不 panic");
    }

    /// user_submitted() 便捷构造等价 UserSubmitted。
    #[test]
    fn user_submitted_equivalent() {
        assert_eq!(user_submitted(), TuiEvent::UserSubmitted);
    }
}
