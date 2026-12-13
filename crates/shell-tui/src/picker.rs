//! **#149 P2**：通用**键盘选择器**（纯逻辑，可测；`/resume` 与 `/model` 共用）。
//!
//! 口径来源 = pi `SessionList` / 模型选择器实测（`dist/bundle/chunks/chunk-H33F2TZD.js`）：
//!
//! - 窗口大小 **`maxVisible = 10`**（两处均如此），窗口起点
//!   `start = clamp(sel - maxVisible/2, 0, len - maxVisible)`（选中项居中，夹在两端）；
//! - `↑`/`↓` 移动选中；`Enter` 接受；`Esc` 取消；
//! - **`Tab` = 切换作用域**（pi 会话列表空态文案 `Press Tab to view all.`）；
//! - 列表不可用（无候选）⇒ **如实显示空态**，不装样子。
//!
//! 本模块**不碰 IO、不碰终端**：调用方给候选与按键，取回结局与要画的行。

use crate::backend::Key;

/// 一条候选：`label` 主串 + 可选 `detail`（右侧弱化信息，如「12 条」/`ctx 200k`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// 主串（左，选中标记之后）。
    pub label: String,
    /// 附属信息（右，可空）。
    pub detail: Option<String>,
}

impl Item {
    /// 只带主串的候选。
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: None,
        }
    }

    /// 追加附属信息。
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// 选择器对一次按键的回应（调用方据此改状态/执行动作）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// 吞掉该键（选中项移动、无候选等）。
    None,
    /// 接受第 `i` 项。
    Accept(usize),
    /// 取消（`Esc`）。
    Cancel,
    /// `Tab`：请求**切换作用域**（调用方重建候选；`scope_toggle = false` 时为 [`Outcome::None`]）。
    ToggleScope,
}

/// 窗口大小（pi `SessionList` 与模型选择器均 `maxVisible = 10`）。
pub const MAX_VISIBLE: usize = 10;

/// 键盘选择器状态机（见模块头注释）。
#[derive(Debug)]
pub struct Picker {
    title: String,
    items: Vec<Item>,
    sel: usize,
    /// `Tab` 是否有效（会话列表 = 是；模型列表 = 否）。
    scope_toggle: bool,
    /// 作用于切换时调用方要换的那个「作用域名」（画在提示行里，如 `全部会话`/`本工作区`）。
    scope_next: Option<String>,
}

impl Picker {
    /// 新建（`title` = 列表标题；`scope_next` = 按 `Tab` 会切到的目标名，`None` ⇒ `Tab` 无效）。
    #[must_use]
    pub fn new(title: impl Into<String>, items: Vec<Item>, scope_next: Option<String>) -> Self {
        Self {
            title: title.into(),
            items,
            sel: 0,
            scope_toggle: scope_next.is_some(),
            scope_next,
        }
    }

    /// 候选条数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// 无候选。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 当前选中项下标。
    #[must_use]
    pub fn selected_index(&self) -> usize {
        self.sel
    }

    /// 当前选中项。
    #[must_use]
    pub fn selected(&self) -> Option<&Item> {
        self.items.get(self.sel)
    }

    /// 直接定位选中项（夹进范围）——打开列表时对准「当前值」（pi 同）。
    pub fn select(&mut self, i: usize) {
        self.sel = i.min(self.items.len().saturating_sub(1));
    }

    /// 换一批候选（`Tab` 切作用域后用；选中项夹进新范围）。
    pub fn set_items(&mut self, items: Vec<Item>) {
        self.items = items;
        self.sel = self.sel.min(self.items.len().saturating_sub(1));
    }

    /// 换标题（作用域变了，标题要跟着说真话）。
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// 取候选（测试/调用方需要遍历时）。
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// 处理一次按键。
    pub fn on_key(&mut self, key: &Key) -> Outcome {
        match key {
            Key::Up => {
                self.sel = self.sel.saturating_sub(1);
                Outcome::None
            }
            Key::Down => {
                if self.sel + 1 < self.items.len() {
                    self.sel += 1;
                }
                Outcome::None
            }
            // pi：`pageUp`/`pageDown` 按窗口步长翻页。
            Key::PageUp => {
                self.sel = self.sel.saturating_sub(MAX_VISIBLE);
                Outcome::None
            }
            Key::PageDown => {
                self.sel = (self.sel + MAX_VISIBLE).min(self.items.len().saturating_sub(1));
                Outcome::None
            }
            Key::Home | Key::CtrlHome => {
                self.sel = 0;
                Outcome::None
            }
            Key::End | Key::CtrlEnd => {
                self.sel = self.items.len().saturating_sub(1);
                Outcome::None
            }
            Key::Enter => {
                if self.items.is_empty() {
                    Outcome::None
                } else {
                    Outcome::Accept(self.sel)
                }
            }
            Key::Esc => Outcome::Cancel,
            Key::Tab if self.scope_toggle => Outcome::ToggleScope,
            _ => Outcome::None,
        }
    }

    /// 可见窗口 `[start, end)`（pi 居中夹紧公式）。
    #[must_use]
    pub fn window(&self) -> (usize, usize) {
        let len = self.items.len();
        if len <= MAX_VISIBLE {
            return (0, len);
        }
        let start = self
            .sel
            .saturating_sub(MAX_VISIBLE / 2)
            .min(len - MAX_VISIBLE);
        (start, start + MAX_VISIBLE)
    }

    /// 画成若干行（宽 `width`，**已按显示列截断**；选中行**铺满整行**）。
    ///
    /// `sel_sgr` = 选中行的 SGR 参数串（pi `selectedBg` 底色，由调用方从主题取；空串
    /// ⇒ 回落反显 `7`——降级/无主题时仍是「一行条」）。
    ///
    /// 调用方须把这些行接到「输入框上方」的内容区（本仓 = `FrameCtx.text` 尾部）。
    #[must_use]
    pub fn lines(&self, width: usize, sel_sgr: &str) -> Vec<String> {
        let w = width.max(8);
        let mut out = Vec::with_capacity(MAX_VISIBLE + 4);
        out.push(header(&self.title, w));
        if self.items.is_empty() {
            out.push(crate::render::truncate_cols(
                crate::strs::PICKER_EMPTY.current(),
                w,
            ));
        }
        let (start, end) = self.window();
        if start > 0 {
            out.push(crate::render::truncate_cols(
                &crate::strs::PICKER_MORE_ABOVE
                    .current()
                    .replace("{n}", &start.to_string()),
                w,
            ));
        }
        for (i, it) in self.items[start..end].iter().enumerate() {
            let idx = start + i;
            let mark = if idx == self.sel { "▸ " } else { "  " };
            let mut body = format!("  {mark}{}", it.label);
            if let Some(d) = &it.detail {
                body.push_str("  ");
                body.push_str(d);
            }
            let body = crate::render::truncate_cols(&body, w);
            if idx == self.sel {
                // 反显整行（铺满 ⇒ 像 pi 的选中条）。
                // 选中条：pi 用 `selectedBg` 底色（深/浅主题下都是**蓝底**），不是反显。
                let sgr = if sel_sgr.is_empty() { "7" } else { sel_sgr };
                out.push(format!(
                    "\u{1b}[{sgr}m{}\u{1b}[0m",
                    crate::render::pad_to_width(&body, w)
                ));
            } else {
                out.push(body);
            }
        }
        if end < self.items.len() {
            out.push(crate::render::truncate_cols(
                &crate::strs::PICKER_MORE_BELOW
                    .current()
                    .replace("{n}", &(self.items.len() - end).to_string()),
                w,
            ));
        }
        // 提示行同样**不得溢出**（窄屏实测：不裁就撑破帧宽）。
        out.push(crate::render::truncate_cols(&self.hint(), w));
        out
    }

    /// 提示行（按键说明；`Tab` 有作用域才提）。
    ///
    /// **T6-1**：`scope_next` 是 Tab 切换后的**目标作用域名**，语言相关
    /// （zh「全部工作区」/ en "all workspaces"）——故由**调用方**按生效语言传入。
    #[must_use]
    pub fn hint(&self) -> String {
        use crate::strs::{PICKER_HINT, PICKER_HINT_EMPTY, PICKER_HINT_TAB};
        match (&self.scope_next, self.items.is_empty()) {
            (Some(next), _) => PICKER_HINT_TAB.current().replace("{t}", next),
            (None, true) => PICKER_HINT_EMPTY.current().to_string(),
            (None, false) => PICKER_HINT.current().to_string(),
        }
    }
}

/// 列表标题行：`── {title} ──…`（宽度不够就截断，不溢出）。
fn header(title: &str, width: usize) -> String {
    let lead = format!("── {title} ");
    let mut s = lead.clone();
    while crate::render::visible_cols(&s) < width {
        s.push('─');
    }
    crate::render::truncate_cols(&s, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<Item> {
        (0..n).map(|i| Item::new(format!("项{i}"))).collect()
    }

    #[test]
    fn up_down_moves_and_clamps() {
        let mut p = Picker::new("测试", items(3), None);
        assert_eq!(p.selected_index(), 0);
        assert_eq!(p.on_key(&Key::Up), Outcome::None, "首项再上 ⇒ 不动");
        assert_eq!(p.selected_index(), 0);
        assert_eq!(p.on_key(&Key::Down), Outcome::None);
        assert_eq!(p.selected_index(), 1);
        p.on_key(&Key::Down);
        p.on_key(&Key::Down);
        assert_eq!(p.selected_index(), 2, "末项再下 ⇒ 夹住");
        assert_eq!(p.selected().map(|i| i.label.as_str()), Some("项2"));
    }

    #[test]
    fn enter_accepts_selected_and_esc_cancels() {
        let mut p = Picker::new("测试", items(3), None);
        p.on_key(&Key::Down);
        assert_eq!(p.on_key(&Key::Enter), Outcome::Accept(1));
        assert_eq!(p.on_key(&Key::Esc), Outcome::Cancel);
    }

    #[test]
    fn empty_has_no_accept() {
        let _lock = crate::strs::test_lock_lang();
        let mut p = Picker::new("空", Vec::new(), None);
        assert!(p.is_empty());
        assert_eq!(
            p.on_key(&Key::Enter),
            Outcome::None,
            "空列表 Enter 不得「接受第 0 项」"
        );
        assert_eq!(p.on_key(&Key::Down), Outcome::None);
        let lines = p.lines(20, "");
        assert!(lines.iter().any(|l| l.contains("无候选")), "{lines:?}");
        assert!(p.hint().contains("Esc 取消"));
    }

    #[test]
    fn select_clamps_to_range() {
        let mut p = Picker::new("测试", items(3), None);
        p.select(2);
        assert_eq!(p.selected_index(), 2);
        p.select(99);
        assert_eq!(p.selected_index(), 2, "越界夹紧");
        let mut e = Picker::new("空", Vec::new(), None);
        e.select(3);
        assert_eq!(e.selected_index(), 0, "空列表不 panic");
    }

    #[test]
    fn tab_toggles_scope_only_when_enabled() {
        let _lock = crate::strs::test_lock_lang();
        let mut p = Picker::new("会话", items(2), Some("全部会话".into()));
        assert_eq!(p.on_key(&Key::Tab), Outcome::ToggleScope);
        assert!(p.hint().contains("Tab 全部会话"));
        let mut q = Picker::new("模型", items(2), None);
        assert_eq!(q.on_key(&Key::Tab), Outcome::None, "无作用域 ⇒ Tab 无效");
        assert!(!q.hint().contains("Tab "));
    }

    #[test]
    fn page_home_end_jump() {
        let mut p = Picker::new("测试", items(30), None);
        p.on_key(&Key::PageDown);
        assert_eq!(p.selected_index(), 10);
        p.on_key(&Key::PageUp);
        assert_eq!(p.selected_index(), 0);
        p.on_key(&Key::End);
        assert_eq!(p.selected_index(), 29);
        assert_eq!(p.on_key(&Key::Enter), Outcome::Accept(29));
        p.on_key(&Key::Home);
        assert_eq!(p.selected_index(), 0);
    }

    /// pi `updateList`：窗口起点 `clamp(sel - maxVisible/2, 0, len - maxVisible)`。
    #[test]
    fn window_centers_selection_like_pi() {
        let _lock = crate::strs::test_lock_lang();
        let mut p = Picker::new("测试", items(30), None);
        assert_eq!(p.window(), (0, 10), "首项 ⇒ 从头开窗");
        p.on_key(&Key::PageDown);
        assert_eq!(p.window(), (5, 15), "第 10 项居中");
        p.on_key(&Key::End);
        assert_eq!(p.window(), (20, 30), "末项 ⇒ 贴尾");
        // 候选不足一屏 ⇒ 全量、不画上下提示。
        let small = Picker::new("测试", items(3), None);
        assert_eq!(small.window(), (0, 3));
        let lines = small.lines(30, "");
        assert!(!lines.iter().any(|l| l.contains("还有")), "{lines:?}");
    }

    #[test]
    fn lines_mark_selection_and_truncate_wide_input() {
        let _lock = crate::strs::test_lock_lang();
        let mut p = Picker::new("会话（本工作区）", items(2), Some("全部会话".into()));
        p.set_items(vec![
            Item::new("f077538e").with_detail("新会话（3 条）"),
            Item::new("a3a7f98f").with_detail("旧会话（12 条）"),
        ]);
        let lines = p.lines(24, "");
        assert!(lines[0].starts_with("── 会话（本工作区） "), "{lines:?}");
        assert_eq!(
            crate::render::visible_cols(&lines[0]),
            24,
            "标题行必须铺满且不溢出"
        );
        let sel = lines
            .iter()
            .find(|l| l.starts_with("\u{1b}[7m"))
            .expect("选中行反显");
        assert!(sel.contains("f077538e"), "{sel:?}");
        assert_eq!(
            crate::render::visible_cols(sel.trim_end_matches("\u{1b}[0m")),
            24,
            "选中行铺满（反显成条）"
        );
        assert!(
            p.lines(40, "").iter().any(|l| l.contains("全部会话")),
            "提示行带 Tab 目标（24 列时提示会被如实裁短）"
        );
        // 超窄宽度不得溢出（CJK 不劈）。
        for w in [8usize, 12, 20] {
            for l in p.lines(w, "") {
                assert!(crate::render::visible_cols(&l) <= w.max(8), "宽 {w}：{l:?}");
            }
        }
    }
}
