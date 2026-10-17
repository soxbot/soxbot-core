//! 备用屏 + 同步输出 + 退出转写（#142 DOC-1）。
//!
//! 自绘文档模型要求「整屏是我画的」：进备用屏（`?1049h`）→ 每帧**整屏重绘**
//! （同步输出 `?2026h/l` 包裹 ⇒ 无闪烁）→ 退出时把 transcript **逐行 dump 回主屏**
//! （pi `afterTerminalStop({preserveScreen:false})` 同款）⇒ 终端原生搜索/复制/回看
//! 在退出后照常可用（这正是 #112-P6a 当初「怕丢 scrollback」的正面解）。
//!
//! 全部走 `&mut impl Write` ⇒ 可用 `Vec<u8>` sink 做**字节级**断言（不依赖真终端）。

use std::io::{self, Write};

/// 进备用屏（`DECSET 1049`）。
pub const ENTER_ALT_SCREEN: &str = "\x1b[?1049h";
/// 退备用屏（恢复主屏内容）。
pub const EXIT_ALT_SCREEN: &str = "\x1b[?1049l";
/// 禁自动换行（`DECRST 7`）：自绘模型下换行由我们决定，终端不得替我们折行。
pub const DISABLE_AUTOWRAP: &str = "\x1b[?7l";
/// 恢复自动换行。
pub const ENABLE_AUTOWRAP: &str = "\x1b[?7h";
/// 同步输出开始（`DECSET 2026`）：整帧原子呈现，消闪烁。
pub const BEGIN_SYNCHRONIZED_OUTPUT: &str = "\x1b[?2026h";
/// 同步输出结束。
pub const END_SYNCHRONIZED_OUTPUT: &str = "\x1b[?2026l";
/// 清屏 + 归位。
pub const CLEAR_ALL_HOME: &str = "\x1b[2J\x1b[H";
/// 复位属性（退屏前必发，避免把色态漏给 shell）。
pub const RESET_ATTRS: &str = "\x1b[0m";

/// 鼠标上报（**按键 + 拖动**；**不含** any-motion `1003`）。
///
/// tmux / Zellij / screen 下必须用这一档：它们的多路复用层对 `1003` 运动上报处理不一致
/// （pi 同款分流）。
pub const ENABLE_BUTTON_MOTION_MOUSE: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1004h\x1b[?1006h";
/// 鼠标上报（**含** any-motion `1003`）：非多路复用环境，用于 hover / 滚动条拖拽。
pub const ENABLE_ALL_MOTION_MOUSE: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1004h\x1b[?1006h";
/// 关鼠标上报（逐项逆序关闭，pi 同款）。
pub const DISABLE_MOUSE: &str = "\x1b[?1006l\x1b[?1004l\x1b[?1003l\x1b[?1002l\x1b[?1000l";
/// 隐藏光标序列（DECTCEM 关闭）。
///
/// **当前不使用**：本项目靠硬件光标做 IME 候选窗锚点（`frame_input_cursor`
/// 每帧 `MoveTo` 定位），进屏时隐藏光标会导致输入框无可见光标。保留常量仅供
/// 退出时 `cursor::Show` 的对称语义参考。
pub const HIDE_CURSOR: &str = "\x1b[?25l";

/// 按环境挑鼠标上报序列（pi 同款判定）。
///
/// 多路复用（`TMUX`/`ZELLIJ`/`STY` 环境变量，或 `TERM` 以 `tmux`/`screen` 开头）
/// ⇒ 去掉 `1003` 运动上报；否则用全量档。
#[must_use]
pub fn mouse_tracking_sequence(term: &str, tmux: bool, zellij: bool, sty: bool) -> &'static str {
    if tmux || zellij || sty || term.starts_with("tmux") || term.starts_with("screen") {
        ENABLE_BUTTON_MOTION_MOUSE
    } else {
        ENABLE_ALL_MOTION_MOUSE
    }
}

/// 进备用屏：进屏 + 禁自动换行 + （可选）鼠标上报 + 清屏归位。
///
/// 顺序照 pi：`?1049h` → `?7l` → 鼠标上报 → `2J`/`H`。
/// **不隐藏光标**——本项目靠硬件光标做 IME 锚点（`frame_input_cursor` 每帧
/// `MoveTo` 定位到输入框），隐藏后输入框无可见光标。退出时 `leave()` 仍发
/// `cursor::Show` 作为安全兜底（幂等）。
pub fn enter_alt_screen<W: Write>(out: &mut W, mouse: Option<&str>) -> io::Result<()> {
    write!(
        out,
        "{ENTER_ALT_SCREEN}{DISABLE_AUTOWRAP}{}{CLEAR_ALL_HOME}",
        mouse.unwrap_or("")
    )?;
    out.flush()
}

/// 退备用屏：复位属性 + 关鼠标上报 + 恢复自动换行 + 退屏。
///
/// **顺序即语义**：先关鼠标上报再恢复自动换行（pi 同款），否则退屏后终端可能继续吐
/// 鼠标序列污染 shell 输入。
pub fn exit_alt_screen<W: Write>(out: &mut W, mouse_enabled: bool) -> io::Result<()> {
    write!(
        out,
        "{RESET_ATTRS}{}{ENABLE_AUTOWRAP}{EXIT_ALT_SCREEN}",
        if mouse_enabled { DISABLE_MOUSE } else { "" }
    )?;
    out.flush()
}

/// 剥掉呈现层内部标记（落屏/转写前必须清洗，否则转义/控制字符会漏到终端）。
///
/// 处理：APC 标记（`ESC _ … BEL`，IME 光标锚点）、块标记 `\u{1}`（色条）、
/// 工具块标记 `\u{2}`。**保留 SGR**（颜色是呈现的一部分；`NO_COLOR` 下上游
/// 本就不产出 SGR）。
#[must_use]
pub fn strip_marks(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let bytes: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        // APC：ESC _ … BEL
        if c == '\u{1b}' && bytes.get(i + 1) == Some(&'_') {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j] != '\u{7}' {
                j += 1;
            }
            i = (j + 1).min(bytes.len());
            continue;
        }
        if c == '\u{1}' || c == '\u{2}' {
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 差分整屏绘制：`prev` = 上一帧（`None` = 首帧 ⇒ 全画）。
///
/// 逐行比较，**只写变化行**（`MoveTo(row,1)` + 清行 + 内容）；旧帧更长的多余行
/// 一并清掉；最后按 `cursor`（0 基 `(col, row)`）定位硬件光标（IME 锚定）。
/// 整段包在同步输出里 ⇒ 屏上不可能出现「画一半」的中间态。
pub fn paint_frame<W: Write>(
    out: &mut W,
    prev: Option<&[String]>,
    next: &[String],
    cursor: Option<(usize, usize)>,
) -> io::Result<()> {
    write!(out, "{BEGIN_SYNCHRONIZED_OUTPUT}")?;
    let shape_changed = prev.is_none_or(|p| p.len() != next.len());
    for (row, line) in next.iter().enumerate() {
        let unchanged = !shape_changed && prev.and_then(|p| p.get(row)) == Some(line);
        if unchanged {
            continue;
        }
        // 行定位用 1 基 CSI：`ESC[{row+1};1H`；`ESC[2K` 清整行（消右端残影）。
        write!(out, "\x1b[{};1H\x1b[2K{line}", row + 1)?;
    }
    if let Some(p) = prev {
        for row in next.len()..p.len() {
            write!(out, "\x1b[{};1H\x1b[2K", row + 1)?;
        }
    }
    if let Some((col, row)) = cursor {
        write!(out, "\x1b[{};{}H", row + 1, col + 1)?;
    }
    write!(out, "{END_SYNCHRONIZED_OUTPUT}")?;
    out.flush()
}

/// pi `MAX_OSC52_ENCODED_LENGTH`：**编码后**超过此长度 ⇒ 拒绝（不截断）。
pub const MAX_OSC52_ENCODED_LENGTH: usize = 100_000;

/// pi `emitOsc52`：`ESC]52;c;{base64}BEL`；编码后 > [`MAX_OSC52_ENCODED_LENGTH`] ⇒ `None`（拒绝）。
///
/// 说明：pi 在本机还优先用原生剪贴板（`pbcopy`/`xclip`/`wl-copy`，见 ADR-024 **D-43**），
/// 本仓只发 OSC 52（终端若支持则由终端转发到系统剪贴板）。
#[must_use]
pub fn osc52(text: &str) -> Option<String> {
    let enc = base64(text.as_bytes());
    if enc.len() > MAX_OSC52_ENCODED_LENGTH {
        return None;
    }
    Some(format!("\u{1b}]52;c;{enc}\u{7}"))
}

/// 标准 base64（含 padding）——**零新增依赖**（只用于 OSC 52）。
#[must_use]
pub fn base64(data: &[u8]) -> String {
    const AL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(AL[(n >> 18) as usize & 63] as char);
        out.push(AL[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            AL[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            AL[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// 退出转写（照 pi `afterTerminalStop`）：逐行 `\r\n` + `\r ESC[2K` + 行内容，
/// 末尾补 `\r\n` ⇒ 光标留在新行，shell 提示符干净起行。
///
/// 超过 `max_rows` 只 dump**尾部** `max_rows` 行，并在最前打一行 `notice`
/// （例：「… 前 N 行未打印（见 <journal 路径>）」）——`notice` 仅在**发生截断**时打印。
/// 返回实际 dump 的行数。
pub fn dump_transcript<W: Write>(
    out: &mut W,
    lines: &[String],
    max_rows: usize,
    notice: Option<&str>,
) -> io::Result<usize> {
    let max_rows = max_rows.max(1);
    let start = lines.len().saturating_sub(max_rows);
    if start > 0
        && let Some(n) = notice
    {
        write!(out, "\r\n\r\x1b[2K{n}")?;
    }
    for line in &lines[start..] {
        write!(out, "\r\n\r\x1b[2K{}", strip_marks(line))?;
    }
    write!(out, "\r\n")?;
    out.flush()?;
    Ok(lines.len() - start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink() -> Vec<u8> {
        Vec::new()
    }

    fn s(v: &[u8]) -> String {
        String::from_utf8_lossy(v).to_string()
    }

    /// 进屏序列：进备用屏 + 禁自动换行 + 清屏归位（不隐藏光标——硬件光标做 IME 锚点）。
    #[test]
    fn enter_sequence_bytes() {
        let mut out = sink();
        enter_alt_screen(&mut out, None).expect("写");
        assert_eq!(
            s(&out),
            format!("{ENTER_ALT_SCREEN}{DISABLE_AUTOWRAP}{CLEAR_ALL_HOME}")
        );
        assert!(s(&out).starts_with("\x1b[?1049h\x1b[?7l"));
        assert!(s(&out).contains("\x1b[2J\x1b[H"));
        // 不含光标隐藏序列
        assert!(!s(&out).contains("\x1b[?25l"));
    }

    /// 进屏带鼠标上报：位置在 `?7l` 之后、清屏之前（pi 同序；不含光标隐藏）。
    #[test]
    fn enter_sequence_with_mouse_bytes() {
        let mut out = sink();
        enter_alt_screen(&mut out, Some(ENABLE_ALL_MOTION_MOUSE)).expect("写");
        let got = s(&out);
        assert_eq!(
            got,
            format!(
                "{ENTER_ALT_SCREEN}{DISABLE_AUTOWRAP}{ENABLE_ALL_MOTION_MOUSE}{CLEAR_ALL_HOME}"
            )
        );
    }

    /// 退屏序列：复位属性 + （关鼠标）+ 恢复自动换行 + 退屏（不把色态/上报漏给 shell）。
    #[test]
    fn exit_sequence_bytes() {
        let mut out = sink();
        exit_alt_screen(&mut out, false).expect("写");
        assert_eq!(
            s(&out),
            format!("{RESET_ATTRS}{ENABLE_AUTOWRAP}{EXIT_ALT_SCREEN}")
        );
        let mut out2 = sink();
        exit_alt_screen(&mut out2, true).expect("写");
        assert_eq!(
            s(&out2),
            format!("{RESET_ATTRS}{DISABLE_MOUSE}{ENABLE_AUTOWRAP}{EXIT_ALT_SCREEN}"),
            "关鼠标必须在恢复自动换行之前"
        );
        assert!(s(&out2).ends_with("\x1b[?1049l"));
    }

    /// 鼠标上报分流（照 pi）：多路复用 ⇒ 去掉 `1003` 运动上报。
    #[test]
    fn mouse_sequence_multiplexer_split() {
        assert_eq!(
            mouse_tracking_sequence("xterm-256color", false, false, false),
            ENABLE_ALL_MOTION_MOUSE
        );
        for (term, tmux, zellij, sty) in [
            ("xterm-256color", true, false, false),
            ("xterm-256color", false, true, false),
            ("xterm-256color", false, false, true),
            ("tmux-256color", false, false, false),
            ("screen.xterm", false, false, false),
        ] {
            assert_eq!(
                mouse_tracking_sequence(term, tmux, zellij, sty),
                ENABLE_BUTTON_MOTION_MOUSE,
                "{term} {tmux} {zellij} {sty} 应走按键档（无 1003）"
            );
        }
        assert!(!ENABLE_BUTTON_MOTION_MOUSE.contains("?1003h"));
        assert!(ENABLE_ALL_MOTION_MOUSE.contains("?1003h"));
        assert_eq!(
            DISABLE_MOUSE,
            concat!(
                "\x1b[?1006l",
                "\x1b[?1004l",
                "\x1b[?1003l",
                "\x1b[?1002l",
                "\x1b[?1000l"
            ),
            "逐项逆序关闭"
        );
    }

    /// 差分绘制：首帧全画；同帧不重绘；只变化行重写；旧帧多余行清掉。
    #[test]
    fn paint_frame_is_differential() {
        let frame_a: Vec<String> = vec!["a".into(), "b".into(), "c".into()];
        let frame_b: Vec<String> = vec!["a".into(), "B".into(), "c".into()];
        // 首帧：三行全写 + 同步输出包裹。
        let mut out = sink();
        paint_frame(&mut out, None, &frame_a, None).expect("首帧");
        let first = s(&out);
        assert!(first.starts_with(BEGIN_SYNCHRONIZED_OUTPUT));
        assert!(first.ends_with(END_SYNCHRONIZED_OUTPUT));
        for row in 1..=3 {
            assert!(
                first.contains(&format!("\x1b[{row};1H\x1b[2K")),
                "首帧应写第 {row} 行"
            );
        }
        // 同帧：只剩同步输出包裹（零内容写）。
        let mut out2 = sink();
        paint_frame(&mut out2, Some(&frame_a), &frame_a, None).expect("同帧");
        assert_eq!(
            s(&out2),
            format!("{BEGIN_SYNCHRONIZED_OUTPUT}{END_SYNCHRONIZED_OUTPUT}"),
            "无变化不得重绘"
        );
        // 变更一帧：只写第 2 行。
        let mut out3 = sink();
        paint_frame(&mut out3, Some(&frame_a), &frame_b, None).expect("差分");
        let diff = s(&out3);
        assert!(diff.contains("\x1b[2;1H\x1b[2KB"));
        assert!(!diff.contains("\x1b[1;1H"), "未变行不得重写");
        assert!(!diff.contains("\x1b[3;1H"), "未变行不得重写");
        // 收缩：旧帧 3 行 → 新帧 1 行 ⇒ 第 2/3 行必须清掉。
        let mut out4 = sink();
        paint_frame(&mut out4, Some(&frame_a), &["a".to_string()], None).expect("收缩");
        let shrink = s(&out4);
        assert!(shrink.contains("\x1b[2;1H\x1b[2K"));
        assert!(shrink.contains("\x1b[3;1H\x1b[2K"));
    }

    /// 光标定位：`cursor = (col,row)` 0 基 ⇒ CSI 1 基；缺省不动光标。
    #[test]
    fn paint_frame_places_cursor() {
        let mut out = sink();
        paint_frame(&mut out, None, &["x".into()], Some((3, 4))).expect("带光标");
        assert!(
            s(&out).contains("\x1b[5;4H"),
            "光标应到 (col=3,row=4) 1 基 (4,5)"
        );
        let mut out2 = sink();
        paint_frame(&mut out2, None, &["x".into()], None).expect("无光标");
        assert!(!s(&out2).contains("\x1b[5;4H"));
    }

    /// 转写：逐行 `\r\n` + `\r ESC[2K` + 行，末尾 `\r\n`；标记被剥、SGR 保留。
    #[test]
    fn dump_transcript_bytes_and_sanitize() {
        let lines = vec![
            format!("\u{1}\u{1b}[38;5;1m红\u{1b}[0m"),
            format!("\u{2}工具\u{1b}[0m"),
            format!("带光标{}{}尾", '\u{1b}', "_pi:c\u{7}"),
        ];
        let mut out = sink();
        let n = dump_transcript(&mut out, &lines, 100, None).expect("dump");
        assert_eq!(n, 3);
        let got = s(&out);
        assert_eq!(
            got,
            "\r\n\r\x1b[2K\u{1b}[38;5;1m红\u{1b}[0m\r\n\r\x1b[2K工具\u{1b}[0m\r\n\r\x1b[2K带光标尾\r\n"
        );
        assert!(!got.contains('\u{1}') && !got.contains('\u{2}'));
        assert!(!got.contains("pi:c"), "APC 标记必须剥除");
        assert!(got.ends_with("\r\n"), "末尾补 \r\n（shell 提示符起新行）");
    }

    /// 转写截断：只 dump 尾部 `max_rows` 行 + 一行省略提示（提示仅截断时出现）。
    #[test]
    fn dump_transcript_truncates_with_notice() {
        let lines: Vec<String> = (0..10).map(|i| format!("L{i}")).collect();
        let mut out = sink();
        let n = dump_transcript(&mut out, &lines, 3, Some("… 前 7 行未打印")).expect("dump");
        assert_eq!(n, 3);
        let got = s(&out);
        assert!(got.starts_with("\r\n\r\x1b[2K… 前 7 行未打印"));
        assert!(got.contains("L7") && got.contains("L8") && got.contains("L9"));
        assert!(!got.contains("L6"), "截断行不得出现");
        // 未超限 ⇒ 不出提示。
        let mut out2 = sink();
        dump_transcript(&mut out2, &lines[..2], 100, Some("不该出现")).expect("dump2");
        assert!(!s(&out2).contains("不该出现"));
        // 零行也安全（只留一个换行）。
        let mut out3 = sink();
        let n3 = dump_transcript(&mut out3, &[], 10, Some("n")).expect("dump3");
        assert_eq!(n3, 0);
        assert_eq!(s(&out3), "\r\n");
    }

    /// 标记剥离覆盖：无标记的行一字不改（避免过度清洗）。
    #[test]
    fn strip_marks_is_conservative() {
        assert_eq!(strip_marks("普通文本"), "普通文本");
        assert_eq!(strip_marks("\u{1b}[1m粗\u{1b}[0m"), "\u{1b}[1m粗\u{1b}[0m");
        assert_eq!(strip_marks("\u{1}色条\u{2}工具"), "色条工具");
        assert_eq!(strip_marks("前\u{1b}_pi:c\u{7}后"), "前后");
        // 未终止的 APC：整体丢弃也不 panic。
        assert_eq!(strip_marks("x\u{1b}_pi:c"), "x");
    }

    /// **#142 DOC-4**：base64 标准向量（RFC 4648）+ UTF-8 多字节。
    #[test]
    fn base64_standard_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64("你好".as_bytes()), "5L2g5aW9");
    }

    /// **#142 DOC-4 / F6**：OSC 52 序列形态与**超长拒绝**（pi `MAX_OSC52_ENCODED_LENGTH = 100000`）。
    #[test]
    fn osc52_sequence_and_length_cap() {
        assert_eq!(osc52("foo").as_deref(), Some("\u{1b}]52;c;Zm9v\u{7}"));
        assert_eq!(osc52("").as_deref(), Some("\u{1b}]52;c;\u{7}"));
        // 恰好不超：75000 字节 ⇒ 编码 100000 ⇒ 仍接受。
        let ok = "a".repeat(75_000);
        assert_eq!(
            osc52(&ok).map(|s| s.len()),
            Some(100_000 + 8),
            "恰好上限 ⇒ 接受（前缀 ESC]52;c; 7 + base64 100000 + BEL 1）"
        );
        // 超过一格即拒（不截断、不猜）。
        let too_long = "a".repeat(75_001);
        assert_eq!(osc52(&too_long), None, "超上限必须拒绝");
    }
}
