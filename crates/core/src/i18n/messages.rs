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
pub const CATALOG_SIZE_FLOOR: usize = 590;

/// 字符是否属 CJK（汉字 / 假名 / 兼容汉字）——与扫描门禁 `scripts/check-i18n-hardcoded.py`
/// 同口径（那里也含假名：只扫汉字会漏日文文案）。
///
/// 供「en 面不得含 CJK」守卫使用；`⇒` / `→` 这类**数学符号**不在区间内（本仓英文文案
/// 刻意使用它们，故不得判为漏译）。
#[cfg(test)]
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
    /// `update` 子命令：`skills` 无横线形态与 `--skills` 同义（S5/D8=B）。
    HelpUpdateSkillsAlias = {
        zh: "\n  skills       与 --skills 同义：拉取官方技能并按 registry 重拉\n",
        en: "\n  skills       alias of --skills: fetch official skills and re-pull from the registry\n",
        ja: "\n  skills       --skills と同義：公式スキルを取得し registry から再取得\n"
    },
    /// `config` 子命令专有段头 `\n动作：\n`。
    HelpConfigActionsHeader = {
        zh: "\n动作：\n",
        en: "\nActions:\n",
        ja: "\nアクション：\n"
    },
    /// `runtime dream` 专有段头 `\n复核旗：\n`（P1 / plan-memory-dream）。
    HelpDreamFlagsHeader = {
        zh: "\n复核旗：\n",
        en: "\nReview flags:\n",
        ja: "\nレビューフラグ：\n"
    },
    /// `runtime dream --apply`：说明。
    HelpFlagDreamApplyDesc = {
        zh: "复核结果写回 constraints.json（先备份 .bak-<ts>；缺省只出报告不写库）",
        en: "write review results back to constraints.json (backup .bak-<ts> first; default reports only)",
        ja: "レビュー結果を constraints.json に書き戻します（先に .bak-<ts> をバックアップ；デフォルトは報告のみ）"
    },
    /// `runtime dream --max-items`：说明。
    HelpFlagDreamMaxItemsDesc = {
        zh: "本次送模型复核的条目上限（缺省 16；超限截断并在报告标注）",
        en: "max items sent to the model for review (default 16; overflow is truncated and reported)",
        ja: "モデルに送るレビュー件数の上限（デフォルト 16；超過は切り捨てて報告）"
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
    /// 子命令 `project`：说明（#229 T10，只读诊断）。
    HelpSubProjectDesc = {
        zh: "Project Harness 诊断（只读）：上下文 provenance、通知策略、策略继承、迁移判定",
        en: "Project Harness diagnostics (read-only): context provenance, notification policy, policy inheritance, migration judgement",
        ja: "Project Harness 診断（読み取り専用）：コンテキスト来歴・通知方針・ポリシー継承・移行判定"
    },
    /// 子命令 `models sync`：说明（S5/Q15）。
    HelpSubModelsDesc = {
        zh: "从聚合平台拉模型目录，生成 models.json 候选片段（人工审阅合并；无网络 fail-closed）",
        en: "Pull the model catalog from the aggregator and emit a models.json candidate fragment (review manually; fail-closed without network)",
        ja: "アグリゲータからモデルカタログを取得し、models.json 候補断片を生成します（手動レビュー；ネットワークなしでは fail-closed）"
    },
    /// `--url`（models sync）：说明（S5/Q15）。
    HelpFlagSyncUrlDesc = {
        zh: "models sync：聚合平台目录地址（缺省 = models.json 单 provider 的 baseUrl）",
        en: "models sync: aggregator catalog address (default = the single provider's baseUrl in models.json)",
        ja: "models sync：アグリゲータのカタログアドレス（既定 = models.json の単一 provider の baseUrl）"
    },
    /// `--out`（models sync）：说明（S5/Q15）。
    HelpFlagSyncOutDesc = {
        zh: "models sync：片段输出文件（缺省 = stdout；不写 models.json）",
        en: "models sync: fragment output file (default = stdout; models.json is never written)",
        ja: "models sync：断片の出力先（既定 = 標準出力；models.json は書きません）"
    },
    /// 子命令 `auth`：说明（#176 T2）。
    HelpSubAuthDesc = {
        zh: "凭据面查看与健康检查（list / check；任一缺失 ⇒ 退出码 1）",
        en: "Inspect credentials and health-check (list / check; any missing ⇒ exit code 1)",
        ja: "認証情報の表示とヘルスチェック（list / check；欠落があれば終了コード 1）"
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
    /// 子命令 `onboard`：首次引导（选供应商 → 填 key / 登录 → 选默认模型 → 写 models.json / config.json）。
    HelpSubOnboardDesc = {
        zh: "首次引导：选供应商 → 登录或填 API key → 选默认模型（写入 models.json / config.json）",
        en: "First-run guide: pick a provider → sign in or paste an API key → pick the default model (writes models.json / config.json)",
        ja: "初回ガイド：プロバイダーを選ぶ → ログインまたは API キー入力 → 既定モデルを選ぶ（models.json / config.json に書き込み）"
    },
    /// `onboard`：非交互终端（stdin/stdout 非 TTY）拒绝，不写盘。
    OnboardNoTty = {
        zh: "onboard 需要交互终端（stdin 与 stdout 均为 TTY）；非交互环境请改用 `soxbot --init`",
        en: "onboard needs an interactive terminal (stdin and stdout must both be TTYs); in non-interactive environments use `soxbot --init` instead",
        ja: "onboard には対話端末が必要です（stdin と stdout が共に TTY）；非対話環境では `soxbot --init` を使ってください"
    },
    /// `onboard`：目录里没有任何可进向导的供应商（fail-closed）。
    OnboardNoProvider = {
        zh: "没有可用的供应商目录条目（provider-catalog.json 为空或全部不可选）",
        en: "no selectable provider in the catalog (provider-catalog.json is empty or none is usable)",
        ja: "選択可能なプロバイダーがカタログにありません（provider-catalog.json が空か、使えるものがありません）"
    },
    /// `onboard` 标题行。
    OnboardTitle = {
        zh: "soxbot 首次引导",
        en: "soxbot first-run guide",
        ja: "soxbot 初回ガイド"
    },
    /// `onboard` 第一步：选供应商（序号，回车取消）。
    OnboardPickProvider = {
        zh: "选择供应商（序号；回车取消）：",
        en: "Pick a provider (number; Enter to cancel):",
        ja: "プロバイダーを選択（番号；Enter でキャンセル）:"
    },
    /// `onboard` 第二步：填 API key 提示（`{}` = 环境变量名）。
    OnboardAskKey = {
        zh: "粘贴 {} 的 API key（回车取消）：",
        en: "Paste the {} API key (Enter to cancel):",
        ja: "{} の API キーを貼り付け（Enter でキャンセル）:"
    },
    /// `onboard` 第二步：未输入 key ⇒ 取消。
    OnboardKeyEmpty = {
        zh: "未输入 key：已取消，未写入任何文件。",
        en: "no key entered: cancelled, nothing was written.",
        ja: "キーが未入力のためキャンセルしました。ファイルは書き込まれていません。"
    },
    /// `onboard` 第三步：选默认模型（序号；回车用默认）。
    OnboardPickModel = {
        zh: "选择默认模型（序号；回车用 {}）：",
        en: "Pick the default model (number; Enter for {}):",
        ja: "既定モデルを選択（番号；Enter で {}）:"
    },
    /// `onboard`：输入序号非法。
    OnboardBadPick = {
        zh: "无效的序号：{}",
        en: "invalid choice: {}",
        ja: "無効な番号です: {}"
    },
    /// `onboard` 完成：写入两个文件（`{}` = provider/model，`{}` = 文件路径）。
    OnboardWritten = {
        zh: "已写入 {}：默认模型 {}（{}）",
        en: "wrote {}: default model {} ({})",
        ja: "{} に書き込みました：既定モデル {}（{}）"
    },
    /// `onboard`：完成后的下一步提示。
    OnboardNextHint = {
        zh: "完成。运行 `soxbot` 开始。",
        en: "Done. Run `soxbot` to start.",
        ja: "完了。`soxbot` を実行して開始してください。"
    },
    /// `onboard`：凭据已存 keychain（`{}` = 条目名）。
    OnboardKeyStored = {
        zh: "凭据已存入 keychain（条目 {}）",
        en: "credential stored in the keychain (entry {})",
        ja: "認証情報を keychain に保存しました（エントリー {}）"
    },
    /// `onboard`：keychain 写入失败（`{}` = 原因，`{}` = 环境变量名）。
    OnboardKeyStoreFailed = {
        zh: "凭据写入 keychain 失败：{}（可改为设置环境变量 {}）",
        en: "failed to store the credential in the keychain: {} (you can export {} instead)",
        ja: "keychain への保存に失敗：{}（環境変数 {} を設定する方法もあります）"
    },
    /// `onboard`（S4）：OAuth 流程开始（`{}` = 供应商名）。
    OnboardOAuthStart = {
        zh: "{}：请在浏览器中完成授权…",
        en: "{}: complete authorization in your browser…",
        ja: "{}：ブラウザで認証を完了してください…"
    },
    /// `onboard`（S4）：PKCE 授权 URL（手册打开）。
    OnboardOAuthOpenUrl = {
        zh: "如果浏览器没有自动打开，请手动访问：{}",
        en: "if the browser did not open, visit: {}",
        ja: "ブラウザが開かない場合は次を開いてください：{}"
    },
    /// `onboard`（S4）：设备码（`{}` = 短码，`{}` = URL）。
    OnboardOAuthDeviceCode = {
        zh: "在 {} 输入设备码：{}（等待授权…）",
        en: "open {} and enter code: {} (waiting for approval…)",
        ja: "{} を開いてコード {} を入力してください（承認待ち…）"
    },
    /// `onboard`（S4）：Gemini 订阅缺 Google OAuth 客户端配置（`{}` = client_id 变量名，`{}` = secret 变量名）。
    OnboardOAuthMissingGoogleClient = {
        zh: "未配置 Google OAuth 客户端：请先设置环境变量 {} 与 {}（仓库不内置 client 凭据）",
        en: "Google OAuth client is not configured: set the environment variables {} and {} first (this repository does not embed client credentials)",
        ja: "Google OAuth クライアントが未設定です：先に環境変数 {} と {} を設定してください（本リポジトリはクライアント認証情報を同梱しません）"
    },
    /// `onboard`（S4）：OAuth 成功（`{}` = 账户/条目名）。
    OnboardOAuthDone = {
        zh: "OAuth 授权完成（凭据已存入：{}）",
        en: "OAuth authorization complete (credential stored: {})",
        ja: "OAuth 認証が完了しました（認証情報の保存先：{}）"
    },
    /// `onboard`（S4）：OAuth 失败（`{}` = 原因）。
    OnboardOAuthFailed = {
        zh: "OAuth 授权失败：{}",
        en: "OAuth authorization failed: {}",
        ja: "OAuth 認証に失敗しました：{}"
    },
    /// `onboard`（S5）：live `/v1/models` 里出现了目录没有的模型 ⇒ 其能力字段是保守假设。
    OnboardAssumedCaps = {
        zh: "部分模型不在目录里（来自 live 列表）：其能力按保守缺省填入，可在 models.json 中修改",
        en: "some models are not in the catalog (they come from the live list): their capabilities use conservative defaults and can be edited in models.json",
        ja: "一部のモデルはカタログにありません（live リスト由来）：能力は保守的な既定値で埋めています。models.json で変更できます"
    },
    /// `onboard`：本平台没有 keychain（`{}` = 环境变量名）。
    OnboardNoKeychain = {
        zh: "此平台没有 keychain：请在外壳里 export {}（本向导不保存明文 key）",
        en: "no keychain on this platform: export {} in your shell (this guide never stores a plaintext key)",
        ja: "このプラットフォームには keychain がありません：シェルで {} を export してください（本ガイドは平文キーを保存しません）"
    },
    /// `onboard` 首步：是否从 pi / opencode 导入已有配置（序号）。
    OnboardImportAsk = {
        zh: "是否从已有工具导入配置？1 = pi，2 = opencode，3 = 跳过（回车取消）：",
        en: "Import existing config? 1 = pi, 2 = opencode, 3 = skip (Enter to cancel):",
        ja: "既存ツールの設定をインポートしますか？1 = pi、2 = opencode、3 = スキップ（Enter でキャンセル）:"
    },
    /// `onboard` 导入完成（`{}` = 源工具名）。
    OnboardImportDone = {
        zh: "已从 {} 导入配置到 models.json",
        en: "Imported config from {} into models.json",
        ja: "{} から設定を models.json にインポートしました"
    },
    /// `onboard` 导入失败（`{}` = 原因；不含凭据）。
    OnboardImportFailed = {
        zh: "导入失败：{}",
        en: "Import failed: {}",
        ja: "インポートに失敗しました：{}"
    },
    /// `onboard`：导入源不存在（`{}` = 源路径）。
    OnboardImportMissing = {
        zh: "未找到导入源：{}",
        en: "Import source not found: {}",
        ja: "インポート元が見つかりません：{}"
    },
    /// `onboard` 自定义供应商条目（供应商列表末尾）。
    OnboardCustomProvider = {
        zh: "自定义供应商（Custom provider）",
        en: "Custom provider",
        ja: "カスタムプロバイダー"
    },
    /// `onboard` 自定义供应商：选 api 形态（序号）。
    OnboardAskApi = {
        zh: "选择 API 形态：1 = openai-completions，2 = openai-responses，3 = anthropic-messages：",
        en: "Pick the API shape: 1 = openai-completions, 2 = openai-responses, 3 = anthropic-messages:",
        ja: "API の形を選択：1 = openai-completions、2 = openai-responses、3 = anthropic-messages:"
    },
    /// `onboard` 自定义供应商：填 baseUrl。
    OnboardAskBaseUrl = {
        zh: "填入 baseUrl（不带尾 /v1，例如 https://api.example.com）：",
        en: "Enter baseUrl (without trailing /v1, e.g. https://api.example.com):",
        ja: "baseUrl を入力（末尾の /v1 は付けない。例：https://api.example.com）:"
    },
    /// `onboard` 自定义供应商：填 provider id（空 = 默认 custom）。
    OnboardAskCustomId = {
        zh: "填入 provider 名称（回车 = custom）：",
        en: "Enter a provider name (Enter = custom):",
        ja: "プロバイダー名を入力（Enter = custom）:"
    },
    /// `onboard` 自定义供应商：手填一个模型 id。
    OnboardAskCustomModel = {
        zh: "填入一个模型 id（live 列表拉不到时使用）：",
        en: "Enter one model id (used when the live model list cannot be fetched):",
        ja: "モデル id を入力（live リストを取得できない場合に使用）:"
    },
    /// `onboard` 自定义供应商：baseUrl 非法。
    OnboardBadBaseUrl = {
        zh: "baseUrl 必须是 http(s):// 开头的地址。",
        en: "baseUrl must start with http(s)://.",
        ja: "baseUrl は http(s):// で始まる必要があります。"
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
    /// `--render-gallery`：说明（诊断工具面）。
    HelpFlagRenderGalleryDesc = {
        zh: "渲染画廊：把文档管道每种段落用内置样本真实渲染一遍（人眼验证用；--color 强制色档）",
        en: "Render gallery: render every document paragraph type with built-in samples for visual inspection (--color forces colored mode)",
        ja: "レンダーギャラリー：ドキュメントパイプラインの全段落種別を内蔵サンプルで実際に描画（目視検証用；--color でカラー強制）"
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
    /// `--dangerously-bypass`：说明（#196 M3）。
    HelpFlagDangerouslyBypassDesc = {
        zh: "放宽路径沙盒到全文件系统（fs/search/git 三组可读写 workspace 之外；仅显式旗标启用，启动时打印横幅警告）",
        en: "Relax the path sandbox to the whole filesystem (fs/search/git tools may read/write outside the workspace; only enabled by an explicit flag, with a startup banner warning)",
        ja: "パスサンドボックスをファイルシステム全体に緩和（fs/search/git ツールが workspace 外も読み書き可能；明示的フラグでのみ有効、起動時にバナー警告）"
    },
    /// `--tui-mode`：说明。
    HelpFlagTuiModeDesc = {
        zh: "fullscreen=缺省，备用屏（自绘滚动 / ctrl+shift+f 屏内搜索；退出时 dump transcript 回主屏）；regular=inline 主屏（输出进终端原生 scrollback，终端原生搜索/复制/回滚）",
        en: "fullscreen = default, alternate screen (self-drawn scrolling / ctrl+shift+f in-screen search; dumps the transcript back to the main screen on exit); regular = inline main screen (output goes to the terminal's native scrollback, with native search/copy/scroll-back)",
        ja: "fullscreen=既定、代替画面（自前スクロール / ctrl+shift+f の画面内検索；終了時に transcript を主画面へダンプ）；regular=インライン主画面（出力は端末ネイティブのスクロールバックへ、端末ネイティブの検索/コピー/巻き戻し）"
    },
    /// `--runtime`：说明（#194 CLI-8）。
    HelpFlagRuntimeDesc = {
        zh: "daemon 连接：auto=socket 可达即 attach、不可达走本地（缺省）；spawn=先起 daemon 再 attach；attach=显式要求 attach（不可达 fail-loud 不回落）",
        en: "daemon connection: auto = attach when the socket is reachable, local otherwise (default); spawn = start a daemon first then attach; attach = require attach (fail-loud when unreachable, no silent fallback)",
        ja: "デーモン接続：auto=ソケットが到達可能なら attach、不可達ならローカル（既定）；spawn=先にデーモンを起動してから attach；attach=attach を明示要求（到達不可なら fail-loud、黙ってフォールバックしない）"
    },
    /// **#232 M4**：协议模式下 `RunOnceOutcome.contract` 的诚实占位。
    ProtocolRunContractUnavailable = {
        zh: "（协议模式：run 已在 daemon 内完成；交付契约正文不经 wire 回传）",
        en: "(protocol mode: the run completed inside the daemon; the delivery contract body is not carried over the wire)",
        ja: "（プロトコルモード：run はデーモン内で完了しました。交付契約の本文は wire では返りません）"
    },
    /// **#232 M4**：`--runtime-mode` 说明（TUI 执行核位置）。
    HelpFlagRuntimeModeDesc = {
        zh: "TUI 执行核位置：in-process=进程内直驱（缺省，与今天逐字节一致）；protocol=经协议走 daemon（执行核在 daemon 进程内，关掉 TUI 后 run 继续到终态）",
        en: "where the TUI runs the turn: in-process = drive the core in this process (default, byte-identical to today); protocol = run through the daemon over the wire (the core lives in the daemon, so the run survives closing the TUI)",
        ja: "TUI の実行核の位置：in-process=プロセス内で直接駆動（既定、現状とバイト単位で同一）；protocol=プロトコル経由でデーモンに委譲（実行核はデーモン内にあり、TUI を閉じても run は終局まで継続）"
    },
    /// `--runtime-url`：说明（#194 CLI-8）。
    HelpFlagRuntimeUrlDesc = {
        zh: "attach 目标（unix socket 路径；缺省用缺省 socket）",
        en: "attach target (unix socket path; defaults to the default socket)",
        ja: "attach 先（unix socket パス；既定は既定ソケット）"
    },
    /// `--force`：说明。
    HelpFlagForceDesc = { zh: "--init：已存在的文件也覆盖", en: "--init: overwrite even existing files", ja: "--init：既存ファイルも上書きする" },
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
        zh: "runtime 需要子命令：start | status | stop | restart | logs | dream",
        en: "runtime requires a subcommand: start | status | stop | restart | logs | dream",
        ja: "runtime にはサブコマンドが必要です：start | status | stop | restart | logs | dream"
    },
    /// 未知 `runtime` 子命令。
    ErrUnknownRuntimeSub = {
        zh: "未知 runtime 子命令：{}——可用：start | status | stop | restart | logs | dream",
        en: "unknown runtime subcommand: {} — available: start | status | stop | restart | logs | dream",
        ja: "不明な runtime サブコマンド：{} — 使用可能：start | status | stop | restart | logs | dream"
    },
    /// `auth` 缺子命令（#176 T2）。
    ErrMissingAuthSub = {
        zh: "auth 需要子命令：list | check",
        en: "auth requires a subcommand: list | check",
        ja: "auth にはサブコマンドが必要です：list | check"
    },
    /// `models` 缺子命令（S5/Q15）。
    ErrModelsNeedsSub = {
        zh: "models 需要子命令：sync",
        en: "models requires a subcommand: sync",
        ja: "models にはサブコマンドが必要です：sync"
    },
    /// 未知 `auth` 子命令（#176 T2）。
    ErrUnknownAuthSub = {
        zh: "未知 auth 子命令：{}——可用：list | check",
        en: "unknown auth subcommand: {} — available: list | check",
        ja: "不明な auth サブコマンド：{} — 使用可能：list | check"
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
    /// `--max-items` 值非法（`runtime dream`；须为正整数）。
    ErrBadMaxItems = {
        zh: "--max-items 值非法：{}——须为正整数",
        en: "--max-items has an invalid value: {} — must be a positive integer",
        ja: "--max-items の値が不正：{} — 正の整数が必要です"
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
    /// `mcp.json` 读取失败（#173 M1）。
    ErrMcpConfigRead = {
        zh: "mcp.json 读取失败（{}）：{}",
        en: "failed to read mcp.json ({}): {}",
        ja: "mcp.json の読み取りに失敗しました（{}）：{}"
    },
    /// `mcp.json` 解析错误面（#173 M1——定位到字段；reason = MpkReason 族）。
    MpkReasonJsonParse = {
        zh: "JSON 解析失败：{}",
        en: "failed to parse JSON: {}",
        ja: "JSON の解析に失敗しました：{}"
    },
    MpkReasonServersMissing = {
        zh: "缺失（顶层须为 servers 对象，即 servers 映射形）",
        en: "missing (top level must be a servers object, i.e. a servers mapping)",
        ja: "未検出（トップレベルは servers オブジェクト、つまり servers マッピング形が必要です）"
    },
    MpkReasonServersNotObject = {
        zh: "须为对象（name → 定义）",
        en: "must be an object (name → definition)",
        ja: "オブジェクトである必要があります（name → 定義）"
    },
    MpkReasonNameDomain = {
        zh: "name 不符值域 [A-Za-z0-9._-]（1~128 字符；与 --mcp name 同口径）",
        en: "name violates the value domain [A-Za-z0-9._-] (1-128 chars; same as --mcp name)",
        ja: "name が値域 [A-Za-z0-9._-] 外です（1〜128 文字；--mcp name と同一基準）"
    },
    MpkReasonDefNotObject = {
        zh: "定义须为对象",
        en: "definition must be an object",
        ja: "定義はオブジェクトである必要があります"
    },
    MpkReasonMissing = {
        zh: "缺失（必填）",
        en: "missing (required)",
        ja: "未検出（必須）"
    },
    MpkReasonNotString = {
        zh: "须为字符串",
        en: "must be a string",
        ja: "文字列である必要があります"
    },
    MpkReasonEmpty = {
        zh: "不得为空",
        en: "must not be empty",
        ja: "空にできません"
    },
    MpkReasonNotStringArray = {
        zh: "须为字符串数组",
        en: "must be an array of strings",
        ja: "文字列の配列である必要があります"
    },
    /// 合并警告（AC-2：旗标同名覆盖）。
    MpkFlagOverride = {
        zh: "mcp server「{}」在 mcp.json 与 --mcp 旗标同时声明——旗标覆盖（path {} → {}）",
        en: "mcp server \"{}\" declared in both mcp.json and --mcp flag — flag overrides (path {} → {})",
        ja: "mcp server「{}」が mcp.json と --mcp フラグの両方で宣言されています——フラグが優先されます（path {} → {}）"
    },
    /// 自定义命令发现错误面（#173 M2）。
    CcmdReadDirFail = {
        zh: "commands({}) 读取失败",
        en: "failed to read commands({})",
        ja: "commands({}) の読み取りに失敗しました"
    },
    CcmdNameDomain = {
        zh: "commands/{}: 名称不符值域 [a-z0-9._-]（lowercase）",
        en: "commands/{}: name violates the value domain [a-z0-9._-] (lowercase)",
        ja: "commands/{}: name が値域 [a-z0-9._-] 外です（小文字）"
    },
    CcmdReadFail = {
        zh: "commands/{}: 读取失败：{}",
        en: "commands/{}: failed to read: {}",
        ja: "commands/{}: 読み取りに失敗しました：{}"
    },
    /// prompt 模板发现错误面（#177 T1——与自定义命令同构）。
    TplReadDirFail = {
        zh: "templates({}) 读取失败",
        en: "failed to read templates({})",
        ja: "templates({}) の読み取りに失敗しました"
    },
    TplNameDomain = {
        zh: "templates/{}: 名称不符值域 [a-z0-9._-]（lowercase）",
        en: "templates/{}: name violates the value domain [a-z0-9._-] (lowercase)",
        ja: "templates/{}: name が値域 [a-z0-9._-] 外です（小文字）"
    },
    TplReadFail = {
        zh: "templates/{}: 读取失败：{}",
        en: "templates/{}: failed to read: {}",
        ja: "templates/{}: 読み取りに失敗しました：{}"
    },
    TplAmbiguous = {
        zh: "templates/{}: 两级根同名歧义（{} / {}）——请改名",
        en: "templates/{}: same name in both roots ({}) / ({}) — rename one",
        ja: "templates/{}: 両方のルートに同名が存在します（{} / {}）——名前を変更してください"
    },
    TplNameCollision = {
        zh: "templates/{}: 与内建命令/技能/自定义命令重名——模板不可见（内建优先）",
        en: "templates/{}: name collides with builtin/skill/custom command — template hidden (builtins win)",
        ja: "templates/{}: 内蔵コマンド/スキル/カスタムコマンドと名前が重複しています——テンプレートは非表示です（内蔵が優先）"
    },
    /// `keybindings.json` 解析错误面（#177 T2——定位到条目与字段）。
    KbReasonJsonParse = {
        zh: "JSON 解析失败：{}",
        en: "failed to parse JSON: {}",
        ja: "JSON の解析に失敗しました：{}"
    },
    KbReasonRootNotObject = {
        zh: "顶层须为对象",
        en: "top level must be an object",
        ja: "トップレベルはオブジェクトである必要があります"
    },
    KbReasonBindingsNotObject = {
        zh: "`bindings` 字段须为对象（键=键位串，值=动作名）",
        en: "`bindings` must be an object (key = key chord, value = action name)",
        ja: "`bindings` はオブジェクトである必要があります（キー=キー組み合わせ、値=アクション名）"
    },
    KbReasonEntryNotObject = {
        zh: "绑定「{}」须为字符串（动作名）",
        en: "binding \"{}\" must be a string (action name)",
        ja: "バインド「{}」は文字列である必要があります（アクション名）"
    },
    KbReasonBadKey = {
        zh: "键串「{}」非法（形如 ctrl+shift+f）",
        en: "invalid key string \"{}\" (form: ctrl+shift+f)",
        ja: "キー文字列「{}」が不正です（形式: ctrl+shift+f）"
    },
    KbReasonBadAction = {
        zh: "动作名「{}」未知（bindings 值须为已注册动作）",
        en: "unknown action name \"{}\" (binding values must be registered actions)",
        ja: "アクション名「{}」は未登録です（bindings の値は登録済みアクションである必要があります）"
    },
    /// `hooks.json` 解析错误面（#173 M3——定位到条目与字段）。
    HkReasonJsonParse = {
        zh: "JSON 解析失败：{}",
        en: "failed to parse JSON: {}",
        ja: "JSON の解析に失敗しました：{}"
    },
    HkReasonRootNotObject = {
        zh: "顶层须为对象",
        en: "top level must be an object",
        ja: "トップレベルはオブジェクトである必要があります"
    },
    HkReasonNotArray = {
        zh: "须为数组",
        en: "must be an array",
        ja: "配列である必要があります"
    },
    HkReasonDefNotObject = {
        zh: "定义须为对象",
        en: "definition must be an object",
        ja: "定義はオブジェクトである必要があります"
    },
    HkReasonMissing = {
        zh: "缺失（必填）",
        en: "missing (required)",
        ja: "未検出（必須）"
    },
    HkReasonNotString = {
        zh: "须为字符串",
        en: "must be a string",
        ja: "文字列である必要があります"
    },
    HkReasonNotStringArray = {
        zh: "须为字符串数组",
        en: "must be an array of strings",
        ja: "文字列の配列である必要があります"
    },
    HkReasonEmpty = {
        zh: "不得为空",
        en: "must not be empty",
        ja: "空にできません"
    },
    HkReasonNotNumber = {
        zh: "须为非负整数",
        en: "must be a non-negative integer",
        ja: "非負整数である必要があります"
    },
    HkReasonUnknownEvent = {
        zh: "未知事件名（合法值域：{}）",
        en: "unknown event name (valid domain: {})",
        ja: "不明なイベント名（有効な値域：{}）"
    },
    HkReasonBadPolicy = {
        zh: "须为 ignore 或 inject",
        en: "must be ignore or inject",
        ja: "ignore または inject である必要があります"
    },
    /// hook 执行诊断（stderr 面；fail-loud 不静默）。
    HkFailLine = {
        zh: "[hook] {} 执行失败（{}）：{}",
        en: "[hook] {} failed ({}): {}",
        ja: "[hook] {} の実行に失敗しました（{}）：{}"
    },
    HkInjectNote = {
        zh: "[hook {} 失败：{}]——以上来自 hooks 声明的失败注入（onFailure=inject），供参考修正。",
        en: "[hook {} failed: {}] — injected from hooks declaration (onFailure=inject) for reference.",
        ja: "[hook {} 失敗：{}]——hooks 宣言の失敗注入（onFailure=inject）です。修正の参考にしてください。"
    },
    HkFailEmptyCommand = {
        zh: "hook 命令为空",
        en: "hook command is empty",
        ja: "hook コマンドが空です"
    },
    HkFailSpawn = {
        zh: "spawn 失败：{}",
        en: "failed to spawn: {}",
        ja: "spawn に失敗しました：{}"
    },
    HkFailExitCode = {
        zh: "退出码 {}",
        en: "exit code {}",
        ja: "終了コード {}"
    },
    HkFailTimeout = {
        zh: "超时 {}ms",
        en: "timeout after {}ms",
        ja: "{}ms でタイムアウト"
    },
    HkFailWait = {
        zh: "wait 失败：{}",
        en: "failed to wait: {}",
        ja: "wait に失敗しました：{}"
    },
    /// 工具暴露治理错误面（#174）。
    ExpReasonNotObject = {
        zh: "须为对象（工具名 → 档位）",
        en: "must be an object (tool name → exposure)",
        ja: "オブジェクトである必要があります（ツール名 → 露出レベル）"
    },
    ExpReasonNotString = {
        zh: "{} 的值须为字符串",
        en: "value of {} must be a string",
        ja: "{} の値は文字列である必要があります"
    },
    ExpReasonUnknownValue = {
        zh: "{} 的档位 {} 不符值域（合法：{}）",
        en: "exposure of {} is {} — not in domain (valid: {})",
        ja: "{} の露出レベル {} は値域外です（有効：{}）"
    },
    ExpPromptOverLimit = {
        zh: "工具段大小 {} 字符超过阈值 {}（fail-closed——请提高 tools.promptCharsLimit 或把更多工具设为 deferred）",
        en: "tools prompt section is {} chars, over the limit {} (fail-closed — raise tools.promptCharsLimit or mark more tools deferred)",
        ja: "ツールセクションが {} 文字でしきい値 {} を超えました（fail-closed——tools.promptCharsLimit を上げるか、より多くのツールを deferred にしてください）"
    },
    ExpSearchNoHit = {
        zh: "未检索到匹配「{}」的 deferred 工具（当前索引 {} 项）——可换关键词或确认该能力是否未接入。",
        en: "no deferred tool matches \"{}\" (index has {} entries) — try other keywords or confirm the capability exists.",
        ja: "「{}」に一致する deferred ツールは見つかりませんでした（インデックス {} 件）——キーワードを変えるか、能力が未接続か確認してください。"
    },
    ExpSearchHitLoaded = {
        zh: "「{}」已加载，可直接调用——{}",
        en: "\"{}\" loaded and callable now — {}",
        ja: "「{}」をロードしました、すぐ呼び出せます——{}"
    },
    ExpSearchHitAlready = {
        zh: "「{}」已在工具表中——{}",
        en: "\"{}\" is already in the tool list — {}",
        ja: "「{}」は既にツール一覧にあります——{}"
    },
    ExpSearchHitTruncated = {
        zh: "命中 {} 条，本次仅加载前 {} 条（未加载的未注入）——请用更精确的关键词再检索。",
        en: "{} matches; only the first {} were loaded this time (the rest are not injected) — search again with more specific keywords.",
        ja: "{} 件ヒットしましたが、今回ロードしたのは先頭 {} 件のみです（残りは注入されません）——より具体的なキーワードで再検索してください。"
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
    /// **backlog-model-auto-toggle S5**：`--model auto` 落盘 `decision.enabled=true` 失败。
    ErrModelAutoWriteFailed = {
        zh: "「--model auto」写入 decision.enabled 失败：{}",
        en: "`--model auto` failed to write decision.enabled: {}",
        ja: "「--model auto」の decision.enabled 書き込みに失敗：{}"
    },
    /// **backlog-model-auto-toggle S5**：`--model auto` 不可用（decision 未配好）。
    ErrModelAutoNeedsDecision = {
        zh: "--model auto 不可用：config.json 缺少 {}（需同时配好 decision.model 与 decision.low）",
        en: "--model auto unavailable: config.json is missing {} (needs both decision.model and decision.low)",
        ja: "--model auto 利用不可: config.json に {} がありません（decision.model と decision.low の両方が必要です）"
    },
    /// **backlog-model-auto-toggle S5（D13）**：`--provider` 与 `--model auto` 同用。
    ErrModelAutoWithProvider = {
        zh: "--provider 不能与 --model {} 同用（auto 是开路由旗标，不是模型名，无 provider 语义）",
        en: "--provider cannot be combined with --model {} (auto is the routing switch flag, not a model name, so it has no provider)",
        ja: "--provider は --model {} と併用できません（auto はルーティング有効化フラグでモデル名ではないため）"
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
    /// 首次运行（TUI / `-p`）：`config.json` 或 `models.json` 缺失时**询问**是否创建默认配置。
    ///
    /// `{}` = 缺失文件路径（逗号分隔）。只在**交互终端**（stdin 与 stderr 均为 TTY）才问；
    /// 非交互环境保持既有 fail-loud 行为（不询问、不写盘）。提示与回答都走 stderr/stdin，
    /// 不占用 `-p` 的 stdout（机器可读面）。
    AutoInitPrompt = {
        zh: "未找到 {} —— 是否现在创建默认配置？[y/N] ",
        en: "{} not found — create the default configuration now? [y/N] ",
        ja: "{} が見つかりません——今すぐデフォルト設定を作成しますか？[y/N] "
    },
    /// 首次运行向导：用户取消（或 EOF）⇒ 退出，提示之后可显式 `onboard` / `--init`。
    AutoInitDeclined = {
        zh: "未初始化：已退出。之后可运行 `soxbot onboard` 完成引导，或 `soxbot --init` 创建默认配置。",
        en: "not initialized: exiting. Run `soxbot onboard` later to finish setup, or `soxbot --init` for the default files.",
        ja: "未初期化：終了します。後で `soxbot onboard` でセットアップを完了するか、`soxbot --init` でデフォルト設定を作成できます。"
    },
    /// 首次运行向导未完成（TUI 面）：**不启 runtime、不进备用屏**，直接一行退出。
    AutoInitAbortedTui = {
        zh: "soxbot: 引导未完成，未启动（之后可运行 `soxbot onboard` 或 `soxbot --init`）。",
        en: "soxbot: setup was not completed, so nothing was started (run `soxbot onboard` or `soxbot --init` later).",
        ja: "soxbot: セットアップが完了していないため起動しません（後で `soxbot onboard` または `soxbot --init` を実行してください）。"
    },
    /// 首次运行（TUI / `-p`）：`config.json` 或 `models.json` 缺失时，**交互终端**直接进入
    /// onboard 向导（不再是 `[y/N]` 询问是否创建默认模板）。提示与向导输出一律走 stderr，
    /// 不占用 `-p` 的 stdout（机器可读面）。
    AutoInitEnterOnboard = {
        zh: "未找到 {} —— 先完成引导（选供应商 → 登录 → 默认模型）。",
        en: "{} not found — let's finish setup first (provider → sign in → default model).",
        ja: "{} が見つかりません——まずセットアップを完了しましょう（プロバイダー → ログイン → 既定モデル）。"
    },
    /// 首次运行：onboard 向导写盘成功后的一行提示（`{}` = 配置根目录）。
    AutoInitCreated = {
        zh: "引导完成：{}。正在进入 soxbot…",
        en: "setup complete: {}. starting soxbot…",
        ja: "セットアップ完了：{}。soxbot を起動しています…"
    },
    /// 首次运行：检测到配置文件存在但**没有可用 provider**（默认模型选不出来/
    /// 凭据解析不了）⇒ 提示进入向导重选。`{}` = 失败原因（与运行时同源报文）。
    AutoInitProviderUnusable = {
        zh: "当前默认配置不可用（{}）——重新引导选择可用的供应商？[Y/n] ",
        en: "the current default configuration is unusable ({}) — run setup again to pick a working provider? [Y/n] ",
        ja: "現在のデフォルト設定は利用できません（{}）——セットアップをやり直して利用可能なプロバイダーを選びますか？[Y/n] "
    },
    /// `--init`：roles 示例 sidecar 的**说明行**（示例文件本身是纯注释英文，见
    /// `init::ROLE_EXAMPLE_TOML`；此处只解释「它不是角色，要改名才生效」）。
    InitRoleExampleHint = {
        zh: "提示：roles 示例已就位（纯注释模板，不构成角色）——复制为 <name>.toml 并配同名 <name>.md 才会生效；开派生需取消注释 can_delegate = true",
        en: "note: a roles example is in place (comment-only template, not a role) — copy it to <name>.toml next to a same-named <name>.md to activate; uncomment can_delegate = true to allow delegate spawning",
        ja: "ヒント：roles のサンプルを配置しました（コメントのみのテンプレートで、ロールではありません）——<name>.toml に複製し、同名の <name>.md と揃えて初めて有効になります。delegate 派生には can_delegate = true のコメント解除が必要です"
    },
    /// 逐文件结果动词：`forced`（`--force` 覆写，原文件存 `.bak`）。
    InitVerForced = {
        zh: "forced（--force 覆写，原文件存 .bak）",
        en: "forced (--force overwrite, the original is saved as .bak)",
        ja: "forced（--force で上書き、元ファイルは .bak として保存）"
    },
    /// `--init`：用户文档已落盘的一行提示（S9 / D10=A）。`{}` = 文档目录路径。
    InitDocsHint = {
        zh: "提示：用户文档已就位（6 篇，离线可读）——目录 {}",
        en: "note: user docs are in place (6 files, readable offline) — directory {}",
        ja: "ヒント：ユーザー向けドキュメントを配置しました（6 篇、オフラインで参照可能）——ディレクトリ {}"
    },
    /// 启动期同步用户文档失败的**一行告警**（不阻断启动）。`{}` = 路径 + 底层原因。
    DocsSyncWarn = {
        zh: "⚠ 用户文档未能写入（{}）——不影响使用；可稍后重试或检查权限",
        en: "⚠ could not write user docs ({}) — not blocking; retry later or check permissions",
        ja: "⚠ ユーザー向けドキュメントを書き込めませんでした（{}）——利用には影響しません。後で再試行するか権限を確認してください"
    },
    /// `HOME` 未设置。
    InitHomeUnset = {
        zh: "HOME 未设置——无法确定运行时目录",
        en: "HOME is not set: cannot determine the runtime directory",
        ja: "HOME が未設定：ランタイムディレクトリを特定できません"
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
    /// `update self`：指向**真实可用**的升级渠道（安装器，拉 latest 并校验 SHA-256）。
    ///
    /// 2026-12 修正：旧文案写 `brew upgrade soxbot / cargo install soxbot-cli`，实测两者
    /// 都不存在（crates.io 404、brew formula 404、tap 仓库 404）——面上承诺做不到 = 撒谎。
    /// 唯一可用渠道是 `https://sox.bot/install.sh`（实测 200，与仓库 `web/install/install.sh`
    /// 逐字节相同，解析 releases/latest 并做 SHA-256 校验）。
    UpdateSelfManager = {
        zh: "升级渠道：重跑安装器 curl -fsSL https://sox.bot/install.sh | sh（拉取 latest 并校验 SHA-256）",
        en: "to upgrade, re-run the installer: curl -fsSL https://sox.bot/install.sh | sh (fetches latest, verifies SHA-256)",
        ja: "更新するには、インストーラを再実行してください：curl -fsSL https://sox.bot/install.sh | sh（latest を取得し SHA-256 を検証）"
    },
    /// 启动版本检查：远端有更新的发布时推一行（只在这一态推；离线/已最新静默）。
    RtInstVersionCheckHint = {
        zh: "有新版本 {}（当前 {}）：重跑安装器升级 curl -fsSL https://sox.bot/install.sh | sh",
        en: "new release {} available (you have {}): re-run the installer to upgrade: curl -fsSL https://sox.bot/install.sh | sh",
        ja: "新バージョン {} が利用可能です（現在 {}）：インストーラを再実行して更新してください：curl -fsSL https://sox.bot/install.sh | sh"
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
    /// `runtime start`：锁已取得（#194 T1：daemon 常驻 serve，SIGTERM/ctrl_c 停机）。
    RuntimeLockAcquired = {
        zh: "runtime：锁已取得（{}）。服务循环已启动（常驻，SIGTERM/ctrl+c 停机）。",
        en: "runtime: lock acquired ({}). Service loop started (resident; stop with SIGTERM/ctrl+c).",
        ja: "runtime：ロックを取得しました（{}）。サービスループを開始しました（常駐、SIGTERM/ctrl+c で停止）。"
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
    /// TUI 启动：自动拉起 runtime 成功（锁已取得；TUI 进程自身**不起** daemon 服务循环，
    /// 只有 `runtime start` / `-p --runtime spawn` 才起 —— 见 `BootstrapAction::StartThenEnter`）。
    TuiRuntimeStartedLocal = {
        zh: "（runtime 已自动拉起：锁已取得；当前 TUI 以本地模式运行——daemon 服务循环由 `soxbot runtime start` 启动）",
        en: "(runtime was started automatically: lock acquired; this TUI runs locally — start the daemon service loop with `soxbot runtime start`)",
        ja: "（runtime を自動起動しました：ロックを取得済み。現在の TUI はローカルモードで動作します——daemon のサービスループは `soxbot runtime start` で起動）"
    },
    /// TUI：runtime 已在运行（attach）。
    TuiRuntimeAttached = {
        zh: "（runtime 已在运行：attach）",
        en: "(runtime is already running: attach)",
        ja: "（runtime はすでに実行中：attach）"
    },
    /// **#232 M4**：`--runtime-mode protocol` 但 daemon 不可达（fail-loud，不静默回落 in-process）。
    TuiProtocolNeedsDaemon = {
        zh: "──runtime-mode protocol 需要可达的 daemon：socket 不可达（先 `soxbot runtime start`；或去掉该旗标走 in-process）",
        en: "--runtime-mode protocol needs a reachable daemon: the socket is unreachable (run `soxbot runtime start` first, or drop the flag to stay in-process)",
        ja: "──runtime-mode protocol には到達可能なデーモンが必要です：ソケットに到達できません（先に `soxbot runtime start`、または旗標を外して in-process で実行）"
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
    /// **业主诉求②（2026-10-28）**：可见思考块的**块头行**——每个思考块首行标注类别，
    /// 长推理与正文才能一眼分清（pi 无此行；差异登记：超出 pi 的信息，不占正文流）。
    ///
    /// ★ 与折叠标签（`TuiThinkingLabel*`）是**两行两用途**：块头常驻块首、折叠标签只在
    ///   `ctrl+t` 收起时占 1 行。括注 `Reasoning` 三语同形（类别词不翻译，与
    ///   `thinking`/`reasoning` 的英文界面惯例一致；zh 面主体仍是「思考」）。
    TuiThinkingBlockHeader = {
        zh: "思考 (Reasoning)",
        en: "Thinking (Reasoning)",
        ja: "推論 (Reasoning)"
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
        zh: "模型配置无效（{}）：provider「{}」的 api=\"{}\" 不受支持（可用：openai-completions / anthropic-messages / azure-openai）",
        en: "invalid model config ({}): provider \"{}\" has unsupported api=\"{}\" (available: openai-completions / anthropic-messages / azure-openai)",
        ja: "モデル設定が無効（{}）：provider「{}」の api=\"{}\" は未対応（利用可能: openai-completions / anthropic-messages / azure-openai）"
    },
    /// models.json：`thinkingMode` 非法（值域 budget|adaptive）。
    ProvErrConfigInvalidThinkingMode = {
        zh: "模型配置无效（{}）：provider「{}」的模型「{}」 thinkingMode=「{}」非法，可用值：budget | adaptive",
        en: "invalid model config ({}): model \"{}/{}\" thinkingMode=\"{}\" is invalid; allowed: budget | adaptive",
        ja: "モデル設定が無効（{}）：provider「{}」のモデル「{}」 thinkingMode=「{}」は不正です。使用可能な値：budget | adaptive"
    },
    /// models.json：`role` 非法（值域 execution|decision；decision-model D1）。
    ProvErrConfigInvalidRole = {
        zh: "模型配置无效（{}）：provider「{}」的模型「{}」 role=「{}」非法，可用值：execution | decision",
        en: "invalid model config ({}): model \"{}/{}\" role=\"{}\" is invalid; allowed: execution | decision",
        ja: "モデル設定が無効（{}）：provider「{}」のモデル「{}」 role=「{}」は不正です。使用可能な値：execution | decision"
    },
    /// models.json：azure-openai 缺 `apiVersion`（#176 T3 fail-loud）。
    ProvErrConfigMissingApiVersion = {
        zh: "模型配置无效（{}）：provider「{}」的 api=\"azure-openai\" 必须显式声明 apiVersion（如 \"2024-10-21\"）",
        en: "invalid model config ({}): provider \"{}\" with api=\"azure-openai\" must declare apiVersion explicitly (e.g. \"2024-10-21\")",
        ja: "モデル設定が無効（{}）：provider「{}」の api=\"azure-openai\" には apiVersion の明示が必要です（例: \"2024-10-21\"）"
    },
    /// models.json：api 已识别但传输层未实现（#176 T3 分批裁定：bedrock/vertex 签名链后续批次）。
    ProvErrConfigApiNotImplemented = {
        zh: "模型配置无效（{}）：provider「{}」的 api=\"{}\" 已识别但传输层未实现（bedrock/vertex 属后续批次，见 Issue #176）",
        en: "invalid model config ({}): provider \"{}\" has api=\"{}\" which is recognized but its transport is not implemented yet (bedrock/vertex are a later batch, see Issue #176)",
        ja: "モデル設定が無効（{}）：provider「{}」の api=\"{}\" は認識されていますが、トランスポート未実装です（bedrock/vertex は後続バッチ、Issue #176 参照）"
    },
    /// 运行期 transport 不可达防御臂（bedrock/vertex；#176 T3 分批裁定）。
    RtRunTransportNotImplemented = {
        zh: "provider「{}」的 api=\"{}\" 传输层未实现（bedrock/vertex 属后续批次，见 Issue #176）",
        en: "transport for provider \"{}\" api=\"{}\" is not implemented yet (bedrock/vertex are a later batch, see Issue #176)",
        ja: "provider「{}」の api=\"{}\" のトランスポートは未実装です（bedrock/vertex は後続バッチ、Issue #176 参照）"
    },
    /// models.json：`auth` 是 oauth 但缺 `account`（S2 / D8）。
    ProvErrConfigAuthMissingAccount = {
        zh: "模型配置无效（{}）：provider「{}」的 auth.kind=\"oauth\" 必须给出 account（凭据条目名）",
        en: "invalid model config ({}): provider \"{}\" has auth.kind=\"oauth\" but no account (the credential entry name)",
        ja: "モデル設定が無効（{}）：provider「{}」の auth.kind=\"oauth\" には account（認証情報の項目名）が必要です"
    },
    /// models.json：`apiKey` 与 `auth` 同时声明（互斥，S2 / D8）。
    ProvErrConfigAuthConflict = {
        zh: "模型配置无效（{}）：provider「{}」同时声明了 apiKey 与 auth（二者互斥，只能选一个）",
        en: "invalid model config ({}): provider \"{}\" declares both apiKey and auth (they are mutually exclusive; pick one)",
        ja: "モデル設定が無効（{}）：provider「{}」は apiKey と auth を同時に宣言しています（排他・どちらか一方）"
    },
    /// models.json：provider 缺 `baseUrl`。
    ProvErrConfigMissingBaseUrl = {
        zh: "模型配置无效（{}）：provider「{}」缺 baseUrl",
        en: "invalid model config ({}): provider \"{}\" is missing baseUrl",
        ja: "モデル設定が無効（{}）：provider「{}」に baseUrl がありません"
    },
    /// models.json：非本地 `baseUrl` 不是 https（凭据与 prompt 会明文过网）。
    ProvErrConfigInsecureBaseUrl = {
        zh: "模型配置无效（{}）：provider「{}」的 baseUrl「{}」不是 https——非本地端点必须用 https（仅 localhost / 127.0.0.1 / ::1 例外，本地 mock 与自托管模型）",
        en: "invalid model config ({}): provider \"{}\" baseUrl \"{}\" is not https — non-local endpoints must use https (only localhost / 127.0.0.1 / ::1 are exempt, for local mocks and self-hosted models)",
        ja: "モデル設定が無効（{}）：provider「{}」の baseUrl「{}」が https ではありません——ローカル以外の端点は https 必須です（localhost / 127.0.0.1 / ::1 のみ例外、ローカル mock と自ホスト模型）"
    },
    /// models.json：`baseUrl` 不是可解析的 url（fail-closed，不猜）。
    ProvErrConfigMalformedBaseUrl = {
        zh: "模型配置无效（{}）：provider「{}」的 baseUrl「{}」不是可解析的 URL（需要 http(s)://host[:port][/path] 形态）",
        en: "invalid model config ({}): provider \"{}\" baseUrl \"{}\" is not a parseable URL (expected http(s)://host[:port][/path])",
        ja: "モデル設定が無効（{}）：provider「{}」の baseUrl「{}」は解析可能な URL ではありません（http(s)://host[:port][/path] の形が必要）"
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
    /// 流内 error 对象（S1）：`{}` = api 名，`{}` = 归类名，`{}` = 上游给的类型/消息摘要。
    ProvErrStreamError = {
        zh: "上游在流内报错（{}）：{}——{}",
        en: "the upstream reported an error inside the stream ({}): {} — {}",
        ja: "上流がストリーム内でエラーを報告しました（{}）：{}——{}"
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
    /// 响应回显的 model 与请求的 model 不符（上游换了模型／中转平台）。
    ProvErrModelMismatch = {
        zh: "上游回的模型与请求不符：请求「{}」，响应「{}」——建议：确认 models.json 里的模型名，以及该 provider 是否被中转/替换（此轮已中止，未采信该响应的内容）",
        en: "the upstream answered with a different model than requested: asked for \"{}\", got \"{}\" — advice: confirm the model name in models.json, and whether this provider is proxied or swapped (the turn was aborted; its content was not trusted)",
        ja: "上流が返したモデルが要求と一致しません：要求「{}」、応答「{}」——対処：models.json のモデル名と、この provider が中継・差し替えされていないかを確認してください（このターンは中止され、応答内容は採用していません）"
    },
    /// 用户取消流式响应（#228）。
    ProvErrCancelled = {
        zh: "流式响应已被用户取消",
        en: "the streaming response was cancelled by the user",
        ja: "ストリーミング応答はユーザーによってキャンセルされました"
    },
    /// profile fallback 引用了未声明的 profile（S5）。
    ProfErrUnknownRef = {
        zh: "profile `{}`：fallback 引用了未声明的 profile `{}`",
        en: "profile `{}`: fallback references an undeclared profile `{}`",
        ja: "プロファイル `{}`：fallback が未宣言のプロファイル `{}` を参照しています"
    },
    /// profile fallback 链自引用（S5）。
    ProfErrSelfLoop = {
        zh: "profile `{}`：fallback 链自引用",
        en: "profile `{}`: fallback chain references itself",
        ja: "プロファイル `{}`：fallback チェーンが自己参照しています"
    },
    /// profile fallback 链成环（S5）。
    ProfErrCycle = {
        zh: "profile `{}`：fallback 链成环（{}）",
        en: "profile `{}`: fallback chain forms a cycle ({})",
        ja: "プロファイル `{}`：fallback チェーンが循環しています（{}）"
    },
    /// profile 的 provider/model 不在 models.json（S5）。
    ProfErrUnknownTarget = {
        zh: "profile `{}`：provider `{}` / model `{}` 不存在于 models.json",
        en: "profile `{}`: provider `{}` / model `{}` does not exist in models.json",
        ja: "プロファイル `{}`：provider `{}` / model `{}` が models.json に存在しません"
    },
    /// task 的 profile 覆盖引用了未声明的 profile（S5）。
    ProfErrUnknownTaskProfile = {
        zh: "task `{}`：profile 覆盖引用了未声明的 profile `{}`",
        en: "task `{}`: profile override references an undeclared profile `{}`",
        ja: "タスク `{}`：profile オーバーライドが未宣言のプロファイル `{}` を参照しています"
    },
    /// `models sync`：目录响应不是合法 JSON（S5）。
    SyncErrBadJson = {
        zh: "目录响应不是合法 JSON：{}",
        en: "catalog response is not valid JSON: {}",
        ja: "カタログ応答が有効な JSON ではありません：{}"
    },
    /// `models sync`：目录响应形状不对（S5）。
    SyncErrBadShape = {
        zh: "目录响应形状不对：{}",
        en: "catalog response has an unexpected shape: {}",
        ja: "カタログ応答の形式が不正です：{}"
    },
    /// `models sync`：目录为空（S5）。
    SyncErrEmptyCatalog = {
        zh: "目录为空（0 个模型）——疑似平台异常，不产出片段",
        en: "catalog is empty (0 models) — suspected platform anomaly, no fragment produced",
        ja: "カタログが空です（0 モデル）——プラットフォーム異常の疑いあり、断片は生成しません"
    },
    /// `models sync`：目录拉取失败（S5，无网络 fail-closed）。
    SyncErrNetwork = {
        zh: "目录拉取失败（无网络 fail-closed）：{}",
        en: "catalog fetch failed (fail-closed without network): {}",
        ja: "カタログ取得に失敗（ネットワークなしでは fail-closed）：{}"
    },
    /// `models sync`：无法读 models.json（S5）。
    SyncErrCannotReadModels = {
        zh: "无法读 models.json（{}）——或用 --url 显式指定目录地址",
        en: "cannot read models.json ({}) — or pass --url to specify the catalog address explicitly",
        ja: "models.json を読み込めません（{}）——または --url でカタログアドレスを明示指定してください"
    },
    /// `models sync`：provider 数不为 1，无法唯一确定目录地址（S5）。
    SyncErrAmbiguousProvider = {
        zh: "models.json 有 {} 个 provider，无法唯一确定目录地址——用 --url 指定",
        en: "models.json has {} providers; the catalog address is ambiguous — pass --url",
        ja: "models.json に {} 個の provider があり、カタログアドレスを一意に決められません——--url を指定してください"
    },
    /// `models sync`：provider 缺 baseUrl（S5）。
    SyncErrMissingBaseUrl = {
        zh: "provider 缺 baseUrl——用 --url 指定目录地址",
        en: "provider has no baseUrl — pass --url to specify the catalog address",
        ja: "provider に baseUrl がありません——--url でカタログアドレスを指定してください"
    },
    /// `models sync`：片段写入失败（S5）。
    SyncErrWriteFailed = {
        zh: "写片段失败：{}",
        en: "failed to write the fragment: {}",
        ja: "断片の書き込みに失敗しました：{}"
    },
    /// `models sync` 成功写出片段（S5）。
    SyncDoneWritten = {
        zh: "候选片段已写入 {}（人工审阅后合并进 models.json）",
        en: "candidate fragment written to {} (review manually, then merge into models.json)",
        ja: "候補断片を {} に書き込みました（手動レビュー後に models.json へマージしてください）"
    },
    /// Jev 应答缺 answers 对象（#197 T1）。
    JevErrNoAnswers = {
        zh: "Jev 应答缺 answers 对象",
        en: "Jev response is missing the answers object",
        ja: "Jev 応答に answers オブジェクトがありません"
    },
    /// Jev 应答缺 decision.choice（#197 T1）。
    JevErrNoChoice = {
        zh: "Jev 应答缺 decision.choice",
        en: "Jev response is missing decision.choice",
        ja: "Jev 応答に decision.choice がありません"
    },
    /// Jev 应答缺 any_option_fits.noul（#197 T1）。
    JevErrNoNoul = {
        zh: "Jev 应答缺 any_option_fits.noul",
        en: "Jev response is missing any_option_fits.noul",
        ja: "Jev 応答に any_option_fits.noul がありません"
    },
    /// Jev 应答非 JSON（`{}` = serde reason，原样）。
    JevErrNotJson = {
        zh: "Jev 应答非 JSON：{}",
        en: "Jev response is not JSON: {}",
        ja: "Jev 応答が JSON ではありません：{}"
    },
    /// #197 T2 / decision-model D2：`decision.low` 非 provider/model 形式（装配拒绝）。
    RtCfgJevCheapModelSpecMalformed = {
        zh: "decision.low「{}」不是 provider/model 形式",
        en: "decision.low \"{}\" is not in provider/model form",
        ja: "decision.low「{}」は provider/model 形式ではありません"
    },
    /// #197 T2 / R2 / D2：low 无工具能力（装配拒绝，不静默降级）。
    RtCfgJevCheapModelNoTools = {
        zh: "decision.low「{}」不支持工具调用（supports_tools=false）——工具轮需要工具面，请换具备能力的模型",
        en: "decision.low \"{}\" does not support tool calling (supports_tools=false) — tool rounds need a tool-capable model; choose another",
        ja: "decision.low「{}」はツール呼び出し非対応（supports_tools=false）——ツールラウンドにはツール対応モデルが必要です"
    },
    /// decision-model D1：决策模型未标 role="decision"（装配拒绝）。
    RtCfgDecisionModelRoleMissing = {
        zh: "决策模型「{}」未在 models.json 标记 role=\"decision\"——请给该模型加 role 字段",
        en: "decision model \"{}\" is not marked role=\"decision\" in models.json — add the role field to that model",
        ja: "判定モデル「{}」が models.json で role=\"decision\" と未登録です——該当モデルに role を追加してください"
    },
    /// decision-model S3：装配失败 warning（TUI/journal 呈现；`{}` = 装配错误原文）。
    TuiEvIntentRoutedDisabled = {
        zh: "意图路由已禁用（{}）——本轮起回落主力模型",
        en: "intent routing disabled ({}): falling back to the primary model",
        ja: "意図ルーティング無効（{}）——主力モデルへフォールバックします"
    },
    /// #197 T2：`intent-route` journal 行（诊断面；不含用户消息文本；字段序固定，
    /// 机器可读面——三语措辞不同但字段语义一致）。
    JevRouteJournal = {
        zh: "状态={} 概率={} 目标={}{}",
        en: "state={} prob={} target={}{}",
        ja: "状態={} 確率={} 対象={}{}"
    },
    /// #197 T2：`intent-route` journal 行的证据片段（F1 0.9.0 评审：标签入表；
    /// 空 error 时调用方不取本键，不会出现孤立标签）。
    JevRouteEvidence = {
        zh: " 证据={}",
        en: " evidence={}",
        ja: " 証拠={}"
    },
    /// F1（0.9.0 评审）：daemon 启动清扫残留 TUI socket 的提示行。
    RuntimeStalePeerSwept = {
        zh: "soxbot runtime: 已清扫 {} 个残留 TUI socket",
        en: "soxbot runtime: swept {} stale TUI socket(s)",
        ja: "soxbot runtime: 残存 TUI socket {} 件を掃除しました"
    },
    /// #223 收尾（ADR-129）：运行时根目录权限收紧失败（FAT/网络盘可能不支持 chmod）。
    RuntimeRootChmodFailed = {
        zh: "soxbot: 警告：无法把 {} 收紧到 0700（{}）——同机其他用户可能能连 daemon",
        en: "soxbot: warning: could not tighten {} to 0700 ({}) — other local users may reach the daemon",
        ja: "soxbot: 警告: {} を 0700 に絞れません（{}）——同一マシンの他ユーザーが daemon に接続できる可能性があります"
    },
    /// decision-model D2：`decision.threshold` 超界（0.0..=1.0 之外；fail-closed）。
    RtCfgDecisionThresholdInvalid = {
        zh: "decision.threshold 的值「{}」非法——合法：0.0 ..= 1.0",
        en: "decision.threshold value \"{}\" is invalid — valid: 0.0 ..= 1.0",
        ja: "decision.threshold の値「{}」が不正——有効：0.0 ..= 1.0"
    },
    /// decision-model D2：`decision.timeoutMs` 为 0（超时旋钮 0 = 每轮必超时，fail-closed）。
    RtCfgDecisionTimeoutZero = {
        zh: "decision.timeoutMs 必须为正整数（0 会让每轮路由必然超时）",
        en: "decision.timeoutMs must be a positive integer (0 would make every routing decision time out)",
        ja: "decision.timeoutMs は正の整数である必要があります（0 は毎回タイムアウトします）"
    },
    /// decision-model D2：`decision.low` 缺失或为空（enabled=true 时必需；fail-closed）。
    RtCfgDecisionLowEmpty = {
        zh: "decision.enabled=true 时必须配置 decision.low（models.json 已有模型，须支持工具调用）",
        en: "decision.low is required when decision.enabled=true (a models.json model that supports tool calling)",
        ja: "decision.enabled=true の場合、decision.low が必要です（models.json の既存モデル、ツール呼び出し対応）"
    },
    /// 3tier D4：midThreshold < threshold（序错 ⇒ mid 档永不命中；fail-closed）。
    RtCfgDecisionMidThresholdBelowThreshold = {
        zh: "decision.midThreshold（{}）不得小于 decision.threshold（{}）——否则 mid 档永不命中",
        en: "decision.midThreshold ({}) must not be below decision.threshold ({}) — otherwise mid can never be hit",
        ja: "decision.midThreshold（{}）は decision.threshold（{}）未満にできません——mid が一切ヒットしなくなります"
    },
    /// 3tier 2A：mid 指配的模型无工具面（同 low 的 #197 R2 判例；fail-open warning）。
    RtCfgDecisionMidNoTools = {
        zh: "decision.mid 指向的模型「{}」不支持工具调用（supports_tools=false）——路由禁用",
        en: "decision.mid model \"{}\" does not support tool calling (supports_tools=false) — routing disabled",
        ja: "decision.mid のモデル「{}」はツール呼び出し非対応（supports_tools=false）——ルーティング無効"
    },
    /// 3tier D2 补遗：显式 high 指配的模型无工具面（同 mid/low 判例；fail-open warning）。
    RtCfgDecisionHighNoTools = {
        zh: "decision.high 指向的模型「{}」不支持工具调用（supports_tools=false）——路由禁用",
        en: "decision.high model \"{}\" does not support tool calling (supports_tools=false) — routing disabled",
        ja: "decision.high のモデル「{}」はツール呼び出し非対応（supports_tools=false）——ルーティング無効"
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
    /// **TUI 启动时 MCP 组起不来 ⇒ 降级进 TUI**（业主实测回流 2026-12）：
    /// 旧实现 `exit(1)` ⇒ 任一 MCP server 握手失败就进不去 TUI（典型：`uvx` 首次拉包
    /// 超 10s 握手窗口）——「更新后第一次进不去、第二次可以」即是它。
    /// 现在打一行警告并继续（该组 MCP 工具本次不可用，其余能力照常）。
    McpStartupDegraded = {
        zh: "⚠ MCP 未就绪（{}）——本次跳过该组工具，其余照常；修好 mcp.json 或重启后可恢复\n",
        en: "⚠ MCP not ready ({} ) — its tools are skipped this run, everything else works; fix mcp.json or restart to recover\n",
        ja: "⚠ MCP 未準備（{}）— 今回このグループのツールはスキップ、他は通常どおり；mcp.json を直すか再起動で復帰\n"
    },
    /// MCP 注记行（`/view-prompt` 面）：`注记：MCP：{已渲染的警告体}\n`。
    McpNoteLine = {
        zh: "注记：MCP：{}\n",
        en: "note: MCP: {}\n",
        ja: "注記：MCP：{}\n"
    },
    /// #196 M3（Q3A）：`--dangerously-bypass` 启动横幅（stderr；防误触——
    /// fs/search/git 三组沙盒放宽到全文件系统，风险须在启动时明示）。
    DangerousBypassWarn = {
        zh: "警告：--dangerously-bypass 已启用——路径沙盒已放宽到全文件系统（fs/search/git 三组工具可读写 workspace 之外），请确认你在受信任的环境下操作。",
        en: "warning: --dangerously-bypass is enabled - the path sandbox is relaxed to the whole filesystem (fs/search/git tools can read and write outside the workspace). Make sure you trust this environment.",
        ja: "警告：--dangerously-bypass が有効——パスサンドボックスはファイルシステム全体に緩和されました（fs/search/git ツールが workspace 外も読み書き可能）。信頼できる環境でのみ使用してください。"
    },

    // ───────────────────────── 上下文压缩提示（T4；同链两处） ─────────────────────────
    /// M1 提示行（`tui_bridge`）：`📦 已压缩（{}→{} token，保留 {} 条）`。
    CompactDoneBrief = {
        zh: "📦 已压缩（{}→{} token，保留 {} 条）",
        en: "📦 compacted ({}→{} tokens, {} messages kept)",
        ja: "📦 圧縮しました（{}→{} token、{} 件を保持）"
    },
    /// #171 T1：steer 插话注入提示行（`tui_bridge`）：`↪ 插话已注入下一轮：{}`。
    TuiSteerInjected = {
        zh: "↪ 插话已注入下一轮：{}",
        en: "↪ steer injected into next round: {}",
        ja: "↪ ステアを次ラウンドに注入しました：{}"
    },
    /// #201 S1（4.5）：模型可见工具集变化提示行（`tui_bridge`）。
    /// `payload` = 变化摘要（如「+2 / -1」「tool_search 新增」）。
    TuiToolsetChanged = {
        zh: "⇄ 本轮工具集有变（{}）",
        en: "⇄ toolset changed this round ({})",
        ja: "⇄ 本ラウンドでツールセットが変化（{}）"
    },
    /// #201 S4（4.3）：pre-step 准入拒绝——结算文本（`{}` = 钩子名，`{}` = 原因）。
    /// 同 `AgToolLoopGuard` 判例：结算面恒 zh（机器面取词）。
    AgPreStepRejected = { zh: "本轮请求被准入钩子 {} 拦截：{}", en: "this round was rejected by pre-step hook {}: {}", ja: "本ラウンドは事前ステップフック {} により拒否されました：{}" },
    /// #201 S4（4.3）：TUI 瞬时行（`tui_session`）——`{}` = 钩子名，`{}` = 原因。
    TuiPreStepRejected = { zh: "⛔ 本轮被准入钩子 {} 拦截：{}", en: "⛔ round rejected by pre-step hook {}: {}", ja: "⛔ 本ラウンドは事前ステップフック {} により拒否：{}" },
    /// #201 S1（4.5）：工具集变化——注入史中的模型面通知正文（run.rs 组装点）。
    /// `added`/`removed` = 变化清单（逗号串；空则省略该段语义由调用侧裁剪）。
    AgToolsetChanged = {
        zh: "[工具面] 本轮可用工具有变化：新增 {}，移除 {}——请按当前工具集调用，勿调用已移除工具",
        en: "[Toolset] available tools changed: added {}, removed {} — call only tools currently listed, do not call removed tools",
        ja: "[ツール面] 本ラウンドで利用可能ツールが変化: 追加 {}、削除 {} — 現在のツールセットに従って呼び出し、削除済みツールは呼ばないこと"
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

    // ── #169 T4-B：config 未知顶层键告警（`{}` = 键名，原样） ──
    /// config 未知顶层键——容忍不拒启（前向兼容，仅告警）。
    CfgWarnUnknownKey = {
        zh: "未知顶层键「{}」——已忽略（前向兼容，仅告警）",
        en: "unknown top-level key \"{}\" — ignored (forward compatible, warning only)",
        ja: "未知のトップレベルキー「{}」——無視しました（前方互換・警告のみ）"
    },

    CfgWarnRemovedKey = {
        zh: "配置键「{}」已废弃并被忽略（Lane C 现已直接给出放行选项，无需此开关）",
        en: "config key \"{}\" is retired and ignored (Lane C now offers the option directly; no switch needed)",
        ja: "設定キー「{}」は廃止され無視されました（Lane C は既にオプションを直接提示します）"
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

    // ── current events 行（输入框下方瞬时告警通道；业主方案 C，2026-11-06） ──
    // 纪律：进程内呈现事件（与 Retrying 同组，不上 wire）；不进 transcript。
    // 载荷 = task_id / command 截断段等**原样不译**；只有模板按语言取词（整句一键）。
    /// 后台任务失败告警（exit_code ≠ 0；红）。
    TuiEvBgFailed = {
        zh: "✗ 后台任务 {} 失败（exit {}）：{}",
        en: "✗ background task {} failed (exit {}): {}",
        ja: "✗ バックグラウンドタスク {} 失敗（exit {}）：{}"
    },
    /// 后台任务孤儿化告警（Run 结束/Esc 全停时未完成被 kill；黄——取消类，非失败）。
    ///
    /// **#224（§5.1）重措辞**：旧文「未随会话完成」误导（业主以为会话/机器出了问题）；
    /// 新文明确「未完成即收掉，结果未回收」——与我方清理语义一致，且与任务自身失败
    /// （`TuiEvBgFailed`「失败（exit N）」红行）措辞区分。
    TuiEvBgOrphaned = {
        zh: "⚠ 后台任务 {} 被终止（未完成即收掉，结果未回收）：{}",
        en: "⚠ background task {} was terminated (ended before completion; result discarded): {}",
        ja: "⚠ バックグラウンドタスク {} が未完了のまま終了されました（結果は破棄）：{}"
    },
    /// **S2（#bg-governance）**：后台任务完成/死亡通知行（资源摘要：死因 · 峰值 RSS · 耗时）。
    ///
    /// 注：en 面不得用 `·`（全角标点守卫）⇒ 用 ASCII `|`；ja 用 `・`（三语互异）。
    TuiEvBgNoticeLine = {
        zh: "[{}] {} · RSS {} · {}",
        en: "[{}] {} | RSS {} | {}",
        ja: "[{}] {}・RSS {}・{}"
    },
    /// **S2（#bg-governance）**：连续异常死亡升级提醒（≥2 次）。
    TuiEvBgEscalate = {
        zh: "⚠ 连续 {} 次后台任务异常死亡——请检查机器资源（内存/CPU）",
        en: "⚠ {} consecutive abnormal background task deaths — check machine resources (memory/CPU)",
        ja: "⚠ バックグラウンドタスク {} 回連続で異常終了 — マシンのリソース（メモリ/CPU）を確認してください"
    },
    /// **S2（#bg-governance）**：死因——正常退出（code）。
    AgBgCauseExit = {
        zh: "退出码 {}",
        en: "exit {}",
        ja: "終了コード {}"
    },
    /// **S2（#bg-governance）**：死因——信号杀死（信号号）。
    AgBgCauseSignal = {
        zh: "信号 {}（被杀死）",
        en: "signal {} (killed)",
        ja: "シグナル {}（キルされた）"
    },
    /// **S2（#bg-governance）**：死因——超时被终止。
    AgBgCauseTimeout = {
        zh: "超时被终止",
        en: "terminated by timeout",
        ja: "タイムアウトで終了"
    },
    /// **S3（#bg-governance）**：死因——超资源上限被整组终止。
    AgBgCauseResourceLimit = {
        zh: "超资源上限被终止",
        en: "terminated by resource limit",
        ja: "リソース上限超過で終了"
    },
    /// **#224（§5.1/§5.2）**：死因——我方主动终止（Run 结束清理 / Esc 全停 / Drop 兜底）。
    ///
    /// 与「任务自身失败」显式区分（业主事故 `33cba976`：旧形态报 signal 15 并被计成
    /// 异常连击 ⇒ 误报「机器资源不足」）。文案自明：读者无需上下文即知「不是任务的错」。
    AgBgCauseKilledByUs = {
        zh: "由 soxbot 主动终止（非任务自身失败）",
        en: "terminated by soxbot (not a task failure)",
        ja: "soxbot による能動終了（タスク自身の失敗ではない）"
    },
    /// **S3（#bg-governance）**：超资源上限收口标注（附生效上限：RSS MiB / CPU 秒）。
    AgBgResourceLimitHit = {
        zh: "[资源上限] 后台任务超上限被整组终止（RSS 上限 {} MiB · CPU 上限 {}s；bgTasks.* 可调）\n",
        en: "[resource limit] background task exceeded its limit and the group was terminated (RSS limit {} MiB, CPU limit {}s; tune bgTasks.*)\n",
        ja: "[リソース上限] バックグラウンドタスクが上限超過でグループ終了（RSS 上限 {} MiB · CPU 上限 {}s；bgTasks.* で調整可）\n"
    },
    /// **S2（#bg-governance）**：RSS 采样不可用。
    AgBgRssUnknown = {
        zh: "RSS 未知",
        en: "RSS unknown",
        ja: "RSS 不明"
    },
    /// **S2（#bg-governance）**：agent loop 注入的完成消息附资源行。
    AgBgResourceLine = {
        zh: "（{} · 峰值 RSS {} · 耗时 {}）",
        en: "({}, peak RSS {}, elapsed {})",
        ja: "（{}・ピーク RSS {}・経過 {}）"
    },
    /// 子代理失败告警（ok=false；红）。
    TuiEvSubagentFailed = {
        zh: "✗ 子代理 {} 失败（{}ms）",
        en: "✗ subagent {} failed ({}ms)",
        ja: "✗ サブエージェント {} 失敗（{}ms）"
    },
    /// 孤儿子代理收口告警（业主 2026-12：执行线程已不在但节点仍改运行中——
    /// 可能是 panic / 提前结束却没发 Finished；红灯告知并收口节点，不无限等待）。
    TuiEvSubagentOrphaned = {
        zh: "⚠ 子代理 {} 已无执行上下文（线程结束但未上报结果）——已收口为终止",
        en: "⚠ subagent {} has no execution context (thread ended without reporting) — marked terminated",
        ja: "⚠ サブエージェント {} の実行コンテキストがありません（スレッド終了、結果未報告）— 終了として収束"
    },
    /// **S3（longrun-stability）**：主 Run 被判无进展（`TrackedKind::Model` 的
    /// `IdleFail` / `TimedOut`）。S3 的动作面只有「如实告知」——自动取消 + 续跑
    /// 属 S4（`run_with_guardian`）。文案**不得**声称「已终止」（那会是谎报）。
    TuiMainRunJudgedStuck = {
        zh: "✗ 主 Run 被判卡住（无进展）——本轮不会自动续跑，请 Esc 取消后决定是否重发",
        en: "✗ main Run judged stuck (no progress) — this run will not auto-restart; press Esc to cancel and decide whether to resend",
        ja: "✗ メイン Run が詰まりと判定されました（進展なし）— この実行は自動再開しません。Esc でキャンセルし、再送するか判断してください"
    },
    /// Run 失败摘要告警（RunOutcome::Failed；红）。
    TuiEvRunFailed = {
        zh: "✗ 本轮失败：{}",
        en: "✗ run failed: {}",
        ja: "✗ 実行失敗：{}"
    },
    /// 取消确认提示（Esc/CtrlC 取消；黄）。
    TuiEvCancelled = {
        zh: "⚠ 已中止（Esc 取消，部分产出保留）",
        en: "⚠ cancelled (partial output retained)",
        ja: "⚠ 中止しました（部分的な出力は保持）"
    },
    /// 重试合并提示（Retrying/StreamInterrupted/ThinkingDegraded 去重合并口径；黄）。
    /// 载荷：{ count, reason }。首条直报；后续同窗口内只更新计数。
    TuiEvRetrying = {
        zh: "⟳ 已重试 {} 次·最近：{}",
        en: "⟳ {} retries so far - latest: {}",
        ja: "⟳ {} 回再試行·最新：{}"
    },
    /// #197 T4：意图路由瞬时行（footer 上方 events 行；**含路由结果**——
    /// 命中显便宜目标、未命中显回落主力）。`{}` = 目标模型，`{}` = 三态，`{}` = 概率。
    TuiEvIntentRoutedHit = {
        zh: "⚡ 意图路由 → {}（{}·{}）",
        en: "⚡ intent routed → {} ({}, {})",
        ja: "⚡ 意図ルーティング → {}（{}·{}）"
    },
    /// #197 T4：意图路由未命中（回落主力）。**设计内默认路径，不是异常**——
    /// 「未命中」只进 journal（`intent-route` 行）与状态栏统计，**不上 TUI 瞬时行**
    /// （业主 2026-12-16 裁定：每轮都播报默认路径 = 噪声；判了但没省到钱无需提醒）。
    /// 例外 = 判定**不可用**（`Unavailable`，决策模型超时/网络错）——那是真故障，
    /// 仍由调用方按 warn 色上屏。`{}` = 目标模型，`{}` = 三态，`{}` = 概率。
    TuiEvIntentRoutedMiss = {
        zh: "⚠ 意图路由判定不可用·回落 {}（{}·{}）",
        en: "⚠ intent routing unavailable: fallback {} ({}, {})",
        ja: "⚠ 意図ルーティング判定不可用·フォールバック {}（{}·{}）"
    },
    /// #211 A3：审批辅助建议瞬时行（旁路；建议 ≠ 决策，裁决仍在人）。
    TuiEvApprovalAdvisedAllow = {
        zh: "⚡ 审批建议：低风险可直接放行（{} · {} · 风险门 {}）{}",
        en: "⚡ approval advice: low-risk, safe to allow ({} | {} | risk gate {}){}",
        ja: "⚡ 承認提案：低リスクで許可可（{} · {} · リスク門 {}）{}"
    },
    TuiEvApprovalAdvisedEscalate = {
        zh: "⚡ 审批建议：请人工确认（{} · {} · 风险门 {}）{}",
        en: "⚡ approval advice: please confirm manually ({} | {} | risk gate {}){}",
        ja: "⚡ 承認提案：手動確認を推奨（{} · {} · リスク門 {}）{}"
    },
    /// #211 A6：会话内同操作已批准过 N 次的追加标记（纯观测）。
    TuiEvApprovalAdvisedPrior = {
        zh: "（会话内已批准过 {} 次）",
        en: " (approved {} times this session)",
        ja: "（このセッションで {} 回許可済み）"
    },
    /// #211 A4：journal `approval-assist` 行 detail（诊断面；不含凭据）。
    JevApprovalJournal = {
        zh: "建议={} 类型={} 概率={}{}",
        en: "advice={} kind={} prob={}{}",
        ja: "提案={} 種別={} 確率={}{}"
    },
    /// #211 A4：journal `approval-assist` 行的 escalate 原因片段。
    JevApprovalReason = {
        zh: " 原因={}",
        en: " reason={}",
        ja: " 理由={}"
    },
    /// #211 A6：journal/TUI 的「已批准过 N 次」后缀。
    JevApprovalPrior = {
        zh: "（已批准过 {} 次）",
        en: " (approved {}x before)",
        ja: "（承認済み {} 回）"
    },
    SchemaDocDecisionApprovalAssistEnabled = {
        zh: "#211 审批辅助子开关（缺省 false 即关；复用 decision.model；开启后 ask 档提问旁路给出 allow/escalate 建议，不拦截不等待）",
        en: "#211 approval-assist sub-switch (default false = off; reuses decision.model; when on, ask-tier prompts get a non-blocking allow/escalate advisory)",
        ja: "#211 承認補助サブスイッチ（既定 false = オフ；decision.model を再利用；有効時は ask 段のプロンプトに非ブロッキングの allow/escalate 提案）"
    },
    SchemaDocDecisionApprovalAssistThreshold = {
        zh: "审批辅助 Noul 风险门阈值（0.0..=1.0，缺省 0.7；低于此值一律建议人工确认）",
        en: "approval-assist Noul risk-gate threshold (0.0..=1.0, default 0.7; below it always advises manual confirmation)",
        ja: "承認補助の Noul リスク閾値（0.0..=1.0、既定 0.7；未満は常に手動確認を提案）"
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
    /// `ToolError` 消息（`TeMsg75`）。
    TeMsg75 = {
        zh: "plan 模式禁用工具：{}（仅只读组可用）——请先 /plan off 或换只读方案",
        en: "tool blocked in plan mode: {} (read-only groups only) — run /plan off first or use a read-only alternative",
        ja: "plan モードでは無効なツール：{}（読み取り専用グループのみ）——先に /plan off するか読み取り専用の方法にしてください"
    },
    /// `ToolError` 消息（`TeMsg76`，ADR-044：plan 白名单拒绝，denial = write_class/flag_level）。
    TeMsg76 = {
        zh: "plan 模式 bash 白名单拒绝 {}（{}）——只读命令可用；写类与隐性写 flag 一律拒；/plan off 后恢复完整 bash",
        en: "plan-mode bash allowlist rejected {} ({}) — read-only commands only; write-class and hidden write flags are denied; full bash returns after /plan off",
        ja: "plan モードの bash 許可リストが {} を拒否（{}）——読み取り専用コマンドのみ可。書き込み系と隠れた書き込みフラグは拒否。/plan off で完全な bash に戻ります"
    },
    /// `ToolError` 消息（`TeMsg77`，Issue #192 codemode：脚本执行失败）。
    TeMsg77 = {
        zh: "codemode 脚本执行失败：{}",
        en: "codemode script failed: {}",
        ja: "codemode スクリプトの実行に失敗：{}"
    },
    /// `ToolError` 消息（`TeMsg78`，Issue #192 codemode：脚本超时 fail-closed）。
    TeMsg78 = {
        zh: "codemode 脚本超时（>{}ms）已被中断（fail-closed）",
        en: "codemode script timed out (>{}ms) and was interrupted (fail-closed)",
        ja: "codemode スクリプトがタイムアウト（>{}ms）し、中断されました（fail-closed）"
    },
    /// #192 T2（AC-3 超时回落）：脚本预算内审批未应答（distinct reason——
    /// **不冒充「用户拒绝」**，台账可辨）。
    ApprCodeBudgetExpired = {
        zh: "脚本预算内审批未应答（超时回落拒绝，fail-closed）：请提高 options.timeoutMs 或改用顶层调用征求批准",
        en: "approval not answered within the script budget (timed out, denied fail-closed): raise options.timeoutMs or ask at the top level instead",
        ja: "スクリプト予算内で承認の応答がなくタイムアウト（fail-closed）：options.timeoutMs を上げるかトップレベルで承認を求めてください"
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
    /// **S5**：`git` 子命令超时（整组已回收）。`{}` = 子命令，`{}` = 秒数。
    ///
    /// 文案必须说清「已终止」——这是真的终止了进程组（不是「正在等」）。
    TeMsgGitTimeout = {
        zh: "git `{}` 超过 {}s 未返回，已终止整个进程组（超时不是失败原因不明的等待：仓库可能被锁或有交互钩子）",
        en: "git `{}` did not return within {}s; the whole process group was terminated (this is a real termination, not an indefinite wait: the repo may be locked or have an interactive hook)",
        ja: "git `{}` が {} 秒以内に戻らなかったため、プロセスグループ全体を終了しました（無期限の待機ではなく実際の終了です：リポジトリがロックされているか対話フックがある可能性があります）"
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
    /// **S6（安全 L1 / ADR-095）**：外发内容检出敏感形态（兄据形态 / 会话哨兵）。
    TeMsgSensitiveOutbound = {
        zh: "外发内容检出敏感形态（{}，指纹 {}），已阻断。凭据不要拼进 URL/query——请改用变量名引用或让目标端自己取",
        en: "outbound content contained a sensitive shape ({}; fingerprint {}), blocked. do not splice credentials into URLs or queries — reference a variable name or let the destination fetch it",
        ja: "外向き内容に機密形態（{}、指紋 {}）を検出したため遮断しました。資格情報を URL やクエリに埋め込まず、変数名で参照するか送信先側で取得させてください"
    },
    /// `ToolError` 消息（`TeMsg58`）。
    TeMsg58 = {
        zh: "网络外发被审批拒绝：{}",
        en: "network egress denied by approval: {}",
        ja: "ネットワーク送信が承認で拒否されました：{}"
    },
    /// `ToolError` 消息（#196 M2：fs 读被审批拒绝；`{}`=路径，`{}`=拒绝原因）。
    TeMsgFsReadDenied = {
        zh: "文件读取被审批拒绝（{}）：{}",
        en: "file read denied by approval ({}): {}",
        ja: "ファイル読み取りが承認で拒否されました（{}）：{}"
    },
    /// `ToolError` 消息（#196 M2：fs 写被审批拒绝；`{}`=路径，`{}`=拒绝原因）。
    TeMsgFsWriteDenied = {
        zh: "文件写入被审批拒绝（{}）：{}",
        en: "file write denied by approval ({}): {}",
        ja: "ファイル書き込みが承認で拒否されました（{}）：{}"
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
    /// #196 M2：用户在审批提示中拒绝了该文件读取（strict 档）。
    ApprUserDeniedFsRead = {
        zh: "用户在审批提示中拒绝了该文件读取（换方案或明确上报）",
        en: "the user denied this file read at the approval prompt (change approach or report explicitly)",
        ja: "ユーザーが承認プロンプトでこのファイル読み取りを拒否しました（方法を変えるか明示的に報告してください）"
    },
    /// #196 M2：用户在审批提示中拒绝了该文件写入。
    ApprUserDeniedFsWrite = {
        zh: "用户在审批提示中拒绝了该文件写入（换方案或明确上报）",
        en: "the user denied this file write at the approval prompt (change approach or report explicitly)",
        ja: "ユーザーが承認プロンプトでこのファイル書き込みを拒否しました（方法を変えるか明示的に報告してください）"
    },
    /// **S5**：活动区的「等待业主确认」阶段提示（`{}` = 已等秒数）。
    ///
    /// 与 `TuiToolSubmitted`（「等待模型响应」）**刻意不同**：两者在旧实现里共用同一个
    /// 转轮，业主分不清「模型在跑」与「在等我按键」。等待态必须说清**在等谁**。
    TuiApprovalWaiting = {
        zh: "⏸ 等待确认（已等 {}s）——按 y 允许 / a 本会话允许 / n 拒绝",
        en: "⏸ awaiting your confirmation ({}s so far) — press y to allow / a to allow for this session / n to deny",
        ja: "⏸ 確認待ち（{} 秒経過）——y で許可 / a で本セッション許可 / n で拒否"
    },
    /// **S5**：审批等待超时——bash（fail-closed）。
    ///
    /// 与 `ApprUserDeniedBash` **刻意分开**：超时的含义是「没人回答」，不是「人不同意」。
    /// 旧实现两者共用一个 `Deny` ⇒ daemon 面超时被渲染成「用户拒绝了」（说谎）。
    ApprApprovalTimeoutBash = {
        zh: "审批等待超时（无人应答，fail-closed）：该命令未执行。请提高 approval.answerTimeoutMs 或重新发起",
        en: "approval wait timed out (no answer, fail-closed): the command was not executed. raise approval.answerTimeoutMs or re-run",
        ja: "承認待ちがタイムアウト（応答なし、fail-closed）：このコマンドは実行されていません。approval.answerTimeoutMs を上げるか再実行してください"
    },
    /// **S5**：审批等待超时——网络外发（fail-closed）。
    ApprApprovalTimeoutNet = {
        zh: "审批等待超时（无人应答，fail-closed）：该网络外发未执行。请提高 approval.answerTimeoutMs 或重新发起",
        en: "approval wait timed out (no answer, fail-closed): this network egress was not performed. raise approval.answerTimeoutMs or re-run",
        ja: "承認待ちがタイムアウト（応答なし、fail-closed）：このネットワーク外部送信は実行されていません。approval.answerTimeoutMs を上げるか再実行してください"
    },
    /// **S5**：审批等待超时——文件读（fail-closed）。
    ApprApprovalTimeoutFsRead = {
        zh: "审批等待超时（无人应答，fail-closed）：该文件读取未执行。请提高 approval.answerTimeoutMs 或重新发起",
        en: "approval wait timed out (no answer, fail-closed): this file read was not performed. raise approval.answerTimeoutMs or re-run",
        ja: "承認待ちがタイムアウト（応答なし、fail-closed）：このファイル読み取りは実行されていません。approval.answerTimeoutMs を上げるか再実行してください"
    },
    /// **S5**：审批等待超时——文件写（fail-closed）。
    ApprApprovalTimeoutFsWrite = {
        zh: "审批等待超时（无人应答，fail-closed）：该文件写入未执行。请提高 approval.answerTimeoutMs 或重新发起",
        en: "approval wait timed out (no answer, fail-closed): this file write was not performed. raise approval.answerTimeoutMs or re-run",
        ja: "承認待ちがタイムアウト（応答なし、fail-closed）：このファイル書き込みは実行されていません。approval.answerTimeoutMs を上げるか再実行してください"
    },
    /// 越界写在提示前加标注（`{}` = 原命令）。
    ApprOutOfScopeAnnotated = { zh: "[越界写] {}", en: "[out-of-scope write] {}", ja: "[スコープ外の書き込み] {}" },
    /// 越界写放行留痕（`{}` = 原命令）。
    ApprOutOfScopeAllowedNote = {
        zh: "越界写已放行并留痕：{}",
        en: "out-of-scope write allowed and logged: {}",
        ja: "スコープ外の書き込みを許可し記録しました：{}"
    },
    /// #206 G2：Lane C 白名单逐条可逆性依据（i18n 棘轮修复：中文串从
    /// `blast_radius.rs` 移入文案表；`L1..L6 <模式>` 前缀保留英文形态——
    /// `check-lane-c.sh` 白名单真相源比对锚点，`：` 后的中文部分即本表载荷）。
    BlastLaneWhyPushForce = {
        zh: "覆写远端历史，协作面不可恢复",
        en: "rewrites remote history; collaboration state is not recoverable",
        ja: "リモート履歴を上書きし、協調状態は復元できません"
    },
    BlastLaneWhyRemoteDelete = {
        zh: "删除远端引用（分支/tag），不可恢复",
        en: "deletes remote refs (branch/tag); not recoverable",
        ja: "リモート参照（ブランチ/tag）を削除し、復元できません"
    },
    BlastLaneWhyRmRfOutside = {
        zh: "工作区外递归删除：目标不可恢复",
        en: "recursive deletion outside the workspace; targets not recoverable",
        ja: "ワークスペース外の再帰削除：対象は復元できません"
    },
    BlastLaneWhyPipeToShell = {
        zh: "远端代码执行",
        en: "remote code execution",
        ja: "リモートコード実行"
    },
    BlastLaneWhyCredentialWrite = {
        zh: "凭据面污染",
        en: "credential store pollution",
        ja: "認証情報ストアの汚染"
    },
    BlastLaneWhyKillOther = {
        zh: "不可逆中断他进程",
        en: "irreversibly interrupts other processes",
        ja: "他プロセスを不可逆に中断します"
    },
    BlastLaneWhyCommandSubstitutionBody = {
        zh: "命令替换体内含难逆命令，shell 执行时会实际运行",
        en: "the command substitution body contains a hard-to-reverse command that the shell will actually execute",
        ja: "コマンド置換の中に不可逆なコマンドが含まれており、シェル実行時に実際に動作します"
    },
    /// Lane B 提示（表外写类；i18n 棘轮修复——原 LANE_B_NOTE 中文字面量）。
    BlastLaneBNote = {
        zh: "表外写类/未知命令：可逆面宽（Lane B），需确定性证据或审批确认",
        en: "unknown or off-table write: wide reversible surface (Lane B); needs deterministic evidence or approval",
        ja: "表外の書き込み/未知コマンド：可逆性の面が広い（Lane B）。決定論的証拠か承認が必要"
    },
    /// #203 后续（i18n 棘轮）：注册表审计违规文案族（诊断面但同时是 `/cap` 可见面，
    /// 故入表而非豁免；语种策略同 ADR-053 —— 恒 `Lang::Zh`）。
    CapAuditIdEmpty = {
        zh: "第 {} 行 id 为空",
        en: "row {} has empty id",
        ja: "{} 行目の id が空です"
    },
    CapAuditIdDup = {
        zh: "id 重复：{}",
        en: "duplicate id: {}",
        ja: "id が重複しています：{}"
    },
    CapAuditSelftestEmpty = {
        zh: "{}：selftest 为空（无法 /verify）",
        en: "{}: empty selftest (cannot be verified)",
        ja: "{}：selftest が空です（/verify できません）"
    },
    CapAuditHumanOnlyTool = {
        zh: "{}：human_only=true 却声明了工具面 {}（防模型自提权限）",
        en: "{}: human_only=true but a tool surface is declared ({}); prevents model self-escalation",
        ja: "{}：human_only=true なのにツール面 {} を宣言しています（モデルの権限昇格防止）"
    },
    CapAuditNoSlash = {
        zh: "{}：human_only=false 缺显式面（I1）",
        en: "{}: human_only=false but no explicit surface (I1)",
        ja: "{}：human_only=false なのに明示面がありません（I1）"
    },
    CapAuditNoTool = {
        zh: "{}：human_only=false 缺工具面（I1）",
        en: "{}: human_only=false but no tool surface (I1)",
        ja: "{}：human_only=false なのにツール面がありません（I1）"
    },
    /// `/verify` 报错文案族（#203 后续 i18n 化）。
    CapVerifyUnknown = {
        zh: "未登记（unknown）",
        en: "not registered (unknown)",
        ja: "未登録（unknown）"
    },
    CapVerifyAuditFail = {
        zh: "注册表审计：{}",
        en: "registry audit: {}",
        ja: "レジストリ監査：{}"
    },
    CapVerifySlashUnwired = {
        zh: "显式面 {} 未接线（声明≠实现）",
        en: "explicit surface {} is not wired (declared != implemented)",
        ja: "明示面 {} が未接続です（宣言≠実装）"
    },
    CapVerifyToolUnwired = {
        zh: "工具面 {} 未接线（声明≠实现）",
        en: "tool surface {} is not wired (declared != implemented)",
        ja: "ツール面 {} が未接続です（宣言≠実装）"
    },
    CapVerifySchemaDrift = {
        zh: "schema 映射漂移：{} ⇒ {}（应为 {}）",
        en: "schema mapping drift: {} => {} (expected {})",
        ja: "schema マッピングのずれ：{} ⇒ {}（期待値 {}）"
    },
    CapVerifyVerdictDrift = {
        zh: "五元组渲染面漂移：{}",
        en: "verdict rendering drift: {}",
        ja: "五元組の描画面のずれ：{}"
    },
    /// #206 G2：Lane C 硬拒文案（载荷 = 具体可逆性依据）。
    ApprLaneCDenied = {
        zh: "该操作属 Lane C（难逆），任何审批档位（含 bypass）不可豁免：{}。请改用可逆方案或明确上报业主",
        en: "operation is Lane C (hard-to-reverse); no approval mode (including bypass) can override it: {}. use a reversible approach or escalate to the owner",
        ja: "この操作はLane C（不可逆）です。bypass を含むいかなる承認モードでも解除できません：{}。可逆的な方法に変更するか、オーナーに報告してください"
    },
    ApprLaneCConfirmNonInteractive = {
        zh: "该操作属 Lane C（难逆）：{}。当前没有可提问的交互面（非交互档 / deny 档 / 无 TTY），无法给出放行选项 ⇒ 硬拒。需要放行请切到 --approval-policy ask|auto|strict",
        en: "operation is Lane C (hard-to-reverse): {}. there is no interactive surface to ask on (non-interactive / deny mode / no TTY), so no release option can be offered and it stays hard-denied; switch to --approval-policy ask|auto|strict to get a prompt",
        ja: "この操作はLane C（不可逆）です：{}。確認を求められない対話面がありません（非対話／denyモード／TTYなし）ため、解放の選択肢を提示できずハード拒否します。解放するには --approval-policy ask|auto|strict に切り替えてください"
    },
    /// #221 S3（6B/10A）：命令替换体的确认框附加提示行。
    ApprLaneCConfirmSubstitution = {
        zh: "⚠ 本命令含命令替换（$(…) / 反引号）：框里的命令文本不是执行结果的全貌，实际行为取决于替换体内的输出",
        en: "warning: this command contains command substitution ($(...) / backticks): the text shown is not the whole execution result; actual behavior depends on the substitution body's output",
        ja: "⚠ このコマンドはコマンド置換（$(…) / バッククォート）を含みます：表示された文字列は実行結果の全体ではありません。実際の挙動は置換内の出力に依存します"
    },
    ApprLaneCConfirmUserDenied = {
        zh: "该操作属 Lane C（难逆）：{}。业主在人工确认中选择了拒绝",
        en: "operation is Lane C (hard-to-reverse): {}. the owner chose to deny in manual confirmation",
        ja: "この操作はLane C（不可逆）です：{}。オーナーが手動確認で拒否しました"
    },
    ApprLaneCConfirmNoSessionAllow = {
        zh: "该操作属 Lane C（难逆）：{}。人工确认通道不接受「本会话总是允许」（会话级放行等于整段放开该条目）；请逐条选择允许一次或拒绝",
        en: "operation is Lane C (hard-to-reverse): {}. the manual confirmation channel does not accept \"always allow for this session\" (session-level release would open the entire entry); choose allow-once or deny per command",
        ja: "この操作はLane C（不可逆）です：{}。手動確認チャネルでは「このセッションでは常に許可」を受け付けません（セッション単位の解放は項目全体の解放に等しいため）。コマンドごとに一度だけ許可するか拒否してください"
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
    /// #196 M2 审批模式名：auto 档（fs 写需同意）。
    ApprModeAuto = {
        zh: "auto 模式（读放行；文件写入需同意）",
        en: "auto mode (reads allowed; file writes need approval)",
        ja: "auto モード（読み取り許可、ファイル書き込みは承認必要）"
    },
    /// #196 M2 审批模式名：strict 档（读写全需同意）。
    ApprModeStrict = {
        zh: "strict 模式（读写均需同意；接受后本会话不再提示）",
        en: "strict mode (reads and writes need approval; accepted paths are allowed for the session)",
        ja: "strict モード（読み書きとも承認必要。許可後はセッション中再提示なし）"
    },
    /// 交付契约第 3 项一行（`{}` = 命令，`{}` = 拒绝原因）。
    ApprContractLine = {
        zh: "bash 审批被拒：`{}`——{}",
        en: "bash approval denied: `{}` — {}",
        ja: "bash 承認が拒否されました：`{}`——{}"
    },
    /// #221：Lane C（难逆）操作被**放行**的留痕行（载荷 = 命令 / 命中条目 / 放行途径）。
    ApprContractReleasedLine = {
        zh: "bash 难逆操作已放行：`{}`（命中 {}；途径 {}）",
        en: "bash hard-to-reverse operation released: `{}` (matched {}; via {})",
        ja: "bash の不可逆操作を許可しました：`{}`（該当 {}；経路 {}）"
    },

    // ══════════════ S6（安全 L1 / ADR-095）：敏感工件边界 ══════════════
    // 载荷纪律：标签（路径类别 / 形态名）是**原样 token，不译**；哈希是十六进制串。
    // ★ 绝不回显命中内容本身——它可能就是私钥/令牌（回显即二次泄露）。
    /// 敏感工件读出被拦：命中类别 + 内容指纹 + 怎么改。
    ApprSensitiveArtifactDenied = {
        zh: "该命令会把敏感工件（{}）读进上下文，已拒绝执行（内容指纹 {}）。读凭据请用变量捕获形态：`KEY=$(cat <文件> | grep <键> | awk <提取>)`，之后只用 `$KEY` 引用；不要把值打印或回显",
        en: "this command would read a sensitive artifact ({}) into the context and was denied (content fingerprint {}). to use a credential, capture it into a variable: `KEY=$(cat <file> | grep <key> | awk <extract>)` and only reference `$KEY` afterwards; never print or echo the value",
        ja: "このコマンドは機密物（{}）をコンテキストに読み込むため拒否しました（内容指紋 {}）。資格情報を使う場合は変数に取り込んでください：`KEY=$(cat <ファイル> | grep <キー> | awk <抽出>)`、以後は `$KEY` で参照し、値を表示・出力しないでください"
    },
    /// 环境变量整体打印被拦。
    ApprSensitiveEnvDumpDenied = {
        zh: "该命令会整体打印环境变量（{}），其中可能含密钥，已拒绝执行（内容指纹 {}）。需要某一项请用 `printenv` 之外的方式取：`echo \"${{特定变量名:+set}}\"` 只判存在，或直接把值捕获进变量使用",
        en: "this command would dump the whole environment ({}), which may contain secrets, and was denied (content fingerprint {}). for a single entry, test for presence with `echo \"${{NAME:+set}}\"` or capture the value into a variable instead",
        ja: "このコマンドは環境変数をまとめて出力するため（{}）拒否しました（内容指紋 {}）。特定の項目が必要な場合は `echo \"${{変数名:+set}}\"` で存在だけを確認するか、値を変数に取り込んで使用してください"
    },
    /// 出域被拦（URL / query / 命令串里出现凭据形态或会话哨兵）。
    ApprSensitiveOutboundDenied = {
        zh: "外发内容里检出敏感形态（{}，指纹 {}），已阻断。凭据不要拼进 URL/命令串——请改用变量名引用或让目标端自己取",
        en: "outbound content contained a sensitive shape ({}; fingerprint {}), blocked. do not splice credentials into URLs or command strings — reference a variable name or let the destination fetch it",
        ja: "外向き内容に機密形態（{}、指紋 {}）を検出したため遮断しました。資格情報を URL やコマンド文字列に埋め込まず、変数名で参照するか送信先側で取得させてください"
    },
    /// 出域命中入台账（交付契约第 3 项一行）。
    ApprContractSensitiveLine = {
        zh: "安全边界拦截：{}（指纹 {}）",
        en: "security boundary blocked: {} (fingerprint {})",
        ja: "セキュリティ境界で遮断：{}（指紋 {}）"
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
    RtCfgPriceSourceInvalid = {
        zh: "priceSource 取值非法：「{}」——支持 {}（缺省 pricemon）",
        en: "priceSource has an invalid value: \"{}\" — supported: {} (default pricemon)",
        ja: "priceSource の値が不正：「{}」——対応：{}（既定 pricemon）"
    },
    RtCfgCurrencyInvalid = {
        zh: "currency 取值非法：「{}」——支持 {}（缺省跟随平台 locale，未识别回落 USD）",
        en: "currency has an invalid value: \"{}\" — supported: {} (defaults to the platform locale; unknown locales fall back to USD)",
        ja: "currency の値が不正：「{}」——対応：{}（既定はプラットフォームのロケールに従い、未検出は USD にフォールバック）"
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
    RtCfgExposureValueUnknown = {
        zh: "tools.exposure.{} 的档位「{}」未知——合法：{}",
        en: "tools.exposure.{} value \"{}\" is unknown — valid: {}",
        ja: "tools.exposure.{} の値「{}」は不明——有効：{}"
    },
    RtCfgCompactValueInvalid = {
        zh: "{} 的值「{}」非法——合法：{}",
        en: "{} value \"{}\" is invalid — valid: {}",
        ja: "{} の値「{}」が不正——有効：{}"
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
    /// `run.rs` 分类器选择失败（#176 T4；增强面——告警不炸会话）。
    RtRunClassifierSelectFailed = {
        zh: "⚠ 分类器模型「{}」选择失败：{}——未挂载（检查 config.classifierModel 与 models.json）",
        en: "⚠ classifier model \"{}\" failed to select: {} — not mounted (check config.classifierModel and models.json)",
        ja: "⚠ 分類モデル「{}」の選択に失敗：{}——未マウント（config.classifierModel と models.json を確認）"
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
    /// **#234**：产物索引读写失败（附加信息，不让 run 失败；但可观测）。
    RtRunArtifactIndexLoadFailed = {
        zh: "⚠ 产物索引 {}：{}——run 不受影响（索引是附加信息）",
        en: "⚠ artifact index {}: {} — the run is unaffected (the index is auxiliary)",
        ja: "⚠ 成果物インデックス {}：{}——run には影響しません（インデックスは補助情報）"
    },
    /// ADR-033 M4（D4 council）：council 关闭（councilMembers=0）时手动调用。
    RtCouncilDisabled = {
        zh: "council 已关闭（delegate.councilMembers=0）——先在 config 设 delegate.councilMembers ≥ 1",
        en: "council is disabled (delegate.councilMembers=0) — set delegate.councilMembers ≥ 1 in config first",
        ja: "council は無効です（delegate.councilMembers=0）——config で delegate.councilMembers ≥ 1 を設定してください"
    },
    /// ADR-033 M4：advisor 未配置 ⇒ council 无从召集（手动面 fail-loud）。
    RtCouncilNoAdvisor = {
        zh: "council 需要先配置顾问模型（/advisor <provider/model>）——council 成员即顾问",
        en: "council requires an advisor model first (/advisor <provider/model>) — council members are advisors",
        ja: "council には先にアドバイザーモデルの設定が必要です（/advisor <provider/model>）——council メンバーはアドバイザーです"
    },
    /// ADR-033 M4：rank 校验拒绝（与工具面挂载点同判，手动面不放宽）。
    RtCouncilRankRejected = {
        zh: "⚠ {}——council 拒绝召集（与顾问挂载同判：rank 不足）",
        en: "⚠ {} — council not convened (same rule as advisor mounting: rank insufficient)",
        ja: "⚠ {}——council は召集を拒否（アドバイザーマウントと同一判定：rank 不足）"
    },
    /// ADR-033 M4：无会话语境（council 成员看全量会话；空会话无评审对象）。
    RtCouncilNoContext = {
        zh: "council 需要会话语境：当前会话为空——先对话再召集评审",
        en: "council needs conversation context: this session is empty — chat first, then convene",
        ja: "council には会話の文脈が必要です：このセッションは空です——先に会話してから召集してください"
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
    /// **#auto-compact-fix（2026-11）**：Run 内自动压缩触发（run 边界 seam；
    /// 可观测面——「auto compact 从未触发」的根因之一是触发不可见，触发必留痕）。
    RtRunMidCompactTriggered = {
        zh: "📦 上下文达自动压缩阈值（{} / {} tokens，阈值 {}%）——本轮已压缩：{} → {} tokens",
        en: "📦 context hit the auto-compact threshold ({} / {} tokens, {}%) — compacted this round: {} → {} tokens",
        ja: "📦 コンテキストが自動圧縮しきい値到達（{} / {} トークン、しきい値 {}%）——今ラウンドで圧縮：{} → {} トークン"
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
    /// #173 M4：delegate 派生链 journal 留痕写失败（fail-open 只告警）。
    RtRunDelegateJournalFailed = {
        zh: "⚠ journal：delegate 派生链留痕写失败（会话 {}）——不阻塞主会话",
        en: "⚠ journal: failed to persist delegate lineage record (session {}) — main session unaffected",
        ja: "⚠ journal：delegate 派生チェーンの記録書き込みに失敗（セッション {}）——メインセッションは継続"
    },
    /// P2：run 收尾后仍有后台子代理完成（迟到唤醒已落契约尾巴）。
    RtRunLateSubagentWakeups = {
        zh: "ℹ {} 个后台子代理在本轮收尾后完成——结果已追加到交付末尾",
        en: "ℹ {} background subagent(s) finished after this run ended — result(s) appended to the delivery",
        ja: "ℹ {} 個のバックグラウンドサブエージェントがこのラウンド終了後に完了——結果は成果物の末尾に追記"
    },
    /// P2：迟到唤醒契约尾巴的分节表头（按条目数重复渲染）。
    RtRunLateSubagentHeader = {
        zh: "\n\n== 后台子代理结果（run 收尾后送达）==",
        en: "\n\n== Background subagent result(s) (delivered after run end) ==",
        ja: "\n\n== バックグラウンドサブエージェント結果（run 終了後に届出）=="
    },
    /// ADR-033 D5：`delegate` 调用被护栏拒绝（单 Run 累计总数超限；fail-closed 入 tool_result）。
    RtRunDelegateBudgetCountExceeded = {
        zh: "delegate: 单次会话累计子代理数已达上限 {}（delegate.maxSubagents）——本调用被拒。请改为在主会话内直接完成剩余工作，或待当前子代理结束后再派生",
        en: "delegate: cumulative subagent limit reached for this run ({} = delegate.maxSubagents) — call rejected. Finish the remaining work directly in the main session, or retry after the current subagents complete",
        ja: "delegate: このセッションの累積サブエージェント数が上限 {}（delegate.maxSubagents）に達したため拒否。残りの作業はメインセッションで直接行うか、現在のサブエージェントの完了後に再試行してください"
    },
    /// ADR-033 D5：`delegate` 调用被并发闸拒绝（同时运行数超限；fail-closed 入 tool_result）。
    RtRunDelegateBudgetConcurrency = {
        zh: "delegate: 已有 {} 个子代理在运行，达到并发上限 {}（delegate.maxConcurrent）——本调用被拒。请等待任一子代理结束后重试，或将多个子任务合并进一次 delegate 的 tasks 数组（下次调用）",
        en: "delegate: {} subagent(s) already running, at the concurrency cap {} (delegate.maxConcurrent) — call rejected. Wait for a running subagent to finish and retry, or batch multiple subtasks into one delegate `tasks` array on the next call",
        ja: "delegate: 実行中のサブエージェントが {} 個で同時実行上限 {}（delegate.maxConcurrent）に達したため拒否。いずれかの完了を待って再試行するか、次回の delegate の tasks 配列に複数サブタスクをまとめてください"
    },
    /// ADR-033 D5：子 Run 超出墙钟预算被终止（诚实交付：ok=false + 原因）。
    RtRunDelegateBudgetTimeout = {
        zh: "子代理超出墙钟预算 {}s（delegate.timeoutSecs）被终止",
        en: "subagent terminated after exceeding wall-clock budget of {}s (delegate.timeoutSecs)",
        ja: "サブエージェントが壁時計予算 {}s（delegate.timeoutSecs）を超過したため終了"
    },
    /// **业主 2026-11**：子代理无进展（idle）超过阈值被判定卡住（诚实交付：ok=false + 原因）。
    RtRunDelegateIdleTimeout = {
        zh: "子代理 {}s 无任何进展（轮次/工具调用/正文均无）——判定卡住并终止（delegate.idleTimeoutSecs）",
        en: "subagent made no progress for {}s (no turn, tool call or text) — judged stuck and terminated (delegate.idleTimeoutSecs)",
        ja: "サブエージェントが {}s 間まったく進展せず（ターン・ツール呼び出し・本文なし）— 詰まりと判定し終了（delegate.idleTimeoutSecs）"
    },
    /// ADR-033 D5：子 Run 超出 token 预算被终止（诚实交付：ok=false + 原因）。
    RtRunDelegateBudgetTokens = {
        zh: "子代理超出 token 预算 {}（delegate.maxTokens）被终止",
        en: "subagent terminated after exceeding token budget of {} (delegate.maxTokens)",
        ja: "サブエージェントがトークン予算 {}（delegate.maxTokens）を超過したため終了"
    },
    /// ADR-033 D5：护栏被显式关闭的启动告警（ADR-018 不静默）。
    RtRunDelegateBudgetDisabled = {
        zh: "⚠ delegate 护栏已显式关闭（{} = 0）：本会话子代理无预算上限（成本放大器，自担风险）",
        en: "⚠ delegate guardrails explicitly disabled ({} = 0): subagents run without budget caps this session (cost amplifier, at your own risk)",
        ja: "⚠ delegate ガードレールが明示的に無効化（{} = 0）：本セッションのサブエージェントは予算上限なし（コスト増幅器、自己責任）"
    },
    /// T5-E：`runtime/server.rs` 6 行协议信封 `Error.detail`（wire 载荷 ⇒ **固定 zh 渲染**，
    /// 与 conformance C-1~C-6 的语种稳定性一致；`RpcDetail::message` 是唯一取词入口）。
    RpcDetailFirstFrameNotHandshake = {
        zh: "首帧必须是 handshake",
        en: "first frame must be a handshake",
        ja: "最初のフレームは handshake でなければなりません"
    },
    RpcDetailVersionMismatch = {
        zh: "客户端版本与服务端 {} 不匹配",
        en: "client version does not match server {}",
        ja: "クライアントのバージョンがサーバー {} と一致しません"
    },
    RpcDetailNoActiveCancel = {
        zh: "无活动可取消任务：{}",
        en: "no active task to cancel: {}",
        ja: "キャンセルできる実行中タスクがありません：{}"
    },
    RpcDetailUnsupportedRequests = {
        zh: "该请求类型当前不可用（服务端未装配对应能力，如执行核缺位）",
        en: "this request type is currently unavailable (the server has not wired the capability, e.g. no execution core)",
        ja: "このリクエスト種別は現在利用できません（サーバーが対応機能を未接続、例: 実行コアなし）"
    },
    RpcDetailServerFrameAsRequest = {
        zh: "服务端方向的消息不得作为请求发送",
        en: "server-direction messages must not be sent as requests",
        ja: "サーバー方向のメッセージはリクエストとして送信できません"
    },
    RpcDetailEmptyFrame = {
        zh: "空帧",
        en: "empty frame",
        ja: "空のフレームです"
    },
    /// #171 T1：steer/follow_up 正文为空（`RpcDetail::EmptyText`，wire 恒 zh）。
    RpcDetailEmptyText = {
        zh: "排队消息正文为空",
        en: "queued message text is empty",
        ja: "キューイングされたメッセージの本文が空です"
    },
    /// #171 T1：follow_up 缺会话上下文（`session_id` 为空）。
    RpcDetailMissingSession = {
        zh: "follow_up 缺少会话上下文（session_id 为空）",
        en: "follow_up is missing session context (session_id is empty)",
        ja: "follow_up にセッションコンテキストがありません（session_id が空です）"
    },
    /// #171 T2：目标会话不存在（读取族 fail-closed，`NOT_FOUND`；wire 恒 zh）。
    RpcDetailSessionNotFound = {
        zh: "会话不存在：{}",
        en: "session not found: {}",
        ja: "セッションが見つかりません：{}"
    },
    /// #171 T4：树操作失败（fork/import；载荷 = 存储层错误原文；wire 恒 zh）。
    RpcDetailImportFailed = {
        zh: "会话树操作失败：{}",
        en: "session tree operation failed: {}",
        ja: "セッションツリー操作に失敗しました：{}"
    },
    /// #171 T4：import 源路径为空（协议错误；wire 恒 zh）。
    RpcDetailEmptyPath = {
        zh: "导入源路径为空",
        en: "import source path is empty",
        ja: "インポート元パスが空です"
    },
    /// ADR-033 M3 slice 2：跨进程请求缺对端会话 id（协议错误；wire 恒 zh）。
    RpcDetailEmptyPeerSession = {
        zh: "跨进程请求缺少对端会话 id",
        en: "inter-process request is missing the peer session id",
        ja: "プロセス間リクエストにピアセッション id がありません"
    },
    /// ADR-033 M3 slice 2：跨进程面未启用（服务端未注入执行核；显式 UNSUPPORTED）。
    RpcDetailIntercomUnavailable = {
        zh: "跨进程面未启用（对端未注入 ask/handover 执行核）",
        en: "inter-process face not enabled (peer has no ask/handover executor)",
        ja: "プロセス間面が無効（ピアに ask/handover 実行核がありません）"
    },
    /// ADR-033 M3 slice 2：跨进程请求正文为空（协议错误；wire 恒 zh）。
    RpcDetailEmptyQuestion = {
        zh: "跨进程请求正文为空",
        en: "inter-process request text is empty",
        ja: "プロセス間リクエストの本文が空です"
    },
    /// T12-T2（#193）：审批应答的 approval_id 不存在（已超时/已应答/未知；wire 恒 zh）。
    RpcDetailApprovalNotFound = {
        zh: "审批请求不存在或已处理: {}",
        en: "approval request not found or already resolved: {}",
        ja: "承認リクエストが存在しないか処理済みです: {}"
    },
    /// **#233**：session.delete 缺 confirm:true（Q3=B 协议面自保）。
    RpcDetailSessionDeleteNeedsConfirm = {
        zh: "session.delete 需要 confirm=true：不传或传 false 一律不删（删除不可恢复）",
        en: "session.delete requires confirm=true: omission or false deletes nothing (deletion is irreversible)",
        ja: "session.delete には confirm=true が必要です：未指定または false では何も削除しません（削除は復元できません）"
    },
    /// **#233**：session.delete 目标会话有活动 run（Q5=A 先停再删）。
    RpcDetailSessionDeleteWhileRunning = {
        zh: "session.delete 被拒：该会话还有 {} 个活动的 run，先停掉 run 再删除",
        en: "session.delete rejected: the session still has {} active run(s); stop the run before deleting",
        ja: "session.delete は拒否されました：このセッションにはまだ {} 件のアクティブな run があります。run を停止してから削除してください"
    },
    /// 会话模型隔离：model.switch 缺会话上下文。
    RpcDetailMissingSessionForSwitch = {
        zh: "模型切换需要会话上下文：session_id 为空（模型只写进指定会话，不再改全局默认——其他会话不受影响）",
        en: "model switch requires session context: session_id is empty (models are written to the given session only; the global default is no longer changed)",
        ja: "モデル切替にはセッションコンテキストが必要です：session_id が空（モデルは指定セッションにのみ書き込み、グローバル設定は変更しません）"
    },
    // ── 业主需求（2026-11-06，轻轨）：intercom 客户端错误面出表（i18n 棘轮清零）──
    // ★ 占位符只承载 Debug 输出 / 底层 reason / 数字等「不翻译载荷」；wire 恒 zh
    //   （对齐 `RpcDetail*` 判例，所有调用点 `render(Lang::Zh)`，zh 输出逐字节不变）。
    /// rpc 调用对端无应答（read 超时 / 对端 EOF——连接建立但收不到应答帧）。
    RtIntercomNoResponse = {
        zh: "对端无应答(超时/EOF)",
        en: "no response from peer (timeout/EOF)",
        ja: "ピアから応答なし（タイムアウト/EOF）"
    },
    /// 握手帧写入失败（write 报错；对端可能已退出）。
    RtIntercomHandshakeWriteFailed = {
        zh: "握手写入失败",
        en: "handshake write failed",
        ja: "ハンドシェイク書き込み失敗"
    },
    /// 插话帧（RunSteer）写入失败。
    RtIntercomSteerWriteFailed = {
        zh: "插话写入失败",
        en: "steer write failed",
        ja: "差し込み書き込み失敗"
    },
    /// rpc 请求帧写入失败（ask/handover 等业务帧）。
    RtIntercomRequestWriteFailed = {
        zh: "请求写入失败",
        en: "request write failed",
        ja: "リクエスト書き込み失敗"
    },
    /// rpc 应答 body 类型不符预期（`{}` = Debug 输出，原样不译）。
    RtIntercomUnexpectedReply = {
        zh: "意外应答:{}",
        en: "unexpected reply: {}",
        ja: "予期しない応答: {}"
    },
    /// intercom socket 父目录创建失败（`{}` = Debug 引号路径，`{}` = 底层 io reason，原样不译）。
    CliIntercomMkDirFailed = {
        zh: "建 intercom 目录 {}: {}",
        en: "create intercom dir {}: {}",
        ja: "intercom ディレクトリ作成 {}: {}"
    },
    /// intercom serve 后台线程 join 异常退出。
    CliIntercomServeThreadDied = {
        zh: "intercom serve 线程异常退出",
        en: "intercom serve thread terminated abnormally",
        ja: "intercom serve スレッドが異常終了しました"
    },
    /// spawn daemon：socket 就绪超时（`{}` = Debug 引号时长，`{}` = 吞掉的 stdout，原样不译）。
    CliSpawnNotReady = {
        zh: "daemon socket 未在 {} 内就绪；daemon 输出：{}",
        en: "daemon socket not ready within {}; daemon output: {}",
        ja: "daemon socket が {} 以内に準備完了しません；daemon 出力: {}"
    },
    /// spawn daemon：子进程提前退出（`{}` = Debug 引号 exit status，`{}` = 吞掉的 stdout）。
    CliSpawnEarlyExit = {
        zh: "daemon 提前退出（{}）；daemon 输出：{}",
        en: "daemon exited early ({}); daemon output: {}",
        ja: "daemon が早期終了しました（{}）；daemon 出力: {}"
    },
    /// /skills 别名补全描述（`{}` = 目标技能名）。
    CliSkillAliasDesc = {
        zh: "技能 {}（别名）",
        en: "skill {} (alias)",
        ja: "スキル {}（エイリアス）"
    },
    /// attach：会话形态首版未接（`{}` = Debug 引号形态名）。
    CliAttachShapeUnsupported = {
        zh: "会话形态 {} 首版未接（attach 面：新建/指定 id 恢复；fork/continue 走本地路径）",
        en: "session shape {} not supported yet (attach: create/restore by id; fork/continue use local path)",
        ja: "セッション形式 {} は初版未対応（attach：新規/ID 復元；fork/continue はローカルパス）"
    },
    /// attach 事件投影：消息流结束标记。
    CliAttachMsgEnd = {
        zh: "── 消息结束 ──\n",
        en: "── message end ──\n",
        ja: "── メッセージ終了 ──\n"
    },
    /// /peers //tell 不可用提示（`{}` = 启动失败原因；main 启动臂）。
    CliIntercomDisabled = {
        zh: "soxbot: intercom 未启用（{}）——/peers //tell 不可用",
        en: "soxbot: intercom not enabled ({}) — /peers //tell unavailable",
        ja: "soxbot: intercom が無効（{}）— /peers //tell は利用できません"
    },
    /// handover payload：任务摘要段标题（`{}` = 最近 assistant 末段或占位）。
    TuiHandoverPayloadHead = {
        zh: "[handover 任务摘要]\n{}\n\n[handover 会话记录（尾部 {} 条）]\n",
        en: "[handover task summary]\n{}\n\n[handover session log (last {} entries)]\n",
        ja: "[handover タスク要約]\n{}\n\n[handover セッション記録（末尾 {} 件）]\n"
    },
    /// handover payload：无 assistant 记录时的摘要占位。
    TuiHandoverNoSummary = {
        zh: "（无）",
        en: "(none)",
        ja: "（なし）"
    },
    /// #171 T4：import 缺省标题（空 title ⇒ 服务端补——与 TUI 同缺省）。
    RtImportDefaultTitle = {
        zh: "导入会话",
        en: "Imported Session",
        ja: "インポートされたセッション"
    },
    /// T5-G：AcceptDegraded 的降级 reason（`RpcDetail::DegradedReason` 渲染，wire 载荷恒 zh）。
    /// zh 面逐字节复刻原 `negotiate::degraded_reason`（AC-10 判据同 `t5e_...` 冻结表）。
    RpcDetailDegradedReason = {
        zh: "版本降级接受：客户端 = {}，服务端 = {}；major 相同而 minor 不同 ⇒ 能力取交集，连接继续（本提示不得静默）。",
        en: "downgrade accepted: client = {}, server = {}; same major with different minor ⇒ capabilities are intersected, the connection continues (this notice must not be silenced).",
        ja: "バージョン低下を受け入れました：クライアント = {}、サーバー = {}；major が同じで minor が異なる ⇒ ケーパビリティは積集合、接続は継続します（この通知は黙殺できません）。"
    },
    /// T5-G：`parse_orchestration_mode` 值域外错误（runtime/graph.rs 渲染，恒 zh）。
    /// 占位符为 `{:?}` 预格式化后的 `mode` 串（catalog 宏只支持 `{}`，调用方负责 `{:?}` 形态）。
    OrchestrationModeInvalid = {
        zh: "未知编排模式 {}（M1b 值域：sequential；parallel → M4，ADR-014）",
        en: "unknown orchestration mode {} (M1b value domain: sequential; parallel → M4, ADR-014)",
        ja: "不明なオーケストレーションモード {}（M1b 値域：sequential；parallel → M4、ADR-014）"
    },
    /// T5-E：`--print-config-schema` 的 25 条 description（LLM 消费 schema 语义 ⇒ 固定 zh，
    /// 与 doctor 输出同判例；`SchemaDoc` 键单一真源，`doc_fixed_zh()` 恒 zh 渲染）。
    SchemaDocComment = {
        zh: "soxbot config.json schema（M1a 子集 + M1b 批C 扩展）——键名以 Epic #3 §4.10 逐字为准（schema_version snake_case，其余 camelCase；concurrency 三键为 snake_case 特例）",
        en: "soxbot config.json schema (M1a subset + M1b batch-C extensions) — key names follow Epic #3 §4.10 verbatim (schema_version snake_case, the rest camelCase; the three concurrency keys are a snake_case special case)",
        ja: "soxbot config.json スキーマ（M1a サブセット + M1b バッチC 拡張）——キー名は Epic #3 §4.10 に逐次従う（schema_version は snake_case、他は camelCase；concurrency の 3 キーは snake_case の特例）"
    },
    SchemaDocSchemaVersion = {
        zh: "schema 版本（M1a=1）",
        en: "schema version (M1a=1)",
        ja: "スキーマバージョン（M1a=1）"
    },
    SchemaDocDefaultProvider = {
        zh: "默认 provider（models.json 键名；非空）",
        en: "default provider (models.json key; non-empty)",
        ja: "デフォルト provider（models.json のキー名；空不可）"
    },
    SchemaDocDefaultModel = {
        zh: "默认模型（非空）",
        en: "default model (non-empty)",
        ja: "デフォルトモデル（空不可）"
    },
    SchemaDocDefaultThinking = {
        zh: "默认思考档位",
        en: "default thinking level",
        ja: "デフォルトの思考レベル"
    },
    SchemaDocSessionDir = {
        zh: "会话目录（支持前导 ~）",
        en: "session directory (leading ~ supported)",
        ja: "セッションディレクトリ（先頭の ~ 対応）"
    },
    SchemaDocUseKeychain = {
        zh: "#101-T3：keychain 凭据回退（解析顺序固定 ENV > keychain；缺省 false = M1a 行为）",
        en: "#101-T3: keychain credential fallback (resolution order is fixed ENV > keychain; default false = M1a behavior)",
        ja: "#101-T3：keychain 認証情報フォールバック（解決順は固定で ENV > keychain；既定 false = M1a の挙動）"
    },
    SchemaDocRunIdleTimeoutSecs = {
        zh: "父 Run 无进展判死阈值（秒）；缺省 300，0 = 关闭 idle 判据",
        en: "parent Run no-progress threshold (seconds); default 300, 0 = disable the idle judgement",
        ja: "親 Run の無進展判定しきい値（秒）；既定 300、0 = idle 判定を無効化"
    },
    SchemaDocRunMaxWallSecs = {
        zh: "父 Run 墙钟总预算（秒）；缺省 0 = 关闭（到点取消本轮且不续跑）",
        en: "parent Run wall-clock budget (seconds); default 0 = disabled (cancels the run without restarting)",
        ja: "親 Run のウォールクロック予算（秒）；既定 0 = 無効（到達で実行を取消し自動再開しない）"
    },
    SchemaDocRunEventBackpressure = {
        zh: "事件总线背压策略（慢消费者）：drop-oldest（缺省，丢最旧）| disconnect（断开慢消费者）",
        en: "event bus backpressure policy (slow consumer): drop-oldest (default, drop oldest) | disconnect",
        ja: "イベントバスの背圧ポリシー（遅い消費者）：drop-oldest（既定・最古を破棄）| disconnect（切断）"
    },
    SchemaDocRunEventCapacity = {
        zh: "事件总线每客户端容量（= EventsResume 历史窗口大小）；缺省 256",
        en: "event bus per-client capacity (= EventsResume history window); default 256",
        ja: "イベントバスのクライアントごと容量（= EventsResume の履歴ウィンドウ）；既定 256"
    },
    SchemaDocTheme = {
        zh: "#112-P5b：TUI 主题名（dark/light/system/自定义 themes/<name>.json；缺省=TUI 探测）",
        en: "#112-P5b: TUI theme name (dark/light/system/custom themes/<name>.json; default = TUI detection)",
        ja: "#112-P5b：TUI テーマ名（dark/light/system/カスタム themes/<name>.json；既定 = TUI 探知）"
    },
    SchemaDocAdvisorModel = {
        zh: "#151：顾问模型（provider/model 或短名；缺省=无顾问=现状）",
        en: "#151: advisor model (provider/model or short name; default = no advisor = status quo)",
        ja: "#151：アドバイザーモデル（provider/model または短縮名；既定 = アドバイザーなし = 現状）"
    },
    SchemaDocRole = {
        zh: "#232：默认角色名（roles/<name>.md + 同名 sidecar）；缺省 = 无角色；--role / /role 可覆盖",
        en: "#232: default role name (roles/<name>.md plus its sidecar); default = no role; --role / /role override it",
        ja: "#232：既定ロール名（roles/<name>.md と同名サイドカー）；既定 = ロールなし；--role / /role で上書き可"
    },
    SchemaDocClassifierModel = {
        zh: "#176 T4：分类器模型（provider/model 或短名；内部结构化判定用，缺省=不挂载）",
        en: "#176 T4: classifier model (provider/model or short name; for internal structured decisions, default = not mounted)",
        ja: "#176 T4：分類モデル（provider/model または短縮名；内部構造化判定用、既定 = 未マウント）"
    },
    SchemaDocJev = {
        zh: "#197（已废弃，decision-model D4 迁移段）：旧 Jev 段——读取即自动映射到 decision 段，两版本后移除",
        en: "#197 (deprecated, decision-model D4 migration): legacy Jev section — auto-mapped to the decision section on load, removed after two releases",
        ja: "#197（廃止予定、decision-model D4 移行）：旧 Jev セクション——読み込み時に decision セクションへ自動マッピング、2 バージョン後に削除"
    },
    SchemaDocDecision = {
        zh: "决策面配置（decision-model D2）：决策模型选型 + 高/中/低执行模型指配；provider/endpoint/key 全部在 models.json（缺省=整段缺失=关闭=现状）",
        en: "decision-plane config (decision-model D2): decision-model choice + high/mid/low execution tier assignment; provider/endpoint/key all live in models.json (default = section absent = off = status quo)",
        ja: "判定面設定（decision-model D2）：判定モデル選定 + high/mid/low 実行モデル割当；provider/endpoint/key はすべて models.json（既定 = セクションなし = オフ = 現状）"
    },
    SchemaDocDecisionModel = {
        zh: "决策模型（provider/model；models.json 中须标记 role=\"decision\"）",
        en: "decision model (provider/model; must be marked role=\"decision\" in models.json)",
        ja: "判定モデル（provider/model；models.json で role=\"decision\" 登録必須）"
    },
    SchemaDocDecisionHigh = {
        zh: "高档执行模型（provider/model；缺省 = 现役主力不替换；显式指配 = work 档与一切回落档的目标，须支持工具调用）",
        en: "high-tier execution model (provider/model; default = current primary, no replacement; when set, it is the target for work verdicts and all fallback paths, must support tool calling)",
        ja: "高域実行モデル（provider/model；既定 = 現行主力で置換なし；設定時は work 判定とすべてのフォールバック先、ツール呼び出し対応必須）"
    },
    SchemaDocDecisionMid = {
        zh: "中档执行模型（provider/model；light 判档且过 midThreshold 置信带时的目标；未配 ⇒ light 回落主力）",
        en: "mid-tier execution model (provider/model; target when a light verdict clears the midThreshold band; unset => light falls back to the primary)",
        ja: "中域実行モデル（provider/model；light 判定が midThreshold 帯を越えた際のターゲット；未設定なら主力へフォールバック）"
    },
    SchemaDocDecisionLow = {
        zh: "低档执行模型（provider/model；意图路由命中后的目标，须支持工具调用）",
        en: "low-tier execution model (provider/model; intent-routing hit target, must support tool calling)",
        ja: "低域実行モデル（provider/model；意図ルーティング命中時のターゲット、ツール呼び出し対応必須）"
    },
    SchemaDocDecisionMidThreshold = {
        zh: "mid 档置信带下限（light 判档须 ≥ 此值才下探 mid，缺省 0.85；不得小于 threshold）",
        en: "mid-tier confidence band floor (a light verdict needs >= this to drop to mid, default 0.85; must not be below threshold)",
        ja: "mid 確度帯の下限（light 判定はこの値以上で mid に低下、既定 0.85；threshold 未満は不可）"
    },
    SchemaDocTuiMode = {
        zh: "#178：全屏渲染模式（regular|fullscreen；缺省 fullscreen，DOC-6）",
        en: "#178: fullscreen rendering mode (regular|fullscreen; default fullscreen, DOC-6)",
        ja: "#178：全画面レンダリングモード（regular|fullscreen；既定 fullscreen、DOC-6）"
    },
    SchemaDocFullscreenScrollbar = {
        zh: "#178：全屏滚动条（auto|always|hidden；缺省 auto）",
        en: "#178: fullscreen scrollbar (auto|always|hidden; default auto)",
        ja: "#178：全画面スクロールバー（auto|always|hidden；既定 auto）"
    },
    SchemaDocFullscreenWheelScrollLines = {
        zh: "全屏滚轮行数（auto 或正整数）",
        en: "fullscreen wheel scroll lines (auto or a positive integer)",
        ja: "全画面ホイールのスクロール行数（auto または正の整数）"
    },
    SchemaDocFullscreenCopyOnSelect = {
        zh: "全屏选中即复制（缺省 true）",
        en: "fullscreen copy-on-select (default true)",
        ja: "全画面で選択時にコピー（既定 true）"
    },
    SchemaDocLang = {
        zh: "#173：语言覆盖（最高优先级，覆盖 LC_ALL/LC_MESSAGES/LANG/平台探测）；缺省=不覆盖；列表外一律回落 en",
        en: "#173: language override (highest priority, overrides LC_ALL/LC_MESSAGES/LANG/platform detection); default = no override; anything outside the list falls back to en",
        ja: "#173：言語オーバーライド（最優先。LC_ALL/LC_MESSAGES/LANG/プラットフォーム探知を上書き）；既定 = 上書きなし；リスト外はすべて en にフォールバック"
    },
    /// #198 T1：价格源选择（footer 成本计算的数据源）。
    SchemaDocPriceSource = {
        zh: "#198：价格源（footer 成本计算的数据源）；pricemon（缺省，CNY 计价）或 models-dev（USD 计价）",
        en: "#198: price source for footer cost; pricemon (default, CNY-priced) or models-dev (USD-priced)",
        ja: "#198：フッターのコスト計算の価格ソース；pricemon（既定、CNY 建て）または models-dev（USD 建て）"
    },
    /// #198 T1：成本显示币种（缺省跟随平台 locale，未识别回落 USD）。
    SchemaDocCurrency = {
        zh: "#198：成本显示币种（缺省跟随平台 locale，未识别回落 USD）",
        en: "#198: cost display currency (defaults to the platform locale; unknown locales fall back to USD)",
        ja: "#198：コスト表示通貨（既定はプラットフォームのロケールに従い、未検出は USD にフォールバック）"
    },
    SchemaDocApprovalMode = {
        zh: "审批模式（ADR-027：auto=不逐条审批（缺省，对齐 pi）；ask=交互逐条确认；deny-bash=一律拒绝）",
        en: "approval mode (ADR-027: auto = no per-item approval (default, aligned with pi); ask = interactive per-item confirmation; deny-bash = always reject)",
        ja: "承認モード（ADR-027：auto = 個別承認なし（既定、pi に準拠）；ask = 対話で個別確認；deny-bash = 常に拒否）"
    },
    /// **S5**：审批应答超时（单一键，TUI 与 daemon 同源）。
    SchemaDocApprovalAnswerTimeoutMs = {
        zh: "审批应答超时毫秒。缺省不超时（等业主作答）；显式配置后到点即 fail-closed 拒绝，且原因与「业主拒绝」区分。注意：等审批期间不计入 run.idleTimeoutSecs（等人不是卡住），但计入 run.maxWallSecs（总预算）",
        en: "approval answer timeout in milliseconds. when omitted there is no timeout (waits for the owner); when set, the request is denied fail-closed at the deadline with a reason distinct from an owner denial. note: waiting for approval does not count toward run.idleTimeoutSecs (waiting for a human is not a stall) but does count toward run.maxWallSecs (total budget)",
        ja: "承認応答のタイムアウト（ミリ秒）。省略時はタイムアウトなし（オーナーの回答を待つ）。設定時は期限で fail-closed 拒否し、理由は「オーナーの拒否」と区別される。注意：承認待ちは run.idleTimeoutSecs には算入されない（人間待ちは詰まりではない）が、run.maxWallSecs（総予算）には算入される"
    },
    SchemaDocMaxConcurrent = {
        zh: "全局同时 Run 数上限",
        en: "global cap on concurrent runs",
        ja: "同時実行 Run 数のグローバル上限"
    },
    SchemaDocPerSession = {
        zh: "单会话上限（≤ 全局）",
        en: "per-session cap (≤ global)",
        ja: "セッションごとの上限（≤ グローバル）"
    },
    SchemaDocQueuePolicy = {
        zh: "M1a 仅 fifo",
        en: "M1a supports fifo only",
        ja: "M1a は fifo のみ"
    },
    SchemaDocImages = {
        zh: "#131 T3.3：图像处理。**缺省自动降采样开**（>2000px 且只缩不放）；models.json 每模型 `images.autoResize` 可覆盖",
        en: "#131 T3.3: image handling. **auto downscale on by default** (>2000px, scale-down only); overridable per model via `images.autoResize` in models.json",
        ja: "#131 T3.3：画像処理。**既定で自動ダウンサンプル有効**（>2000px、縮小のみ）；models.json のモデルごとの `images.autoResize` で上書き可"
    },
    SchemaDocAutoResize = {
        zh: "超过 2000px 时是否自动降采样（只缩不放）。false ⇒ 不缩但超体积/硬上限仍 fail-loud（AC-11 的可关）",
        en: "whether to auto-downscale above 2000px (scale-down only). false ⇒ no scaling, but oversize/hard-limit still fail loudly (the AC-11 switch)",
        ja: "2000px 超過時に自動ダウンサンプルするか（縮小のみ）。false ⇒ 縮小しないが超過分/ハード上限は fail-loud のまま（AC-11 のスイッチ）"
    },
    SchemaDocNet = {
        zh: "#101-T1/T2 + ADR-018/019：web/fetch 工具（**缺省启用**）；外发**缺省免审批**（只读外发），域名策略是缺省姿态下的防线",
        en: "#101-T1/T2 + ADR-018/019: web/fetch tools (**enabled by default**); outbound is **approval-free by default** (read-only egress), and the domain policy is the defense line in that default posture",
        ja: "#101-T1/T2 + ADR-018/019：web/fetch ツール（**既定で有効**）；外向きは**既定で承認不要**（読み取り専用），ドメインポリシーが既定姿勢の防御線"
    },
    SchemaDocNetEnabled = {
        zh: "ADR-018：缺省 true（开箱可用）。false ⇒ fetch/web 不进注册表；可用 SOXBOT_NET_ENABLED=0 强制关",
        en: "ADR-018: default true (usable out of the box). false ⇒ fetch/web stay out of the registry; force off with SOXBOT_NET_ENABLED=0",
        ja: "ADR-018：既定 true（開封後すぐ使える）。false ⇒ fetch/web はレジストリに入らない。SOXBOT_NET_ENABLED=0 で強制オフ"
    },
    SchemaDocRequireApproval = {
        zh: "ADR-019：缺省 false（搜索/抓取免审批）。true ⇒ 走 ApprovalGate::approve_net（缺省拒）。denyDomains 不受本开关影响",
        en: "ADR-019: default false (search/fetch approval-free). true ⇒ goes through ApprovalGate::approve_net (default deny). denyDomains is unaffected by this switch",
        ja: "ADR-019：既定 false（検索/取得は承認不要）。true ⇒ ApprovalGate::approve_net を通る（既定は拒否）。denyDomains はこのスイッチの影響を受けない"
    },
    SchemaDocDenyDomains = {
        zh: "域名策略（后缀匹配）——**始终生效**，是缺省免审批姿态下的唯一防线",
        en: "domain policy (suffix match) — **always in effect**, the only defense line in the default approval-free posture",
        ja: "ドメインポリシー（後方一致）——**常に有効**。既定の承認不要姿勢における唯一の防御線"
    },
    SchemaDocMaxRetries = {
        zh: "传输层重试上限（AC-7/F9）",
        en: "transport-layer retry cap (AC-7/F9)",
        ja: "トランスポート層のリトライ上限（AC-7/F9）"
    },
    SchemaDocSearchProvider = {
        zh: "#119：检索 provider（缺省 ddg）",
        en: "#119: search provider (default ddg)",
        ja: "#119：検索 provider（既定 ddg）"
    },
    SchemaDocSearchSource = {
        zh: "检索来源（ddg=HTML 抓取零 key；searxng=实例 JSON API）",
        en: "search source (ddg = HTML scraping with no key; searxng = instance JSON API)",
        ja: "検索ソース（ddg = HTML 取得でキー不要；searxng = インスタンスの JSON API）"
    },
    SchemaDocSearchBaseUrl = {
        zh: "searxng 实例地址（如 https://searx.example）",
        en: "searxng instance address (e.g. https://searx.example)",
        ja: "searxng インスタンスのアドレス（例：https://searx.example）"
    },
    SchemaDocApiKeyRef = {
        zh: "凭据引用（仅 $ENV_VAR 或 keychain://…；R13 禁明文）",
        en: "credential reference (only $ENV_VAR or keychain://...; R13 forbids plaintext)",
        ja: "認証情報参照（$ENV_VAR または keychain://… のみ；R13 により平文は禁止）"
    },
    SchemaDocTopN = {
        zh: "单次返回条数（上限 10）",
        en: "results per call (cap 10)",
        ja: "1 回の返却件数（上限 10）"
    },
    // ───────────── /settings 菜单（#178；`crates/cli/src/tui_session.rs`） ─────────────
    /// 首层标题与提示。
    SettingsMenuTitle = {
        zh: "设置",
        en: "Settings",
        ja: "設定"
    },
    SettingsMenuHint = {
        zh: "ⓘ 设置项（{} 项；↑↓ 选 · Enter 进入 · Esc 取消）\n",
        en: "i: settings ({}; up/down navigate, Enter open, Esc cancel)\n",
        ja: "ⓘ 設定項目（{} 件；↑↓ 選択 · Enter で開く · Esc で取消）\n"
    },
    /// 当前值占位（Option 未设时如实显示）。
    SettingsValueUnset = {
        zh: "（未设）",
        en: "(unset)",
        ja: "（未設定）"
    },
    SettingsValueUnknown = {
        zh: "（未知）",
        en: "(unknown)",
        ja: "（不明）"
    },
    /// 二层标题（`{}` = 键名）。
    SettingsValueTitle = {
        zh: "设置：{}",
        en: "Setting: {}",
        ja: "設定：{}"
    },
    SettingsValueCurrent = {
        zh: "（当前）",
        en: "(current)",
        ja: "（現在）"
    },
    /// 首层接受进枚举二层的提示（`{}` = 键名）。
    SettingsValueHint = {
        zh: "ⓘ 设置 {}（↑↓ 选 · Enter 保存 · Esc 取消）\n",
        en: "i: set {} (up/down choose, Enter save, Esc cancel)\n",
        ja: "ⓘ {} を設定（↑↓ 選択 · Enter で保存 · Esc で取消）\n"
    },
    /// 自由文本项引导（`{}` = 键名）。
    SettingsTextHint = {
        zh: "ⓘ {} 为自由文本项——用 /settings set {} <值>\n",
        en: "ⓘ {} is free-form — use /settings set {} <value>\n",
        ja: "ⓘ {} は自由記述項です——/settings set {} <値> を使用\n"
    },
    /// 文本直设用法（`args` 分流臂）。
    SettingsSetUsage = {
        zh: "✘ 用法：/settings set <key> <value>（或无参进入菜单）\n",
        en: "✘ usage: /settings set <key> <value> (or run /settings with no args)\n",
        ja: "✘ 用法：/settings set <key> <value>（または引数なしでメニューを開く）\n"
    },
    SettingsKeyMissing = {
        zh: "✘ 设置键缺失（内部状态错）\n",
        en: "✘ setting key missing (internal state error)\n",
        ja: "✘ 設定キーが見つかりません（内部状態エラー）\n"
    },
    /// 17 个可设置项的说明（首层 detail 同源）。
    SetDocDefaultProvider = {
        zh: "默认 provider",
        en: "default provider",
        ja: "既定 provider"
    },
    SetDocDefaultModel = {
        zh: "默认模型",
        en: "default model",
        ja: "既定モデル"
    },
    SetDocDefaultThinkingLevel = {
        zh: "思考档位",
        en: "thinking level",
        ja: "思考レベル"
    },
    SetDocLang = {
        zh: "界面语言",
        en: "UI language",
        ja: "UI 言語"
    },
    SetDocTheme = {
        zh: "TUI 主题",
        en: "TUI theme",
        ja: "TUI テーマ"
    },
    SetDocTuiMode = {
        zh: "渲染模式",
        en: "render mode",
        ja: "描画モード"
    },
    SetDocFullscreenScrollbar = {
        zh: "全屏滚动条",
        en: "fullscreen scrollbar",
        ja: "全画面スクロールバー"
    },
    /// #198 T1：价格源选择（pricemon.net 缺省 / models.dev）。
    SetDocPriceSource = {
        zh: "价格源（footer 成本计算）",
        en: "price source (footer cost)",
        ja: "価格ソース（フッターのコスト表示）"
    },
    /// #198 T1：成本显示币种（缺省跟随平台 locale；8 选 1）。
    SetDocCurrency = {
        zh: "成本显示币种",
        en: "cost display currency",
        ja: "コスト表示通貨"
    },
    SetDocApprovalMode = {
        zh: "审批模式",
        en: "approval mode",
        ja: "承認モード"
    },
    SetDocMaxConcurrentRuns = {
        zh: "并发运行数",
        en: "concurrent runs",
        ja: "同時実行数"
    },
    SetDocPerSessionMax = {
        zh: "单会话并发上限",
        en: "per-session concurrency",
        ja: "セッション毎の同時実行上限"
    },
    SetDocQueuePolicy = {
        zh: "排队策略",
        en: "queue policy",
        ja: "キュー方式"
    },
    SetDocLoggingLevel = {
        zh: "日志级别",
        en: "log level",
        ja: "ログレベル"
    },
    SetDocAutoResize = {
        zh: "图像自动缩放",
        en: "image auto-resize",
        ja: "画像自動縮小"
    },
    SetDocUseKeychain = {
        zh: "keychain 凭据回退",
        en: "keychain credential fallback",
        ja: "keychain 認証情報フォールバック"
    },
    SetDocNetEnabled = {
        zh: "net 工具开关",
        en: "net tools toggle",
        ja: "net ツールの有効化"
    },
    SetDocNetRequireApproval = {
        zh: "net 逐次审批",
        en: "per-call net approval",
        ja: "net 都度承認"
    },
    SetDocSearchProvider = {
        zh: "搜索源",
        en: "search source",
        ja: "検索ソース"
    },
    /// T5-E：`runtime/doctor.rs` 27 行（凭据链 7 + 主报告/导出 13）。
    /// doctor 输出是**机器可读面**（`doctor --export` JSON/txt 同源，§26.4 判例）⇒
    /// 构造点**固定 zh 渲染**，`Doc*` 键单一真源；`name`/`detail` 字段保持 `String`（序列化面不变）。
    DocCredName = {
        zh: "凭据 provider {}",
        en: "credential provider {}",
        ja: "認証情報 provider {}"
    },
    DocCredR13Plaintext = {
        zh: "违反 R13：apiKey 必须是 $ENV 引用（明文落盘禁止）",
        en: "violates R13: apiKey must be a $ENV reference (plaintext on disk is forbidden)",
        ja: "R13 違反：apiKey は $ENV 参照でなければなりません（平文保存は禁止）"
    },
    DocCredR13EmptyVar = {
        zh: "R13：$ 后变量名为空",
        en: "R13: variable name after $ is empty",
        ja: "R13：$ の後の変数名が空です"
    },
    DocCredEnvHit = {
        zh: "ENV 命中（{}）——值不回显",
        en: "ENV hit ({}) — value not echoed",
        ja: "ENV ヒット（{}）——値は表示しません"
    },
    DocCredKeychainHit = {
        zh: "ENV 未命中，keychain 命中（{}）——值不回显",
        en: "ENV miss, keychain hit ({}) — value not echoed",
        ja: "ENV 未ヒット、keychain ヒット（{}）——値は表示しません"
    },
    DocCredBothMiss = {
        zh: "ENV 与 keychain 均未命中（{}）——该 provider 运行时将不可用",
        en: "both ENV and keychain missed ({}) — this provider will be unavailable at runtime",
        ja: "ENV と keychain の両方で未ヒット（{}）——この provider は実行時に利用できません"
    },
    DocCredKeychainErr = {
        zh: "ENV 未命中；keychain 读取失败（{}）：{}",
        en: "ENV miss; keychain read failed ({}): {}",
        ja: "ENV 未ヒット；keychain 読み込み失敗（{}）：{}"
    },
    DocCredNonMacos = {
        zh: "ENV 未命中（{}）；keychain 探测跳过（非 macOS）",
        en: "ENV miss ({}); keychain probe skipped (non-macOS)",
        ja: "ENV 未ヒット（{}）；keychain 探索をスキップ（macOS 以外）"
    },
    /// #176 T2 `auth`：provider 无鉴权（apiKey 缺省 = 无鉴权头）。
    DocCredNoAuth = {
        zh: "无鉴权（未配置 apiKey）",
        en: "no auth (apiKey not configured)",
        ja: "認証なし（apiKey 未設定）"
    },
    /// #176 T2 `auth`：keychain:// 引用面（形态可查，不在此展开解析）。
    DocCredKeychainRef = {
        zh: "keychain 引用（{}）——实际解析在运行时进行",
        en: "keychain reference ({}) — resolved at runtime",
        ja: "keychain 参照（{}）——実際の解決は実行時"
    },
    /// #176 T2 `auth check`：缺失汇总（决定 exit 1）。
    DocCredMissingSummary = {
        zh: "{} 个 provider 凭据缺失——auth check 退出码 1",
        en: "{} provider(s) missing credentials — auth check exits 1",
        ja: "{} 件の provider の認証情報が欠落——auth check は終了コード 1"
    },
    DocNameVersion = {
        zh: "版本",
        en: "version",
        ja: "バージョン"
    },
    DocNameRoot = {
        zh: "根目录",
        en: "root directory",
        ja: "ルートディレクトリ"
    },
    DocRootMissing = {
        zh: "{} 不存在（先 soxbot --init）",
        en: "{} does not exist (run soxbot --init first)",
        ja: "{} が存在しません（先に soxbot --init を実行）"
    },
    DocCfgOkNoWarn = {
        zh: "解析与校验通过（无警告）",
        en: "parse and validation passed (no warnings)",
        ja: "解析と検証に合格（警告なし）"
    },
    DocCfgWarnCount = {
        zh: "解析通过，警告 {} 条：{}",
        en: "parse passed, {} warning(s): {}",
        ja: "解析に合格、警告 {} 件：{}"
    },
    DocModelsParsed = {
        zh: "解析通过——providers {} 个",
        en: "parse passed — {} provider(s)",
        ja: "解析に合格——provider {} 件"
    },
    DocModelsEmpty = {
        zh: "providers 为空——无可用 provider",
        en: "providers is empty — no usable provider",
        ja: "providers が空です——利用可能な provider がありません"
    },
    DocModelsNoSection = {
        zh: "providers 段缺失或非对象",
        en: "providers section missing or not an object",
        ja: "providers セクションが欠落しているかオブジェクトではありません"
    },
    DocSkillsFound = {
        zh: "发现技能 {} 个（用户级+工作区级）",
        en: "found {} skill(s) (user-level + workspace-level)",
        ja: "スキルを {} 件発見（ユーザー級+ワークスペース級）"
    },
    DocSkillsWithErrors = {
        zh: "发现技能 {} 个；坏条目 {} 个：{}",
        en: "found {} skill(s); {} bad entries: {}",
        ja: "スキルを {} 件発見；不正エントリ {} 件：{}"
    },
    DocSanitizeNote1 = {
        zh: "[sanitize 声明] 本报告不含任何密钥值：凭据探测仅记录命中状态；",
        en: "[sanitize statement] this report contains no secret values: credential probing records hit status only;",
        ja: "[サニタイズ宣言] 本レポートには秘密値を含みません：認証情報の探索はヒット状態のみ記録；"
    },
    DocSanitizeNote2 = {
        zh: "models.json 若存在明文 apiKey（R13 违规），此处仅记 [REDACTED] 不记值。",
        en: "if models.json contains a plaintext apiKey (R13 violation), only [REDACTED] is recorded here, not the value.",
        ja: "models.json に平文 apiKey（R13 違反）がある場合、ここでは値を記録せず [REDACTED] のみ記録します。"
    },
    DocR13RedactLine = {
        zh: "R13 违规：provider {} 的 apiKey 为明文——[REDACTED]",
        en: "R13 violation: provider {} has a plaintext apiKey — [REDACTED]",
        ja: "R13 違反：provider {} の apiKey が平文です——[REDACTED]"
    },
    /// T5-E：`runtime/run.rs` 剩余 48 行（契约①/journal/prompt 组装/附件/stdin 面）+ graph 7
    /// + installer 5 + config_ops 3。契约①（`failure_contract`/`RunOutcome::Failed`）与 journal
    /// 落盘**恒 zh**（持久化/机器可读面，§26.4 判例）；构造点用 `rtzh()`（`error::doc_fixed_zh` 同源）。
    RtRunBgTaskFinished = {
        zh: "[后台任务 {} 完成] exit: {}\n{}",
        en: "[background task {} finished] exit: {}\n{}",
        ja: "[バックグラウンドタスク {} 完了] exit: {}\n{}"
    },
    /// #224 §5.3（ADR-031 D2 维持）：孤儿化消息行（journal 持久面，构造点 `rtzh()` 恒 zh）。
    /// 措辞与 TUI 面 `TuiEvBgOrphaned` 同族：「被终止（未完成即收掉，结果未回收）」——
    /// 与任务自身失败（exit≠0）显式区分；两条派发路径（Run 结束清理 / 外部 kill）共用。
    RtRunBgTaskOrphaned = {
        zh: "[后台任务 {} 被终止] 未完成即收掉（结果未回收）：{}",
        en: "[background task {} terminated] killed before completion (result not collected): {}",
        ja: "[バックグラウンドタスク {} 終了] 未完了のまま回収（結果は未回収）：{}"
    },
    RtRunAdvisorRankLow = {
        zh: "顾问「{}/{}」rank={} < 主模型「{}/{}」rank={}（顾问须 ≥ 主模型）",
        en: "advisor \"{}/{}\" rank={} < main model \"{}/{}\" rank={} (advisor must be >= main)",
        ja: "アドバイザー「{}/{}」rank={} < 主モデル「{}/{}」rank={}（アドバイザーは主モデル以上が必要）"
    },
    RtRunFlagReadFailed = {
        zh: "{} 读文件失败 `{}`：{}",
        en: "{} failed to read file `{}`: {}",
        ja: "{} がファイル `{}` の読み込みに失敗：{}"
    },
    RtRunStdinReadFailed = {
        zh: "stdin 读取失败：{}",
        en: "failed to read stdin: {}",
        ja: "stdin の読み込みに失敗：{}"
    },
    RtRunStdinTooLarge = {
        zh: "stdin 超过上限 {} 字节——请先落成文件，再用 @file 传入",
        en: "stdin exceeds the {}-byte limit — write it to a file first and pass it via @file",
        ja: "stdin が上限 {} バイトを超えました——先にファイルに書き出し、@file で渡してください"
    },
    RtRunStdinNotUtf8 = {
        zh: "stdin 不是合法 UTF-8 文本（图片请用 @file 传入）",
        en: "stdin is not valid UTF-8 text (pass images via @file)",
        ja: "stdin は有効な UTF-8 テキストではありません（画像は @file で渡してください）"
    },
    RtRunAttachRejected = {
        zh: "附件 {}：{}",
        en: "attachment {}: {}",
        ja: "添付 {}：{}"
    },
    RtRunAttachReadFailed = {
        zh: "附件读取失败（{}）：{}——路径按工作目录解析：{}",
        en: "failed to read attachment ({}): {} — paths resolve against the working directory: {}",
        ja: "添付の読み込みに失敗（{}）：{}——パスは作業ディレクトリ基準で解決：{}"
    },
    RtRunAttachUnsupported = {
        zh: "附件 {} 既不是合法 UTF-8 文本，也不是受支持的图像（PNG/JPEG/WebP/GIF）",
        en: "attachment {} is neither valid UTF-8 text nor a supported image (PNG/JPEG/WebP/GIF)",
        ja: "添付 {} は有効な UTF-8 テキストでも対応画像（PNG/JPEG/WebP/GIF）でもありません"
    },
    RtRunAttachImageTag = {
        zh: "[图像 {} {}×{}（附件 {}）]",
        en: "[image {} {}x{} (attachment {})]",
        ja: "[画像 {} {}×{}（添付 {}）]"
    },
    RtRunDecodeAttachTag = {
        zh: "{}（附件：{}）",
        en: "{} (attachment: {})",
        ja: "{}（添付：{}）"
    },
    RtRunAttachPersistFailed = {
        zh: "附件消息落盘失败：{}",
        en: "failed to persist attachment message: {}",
        ja: "添付メッセージの永続化に失敗：{}"
    },
    RtRunModelsLoadFailed = {
        zh: "models.json 加载失败：{}",
        en: "failed to load models.json: {}",
        ja: "models.json の読み込みに失敗：{}"
    },
    /// `runtime dream`：模型不可用（重试耗尽/取消）——fail-closed，库不变。
    RtDreamUnavailable = {
        zh: "dream 复核未完成（provider 不可用）：{}——约束库未改动。",
        en: "dream review incomplete (provider unavailable): {} — constraint store unchanged.",
        ja: "dream レビューが未完了（プロバイダ利用不可）：{} — 制約ストアは変更されていません。"
    },
    /// `runtime dream`：模型输出不可解析/不合规——fail-closed，库不变。
    RtDreamMalformed = {
        zh: "dream 复核输出不合规：{}——约束库未改动。",
        en: "dream review output invalid: {} — constraint store unchanged.",
        ja: "dream レビュー出力が不正：{} — 制約ストアは変更されていません。"
    },
    RtRunModelSelectFailed = {
        zh: "模型选择失败：{}",
        en: "model selection failed: {}",
        ja: "モデル選択に失敗：{}"
    },
    // #197 T3：意图路由装配失败（fail-loud——配置错不得静默当没配）。
    RtRunIntentRouteAssembleFailed = {
        zh: "意图路由配置无效：{}",
        en: "invalid intent routing config: {}",
        ja: "インテントルーティング設定が不正：{}"
    },
    RtRunSessionIndexOpenFailed = {
        zh: "会话索引打开失败：{}",
        en: "failed to open session index: {}",
        ja: "セッションインデックスを開けません：{}"
    },
    RtRunSessionCreateFailed = {
        zh: "会话创建失败：{}",
        en: "failed to create session: {}",
        ja: "セッションの作成に失敗：{}"
    },
    RtRunUserMsgPersistFailed = {
        zh: "用户消息落盘失败：{}",
        en: "failed to persist user message: {}",
        ja: "ユーザーメッセージの永続化に失敗：{}"
    },
    RtRunNoSessionExclusive = {
        zh: "--no-session 与既有会话续跑互斥",
        en: "--no-session conflicts with resuming an existing session",
        ja: "--no-session と既存セッションの再開は併用できません"
    },
    RtRunSessionOpenFailed = {
        zh: "会话打开失败：{}",
        en: "failed to open session: {}",
        ja: "セッションを開けません：{}"
    },
    RtRunHistoryLoadFailed = {
        zh: "历史装载失败：{}",
        en: "failed to load history: {}",
        ja: "履歴の読み込みに失敗：{}"
    },
    RtRunPostCompactLoadFailed = {
        zh: "压缩后历史装载失败：{}",
        en: "failed to load post-compaction history: {}",
        ja: "圧縮後の履歴の読み込みに失敗：{}"
    },
    RtRunCompactMarkPersistFailed = {
        zh: "压缩标记落盘失败：{}",
        en: "failed to persist compaction marker: {}",
        ja: "圧縮マーカーの永続化に失敗：{}"
    },
    RtRunCompactMarkReadFailed = {
        zh: "压缩标记读取失败：{}",
        en: "failed to read compaction marker: {}",
        ja: "圧縮マーカーの読み込みに失敗：{}"
    },
    RtRunThinkingLevelInvalid = {
        zh: "思考档位配置非法：{}",
        en: "invalid thinking level configuration: {}",
        ja: "思考レベルの設定が不正です：{}"
    },
    RtRunConclusionTag = {
        zh: "[运行结论]\n{}",
        en: "[run conclusion]\n{}",
        ja: "[実行結論]\n{}"
    },
    RtRunParentResultTag = {
        zh: "「父节点 {} 结果」\n{}\n\n{}",
        en: "\"result of parent node {}\"\n{}\n\n{}",
        ja: "「親ノード {} の結果」\n{}\n\n{}"
    },
    RtRunNodeNotInGraph = {
        zh: "节点 {} 不在图内（内部不变量破坏）",
        en: "node {} is not in the graph (internal invariant violated)",
        ja: "ノード {} がグラフ内にありません（内部不変条件の破壊）"
    },
    RtRunNodeFailed = {
        zh: "节点 {} 失败",
        en: "node {} failed",
        ja: "ノード {} が失敗しました"
    },
    RtGraphEmptyNodeId = {
        zh: "非法图：存在空节点 id",
        en: "invalid graph: empty node id",
        ja: "不正なグラフ：空のノード id があります"
    },
    RtGraphDupNodeId = {
        zh: "非法图：重复 node_id {}",
        en: "invalid graph: duplicate node_id {}",
        ja: "不正なグラフ：node_id {} が重複しています"
    },
    RtGraphSelfRef = {
        zh: "非法图：节点 {} 自引用（边自环或 parent_id 指向自身）",
        en: "invalid graph: node {} references itself (self-loop edge or parent_id pointing to itself)",
        ja: "不正なグラフ：ノード {} が自己参照しています（自己ループ辺または自身を指す parent_id）"
    },
    RtGraphDanglingEdge = {
        zh: "非法图：悬空 edge {} → {}（端点不存在）",
        en: "invalid graph: dangling edge {} -> {} (endpoint does not exist)",
        ja: "不正なグラフ：ぶら下がりエッジ {} → {}（端点が存在しません）"
    },
    RtGraphMissingRef = {
        zh: "非法图：节点 {} 的 {} 引用不存在的节点 {}",
        en: "invalid graph: node {}'s {} references non-existent node {}",
        ja: "不正なグラフ：ノード {} の {} が存在しないノード {} を参照しています"
    },
    RtGraphTriInconsistent = {
        zh: "非法图：节点 {} 的 child_ids/edges/parent_id 三方不一致",
        en: "invalid graph: node {}'s child_ids/edges/parent_id are mutually inconsistent",
        ja: "不正なグラフ：ノード {} の child_ids/edges/parent_id が互いに整合していません"
    },
    RtGraphCycle = {
        zh: "非法图：环含节点 {}",
        en: "invalid graph: cycle contains nodes {}",
        ja: "不正なグラフ：循環にノード {} が含まれています"
    },
    RtInstRegistryEmpty = {
        zh: "registry 为空——无已安装技能（先 soxbot install）",
        en: "registry is empty — no installed skills (run soxbot install first)",
        ja: "registry が空です——インストール済みスキルがありません（先に soxbot install を実行）"
    },
    RtInstEntryMissingFields = {
        zh: "✘ registry 条目缺 name/kind/source——跳过",
        en: "✘ registry entry is missing name/kind/source — skipping",
        ja: "✘ registry エントリに name/kind/source がありません——スキップします"
    },
    RtInstUpdated = {
        zh: "✔ {}（{}）已更新——{} 个文件",
        en: "✔ {} ({}) updated — {} file(s)",
        ja: "✔ {}（{}）を更新しました——{} 件のファイル"
    },
    RtInstModelsUntouched = {
        zh: "models.json 属用户所有——update 不覆写（{}）",
        en: "models.json is user-owned — update does not overwrite it ({})",
        ja: "models.json はユーザー所有です——update は上書きしません（{}）"
    },
    /// installer：models 列缺省占位（恒 zh 判例函数，ADR-040）。
    RtInstNoModels = {
        zh: "（无）",
        en: "(none)",
        ja: "（なし）"
    },
    RtInstNoProvidersSection = {
        zh: "providers 段缺失或非对象",
        en: "providers section missing or not an object",
        ja: "providers セクションが欠落しているかオブジェクトではありません"
    },
    RtInstOfficialUpdated = {
        zh: "✔ 官方技能已更新：{} 个条目（{}）",
        en: "✔ official skills updated: {} entr(ies) ({})",
        ja: "✔ 公式スキルを更新しました：{} 件（{}）"
    },
    RtInstOfficialUpToDate = {
        zh: "✔ 官方技能已是最新：{} 个条目（{}）",
        en: "✔ official skills already up to date: {} entr(ies) ({})",
        ja: "✔ 公式スキルは最新です：{} 件（{}）"
    },
    RtInstOfficialFetchFailed = {
        zh: "✘ 本次无法检查官方技能更新：{}（已装的技能仍可用）",
        en: "✘ could not check official skill updates this time: {} (installed skills still work)",
        ja: "✘ 今回、公式スキルの更新を確認できませんでした：{}（インストール済みのスキルは引き続き利用可能）"
    },
    RtInstOfficialUnavailable = {
        zh: "✘ 官方技能未安装，且本次拉取失败：{}（稍后重试 soxbot update skills）",
        en: "✘ official skills are not installed and this fetch failed: {} (retry later with soxbot update skills)",
        ja: "✘ 公式スキルが未インストールで、今回の取得も失敗しました：{}（後で soxbot update skills を再実行）"
    },
    RtInstOfficialNoEntry = {
        zh: "✘ 官方技能包内没有找到任何 <id>/SKILL.md——检查仓库布局",
        en: "✘ no <id>/SKILL.md found in the official skills archive — check the repository layout",
        ja: "✘ 公式スキルアーカイブに <id>/SKILL.md が 1 件もありません——リポジトリ構成を確認してください"
    },
    RtInstOfficialCheckHint = {
        zh: "官方技能有更新（{} → {}）：/update skills 应用",
        en: "official skill update available ({} → {}): apply with /update skills",
        ja: "公式スキルの更新があります（{} → {}）：/update skills で適用"
    },
    RtInstOfficialCheckOffline = {
        zh: "本次无法检查官方技能更新（离线或超时）：已装的技能仍可用",
        en: "could not check official skill updates this time (offline or timed out): installed skills still work",
        ja: "今回、公式スキルの更新を確認できませんでした（オフラインまたはタイムアウト）：インストール済みのスキルは引き続き利用可能"
    },
    RtOpsKeyUpdated = {
        zh: "「{}」已更新（复验通过）",
        en: "\"{}\" updated (re-validation passed)",
        ja: "「{}」を更新しました（再検証に合格）"
    },
    RtOpsWarnHeader = {
        zh: "\n\n警告：\n",
        en: "\n\nWarnings:\n",
        ja: "\n\n警告一覧：\n"
    },
    RtOpsWarnLine = {
        zh: "警告：{}\n",
        en: "Warning: {}\n",
        ja: "注意：{}\n"
    },
    /// T5-E：`core/prompt/assembly.rs` view()（`/view-prompt` 调试导出，7 行）
    /// + `discovery.rs` 注记 1 行。core 内无全局 lang 态 ⇒ 构造点固定 zh（分面，§26.4 判例）。
    ViewPromptHeader = {
        zh: "== soxbot 指令装配视图 ==\n前缀 {} 字节（层 1–5；缓存判据：同配置 byte-identical）\n",
        en: "== soxbot instruction assembly view ==\nprefix {} bytes (layers 1–5; cache criterion: byte-identical for the same config)\n",
        ja: "== soxbot 命令アセンブルビュー ==\nプレフィックス {} バイト（レイヤー 1–5；キャッシュ判定：同一設定なら byte-identical）\n"
    },
    ViewPromptSegment = {
        zh: "\n[{}/6] {} ← 来源: {}",
        en: "\n[{}/6] {} <- source: {}",
        ja: "\n[{}/6] {} ← ソース: {}"
    },
    ViewPromptNonPrefixDivider = {
        zh: "\n── 以下不计入缓存前缀 ──\n",
        en: "\n── below is excluded from the cache prefix ──\n",
        ja: "\n── 以下はキャッシュプレフィックスに含まれません ──\n"
    },
    ViewPromptUserTurn = {
        zh: "[6/6] user/turn ← 来源: {}",
        en: "[6/6] user/turn <- source: {}",
        ja: "[6/6] user/turn ← ソース: {}"
    },
    ViewPromptNone = {
        zh: "（无）",
        en: "(none)",
        ja: "（なし）"
    },
    ViewPromptAvailableMeta = {
        zh: "可用性元数据: {}",
        en: "availability metadata: {}",
        ja: "可用性メタデータ: {}"
    },
    ViewPromptNotes = {
        zh: "发现注记: {}",
        en: "discovery notes: {}",
        ja: "発見メモ: {}"
    },
    DiscoveryOverrideNote = {
        zh: "替代同目录 AGENTS.md",
        en: "overrides the AGENTS.md in the same directory",
        ja: "同ディレクトリの AGENTS.md を置き換えます"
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
    RtCfgOfficialFetchFailed = {
        zh: "拉取官方技能失败：{}（{}）",
        en: "failed to fetch official skills: {} ({})",
        ja: "公式スキルの取得に失敗：{}（{}）"
    },
    RtCfgOfficialUnpackFailed = {
        zh: "官方技能包解包失败：{}",
        en: "failed to unpack the official skills archive: {}",
        ja: "公式スキルアーカイブの展開に失敗：{}"
    },
    RtCfgOfficialLayoutUnexpected = {
        zh: "官方技能包布局不符合预期（缺少 skills/ 子树）：{}",
        en: "the official skills archive has an unexpected layout (no skills/ subtree): {}",
        ja: "公式スキルアーカイブのレイアウトが想定外です（skills/ サブツリーがありません）：{}"
    },
    RtCfgUnsupportedEntryType = {
        zh: "官方技能包内含不支持的条目（技能包应只含普通文件与目录）：{}（{}）",
        en: "the official skills archive contains an unsupported entry (skill packages should hold only regular files and directories): {} ({})",
        ja: "公式スキルアーカイブに未対応のエントリが含まれています（スキルパッケージは通常ファイルとディレクトリのみ）：{}（{}）"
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

    // ── #171 T5：模型/档位热切换错误（`crates/runtime/src/switch.rs`；wire 恒 zh 判例） ──
    /// 模型热切换：模型目标为空。
    SwitchModelEmpty = {
        zh: "模型目标为空",
        en: "model target is empty",
        ja: "モデル目標が空です"
    },
    /// 会话模型隔离：model.switch 成功回执（daemon 面 wire 消息）。
    RtSwitchSessionScoped = {
        zh: "会话 {} 的模型已切换为 {}/{}（仅本会话生效）",
        en: "session {} model switched to {}/{} (this session only)",
        ja: "セッション {} のモデルを {}/{} に切替えました（本セッションのみ）"
    },
    /// 思考档位热切换：未知档位（`{}` = 档位值，`{}` = 值域表）。
    SwitchThinkingUnknown = {
        zh: "未知思考档位 {}(值域:{})",
        en: "unknown thinking level {} (allowed: {})",
        ja: "不明な思考レベル {}（許容: {}）"
    },

    // ── T5-D：core 杂项文案（session/decode/fs_tools/agent/skills/roles/tools） ──
    // ★ 本区键的**占位符一律为顺序 `{}`**（catalog! 仅支持）；命名占位符不合法。
    // ★ `{op}` 载荷按「原样不译」纪律（§23.2）：op 动词是模板一部分，op 本身入表。

    /// session op：`创建会话目录`。
    SesOpCreateDir = { zh: "创建会话目录", en: "create session directory", ja: "セッションディレクトリの作成" },
    /// session op：`枚举会话目录`。
    SesOpEnumDir = { zh: "枚举会话目录", en: "enumerate session directories", ja: "セッションディレクトリの列挙" },
    /// session op：`读取目录项`。
    SesOpReadDirEntry = { zh: "读取目录项", en: "read directory entry", ja: "ディレクトリエントリの読み取り" },
    /// session op：`打开会话文件以强制落盘`。
    SesOpOpenForFsync = { zh: "打开会话文件以强制落盘", en: "open session file for fsync", ja: "fsync のためセッションファイルを開く" },
    /// session op：`强制落盘会话文件`。
    SesOpFsyncFile = { zh: "强制落盘会话文件", en: "fsync session file", ja: "セッションファイルの fsync" },
    /// session op：`打开索引库`。
    SesOpOpenDb = { zh: "打开索引库", en: "open index database", ja: "インデックス DB を開く" },
    /// session op：`设置 WAL`。
    SesOpSetWal = { zh: "设置 WAL", en: "set WAL", ja: "WAL を設定" },
    /// session op：`读取 journal_mode`。
    SesOpReadJournalMode = { zh: "读取 journal_mode", en: "read journal_mode", ja: "journal_mode の読み取り" },
    /// session op：`设置 synchronous`。
    SesOpSetSynchronous = { zh: "设置 synchronous", en: "set synchronous", ja: "synchronous を設定" },
    /// session op：`启用外键`。
    SesOpEnableFk = { zh: "启用外键", en: "enable foreign keys", ja: "外部キーを有効化" },
    /// session op：`探测 meta 表`。
    SesOpProbeMeta = { zh: "探测 meta 表", en: "probe meta table", ja: "meta テーブルの存在確認" },
    /// session op：`初始化 schema v2`。
    SesOpInitSchemaV2 = { zh: "初始化 schema v2", en: "initialize schema v2", ja: "スキーマ v2 の初期化" },
    /// session op：`插入会话行`。
    SesOpInsertSession = { zh: "插入会话行", en: "insert session row", ja: "セッション行の挿入" },
    /// session op：`更新消息计数`。
    SesOpUpdateMsgCount = { zh: "更新消息计数", en: "update message counts", ja: "メッセージ数の更新" },
    /// session op：`查询工作区会话列表`。
    SesOpQueryWsSessions = { zh: "查询工作区会话列表", en: "query workspace session list", ja: "ワークスペース別セッション一覧の照会" },
    /// session op：`枚举工作区会话行`。
    SesOpEnumWsRows = { zh: "枚举工作区会话行", en: "enumerate workspace session rows", ja: "ワークスペース別セッション行の列挙" },
    /// session op：`读取工作区会话行`。
    SesOpReadWsRow = { zh: "读取工作区会话行", en: "read workspace session row", ja: "ワークスペース別セッション行の読み取り" },
    /// session op：`查询会话列表`。
    SesOpQuerySessions = { zh: "查询会话列表", en: "query session list", ja: "セッション一覧の照会" },
    /// session op：`枚举会话行`。
    SesOpEnumRows = { zh: "枚举会话行", en: "enumerate session rows", ja: "セッション行の列挙" },
    /// session op：`读取会话行`。
    SesOpReadRow = { zh: "读取会话行", en: "read session row", ja: "セッション行の読み取り" },
    /// session op：`更新会话时间`。
    SesOpUpdateTime = { zh: "更新会话时间", en: "update session timestamp", ja: "セッション時刻の更新" },
    /// session op：`插入 Run 行`。
    SesOpInsertRun = { zh: "插入 Run 行", en: "insert run row", ja: "Run 行の挿入" },
    /// session op：`更新 Run 状态`。
    SesOpUpdateRunState = { zh: "更新 Run 状态", en: "update run state", ja: "Run 状態の更新" },
    /// session op：`查询未完成 Run`。
    SesOpQueryUnfinished = { zh: "查询未完成 Run", en: "query unfinished runs", ja: "未完了 Run の照会" },
    /// session op：`枚举未完成 Run`。
    SesOpEnumUnfinished = { zh: "枚举未完成 Run", en: "enumerate unfinished runs", ja: "未完了 Run の列挙" },
    /// session op：`读取 Run 行`。
    SesOpReadRun = { zh: "读取 Run 行", en: "read run row", ja: "Run 行の読み取り" },
    /// session op：`fork 计数同步`。
    SesOpSyncFork = { zh: "fork 计数同步", en: "sync fork counters", ja: "fork カウンタの同期" },
    /// session op：`重命名会话`。
    SesOpRename = { zh: "重命名会话", en: "rename session", ja: "セッション名の変更" },
    /// session op：`写入会话模型选择`。
    SesOpSetModel = { zh: "写入会话模型选择", en: "write session model override", ja: "セッションモデル選択の書き込み" },
    /// session op：`导入计数同步`。
    SesOpSyncImport = { zh: "导入计数同步", en: "sync import counters", ja: "インポートカウンタの同期" },
    /// session op：`查询会话`。
    SesOpQuerySession = { zh: "查询会话", en: "query session", ja: "セッションの照会" },
    /// session op：`查询会话 Run`。
    SesOpQuerySessionRuns = { zh: "查询会话 Run", en: "query session runs", ja: "セッション Run の照会" },
    /// session op：`枚举会话 Run`。
    SesOpEnumSessionRuns = { zh: "枚举会话 Run", en: "enumerate session runs", ja: "セッション Run の列挙" },
    /// session op：`查询 Run`。
    SesOpQueryRun = { zh: "查询 Run", en: "query run", ja: "Run の照会" },
    /// session op：`获取连接锁`。
    SesOpConnLock = { zh: "获取连接锁", en: "acquire connection lock", ja: "接続ロックの取得" },
    /// session op：`创建会话文件`。
    SesJrCreate = { zh: "创建会话文件", en: "create session file", ja: "セッションファイルの作成" },
    /// session op：`同步会话文件头`。
    SesJrFsyncHeader = { zh: "同步会话文件头", en: "fsync session file header", ja: "セッションファイルヘッダの fsync" },
    /// session op：`读会话文件`。
    SesJrRead = { zh: "读会话文件", en: "read session file", ja: "セッションファイルの読み取り" },
    /// session op：`打开会话文件以修复撕裂尾`。
    SesJrOpenRepair = { zh: "打开会话文件以修复撕裂尾", en: "open session file to repair torn tail", ja: "テール修復のためセッションファイルを開く" },
    /// session op：`截断撕裂尾`。
    SesJrTruncate = { zh: "截断撕裂尾", en: "truncate torn tail", ja: "破損テールの切り詰め" },
    /// session op：`同步撕裂尾修复`。
    SesJrFsyncRepair = { zh: "同步撕裂尾修复", en: "fsync torn-tail repair", ja: "テール修復の fsync" },
    /// session op：`打开会话文件以同步`。
    SesJrOpenSync = { zh: "打开会话文件以同步", en: "open session file for sync", ja: "同期のためセッションファイルを開く" },
    /// session op：`同步会话文件`。
    SesJrSync = { zh: "同步会话文件", en: "sync session file", ja: "セッションファイルの同期" },
    /// session op：`打开会话文件以追加`。
    SesJrOpenAppend = { zh: "打开会话文件以追加", en: "open session file for append", ja: "追記のためセッションファイルを開く" },
    /// session op：`序列化会话行（应为不可达）`。
    SesJrSerialize = { zh: "序列化会话行（应为不可达）", en: "serialize session line (unreachable)", ja: "セッション行のシリアライズ（到達不能のはず）" },
    /// session op：`写会话行`。
    SesJrWriteLine = { zh: "写会话行", en: "write session line", ja: "セッション行の書き込み" },
    /// session op：`打开会话文件以补换行`。
    SesJrOpenNewline = { zh: "打开会话文件以补换行", en: "open session file to append newline", ja: "改行補完のためセッションファイルを開く" },
    /// session op：`补写会话文件字节`。
    SesJrPadBytes = { zh: "补写会话文件字节", en: "write padding bytes to session file", ja: "セッションファイルへのパディング書き込み" },
    /// session op：`备份待迁移数据库`。
    SesMgBackup = { zh: "备份待迁移数据库", en: "back up database before migration", ja: "移行前の DB バックアップ" },
    /// session op：`还原数据库备份`。
    SesMgRestore = { zh: "还原数据库备份", en: "restore database backup", ja: "DB バックアップの復元" },
    /// session op：`创建日志目录`。
    SesMgMkdirLog = { zh: "创建日志目录", en: "create log directory", ja: "ログディレクトリの作成" },
    /// session op：`打开迁移日志`。
    SesMgOpenLog = { zh: "打开迁移日志", en: "open migration log", ja: "移行ログを開く" },
    /// session op：`写迁移日志`。
    SesMgWriteLog = { zh: "写迁移日志", en: "write migration log", ja: "移行ログの書き込み" },
    /// SessionError::Io 外层（op/path/source）。
    SesErrIo = { zh: "{} 失败（{}）：{}；请检查目录权限与磁盘状态", en: "{} failed ({}): {}; check directory permissions and disk state", ja: "{} に失敗（{}）：{}；ディレクトリ権限とディスク状態を確認してください" },
    /// SessionError::Db 外层（op/source）。
    SesErrDb = { zh: "SQLite {} 失败：{}；若持续出现，请备份 sessions 目录后报告", en: "SQLite {} failed: {}; if it persists, back up the sessions directory and report", ja: "SQLite {} に失敗：{}；継続する場合は sessions ディレクトリをバックアップして報告を" },
    /// SchemaTooNew（what/found/current/path）。
    SesErrSchemaTooNew = { zh: "{}由更新版本的 soxbot 创建（schema v{} > 本实现 v{}，{}）；请升级 soxbot，或用更新版本的 --export 导出后另行处理（拒绝读取以防数据损坏）", en: "{} was created by a newer soxbot (schema v{} > this build's v{}, {}); upgrade soxbot, or export with the newer --export (refusing to read to prevent data corruption)", ja: "{} はより新しい soxbot が作成（schema v{} > 本実装 v{}，{}）；soxbot をアップグレードするか，新しい版の --export で書き出してください（破損防止のため読み取り拒否）" },
    /// JournalHeaderMismatch（path/expected/found）。
    SesErrHeaderMismatch = { zh: "会话文件头身份不符（{}）：期望 {}，实际 {}；文件可能被改名或错拿——请核对 sessions 目录", en: "session file header identity mismatch ({}): expected {}, got {}; the file may have been renamed or mixed up — check the sessions directory", ja: "セッションファイルヘッダの識別不一致（{}）：期待 {}，実際 {}；改名または取り違えの可能性 — sessions ディレクトリを確認してください" },
    /// CorruptJournal（path/line/detail）。
    SesErrCorruptJournal = { zh: "会话文件损坏（{} 第 {} 行）：{}；只有文件末尾的半行会被自动修复，中间行损坏请从备份恢复", en: "session file corrupted ({} line {}): {}; only a torn last line is auto-repaired, restore mid-file corruption from backup", ja: "セッションファイル破損（{} {} 行目）：{}；自動修復は末尾の半行のみ，中間行の破損はバックアップから復元を" },
    /// MigrationFailed（from/to/detail/backup）。
    SesErrMigrationFailed = { zh: "schema 迁移 v{}→v{} 失败：{}；备份已自动还原到原位（{}），数据未受损；请修复原因后重试", en: "schema migration v{}→v{} failed: {}; backup auto-restored in place ({}), data intact; fix the cause and retry", ja: "スキーマ移行 v{}→v{} に失敗：{}；バックアップは元の場所へ自動復元済（{}），データは無事；原因を修正して再試行を" },
    /// CorruptRow（table/id/detail）。
    SesErrCorruptRow = { zh: "会话库表 {} 中 {} 行损坏：{}；数据可能被外部改动——请从备份恢复", en: "corrupt row {} in session table {}: {}; data may have been altered externally — restore from backup", ja: "セッション DB テーブル {} の行 {} が破損：{}；外部変更の可能性 — バックアップから復元を" },
    /// ImageRefUnavailable（path/detail）。
    SesErrImageRef = { zh: "会话中的图像引用不可用（{}）：{}；soxbot 不会假装「记得这张图」——请恢复该文件后重试，或从该消息起开新会话", en: "image reference in session unavailable ({}): {}; soxbot will not pretend to remember the image — restore the file and retry, or start a new session from that message", ja: "セッション内の画像参照が利用不可（{}）：{}；soxbot は画像を覚えているふりをしません — ファイルを復元して再試行，またはそのメッセージから新規セッションを" },
    /// MigrationRegistryGap（from/to）。
    SesErrMigrationGap = { zh: "迁移注册表缺少 schema v{}→v{} 的步骤（实现缺口，数据未被触碰）；请报告此错误并升级 soxbot", en: "migration registry lacks the v{}→v{} step (implementation gap, data untouched); report this error and upgrade soxbot", ja: "移行レジストリに schema v{}→v{} の手順がない（実装漏れ，データ未接触）；このエラーを報告し soxbot をアップグレードしてください" },
    /// NotFound（entity/id）。
    SesErrNotFound = { zh: "{}不存在：{}；请用会话列表核对 ID（恢复最近会话可省略 ID）", en: "{} not found: {}; verify the ID in the session list (omit ID to resume the latest session)", ja: "{} が存在しません：{}；セッション一覧で ID を確認（ID 省略で最新セッションを再開）" },
    /// session error：还有活动 run 时拒删（#233 Q5=A）。
    SesErrDeleteWhileRunning = { zh: "会话 {} 还有 {} 个活动的 run，先停掉 run 再删除；删除不可恢复", en: "session {} still has {} active run(s); stop the run before deleting (deletion is irreversible)", ja: "セッション {} にはまだ {} 件のアクティブな run があります。run を停止してから削除してください（削除は復元できません）" },
    /// journal 撕裂判定。
    SesJrEmptyOrTorn = { zh: "文件为空或首行即撕裂（连头都不完整）", en: "file empty or first line torn (header incomplete)", ja: "ファイルが空か先頭行が破損（ヘッダすら不完全）" },
    /// journal JSON（e）。
    SesJrJsonParse = { zh: "JSON 解析失败：{}", en: "JSON parse failed: {}", ja: "JSON 解析に失敗：{}" },
    /// journal 头。
    SesJrDupHeader = { zh: "重复的头行（头必须且只能是第一行）", en: "duplicate header line (header must be exactly the first line)", ja: "ヘッダ行が重複（ヘッダは必ず先頭 1 行）" },
    /// journal 头。
    SesJrNotHeader = { zh: "首行不是头（头必须且只能是第一行）", en: "first line is not a header (header must be exactly the first line)", ja: "先頭行がヘッダではない（ヘッダは必ず先頭 1 行）" },
    /// journal seq（next_seq/seq）。
    SesJrSeqBreak = { zh: "seq 断裂：期望 {}，实际 {}", en: "seq gap: expected {}, got {}", ja: "seq 不連続：期待 {}，実際 {}" },
    /// SchemaTooNew what。
    SesJrSessionFile = { zh: "会话文件", en: "session file", ja: "セッションファイル" },
    /// SchemaTooNew what / migrate。
    SesJrDatabase = { zh: "数据库", en: "database", ja: "データベース" },
    /// migrate（e）。
    SesMgTxBegin = { zh: "开启迁移事务失败：{}", en: "failed to begin migration transaction: {}", ja: "移行トランザクション開始に失敗：{}" },
    /// migrate（step/e）。
    SesMgStepFailed = { zh: "步骤 {} 失败：{}", en: "step {} failed: {}", ja: "ステップ {} に失敗：{}" },
    /// migrate（e）。
    SesMgVersionWrite = { zh: "写回 schema 版本失败：{}", en: "failed to write schema version: {}", ja: "スキーマバージョン書き込みに失敗：{}" },
    /// migrate（e）。
    SesMgTxCommit = { zh: "提交迁移事务失败：{}", en: "failed to commit migration transaction: {}", ja: "移行トランザクションのコミットに失敗：{}" },
    /// migration step 描述。
    SesMgV1toV2 = { zh: "v1→v2：sessions 增 cwd（会话所属工作区）", en: "v1→v2: sessions gains cwd (session workspace)", ja: "v1→v2：sessions に cwd を追加（セッションのワークスペース）" },
    /// 会话模型隔离迁移（e）。
    SesMgV2toV3 = { zh: "v2→v3：sessions 增 model_provider/model_name（会话自选模型，切换不再污染全局）", en: "v2→v3: sessions gains model_provider/model_name (per-session model, switching no longer touches global config)", ja: "v2→v3：sessions に model_provider/model_name を追加（セッションごとのモデル選択）" },
    /// Project Harness 落盘迁移（e）。
    SesMgV3toV4 = { zh: "v3→v4：新建 project_memory 与 session_bindings 两表（不触碰既有行）", en: "v3→v4: add project_memory and session_bindings tables (existing rows untouched)", ja: "v3→v4：project_memory と session_bindings テーブルを追加（既存行は不変）" },
    /// session.delete tombstone 迁移（e）。
    SesMgV4toV5 = { zh: "v4→v5：新建 session_tombstones 表（删除留痕；不触碰既有行）", en: "v4→v5: add session_tombstones table (delete audit trail; existing rows untouched)", ja: "v4→v5：session_tombstones テーブルを追加（削除の痕跡；既存行は不変）" },
    /// session op：物理删除会话。
    SesOpDeleteSession = { zh: "删除会话行", en: "delete session row", ja: "セッション行の削除" },
    /// session op：写删除留痕。
    SesOpInsertTombstone = { zh: "写入删除留痕", en: "insert tombstone row", ja: "削除の痕跡を書き込む" },
    /// session op：删除会话归属行。
    SesOpDeleteBinding = { zh: "删除会话归属行", en: "delete session binding row", ja: "セッション所属行の削除" },
    /// session op：查询删除留痕。
    SesOpQueryTombstone = { zh: "查询删除留痕", en: "query tombstone rows", ja: "削除の痕跡の照会" },
    /// session op：删除会话 journal 文件。
    SesOpDeleteJournal = { zh: "删除会话 journal 文件", en: "delete session journal file", ja: "セッションの journal ファイルを削除" },
    /// session op：Project Harness 落盘读写。
    SesOpProjectStore = { zh: "Project 落盘读写", en: "read/write project store", ja: "Project ストアの読み書き" },
    /// artifact（s）。
    SesArtBadScheme = { zh: "artifact 引用方案非法：{}（须 artifact://）", en: "invalid artifact reference scheme: {} (must be artifact://)", ja: "artifact 参照のスキーム不正：{}（artifact:// であること）" },
    /// artifact（s）。
    SesArtBadSegments = { zh: "artifact 引用段数非法：{}（须 4 段）", en: "invalid artifact reference segment count: {} (must be 4)", ja: "artifact 参照のセグメント数不正：{}（4 段であること）" },
    /// artifact（segment）。
    SesArtBadSegment = { zh: "artifact 引用段越界：{}（白名单 [A-Za-z0-9._-]，拒 .. 与空段）", en: "artifact reference segment rejected: {} (allowlist [A-Za-z0-9._-], rejects .. and empty segments)", ja: "artifact 参照セグメントが範囲外：{}（許可 [A-Za-z0-9._-]，.. と空セグメントは拒否）" },
    /// artifact（r）。
    SesArtUnregistered = { zh: "artifact 未登记：{}", en: "artifact not registered: {}", ja: "artifact が未登録：{}" },
    /// artifact（r）。
    SesArtMissing = { zh: "artifact 已失效（missing）：{}", en: "artifact missing: {}", ja: "artifact が消失（missing）：{}" },
    /// artifact（e）。
    SesArtIo = { zh: "artifact IO 失败：{}", en: "artifact I/O failed: {}", ja: "artifact I/O 失敗：{}" },
    /// artifact index（e）。
    SesArtIndexParse = { zh: "索引解析失败：{}", en: "index parse failed: {}", ja: "インデックス解析に失敗：{}" },
    /// artifact index（e）。
    SesArtIndexSer = { zh: "索引序列化失败：{}", en: "index serialization failed: {}", ja: "インデックスのシリアライズに失敗：{}" },
    /// resume（kind/seq）。
    SesRsmUnknownKind = { zh: "journal 含未知事件 kind={}（seq={}）——fail-closed 拒绝重放（F-7）；前向兼容走 migrate", en: "journal has unknown event kind={} (seq={}) — fail-closed, replay refused (F-7); use migrate for forward compatibility", ja: "journal に未知イベント kind={}（seq={}）— fail-closed で再生を拒否（F-7）；前方互換は migrate 経由" },
    /// resume（kind/seq/detail）。
    SesRsmPayloadMalformed = { zh: "事件 {}（seq={}）负载残缺：{}", en: "event {} (seq={}) has malformed payload: {}", ja: "イベント {}（seq={}）のペイロード不完全：{}" },
    /// resume ack。
    SesRsmMissingOk = { zh: "缺 ok(bool)", en: "missing ok(bool)", ja: "ok(bool) がない" },
    /// resume ack。
    SesRsmMissingNodeId = { zh: "缺 node_id(str)", en: "missing node_id(str)", ja: "node_id(str) がない" },
    /// base64（ch）。
    EncB64AfterPad = { zh: "'=' padding 后仍有数据字符（{}）", en: "data character after '=' padding ({})", ja: "'=' パディング後にデータ文字（{}）" },
    /// base64（other）。
    EncB64BadChar = { zh: "非法 base64 字符：{}", en: "invalid base64 character: {}", ja: "不正な base64 文字：{}" },
    /// base64（pad）。
    EncB64TooMuchPad = { zh: "padding 过多（{} 个 '='）", en: "too much padding ({} '=')", ja: "パディング過多（{} 個の '='）" },
    /// base64。
    EncB64BadLen = { zh: "base64 长度非法（残留位不足一个字节）", en: "invalid base64 length (remaining bits < 1 byte)", ja: "base64 長不正（残りビットが 1 バイト未満）" },
    /// model（other）。
    SesMdlUnknownRole = { zh: "未知角色 {}（合法：user/assistant/system/tool）", en: "unknown role {} (valid: user/assistant/system/tool)", ja: "未知のロール {}（正当：user/assistant/system/tool）" },
    /// model（other）。
    SesMdlUnknownRunState = { zh: "未知 Run 状态 {}（合法：queued/running/completed/cancelled/failed/interrupted）", en: "unknown run state {} (valid: queued/running/completed/cancelled/failed/interrupted)", ja: "未知の Run 状態 {}（正当：queued/running/completed/cancelled/failed/interrupted）" },
    /// model（other）。
    SesMdlUnknownSesState = { zh: "未知会话状态 {}（合法：active/archived）", en: "unknown session state {} (valid: active/archived)", ja: "未知のセッション状態 {}（正当：active/archived）" },
    /// model（other）。ADR-043：会话模式解析失败。
    SesMdlUnknownMode = { zh: "未知会话模式 {}（合法：normal/plan）", en: "unknown session mode {} (valid: normal/plan)", ja: "未知のセッションモード {}（正当：normal/plan）" },
    /// store 附件（e）。
    SesStRefUnreadable = { zh: "引用文件不可读（{}）", en: "referenced file unreadable ({})", ja: "参照ファイルが読めない（{}）" },
    /// store 附件（e）。
    SesStRefReadFailed = { zh: "引用文件读取失败（{}）", en: "referenced file read failed ({})", ja: "参照ファイルの読み取りに失敗（{}）" },
    /// store 附件（mem/disk）。
    SesStBytesDiverged = { zh: "内存中的图像字节与磁盘文件不一致（内存 {} ≠ 磁盘 {}）——文件在模型读取后已被修改", en: "in-memory image bytes diverge from disk (memory {} ≠ disk {}) — file changed after the model read it", ja: "メモリ上の画像バイトがディスクと不一致（メモリ {} ≠ ディスク {}）— モデル読み取り後に変更された" },
    /// store 附件。
    SesStPathDataExclusive = { zh: "`path` 与 `data_b64` 同时存在（互斥，只允许其一）", en: "`path` and `data_b64` are mutually exclusive (only one allowed)", ja: "`path` と `data_b64` は排他（どちらか一方のみ）" },
    /// store 附件（e）。
    SesStRefLost = { zh: "引用文件不可读（{}）——图片已丢失或不可访问", en: "referenced file unreadable ({}) — image lost or inaccessible", ja: "参照ファイルが読めない（{}）— 画像が失われたかアクセス不可" },
    /// store 附件（e）。
    SesStB64Decode = { zh: "内联 base64 解码失败（{}）", en: "inline base64 decode failed ({})", ja: "インライン base64 デコードに失敗（{}）" },
    /// store 附件。
    SesStNoRef = { zh: "既无 `path` 也无 `data_b64`（引用形态不完整）", en: "neither `path` nor `data_b64` (incomplete reference)", ja: "`path` も `data_b64` もない（参照が不完全）" },
    /// store 附件（want/got）。
    SesStShaMismatch = { zh: "内容 sha256 不符（期望 {}，实际 {}）——文件已被修改", en: "content sha256 mismatch (expected {}, got {}) — file was modified", ja: "sha256 不一致（期待 {}，実際 {}）— ファイルが変更された" },
    /// store。
    SesStLockPoisoned = { zh: "会话连接锁中毒（持有方曾 panic）", en: "session connection lock poisoned (holder panicked)", ja: "セッション接続ロックがポイズン（保持者が panic）" },
    /// store journal 写锁（seq 竞争修复：路径级全局锁）。
    SesStJournalLockPoisoned = { zh: "会话文件写锁中毒（持有方曾 panic）：{}；本次写入已放弃（fail-open），请重试或重启进程", en: "session journal write lock poisoned (holder panicked): {}; this write was abandoned (fail-open), retry or restart the process", ja: "セッションジャーナル書き込みロックがポイズン（保持者が panic）：{}；今回の書き込みは中断されました（fail-open）、再試行またはプロセス再起動を" },
    /// store meta.schema_version 缺失或非整数。
    SesStMetaVersionMissing = { zh: "缺失或非整数", en: "missing or not an integer", ja: "欠落または整数以外" },
    /// store WAL（mode）。
    SesStWalNotActive = { zh: "WAL 未生效（journal_mode={}）；请检查文件系统（如网络盘不支持 WAL）", en: "WAL not in effect (journal_mode={}); check the filesystem (network mounts may not support WAL)", ja: "WAL が有効でない（journal_mode={}）；ファイルシステムを確認（ネットワークマウントは WAL 非対応の場合あり）" },
    /// NotFound entity。
    SesStSession = { zh: "会话", en: "session", ja: "セッション" },
    /// NotFound entity。
    SesStRun = { zh: "Run", en: "run", ja: "Run" },
    /// store migration 描述。
    SesStSchemaV1toV2 = { zh: "v1→v2：sessions 增 cwd（会话所属工作区）", en: "v1→v2: sessions gains cwd (session workspace)", ja: "v1→v2：sessions に cwd を追加（セッションのワークスペース）" },
    /// decode：路径缺省占位（`message(lang)` 内按语种取）。
    DecUnnamedPath = { zh: "<未知>", en: "<unknown>", ja: "<不明>" },
    /// decode（k）。
    DecUnsupportedKind = { zh: "不支持的图像类型 {}", en: "unsupported image type {}", ja: "未対応の画像タイプ {}" },
    /// decode。
    DecNotImage = { zh: "不是受支持的图像", en: "not a supported image", ja: "対応している画像ではない" },
    /// decode（what/where/kinds）。
    DecUnsupportedDetail = { zh: "{}（{}）：只认 {}；请转成支持的类型，或改用文本方式描述该文件", en: "{} ({}): only {} accepted; convert to a supported type or describe the file as text", ja: "{}（{}）：{} のみ対応；対応形式に変換するか，テキストで記述してください" },
    /// decode（width/height/limit/limit）。
    DecHardLimit = { zh: "图像尺寸超硬上限：{}×{} > {}×{}；本工具**不做无限压缩**——请先自行缩小再读", en: "image exceeds hard size limit: {}×{} > {}×{}; this tool does not compress without bound — shrink it first", ja: "画像がハード上限超過：{}×{} > {}×{}；本ツールは無制限圧縮をしない — 先に縮小してください" },
    /// decode（len/limit）。
    DecSizeLimit = { zh: "图像体积超上限：base64 后 {} 字节 > {} 字节（5 MiB）；请先压缩或裁剪", en: "image exceeds size limit: {} bytes after base64 > {} bytes (5 MiB); compress or crop first", ja: "画像がサイズ上限超過：base64 後 {} バイト > {} バイト（5 MiB）；先に圧縮またはトリミングを" },
    /// decode（detail）。
    DecCorrupt = { zh: "图像已损坏或截断（{}）：魔数正确但读不出尺寸；请确认文件完整（必要时重新导出）", en: "image corrupt or truncated ({}): magic bytes OK but dimensions unreadable; verify the file is complete (re-export if needed)", ja: "画像が破損または切断（{}）：マジックは正常だが寸法が読めない；ファイルの完全性を確認（必要なら再エクスポート）" },
    /// decode（detail/limit）。
    DecResizeFailed = { zh: "图像降采样失败（{}）：像素头部正常，但整解码或重编码失败；请确认文件完整，或先自行缩到 {}px 内再读", en: "image downscale failed ({}): pixel header OK but full decode or re-encode failed; verify the file, or shrink below {}px yourself first", ja: "画像の縮小に失敗（{}）：ピクセルヘッダは正常だがデコード/再エンコードに失敗；ファイル確認，または自前で {}px 以下に" },
    /// decode（other）。
    DecNoEncoder = { zh: "本构建无 {} 的编码器", en: "this build has no {} encoder", ja: "このビルドに {} のエンコーダがない" },
    /// decode（e）。
    DecFullDecode = { zh: "整解码失败：{}", en: "full decode failed: {}", ja: "フルデコードに失敗：{}" },
    /// decode（e）。
    DecReencode = { zh: "重编码失败：{}", en: "re-encode failed: {}", ja: "再エンコードに失敗：{}" },
    /// decode notice（w/h/nw/nh）。
    DecResampledNotice = { zh: "[soxbot] 图像已降采样以适配上下文：{}×{} → {}×{}（只缩不放；内容仍**完整**进入上下文，非降级）", en: "[soxbot] image downscaled to fit context: {}×{} → {}×{} (down only; content still enters context **in full**, not a downgrade)", ja: "[soxbot] 画像をコンテキスト向けに縮小：{}×{} → {}×{}（縮小のみ；内容は**完全**にコンテキストへ，劣化ではない）" },
    /// decode detail。
    DecPngHeader = { zh: "PNG 头部不足或缺 IHDR", en: "PNG header short or missing IHDR", ja: "PNG ヘッダ不足または IHDR なし" },
    /// decode detail。
    DecPngZero = { zh: "PNG 尺寸为 0", en: "PNG dimensions are 0", ja: "PNG サイズが 0" },
    /// decode detail。
    DecGifHeader = { zh: "GIF 头部不足", en: "GIF header short", ja: "GIF ヘッダ不足" },
    /// decode detail。
    DecGifZero = { zh: "GIF 尺寸为 0", en: "GIF dimensions are 0", ja: "GIF サイズが 0" },
    /// decode detail（other）。
    DecMimeUnknown = { zh: "未实现的 mime：{}", en: "unimplemented mime: {}", ja: "未実装の mime：{}" },
    /// decode detail。
    DecWebpHeader = { zh: "WebP 头部不足", en: "WebP header short", ja: "WebP ヘッダ不足" },
    /// decode detail。
    DecVp8xTrunc = { zh: "VP8X 头截断", en: "VP8X header truncated", ja: "VP8X ヘッダ切断" },
    /// decode detail。
    DecVp8xZero = { zh: "VP8X 尺寸为 0", en: "VP8X dimensions are 0", ja: "VP8X サイズが 0" },
    /// decode detail。
    DecVp8lSig = { zh: "VP8L 签名不符或头截断", en: "VP8L signature mismatch or header truncated", ja: "VP8L 署名不一致またはヘッダ切断" },
    /// decode detail。
    DecVp8lZero = { zh: "VP8L 尺寸为 0", en: "VP8L dimensions are 0", ja: "VP8L サイズが 0" },
    /// decode detail。
    DecVp8Sig = { zh: "VP8 起始码不符或头截断", en: "VP8 start code mismatch or header truncated", ja: "VP8 開始コード不一致またはヘッダ切断" },
    /// decode detail。
    DecVp8Zero = { zh: "VP8 尺寸为 0", en: "VP8 dimensions are 0", ja: "VP8 サイズが 0" },
    /// decode detail（other）。
    DecWebpUnknownChunk = { zh: "未知 WebP 块：{}", en: "unknown WebP chunk: {}", ja: "未知の WebP チャンク：{}" },
    /// decode detail（i）。
    DecJpegSofOffset = { zh: "JPEG 段标记错位（offset {}）", en: "JPEG segment marker misplaced (offset {})", ja: "JPEG セグメントマーカーずれ（offset {}）" },
    /// decode detail。
    DecJpegNoSofBeforeScan = { zh: "JPEG 未在扫描前找到 SOF（尺寸）段", en: "JPEG SOF (dimensions) segment not found before scan", ja: "走査前に JPEG SOF（寸法）セグメントが見つからず" },
    /// decode detail（seg_len）。
    DecJpegBadSegLen = { zh: "JPEG 段长度非法（{}）", en: "invalid JPEG segment length ({})", ja: "JPEG セグメント長不正（{}）" },
    /// decode detail。
    DecJpegSofTrunc = { zh: "JPEG SOF 段截断", en: "JPEG SOF segment truncated", ja: "JPEG SOF セグメント切断" },
    /// decode detail。
    DecJpegZero = { zh: "JPEG 尺寸为 0", en: "JPEG dimensions are 0", ja: "JPEG サイズが 0" },
    /// decode detail。
    DecJpegHeaderNoSof = { zh: "JPEG 头部结束仍未找到 SOF 段", en: "JPEG header ended without finding SOF segment", ja: "JPEG ヘッダ終了まで SOF セグメントが見つからず" },
    /// fs_tools（ow/oh/w/h）。
    FsReadResampledNote = { zh: "（已降采样 {}×{} → {}×{}）", en: "(downscaled {}×{} → {}×{})", ja: "（{}×{} から {}×{} に縮小）" },
    /// fs_tools（mime/w/h/note）。
    FsReadImageBlock = { zh: "[图像 {} {}×{}{}（已进入上下文，可直接看图）]", en: "[image {} {}×{}{} (in context, viewable directly)]", ja: "[画像 {} {}×{}{}（コンテキスト投入済，直接閲覧可）]" },
    /// fs_tools（head/limit/limit）。
    FsReadTruncated = { zh: "{}\n…[已截断：文件超过 {} 字节，仅显示前 {} 字节]", en: "{}\n…[truncated: file exceeds {} bytes, showing first {} bytes]", ja: "{}\n…[切り詰め：ファイルが {} バイト超，先頭 {} バイトのみ表示]" },
    /// fs_tools。
    FsReadEmpty = { zh: "（空文件）", en: "(empty file)", ja: "（空ファイル）" },
    /// fs_tools（offset/total/last）。
    FsReadOffsetOob = { zh: "（offset {} 超出文件总行数 {}（0 基，合法范围 0..={}）——无内容）", en: "(offset {} beyond file line count {} (0-based, valid 0..={}) — no content)", ja: "（offset {} がファイル行数 {} を超過（0 基，有効 0..={}）— 内容なし）" },
    /// fs_tools（cut/limit）。
    FsReadRangeTruncated = { zh: "{}\n…[已截断：所选区间超过 {} 字节]", en: "{}\n…[truncated: selected range exceeds {} bytes]", ja: "{}\n…[切り詰め：選択範囲が {} バイト超]" },
    /// fs_tools（limit/requested）。
    FsReadLimitClamped = { zh: "limit 已钳制到上限 {}（请求 {}）", en: "limit clamped to max {} (requested {})", ja: "limit を上限 {} に制限（要求 {}）" },
    /// fs_tools（total/offset/end）。
    FsReadRange = { zh: "共 {} 行；本次返回第 {}–{} 行（0 基）", en: "{} lines; returning lines {}–{} (0-based)", ja: "計 {} 行；今回は {}–{} 行目を返す（0 基）" },
    /// fs_tools（total）。
    FsReadRangeEmpty = { zh: "共 {} 行；本次返回 0 行", en: "{} lines; returning 0 lines", ja: "計 {} 行；今回は 0 行" },
    /// fs_tools（n/path）。
    FsWriteDone = { zh: "已写入 {} 字节 → {}", en: "wrote {} bytes → {}", ja: "{} バイト書き込み → {}" },
    /// fs_tools（path）。
    FsPatchOne = { zh: "已替换 1 处 → {}", en: "replaced 1 occurrence → {}", ja: "1 箇所を置換 → {}" },
    /// fs_tools（extra）。
    FsListEmpty = { zh: "（空目录）{}", en: "(empty directory) {}", ja: "（空ディレクトリ）{}" },
    /// fs_tools（n）。
    FsPatchApplied = { zh: "已应用补丁：{} 个文件", en: "patch applied: {} files", ja: "パッチ適用：{} ファイル" },
    /// agent（n）。
    AgToolLoopGuard = { zh: "工具轮次达到防失控兜底上限（{}）——疑似死循环，请检查工具链", en: "tool turn hit runaway guard limit ({}) — suspected loop, check the tool chain", ja: "ツールターンが暴走ガード上限に到達（{}）— ループ疑い，ツールチェーンを確認" },
    /// agent（task_id/code/output）。
    AgBgDone = { zh: "[后台任务 {} 完成] exit: {}\n{}", en: "[background task {} done] exit: {}\n{}", ja: "[バックグラウンドタスク {} 完了] exit: {}\n{}" },
    /// agent（n/limit）。
    AgImageCapExceeded = { zh: "本次请求携带 {} 张图像，超过每请求上限 {}——请减少图片后重试", en: "request carries {} images, over the per-request cap {} — reduce images and retry", ja: "本リクエストの画像 {} 枚が毎リクエスト上限 {} を超過 — 画像を減らして再試行を" },
    /// 终态附注失败结论（reason）——原契约 ① 失败行，去框架块后沿用。
    CtrFailureReason = { zh: "Run 失败：{}", en: "run failed: {}", ja: "Run 失敗：{}" },
    /// 终态附注取消结论。
    CtrRunCancelled = { zh: "Run 已取消（已产出部分保留）", en: "run cancelled (partial output kept)", ja: "Run はキャンセル済（生成済み部分は保持）" },
    /// 终态附注产物行（a）。
    CtrArtifactLine = { zh: "已产出产物：{}", en: "artifact produced: {}", ja: "生成済み成果物：{}" },
    /// 终态附注无重试记录占位。
    CtrNoRetryRecord = { zh: "（无记录）", en: "(no record)", ja: "（記録なし）" },
    /// 终态附注重试摘要（n/reason）。
    CtrRetrySummary = { zh: "重试 {} 次；末次原因：{}", en: "retried {} times; last reason: {}", ja: "再試行 {} 回；最終の理由：{}" },
    /// 终态附注重试退避累计耗时（ms；#179 AC-3）。
    CtrRetryElapsed = { zh: "重试退避累计耗时 {} ms", en: "retry backoff took {} ms total", ja: "再試行バックオフの合計時間 {} ms" },
    /// 终态附注 bash 审批被拒（d）。
    CtrBashDenied = { zh: "bash 审批被拒：{}", en: "bash approval denied: {}", ja: "bash 承認が拒否：{}" },
    /// 终态附注用户取消。
    CtrRunCancelledByUser = { zh: "本次 Run 被用户取消", en: "this run was cancelled by the user", ja: "今回の Run はユーザーによりキャンセル" },
    /// 全链状态解析失败（other）。
    CtrUnknownState = { zh: "未知全链状态 {}（合法：idle/thinking/tool/approval/producing/done/failed/queued/waiting_input）", en: "unknown pipeline state {} (valid: idle/thinking/tool/approval/producing/done/failed/queued/waiting_input)", ja: "未知のパイプライン状態 {}（正当：idle/thinking/tool/approval/producing/done/failed/queued/waiting_input）" },
    /// queued position 非法。
    CtrQueuedPosZero = { zh: "queued 事件 position 必须 ≥ 1（第 N 位 1-based）", en: "queued event position must be >= 1 (N-th, 1-based)", ja: "queued イベントの position は 1 以上（N 番目，1 基準）" },
    /// queued payload 缺 position（payload）。
    CtrQueuedMissingPos = { zh: "{} payload 缺 position(u64)：{}", en: "{} payload missing position(u64): {}", ja: "{} payload に position(u64) がない：{}" },
    /// waiting_input payload 缺 questions（payload）。
    CtrWaitingMissingQ = { zh: "{} payload 缺 questions(u64)：{}", en: "{} payload missing questions(u64): {}", ja: "{} payload に questions(u64) がない：{}" },
    /// waiting_input questions 溢出（payload）。
    CtrWaitingQOverflow = { zh: "{} questions 溢出：{}", en: "{} questions overflow: {}", ja: "{} questions のオーバーフロー：{}" },
    /// 未知事件 kind（other）。
    CtrUnknownKind = { zh: "kind {} 不属于 M1b 事件契约（合法：{}/{}/{})", en: "kind {} is not part of the M1b event contract (valid: {}/{}/{})", ja: "kind {} は M1b イベント契約外（正当：{}/{}/{}）" },
    /// 澄清问题空白（i）。
    CtrBlankQuestion = { zh: "澄清问题第 {} 问为空白（1–4 问且非空）", en: "clarification question {} is blank (1-4 questions, non-empty)", ja: "明確化質問の {} 問目が空（1-4 問かつ空でないこと）" },
    /// 澄清问题数非法（n）。
    CtrQuestionCount = { zh: "澄清问题数必须为 1–4（A-2），实际 {}", en: "clarification question count must be 1-4 (A-2), got {}", ja: "明確化質問の数は 1-4（A-2），実際は {}" },
    /// ask_user payload 缺 questions 数组（payload）。
    CtrAskMissingArr = { zh: "{} payload 缺 questions 数组：{}", en: "{} payload missing questions array: {}", ja: "{} payload に questions 配列がない：{}" },
    /// ask_user questions 含非字符串（v）。
    CtrAskNonString = { zh: "{} questions 含非字符串项：{}", en: "{} questions contains a non-string item: {}", ja: "{} questions に文字列以外の項目：{}" },
    /// MCP extract_text 截断尾注（limit）。
    McpExtractTruncated = { zh: "\n[文本超上限 {} 字节——截断（防错配 server 超长行）]", en: "\n[text over {}-byte cap — truncated (guards against mis-sized server lines)]", ja: "\n[テキストが {} バイト上限超過 — 切り詰め（サーバーの過長行対策）]" },
    /// MCP extract_text 非文本项注记（other）。
    McpExtractNonText = { zh: "\n[另有 {} 项非文本内容——本面只回显 text]", en: "\n[{} non-text items omitted — this face echoes text only]", ja: "\n[テキスト以外が {} 件 — この面は text のみ出力]" },
    /// MCP extract_text 空结果。
    McpExtractEmpty = { zh: "（空结果）", en: "(empty result)", ja: "（空の結果）" },
    /// 上下文文件读取失败注记（path/err）。
    DscReadSkipped = { zh: "上下文文件读取失败已跳过：{}（{}）", en: "context file read failed, skipped: {} ({})", ja: "コンテキストファイルの読み取り失敗につきスキップ：{}（{}）" },
    /// agent 事件面截断尾注（text/len/limit）。
    AgEventTruncated = { zh: "{}\n…（已截断：原文 {} 字节，事件面上限 {} 字节）", en: "{}\n…(truncated: {} bytes total, event-face cap {} bytes)", ja: "{}\n…（切り詰め：元の {} バイト，イベント面上限 {} バイト）" },
    /// agent（elapsed）。
    AgBudgetExceeded = { zh: "本轮超预算：已用 {}（T_total）——仍需产出请调大 timeoutTotalSecs", en: "turn over budget: used {} (T_total) — raise timeoutTotalSecs if more output is needed", ja: "ターンが予算超過：使用 {}（T_total）— 出力継続には timeoutTotalSecs を増加" },
    /// agent。
    AgNoRetryPartial = { zh: "已收部分载荷，不重试（正文可能已上屏/已落盘）", en: "partial payload received, not retrying (content may already be on screen / persisted)", ja: "部分ペイロード受信済のため再試行しない（本文は表示/永続化済みの可能性）" },
    /// ADR-041 Amended：Pause 终态注记（余额类——action；e）。
    AgPauseBalance = { zh: "{}；末次错误：{}", en: "{}; last error: {}", ja: "{}；最終エラー: {}" },
    /// ADR-041 Amended：余额类暂停行动指引。
    AgPauseBalanceAction = { zh: "API 余额/配额不足，已暂停（重试无意义）——请充值或更换渠道后继续", en: "API balance/quota exhausted, paused (retrying won't help) — top up or switch provider, then continue", ja: "APIの残高/クォータが尽きたため一時停止（再試行は無意味）— 入金またはプロバイダ変更後に継続を" },
    /// ADR-041 Amended：凭据类暂停行动指引。
    AgPauseCredentialAction = { zh: "凭据被远端拒绝（401/403），已暂停——请检查 apiKey 配置（/doctor 或重配 key）后继续", en: "credentials rejected by remote (401/403), paused — check apiKey config (/doctor or re-set the key), then continue", ja: "資格情報がリモートに拒否されました（401/403）、一時停止 — apiKey 設定を確認（/doctor または鍵再設定）後に継続を" },
    /// ADR-041 Amended：400 诊断（请求过大——建议压缩）。
    AgDiagOversize = { zh: "请求体过大（上下文/附件超限）——建议 /compact 压缩会话或缩小附件后重试", en: "request too large (context/attachment over limit) — /compact the session or shrink attachments, then retry", ja: "リクエストが大きすぎます（コンテキスト/添付が上限超過）— /compact で圧縮するか添付を縮小して再試行を" },
    /// ADR-041 Amended：400 诊断（其余——检查方向）。
    AgDiagBadRequest = { zh: "请求参数被远端拒绝——请检查请求体与模型参数（详见上方远端错误摘要）", en: "request rejected by remote — check the request body and model params (see the remote error excerpt above)", ja: "リクエストがリモートに拒否されました — リクエスト本文とモデル引数を確認（上記のエラー抜粋を参照）" },
    /// agent。
    AgReasoningOnly = { zh: "仅推理、无正文（模型在推理阶段即达 max_tokens 上限收尾）——请调大模型 maxTokens 或降低思考档位", en: "reasoning only, no content (model hit max_tokens during reasoning) — raise model maxTokens or lower thinking", ja: "推論のみで本文なし（モデルが推論中に max_tokens 上限に到達）— maxTokens を増加するか思考レベルを下げて" },
    // B3（#180）：仅推理截断 ⇒ 自动降档重试（ADR-041 划界：换参 ≠ 原样重发）。
    AgReasoningOnlyDegrade = { zh: "仅推理截断——思考档位 {} → {} 自动降档后重发（第 {} 次降档）", en: "reasoning-only truncation — thinking auto-degraded {} → {}, retrying (degrade #{})", ja: "推論のみで切断 — 思考レベルを {} → {} に自動ダウンして再送（{} 回目）" },
    // B3（#180）：契约降档台账行（AC-4）。
    CtrDegradeSummary = { zh: "↻ 思考档位自动降档 {} 次（仅推理截断治本——换参重发，详见事件流）", en: "↻ thinking auto-degraded {} time(s) (reasoning-only truncation fix — re-sent with lower level)", ja: "↻ 思考レベルを自動ダウン {} 回（推論のみ切断の根本対策 — レベルを下げて再送）" },
    /// agent。
    AgMaxTokensTrunc = { zh: "输出达到 max_tokens 上限被截断——请缩小目标或调大模型 maxTokens", en: "output truncated at max_tokens — narrow the goal or raise model maxTokens", ja: "出力が max_tokens 上限で切断 — 目的を絞るか maxTokens を増加を" },
    /// agent。
    AgToolCallUnparseable = { zh: "模型声明工具调用但未产出可解析的调用（协议错误）", en: "model declared a tool call but produced no parseable call (protocol error)", ja: "モデルがツール呼び出しを宣言したが解析可能な呼び出しがない（プロトコルエラー）" },
    /// agent（S2 终局零交付守卫）：上游以正常收尾信号结束却没交付任何正文/完整工具调用。
    AgEmptyDelivery = { zh: "本轮以正常收尾信号结束，但没有交付任何正文或完整的工具调用——已判失败（不谎报成功）", en: "the round ended with a normal finish signal but delivered no text and no complete tool call — judged as failed (no false success)", ja: "通常の終了信号で終わったが本文も完全なツール呼び出しも届きませんでした——失敗として判定（成功の偽装なし）" },
    /// 纯文本回合「未交付即续跑」守卫：模型输出了一段正文但没带交付契约（四节编号报告），
    /// 视为「中途叙述、任务未完成」⇒ 注入提醒并续跑（上限 {MAX} 次，第 {n} 次）。
    AgContinueNoContract = { zh: "你刚才的回复只是一段中间叙述，不是交付：任务尚未完成就停工了。不要停下来等用户说「继续」——直接继续执行直到任务完成。若确有阻塞（需要业主决策 / 权限 / 缺信息），用交付契约（编号 1–4 四节）明确说明阻塞项；否则继续调用工具完成任务，最后再输出交付契约。（自动续跑 {}/{}）", en: "your last reply was an interim narrative, not a delivery: you stopped before the task was done. Do not stop and wait for the user to say \"continue\" — keep executing until the task is complete. If you are truly blocked (owner decision / permission / missing information), state the blocker explicitly using the delivery contract (numbered sections 1–4); otherwise keep calling tools to finish the task and emit the delivery contract only at the end. (auto-continue {}/{})", ja: "直前の返信は中間の説明であり成果物ではありません：タスクが完了していないのに停止しました。「続けて」と言われるのを待たず、完了まで実行を継続してください。本当にブロックされている場合（担当者の判断・権限・情報不足）だけ、成果物報告（番号 1〜4 の 4 項）でブロック要因を明示してください。それ以外はツール呼び出しを続けてタスクを完了し、最後に成果物報告を出力してください。（自動継続 {}/{}）" },
    /// 「中途叙述即停工」续跑呈现：模型做过工具调用后只给了叙述、没有交付契约，
    /// 主循环已注入提醒并续跑（第 {n}/{m} 次）。与 `AgGuardianRestart`（整轮错误
    /// 后续跑 + 退避）不同源，文案不得混用。
    AgContinueNoContractNotice = { zh: "⚠ 上一轮只是中间叙述、没有交付契约，已自动续跑（第 {}/{} 次）", en: "⚠ The last round was only an interim narrative, not a delivery — auto-continuing ({}/{})", ja: "⚠ 直前のターンが中間の説明のみで成果物報告がありません——自動継続中（{}/{} 回目）" },
    // 模型循环检测（业主 2026-11，Q7A）：先提醒、再中止。
    AgLoopRemind = { zh: "检测到循环：同一工具调用已连续重复 {} 次（{}）——换一个策略或换一个参数，不要重复同样的调用", en: "loop detected: the same tool call repeated {} times in a row ({}) — change your approach or its arguments, do not repeat the same call", ja: "ループ検出：同じツール呼び出しが {} 回連続で繰り返されています（{}）— 戦略または引数を変え、同じ呼び出しを繰り返さないこと" },
    AgLoopAbort = { zh: "模型陷入循环：同一工具调用连续重复 {} 次（{}）——已中止本轮", en: "model is looping: the same tool call repeated {} times in a row ({}) — run aborted", ja: "モデルがループに陥った：同じツール呼び出しが {} 回連続（{}）— 実行を中止" },
    // 运行级自动续跑（业主 2026-11，Q6A）：整轮 Error 后的续跑（禁止静默，ADR-018）。
    AgGuardianRestart = { zh: "本轮以错误结束——第 {}/{} 次自动续跑（{}s 后重试；连停三次才暂停等您）", en: "run ended with an error — automatic restart {}/{} (retrying after {}s; pauses for you after three)", ja: "実行がエラーで終了 — 自動再開 {}/{} 回目（{}s 後に再試行、3 回で停止し您の指示を待つ）" },
    AgGuardianPaused = { zh: "自动续跑已用尽（{} 次失败）——已暂停，请检查后输入「继续」恢复", en: "automatic restarts exhausted ({} failures) — paused; inspect and type \"continue\" to resume", ja: "自動再開を使い切った（{} 回失敗）— 一時停止しました。確認後「続行」と入力して再開してください" },
    // **S4（longrun-stability）**：看门狗判「本轮卡住」并已取消它（禁止静默，ADR-018）。
    AgRunStallIdle = { zh: "本轮被判卡住（无进展 {}s）——已取消本轮，交给守护账本决定是否续跑", en: "this run was judged stuck (no progress for {}s) — the run was cancelled and handed to the guardian ledger to decide on a restart", ja: "この実行は詰まりと判定されました（{}s 進展なし）— 実行をキャンセルし、自動再開の判断をガーディアン台帳に委ねます" },
    AgRunStallWall = { zh: "本轮超过墙钟总预算 {}s——已取消本轮（预算耗尽，不自动续跑）", en: "this run exceeded its wall-clock budget of {}s — the run was cancelled (budget exhausted; no automatic restart)", ja: "この実行はウォールクロック予算 {}s を超過しました — 実行をキャンセル（予算を使い切ったため自動再開しません）" },
    // **S4（longrun-stability）**：守护账本用尽续跑预算 ⇒ 诚实暂停（旧况：静默 return）。
    AgGuardianPauseNotice = { zh: "自动续跑已用尽（{} 次）——已暂停，等你决定（不会自行重试）", en: "automatic restarts exhausted ({} attempts) — paused, waiting for you (no further retries)", ja: "自動再開を使い切った（{} 回）— 一時停止し、あなたの判断を待ちます（自動再試行しません）" },
    /// **S9（安全 L4 / AC5）**：安全事件当场可见行（类目 / 裁决 / 对象 / 原因）。
    ///
    /// 三语同批；`{}` = 类目标签、裁决标签、对象（已截断）、原因键。
    AgSecurityEvent = { zh: "🛡 安全事件 {}（{}）：{} —— {}", en: "🛡 security event {} ({}): {} — {}", ja: "🛡 セキュリティイベント {}（{}）: {} — {}" },
    // 超时预算升级（业主 2026-12）：超时后下一次调用用指数放大的超时预算（禁止静默）。
    AgTimeoutEscalated = { zh: "超时后升级预算：{} 第 {} 次尝试将用 {}s（指数放大）；模型不必自己加秒数", en: "timeout budget escalated: {} attempt {} will use {}s (exponential); the model does not need to add seconds itself", ja: "タイムアウト後に予算を引き上げ：{} の {} 回目の試行は {}s を使用（指数増加）。モデルが自分で秒数を増やす必要はありません" },
    AgTimeoutExhausted = { zh: "超时重试已用尽（{} 跑了 {} 次，末次预算 {}s）——该调用不再重试，请换策略或拆小命令", en: "timeout retries exhausted ({} ran {} times, last budget {}s) — this call will not be retried; change approach or split the command", ja: "タイムアウトの再試行を使い切りました（{} は {} 回実行、最後の予算 {}s）— この呼び出しは再試行しません。戦略を変えるかコマンドを分割してください" },
    // 超时预算用尽后拒绝再派发的 tool_result 正文（模型可见面，恒 zh 同判例）。
    AgTimeoutRefused = { zh: "该调用已超时 {} 次（末次预算 {}s）——不再重试，请换方案或拆小命令", en: "this call timed out {} times (last budget {}s) — not retrying; change approach or split the command", ja: "この呼び出しは {} 回タイムアウトしました（最後の予算 {}s）— 再試行しません。方法を変えるかコマンドを分割してください" },
    // 统一任务巡检（业主 2026-11，5C）：无进展告警/失败 + 硬超时。
    AgTaskIdleWarn = { zh: "任务 {}（{}）{}s 无进展——疑似卡住，{}s 后将判失败", en: "task {} ({}) no progress for {}s — possibly stuck, will be judged failed after {}s", ja: "タスク {}（{}）が {}s 進展なし — 詰まっている可能性、{}s 後に失敗判定" },
    AgTaskIdleFail = { zh: "任务 {}（{}）{}s 无进展——判定卡住（runtime 看护线程会取消它）", en: "task {} ({}) no progress for {}s — judged stuck (the runtime watchdog cancels it)", ja: "タスク {}（{}）が {}s 進展なし — 詰まりと判定（runtime の監視スレッドが終了します）" },
    AgTaskTimedOut = { zh: "任务 {}（{}）超过超时预算 {}s（已运行 {}s）——已终止", en: "task {} ({}) exceeded its timeout budget of {}s (ran {}s) — terminated", ja: "タスク {}（{}）がタイムアウト予算 {}s を超過（実行 {}s）— 終了" },
    // #201 S5（4.7）：中断补记——取消时未执行的工具调用以合成错误结果入史
    //（tool_use/tool_result 配对不变量：DSH ToolCallRecovery 同款；fail-closed 口径）。
    AgToolCallSynthResult = { zh: "（取消）此工具调用因运行被取消而未执行", en: "(cancelled) this tool call was not executed because the run was cancelled", ja: "（キャンセル）実行がキャンセルされたため、このツール呼び出しは実行されませんでした" },
    /// agent（e）。
    AgAdvisorCancelReason = { zh: "Advisor unavailable（取消：{})", en: "Advisor unavailable (cancelled: {})", ja: "Advisor 利用不可（キャンセル：{})" },
    /// agent。
    AgAdvisorCancel = { zh: "Advisor unavailable（取消）", en: "Advisor unavailable (cancelled)", ja: "Advisor 利用不可（キャンセル）" },
    /// #176 T4：分类器取消/不可用面（e）。
    AgClassifierCancelled = { zh: "Classify unavailable（取消：{}）", en: "classify unavailable (cancelled: {})", ja: "分類利用不可（キャンセル：{}）" },
    /// agent（body）。
    AgAdvisorRefused = { zh: "顾问拒绝就本请求给出意见：{}", en: "advisor declined to advise on this request: {}", ja: "アドバイザーが本リクエストへの助言を辞退：{}" },
    /// compact（e）。
    AgCompactProviderErr = { zh: "压缩失败（provider 错误）：{}", en: "compaction failed (provider error): {}", ja: "圧縮失敗（provider エラー）：{}" },
    /// compact。
    AgCompactEmptySummary = { zh: "压缩失败（模型返回空摘要）", en: "compaction failed (model returned empty summary)", ja: "圧縮失敗（モデルが空の要約を返却）" },
    /// compact（est_after/window）。
    AgCompactStillOver = { zh: "压缩后仍超窗（{} > {}）——请换更大窗口模型或 /compact 手动重试", en: "still over window after compaction ({} > {}) — switch to a larger-window model or retry manually with /compact", ja: "圧縮後もウィンドウ超過（{} > {}）— 大きいウィンドウのモデルへ，または /compact で再試行" },
    /// compact（e）。
    AgCompactHistoryRead = { zh: "历史读取失败：{}", en: "history read failed: {}", ja: "履歴読み取りに失敗：{}" },
    /// compact。
    AgCompactCancelled = { zh: "已取消", en: "cancelled", ja: "キャンセル済" },
    /// bg_registry（e）。
    AgBgSpawnFailed = { zh: "后台任务启动失败：{}", en: "background task spawn failed: {}", ja: "バックグラウンドタスク起動に失敗：{}" },
    /// bg_registry（limit）。
    AgBgTimeout = { zh: "[超时] 后台任务超过 {}s 被整组终止（ADR-031 m3；建议拆小命令）\n", en: "[timeout] background task exceeded {}s and the group was terminated (ADR-031 m3; consider splitting the command)\n", ja: "[タイムアウト] バックグラウンドタスクが {}s 超過でグループ終了（ADR-031 m3；コマンド分割を推奨）\n" },
    /// registry（task_id/task_id）。
    /// **ADR-031 v4（#227 D4）**：文案说真话——任务会话级存活，完成时自动回报/唤醒。
    AgBgStarted = { zh: "后台任务 {} 已启动（会话级——回合结束后继续运行，完成时自动回报死因并唤醒会话；工件存 bg-tasks/{}.out）", en: "background task {} started (session-scoped: keeps running after the turn ends; on completion its death cause is reported and the session is woken automatically; artifact at bg-tasks/{}.out)", ja: "バックグラウンドタスク {} を開始（セッションレベル——ターン終了後も継続実行、完了時に死因を報告してセッションを自動起動；成果物は bg-tasks/{}.out）" },
    /// registry（task_id/task_id）。
    AgBgQueued = { zh: "后台任务 {} 已排队（并发满，等待 slot 空出后自动启动；工件存 bg-tasks/{}.out）", en: "background task {} queued (concurrency full; starts automatically when a slot frees; artifact at bg-tasks/{}.out)", ja: "バックグラウンドタスク {} をキュー投入（同時実行満杯，空き次第自動開始；成果物は bg-tasks/{}.out）" },
    /// **#227 D2**：空闲唤醒的合成报告正文（reports = 逐任务行，[`Key::AgBgWakeLine`] 产出）。
    AgBgWakeReport = { zh: "【后台任务报告】以下后台任务已结束：\n{}\n请根据以上结果继续处理；如无需进一步操作，简短确认即可。", en: "[background task report] the following background tasks have finished:\n{}\nPlease continue based on the results above; if nothing further is needed, acknowledge briefly.", ja: "【バックグラウンドタスク報告】以下のタスクが終了：\n{}\n上記の結果に基づいて処理を続けてください。追加作業が不要なら簡潔に確認してください。" },
    /// **#227 D2**：唤醒报告的逐任务行（task_id/死因/exit code/耗时/输出摘要）。
    AgBgWakeLine = { zh: "- {}：{}（exit {}），耗时 {}；输出摘要：{}", en: "- {}: {} (exit {}), elapsed {}; output summary: {}", ja: "- {}：{}（exit {}）、所要 {}；出力要約：{}" },
    /// skills（root/err）。
    SklRootUnreadable = { zh: "技能根目录不可读，已跳过：{}（{}）", en: "skill root unreadable, skipped: {} ({})", ja: "スキルルートが読めずスキップ：{}（{}）" },
    /// skills（path）。
    SklNotDir = { zh: "技能发现：{} 不是目录，已跳过", en: "skill discovery: {} is not a directory, skipped", ja: "スキル発見：{} はディレクトリでなくスキップ" },
    /// skills（path）。
    SklNotFile = { zh: "技能发现：{} 缺失或非常规文件，已跳过", en: "skill discovery: {} missing or irregular file, skipped", ja: "スキル発見：{} が欠落か非通常ファイルにつきスキップ" },
    /// skills（path/err）。
    SklReadSkipped = { zh: "技能发现：读取失败已跳过：{}（{}）", en: "skill discovery: read failed, skipped: {} ({})", ja: "スキル発見：読み取り失敗につきスキップ：{}（{}）" },
    /// reload（n）。
    SklReloadAdded = { zh: "新增 {}", en: "added {}", ja: "追加 {}" },
    /// reload（n）。
    SklReloadRemoved = { zh: "删除 {}", en: "removed {}", ja: "削除 {}" },
    /// reload（n）。
    SklReloadModified = { zh: "修改 {}", en: "modified {}", ja: "変更 {}" },
    /// reload（count）。
    SklReloadNoChange = { zh: "⟳ 技能热重载：无变化（共 {} 个）", en: "⟳ skill hot-reload: no changes ({} total)", ja: "⟳ スキルホットリロード：変更なし（計 {}）" },
    /// reload（parts/count）。
    SklReloadSummary = { zh: "⟳ 技能热重载：{}（共 {} 个）", en: "⟳ skill hot-reload: {} ({} total)", ja: "⟳ スキルホットリロード：{}（計 {}）" },
    /// 尾注（`（{extra}）`；#150 内置命令清单防误入技能目录）。
    SklLookupTail = { zh: "（{}）", en: " ({})", ja: "（{}）" },
    /// SkillLookupError（id/tail）。
    SklNotFoundEmpty = { zh: "无此技能：{}（当前无可用技能）{}", en: "no such skill: {} (no skills available){}", ja: "そのようなスキルはない：{}（利用可能なスキルなし）{}" },
    /// SkillLookupError（id/available/tail）。
    SklNotFound = { zh: "无此技能：{}——可用技能：{}{}", en: "no such skill: {} — available: {}{}", ja: "そのようなスキルはない：{} — 利用可能：{}{}" },
    /// SkillLookupError（id/candidates/tail）。
    SklAmbiguous = { zh: "技能名有歧义：{}——同名并存：{}（用 --skill 指定根或改名后 /reload）{}", en: "ambiguous skill name: {} — same name exists as: {} (use --skill to pin a root, or rename, then /reload){}", ja: "スキル名が曖昧：{} — 同名が並存：{}（--skill でルート指定か改名後 /reload）{}" },
    /// roles（name）。
    RolNameInvalid = { zh: "角色名非法：{}（值域 [A-Za-z0-9._-]{{1,64}}）", en: "invalid role name: {} (value range [A-Za-z0-9._-]{{1,64}})", ja: "ロール名不正：{}（値域 [A-Za-z0-9._-]{{1,64}}）" },
    /// roles（name/available/root）。
    /// #173 M4 更正：原文案只说「编辑 `<name>.md`」，但 `can_delegate` 读的是
    /// **`<name>.toml`**（`roles.rs::load_role_can_delegate`）——严格照原文案只建 `.md`
    /// 的用户，`delegate` 工具**永不出现**（实测：14 个工具，无 delegate）。
    /// 故两文件职责都写明，且点出开关名与取值，让报错本身可操作。
    RolNotFound = { zh: "角色不存在：{}——可用：{}（roles 目录 {}：<name>.md = 角色提示词；<name>.toml 内 can_delegate = true 才允许被 delegate 派生）。请改用不带 role 参数的 delegate 调用（无角色子代理直接可用）", en: "role not found: {} — available: {} (roles dir {}: <name>.md = role prompt; <name>.toml with can_delegate = true enables delegate spawning). Retry the delegate call WITHOUT the role parameter — role-less subagents always work", ja: "ロールが存在しない：{} — 利用可能：{}（roles ディレクトリ {}：<name>.md = ロールプロンプト、<name>.toml の can_delegate = true で delegate 派生が可能）。role 引数なしで delegate を再試行してください（ロールなしサブエージェントは常に利用可）" },
    RolDelegateUndeclared = { zh: "角色 {} 未声明 can_delegate（sidecar 缺文件或字段缺省）——派生门控跟随全局 delegate.enabled", en: "role {} does not declare can_delegate (sidecar file or field missing) — delegation gate falls back to global delegate.enabled", ja: "ロール {} は can_delegate を未宣言（sidecar ファイルまたは項目が未定義）——派生ゲートはグローバル delegate.enabled に従う" },
    /// roles/prompt。
    RolNone = { zh: "（无）", en: "(none)", ja: "（なし）" },
    /// roles（root/e）。
    RolPolicyReadFailed = { zh: "读取角色策略失败（{}）：{}", en: "failed to read role policy ({}): {}", ja: "ロールポリシー読み取り失敗（{}）：{}" },
    /// roles（root/e）。
    RolPolicyParseFailed = { zh: "角色策略解析失败（{}）：{}\n期望形状：tools_allow=[\"fs\", \"search\"]；tools_deny=[\"net\"]", en: "role policy parse failed ({}): {}\nexpected shape: tools_allow=[\"fs\", \"search\"]; tools_deny=[\"net\"]", ja: "ロールポリシー解析失敗（{}）：{}\n期待する形：tools_allow=[\"fs\", \"search\"]；tools_deny=[\"net\"]" },
    /// roles（name/g/available）。
    RolUnknownCapGroup = { zh: "角色 {} 策略含未知能力组「{}」——可用：{}", en: "role {} policy has unknown capability group \"{}\" — available: {}", ja: "ロール {} のポリシーに未知の能力グループ「{}」— 利用可能：{}" },
    /// roles（root/e）。
    RolModelReadFailed = { zh: "读取角色模型段失败（{}）：{}", en: "failed to read role model section ({}): {}", ja: "ロールモデルセクション読み取り失敗（{}）：{}" },
    /// roles（root/e）。
    RolModelParseFailed = { zh: "角色模型段解析失败（{}）：{}\n期望形状：[model]\nthinking = \"high\"", en: "role model section parse failed ({}): {}\nexpected shape: [model]\nthinking = \"high\"", ja: "ロールモデルセクション解析失敗（{}）：{}\n期待する形：[model]\nthinking = \"high\"" },
    /// roles（name/e）。
    RolThinkingInvalid = { zh: "角色 {} 的 [model] thinking 非法：{}", en: "role {} [model] thinking invalid: {}", ja: "ロール {} の [model] thinking 不正：{}" },
    /// search_tools（pattern/path/n）。
    TlSearchNoMatch = { zh: "无匹配：pattern「{}」@ {}（{}匹配）", en: "no matches: pattern \"{}\" @ {} ({} matches)", ja: "一致なし：pattern「{}」@ {}（{} 件）" },
    /// search_tools。
    TlSearchModeRegex = { zh: "正则", en: "regex", ja: "正規表現" },
    /// search_tools 字面模式名（与 `TlSearchModeRegex` 成对）。
    TlSearchModeLiteral = { zh: "字面子串", en: "literal substring", ja: "リテラル部分文字列" },
    /// search_tools（limit）。
    TlSearchTruncated = { zh: "\n…[已截断：达到 {} 条上限]", en: "\n…[truncated: reached the {}-result cap]", ja: "\n…[切り詰め：{} 件上限に到達]" },
    /// search_tools（pattern/path）。
    TlSearchNoMatch2 = { zh: "无匹配：pattern「{}」@ {}", en: "no matches: pattern \"{}\" @ {}", ja: "一致なし：pattern「{}」@ {}" },
    /// git_tool。
    TlGitEmpty = { zh: "（无）", en: "(none)", ja: "（なし）" },
    /// git 工具：stderr 缺省占位（payload 面，恒 zh，ADR-040）。
    TlGitNoStderr = { zh: "（无 stderr）", en: "(no stderr)", ja: "（stderr なし）" },
    /// git_tool（limit）。
    TlGitTruncated = { zh: "\n…[已截断：输出超过 {} 字节]", en: "\n…[truncated: output exceeds {} bytes]", ja: "\n…[切り詰め：出力が {} バイト超]" },
    /// git_tool。
    TlGitNoOutput = { zh: "（无输出）", en: "(no output)", ja: "（出力なし）" },
    /// net_tools。
    TlNetMissingHost = { zh: "缺少 host", en: "missing host", ja: "host がない" },
    /// net_tools。
    TlNetEmptyHost = { zh: "host 为空", en: "host is empty", ja: "host が空" },
    /// net_tools（head/total）。
    TlNetTruncated = { zh: "{}\n…[截断：全文 {} 字符，仅展示前段]", en: "{}\n…[truncated: {} chars total, showing the head]", ja: "{}\n…[切り詰め：全 {} 文字，先頭のみ表示]" },
    /// bash_tool（timeout）。
    TlBashStreamHang = { zh: "…[该流在 {} 内未关闭（有进程脱离进程组仍握管道）]", en: "…[stream not closed within {} (a process left the process group but still holds the pipe)]", ja: "…[ストリームが {} 以内に閉じず（プロセスグループを離れたプロセスがパイプ保持）]" },
    /// bash_tool（limit）。
    TlBashStreamTrunc = { zh: "\n…[已截断：超过 {} 字节]", en: "\n…[truncated: exceeds {} bytes]", ja: "\n…[切り詰め：{} バイト超]" },
    /// tools/mod（limit）。
    TlOutputTruncated = { zh: "\n…[工具输出已统一截断：超过 {} 字节]", en: "\n…[tool output truncated uniformly: exceeds {} bytes]", ja: "\n…[ツール出力を一括切り詰め：{} バイト超]" },
    /// tools/injection（count）：S8 上下文注入设防——换形中和尾注。
    TlInjectionNeutralized = { zh: "\n…[本段含 {} 处聊天模板标记，已换形中和]", en: "\n…[this output contained {} chat-template marker(s), neutralized by reshaping]", ja: "\n…[この出力に含まれるチャットテンプレート標識 {} 件を字形変換で無効化]" },
    /// skill_tool（id/source/body）。
    TlSkillHeader = { zh: "[技能 {}（{}）]\n\n{}", en: "[skill {} ({})]\n\n{}", ja: "[スキル {}（{}）]\n\n{}" },
    /// tools/error（code/msg）。
    TlToolErrDisplay = { zh: "工具错误 [{}] {}", en: "tool error [{}] {}", ja: "ツールエラー [{}] {}" },
 TuiOscCopied = { zh: "ⓘ 已复制 {} 字符到剪贴板\n", en: "ⓘ Copied {} chars to clipboard\n", ja: "ⓘ {} 文字をクリップボードへコピーしました\n" },
 TuiOscFailed = { zh: "ⓘ 复制失败：剪贴板工具缺失或调用失败（可退出全屏后用终端原生选择/复制）\n", en: "ⓘ Copy failed: clipboard tool missing or call failed (exit fullscreen to use native terminal selection/copy)\n", ja: "ⓘ コピー失敗: クリップボードツールが欠落または呼び出し失敗（全画面を解除してネイティブの選択/コピーを利用してください）\n" },
 TuiOscTooBig = { zh: "ⓘ 选区过大（{} 字符；OSC 52 编码上限 {}），未复制\n", en: "ⓘ Selection too large ({} chars; OSC 52 encode limit {}), not copied\n", ja: "ⓘ 選択範囲が大きすぎます（{} 文字；OSC 52 エンコード上限 {}）, コピーしていません\n" },
 TuiToolRunning = { zh: "⏳ 工具执行中 - {} - 已运行 {}（无输出≠失败；/cancel 可取消）", en: "⏳ Tool running - {} - elapsed {} (no output ≠ failure; /cancel to cancel)", ja: "⏳ ツール実行中 - {} - 経過 {}（出力なし≠失敗；/cancel で取消）" },
 TuiToolRunningN = { zh: "⏳ 工具执行中 - {}（无输出≠失败；/cancel 可取消）", en: "⏳ Tool running - {} (no output ≠ failure; /cancel to cancel)", ja: "⏳ ツール実行中 - {}（出力なし≠失敗；/cancel で取消）" },
 TuiToolSubmitted = { zh: "⏳ 已提交，等待模型响应（无输出不代表无响应；/cancel 可取消）", en: "⏳ Submitted, awaiting model response (no output ≠ no response; /cancel to cancel)", ja: "⏳ 送信済み、モデル応答を待機中（出力なし≠応答なし；/cancel で取消）" },
 TuiSkillCount = { zh: "技能：共 {} 个\n", en: "Skills: {} total\n", ja: "スキル: 全 {} 件\n" },
 TuiSkillNoDesc = { zh: "（无描述）", en: "(no description)", ja: "（説明なし）" },
 TuiSkillErrN = { zh: "错误 {} 项：\n", en: "{} errors:\n", ja: "エラー {} 件:\n" },
 TuiSkillCopyNoId = { zh: "✘ 缺 id——用法：/skill copy <id>（官方/社区技能复制到用户层再改）\n", en: "✘ Missing id — usage: /skill copy <id> (copy an official/community skill to the user layer then edit)\n", ja: "✘ id が未指定 — 使い方: /skill copy <id>（公式/コミュニティスキルをユーザー層へ複製してから編集）\n" },
 TuiSkillNoId = { zh: "✘ 无此技能：{}——可复制的官方/社区技能：{}\n", en: "✘ No such skill: {} — copyable official/community skills: {}\n", ja: "✘ そのようなスキルはありません: {} — 複製可能な公式/コミュニティスキル: {}\n" },
 TuiSkillExists = { zh: "ⓘ {} 已在{}层——可直接编辑后 /reload 生效：{}\n", en: "ⓘ {} already in {} layer — edit it directly then /reload to apply: {}\n", ja: "ⓘ {} は{}層に既に存在 — 直接編集のうえ /reload で反映: {}\n" },
 TuiSkillNoRoot = { zh: "✘ 无用户层根（SkillRoots.user = None）——无法复制目标\n", en: "✘ No user layer root (SkillRoots.user = None) — cannot copy\n", ja: "✘ ユーザー層ルートなし（SkillRoots.user = None）— コピーできません\n" },
 TuiSkillDup = { zh: "✘ 用户层已存在同名技能，不覆盖——先删除 {} 再复制\n", en: "✘ User layer already has a skill with the same name, not overwriting — delete {} first, then copy\n", ja: "✘ ユーザー層に同名スキルが既にあり、上書きしません — 先に {} を削除してからコピーしてください\n" },
 TuiSkillMkdir = { zh: "✘ 建目录失败（{}）：{}\n", en: "✘ mkdir failed ({}): {}\n", ja: "✘ ディレクトリ作成失敗（{}）: {}\n" },
 TuiSkillWrite = { zh: "✘ 写入失败（{}）：{}\n", en: "✘ write failed ({}): {}\n", ja: "✘ 書き込み失敗（{}）: {}\n" },
 TuiSkillCopied = { zh: "✔ 已复制 {} 技能 {} → {}\nⓘ 编辑后 /reload 生效（user 层优先于 official/community 层）\n", en: "✔ Copied {} skill {} → {}\nⓘ Edit then /reload to apply (the user layer takes precedence over official/community)\n", ja: "✔ {} スキル {} をコピーしました → {}\nⓘ 編集後 /reload で反映（user 層は official/community 層より優先）\n" },
 TuiAcctInvalid = { zh: "✘ account 值域违规（F4：[A-Za-z0-9._-]{{1,128}}）\n", en: "✘ account value-range violation (F4: [A-Za-z0-9._-]{{1,128}})\n", ja: "✘ account 値域違反（F4: [A-Za-z0-9._-]{{1,128}}）\n" },
 TuiUpdateUsage = { zh: "✘ 用法：/update skills\n", en: "✘ Usage: /update skills\n", ja: "✘ 使い方: /update skills\n" },
 TuiLoginNoKey = { zh: "✘ 缺 key——用法：/login <account> <key>\n", en: "✘ Missing key — usage: /login <account> <key>\n", ja: "✘ key が未指定 — 使い方: /login <account> <key>\n" },
 TuiLoginWritten = { zh: "✔ 已写入 keychain：{}（service={}）\n注意：ENV 优先级高于 keychain（C-1）——若对应 ENV 变量非空，此条目不生效。\n", en: "✔ Written to keychain: {} (service={})\nNote: ENV takes precedence over keychain (C-1) — if the corresponding ENV var is non-empty, this entry is not effective.\n", ja: "✔ keychain に書き込みました: {}（service={}）\n注意: ENV は keychain より優先（C-1）— 対応する ENV 変数が空でなければ、この項目は反映されません。\n" },
 TuiLoginWriteFail = { zh: "✘ keychain 写入失败：{}\n", en: "✘ keychain write failed: {}\n", ja: "✘ keychain 書き込み失敗: {}\n" },
 /// `/login` 向导（B1：复用 SERVICE_DEFAULT + 条目名 = `apiKeyRef` 变量名；A2：OAuth 诚实占位）。
 TuiLoginWizTitle = { zh: "登录 provider——选择凭据条目（↑↓ 移动，Enter 选择，Esc 取消）\n", en: "Log in to a provider — pick a credential entry (↑↓ move, Enter select, Esc cancel)\n", ja: "プロバイダーにログイン — 認証情報を選択（↑↓ 移動、Enter 決定、Esc キャンセル）\n" },
 TuiLoginWizNoProvider = { zh: "✘ models.json 无可登录条目（providers 为空）——先运行 soxbot init\n", en: "✘ Nothing to log in to (models.json has no providers) — run soxbot init first\n", ja: "✘ ログイン可能な項目がありません（models.json に providers なし）— 先に soxbot init を実行してください\n" },
 TuiLoginWizLoadFail = { zh: "✘ models.json 读取失败：{}\n", en: "✘ Failed to read models.json: {}\n", ja: "✘ models.json の読み込みに失敗: {}\n" },
 TuiLoginWizSecretTitle = { zh: "输入 {} 的 API key（输入不回显；Enter 提交，Esc 取消）\n", en: "Enter the API key for {} (input is hidden; Enter to submit, Esc to cancel)\n", ja: "{} の API キーを入力（入力は非表示；Enter で確定、Esc でキャンセル）\n" },
 TuiLoginWizSecretEmpty = { zh: "✘ key 为空——已取消\n", en: "✘ Empty key — cancelled\n", ja: "✘ キーが空です — キャンセルしました\n" },
 TuiLoginWizEnvMark = { zh: "ENV 已设", en: "env set", ja: "ENV 設定済" },
 TuiLoginWizStoredMark = { zh: "已存", en: "stored", ja: "保存済" },
 TuiLoginWizMissingMark = { zh: "缺失", en: "missing", ja: "未設定" },
 TuiLoginWizNoAuthMark = { zh: "无鉴权", en: "no auth", ja: "認証なし" },
 TuiLoginWizOauthMark = { zh: "OAuth（可授权）", en: "OAuth (can sign in)", ja: "OAuth（認証可）" },
 /// 向导写完后的回显（B1：条目名 = `apiKeyRef` 变量名；复用 C-1 诚实口径）。
 TuiLoginWizOauthRunning = { zh: "OAuth 授权中——浏览器打开授权页，完成后回到终端\n", en: "OAuth in progress — approve in the browser, then return here\n", ja: "OAuth 認証中 — ブラウザで承認してから戻ってください\n" },
 TuiLoginWizOauthOk = { zh: "✔ OAuth 授权成功：{}（provider={}）\n", en: "✔ OAuth authorised: {} (provider={})\n", ja: "✔ OAuth 認証に成功しました: {}（provider={}）\n" },
 TuiLoginWizOauthFail = { zh: "✘ OAuth 授权失败：{}\n", en: "✘ OAuth authorisation failed: {}\n", ja: "✘ OAuth 認証に失敗しました: {}\n" },
 TuiLoginWizWritten = { zh: "✔ 已写入 keychain：{}（provider={}）\n注意：ENV 优先级高于 keychain（C-1）——若对应 ENV 变量非空，此条目不生效。\n", en: "✔ Written to keychain: {} (provider={})\nNote: ENV takes precedence over keychain (C-1) — if the corresponding ENV var is non-empty, this entry is not effective.\n", ja: "✔ keychain に書き込みました: {}（provider={}）\n注意: ENV は keychain より優先（C-1）— 対応する ENV 変数が空でなければ、この項目は反映されません。\n" },
 TuiLogoutDeleted = { zh: "✔ 已删除 keychain 条目：{}\n", en: "✔ Removed keychain entry: {}\n", ja: "✔ keychain 項目を削除しました: {}\n" },
 TuiLogoutNone = { zh: "（{} 无 keychain 条目——未删除任何内容）\n", en: "({} has no keychain entry — nothing removed)\n", ja: "（{} に keychain 項目がなく、何も削除していません）\n" },
 TuiLogoutFail = { zh: "✘ keychain 删除失败：{}\n", en: "✘ keychain removal failed: {}\n", ja: "✘ keychain 削除失敗: {}\n" },
 TuiStatusHdr = { zh: "── 状态 ──\n", en: "── Status ──\n", ja: "── 状態 ──\n" },
 TuiStatusSession = { zh: "会话：{}\n", en: "Session: {}\n", ja: "セッション: {}\n" },
 TuiStatusMsgs = { zh: "消息：{} 条\n", en: "Messages: {}\n", ja: "メッセージ: {} 件\n" },
 TuiStatusMsgsErr = { zh: "消息：（读取失败：{}）\n", en: "Messages: (read failed: {})\n", ja: "メッセージ:（読み込み失敗: {}）\n" },
 TuiStatusNoStore = { zh: "会话：{}（会话库不可用——计数缺）\n", en: "Session: {} (session store unavailable — count missing)\n", ja: "セッション: {}（セッションストア利用不可 — 件数なし）\n" },
 TuiStatusNoSess = { zh: "会话：（未开启——发一轮对话自动创建）\n", en: "Session: (not started — send one turn to create)\n", ja: "セッション:（未作成 — 会話を 1 回送ると作成されます）\n" },
 TuiStatusModel = { zh: "模型：{}\n", en: "Model: {}\n", ja: "モデル: {}\n" },
 TuiStatusNet = { zh: "联网：{}\n", en: "Network: {}\n", ja: "ネットワーク: {}\n" },
 TuiStatusNetOn = { zh: "已启用（web/fetch 在可用集；缺省免审批，ADR-019）", en: "enabled (web/fetch in available set; approval-free by default, ADR-019)", ja: "有効（web/fetch が利用可能集合内; 既定で承認不要, ADR-019）" },
 TuiStatusNetOff = { zh: "已禁用（config `net.enabled=false` 或 `SOXBOT_NET_ENABLED=0`）", en: "disabled (config `net.enabled=false` or `SOXBOT_NET_ENABLED=0`)", ja: "無効（config `net.enabled=false` または `SOXBOT_NET_ENABLED=0`）" },
 TuiStatusRole = { zh: "角色：{}\n", en: "Role: {}\n", ja: "ロール: {}\n" },
    /// **ADR-043 #186**：TuiStatusMode（会话模式显式可感）。
    TuiStatusMode = { zh: "模式：{}\n", en: "Mode: {}\n", ja: "モード: {}\n" },
 TuiStatusRoleNone = { zh: "（无）", en: "(none)", ja: "（なし）" },
 TuiStatusSkills = { zh: "技能：{} 个\n", en: "Skills: {}\n", ja: "スキル: {} 件\n" },
 TuiSkillGoalHdr = { zh: "「技能 {}」\n{}", en: "[Skill {}]\n{}", ja: "「スキル {}」\n{}" },
 TuiSkillTrunc = { zh: "技能正文已截断：保留 {}/{} 字节（上限 {}）", en: "Skill body truncated: keeping {}/{} bytes (limit {})", ja: "スキル本文を切り詰め: {}/{} バイト保持（上限 {}）" },
 TuiThemeBuiltinDark = { zh: "内置（暗）", en: "Built-in (dark)", ja: "内蔵（ダーク）" },
 TuiThemeBuiltinLight = { zh: "内置（亮）", en: "Built-in (light)", ja: "内蔵（ライト）" },
 TuiThemeFollowSys = { zh: "跟随系统", en: "Follow system", ja: "システムに従う" },
 TuiThemeCustom = { zh: "自定义（themes/）", en: "Custom (themes/)", ja: "カスタム（themes/）" },
 TuiThemePosUnknown = { zh: "位置未知", en: "location unknown", ja: "位置不明" },
 TuiSessNoTitle = { zh: "（无标题）", en: "(no title)", ja: "（タイトルなし）" },
 TuiSessCount = { zh: "{} 条", en: "{} msgs", ja: "{} 件" },
 TuiSessAllWs = { zh: "会话（全部工作区）", en: "Sessions (all workspaces)", ja: "セッション（全ワークスペース）" },
 TuiSessThisWs = { zh: "会话（本工作区）", en: "Sessions (this workspace)", ja: "セッション（このワークスペース）" },
 TuiWsThis = { zh: "本工作区", en: "this workspace", ja: "このワークスペース" },
 TuiWsAll = { zh: "全部工作区", en: "all workspaces", ja: "全ワークスペース" },
 TuiModelsLoadFail = { zh: "models.json 加载失败：{}", en: "models.json load failed: {}", ja: "models.json 読み込み失敗: {}" },
 TuiCurrentMark = { zh: " （当前）", en: " (current)", ja: " （現在）" },
 TuiModelTitle = { zh: "模型", en: "Model", ja: "モデル" },
 TuiSwitchReject = { zh: "✘ 切换拒绝：{}\n", en: "✘ Switch rejected: {}\n", ja: "✘ 切り替え拒否: {}\n" },
 TuiReplayed = { zh: "ⓘ 已回放会话 {} 的历史（{} 块；\\u{{2191}}/\\u{{2193}} 或滚轮可回看）\n", en: "ⓘ Replayed history of session {} ({} blocks; ↑/↓ or wheel to scroll back)\n", ja: "ⓘ セッション {} の履歴を再生しました（{} ブロック；↑/↓ またはホイールで戻れます）\n" },
 TuiReplayFail = { zh: "ⓘ 回放失败：journal 读不到（会话文件缺失或损坏）\n", en: "ⓘ Replay failed: journal unreadable (session file missing or corrupted)\n", ja: "ⓘ 再生失敗: journal を読めません（セッションファイル欠落または破損）\n" },
 TuiReplayFailWarn = { zh: "⚠ 回放失败：journal 读不到（会话文件缺失或损坏）\n", en: "⚠ Replay failed: journal unreadable (session file missing or corrupted)\n", ja: "⚠ 再生失敗: journal を読めません（セッションファイル欠落または破損）\n" },
 TuiRestoredHdr = { zh: "── 已恢复会话 {} 的历史（{} 块）──\n", en: "── Restored history of session {} ({} blocks) ──\n", ja: "── セッション {} の履歴を復元（{} ブロック）──\n" },
 TuiReplayEnd = { zh: "── 历史回放结束（↑/↓ 或滚轮可回看）──\n", en: "── End of history replay (↑/↓ or wheel to scroll back) ──\n", ja: "── 履歴再生終了（↑/↓ またはホイールで戻れます）──\n" },
 TuiResumeListFail = { zh: "✘ 会话列表读取失败：{}\n", en: "✘ Session list read failed: {}\n", ja: "✘ セッション一覧の読み込み失敗: {}\n" },
    TruncMarker = { zh: "截断", en: "truncated", ja: "切断" },
    TuiToolExAll = { zh: "展开（全量）", en: "expand (full)", ja: "展開（全件）" },
    TuiToolFold = { zh: "折叠（预览）", en: "fold (preview)", ja: "折りたたみ（プレビュー）" },
    TuiToolAllEff = { zh: "全文生效（含已归档块）", en: "full text from now (incl. archived blocks)", ja: "全文が有効（アーカイブ済みブロックを含む）" },
    TuiToolAfter = { zh: "后续块同样生效；已滚动上去的块不再变化", en: "applies to later blocks; blocks scrolled past no longer change", ja: "以降のブロックにも有効; スクロールで過ぎたブロックは変化しない" },
    TuiThinkHid = { zh: "折叠（不再显示）", en: "folded (no longer shown)", ja: "折りたたみ（非表示）" },
    TuiThinkShow = { zh: "展开", en: "expanded", ja: "展開" },
    TuiSessUntitled = { zh: "（未命名）", en: "(untitled)", ja: "（無題）" },
    TuiPickerNeedTty = { zh: "`-r/--resume` 裸形式需要交互选择，而本模式无交互——请给出会话 ID（`--session <id>`），或用 `-c/--continue` 续最近会话", en: "`-r/--resume` bare form needs interactive selection but this mode has none — give a session ID (`--session <id>`) or continue the latest with `-c/--continue`", ja: "`-r/--resume` 裸指定は対話選択が必要ですが本モードは非対話です — セッション ID（`--session <id>`）を指定するか、`-c/--continue` で最新セッションを継続してください" },
    TuiSessListRead = { zh: "会话列表读取失败：{}", en: "session list read failed: {}", ja: "セッション一覧の読み込み失敗: {}" },
    TuiContNoneHere = { zh: "`-c/--continue`：本工作区没有可续的活跃会话（机器上共 {} 个；用 `--resume` 选择或 `--session <id>`；本工作区先跑一次即可）", en: "`-c/--continue`: no resumable active session in this workspace ({} on this machine; use `--resume` or `--session <id>`; run once in this workspace first)", ja: "`-c/--continue`: このワークスペースに継続可能なアクティブセッションなし（マシン全体で {} 件; `--resume` か `--session <id>` を使用; 先にこのワークスペースで一度実行してください）" },
    TuiSessForkFail = { zh: "从会话 {} 分叉失败：{}", en: "fork from session {} failed: {}", ja: "セッション {} からのフォーク失敗: {}" },
    TuiPickBadNum = { zh: "选择器：无法解析编号「{}」（请用 --session <id>）", en: "picker: cannot parse number \"{}\" (use --session <id>)", ja: "セレクタ: 番号「{}」を解釈できません（--session <id> を使用）" },
    TuiPickOOB = { zh: "选择器：编号越界（1–{}）", en: "picker: number out of range (1–{})", ja: "セレクタ: 番号が範囲外（1–{}）" },
    TuiResumeFailLoud = { zh: "本工作区没有可恢复的会话（机器上共 {} 个；跨工作区请用 `--session <id>`）", en: "no restorable session in this workspace ({} on this machine; use `--session <id>` across workspaces)", ja: "このワークスペースに復元可能なセッションなし（マシン全体で {} 件; ワークスペース横断は `--session <id>` を使用）" },
    TuiPickPrompt = { zh: "选择要恢复的会话（输入编号，回车确认）：", en: "pick a session to restore (enter a number, press Enter):", ja: "復元するセッションを選択（番号を入力して Enter）:" },
    TuiPickRow = { zh: "  [{}] {}  （{} 条消息）", en: "  [{}] {}  ({} messages)", ja: "  [{}] {}  （{} 件のメッセージ）" },
    TuiPickCursor = { zh: "编号> ", en: "number> ", ja: "番号> " },
    TuiPickStdinClosed = { zh: "选择器：stdin 已关闭（非交互环境请用 --session <id>）", en: "picker: stdin closed (use --session <id> in non-interactive environments)", ja: "セレクタ: stdin が閉じました（非対話環境では --session <id> を使用）" },
 TuiResumeHdrAll = { zh: "最近会话（全部工作区；/resume --all <id前缀> 恢复）：\n", en: "Recent sessions (all workspaces; /resume --all <id-prefix> to restore):\n", ja: "最近のセッション（全ワークスペース; /resume --all <id先頭> で復元）:\n" },
 TuiResumeHdrThis = { zh: "最近会话（本工作区；/resume <id前缀> 恢复，--all 看全部）：\n", en: "Recent sessions (this workspace; /resume <id-prefix> to restore, --all for all):\n", ja: "最近のセッション（このワークスペース; /resume <id先頭> で復元, --all で全体）:\n" },
 TuiResumeNoneHere = { zh: "（本工作区暂无会话；机器上共 {} 个 —— `/resume --all` 查看）\n", en: "(no sessions in this workspace; {} on this machine — see `/resume --all`)\n", ja: "（このワークスペースにはセッションなし; マシン上に全 {} 件 — `/resume --all` で一覧）\n" },
 TuiResumeNone = { zh: "（无会话）\n", en: "(no sessions)\n", ja: "（セッションなし）\n" },
 TuiResumeRow = { zh: " {} {}（{} 条）{}\n", en: " {} {} ({} msgs){}\n", ja: " {} {}（{} 件）{}\n" },
 TuiResumeMore = { zh: " …（共 {} 个，仅列最近 5）\n", en: " …({} total, showing latest 5)\n", ja: " …（全 {} 件, 最新 5 件のみ表示）\n" },
 TuiResumeSwitched = { zh: "已切换：{}（{} 条消息，后续对话在此续）\n", en: "Switched: {} ({} messages; continuing here)\n", ja: "切り替え完了: {}（{} メッセージ; 以降はここで継続）\n" },
 TuiResumeFail = { zh: "✘ 恢复失败：{}\n", en: "✘ Restore failed: {}\n", ja: "✘ 復元失敗: {}\n" },
 TuiResumeNoMatch = { zh: "（本工作区无匹配：{}；机器上另有 {} 个 —— `/resume --all {}`）\n", en: "(no match in this workspace: {}; {} more on this machine — `/resume --all {}`)\n", ja: "（このワークスペースに一致なし: {}; マシン上に他 {} 件 — `/resume --all {}`）\n" },
 TuiResumeNoPrefix = { zh: "（无前缀匹配会话：{}）\n", en: "(no session matching prefix: {})\n", ja: "（接頭辞に一致するセッションなし: {}）\n" },
 TuiResumeAmbiguous = { zh: "（前缀 {} 命中 {} 个——加长前缀）\n", en: "(prefix {} matches {} — lengthen the prefix)\n", ja: "（接頭辞 {} に {} 件一致 — 接頭辞を長くしてください）\n" },
 TuiCompactStats = { zh: "会话 {}：{} 条消息 - 估算 {} / {} token（{}%）· 自动阈值 {}%\n", en: "Session {}: {} msgs - est. {} / {} tokens ({}%) - auto threshold {}%\n", ja: "セッション {}: {} 件 - 推定 {} / {} トークン（{}%）· 自動しきい値 {}%\n" },
 TuiCompactDone = { zh: "已压缩：cut_seq={} - kept_from_seq={} - 摘要 {} 字\n", en: "Compacted: cut_seq={} - kept_from_seq={} - summary {} chars\n", ja: "圧縮済み: cut_seq={} - kept_from_seq={} - 要約 {} 字\n" },
 TuiCompactNever = { zh: "未压缩过\n", en: "never compacted\n", ja: "未圧縮\n" },
 TuiCompactSnapFail = { zh: "✘ 上下文快照失败：{}\n", en: "✘ Context snapshot failed: {}\n", ja: "✘ コンテキストスナップショット失敗: {}\n" },
 TuiMsgsReadFail = { zh: "✘ 消息读取失败：{}\n", en: "✘ Message read failed: {}\n", ja: "✘ メッセージ読み込み失敗: {}\n" },
 TuiPbcopySpawn = { zh: "{} 启动失败（非 macOS？）：{}", en: "{} failed to start (not macOS?): {}", ja: "{} 起動失敗（非 macOS?）: {}" },
 TuiPbcopyStdin = { zh: "{} stdin 不可用", en: "{} stdin unavailable", ja: "{} stdin 利用不可" },
 TuiPbcopyWrite = { zh: "写入剪贴板失败：{}", en: "clipboard write failed: {}", ja: "クリップボード書き込み失敗: {}" },
 TuiPbcopyWait = { zh: "{} 等待失败：{}", en: "{} wait failed: {}", ja: "{} 待機失敗: {}" },
 TuiPbcopyExit = { zh: "{} 退出码非零：{}", en: "{} exited non-zero: {}", ja: "{} 終了コード非零: {}" },
 TuiPreFail = { zh: "前置失败（详见交付契约）", en: "precondition failed (see delivery contract)", ja: "事前条件失敗（成果物契約を参照）" },
 TuiPanicUnknown = { zh: "未知 panic 载荷", en: "unknown panic payload", ja: "未知の panic ペイロード" },
 TuiPanicContained = { zh: "内部错误（已兜底，未挂死）：{}", en: "internal error (contained, not hung): {}", ja: "内部エラー（回収済み、停止なし）: {}" },
 /// 回放中发现未完成 Run（E5 `interrupted`）：如实告知「上次进程退出时这轮未交付，未自动续跑」。
 TuiInterruptedResume = { zh: "⚠ 本会话有 {} 轮 Run 在上次进程退出时被中断（已标记 interrupted，未自动续跑）——如需继续，请重新发送任务。\n", en: "⚠ {} run(s) of this session were interrupted when the previous process exited (marked interrupted, not auto-resumed) — resend the task to continue.\n", ja: "⚠ このセッションには前回プロセス終了時に中断された Run が {} 件あります（interrupted とマーク済み、自動再開なし）——続けるにはタスクを再送信してください。\n" },
 /// 回放未配对的 `tool.call.started`（进程退出时工具未收尾）：渲染为「已中断」而非「执行中」。
 TuiSubagentInterrupted = { zh: "已中断", en: "interrupted", ja: "中断" },
 TuiSubagentRunning = { zh: "运行中", en: "running", ja: "実行中" },
 TuiToolInterrupted = { zh: "（已中断：进程退出时工具未收尾，无结果）", en: "(interrupted: process exited before the tool finished; no result)", ja: "（中断：プロセス終了時にツール未完了、結果なし）" },
 TuiThemeApplied = { zh: "✔ {}\n（已生效）\n", en: "✔ {}\n(applied)\n", ja: "✔ {}\n（反映済み）\n" },
 TuiThemeHotFail = { zh: "⚠ {}；热生效失败：{}\n（下次启动生效）\n", en: "⚠ {}; hot-reload failed: {}\n(takes effect on next start)\n", ja: "⚠ {}; ホット反映失敗: {}\n（次回起動時に反映）\n" },
 TuiCfgReloadFail = { zh: "配置重读失败：{}", en: "config reload failed: {}", ja: "config 再読み込み失敗: {}" },
 TuiAttachN = { zh: "（附件 {}）", en: "(attachments: {})", ja: "（添付 {}）" },
 TuiQueueRow = { zh: "  排队第{}位：{}", en: "  queue #{}: {}", ja: "  キュー {} 番: {}" },
 TuiSettingsPage = { zh: "── 设置 ──\n配置文件：{}\nprovider：{}\nmodel：{}\nthinking：{}\nlang：{}\ntheme：{}\nuseKeychain：{}\nnet.enabled：{}\n修改：sox config set <key> <value>（schema 复验·原子写；lang 取值 {}）\n", en: "── Settings ──\nconfig file: {}\nprovider: {}\nmodel: {}\nthinking: {}\nlang: {}\ntheme: {}\nuseKeychain: {}\nnet.enabled: {}\nchange: sox config set <key> <value> (schema re-check - atomic write; lang values {})\n", ja: "── 設定 ──\n設定ファイル: {}\nprovider: {}\nmodel: {}\nthinking: {}\nlang: {}\ntheme: {}\nuseKeychain: {}\nnet.enabled: {}\n変更: sox config set <key> <value>（スキーマ再検証・アトミック書き込み; lang の値 {}）\n" },
 TuiSettingsUnset = { zh: "（未设——TUI 默认）", en: "(unset — TUI default)", ja: "（未設定 — TUI 既定）" },
 TuiLogsEmpty = { zh: "（日志目录为空：{}）\n", en: "(log dir empty: {})\n", ja: "（ログディレクトリが空: {}）\n" },
 TuiLogsHdr = { zh: "日志（{}）：\n", en: "Logs ({}):\n", ja: "ログ（{}）:\n" },
 TuiLogsRow = { zh: " {}（{} 字节）\n", en: " {} ({} bytes)\n", ja: " {}（{} バイト）\n" },
    /// TuiDumpTrunc。
    TuiDumpTrunc = { zh: "{}\n…（输出超长，已截断）", en: "{}\n… output too long, truncated", ja: "{}\n… 出力が長すぎるため切り捨てました" },
    /// TuiLockSessCell（恒 zh（expect 载荷/持久化 title 判例））。
    TuiLockSessCell = { zh: "会话 cell", en: "session cell", ja: "セッション cell" },
    /// TuiCmdFail。
    TuiCmdFail = { zh: "⚠ 执行失败：{}\n", en: "⚠ Command failed: {}\n", ja: "⚠ コマンド失敗: {}\n" },
    /// TuiStoreDownSlash。
    TuiStoreDownSlash = { zh: "⚠ 会话库不可用（会话族斜杠停用）：{}\n", en: "⚠ Session store unavailable (session-family slash disabled): {}\n", ja: "⚠ セッションストア利用不可（セッション系スラッシュ停止）: {}\n" },
    /// TuiReplayOk。
    TuiReplayOk = { zh: "ⓘ 已回放会话 {} 的历史（{} 块）\n", en: "ⓘ Replayed history of session {} ({} blocks)\n", ja: "ⓘ セッション {} の履歴を再生（{} ブロック）\n" },
    /// TuiReplayNoJournal。
    TuiReplayNoJournal = { zh: "⚠ 回放失败：journal 读不到（会话文件缺失或损坏）\n", en: "⚠ Replay failed: journal unreadable (session file missing or corrupt)\n", ja: "⚠ 再生失敗: ジャーナル読み出し不可（セッションファイル欠落または破損）\n" },
    /// TuiReplayNoStore。
    TuiReplayNoStore = { zh: "⚠ 回放失败：会话库不可用\n", en: "⚠ Replay failed: session store unavailable\n", ja: "⚠ 再生失敗: セッションストア利用不可\n" },
    /// TuiTermReadFail。
    TuiTermReadFail = { zh: "终端读取失败：{}", en: "terminal read failed: {}", ja: "端末読み取り失敗: {}" },
    /// TuiRunTrunc。
    TuiRunTrunc = { zh: "响应被截断（未完成）：{}", en: "Response truncated (incomplete): {}", ja: "応答が切断（未完了）: {}" },
    /// TuiRunFail。
    TuiRunFail = { zh: "运行失败：{}", en: "Run failed: {}", ja: "実行失敗: {}" },
    /// TuiAbortHint。
    TuiAbortHint = { zh: "已中止：响应不完整（Ctrl+C/Esc 取消）", en: "Aborted: incomplete response (Ctrl+C/Esc to cancel)", ja: "中止: 応答が不完全（Ctrl+C/Esc で取消）" },
    /// **#226 F1**：Esc 取消/全停时丢弃的排队消息回显（n）——不静默（那些提示词
    /// 本是发给被取消的会话流的，静默漂到新 Run 执行等于换了上下文）。
    TuiQueueDropped = { zh: "⚠ 已丢弃 {} 条排队消息（取消后队列不再自动起新 Run）", en: "⚠ dropped {} queued message(s) (after cancel, the queue no longer starts new runs automatically)", ja: "⚠ キュー待ちメッセージ {} 件を破棄（キャンセル後、キューからの自動実行再開なし）" },
    /// **#226 F1**：全停时丢弃的对端插话回显（n）——否则 idle 后 steer 消息自动起新 Run，
    /// 「连按 Esc 也停不干净」。
    TuiSteerDropped = { zh: "⚠ 已丢弃 {} 条对端插话（全停）", en: "⚠ dropped {} peer steer message(s) (full stop)", ja: "⚠ peer 割り込みメッセージ {} 件を破棄（全停止）" },
    /// `intent-cache-echo` S2：每 run 结束的生效模型回显（D3=A；`{}` = `provider/model`，
    /// 与 `/model`、`/status` 口径一致）。瞬时行（不入 transcript）；无真值不派发。
    TuiEffModel = { zh: "⟳ 模型：{}", en: "⟳ model: {}", ja: "⟳ モデル: {}" },
    /// TuiCompactFail。
    TuiCompactFail = { zh: "✘ 压缩失败：{}\n", en: "✘ Compact failed: {}\n", ja: "✘ 圧縮失敗: {}\n" },
    /// TuiPickerGuard（恒 zh（expect 载荷/持久化 title 判例））。
    TuiPickerGuard = { zh: "picker 已在守卫中", en: "picker already in guard", ja: "picker はガード内" },
    /// TuiStoreDown。
    TuiStoreDown = { zh: "（会话库不可用）\n", en: "(session store unavailable)\n", ja: "（セッションストア利用不可）\n" },
    /// TuiFirstPayload（恒 zh（expect 载荷/持久化 title 判例））。
    TuiFirstPayload = { zh: "首层载荷必在 SETTINGS_TABLE 内", en: "first-layer payload must be within SETTINGS_TABLE", ja: "第一層ペイロードは SETTINGS_TABLE 内であること" },
    /// TuiPickCancel。
    TuiPickCancel = { zh: "ⓘ 已取消选择\n", en: "ⓘ Selection cancelled\n", ja: "ⓘ 選択を取り消しました\n" },
    /// TuiScopeAll。
    TuiScopeAll = { zh: "全部工作区", en: "All workspaces", ja: "全ワークスペース" },
    /// TuiScopeHere。
    TuiScopeHere = { zh: "本工作区", en: "This workspace", ja: "このワークスペース" },
    /// TuiSessList。
    TuiSessList = { zh: "ⓘ 会话列表：{}（{} 个）\n", en: "ⓘ Sessions: {} ({})\n", ja: "ⓘ セッション一覧: {}（{} 件）\n" },
    /// TuiToolOutState。
    TuiToolOutState = { zh: "ⓘ 工具输出：{}（{}）\n", en: "ⓘ Tool output: {} ({})\n", ja: "ⓘ ツール出力: {}（{}）\n" },
    /// TuiToolOutFull。
    TuiToolOutFull = { zh: "展开（全量）", en: "expanded (full)", ja: "展開（全量）" },
    /// TuiToolOutPrev。
    TuiToolOutPrev = { zh: "折叠（预览）", en: "collapsed (preview)", ja: "折りたたみ（プレビュー）" },
    /// TuiToolOutScopeFull。
    TuiToolOutScopeFull = { zh: "全文生效（含已归档块）", en: "applies to all text (incl. archived blocks)", ja: "全文に適用（既存ブロックを含む）" },
    /// TuiToolOutScopeNext。
    TuiToolOutScopeNext = { zh: "后续块同样生效；已滚动上去的块不再变化", en: "applies to following blocks; blocks already scrolled up stay unchanged", ja: "以降のブロックに適用；スクロール済みのブロックは変化しません" },
    /// TuiThinkState。
    TuiThinkState = { zh: "ⓘ 思考块：{}\n", en: "ⓘ Thinking blocks: {}\n", ja: "ⓘ 思考ブロック: {}\n" },
    /// TuiThinkHidden。
    TuiThinkHidden = { zh: "折叠（不再显示）", en: "collapsed (not shown)", ja: "折りたたみ（非表示）" },
    /// TuiThinkShown。
    TuiThinkShown = { zh: "展开", en: "expanded", ja: "展開" },
    /// TuiCompactCancel。
    TuiCompactCancel = { zh: "⏹ 已取消压缩（后台线程自行退出）\n", en: "⏹ Compact cancelled (background thread exits on its own)\n", ja: "⏹ 圧縮を取り消しました（バックグラウンドスレッドは自力で終了）\n" },
    /// TuiRunsLine。
    TuiRunsLine = { zh: "运行中 {} · 排队 {}（TUI 单飞；daemon 面见 `soxbot runtime`）\n", en: "running {}, queued {} (TUI single-flight; for daemon see `soxbot runtime`)\n", ja: "実行中 {} · 待機 {}（TUI 単一実行; daemon は `soxbot runtime` 参照）\n" },
    /// TuiModelList。
    TuiModelList = { zh: "ⓘ 模型列表（{} 个；当前 {}；↑↓ 选 · Enter 切换 · Esc 取消）\n", en: "ⓘ Models ({} total; current {}; up/down pick, Enter switch, Esc cancel)\n", ja: "ⓘ モデル一覧（{} 件; 現在 {}; ↑↓ 選択 · Enter 切替 · Esc 取消）\n" },
    /// TuiModelListFail。
    TuiModelListFail = { zh: "✘ 模型列表不可用：{}\n", en: "✘ Model list unavailable: {}\n", ja: "✘ モデル一覧取得不可: {}\n" },
    /// TuiThinkingView。
    TuiThinkingView = { zh: "thinking：{}（修改：/thinking <级别>）\n", en: "thinking: {} (change: /thinking <level>)\n", ja: "thinking: {}（変更: /thinking <レベル>）\n" },
    /// **backlog#5**：shift+tab 循环思考档位成功（pi `app.thinking.cycle`；{} = 新档位名）。
    TuiThinkingCycle = { zh: "✔ thinking：{}\n", en: "✔ thinking: {}\n", ja: "✔ 思考: {}\n" },
    /// **backlog#5**：思考档位循环不可用（模型不支持推理 ⇒ 仅 off，无档可循）。
    TuiThinkingCycleNA = { zh: "✘ 当前模型不支持思考档位（仅 off）\n", en: "✘ current model does not support thinking levels (off only)\n", ja: "✘ 現在のモデルは思考レベル非対応（off のみ）\n" },
    /// **backlog#5**：模型循环切换成功（{} = provider/model）。
    TuiModelCycled = { zh: "✔ 模型切换：{}\n", en: "✔ model switched: {}\n", ja: "✔ モデル切替: {}\n" },
    /// **会话模型隔离**：模型切换写进当前会话（不再动全局默认——其他会话不受影响）。
    TuiModelSessionScoped = { zh: "✔ 模型已切换到 {}（仅本会话生效；全局默认不变）\n", en: "✔ model switched to {} (this session only; global default unchanged)\n", ja: "✔ モデルを {} に切替えました（本セッションのみ；グローバル設定は不変）\n" },
    /// **会话模型隔离**：会话模型切换成功的「已生效」回执后缀（与旧全局热生效路径同语义）。
    TuiModelSessionApplied = { zh: "已生效", en: "applied", ja: "適用済み" },
    /// **会话模型隔离**：无活跃会话时模型切换被拒（切换必须有归属会话）。
    TuiModelNeedsSession = { zh: "✘ 模型切换需要活跃会话（先发消息或 /resume 建会话；切换只写会话自身，不再改全局默认）\n", en: "✘ model switch requires an active session (send a message or /resume first; switching writes to the session only)\n", ja: "✘ モデル切替にはアクティブなセッションが必要です（まずメッセージ送信か /resume でセッション作成）\n" },
    /// **会话模型隔离**：会话模型切换失败（DB 写失败——原值不动，诚实回显）。
    TuiModelSessionFail = { zh: "✘ 会话模型写入失败：{}\n", en: "✘ failed to write session model: {}\n", ja: "✘ セッションモデルの書き込みに失敗：{}\n" },
    /// **backlog#5**：模型循环不可用（无候选：models.json 缺失/当前 provider 无模型）。
    TuiModelCycleNA = { zh: "✘ 无可循环的模型（检查 models.json）\n", en: "✘ no models to cycle (check models.json)\n", ja: "✘ 循環可能なモデルなし（models.json を確認）\n" },
    /// **backlog-model-auto-toggle S1**：`/model auto` 成功开启意图路由（{} = 裁断模型）。
    /// **ADR-063 §6 文案更正**：旧文案「再选具体模型即关闭路由」随会话隔离退役——
    /// 选具体模型只写当前会话（全局路由不动）；关闭全局路由经 `/model auto` 再按 / `/settings`。
    TuiAutoSelected = { zh: "✔ 意图路由已开启（裁断模型 {}）；会话自选模型只作用于当前会话（路由不动）；关闭全局路由：/model auto\n", en: "✔ intent routing enabled (decision model {}) — session model picks apply to this session only (routing untouched); turn global routing off with /model auto\n", ja: "✔ 意図ルーティング有効（判定モデル {}）；セッションのモデル指定は本セッションのみ（ルーティングは不変）；グローバル無効化は /model auto\n" },
    /// **backlog-model-auto-toggle S1**：`/model auto` 未齐备 ⇒ 当场拒绝（{} = 缺失的配置路径）。
    /// **backlog-model-auto-toggle S1**：`/model auto` 未齐备 ⇒ 当场拒绝（{} = 缺失的配置路径）。
    TuiAutoUnavailable = { zh: "✘ auto 不可用：config.json 缺少 {}（需同时配好 decision.model 与 decision.low）\n", en: "✘ auto unavailable: config.json is missing {} (needs both decision.model and decision.low)\n", ja: "✘ auto 利用不可: config.json に {} がありません（decision.model と decision.low の両方が必要です）\n" },
    /// **backlog-model-auto-toggle S3**：模型候选面里 `auto` 保留字那一行的说明（意图路由开 ⇒ 按意图分档选模型）。
    TuiAutoDetail = { zh: "意图路由开（按意图分档选模型）", en: "intent routing on (pick a tier by intent)", ja: "意図ルーティング有効（意図で段階を選択）" },
    /// **backlog-model-auto-toggle S2**：选具体模型 ⇒ 关闭意图路由时的告知（审批辅助同时停用，Q6=A）。
    TuiRoutingOffNote = { zh: "ⓘ 意图路由已关闭（审批辅助同时停用）", en: "ⓘ intent routing turned off (approval assist stops with it)", ja: "ⓘ 意図ルーティングを無効にしました（承認補助も同時に停止）" },
    /// **backlog#6**：提问跳转到达（{} = 序号 n/m）。
    TuiPromptJump = { zh: "ⓘ 跳转 {}/{}\n", en: "ⓘ jump {}/{}\n", ja: "ⓘ ジャンプ {}/{}\n" },
    /// **backlog#6**：提问跳转无锚点（转录里还没有任何提问）。
    TuiPromptJumpNone = { zh: "ⓘ 转录中暂无提问\n", en: "ⓘ no prompts in transcript yet\n", ja: "ⓘ 転写に質問なし\n" },
    /// #196 M2：/policy 查看当前档。#217 S5：Lane C 语义改为「未配置硬拒 / 配置后交互档可人工确认」。
    TuiPolicyView = { zh: "policy：{}（修改：/policy <auto-mode|strict|bypass>）\n  Lane C（难逆：push --force / 删远端引用 / rm -rf 出工作区 / 管道进 shell / 改凭据 / kill 他进程）按档位处理：ask / auto / strict 命中时**弹一次确认**，由你当场选 y 放行本条 / a 放行并按该命令记住 / n 拒绝；bypass 档**含难逆操作在内全部直接放行**（业主裁决，不再有配置开关）；deny 档与无交互面一律硬拒\n", en: "policy: {} (change: /policy <auto-mode|strict|bypass>)\n  Lane C (hard-to-reverse: push --force / remote ref delete / rm -rf outside workspace / pipe-to-shell / credential write / kill other proc) is handled per mode: in ask / auto / strict it prompts once so you can choose y (allow this command) / a (allow and remember this command) / n (deny); bypass releases **everything including hard-to-reverse operations** without prompting (owner decision, no config switch); deny modes and non-interactive surfaces stay hard-denied\n", ja: "policy: {}（変更: /policy <auto-mode|strict|bypass>）\n  Lane C（不可逆：push --force / リモート参照削除 / rm -rf 作業領域外 / シェルへのパイプ / 認証情報書き換え / 他プロセスの kill）はモードごとに処理：ask / auto / strict では一度確認し、y（このコマンドを許可）/ a（許可してこのコマンドを記憶）/ n（拒否）を選べます。bypass では**不可逆な操作も含めてすべて即許可**（オーナー決定、設定スイッチなし）。deny モードと非対話面は引き続き拒否\n" },
    /// #196 M2：/policy 设定成功。
    TuiPolicySet = { zh: "✔ 审批档位已切换：{}\n{}", en: "✔ Approval policy switched: {}\n{}", ja: "✔ 承認ポリシー切替: {}\n{}" },
    /// #196 M2：/policy 非法值拒绝。
    TuiPolicyReject = { zh: "未知审批档位：{}（可用：auto-mode strict bypass）\n", en: "unknown approval policy: {} (available: auto-mode strict bypass)\n", ja: "不明な承認ポリシー: {}（利用可能: auto-mode strict bypass）\n" },
    /// TUI `/project` 子动作非法（#231 W4）。
    TuiProjectUsage = { zh: "未知 /project 子动作：{}（可用：status | policy）\n", en: "unknown /project sub-action: {} (available: status | policy)\n", ja: "不明な /project サブコマンド: {}（利用可能: status | policy）\n" },
    /// #203：/cap 表头（{} = 能力数）。
    TuiCapHeader = { zh: "双面能力注册表（{} 项；唯一真相源 = core::capabilities）\n", en: "capability registry ({} entries; single source of truth = core::capabilities)\n", ja: "ケイパビリティ登録簿（{} 件；唯一の真実源 = core::capabilities）\n" },
    /// #203：/cap 表尾（{} = 验证命令提示）。
    TuiCapFooter = { zh: "验证：{}；模型面 = 能力卡片（prompt 层 4）\n", en: "verify: {}; model face = capability cards (prompt layer 4)\n", ja: "検証: {}；モデル面 = ケイパビリティカード（prompt レイヤー 4）\n" },
    /// #203：/verify 用法（{} = 可用 id 清单）。
    TuiVerifyUsage = { zh: "用法：/verify <id|all>（可用 id：{}）\n", en: "usage: /verify <id|all> (ids: {})\n", ja: "使い方: /verify <id|all>（利用可能 id: {}）\n" },
    /// #203：/verify 通过（{} = id，{} = 证据）。
    TuiVerifyPass = { zh: "✔ {}: PASS（{}）\n", en: "✔ {}: PASS ({})\n", ja: "✔ {}: 合格（{}）\n" },
    /// #203：/verify 失败（{} = id，{} = 原因）。
    TuiVerifyFail = { zh: "✘ {}: FAIL（{}）\n", en: "✘ {}: FAIL ({})\n", ja: "✘ {}: 失敗（{}）\n" },
    /// #203：/verify 未知 id——**FAIL 而非 SKIP**（fail-closed）。
    TuiVerifyUnknown = { zh: "✘ 未登记能力：{}（FAIL——无自检即失败，不降级为跳过）\n", en: "✘ unknown capability: {} (FAIL — no selftest means failure, never skip)\n", ja: "✘ 未登録のケイパビリティ: {}（FAIL — セルフテスト無しは失敗、スキップしない）\n" },
    /// #204：/eval 用法（{} = 可执行文件路径状态）。
    TuiEvalUsage = { zh: "用法：/eval smoke（判卷 harness 冒烟，零 API 费）。真模型批跑是周期性动作，不经本命令触发（防误烧费）。执行器：{}\n", en: "usage: /eval smoke (grading-harness smoke, zero API cost). real-model batch runs are periodic and cannot be triggered here (prevents accidental spend). runner: {}\n", ja: "使い方: /eval smoke（採点ハーネスのスモーク、API 費用ゼロ）。実モデルのバッチ実行は定期作業であり、ここからは起動できません（誤課金防止）。実行器: {}\n" },
    /// #204：/eval 冒烟通过（{} = 执行器路径）。
    TuiEvalPass = { zh: "✔ 判卷 harness 冒烟通过（AC-1 可用 + AC-4 负例自检）——执行器：{}\n", en: "✔ grading-harness smoke passed (AC-1 usable + AC-4 negative self-check) — runner: {}\n", ja: "✔ 採点ハーネスのスモーク合格（AC-1 使用可能 + AC-4 負例セルフチェック）— 実行器: {}\n" },
    /// #204：/eval 冒烟失败（{} = 原因/输出摘要）。
    TuiEvalFail = { zh: "✘ 判卷 harness 冒烟失败：{}\n", en: "✘ grading-harness smoke failed: {}\n", ja: "✘ 採点ハーネスのスモーク失敗: {}\n" },
    /// #204：evals 执行器缺失（fail-loud，不静默假装通过）。
    EvalRunnerMissing = { zh: "执行器缺失：evals/target/debug/soxbot-evals（先 cargo build --manifest-path evals/Cargo.toml）", en: "runner missing: evals/target/debug/soxbot-evals (build first: cargo build --manifest-path evals/Cargo.toml)", ja: "実行器がありません: evals/target/debug/soxbot-evals（先に cargo build --manifest-path evals/Cargo.toml）" },
    /// #204：evals 执行器 spawn 失败（{} = IO 错误）。
    EvalSpawnFailed = { zh: "spawn 失败：{}", en: "spawn failed: {}", ja: "spawn 失敗: {}" },
    /// #204：evals 冒烟子进程失败（{} = exit code，{} = stderr 首行）。
    EvalSmokeFailed = { zh: "冒烟子进程失败（exit={}）：{}", en: "smoke subprocess failed (exit={}): {}", ja: "スモーク子プロセスが失敗（exit={}）: {}" },
    /// #204 AC-4：判卷器负例自检——变体 1（hit→miss 翻转）与真判卷器同结论（{} = 真结论）。
    EvalSelfNegNoDiscrimination = { zh: "变体 1（hit→miss 翻转）与真判卷器结论相同（{}）——判卷器对触发证据无区分力", en: "variant 1 (hit→miss flip) agrees with the real grader ({}) — grader has no discrimination over trigger evidence", ja: "バリアント1（hit→miss 反転）が実採点器と同じ結果（{}）— 採点器にトリガー証拠の識別力がない" },
    /// #204 AC-4：判卷器负例自检——变体 2（approval 漏计）与真判卷器同结论。
    EvalSelfNegNoApproval = { zh: "变体 2（approval 漏计）与真判卷器结论相同——判卷器对零介入无区分力", en: "variant 2 (approval dropped) agrees with the real grader — grader has no discrimination over zero-intervention", ja: "バリアント2（approval 落とし）が実採点器と同じ結果 — 採点器にゼロ介入の識別力がない" },
    /// TuiThemeView。
    TuiThemeView = { zh: "theme：{}（修改：/theme <名称>；可用：dark light system 或 themes/<名>.json）\n", en: "theme: {} (change: /theme <name>; available: dark light system or themes/<name>.json)\n", ja: "theme: {}（変更: /theme <名称>; 利用可能: dark light system または themes/<名>.json）\n" },
    /// TuiThemeSet。
    TuiThemeSet = { zh: "✔ 主题已切换：{}\n{}", en: "✔ Theme switched: {}\n{}", ja: "✔ テーマ切替: {}\n{}" },
    /// TuiThemeReject。
    TuiThemeReject = { zh: "✘ 切换拒绝：{}\n", en: "✘ Switch rejected: {}\n", ja: "✘ 切替拒否: {}\n" },
    /// TuiQueueRunningSome（恒 zh（expect 载荷/持久化 title 判例））。
    TuiQueueRunningSome = { zh: "排队态 running 必 Some", en: "queued state requires running = Some", ja: "待機状態では running 必須" },
    /// TuiCancelReq。
    TuiCancelReq = { zh: "已请求取消（已产出部分保留）\n", en: "Cancel requested (partial output kept)\n", ja: "取消を要求しました（出力済み部分は保持）\n" },
    /// TuiAdvisorView。
    TuiAdvisorView = { zh: "advisor：{}（修改：/advisor <provider/model>；关闭：/advisor off）\n", en: "advisor: {} (change: /advisor <provider/model>; off: /advisor off)\n", ja: "advisor: {}（変更: /advisor <provider/model>; オフ: /advisor off）\n" },
    /// TuiAdvisorNone。
    TuiAdvisorNone = { zh: "advisor：未配置（设定：/advisor <provider/model>）\n", en: "advisor: not configured (set: /advisor <provider/model>)\n", ja: "advisor: 未設定（設定: /advisor <provider/model>）\n" },
    /// TuiAdvisorOff。
    TuiAdvisorOff = { zh: "✔ 顾问已停用（本会话；存盘值未删，重启恢复）\n", en: "✔ Advisor disabled (this session; stored value kept, restored on restart)\n", ja: "✔ アドバイザー停止（本セッション; 保存値は削除せず、再起動で復帰）\n" },
    /// TuiCompactBusyWait。
    TuiCompactBusyWait = { zh: "⏸ 运行中/压缩中不可手动压缩——请等待结束后 /compact\n", en: "⏸ Busy running/compacting — wait, then /compact\n", ja: "⏸ 実行中/圧縮中は手動圧縮不可 — 終了を待って /compact\n" },
    /// TuiNoActive。
    TuiNoActive = { zh: "（无活动会话）\n", en: "(no active session)\n", ja: "（活動セッションなし）\n" },
    /// TuiQueueFull。
    TuiQueueFull = { zh: "队列已满（16），该输入被拒绝\n", en: "Queue full (16), input rejected\n", ja: "キュー満杯（16）、入力を拒否しました\n" },
    /// TuiQueueEcho。
    TuiQueueEcho = { zh: "{}（排队第 {} 位）", en: "{} (queued #{})", ja: "{}（待機 #{}）" },
    /// TuiReloadStat。
    TuiReloadStat = { zh: "/reload：{}（错误 {} 项）\n", en: "/reload: {} ({} errors)\n", ja: "/reload: {}（エラー {} 件）\n" },
    /// TuiForkShort。
    TuiForkShort = { zh: "（/fork {}：消息不足——已按全量复制）\n", en: "(/fork {}: not enough messages — copied in full)\n", ja: "（/fork {}: メッセージ不足 — 全量コピー）\n" },
    /// TuiForkUsage。
    TuiForkUsage = { zh: "（/fork [n]：n=前 n 条消息；缺省全量）\n", en: "(/fork [n]: n = first n messages; default full)\n", ja: "（/fork [n]: n=先頭 n 件のメッセージ; 既定は全量）\n" },
    /// TuiForkNew。
    TuiForkNew = { zh: "{}：新会话 {}（后续对话在此续）\n", en: "{}: new session {} (continue here)\n", ja: "{}: 新セッション {}（この後の対話はここに続く）\n" },
    /// TuiForkFail。
    TuiForkFail = { zh: "fork 失败：{}\n", en: "fork failed: {}\n", ja: "fork 失敗: {}\n" },
    /// TuiForkNoSess。
    TuiForkNoSess = { zh: "（无活动会话——先发一轮对话再 fork）\n", en: "(no active session — send a round first, then fork)\n", ja: "（活動セッションなし — 先に一巡対話してから fork）\n" },
    /// TuiNameUsage。
    TuiNameUsage = { zh: "（/name <新标题>：多词可用）\n", en: "(/name <new title>: multi-word allowed)\n", ja: "（/name <新タイトル>: 複数語可）\n" },
    /// TuiNameOk。
    TuiNameOk = { zh: "已改名：{}\n", en: "Renamed: {}\n", ja: "改名: {}\n" },
    /// TuiNameFail。
    TuiNameFail = { zh: "改名失败：{}\n", en: "rename failed: {}\n", ja: "改名失敗: {}\n" },
    /// TuiNameNoSess。
    TuiNameNoSess = { zh: "（无活动会话——先发一轮对话）\n", en: "(no active session — send a round first)\n", ja: "（活動セッションなし — 先に一巡対話）\n" },
    /// TuiSessionInfo。
    TuiSessionInfo = { zh: "会话 {}\n标题：{}\n状态：{}（消息 {} 条）\n上下文：{}/{} tokens\n", en: "Session {}\ntitle: {}\nstatus: {} ({} messages)\ncontext: {}/{} tokens\n", ja: "セッション {}\nタイトル: {}\n状態: {}（メッセージ {} 件）\nコンテキスト: {}/{} tokens\n" },
    /// TuiSessUnnamed。
    TuiSessUnnamed = { zh: "（未命名）", en: "(untitled)", ja: "（無題）" },
    /// TuiSessReadFail。
    TuiSessReadFail = { zh: "会话读取失败：{}\n", en: "session read failed: {}\n", ja: "セッション読み出し失敗: {}\n" },
    /// TuiHotkeys。
    TuiHotkeys = { zh: "快捷键：Enter 发送 · Esc 取消运行 · Ctrl+C 退出 · 上/下历史翻阅\n                                     Ctrl+J 输入框换行 · \\ 行尾换行续行（shell 风格）· Ctrl+O 折叠/展开工具输出 · Ctrl+T 折叠/展开思考块\n                                     ! 前缀直接执行 shell 命令（如 ! ls，输出不进对话）\n", en: "Hotkeys: Enter send, Esc cancel run, Ctrl+C exit, Up/Down history\n                                     Ctrl+J newline in input, \\ line-continue (shell style), Ctrl+O fold/expand tool output, Ctrl+T fold/expand thinking\n                                     ! prefix runs a shell command directly (e.g. ! ls — output stays out of the chat)\n", ja: "ショートカット: Enter 送信 · Esc 実行取消 · Ctrl+C 終了 · 上下 履歴\n                                     Ctrl+J 入力欄改行 · \\ 行継続（shell 風）· Ctrl+O ツール出力の折りたたみ · Ctrl+T 思考の折りたたみ\n                                     ! 接頭辞でシェルコマンド直接実行（例: ! ls — 出力は対話に入らない）\n" },
    /// TuiChangelog。
    TuiChangelog = { zh: "soxbot {}\n— 本批（M1c-A）：会话族 /fork /clone /name /session /hotkeys /changelog 接线 + 会话连续性\n— 0.2.0：M1b 可靠干活（Run 图 · Artifact · 审批面 · web/fetch · keychain · cancel/背压）\n— 0.1.0：M1a 最小可用闭环\n", en: "soxbot {}\n— This batch (M1c-A): session family /fork /clone /name /session /hotkeys /changelog wiring + session continuity\n— 0.2.0: M1b reliable work (Run graph, Artifact, approval face, web/fetch, keychain, cancel/backpressure)\n— 0.1.0: M1a minimal usable loop\n", ja: "soxbot {}\n— 本バッチ（M1c-A）: セッション系 /fork /clone /name /session /hotkeys /changelog 接続 + セッション連続性\n— 0.2.0: M1b 信頼できる動作（Run グラフ · Artifact · 承認面 · web/fetch · keychain · cancel/背圧）\n— 0.1.0: M1a 最小利用可能ループ\n" },
    /// TuiTreeEmpty。
    TuiTreeEmpty = { zh: "（无节点记录——单飞任务用 /session 看状态）\n", en: "(no node records — use /session for single-flight status)\n", ja: "（ノード記録なし — 単一実行は /session で状態確認）\n" },
    /// TuiTreeGraph。
    TuiTreeGraph = { zh: "节点图（{}）:\n{}\n", en: "Node graph ({}):\n{}\n", ja: "ノードグラフ（{}）:\n{}\n" },
    /// TuiTreeFinal。
    TuiTreeFinal = { zh: "终态：{}\n", en: "final state: {}\n", ja: "終局状態: {}\n" },
    /// TuiJournalFail。
    TuiJournalFail = { zh: "journal 打开失败：{}\n", en: "journal open failed: {}\n", ja: "ジャーナル読み込み失敗: {}\n" },
    /// TuiExportExists。
    TuiExportExists = { zh: "导出拒绝：{} 已存在（不覆写）\n", en: "Export rejected: {} already exists (no overwrite)\n", ja: "エクスポート拒否: {} 既存在（上書きせず）\n" },
    /// TuiExportOk。
    TuiExportOk = { zh: "已导出 {}（{} 字节）\n", en: "Exported {} ({} bytes)\n", ja: "エクスポート完了 {}（{} バイト）\n" },
    /// TuiExportFail。
    TuiExportFail = { zh: "导出失败：{}\n", en: "export failed: {}\n", ja: "エクスポート失敗: {}\n" },
    /// TuiImportUsage。
    TuiImportUsage = { zh: "（/import <路径>：必填）\n", en: "(/import <path>: required)\n", ja: "（/import <パス>: 必須）\n" },
    /// TuiTitleImport（恒 zh（expect 载荷/持久化 title 判例））。
    TuiTitleImport = { zh: "导入会话", en: "Import session", ja: "セッション取込" },
    /// TuiImportOk。
    TuiImportOk = { zh: "已导入 → 会话 {}（后续对话在此续）\n", en: "Imported → session {} (continue here)\n", ja: "インポート → セッション {}（この後の対話はここに続く）\n" },
    /// TuiImportReject。
    TuiImportReject = { zh: "导入拒绝（fail-closed）：{}\n", en: "Import rejected (fail-closed): {}\n", ja: "インポート拒否（fail-closed）: {}\n" },
    /// TuiLockRoleCell（恒 zh（expect 载荷/持久化 title 判例））。
    TuiLockRoleCell = { zh: "角色 cell", en: "role cell", ja: "ロール cell" },
    /// TuiLockSessionCell（恒 zh，同上判例）。
    TuiLockSessionCell = { zh: "会话 cell", en: "session cell", ja: "セッション cell" },
    /// TuiLockModeCell（ADR-043 #186；恒 zh，同上判例）。
    TuiLockModeCell = { zh: "模式 cell", en: "mode cell", ja: "モード cell" },
    /// ADR-033（/spawn 手动面）：无参用法回显。
    TuiSpawnUsage = { zh: "用法：/spawn [role:][--model 模型] goal（role 可省 = 无角色；goal 不能为空；--model 尾缀 = 本派生子代理专用模型）\n", en: "Usage: /spawn [role:][--model MODEL] goal (role optional = none; goal must not be empty; trailing --model = model dedicated to this subagent)\n", ja: "使い方: /spawn [role:][--model モデル] goal（role 省略可 = なし; goal は空不可; --model 末尾 = 本サブエージェント専用モデル）\n" },
    /// ADR-063 B 批次（/spawn --model）：模型旗缺值 fail-loud。
    TuiSpawnModelMissing = { zh: "--model 后缺少模型名——用法：/spawn goal --model provider/model 或短名\n", en: "--model is missing a model name — usage: /spawn goal --model provider/model or a short name\n", ja: "--model の後にモデル名がありません——使い方: /spawn goal --model provider/model または短名\n" },
    /// ADR-063 B 批次（/spawn --model）：派生受理回显的模型段（有 --model 时拼接用）。
    TuiSpawnModel = { zh: "（模型：{}）", en: " (model: {})", ja: "（モデル: {}）" },
    /// ADR-033（/spawn）：派生受理回显（goal 首行摘要 + 角色段）。
    TuiSpawnStart = { zh: "⏵ 派生子代理 [{}]：{}{}\n", en: "⏵ Subagent spawned [{}]: {}{}\n", ja: "⏵ サブエージェント起動 [{}]: {}{}\n" },
    /// ADR-033（/spawn）：角色段（有 role 时拼接用）。
    TuiSpawnRole = { zh: "（角色：{}）", en: " (role: {})", ja: "（ロール: {}）" },
    /// ADR-033（/spawn）：角色未命中 fail-loud（附可用清单，同 /role 口径）。
    TuiSpawnRoleNotFound = { zh: "角色不存在：{}——可用：{}\n", en: "role not found: {} — available: {}\n", ja: "ロールが存在しない: {} — 利用可能: {}\n" },
    /// ADR-033（/spawn）：can_delegate 门控拒绝（fail-closed：sidecar 未放行的角色不可派生）。
    TuiSpawnRoleDenied = { zh: "角色 {} 的 sidecar 未设 can_delegate = true——不可派生（改 roles/<name>.toml 后重试）\n", en: "role {} sidecar has no can_delegate = true — spawning denied (set it in roles/<name>.toml and retry)\n", ja: "ロール {} の sidecar に can_delegate = true が未設定——起動拒否（roles/<name>.toml で設定して再試行）\n" },
    /// ADR-033（/spawn）：已有 /spawn 在跑（fail-loud 不叠加）。
    TuiSpawnBusy = { zh: "已有 /spawn 子代理在运行（Esc 取消后再试；/spawn 不叠加排队）\n", en: "a /spawn subagent is already running (Esc to cancel; /spawn does not queue)\n", ja: "/spawn サブエージェントが実行中です（Esc で取消; /spawn は待行列に追加されません）\n" },
    /// ADR-033（/spawn）：结果交付回显（契约全文 + ok 态）。
    TuiSpawnDone = { zh: "\n⏹ 子代理结束（{}）：\n{}\n", en: "\n⏹ subagent finished ({}):\n{}\n", ja: "\n⏹ サブエージェント終了 ({}):\n{}\n" },
    /// ADR-033（/spawn）：ok=ok / failed 字样。
    TuiSpawnOk = { zh: "成功", en: "ok", ja: "成功しました" },
    TuiSpawnFailed = { zh: "失败", en: "failed", ja: "失敗" },
    // ── ADR-033 D2（B 批次）：/send /wait /subagents ─────────────────────────
    TuiSendUsage = { zh: "用法：/send <handle> <msg>（handle 见 /subagents；msg 不能为空）\n", en: "Usage: /send <handle> <msg> (see /subagents; msg must not be empty)\n", ja: "使い方: /send <handle> <msg>（handle は /subagents 参照; msg は空不可）\n" },
    TuiSendNoHandle = { zh: "子代理不存在：{}\n", en: "subagent not found: {}\n", ja: "サブエージェントが存在しません: {}\n" },
    TuiSendExited = { zh: "子代理 {} 已结束（不可续——重新 /spawn）\n", en: "subagent {} has exited (not resumable — /spawn again)\n", ja: "サブエージェント {} は終了済み（再開不可 — 再度 /spawn）\n" },
    TuiSendSteered = { zh: "⏩ 已插话给 {}（busy——轮边界生效，下一轮注入）\n", en: "⏩ steered {} (busy — takes effect at the next round boundary)\n", ja: "⏩ {} に割り込み送信（busy — 次ラウンド境界で反映）\n" },
    TuiSendNoSession = { zh: "子代理 {} 无可续会话（spawn 未落库或 --no-session）\n", en: "subagent {} has no session to resume (not persisted or --no-session)\n", ja: "サブエージェント {} に再開可能なセッションがありません（未永続化または --no-session）\n" },
    TuiSendResumed = { zh: "⏵ 续跑 {}：{}\n", en: "⏵ resuming {}: {}\n", ja: "⏵ {} を再開: {}\n" },
    TuiWaitNothing = { zh: "没有可等待的子代理（先 /spawn）\n", en: "no subagent to wait for (/spawn first)\n", ja: "待機対象のサブエージェントがありません（先に /spawn）\n" },
    TuiWaitPending = { zh: "⏳ {} 仍在运行——结束时结果会自动回显\n", en: "⏳ {} still running — its result will be echoed when done\n", ja: "⏳ {} は実行中 — 完了時に結果を表示します\n" },
    TuiWaitDone = { zh: "✔ {} 已结束（结果见上方回显）\n", en: "✔ {} finished (result echoed above)\n", ja: "✔ {} は終了（結果は上記の通り）\n" },
    TuiSubagentsEmpty = { zh: "暂无子代理（/spawn 派生）\n", en: "no subagents yet (/spawn to create)\n", ja: "サブエージェントはまだありません（/spawn で起動）\n" },
    TuiSubagentsHead = { zh: "子代理 × {}：\n", en: "subagents × {}:\n", ja: "サブエージェント × {}:\n" },
    TuiSubagentsRow = { zh: "  {}  [{}]  role={}  {}  待插话={}\n", en: "  {}  [{}]  role={}  {}  steered={}\n", ja: "  {}  [{}]  role={}  {}  待挿入={}\n" },
    // ── ADR-033 M4（D4 council）──
    TuiCouncilUsage = { zh: "用法：/council <question>（N 个顾问视角并行评审；需先 /advisor 配置顾问模型）\n", en: "Usage: /council <question> (N advisor perspectives review in parallel; configure an advisor with /advisor first)\n", ja: "使い方: /council <question>（N 個のアドバイザー視点で並行レビュー; 先に /advisor で設定）\n" },
    TuiCouncilBusy = { zh: "已有 /council 在运行（Esc 取消后再试；/council 不叠加排队）\n", en: "a /council is already running (Esc to cancel; /council does not queue)\n", ja: "/council が実行中です（Esc で取消; /council は待行列に追加されません）\n" },
    TuiCouncilStart = { zh: "⏵ 召集 council（{} 成员）：{}\n", en: "⏵ convening council ({} members): {}\n", ja: "⏵ council 召集（{} メンバー）: {}\n" },
    TuiCouncilDone = { zh: "\n⏹ council 评审完成：\n", en: "\n⏹ council review finished:\n", ja: "\n⏹ council レビュー完了:\n" },
    TuiCouncilFailed = { zh: "\n⏹ council 失败：\n", en: "\n⏹ council failed:\n", ja: "\n⏹ council 失敗:\n" },
    // ── ADR-033 M4（D4 rolling fanout）──
    TuiChainUsage = { zh: "用法：/chain <goal1> -> <goal2> -> ...（rolling 接力链：同一子代理逐棒续跑，前棒完成触发后棒；'->' 分隔至少两棒）\n", en: "Usage: /chain <goal1> -> <goal2> -> ... (rolling relay: one subagent resumes step by step; each step starts when the previous finishes; separate at least two steps with '->')\n", ja: "使い方: /chain <goal1> -> <goal2> -> ...（rolling リレー: 同一サブエージェントが段階的に継続実行、前段完了で次段開始; '->' で最低 2 段に分割）\n" },
    TuiChainBusy = { zh: "已有 /chain 或 /spawn 在运行（Esc 取消后再试；不叠加排队）\n", en: "a /chain or /spawn is already running (Esc to cancel; does not queue)\n", ja: "/chain または /spawn が実行中です（Esc で取消; 待行列に追加されません）\n" },
    TuiChainCap = { zh: "链棒数超上限：{} > {}（delegate.chainMaxSteps；可调配置后重试）\n", en: "chain step count over the cap: {} > {} (delegate.chainMaxSteps; adjust the config and retry)\n", ja: "チェーン段数が上限超過: {} > {}（delegate.chainMaxSteps; 設定調整後に再試行）\n" },
    TuiChainStart = { zh: "⏵ rolling 接力启动（{} 棒，handle={}）：{}\n", en: "⏵ rolling relay started ({} steps, handle={}): {}\n", ja: "⏵ rolling リレー開始（{} 段、handle={}）: {}\n" },
    TuiChainStepDone = { zh: "[链 {}/{}] {}\n", en: "[chain {}/{}] {}\n", ja: "[チェーン {}/{}] {}\n" },
    TuiChainDone = { zh: "\n⏹ rolling 接力完成（{} 棒执行、{} 失败跳过）：{}\n", en: "\n⏹ rolling relay finished ({} steps ran, {} failed and skipped): {}\n", ja: "\n⏹ rolling リレー完了（{} 段実行、{} 失敗スキップ）: {}\n" },
    TuiChainCancel = { zh: "\n⏹ rolling 接力已取消（整链终止，剩余棒丢弃）\n", en: "\n⏹ rolling relay cancelled (whole chain terminated, remaining steps dropped)\n", ja: "\n⏹ rolling リレーがキャンセルされました（チェーン全体終了、残段破棄）\n" },
    // ── ADR-033 M3（D3 发现面 / 传送）──
    TuiPeersEmpty = { zh: "本机暂无其他活跃 soxbot 会话\n", en: "No other active soxbot sessions on this machine\n", ja: "このマシンに他のアクティブな soxbot セッションはありません\n" },
    TuiPeersHead = { zh: "活跃会话（{}）：\n", en: "Active sessions ({}):\n", ja: "アクティブセッション（{}）：\n" },
    TuiPeersRow = { zh: "  会话 {}  {}\n", en: "  session {}  {}\n", ja: "  セッション {}  {}\n" },
    TuiTellNoIntercom = { zh: "intercom 未启用（serve 未启动或 --no-intercom），/tell 不可用\n", en: "intercom not enabled (serve not started or --no-intercom); /tell unavailable\n", ja: "intercom が無効（serve 未起動または --no-intercom）、/tell は利用できません\n" },
    TuiTellUsage = { zh: "用法：/tell <session-id> <msg>\n", en: "Usage: /tell <session-id> <msg>\n", ja: "使い方：/tell <session-id> <msg>\n" },
    TuiTellNoPeer = { zh: "无此会话或条目已失效：{}\n", en: "No such session or entry is stale: {}\n", ja: "そのようなセッションがないか、エントリが無効です：{}\n" },
    TuiTellQueued = { zh: "已送达 {}（action={} steer={} follow_up={}）\n", en: "Delivered to {} (action={} steer={} follow_up={})\n", ja: "{} に届きました（action={} steer={} follow_up={}）\n" },
    TuiTellRejected = { zh: "{} 拒绝（code={}）：{}\n", en: "{} rejected (code={}): {}\n", ja: "{} に拒否されました（code={}）：{}\n" },
    TuiTellUnreachable = { zh: "无法连接 {}：{}\n", en: "Cannot reach {}: {}\n", ja: "{} に接続できません：{}\n" },
    // ── ADR-033 M3 slice 2（跨进程 ask / handover）──
    TuiAskUsage = { zh: "用法：/ask <session-id> <question>\n", en: "Usage: /ask <session-id> <question>\n", ja: "使い方：/ask <session-id> <question>\n" },
    TuiAskBusy = { zh: "已有 /ask 或 /handover 在运行（Esc 取消后再试；不叠加排队）\n", en: "an /ask or /handover is already running (Esc to cancel; does not queue)\n", ja: "/ask または /handover が実行中です（Esc で取消; 待行列に追加されません）\n" },
    TuiAskStart = { zh: "⏵ 向 {} 发起单轮咨询：{}\n", en: "⏵ asking {} (single round): {}\n", ja: "⏵ {} に単発相談：{}\n" },
    TuiAskDone = { zh: "\n⏹ {} 答复：\n{}\n", en: "\n⏹ {} answered:\n{}\n", ja: "\n⏹ {} の回答：\n{}\n" },
    TuiAskFailed = { zh: "\n⏹ {} 咨询失败：{}\n", en: "\n⏹ ask to {} failed: {}\n", ja: "\n⏹ {} への相談が失敗：{}\n" },
    TuiAskRejected = { zh: "\n⏹ {} 拒绝（code={}）：{}\n", en: "\n⏹ {} rejected (code={}): {}\n", ja: "\n⏹ {} に拒否されました（code={}）：{}\n" },
    TuiAskUnreachable = { zh: "\n⏹ 无法连接 {}：{}\n", en: "\n⏹ cannot reach {}: {}\n", ja: "\n⏹ {} に接続できません：{}\n" },
    TuiWaitNoIntercom = { zh: "intercom 未启用，跨进程 /wait 不可用\n", en: "intercom not enabled; cross-process /wait unavailable\n", ja: "intercom が無効、プロセス間 /wait は利用できません\n" },
    TuiWaitPeerDead = { zh: "对端进程已退出（{}）——无可等待的运行\n", en: "peer process has exited ({}) — nothing to wait for\n", ja: "ピアプロセスが終了しました（{}）— 待機対象がありません\n" },
    TuiWaitPeerStart = { zh: "⏳ 等待 {} 的运行结束（每 {}ms 轮询，Esc 取消）\n", en: "⏳ waiting for {}'s run (polling every {}ms, Esc to cancel)\n", ja: "⏳ {} の実行を待機中（{}ms ごとにポーリング、Esc で取消）\n" },
    TuiWaitPeerDone = { zh: "\n⏹ {} 运行结束（{}）：\n{}\n", en: "\n⏹ {} finished ({}):\n{}\n", ja: "\n⏹ {} の実行が終了（{}）：\n{}\n" },
    TuiWaitPeerNoRun = { zh: "\n⏹ {} 无可等待的运行（对端从未起 run）\n", en: "\n⏹ {} has no run to wait for (peer never started one)\n", ja: "\n⏹ {} に待機対象の実行がありません（ピアは実行を開始していません）\n" },
    TuiWaitPeerTimeout = { zh: "\n⏹ 等待 {} 超时（对端仍在运行；稍后可再次 /wait）\n", en: "\n⏹ wait on {} timed out (peer still running; /wait again later)\n", ja: "\n⏹ {} の待機がタイムアウトしました（ピアは実行中；後で再度 /wait を）\n" },
    TuiWaitPeerFailed = { zh: "\n⏹ 等待 {} 失败：{}\n", en: "\n⏹ wait on {} failed: {}\n", ja: "\n⏹ {} の待機に失敗：{}\n" },
    TuiHandoverUsage = { zh: "用法：/handover <session-id>\n", en: "Usage: /handover <session-id>\n", ja: "使い方：/handover <session-id>\n" },
    TuiHandoverNoIntercom = { zh: "intercom 未启用，/handover 不可用\n", en: "intercom not enabled; /handover unavailable\n", ja: "intercom が無効、/handover は利用できません\n" },
    TuiHandoverNoPeer = { zh: "无此会话或条目已失效：{}\n", en: "No such session or entry is stale: {}\n", ja: "そのようなセッションがないか、エントリが無効です：{}\n" },
    TuiHandoverConfirm = { zh: "移交是破坏性操作：本会话将挂起（/resume 可续），对端 {} 将承接任务继续执行。输入 /handover {} confirm 确认。\n", en: "Handover is destructive: this session will be suspended (/resume to continue); peer {} will take over and continue. Enter /handover {} confirm to proceed.\n", ja: "ハンドオーバーは破壊的操作です：このセッションは中断され（/resume で再開可）、ピア {} がタスクを引き継ぎます。/handover {} confirm と入力して確定してください。\n" },
    TuiHandoverStart = { zh: "⏵ 向 {} 移交任务（journal 尾部 {} 条 + 摘要）\n", en: "⏵ handing over to {} (journal tail {} entries + summary)\n", ja: "⏵ {} にタスクを引き継ぎ（journal 末尾 {} 件 + サマリー）\n" },
    TuiHandoverDone = { zh: "\n⏹ {} 已承接（新会话 {}）：{}\n本会话已挂起——/resume 可续。\n", en: "\n⏹ {} took over (new session {}): {}\nThis session is suspended — /resume to continue.\n", ja: "\n⏹ {} が引き継ぎました（新セッション {}）：{}\nこのセッションは中断中——/resume で再開できます。\n" },
    TuiHandoverFailed = { zh: "\n⏹ 移交失败（{}）：{}\n本会话未受影响，可重试。\n", en: "\n⏹ handover failed ({}): {}\nThis session is unaffected; you may retry.\n", ja: "\n⏹ ハンドオーバー失敗（{}）：{}\nこのセッションは影響を受けません。再試行できます。\n" },
    TuiSpawnConcCap = { zh: "已达并发上限（delegate.maxConcurrent = {}）——等现有子代理结束再试\n", en: "concurrency cap reached (delegate.maxConcurrent = {}) — wait for existing subagents\n", ja: "同時実行上限に達しました（delegate.maxConcurrent = {}）— 既存の終了を待ってください\n" },
    /// TuiRoleView。
    TuiRoleView = { zh: "当前角色：{}\n可用：{}\n（/role <name> 切换；/role off 关闭）\n", en: "Current role: {}\navailable: {}\n(/role <name> switch; /role off disable)\n", ja: "現在のロール: {}\n利用可能: {}\n（/role <name> 切替; /role off 停止）\n" },
    /// TuiRoleOff。
    TuiRoleOff = { zh: "已关闭角色（回 base prompt）\n", en: "Role disabled (back to base prompt)\n", ja: "ロール停止（base prompt へ）\n" },
    /// TuiRoleSet。
    TuiRoleSet = { zh: "已切换角色：{}（下一轮生效）\n", en: "Role switched: {} (effective next turn)\n", ja: "ロール切替: {}（次ターンから有効）\n" },
    /// **ADR-043 #186**：会话模式切换回显（prev → next；下一回合生效）。
    TuiModeSet = { zh: "会话模式：{} → {}（下一回合生效）\n", en: "Session mode: {} → {} (effective next turn)\n", ja: "セッションモード: {} → {}（次ターンから有効）\n" },
    /// **ADR-043 #186**：未知模式参数（fail-loud；合法值：plan / off）。
    TuiModeUnknown = { zh: "未知模式「{}」（合法值：plan / off）\n", en: "Unknown mode \"{}\" (valid: plan / off)\n", ja: "不明なモード「{}」（有効値: plan / off）\n" },
    /// **ADR-043 #186**：journal 落盘失败（fail-loud；cell 已回滚）。
    TuiModePersistFailed = { zh: "模式落盘失败（已回滚）：{}\n", en: "Mode persist failed (rolled back): {}\n", ja: "モード保存失敗（ロールバック済み）: {}\n" },
    /// TuiLoginUsage。
    TuiLoginUsage = { zh: "用法：/login <account> <key>\n", en: "Usage: /login <account> <key>\n", ja: "使い方: /login <account> <key>\n" },
    /// TuiNoKeychain。
    TuiNoKeychain = { zh: "（本机无 keychain 集成——凭据请走 ENV 变量）\n", en: "(no keychain integration on this machine — use ENV variables for credentials)\n", ja: "（本機にキーチェーン統合なし — 認証情報は ENV 変数経由）\n" },
    /// TuiLogoutUsage。
    TuiLogoutUsage = { zh: "用法：/logout <account>\n", en: "Usage: /logout <account>\n", ja: "使い方: /logout <account>\n" },
    /// TuiAdvisorTok。
    TuiAdvisorTok = { zh: "顾问 token：in {} · out {}（单列，未混主模型）\n", en: "advisor tokens: in {}, out {} (separate column, not merged into the main model)\n", ja: "アドバイザー token: in {} · out {}（単独列、主モデルに非統合）\n" },
    /// TuiCancelUsage。
    TuiCancelUsage = { zh: "（/cancel {}：TUI 单飞——取消当前运行）\n", en: "(/cancel {}: TUI single-flight — cancels the current run)\n", ja: "（/cancel {}: TUI 単一実行 — 現在の実行を取消）\n" },
    /// **S4**：`/cancel <handle>`——已向该子代理请求取消（协作式，下一个轮次检查点生效）。
    TuiCancelSubagentReq = { zh: "已请求取消子代理 {}（协作式：下一个轮次检查点生效）\n", en: "Cancel requested for subagent {} (cooperative: takes effect at its next turn boundary)\n", ja: "サブエージェント {} の取消を要求しました（協調式：次のターン境界で有効）\n" },
    /// **S4**：`/cancel <handle>`——该 handle 无运行中的子代理（Idle/Finished/未知）。
    TuiCancelSubagentIdle = { zh: "（子代理 {} 当前不在运行，无法取消）\n", en: "(subagent {} is not running and cannot be cancelled)\n", ja: "（サブエージェント {} は実行中ではないため取消できません）\n" },
    /// TuiNoRun。
    TuiNoRun = { zh: "（无运行中任务）\n", en: "(no running task)\n", ja: "（実行中タスクなし）\n" },
    /// TuiOuterGuard。
    TuiOuterGuard = { zh: "（/{} 应由外层处理——防御臂）\n", en: "(/{} should be handled by the outer layer — defensive arm)\n", ja: "（/{} は外層で処理 — 防御臂）\n" },
    /// TuiTitleNewSess（恒 zh（expect 载荷/持久化 title 判例））。
    TuiTitleNewSess = { zh: "新会话", en: "New session", ja: "新セッション" },
    /// **启动 banner 的提示行**（业主需求 2026-12）：进 TUI 时随 logo/版本一起显示。
    /// 纯 ASCII（避免依赖终端宽字符对齐）；不带换行（banner 自己拼行）。
    TuiBannerHint = { zh: "/help 看命令 · Esc 随时退出 · 直接打字开始", en: "/help for commands, Esc to quit, just type to start", ja: "/help でコマンド一覧 · Esc で終了 · そのまま入力で開始" },
    /// TuiNewSessOk。
    TuiNewSessOk = { zh: "新会话 {}（后续对话在此续）\n", en: "New session {} (continue here)\n", ja: "新セッション {}（この後の対話はここに続く）\n" },
    /// TuiCreateFail。
    TuiCreateFail = { zh: "✘ 创建失败：{}\n", en: "✘ Creation failed: {}\n", ja: "✘ 作成失敗: {}\n" },
    /// TuiResumeEmpty。
    TuiResumeEmpty = { zh: "（本工作区暂无会话；机器上共 {} 个 —— Tab 切「全部工作区」）\n", en: "(no sessions in this workspace; {} on machine — Tab for \"All workspaces\")\n", ja: "（本ワークスペースにセッションなし; 機械上 {} 件 — Tab で「全ワークスペース」へ）\n" },
    /// TuiResumeList。
    TuiResumeList = { zh: "ⓘ 会话列表：{}（{} 个）\n", en: "ⓘ Sessions: {} ({})\n", ja: "ⓘ セッション一覧: {}（{} 件）\n" },
    /// TuiCompactInProg。
    TuiCompactInProg = { zh: "⏸ 正在压缩中——请等待当前压缩完成\n", en: "⏸ Compact in progress — wait for it to finish\n", ja: "⏸ 圧縮中 — 現在の圧縮の完了を待ってください\n" },
    /// TuiCompactStart。
    TuiCompactStart = { zh: "⏳ 正在压缩上下文…（后台执行，输入不阻塞）\n", en: "⏳ Compacting context… (runs in background, input not blocked)\n", ja: "⏳ コンテキスト圧縮中…（バックグラウンド実行、入力は遮断しません）\n" },
    /// TuiCopyOk。
    TuiCopyOk = { zh: "✔ 已复制末条回复（{} 字符）\n", en: "✔ Copied last reply ({} chars)\n", ja: "✔ 直近応答をコピー（{} 文字）\n" },
    /// TuiCopyNone。
    TuiCopyNone = { zh: "（会话中无助手回复可复制）\n", en: "(no assistant reply in session to copy)\n", ja: "（コピー可能な応答なし）\n" },
    /// TuiMsgReadFail。
    TuiMsgReadFail = { zh: "✘ 消息读取失败：{}\n", en: "✘ message read failed: {}\n", ja: "✘ メッセージ読み出し失敗: {}\n" },
    /// TuiSkillOne。
    TuiSkillOne = { zh: "ⓘ 技能：{}（{}）\n", en: "ⓘ Skill: {} ({})\n", ja: "ⓘ スキル: {}（{}）\n" },
    /// TuiRunPreFail。
    TuiRunPreFail = { zh: "Run 前置失败：{}", en: "Run precondition failed: {}", ja: "Run 前提失敗: {}" },
    /// TuiCmdHelp。
    TuiCmdHelp = { zh: "可用命令：{}", en: "Available commands: {}", ja: "利用可能コマンド: {}" },
    /// 未知命令（含空命令名 `/`、`/skill:`）——fail-loud 回显命令清单（业主实测 2026-10-29）。
    TuiUnknownCmd = { zh: "✘ 无此命令——可用命令：{}", en: "✘ no such command — available: {}", ja: "✘ そのようなコマンドはない — 利用可能: {}" },
    TuiAttachOk = { zh: "已连接 daemon（监看中）——事件流渲染入转录（/detach 脱离）", en: "daemon connected (watching) — event stream rendered into transcript (/detach to leave)", ja: "daemon に接続（監視中）— イベントストリームをトランスクリプトに描画（/detach で離脱）" },
    TuiAttachBusy = { zh: "✘ 已在监看态——先 /detach 再重连", en: "✘ already watching — /detach before re-attaching", ja: "✘ 既に監視中 — 再接続前に /detach" },
    TuiDetachOk = { zh: "✓ 已脱离监看，回本地视图（本地会话状态未变）", en: "✓ detached — back to local view (local session untouched)", ja: "✓ 監視を離脱 — ローカルビューに復帰（ローカルセッションは不変）" },
    TuiAttachLost = { zh: "✘ daemon 连接断开（{}）——已回本地视图，可 /attach 重连", en: "✘ daemon connection lost ({}) — back to local view, /attach to reconnect", ja: "✘ daemon 接続断（{}）— ローカルビューに復帰、/attach で再接続可" },
    TuiAttachApproval = { zh: "? [{}] {} —— y 放行 / a 本次放行 / n 拒绝", en: "? [{}] {} — y allow / a allow once / n deny", ja: "? [{}] {} — y 許可 / a 今回許可 / n 拒否" },
    TuiDetachNoSession = { zh: "✘ 无监看会话可脱离——先用 /attach 连接 daemon", en: "✘ no watch session to detach — /attach to the daemon first", ja: "✘ 切り離す監視セッションがない — 先に /attach で daemon に接続" },
    /// TuiAttachLine。
    TuiAttachLine = { zh: "ⓘ 附件：{}\n", en: "ⓘ attachment: {}\n", ja: "ⓘ 添付: {}\n" },
    /// TuiParseFail。
    TuiParseFail = { zh: "输入解析失败：{}\n", en: "input parse failed: {}\n", ja: "入力解析失敗: {}\n" },
    /// TuiApprovalAlways。
    ///
    /// **#221 收口（业主裁决 8B/11B）**：文案须如实反映 Lane C 例外——难逆操作
    /// （`push --force` / 删远端引用 / `rm -rf` 出工作区 / 管道进 shell / 改凭据 /
    /// kill 他进程）的确认**不受**本置位影响，仍逐条弹、按该命令记忆。
    TuiApprovalAlways = { zh: "审批：本会话后续 bash / 网络外发不再提问；难逆操作（Lane C）仍逐条确认、按命令记住（退出重开恢复提问）", en: "Approval: further bash / network in this session will not prompt; hard-to-reverse operations (Lane C) still prompt one by one and are remembered per command (prompting restored after restart)", ja: "承認: 本セッション以降の bash / ネットワーク外信は問合せなし。不可逆操作（Lane C）は引き続き一件ずつ確認し、コマンドごとに記憶（再起動で復帰）" },
    /// TuiTermWriteFail。
    TuiTermWriteFail = { zh: "终端写入失败：{}", en: "terminal write failed: {}", ja: "端末書き出し失敗: {}" },
    /// TuiGoalUnnamed。
    TuiGoalUnnamed = { zh: "<未命名>", en: "<untitled>", ja: "<無題>" },
    /// TuiTransSkipN。
    TuiTransSkipN = { zh: "… 前 {} 行未打印（完整转写见 {}）", en: "… first {} lines not printed (full transcript at {})", ja: "… 先頭 {} 行未出力（完全な転記: {}）" },
    TuiLogsNoDir = { zh: "（日志目录不存在：{}——未产生运行日志）\n", en: "(log dir not found: {} — no run logs yet)\n", ja: "（ログディレクトリなし: {} — 実行ログはまだありません）\n" },
    TuiLogsNoConstraints = { zh: "（学习边约束库不存在——尚无蒸馏约束）\n", en: "(constraint store not found — no learned constraints yet)\n", ja: "（制約ストアなし — 学習済み制約はまだありません）\n" },
    TuiLogsConstraints = { zh: "学习边约束（{} 条生效；lc-<id> [hits/misses] 命中史）：\n", en: "Learned constraints ({} active; lc-<id> [hits/misses] history):\n", ja: "学習制約（{} 件有効; lc-<id> [hits/misses] 履歴）:\n" },
    /// 看板 / task 错误面（agent-autonomy-loop S1）。
    TaskParseFail = { zh: "task 文件 {} 解析失败：{}", en: "failed to parse task file {}: {}", ja: "task ファイル {} の解析に失敗: {}" },
    TaskBadType = { zh: "type「{}」不在词表 [feature|bug|chore|spike] 内", en: "type \"{}\" not in [feature|bug|chore|spike]", ja: "type「{}」は語彙外です" },
    TaskBadStatus = { zh: "status「{}」不在词表 [backlog|todo|doing|blocked|review|done] 内", en: "status \"{}\" not in [backlog|todo|doing|blocked|review|done]", ja: "status「{}」は語彙外です" },
    TaskParentNotFound = { zh: "parent「{}」不存在", en: "parent \"{}\" does not exist", ja: "parent「{}」が存在しません" },
    TaskBlocksRefNotFound = { zh: "blocks 引用的 task「{}」不存在", en: "blocks references missing task \"{}\"", ja: "blocks が存在しない task「{}」を参照しています" },
    TaskAcceptanceMissing = { zh: "task {} 无 acceptance，不许进 todo", en: "task {} has no acceptance; cannot move to todo", ja: "task {} に acceptance がないため todo に進めません" },
    TaskIndexCorrupt = { zh: "task 计数器文件 {} 已损坏", en: "task counter file {} is corrupt", ja: "task カウンタファイル {} が破損しています" },
    TaskNotFound = { zh: "task {} 不存在", en: "task {} does not exist", ja: "task {} は存在しません" },
    TaskIoFail = { zh: "task 文件 {} 读写失败：{}", en: "task file {} I/O failed: {}", ja: "task ファイル {} の入出力に失敗: {}" },
    TaskBoardHeader = { zh: "看板（{} 个 task；{}）\n", en: "Board ({} tasks; {})\n", ja: "看板（{} 件の task; {}）\n" },
    TaskBoardRow = { zh: "  {}\n", en: "  {}\n", ja: "  {}\n" },
    TaskBoardEmpty = { zh: "看板为空（{}）。用 /task new <标题> 创建第一个 task。\n", en: "Board is empty ({}). Use /task new <title> to create the first task.\n", ja: "看板は空です（{}）。/task new <title> で最初の task を作成してください。\n" },
    TaskCreated = { zh: "已创建 task {}\n", en: "Created task {}\n", ja: "task {} を作成しました\n" },
    TaskStatusSet = { zh: "task {} 状态 {} → {}\n", en: "task {} status {} → {}\n", ja: "task {} の状態 {} → {}\n" },
    /// 看板 / task 命令面（S1 增量：`/task new|status`）。
    TaskCmdUsage = { zh: "用法：/task new <标题> [--type feature|bug|chore|spike] [--parent T-0001] [--acceptance a, b]\n      /task status <id> <status>\n      /task anchor <id> | unanchor <id> | handoff | resume\n      /task list\n", en: "Usage: /task new <title> [--type feature|bug|chore|spike] [--parent T-0001] [--acceptance a, b]\n      /task status <id> <status>\n      /task anchor <id> | unanchor <id> | handoff | resume\n      /task list\n", ja: "使い方：/task new <title> [--type feature|bug|chore|spike] [--parent T-0001] [--acceptance a, b]\n      /task status <id> <status>\n      /task anchor <id> | unanchor <id> | handoff | resume\n      /task list\n" },
    TaskCmdBad = { zh: "命令参数无效：{}。请核对：/task\n", en: "Invalid command arguments: {}. Check: /task\n", ja: "コマンド引数が無効です：{}。確認：/task\n" },
    TaskCmdBadId = { zh: "task id「{}」格式无效（应为 T-0001 形状）\n", en: "task id \"{}\" is malformed (expected T-0001)\n", ja: "task id「{}」の形式が無効です（T-0001 形）\n" },
    /// 看板 / task 锚定与交接（agent-autonomy-loop S2）。
    TaskAnchorBadSession = { zh: "会话 id「{}」无效（锚定需要非空会话 id）\n", en: "session id \"{}\" is invalid (anchoring needs a non-empty session id)\n", ja: "セッション id「{}」が無効です（アンカーには空でない id が必要です）\n" },
    TaskAnchorDoneTask = { zh: "task {} 已 done，不能再锚定\n", en: "task {} is done and can not be anchored\n", ja: "task {} は done のためアンカーできません\n" },
    TaskAnchorSessionBusy = { zh: "本会话已锚定 task {}（一个会话只能锚定一个 task；先 /task unanchor {}）\n", en: "this session already anchors task {} (one task per session; run /task unanchor {} first)\n", ja: "このセッションは既に task {} をアンカーしています（1 セッション 1 task；先に /task unanchor {}）\n" },
    TaskAnchorBusy = { zh: "task {} 已被会话 {} 锚定（一个 task 只能被一个会话锚定）\n", en: "task {} is already anchored by session {} (one session per task)\n", ja: "task {} はセッション {} にアンカーされています（1 task 1 セッション）\n" },
    TaskAnchored = { zh: "已锚定 task {}（会话 {}）\n", en: "Anchored task {} (session {})\n", ja: "task {} をアンカーしました（セッション {}）\n" },
    TaskUnanchored = { zh: "已解除 task {} 的锚定\n", en: "Unanchored task {}\n", ja: "task {} のアンカーを解除しました\n" },
    TaskNoAnchor = { zh: "本会话未锚定任何 task\n", en: "this session anchors no task\n", ja: "このセッションはどの task もアンカーしていません\n" },
    TaskAnchorNone = { zh: "task {} 未被锚定\n", en: "task {} is not anchored\n", ja: "task {} はアンカーされていません\n" },
    TaskHandoffStart = { zh: "正在生成 task {} 的交接摘要…\n", en: "Generating handoff summary for task {}…\n", ja: "task {} の引き継ぎ要約を生成しています…\n" },
    TaskHandoffWritten = { zh: "交接摘要已写入 task {}（{} 字）\n", en: "Handoff summary written to task {} ({} chars)\n", ja: "引き継ぎ要約を task {} に書き込みました（{} 文字）\n" },
    /// `/goal` `/loop` 引擎（agent-autonomy-loop S6）。
    LoopGoalUsage = { zh: "用法：/goal <task-id...> [--iters N]\n", en: "Usage: /goal <task-id...> [--iters N]\n", ja: "使い方：/goal <task-id...> [--iters N]\n" },
    LoopGoalSet = { zh: "已锚定 goal：{} 个 task（上限 {} 次迭代）。用 /loop 运转。\n", en: "Goal anchored: {} tasks (max {} iterations). Run /loop to iterate.\n", ja: "goal を設定しました：{} 件の task（最大 {} 反復）。/loop で実行します。\n" },
    LoopNoGoal = { zh: "本会话未锚定 goal。先用 /goal <task-id...> 设定。\n", en: "this session anchors no goal. Set one with /goal <task-id...> first.\n", ja: "このセッションは goal を設定していません。先に /goal <task-id...> を実行してください。\n" },
    LoopContinue = { zh: "[loop] 下一步：task {}（已用 {}/{} 次迭代）\n", en: "[loop] next: task {} ({}/{} iterations used)\n", ja: "[loop] 次へ：task {}（{}/{} 反復使用）\n" },
    LoopAllDone = { zh: "[loop] goal 内全部 task 已 done，停止。\n", en: "[loop] all tasks in the goal are done; stopping.\n", ja: "[loop] goal 内の全 task が完了したため停止します。\n" },
    LoopBudgetExhausted = { zh: "[loop] 预算耗尽（{}），停止。\n", en: "[loop] budget exhausted ({}); stopping.\n", ja: "[loop] 予算を使い切りました（{}）。停止します。\n" },
    TaskHandoffFail = { zh: "交接摘要生成失败（task {} 未更新）：{}\n", en: "Handoff summary failed (task {} not updated): {}\n", ja: "引き継ぎ要約の生成に失敗（task {} は未更新）: {}\n" },
    TaskHandoffMalformed = { zh: "模型输出的交接摘要缺少段落：{}（要求四段：Anchored / Done / Remaining / Next）\n", en: "handoff summary is missing sections: {} (four required: Anchored / Done / Remaining / Next)\n", ja: "引き継ぎ要約にセクションがありません: {}（必須 4 セクション: Anchored / Done / Remaining / Next）\n" },
    TaskHandoffNoSession = { zh: "生成交接摘要需要活跃会话（无会话 id 无法生成）\n", en: "generating a handoff summary needs an active session (no session id)\n", ja: "引き継ぎ要約の生成にはアクティブなセッションが必要です（セッション id がありません）\n" },
    TaskResumeHeader = { zh: "接续 task {}（锚定会话 {}）\n", en: "Resuming task {} (anchored by session {})\n", ja: "task {} を再開します（アンカーセッション {}）\n" },
    TaskResumeBodyHead = { zh: "最近交接摘要：\n", en: "Latest handoff summary:\n", ja: "最新の引き継ぎ要約:\n" },
    TaskResumeNoBody = { zh: "（task {} 尚无交接摘要）\n", en: "(task {} has no handoff summary yet)\n", ja: "（task {} には引き継ぎ要約がまだありません）\n" },
    TaskResumeNone = { zh: "看板上没有被锚定的 task（无可接续项）\n", en: "no anchored task on the board (nothing to resume)\n", ja: "看板にアンカーされた task がありません（再開対象なし）\n" },
    /// 退出强制交接（S2，plan Q11=A：宽松 + 强制交接）。
    TaskExitHandoffStart = { zh: "退出前：正在为锚定的 task {} 生成交接摘要…\n", en: "Before exit: generating the handoff summary for anchored task {}…\n", ja: "終了前：アンカーされた task {} の引き継ぎ要約を生成しています…\n" },
    TaskExitHandoffFail = { zh: "交接摘要生成失败（task {} 未更新）：{}\nEnter 重试 / Esc 放弃摘要并退出（task 留在看板，下次可用 /task handoff 补写）\n", en: "handoff summary failed (task {} not updated): {}\nEnter to retry / Esc to exit without a summary (the task stays on the board; run /task handoff next time)\n", ja: "引き継ぎ要約の生成に失敗（task {} は未更新）: {}\nEnter で再試行 / Esc で要約なしで終了（task は看板に残り、次回 /task handoff で書けます）\n" },
    TaskExitHandoffNone = { zh: "已放弃退出交接：task {} 未更新（下次会话请先 /task handoff）\n", en: "exit handoff skipped: task {} not updated (run /task handoff first next session)\n", ja: "終了時の引き継ぎを省略：task {} は未更新（次のセッションで先に /task handoff を実行してください）\n" },
    /// **S5（#bg-governance）**：后台任务输出 viewer 文案。
    BgViewerTitle = { zh: "后台任务 {} 输出（{}/{} 页）", en: "background task {} output (page {}/{})", ja: "バックグラウンドタスク {} の出力（{}/{} ページ）" },
    BgViewerHint = { zh: "↑↓/PgUp/PgDn 滚动 · / 搜索 · Esc 关闭", en: "Up/Down/PgUp/PgDn scroll - / search - Esc close", ja: "↑↓/PgUp/PgDn スクロール - / 検索 - Esc 閉じる" },
    BgViewerNoFile = { zh: "找不到任务 {} 的输出文件：{}", en: "no output file for task {}: {}", ja: "タスク {} の出力ファイルが見つかりません: {}" },
    BgViewerEmpty = { zh: "（任务 {} 暂无输出）", en: "(no output yet for task {})", ja: "（タスク {} の出力はまだありません）" },
    BgViewerListHead = { zh: "后台任务（用 /bg <task_id> 看输出）：", en: "background tasks (use /bg <task_id> to view output):", ja: "バックグラウンドタスク（/bg <task_id> で出力を表示）:" },
    BgViewerListEmpty = { zh: "当前没有后台任务。", en: "no background tasks right now.", ja: "現在バックグラウンドタスクはありません。" },
    BgViewerSearchHead = { zh: "搜索：{}", en: "search: {}", ja: "検索: {}" },
    BgViewerSearchNoMatch = { zh: "未找到：{}", en: "no match: {}", ja: "見つかりません: {}" },
    BgViewerSearchHit = { zh: "命中：{}（页 {}）", en: "match: {} (page {})", ja: "一致: {}（ページ {}）" },
    /// 交接摘要 prompt（模型面；三面同形是设计——prompt 只有英文一份，见 i18n/mod.rs 头注）。
    TaskHandoffPrompt = { zh: "You write handoff summaries for a coding-agent task board.\nWrite a handoff summary for the task below so that a fresh session with no memory of this one can continue it.\n\nUse exactly these four markdown headings, in this order, each followed by bullet points:\n## Anchored\n## Done\n## Remaining\n## Next\n\n- Anchored: the task id and title (copy them exactly).\n- Done: what was completed for this task, with concrete evidence (file paths, commands, commit hashes, gate results) taken from the material.\n- Remaining: what is still open, derived from the task metadata and the material; write `None` if nothing is open.\n- Next: the single most useful next action, as one bullet.\n- Use only facts present in the material; do not invent progress. Keep every identifier verbatim.\n- Write the bullets in the language of the material. Output the summary only: no preamble, no closing remarks.\n\n[task metadata begins]\n{}\n[task metadata ends]\n\n[session material begins]\n{}\n[session material ends]", en: "You write handoff summaries for a coding-agent task board.\nWrite a handoff summary for the task below so that a fresh session with no memory of this one can continue it.\n\nUse exactly these four markdown headings, in this order, each followed by bullet points:\n## Anchored\n## Done\n## Remaining\n## Next\n\n- Anchored: the task id and title (copy them exactly).\n- Done: what was completed for this task, with concrete evidence (file paths, commands, commit hashes, gate results) taken from the material.\n- Remaining: what is still open, derived from the task metadata and the material; write `None` if nothing is open.\n- Next: the single most useful next action, as one bullet.\n- Use only facts present in the material; do not invent progress. Keep every identifier verbatim.\n- Write the bullets in the language of the material. Output the summary only: no preamble, no closing remarks.\n\n[task metadata begins]\n{}\n[task metadata ends]\n\n[session material begins]\n{}\n[session material ends]", ja: "You write handoff summaries for a coding-agent task board.\nWrite a handoff summary for the task below so that a fresh session with no memory of this one can continue it.\n\nUse exactly these four markdown headings, in this order, each followed by bullet points:\n## Anchored\n## Done\n## Remaining\n## Next\n\n- Anchored: the task id and title (copy them exactly).\n- Done: what was completed for this task, with concrete evidence (file paths, commands, commit hashes, gate results) taken from the material.\n- Remaining: what is still open, derived from the task metadata and the material; write `None` if nothing is open.\n- Next: the single most useful next action, as one bullet.\n- Use only facts present in the material; do not invent progress. Keep every identifier verbatim.\n- Write the bullets in the language of the material. Output the summary only: no preamble, no closing remarks.\n\n[task metadata begins]\n{}\n[task metadata ends]\n\n[session material begins]\n{}\n[session material ends]" },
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
    /// ★ T5-E 插入事故自纠：首版插入曾把本测试的 `#[test]` 挪走 ⇒ 本守卫**静默不跑**
    ///   （`cargo test catalog_size` 过滤 0 命中实测确证）——与 T4-E `provider_error_fails`
    ///   同款；clippy `duplicated attribute` 当场抓到。修复后两者都确认在跑。
    #[test]
    fn catalog_size_is_not_below_floor() {
        assert!(
            Key::ALL.len() >= CATALOG_SIZE_FLOOR,
            "目录条目数 {} 低于下界 {}（表被成片删除了？）",
            Key::ALL.len(),
            CATALOG_SIZE_FLOOR
        );
    }

    /// T5-E：runtime 契约面键的 **zh 面静态冻结**（AC-10 判据：`render(Zh)` 逐字节等于
    /// `git show HEAD:` 的原始字面量——占位符经同名实参实例化后比对）。
    ///
    /// 期望值**不是手抄**：由脚本从 HEAD 源码正则提取后生成本段（生成器见台账 T5-E §34）。
    /// 首轮生成器写错（`{0}` 命名式占位符 + zh/ja 同形漏译），被
    /// `templates_have_no_braces_besides_placeholders` /
    /// `translated_keys_actually_differ_across_languages` 两条既有守卫当场拦截——守卫生效的证据。
    /// ★ 插入事故自纠（clippy `duplicated attribute` 抓到）：首版插入把本测试的
    ///   `#[test]` 挪给了 `catalog_size_is_not_below_floor`，导致**后者静默不跑**
    ///   （`cargo test catalog_size` 过滤 0 个命中实测确证）——与 T4-E `provider_error_fails`
    ///   同款事故，修复后两者都确认在跑。
    #[test]
    fn t5e_runtime_keys_zh_byte_identical_to_head() {
        // (键, 期望 zh 渲染)  — 实参用与 HEAD 原文占位符同形的样例值
        let cases: &[(Key, &str)] = &[
            (Key::RtGraphEmptyNodeId, "非法图：存在空节点 id"),
            (
                Key::RtRunNoSessionExclusive,
                "--no-session 与既有会话续跑互斥",
            ),
            (
                Key::RtInstRegistryEmpty,
                "registry 为空——无已安装技能（先 soxbot install）",
            ),
            (
                Key::RtInstEntryMissingFields,
                "✘ registry 条目缺 name/kind/source——跳过",
            ),
            (Key::RtInstNoProvidersSection, "providers 段缺失或非对象"),
            (
                Key::DocCredR13Plaintext,
                "违反 R13：apiKey 必须是 $ENV 引用（明文落盘禁止）",
            ),
            (Key::DocCredR13EmptyVar, "R13：$ 后变量名为空"),
            (Key::DocNameVersion, "版本"),
            (Key::DocNameRoot, "根目录"),
            (Key::DocCfgOkNoWarn, "解析与校验通过（无警告）"),
            (Key::DocModelsEmpty, "providers 为空——无可用 provider"),
            (Key::DocModelsNoSection, "providers 段缺失或非对象"),
            (Key::RpcDetailFirstFrameNotHandshake, "首帧必须是 handshake"),
            (
                Key::RpcDetailServerFrameAsRequest,
                "服务端方向的消息不得作为请求发送",
            ),
            (Key::RpcDetailEmptyFrame, "空帧"),
            (Key::RpcDetailEmptyText, "排队消息正文为空"),
            (
                Key::RpcDetailMissingSession,
                "follow_up 缺少会话上下文（session_id 为空）",
            ),
            (Key::RpcDetailSessionNotFound, "会话不存在：ghost"),
            (Key::RpcDetailImportFailed, "会话树操作失败：boom"),
            (Key::RpcDetailEmptyPath, "导入源路径为空"),
            (Key::RtImportDefaultTitle, "导入会话"),
            (
                Key::RtRunStdinNotUtf8,
                "stdin 不是合法 UTF-8 文本（图片请用 @file 传入）",
            ),
            (
                Key::RtRunAttachUnsupported,
                "附件 x 既不是合法 UTF-8 文本，也不是受支持的图像（PNG/JPEG/WebP/GIF）",
            ),
            (Key::RtRunNodeFailed, "节点 n1 失败"),
            (Key::RtOpsWarnHeader, "\n\n警告：\n"),
            (Key::ViewPromptNone, "（无）"),
            (Key::DiscoveryOverrideNote, "替代同目录 AGENTS.md"),
        ];
        for (k, want) in cases {
            let got = match *k {
                Key::RtRunAttachUnsupported => k.render(Lang::Zh, &["x"]),
                Key::RtRunNodeFailed => k.render(Lang::Zh, &["n1"]),
                // #171 T2/T4：带 1 个占位符的 key（session_id / 错误原文注入）。
                Key::RpcDetailSessionNotFound => k.render(Lang::Zh, &["ghost"]),
                Key::RpcDetailImportFailed => k.render(Lang::Zh, &["boom"]),
                _ => k.render(Lang::Zh, &[]),
            };
            assert_eq!(got, *want, "Key::{k:?} zh 面漂移（AC-10 冻结）");
        }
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
            // #169 T5-D：`SesStRun` 的 zh 原文即英文术语 `Run`（AC-10 冻结逐字节不变），
            // ja 对外来术语惯用同形；`en` 面为小写普通名词，三面并不全同。
            Key::SesStRun,
            // #169 T5-D：`SklLookupTail` 是括号尾注模板 `（{extra}）`；全角括号是中日
            // 共同排版惯例（en 面为 ` ({})` 半角+空格），三面**并非全同**，非漏译。
            Key::SklLookupTail,
            // agent-autonomy-loop S1：看板行是**纯机器格式** `{id} [{type}] {title}`——
            // id/类型词表/标题都不翻译，三面同形是设计（非漏译；en 面零 CJK 守卫照常生效）。
            Key::TaskBoardRow,
            // agent-autonomy-loop S2：交接摘要 prompt 是**模型面文案**（prompt 只有英文一份，
            // 见 i18n/mod.rs 头注「为什么 prompt 不按语言翻译」）；三面同形是设计（非漏译）。
            Key::TaskHandoffPrompt,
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
