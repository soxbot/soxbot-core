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

/// #112-P6b 行编辑器：缓冲 + **光标插入位**（字节索引，恒落字符边界）+
/// 输入历史环。IME 跟随的前提：终端硬件光标 = 插入位（render 输出行按
/// `prefix│suffix` 形态画，光标列 = `> `.len() + prefix 显示列）。
#[derive(Debug, Default)]
pub struct LineEditor {
    buf: String,
    /// 插入位（字节偏移；只在字符边界）。
    pos: usize,
    /// 输入历史（提交过的非空行；`history_pos == hist.len()` = 在草稿位）。
    hist: Vec<String>,
    /// 历史游标（0..=hist.len()；len = 草稿）。
    hist_pos: usize,
    /// 草稿暂存（历史翻阅时保住未提交输入）。
    draft: Option<String>,
    /// IME 启发式：上次插入的时间戳（用于判断空格/退格是否为 IME 产生）。
    last_insert_time: Option<std::time::Instant>,
    /// IME 启发式：上次插入的字符是否为空格。
    last_insert_was_space: bool,
    /// IME 启发式：上次插入的字符是否为 CJK（候选确认的空格紧随 CJK 之后）。
    last_insert_was_cjk: bool,
}

impl LineEditor {
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前缓冲（&str 视图）。
    pub fn text(&self) -> &str {
        &self.buf
    }

    /// 插入位（字节偏移，字符边界）。
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// 光标前缀（buf[..pos]）。
    pub fn prefix(&self) -> &str {
        &self.buf[..self.pos]
    }

    /// 光标后缀（buf[pos..]）。
    pub fn suffix(&self) -> &str {
        &self.buf[self.pos..]
    }

    /// 左移一格（字符边界；一格 = 一个 char）。
    pub fn left(&mut self) -> bool {
        if self.pos > 0 {
            let prev = self.buf[..self.pos]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.pos = prev;
            true
        } else {
            false
        }
    }

    /// 右移一格。
    pub fn right(&mut self) -> bool {
        if self.pos < self.buf.len() {
            let next = self.buf[self.pos..]
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(0);
            self.pos += next;
            true
        } else {
            false
        }
    }

    /// 跳行首 / 行尾。
    pub fn home(&mut self) {
        self.pos = 0;
    }

    pub fn end(&mut self) {
        self.pos = self.buf.len();
    }

    /// 插入字符（不触控制字符；在光标位插入）。
    ///
    /// #112-IME：中文输入法场景下，IME 候选确认时终端可能补发一个空格字符。
    /// 启发式：如果距上次插入 < 80ms 且上次插入的也是空格，
    /// 则判定为 IME 产生的重复空格，跳过（避免幽灵空格）。
    /// 80ms 窗口极短——仅覆盖 IME 候选确认到空格事件到达的延迟；
    /// 人类连按两次空格的间隔 > 150ms，不会误杀。
    pub fn insert(&mut self, c: char) {
        // #156：放行 '\n'（Ctrl+J 插入换行）；其余控制字符仍拒。
        if c.is_control() && c != '\n' {
            return;
        }
        // IME 启发式：极短间隔内的连续空格 → 跳过第二个（IME 候选确认的重复空格）。
        let now = std::time::Instant::now();
        if c == ' '
            && self.last_insert_was_space
            && let Some(t) = self.last_insert_time
            && now.duration_since(t).as_millis() < 80
        {
            return;
        }
        let p = self.pos;
        self.buf.insert(p, c);
        self.pos = p + c.len_utf8();
        self.last_insert_time = Some(now);
        self.last_insert_was_space = c == ' ';
        self.last_insert_was_cjk = is_cjk_char(c);
    }

    /// 退格：删光标前一字符。
    pub fn backspace(&mut self) -> bool {
        if self.pos > 0 {
            let prev = self.buf[..self.pos]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.buf.replace_range(prev..self.pos, "");
            self.pos = prev;
            self.last_insert_time = None;
            self.last_insert_was_space = false;
            self.last_insert_was_cjk = false;
            true
        } else {
            false
        }
    }

    /// 历史翻阅：↑ 上一条（草稿暂存）；↓ 下一条（到草稿位恢复）。
    /// 返回 true = 缓冲已变。
    pub fn hist_up(&mut self) -> bool {
        if self.hist.is_empty() || self.hist_pos == 0 {
            return false;
        }
        if self.hist_pos == self.hist.len() {
            self.draft = Some(std::mem::take(&mut self.buf));
        }
        self.hist_pos -= 1;
        self.buf = self.hist[self.hist_pos].clone();
        self.pos = self.buf.len();
        true
    }

    pub fn hist_down(&mut self) -> bool {
        if self.hist_pos >= self.hist.len() {
            return false;
        }
        self.hist_pos += 1;
        if self.hist_pos == self.hist.len() {
            if let Some(d) = self.draft.take() {
                self.buf = d;
            } else {
                self.buf.clear();
            }
        } else {
            self.buf = self.hist[self.hist_pos].clone();
        }
        self.pos = self.buf.len();
        true
    }

    /// 提交：解析当前行 → 记历史（非空且异于末条）→ 清缓冲回草稿位。
    pub fn submit(&mut self) -> Result<slash::ParsedInput, String> {
        let out = slash::parse(&self.buf);
        let t = std::mem::take(&mut self.buf);
        self.pos = 0;
        self.hist_pos = self.hist.len() + 1; // 置超界，下方收回
        if !t.is_empty() && self.hist.last().map(|h| h.as_str()) != Some(t.as_str()) {
            self.hist.push(t);
        }
        self.hist_pos = self.hist.len();
        self.draft = None;
        self.last_insert_time = None;
        self.last_insert_was_space = false;
        self.last_insert_was_cjk = false;
        out
    }

    /// Esc 清行（缓冲与光标；历史不动）。
    pub fn clear(&mut self) {
        self.buf.clear();
        self.pos = 0;
        self.last_insert_time = None;
        self.last_insert_was_space = false;
        self.last_insert_was_cjk = false;
    }

    /// **#149 P4a**：整体替换缓冲（`@path` 补全要替换**行内一段**，不能只清空重写）；
    /// 光标落尾（与 `Tab` 接受命令补全后的口径一致）。历史不动。
    pub fn set_text(&mut self, text: &str) {
        self.buf.clear();
        self.buf.push_str(text);
        self.pos = self.buf.len();
        self.last_insert_time = None;
        self.last_insert_was_space = false;
        self.last_insert_was_cjk = false;
    }
}

/// #112-IME：CJK 字符判定（用于 IME 启发式过滤）。
/// 覆盖 CJK 统一汉字、扩展 A/B、兼容汉字、日文假名、韩文音节等。
fn is_cjk_char(c: char) -> bool {
    matches!(c,
        '\u{4e00}'..='\u{9fff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{20000}'..='\u{2a6df}'
        | '\u{2a700}'..='\u{2b73f}'
        | '\u{2b740}'..='\u{2b81f}'
        | '\u{2b820}'..='\u{2ceaf}'
        | '\u{f900}'..='\u{faff}'
        | '\u{3040}'..='\u{309f}'
        | '\u{30a0}'..='\u{30ff}'
        | '\u{ac00}'..='\u{d7af}'
        | '\u{1100}'..='\u{11ff}'
        | '\u{3130}'..='\u{318f}'
    )
}

/// 把单键应用到行缓冲（#94 行编辑核心）。
///
/// `line: &mut String` 旧接口保留（Char/Backspace/Enter 提交语义不变）；
/// 方向/历史键返回 `EditOutcome::None`（调用方需要编辑器语义时用 [`LineEditor`]）。
/// #158：行尾奇数个 `\` ⇒ shell 续行（调用方应吞最后一个 `\` + 插入 \n，不提交）。
/// 偶数个 `\`（含 0）⇒ 不续行（`\\` 转义 = 字面 `\`，正常提交）。
pub fn trailing_backslash_continues(text: &str) -> bool {
    let n = text.chars().rev().take_while(|&c| c == '\\').count();
    n % 2 == 1
}

pub fn apply_key(line: &mut String, key: Key) -> EditOutcome {
    match key {
        Key::Char(c) => {
            // #156：放行 '\n'（多行输入）；其余控制字符不入缓冲。
            if !c.is_control() || c == '\n' {
                line.push(c);
            }
            EditOutcome::Edited
        }
        Key::Backspace => {
            line.pop();
            EditOutcome::Edited
        }
        Key::Enter => {
            // #158：行尾奇数个 `\` → shell 续行（吞最后一个 `\`，插入 \n，不提交）。
            if trailing_backslash_continues(line) {
                line.pop(); // 吞最后一个 `\`
                line.push('\n');
                return EditOutcome::Edited;
            }
            // 提交即消费行缓冲（submitted 文本不残留，#94 走查发现）。
            let out = EditOutcome::Submitted(slash::parse(line));
            line.clear();
            out
        }
        Key::Esc => {
            line.clear();
            EditOutcome::Cancel
        }
        // #156：Ctrl+J = 插入换行（pi `tui.input.newLine`）；不提交。
        Key::CtrlJ => {
            line.push('\n');
            EditOutcome::Edited
        }
        Key::CtrlC => EditOutcome::Quit,
        // #136 TUI-4：折叠/展开键由会话层消费（行编辑语义上无动作）。
        Key::CtrlO | Key::CtrlT => EditOutcome::None,
        Key::Left | Key::Right | Key::Home | Key::End | Key::Up | Key::Down => EditOutcome::None,
        // #142 DOC-2：滚动键属**呈现层**（全屏文档视口 / 滚轮），行编辑语义上无动作
        // （regular 模式不拦截 ⇒ 落到这里，等价于「无动作」= #141 行为）。
        Key::PageUp | Key::PageDown | Key::CtrlHome | Key::CtrlEnd | Key::Wheel(_, _) => {
            EditOutcome::None
        }
        // #142 DOC-4：鼠标按下/拖动/释放/hover 属**呈现层**（全屏文档选区 / 滚动条），行编辑无动作。
        // backlog#2：检索键同属呈现层（备用屏转录搜索）——行编辑无动作。
        Key::MouseDown(_, _)
        | Key::MouseUp(_, _)
        | Key::MouseDrag(_, _)
        | Key::MouseMove(_, _)
        | Key::CtrlShiftF
        | Key::CtrlG
        | Key::CtrlShiftG => EditOutcome::None,
        // #149 P2/P3：Tab（选择器切作用域 / `/` 命令补全接受）由**会话层**消费——
        // 行编辑语义上无动作（不得把 Tab 字符塞进输入行）。
        Key::Tab => EditOutcome::None,
        // #112-P6f：粘贴标记由会话层消费，行编辑语义上无动作。
        Key::PasteStart | Key::PasteEnd => EditOutcome::None,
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

    /// #112-P6b LineEditor：光标插入位 + 左右/Home/End + 历史 + CJK 不劈。
    #[test]
    fn line_editor_cursor_and_history() {
        let mut e = LineEditor::new();
        for c in "你好".chars() {
            e.insert(c);
        }
        assert_eq!(e.text(), "你好");
        assert_eq!(e.pos(), 6); // 2 CJK × 3 字节
        // ← 到「你|好」中间（好 的字节头）。
        assert!(e.left());
        assert_eq!(e.pos(), 3);
        // 中间插入 X：你X好（劈位正确）。
        e.insert('X');
        assert_eq!(e.text(), "你X好");
        assert_eq!(e.pos(), 4); // 你(3) + X(1)
        // → 到尾。
        assert!(e.right());
        assert_eq!(e.pos(), e.text().len());
        assert!(!e.right(), "尾不再右移");
        // Home/End。
        e.home();
        assert_eq!(e.pos(), 0);
        assert!(!e.left(), "首不再左移");
        e.end();
        assert_eq!(e.pos(), e.text().len());
        // 退格删尾字符（End 在尾 ⇒ 删「好」）；再删 X；剩「你」。
        assert!(e.backspace());
        assert_eq!(e.text(), "你X");
        assert!(e.backspace());
        assert_eq!(e.text(), "你");
        // Home 后 right 到首字符之后，补回「X好」验证中间插入。
        e.home();
        assert!(e.right());
        e.insert('X');
        e.end();
        e.insert('好');
        assert_eq!(e.text(), "你X好");
        // 历史：提交两条 → ↑ 翻回 → ↓ 回草稿。
        assert!(matches!(e.submit(), Ok(slash::ParsedInput::Text(_))));
        let mut e2 = LineEditor::new();
        e2.insert('a');
        let _ = e2.submit();
        e2.insert('b');
        let _ = e2.submit();
        assert_eq!(e2.text(), "");
        assert!(e2.hist_up());
        assert_eq!(e2.text(), "b");
        assert!(e2.hist_up());
        assert_eq!(e2.text(), "a");
        assert!(!e2.hist_up(), "到顶");
        assert!(e2.hist_down());
        assert_eq!(e2.text(), "b");
        assert!(e2.hist_down());
        assert_eq!(e2.text(), "", "回草稿位");
        // Esc 清行不动历史。
        e2.insert('z');
        e2.clear();
        assert_eq!(e2.text(), "");
    }

    /// #112-P6b：prefix/suffix 视图 + 控制字符拒收 + 空历史翻阅边界。
    #[test]
    fn line_editor_views_and_guards() {
        let mut e = LineEditor::new();
        e.insert('a');
        e.insert('b');
        e.home();
        assert_eq!(e.prefix(), "");
        assert_eq!(e.suffix(), "ab");
        e.right();
        assert_eq!(e.prefix(), "a");
        assert_eq!(e.suffix(), "b");
        // 控制字符拒收（缓冲不变）。
        e.insert('\u{3}');
        assert_eq!(e.text(), "ab");
        // 空历史：上/下翻均无动作。
        let mut e2 = LineEditor::new();
        assert!(!e2.hist_up());
        assert!(!e2.hist_down());
        // 首字符退格边界。
        assert!(!e2.backspace());
    }

    /// #112-P6b：apply_key 方向键臂返回 None（编辑器语义不散落到旧接口）。
    #[test]
    fn apply_key_directions_are_noop() {
        let mut line = String::from("keep");
        for k in [
            Key::Left,
            Key::Right,
            Key::Home,
            Key::End,
            Key::Up,
            Key::Down,
        ] {
            assert_eq!(apply_key(&mut line, k), EditOutcome::None);
        }
        assert_eq!(line, "keep");
        assert_eq!(apply_key(&mut String::new(), Key::CtrlC), EditOutcome::Quit);
    }

    /// #112-P6b：提交去重（连续同条不重复入史）；空行不入史。
    #[test]
    fn line_editor_submit_dedup() {
        let mut e = LineEditor::new();
        e.insert('x');
        let _ = e.submit();
        e.insert('x');
        let _ = e.submit();
        e.insert('y');
        let _ = e.submit();
        let mut n = 0;
        while e.hist_up() {
            n += 1;
        }
        assert_eq!(n, 2, "去重后历史 2 条（x,y）");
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

    /// #156：Ctrl+J 插入换行（不提交）；Enter 提交时多行文本完整保留。
    #[test]
    fn ctrl_j_inserts_newline_not_submit() {
        let mut line = String::new();
        for c in "你好".chars() {
            apply_key(&mut line, Key::Char(c));
        }
        // Ctrl+J ⇒ 插入 \n（不提交）
        assert_eq!(apply_key(&mut line, Key::CtrlJ), EditOutcome::Edited);
        assert_eq!(line, "你好\n");
        // 续输入
        for c in "世界".chars() {
            apply_key(&mut line, Key::Char(c));
        }
        assert_eq!(line, "你好\n世界");
        // Enter ⇒ 提交（多行文本完整保留）
        match apply_key(&mut line, Key::Enter) {
            EditOutcome::Submitted(Ok(slash::ParsedInput::Text(t))) => assert_eq!(t, "你好\n世界"),
            other => panic!("{other:?}"),
        }
    }

    /// #156：LineEditor::insert 放行 '\n'（控制字符但例外）；backspace 删 '\n'。
    #[test]
    fn line_editor_insert_newline() {
        let mut ed = LineEditor::new();
        ed.insert('a');
        ed.insert('\n');
        ed.insert('b');
        assert_eq!(ed.text(), "a\nb");
        assert_eq!(ed.pos(), 3);
        // backspace 删 b
        assert!(ed.backspace());
        assert_eq!(ed.text(), "a\n");
        // backspace 删 \n
        assert!(ed.backspace());
        assert_eq!(ed.text(), "a");
    }

    /// #158：行尾单个 `\` + Enter → 续行（吞 `\`，插 \n，不提交）。
    #[test]
    fn backslash_enter_continues_line() {
        let mut line = String::from("echo hello \\");
        // `\` + Enter ⇒ Edited（不提交），\n 入缓冲，`\` 被吞
        assert_eq!(apply_key(&mut line, Key::Enter), EditOutcome::Edited);
        assert_eq!(line, "echo hello \n");
        // 续行后继续输入 + Enter 提交
        line.push_str("world");
        match apply_key(&mut line, Key::Enter) {
            EditOutcome::Submitted(Ok(slash::ParsedInput::Text(t))) => {
                assert_eq!(t, "echo hello \nworld");
            }
            other => panic!("{other:?}"),
        }
    }

    /// #158：行尾 `\\`（偶数）+ Enter → 不续行（转义 = 字面 `\`，正常提交）。
    #[test]
    fn double_backslash_enter_does_not_continue() {
        let mut line = String::from("path C:\\\\");
        // `\\` + Enter ⇒ Submitted（不续行）
        match apply_key(&mut line, Key::Enter) {
            EditOutcome::Submitted(Ok(slash::ParsedInput::Text(t))) => {
                assert_eq!(t, "path C:\\\\");
            }
            other => panic!("{other:?}"),
        }
    }

    /// #158：行尾奇数个反斜杠（3 个）→ 续行（吞最后一个，保留前两个 + 换行）。
    #[test]
    fn odd_backslashes_continue() {
        let mut line: String = "x".to_string();
        line.push_str("\\\\\\");
        assert_eq!(apply_key(&mut line, Key::Enter), EditOutcome::Edited);
        let mut expected: String = "x".to_string();
        expected.push_str("\\\\");
        expected.push('\n');
        assert_eq!(line, expected);
    }

    /// #158：`trailing_backslash_continues` helper 直测。
    #[test]
    fn trailing_backslash_helper() {
        assert!(trailing_backslash_continues("a\\")); // 1 = 奇
        assert!(!trailing_backslash_continues("a\\\\")); // 2 = 偶
        assert!(trailing_backslash_continues("a\\\\\\")); // 3 = 奇
        assert!(!trailing_backslash_continues("hello")); // 0 = 偶
        assert!(!trailing_backslash_continues("")); // 0 = 偶
    }

    /// CJK 字符判定覆盖各 Unicode 范围。
    #[test]
    fn is_cjk_char_ranges() {
        assert!(is_cjk_char('汉'));
        assert!(is_cjk_char('\u{3040}'), "平假名");
        assert!(is_cjk_char('\u{30a0}'), "片假名");
        assert!(is_cjk_char('\u{ac00}'), "韩文音节");
        assert!(is_cjk_char('\u{1100}'), "韩文字母");
        assert!(is_cjk_char('\u{3130}'), "韩文兼容");
        assert!(!is_cjk_char('a'));
        assert!(!is_cjk_char('1'));
    }

    /// LineEditor::clear 和 set_text。
    #[test]
    fn clear_and_set_text() {
        let mut e = LineEditor::new();
        e.insert('a');
        e.insert('b');
        e.clear();
        assert_eq!(e.text(), "");
        e.set_text("hello");
        assert_eq!(e.text(), "hello");
        assert_eq!(e.pos(), 5);
    }

    /// apply_key 各 no-op 分支。
    #[test]
    fn apply_key_noop_branches() {
        let mut line = String::from("keep");
        for k in [
            Key::Tab,
            Key::PasteStart,
            Key::PasteEnd,
            Key::Other,
            Key::Resize,
            Key::PageUp,
            Key::PageDown,
            Key::CtrlHome,
            Key::CtrlEnd,
            Key::Wheel(0, false),
            Key::MouseDown(0, 0),
            Key::MouseUp(0, 0),
            Key::MouseDrag(0, 0),
            Key::CtrlO,
            Key::CtrlT,
        ] {
            assert_eq!(apply_key(&mut line, k), EditOutcome::None);
        }
        assert_eq!(line, "keep");
    }

    /// LineEditor 左右边界。
    #[test]
    fn line_editor_left_right_boundaries() {
        let mut e = LineEditor::new();
        assert!(!e.left());
        e.insert('x');
        e.home();
        assert!(!e.left());
        e.end();
        assert!(!e.right());
    }

    /// LineEditor 历史草稿恢复。
    #[test]
    fn line_editor_history_draft_restore() {
        let mut e = LineEditor::new();
        e.insert('a');
        let _ = e.submit();
        e.insert('d');
        e.insert('r');
        e.insert('a');
        e.insert('f');
        e.insert('t');
        assert!(e.hist_up());
        assert_eq!(e.text(), "a");
        assert!(e.hist_down());
        assert_eq!(e.text(), "draft");
    }

    /// apply_key Backspace 删除最后一个字符。
    #[test]
    fn backspace_deletes_last_char() {
        let mut line = String::from("ab");
        assert_eq!(apply_key(&mut line, Key::Backspace), EditOutcome::Edited);
        assert_eq!(line, "a");
    }

    /// apply_key Char 控制字符不入缓冲。
    #[test]
    fn control_char_not_inserted() {
        let mut line = String::from("x");
        apply_key(&mut line, Key::Char('\u{3}'));
        assert_eq!(line, "x", "控制字符不入缓冲");
    }
}
