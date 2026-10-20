//! 滚动交互的基础件（#142 DOC-2）：**逐字移植 pi**（业主指示「参考 pi」，不自拟）。
//!
//! 三个部件：
//!
//! 1. [`page_step`]：整页滚动步长 = `视口高 - PAGE_SCROLL_OVERLAP(4)`（pi 留 4 行重叠）。
//! 2. [`WheelScroll`]：滚轮行数累加器（pi `WheelScrollAccelerator` 1:1）——`auto` 档在
//!    「终端自身会加速」的平台上恒 1 行；否则按同手势间隔做 EWMA，快速连滚时提速。
//! 3. [`scrollbar_geometry`] / [`scrollbar_cell`]：滚动条几何与字形（pi `getScrollbarGeometry`
//!    + `paintScrollbar` 1:1）。
//!
//! 全部纯逻辑（无 IO、无终端）：单测可注入时间戳做**确定性**推演。

/// 整页滚动的重叠行数（pi `PAGE_SCROLL_OVERLAP`）。
pub const PAGE_SCROLL_OVERLAP: usize = 4;

/// 按住 Alt 滚轮时的倍数（pi `ALT_WHEEL_SCROLL_MULTIPLIER`）。
pub const ALT_WHEEL_SCROLL_MULTIPLIER: usize = 5;

/// 滚轮行数配置档的上界（pi 设置项 `clamp(1..100)`）。
pub const WHEEL_LINES_MAX: usize = 100;

/// 滚动条 `auto` 档的可见窗口（pi `scrollbarHideDelayMs` 缺省 1000 ms）。
pub const SCROLLBAR_HIDE_DELAY_MS: u64 = 1000;

/// 滚动条：活动中的滑块字形（pi `\u2588`，拖动/刚滚动过）。
pub const SB_THUMB_ACTIVE: char = '\u{2588}';
/// 滚动条：静止滑块字形（pi `\u2503`）。
pub const SB_THUMB: char = '\u{2503}';
/// 滚动条：轨道字形（pi `\u2502`）。
pub const SB_TRACK: char = '\u{2502}';
/// 滑块色（pi `ESC[37m`）。
pub const SB_THUMB_SGR: &str = "\x1b[37m";
/// 轨道色（pi `ESC[90m`，暗）。
pub const SB_TRACK_SGR: &str = "\x1b[90m";

/// pi `terminalAcceleratesWheel()`：macOS 且**非 SSH**（本地终端）⇒ 终端自身会加速滚轮。
///
/// 此时 `auto` 档恒返回 1 行（再叠加我们的加速会双倍加速，手感发飘）。
///
/// **2026-10-20 P1 修正（业主实机：kitty / Ghostty）**：pi 这条隐含假设
/// 「macOS 本地终端会把系统加速过的滚轮增量逐行吐给应用」（Terminal.app / iTerm2 如此），
/// 但 **kitty / Ghostty / VS Code / Alacritty / WezTerm / Hyper 在鼠标上报模式下
/// 每个档位只发一个事件**——于是 `auto` 档恒 1 行/事件、快速连滚也提不了速，长会话里
/// 滚动近乎不可用。故加一层「终端感知」：命知这些终端 ⇒ 不再认为终端会加速 ⇒
/// 启用 pi 的**速度自适应**加速器（孤立一格仍 1 行；快速连滚按间隔升到最多 6 行/事件）。
#[must_use]
pub fn terminal_accelerates_wheel() -> bool {
    let ssh = ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some());
    let term = std::env::var("TERM").unwrap_or_default();
    let prog = std::env::var("TERM_PROGRAM").unwrap_or_default();
    // kitty / Ghostty 不一定设 `TERM_PROGRAM`，但有各自的专属环境变量。
    let dedicated = std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some();
    accelerates_wheel_for(std::env::consts::OS, &term, &prog, ssh, dedicated)
}

/// 已知**不替应用加速滚轮**的终端（`TERM` 子串 / `TERM_PROGRAM` 全称，均小写比较）。
#[must_use]
pub fn terminal_is_known_non_accelerating(term: &str, term_program: &str) -> bool {
    let t = term.to_ascii_lowercase();
    let p = term_program.to_ascii_lowercase();
    const PROGRAMS: [&str; 6] = [
        "kitty",
        "ghostty",
        "vscode",
        "alacritty",
        "wezterm",
        "hyper",
    ];
    if PROGRAMS.contains(&p.as_str()) {
        return true;
    }
    ["xterm-kitty", "ghostty", "alacritty", "wezterm", "vscode"]
        .iter()
        .any(|k| t.contains(k))
}

/// [`terminal_accelerates_wheel`] 的**纯函数内核**（可测；环境读取在外层）。
///
/// pi 口径（照搬）：非 macOS ⇒ 视为不加速；SSH ⇒ 不加速。新增：命知不加速的终端 ⇒ 不加速。
#[must_use]
pub fn accelerates_wheel_for(
    os: &str,
    term: &str,
    term_program: &str,
    ssh: bool,
    dedicated_non_accelerating: bool,
) -> bool {
    if ssh || os != "macos" {
        return false;
    }
    !(dedicated_non_accelerating || terminal_is_known_non_accelerating(term, term_program))
}

/// 整页滚动步长（pi）：`视口高 - 4`，至少 1。
#[must_use]
pub fn page_step(viewport_height: usize) -> usize {
    viewport_height.saturating_sub(PAGE_SCROLL_OVERLAP).max(1)
}

/// 一次滚轮事件的滚动量（pi `wheelDelta`）：`方向 × 行数`，按 Alt 放大。
#[must_use]
pub fn wheel_delta(direction: i32, lines: usize, alt: bool) -> i64 {
    let lines = if alt {
        lines.saturating_mul(ALT_WHEEL_SCROLL_MULTIPLIER)
    } else {
        lines
    };
    i64::from(direction) * lines as i64
}

/// 滚轮行数累加器（pi `WheelScrollAccelerator` 1:1 移植）。
///
/// `lines = None` ⇒ **`auto`**：终端自身不加速时才启用「快速连滚提速」。
/// 时间单位是**毫秒**（调用方用 `Instant` 自算，便于注入假时钟做单测）。
#[derive(Debug, Clone)]
pub struct WheelScroll {
    lines: Option<usize>,
    accelerate: bool,
    last_time_ms: f64,
    last_dir: i32,
    average_gap: Option<f64>,
    carry: f64,
}

impl Default for WheelScroll {
    fn default() -> Self {
        Self::new(None)
    }
}

impl WheelScroll {
    /// 缺省构造：`auto` 档，加速开关按平台自动判定（pi 同款）。
    #[must_use]
    pub fn new(lines: Option<usize>) -> Self {
        Self::with_acceleration(lines, !terminal_accelerates_wheel())
    }

    /// 显式指定加速开关（单测用；生产走 [`WheelScroll::new`]）。
    #[must_use]
    pub fn with_acceleration(lines: Option<usize>, accelerate: bool) -> Self {
        let mut s = Self {
            lines: None,
            accelerate,
            last_time_ms: f64::NEG_INFINITY,
            last_dir: 0,
            average_gap: None,
            carry: 0.0,
        };
        s.set_lines(lines);
        s
    }

    /// 设置档位：`None` = `auto`；数值档夹到 `1..=100`（pi 同口径）。
    pub fn set_lines(&mut self, lines: Option<usize>) {
        self.lines = lines.map(|n| n.clamp(1, WHEEL_LINES_MAX));
        self.reset();
    }

    /// 清空手势状态（换档 / 视口跳转后调用，避免旧间隔污染新手势）。
    pub fn reset(&mut self) {
        self.last_time_ms = f64::NEG_INFINITY;
        self.last_dir = 0;
        self.average_gap = None;
        self.carry = 0.0;
    }

    /// 本次滚轮事件应滚几行（pi `next(direction, now)` 1:1）。
    ///
    /// `direction`：`-1` = 向上（看更早）、`+1` = 向下。
    #[must_use]
    pub fn next(&mut self, direction: i32, now_ms: f64) -> usize {
        let Some(fixed) = self.lines else {
            return self.next_auto(direction, now_ms);
        };
        fixed.max(1)
    }

    fn next_auto(&mut self, direction: i32, now_ms: f64) -> usize {
        if !self.accelerate {
            return 1;
        }
        let gap = now_ms - self.last_time_ms;
        let same_gesture = direction == self.last_dir && gap <= 200.0;
        self.last_time_ms = now_ms;
        self.last_dir = direction;
        if !same_gesture {
            self.average_gap = None;
            self.carry = 0.0;
            return 1;
        }
        if gap < 5.0 {
            return 1;
        }
        self.average_gap = Some(match self.average_gap {
            None => gap,
            Some(avg) => (avg + gap) / 2.0,
        });
        let raw = (100.0 / self.average_gap.unwrap_or(gap)).clamp(1.0, 6.0) + self.carry;
        let whole = raw.floor();
        self.carry = raw - whole;
        whole.max(1.0) as usize
    }
}

/// 滚动条几何（pi `getScrollbarGeometry` 1:1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollbarGeometry {
    /// 所在列（1 基可见列号，屏最右列）。
    pub column: usize,
    /// 轨道顶行（0 基，屏内行号）。
    pub track_top: usize,
    /// 轨道高度（= 视口高）。
    pub track_height: usize,
    /// 滑块顶行。
    pub thumb_top: usize,
    /// 滑块高度（≥ `min(2, 轨道高)`）。
    pub thumb_height: usize,
    /// 最大可滚动位移（0 ⇒ 无需滚动条）。
    pub max_scroll_top: usize,
}

/// 指针 `x`（0 基屏列）是否在**滚动条列**（最右列）。
#[must_use]
pub fn is_on_scrollbar_column(x: usize, width: usize) -> bool {
    width > 0 && x + 1 >= width
}

/// pi `scrollbar === "auto"` 档**可见性**：最近滚动过（1 s 窗口）**或指针 hover 在滚动条列**
/// 或正在拖拽。
///
/// **2026-10-20 P1 补齐**：pi 的 `scrollbarActive`（hover / 拖拽）会**取消隐藏定时器**
/// （`markScrollbarActivity` 在 active 时不设 timeout）⇒ 指针移到滚动条上它**不淡出**，可以抓。
/// 我们原先只看「1 s 内滚动过」，手还没移到最右列就已淡出 ⇒ 滚动条**够不着**
/// （业主实机：「根本无法使用」）。
#[must_use]
pub fn scrollbar_visible(mode: &str, recent: bool, hover: bool, drag: bool) -> bool {
    match mode {
        "hidden" => false,
        "always" => true,
        _ => recent || hover || drag,
    }
}

/// pi `isScrollbarActive`：滑块**活动态**（粗字形）只由 hover / 拖拽决定——
/// 「刚滚动过」不算 active（pi 同口径）。
#[must_use]
pub fn scrollbar_active(hover: bool, drag: bool) -> bool {
    hover || drag
}

/// 计算滚动条几何；`visible = false`（`auto` 档未在可见窗口内）或**内容不溢出** ⇒ `None`。
#[must_use]
pub fn scrollbar_geometry(
    content_height: usize,
    viewport_height: usize,
    scroll_top: usize,
    visible: bool,
) -> Option<ScrollbarGeometry> {
    if !visible || viewport_height == 0 || content_height == 0 || content_height <= viewport_height
    {
        return None;
    }
    let track_height = viewport_height;
    let min_thumb = 2.min(track_height);
    let scaled =
        (track_height as f64 * track_height as f64 / content_height as f64).round() as usize;
    let thumb_height = min_thumb.max(scaled.min(track_height));
    let max_scroll_top = content_height - track_height;
    let max_thumb_top = track_height - thumb_height;
    let thumb_top = if max_scroll_top == 0 {
        0
    } else {
        (scroll_top.min(max_scroll_top) as f64 / max_scroll_top as f64 * max_thumb_top as f64)
            .round() as usize
    };
    Some(ScrollbarGeometry {
        column: 1,
        track_top: 0,
        track_height,
        thumb_top,
        thumb_height,
        max_scroll_top,
    })
}

/// 滚动条某行的单元（字形 + 色）：`row` 是**屏内行号**（0 基，已含 `track_top` 偏移）。
///
/// `active` = 滑块活动态（刚滚动过 / 正在拖动）⇒ 用粗字形 [`SB_THUMB_ACTIVE`]。
#[must_use]
pub fn scrollbar_cell(
    geo: &ScrollbarGeometry,
    row: usize,
    active: bool,
) -> Option<(char, &'static str)> {
    if row < geo.track_top || row >= geo.track_top + geo.track_height {
        return None;
    }
    let in_thumb = row >= geo.thumb_top && row < geo.thumb_top + geo.thumb_height;
    Some(if in_thumb {
        (
            if active { SB_THUMB_ACTIVE } else { SB_THUMB },
            SB_THUMB_SGR,
        )
    } else {
        (SB_TRACK, SB_TRACK_SGR)
    })
}

/// pi `handleScrollbarMouseEvent` 的按下判定：返回 `(是否命中滑块, grab_offset)`。
///
/// **不在滑块上**（点轨道）⇒ `grab_offset = 滑块高 / 2`——pi 先「跳转」把滑块**中心**对齐指针，
/// 随后进入拖拽（`scrollbar_drag_scroll_top`）。
#[must_use]
pub fn scrollbar_press(geo: &ScrollbarGeometry, y: usize) -> (bool, usize) {
    let on_thumb = y >= geo.thumb_top && y < geo.thumb_top + geo.thumb_height;
    let grab_offset = if on_thumb {
        y - geo.thumb_top
    } else {
        geo.thumb_height / 2
    };
    (on_thumb, grab_offset)
}

/// pi `scrollScrollbarToPointer`：拖到指针 `y` ⇒ 新的 `scroll_top`。
///
/// `thumb_offset = clamp(y - track_top - grab_offset, 0, track_height - thumb_height)`；
/// `max_thumb_offset == 0` ⇒ `0`（不可拖）。
#[must_use]
pub fn scrollbar_drag_scroll_top(
    geo: &ScrollbarGeometry,
    pointer_y: usize,
    grab_offset: usize,
) -> usize {
    let max_thumb_offset = geo.track_height.saturating_sub(geo.thumb_height);
    let thumb_offset = pointer_y
        .saturating_sub(geo.track_top + grab_offset)
        .min(max_thumb_offset);
    if max_thumb_offset == 0 {
        0
    } else {
        (thumb_offset as f64 / max_thumb_offset as f64 * geo.max_scroll_top as f64).round() as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_step_keeps_overlap() {
        assert_eq!(PAGE_SCROLL_OVERLAP, 4, "pi PAGE_SCROLL_OVERLAP");
        assert_eq!(page_step(30), 26);
        assert_eq!(page_step(4), 1, "视口小于重叠时至少滚 1 行");
        assert_eq!(page_step(0), 1);
    }

    /// **P1（2026-10-20）**：`auto` 档滚动条可见性/活动态口径照 pi——
    /// hover 与拖拽都会让滚动条常驻（pi `scrollbarActive` 取消隐藏定时器），
    /// 活动态（粗滑块）**只**由 hover / 拖拽决定。
    #[test]
    fn scrollbar_visibility_and_active_follow_pi() {
        assert!(scrollbar_visible("auto", true, false, false));
        assert!(
            scrollbar_visible("auto", false, true, false),
            "hover 必须可见（P1 根因：原先只看“刚滚动过” ⇒ 指针还没到就淡出）"
        );
        assert!(scrollbar_visible("auto", false, false, true));
        assert!(!scrollbar_visible("auto", false, false, false));
        // hidden / always 不被其它标志改变。
        assert!(!scrollbar_visible("hidden", true, true, true));
        assert!(scrollbar_visible("always", false, false, false));
        // 活动态：「刚滚动过」**不算**（pi `isScrollbarActive`）。
        assert!(!scrollbar_active(false, false));
        assert!(scrollbar_active(true, false));
        assert!(scrollbar_active(false, true));
    }

    /// 滚动条列命中测试（0 基屏列；最右列）。
    #[test]
    fn scrollbar_column_hit_test() {
        assert!(is_on_scrollbar_column(79, 80));
        assert!(!is_on_scrollbar_column(78, 80));
        assert!(!is_on_scrollbar_column(0, 0));
    }

    /// **P1（2026-10-20）**：加速判据必须「终端感知」——pi 的「macOS 本地即视为会加速」
    /// 在 kitty / Ghostty / VS Code 上失效（鼠标上报模式下每档只发一个事件，
    /// 终端不替应用加速），那些终端必须走速度自适应加速器。
    #[test]
    fn terminal_acceleration_detection_is_terminal_aware() {
        // pi 原口径：macOS 本地、无终端信息 ⇒ 视为会加速（保持 pi 行为不变）。
        assert!(accelerates_wheel_for(
            "macos",
            "xterm-256color",
            "",
            false,
            false
        ));
        assert!(accelerates_wheel_for(
            "macos",
            "xterm-256color",
            "iTerm.app",
            false,
            false
        ));
        assert!(accelerates_wheel_for(
            "macos",
            "xterm-256color",
            "Apple_Terminal",
            false,
            false
        ));
        // 已知不加速的终端 ⇒ 启用自适应加速。
        assert!(!accelerates_wheel_for(
            "macos",
            "xterm-kitty",
            "kitty",
            false,
            false
        ));
        assert!(!accelerates_wheel_for(
            "macos",
            "xterm-ghostty",
            "ghostty",
            false,
            false
        ));
        assert!(!accelerates_wheel_for(
            "macos",
            "xterm-256color",
            "vscode",
            false,
            false
        ));
        assert!(!accelerates_wheel_for(
            "macos",
            "xterm-256color",
            "WezTerm",
            false,
            true
        ));
        // 非 macOS / SSH：pi 原口径即不加速。
        assert!(!accelerates_wheel_for(
            "linux",
            "xterm-256color",
            "",
            false,
            false
        ));
        assert!(!accelerates_wheel_for(
            "macos",
            "xterm-256color",
            "iTerm.app",
            true,
            false
        ));
    }

    #[test]
    fn terminal_is_known_non_accelerating_matches_term_and_program() {
        assert!(terminal_is_known_non_accelerating("xterm-kitty", ""));
        assert!(terminal_is_known_non_accelerating("", "ghostty"));
        assert!(terminal_is_known_non_accelerating(
            "xterm-256color",
            "vscode"
        ));
        assert!(!terminal_is_known_non_accelerating(
            "xterm-256color",
            "iTerm.app"
        ));
        assert!(!terminal_is_known_non_accelerating("xterm-256color", ""));
    }

    #[test]
    fn wheel_delta_direction_and_alt() {
        assert_eq!(
            ALT_WHEEL_SCROLL_MULTIPLIER, 5,
            "pi ALT_WHEEL_SCROLL_MULTIPLIER"
        );
        assert_eq!(wheel_delta(-1, 3, false), -3);
        assert_eq!(wheel_delta(1, 1, true), 5);
    }

    #[test]
    fn wheel_fixed_lines_clamped_to_one_to_hundred() {
        let mut w = WheelScroll::with_acceleration(Some(0), true);
        assert_eq!(w.next(1, 0.0), 1, "0 ⇒ 夹到 1");
        let mut w = WheelScroll::with_acceleration(Some(999), true);
        assert_eq!(w.next(1, 0.0), WHEEL_LINES_MAX, "超上界 ⇒ 夹到 100");
        let mut w = WheelScroll::with_acceleration(Some(7), true);
        assert_eq!(w.next(-1, 0.0), 7, "数值档不参与加速，恒返回该值");
    }

    #[test]
    fn wheel_auto_without_acceleration_is_one_line() {
        // 终端自身加速（本机 macOS 本地）⇒ auto 恒 1 行。
        let mut w = WheelScroll::with_acceleration(None, false);
        for t in [0.0, 10.0, 20.0, 30.0, 40.0] {
            assert_eq!(w.next(1, t), 1);
        }
    }

    #[test]
    fn wheel_auto_accelerates_same_direction_bursts() {
        let mut w = WheelScroll::with_acceleration(None, true);
        assert_eq!(w.next(1, 100.0), 1, "首个事件：非同手势");
        // 同向、间隔 10 ms ⇒ avg=10 ⇒ clamp(1..6, 100/10=10) = 6。
        assert_eq!(w.next(1, 110.0), 6);
        // 继续同向 10 ms ⇒ avg=(10+10)/2=10 ⇒ 再 6（carry 为 0）。
        assert_eq!(w.next(1, 120.0), 6);
        // 反向 ⇒ 手势中断 ⇒ 回到 1。
        assert_eq!(w.next(-1, 130.0), 1);
        // 间隔 > 200 ms ⇒ 非同手势 ⇒ 1。
        assert_eq!(w.next(-1, 500.0), 1);
        // 极密（<5 ms）⇒ 不加速，防抖。
        let mut w2 = WheelScroll::with_acceleration(None, true);
        assert_eq!(w2.next(1, 0.0), 1);
        assert_eq!(w2.next(1, 1.0), 1, "gap<5ms ⇒ 1");
    }

    #[test]
    fn wheel_auto_carry_accumulates_fraction() {
        let mut w = WheelScroll::with_acceleration(None, true);
        assert_eq!(w.next(1, 0.0), 1);
        // gap=25 ⇒ avg=25 ⇒ 100/25=4 ⇒ 4 行，carry=0。
        assert_eq!(w.next(1, 25.0), 4);
        // gap=30 ⇒ avg=(25+30)/2=27.5 ⇒ 100/27.5=3.636… ⇒ floor 3，carry=0.636…
        assert_eq!(w.next(1, 55.0), 3);
        // gap=30 ⇒ avg=(27.5+30)/2=28.75 ⇒ 3.478 + 0.636 = 4.114 ⇒ 4，carry≈0.114
        assert_eq!(w.next(1, 85.0), 4, "小数余量并入下一次（pi carry）");
    }

    #[test]
    fn scrollbar_geometry_hidden_cases() {
        assert!(
            scrollbar_geometry(10, 10, 0, true).is_none(),
            "不溢出 ⇒ 不画"
        );
        assert!(
            scrollbar_geometry(30, 10, 0, false).is_none(),
            "auto 未可见 ⇒ 不画"
        );
        assert!(scrollbar_geometry(0, 10, 0, true).is_none());
        assert!(scrollbar_geometry(30, 0, 0, true).is_none());
    }

    #[test]
    fn scrollbar_geometry_thumb_scaling_matches_pi() {
        let g = scrollbar_geometry(100, 10, 0, true).expect("溢出 ⇒ 有几何");
        assert_eq!(g.track_height, 10);
        assert_eq!(
            g.thumb_height, 2,
            "round(10*10/100)=1 ⇒ 抬到最小 2（pi minThumbHeight）"
        );
        assert_eq!(g.max_scroll_top, 90);
        assert_eq!(g.thumb_top, 0, "顶部 ⇒ 滑块贴顶");
        // 滚到底 ⇒ 滑块贴底。
        let g = scrollbar_geometry(100, 10, 90, true).expect("有几何");
        assert_eq!(g.thumb_top, g.track_height - g.thumb_height);
        // 中位 ⇒ 四舍五入到中间。
        let g = scrollbar_geometry(100, 10, 45, true).expect("有几何");
        assert_eq!(g.thumb_top, 4, "round(45/90*8)=4");
        // 大内容 ⇒ 滑块比例放大：th=20, ch=200 ⇒ round(400/200)=2 ⇒ 2。
        let g = scrollbar_geometry(200, 20, 0, true).expect("有几何");
        assert_eq!(g.thumb_height, 2);
        // ch 稍大于 th ⇒ 滑块接近整轨：th=20, ch=21 ⇒ round(400/21)=19。
        let g = scrollbar_geometry(21, 20, 0, true).expect("有几何");
        assert_eq!(g.thumb_height, 19);
    }

    #[test]
    fn scrollbar_cell_thumb_track_and_active() {
        let g = scrollbar_geometry(100, 10, 0, true).expect("有几何");
        assert_eq!(scrollbar_cell(&g, 0, false), Some((SB_THUMB, SB_THUMB_SGR)));
        assert_eq!(
            scrollbar_cell(&g, 0, true),
            Some((SB_THUMB_ACTIVE, SB_THUMB_SGR)),
            "活动态用粗字形"
        );
        assert_eq!(scrollbar_cell(&g, 2, false), Some((SB_TRACK, SB_TRACK_SGR)));
        assert_eq!(scrollbar_cell(&g, 10, false), None, "轨道之外无单元");
    }

    /// **#142 DOC-4 / F8**：按下判定——滑块上取 `y - thumb_top`；轨道上取 `thumb_height / 2`（并跳转）。
    #[test]
    fn scrollbar_press_detects_thumb_and_centers_on_track() {
        let geo = ScrollbarGeometry {
            column: 1,
            track_top: 0,
            track_height: 20,
            thumb_top: 6,
            thumb_height: 5,
            max_scroll_top: 180,
        };
        assert_eq!(scrollbar_press(&geo, 6), (true, 0), "滑块顶端");
        assert_eq!(scrollbar_press(&geo, 10), (true, 4), "滑块末端（含）");
        assert_eq!(
            scrollbar_press(&geo, 11),
            (false, 2),
            "滑块下方 ⇒ 轨道（中心对齐）"
        );
        assert_eq!(
            scrollbar_press(&geo, 5),
            (false, 2),
            "滑块上方 ⇒ 轨道（中心对齐）"
        );
        assert_eq!(scrollbar_press(&geo, 0), (false, 2), "轨道顶端");
    }

    /// **#142 DOC-4 / F9**：拖拽换算逐值锚定（含夹紧与 `max_thumb_offset == 0`）。
    #[test]
    fn scrollbar_drag_maps_pointer_to_scroll_top() {
        // content 200 / viewport 20 ⇒ max_scroll_top 180；thumb = max(2, round(400/200)) = 2。
        let geo = scrollbar_geometry(200, 20, 0, true).expect("溢出 ⇒ 有几何");
        assert_eq!((geo.thumb_height, geo.max_scroll_top), (2, 180));
        // 指针在抓握点上 ⇒ 位移 0。
        assert_eq!(scrollbar_drag_scroll_top(&geo, 1, 1), 0, "顶端 ⇒ 0");
        // 拖到底 ⇒ 满位移。
        assert_eq!(
            scrollbar_drag_scroll_top(&geo, 19, 1),
            180,
            "底端 ⇒ max_scroll_top"
        );
        // 中间逐值：thumb_offset 10 / max 18 × 180 = 100。
        assert_eq!(scrollbar_drag_scroll_top(&geo, 10, 0), 100, "中间线性映射");
        // 越界（指针超出轨道）⇒ 夹紧，不越界、不 panic。
        assert_eq!(scrollbar_drag_scroll_top(&geo, 999, 0), 180, "下越界夹紧");
        assert_eq!(scrollbar_drag_scroll_top(&geo, 0, 0), 0, "上越界夹紧");
        // 轨道 == 滑块（不可拖）⇒ 0。
        let flat = ScrollbarGeometry {
            column: 1,
            track_top: 0,
            track_height: 5,
            thumb_top: 0,
            thumb_height: 5,
            max_scroll_top: 3,
        };
        assert_eq!(scrollbar_drag_scroll_top(&flat, 4, 2), 0, "无位移空间 ⇒ 0");
    }
}
