//! CLI 帮助系统（#124 / CLI-2）。
//!
//! **单一真源**：帮助文本**全部**由本文件的表（[`GROUPS`] / [`SUBCOMMANDS`]）派生，
//! 不在 `main.rs` 或 `args.rs` 里另写帮助字符串。
//!
//! **防漂移（#124 AC-9）**：`help_covers_every_parser_flag` 扫描 `args.rs` 的
//! **非测试段**源码，抽出所有「旗标形」字符串字面量（`-x` / `--xxx`，含 `--xxx=` 变体），
//! 断言**每一个**都出现在帮助文本里 —— **新增旗标忘记写帮助 ⇒ 测试失败**。
//!
//! 反向约束（帮助里写了但解析器不认）由两条共同保证：本表的 `forms` 只登记
//! `args.rs` 已接受的写法（人工评审核对），且 `forms` 同时是 [`all_text`] 的输入 ——
//! 两处不可能各自漂移。
//!
//! # i18n（Epic #169 T3）
//!
//! 表里的**面向用户文案**从 `soxbot_core::i18n` 的消息目录取词（[`Text::Key`]）；
//! **机器标识符**（旗标名、子命令名、用法串、`stdin`、`MiB`、`dark`/`light`）保持字面
//! （[`Text::Lit`]）——翻译它们会让用户认不出该敲什么。
//!
//! 渲染入口一律**按语言**取词：[`top_level`] / [`subcommand`] / [`all_text`] 均接
//! `Lang`。`lang=zh` 的输出与迁移**逐字节相同**（AC-10 护栏，见 `zh_output_is_frozen`）。

use soxbot_core::i18n::{Key, Lang};

/// 一段可翻译或不可翻译的帮助文本（**单一取值入口**）。
///
/// 为什么要一个类型而不是到处 `match lang`：表是 `const`，`Lang` 是**运行时**判定结果
/// ⇒ 只能把「哪个键」存进表、把「取哪个语言的词」留到渲染。这也让「表里有中文没走目录」
/// 这一失效形态变成**类型问题**（表字段是 [`Text`]，不是 `&'static str`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    /// 原样字面（机器标识符 / 旗标 / 用法串 / 三语同形）。
    Lit(&'static str),
    /// 从消息目录按语言取词。
    Key(Key),
}

impl Text {
    /// 原样字面（`const` 上下文可用）。
    #[must_use]
    pub const fn lit(s: &'static str) -> Self {
        Text::Lit(s)
    }

    /// 目录键（`const` 上下文可用）。
    #[must_use]
    pub const fn key(k: Key) -> Self {
        Text::Key(k)
    }

    /// 取该语言下的文本。
    #[must_use]
    pub fn get(self, lang: Lang) -> &'static str {
        match self {
            Text::Lit(s) => s,
            Text::Key(k) => k.get(lang),
        }
    }
}

/// 一条选项的帮助。
pub struct FlagHelp {
    /// 全部可接受的写法（长/短形）。帮助以 `forms.join(", ")` 呈现。
    pub forms: &'static [&'static str],
    /// 取值占位（如 `<目标>`）；无取值用 `Text::lit("")`。
    pub value: Text,
    /// 一行说明。
    pub desc: Text,
}

/// 一组选项（分组标题 + 组内条目）。
pub struct HelpGroup {
    pub title: Text,
    pub flags: &'static [FlagHelp],
}

/// 子命令（名字 / 用法 / 说明）。
pub struct SubcommandHelp {
    /// 子命令名（机器标识符，不翻译）。
    pub name: &'static str,
    /// 用法串（旗标/占位符形态，不翻译）。
    pub usage: &'static str,
    /// 一行说明。
    pub desc: Text,
}

/// **首轮输入面**的帮助条目（#133 T6.6）。
///
/// `@path` 与管道 stdin **不是旗标**（不匹配 AC-9 的「旗标形」扫描），
/// 故单列此表并由 `help_covers_first_input_face` 断言其**真的进过帮助正文**。
pub const FIRST_INPUT_HELP: &[(Text, Text)] = &[
    (
        Text::key(Key::HelpFirstInputPathForm),
        Text::key(Key::HelpFirstInputPathDesc),
    ),
    (
        Text::key(Key::HelpFirstInputStdinForm),
        Text::key(Key::HelpFirstInputStdinDesc),
    ),
];

/// 用法行（总览）。
pub const USAGE: &[Text] = &[
    Text::lit("soxbot"),
    Text::key(Key::HelpUsagePro),
    Text::key(Key::HelpUsageSub),
    Text::lit("soxbot --help"),
];

/// 子命令表。
pub const SUBCOMMANDS: &[SubcommandHelp] = &[
    SubcommandHelp {
        name: "runtime",
        usage: "runtime <start|status|stop|restart|logs|dream>",
        desc: Text::key(Key::HelpSubRuntimeDesc),
    },
    SubcommandHelp {
        name: "doctor",
        usage: "doctor [--export]",
        desc: Text::key(Key::HelpSubDoctorDesc),
    },
    SubcommandHelp {
        name: "auth",
        usage: "auth <list|check>",
        desc: Text::key(Key::HelpSubAuthDesc),
    },
    SubcommandHelp {
        name: "config",
        usage: "config <get|set|list|path|edit>",
        desc: Text::key(Key::HelpSubConfigDesc),
    },
    SubcommandHelp {
        name: "install",
        usage: "install <source>",
        desc: Text::key(Key::HelpSubInstallDesc),
    },
    SubcommandHelp {
        name: "project",
        usage: "project [status|policy]",
        desc: Text::key(Key::HelpSubProjectDesc),
    },
    SubcommandHelp {
        name: "models",
        usage: "models sync [--url <u>] [--out <file>]",
        desc: Text::key(Key::HelpSubModelsDesc),
    },
    SubcommandHelp {
        name: "update",
        usage: "update <--all|--skills|--models|--self>",
        desc: Text::key(Key::HelpSubUpdateDesc),
    },
    SubcommandHelp {
        name: "init",
        usage: "--init [--force]",
        desc: Text::key(Key::HelpSubInitDesc),
    },
    SubcommandHelp {
        name: "onboard",
        usage: "onboard",
        desc: Text::key(Key::HelpSubOnboardDesc),
    },
];

/// 选项分组表（帮助的**唯一**真源）。
pub const GROUPS: &[HelpGroup] = &[
    HelpGroup {
        title: Text::key(Key::HelpGroupRuntimeOutput),
        flags: &[
            FlagHelp {
                forms: &["-p", "--print"],
                value: Text::key(Key::HelpFlagPrintValue),
                desc: Text::key(Key::HelpFlagPrintDesc),
            },
            FlagHelp {
                forms: &["--mode"],
                value: Text::lit("<json|rpc>"),
                desc: Text::key(Key::HelpFlagModeDesc),
            },
            FlagHelp {
                forms: &["--system-prompt"],
                value: Text::key(Key::HelpFlagPromptValue),
                desc: Text::key(Key::HelpFlagSysPromptDesc),
            },
            FlagHelp {
                forms: &["--append-system-prompt"],
                value: Text::key(Key::HelpFlagPromptValue),
                desc: Text::key(Key::HelpFlagAppendSysPromptDesc),
            },
            FlagHelp {
                forms: &["-nc", "--no-context-files"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNoContextDesc),
            },
            FlagHelp {
                forms: &["--print-config-schema"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagPrintSchemaDesc),
            },
            FlagHelp {
                forms: &["--render-gallery"],
                value: Text::lit("[--color]"),
                desc: Text::key(Key::HelpFlagRenderGalleryDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::key(Key::HelpGroupModel),
        flags: &[
            FlagHelp {
                forms: &["--model"],
                value: Text::lit("<pattern|provider/id[:thinking]>"),
                desc: Text::key(Key::HelpFlagModelDesc),
            },
            FlagHelp {
                forms: &["--provider"],
                value: Text::lit("<name>"),
                desc: Text::key(Key::HelpFlagProviderDesc),
            },
            FlagHelp {
                forms: &["--thinking"],
                value: Text::lit("<off|minimal|low|medium|high|xhigh|max>"),
                desc: Text::key(Key::HelpFlagThinkingDesc),
            },
            FlagHelp {
                forms: &["--models"],
                value: Text::lit("<patterns>"),
                desc: Text::key(Key::HelpFlagModelsDesc),
            },
            FlagHelp {
                forms: &["--api-key"],
                value: Text::lit("<key>"),
                desc: Text::key(Key::HelpFlagApiKeyDesc),
            },
            FlagHelp {
                forms: &["--advisor"],
                value: Text::lit("<provider/model>"),
                desc: Text::key(Key::HelpFlagAdvisorDesc),
            },
            FlagHelp {
                forms: &["--list-models"],
                value: Text::lit("[search]"),
                desc: Text::key(Key::HelpFlagListModelsDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::key(Key::HelpGroupRoleSkill),
        flags: &[
            FlagHelp {
                forms: &["--role"],
                value: Text::lit("<name>"),
                desc: Text::key(Key::HelpFlagRoleDesc),
            },
            FlagHelp {
                forms: &["--skill"],
                value: Text::lit("<path>"),
                desc: Text::key(Key::HelpFlagSkillDesc),
            },
            FlagHelp {
                forms: &["--no-skills"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNoSkillsDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::lit("MCP"),
        flags: &[
            FlagHelp {
                forms: &["--mcp"],
                value: Text::lit("<name=path>"),
                desc: Text::key(Key::HelpFlagMcpDesc),
            },
            FlagHelp {
                forms: &["--no-mcp"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNoMcpDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::key(Key::HelpGroupApproval),
        flags: &[
            FlagHelp {
                forms: &["--approval-policy"],
                value: Text::lit("<auto|ask|deny|deny-readonly>"),
                desc: Text::key(Key::HelpFlagPolicyDesc),
            },
            FlagHelp {
                forms: &["-a"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagApproveDesc),
            },
            FlagHelp {
                forms: &["--no-approve"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNoApproveDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::key(Key::HelpGroupSession),
        flags: &[
            FlagHelp {
                forms: &["-c", "--continue"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagContinueDesc),
            },
            FlagHelp {
                forms: &["-r", "--resume"],
                value: Text::lit("[<id>]"),
                desc: Text::key(Key::HelpFlagResumeDesc),
            },
            FlagHelp {
                forms: &["--session"],
                value: Text::lit("<id|path>"),
                desc: Text::key(Key::HelpFlagSessionDesc),
            },
            FlagHelp {
                forms: &["--fork"],
                value: Text::lit("<id|path>"),
                desc: Text::key(Key::HelpFlagForkDesc),
            },
            FlagHelp {
                forms: &["--new"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNewDesc),
            },
            FlagHelp {
                forms: &["-n", "--name"],
                value: Text::lit("<title>"),
                desc: Text::key(Key::HelpFlagNameDesc),
            },
            FlagHelp {
                forms: &["--session-dir"],
                value: Text::lit("<dir>"),
                desc: Text::key(Key::HelpFlagSessionDirDesc),
            },
            FlagHelp {
                forms: &["--no-session"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNoSessionDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::key(Key::HelpGroupTools),
        flags: &[
            FlagHelp {
                forms: &["-t", "--tools"],
                value: Text::lit("<csv>"),
                desc: Text::key(Key::HelpFlagToolsDesc),
            },
            FlagHelp {
                forms: &["-xt", "--exclude-tools"],
                value: Text::lit("<csv>"),
                desc: Text::key(Key::HelpFlagExcludeToolsDesc),
            },
            FlagHelp {
                forms: &["-nt", "--no-tools"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNoToolsDesc),
            },
            FlagHelp {
                forms: &["-nbt", "--no-builtin-tools"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNoBuiltinDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::key(Key::HelpGroupUi),
        flags: &[
            FlagHelp {
                forms: &["--theme"],
                value: Text::key(Key::HelpFlagThemeValue),
                desc: Text::key(Key::HelpFlagThemeDesc),
            },
            FlagHelp {
                forms: &["--use-theme"],
                value: Text::key(Key::HelpFlagThemeValue),
                desc: Text::key(Key::HelpFlagUseThemeDesc),
            },
            FlagHelp {
                forms: &["--no-themes"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagNoThemesDesc),
            },
            FlagHelp {
                forms: &["--verbose"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagVerboseDesc),
            },
            FlagHelp {
                forms: &["--offline"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagOfflineDesc),
            },
            // #196 M3（Q3A）：沙盒放宽旗——显式登记（AC-9 守卫）。
            FlagHelp {
                forms: &["--dangerously-bypass"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagDangerouslyBypassDesc),
            },
            FlagHelp {
                forms: &["--tui-mode"],
                value: Text::lit("<regular|fullscreen>"),
                desc: Text::key(Key::HelpFlagTuiModeDesc),
            },
            FlagHelp {
                forms: &["--runtime"],
                value: Text::lit("<auto|spawn|attach>"),
                desc: Text::key(Key::HelpFlagRuntimeDesc),
            },
            FlagHelp {
                forms: &["--runtime-url"],
                value: Text::lit("<socket>"),
                desc: Text::key(Key::HelpFlagRuntimeUrlDesc),
            },
            FlagHelp {
                forms: &["--runtime-mode"],
                value: Text::lit("<in-process|protocol>"),
                desc: Text::key(Key::HelpFlagRuntimeModeDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::key(Key::HelpGroupSubOpts),
        flags: &[
            FlagHelp {
                forms: &["--force"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagForceDesc),
            },
            FlagHelp {
                forms: &["--export"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagExportDesc),
            },
            FlagHelp {
                forms: &["--url"],
                value: Text::lit(" <u>"),
                desc: Text::key(Key::HelpFlagSyncUrlDesc),
            },
            FlagHelp {
                forms: &["--out"],
                value: Text::lit(" <file>"),
                desc: Text::key(Key::HelpFlagSyncOutDesc),
            },
            FlagHelp {
                forms: &["--all"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagAllDesc),
            },
            FlagHelp {
                forms: &["--skills"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagSkillsDesc),
            },
            FlagHelp {
                forms: &["--models"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagUpdateModelsDesc),
            },
            FlagHelp {
                forms: &["--self"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagSelfDesc),
            },
        ],
    },
    HelpGroup {
        title: Text::key(Key::HelpGroupMeta),
        flags: &[
            FlagHelp {
                forms: &["-h", "--help"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagHelpDesc),
            },
            FlagHelp {
                forms: &["-V", "-v", "--version"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagVersionDesc),
            },
            FlagHelp {
                forms: &["--"],
                value: Text::lit(""),
                desc: Text::key(Key::HelpFlagDoubleDashDesc),
            },
        ],
    },
];

/// 单条选项的渲染文本（`-p, --print <目标>` 形）。
fn render_flag(f: &FlagHelp, lang: Lang) -> String {
    let names = f.forms.join(", ");
    let value = f.value.get(lang);
    if value.is_empty() {
        names
    } else {
        format!("{names} {value}")
    }
}

/// 总览帮助。
#[must_use]
pub fn top_level(lang: Lang) -> String {
    let mut s = String::new();
    s.push_str(&Key::HelpTopTitle.render(lang, &[&crate::version_line()]));
    s.push_str(Key::HelpUsageHeader.get(lang));
    for u in USAGE {
        s.push_str(&format!("  {}\n", u.get(lang)));
    }
    s.push_str(Key::HelpSubcommandsHeader.get(lang));
    for c in SUBCOMMANDS {
        s.push_str(&format!("  {:<44} {}\n", c.usage, c.desc.get(lang)));
    }
    s.push_str(Key::HelpOptionsHeader.get(lang));
    for g in GROUPS {
        s.push_str(&format!("\n  {}\n", g.title.get(lang)));
        for f in g.flags {
            s.push_str(&format!(
                "    {:<38} {}\n",
                render_flag(f, lang),
                f.desc.get(lang)
            ));
        }
    }
    s.push_str(Key::HelpFirstInputHeader.get(lang));
    for (form, desc) in FIRST_INPUT_HELP {
        s.push_str(&format!("    {:<38} {}\n", form.get(lang), desc.get(lang)));
    }
    s.push_str(Key::HelpSubcommandHelpHint.get(lang));
    s
}

/// 子命令帮助；未知 topic 返回 `None`。
#[must_use]
pub fn subcommand(topic: &str, lang: Lang) -> Option<String> {
    let c = SUBCOMMANDS.iter().find(|c| c.name == topic)?;
    let mut s = String::new();
    s.push_str(&format!("soxbot {} —— {}\n", c.usage, c.desc.get(lang)));
    s.push_str(&Key::HelpSubUsage.render(lang, &[c.usage]));
    if topic == "update" {
        s.push_str(Key::HelpUpdateTargetsHeader.get(lang));
        for name in ["--all", "--skills", "--models", "--self"] {
            if let Some(f) = GROUPS
                .iter()
                .flat_map(|g| g.flags)
                .find(|f| f.forms.first() == Some(&name))
            {
                s.push_str(&format!("  {:<12} {}\n", name, f.desc.get(lang)));
            }
        }
        // S5/D8=B：`update skills`（无横线）与 `--skills` 同义；只此一个无横线形态。
        s.push_str(Key::HelpUpdateSkillsAlias.get(lang));
    }
    if topic == "config" {
        s.push_str(Key::HelpConfigActionsHeader.get(lang));
        for (a, d) in [
            (Text::key(Key::HelpConfigGetForm), Key::HelpConfigGetDesc),
            (Text::key(Key::HelpConfigSetForm), Key::HelpConfigSetDesc),
            (Text::lit("list"), Key::HelpConfigListDesc),
            (Text::lit("path"), Key::HelpConfigPathDesc),
            (Text::lit("edit"), Key::HelpConfigEditDesc),
        ] {
            s.push_str(&format!(
                "  {:<20} {}\n",
                a.get(lang),
                Text::Key(d).get(lang)
            ));
        }
    }
    s.push_str(Key::HelpOverviewHint.get(lang));
    // P1 / plan-memory-dream：`runtime dream` 专有段（旗面与 models sync 同形登记——
    // AC-9 扫描的是 args.rs 字面量，帮助漏写即红；此段是 dream 的唯一帮助面）。
    if topic == "runtime" {
        s.push_str(Key::HelpDreamFlagsHeader.get(lang));
        for (form, value, desc) in [
            ("--apply", "", Key::HelpFlagDreamApplyDesc),
            ("--max-items", "<N>", Key::HelpFlagDreamMaxItemsDesc),
        ] {
            let value_part = if value.is_empty() {
                String::new()
            } else {
                format!(" {value}")
            };
            s.push_str(&format!(
                "  {:<24}  {}\n",
                format!("{form}{value_part}"),
                Text::Key(desc).get(lang)
            ));
        }
    }
    Some(s)
}

/// 帮助**全文**（总览 + 每个子命令；AC-9 断言与人工核对共用）。
#[must_use]
pub fn all_text(lang: Lang) -> String {
    let mut s = top_level(lang);
    for c in SUBCOMMANDS {
        if let Some(t) = subcommand(c.name, lang) {
            s.push_str(&t);
        }
    }
    s
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;

    /// `args.rs` 的**非测试段**源码（防漂移扫描面）。
    fn parser_source() -> &'static str {
        let src = include_str!("args.rs");
        match src.find("#[cfg(test)]") {
            Some(i) => &src[..i],
            None => src, // 无测试段 ⇒ 全文（防御臂；args.rs 现含测试段，恒不走）
        }
    }

    /// 防御臂直测：`parser_source` 恒返回非空（args.rs 含 `#[cfg(test)]` ⇒ 截断段）。
    #[test]
    fn parser_source_never_empty() {
        let s = parser_source();
        assert!(!s.is_empty());
        assert!(s.contains("pub struct"), "非测试段应含主结构");
        assert!(!s.contains("#[cfg(test)]"), "测试段被截除");
    }

    /// 抽出「旗标形」字符串字面量（`-x` / `--xxx`，含 `--xxx=` 变体）。
    fn flag_literals(src: &str) -> Vec<String> {
        let mut out = Vec::new();
        let bytes: Vec<char> = src.chars().collect();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == '"' {
                let start = i + 1;
                let mut j = start;
                while j < bytes.len() && bytes[j] != '"' {
                    j += 1;
                }
                let lit: String = bytes[start..j].iter().collect();
                let norm = lit.strip_suffix('=').unwrap_or(&lit);
                if is_flag_shaped(norm) {
                    out.push(norm.to_string());
                }
                i = j + 1;
            } else {
                i += 1;
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// 旗标形：`-` 开头，其余全为字母/数字/`-`/`_`，且至少含一个字母
    /// （兼容 `--xxx` 长形的第二个 `-`；排除「`-p 需要…`」这类句子）。
    fn is_flag_shaped(s: &str) -> bool {
        let mut cs = s.chars();
        if cs.next() != Some('-') {
            return false;
        }
        let rest: Vec<char> = cs.collect();
        !rest.is_empty()
            && rest
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            && rest.iter().any(|c| c.is_ascii_alphabetic())
    }

    /// **AC-9**：解析器接受的每个旗标都必须在帮助里有登记（新增旗标忘写帮助 ⇒ 失败）。
    #[test]
    fn help_covers_every_parser_flag() {
        let text = all_text(Lang::Zh);
        let missing: Vec<String> = flag_literals(parser_source())
            .into_iter()
            .filter(|f| !text.contains(f.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "以下旗标已在 args.rs 实现但帮助未登记（AC-9）：{missing:?}"
        );
    }

    /// **#133 AC-6 / T6.6**：**位置参数面**（`@path` / 管道 stdin）必须在帮助里登记。
    ///
    /// AC-9（`help_covers_every_parser_flag`）只扫**旗标形**字面量，
    /// `@path` 与 stdin **不是旗标** ⇒ 会漏；故单列断言。
    #[test]
    fn help_covers_first_input_face() {
        use crate::args::ATTACHMENT_PREFIX;
        let text = all_text(Lang::Zh);
        assert!(
            text.contains(ATTACHMENT_PREFIX),
            "帮助未登记附件前缀 {ATTACHMENT_PREFIX:?}（解析器已支持裸位置参数附件）"
        );
        for must in ["stdin", "5 MiB"] {
            assert!(
                text.contains(must),
                "帮助未登记首轮输入口径 {must:?}（实现了但帮助里没有）"
            );
        }
    }

    /// **#133 T6.6**：帮助写的上限「5 MiB」必须**真的是** `STDIN_LIMIT_BYTES`。
    ///
    /// 上限一改而帮助未同步 ⇒ 此断言红（数字漂移窗口闭合）。
    #[test]
    fn stdin_limit_label_matches_runtime_constant() {
        assert_eq!(
            soxbot_runtime::run::STDIN_LIMIT_BYTES,
            5 * 1024 * 1024,
            "stdin 上限已变 ⇒ 请同步帮助正文的「5 MiB」与 cli-surface.md"
        );
    }

    /// 扫描面非空且含已知旗标（断言扫到东西，防止「扫描失效 ⇒ 恒真通过」）。
    #[test]
    fn parser_scan_is_not_vacuous() {
        let lits = flag_literals(parser_source());
        assert!(lits.len() >= 15, "扫描面过小，疑似解析失败：{lits:?}");
        for must in ["-p", "-a", "--version", "--init", "--approval-policy"] {
            assert!(lits.iter().any(|l| l == must), "扫描漏了 {must}");
        }
    }

    /// 测试段不得被扫入（`--wat` / `--bogus` 只存在于测试里）。
    #[test]
    fn test_module_is_excluded_from_scan() {
        let lits = flag_literals(parser_source());
        assert!(!lits.iter().any(|l| l == "--wat" || l == "--bogus"));
    }

    /// 帮助文本每个分组非空，且总览含用法与子命令。
    #[test]
    fn help_shape_is_complete() {
        let t = top_level(Lang::Zh);
        for g in GROUPS {
            assert!(!g.title.get(Lang::Zh).is_empty());
            assert!(!g.flags.is_empty(), "分组「{}」为空", g.title.get(Lang::Zh));
            for f in g.flags {
                assert!(
                    !f.forms.is_empty(),
                    "分组「{}」有条目无写法",
                    g.title.get(Lang::Zh)
                );
                assert!(
                    !f.desc.get(Lang::Zh).is_empty(),
                    "分组「{}」有条目无说明",
                    g.title.get(Lang::Zh)
                );
            }
        }
        for c in SUBCOMMANDS {
            assert!(t.contains(c.usage), "总览缺子命令用法：{}", c.usage);
        }
        assert!(t.contains("用法："));
        assert!(t.contains("--help"));
    }

    /// 子命令帮助可达；未知 topic 返回 None（fail-closed，不静默给总览）。
    #[test]
    fn subcommand_lookup_matrix() {
        for c in SUBCOMMANDS {
            let h = subcommand(c.name, Lang::Zh).expect("已知子命令必须有帮助");
            assert!(h.contains(c.usage), "{} 帮助缺用法行", c.name);
        }
        assert!(subcommand("nosuch", Lang::Zh).is_none());
    }

    /// `update` / `config` 的**专有段落**（由分组表与动作表派生，非手写）。
    #[test]
    fn subcommand_special_sections() {
        let u = subcommand("update", Lang::Zh).expect("update 有帮助");
        for s in ["--all", "--skills", "--models", "--self"] {
            assert!(u.contains(s), "update 帮助缺 {s}");
        }
        let c = subcommand("config", Lang::Zh).expect("config 有帮助");
        for s in ["get", "set", "list", "path", "edit"] {
            assert!(c.contains(s), "config 帮助缺 {s}");
        }
        // 无专有段落的子命令仍给出用法与总览入口。
        let r = subcommand("runtime", Lang::Zh).expect("runtime 有帮助");
        assert!(r.contains("start"));
        assert!(r.contains("soxbot --help"));
        // `all_text` = 总览 + 逐子命令，不得漏。
        let all = all_text(Lang::Zh);
        assert!(all.contains(&top_level(Lang::Zh)));
        for c in SUBCOMMANDS {
            assert!(all.contains(c.usage), "all_text 漏：{}", c.name);
        }
    }
    /// **AC-10 护栏（T3）**：`lang=zh` 的总览帮助与**迁移前逐字节相同**。
    ///
    /// 为什么用**字面快照**而不是「跑一次旧二进制比对」：旧实现已不存在，运行时比对
    /// 会在下次重构时失去参照物。这里钉的是**当时实测的字节**（`cargo run -- --help`
    /// 在 T3 落地前的输出），一处措辞变化即红。
    ///
    /// ★ 快照只钉**总览**（`top_level`）：它是用户最常看到的入口，且已覆盖全部 9 个分组标题
    /// 与全部旗标行、首轮输入面。子命令帮助由 `subcommand_lookup_matrix` 按结构断言
    /// （不逐字节，避免快照过长掩盖真实漂移）。
    #[test]
    fn zh_output_is_frozen() {
        let raw = include_str!("../tests/data/help-zh.golden");
        // 首行版本号是**动态注入面**（`version_line()` ← CARGO_PKG_VERSION），不属 AC-10
        // 冻结对象；抬版本（0.5.0→0.6.0）时曾因手工同步 golden 漏改而破窗——此处改为
        // 把 golden 首行的 `soxbot <旧版本>` 前缀替换为当前构建版本行后比对，
        // **正文仍逐字节冻结**。golden 首行形状 = `soxbot <版本> —— <描述>`。
        let ver_end = raw.find(" ——").expect("golden 首行含 —— 描述段");
        let old_prefix = &raw[..ver_end]; // "soxbot 0.5.0"
        let expect = raw.replacen(old_prefix, &crate::version_line(), 1);
        assert_eq!(
            top_level(Lang::Zh),
            expect,
            "lang=zh 总览帮助与 T3 迁移前不一致（AC-10：中文用户看到的一字不得变）"
        );
    }

    /// **AC-3**：三语输出**确实不同**（不是只换了 `lang` 值而文案没动）。
    ///
    /// 反向断言（防「三语同形也通过」）：`zh` 与 `ja` 必须含各自语言的**特征字**。
    #[test]
    fn translated_output_differs_per_language() {
        let zh = top_level(Lang::Zh);
        let en = top_level(Lang::En);
        let ja = top_level(Lang::Ja);
        assert_ne!(zh, en, "zh 与 en 输出相同 ⇒ 没真正取词");
        assert_ne!(zh, ja, "zh 与 ja 输出相同 ⇒ 没真正取词");
        assert_ne!(en, ja, "en 与 ja 输出相同 ⇒ 没真正取词");
        // 机器标识符在三语下必须**原样保留**（否则用户认不出要敲什么）。
        for s in [&zh, &en, &ja] {
            for must in ["--tui-mode", "--approval-policy", "stdin", "MiB"] {
                assert!(s.contains(must), "三语输出都必须原样保留 {must:?}：{s}");
            }
        }
        // 各语言特征字（若某语仍是中文/英文 ⇒ 立即暴露）。
        assert!(en.contains("Usage:"), "en 面缺 `Usage:`：{en}");
        assert!(ja.contains("使い方"), "ja 面缺 `使い方`：{ja}");
        assert!(zh.contains("用法："), "zh 面缺 `用法：`：{zh}");
    }

    /// **AC-9 不因 i18n 而削弱**：三语下**每个**解析器旗标都必须仍出现在帮助正文里。
    ///
    /// 只跑 zh 面会漏掉「en/ja 面把某个旗标名一起翻译掉」的失效形态（那样用户按帮助敲
    /// 就会报「未知参数」）。
    #[test]
    fn every_parser_flag_is_present_in_all_three_languages() {
        for lang in Lang::ALL {
            let text = all_text(lang);
            let missing: Vec<String> = flag_literals(parser_source())
                .into_iter()
                .filter(|f| !text.contains(f.as_str()))
                .collect();
            assert!(
                missing.is_empty(),
                "以下旗标在 {lang} 面帮助里缺失（用户会按帮助敲 ⇒ 报未知参数）：{missing:?}"
            );
        }
    }
}
