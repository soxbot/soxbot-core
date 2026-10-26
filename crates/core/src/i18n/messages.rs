//! 消息目录（Epic #169 T1）：`Key` 强类型键 + zh/en/ja 三面文案表。
//!
//! # 为什么是枚举键而不是字符串键
//!
//! 字符串键（`get("status.running", lang)`）的拼写错误只在**运行时**暴露，且三语分表
//! 极易漏项。本模块用 [`Key`] 枚举 + 双层穷尽 `match`：
//!
//! * 新增 [`Key`] 变体但不写三面文案 ⇒ `match` 不穷尽 ⇒ **编译失败**（AC-2）；
//! * 键名拼错 ⇒ 变体不存在 ⇒ **编译失败**（AC-1）。
//!
//! 也就是说「三语完整」与「键存在」由**编译器**保证，不靠测试追。
//!
//! # T3 起：表由 [`catalog!`] 宏生成（**唯一表**）
//!
//! T1 时 8 个键手写三份（枚举 / `ALL` / `get` / `arity`）。T3 起要迁 1200+ 行文案 ⇒
//! 手写会引入四份必须互相同步的清单（枚举、`ALL`、`get`、`arity`），每份都是漂移源。
//! 现在改为**一张表**（[`catalog!`] 的每条 `变体 = { zh, en, ja }`）生成全部四者：
//!
//! * 漏三语中任一 ⇒ 宏参数不匹配 ⇒ **编译失败**（AC-2，与手写同等强度）；
//! * 变体不可能「已声明但没文案」——变体**由条目产生**，这类漂移在结构上不存在；
//! * `ALL` 由条目生成 ⇒ 不再需要「记得同步 `ALL`」。
//!
//! 这是**收紧**而非放宽：T1 那条 `all_keys_are_listed`（新增变体忘了加 `ALL` ⇒ 红）
//! 防的失效形态被结构性消除，该测试保留为**枚举被手工改动**时的编译期绊线。
//!
//! ## 为什么不按 Issue §7 的建议拆多文件
//!
//! Issue §7 风险表提过「按模块分文件（`messages/cli.rs` / `messages/core.rs`）」。实做时发现
//! 这与 AC-1「每个键由 **`enum Key`** 定义」冲突：`macro_rules!` 不能在多次调用间**拼接**同一个
//! 枚举体（各调用各自展开成独立 item）⇒ 拆文件就只能拆成**多个枚举**，AC-1 的单键类型
//! 与「一个 `match` 覆盖全部键」都随之丢失。两害相权：保留单文件单表（纯数据行，无逻辑）。
//!
//! # 占位符与 AC-6 的诚实边界
//!
//! 模板是**运行时按语言选取**的，因此 `format!` 的编译期参数检查用不上（`format!`
//! 要求字面量模板）。本模块改用两条机械保证代替：
//!
//! 1. [`Key::arity`] 由模板**推导**（数 `{}` 个数），[`Key::render`] 在个数不符时 **panic**
//!    （**响亮失败**，绝不静默输出 `{}`）；
//! 2. 测试遍历全部键 × 三种语言，断言「模板里的 `{}` 个数 == 声明的 `arity`」——
//!    三种语言之间也不可能出现占位符漂移。
//!
//! ★ T1 时 `arity` 是**手写声明**（另一份要与三语同步的清单）；T3 起改为**推导** ⇒
//! 少一处漂移源，且「声明与模板不符」这类失效形态在结构上消失（T1 变异 C 抓的正是它）。
//!
//! ## 字面花括号：用 `{{` / `}}` 转义（同 Rust `format!`）
//!
//! 部分文案本身含花括号（例 `[A-Za-z0-9._-]{1,128}`）。模板语言沿用 Rust 的转义口径：
//! `{{` ⇒ 字面 `{`、`}}` ⇒ 字面 `}`，只有**裸** `{}` 才是占位符。这样迁移**不必改写**
//! 既有文案（AC-10 要求 `lang=zh` 的用户看到的一字未变）。
//!
//! # 不翻译的内容（Epic #169 §4.4，显式登记）
//!
//! * `tracing::` / `panic!` / `assert!` 等**诊断面**文案：面向开发者，翻译会妨碍
//!   `grep` 排障，故**不进**本表，且被扫描门禁白名单化；
//! * 标识符（`config.lang` / `LC_ALL` / `LC_MESSAGES` / `LANG`）：**原样保留**，
//!   翻译会让人认不出它对应哪个环境变量；
//! * 代码、路径、命令、旗标名（`--tui-mode`）、单位（`5 MiB`）：原样保留（同第一刀原则）。

use super::Lang;

/// 编译期消息表（**唯一真源**）。
///
/// 每条 = `变体名 = { zh: "…", en: "…", ja: "…" }`，可带文档注释。宏据此生成
/// [`Key`] 枚举、[`Key::ALL`]、[`Key::get`]。
///
/// `{}` 是**顺序占位符**（配合 [`Key::render`]）；字面花括号写 `{{` / `}}`。
macro_rules! catalog {
    (
        $name:ident : $(
            $(#[$meta:meta])*
            $variant:ident = { zh: $zh:literal, en: $en:literal, ja: $ja:literal }
        ),* $(,)?
    ) => {
        /// 消息键（**唯一真源**：界面文案从这里取，不再散落字面量）。
        ///
        /// 变体由本模块的 [`catalog!`] 表产生；**不存在**「有变体没文案」的状态。
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $(
                $(#[$meta])*
                $variant,
            )*
        }

        impl $name {
            /// 全部键（顺序 = 表中声明序；测试遍历与完整性断言用）。
            ///
            /// 由条目生成 ⇒ 不可能与枚举不一致（数组字面量的元素数就是枚举变体数）。
            pub const ALL: &'static [$name] = &[$($name::$variant),*];

            /// 该键的**规范模板**（zh 面）。
            ///
            /// 供 [`Self::arity`] 推导；按语言取词请用 [`Self::get`]。
            #[must_use]
            pub fn zh(self) -> &'static str {
                match self {
                    $($name::$variant => $zh,)*
                }
            }

            /// 取文案（**穷尽 `match`**：漏一种语言 / 漏一个键 ⇒ 编译失败）。
            ///
            /// 返回值是**模板**，`{}` 为顺序占位符（字面花括号写 `{{` / `}}`）；
            /// 带占位符的键必须经 [`Self::render`] 渲染。
            #[must_use]
            pub fn get(self, lang: Lang) -> &'static str {
                match self {
                    $(
                        $name::$variant => match lang {
                            Lang::Zh => $zh,
                            Lang::En => $en,
                            Lang::Ja => $ja,
                        },
                    )*
                }
            }

            /// 该键的占位符个数（由模板推导 ⇒ 与模板不可能不符）。
            #[must_use]
            pub fn arity(self) -> usize {
                self.zh().matches("{}").count()
            }

            /// 渲染模板：按顺序替换 `{}`，并把 `{{` / `}}` 还原为字面花括号。
            ///
            /// # Panics
            ///
            /// 参数个数与 [`Self::arity`] 不符时 **panic**（AC-6：宁可响亮失败，也不静默
            /// 把 `{}` 留在界面上）；模板自身有**未转义**的裸 `{` / `}` 时同样 panic ——
            /// 该情形由测试 `templates_have_no_braces_besides_placeholders` 提前拦截。
            #[must_use]
            pub fn render(self, lang: Lang, args: &[&str]) -> String {
                let tpl = self.get(lang);
                let want = self.arity();
                assert_eq!(
                    args.len(),
                    want,
                    "Key::{self:?} 需要 {want} 个参数，实得 {}（语言 {lang}）",
                    args.len()
                );
                let mut out = String::with_capacity(tpl.len() + 32);
                let mut idx = 0;
                let mut chars = tpl.chars().peekable();
                while let Some(c) = chars.next() {
                    match c {
                        '{' if chars.peek() == Some(&'{') => {
                            chars.next();
                            out.push('{');
                        }
                        '}' if chars.peek() == Some(&'}') => {
                            chars.next();
                            out.push('}');
                        }
                        '{' => {
                            // 裸 `{` 只允许作为 `{}` 占位符。
                            assert_eq!(
                                chars.next(),
                                Some('}'),
                                "Key::{self:?} 模板含未转义裸 `{{`（语言 {lang}）：{tpl}"
                            );
                            out.push_str(args[idx]);
                            idx += 1;
                        }
                        '}' => panic!(
                            "Key::{self:?} 模板含未转义裸 `}}`（语言 {lang}，请写 `}}}}`）：{tpl}"
                        ),
                        _ => out.push(c),
                    }
                }
                assert_eq!(
                    idx, want,
                    "Key::{self:?} 模板占位符数与 arity 不符（语言 {lang}）"
                );
                out
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{self:?}")
            }
        }
    };
}

/// 目录条目数**下界**（粗粒度绊线：拦「表被成片删除却照样编译」）。
///
/// ★ 不是完整性证明 —— 单条静默删除拦不住（见 `tests::all_keys_are_listed` 的诚实边界）。
/// T3 起每次迁移批次把它抬到当批次实测值（棘轮同向）。
///
/// 实测沿革：T3 第一批 142 → 第三批 178 → 第四批 **记录为 198（实为虚标，见下）**
/// → 第五批 **196** → 第六批 **204** → T4 第一批 **242**。
///
/// ★★ **第五批修正（既有缺陷，诚实登记）**：本常量此前是**从未生效的虚标**——
///   ① 实测 HEAD 上 `Key::ALL.len()` = **193**，而常量写着 **198**（高于实测 ⇒ 若真接上
///      守卫会**恒红**，故它当时只能不被引用）；
///   ② 全仓 `grep CATALOG_SIZE_FLOOR` 只有声明处 1 个命中 ⇒ **零引用点**，
///      这条「绊线」从未拦过任何东西。
///   本批把它改为**实测真值 196**（193 + 本片 3 键）并**接上守卫**
///   `catalog_size_is_not_below_floor`，让「成片删表」真的会红。
///   ★ 198 → 196 是**数值下降**，但语义上是**收紧**：从「从未生效的虚标」
///   变成「实测真值 + 真守卫」。不这么做就是把一条死代码当门禁登记。
///
/// ★ **诚实登记**：本常量是**下界**而非等值断言。
pub const CATALOG_SIZE_FLOOR: usize = 484;

/// 字符是否属 CJK（汉字 / 假名 / 兼容汉字）——与扫描门禁 `scripts/check-i18n-hardcoded.py`
/// 同口径（那里也含假名：只扫汉字会漏日文文案）。
///
/// 供「en 面不得含 CJK」守卫使用；`⇒` / `→` 这类**数学符号**不在区间内（本仓英文文案
/// 刻意使用它们，故不得判为漏译）。
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff)
}

catalog! { Key:
    // ───────────────────────── 语言判定来源（T1；`/settings`） ─────────────────────────
    /// `/settings` 语言来源：`config.lang`（标识符，不翻译）。
    SourceConfig = { zh: "config.lang", en: "config.lang", ja: "config.lang" },
    /// `/settings` 语言来源：`LC_ALL`（标识符，不翻译）。
    SourceLcAll = { zh: "LC_ALL", en: "LC_ALL", ja: "LC_ALL" },
    /// `/settings` 语言来源：`LC_MESSAGES`（标识符，不翻译）。
    SourceLcMessages = { zh: "LC_MESSAGES", en: "LC_MESSAGES", ja: "LC_MESSAGES" },
    /// `/settings` 语言来源：`LANG`（标识符，不翻译）。
    SourceLang = { zh: "LANG", en: "LANG", ja: "LANG" },
    /// `/settings` 语言来源：平台探测。
    SourcePlatform = { zh: "平台探测", en: "platform probe", ja: "プラットフォーム検出" },
    /// `/settings` 语言来源：全未命中 ⇒ 回落。
    SourceDefault = { zh: "回落", en: "fallback", ja: "フォールバック" },
    /// `/settings` 一行摘要（正常路径）：`{}（来源：{}）`。
    SummaryPlain = { zh: "{}（来源：{}）", en: "{} (source: {})", ja: "{}（ソース：{}）" },
    /// `/settings` 一行摘要（`config.lang` 非法）：`{}（来源：{}；值「{}」不在值域 {} ⇒ 已回落 en）`。
    SummaryInvalidFallback = {
        zh: "{}（来源：{}；值「{}」不在值域 {} ⇒ 已回落 en）",
        en: "{} (source: {}; value \"{}\" is outside {} ⇒ fell back to en)",
        ja: "{}（ソース：{}；値「{}」は {} の範囲外 ⇒ en にフォールバック）"
    },

    // ─────────────────────── `--help` 面（T3；`crates/cli/src/help.rs`） ───────────────────────
    // 用法行（总览）。
    /// 总览标题：`{} —— 常驻 Runtime + 多 Shell 的 AI agent\n\n`（`{}` = 版本行）。
    HelpTopTitle = {
        zh: "{} —— 常驻 Runtime + 多 Shell 的 AI agent\n\n",
        en: "{} — a resident Runtime + multi-Shell AI agent\n\n",
        ja: "{} —— 常駐 Runtime + マルチ Shell の AI エージェント\n\n"
    },
    /// `soxbot -p "<目标>" [选项]`（用法行）。
    HelpUsagePro = {
        zh: "soxbot -p \"<目标>\" [选项]",
        en: "soxbot -p \"<goal>\" [options]",
        ja: "soxbot -p \"<目標>\" [オプション]"
    },
    /// `soxbot <子命令> [选项]`（用法行）。
    HelpUsageSub = {
        zh: "soxbot <子命令> [选项]",
        en: "soxbot <subcommand> [options]",
        ja: "soxbot <サブコマンド> [オプション]"
    },
    /// 小节头 `用法：\n`。
    HelpUsageHeader = { zh: "用法：\n", en: "Usage:\n", ja: "使い方：\n" },
    /// 小节头 `\n子命令：\n`。
    HelpSubcommandsHeader = {
        zh: "\n子命令：\n",
        en: "\nSubcommands:\n",
        ja: "\nサブコマンド：\n"
    },
    /// 小节头 `\n选项：\n`。
    HelpOptionsHeader = { zh: "\n选项：\n", en: "\nOptions:\n", ja: "\nオプション：\n" },
    /// 小节头 `\n首轮输入（位置参数与管道）：\n`。
    HelpFirstInputHeader = {
        zh: "\n首轮输入（位置参数与管道）：\n",
        en: "\nFirst-turn input (positional args and pipe):\n",
        ja: "\n初回入力（位置引数とパイプ）：\n"
    },
    /// 尾注 `\n子命令帮助：soxbot <子命令> --help\n`。
    HelpSubcommandHelpHint = {
        zh: "\n子命令帮助：soxbot <子命令> --help\n",
        en: "\nSubcommand help: soxbot <subcommand> --help\n",
        ja: "\nサブコマンドのヘルプ：soxbot <サブコマンド> --help\n"
    },
    /// 子命令帮助的用法行 `\n用法：\n  soxbot {}\n`（`{}` = usage）。
    HelpSubUsage = {
        zh: "\n用法：\n  soxbot {}\n",
        en: "\nUsage:\n  soxbot {}\n",
        ja: "\n使い方：\n  soxbot {}\n"
    },
    /// 子命令帮助的尾注 `\n总览：soxbot --help\n`。
    HelpOverviewHint = {
        zh: "\n总览：soxbot --help\n",
        en: "\nOverview: soxbot --help\n",
        ja: "\n概要：soxbot --help\n"
    },
    /// `update` 子命令专有段头 `\n目标（恰需其一）：\n`。
    HelpUpdateTargetsHeader = {
        zh: "\n目标（恰需其一）：\n",
        en: "\nTargets (exactly one required):\n",
        ja: "\n対象（いずれか 1 つ必須）：\n"
    },
    /// `config` 子命令专有段头 `\n动作：\n`。
    HelpConfigActionsHeader = {
        zh: "\n动作：\n",
        en: "\nActions:\n",
        ja: "\nアクション：\n"
    },

    // 首轮输入面（#133 T6.6）。
    /// 首轮输入：附件形式 `@<路径>`。
    HelpFirstInputPathForm = { zh: "@<路径>", en: "@<path>", ja: "@<パス>" },
    /// 首轮输入：附件说明。
    HelpFirstInputPathDesc = {
        zh: "附件（裸位置参数；文本或图片；可多次，按出现序进首轮消息）",
        en: "Attachment (bare positional argument; text or image; repeatable, entering the first-turn message in order)",
        ja: "添付（裸の位置引数；テキストまたは画像；複数可、出現順に初回メッセージへ）"
    },
    /// 首轮输入：管道形式 `<管道 stdin>`。
    HelpFirstInputStdinForm = { zh: "<管道 stdin>", en: "<piped stdin>", ja: "<パイプ stdin>" },
    /// 首轮输入：管道说明（`stdin` 与 `5 MiB` 为标识符/单位，三语原样保留）。
    HelpFirstInputStdinDesc = {
        zh: "非 TTY 时自动读取并前置（上限 5 MiB，超出 fail-loud）；`@@x` 表示字面 `@x`",
        en: "Auto-read and prepend when not a TTY (limit 5 MiB, over ⇒ fail-loud); `@@x` means a literal `@x`",
        ja: "非 TTY 時は自動で読み込み前置（上限 5 MiB、超過は fail-loud）；`@@x` はリテラルの `@x`"
    },

    // 子命令表。
    /// 子命令 `runtime`：说明。
    HelpSubRuntimeDesc = {
        zh: "常驻运行时管理（daemon 架构强制），见 `soxbot runtime --help`",
        en: "Resident runtime management (daemon architecture is mandatory); see `soxbot runtime --help`",
        ja: "常駐ランタイムの管理（daemon アーキテクチャ必須）。`soxbot runtime --help` 参照"
    },
    /// 子命令 `doctor`：说明。
    HelpSubDoctorDesc = {
        zh: "环境自检；任一检查失败 ⇒ 退出码 1",
        en: "Environment self-check; any failed check ⇒ exit code 1",
        ja: "環境セルフチェック；いずれかの検査失敗 ⇒ 終了コード 1"
    },
    /// 子命令 `config`：说明。
    HelpSubConfigDesc = {
        zh: "读写 config.json（schema 外键 fail-closed）",
        en: "Read/write config.json (off-schema keys fail-closed)",
        ja: "config.json の読み書き（スキーマ外のキーは fail-closed）"
    },
    /// 子命令 `install`：说明。
    HelpSubInstallDesc = {
        zh: "安装技能/包（源形：path: / git: / npm:）",
        en: "Install skills/packages (source forms: path: / git: / npm:)",
        ja: "スキル/パッケージのインストール（ソース形式：path: / git: / npm:）"
    },
    /// 子命令 `update`：说明。
    HelpSubUpdateDesc = {
        zh: "更新已安装技能 / 回显模型清单 / 打印升级指引（零下载、零执行）",
        en: "Update installed skills / echo the model list / print upgrade guidance (zero download, zero execution)",
        ja: "インストール済みスキルの更新 / モデル一覧の表示 / アップグレード案内の出力（ダウンロードなし・実行なし）"
    },
    /// 子命令 `init`：说明。
    HelpSubInitDesc = {
        zh: "幂等生成 ~/.soxbot 骨架（已存在则跳过，不覆盖）",
        en: "Idempotently generate the ~/.soxbot skeleton (skip if present, never overwrite)",
        ja: "~/.soxbot の骨組みを冪等生成（存在すればスキップ、上書きしない）"
    },

    // 分组标题。
    /// 分组标题「运行与输出」。
    HelpGroupRuntimeOutput = { zh: "运行与输出", en: "Run and output", ja: "実行と出力" },
    /// 分组标题「模型」。
    HelpGroupModel = { zh: "模型", en: "Model", ja: "モデル" },
    /// 分组标题「角色与技能」。
    HelpGroupRoleSkill = { zh: "角色与技能", en: "Role and skills", ja: "ロールとスキル" },
    /// 分组标题「权限与审批」。
    HelpGroupApproval = { zh: "权限与审批", en: "Permissions and approval", ja: "権限と承認" },
    /// 分组标题「会话（#124 CLI-4）」。
    HelpGroupSession = { zh: "会话（#124 CLI-4）", en: "Session (#124 CLI-4)", ja: "セッション（#124 CLI-4）" },
    /// 分组标题「工具选择（#124 CLI-6）」。
    HelpGroupTools = { zh: "工具选择（#124 CLI-6）", en: "Tool selection (#124 CLI-6)", ja: "ツール選択（#124 CLI-6）" },
    /// 分组标题「界面与运行态（#124 CLI-7）」。
    HelpGroupUi = { zh: "界面与运行态（#124 CLI-7）", en: "Interface and runtime state (#124 CLI-7)", ja: "画面と実行状態（#124 CLI-7）" },
    /// 分组标题「子命令选项」。
    HelpGroupSubOpts = { zh: "子命令选项", en: "Subcommand options", ja: "サブコマンドのオプション" },
    /// 分组标题「元信息」。
    HelpGroupMeta = { zh: "元信息", en: "Meta", ja: "メタ情報" },

    // 旗标：取值占位。
    /// `-p, --print` 的取值占位 `<目标>`。
    HelpFlagPrintValue = { zh: "<目标>", en: "<goal>", ja: "<目標>" },
    /// `--system-prompt` / `--append-system-prompt` 的取值占位 `<文本|路径>`。
    HelpFlagPromptValue = { zh: "<文本|路径>", en: "<text|path>", ja: "<テキスト|パス>" },
    /// `--theme` / `--use-theme` 的取值占位 `<名称>`。
    HelpFlagThemeValue = { zh: "<名称>", en: "<name>", ja: "<名前>" },

    // 旗标：说明。
    /// `-p, --print`：说明。
    HelpFlagPrintDesc = {
        zh: "非交互执行一次；结果打印后退出（成功 0 / 失败 1）",
        en: "Run once non-interactively; print the result and exit (0 on success / 1 on failure)",
        ja: "非対話で 1 回実行；結果を出力して終了（成功 0 / 失敗 1）"
    },
    /// `--mode`：说明。
    HelpFlagModeDesc = {
        zh: "仅 -p 面：json=事件流 + 交付契约（缺省）；rpc=envelope 帧",
        en: "`-p` face only: json = event stream + delivery contract (default); rpc = envelope frames",
        ja: "-p 面のみ：json=イベントストリーム + 納品契約（既定）；rpc=envelope フレーム"
    },
    /// `--system-prompt`：说明。
    HelpFlagSysPromptDesc = {
        zh: "覆盖 base 系统提示；`@路径` = 强制读文件（缺失即报错，不静默当文本）",
        en: "Override the base system prompt; `@path` = force-read a file (missing ⇒ error, never silently treated as text)",
        ja: "base システムプロンプトを上書き；`@パス` = ファイルを強制読み込み（欠落は即エラー、黙ってテキスト扱いしない）"
    },
    /// `--append-system-prompt`：说明。
    HelpFlagAppendSysPromptDesc = {
        zh: "在 base 系统提示之后追加（路径口径同 --system-prompt）",
        en: "Append after the base system prompt (path semantics same as --system-prompt)",
        ja: "base システムプロンプトの後に追記（パスの扱いは --system-prompt と同じ）"
    },
    /// `-nc, --no-context-files`：说明。
    HelpFlagNoContextDesc = {
        zh: "不发现 AGENTS.md / CLAUDE.md 上下文文件（逃生通道）",
        en: "Do not discover AGENTS.md / CLAUDE.md context files (escape hatch)",
        ja: "AGENTS.md / CLAUDE.md のコンテキストファイルを探索しない（エスケープハッチ）"
    },
    /// `--print-config-schema`：说明。
    HelpFlagPrintSchemaDesc = {
        zh: "打印 config.json 全量 schema 并退出",
        en: "Print the full config.json schema and exit",
        ja: "config.json の全スキーマを出力して終了"
    },
    /// `--model`：说明。
    HelpFlagModelDesc = {
        zh: "本次调用使用的模型（支持内嵌 provider 与前缀档位，如 `openai/gpt-4o:high`）",
        en: "Model for this invocation (inline provider and prefix thinking level supported, e.g. `openai/gpt-4o:high`)",
        ja: "今回の呼び出しで使うモデル（インライン provider と前置の思考レベルに対応、例 `openai/gpt-4o:high`）"
    },
    /// `--provider`：说明。
    HelpFlagProviderDesc = {
        zh: "限定 --model 的搜索面（**需与 --model 同用**）",
        en: "Restrict the search space of --model (**must be used with --model**)",
        ja: "--model の探索範囲を限定（**--model と併用必須**）"
    },
    /// `--thinking`：说明。
    HelpFlagThinkingDesc = {
        zh: "推理档位（off/minimal/low/medium/high/xhigh/max）。优先级：本旗 > 角色 [model].thinking > config.defaultThinkingLevel；openai 面发 reasoning_effort（xhigh/max 原样），anthropic 面发 thinking 预算；off = 不发字段",
        en: "Reasoning level (off/minimal/low/medium/high/xhigh/max). Precedence: this flag > role [model].thinking > config.defaultThinkingLevel; the openai face sends reasoning_effort (xhigh/max verbatim), the anthropic face sends a thinking budget; off = send nothing",
        ja: "推論レベル（off/minimal/low/medium/high/xhigh/max）。優先順位：本フラグ > ロール [model].thinking > config.defaultThinkingLevel；openai 面は reasoning_effort を送信（xhigh/max はそのまま）、anthropic 面は thinking 予算を送信；off = フィールドを送らない"
    },
    /// `--models`（-p 面）：说明。
    HelpFlagModelsDesc = {
        zh: "限定可选模型集（逗号分隔，`*` 通配）；与 --model 冲突时 fail-loud。⚠ soxbot 暂无 Ctrl+P 循环，本旗当前只约束 --model 的解析",
        en: "Restrict the selectable model set (comma-separated, `*` wildcard); conflicts with --model fail loud. ⚠ soxbot has no Ctrl+P cycle yet, so this flag currently only constrains --model resolution",
        ja: "選択可能なモデル集合を限定（カンマ区切り、`*` ワイルドカード）；--model と衝突する場合は fail-loud。⚠ soxbot にはまだ Ctrl+P 循環がないため、本フラグは現状 --model の解決のみを制約する"
    },
    /// `--api-key`：说明。
    HelpFlagApiKeyDesc = {
        zh: "覆盖 provider apiKey 的 $ENV 解析（**仅内存**，不落盘、不进日志）",
        en: "Override the $ENV resolution of the provider apiKey (**memory only**; never persisted, never logged)",
        ja: "provider apiKey の $ENV 解決を上書き（**メモリのみ**、保存もログ出力もしない）"
    },
    /// `--advisor`：说明。
    HelpFlagAdvisorDesc = {
        zh: "#151 顾问模型（单会话，不写回 config；优先于 config.advisorModel；主模型在关键决策点可显式咨询更强模型）",
        en: "#151 advisor model (single session, not written back to config; takes precedence over config.advisorModel; the main model may consult a stronger model at key decision points)",
        ja: "#151 アドバイザーモデル（単一セッション、config に書き戻さない；config.advisorModel より優先；主モデルは要所でより強力なモデルに諮問できる）"
    },
    /// `--list-models`：说明。
    HelpFlagListModelsDesc = {
        zh: "列出 models.json 可用模型（可选子串过滤）后退出",
        en: "List the models available in models.json (optional substring filter) and exit",
        ja: "models.json で利用可能なモデルを一覧（任意の部分文字列フィルタ）して終了"
    },
    /// `--role`：说明。
    HelpFlagRoleDesc = {
        zh: "为本会话指定角色（未知角色 ⇒ 退出码 2）",
        en: "Set the role for this session (unknown role ⇒ exit code 2)",
        ja: "本セッションのロールを指定（未知のロール ⇒ 終了コード 2）"
    },
    /// `--skill`：说明。
    HelpFlagSkillDesc = { zh: "附加技能根（可重复）", en: "Additional skill root (repeatable)", ja: "追加のスキルルート（複数可）" },
    /// `--no-skills`：说明。
    HelpFlagNoSkillsDesc = {
        zh: "禁用技能发现（附加根一并禁用）",
        en: "Disable skill discovery (additional roots are disabled too)",
        ja: "スキル探索を無効化（追加ルートも併せて無効）"
    },
    /// `--mcp`：说明。
    HelpFlagMcpDesc = {
        zh: "连接 MCP server（可重复；握手失败 ⇒ fail-closed 退出）",
        en: "Connect an MCP server (repeatable; handshake failure ⇒ fail-closed exit)",
        ja: "MCP server に接続（複数可；ハンドシェイク失敗 ⇒ fail-closed で終了）"
    },
    /// `--no-mcp`：说明。
    HelpFlagNoMcpDesc = { zh: "禁用 MCP（与已列 --mcp 互斥）", en: "Disable MCP (mutually exclusive with any listed --mcp)", ja: "MCP を無効化（列挙した --mcp と排他）" },
    /// `--approval-policy`：说明。
    HelpFlagPolicyDesc = {
        zh: "审批策略（仅 -p 面；重复给值取先出现者并告警）",
        en: "Approval policy (`-p` face only; repeated values keep the first and warn)",
        ja: "承認ポリシー（-p 面のみ；重複指定は最初の値を採用し警告）"
    },
    /// `-a`：说明。
    HelpFlagApproveDesc = { zh: "放行一切 bash（非交互全自动）", en: "Approve all bash (fully automatic, non-interactive)", ja: "すべての bash を許可（非対話の全自動）" },
    /// `--no-approve`：说明。
    HelpFlagNoApproveDesc = { zh: "一律不自动放行（deny）", en: "Never auto-approve (deny)", ja: "自動許可を一切しない（deny）" },
    /// `-c, --continue`：说明。
    HelpFlagContinueDesc = {
        zh: "恢复最近的活跃会话（**无活跃会话 ⇒ fail-loud**，不静默新建）",
        en: "Resume the most recent active session (**no active session ⇒ fail loud**, never silently create one)",
        ja: "直近のアクティブセッションを再開（**アクティブなセッションなし ⇒ fail-loud**、黙って新規作成しない）"
    },
    /// `-r, --resume`：说明。
    HelpFlagResumeDesc = {
        zh: "恢复会话；省略 ID ⇒ TUI 弹选择器（`-p` 面无交互 ⇒ 必须给 ID）",
        en: "Resume a session; omitting the ID ⇒ the TUI shows a picker (`-p` has no interaction ⇒ the ID is required)",
        ja: "セッションを再開；ID 省略 ⇒ TUI が選択ダイアログを表示（-p 面は非対話 ⇒ ID 必須）"
    },
    /// `--session`：说明。
    HelpFlagSessionDesc = {
        zh: "显式指定会话（id 或 `<dir>/<id>.jsonl` 路径）",
        en: "Explicitly select a session (id or a `<dir>/<id>.jsonl` path)",
        ja: "セッションを明示指定（id または `<dir>/<id>.jsonl` パス）"
    },
    /// `--fork`：说明。
    HelpFlagForkDesc = {
        zh: "从指定会话**全量**分叉出新会话（= TUI `/clone` 语义）",
        en: "**Fully** fork a new session from the given one (= TUI `/clone` semantics)",
        ja: "指定セッションから**全量**フォークして新セッションを作成（= TUI `/clone` の意味）"
    },
    /// `--new`：说明。
    HelpFlagNewDesc = { zh: "强制新建会话", en: "Force a new session", ja: "強制的に新規セッションを作成" },
    /// `-n, --name`：说明。
    HelpFlagNameDesc = {
        zh: "新建会话的标题（既有会话改名用 TUI `/name`）",
        en: "Title for a new session (rename an existing one with TUI `/name`)",
        ja: "新規セッションのタイトル（既存セッションの改名は TUI `/name`）"
    },
    /// `--session-dir`：说明。
    HelpFlagSessionDirDesc = {
        zh: "会话目录覆盖（缺省 `<SOXBOT_HOME>/sessions`）；路径形引用自带目录**优先**",
        en: "Override the session directory (default `<SOXBOT_HOME>/sessions`); a path-shaped reference carries its own directory and **wins**",
        ja: "セッションディレクトリの上書き（既定 `<SOXBOT_HOME>/sessions`）；パス形式の参照は自前のディレクトリを持ち**優先**される"
    },
    /// `--no-session`：说明。
    HelpFlagNoSessionDesc = {
        zh: "**不落盘**（不建 journal、不写索引）；与其它会话选择旗互斥",
        en: "**Do not persist** (no journal, no index writes); mutually exclusive with other session-selection flags",
        ja: "**永続化しない**（journal を作らず、インデックスも書かない）；他のセッション選択フラグと排他"
    },
    /// `-t, --tools`：说明。
    HelpFlagToolsDesc = {
        zh: "工具名白名单：**替换**缺省选择（可重复，取并集）；未知名字报错",
        en: "Tool-name allowlist: **replaces** the default selection (repeatable, union of values); unknown names error",
        ja: "ツール名の許可リスト：既定の選択を**置き換える**（複数可、和集合）；未知の名前はエラー"
    },
    /// `-xt, --exclude-tools`：说明。
    HelpFlagExcludeToolsDesc = {
        zh: "工具名黑名单：**最后生效**，压过一切白名单（可重复，取并集）",
        en: "Tool-name denylist: **applied last**, overriding every allowlist (repeatable, union of values)",
        ja: "ツール名の拒否リスト：**最後に適用**され、すべての許可リストを上書き（複数可、和集合）"
    },
    /// `-nt, --no-tools`：说明。
    HelpFlagNoToolsDesc = { zh: "全禁工具（含 MCP 外部工具）", en: "Disable all tools (including MCP external tools)", ja: "すべてのツールを無効化（MCP 外部ツール含む）" },
    /// `-nbt, --no-builtin-tools`：说明。
    HelpFlagNoBuiltinDesc = {
        zh: "禁内置工具，**保留** MCP 外部工具（pi 同口径）",
        en: "Disable built-in tools but **keep** MCP external tools (same semantics as pi)",
        ja: "組み込みツールを無効化し、MCP 外部ツールは**維持**（pi と同じ扱い）"
    },
    /// `--theme`：说明。
    HelpFlagThemeDesc = {
        zh: "覆盖 config.theme（dark / light / system / themes/<名>.json 的 <名>）",
        en: "Override config.theme (dark / light / system / the <name> of themes/<name>.json)",
        ja: "config.theme を上書き（dark / light / system / themes/<名前>.json の <名前>）"
    },
    /// `--use-theme`：说明。
    HelpFlagUseThemeDesc = {
        zh: "--theme 的别名（对齐 pi 的名字口径）；两者同给须一致，否则报错",
        en: "Alias of --theme (matching pi's naming); both may be given only if identical, otherwise error",
        ja: "--theme の別名（pi の名前の扱いに合わせる）；両方指定する場合は一致必須、さもなくばエラー"
    },
    /// `--no-themes`：说明。
    HelpFlagNoThemesDesc = {
        zh: "忽略 config.theme 且不读 themes/ 目录；自定义名报错（显式 --theme 仍生效）",
        en: "Ignore config.theme and do not read the themes/ directory; custom names error (an explicit --theme still applies)",
        ja: "config.theme を無視し themes/ ディレクトリも読まない；カスタム名はエラー（明示的な --theme は有効）"
    },
    /// `--verbose`：说明。
    HelpFlagVerboseDesc = {
        zh: "启动期把解析后的关键状态打到 stderr（人读；不改行为）",
        en: "Print the resolved key state to stderr at startup (human-readable; changes no behavior)",
        ja: "起動時に解決済みの主要状態を stderr へ出力（人向け；挙動は変えない）"
    },
    /// `--offline`：说明。
    HelpFlagOfflineDesc = {
        zh: "本进程强制 net.enabled=false（关掉 net 组工具，不静默假装联网可用）",
        en: "Force net.enabled=false for this process (turns off net-group tools; never silently pretends the network is usable)",
        ja: "本プロセスで net.enabled=false を強制（net グループのツールを無効化；ネットが使えるかのように黙って装わない）"
    },
    /// `--tui-mode`：说明。
    HelpFlagTuiModeDesc = {
        zh: "fullscreen=缺省，备用屏（自绘滚动 / ctrl+shift+f 屏内搜索；退出时 dump transcript 回主屏）；regular=inline 主屏（输出进终端原生 scrollback，终端原生搜索/复制/回滚）",
        en: "fullscreen = default, alternate screen (self-drawn scrolling / ctrl+shift+f in-screen search; dumps the transcript back to the main screen on exit); regular = inline main screen (output goes to the terminal's native scrollback, with native search/copy/scroll-back)",
        ja: "fullscreen=既定、代替画面（自前スクロール / ctrl+shift+f の画面内検索；終了時に transcript を主画面へダンプ）；regular=インライン主画面（出力は端末ネイティブのスクロールバックへ、端末ネイティブの検索/コピー/巻き戻し）"
    },
    /// `--force`：说明。
    HelpFlagForceDesc = { zh: "--init：已存在的文件也覆盖", en: "--init: overwrite even existing files", ja: "--init：既存ファイルも上書きする" },
    /// `--from-pi`：说明。
    HelpFlagFromPiDesc = {
        zh: "--init：从 ~/.pi/agent 只读导入现有配置",
        en: "--init: read-only import of the existing configuration from ~/.pi/agent",
        ja: "--init：~/.pi/agent から既存設定を読み取り専用で取り込む"
    },
    /// `--export`：说明。
    HelpFlagExportDesc = { zh: "doctor：另落诊断包并打印其路径", en: "doctor: also write a diagnostic bundle and print its path", ja: "doctor：診断パッケージも出力し、そのパスを表示" },
    /// `--all`（update）：说明。
    HelpFlagAllDesc = {
        zh: "update：技能重拉 + 模型回显 + 升级指引",
        en: "update: re-pull skills + echo models + upgrade guidance",
        ja: "update：スキル再取得 + モデル表示 + アップグレード案内"
    },
    /// `--skills`（update）：说明。
    HelpFlagSkillsDesc = {
        zh: "update：按 registry 重拉已安装技能",
        en: "update: re-pull installed skills from the registry",
        ja: "update：registry に従ってインストール済みスキルを再取得"
    },
    /// `--models`（update）：说明。
    HelpFlagUpdateModelsDesc = {
        zh: "update：回显 models.json（只读，不覆写）",
        en: "update: echo models.json (read-only, never overwritten)",
        ja: "update：models.json を表示（読み取り専用、上書きしない）"
    },
    /// `--self`（update）：说明。
    HelpFlagSelfDesc = {
        zh: "update：打印版本与升级指引（零下载、零执行）",
        en: "update: print the version and upgrade guidance (zero download, zero execution)",
        ja: "update：バージョンとアップグレード案内を出力（ダウンロードなし・実行なし）"
    },
    /// `-h, --help`：说明。
    HelpFlagHelpDesc = { zh: "打印本帮助并退出", en: "Print this help and exit", ja: "このヘルプを出力して終了" },
    /// `-V, -v, --version`：说明。
    HelpFlagVersionDesc = { zh: "打印版本并退出", en: "Print the version and exit", ja: "バージョンを出力して終了" },
    /// `--`：说明。
    HelpFlagDoubleDashDesc = {
        zh: "结束选项解析；其后一律当作目标文本",
        en: "End option parsing; everything after is treated as goal text",
        ja: "オプション解析を終了；以降はすべて目標テキストとして扱う"
    },

    // `config` 子命令专有动作表。
    /// `config get` 的动作形式 `get <键>`。
    HelpConfigGetForm = { zh: "get <键>", en: "get <key>", ja: "get <キー>" },
    /// `config set` 的动作形式 `set <键> <值>`。
    HelpConfigSetForm = { zh: "set <键> <值>", en: "set <key> <value>", ja: "set <キー> <値>" },
    /// `config get`：说明。
    HelpConfigGetDesc = {
        zh: "读取点路径叶值（JSON 形输出）",
        en: "Read the leaf value of a dot path (JSON-shaped output)",
        ja: "ドットパスの葉の値を読み取る（JSON 形式の出力）"
    },
    /// `config set`：说明。
    HelpConfigSetDesc = {
        zh: "写入点路径（JSON 字面量优先；先复验后原子落盘）",
        en: "Write a dot path (JSON literals take precedence; re-validate first, then atomic write)",
        ja: "ドットパスへ書き込む（JSON リテラル優先；検証後に原子的に書き込む）"
    },
    /// `config list`：说明。
    HelpConfigListDesc = { zh: "全量键值平铺 + 警告段", en: "Flatten all key/value pairs + a warnings section", ja: "すべてのキーと値を平坦化 + 警告セクション" },
    /// `config path`：说明。
    HelpConfigPathDesc = { zh: "打印 config.json 绝对路径", en: "Print the absolute path of config.json", ja: "config.json の絶対パスを出力" },
    /// `config edit`：说明。
    HelpConfigEditDesc = {
        zh: "$EDITOR 编辑后全量复验（未设 EDITOR 诚实拒）",
        en: "Edit with $EDITOR, then re-validate everything (honestly refuses when EDITOR is unset)",
        ja: "$EDITOR で編集後に全体を再検証（EDITOR 未設定なら正直に拒否）"
    },

    // ─────────────── 参数解析错误（T3 第二片；`crates/cli/src/args.rs`） ───────────────
    // 口径：`soxbot: ` 前缀由**消费侧**拼（与其余面同款），表里只放文案本体。
    // 机器标识符（旗标名 / 值域名 / 子命令名）一律**原样保留**，不翻译；文案里的 `{}`
    // 位置即这些标识符或用户输入。

    /// 未知参数：`未知参数：{}——运行 `soxbot --help` 查看全部选项`。
    ErrUnknownFlag = {
        zh: "未知参数：{}——运行 `soxbot --help` 查看全部选项",
        en: "unknown argument: {} — run `soxbot --help` to see all options",
        ja: "不明な引数：{} — `soxbot --help` で全オプションを確認してください"
    },
    /// `-p` 缺目标。
    ErrMissingGoal = {
        zh: "-p 需要一个目标参数：soxbot -p \"<目标>\" [-a]",
        en: "-p requires a goal argument: soxbot -p \"<goal>\" [-a]",
        ja: "-p には目標の引数が必要です：soxbot -p \"<目標>\" [-a]"
    },
    /// `runtime` 缺子命令。
    ErrMissingRuntimeSub = {
        zh: "runtime 需要子命令：start | status | stop | restart | logs",
        en: "runtime requires a subcommand: start | status | stop | restart | logs",
        ja: "runtime にはサブコマンドが必要です：start | status | stop | restart | logs"
    },
    /// 未知 `runtime` 子命令。
    ErrUnknownRuntimeSub = {
        zh: "未知 runtime 子命令：{}——可用：start | status | stop | restart | logs",
        en: "unknown runtime subcommand: {} — available: start | status | stop | restart | logs",
        ja: "不明な runtime サブコマンド：{} — 使用可能：start | status | stop | restart | logs"
    },
    /// `--approval-policy` 缺值。
    ErrMissingPolicyValue = {
        zh: "--approval-policy 缺值——可用：auto|ask|deny|deny-readonly",
        en: "--approval-policy is missing a value — available: auto|ask|deny|deny-readonly",
        ja: "--approval-policy の値がありません — 使用可能：auto|ask|deny|deny-readonly"
    },
    /// `--approval-policy` 值非法。
    ErrUnknownPolicyValue = {
        zh: "--approval-policy 值非法：{}——可用：auto|ask|deny|deny-readonly",
        en: "--approval-policy has an invalid value: {} — available: auto|ask|deny|deny-readonly",
        ja: "--approval-policy の値が不正：{} — 使用可能：auto|ask|deny|deny-readonly"
    },
    /// `--thinking` 值非法（第二参 = 档位清单）。
    ErrBadThinkingLevel = {
        zh: "--thinking 值非法：{}——可用：{}",
        en: "--thinking has an invalid value: {} — available: {}",
        ja: "--thinking の値が不正：{} — 使用可能：{}"
    },
    /// `--mcp` 与 `--no-mcp` 互斥（先给 `--mcp`）。
    ErrMcpConflictMcpFirst = {
        zh: "--mcp 与 --no-mcp 互斥",
        en: "--mcp and --no-mcp are mutually exclusive",
        ja: "--mcp と --no-mcp は同時に指定できません"
    },
    /// `--no-mcp` 与 `--mcp` 互斥（先给 `--no-mcp`）。
    ErrMcpConflictNoMcpFirst = {
        zh: "--no-mcp 与 --mcp 互斥",
        en: "--no-mcp and --mcp are mutually exclusive",
        ja: "--no-mcp と --mcp は同時に指定できません"
    },
    /// `--mcp` 需要 `name=path` 形。
    ErrMcpNeedsNamePath = {
        zh: "--mcp 需要 name=path 形：{}",
        en: "--mcp requires the name=path form: {}",
        ja: "--mcp は name=path の形式が必要です：{}"
    },
    /// `--mcp` name/path 均不得为空。
    ErrMcpEmptyPart = {
        zh: "--mcp name/path 均不得为空：{}",
        en: "--mcp name/path must not be empty: {}",
        ja: "--mcp の name/path を空にすることはできません：{}"
    },
    /// `--mcp` name 值域违规（F4）。
    ErrMcpNameDomain = {
        zh: "--mcp name 值域违规（F4：[A-Za-z0-9._-]{{1,128}}）：{}",
        en: "--mcp name violates the domain (F4: [A-Za-z0-9._-]{{1,128}}): {}",
        ja: "--mcp の name が値域に違反（F4：[A-Za-z0-9._-]{{1,128}}）：{}"
    },
    /// 旗标缺值：`{} 缺值`。
    ErrFlagNeedsValue = {
        zh: "{} 缺值",
        en: "{} is missing a value",
        ja: "{} の値がありません"
    },
    /// `--tui-mode` 值不支持。
    ErrTuiModeUnknown = {
        zh: "{} {} 不支持——可用：fullscreen（缺省，备用屏：自绘滚动 + ctrl+shift+f 屏内搜索；退出时 dump transcript 回主屏）/ \
             regular（inline 主屏：输出进终端原生 scrollback，终端原生搜索/复制/回滚）",
        en: "{} {} is not supported — available: fullscreen (default; alternate screen: self-drawn scrolling + ctrl+shift+f in-screen search; dumps the transcript back to the main screen on exit) / \
             regular (inline main screen: output goes to the terminal's native scrollback, with native search/copy/scrollback)",
        ja: "{} {} は未対応です — 使用可能：fullscreen（既定。代替画面：自前スクロール + ctrl+shift+f の画面内検索。終了時に transcript をメイン画面へ dump）/ \
             regular（インラインのメイン画面：出力は端末ネイティブのスクロールバックへ。端末ネイティブの検索/コピー/スクロールバック）"
    },
    /// `--mode tui` 与 `-p` 互斥。
    ErrModeTuiOnPrintFace = {
        zh: "--mode tui 与 -p 互斥（-p 面只收 json|rpc）",
        en: "--mode tui conflicts with -p (the -p face only accepts json|rpc)",
        ja: "--mode tui は -p と同時に指定できません（-p 面は json|rpc のみ）"
    },
    /// `-p` 面 `--mode` 未知值。
    ErrModeUnknownOnPrintFace = {
        zh: "--mode 未知值：{}（json|rpc）",
        en: "--mode has an unknown value: {} (json|rpc)",
        ja: "--mode の値が不明：{}（json|rpc）"
    },
    /// TUI 入口 `--mode` 非 `tui`。
    ErrModeOnlyPrintFace = {
        zh: "--mode {} 仅 -p 面（TUI 入口只收 tui）",
        en: "--mode {} is only available on the -p face (the TUI entry only accepts tui)",
        ja: "--mode {} は -p 面のみ（TUI 入口は tui のみ受け付けます）"
    },
    /// `--provider` 单独出现（需与 `--model` 同用）。
    ErrProviderNeedsModel = {
        zh: "--provider 需与 --model 同用（provider 限定 --model 的搜索面）",
        en: "--provider must be used together with --model (provider narrows the --model search space)",
        ja: "--provider は --model と併用が必要です（provider は --model の検索範囲を限定します）"
    },
    /// `--models` 模式清单为空。
    ErrModelsEmpty = {
        zh: "--models 模式清单为空（至少一个非空模式，如 `*sonnet*`）",
        en: "--models has an empty pattern list (at least one non-empty pattern is required, e.g. `*sonnet*`)",
        ja: "--models のパターン一覧が空です（例 `*sonnet*` のように、空でないパターンが最低 1 つ必要）"
    },
    /// `--provider` 与 `--model` 内嵌 provider 冲突。
    ErrProviderConflictInline = {
        zh: "--provider {} 与 --model 内嵌 provider {} 冲突",
        en: "--provider {} conflicts with the provider {} embedded in --model",
        ja: "--provider {} は --model に埋め込まれた provider {} と衝突します"
    },
    /// `--thinking` 与 `--model` 内嵌档位冲突。
    ErrThinkingConflictInline = {
        zh: "--thinking {} 与 --model 内嵌档位 {} 冲突",
        en: "--thinking {} conflicts with the level {} embedded in --model",
        ja: "--thinking {} は --model に埋め込まれたレベル {} と衝突します"
    },
    /// `--model` 不匹配 `--models` 限定的可选集。
    ErrModelNotInPatterns = {
        zh: "--model {} 不匹配 --models {} 限定的可选集",
        en: "--model {} does not match the set limited by --models {}",
        ja: "--model {} は --models {} が限定する集合に一致しません"
    },
    /// 工具旗含未知工具。
    ErrToolUnknown = {
        zh: "{} 含未知工具「{}」——可用：{} （或 mcp_ 前缀的外部工具）",
        en: "{} contains an unknown tool \"{}\" — available: {} (or external tools with the mcp_ prefix)",
        ja: "{} に不明なツール「{}」が含まれています — 使用可能：{}（または mcp_ 接頭辞の外部ツール）"
    },
    /// 工具旗需要至少一个工具名。
    ErrToolsEmpty = {
        zh: "{} 需要至少一个工具名（逗号分隔）",
        en: "{} requires at least one tool name (comma-separated)",
        ja: "{} には少なくとも 1 つのツール名が必要です（カンマ区切り）"
    },
    /// `--theme` / `--use-theme` 不一致。
    ErrThemeAliasConflict = {
        zh: "--theme（{}）与 --use-theme（{}）不一致——二者写同一槽，只给一个",
        en: "--theme ({}) and --use-theme ({}) disagree — both write the same slot, give only one",
        ja: "--theme（{}）と --use-theme（{}）が一致しません — どちらも同じスロットに書くため、片方だけ指定してください"
    },
    /// 会话引用不得为空。
    ErrSessionRefEmpty = {
        zh: "会话引用不得为空",
        en: "the session reference must not be empty",
        ja: "セッション参照を空にすることはできません"
    },
    /// 会话路径缺 ID。
    ErrSessionPathMissingId = {
        zh: "会话路径缺 ID：{}",
        en: "the session path is missing an ID: {}",
        ja: "セッションパスに ID がありません：{}"
    },
    /// 会话选择旗互斥。
    ErrSessionSelectorsConflict = {
        zh: "会话选择旗互斥，给了：{}（一次只能选一个）",
        en: "session selector flags are mutually exclusive; given: {} (choose only one at a time)",
        ja: "セッション選択フラグは排他です。指定されたもの：{}（同時に 1 つだけ）"
    },
    /// `--no-session` 与其它旗互斥。
    ErrNoSessionConflict = {
        zh: "--no-session（不落盘）与 {} 互斥",
        en: "--no-session (do not persist) conflicts with {}",
        ja: "--no-session（永続化しない）は {} と同時に指定できません"
    },
    /// `-n/--name` 仅对新建会话有效。
    ErrNameNeedsNewSession = {
        zh: "-n/--name 只对新建会话有效（既有会话改名用 TUI `/name`）",
        en: "-n/--name is only valid for a new session (rename an existing session with TUI `/name`)",
        ja: "-n/--name は新規セッションにのみ有効です（既存セッションの改名は TUI の `/name`）"
    },
    /// `--resume` 值不得为空。
    ErrResumeValueEmpty = {
        zh: "--resume 值不得为空（要选择器就写裸 `-r`）",
        en: "--resume must not be empty (write a bare `-r` to get the picker)",
        ja: "--resume の値を空にすることはできません（ピッカーを出すには裸の `-r`）"
    },
    /// `--` 仅 `-p` 面有效。
    ErrDoubleDashOnlyPrintFace = {
        zh: "--（结束选项解析）仅在 -p 面有效：TUI 面无位置参数。用法：soxbot -p -- <目标>",
        en: "-- (end of option parsing) is only valid on the -p face: the TUI face takes no positional arguments. Usage: soxbot -p -- <goal>",
        ja: "--（オプション解析の終了）は -p 面でのみ有効です：TUI 面に位置引数はありません。使い方：soxbot -p -- <目標>"
    },
    /// `install` 缺源。
    ErrInstallNeedsSource = {
        zh: "install 需要源（path:|git:|npm:）",
        en: "install requires a source (path:|git:|npm:)",
        ja: "install にはソースが必要です（path:|git:|npm:）"
    },
    /// `update` 缺目标。
    ErrUpdateNeedsTarget = {
        zh: "update 需要目标：--all|--skills|--models|--self",
        en: "update requires a target: --all|--skills|--models|--self",
        ja: "update には対象が必要です：--all|--skills|--models|--self"
    },
    /// `update` 目标未知。
    ErrUpdateTargetUnknown = {
        zh: "update 目标未知：{}（可用 --all|--skills|--models|--self）",
        en: "unknown update target: {} (available: --all|--skills|--models|--self)",
        ja: "update の対象が不明：{}（使用可能：--all|--skills|--models|--self）"
    },
    /// `config` 缺子命令。
    ErrConfigNeedsSubcommand = {
        zh: "config 需要子命令：get|set|list|path|edit",
        en: "config requires a subcommand: get|set|list|path|edit",
        ja: "config にはサブコマンドが必要です：get|set|list|path|edit"
    },
    /// `config get` 需要键名。
    ErrConfigGetNeedsKey = {
        zh: "config get 需要键名",
        en: "config get requires a key name",
        ja: "config get にはキー名が必要です"
    },
    /// `config set` 需要键名。
    ErrConfigSetNeedsKey = {
        zh: "config set 需要键名",
        en: "config set requires a key name",
        ja: "config set にはキー名が必要です"
    },
    /// `config set` 需要值。
    ErrConfigSetNeedsValue = {
        zh: "config set 需要值",
        en: "config set requires a value",
        ja: "config set には値が必要です"
    },
    /// `config` 子命令未知。
    ErrConfigSubUnknown = {
        zh: "config 子命令未知：{}（可用 get|set|list|path|edit）",
        en: "unknown config subcommand: {} (available: get|set|list|path|edit)",
        ja: "config のサブコマンドが不明：{}（使用可能：get|set|list|path|edit）"
    },

    // ─────────────── 参数解析告警（T3 第二片；同样本片接入） ───────────────
    /// 旗标重复给值。
    WarnFlagRepeated = {
        zh: "警告：{} 重复给值，取先出现者；忽略 {}",
        en: "warning: {} was given a value twice; the first one wins, ignoring {}",
        ja: "警告：{} の値が重複しています。先に現れたものを採用し、{} を無視します"
    },
    // ── 审批策略归并告警（`core::tools::approval::policy_from_flags`）──
    // ★ 为什么连**正文**一起入表（而不是只在 cli 侧加个前缀）：只翻前缀会产出
    //   「warning: --approval-policy 已显式给出…」这种**半翻译**——比不翻更糟。
    /// 告警：显式 `--approval-policy` 覆盖了 `-a`。
    WarnPolicyExplicitOverridesApprove = {
        zh: "警告：--approval-policy 已显式给出：-a/--approve 被覆盖",
        en: "warning: --approval-policy was given explicitly: -a/--approve is overridden",
        ja: "警告：--approval-policy が明示されたため、-a/--approve は上書きされます"
    },
    /// 告警：显式 `--approval-policy` 覆盖了 `--no-approve`。
    WarnPolicyExplicitOverridesNoApprove = {
        zh: "警告：--approval-policy 已显式给出：--no-approve 被覆盖",
        en: "warning: --approval-policy was given explicitly: --no-approve is overridden",
        ja: "警告：--approval-policy が明示されたため、--no-approve は上書きされます"
    },
    /// 告警：`-a` 与 `--no-approve` 同给 ⇒ 级联优先。
    WarnPolicyApproveCascadeWins = {
        zh: "警告：-a/--approve 与 --no-approve 同给：-a 级联优先（决策 A）",
        en: "warning: -a/--approve and --no-approve were both given: -a wins the cascade (decision A)",
        ja: "警告：-a/--approve と --no-approve が同時に指定されています：-a が優先されます（決定 A）"
    },

    // ─────────── CLI 入口 / 启动期诊断文案（T3 第三片：`main.rs` + `verbose.rs`） ───────────
    // ★ 前缀（`soxbot: ` / `soxbot init: ` / `soxbot runtime：`）**不进表**，由调用点拼——
    //   它含二进制名（机器标识符，不翻译），且与其余面（`e.message(lang)`）同款拼法。
    /// `--list-models <search>`：无匹配。
    ModelsNoMatch = {
        zh: "--list-models 无匹配：{}",
        en: "--list-models: no match: {}",
        ja: "--list-models：一致なし：{}"
    },
    /// `--list-models`：models.json 里一个模型都没有。
    ModelsEmptyList = {
        zh: "models.json 中没有任何模型（先运行 soxbot --init）",
        en: "models.json contains no models (run soxbot --init first)",
        ja: "models.json にモデルがありません（先に soxbot --init を実行してください）"
    },
    /// `--init`：两文件全部已存在（幂等跳过）。
    InitAllSkipped = {
        zh: "（全部已存在：幂等跳过，未覆盖任何文件）",
        en: "(all already exist: skipped idempotently, nothing overwritten)",
        ja: "（すべて既存：冪等にスキップし、ファイルは上書きしていません）"
    },
    /// 逐文件结果动词：`skipped`（机读词同形，仅说明部分按语言）。
    InitVerSkipped = {
        zh: "skipped（已存在，不覆盖）",
        en: "skipped (already exists, not overwritten)",
        ja: "skipped（既存のため上書きしません）"
    },
    /// 逐文件结果动词：`forced`（`--force` 覆写，原文件存 `.bak`）。
    InitVerForced = {
        zh: "forced（--force 覆写，原文件存 .bak）",
        en: "forced (--force overwrite, the original is saved as .bak)",
        ja: "forced（--force で上書き、元ファイルは .bak として保存）"
    },
    /// `--init --from-pi`：`HOME` 未设置。
    InitHomeUnset = {
        zh: "HOME 未设置——无法定位 pi 配置（~/.pi/agent）",
        en: "HOME is not set: cannot locate the pi config (~/.pi/agent)",
        ja: "HOME が未設定：pi 設定（~/.pi/agent）を特定できません"
    },
    // ── `--init` 写盘错误（T3 第五片）──
    // ★ 载荷口径：`{}` ① = 路径（原样）、② = 底层原因（原样，`std::io::Error` 的
    //   **OS 报文**——zh 面今日本来就是英文 `Permission denied (os error 13)`）。
    //   ⇒ 翻前缀**不产生半翻译**（与「他 crate 中文错误体」不同，见台账 §23.2）。
    /// `--init`：`.bak` 备份失败。
    InitErrBackup = {
        zh: "备份 {} 失败：{}",
        en: "failed to back up {}: {}",
        ja: "{} のバックアップに失敗：{}"
    },
    /// `--init --force`：覆写失败。
    InitErrOverwrite = {
        zh: "覆写 {} 失败：{}",
        en: "failed to overwrite {}: {}",
        ja: "{} の上書きに失敗：{}"
    },
    /// `--init`：新建写入失败。
    InitErrWrite = {
        zh: "写入 {} 失败：{}",
        en: "failed to write {}: {}",
        ja: "{} の書き込みに失敗：{}"
    },
    /// `--doctor --export`：诊断包落盘成功。
    DoctorExportDone = {
        zh: "诊断包已落盘：{}",
        en: "diagnostic bundle written to: {}",
        ja: "診断バンドルを書き出しました：{}"
    },
    /// `--verbose` 行键：目标长度（`-p` 面）。
    VerboseKeyGoalChars = { zh: "目标长度", en: "target length", ja: "目標の長さ" },
    /// `--verbose` 值：目标长度（字符计数）。
    VerboseGoalCharsValue = {
        zh: "{} 字符",
        en: "{} characters",
        ja: "{} 文字"
    },
    /// `--verbose` 行键：渲染模式（两面共用）。
    VerboseKeyRenderMode = { zh: "渲染模式", en: "render mode", ja: "レンダリングモード" },
    /// `--verbose` 行键：技能数（TUI 面）。
    VerboseKeySkillCount = { zh: "技能数", en: "skill count", ja: "スキル数" },
    /// `--verbose` 启动行：面 + 根。
    VerboseFaceRoot = {
        zh: "soxbot[verbose] 面={} 根={}",
        en: "soxbot[verbose] face={} root={}",
        ja: "soxbot[verbose] 面={} ルート={}"
    },
    /// `--verbose` 启动行：渠道 / 模型 / 思考档位。
    VerboseProviderModelThinking = {
        zh: "soxbot[verbose] 渠道={} 模型={} 思考档位={}",
        en: "soxbot[verbose] provider={} model={} thinking={}",
        ja: "soxbot[verbose] プロバイダ={} モデル={} 思考レベル={}"
    },
    /// `--verbose` 启动行：审批 / 联网 / 离线 / 会话目录 / 主题。
    VerboseApprovalNet = {
        zh: "soxbot[verbose] 审批={} net.enabled={} 离线={} 会话目录={} 主题={}",
        en: "soxbot[verbose] approval={} net.enabled={} offline={} session_dir={} theme={}",
        ja: "soxbot[verbose] 承認={} net.enabled={} オフライン={} セッションディレクトリ={} テーマ={}"
    },
    /// `--verbose`：主题未显式给出时的值（TUI 侧探测）。
    VerboseThemeProbed = { zh: "（TUI 探测）", en: "(TUI probe)", ja: "（TUI プローブ）" },
    /// `-p` 面：只影响 TUI 的旗标如实提示不生效。
    VerboseUiOnlyNote = {
        zh: "提示：--theme / --use-theme / --no-themes / --tui-mode 只影响 TUI 渲染；`-p` 面无界面 ⇒ 本次不生效",
        en: "note: --theme / --use-theme / --no-themes / --tui-mode only affect TUI rendering; the -p face has no UI ⇒ not in effect this time",
        ja: "ヒント：--theme / --use-theme / --no-themes / --tui-mode は TUI のレンダリングにのみ影響します。`-p` 面は UI なし ⇒ 今回は適用されません"
    },
    /// `--verbose` 值：`-p` 面渲染模式不生效。
    VerboseRenderModePrintFace = {
        zh: "{}（-p 面无界面 ⇒ 不生效）",
        en: "{} (the -p face has no UI ⇒ not in effect)",
        ja: "{}（-p 面は UI なし ⇒ 適用されません）"
    },
    /// `config edit`：未设置 `EDITOR`。
    ConfigEditNoEditor = {
        zh: "未设置 EDITOR——请 export EDITOR=<编辑器>，或改用 config set",
        en: "EDITOR is not set: export EDITOR=<your editor>, or use config set instead",
        ja: "EDITOR が未設定：export EDITOR=<エディタ> を行うか、config set をお使いください"
    },
    /// `config edit`：编辑后复验通过。
    ConfigEditDone = {
        zh: "config edit：编辑完成，复验通过",
        en: "config edit: edit finished, re-validation passed",
        ja: "config edit：編集が完了し、再検証に合格しました"
    },
    /// `config edit`：编辑器非零退出。
    ConfigEditEditorExit = {
        zh: "编辑器 {} 非零退出（{}）",
        en: "editor {} exited non-zero ({})",
        ja: "エディタ {} が非ゼロ終了（{}）"
    },
    /// `config edit`：编辑器启动失败。
    ConfigEditSpawnFailed = {
        zh: "启动 {} 失败：{}",
        en: "failed to start {}: {}",
        ja: "{} の起動に失敗：{}"
    },
    /// `install <source>`：安装完成。
    InstallDone = {
        zh: "安装完成：{} → {}（{} 源，{} 个文件；已入 registry）",
        en: "installed: {} → {} ({} source, {} files; added to registry)",
        ja: "インストール完了：{} → {}（{} ソース、{} ファイル；registry に登録済み）"
    },
    /// `update self`：属包管理器职责。
    UpdateSelfManager = {
        zh: "self 更新属包管理器职责：brew upgrade soxbot / cargo install soxbot-cli",
        en: "updating self is the package manager's job: brew upgrade soxbot / cargo install soxbot-cli",
        ja: "self の更新はパッケージマネージャの役割です：brew upgrade soxbot / cargo install soxbot-cli"
    },
    /// `update self`：零下载零执行边界。
    UpdateSelfNoExec = {
        zh: "（本命令零下载、零执行——S4 定稿边界）",
        en: "(this command downloads nothing and executes nothing: the S4 frozen boundary)",
        ja: "（本コマンドはダウンロードも実行も行いません——S4 確定境界）"
    },
    /// `runtime status`：运行中。
    RuntimeRunning = {
        zh: "runtime：运行中（{}）",
        en: "runtime: running ({})",
        ja: "runtime：実行中（{}）"
    },
    /// `runtime status`：未运行。
    RuntimeNotRunning = { zh: "runtime：未运行", en: "runtime: not running", ja: "runtime：停止しています" },
    /// `runtime status`：socket 残留不可达。
    RuntimeSocketStale = {
        zh: "runtime：socket 残留但不可达（starting 或已崩溃未清理）",
        en: "runtime: stale socket, unreachable (starting, or crashed without cleanup)",
        ja: "runtime：socket が残存しているが到達不可（起動中、またはクラッシュ後に未整理）"
    },
    /// `runtime start`：接管 stale 锁。
    RuntimeStaleLockTaken = {
        zh: "警告：接管了 stale 锁（上次运行未正常退出）",
        en: "warning: took over a stale lock (the previous run did not exit cleanly)",
        ja: "警告：stale ロックを引き継ぎました（前回の実行が正常終了していません）"
    },
    /// `runtime start`：锁已取得。
    RuntimeLockAcquired = {
        zh: "runtime：锁已取得（{}）。服务循环属 T10——本进程即将退出并释放锁。",
        en: "runtime: lock acquired ({}). The service loop is T10: this process is about to exit and release the lock.",
        ja: "runtime：ロックを取得しました（{}）。サービスループは T10——本プロセスはまもなく終了しロックを解放します。"
    },
    /// `runtime start`：已在运行（attach）。
    RuntimeAttachExisting = {
        zh: "runtime：已在运行（attach：{}）",
        en: "runtime: already running (attach: {})",
        ja: "runtime：すでに実行中（attach：{}）"
    },
    /// `runtime stop/restart/logs`：daemon 全功能任务未接线。
    RuntimeNotWired = {
        zh: "`{}` 的 stop/restart/logs 属 daemon 全功能任务（lifecycle 尚无对应 API）——本次未执行。",
        en: "stop/restart/logs for `{}` belong to the full daemon task (no lifecycle API yet): nothing was executed.",
        ja: "`{}` の stop/restart/logs は daemon 全機能タスクです（lifecycle に対応 API がありません）——今回は実行していません。"
    },
    /// TUI 启动：socket 残留不可达（不接管）。
    BootstrapSocketNotReady = {
        zh: "runtime socket 残留但不可达（对方正在启动，或已崩溃未清理）——请稍后重试，或删除该 socket 后再试",
        en: "the runtime socket is stale and unreachable (the peer is still starting, or crashed without cleanup): retry later, or delete the socket and retry",
        ja: "runtime socket が残存しているが到達不可（相手が起動中、またはクラッシュ後に未整理）——しばらくして再試行するか、socket を削除してから再試行してください"
    },
    /// TUI 启动：自动拉起 runtime 成功（当前本地模式）。
    TuiRuntimeStartedLocal = {
        zh: "（runtime 已自动拉起：锁已取得；服务循环属 T10，当前 TUI 以本地模式运行）",
        en: "(runtime was started automatically: lock acquired; the service loop is T10, so the TUI runs locally for now)",
        ja: "（runtime を自動起動しました：ロックを取得済み。サービスループは T10 のため、現在の TUI はローカルモードで動作します）"
    },
    /// TUI：runtime 已在运行（attach）。
    TuiRuntimeAttached = {
        zh: "（runtime 已在运行：attach）",
        en: "(runtime is already running: attach)",
        ja: "（runtime はすでに実行中：attach）"
    },
    /// TUI：终端初始化失败（非 tty）。
    TuiTermInitNoTty = {
        zh: "终端初始化失败（非交互环境请用 -p）：stdin/stdout 不是 tty",
        en: "terminal initialization failed (use -p for non-interactive environments): stdin/stdout is not a tty",
        ja: "端末の初期化に失敗（非対話環境では -p を使用）：stdin/stdout が tty ではありません"
    },
    /// TUI：终端初始化失败（其他错误）。
    TuiTermInitFailed = {
        zh: "终端初始化失败（非交互环境请用 -p）：{}",
        en: "terminal initialization failed (use -p for non-interactive environments): {}",
        ja: "端末の初期化に失敗（非対話環境では -p を使用）：{}"
    },

    // ─────────────── 主题层（T3 第四片；`crates/cli/src/{theme_error,pi_theme,tui_theme}.rs`） ───────────────
    // 这些键全部是**错误体**：主题教育失败时的可操作说明（`--theme` / `themes/*.json` / `--no-themes`）。
    // 判例同 `ArgsError::Invalid`（台账 §23.1）：错误体的**载荷是原样 token**（色值串 / token 名 /
    // 路径 / 底层 reason），**不翻译**；只有模板本体按语言取词。
    /// 主题色值表：变量引用未定义（`{}` = 未定义的变量名）。
    ThemeVarUndefined = {
        zh: "变量引用 {} 未定义",
        en: "undefined variable reference {}",
        ja: "変数参照 {} が未定義です"
    },
    /// 主题色值表：变量引用成环（`{}` = 起点色值串）。
    ThemeVarCycle = {
        zh: "变量引用成环：{}",
        en: "variable reference cycle: {}",
        ja: "変数参照が循環しています：{}"
    },
    /// 主题色值：不支持的形态（`{}` = 原样色值串）。
    ThemeColorFormUnsupported = {
        zh: "不支持的色值形态「{}」（支持：#rgb / #rrggbb / okhsl(h s% l%) / 空串=终端默认）",
        en: "unsupported color form \"{}\" (supported: #rgb / #rrggbb / okhsl(h s% l%) / empty string = terminal default)",
        ja: "未対応の色値形式「{}」（対応：#rgb / #rrggbb / okhsl(h s% l%) / 空文字列=端末既定）"
    },
    /// 主题色值：十六进制含非法字符（`{}` = `#` **之后**的原样串）。
    ThemeBadHex = {
        zh: "非法十六进制「#{}」",
        en: "invalid hexadecimal \"#{}\"",
        ja: "不正な 16 進数「#{}」"
    },
    /// 主题色值：十六进制位数不对（`{}` = `#` **之后**的原样串）。
    ThemeBadHexLen = {
        zh: "非法十六进制「#{}」（需 3 或 6 位）",
        en: "invalid hexadecimal \"#{}\" (3 or 6 digits required)",
        ja: "不正な 16 進数「#{}」（3 桁または 6 桁が必要）"
    },
    /// 主题色值：`okhsl(...)` 段数不对（`{}` = 括号内原样串）。
    ThemeOkhslNeedParts = {
        zh: "okhsl 需三段「h s% l%」：「okhsl({})」",
        en: "okhsl needs three parts \"h s% l%\": \"okhsl({})\"",
        ja: "okhsl は 3 要素「h s% l%」が必要：「okhsl({})」"
    },
    /// 主题色值：数值段不可解析（`{}` = 原样段，`{}` = 底层 reason）。
    ThemeBadNumber = {
        zh: "非法数值「{}」：{}",
        en: "invalid number \"{}\": {}",
        ja: "不正な数値「{}」：{}"
    },
    /// 主题色值：色相段不可解析（`{}` = 原样段，`{}` = 底层 reason）。
    ThemeBadHue = {
        zh: "非法色相「{}」：{}",
        en: "invalid hue \"{}\": {}",
        ja: "不正な色相「{}」：{}"
    },
    /// 主题色值：饱和/明度越界（`{}` = 括号内原样串）。
    ThemeOkhslRange = {
        zh: "饱和/明度需 0-1：「okhsl({})」",
        en: "saturation/lightness must be within 0-1: \"okhsl({})\"",
        ja: "彩度/明度は 0-1 の範囲が必要：「okhsl({})」"
    },
    /// 自定义主题：文件读不到（`{}` = 路径，`{}` = 底层 reason）。
    ThemeReadFailed = {
        zh: "读取 {} 失败：{}",
        en: "failed to read {}: {}",
        ja: "{} の読み込みに失敗：{}"
    },
    /// 自定义主题：JSON 解析失败（`{}` = 底层 reason）。
    ThemeJsonParse = {
        zh: "解析失败：{}",
        en: "parse failed: {}",
        ja: "解析に失敗：{}"
    },
    /// 自定义主题：短名色值非法（`{}` = 原样值；口径为 `#rrggbb`）。
    ThemeBadColorValue = {
        zh: "非法色值「{}」（需 #rrggbb）",
        en: "invalid color value \"{}\" (#rrggbb required)",
        ja: "不正な色値「{}」（#rrggbb が必要）"
    },
    /// 自定义主题：`colors.<k>` 不是字符串（`{}` = 该键名）。
    ThemeColorNotString = {
        zh: "colors.{} 需为字符串",
        en: "colors.{} must be a string",
        ja: "colors.{} は文字列である必要があります"
    },
    /// `--no-themes`：自定义主题名被禁用（不读 `themes/` 目录）。
    ThemeNoThemesBlocked = {
        zh: "被 --no-themes 禁用（本次不读 themes/ 目录）——可用：dark / light / system",
        en: "disabled by --no-themes (the themes/ directory is not read this run); available: dark / light / system",
        ja: "--no-themes により無効（今回 themes/ ディレクトリは読みません）——利用可能：dark / light / system"
    },
    /// TUI 启动：主题加载失败（fail-soft 落 dark；`{}` = 主题名，`{}` = 底层错误体）。
    ThemeLoadFailed = {
        zh: "soxbot: 主题「{}」加载失败：{}（落 dark）",
        en: "soxbot: failed to load theme \"{}\": {} (falling back to dark)",
        ja: "soxbot: テーマ「{}」の読み込みに失敗：{}（dark にフォールバック）"
    },

    // ─────────── 渲染层（T3 第六片；`tool_render.rs` + `tui_document.rs`） ───────────
    /// 工具调用的**运行中**耗时后缀（`{}` = 已运行时长，如 `1m 5s`）——挂在调用行尾。
    ///
    /// 载荷是**时长字面量**（`format_elapsed_secs` 产出的 `1m 5s` 等），不翻译；
    /// 只有前缀「已运行」随语种变。
    ToolRunningFor = {
        zh: "已运行 {}",
        en: "running {}",
        ja: "実行中 {}"
    },
    /// `fs_patch` 调用摘要的处数（`{}` = 编辑处数）。
    ToolFsPatchCount = {
        zh: "fs_patch {} 处",
        en: "fs_patch {} edits",
        ja: "fs_patch {} 箇所"
    },
    /// `search_grep` 调用摘要：区分大小写开关关闭时的标记（括注，前置空格由模板自带）。
    ToolGrepIgnoreCase = {
        zh: " (忽略大小写)",
        en: " (ignore case)",
        ja: " (大文字小文字を無視)"
    },
    /// `search_grep` 调用摘要：正则模式标记（括注，前置空格由模板自带）。
    ToolGrepRegex = {
        zh: " (正则)",
        en: " (regex)",
        ja: " (正規表現)"
    },
    /// 会话回放里的图片占位行（`{}` = 图片标识：路径或 `inline <mime>`）。
    ///
    /// 载荷是**路径 / MIME**，不翻译；`{}` 之外的括注随语种变。
    TuiImageReplayPlaceholder = {
        zh: "ⓘ [图片] {}（回放不渲染位图）\n",
        en: "ⓘ [image] {} (bitmap not rendered on replay)\n",
        ja: "ⓘ [画像] {}（リプレイではビットマップを描画しません）\n"
    },
    /// 折叠的思考块标签：**短**时长（< 10s，一位小数；`{}` = 已格式化的秒数，如 `1.5`）。
    ///
    /// ★ 占位符必须是**裸 `{}`**：`render` 只认裸占位符（`{:.1}` 会原样输出）——
    /// 小数位由调用方先格式化好再传入。
    ///
    /// ★ ja 面用「推論」（thinking 的日文界面常用词）：`思考` 在日文里也能读，
    /// 但它是**汉语借词写法**、与 zh 面逐字相同 ⇒ 三语互异守则会（正确地）判红。
    /// 这不是为了「造差异」而改：`推論` 是日文 UI 对 reasoning/thinking 更常见的标识词。
    TuiThinkingLabelShort = {
        zh: "思考 ({}s)",
        en: "thinking ({}s)",
        ja: "推論 ({}s)"
    },
    /// 折叠的思考块标签：**长**时长（≥ 10s，整数；`{}` = 已格式化的秒数，如 `42`）。
    TuiThinkingLabelLong = {
        zh: "思考 ({}s)",
        en: "thinking ({}s)",
        ja: "推論 ({}s)"
    },
    /// 折叠的思考块标签：无时长（`duration_ms == 0`）。
    TuiThinkingLabelPlain = {
        zh: "思考",
        en: "thinking",
        ja: "推論"
    },

    // ═══════════════ provider 错误链（T4 第一批；`ProviderError` / `KeychainError`） ═══════════════
    // 判例同 `ThemeError` / `InitError`（台账 §23.1）：错误体的**载荷是原样 token**
    // （provider 名 / 模型名 / url / 状态码 / 数字 / 底层 io·serde_json·ureq 的 reason），
    // **不翻译**；只有模板本体按语言取词。
    //
    // ★ 为什么整句一键、而不是「前缀键 + 原因键」两级：两级会让「哪些前缀」与
    //   「哪些原因」的组合在调用点重新拼装 ⇒ 又回到「拼串」形态。这里每个
    //   **错误类别**一键，句子形态由表决定，调用点只供载荷。
    /// `ConfigPath::InMemory` 的展示串（`models.json` 尚未落盘时的错误定位）。
    ///
    /// ★ 这是**占位路径**不是真实路径 ⇒ 路径语义的文案，随语言走。
    ProvErrInMemoryPath = {
        zh: "<内存配置>",
        en: "<in-memory config>",
        ja: "<メモリ内設定>"
    },
    /// provider / model 名字列表的分隔符（ZH 面必须仍是 `、`：AC-10 逐字冻结）。
    ///
    /// ★ 三语不同形是本表的常规要求，但**中日共用 `、` 是排版惯例**（不是漏译）
    /// ⇒ 已登记在 `identical_by_design` 豁免清单，不参与「三面互异」判定。
    ProvErrListSeparator = { zh: "、", en: ", ", ja: "、" },
    /// models.json：读取失败。
    ProvErrConfigRead = {
        zh: "模型配置无效（{}）：读取失败（{}）",
        en: "invalid model config ({}): read failed ({})",
        ja: "モデル設定が無効（{}）：読み込みに失敗（{}）"
    },
    /// models.json：JSON 解析失败。
    ProvErrConfigJsonParse = {
        zh: "模型配置无效（{}）：JSON 解析失败（{}）",
        en: "invalid model config ({}): JSON parse failed ({})",
        ja: "モデル設定が無効（{}）：JSON 解析に失敗（{}）"
    },
    /// models.json：`api` 不受支持。
    ProvErrConfigUnsupportedApi = {
        zh: "模型配置无效（{}）：provider「{}」的 api=\"{}\" 不受支持（仅 openai-completions / anthropic-messages）",
        en: "invalid model config ({}): provider \"{}\" has unsupported api=\"{}\" (only openai-completions / anthropic-messages)",
        ja: "モデル設定が無効（{}）：provider「{}」の api=\"{}\" は未対応（openai-completions / anthropic-messages のみ）"
    },
    /// models.json：provider 缺 `baseUrl`。
    ProvErrConfigMissingBaseUrl = {
        zh: "模型配置无效（{}）：provider「{}」缺 baseUrl",
        en: "invalid model config ({}): provider \"{}\" is missing baseUrl",
        ja: "モデル設定が無効（{}）：provider「{}」に baseUrl がありません"
    },
    /// models.json：provider 下无 `models`。
    ProvErrConfigNoModels = {
        zh: "模型配置无效（{}）：provider「{}」没有 models",
        en: "invalid model config ({}): provider \"{}\" has no models",
        ja: "モデル設定が無効（{}）：provider「{}」に models がありません"
    },
    /// models.json：整体没有 providers。
    ProvErrConfigNoProviders = {
        zh: "模型配置无效（{}）：没有 providers",
        en: "invalid model config ({}): no providers",
        ja: "モデル設定が無効（{}）：providers がありません"
    },
    /// models.json：未知 provider（列出可用项）。
    ProvErrConfigUnknownProvider = {
        zh: "模型配置无效（{}）：未知 provider「{}」（可用：{}）",
        en: "invalid model config ({}): unknown provider \"{}\" (available: {})",
        ja: "モデル設定が無効（{}）：不明な provider「{}」（利用可能：{}）"
    },
    /// models.json：provider 下未知模型（列出可用项）。
    ProvErrConfigUnknownModel = {
        zh: "模型配置无效（{}）：provider「{}」下未知模型「{}」（可用：{}）",
        en: "invalid model config ({}): unknown model \"{}\" under provider \"{}\" (available: {})",
        ja: "モデル設定が無効（{}）：provider「{}」の下に不明なモデル「{}」（利用可能：{}）"
    },
    /// 红线 R13：`apiKey` 形如明文（**不回显明文内容**，只给长度）。
    ProvErrCredentialRefused = {
        zh: "凭据被拒绝（红线 R13）：{}：provider「{}」的 apiKey 形如明文（长度 {}）——apiKey 必须写 $ENV_VAR 引用，禁止明文",
        en: "credential refused (red line R13): {}: provider \"{}\" has an apiKey that looks like plaintext (length {}) — apiKey must be an $ENV_VAR reference, plaintext is forbidden",
        ja: "認証情報が拒否されました（レッドライン R13）：{}：provider「{}」の apiKey が平文のようです（長さ {}）——apiKey は $ENV_VAR 参照でなければならず、平文は禁止です"
    },
    /// `$ENV` 引用的变量未设置（ENV 与 keychain 双缺）。
    ProvErrEnvVarMissing = {
        zh: "环境变量 {} 未设置（provider「{}」的 apiKey 引用它）——请先 export 或改用其他 provider",
        en: "environment variable {} is not set (the apiKey of provider \"{}\" references it) — export it first, or use another provider",
        ja: "環境変数 {} が未設定です（provider「{}」の apiKey が参照しています）——先に export するか、別の provider をお使いください"
    },
    /// keychain 不可用（fail-loud）；`{}` = 已渲染的具体上下文（见下一条）。
    ProvErrKeychain = {
        zh: "keychain 不可用（fail-loud）：{}",
        en: "keychain unavailable (fail-loud): {}",
        ja: "keychain が利用できません（fail-loud）：{}"
    },
    /// keychain 读取的上下文：变量名 + provider + 具体原因。
    ///
    /// ★ **诚实登记（本片未修的一处冗余）**：完整报文是
    ///   `keychain 不可用（fail-loud）：读取 K（provider p）：keychain 操作失败（fail-loud）：…`
    ///   —— 同一前缀 `fail-loud` 说了两遍。这是**迁移前就存在**的形态，本片
    ///   **原样保留**（AC-10 要求 `lang=zh` 逐字节不变，改它就会产生 zh 面差异）。
    ///   它不是本片引入的缺陷，也不在本片职责内；**没有**在守卫里假装修过。
    ProvErrKeychainLookup = {
        zh: "读取 {}（provider {}）：{}",
        en: "reading {} (provider {}): {}",
        ja: "{} の読み取り（provider {}）：{}"
    },
    /// 能力校验：请求输出超模型上限。
    ProvErrCapabilityMaxOutput = {
        zh: "能力校验不通过（模型「{}」）：请求输出 {} token 超过模型上限 {}——请调小输出或换模型",
        en: "capability check failed (model \"{}\"): requested output of {} tokens exceeds the model limit of {} — reduce the output or switch models",
        ja: "能力チェック不合格（モデル「{}」）：要求出力 {} token がモデル上限 {} を超えています——出力を減らすかモデルを変更してください"
    },
    /// 能力校验：预计上下文超 `contextWindow`（**不静默截断**）。
    ProvErrCapabilityContextWindow = {
        zh: "能力校验不通过（模型「{}」）：预计上下文 {}（输入估算）+ {}（输出）超过 contextWindow {}——M1a 不做静默截断，请精简输入或换模型（压缩 → M1b）",
        en: "capability check failed (model \"{}\"): estimated context {} (input estimate) + {} (output) exceeds contextWindow {} — M1a does not truncate silently; trim the input or switch models (compaction → M1b)",
        ja: "能力チェック不合格（モデル「{}」）：推定コンテキスト {}（入力推定）＋ {}（出力）が contextWindow {} を超えています——M1a は黙って切り詰めません。入力を削るかモデルを変更してください（圧縮 → M1b）"
    },
    /// 降级提示：模型不支持推理输出。
    ///
    /// ★ 这两条是**必须被用户看到**的提示（ADR-018 不静默）—— 不是错误体，
    ///   但同样需要按语言渲染，故与错误体同表。
    ProvNoticeReasoningDowngraded = {
        zh: "模型「{}」不支持推理输出，本次已降级为普通生成",
        en: "model \"{}\" does not support reasoning output; this run is downgraded to plain generation",
        ja: "モデル「{}」は推論出力に未対応のため、今回は通常生成に降格しました"
    },
    /// 降级提示：模型不支持工具调用。
    ProvNoticeToolsDowngraded = {
        zh: "模型「{}」不支持工具调用，本次已降级为纯文本对话（需要工具请换模型）",
        en: "model \"{}\" does not support tool calling; this run is downgraded to plain text conversation (switch models if you need tools)",
        ja: "モデル「{}」はツール呼び出しに未対応のため、今回はテキストのみの会話に降格しました（ツールが必要な場合はモデルを変更してください）"
    },
    /// 能力校验：anthropic 思考预算装不下（fail-loud，不静默越界）。
    ProvErrCapabilityThinkingBudget = {
        zh: "能力校验不通过（模型「{}」）：max_tokens {} 装不下思考预算：需至少 {}（思考 {} + 正文留白 {}）——请调大 max_tokens 或将档位设为 off",
        en: "capability check failed (model \"{}\"): max_tokens {} cannot fit the thinking budget: at least {} is required (thinking {} + answer headroom {}) — raise max_tokens or set the level to off",
        ja: "能力チェック不合格（モデル「{}」）：max_tokens {} では思考予算を収められません：最低 {} が必要です（思考 {} ＋ 本文余白 {}）——max_tokens を増やすか、レベルを off にしてください"
    },
    /// 思考档位非法（`{}` = 原样输入；`{}` = 值域，标识符用 `|` 分隔不翻译）。
    ///
    /// ★ 载荷两侧都是**原样 token**：输入是用户敲的，值域是 wire 名。
    ProvErrThinkingLevelInvalid = {
        zh: "档位非法：{}——可用：{}",
        en: "invalid thinking level: {} — available: {}",
        ja: "思考レベルが不正です：{}——利用可能：{}"
    },
    /// 网络：连接/传输失败。
    ProvErrNetwork = {
        zh: "网络请求失败（{}）：{}——本地模型请确认 server 已启动",
        en: "network request failed ({}): {} — for a local model, check that the server is running",
        ja: "ネットワーク要求に失敗（{}）：{}——ローカルモデルの場合は server が起動しているか確認してください"
    },
    /// 网络：读 SSE 流失败（比传输失败多一层「读取流失败」定位）。
    ProvErrNetworkStreamRead = {
        zh: "网络请求失败（{}）：读取流失败：{}——本地模型请确认 server 已启动",
        en: "network request failed ({}): failed to read the stream: {} — for a local model, check that the server is running",
        ja: "ネットワーク要求に失敗（{}）：ストリームの読み取りに失敗：{}——ローカルモデルの場合は server が起動しているか確認してください"
    },
    /// 远端返回非 2xx。
    ProvErrApi = {
        zh: "远端返回 HTTP {}（{}）：{}",
        en: "remote returned HTTP {} ({}): {}",
        ja: "リモートが HTTP {} を返しました（{}）：{}"
    },
    /// SSE 载荷解析失败（`{}` = api 名，标识符不翻译；`{}` = 底层 serde reason）。
    ProvErrSse = {
        zh: "流式响应解析失败：坏 JSON（{}）：{}",
        en: "failed to parse the streaming response: bad JSON ({}): {}",
        ja: "ストリーミング応答の解析に失敗：不正な JSON（{}）：{}"
    },
    /// 超时阶段：首字节（`{}` = 已格式化的 `Duration` Debug 串）。
    ProvErrTimeoutFirstByte = {
        zh: "首字节超时：{} 内未收到响应首字节（T_first_byte）",
        en: "first-byte timeout: no response first byte within {} (T_first_byte)",
        ja: "先頭バイトのタイムアウト：{} 以内に応答の先頭バイトを受信できませんでした（T_first_byte）"
    },
    /// 超时阶段：流空闲。
    ProvErrTimeoutIdle = {
        zh: "流空闲超时：{} 内没有下一个有效载荷（T_idle）",
        en: "stream idle timeout: no next valid payload within {} (T_idle)",
        ja: "ストリームのアイドルタイムアウト：{} 以内に次の有効なペイロードがありません（T_idle）"
    },
    /// 超时阶段：整轮总预算。
    ProvErrTimeoutTotal = {
        zh: "整轮超时：流累计 {} 超总预算（T_total）",
        en: "whole-turn timeout: the stream accumulated {} and exceeded the total budget (T_total)",
        ja: "ターン全体のタイムアウト：ストリーム累計 {} が総予算を超過（T_total）"
    },
    /// 超时公共后缀（阶段描述由上面三键给出）。
    ProvErrTimeoutSuffix = {
        zh: "{}——建议：本地模型确认 server 活着 / 云端确认网络与代理，或调大对应超时预算（0 关闭）",
        en: "{} — advice: for a local model confirm the server is alive; in the cloud confirm the network and proxy, or raise the matching timeout budget (0 disables it)",
        ja: "{}——対処：ローカルモデルなら server の稼働を、クラウドならネットワークとプロキシを確認するか、該当するタイムアウト予算を増やしてください（0 で無効）"
    },
    /// 流载荷无效（R1-R3 命中；摘要 ≤300B）。
    ProvErrInvalidPayload = {
        zh: "流载荷无效，已中止（{}）：{}——建议：确认 provider/api 与 models.json 匹配；摘要见运行契约输出",
        en: "invalid stream payload, aborted ({}): {} — advice: confirm provider/api match models.json; see the run contract output for the excerpt",
        ja: "ストリームのペイロードが無効のため中止しました（{}）：{}——対処：provider/api と models.json の一致を確認してください。要約は実行契約の出力にあります"
    },
    /// 流在交付任何有效载荷前结束。
    ProvErrEmptyResponse = {
        zh: "流式响应在交付任何有效内容前就结束了（{}）——建议：本地模型查 server 日志；云端查配额/计费/内容过滤",
        en: "the streaming response ended before delivering any valid content ({}) — advice: check the server logs for a local model; check quotas/billing/content filtering in the cloud",
        ja: "ストリーミング応答が有効な内容を返す前に終了しました（{}）——対処：ローカルモデルは server ログを、クラウドは割り当て・課金・コンテンツフィルタを確認してください"
    },

    // ───────────────────── MCP 错误体（T4；`crates/core/src/mcp.rs`） ─────────────────────
    /// MCP 子进程 spawn 失败（`{}` = 路径，`{}` = 底层 io 原因；均原样）。
    ///
    /// ★ 从单占位符拆成两占位符，是为了把**我方拼的中文标点**从载荷里挪出来：
    ///   旧载荷是 `format!("{path}：{e}")`，在 `lang=en` 下产出
    ///   `MCP spawn failed: /x：No such file`——「英文前缀 + 中文冒号」正是 §23.2 判例
    ///   禁止的半翻译。zh 面渲染结果逐字节不变（AC-10 已实测）。
    McpErrSpawn = {
        zh: "MCP spawn 失败：{}：{}",
        en: "MCP spawn failed: {}: {}",
        ja: "MCP の spawn に失敗：{}：{}"
    },
    /// MCP 协议违规（`{}` = 原始行/字段摘要，原样）。
    McpErrProtocol = {
        zh: "MCP 协议违规：{}",
        en: "MCP protocol violation: {}",
        ja: "MCP プロトコル違反：{}"
    },
    /// MCP 对端返回 JSON-RPC error（code 与 message 均原样透传）。
    McpErrRpc = {
        zh: "MCP 对端错误（code={}）：{}",
        en: "MCP peer error (code={}): {}",
        ja: "MCP 対向エラー（code={}）：{}"
    },
    /// 对端 error 对象**缺** `message` 字段时的兜底文本（我方文案，非对端原文）。
    ///
    /// ★ 旧形态是 `unwrap_or("(无 message)")` —— 我方中文兜底被塞进 `McpErrRpc` 的
    ///   `{}` 载荷，`lang=en` 时同样产出「英文前缀 + 中文正文」（§23.2）。
    McpRpcNoMessage = {
        zh: "（无 message）",
        en: "(no message)",
        ja: "（message なし）"
    },
    /// MCP I/O 失败（`{}` = 管道/EOF 原因，原样）。
    ///
    /// ★ ja 面**不能**与 zh 面同形（`MCP I/O：{}`）——`translated_keys_actually_differ_
    ///   across_languages` 当场抓出这是一处漏译。`MCP I/O` 是协议标识符（不译），
    ///   故日文必须补「エラー」才构成真正的日文句子。
    McpErrIo = {
        zh: "MCP I/O：{}",
        en: "MCP I/O: {}",
        ja: "MCP I/O エラー：{}"
    },

    // ────────── MCP I/O 载荷（T4-A；`McpIoKind` 的键——载荷不再预拼中文） ──────────
    //
    // ★ 为什么必须拆：旧载荷是 `format!("写入失败：{e}")` 这类**我方中文模板拼接**，
    //   外层模板译成英文后就成「英文前缀 + 中文正文」。拆分后每个键独立三语，
    //   载荷只剩底层 io reason（原样不译）。
    /// stdin 句柄不可取。
    McpIoStdinUnavailable = {
        zh: "stdin 不可取（未以 piped 打开）",
        en: "stdin unavailable (not opened as piped)",
        ja: "stdin を取得できません（piped で開かれていません）"
    },
    /// stdout 句柄不可取。
    McpIoStdoutUnavailable = {
        zh: "stdout 不可取（未以 piped 打开）",
        en: "stdout unavailable (not opened as piped)",
        ja: "stdout を取得できません（piped で開かれていません）"
    },
    /// 写管道失败（`{}` = 底层 io reason，原样）。
    McpIoWriteFailed = {
        zh: "写入失败：{}",
        en: "write failed: {}",
        ja: "書き込みに失敗：{}"
    },
    /// 读管道失败（`{}` = 底层 io reason，原样）。
    McpIoReadFailed = {
        zh: "读取失败：{}",
        en: "read failed: {}",
        ja: "読み込みに失敗：{}"
    },
    /// 读超时（`{}` = 超时时长，形如 `10s`，原样）。
    McpIoReadTimeout = {
        zh: "MCP 读超时（{} 无响应——fail-closed）",
        en: "MCP read timed out (no response for {} — fail-closed)",
        ja: "MCP の読み取りがタイムアウトしました（{} 応答なし——fail-closed）"
    },
    /// 对端关闭（EOF）。
    McpIoPeerClosed = {
        zh: "对端关闭（EOF）",
        en: "peer closed (EOF)",
        ja: "対向が閉じました（EOF）"
    },
    /// 客户端互斥锁中毒。
    McpIoClientLockPoisoned = {
        zh: "客户端锁中毒",
        en: "client lock poisoned",
        ja: "クライアントのロックが毒されました"
    },
    /// 连接互斥锁中毒。
    McpIoConnLockPoisoned = {
        zh: "连接锁中毒",
        en: "connection lock poisoned",
        ja: "接続のロックが毒されました"
    },
    /// 已注册条目找不到对应连接（`{}` = server 名，原样）。
    McpIoServerConnMissing = {
        zh: "server 连接缺失：{}",
        en: "server connection missing: {}",
        ja: "server 接続が見つかりません：{}"
    },

    // ───────── MCP 协议载荷（T4-A；`McpProtoKind` 的键——同上，不预拼中文） ─────────
    /// 非 JSON 行（`{}` = 解析原因，`{}` = 原始行；均原样不译）。
    ///
    /// ★ 旧载荷用全角 `｜` 作分隔（我方排版），英文面用 ` | `——同为分隔语义、各按语种排版。
    McpProtoNotJson = {
        zh: "非 JSON 行：{}｜行：{}",
        en: "non-JSON line: {} | line: {}",
        ja: "JSON でない行：{}｜行：{}"
    },
    /// 响应缺 `result` 字段（`{}` = 原始行，原样）。
    McpProtoMissingResult = {
        zh: "响应缺 result｜行：{}",
        en: "response missing result | line: {}",
        ja: "応答に result がありません｜行：{}"
    },
    /// `tools/list` 响应缺 `tools` 数组。
    McpProtoToolsListMissingArray = {
        zh: "tools/list 响应缺 tools 数组",
        en: "tools/list response missing tools array",
        ja: "tools/list 応答に tools 配列がありません"
    },
    /// `tools[]` 项缺 `name` 字段。
    McpProtoToolMissingName = {
        zh: "tools[] 项缺 name",
        en: "tools[] entry missing name",
        ja: "tools[] の項目に name がありません"
    },
    /// 重复 server 名（`{}` = server 名，原样；S4 诚实拒）。
    McpProtoDuplicateServer = {
        zh: "重复 server name：{}（S4：诚实拒）",
        en: "duplicate server name: {} (S4: honestly refused)",
        ja: "server 名が重複：{}（S4：正直に拒否）"
    },
    /// 未注册的 MCP 工具名（`{}` = 完整前缀名，原样）。
    McpProtoToolNotRegistered = {
        zh: "未注册 MCP 工具：{}",
        en: "unregistered MCP tool: {}",
        ja: "未登録の MCP ツール：{}"
    },

    // ───────────────────── MCP 装配警告（T4；同链两处消费点共用） ─────────────────────
    /// MCP 工具前缀冲突（池内重复）——`{}` = prefixed 工具名，`{}` = server 名（均原样）。
    McpWarnPrefixConflict = {
        zh: "MCP 工具前缀冲突，拒注册：{}（server={}）",
        en: "MCP tool prefix conflict, refusing registration: {} (server={})",
        ja: "MCP ツールの接頭辞が衝突したため登録を拒否：{}（server={}）"
    },
    /// MCP 工具与 native 工具冲突——`{}` = 工具名（原样）。
    McpWarnNativeConflict = {
        zh: "MCP 工具与 native 冲突，拒注册：{}",
        en: "MCP tool conflicts with a native tool, refusing registration: {}",
        ja: "MCP ツールが native と衝突したため登録を拒否：{}"
    },
    /// MCP 警告行前缀（stderr 面）：`[mcp] 警告：{已渲染的警告体}`。
    ///
    /// ★ 本键**只含前缀**不算半翻译：`{}` 载荷由 `McpWarn*` 键按**同一语言**渲染。
    /// ★ ja 面不能照抄 zh（`[mcp] 警告：`）——「警告」二字中日同形，照抄就是漏译，
    ///   `translated_keys_actually_differ_across_languages` 会红。日文补「注意」。
    McpWarnLine = {
        zh: "[mcp] 警告：{}",
        en: "[mcp] warning: {}",
        ja: "[mcp] 注意：{}"
    },
    /// MCP 注记行（`/view-prompt` 面）：`注记：MCP：{已渲染的警告体}\n`。
    McpNoteLine = {
        zh: "注记：MCP：{}\n",
        en: "note: MCP: {}\n",
        ja: "注記：MCP：{}\n"
    },

    // ───────────────────────── 上下文压缩提示（T4；同链两处） ─────────────────────────
    /// M1 提示行（`tui_bridge`）：`📦 已压缩（{}→{} token，保留 {} 条）`。
    CompactDoneBrief = {
        zh: "📦 已压缩（{}→{} token，保留 {} 条）",
        en: "📦 compacted ({}→{} tokens, {} messages kept)",
        ja: "📦 圧縮しました（{}→{} token、{} 件を保持）"
    },
    /// 异步压缩完成行（`tui_session`）：`✔ 上下文已压缩（…，耗时 {} token）`。
    CompactDoneDetailed = {
        zh: "✔ 上下文已压缩（{} → {} token，保留 {} 条消息，耗时 {} token）\n",
        en: "✔ context compacted ({} → {} tokens, {} messages kept, cost {} tokens)\n",
        ja: "✔ コンテキストを圧縮しました（{} → {} token、{} 件のメッセージを保持、{} token 消費）\n"
    },

    // ──────────────────── 启动期错误体（T4；`crates/cli/src/main.rs`） ────────────────────
    /// `models.json` 加载失败（`{}` = `ProviderError::message(lang)` 的结果）。
    ErrModelsLoadFailed = {
        zh: "models.json 加载失败：{}（先运行 soxbot --init）",
        en: "failed to load models.json: {} (run soxbot --init first)",
        ja: "models.json の読み込みに失敗：{}（先に soxbot --init を実行してください）"
    },
    /// MCP 池构造失败（`{}` = `McpError::message(lang)` 的结果）。
    ErrMcpConnectFailed = {
        zh: "MCP 连接失败：{}",
        en: "MCP connection failed: {}",
        ja: "MCP 接続に失敗：{}"
    },
    /// keychain：条目不存在（delete/显式 get 语义面）。
    KcErrNotFound = {
        zh: "keychain 条目不存在",
        en: "keychain entry does not exist",
        ja: "keychain のエントリが存在しません"
    },
    /// keychain：操作失败前缀（`Display` 与独立消费点用）。
    KcErrPrefix = {
        zh: "keychain 操作失败（fail-loud）：{}",
        en: "keychain operation failed (fail-loud): {}",
        ja: "keychain 操作に失敗（fail-loud）：{}"
    },
    /// keychain：`security` CLI 启动失败。
    KcErrSpawn = {
        zh: "security CLI 启动失败：{}",
        en: "failed to start the security CLI: {}",
        ja: "security CLI の起動に失敗：{}"
    },
    /// keychain：`security <子命令>` 非零退出（子命令名 + 退出码 + stderr 摘要，原样）。
    KcErrCommand = {
        zh: "{} 退出码 {}：{}",
        en: "{} exited with code {}: {}",
        ja: "{} がコード {} で終了：{}"
    },
    /// keychain：`security` 被信号终止（无退出码）。
    KcErrSignaled = {
        zh: "security 被信号终止",
        en: "the security CLI was terminated by a signal",
        ja: "security がシグナルで終了しました"
    },
    /// keychain：值域白名单违规（F4）。
    KcErrValuePrefix = {
        zh: "keychain 值域违规（F4）：{}",
        en: "keychain value-domain violation (F4): {}",
        ja: "keychain 値域違反（F4）：{}"
    },
    /// keychain：值域白名单的具体规则（`{}` = 字段名 service/account，标识符不翻译）。
    KcErrCharset = {
        zh: "{} 含非法字符或超长（限 [A-Za-z0-9._-]{{1,128}}）",
        en: "{} contains illegal characters or is too long (allowed: [A-Za-z0-9._-]{{1,128}})",
        ja: "{} に不正な文字が含まれるか長すぎます（[A-Za-z0-9._-]{{1,128}} のみ）"
    },
    /// keychain：密码为空。
    KcErrEmptyPassword = {
        zh: "password 不能为空",
        en: "password must not be empty",
        ja: "password を空にできません"
    },
    /// keychain：密码以 `-` 开头（`security` CLI 的位置参数歧义）。
    KcErrLeadingDash = {
        zh: "password 不得以 '-' 开头（security CLI 限制）",
        en: "password must not start with '-' (security CLI limitation)",
        ja: "password を '-' で始めることはできません（security CLI の制限）"
    },

    // ── #169 T4-B：pi 迁移警告（`{}` = provider 名，原样；`#91 裁定` 是 Issue 号不译） ──
    /// pi 迁移：`providers` 为空。
    PiWarnProvidersEmpty = {
        zh: "pi models.json providers 为空——生成空 providers（doctor 将报 ✘）",
        en: "pi models.json providers is empty — generating empty providers (doctor will report ✘)",
        ja: "pi models.json の providers が空です——空の providers を生成します（doctor は ✘ を報告します）"
    },
    /// pi 迁移：apiKey 非 `$ENV` 引用 ⇒ 跳过（不搬密钥）。
    PiWarnApiKeySkipped = {
        zh: "provider {}：apiKey 非 $ENV 引用——跳过（不搬密钥）",
        en: "provider {}: apiKey is not an $ENV reference — skipped (keys are not migrated)",
        ja: "provider {}：apiKey が $ENV 参照ではありません——スキップします（鍵は移行しません）"
    },
    /// pi 迁移：baseUrl 剥 `/v1` 尾。
    PiWarnBaseUrlStripped = {
        zh: "provider {}：baseUrl 剥 /v1 尾（#91 裁定）",
        en: "provider {}: baseUrl has its /v1 suffix stripped (#91 decision)",
        ja: "provider {}：baseUrl の /v1 末尾を削除しました（#91 の裁定）"
    },
    /// pi 迁移：pi 专有段（compat/input）已丢弃。
    PiWarnCompatDropped = {
        zh: "provider {}：pi 专有段（compat/input）已丢弃",
        en: "provider {}: pi-specific sections (compat/input) dropped",
        ja: "provider {}：pi 固有セクション（compat/input）を破棄しました"
    },

    // ── #169 T4-B：config 未知顶层键告警（`{}` = 键名，原样） ──
    /// config 未知顶层键——容忍不拒启（前向兼容，仅告警）。
    CfgWarnUnknownKey = {
        zh: "未知顶层键「{}」——已忽略（前向兼容，仅告警）",
        en: "unknown top-level key \"{}\" — ignored (forward compatible, warning only)",
        ja: "未知のトップレベルキー「{}」——無視しました（前方互換・警告のみ）"
    },

    /// 警告行的**统一前缀**（`{}` = 已渲染的警告正文）。
    ///
    /// ★ 为什么要单独成键：CLI 消费点是 `eprintln!("警告：{w}")` —— 前缀紧贴正文，
    ///   只翻正文不翻前缀就是「英文正文 + 中文前缀」的半翻译（§23.2）。
    ///   前缀与正文必须**同键同源**取词。
    WarnPrefix = {
        zh: "警告：{}",
        en: "warning: {}",
        ja: "注意：{}"
    },

    // ── #169 T4-C：流中断/重试原因（`{}` = `ProviderError::message(lang)` 渲染结果） ──
    /// 流中断重试行（正文已在流式区，此行告诉用户这段是中断的半截）。
    TuiStreamInterrupted = {
        zh: "⚠ [流中断，正在重试…] {}",
        en: "⚠ [stream interrupted, retrying…] {}",
        ja: "⚠ [ストリーム中断、再試行中…] {}"
    },
    /// 第 N 次重试行（禁止静默重试，AC-6）。
    TuiRetrying = {
        zh: "⟳ 第 {} 次重试：{}",
        en: "⟳ retry attempt {}: {}",
        ja: "⟳ {} 回目の再試行：{}"
    },

    // ══════════════ 工具错误链（T4-E）—— `ToolError` 消息表 ══════════════
    // 判例同 `ProviderError` / `McpError` / `RuntimeError`（台账 §23.1 / §23.2）：
    // * 载荷（路径 / 键名 / 数字 / 底层 io·serde·HTTP reason / 外来错误体）**原样不译**；
    // * 只有模板按语言取词；
    // * **整句一键**：两段拼接（前缀键 + 原因键）会让调用点重新拼串 ⇒ 回到半翻译形态。
    //
    // ★ 变量名统一为 `TeMsgNN`：`ToolError` 的 75 个去重模板由源码机械导出（不是手抄），
    //   按 zh 面逐字节与迁移前一致（AC-10）。改名会同时改 `tool_error_kind` 的 `key()`。

    /// `ToolError` 消息（`TeMsg00`）。
    TeMsg00 = {
        zh: "{} 参数不合法：{}；期望形状：{}",
        en: "invalid arguments for {}: {}; expected shape: {}",
        ja: "{} の引数が不正です：{}；期待する形：{}"
    },
    /// `ToolError` 消息（`TeMsg01`）。
    TeMsg01 = {
        zh: "{}（读取自 {}）",
        en: "{} (read from {})",
        ja: "{}（{} から読み込み）"
    },
    /// `ToolError` 消息（`TeMsg02`）。
    TeMsg02 = {
        zh: "{} 是目录——读取请用具体文件；列目录请用 fs_list",
        en: "{} is a directory — read a specific file; use fs_list to list a directory",
        ja: "{} はディレクトリです——読み取りは具体的なファイルを指定し、一覧は fs_list を使ってください"
    },
    /// `ToolError` 消息（`TeMsg03`）。
    TeMsg03 = {
        zh: "文件不存在：{}（相对 workspace：{}）",
        en: "file not found: {} (relative to workspace: {})",
        ja: "ファイルが存在しません：{}（workspace 相対：{}）"
    },
    /// `ToolError` 消息（`TeMsg04`）。
    TeMsg04 = {
        zh: "读取失败（{}）：{}",
        en: "read failed ({}): {}",
        ja: "読み込みに失敗（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg05`）。
    TeMsg05 = {
        zh: "文件不是合法 UTF-8：{}（M1a 工具只处理文本）",
        en: "file is not valid UTF-8: {} (M1a tools only handle text)",
        ja: "ファイルが有効な UTF-8 ではありません：{}（M1a ツールはテキストのみ扱います）"
    },
    /// `ToolError` 消息（`TeMsg06`）。
    TeMsg06 = {
        zh: "创建父目录失败（{}）：{}",
        en: "create parent directory failed ({}): {}",
        ja: "親ディレクトリの作成に失敗（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg07`）。
    TeMsg07 = {
        zh: "写入失败（{}）：{}",
        en: "write failed ({}): {}",
        ja: "書き込みに失敗（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg08`）。
    TeMsg08 = {
        zh: "old_text 不能为空（避免误替换全文）",
        en: "old_text must not be empty (avoid replacing the whole file by accident)",
        ja: "old_text は空にできません（全文の誤置換を避けるため）"
    },
    /// `ToolError` 消息（`TeMsg09`）。
    TeMsg09 = {
        zh: "文件不存在：{}",
        en: "file not found: {}",
        ja: "ファイルが存在しません：{}"
    },
    /// `ToolError` 消息（`TeMsg10`）。
    TeMsg10 = {
        zh: "old_text 在 {} 中无匹配——请先 fs_read 确认精确文本（含缩进/换行）",
        en: "old_text has no match in {} — use fs_read first to confirm the exact text (including indentation/newlines)",
        ja: "old_text は {} 内に見つかりません——先に fs_read で正確なテキスト（インデント・改行を含む）を確認してください"
    },
    /// `ToolError` 消息（`TeMsg11`）。
    TeMsg11 = {
        zh: "回写失败（{}）：{}",
        en: "write-back failed ({}): {}",
        ja: "書き戻しに失敗（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg12`）。
    TeMsg12 = {
        zh: "old_text 在 {} 中匹配 {} 处——要求唯一匹配，请扩大上下文使其唯一",
        en: "old_text matches {} places in {} — a unique match is required; widen the context to make it unique",
        ja: "old_text が {} 内で {} 箇所に一致——一意な一致が必要です。文脈を広げて一意にしてください"
    },
    /// `ToolError` 消息（`TeMsg13`）。
    TeMsg13 = {
        zh: "目录不存在：{}",
        en: "directory not found: {}",
        ja: "ディレクトリが存在しません：{}"
    },
    /// `ToolError` 消息（`TeMsg14`）。
    TeMsg14 = {
        zh: "列目录失败（{}）：{}",
        en: "list directory failed ({}): {}",
        ja: "ディレクトリ一覧の取得に失敗（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg15`）。
    TeMsg15 = {
        zh: "读取条目类型失败（{}）：{}",
        en: "read entry type failed ({}): {}",
        ja: "エントリ種別の取得に失敗（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg16`）。
    TeMsg16 = {
        zh: "edits 不能为空（单文件单处改动请用 fs_edit）",
        en: "edits must not be empty (use fs_edit for a single change in one file)",
        ja: "edits は空にできません（単一ファイルの単一変更は fs_edit を使用）"
    },
    /// `ToolError` 消息（`TeMsg17`）。
    TeMsg17 = {
        zh: "edits 过多（{} > {}）",
        en: "too many edits ({} > {})",
        ja: "edits が多すぎます（{} > {}）"
    },
    /// `ToolError` 消息（`TeMsg18`）。
    TeMsg18 = {
        zh: "edits[{}] 的 old_text 不能为空",
        en: "edits[{}] has an empty old_text",
        ja: "edits[{}] の old_text は空にできません"
    },
    /// `ToolError` 消息（`TeMsg19`）。
    TeMsg19 = {
        zh: "文件不是合法 UTF-8：{}",
        en: "file is not valid UTF-8: {}",
        ja: "ファイルが有効な UTF-8 ではありません：{}"
    },
    /// `ToolError` 消息（`TeMsg20`）。
    TeMsg20 = {
        zh: "edits[{}] old_text 在 {} 中无匹配——请先 fs_read 确认精确文本（含缩进/换行）",
        en: "edits[{}] old_text has no match in {} — use fs_read first to confirm the exact text (including indentation/newlines)",
        ja: "edits[{}] の old_text は {} 内に見つかりません——先に fs_read で正確なテキスト（インデント・改行を含む）を確認してください"
    },
    /// `ToolError` 消息（`TeMsg21`）。
    TeMsg21 = {
        zh: "edits[{}] old_text 在 {} 中匹配多处——请加长上下文使其唯一",
        en: "edits[{}] old_text matches multiple places in {} — lengthen the context to make it unique",
        ja: "edits[{}] の old_text が {} 内の複数箇所に一致——文脈を長くして一意にしてください"
    },
    /// `ToolError` 消息（`TeMsg22`）。
    TeMsg22 = {
        zh: "{} 的多个 hunk 位置重叠——请合并为一个 hunk",
        en: "multiple hunks of {} overlap — merge them into one hunk",
        ja: "{} の複数 hunk の位置が重複しています——1 つの hunk にまとめてください"
    },
    /// `ToolError` 消息（`TeMsg23`）。
    TeMsg23 = {
        zh: "落盘失败（{}）：{}——已回滚 {} 个已写文件",
        en: "commit to disk failed ({}): {} — rolled back {} written file(s)",
        ja: "ディスクへの書き込みに失敗（{}）：{}——書き込み済み {} ファイルをロールバックしました"
    },
    /// `ToolError` 消息（`TeMsg24`）。
    TeMsg24 = {
        zh: "command 不能为空",
        en: "command must not be empty",
        ja: "command は空にできません"
    },
    /// `ToolError` 消息（`TeMsg25`）。
    TeMsg25 = {
        zh: "bash 执行被审批拒绝：{}",
        en: "bash execution denied by approval: {}",
        ja: "bash の実行が承認で拒否されました：{}"
    },
    /// `ToolError` 消息（`TeMsg26`）。
    TeMsg26 = {
        zh: "无法启动 sh（cwd={}）：{}",
        en: "cannot start sh (cwd={}): {}",
        ja: "sh を起動できません（cwd={}）：{}"
    },
    /// `ToolError` 消息（`TeMsg27`）。
    TeMsg27 = {
        zh: "bash 等待失败：{}",
        en: "bash wait failed: {}",
        ja: "bash の待機に失敗：{}"
    },
    /// `ToolError` 消息（`TeMsg28`）。
    TeMsg28 = {
        zh: "{}bash 被信号 {} 终止\n--- stdout ---\n{}--- stderr ---\n{}",
        en: "{}bash terminated by signal {}\n--- stdout ---\n{}--- stderr ---\n{}",
        ja: "{}bash がシグナル {} で終了しました\n--- stdout ---\n{}--- stderr ---\n{}"
    },
    /// `ToolError` 消息（`TeMsg29`）。
    TeMsg29 = {
        zh: "bash_bg 执行被审批拒绝：{}",
        en: "bash_bg execution denied by approval: {}",
        ja: "bash_bg の実行が承認で拒否されました：{}"
    },
    /// `ToolError` 消息（`TeMsg30`）。
    TeMsg30 = {
        zh: "bash_bg 工具需要 BgTaskRegistry（运行时未配置）",
        en: "bash_bg requires a BgTaskRegistry (not configured at runtime)",
        ja: "bash_bg には BgTaskRegistry が必要です（実行時に未設定）"
    },
    /// `ToolError` 消息（`TeMsg31`）。
    TeMsg31 = {
        zh: "角色未授权工具：{}（被 tools_allow/tools_deny 拦截）——请换方案或调整角色策略",
        en: "tool not authorized for role: {} (blocked by tools_allow/tools_deny) — choose another approach or adjust the role policy",
        ja: "ロールに未許可のツール：{}（tools_allow/tools_deny により遮断）——別の方法にするかロールポリシーを調整してください"
    },
    /// `ToolError` 消息（`TeMsg32`）。
    TeMsg32 = {
        zh: "未知工具：{}——可用工具：{}",
        en: "unknown tool: {} — available tools: {}",
        ja: "不明なツール：{}——利用可能なツール：{}"
    },
    /// `ToolError` 消息（`TeMsg33`）。
    TeMsg33 = {
        zh: "MCP 未桥接（未提供 --mcp）：{}",
        en: "MCP not bridged (no --mcp given): {}",
        ja: "MCP がブリッジされていません（--mcp 未指定）：{}"
    },
    /// `ToolError` 消息（`TeMsg34`）。
    TeMsg34 = {
        zh: "未注册 MCP 工具：{}",
        en: "unregistered MCP tool: {}",
        ja: "未登録の MCP ツール：{}"
    },
    /// `ToolError` 消息（`TeMsg35`）。
    TeMsg35 = {
        zh: "正则非法：{}",
        en: "invalid regex: {}",
        ja: "正規表現が不正です：{}"
    },
    /// `ToolError` 消息（`TeMsg36`）。
    TeMsg36 = {
        zh: "遍历失败（{}）：{}",
        en: "walk failed ({}): {}",
        ja: "走査に失敗（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg37`）。
    TeMsg37 = {
        zh: "pattern 不能为空",
        en: "pattern must not be empty",
        ja: "pattern は空にできません"
    },
    /// `ToolError` 消息（`TeMsg38`）。
    TeMsg38 = {
        zh: "find 的 pattern 匹配文件名（不含 /），如 `*.rs`、`mod_?`",
        en: "find pattern matches file names (no /), e.g. `*.rs`, `mod_?`",
        ja: "find の pattern はファイル名に一致します（/ を含みません）。例：`*.rs`、`mod_?`"
    },
    /// `ToolError` 消息（`TeMsg39`）。
    TeMsg39 = {
        zh: "glob 的 path 必须是目录（模式相对它匹配）",
        en: "glob path must be a directory (patterns match relative to it)",
        ja: "glob の path はディレクトリである必要があります（パターンはそれを基準に一致）"
    },
    /// `ToolError` 消息（`TeMsg40`）。
    TeMsg40 = {
        zh: "git 子命令「{}」未授权（只读白名单：{}）——写操作请走 bash + 审批",
        en: "git subcommand \"{}\" is not authorized (read-only allowlist: {}) — use bash + approval for write operations",
        ja: "git サブコマンド「{}」は未許可です（読み取り専用ホワイトリスト：{}）——書き込み操作は bash + 承認を使用してください"
    },
    /// `ToolError` 消息（`TeMsg41`）。
    TeMsg41 = {
        zh: "git 参数过多（{} > {}）",
        en: "too many git arguments ({} > {})",
        ja: "git 引数が多すぎます（{} > {}）"
    },
    /// `ToolError` 消息（`TeMsg42`）。
    TeMsg42 = {
        zh: "`-n` 需要紧随一个数字（条数）",
        en: "`-n` must be followed by a number (count)",
        ja: "`-n` の直後に数値（件数）が必要です"
    },
    /// `ToolError` 消息（`TeMsg43`）。
    TeMsg43 = {
        zh: "`-n` 的值必须是非负整数，得到「{}」",
        en: "`-n` value must be a non-negative integer, got \"{}\"",
        ja: "`-n` の値は非負整数である必要があります（実際：「{}」）"
    },
    /// `ToolError` 消息（`TeMsg44`）。
    TeMsg44 = {
        zh: "git {} 未授权开关「{}」（允许：{}）",
        en: "git {} does not allow flag \"{}\" (allowed: {})",
        ja: "git {} ではオプション「{}」は未許可です（許可：{}）"
    },
    /// `ToolError` 消息（`TeMsg45`）。
    TeMsg45 = {
        zh: "git {} 不接受位置参数「{}」（branch 只支持列举，写操作走 bash + 审批）",
        en: "git {} does not accept positional argument \"{}\" (branch only lists; write operations go through bash + approval)",
        ja: "git {} は位置引数「{}」を受け付けません（branch は一覧のみ。書き込みは bash + 承認）"
    },
    /// `ToolError` 消息（`TeMsg46`）。
    TeMsg46 = {
        zh: "非 git 仓库（{}）：{}",
        en: "not a git repository ({}): {}",
        ja: "git リポジトリではありません（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg47`）。
    TeMsg47 = {
        zh: "git {} 失败：{}",
        en: "git {} failed: {}",
        ja: "git {} が失敗しました：{}"
    },
    /// `ToolError` 消息（`TeMsg48`）。
    TeMsg48 = {
        zh: "git 起始路径不是目录：{}",
        en: "git start path is not a directory: {}",
        ja: "git の開始パスがディレクトリではありません：{}"
    },
    /// `ToolError` 消息（`TeMsg49`）。
    TeMsg49 = {
        zh: "执行 git 失败（{}）：{}",
        en: "running git failed ({}): {}",
        ja: "git の実行に失敗（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg50`）。
    TeMsg50 = {
        zh: "缺少参数 id（要读取的技能 id，见系统提示 <available_skills> 的 location）",
        en: "missing parameter id (the skill id to read; see the location under <available_skills> in the system prompt)",
        ja: "パラメータ id がありません（読み取るスキル ID。システムプロンプトの <available_skills> 内の location を参照）"
    },
    /// `ToolError` 消息（`TeMsg51`）。
    TeMsg51 = {
        zh: "技能库未接线到执行层（skill 工具不可用）——请据系统提示的清单判断，不要声称已按技能执行",
        en: "skill library is not wired to the execution layer (skill tool unavailable) — judge from the list in the system prompt and do not claim the skill was executed",
        ja: "スキルライブラリが実行層に接続されていません（skill ツールは利用不可）——システムプロンプトの一覧から判断し、スキルを実行したと主張しないでください"
    },
    /// `ToolError` 消息（`TeMsg52`）。
    TeMsg52 = {
        zh: "无此技能：{}——可用 id：{}",
        en: "no such skill: {} — available ids: {}",
        ja: "そのスキルはありません：{}——利用可能な id：{}"
    },
    /// `ToolError` 消息（`TeMsg53`）。
    TeMsg53 = {
        zh: "URL 非法（fail-closed）：{}",
        en: "invalid URL (fail-closed): {}",
        ja: "URL が不正です（fail-closed）：{}"
    },
    /// `ToolError` 消息（`TeMsg54`）。
    TeMsg54 = {
        zh: "URL 非法：仅允许 http/https",
        en: "invalid URL: only http/https are allowed",
        ja: "URL が不正です：http/https のみ許可"
    },
    /// `ToolError` 消息（`TeMsg55`）。
    TeMsg55 = {
        zh: "net 工具未启用（config net.enabled）——不注册不执行（fail-closed）",
        en: "net tools are not enabled (config net.enabled) — not registered, not executed (fail-closed)",
        ja: "net ツールが無効です（config net.enabled）——登録も実行もしません（fail-closed）"
    },
    /// `ToolError` 消息（`TeMsg56`）。
    TeMsg56 = {
        zh: "url 不能为空",
        en: "url must not be empty",
        ja: "url は空にできません"
    },
    /// `ToolError` 消息（`TeMsg57`）。
    TeMsg57 = {
        zh: "域名被策略拒绝：{}（denyDomains）",
        en: "domain denied by policy: {} (denyDomains)",
        ja: "ドメインがポリシーで拒否されました：{}（denyDomains）"
    },
    /// `ToolError` 消息（`TeMsg58`）。
    TeMsg58 = {
        zh: "网络外发被审批拒绝：{}",
        en: "network egress denied by approval: {}",
        ja: "ネットワーク送信が承認で拒否されました：{}"
    },
    /// `ToolError` 消息（`TeMsg59`）。
    TeMsg59 = {
        zh: "请求失败（重试 {} 次后降级，AC-7）：{}",
        en: "request failed (degraded after {} retries, AC-7): {}",
        ja: "リクエスト失敗（{} 回再試行後に縮退、AC-7）：{}"
    },
    /// `ToolError` 消息（`TeMsg60`）。
    TeMsg60 = {
        zh: "HTTP 状态异常：{}（{}）",
        en: "unexpected HTTP status: {} ({})",
        ja: "HTTP ステータス異常：{}（{}）"
    },
    /// `ToolError` 消息（`TeMsg61`）。
    TeMsg61 = {
        zh: "响应体读取失败：{}",
        en: "read response body failed: {}",
        ja: "レスポンス本文の読み取りに失敗：{}"
    },
    /// `ToolError` 消息（`TeMsg62`）。
    TeMsg62 = {
        zh: "响应体超上限：{} > {} 字节（maxBodyBytes）",
        en: "response body over limit: {} > {} bytes (maxBodyBytes)",
        ja: "レスポンス本文が上限超過：{} > {} バイト（maxBodyBytes）"
    },
    /// `ToolError` 消息（`TeMsg63`）。
    TeMsg63 = {
        zh: "未知检索 provider：{}（可用：ddg searxng）",
        en: "unknown search provider: {} (available: ddg searxng)",
        ja: "不明な検索 provider：{}（利用可能：ddg searxng）"
    },
    /// `ToolError` 消息（`TeMsg64`）。
    TeMsg64 = {
        zh: "provider=searxng 需要 net.search.baseUrl（实例地址，如 https://searx.example）",
        en: "provider=searxng needs net.search.baseUrl (instance address, e.g. https://searx.example)",
        ja: "provider=searxng には net.search.baseUrl が必要です（インスタンスのアドレス、例：https://searx.example）"
    },
    /// `ToolError` 消息（`TeMsg65`）。
    TeMsg65 = {
        zh: "searxng 响应非 JSON（{}）——实例可能未开启 format=json",
        en: "searxng response is not JSON ({}) — the instance may not have format=json enabled",
        ja: "searxng のレスポンスが JSON ではありません（{}）——インスタンスで format=json が有効でない可能性があります"
    },
    /// `ToolError` 消息（`TeMsg66`）。
    TeMsg66 = {
        zh: "query 不能为空",
        en: "query must not be empty",
        ja: "query は空にできません"
    },
    /// `ToolError` 消息（`TeMsg67`）。
    TeMsg67 = {
        zh: "web 检索无结果（provider={} 解析 0 条——降级语义，AC-7）",
        en: "web search returned no results (provider={} parsed 0 entries — degradation semantics, AC-7)",
        ja: "web 検索で結果なし（provider={} は 0 件——縮退の意味論、AC-7）"
    },
    /// `ToolError` 消息（`TeMsg68`）。
    TeMsg68 = {
        zh: "workspace 根目录无法解析（{}）：{}",
        en: "cannot resolve workspace root ({}): {}",
        ja: "workspace ルートを解決できません（{}）：{}"
    },
    /// `ToolError` 消息（`TeMsg69`）。
    TeMsg69 = {
        zh: "workspace 根目录必须是目录：{}（当前不是）",
        en: "workspace root must be a directory: {} (currently not)",
        ja: "workspace ルートはディレクトリである必要があります：{}（現在は違います）"
    },
    /// `ToolError` 消息（`TeMsg70`）。
    TeMsg70 = {
        zh: "路径越界：{} 不在 workspace（{}）内——fs/search 受路径沙箱约束，请改用 workspace 内路径；如需 workspace 外操作只能走 bash（需审批，且 bash 不受沙箱约束）",
        en: "path outside workspace: {} is not inside the workspace ({}). fs/search are constrained by the path sandbox — use a path inside the workspace. Operations outside the workspace are only possible via bash (requires approval; bash is not sandboxed)",
        ja: "パスが範囲外：{} は workspace（{}）内にありません。fs/search はパスサンドボックスの制約を受けます——workspace 内のパスを使用してください。workspace 外の操作は bash のみ可能です（承認が必要で、bash はサンドボックスの制約を受けません）"
    },
    /// `ToolError` 消息（`TeMsg71`）。
    TeMsg71 = {
        zh: "路径越界：{} 的 `..` 越过 workspace 根（{}）",
        en: "path outside workspace: `..` in {} escapes the workspace root ({})",
        ja: "パスが範囲外：{} の `..` が workspace ルート（{}）を越えています"
    },
    /// `ToolError` 消息（`TeMsg72`）。
    TeMsg72 = {
        zh: "路径无法解析（连根都不可达）：{}",
        en: "cannot resolve path (not even the root is reachable): {}",
        ja: "パスを解決できません（ルートにも到達できません）：{}"
    },
    /// `ToolError` 消息（`TeMsg73`）。
    TeMsg73 = {
        zh: "路径越界：请改用 workspace 内路径",
        en: "path outside workspace: use a path inside the workspace",
        ja: "パスが範囲外です：workspace 内のパスを使用してください"
    },
    /// `ToolError` 消息（`TeMsg74`）。
    TeMsg74 = {
        zh: "拒绝",
        en: "denied",
        ja: "拒否"
    },
    /// 外来错误体透传（**唯一逃逸口**：正文原样，三面同形是设计而非漏译）。
    ///
    /// 见 `ToolErrorKind::Foreign` 与 `ForeignMessage` 的边界说明：进这里的字符串
    /// 必须是**他方 reason** 或**已入表模板的渲染结果**，本仓不再拼中文。
    TeMsgForeign = { zh: "{}", en: "{}", ja: "{}" },
    /// 后台任务启动失败（`bg_registry` 的唯一中文构造点；载荷 = 底层 reason）。
    TeMsgBgSpawnFailed = {
        zh: "后台任务启动失败：{}",
        en: "failed to start background task: {}",
        ja: "バックグラウンドタスクの起動に失敗：{}"
    },
    /// `timeout?` 参数超过上限时的收紧提示（前缀，末尾带换行）。
    TeMsgTimeoutCapped = {
        zh: "（timeout 参数 {}s 超过上限，已收紧为 {}s）\n",
        en: "(timeout {}s exceeds the maximum; clamped to {}s)\n",
        ja: "（timeout 引数 {}s は上限を超えています。{}s に切り詰めました）\n"
    },
    /// `bash` 被取消。
    TeMsgBashCancelled = { zh: "bash 已被取消", en: "bash was cancelled", ja: "bash はキャンセルされました" },
    /// `bash` 超时被终止（`reason` 段；外层还有已运行时长与整组终止说明）。
    TeMsgBashTimedOut = {
        zh: "bash 超时被终止（>{}s）",
        en: "bash terminated on timeout (>{}s)",
        ja: "bash がタイムアウトで終了しました（>{}s）"
    },
    /// 整组终止 + 已运行时长（`{}` = reason，`{}` = 已运行秒数如 `1.5`）。
    ///
    /// ★ 秒数必须由调用方格式化后传入（**不能在模板里写 `{:.1}`**）：`arity()` 只统计
    ///   裸 `{}`，带格式说明的占位符会漏算 ⇒ 渲染 assert 失败。
    TeMsgBashAbortSummary = {
        zh: "{}（已运行 {}s，**已整组终止**）：请拆小命令或改用 bash_bg 后台执行",
        en: "{} (ran for {}s, **process group terminated**): split the command or use bash_bg",
        ja: "{}（{}s 実行、**プロセスグループごと終了**）：コマンドを分割するか bash_bg を使用してください"
    },
    // ══════════════ bash 审批面（T5-A）—— `approval.rs` 硬编码收回文案表 ══════════════
    // ★ 语种策略：本组**全部固定 `Lang::Zh`**（`approval.rs` 的消费面是交付契约第 3 项 /
    //   报告 / 提示，属机器可读面或已冻结面，见台账 §32）。
    //   收回文案表的目的不是「让用户看到英文」，而是**消除散落硬编码 + 语种策略单一真源**：
    //   策略（恒 zh）在此一处声明，不再散在 16 个 `to_string()` 里。
    // ★ zh 面文案**逐字节取自迁移前的编译器实际求值结果**（golden），非手工誊写：
    //   含 `\` 续行的两处（104/121）已按 Rust 续行语义折叠，第 86 行的 21 个连续空格原样保留。

    /// trait 默认 `approve_net`：网络外发默认拒绝。
    ApprNetDefaultDeny = {
        zh: "网络外发默认拒绝（fail-closed）：当前闸门未显式放行 net 工具",
        en: "network egress denied by default (fail-closed): the current gate does not explicitly allow net tools",
        ja: "ネットワーク外部送信は既定で拒否（fail-closed）：現在のゲートは net ツールを明示的に許可していません"
    },
    /// auto 策略 + 越界写：越界写提示（留痕见 `LedgerGate`）。
    ApprAutoOutOfScopeHint = {
        zh: "提示：越界写命令在 auto 策略下自动放行（已留痕）",
        en: "note: out-of-scope write commands are auto-allowed under the auto policy (logged)",
        ja: "注意：スコープ外の書き込みコマンドは auto ポリシーで自動許可されます（記録済み）"
    },
    /// deny-readonly 无评估上下文：fail-closed 全拒。
    ApprDenyReadonlyNoAssessment = {
        zh: "deny-readonly 策略：无法评估读写类（fail-closed）。                     请改用 fs/search 工具完成目标，或换方案",
        en: "deny-readonly policy: cannot assess read/write class (fail-closed).                     Use fs/search tools instead, or change the approach",
        ja: "deny-readonly ポリシー：読み書き種別を評価できません（fail-closed）。                     fs/search ツールで目的を達成するか、別の方法に変更してください"
    },
    /// 写类判定名：越界写。
    ApprWriteClassOutOfScope = { zh: "越界写", en: "out-of-scope write", ja: "スコープ外の書き込み" },
    /// 写类判定名：写类。
    ApprWriteClassWrite = { zh: "写类", en: "write", ja: "書き込み" },
    /// deny-readonly 拒绝（`{}` = 写类判定名）。
    ApprDenyReadonlyDenied = {
        zh: "deny-readonly 策略：{}命令被拒绝。请改用 fs/search 工具完成目标，或换方案；本次拒绝将进入交付契约第 3 项",
        en: "deny-readonly policy: the {} command was denied. Use fs/search tools instead, or change the approach; this denial is recorded in delivery contract item 3",
        ja: "deny-readonly ポリシー：{} コマンドが拒否されました。fs/search ツールで目的を達成するか、別の方法に変更してください。この拒否は納品契約の第 3 項に記録されます"
    },
    /// 非交互模式且未开 `-a`：bash 被默认策略拒绝。
    ApprNonInteractiveDenyBash = {
        zh: "当前以非交互模式运行且未开启 -a：bash 需人工审批，已被默认策略拒绝。请改用 fs/search 工具完成目标，或换方案；本次拒绝将进入交付契约第 3 项（未完成/风险）",
        en: "running non-interactively without -a: bash requires human approval and was denied by the default policy. Use fs/search tools instead, or change the approach; this denial is recorded in delivery contract item 3 (incomplete/risk)",
        ja: "非対話モードで -a 未指定のため実行中：bash は人手の承認が必要で、既定ポリシーにより拒否されました。fs/search ツールで目的を達成するか、別の方法に変更してください。この拒否は納品契約の第 3 項（未完了／リスク）に記録されます"
    },
    /// 用户在审批提示中拒绝了该命令。
    ApprUserDeniedBash = {
        zh: "用户在审批提示中拒绝了该命令（换方案或明确上报）",
        en: "the user denied this command at the approval prompt (change approach or report explicitly)",
        ja: "ユーザーが承認プロンプトでこのコマンドを拒否しました（方法を変えるか明示的に報告してください）"
    },
    /// 用户在审批提示中拒绝了该网络外发。
    ApprUserDeniedNet = {
        zh: "用户在审批提示中拒绝了该网络外发（换方案或明确上报）",
        en: "the user denied this network egress at the approval prompt (change approach or report explicitly)",
        ja: "ユーザーが承認プロンプトでこのネットワーク外部送信を拒否しました（方法を変えるか明示的に報告してください）"
    },
    /// 越界写在提示前加标注（`{}` = 原命令）。
    ApprOutOfScopeAnnotated = { zh: "[越界写] {}", en: "[out-of-scope write] {}", ja: "[スコープ外の書き込み] {}" },
    /// 越界写放行留痕（`{}` = 原命令）。
    ApprOutOfScopeAllowedNote = {
        zh: "越界写已放行并留痕：{}",
        en: "out-of-scope write allowed and logged: {}",
        ja: "スコープ外の書き込みを許可し記録しました：{}"
    },
    /// 审批模式名：交互模式。
    ApprModeInteractive = { zh: "交互模式（bash 内联审批）", en: "interactive (inline bash approval)", ja: "対話モード（bash インライン承認）" },
    /// 审批模式名：auto（缺省）。
    ApprModeAutoApprove = {
        zh: "bash 自动允许（缺省，对齐 pi；-a 显式同义）",
        en: "bash auto-allowed (default, aligned with pi; -a is the explicit synonym)",
        ja: "bash を自動許可（既定、pi に合わせる。-a は明示的な同義指定）"
    },
    /// 审批模式名：一律拒绝。
    ApprModeDenyBash = {
        zh: "bash 一律拒绝（--no-approve / --approval-policy deny）",
        en: "deny all bash (--no-approve / --approval-policy deny)",
        ja: "bash を一律拒否（--no-approve / --approval-policy deny）"
    },
    /// 审批模式名：只读（写类拒绝）。
    ApprModeDenyReadonly = {
        zh: "只读模式（写类拒绝；判定表 T3）",
        en: "read-only mode (writes denied; decision table T3)",
        ja: "読み取り専用モード（書き込みを拒否。判定表 T3）"
    },
    /// 交付契约第 3 项一行（`{}` = 命令，`{}` = 拒绝原因）。
    ApprContractLine = {
        zh: "bash 审批被拒：`{}`——{}",
        en: "bash approval denied: `{}` — {}",
        ja: "bash 承認が拒否されました：`{}`——{}"
    },

    /// 终止前已产生的输出段（标题行）。
    TeMsgBashAbortOutputHeader = {
        zh: "\n--- 终止前已产生的输出 ---\n--- stdout ---\n{}--- stderr ---\n{}",
        en: "\n--- output produced before termination ---\n--- stdout ---\n{}--- stderr ---\n{}",
        ja: "\n--- 終了前に生成された出力 ---\n--- stdout ---\n{}--- stderr ---\n{}"
    },

    // ══════════════ runtime 错误链（T4-D）—— `RuntimeError` 三块载荷 ══════════════
    // 判例同 `ProviderError` / `McpError`（台账 §23.1）：载荷是**原样 token**
    // （路径 / 底层 io·serde reason / 协议错误码名），**不译**；只有模板按语言取词。
    //
    // ★ 为什么整句一键：两级拼装（前缀键 + 原因键）会让调用点重新拼串 ⇒ 回到半翻译形态。

    // ── I/O 操作名（`RuntimeError::Io{op}`；与「失败」模板拼装） ──
    /// I/O 操作名：`读取 config.json`。
    RtIoOpReadConfigJson = { zh: "读取 config.json", en: "read config.json", ja: "config.json の読み取り" },
    /// I/O 操作名：`创建运行时目录`。
    RtIoOpCreateRuntimeDir = { zh: "创建运行时目录", en: "create runtime directory", ja: "ランタイムディレクトリの作成" },
    /// I/O 操作名：`创建日志目录`。
    RtIoOpCreateLogDir = { zh: "创建日志目录", en: "create log directory", ja: "ログディレクトリの作成" },
    /// I/O 操作名：`打开日志文件`。
    RtIoOpOpenLogFile = { zh: "打开日志文件", en: "open log file", ja: "ログファイルのオープン" },
    /// I/O 操作名：`写日志`。
    RtIoOpWriteLog = { zh: "写日志", en: "write log", ja: "ログの書き込み" },
    /// I/O 操作名：`日志锁中毒`。
    RtIoOpLogLockPoisoned = { zh: "日志锁中毒", en: "log lock poisoned", ja: "ログのロックがポイズン状態" },
    /// I/O 操作名：`读 socket`。
    RtIoOpReadSocket = { zh: "读 socket", en: "read socket", ja: "socket の読み取り" },
    /// I/O 操作名：`写 socket`。
    RtIoOpWriteSocket = { zh: "写 socket", en: "write socket", ja: "socket の書き込み" },
    /// I/O 操作名：`flush socket`。
    RtIoOpFlushSocket = { zh: "flush socket", en: "flush socket", ja: "socket のフラッシュ" },
    /// I/O 操作名：`绑定 Unix socket`。
    RtIoOpBindUnixSocket = { zh: "绑定 Unix socket", en: "bind Unix socket", ja: "Unix socket のバインド" },
    /// I/O 操作名：`accept`。
    RtIoOpAccept = { zh: "accept", en: "accept", ja: "accept" },
    /// I/O 操作名：`创建锁文件目录`。
    RtIoOpCreateLockDir = { zh: "创建锁文件目录", en: "create lock file directory", ja: "ロックファイルディレクトリの作成" },
    /// I/O 操作名：`打开锁文件`。
    RtIoOpOpenLockFile = { zh: "打开锁文件", en: "open lock file", ja: "ロックファイルのオープン" },
    /// I/O 操作名：`取得 flock`。
    RtIoOpAcquireFlock = { zh: "取得 flock", en: "acquire flock", ja: "flock の取得" },

    // ── config 解析/校验原因（`RuntimeError::Config{kind}`） ──
    RtCfgDirCreateFailed = {
        zh: "建 {} 失败：{}",
        en: "create {} failed: {}",
        ja: "{} の作成に失敗：{}"
    },
    RtCfgJsonParse = {
        zh: "解析失败：{}",
        en: "JSON parse failed: {}",
        ja: "解析に失敗：{}"
    },
    RtCfgReadPathFailed = {
        zh: "读 {} 失败：{}",
        en: "read {} failed: {}",
        ja: "{} の読み込みに失敗：{}"
    },
    RtCfgModelsJsonParse = {
        zh: "models.json 解析失败：{}",
        en: "models.json parse failed: {}",
        ja: "models.json の解析に失敗：{}"
    },
    RtCfgReadFileFailed = {
        zh: "读取 {} 失败：{}",
        en: "failed to read {}: {}",
        ja: "{} の読み取りに失敗：{}"
    },
    RtCfgUnknownTopKey = {
        zh: "顶层键「{}」不在 schema（合法顶层键：{}）",
        en: "top-level key \"{}\" not in schema (valid top-level keys: {})",
        ja: "トップレベルキー「{}」は schema にありません（有効なトップレベルキー：{}）"
    },
    RtCfgNetEnabledEnvInvalid = {
        zh: "SOXBOT_NET_ENABLED 取值非法：{}（应为 0/1）",
        en: "SOXBOT_NET_ENABLED has an invalid value: {} (expected 0/1)",
        ja: "SOXBOT_NET_ENABLED の値が不正：{}（0/1 である必要があります）"
    },
    RtCfgSchemaVersion = {
        zh: "schema_version 必须为 1（M1a），得到 {}",
        en: "schema_version must be 1 (M1a), got {}",
        ja: "schema_version は 1 である必要があります（M1a）：{}"
    },
    RtCfgDefaultProviderEmpty = {
        zh: "defaultProvider 不得为空",
        en: "defaultProvider must not be empty",
        ja: "defaultProvider を空にできません"
    },
    RtCfgDefaultModelEmpty = {
        zh: "defaultModel 不得为空",
        en: "defaultModel must not be empty",
        ja: "defaultModel を空にできません"
    },
    RtCfgMaxConcurrentRunsZero = {
        zh: "concurrency.max_concurrent_runs 必须 ≥ 1（0 会让所有 Run 永远排队）",
        en: "concurrency.max_concurrent_runs must be >= 1 (0 would queue every Run forever)",
        ja: "concurrency.max_concurrent_runs は 1 以上が必要（0 だとすべての Run が永久に待機します）"
    },
    RtCfgPerSessionMaxZero = {
        zh: "concurrency.per_session_max 必须 ≥ 1",
        en: "concurrency.per_session_max must be >= 1",
        ja: "concurrency.per_session_max は 1 以上が必要"
    },
    RtCfgPerSessionExceedsGlobal = {
        zh: "concurrency.per_session_max（{}）不得超过 max_concurrent_runs（{}）：单会话无法突破全局上限",
        en: "concurrency.per_session_max ({}) must not exceed max_concurrent_runs ({}): a single session cannot exceed the global cap",
        ja: "concurrency.per_session_max（{}）は max_concurrent_runs（{}）を超えられません：単一セッションは全体上限を超えられません"
    },
    RtCfgLangInvalid = {
        zh: "lang 取值非法：「{}」——支持 {}（其余语言请留空，由 locale 判定后回落 en）",
        en: "lang has an invalid value: \"{}\" — supported: {} (leave empty for other languages; falls back to en after locale detection)",
        ja: "lang の値が不正：「{}」——対応：{}（その他の言語は空欄にしてください。locale 判定後に en へフォールバックします）"
    },
    RtCfgNetTimeoutZero = {
        zh: "net.timeoutSecs 必须 ≥ 1（0 会让每次 fetch 立即超时）",
        en: "net.timeoutSecs must be >= 1 (0 makes every fetch time out immediately)",
        ja: "net.timeoutSecs は 1 以上が必要（0 だと毎回の fetch が即座にタイムアウトします）"
    },
    RtCfgNetMaxRetries = {
        zh: "net.maxRetries 必须 ≤ 2（S4 §4.2 上限），得到 {}",
        en: "net.maxRetries must be <= 2 (S4 §4.2 cap), got {}",
        ja: "net.maxRetries は 2 以下が必要（S4 §4.2 上限）：{}"
    },
    RtCfgNetDenyDomainInvalid = {
        zh: "net.denyDomains 条目「{}」非法（不得为空/含空白或斜杠）",
        en: "net.denyDomains entry \"{}\" is invalid (must not be empty or contain whitespace or a slash)",
        ja: "net.denyDomains の項目「{}」が不正（空・空白・スラッシュを含められません）"
    },
    RtCfgNetSearchProviderUnknown = {
        zh: "net.search.provider「{}」未知——可用：{}",
        en: "net.search.provider \"{}\" is unknown — available: {}",
        ja: "net.search.provider「{}」は不明——利用可能：{}"
    },
    RtCfgNetSearchSearxngNeedsBaseUrl = {
        zh: "net.search.provider=searxng 必须配 net.search.baseUrl（实例地址）",
        en: "net.search.provider=searxng requires net.search.baseUrl (instance address)",
        ja: "net.search.provider=searxng には net.search.baseUrl（インスタンス URL）が必要です"
    },
    RtCfgNetSearchApiKeyRefInvalid = {
        zh: "net.search.apiKeyRef「{}」非法（仅允许 $ENV_VAR 或 keychain://…；R13 禁明文）",
        en: "net.search.apiKeyRef \"{}\" is invalid (only $ENV_VAR or keychain://... is allowed; R13 forbids plaintext)",
        ja: "net.search.apiKeyRef「{}」が不正（$ENV_VAR または keychain://… のみ。R13 は平文を禁止）"
    },
    RtCfgHomeMissing = {
        zh: "{} 与 HOME 均为空：无法确定运行时目录（不回落当前目录）",
        en: "both {} and HOME are empty: cannot determine the runtime directory (no fallback to the current directory)",
        ja: "{} と HOME がどちらも空です：ランタイムディレクトリを決定できません（カレントディレクトリへフォールバックしません）"
    },
    RtCfgPiConfigMissing = {
        zh: "pi 配置缺失：{} 与 {} 需同时存在",
        en: "pi config missing: {} and {} must both exist",
        ja: "pi 設定がありません：{} と {} の両方が必要です"
    },
    RtCfgPiSettingsJsonParse = {
        zh: "settings.json 解析失败：{}",
        en: "settings.json parse failed: {}",
        ja: "settings.json の解析に失敗：{}"
    },
    RtCfgPiModelsSerialize = {
        zh: "models 序列化失败：{}",
        en: "models serialization failed: {}",
        ja: "models のシリアライズに失敗：{}"
    },
    RtCfgPiConfigSerialize = {
        zh: "config 序列化失败：{}",
        en: "config serialization failed: {}",
        ja: "config のシリアライズに失敗：{}"
    },
    RtCfgWritePathFailed = {
        zh: "写 {} 失败：{}",
        en: "write {} failed: {}",
        ja: "{} の書き込みに失敗：{}"
    },
    RtCfgReadFileMissingHint = {
        zh: "读取 {} 失败：{}（文件不存在？先 soxbot --init）",
        en: "failed to read {}: {} (file missing? run soxbot --init first)",
        ja: "{} の読み取りに失敗：{}（ファイルがありませんか？先に soxbot --init を実行）"
    },
    RtCfgKeyNameEmpty = {
        zh: "键名为空（用法：config get <点路径>）",
        en: "key name is empty (usage: config get <dot.path>)",
        ja: "キー名が空です（使い方：config get <ドットパス>）"
    },
    RtCfgKeyPathEmptySegment = {
        zh: "键路径「{}」含空段（点路径不允许连续点或首尾点）",
        en: "key path \"{}\" contains an empty segment (dot paths must not have consecutive, leading, or trailing dots)",
        ja: "キーパス「{}」に空のセグメントがあります（連続ドット・先頭/末尾ドットは不可）"
    },
    RtCfgKeyPathNonObjectDrill = {
        zh: "键路径「{}」在「{}」处遇到非对象值（不能继续下钻）",
        en: "key path \"{}\" hit a non-object value at \"{}\" (cannot drill down further)",
        ja: "キーパス「{}」の「{}」で非オブジェクト値に遭遇（それ以上たどれません）"
    },
    RtCfgKeyPathNotFound = {
        zh: "键路径「{}」不存在：{} 未定义（可用键：{}）",
        en: "key path \"{}\" does not exist: {} is undefined (available keys: {})",
        ja: "キーパス「{}」は存在しません：{} は未定義（利用可能なキー：{}）"
    },
    RtCfgKeyPathParentNotObject = {
        zh: "键路径「{}」的父级不是对象（不能写入）",
        en: "the parent of key path \"{}\" is not an object (cannot write)",
        ja: "キーパス「{}」の親がオブジェクトではありません（書き込めません）"
    },
    RtCfgKeyPathNonObject = {
        zh: "键路径「{}」在「{}」处遇到非对象值",
        en: "key path \"{}\" hit a non-object value at \"{}\"",
        ja: "キーパス「{}」の「{}」で非オブジェクト値に遭遇"
    },
    RtCfgKeyNotFound = {
        zh: "键「{}」不存在（可用键：{}）",
        en: "key \"{}\" does not exist (available keys: {})",
        ja: "キー「{}」は存在しません（利用可能なキー：{}）"
    },
    RtCfgValueSerialize = {
        zh: "值序列化失败：{}",
        en: "value serialization failed: {}",
        ja: "値のシリアライズに失敗：{}"
    },
    RtCfgSerialize = {
        zh: "序列化失败：{}",
        en: "serialization failed: {}",
        ja: "シリアライズに失敗：{}"
    },
    RtCfgWriteTempFailed = {
        zh: "写临时文件 {} 失败：{}",
        en: "write temporary file {} failed: {}",
        ja: "一時ファイル {} の書き込みに失敗：{}"
    },
    RtCfgAtomicReplaceFailed = {
        zh: "原子替换 {} 失败：{}",
        en: "atomic replace {} failed: {}",
        ja: "{} のアトミック置換に失敗：{}"
    },
    RtCfgInstallNameReserved = {
        zh: "安装名「{}」为路径保留段——拒绝",
        en: "install name \"{}\" is a reserved path segment — rejected",
        ja: "インストール名「{}」はパスの予約セグメントです——拒否しました"
    },
    RtCfgInstallNameInvalid = {
        zh: "安装名「{}」含非法字符或超长（限 [A-Za-z0-9._-]{{1,128}}，F4 同口径）",
        en: "install name \"{}\" has illegal characters or is too long (allowed: [A-Za-z0-9._-]{{1,128}}, same rule as F4)",
        ja: "インストール名「{}」に不正な文字があるか長すぎます（[A-Za-z0-9._-]{{1,128}}、F4 と同基準）"
    },
    RtCfgNpmNameInvalid = {
        zh: "npm 包名非法：{}",
        en: "invalid npm package name: {}",
        ja: "npm パッケージ名が不正：{}"
    },
    RtWhyNpmEmptyLongAscii = {
        zh: "为空/超长(>214)/含非 ASCII",
        en: "empty, longer than 214, or contains non-ASCII characters",
        ja: "空・214 文字超・非 ASCII 文字を含む"
    },
    RtWhyNpmMissingNameSeg = {
        zh: "@scope 形缺少 /name 段",
        en: "@scope form is missing the /name segment",
        ja: "@scope 形式に /name セグメントがありません"
    },
    RtWhyNpmEmptySeg = {
        zh: "存在空段",
        en: "contains an empty segment",
        ja: "空のセグメントがあります"
    },
    RtWhyNpmLeadingPunct = {
        zh: "段「{}」以 ./_- 开头",
        en: "segment \"{}\" starts with ./_-",
        ja: "セグメント「{}」が ./_- で始まっています"
    },
    RtWhyNpmBadChar = {
        zh: "段「{}」含 npm 名单之外字符（限小写字母/数字/._-）",
        en: "segment \"{}\" contains characters outside the npm allowlist (allowed: lowercase letters/digits/._-)",
        ja: "セグメント「{}」に npm 許容外の文字が含まれています（小文字英数字/._- のみ）"
    },
    /// `run.rs` 顾问模型选择失败（`eprintln!`，人类可读诊断面）。
    RtRunAdvisorSelectFailed = {
        zh: "⚠ 顾问模型「{}」选择失败：{}——未挂载（用 /advisor 换模型或 off）",
        en: "⚠ advisor model \"{}\" failed to select: {} — not mounted (use /advisor to switch model, or off)",
        ja: "⚠ アドバイザーモデル「{}」の選択に失敗：{}——未マウント（/advisor でモデル変更、または off）"
    },
    /// `run.rs` 顾问未挂载（rank 不满足）。
    RtRunAdvisorNotMounted = {
        zh: "⚠ {}——顾问未挂载（用 /advisor 换更强模型或 off）",
        en: "⚠ {} — advisor not mounted (use /advisor to pick a stronger model, or off)",
        ja: "⚠ {}——アドバイザー未マウント（/advisor でより強力なモデルに変更、または off）"
    },
    /// `run.rs` journal 落盘失败（带会话 id 占位符）。
    RtRunJournalWriteFailed = {
        zh: "⚠ journal：{} 条事件写盘失败（会话 {}）——不静默",
        en: "⚠ journal: {} event(s) failed to write (session {}) — not silenced",
        ja: "⚠ journal：{} 件のイベント書き込みに失敗（セッション {}）——黙って握りつぶしません"
    },
    /// `run.rs` 压缩标记落盘失败。
    RtRunCompactMarkWriteFailed = {
        zh: "⚠ 压缩标记落盘失败：{}——不静默",
        en: "⚠ failed to persist the compaction marker: {} — not silenced",
        ja: "⚠ 圧縮マーカーの永続化に失敗：{}——黙って握りつぶしません"
    },
    /// `run.rs` 上下文压缩失败。
    RtRunCompactFailed = {
        zh: "⚠ 上下文压缩失败：{}——请 /compact 手动重试或开新会话",
        en: "⚠ context compaction failed: {} — retry manually with /compact or start a new session",
        ja: "⚠ コンテキスト圧縮に失敗：{}——/compact で手動再試行するか、新しいセッションを開始してください"
    },
    /// `run.rs` 顾问模型选择失败（`/view-prompt` 面）。
    RtRunAdvisorSelectFailedView = {
        zh: "⚠ 顾问模型「{}」选择失败：{}——/view-prompt 未含顾问段",
        en: "⚠ advisor model \"{}\" failed to select: {} — /view-prompt has no advisor section",
        ja: "⚠ アドバイザーモデル「{}」の選択に失敗：{}——/view-prompt にアドバイザー節がありません"
    },
    /// `run.rs` 顾问拒挂载（`/view-prompt` 面，与实发一致）。
    RtRunAdvisorRejectedView = {
        zh: "⚠ {}——/view-prompt 未含顾问段（与实发一致：拒挂载）",
        en: "⚠ {} — /view-prompt has no advisor section (consistent with the actual run: rejected)",
        ja: "⚠ {}——/view-prompt にアドバイザー節がありません（実送信と同一：マウント拒否）"
    },
    /// `run.rs` 思考档位对本模型不生效（ADR-018 不静默）。
    RtRunThinkingTierInactive = {
        zh: "⚠ 模型「{}」不支持推理输出 ⇒ 档位「{}」本次不生效（不静默：ADR-018 教训）",
        en: "⚠ model \"{}\" does not support reasoning output ⇒ tier \"{}\" is inactive for this run (not silenced: ADR-018 lesson)",
        ja: "⚠ モデル「{}」は推論出力に未対応 ⇒ ティア「{}」は今回有効になりません（黙って握りつぶさない：ADR-018 の教訓）"
    },
    /// `run.rs` journal 本轮落盘失败（`persist_turn`）。
    RtRunJournalTurnFailed = {
        zh: "⚠ journal：本轮落盘失败（会话 {}）——{}",
        en: "⚠ journal: this turn failed to persist (session {}) — {}",
        ja: "⚠ journal：今回のターンの永続化に失敗（セッション {}）——{}"
    },
    RtCfgInstallSourceNoPrefix = {
        zh: "安装源「{}」缺少前缀——三源：path:<本地目录> | git:<https://…|git@…> | npm:<包名>",
        en: "install source \"{}\" is missing a prefix — three sources: path:<local dir> | git:<https://...|git@...> | npm:<package>",
        ja: "インストール元「{}」にプレフィックスがありません——3 種：path:<ローカルディレクトリ> | git:<https://…|git@…> | npm:<パッケージ名>"
    },
    RtCfgPathSourceMissingDir = {
        zh: "path 源缺目录",
        en: "path source is missing a directory",
        ja: "path ソースにディレクトリがありません"
    },
    RtCfgGitUrlNotAllowed = {
        zh: "git URL 白名单外（允许 https://… | git@… | file://…，且不得含空白/控制字符）",
        en: "git URL is not allowlisted (allowed: https://... | git@... | file://..., and must not contain whitespace or control characters)",
        ja: "git URL が許可リスト外です（https://… | git@… | file://… のみ。空白・制御文字は不可）"
    },
    RtCfgUnknownSourcePrefix = {
        zh: "未知源前缀「{}:」——三源：path: | git: | npm:",
        en: "unknown source prefix \"{}:\" — three sources: path: | git: | npm:",
        ja: "不明なソースプレフィックス「{}:」——3 種：path: | git: | npm:"
    },
    RtCfgPathSourceNoDirName = {
        zh: "path 源无法推导目录名（路径以 .. 或 / 结尾？）",
        en: "cannot derive a directory name from the path source (does the path end with .. or /?)",
        ja: "path ソースからディレクトリ名を導出できません（パスが .. や / で終わっていませんか？）"
    },
    RtCfgReadRegistryFailed = {
        zh: "读 registry {} 失败：{}",
        en: "read registry {} failed: {}",
        ja: "registry {} の読み込みに失敗：{}"
    },
    RtCfgRegistryBadJson = {
        zh: "registry 坏 JSON（{}）：{}",
        en: "registry has bad JSON ({}): {}",
        ja: "registry の JSON が壊れています（{}）：{}"
    },
    RtCfgRegistrySerialize = {
        zh: "registry 序列化失败：{}",
        en: "registry serialization failed: {}",
        ja: "registry のシリアライズに失敗：{}"
    },
    RtCfgWriteRegistryFailed = {
        zh: "写 registry {} 失败：{}",
        en: "write registry {} failed: {}",
        ja: "registry {} の書き込みに失敗：{}"
    },
    RtCfgWalkDirFailed = {
        zh: "遍历 {} 失败：{}",
        en: "walk {} failed: {}",
        ja: "{} の走査に失敗：{}"
    },
    RtCfgFileTypeFailed = {
        zh: "取类型 {} 失败：{}",
        en: "get file type of {} failed: {}",
        ja: "{} のファイル種別取得に失敗：{}"
    },
    RtCfgCopyFailed = {
        zh: "拷 {} 失败：{}",
        en: "copy {} failed: {}",
        ja: "{} のコピーに失敗：{}"
    },
    RtCfgSkillMdMissing = {
        zh: "源目录缺 SKILL.md（{}）——不是技能目录（discover 同源口径）",
        en: "source directory is missing SKILL.md ({}): not a skill directory (same rule as discover)",
        ja: "ソースディレクトリに SKILL.md がありません（{}）——スキルディレクトリではありません（discover と同基準）"
    },
    RtCfgTargetExists = {
        zh: "目标 {} 已存在——不覆写（先删除或换名）",
        en: "target {} already exists — not overwriting (delete it or pick another name)",
        ja: "ターゲット {} は既に存在します——上書きしません（削除するか名前を変えてください）"
    },
    RtCfgCleanupOldVersionFailed = {
        zh: "清理旧版 {} 失败：{}",
        en: "clean up old version {} failed: {}",
        ja: "旧バージョン {} のクリーンアップに失敗：{}"
    },
    RtCfgBinUnavailable = {
        zh: "{} 不可用（PATH 中未找到）：{}",
        en: "{} is unavailable (not found in PATH): {}",
        ja: "{} が利用できません（PATH に見つかりません）：{}"
    },
    RtCfgInstallPathOnlyPathSource = {
        zh: "install_path 只接受 path: 源（实得 {}）",
        en: "install_path only accepts path: sources (got {})",
        ja: "install_path は path: ソースのみを受け付けます（実際：{}）"
    },
    RtCfgSourceDirUnreachable = {
        zh: "源目录 {} 不可达：{}",
        en: "source directory {} is unreachable: {}",
        ja: "ソースディレクトリ {} に到達できません：{}"
    },
    RtCfgSourceNotDirectory = {
        zh: "源 {} 不是目录（path: 源必须是技能目录）",
        en: "source {} is not a directory (path: sources must be skill directories)",
        ja: "ソース {} はディレクトリではありません（path: ソースはスキルディレクトリである必要があります）"
    },
    RtCfgStartGitFailed = {
        zh: "启动 git 失败：{}",
        en: "failed to start git: {}",
        ja: "git の起動に失敗：{}"
    },
    RtCfgGitCloneFailed = {
        zh: "git clone 失败：{}",
        en: "git clone failed: {}",
        ja: "git clone に失敗：{}"
    },
    RtCfgStartNpmFailed = {
        zh: "启动 {} 失败：{}",
        en: "failed to start {}: {}",
        ja: "{} の起動に失敗：{}"
    },
    RtCfgNpmPackFailed = {
        zh: "npm pack 失败：{}",
        en: "npm pack failed: {}",
        ja: "npm pack に失敗：{}"
    },
    RtCfgNpmPackNoTgz = {
        zh: "npm pack 未产出 .tgz——包名或源异常",
        en: "npm pack produced no .tgz — the package name or source looks wrong",
        ja: "npm pack が .tgz を生成しませんでした——パッケージ名またはソースが異常です"
    },
    RtCfgStartTarFailed = {
        zh: "启动 tar 失败：{}",
        en: "failed to start tar: {}",
        ja: "tar の起動に失敗：{}"
    },
    RtCfgTarUnpackFailed = {
        zh: "tar 解包失败：{}",
        en: "tar extraction failed: {}",
        ja: "tar の展開に失敗：{}"
    },
    /// `config.json` 加载失败（`-p` 面交付契约）——`{}` = `RuntimeError::message(lang)`。
    CliConfigLoadFailed = {
        zh: "config.json 加载失败：{}（先运行 soxbot --init）",
        en: "failed to load config.json: {} (run soxbot --init first)",
        ja: "config.json の読み込みに失敗：{}（先に soxbot --init を実行）"
    },
    /// `config.json` 重读失败（TUI 每轮热重载）。
    CliConfigReloadFailed = {
        zh: "配置重读失败：{}（config.json 损坏或被外部修改？修复后重试）",
        en: "config reload failed: {} (config.json corrupted or modified externally? fix it and retry)",
        ja: "設定の再読み込みに失敗：{}（config.json が壊れているか外部から変更されました。修正して再試行してください）"
    },
    /// `config.json` 加载失败（TUI 面，带 `soxbot:` 前缀）。
    CliConfigLoadFailedTui = {
        zh: "soxbot: config.json 加载失败：{}（先运行 soxbot --init）",
        en: "soxbot: failed to load config.json: {} (run soxbot --init first)",
        ja: "soxbot: config.json の読み込みに失敗：{}（先に soxbot --init を実行）"
    },
    RtCfgReadFileMissingInit = {
        zh: "读取 {} 失败：{}（不存在？先 soxbot --init）",
        en: "failed to read {}: {} (missing? run soxbot --init first)",
        ja: "{} の読み取りに失敗：{}（ありませんか？先に soxbot --init を実行）"
    },

    // ── 外层模板（`RuntimeError::Display` 的 5 个变体 + 协议 detail） ──
    RtErrIoWithPath = {
        zh: "{} 失败（{}）：{}",
        en: "{} failed ({}): {}",
        ja: "{} に失敗（{}）：{}"
    },
    RtErrIoBare = {
        zh: "{} 失败：{}",
        en: "{} failed: {}",
        ja: "{} に失敗：{}"
    },
    RtErrLockHeldSocketNotReady = {
        zh: "锁被占用但 socket 未就绪（等待 {}ms）：{} / {}；建议 `soxbot runtime status`（不接管）",
        en: "lock is held but the socket is not ready (waited {}ms): {} / {}; try `soxbot runtime status` (not taking over)",
        ja: "ロックは保持されていますが socket の準備ができていません（{}ms 待機）：{} / {}；`soxbot runtime status` を推奨（引き継ぎません）"
    },
    RtErrStaleLockTakenOver = {
        zh: "stale lock 已接管：{}",
        en: "stale lock taken over: {}",
        ja: "stale lock を引き継ぎました：{}"
    },
    RtErrConfigInvalid = {
        zh: "config.json 无效：{}",
        en: "config.json is invalid: {}",
        ja: "config.json が無効：{}"
    },
    RtErrProtocol = {
        zh: "协议错误 {}：{}",
        en: "protocol error {}: {}",
        ja: "プロトコルエラー {}：{}"
    },
    RtErrProtoHandshakeEof = {
        zh: "握手阶段 EOF（客户端未完成握手或半帧截断）",
        en: "EOF during handshake (client did not complete the handshake, or a half frame was truncated)",
        ja: "ハンドシェイク段階の EOF（クライアントがハンドシェイクを完了していない、または半フレームが切断）"
    },
    RtErrProtoHandshakeRejected = {
        zh: "握手被拒绝（版本不匹配或首帧非 Handshake）",
        en: "handshake rejected (version mismatch, or the first frame is not a Handshake)",
        ja: "ハンドシェイクが拒否されました（バージョン不一致、または最初のフレームが Handshake ではない）"
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-I18N-1：`Key::ALL` 覆盖全部变体（新增变体忘了登记 ⇒ 红）。
    ///
    /// # 为什么这里**没有**一份手写的变体清单（T3 起删除）
    ///
    /// T1 时 `ALL` 是手写数组、枚举是手写枚举，两者靠「本测试里再手写一遍全部变体做
    /// 穷尽 `match`」互锁。T3 起 `ALL` 与枚举**由同一张 `catalog!` 表生成** ⇒
    /// 「有变体没进 `ALL`」这一失效形态**在结构上不存在**，那份清单只会变成第三处
    /// 需要同步的漂移源（且它本身还要靠人工更新）。
    ///
    /// 三条替代守卫，强度不低于原清单：
    /// 1. **穷尽性由 `get` / `zh` 的 `match` 保证**（宏生成）：手工往枚举里加变体而不加
    ///    文案 ⇒ 那两个 `match` 不穷尽 ⇒ **编译失败**；
    /// 2. 本测试断言 `ALL` 非空且**无重复**（`ALL` 由表生成 ⇒ 重复 = 表里有重复条目）；
    /// 3. 序号下界断言：拦「表被整体截断/清空却照样编译」的形态。
    ///
    /// ★ 诚实边界：若有人手工删掉表里的**一个**条目并同步删掉该条目的一切引用，
    ///   编译与测试**都会通过**——这不是本测试能拦住的（那是 `catalog!` 表自身的编辑
    ///   行为，属评审面）。序号下界只能拦住「成片消失」，拦不住「静默少一条」。
    #[test]
    fn all_keys_are_listed() {
        assert!(
            Key::ALL.len() >= 8,
            "目录条目数 {} 低于 T1 基线 8 ⇒ 疑似表被截断",
            Key::ALL.len()
        );
        let mut seen = std::collections::HashSet::new();
        for k in Key::ALL {
            assert!(seen.insert(k), "Key::ALL 有重复项：{k:?}");
        }
    }

    /// TC-I18N-2：三语完整性 —— 每个键 × 每种语言都非空。
    #[test]
    fn every_key_has_all_three_languages() {
        for k in Key::ALL {
            for lang in Lang::ALL {
                let v = k.get(lang);
                assert!(!v.trim().is_empty(), "Key::{k:?} 在 {lang} 面为空");
            }
        }
    }

    /// 目录条目数**下界**绊线（拦「表被成片删除却照样编译」）。
    ///
    /// ★ 本守卫在 T3 第五批**首次接上**：此前 `CATALOG_SIZE_FLOOR` 只有声明、
    ///   **零引用点** ⇒ 那条「绊线」从未拦过任何东西（且常量值 198 高于当时实测 193，
    ///   一旦真接上会恒红）。见常量文档的诚实登记。
    ///
    /// 变异：把常量抬到 999 ⇒ 本测试红；删掉一整批条目使实测低于下界 ⇒ 本测试红。
    #[test]
    fn catalog_size_is_not_below_floor() {
        assert!(
            Key::ALL.len() >= CATALOG_SIZE_FLOOR,
            "目录条目数 {} 低于下界 {}（表被成片删除了？）",
            Key::ALL.len(),
            CATALOG_SIZE_FLOOR
        );
    }

    /// **en 面不得含 CJK**（T3 自查发现的真缺口：既有守卫抓不到「en 面混中文」）。
    ///
    /// 佐证：把 [`Key::HelpFlagPrintDesc`] 的 en 面改成中文，`translated_keys_actually_differ
    /// _across_languages`（只查三面**互不相同**）与其余测试**全部照绿** —— 那就是一个漏译
    /// 可以静默上线的通道。本测试补上：en 面出现任何 CJK 字符即红。
    ///
    /// ★ **判据为什么是「CJK」而不是「非 ASCII」**（第一版写错过，测试当场抓住）：
    ///   本仓英文文案**刻意使用数学符号**（`⇒` 见 `SummaryInvalidFallback` en 面；`→` 见
    ///   已冻结的英文基座提示 `Understand intent → plan …`）。「非 ASCII」会把它们一起判红，
    ///   即把既有约定当成缺陷 ⇒ 是**假守卫**。真正的缺口是**未翻译的汉字/假名**，故只查 CJK。
    ///
    /// 为什么只查 en 面：
    /// * en 面是唯一有「应当纯英文」约定的消费面；
    /// * **ja 面不能只靠「含假名」判定**：`概要` / `<目標>` 这类**汉字-only 的合法日文**
    ///   会被误判 ⇒ 若照抄成「ja 面必须含假名」就是**假守卫**（实测 3 个合法键会变红）。
    ///   ja 面的漏译靠 `translated_keys_actually_differ_across_languages`（三面互不相同）
    ///   与人工评审覆盖 —— 这是本测试**明确不覆盖**的边界，如实登记。
    #[test]
    fn english_face_has_no_cjk() {
        let cjk = |s: &str| s.chars().find(|c| is_cjk(*c));
        for k in Key::ALL {
            let en = k.get(Lang::En);
            if let Some(c) = cjk(en) {
                panic!("Key::{k:?} 的 en 面含 CJK 字符 {c:?}（疑似漏译未译）：{en}");
            }
        }
    }

    /// **en 面不得含全角/东亚标点**（T3 第六批**变异验证时发现**的真缺口）。
    ///
    /// # 为什么上面那条 `english_face_has_no_cjk` 拦不住
    ///
    /// 变异 M3：只把 `ToolFsPatchCount` 的 en 面 `"fs_patch {} edits"` 末尾加一个全角
    /// 冒号（`"…edits："`），模拟最典型的半翻译形态「英文正文 + 中文标点」。结果
    /// `english_face_has_no_cjk` **照绿** —— 因为全角标点**不在** `is_cjk` 的区间里：
    ///
    /// ```text
    /// ： U+FF1A FULLWIDTH COLON              is_cjk = false
    /// （ U+FF08 FULLWIDTH LEFT PARENTHESIS   is_cjk = false
    /// 「 U+300C LEFT CORNER BRACKET          is_cjk = false
    /// 。 U+3002 IDEOGRAPHIC FULL STOP        is_cjk = false
    /// ```
    ///
    /// 实测 11 个常用全角标点**全部**落在 `is_cjk` 之外 ⇒ 那是漏译的一条静默通道。
    ///
    /// # 判据边界（为什么只查这批字符，而不查「全角区」整体）
    ///
    /// 只列**中日文专有**的标点/符号：全角 ASCII 变体（`Ａ`/`１`/`％`）在英文排版里
    /// 也不该出现，但它们**可能**出现在某些正当引用中；为免误伤，本守卫只收
    /// 「一旦出现在英文句里必然是没翻译干净」的那批。
    ///
    /// ★ 诚实边界：本守卫**不做**语义判断——「英文句子里该用 `(` 还是 ` （`」属评审面。
    #[test]
    fn english_face_has_no_fullwidth_punctuation() {
        /// 中日文专有全角标点（出现即视为未译干净）。
        const FULLWIDTH: &[char] = &[
            '：', '；', '，', '。', '、', '！', '？', // 全角/表意 标点
            '（', '）', '「', '」', '『', '』', // 全角/角 括号
            '【', '】', '《', '》', '〈', '〉', // 方头/书名/尖括号
            '～', '·', '・', // 波浪/间隔号
        ];
        for k in Key::ALL {
            let en = k.get(Lang::En);
            if let Some(c) = en.chars().find(|c| FULLWIDTH.contains(c)) {
                panic!(
                    "Key::{k:?} 的 en 面含全角标点 {c:?}（U+{:04X}）——英文正文 + 中日标点 = 半翻译：{en}",
                    *&c as u32
                );
            }
        }
    }


    /// TC-I18N-2（补）：三语**互不相同**的键必须真的不同（防止「复制中文当译文」）。
    ///
    /// 标识符类键（`config.lang` / `LC_ALL` / …）按设计三面相同，显式豁免。
    #[test]
    fn translated_keys_actually_differ_across_languages() {
        // ★ 豁免 = 「三面同形是**设计**」的键，逐条给理由（不静默放过）。
        let identifiers = [
            Key::SourceConfig,
            Key::SourceLcAll,
            Key::SourceLcMessages,
            Key::SourceLang,
            // 中日共用顿号 `、` 是排版惯例（不是漏译）；en 面用 `, ` 仍是各自正确的形态。
            // 若这里也强制互异，就只能给 zh/ja 之一换个不地道的符号 —— 为测试改文案是本末倒置。
            Key::ProvErrListSeparator,
            // #169 T4-D：这两个 I/O 操作名在**迁移前 zh 面就是英文**（原 `op` 字面量
            // 是 `"accept"` / `"flush socket"`）。AC-10 冻结 zh 面逐字节不变 ⇒ 不能为了
            // 让三面互异而把 zh 改成中文（那会改变用户可见输出）。
            // ja 面仍是译法 ⇒ 漏译守卫（en 面零 CJK / 全角标点）照常生效。
            Key::RtIoOpAccept,
            Key::RtIoOpFlushSocket,
            // #169 T4-E：`TeMsgForeign` 是**纯占位符** `{}`（外来错误体透传通道）。
            // 三面必然同形 —— 它不含任何自然语言，译文无从谈起；含中文的外来体由
            // `t4e_no_chinese_literal_reaches_other_variant` 守卫拦截。
            Key::TeMsgForeign,
        ];
        for k in Key::ALL {
            if identifiers.contains(&k) {
                continue;
            }
            let zh = k.get(Lang::Zh);
            let en = k.get(Lang::En);
            let ja = k.get(Lang::Ja);
            assert_ne!(zh, en, "Key::{k:?} 的 zh 与 en 相同（疑似漏译）");
            assert_ne!(zh, ja, "Key::{k:?} 的 zh 与 ja 相同（疑似漏译）");
            assert_ne!(en, ja, "Key::{k:?} 的 en 与 ja 相同（疑似漏译）");
        }
    }

    /// AC-6 第 2 条：模板里的 `{}` 个数 == [`Key::arity`]，且**三语一致**。
    ///
    /// `arity` 由 zh 面推导 ⇒ 本测试的实际作用是**跨语言**钉住占位符数不漂移。
    #[test]
    fn placeholder_count_matches_declared_arity_in_all_languages() {
        for k in Key::ALL {
            for lang in Lang::ALL {
                let tpl = k.get(lang);
                let count = tpl.matches("{}").count();
                assert_eq!(
                    count,
                    k.arity(),
                    "Key::{k:?} 在 {lang} 面占位符 {count} 个，声明 arity {}",
                    k.arity()
                );
            }
        }
    }

    /// AC-6 第 1 条：模板除 `{}` 与转义 `{{` / `}}` 外不得含裸 `{` / `}`。
    #[test]
    fn templates_have_no_braces_besides_placeholders() {
        for k in Key::ALL {
            for lang in Lang::ALL {
                let tpl = k
                    .get(lang)
                    .replace("{}", "")
                    .replace("{{", "")
                    .replace("}}", "");
                assert!(
                    !tpl.contains('{') && !tpl.contains('}'),
                    "Key::{k:?} 在 {lang} 面含裸花括号：{}",
                    k.get(lang)
                );
            }
        }
    }

    /// TC-I18N-6：**参数个数错误 ⇒ 响亮失败**（panic），不得静默输出 `{}`。
    #[test]
    fn render_panics_on_wrong_arity() {
        // 参数太少。
        let r = std::panic::catch_unwind(|| Key::SummaryPlain.render(Lang::En, &["en"]));
        assert!(r.is_err(), "参数不足必须 panic");
        // 参数太多。
        let r = std::panic::catch_unwind(|| Key::SummaryPlain.render(Lang::En, &["en", "a", "b"]));
        assert!(r.is_err(), "参数过多必须 panic");
    }

    /// 渲染：`{{` / `}}` 还原为字面花括号，且**不计入**占位符。
    ///
    /// ★ 本测试**不得恒真**：①先用**测试局部表**证明转义机制本身有效（机制证明与生产键
    ///   无关，故即使当前没有任何生产键含花括号，本条也不会退化成空断言）；②再对**生产表**
    ///   里**所有**含转义的键逐语言验证还原结果——生产键若把 `{1,128}` 写成裸 `{`，此处红。
    #[test]
    fn render_unescapes_doubled_braces() {
        // ① 机制证明：测试局部表（含转义 + 占位符混合形态）。
        catalog! { ProbeKey:
            Mixed = { zh: "值域 {{1,128}}：{}", en: "domain {{1,128}}: {}", ja: "値域 {{1,128}}：{}" },
            Plain = { zh: "无花括号", en: "no braces", ja: "括弧なし" },
        }
        assert_eq!(ProbeKey::Mixed.arity(), 1, "转义花括号不得计入占位符");
        assert_eq!(
            ProbeKey::Mixed.render(Lang::Zh, &["abc"]),
            "值域 {1,128}：abc",
            "`{{` / `}}` 必须还原为字面花括号"
        );
        assert_eq!(ProbeKey::Plain.arity(), 0);

        // ② 生产表：**逐键逐语言**真渲染一遍（不是「只挑含 `{{` 的键」——当前生产表
        //    **没有任何**键含字面花括号，那样写会得到一段永不执行的循环体：既是死代码，
        //    也会让覆盖率**无故下降**（coverage 门禁 AC-9「不得下降」实测抓到 0.03pp）。
        //    改为全量渲染：非空 + 无残留 `{}` + 无未还原的双花括号。
        for k in Key::ALL {
            for lang in Lang::ALL {
                assert_eq!(
                    k.arity(),
                    k.get(lang).matches("{}").count(),
                    "Key::{k:?} 的占位符/转义计数不一致（{lang} 面）"
                );
                let r = k.render(lang, &vec!["X"; k.arity()]);
                assert!(!r.is_empty(), "Key::{k:?}（{lang} 面）渲染为空");
                assert!(!r.contains("{}"), "Key::{k:?}（{lang} 面）残留占位符：{r}");
                assert!(
                    !r.contains("{{") && !r.contains("}}"),
                    "Key::{k:?}（{lang} 面）字面花括号未被还原：{r}"
                );
            }
        }
    }

    /// `is_cjk` 的**区间边界**（`english_face_has_no_cjk` 依赖它，但那条守卫只在**变红**时
    /// 执行判据体 ⇒ 本函数自身必须有直接覆盖，否则「守卫判据写错」与「判据正确」无法区分）。
    ///
    /// 四个区间（平假名+片假名 / 扩展 A / 基本区 / 兼容汉字）各取一点，外加**必须为假**的
    /// 反例 —— 后者尤其重要：本仓英文文案**刻意使用** `⇒` `→`，把它们判成 CJK 就是假守卫。
    #[test]
    fn is_cjk_covers_all_ranges_and_rejects_symbols() {
        for (c, want) in [
            ('あ', true), // 0x3040..=0x30ff（平假名）
            ('ア', true), // 0x3040..=0x30ff（片假名）
            ('㐀', true), // 0x3400..=0x4dbf（扩展 A）
            ('汉', true), // 0x4e00..=0x9fff（基本区）
            ('豈', true), // 0xf900..=0xfaff（兼容汉字）
            ('A', false), // ASCII
            ('⇒', false), // 数学符号（`SummaryInvalidFallback` en 面**刻意使用**）
            ('→', false), // 箭头（已冻结的英文基座提示**刻意使用**）
            ('é', false), // 拉丁加重音（非 CJK，但非 ASCII）
        ] {
            assert_eq!(is_cjk(c), want, "is_cjk({c:?}) 应为 {want}");
        }
    }

    /// TC-I18N-3：同一键三种语言渲染出各自的语种，无串味。
    #[test]
    fn render_uses_the_requested_language() {
        let zh = Key::SummaryPlain.render(Lang::Zh, &["zh", "LC_ALL"]);
        let en = Key::SummaryPlain.render(Lang::En, &["en", "LC_ALL"]);
        let ja = Key::SummaryPlain.render(Lang::Ja, &["ja", "LC_ALL"]);
        assert_eq!(zh, "zh（来源：LC_ALL）");
        assert_eq!(en, "en (source: LC_ALL)");
        assert_eq!(ja, "ja（ソース：LC_ALL）");
        // 占位符必须被真实替换（不得残留 `{}`）。
        for s in [&zh, &en, &ja] {
            assert!(!s.contains("{}"), "残留占位符：{s}");
        }
    }

}
