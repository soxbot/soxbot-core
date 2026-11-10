//! `keybindings.json` 解析（#177 T2——读盘/解析/fail-closed 定位字段）。
//!
//! 声明形态（hooks.json 家族同款 JSON 对象；schema 文档
//! `docs/schema/config/keybindings-json.md`）：
//!
//! ```json
//! { "bindings": { "ctrl+shift+f": "searchToggle", "ctrl+b": "pageUp" } }
//! ```
//!
//! fail-closed（AC-3）：文件**存在但非法** ⇒ 逐条错误定位（键串/动作名/形态），
//! 调用方 exit 1——不静默回默认表（静默 = 用户以为绑上了）；文件不存在 = 纯默认表
//! （AC-4，零声明非错误）。

use std::path::Path;

use soxbot_core::i18n::{Key, Lang};

use soxbot_shell_tui::keymap::{BindAction, KeySpec, Keymap};

/// 单条解析错误（已渲染文案，调用方直接回显）。
pub type KbError = String;

/// 解析 `keybindings.json`（路径存在才读；不存在 ⇒ 空表 + 无错误）。
///
/// `lang` 用于错误文案渲染（错误面是用户可见输出，走文案表）。
pub fn load_keybindings(path: &Path, lang: Lang) -> Result<Keymap, Vec<KbError>> {
    if !path.exists() {
        return Ok(Keymap::new());
    }
    let raw = match std::fs::read_to_string(path) {
        Ok(r) => r,
        Err(e) => return Err(vec![format!("keybindings.json: {e}")]),
    };
    parse_keybindings_json(&raw, lang)
}

/// 纯解析（无 IO；测试直供 JSON）。
pub fn parse_keybindings_json(raw: &str, lang: Lang) -> Result<Keymap, Vec<KbError>> {
    let v: serde_json::Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => {
            return Err(vec![Key::KbReasonJsonParse.render(lang, &[&e.to_string()])]);
        }
    };
    let Some(obj) = v.as_object() else {
        return Err(vec![Key::KbReasonRootNotObject.get(lang).to_string()]);
    };
    let Some(bindings) = obj.get("bindings") else {
        // 无 bindings 键 ⇒ 零声明（与 mcp.json/commands 同口径——文件存在但空声明合法）。
        return Ok(Keymap::new());
    };
    let Some(map) = bindings.as_object() else {
        // 评审 n-C9：错误在 `bindings` 字段而非顶层——定位文案不得误导层级。
        return Err(vec![Key::KbReasonBindingsNotObject.get(lang).to_string()]);
    };
    let mut km = Keymap::new();
    let mut errors = Vec::new();
    for (key_str, action_val) in map {
        let Some(action_name) = action_val.as_str() else {
            errors.push(Key::KbReasonEntryNotObject.render(lang, &[key_str]));
            continue;
        };
        let spec = match KeySpec::parse(key_str) {
            Ok(s) => s,
            Err(()) => {
                errors.push(Key::KbReasonBadKey.render(lang, &[key_str]));
                continue;
            }
        };
        match BindAction::parse(action_name) {
            Some(action) => km.bind(spec, action),
            None => errors.push(Key::KbReasonBadAction.render(lang, &[action_name])),
        }
    }
    if errors.is_empty() {
        Ok(km)
    } else {
        Err(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANG: Lang = Lang::Zh;

    #[test]
    fn tc_t2_7_parse_ok_forms() {
        let km = parse_keybindings_json(
            r#"{"bindings": {"ctrl+shift+f": "searchToggle", "ctrl+b": "pageUp"}}"#,
            LANG,
        )
        .unwrap();
        assert_eq!(km.len(), 2);
        assert_eq!(
            km.lookup_spec(&soxbot_shell_tui::keymap::KeySpec::parse("ctrl+shift+f").unwrap()),
            Some(BindAction::SearchToggle)
        );
        assert_eq!(
            km.lookup_spec(&soxbot_shell_tui::keymap::KeySpec::parse("ctrl+b").unwrap()),
            Some(BindAction::PageUp)
        );
    }

    #[test]
    fn tc_t2_8_missing_file_is_default_map() {
        let dir = tempfile::tempdir().unwrap();
        let km = load_keybindings(&dir.path().join("keybindings.json"), LANG).unwrap();
        assert!(km.is_empty()); // AC-4：文件缺失 = 默认表
    }

    #[test]
    fn tc_t2_9_fail_closed_matrix_locates_fields() {
        // 坏 JSON ⇒ 定位 JSON 本身。
        let errs = parse_keybindings_json("{bad", LANG).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("JSON"));
        // 顶层非对象。
        let errs = parse_keybindings_json("[]", LANG).unwrap_err();
        assert!(errs[0].contains("顶层") || errs[0].contains("object"));
        // 非法键串 ⇒ 定位键串。
        let errs = parse_keybindings_json(
            r#"{"bindings": {"hyper+f": "searchToggle"}}"#,
            LANG,
        )
        .unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("hyper+f"), "{}", errs[0]);
        // 未知动作名 ⇒ 定位动作名。
        let errs = parse_keybindings_json(
            r#"{"bindings": {"ctrl+b": "nope"}}"#,
            LANG,
        )
        .unwrap_err();
        assert!(errs[0].contains("nope"), "{}", errs[0]);
        // 值非字符串 ⇒ 定位条目。
        let errs = parse_keybindings_json(
            r#"{"bindings": {"ctrl+b": 42}}"#,
            LANG,
        )
        .unwrap_err();
        assert!(errs[0].contains("ctrl+b"), "{}", errs[0]);
        // 多条错误并存 ⇒ 全部回显（不中断）。
        let errs = parse_keybindings_json(
            r#"{"bindings": {"hyper+f": "x", "ctrl+b": "nope"}}"#,
            LANG,
        )
        .unwrap_err();
        assert_eq!(errs.len(), 2);
    }

    #[test]
    fn tc_t2_10_empty_bindings_ok() {
        let km = parse_keybindings_json("{}", LANG).unwrap();
        assert!(km.is_empty()); // 无 bindings 键 = 零声明
        let km2 = parse_keybindings_json(r#"{"bindings": {}}"#, LANG).unwrap();
        assert!(km2.is_empty());
    }

    /// #177 T2（coverage 棘轮）：`bindings` 非对象 ⇒ **bindings 字段**定位文案
    ///（评审 n-C9：不再误报顶层）；读盘双路径（存在且合法 / 存在但不可读）。
    #[test]
    fn tc_t2_11_bindings_not_object_and_load_paths() {
        let errs = parse_keybindings_json(r#"{"bindings": 42}"#, LANG).unwrap_err();
        assert!(errs[0].contains("bindings"), "须定位到 bindings 字段：{}", errs[0]);
        // 读盘：合法文件 ⇒ Keymap 带绑定。
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("keybindings.json");
        std::fs::write(&p, r#"{"bindings": {"ctrl+b": "pageUp"}}"#).unwrap();
        let km = load_keybindings(&p, LANG).unwrap();
        assert_eq!(km.len(), 1);
        // 读盘：目录占位（read_to_string 失败）⇒ IO 错误单条回显。
        std::fs::remove_file(&p).unwrap();
        std::fs::create_dir(&p).unwrap();
        let errs = load_keybindings(&p, LANG).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(errs[0].starts_with("keybindings.json: "), "{}", errs[0]);
    }
}
