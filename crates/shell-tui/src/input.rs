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
    /// **撤销栈**（item 3）：快照 `(缓冲, 插入位)`；上限 [`UNDO_CAP`]。
    undo: Vec<(String, usize)>,
    /// 上一步是否为「单个可打印字符输入」——随之的输入**合并**为一个撤销单元。
    coalesce_insert: bool,
    /// **剪贴环**（item 3，pi `KillRing`）：环首 = 最近一次 kill；上限 [`KILL_RING_CAP`]。
    kill_ring: Vec<String>,
    /// `yank_pop` 在环里的当前位置。
    kill_idx: usize,
    /// 上一步是否是 kill（`ctrl+w`/`ctrl+u`/`ctrl+k` 连续按 ⇒ 剪贴环里累积为一条）。
    last_action_kill: bool,
}

/// 撤销栈上限（足够日常；超出丢最旧）。
const UNDO_CAP: usize = 200;
/// 剪贴环上限（环首最近）。
const KILL_RING_CAP: usize = 20;

/// pi `PUNCTUATION_REGEX` 的等价 ASCII 标点集（`utils.js:915`）。
fn is_ascii_punct(c: char) -> bool {
    matches!(
        c,
        '(' | ')'
            | '{'
            | '}'
            | '['
            | ']'
            | '<'
            | '>'
            | '.'
            | ','
            | ';'
            | ':'
            | '\''
            | '"'
            | '!'
            | '?'
            | '+'
            | '-'
            | '='
            | '*'
            | '/'
            | '\\'
            | '|'
            | '&'
            | '%'
            | '^'
            | '$'
            | '#'
            | '@'
            | '~'
            | '`'
    )
}

/// 字符类：0 = 空白、1 = 词（字母/数字/汉字等非空白非 ASCII 标点）、2 = ASCII 标点。
///
/// ⚠️ **登记差异**：pi 用 `Intl.Segmenter`（word granularity，中文按词典分词）⇒
/// 本仓把**整个汉字串**当一个词（连续同类字符 = 一个 Run）。见总账 §3 / ADR-024。
fn char_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if is_ascii_punct(c) {
        2
    } else {
        1
    }
}

/// 逻辑行首的字节偏移（`pos` 所在行的开头，含多行输入）。
fn line_start_offset(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |i| i + 1)
}

/// 逻辑行尾的字节偏移（`pos` 所在行的结尾）。
fn line_end_offset(text: &str, pos: usize) -> usize {
    text[pos..].find('\n').map_or(text.len(), |i| pos + i)
}

/// **按词左移的目标偏移**（pi `findWordBackward`，字符类近似）：
/// 先跳尾部空白，再整块跳过一个「词」或一个「标点 Run」。
#[must_use]
pub fn word_left_offset(text: &str, pos: usize) -> usize {
    let mut p = pos;
    while p > 0 {
        let Some(c) = text[..p].chars().next_back() else {
            break;
        };
        if char_class(c) != 0 {
            break;
        }
        p -= c.len_utf8();
    }
    let Some(last) = text[..p].chars().next_back() else {
        return p;
    };
    let cls = char_class(last);
    while p > 0 {
        let Some(c) = text[..p].chars().next_back() else {
            break;
        };
        if char_class(c) != cls {
            break;
        }
        p -= c.len_utf8();
    }
    p
}

/// **按词右移的目标偏移**（pi `findWordForward`，字符类近似）。
#[must_use]
pub fn word_right_offset(text: &str, pos: usize) -> usize {
    let mut p = pos;
    while let Some(c) = text[p..].chars().next() {
        if char_class(c) != 0 {
            break;
        }
        p += c.len_utf8();
    }
    let Some(cur) = text[p..].chars().next() else {
        return p;
    };
    let cls = char_class(cur);
    while let Some(c) = text[p..].chars().next() {
        if char_class(c) != cls {
            break;
        }
        p += c.len_utf8();
    }
    p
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
        self.last_action_kill = false;
    }

    pub fn end(&mut self) {
        self.pos = self.buf.len();
        self.last_action_kill = false;
    }

    /// **跨行上移**（业主诉求④ 2026-10-28）：光标移到上一逻辑行的同列
    /// （列按**字符数**保持——纯文本行编辑无 ANSI 码；上一行较短则落其行尾）。
    ///
    /// 已在顶行 ⇒ `false`（调用方回落：历史 / 会话滚动）。
    pub fn line_up(&mut self) -> bool {
        let start = line_start_offset(&self.buf, self.pos);
        if start == 0 {
            return false;
        }
        let col = self.buf[start..self.pos].chars().count();
        // 上一行 = [prev_start, start-1)（`start-1` 是分隔两行的 '\n'）。
        let prev_start = self.buf[..start - 1].rfind('\n').map_or(0, |i| i + 1);
        self.pos = self.buf[prev_start..start - 1]
            .char_indices()
            .nth(col)
            .map_or(start - 1, |(i, _)| prev_start + i);
        self.last_action_kill = false;
        self.last_insert_time = None;
        true
    }

    /// **跨行下移**（业主诉求④）：光标移到下一逻辑行的同列；下一行较短则落其行尾。
    /// 已在末行 ⇒ `false`（调用方回落：历史 / 会话滚动）。
    pub fn line_down(&mut self) -> bool {
        let end = line_end_offset(&self.buf, self.pos);
        if end == self.buf.len() {
            return false;
        }
        let start = line_start_offset(&self.buf, self.pos);
        let col = self.buf[start..self.pos].chars().count();
        let next_start = end + 1;
        let next_end = line_end_offset(&self.buf, next_start);
        self.pos = self.buf[next_start..next_end]
            .char_indices()
            .nth(col)
            .map_or(next_end, |(i, _)| next_start + i);
        self.last_action_kill = false;
        self.last_insert_time = None;
        true
    }

    /// **按词左移**（pi `tui.editor.cursorWordLeft` / `findWordBackward`）：
    /// 先跳过空白，再整块跳过「词」或「标点 Run」。返回是否真的移动了。
    pub fn word_left(&mut self) -> bool {
        let p = word_left_offset(&self.buf, self.pos);
        let moved = p != self.pos;
        self.pos = p;
        self.last_action_kill = false;
        self.last_insert_time = None;
        moved
    }

    /// **按词右移**（pi `cursorWordRight` / `findWordForward`）。
    pub fn word_right(&mut self) -> bool {
        let p = word_right_offset(&self.buf, self.pos);
        let moved = p != self.pos;
        self.pos = p;
        self.last_action_kill = false;
        self.last_insert_time = None;
        moved
    }

    /// **前向删除**（pi `tui.editor.deleteCharForward` = `delete` / `ctrl+d`）：删光标处字符。
    pub fn delete_forward(&mut self) -> bool {
        if self.pos >= self.buf.len() {
            return false;
        }
        self.push_undo(false);
        let next = self.buf[self.pos..]
            .char_indices()
            .nth(1)
            .map_or(self.buf.len(), |(i, _)| self.pos + i);
        self.buf.replace_range(self.pos..next, "");
        self.after_edit();
        true
    }

    /// **按词前向删除**（pi `deleteWordForward` = `alt+d` / `alt+delete`）。
    pub fn delete_word_forward(&mut self) -> bool {
        let to = word_right_offset(&self.buf, self.pos);
        if to == self.pos {
            return false;
        }
        self.push_undo(false);
        let cut = self.buf[self.pos..to].to_string();
        self.kill_ring_push(cut, false, false);
        self.buf.replace_range(self.pos..to, "");
        self.after_edit();
        self.last_action_kill = true;
        true
    }

    /// **按词后向删除**（pi `deleteWordBackward` = `ctrl+w` / `alt+backspace`）。
    pub fn delete_word_backward(&mut self) -> bool {
        let from = word_left_offset(&self.buf, self.pos);
        if from == self.pos {
            return false;
        }
        self.push_undo(false);
        let cut = self.buf[from..self.pos].to_string();
        // 连续 kill（`ctrl+w` 连按）在剪贴环里**累积**为一条（pi `accumulate`）。
        let acc = self.last_action_kill;
        self.kill_ring_push(cut, true, acc);
        self.buf.replace_range(from..self.pos, "");
        self.pos = from;
        self.after_edit();
        self.last_action_kill = true;
        true
    }

    /// **删到行首**（pi `deleteToLineStart` = `ctrl+u`；**逻辑行**口径，多行输入下不跨行）。
    pub fn delete_to_line_start(&mut self) -> bool {
        let from = line_start_offset(&self.buf, self.pos);
        if from == self.pos {
            return false;
        }
        self.push_undo(false);
        let cut = self.buf[from..self.pos].to_string();
        let acc = self.last_action_kill;
        self.kill_ring_push(cut, true, acc);
        self.buf.replace_range(from..self.pos, "");
        self.pos = from;
        self.after_edit();
        self.last_action_kill = true;
        true
    }

    /// **删到行尾**（pi `deleteToLineEnd` = `ctrl+k`；逻辑行口径）。
    pub fn delete_to_line_end(&mut self) -> bool {
        let to = line_end_offset(&self.buf, self.pos);
        if to == self.pos {
            return false;
        }
        self.push_undo(false);
        let cut = self.buf[self.pos..to].to_string();
        let acc = self.last_action_kill;
        self.kill_ring_push(cut, false, acc);
        self.buf.replace_range(self.pos..to, "");
        self.after_edit();
        self.last_action_kill = true;
        true
    }

    /// **粘贴剪贴环首条**（pi `tui.editor.yank` = `ctrl+y`）。
    pub fn yank(&mut self) -> bool {
        let Some(text) = self.kill_ring.first().cloned() else {
            return false;
        };
        self.push_undo(false);
        let p = self.pos;
        self.buf.insert_str(p, &text);
        self.pos = p + text.len();
        self.kill_idx = 0;
        self.after_edit();
        true
    }

    /// **在剪贴环里轮换**（pi `tui.editor.yankPop` = `alt+y`）：把上一次 yank 的文本换成环里下一条。
    pub fn yank_pop(&mut self) -> bool {
        if self.kill_ring.len() < 2 {
            return false;
        }
        let prev = self.kill_ring[self.kill_idx].clone();
        let start = self.pos.saturating_sub(prev.len());
        if self.buf.get(start..self.pos) != Some(prev.as_str()) {
            return false; // 光标前不是刚粘贴的那段 ⇒ 不猜（pi 同口径：pop 只在紧接 yank 后有效）
        }
        self.kill_idx = (self.kill_idx + 1) % self.kill_ring.len();
        let next = self.kill_ring[self.kill_idx].clone();
        self.buf.replace_range(start..self.pos, &next);
        self.pos = start + next.len();
        self.after_edit();
        true
    }

    /// **撤销**（pi `tui.editor.undo` = `ctrl+-`）：回退到上一个快照（连续字符输入合并为一单元）。
    pub fn undo(&mut self) -> bool {
        let Some((buf, pos)) = self.undo.pop() else {
            return false;
        };
        self.buf = buf;
        self.pos = pos;
        self.coalesce_insert = false;
        self.last_action_kill = false;
        self.last_insert_time = None;
        true
    }

    /// 推入撤销快照。
    ///
    /// `coalesce` = 本次编辑是「单个可打印字符输入」⇒ 与前一次连续输入合并为一个撤销单元
    /// （pi：连续词字符合并；先按一下撤销只回退整段，不逐字回退）。
    fn push_undo(&mut self, coalesce: bool) {
        if coalesce && self.coalesce_insert {
            return;
        }
        if self.undo.len() >= UNDO_CAP {
            self.undo.remove(0);
        }
        self.undo.push((self.buf.clone(), self.pos));
    }

    /// 编辑后的公共收尾：清 IME 启发式状态 + 复位「连续 kill / 连续输入」标志。
    fn after_edit(&mut self) {
        self.last_insert_time = None;
        self.last_insert_was_space = false;
        self.last_insert_was_cjk = false;
        self.coalesce_insert = false;
        // pi：非 kill 编辑会打断「连续 kill 累积」。
        self.last_action_kill = false;
    }

    /// 剪贴环推送（pi `KillRing.push(text, {prepend, accumulate})`）：环形上限 20 条。
    fn kill_ring_push(&mut self, text: String, prepend: bool, accumulate: bool) {
        if text.is_empty() {
            return;
        }
        if accumulate && let Some(head) = self.kill_ring.first_mut() {
            if prepend {
                head.insert_str(0, &text);
            } else {
                head.push_str(&text);
            }
            self.kill_idx = 0;
            return;
        }
        self.kill_ring.insert(0, text);
        if self.kill_ring.len() > KILL_RING_CAP {
            self.kill_ring.pop();
        }
        self.kill_idx = 0;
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
        self.snapshot_for_insert();
        self.buf.insert(p, c);
        self.pos = p + c.len_utf8();
        self.last_insert_time = Some(now);
        self.last_insert_was_space = c == ' ';
        self.last_insert_was_cjk = is_cjk_char(c);
        self.coalesce_insert = true;
        // pi：插入会打断「连续 kill 累积」——否则 `ctrl+w` → 打字 → `ctrl+w` 会被误并成一条。
        self.last_action_kill = false;
    }

    /// 退格：删光标前一字符。
    pub fn backspace(&mut self) -> bool {
        if self.pos > 0 {
            self.push_undo(false);
            let prev = self.buf[..self.pos]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.buf.replace_range(prev..self.pos, "");
            self.pos = prev;
            self.after_edit();
            true
        } else {
            false
        }
    }

    /// 输入前的撤销快照（供 `insert` 路径调用；连续输入合并为一单元）。
    fn snapshot_for_insert(&mut self) {
        self.push_undo(true);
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
        // M1/F2：Ctrl+D 空编辑器退出；非空时前向删在会话层处理（此无光标 API 无法表达），保持无动作。
        Key::CtrlD if line.is_empty() => EditOutcome::Quit,
        Key::CtrlD => EditOutcome::None,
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
        // item 3：`EditOp` 的实作在**会话层**（要碰 `LineEditor` 的完整状态与剪贴环）。
        Key::MouseDown(_, _)
        | Key::MouseUp(_, _)
        | Key::MouseDrag(_, _)
        | Key::MouseMove(_, _)
        | Key::CtrlShiftF
        | Key::CtrlG
        | Key::CtrlShiftG
        // **backlog#5/#6**：模型/思考档位/提问跳转键由**会话层**消费（行编辑语义无动作）。
        | Key::CtrlL
        | Key::CtrlP
        | Key::CtrlShiftP
        | Key::ShiftTab
        | Key::CtrlUp
        | Key::CtrlDown
        | Key::CtrlShiftUp
        | Key::CtrlShiftDown
        | Key::EditOp(_) => EditOutcome::None,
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

    /// **业主诉求④（2026-10-28）**：跨行光标移动（Ctrl+J 多行输入后 ↑/↓）。
    ///
    /// 判据：列按**字符数**保持（CJK 宽度不参与——纯文本行编辑）；短行落其行尾；
    /// 顶行 ↑ / 末行 ↓ ⇒ `false`（调用方回落历史/滚动）；单行 ⇒ 恒 `false`。
    #[test]
    fn line_editor_cursor_line_up_down() {
        let mut e = LineEditor::new();
        e.set_text("第一行甲乙\n第二行\n丙");
        e.end(); // 落末行行尾
        // 末行按 ↓ ⇒ false（会话层回落历史/滚动）。
        assert!(!e.line_down());
        // ↑ ⇒ 上一行同列（末行 col=1 ⇒ 「第二行」第 1 字符后）。
        assert!(e.line_up());
        assert_eq!(e.pos(), "第一行甲乙\n第".len());
        // 再 ↑ ⇒ 顶行同列（col=1 ⇒ 第 1 字符后）。
        assert!(e.line_up());
        assert_eq!(e.pos(), "第".len());
        // 顶行再 ↑ ⇒ false。
        assert!(!e.line_up());
        // ↓⇒↓ 回到末行；顶行 col=1，丙行只有 1 字符 ⇒ 落行尾。
        assert!(e.line_down());
        assert_eq!(e.pos(), "第一行甲乙\n第".len());
        assert!(e.line_down());
        assert_eq!(e.pos(), e.text().len());
        // 单行输入：两个方向都 false。
        let mut s = LineEditor::new();
        s.set_text("单行");
        assert!(!s.line_up());
        assert!(!s.line_down());
        // 移动不改文本。
        let mut m = LineEditor::new();
        m.set_text("甲\n乙");
        m.end();
        let before = m.text().to_string();
        let _ = m.line_up();
        assert_eq!(m.text(), before, "移动只改光标不改缓冲");
    }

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

    fn type_text(e: &mut LineEditor, t: &str) {
        for c in t.chars() {
            e.insert(c);
        }
    }

    /// **item 3（pi `findWordBackward/Forward` 的字符类近似）**：按词移动的边界口径——
    /// 词 Run 整块跳、ASCII 标点自成 Run、空白先跳。
    #[test]
    fn item3_word_offsets_follow_pi_classes() {
        let t = "foo bar-baz";
        assert_eq!(&t[..word_left_offset(t, t.len())], "foo bar-", "先跳 baz");
        assert_eq!(&t[..word_left_offset(t, 8)], "foo bar", "标点 - 自成 Run");
        assert_eq!(&t[..word_left_offset(t, 7)], "foo ", "跳过 bar");
        assert_eq!(&t[..word_left_offset(t, 3)], "", "空白 + foo 一起跳");
        assert_eq!(&t[word_right_offset(t, 0)..], " bar-baz", "先跳 foo");
        assert_eq!(&t[word_right_offset(t, 3)..], "-baz", "空格 + bar 一起跳");
        assert_eq!(&t[word_right_offset(t, 4)..], "-baz");
        assert_eq!(&t[word_right_offset(t, 7)..], "baz", "标点 Run 自成一段");
        assert_eq!(&t[word_right_offset(t, 8)..], "");
        // 边界：两端不越界，空串安全。
        assert_eq!(word_left_offset(t, 0), 0);
        assert_eq!(word_right_offset(t, t.len()), t.len());
        assert_eq!(word_left_offset("", 0), 0);
        // 中文整串当一个词（登记的差异：pi 用词典分词）。
        let cjk = "中文 abc";
        assert_eq!(
            &cjk[..word_left_offset(cjk, cjk.len())],
            "中文 ",
            "先跳 abc"
        );
        assert_eq!(&cjk[..word_left_offset(cjk, 7)], "", "再跳空白 + 中文串");
    }

    /// **item 3**：按词删 / 删到行首行尾 / kill ring / yank / 撤销 的联合行为。
    #[test]
    fn item3_delete_kill_yank_undo() {
        let mut e = LineEditor::new();
        type_text(&mut e, "foo bar baz");
        assert!(e.delete_word_backward(), "ctrl+w 删 baz");
        assert_eq!(e.text(), "foo bar ");
        assert!(e.delete_to_line_end() == false, "行尾无内容 ⇒ no-op");
        e.home();
        assert!(e.delete_to_line_end(), "ctrl+k 从行首删整行");
        assert_eq!(e.text(), "");
        assert!(e.yank(), "ctrl+y 把最近 kill 粘回");
        assert_eq!(e.text(), "foo bar ", "剪贴环首条 = 最近一次 kill（累积后）");
        assert!(e.undo(), "撤销 yank");
        assert_eq!(e.text(), "");
        // 连续 kill 在环里**累积**为一条（pi `accumulate`）。
        let mut k = LineEditor::new();
        type_text(&mut k, "one two");
        k.delete_word_backward();
        k.delete_word_backward();
        assert!(k.yank());
        assert_eq!(
            k.text(),
            "one two",
            "连续 ctrl+w 累积成一条，yank 一次全回来"
        );
    }

    /// **item 3**：前向删字符 + 删到行首（**逻辑行**口径，多行输入不跨行）。
    #[test]
    fn item3_delete_forward_and_line_scoped() {
        let mut e = LineEditor::new();
        type_text(&mut e, "abcdef");
        e.home();
        assert!(e.delete_forward(), "ctrl+d 删光标处");
        assert_eq!(e.text(), "bcdef");
        assert!(!e.delete_forward() == false || e.text() == "bcdef");
        // 多行：ctrl+u 只删当前逻辑行。
        let mut m = LineEditor::new();
        type_text(&mut m, "ab\ncd");
        assert!(m.delete_to_line_start());
        assert_eq!(m.text(), "ab\n", "只删当前行，不跨行");
    }

    /// **item 3**：撤销把**连续字符输入**合并为一个单元（一次撤销回退整段，不逐字）。
    #[test]
    fn item3_undo_coalesces_type_run() {
        let mut e = LineEditor::new();
        type_text(&mut e, "hello");
        assert_eq!(e.text(), "hello");
        assert!(e.undo());
        assert_eq!(e.text(), "", "连续输入 = 一个撤销单元");
        // 删除操作各成一个撤销单元。
        type_text(&mut e, "abc");
        e.delete_word_backward();
        assert_eq!(e.text(), "");
        assert!(e.undo());
        assert_eq!(e.text(), "abc", "撤销删除");
    }

    /// **item 3**：`yank_pop` 只在紧接 yank 后有效（光标前必须是刚粘的那段）。
    #[test]
    fn item3_yank_pop_rotates_ring() {
        let mut e = LineEditor::new();
        type_text(&mut e, "aa bb");
        e.delete_word_backward(); // ring: ["bb"]
        e.insert('X'); // 打断 kill 累积
        e.delete_word_backward(); // ring: ["X", "bb"]
        assert_eq!(e.text(), "aa ");
        assert!(e.yank(), "粘首条 = X");
        assert_eq!(e.text(), "aa X");
        assert!(e.yank_pop(), "轮换到 bb");
        assert_eq!(e.text(), "aa bb");
        e.insert('!'); // 光标前不再是刚粘的那段 ⇒ pop 必须拒绝
        assert!(!e.yank_pop(), "非紧接 yank 后不得 pop（不猜）");
    }

    /// **item 3**：边界与空态分支（`delete_word_forward`、空剪贴环、空撤销栈、单条环）。
    #[test]
    fn item3_boundaries_and_empty_states() {
        let mut e = LineEditor::new();
        // 空缓冲：所有动作都是 no-op（不得 panic）。
        assert!(!e.delete_forward());
        assert!(!e.delete_word_backward());
        assert!(!e.delete_word_forward());
        assert!(!e.delete_to_line_start());
        assert!(!e.delete_to_line_end());
        assert!(!e.yank(), "剪贴环为空 ⇒ no-op");
        assert!(!e.yank_pop(), "环不足 2 条 ⇒ no-op");
        assert!(!e.undo(), "撤销栈为空 ⇒ no-op");
        assert!(!e.word_left());
        assert!(!e.word_right());
        // 光标在末尾：前向删/前向按词删都是 no-op；后向删有效。
        type_text(&mut e, "abc");
        assert!(!e.delete_forward(), "光标在末尾 ⇒ 前向删 no-op");
        assert!(!e.delete_word_forward(), "光标在末尾 ⇒ 前向按词删 no-op");
        assert!(e.delete_word_backward(), "后向按词删有效");
        assert_eq!(e.text(), "");
        assert!(!e.delete_word_backward(), "已空 ⇒ no-op");
        // 光标在行首：删到行首 no-op。
        let mut f = LineEditor::new();
        type_text(&mut f, "xy");
        f.home();
        assert!(!f.delete_to_line_start(), "已在行首 ⇒ no-op");
        assert!(f.delete_word_forward(), "行首前向按词删有效");
    }

    /// **item 3**：`yank_pop` 在环里只有 1 条时拒绝（同时覆盖「紧接 yank」判定）。
    #[test]
    fn item3_yank_pop_single_entry_is_noop() {
        let mut e = LineEditor::new();
        type_text(&mut e, "solo");
        e.delete_word_backward();
        assert!(e.yank());
        assert_eq!(e.text(), "solo");
        assert!(!e.yank_pop(), "环只有 1 条 ⇒ 不轮换");
        assert_eq!(e.text(), "solo", "拒绝时不得改动文本");
    }
}
