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

/// 一条选项的帮助。
pub struct FlagHelp {
    /// 全部可接受的写法（长/短形）。帮助以 `forms.join(", ")` 呈现。
    pub forms: &'static [&'static str],
    /// 取值占位（如 `<目标>`）；无取值用 `""`。
    pub value: &'static str,
    /// 一行说明。
    pub desc: &'static str,
}

/// 一组选项（分组标题 + 组内条目）。
pub struct HelpGroup {
    pub title: &'static str,
    pub flags: &'static [FlagHelp],
}

/// 子命令（名字 / 用法 / 说明）。
pub struct SubcommandHelp {
    pub name: &'static str,
    pub usage: &'static str,
    pub desc: &'static str,
}

/// **首轮输入面**的帮助条目（#133 T6.6）。
///
/// `@path` 与管道 stdin **不是旗标**（不匹配 AC-9 的「旗标形」扫描），
/// 故单列此表并由 `help_covers_first_input_face` 断言其**真的进过帮助正文**。
pub const FIRST_INPUT_HELP: &[(&str, &str)] = &[
    (
        "@<路径>",
        "附件（裸位置参数；文本或图片；可多次，按出现序进首轮消息）",
    ),
    (
        "<管道 stdin>",
        "非 TTY 时自动读取并前置（上限 5 MiB，超出 fail-loud）；`@@x` 表示字面 `@x`",
    ),
];

/// 用法行（总览）。
pub const USAGE: &[&str] = &[
    "soxbot",
    "soxbot -p \"<目标>\" [选项]",
    "soxbot <子命令> [选项]",
    "soxbot --help",
];

/// 子命令表。
pub const SUBCOMMANDS: &[SubcommandHelp] = &[
    SubcommandHelp {
        name: "runtime",
        usage: "runtime <start|status|stop|restart|logs>",
        desc: "常驻运行时管理（daemon 架构强制），见 `soxbot runtime --help`",
    },
    SubcommandHelp {
        name: "doctor",
        usage: "doctor [--export]",
        desc: "环境自检；任一检查失败 ⇒ 退出码 1",
    },
    SubcommandHelp {
        name: "config",
        usage: "config <get|set|list|path|edit>",
        desc: "读写 config.json（schema 外键 fail-closed）",
    },
    SubcommandHelp {
        name: "install",
        usage: "install <source>",
        desc: "安装技能/包（源形：path: / git: / npm:）",
    },
    SubcommandHelp {
        name: "update",
        usage: "update <--all|--skills|--models|--self>",
        desc: "更新已安装技能 / 回显模型清单 / 打印升级指引（零下载、零执行）",
    },
    SubcommandHelp {
        name: "init",
        usage: "--init [--force] [--from-pi]",
        desc: "幂等生成 ~/.soxbot 骨架（已存在则跳过，不覆盖）",
    },
];

/// 选项分组表（帮助的**唯一**真源）。
pub const GROUPS: &[HelpGroup] = &[
    HelpGroup {
        title: "运行与输出",
        flags: &[
            FlagHelp {
                forms: &["-p", "--print"],
                value: "<目标>",
                desc: "非交互执行一次；结果打印后退出（成功 0 / 失败 1）",
            },
            FlagHelp {
                forms: &["--mode"],
                value: "<json|rpc>",
                desc: "仅 -p 面：json=事件流 + 交付契约（缺省）；rpc=envelope 帧",
            },
            FlagHelp {
                forms: &["--system-prompt"],
                value: "<文本|路径>",
                desc: "覆盖 base 系统提示；`@路径` = 强制读文件（缺失即报错，不静默当文本）",
            },
            FlagHelp {
                forms: &["--append-system-prompt"],
                value: "<文本|路径>",
                desc: "在 base 系统提示之后追加（路径口径同 --system-prompt）",
            },
            FlagHelp {
                forms: &["-nc", "--no-context-files"],
                value: "",
                desc: "不发现 AGENTS.md / CLAUDE.md 上下文文件（逃生通道）",
            },
            FlagHelp {
                forms: &["--print-config-schema"],
                value: "",
                desc: "打印 config.json 全量 schema 并退出",
            },
        ],
    },
    HelpGroup {
        title: "模型",
        flags: &[
            FlagHelp {
                forms: &["--model"],
                value: "<pattern|provider/id[:thinking]>",
                desc: "本次调用使用的模型（支持内嵌 provider 与前缀档位，如 `openai/gpt-4o:high`）",
            },
            FlagHelp {
                forms: &["--provider"],
                value: "<name>",
                desc: "限定 --model 的搜索面（**需与 --model 同用**）",
            },
            FlagHelp {
                forms: &["--thinking"],
                value: "<off|minimal|low|medium|high|xhigh|max>",
                desc: "推理档位（off/minimal/low/medium/high/xhigh/max）。优先级：本旗 > 角色 [model].thinking > config.defaultThinkingLevel；openai 面发 reasoning_effort（xhigh/max 原样），anthropic 面发 thinking 预算；off = 不发字段",
            },
            FlagHelp {
                forms: &["--models"],
                value: "<patterns>",
                desc: "限定可选模型集（逗号分隔，`*` 通配）；与 --model 冲突时 fail-loud。⚠ soxbot 暂无 Ctrl+P 循环，本旗当前只约束 --model 的解析",
            },
            FlagHelp {
                forms: &["--api-key"],
                value: "<key>",
                desc: "覆盖 provider apiKey 的 $ENV 解析（**仅内存**，不落盘、不进日志）",
            },
            FlagHelp {
                forms: &["--advisor"],
                value: "<provider/model>",
                desc: "#151 顾问模型（单会话，不写回 config；优先于 config.advisorModel；主模型在关键决策点可显式咨询更强模型）",
            },
            FlagHelp {
                forms: &["--list-models"],
                value: "[search]",
                desc: "列出 models.json 可用模型（可选子串过滤）后退出",
            },
        ],
    },
    HelpGroup {
        title: "角色与技能",
        flags: &[
            FlagHelp {
                forms: &["--role"],
                value: "<name>",
                desc: "为本会话指定角色（未知角色 ⇒ 退出码 2）",
            },
            FlagHelp {
                forms: &["--skill"],
                value: "<path>",
                desc: "附加技能根（可重复）",
            },
            FlagHelp {
                forms: &["--no-skills"],
                value: "",
                desc: "禁用技能发现（附加根一并禁用）",
            },
        ],
    },
    HelpGroup {
        title: "MCP",
        flags: &[
            FlagHelp {
                forms: &["--mcp"],
                value: "<name=path>",
                desc: "连接 MCP server（可重复；握手失败 ⇒ fail-closed 退出）",
            },
            FlagHelp {
                forms: &["--no-mcp"],
                value: "",
                desc: "禁用 MCP（与已列 --mcp 互斥）",
            },
        ],
    },
    HelpGroup {
        title: "权限与审批",
        flags: &[
            FlagHelp {
                forms: &["--approval-policy"],
                value: "<auto|ask|deny|deny-readonly>",
                desc: "审批策略（仅 -p 面；重复给值取先出现者并告警）",
            },
            FlagHelp {
                forms: &["-a"],
                value: "",
                desc: "放行一切 bash（非交互全自动）",
            },
            FlagHelp {
                forms: &["--no-approve"],
                value: "",
                desc: "一律不自动放行（deny）",
            },
        ],
    },
    HelpGroup {
        title: "会话（#124 CLI-4）",
        flags: &[
            FlagHelp {
                forms: &["-c", "--continue"],
                value: "",
                desc: "恢复最近的活跃会话（**无活跃会话 ⇒ fail-loud**，不静默新建）",
            },
            FlagHelp {
                forms: &["-r", "--resume"],
                value: "[<id>]",
                desc: "恢复会话；省略 ID ⇒ TUI 弹选择器（`-p` 面无交互 ⇒ 必须给 ID）",
            },
            FlagHelp {
                forms: &["--session"],
                value: "<id|path>",
                desc: "显式指定会话（id 或 `<dir>/<id>.jsonl` 路径）",
            },
            FlagHelp {
                forms: &["--fork"],
                value: "<id|path>",
                desc: "从指定会话**全量**分叉出新会话（= TUI `/clone` 语义）",
            },
            FlagHelp {
                forms: &["--new"],
                value: "",
                desc: "强制新建会话",
            },
            FlagHelp {
                forms: &["-n", "--name"],
                value: "<title>",
                desc: "新建会话的标题（既有会话改名用 TUI `/name`）",
            },
            FlagHelp {
                forms: &["--session-dir"],
                value: "<dir>",
                desc: "会话目录覆盖（缺省 `<SOXBOT_HOME>/sessions`）；路径形引用自带目录**优先**",
            },
            FlagHelp {
                forms: &["--no-session"],
                value: "",
                desc: "**不落盘**（不建 journal、不写索引）；与其它会话选择旗互斥",
            },
        ],
    },
    HelpGroup {
        title: "工具选择（#124 CLI-6）",
        flags: &[
            FlagHelp {
                forms: &["-t", "--tools"],
                value: "<csv>",
                desc: "工具名白名单：**替换**缺省选择（可重复，取并集）；未知名字报错",
            },
            FlagHelp {
                forms: &["-xt", "--exclude-tools"],
                value: "<csv>",
                desc: "工具名黑名单：**最后生效**，压过一切白名单（可重复，取并集）",
            },
            FlagHelp {
                forms: &["-nt", "--no-tools"],
                value: "",
                desc: "全禁工具（含 MCP 外部工具）",
            },
            FlagHelp {
                forms: &["-nbt", "--no-builtin-tools"],
                value: "",
                desc: "禁内置工具，**保留** MCP 外部工具（pi 同口径）",
            },
        ],
    },
    HelpGroup {
        title: "界面与运行态（#124 CLI-7）",
        flags: &[
            FlagHelp {
                forms: &["--theme"],
                value: "<名称>",
                desc: "覆盖 config.theme（dark / light / system / themes/<名>.json 的 <名>）",
            },
            FlagHelp {
                forms: &["--use-theme"],
                value: "<名称>",
                desc: "--theme 的别名（对齐 pi 的名字口径）；两者同给须一致，否则报错",
            },
            FlagHelp {
                forms: &["--no-themes"],
                value: "",
                desc: "忽略 config.theme 且不读 themes/ 目录；自定义名报错（显式 --theme 仍生效）",
            },
            FlagHelp {
                forms: &["--verbose"],
                value: "",
                desc: "启动期把解析后的关键状态打到 stderr（人读；不改行为）",
            },
            FlagHelp {
                forms: &["--offline"],
                value: "",
                desc: "本进程强制 net.enabled=false（关掉 net 组工具，不静默假装联网可用）",
            },
            FlagHelp {
                forms: &["--tui-mode"],
                value: "<regular|fullscreen>",
                desc: "fullscreen=缺省，备用屏（自绘滚动 / ctrl+shift+f 屏内搜索；退出时 dump transcript 回主屏）；regular=inline 主屏（输出进终端原生 scrollback，终端原生搜索/复制/回滚）",
            },
        ],
    },
    HelpGroup {
        title: "子命令选项",
        flags: &[
            FlagHelp {
                forms: &["--force"],
                value: "",
                desc: "--init：已存在的文件也覆盖",
            },
            FlagHelp {
                forms: &["--from-pi"],
                value: "",
                desc: "--init：从 ~/.pi/agent 只读导入现有配置",
            },
            FlagHelp {
                forms: &["--export"],
                value: "",
                desc: "doctor：另落诊断包并打印其路径",
            },
            FlagHelp {
                forms: &["--all"],
                value: "",
                desc: "update：技能重拉 + 模型回显 + 升级指引",
            },
            FlagHelp {
                forms: &["--skills"],
                value: "",
                desc: "update：按 registry 重拉已安装技能",
            },
            FlagHelp {
                forms: &["--models"],
                value: "",
                desc: "update：回显 models.json（只读，不覆写）",
            },
            FlagHelp {
                forms: &["--self"],
                value: "",
                desc: "update：打印版本与升级指引（零下载、零执行）",
            },
        ],
    },
    HelpGroup {
        title: "元信息",
        flags: &[
            FlagHelp {
                forms: &["-h", "--help"],
                value: "",
                desc: "打印本帮助并退出",
            },
            FlagHelp {
                forms: &["-V", "-v", "--version"],
                value: "",
                desc: "打印版本并退出",
            },
            FlagHelp {
                forms: &["--"],
                value: "",
                desc: "结束选项解析；其后一律当作目标文本",
            },
        ],
    },
];

/// 单条选项的渲染文本（`-p, --print <目标>` 形）。
fn render_flag(f: &FlagHelp) -> String {
    let names = f.forms.join(", ");
    if f.value.is_empty() {
        names
    } else {
        format!("{names} {}", f.value)
    }
}

/// 总览帮助。
#[must_use]
pub fn top_level() -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "{} —— 常驻 Runtime + 多 Shell 的 AI agent\n\n",
        crate::version_line()
    ));
    s.push_str("用法：\n");
    for u in USAGE {
        s.push_str(&format!("  {u}\n"));
    }
    s.push_str("\n子命令：\n");
    for c in SUBCOMMANDS {
        s.push_str(&format!("  {:<44} {}\n", c.usage, c.desc));
    }
    s.push_str("\n选项：\n");
    for g in GROUPS {
        s.push_str(&format!("\n  {}\n", g.title));
        for f in g.flags {
            s.push_str(&format!("    {:<38} {}\n", render_flag(f), f.desc));
        }
    }
    s.push_str("\n首轮输入（位置参数与管道）：\n");
    for (form, desc) in FIRST_INPUT_HELP {
        s.push_str(&format!("    {form:<38} {desc}\n"));
    }
    s.push_str("\n子命令帮助：soxbot <子命令> --help\n");
    s
}

/// 子命令帮助；未知 topic 返回 `None`。
#[must_use]
pub fn subcommand(topic: &str) -> Option<String> {
    let c = SUBCOMMANDS.iter().find(|c| c.name == topic)?;
    let mut s = String::new();
    s.push_str(&format!("soxbot {} —— {}\n", c.usage, c.desc));
    s.push_str(&format!("\n用法：\n  soxbot {}\n", c.usage));
    if topic == "update" {
        s.push_str("\n目标（恰需其一）：\n");
        for name in ["--all", "--skills", "--models", "--self"] {
            if let Some(f) = GROUPS
                .iter()
                .flat_map(|g| g.flags)
                .find(|f| f.forms.first() == Some(&name))
            {
                s.push_str(&format!("  {:<12} {}\n", name, f.desc));
            }
        }
    }
    if topic == "config" {
        s.push_str("\n动作：\n");
        for (a, d) in [
            ("get <键>", "读取点路径叶值（JSON 形输出）"),
            (
                "set <键> <值>",
                "写入点路径（JSON 字面量优先；先复验后原子落盘）",
            ),
            ("list", "全量键值平铺 + 警告段"),
            ("path", "打印 config.json 绝对路径"),
            ("edit", "$EDITOR 编辑后全量复验（未设 EDITOR 诚实拒）"),
        ] {
            s.push_str(&format!("  {a:<20} {d}\n"));
        }
    }
    s.push_str("\n总览：soxbot --help\n");
    Some(s)
}

/// 帮助**全文**（总览 + 每个子命令；AC-9 断言与人工核对共用）。
#[must_use]
pub fn all_text() -> String {
    let mut s = top_level();
    for c in SUBCOMMANDS {
        if let Some(t) = subcommand(c.name) {
            s.push_str(&t);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `args.rs` 的**非测试段**源码（防漂移扫描面）。
    fn parser_source() -> &'static str {
        let src = include_str!("args.rs");
        match src.find("#[cfg(test)]") {
            Some(i) => &src[..i],
            None => src,
        }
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
        let text = all_text();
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
        let text = all_text();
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
        let t = top_level();
        for g in GROUPS {
            assert!(!g.title.is_empty());
            assert!(!g.flags.is_empty(), "分组「{}」为空", g.title);
            for f in g.flags {
                assert!(!f.forms.is_empty(), "分组「{}」有条目无写法", g.title);
                assert!(!f.desc.is_empty(), "分组「{}」有条目无说明", g.title);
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
            let h = subcommand(c.name).expect("已知子命令必须有帮助");
            assert!(h.contains(c.usage), "{} 帮助缺用法行", c.name);
        }
        assert!(subcommand("nosuch").is_none());
    }

    /// `update` / `config` 的**专有段落**（由分组表与动作表派生，非手写）。
    #[test]
    fn subcommand_special_sections() {
        let u = subcommand("update").expect("update 有帮助");
        for s in ["--all", "--skills", "--models", "--self"] {
            assert!(u.contains(s), "update 帮助缺 {s}");
        }
        let c = subcommand("config").expect("config 有帮助");
        for s in ["get", "set", "list", "path", "edit"] {
            assert!(c.contains(s), "config 帮助缺 {s}");
        }
        // 无专有段落的子命令仍给出用法与总览入口。
        let r = subcommand("runtime").expect("runtime 有帮助");
        assert!(r.contains("start"));
        assert!(r.contains("soxbot --help"));
        // `all_text` = 总览 + 逐子命令，不得漏。
        let all = all_text();
        assert!(all.contains(&top_level()));
        for c in SUBCOMMANDS {
            assert!(all.contains(c.usage), "all_text 漏：{}", c.name);
        }
    }
}
