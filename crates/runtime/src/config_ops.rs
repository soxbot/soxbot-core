//! #107-T1：config 子命令族操作面（get/set/list/validate 的纯逻辑）。
//!
//! 落位裁定：cli **不引 serde_json**（零新依赖纪律，见 `Config::json_schema_pretty` 注），
//! 故操作逻辑居 runtime（serde_json 已在依赖面）；cli 仅派发与渲染。
//! 语义（#107 S4 定稿）：
//! - 全部复用 `Config::from_json_with_warnings`——**零第二套解析**（F6）；
//! - 点路径导航 **fail-closed**：顶层键必须在 schema `known_keys()` 内；中间段必须存在且为对象；
//!   **不创建中间对象**（set 不越权造结构）；
//! - set：新内容先复验后落盘（tmp + rename 原子写），失败不触碰原文件；
//! - 值解析：先按 JSON 字面量（数字/布尔/null/带引号字符串），失败则按字面字符串。

use crate::config::Config;
use crate::error::{ConfigKind, RuntimeError, RuntimeWarning};
use crate::paths::RuntimePaths;
use serde_json::Value;
use std::path::PathBuf;

/// config.json 绝对路径（`~/.soxbot/config.json`）。
#[must_use]
pub fn config_path(paths: &RuntimePaths) -> PathBuf {
    paths.root().join("config.json")
}

/// 读取 + 解析 + 校验，返回（值树，警告段）。
///
/// 文件缺失 ⇒ fail-closed（提示先 `--init`）；JSON 非法 ⇒ 解析错误透传。
fn load(paths: &RuntimePaths) -> Result<(Value, Vec<RuntimeWarning>), RuntimeError> {
    let path = config_path(paths);
    let raw = std::fs::read_to_string(&path).map_err(|e| {
        RuntimeError::config(ConfigKind::ReadFileMissingHint {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })?;
    let value: Value = serde_json::from_str(&raw).map_err(|e| {
        RuntimeError::config(ConfigKind::JsonParse {
            source: e.to_string(),
        })
    })?;
    let (_cfg, warnings) = Config::from_json_with_warnings(&raw)?;
    Ok((value, warnings))
}

/// 已知顶层键清单（schema 真源 `known_keys()`；排序保证提示确定）。
fn known_top_keys() -> Vec<String> {
    let mut keys: Vec<String> = Config::known_keys().keys().cloned().collect();
    keys.sort();
    keys
}

/// 点路径切分（fail-closed：空键/空段一律拒绝）。
fn split_path(key: &str) -> Result<Vec<&str>, RuntimeError> {
    if key.trim().is_empty() {
        return Err(RuntimeError::config(ConfigKind::KeyNameEmpty));
    }
    let segs: Vec<&str> = key.split('.').collect();
    if segs.iter().any(|s| s.trim().is_empty()) {
        return Err(RuntimeError::config(ConfigKind::KeyPathEmptySegment {
            key: key.to_string(),
        }));
    }
    Ok(segs)
}

/// 沿值树导航到 **父对象**（segs 为完整路径；父 = 除末段外全部）。可变形供 set 写入叶值。
fn parent_object_mut<'a>(
    root: &'a mut Value,
    segs: &[&str],
    key: &str,
) -> Result<&'a mut serde_json::Map<String, Value>, RuntimeError> {
    let (parents, _leaf) = segs.split_at(segs.len() - 1);
    let mut cur = root;
    for (i, seg) in parents.iter().enumerate() {
        let obj = cur.as_object_mut().ok_or_else(|| {
            RuntimeError::config(ConfigKind::KeyPathNonObjectDrill {
                key: key.to_string(),
                at: segs[..=i].join(".").to_string(),
            })
        })?;
        if !obj.contains_key(*seg) {
            let mut sib: Vec<&String> = obj.keys().collect();
            sib.sort();
            let sibs = sib.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ");
            return Err(RuntimeError::config(ConfigKind::KeyPathNotFound {
                key: key.to_string(),
                at: segs[..=i].join(".").to_string(),
                siblings: sibs.to_string(),
            }));
        }
        let next = obj
            .get_mut(*seg)
            .expect("contains_key 已断言，get_mut 不可失败");
        cur = next;
    }
    cur.as_object_mut().ok_or_else(|| {
        RuntimeError::config(ConfigKind::KeyPathParentNotObject {
            key: key.to_string(),
        })
    })
}

/// `config get <点路径>`：读取并以 JSON 形式输出叶值。
///
/// # Errors
/// 顶层键不在 schema、路径缺段、叶不存在、中途遇非对象——全部 fail-closed 并列可用键。
pub fn get(paths: &RuntimePaths, key: &str) -> Result<String, RuntimeError> {
    let segs = split_path(key)?;
    let head = segs[0];
    if !Config::known_keys().contains_key(head) {
        return Err(RuntimeError::config(ConfigKind::UnknownTopKey {
            key: head.to_string(),
            known: known_top_keys().join(" ").to_string(),
        }));
    }
    let (value, warnings) = load(paths)?;
    let mut cur = &value;
    for (i, seg) in segs.iter().enumerate() {
        let obj = cur.as_object().ok_or_else(|| {
            RuntimeError::config(ConfigKind::KeyPathNonObject {
                key: key.to_string(),
                at: segs[..i].join(".").to_string(),
            })
        })?;
        cur = obj.get(*seg).ok_or_else(|| {
            RuntimeError::config(ConfigKind::KeyNotFound {
                key: segs[..=i].join("."),
                siblings: {
                    let mut sib: Vec<&String> = obj.keys().collect();
                    sib.sort();
                    sib.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ")
                },
            })
        })?;
    }
    let rendered = serde_json::to_string_pretty(cur).map_err(|e| {
        RuntimeError::config(ConfigKind::ValueSerialize {
            source: e.to_string(),
        })
    })?;
    Ok(render_warnings(rendered, &warnings))
}

/// `config set <点路径> <值>`：读→改→**先复验后落盘**（tmp+rename 原子写）。
///
/// 值解析：JSON 字面量优先（数字/布尔/null/带引号字符串），失败按字面字符串。
/// 任何失败（未知键/路径不通/复验不通过）都不触碰原文件。
///
/// # Errors
/// 同 [`get`] 的导航错误；复验失败透传 `from_json_with_warnings` 错误。
pub fn set(paths: &RuntimePaths, key: &str, raw_value: &str) -> Result<String, RuntimeError> {
    let segs = split_path(key)?;
    let head = segs[0];
    if !Config::known_keys().contains_key(head) {
        return Err(RuntimeError::config(ConfigKind::UnknownTopKey {
            key: head.to_string(),
            known: known_top_keys().join(" ").to_string(),
        }));
    }
    let parsed: Value = serde_json::from_str(raw_value).unwrap_or(Value::String(raw_value.into()));
    let (mut value, warnings) = load(paths)?;
    let parent = parent_object_mut(&mut value, &segs, key)?;
    let leaf = segs[segs.len() - 1];
    parent.insert(leaf.to_string(), parsed);
    // 先复验后落盘：序列化新树 → from_json_with_warnings 全量校验（schema+值域）。
    let new_raw = serde_json::to_string_pretty(&value).map_err(|e| {
        RuntimeError::config(ConfigKind::Serialize {
            source: e.to_string(),
        })
    })?;
    Config::from_json_with_warnings(&new_raw)?;
    // 原子写：同目录 tmp + rename。
    let path = config_path(paths);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, format!("{new_raw}\n")).map_err(|e| {
        RuntimeError::config(ConfigKind::WriteTempFailed {
            path: tmp.display().to_string(),
            source: e.to_string(),
        })
    })?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        RuntimeError::config(ConfigKind::AtomicReplaceFailed {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })?;
    Ok(render_warnings(
        crate::error::doc_fixed_zh(soxbot_core::i18n::Key::RtOpsKeyUpdated, &[key]),
        &warnings,
    ))
}

/// `config list`：全量键值平铺（点路径 = 值，排序确定）+ 警告段。
///
/// # Errors
/// 文件缺失/解析失败透传。
pub fn list(paths: &RuntimePaths) -> Result<String, RuntimeError> {
    let (value, warnings) = load(paths)?;
    let mut lines = Vec::new();
    flatten(&value, String::new(), &mut lines);
    lines.sort();
    Ok(render_warnings(lines.join("\n"), &warnings))
}

/// `config edit` 编辑后复验：读取 + 全量校验，返回警告段（供 CLI 回显）。
///
/// # Errors
/// 文件缺失/解析/校验失败透传。
pub fn validate_file(paths: &RuntimePaths) -> Result<Vec<RuntimeWarning>, RuntimeError> {
    let path = config_path(paths);
    let raw = std::fs::read_to_string(&path).map_err(|e| {
        RuntimeError::config(ConfigKind::ReadFileFailed {
            path: path.display().to_string(),
            source: e.to_string(),
        })
    })?;
    let (_cfg, warnings) = Config::from_json_with_warnings(&raw)?;
    Ok(warnings)
}

/// 警告段统一渲染（有警告才加段，逐行前缀「警告：」）。
fn render_warnings(body: String, warnings: &[RuntimeWarning]) -> String {
    if warnings.is_empty() {
        return body;
    }
    let mut out = body;
    out.push_str(&crate::error::doc_fixed_zh(
        soxbot_core::i18n::Key::RtOpsWarnHeader,
        &[],
    ));
    for w in warnings {
        // ★ 本段是**结构化输出体**（`config get/list/set` 的机器可读面，恒 zh）——
        //   与 `main.rs` 的人类可读逐行警告不同：本段是 `config get/list/set` 的**输出体**，
        //   整链恒 zh（台账 §26.4「登记不翻」+ §23.2：同链一起不翻，不是半翻译）。
        out.push_str(&crate::error::doc_fixed_zh(
            soxbot_core::i18n::Key::RtOpsWarnLine,
            &[&w.message(soxbot_core::i18n::Lang::Zh)],
        ));
    }
    out
}

/// 对象递归平铺为 `点路径 = 紧凑JSON` 行（数组/标量原样紧凑输出）。
fn flatten(value: &Value, prefix: String, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let path = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(v, path, out);
            }
        }
        other => {
            let rendered = serde_json::to_string(other).unwrap_or_default();
            out.push(format!("{prefix} = {rendered}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::RuntimePaths;

    /// 最小合法模板（同 init.rs config_json 形；路径串仅占位）。
    fn template(root: &std::path::Path) -> String {
        let session_dir = root.join("sessions").display().to_string();
        let log_dir = root.join("logs").display().to_string();
        format!(
            r#"{{
  "schema_version": 1,
  "defaultProvider": "jingyuan",
  "defaultModel": "glm-5.3",
  "defaultThinkingLevel": "off",
  "sessionDir": "{session_dir}",
  "approval": {{ "mode": "ask" }},
  "concurrency": {{ "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" }},
  "logging": {{ "level": "info", "dir": "{log_dir}" }}
}}
"#
        )
    }

    fn setup() -> (tempfile::TempDir, RuntimePaths) {
        let dir = tempfile::tempdir().expect("tmpdir");
        let paths = RuntimePaths::from_root(dir.path());
        std::fs::create_dir_all(dir.path()).expect("mkdir");
        std::fs::write(config_path(&paths), template(dir.path())).expect("写模板");
        (dir, paths)
    }

    /// TC-D2-1：get/set/list 往返——set 后文件复验通过且 get 读回新值。
    #[test]
    fn t1_config_get_set_list_roundtrip() {
        let (_dir, paths) = setup();
        // get 标量。
        let got = get(&paths, "defaultModel").expect("get");
        assert!(got.starts_with("\"glm-5.3\""), "叶值 JSON 形：{got}");
        // set 字符串（裸字面量按字符串落）。
        set(&paths, "defaultModel", "gpt-x").expect("set 字符串");
        assert!(
            get(&paths, "defaultModel")
                .expect("get 回读")
                .contains("gpt-x")
        );
        // set 数字（JSON 字面量优先）。
        set(&paths, "concurrency.max_concurrent_runs", "4").expect("set 数字");
        assert!(
            get(&paths, "concurrency.max_concurrent_runs")
                .expect("get 数字")
                .contains("4")
        );
        // list 平铺含更新值与并发键。
        let listed = list(&paths).expect("list");
        assert!(listed.contains("defaultModel = \"gpt-x\""), "{listed}");
        assert!(listed.contains("concurrency.max_concurrent_runs = 4"));
        // set 后文件仍过全量校验。
        assert!(validate_file(&paths).is_ok(), "set 后复验必须通过");
    }

    /// #108-R6 补测：叶下钻缺段 ⇒ 提示可用同级键（sibs 信息面）。
    #[test]
    fn t1_config_deep_missing_seg_lists_siblings() {
        let (_dir, paths) = setup();
        let e = get(&paths, "logging.nope").expect_err("对象内缺键拒");
        assert!(format!("{e}").contains("可用键"), "{e}");
        let e = get(&paths, "logging.level.deep").expect_err("叶下钻拒");
        assert!(format!("{e}").contains("非对象值"), "{e}");
    }

    /// #108-R6 补测：未知键告警渲染（get 面附加警告段——F6 容忍不拒启）。
    #[test]
    fn t1_config_unknown_key_warns_in_get_output() {
        let (_dir, paths) = setup();
        let body = template(paths.root());
        let with_unknown = body.replace(
            "{\n  \"schema_version\": 1,",
            "{\n  \"zzUnknown\": 1,\n  \"schema_version\": 1,",
        );
        std::fs::write(config_path(&paths), with_unknown).expect("写 config");
        let out = get(&paths, "defaultModel").expect("get 应容忍未知键");
        assert!(out.contains("警告："), "应渲染警告段：{out}");
    }

    /// TC-D2-1：fail-closed——未知顶层键/空段/叶下钻/缺键，全部拒绝并列可用键。
    #[test]
    fn t1_config_get_unknown_fails_closed() {
        let (_dir, paths) = setup();
        let e = get(&paths, "nope").expect_err("未知顶层键拒");
        assert!(format!("{e}").contains("合法顶层键"));
        let e = get(&paths, "default..model").expect_err("空段拒");
        assert!(format!("{e}").contains("空段"));
        let e = get(&paths, "").expect_err("空键拒");
        assert!(format!("{e}").contains("键名为空"));
        let e = get(&paths, "defaultModel.sub").expect_err("标量下钻拒");
        assert!(format!("{e}").contains("非对象"));
        let e = get(&paths, "concurrency.nope").expect_err("缺键拒");
        assert!(format!("{e}").contains("不存在"));
    }

    /// #108-T8 波13：load fail-closed 双臂（缺文件/坏 JSON）+ set 深路 parent_object_mut 双臂。
    #[test]
    fn t8_config_load_fail_and_set_deep_arms() {
        let (_dir, paths) = setup();
        // 缺文件 ⇒ 读取失败（提示先 --init）。
        std::fs::remove_file(config_path(&paths)).expect("删 config");
        let e = get(&paths, "defaultModel").expect_err("缺文件应拒");
        assert!(format!("{e}").contains("文件不存在"), "{e}");
        // 坏 JSON ⇒ 解析失败。
        std::fs::write(config_path(&paths), "{oops").expect("写坏 JSON");
        let e = get(&paths, "defaultModel").expect_err("坏 JSON 应拒");
        assert!(format!("{e}").contains("解析失败"), "{e}");
        // 恢复模板 ⇒ set 深路 parent_object_mut 双臂（位归实证：叶缺键自动建段；
        // 只有 parents 中间缺段/标量中间段才触发拒绝）。
        std::fs::write(config_path(&paths), template(paths.root())).expect("写模板");
        let e = set(&paths, "logging.zzz.w", "1").expect_err("中间缺段应拒");
        assert!(format!("{e}").contains("可用键"), "{e}");
        let e = set(&paths, "defaultModel.x.y", "1").expect_err("标量中间段应拒");
        assert!(format!("{e}").contains("非对象值"), "{e}");
    }

    /// TC-D2-1：set 原子性——任何失败不触碰原文件；先复验后落盘。
    #[test]
    fn t1_config_set_fails_closed_and_atomic() {
        let (_dir, paths) = setup();
        let before = std::fs::read_to_string(config_path(&paths)).expect("读原文件");
        // 未知顶层键。
        assert!(set(&paths, "nope.x", "1").is_err());
        // 缺中间对象（不越权造结构）。
        assert!(set(&paths, "a.b.c", "1").is_err());
        // 复验不通过（把枚举字段设为非法值）。
        assert!(set(&paths, "approval.mode", "wat").is_err());
        // 原文件逐字节未变。
        let after = std::fs::read_to_string(config_path(&paths)).expect("读后文件");
        assert_eq!(before, after, "失败的 set 不得触碰原文件");
        // 成功路径后无残留 tmp。
        set(&paths, "defaultThinkingLevel", "low").expect("合法 set");
        assert!(!config_path(&paths).with_extension("json.tmp").exists());
    }
}
