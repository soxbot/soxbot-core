//! prompt 模板库（#177 T1——markdown 即模板，`$ARGS` 占位 + 填入输入框语义）。
//!
//! 声明形态：`<根>/templates/<name>.md`。正文 = prompt 模板；首个非空行 = 描述。
//! 与 [`crate::custom_commands`] 同构，差异两点：
//! * 语义：模板命中 ⇒ `$ARGS` 展开后**填入输入框**（可编辑、不自动发送），
//!   而非直接注入用户消息——调用面在 shell-tui，本层只产文本。
//! * 优先级：**内建 > 技能 > 自定义命令 > 模板**（第四级候选；模板 id 与内建/技能/
//!   自定义命令重名时不可见——冲突告警由调用方在注册面统一产出）。
//!
//! 根（与 commands/skills 同布局）：
//! * 用户级：`$SOXBOT_HOME/templates/`
//! * 工作区级：`<workspace>/.soxbot/templates/`
//!
//! 解析纯逻辑不读盘；`discover` 读盘但零解释执行（与 M2 同安全边界）。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "templates";

use std::path::{Path, PathBuf};

use crate::custom_commands::valid_command_name;

/// 单个 prompt 模板（发现产物）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptTemplate {
    /// 模板名（文件名 stem；`/<name>` 调用）。
    pub name: String,
    /// 模板正文（md 全文；`$ARGS` 展开后填入输入框）。
    pub content: String,
    /// 描述（首个非空行；补全/台账展示）。
    pub desc: String,
    /// 来源根（诊断/台账）。
    pub source: PathBuf,
}

/// 发现错误清单（fail-loud 逐条回显；不中断其余模板——与 M2 同宽容度）。
#[derive(Debug, Default, Clone)]
pub struct TemplateLibrary {
    templates: Vec<PromptTemplate>,
    errors: Vec<String>,
}

impl TemplateLibrary {
    /// 扫描两级根（user 先于 workspace；同 id 跨层并存 = **歧义**——`find` 报错，
    /// discover 层保留两者）。
    #[must_use]
    pub fn discover(user: Option<&Path>, workspace: Option<&Path>) -> Self {
        let mut templates = Vec::new();
        let mut errors = Vec::new();
        for (label, root) in [("user", user), ("workspace", workspace)] {
            let Some(root) = root else { continue };
            if !root.is_dir() {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(root) else {
                errors
                    .push(crate::i18n::Key::TplReadDirFail.render(crate::i18n::Lang::Zh, &[label]));
                continue;
            };
            let mut names: Vec<String> = entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .collect();
            names.sort(); // 确定性
            for fname in names {
                let Some(stem) = fname.strip_suffix(".md").filter(|s| !s.is_empty()) else {
                    // 防御臂：与 custom_commands 同款——`extension()` 语义下实际不可达。
                    continue;
                };
                if !valid_command_name(&stem) {
                    errors.push(
                        crate::i18n::Key::TplNameDomain.render(crate::i18n::Lang::Zh, &[&fname]),
                    );
                    continue;
                }
                match std::fs::read_to_string(root.join(&fname)) {
                    Ok(content) => {
                        let desc = content
                            .lines()
                            .map(str::trim)
                            .find(|l| !l.is_empty())
                            .unwrap_or("")
                            .to_string();
                        templates.push(PromptTemplate {
                            name: stem.to_string(),
                            content,
                            desc,
                            source: root.join(&fname),
                        });
                    }
                    Err(e) => errors.push(
                        crate::i18n::Key::TplReadFail
                            .render(crate::i18n::Lang::Zh, &[&fname, &e.to_string()]),
                    ),
                }
            }
        }
        Self { templates, errors }
    }

    /// 全部模板（发现序：user 层在前、层内字典序）。
    #[must_use]
    pub fn templates(&self) -> &[PromptTemplate] {
        &self.templates
    }

    /// 错误清单（fail-loud 回显面）。
    #[must_use]
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// 模板名精确查找（第四级候选；同 id 跨层并存 ⇒ 歧义报错——不猜、不静默）。
    pub fn find(&self, name: &str) -> Result<&PromptTemplate, TemplateLookupError> {
        let hits: Vec<&PromptTemplate> = self.templates.iter().filter(|t| t.name == name).collect();
        match hits.as_slice() {
            [one] => Ok(one),
            [] => Err(TemplateLookupError::NotFound),
            _ => Err(TemplateLookupError::Ambiguous {
                candidates: hits
                    .iter()
                    .map(|t| t.source.display().to_string())
                    .collect(),
            }),
        }
    }
}

/// 查找错误（与 `CustomLookupError` 同构语义）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateLookupError {
    NotFound,
    Ambiguous { candidates: Vec<String> },
}

/// `$ARGS` 占位展开（T1 语义：模板正文中的 `$ARGS` 替换为调用方传入的参数文本；
/// 未传参数时 `$ARGS` 展开为空串——模板其余文本原样保留）。
#[must_use]
pub fn expand_args(content: &str, args: Option<&str>) -> String {
    content.replace("$ARGS", args.unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(root: &Path, name: &str, body: &str) {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(root.join(name), body).unwrap();
    }

    #[test]
    fn tc_t1_1_discover_two_roots_sorted() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        let w = dir.path().join("w");
        mk(&u, "review.md", "# 代码评审模板\n请评审：$ARGS");
        mk(&w, "deploy.md", "部署检查单");
        let lib = TemplateLibrary::discover(Some(&u), Some(&w));
        assert_eq!(lib.templates().len(), 2);
        assert_eq!(lib.templates()[0].name, "review"); // user 层在前
        assert_eq!(lib.templates()[0].desc, "# 代码评审模板");
        assert_eq!(lib.templates()[1].name, "deploy");
    }

    #[test]
    fn tc_t1_2_missing_roots_empty_no_error() {
        let dir = tempfile::tempdir().unwrap();
        let lib = TemplateLibrary::discover(Some(&dir.path().join("nope")), None);
        assert!(lib.templates().is_empty());
        assert!(lib.errors().is_empty()); // 根不存在 = 零声明（与 mcp.json/commands 同口径）
    }

    #[test]
    fn tc_t1_3_bad_name_reported() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, "Bad Name.md", "x");
        let lib = TemplateLibrary::discover(Some(&u), None);
        assert!(lib.templates().is_empty());
        assert_eq!(lib.errors().len(), 1);
        assert!(!lib.errors()[0].is_empty());
    }

    #[test]
    fn tc_t1_4_same_id_across_layers_is_ambiguous() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        let w = dir.path().join("w");
        mk(&u, "dup.md", "user 版");
        mk(&w, "dup.md", "workspace 版");
        let lib = TemplateLibrary::discover(Some(&u), Some(&w));
        assert_eq!(lib.templates().len(), 2);
        let Err(TemplateLookupError::Ambiguous { candidates }) = lib.find("dup") else {
            panic!("期望歧义");
        };
        assert_eq!(candidates.len(), 2);
    }

    #[test]
    fn tc_t1_5_find_hit_and_miss() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, "review.md", "# 评审\n$ARGS");
        let lib = TemplateLibrary::discover(Some(&u), None);
        assert_eq!(lib.find("review").unwrap().content, "# 评审\n$ARGS");
        assert_eq!(lib.find("nope"), Err(TemplateLookupError::NotFound));
    }

    #[test]
    fn tc_t1_6_expand_args_forms() {
        // 有参替换 / 无参展开空串 / 多处占位 / 无占位原样。
        assert_eq!(
            expand_args("评审：$ARGS", Some("src/main.rs")),
            "评审：src/main.rs"
        );
        assert_eq!(expand_args("评审：$ARGS", None), "评审：");
        assert_eq!(expand_args("$ARGS 再 $ARGS", Some("x")), "x 再 x");
        assert_eq!(expand_args("无占位", Some("x")), "无占位");
    }

    // #223 M3（Windows port）：同 `custom_commands` 的 `readdir_denied`——
    // `chmod 000` 是 POSIX 语义，Windows 上无等价手段 ⇒ 仅 Unix 跑。
    #[cfg(unix)]
    #[test]
    fn tc_t1_7_readdir_denied_reported() {
        if std::env::var("USER").map(|u| u == "root").unwrap_or(false) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, "hidden.md", "内容");
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::Permissions::from_mode(0o000)
        };
        std::fs::set_permissions(&u, mode).unwrap();
        let lib = TemplateLibrary::discover(Some(&u), None);
        let restore = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::Permissions::from_mode(0o755)
        };
        let _ = std::fs::set_permissions(&u, restore);
        assert!(lib.templates().is_empty());
        assert_eq!(lib.errors().len(), 1);
    }

    /// #177 T1（coverage 棘轮）：文件**不可读**（断链）⇒ 逐条错误不中断其余模板
    /// （与 M2 `tc_ac3_7` 同款断链守卫）。
    #[test]
    fn tc_t1_8_broken_symlink_reported_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let u = dir.path().join("u");
        mk(&u, "ok.md", "正文");
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("gone.md"), u.join("broken.md")).unwrap();
        let lib = TemplateLibrary::discover(Some(&u), None);
        assert_eq!(lib.templates().len(), 1);
        #[cfg(unix)]
        assert_eq!(lib.errors().len(), 1);
    }
}
