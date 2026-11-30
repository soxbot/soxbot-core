//! 键位绑定表（#177 T2——覆盖先行、默认表兜底）。
//!
//! 语义（AC-3/AC-4）：用户把**物理键**（`ctrl+shift+f` 形态键串）绑到**动作**
//! ⇒ 翻译时覆盖表先行、未命中落默认表（[`crate::backend::translate_event`] 的
//! 硬编码 match 即默认表）。覆盖命中 ⇒ 该物理键的默认动作被**完全替换**
//! （不是叠加别名——一条物理键只会产生一个 `Key`）。
//!
//! 匹配是**精确三元组**（ctrl/shift/alt + 码）——`ctrl+f` 与 `ctrl+shift+f`
//! 是两个不同的键，互不影响（与 `translate_event` 既有臂序语义一致）。
//!
//! 本层**纯逻辑零 IO**：`keybindings.json` 的读盘/解析/fail-closed 在 cli
//! （依赖白名单 `shell-tui = [protocol]` 不可扩）。

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyModifiers};

use crate::backend::{EditAction, Key};

/// 物理键规格（精确匹配用）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeySpec {
    /// 码（打印字符 / 命名键）。
    pub code: KeyCodeSpec,
    ctrl: bool,
    shift: bool,
    alt: bool,
}

/// 键码规格（`Char` 携带单字符；其余 = 命名键）。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyCodeSpec {
    Char(char),
    Enter,
    Tab,
    Esc,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

/// 可绑定动作（#177 T2：`BindAction` → 目标 `Key` 由 [`BindAction::to_key`] 单点映射）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindAction {
    /// 开关转录内搜索（默认 `ctrl+shift+f`）。
    SearchToggle,
    /// 下一个匹配（默认 `ctrl+g`）。
    SearchNext,
    /// 上一个匹配（默认 `ctrl+shift+g`）。
    SearchPrev,
    /// 折叠/展开工具输出（默认 `ctrl+o`）。
    ToolsToggle,
    /// 折叠/展开思考块（默认 `ctrl+t`）。
    ThinkingToggle,
    /// 插入换行（默认 `shift+enter` / `ctrl+j`）。
    NewLine,
    /// 整页上滚（默认 `pageup`）。
    PageUp,
    /// 整页下滚（默认 `pagedown`）。
    PageDown,
    /// 跳到文档顶（默认 `ctrl+home`）。
    DocTop,
    /// 跳到底（默认 `ctrl+end`）。
    DocBottom,
    /// 半页上滚（默认**无绑定**；pi `tui.altScreen.halfPageUp` 同为 None——占槽待绑）。
    HalfPageUp,
    /// 半页下滚（默认**无绑定**；pi `tui.altScreen.halfPageDown` 同为 None）。
    HalfPageDown,
    /// 单行上滚（默认**无绑定**；pi `tui.altScreen.lineUp` 同为 None）。
    LineUp,
    /// 单行下滚（默认**无绑定**；pi `tui.altScreen.lineDown` 同为 None）。
    LineDown,
    /// 打开模型选择器（默认 `ctrl+l`；pi `app.model.select`）。
    ModelSelect,
    /// 循环到下一个模型（默认 `ctrl+p`；pi `app.model.cycleForward`）。
    ModelNext,
    /// 循环到上一个模型（默认 `ctrl+shift+p`；pi `app.model.cycleBackward`）。
    ModelPrev,
    /// 循环思考档位（默认 `shift+tab`；pi `app.thinking.cycle`）。
    ThinkingCycle,
    /// 跳到上一条提问（默认 `ctrl+↑` / `ctrl+shift+↑`；pi `tui.altScreen.previousPrompt`）。
    PromptPrev,
    /// 跳到下一条提问（默认 `ctrl+↓` / `ctrl+shift+↓`；pi `tui.altScreen.nextPrompt`）。
    PromptNext,
    /// 编辑器：词左移（默认 `alt+←` / `alt+b`）。
    WordLeft,
    /// 编辑器：词右移（默认 `alt+→` / `alt+f`）。
    WordRight,
    /// 编辑器：删光标前一词（默认 `ctrl+w` / `alt+backspace`）。
    DeleteWordBackward,
    /// 编辑器：删光标后一词（默认 `alt+d` / `alt+delete`）。
    DeleteWordForward,
    /// 编辑器：删到行首（默认 `ctrl+u`）。
    DeleteToLineStart,
    /// 编辑器：删到行尾（默认 `ctrl+k`）。
    DeleteToLineEnd,
    /// 编辑器：粘贴 kill 环（默认 `ctrl+y`）。
    Yank,
    /// 编辑器：kill 环轮换（默认 `alt+y`）。
    YankPop,
    /// 编辑器：撤销（默认 `ctrl+-`）。
    Undo,
    /// 编辑器：删光标处字符（默认 `delete` / `ctrl+d`）。
    DeleteForward,
}

impl BindAction {
    /// 动作 → 目标 `Key`（单点映射；主循环只认 `Key`，动作不直接进主循环）。
    #[must_use]
    pub fn to_key(self) -> Key {
        match self {
            BindAction::SearchToggle => Key::CtrlShiftF,
            BindAction::SearchNext => Key::CtrlG,
            BindAction::SearchPrev => Key::CtrlShiftG,
            BindAction::ToolsToggle => Key::CtrlO,
            BindAction::ThinkingToggle => Key::CtrlT,
            BindAction::NewLine => Key::CtrlJ,
            BindAction::PageUp => Key::PageUp,
            BindAction::PageDown => Key::PageDown,
            BindAction::DocTop => Key::CtrlHome,
            BindAction::DocBottom => Key::CtrlEnd,
            BindAction::HalfPageUp => Key::Other,
            BindAction::HalfPageDown => Key::Other,
            BindAction::LineUp => Key::Other,
            BindAction::LineDown => Key::Other,
            BindAction::ModelSelect => Key::CtrlL,
            BindAction::ModelNext => Key::CtrlP,
            BindAction::ModelPrev => Key::CtrlShiftP,
            BindAction::ThinkingCycle => Key::ShiftTab,
            BindAction::PromptPrev => Key::CtrlUp,
            BindAction::PromptNext => Key::CtrlDown,
            BindAction::WordLeft => Key::EditOp(EditAction::WordLeft),
            BindAction::WordRight => Key::EditOp(EditAction::WordRight),
            BindAction::DeleteWordBackward => Key::EditOp(EditAction::DeleteWordBackward),
            BindAction::DeleteWordForward => Key::EditOp(EditAction::DeleteWordForward),
            BindAction::DeleteToLineStart => Key::EditOp(EditAction::DeleteToLineStart),
            BindAction::DeleteToLineEnd => Key::EditOp(EditAction::DeleteToLineEnd),
            BindAction::Yank => Key::EditOp(EditAction::Yank),
            BindAction::YankPop => Key::EditOp(EditAction::YankPop),
            BindAction::Undo => Key::EditOp(EditAction::Undo),
            BindAction::DeleteForward => Key::EditOp(EditAction::DeleteForward),
        }
    }

    /// 动作名解析（camelCase，如 `searchToggle`；大小写敏感——键串大小写不敏感、
    /// 动作名敏感，两族判据分开）。
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "searchToggle" => Some(Self::SearchToggle),
            "searchNext" => Some(Self::SearchNext),
            "searchPrevious" => Some(Self::SearchPrev),
            "toolsToggle" => Some(Self::ToolsToggle),
            "thinkingToggle" => Some(Self::ThinkingToggle),
            "newLine" => Some(Self::NewLine),
            "pageUp" => Some(Self::PageUp),
            "pageDown" => Some(Self::PageDown),
            "docTop" => Some(Self::DocTop),
            "docBottom" => Some(Self::DocBottom),
            "halfPageUp" => Some(Self::HalfPageUp),
            "halfPageDown" => Some(Self::HalfPageDown),
            "lineUp" => Some(Self::LineUp),
            "lineDown" => Some(Self::LineDown),
            "modelSelect" => Some(Self::ModelSelect),
            "modelNext" => Some(Self::ModelNext),
            "modelPrevious" => Some(Self::ModelPrev),
            "thinkingCycle" => Some(Self::ThinkingCycle),
            "promptPrevious" => Some(Self::PromptPrev),
            "promptNext" => Some(Self::PromptNext),
            "wordLeft" => Some(Self::WordLeft),
            "wordRight" => Some(Self::WordRight),
            "deleteWordBackward" => Some(Self::DeleteWordBackward),
            "deleteWordForward" => Some(Self::DeleteWordForward),
            "deleteToLineStart" => Some(Self::DeleteToLineStart),
            "deleteToLineEnd" => Some(Self::DeleteToLineEnd),
            "yank" => Some(Self::Yank),
            "yankPop" => Some(Self::YankPop),
            "undo" => Some(Self::Undo),
            "deleteForward" => Some(Self::DeleteForward),
            _ => None,
        }
    }
}

impl KeySpec {
    /// 键串解析（`ctrl+shift+f` 形态；修饰符大小写不敏感；末段 = 码）。
    ///
    /// 返回 `Err(())` = 非法键串（调用方负责定位文案——本层零 i18n 依赖）。
    pub fn parse(s: &str) -> Result<Self, ()> {
        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let parts: Vec<&str> = s
            .split('+')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.is_empty() {
            return Err(());
        }
        let (mods, code) = parts.split_at(parts.len() - 1);
        for m in mods {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                _ => return Err(()),
            }
        }
        let c = code[0].to_ascii_lowercase();
        let code_spec = match c.as_str() {
            "enter" | "return" => KeyCodeSpec::Enter,
            "tab" => KeyCodeSpec::Tab,
            "esc" | "escape" => KeyCodeSpec::Esc,
            "backspace" => KeyCodeSpec::Backspace,
            "delete" | "del" => KeyCodeSpec::Delete,
            "left" => KeyCodeSpec::Left,
            "right" => KeyCodeSpec::Right,
            "up" => KeyCodeSpec::Up,
            "down" => KeyCodeSpec::Down,
            "home" => KeyCodeSpec::Home,
            "end" => KeyCodeSpec::End,
            "pageup" => KeyCodeSpec::PageUp,
            "pagedown" => KeyCodeSpec::PageDown,
            _ => {
                // 单字符码（保留原字符；多字符非命名码 = 非法）。
                let mut chars = code[0].chars();
                let (first, rest) = (chars.next(), chars.as_str());
                match (first, rest) {
                    (Some(ch), "") => KeyCodeSpec::Char(ch),
                    _ => return Err(()),
                }
            }
        };
        Ok(Self {
            code: code_spec,
            ctrl,
            shift,
            alt,
        })
    }

    /// 从 crossterm 事件元组构造（覆盖查找入口；与 `translate_event` 同源）。
    #[must_use]
    pub fn from_crossterm(code: KeyCode, mods: KeyModifiers) -> Self {
        let code_spec = match code {
            KeyCode::Char(c) => KeyCodeSpec::Char(c),
            KeyCode::Enter => KeyCodeSpec::Enter,
            KeyCode::Tab => KeyCodeSpec::Tab,
            KeyCode::Esc => KeyCodeSpec::Esc,
            KeyCode::Backspace => KeyCodeSpec::Backspace,
            KeyCode::Delete => KeyCodeSpec::Delete,
            KeyCode::Left => KeyCodeSpec::Left,
            KeyCode::Right => KeyCodeSpec::Right,
            KeyCode::Up => KeyCodeSpec::Up,
            KeyCode::Down => KeyCodeSpec::Down,
            KeyCode::Home => KeyCodeSpec::Home,
            KeyCode::End => KeyCodeSpec::End,
            KeyCode::PageUp => KeyCodeSpec::PageUp,
            KeyCode::PageDown => KeyCodeSpec::PageDown,
            _ => {
                return Self {
                    code: KeyCodeSpec::Char('\0'),
                    ctrl: false,
                    shift: false,
                    alt: false,
                };
            }
        };
        Self {
            code: code_spec,
            ctrl: mods.contains(KeyModifiers::CONTROL),
            shift: mods.contains(KeyModifiers::SHIFT),
            alt: mods.contains(KeyModifiers::ALT),
        }
    }
}

/// 键位覆盖表（`KeySpec → BindAction`；BTreeMap = 确定性迭代）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    overrides: BTreeMap<KeySpec, BindAction>,
}

impl Keymap {
    /// 空表（= 纯默认表）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一条绑定（同键重复注册**替换**——调用方负责把重复键判为
    /// fail-closed，本层不拦：数据结构允许构造期后插入，策略在解析层）。
    pub fn bind(&mut self, spec: KeySpec, action: BindAction) {
        self.overrides.insert(spec, action);
    }

    /// 覆盖查找（crossterm 事件元组 → 命中的动作；未命中 = `None` 落默认表）。
    #[must_use]
    pub fn lookup(&self, code: KeyCode, mods: KeyModifiers) -> Option<BindAction> {
        self.overrides
            .get(&KeySpec::from_crossterm(code, mods))
            .copied()
    }

    /// 按 [`KeySpec`] 直查（cli 侧无 crossterm 依赖时的测试/诊断面；
    /// 与 [`Self::lookup`] 同一匹配口径）。
    #[must_use]
    pub fn lookup_spec(&self, spec: &KeySpec) -> Option<BindAction> {
        self.overrides.get(spec).copied()
    }

    /// 绑定条数（诊断/台账）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.overrides.len()
    }

    /// 空表判定。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.overrides.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn km(pairs: &[(&str, &str)]) -> Result<Keymap, ()> {
        let mut m = Keymap::new();
        for (k, a) in pairs {
            m.bind(KeySpec::parse(k)?, BindAction::parse(a).ok_or(())?);
        }
        Ok(m)
    }

    fn key(code: KeyCode, mods: KeyModifiers) -> Key {
        // 覆盖命中 ⇒ 动作映射；未命中 ⇒ `None`（默认表兜底由 translate_event 承担）。
        km(&[("ctrl+shift+f", "searchToggle"), ("ctrl+g", "searchNext")])
            .unwrap()
            .lookup(code, mods)
            .map(BindAction::to_key)
            .unwrap_or(Key::Other)
    }

    #[test]
    fn tc_t2_1_keyspec_parse_forms() {
        assert_eq!(
            KeySpec::parse("ctrl+shift+f").unwrap(),
            KeySpec {
                code: KeyCodeSpec::Char('f'),
                ctrl: true,
                shift: true,
                alt: false
            }
        );
        assert_eq!(
            KeySpec::parse("SHIFT+Enter").unwrap(),
            KeySpec {
                code: KeyCodeSpec::Enter,
                ctrl: false,
                shift: true,
                alt: false
            }
        );
        assert_eq!(
            KeySpec::parse("alt+b").unwrap(),
            KeySpec {
                code: KeyCodeSpec::Char('b'),
                ctrl: false,
                shift: false,
                alt: true
            }
        );
        assert_eq!(
            KeySpec::parse("ctrl+home").unwrap(),
            KeySpec {
                code: KeyCodeSpec::Home,
                ctrl: true,
                shift: false,
                alt: false
            }
        );
    }

    #[test]
    fn tc_t2_2_keyspec_rejects_garbage() {
        assert!(KeySpec::parse("").is_err());
        assert!(KeySpec::parse("f").is_ok()); // 裸键合法（单字符）
        assert!(KeySpec::parse("hyper+f").is_err()); // 未知修饰符
        assert!(KeySpec::parse("ctrl+").is_err()); // 空码
        assert!(KeySpec::parse("ctrl+foo").is_err()); // 多字符非命名码
    }

    #[test]
    fn tc_t2_3_exact_triple_matching() {
        // ctrl+shift+f 命中 SearchToggle；ctrl+g（无 shift）命中 SearchNext；
        // ctrl+shift+g 不在表内 ⇒ 未命中（默认表兜底，不误命中 ctrl+g）。
        assert_eq!(
            key(
                KeyCode::Char('f'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            ),
            Key::CtrlShiftF
        );
        assert_eq!(key(KeyCode::Char('g'), KeyModifiers::CONTROL), Key::CtrlG);
        assert_eq!(
            km(&[("ctrl+g", "searchNext")]).unwrap().lookup(
                KeyCode::Char('g'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            ),
            None
        );
        // 裸 f（无修饰）不命中 ctrl+shift+f。
        assert_eq!(key(KeyCode::Char('f'), KeyModifiers::NONE), Key::Other);
    }

    #[test]
    fn tc_t2_4_action_names_and_unknown_rejected() {
        assert_eq!(
            BindAction::parse("searchToggle"),
            Some(BindAction::SearchToggle)
        );
        assert_eq!(BindAction::parse("newLine"), Some(BindAction::NewLine));
        assert_eq!(BindAction::parse("SearchToggle"), None); // 大小写敏感
        assert_eq!(BindAction::parse("nope"), None);
    }

    #[test]
    fn tc_t2_5_bind_replaces_same_key() {
        let mut m = km(&[("ctrl+o", "toolsToggle")]).unwrap();
        m.bind(
            KeySpec::parse("ctrl+o").unwrap(),
            BindAction::ThinkingToggle,
        );
        assert_eq!(m.len(), 1);
        assert_eq!(
            m.lookup(KeyCode::Char('o'), KeyModifiers::CONTROL),
            Some(BindAction::ThinkingToggle)
        );
    }

    #[test]
    fn tc_t2_6_edit_ops_and_page_keys_map() {
        let m = km(&[
            ("ctrl+w", "deleteWordBackward"),
            ("pageup", "pageUp"),
            ("ctrl+home", "docTop"),
            ("alt+y", "yankPop"),
        ])
        .unwrap();
        assert_eq!(
            m.lookup(KeyCode::Char('w'), KeyModifiers::CONTROL)
                .map(BindAction::to_key),
            Some(Key::EditOp(EditAction::DeleteWordBackward))
        );
        assert_eq!(
            m.lookup(KeyCode::PageUp, KeyModifiers::NONE)
                .map(BindAction::to_key),
            Some(Key::PageUp)
        );
        assert_eq!(
            m.lookup(KeyCode::Home, KeyModifiers::CONTROL)
                .map(BindAction::to_key),
            Some(Key::CtrlHome)
        );
        assert_eq!(
            m.lookup(KeyCode::Char('y'), KeyModifiers::ALT)
                .map(BindAction::to_key),
            Some(Key::EditOp(EditAction::YankPop))
        );
    }

    /// #177 T2（coverage 棘轮）：全动作穷举——每个 `BindAction` 的 `parse` 回环
    /// 与 `to_key` 映射臂逐一体检（防穷举映射臂漏臂/漂移）。
    #[test]
    fn tc_t2_7_all_actions_parse_and_to_key_exhaustive() {
        let cases: &[(&str, BindAction, Key)] = &[
            ("searchToggle", BindAction::SearchToggle, Key::CtrlShiftF),
            ("searchNext", BindAction::SearchNext, Key::CtrlG),
            ("searchPrevious", BindAction::SearchPrev, Key::CtrlShiftG),
            ("toolsToggle", BindAction::ToolsToggle, Key::CtrlO),
            ("thinkingToggle", BindAction::ThinkingToggle, Key::CtrlT),
            ("newLine", BindAction::NewLine, Key::CtrlJ),
            ("pageUp", BindAction::PageUp, Key::PageUp),
            ("pageDown", BindAction::PageDown, Key::PageDown),
            ("docTop", BindAction::DocTop, Key::CtrlHome),
            ("docBottom", BindAction::DocBottom, Key::CtrlEnd),
            ("halfPageUp", BindAction::HalfPageUp, Key::Other),
            ("halfPageDown", BindAction::HalfPageDown, Key::Other),
            ("lineUp", BindAction::LineUp, Key::Other),
            ("lineDown", BindAction::LineDown, Key::Other),
            ("modelSelect", BindAction::ModelSelect, Key::CtrlL),
            ("modelNext", BindAction::ModelNext, Key::CtrlP),
            ("modelPrevious", BindAction::ModelPrev, Key::CtrlShiftP),
            ("thinkingCycle", BindAction::ThinkingCycle, Key::ShiftTab),
            ("promptPrevious", BindAction::PromptPrev, Key::CtrlUp),
            ("promptNext", BindAction::PromptNext, Key::CtrlDown),
            (
                "wordLeft",
                BindAction::WordLeft,
                Key::EditOp(EditAction::WordLeft),
            ),
            (
                "wordRight",
                BindAction::WordRight,
                Key::EditOp(EditAction::WordRight),
            ),
            (
                "deleteWordBackward",
                BindAction::DeleteWordBackward,
                Key::EditOp(EditAction::DeleteWordBackward),
            ),
            (
                "deleteWordForward",
                BindAction::DeleteWordForward,
                Key::EditOp(EditAction::DeleteWordForward),
            ),
            (
                "deleteToLineStart",
                BindAction::DeleteToLineStart,
                Key::EditOp(EditAction::DeleteToLineStart),
            ),
            (
                "deleteToLineEnd",
                BindAction::DeleteToLineEnd,
                Key::EditOp(EditAction::DeleteToLineEnd),
            ),
            ("yank", BindAction::Yank, Key::EditOp(EditAction::Yank)),
            (
                "yankPop",
                BindAction::YankPop,
                Key::EditOp(EditAction::YankPop),
            ),
            ("undo", BindAction::Undo, Key::EditOp(EditAction::Undo)),
            (
                "deleteForward",
                BindAction::DeleteForward,
                Key::EditOp(EditAction::DeleteForward),
            ),
        ];
        for (name, action, key) in cases {
            assert_eq!(BindAction::parse(name), Some(*action), "parse({name})");
            assert_eq!(action.to_key(), *key, "to_key({name})");
        }
    }

    /// #177 T2（coverage 棘轮）：KeySpec::parse 命名键与别名穷举 + from_crossterm
    /// 非命名键回落（Function 等不在 14 键集内 ⇒ 哨兵 Char('\0')）。
    #[test]
    fn tc_t2_8_keyspec_named_keys_and_crossterm_fallback() {
        for name in [
            "enter",
            "return",
            "tab",
            "esc",
            "escape",
            "backspace",
            "delete",
            "del",
            "left",
            "right",
            "up",
            "down",
            "home",
            "end",
            "pageup",
            "pagedown",
        ] {
            assert!(KeySpec::parse(name).is_ok(), "{name}");
        }
        // 别名归一。
        assert_eq!(KeySpec::parse("return").unwrap().code, KeyCodeSpec::Enter);
        assert_eq!(KeySpec::parse("escape").unwrap().code, KeyCodeSpec::Esc);
        assert_eq!(KeySpec::parse("del").unwrap().code, KeyCodeSpec::Delete);
        assert_eq!(KeySpec::parse("option+w").unwrap().alt, true);
        assert_eq!(KeySpec::parse("control+w").unwrap().ctrl, true);
        // from_crossterm：14 键集内的码归一 + 集外码回落哨兵。
        assert_eq!(
            KeySpec::from_crossterm(KeyCode::F(1), KeyModifiers::NONE).code,
            KeyCodeSpec::Char('\0')
        );
        assert_eq!(
            KeySpec::from_crossterm(KeyCode::BackTab, KeyModifiers::NONE).code,
            KeyCodeSpec::Char('\0')
        );
        // 修饰位提取。
        let s = KeySpec::from_crossterm(
            KeyCode::Char('x'),
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        );
        assert!(s.ctrl && s.alt && !s.shift);
    }

    /// #177 T2（coverage 棘轮）：`from_crossterm` 14 命名键逐臂归一。
    #[test]
    fn tc_t2_9_from_crossterm_named_keys_exhaustive() {
        let none = KeyModifiers::NONE;
        let cases = [
            (KeyCode::Enter, KeyCodeSpec::Enter),
            (KeyCode::Tab, KeyCodeSpec::Tab),
            (KeyCode::Esc, KeyCodeSpec::Esc),
            (KeyCode::Backspace, KeyCodeSpec::Backspace),
            (KeyCode::Delete, KeyCodeSpec::Delete),
            (KeyCode::Left, KeyCodeSpec::Left),
            (KeyCode::Right, KeyCodeSpec::Right),
            (KeyCode::Up, KeyCodeSpec::Up),
            (KeyCode::Down, KeyCodeSpec::Down),
            (KeyCode::Home, KeyCodeSpec::Home),
            (KeyCode::End, KeyCodeSpec::End),
            (KeyCode::PageUp, KeyCodeSpec::PageUp),
            (KeyCode::PageDown, KeyCodeSpec::PageDown),
        ];
        for (code, spec) in cases {
            assert_eq!(KeySpec::from_crossterm(code, none).code, spec, "{code:?}");
        }
        assert_eq!(
            KeySpec::from_crossterm(KeyCode::Char('q'), none).code,
            KeyCodeSpec::Char('q')
        );
    }
}
