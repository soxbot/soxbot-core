//! shell-tui 文案微目录（Epic #169 **T6-1**）：三语表 + 生效语言全局态。
//!
//! ## 为什么 shell-tui 需要自带文案表
//!
//! shell-tui 的依赖白名单是 `[protocol]`（Issue #4 §4.2）——它**不得**依赖
//! `core::i18n`（文案表在 core）。而本 crate 里有 51 行用户可见文案（7 态标签、
//! 排队/用量行、选择器与搜索框字样、斜杠命令描述表、审批提示）。两条路：
//!
//! 1. **沿调用链传 `Lang`**：`status_line` / `queued_line` / `usage_line` /
//!    `Picker::lines` / `render_box` / `complete_with` / `build_frame`（经
//!    `FrameCtx`）全部加参——波及面远超这 51 行本身，且 `FrameCtx` 是跨 crate
//!    结构体（cli 构造），一改就是两个 crate 的所有测试调用点。
//! 2. **本模块自带微表 + 全局态**：查询面窄（只有本 crate 用），代价是文案表
//!    在本 crate 内重复一份 zh 面。
//!
//! 选 2。**这不破「文案表单一真源」**——单一真源指的是**同一份界面文字只有一处
//! 定义**：本 crate 的字样由本 crate 持有、由 cli 注入/委托，不存在两份互相漂移的
//! 副本。判例：T5-G（protocol 层的 zh 常量按「机器协议真源」留在本层，消费端
//! 逐字节复刻）、`render_gallery`（扫描面外的自持文案）。
//!
//! ## 语言来源（两级，与 `cli::tui_style` 同构）
//!
//! - **全局态**（[`lang`] / [`set_lang`]）：生产路径由 cli 两处同步——`tui_theme::init`
//!   （启动）与 `/settings set lang` 热路径（见 `cli::tui_session::config_set_key`）。
//! - **显式传参**（[`Str`] 的 `*_for(lang, ..)` 形态）：**测试与画廊用**。测试若去写全局态
//!   会与并行测试互踩（`cli::tui_style` 的 `test_lock_globals` 就是为此而生），故查询面
//!   一律提供 `lang` 显式入口，全局态只是生产缺省。
//!
//! ★ 默认值口径：`Lang::Zh`（本仓终端用户的主语种），与 `cli::tui_style::lang()` 的初值
//!   语义一致；**不是** `Lang::parse_or_default` 的 `En` 回落（那是输入侧策略）。

use soxbot_protocol::lang::Lang;
use std::sync::atomic::{AtomicU8, Ordering};

/// 界面文字的一条：zh / en / ja 三面。
///
/// 结构化（而非 `Key` enum + match）是刻意的：本 crate 的字样**少而封闭**，
/// 一张 `const` 表就能穷尽，不需要 core 那套「枚举 + 三张表 + arity 校验」的重基建。
#[derive(Debug, Clone, Copy)]
pub struct Str {
    /// 简体中文面（本仓缺省语种）。
    pub zh: &'static str,
    /// English。
    pub en: &'static str,
    /// 日本語。
    pub ja: &'static str,
}

impl Str {
    /// 按显式语言取词（测试/画廊用；不读全局态）。
    #[must_use]
    pub fn get(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::Zh => self.zh,
            Lang::En => self.en,
            Lang::Ja => self.ja,
        }
    }

    /// 按**生效语言**取词（生产用）。
    #[must_use]
    pub fn current(&self) -> &'static str {
        self.get(lang())
    }
}

// ── 全局态（与 `cli::tui_style` 的 LANG 同构；见模块头「语言来源」） ──────────

static LANG: AtomicU8 = AtomicU8::new(0);

/// 生效语言（渲染时每次取词即读——热切换立即生效）。
#[must_use]
pub fn lang() -> Lang {
    match LANG.load(Ordering::SeqCst) {
        1 => Lang::En,
        2 => Lang::Ja,
        _ => Lang::Zh,
    }
}

/// 置生效语言（cli 在 `tui_theme::init` 与 `/settings set lang` 两处同步）。
pub fn set_lang(l: Lang) {
    let raw = match l {
        Lang::Zh => 0u8,
        Lang::En => 1,
        Lang::Ja => 2,
    };
    LANG.store(raw, Ordering::SeqCst);
}

// ── 测试用互斥锁（Issue #214；与 `cli::tui_style::test_lock_globals` 同构） ────
//
// **为什么需要**：`LANG` 是**进程级**静态变量，而 `cargo test` 默认多线程并行。
// 本 crate 里既有**写**它的测试（`set_lang_roundtrip_all_three` 等），也有**读**它
// 的测试（断言 `status_line(..)` 的中文文案、`command_desc` 的 zh 面……）。
// 两者并发 ⇒ 读者可能读到写者设置的中间语种，**随机变红**。实测（Issue #214）：
// 只跑 `explicit_get_is_independent_of_global_state` 与 `set_lang_roundtrip_all_three`
// 这两个测试时 **19/30 失败**（期望日文 `失敗`，读到中文 `失败`）。
//
// **语义边界（务必理解，否则会误用）**：这把锁是**协作式**的——
//   · 它只保证「**持锁**的测试之间互斥」，不保证「持锁测试 vs 不持锁测试」互斥；
//   · 故**任何**碰全局语言的测试都必须持锁，漏一个就等于锁失效（那个测试会从两个
//     方向破坏别人：它的写入落进别人的断言区间，别人取锁时的复位也落进它的区间）。
//   · 机械守卫 `strs::tests::global_lang_writers_hold_lock` 抓「写 `set_lang` 却不持锁」
//     的测试（**写者面**的强制约束）；**读者面**（断言文案的测试）无法用该判据机械
//     判定，靠同一条约定 + 评审把关——Issue #214 已用运行时探针法实测读者面全部持锁，
//     复核方法写在守卫的文档注释里。
//
// **为什么取锁后复位**：若上一个测试中途 panic（没走到 `set_lang(before)` 还原），
// 全局态会把**别的语种**漏给下一个测试 ⇒ 级联随机红。复位到基线 `Zh`
// （= 本 crate 全局态的初值语义，见模块头「默认值口径」）即可隔离前一个测试的残留。
#[cfg(test)]
pub(crate) fn test_lock_lang() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let g = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set_lang(Lang::Zh);
    g
}

// ── 7 态状态行（`render::status_line`；标记字符与语言无关，只换标签） ──────────

/// 待命。
pub const STATE_IDLE: Str = Str {
    zh: "待命",
    en: "Idle",
    ja: "待機",
};
/// 思考中。
pub const STATE_THINKING: Str = Str {
    zh: "思考中",
    en: "Thinking",
    ja: "思考中",
};
/// 执行工具。
pub const STATE_TOOL: Str = Str {
    zh: "执行工具",
    en: "Running tool",
    ja: "ツール実行",
};
/// 等待审批。
pub const STATE_APPROVAL: Str = Str {
    zh: "等待审批",
    en: "Awaiting approval",
    ja: "承認待ち",
};
/// 写产物。
pub const STATE_PRODUCING: Str = Str {
    zh: "写产物",
    en: "Writing output",
    ja: "出力中",
};
/// 完成。
pub const STATE_DONE: Str = Str {
    zh: "完成",
    en: "Done",
    ja: "完了",
};
/// 失败。
pub const STATE_FAILED: Str = Str {
    zh: "失败",
    en: "Failed",
    ja: "失敗",
};

// ── 状态区树（`status_area::StatusArea`，ADR-033 D1） ────────────────────────
//
// 字形（`├─`/`└─`/`│`）与图标（`◐`/`✓`/`✗`…）**与语言无关**，故不在本表；
// 本表只放需要翻译的标签与分隔符。

/// 状态区树的根标签（主 agent 身份；树要能回答「谁派的」）。
pub const STATUS_ROOT: Str = Str {
    zh: "主代理",
    en: "main",
    ja: "メイン",
};

/// 溢出标记：`{n}` = 未画出的任务数。
pub const STATUS_MORE: Str = Str {
    zh: "… 还有 {n} 项",
    en: "… {n} more",
    ja: "… 他 {n} 件",
};

/// 任务标签与角色/细节之间的分隔（全角 vs 半角间距按语言习惯）。
pub const STATUS_DETAIL_SEP: Str = Str {
    zh: " · ",
    en: " · ",
    ja: " · ",
};

/// 状态区「主会话」分组表头（子代理组；空组不画）。
pub const STATUS_GROUP_SESSION: Str = Str {
    zh: "主会话 -",
    en: "Main Session -",
    ja: "メインセッション -",
};

/// 状态区「主进程」分组表头（后台任务 + 前台 shell 组；空组不画）。
pub const STATUS_GROUP_PROCESS: Str = Str {
    zh: "主进程 -",
    en: "Main Process -",
    ja: "メインプロセス -",
};

/// 任务种类前缀：前台 shell 命令。
pub const STATUS_KIND_SHELL: Str = Str {
    zh: "BASH",
    en: "BASH",
    ja: "BASH",
};

/// 任务种类前缀：后台任务。
pub const STATUS_KIND_BACKGROUND: Str = Str {
    zh: "后台",
    en: "Background",
    ja: "バックグラウンド",
};

/// 终态/运行态文案（业主示例：`已完成 2m30s` / `进行中 3m30s` / `失败 5m10s`）。
pub const STATUS_STATE_RUNNING: Str = Str {
    zh: "进行中",
    en: "running",
    ja: "実行中",
};

/// 成功终态文案。
pub const STATUS_STATE_SUCCEEDED: Str = Str {
    zh: "已完成",
    en: "done",
    ja: "完了",
};

/// 失败终态文案。
pub const STATUS_STATE_FAILED: Str = Str {
    zh: "失败",
    en: "failed",
    ja: "失敗",
};

/// 孤儿终态文案（Run 结束时未完成 ⇒ kill）。
pub const STATUS_STATE_ORPHANED: Str = Str {
    zh: "已终止",
    en: "terminated",
    ja: "終了",
};

/// 排队态文案。
pub const STATUS_STATE_QUEUED: Str = Str {
    zh: "排队",
    en: "queued",
    ja: "待機",
};

/// 子代理行的「最近一次活动距今」段（业主 2026-12）。
///
/// 回答「它还活着吗、刚才有没有动静」——只给数字不给「无进展」判定（判定在巡检层）。
/// `{t}` = 已格式化好的时长（如 `8s` / `2m30s`）。
pub const STATUS_LAST_ACTIVE: Str = Str {
    zh: "最近活动 {t} 前",
    en: "last active {t} ago",
    ja: "最終活動 {t} 前",
};

// ── 排队行 / 用量行（`render::queued_line` / `usage_line`） ──────────────────

/// 排队行整句，`{p}` = 位次。
pub const QUEUED_LINE: Str = Str {
    zh: "⏳ 排队中（第 {p} 位）——上一任务结束后自动开始",
    en: "⏳ Queued (position {p}) — starts automatically when the previous run finishes",
    ja: "⏳ 待機中（{p} 番目）——前の実行が終わると自動で開始します",
};

/// 用量行首段，`{u}` = 已用 / `{l}` = 上限 / `{pct}` = 百分比。
pub const USAGE_LINE: Str = Str {
    zh: "上下文 {u}/{l}（{pct}%）",
    en: "Context {u}/{l} ({pct}%)",
    ja: "コンテキスト {u}/{l}（{pct}%）",
};

/// 用量 ≥95% 的告警后缀。
pub const USAGE_OVER_LIMIT: Str = Str {
    zh: "  ⚠⚠ 超限预警：请精简对话（压缩 → M1b）",
    en: "  ⚠⚠ Over limit: trim the conversation (compact → M1b)",
    ja: "  ⚠⚠ 上限超過の警告：会話を圧縮してください（compact → M1b）",
};

/// 用量 ≥80% 的告警后缀。
pub const USAGE_NEAR_LIMIT: Str = Str {
    zh: "  ⚠ 接近上下文上限",
    en: "  ⚠ Approaching the context limit",
    ja: "  ⚠ コンテキスト上限に接近",
};

// ── 选择器（`picker::lines` / `hint`） ─────────────────────────────────────

/// 空态行（缩进 4 空格是布局，不进文案；此处含缩进以免调用点拼串）。
pub const PICKER_EMPTY: Str = Str {
    zh: "    （无候选）",
    en: "    (no candidates)",
    ja: "    （候補なし）",
};

/// 查询无命中空态行（backlog-model-picker-search S1；同缩进布局）。
pub const PICKER_NO_MATCH: Str = Str {
    zh: "    （无匹配）",
    en: "    (no matches)",
    ja: "    （該当なし）",
};

/// 上翻提示，`{n}` = 上方剩余条目数。
pub const PICKER_MORE_ABOVE: Str = Str {
    zh: "    ↑ 上面还有 {n} 个",
    en: "    ↑ {n} more above",
    ja: "    ↑ 上に {n} 件",
};

/// 下翻提示，`{n}` = 下方剩余条目数。
pub const PICKER_MORE_BELOW: Str = Str {
    zh: "    ↓ 下面还有 {n} 个",
    en: "    ↓ {n} more below",
    ja: "    ↓ 下に {n} 件",
};

/// 提示行（有作用域切换键），`{t}` = Tab 的目标作用域名（cli 传入）。
/// **backlog-model-picker-search S1**：加入「打字过滤」提示（所有选择器通用——Q2=A）。
pub const PICKER_HINT_TAB: Str = Str {
    zh: "  ↑/↓ 选择 · 打字过滤 · Enter 确认 · Tab {t} · Esc 取消",
    en: "  ↑/↓ select · type to filter · Enter confirm · Tab {t} · Esc cancel",
    ja: "  ↑/↓ 選択 · 入力で絞り込み · Enter 確定 · Tab {t} · Esc 取消",
};

/// 提示行（无作用域切换键、有候选）。
pub const PICKER_HINT: Str = Str {
    zh: "  ↑/↓ 选择 · 打字过滤 · Enter 确认 · Esc 取消",
    en: "  ↑/↓ select · type to filter · Enter confirm · Esc cancel",
    ja: "  ↑/↓ 選択 · 入力で絞り込み · Enter 確定 · Esc 取消",
};

/// 提示行（空列表）。
pub const PICKER_HINT_EMPTY: Str = Str {
    zh: "  Esc 取消",
    en: "  Esc cancel",
    ja: "  Esc 取消",
};

// ── 搜索框（`search::render_box`） ─────────────────────────────────────────

/// 无命中计数（有查询但零匹配）。
pub const SEARCH_NO_MATCH: Str = Str {
    zh: "未找到",
    en: "no match",
    ja: "該当なし",
};

/// 搜索框空查询的占位提示（M2/F3：pi 搜索框有 placeholder）。
pub const SEARCH_PLACEHOLDER: Str = Str {
    zh: "搜索转录…",
    en: "search transcript…",
    ja: "検索…",
};

// ── `@path` 补全候选的附属说明（`at_path::path_candidates`） ─────────────

/// 目录。
pub const PATH_DIR: Str = Str {
    zh: "目录",
    en: "dir",
    ja: "ディレクトリ",
};

/// 文件。
pub const PATH_FILE: Str = Str {
    zh: "文件",
    en: "file",
    ja: "ファイル",
};

// ── 审批提示（`approval::approval_prompt_line`） ───────────────────────────

/// 审批首行，`{c}` = 命令原文。
pub const APPROVAL_TITLE: Str = Str {
    zh: "⚠ bash 审批：`{c}`",
    en: "⚠ bash approval: `{c}`",
    ja: "⚠ bash 承認：`{c}`",
};

/// 审批次行（三选项 + Esc 等价键）。
pub const APPROVAL_OPTIONS: Str = Str {
    zh: "  y=允许一次  a=本会话允许  n=拒绝（Esc≡n）",
    en: "  y=allow once  a=allow this session  n=deny (Esc≡n)",
    ja: "  y=1 回許可  a=このセッションで許可  n=拒否（Esc≡n）",
};

// ── 审批面板（输入框上方的常驻选择块） ─────────────────────────────────────

/// 审批面板标题行，`{c}` = 命令原文（**截断后**的短形态）。
///
/// 与 [`APPROVAL_TITLE`] 的分工：本行是**常驻面板**的题头（每次重画、钉在输入框
/// 上方，不进 transcript）；`APPROVAL_TITLE` 是历史流里的那一行记录。
///
/// 注意：**本通道也接收 fs 写与网络外发**（`ApprovalKind` 四种）——标题必须按操作
/// 类型出词，不得固定写「bash」（否则用户会看到一条写着 bash 的 fs 写确认）。
pub const APPROVAL_PANEL_TITLE_BASH: Str = Str {
    zh: "⚠ 需要你批准这条 bash 命令",
    en: "⚠ this bash command needs your approval",
    ja: "⚠ この bash コマンドの承認が必要です",
};

/// 审批面板标题：文件写入。
pub const APPROVAL_PANEL_TITLE_FS_WRITE: Str = Str {
    zh: "⚠ 需要你批准写入这个文件",
    en: "⚠ writing this file needs your approval",
    ja: "⚠ このファイルへの書き込みに承認が必要です",
};

/// 审批面板标题：文件读取。
pub const APPROVAL_PANEL_TITLE_FS_READ: Str = Str {
    zh: "⚠ 需要你批准读取这个文件",
    en: "⚠ reading this file needs your approval",
    ja: "⚠ このファイルの読み取りに承認が必要です",
};

/// 审批面板标题：网络外发。
pub const APPROVAL_PANEL_TITLE_NET: Str = Str {
    zh: "⚠ 需要你批准这次网络访问",
    en: "⚠ this network request needs your approval",
    ja: "⚠ このネットワーク請求の承認が必要です",
};

/// 审批面板的命令行（原样回显，长命令由渲染层截断加省略号）。
pub const APPROVAL_PANEL_COMMAND: Str = Str {
    zh: "  命令：{c}",
    en: "  command: {c}",
    ja: "  コマンド: {c}",
};

/// 审批面板的三按钮（横排）。**按键字母写进按钮本身**，用户一眼看到按什么。
///
/// 排列顺序 = `PromptAnswer` 的自然顺序：允许一次 / 本会话允许 / 拒绝。
pub const APPROVAL_BTN_ONCE: Str = Str {
    zh: "  [ y ] 批准这一次  ",
    en: "  [ y ] approve once  ",
    ja: "  [ y ] 今回のみ承認  ",
};

/// 审批面板按钮：本会话允许（后续同类不再提问）。
pub const APPROVAL_BTN_SESSION: Str = Str {
    zh: "  [ a ] 本会话都批准  ",
    en: "  [ a ] approve all this session  ",
    ja: "  [ a ] このセッション中すべて承認  ",
};

/// 审批面板按钮：拒绝（agent 必须换方案或上报）。
pub const APPROVAL_BTN_DENY: Str = Str {
    zh: "  [ n ] 拒绝（Esc 同）  ",
    en: "  [ n ] deny (Esc same)  ",
    ja: "  [ n ] 拒否（Esc 同じ）  ",
};

/// 审批面板的附加提示行（`ApprovalRequest::note`，无则整行省略）。
pub const APPROVAL_PANEL_NOTE: Str = Str {
    zh: "  ⚠ {n}",
    en: "  ⚠ {n}",
    ja: "  ⚠ {n}",
};

// ── 斜杠命令描述表（`slash::command_desc`） ────────────────────────────────

/// 斜杠命令的三语描述（名 → 描述）。**名是唯一键**（`slash::COMMANDS` 持有同一份名字，
/// 防漂移断言钉住两表同集同长）。
///
/// `insert`/`label` 恒为命令名本身（不翻译）——Tab 补全必须产出**可直接执行**的行。
#[must_use]
pub fn command_desc(name: &str, lang: Lang) -> &'static str {
    let d = match name {
        "/new" => Str {
            zh: "新建会话",
            en: "New session",
            ja: "新しいセッション",
        },
        "/resume" => Str {
            zh: "恢复历史会话（本工作区；Tab 切全部）",
            en: "Resume a session (this workspace; Tab for all)",
            ja: "過去のセッションを復元（現ワークスペース；Tab で全て）",
        },
        "/model" => Str {
            zh: "切换模型",
            en: "Switch model",
            ja: "モデルを切り替え",
        },
        "/advisor" => Str {
            zh: "顾问模型（咨询更强模型）",
            en: "Advisor model (consult a stronger model)",
            ja: "アドバイザーモデル（より強力なモデルに相談）",
        },
        "/thinking" => Str {
            zh: "思考档位",
            en: "Thinking level",
            ja: "思考レベル",
        },
        "/settings" => Str {
            zh: "查看设置",
            en: "Show settings",
            ja: "設定を表示",
        },
        "/compact" => Str {
            zh: "压缩上下文",
            en: "Compact the context",
            ja: "コンテキストを圧縮",
        },
        "/context" => Str {
            zh: "上下文窗口使用快照",
            en: "Context window usage snapshot",
            ja: "コンテキスト使用量のスナップショット",
        },
        "/copy" => Str {
            zh: "复制上一条回复",
            en: "Copy the last reply",
            ja: "直前の返信をコピー",
        },
        "/quit" => Str {
            zh: "退出",
            en: "Quit",
            ja: "終了",
        },
        "/status" => Str {
            zh: "会话状态快照",
            en: "Session status snapshot",
            ja: "セッション状態のスナップショット",
        },
        "/logs" => Str {
            zh: "日志路径",
            en: "Log paths",
            ja: "ログのパス",
        },
        "/reload" => Str {
            zh: "重载技能与提示",
            en: "Reload skills and prompts",
            ja: "スキルとプロンプトを再読み込み",
        },
        "/view-prompt" => Str {
            zh: "查看实发提示",
            en: "View the prompt actually sent",
            ja: "実際に送信されたプロンプトを表示",
        },
        "/fork" => Str {
            zh: "从某条消息分叉",
            en: "Fork from a message",
            ja: "あるメッセージから分岐",
        },
        "/clone" => Str {
            zh: "克隆当前会话",
            en: "Clone the current session",
            ja: "現在のセッションを複製",
        },
        "/name" => Str {
            zh: "会话命名",
            en: "Name the session",
            ja: "セッションに名前を付ける",
        },
        "/session" => Str {
            zh: "会话信息",
            en: "Session info",
            ja: "セッション情報",
        },
        "/tree" => Str {
            zh: "会话树",
            en: "Session tree",
            ja: "セッションツリー",
        },
        "/export" => Str {
            zh: "导出会话",
            en: "Export the session",
            ja: "セッションをエクスポート",
        },
        "/import" => Str {
            zh: "导入会话",
            en: "Import a session",
            ja: "セッションをインポート",
        },
        "/runs" => Str {
            zh: "运行记录",
            en: "Run records",
            ja: "実行記録",
        },
        "/cancel" => Str {
            zh: "取消当前运行",
            en: "Cancel the current run",
            ja: "現在の実行を中止",
        },
        "/hotkeys" => Str {
            zh: "快捷键",
            en: "Hotkeys",
            ja: "ショートカットキー",
        },
        "/changelog" => Str {
            zh: "变更日志",
            en: "Changelog",
            ja: "変更履歴",
        },
        "/role" => Str {
            zh: "切换角色",
            en: "Switch role",
            ja: "ロールを切り替え",
        },
        "/skills" => Str {
            zh: "技能台账",
            en: "Skill ledger",
            ja: "スキル一覧",
        },
        "/login" => Str {
            zh: "登录 provider",
            en: "Log in to a provider",
            ja: "プロバイダーにログイン",
        },
        "/logout" => Str {
            zh: "登出 provider",
            en: "Log out of a provider",
            ja: "プロバイダーからログアウト",
        },
        "/theme" => Str {
            zh: "切换主题",
            en: "Switch theme",
            ja: "テーマを切り替え",
        },
        // ADR-033（OQ-3 手动面）：/spawn 补全说明（三语面同源）。
        "/spawn" => Str {
            zh: "手动派生子代理（[role:]goal）",
            en: "Spawn a subagent ([role:]goal)",
            ja: "サブエージェントを手動起動（[role:]goal）",
        },
        // ADR-033 D2（B 批次）：子代理对话三命令（三语面同源）。
        "/send" => Str {
            zh: "给子代理插话（handle msg；busy=steer / idle=续跑）",
            en: "Message a subagent (handle msg; busy=steer / idle=resume)",
            ja: "サブエージェントへ送信（handle msg; busy=steer / idle=再開）",
        },
        "/wait" => Str {
            zh: "等待完成并回显结果（[handle]=子代理；[session-id]=跨进程对端）",
            en: "Wait and echo result ([handle]=subagent; [session-id]=cross-process peer)",
            ja: "完了を待ち結果を表示（[handle]=サブエージェント、[session-id]=プロセス間ピア）",
        },
        "/subagents" => Str {
            zh: "子代理列表（handle/状态/角色/插话深度）",
            en: "List subagents (handle/state/role/steer depth)",
            ja: "サブエージェント一覧（handle/状態/ロール/深さ）",
        },
        "/peers" => Str {
            zh: "本机活跃 soxbot 会话列表（M3 发现面）",
            en: "List active soxbot sessions on this machine",
            ja: "このマシン上のアクティブな soxbot セッション一覧",
        },
        "/tell" => Str {
            zh: "跨会话插话（<session-id> <msg>；busy 插话 / idle 自动开新轮）",
            en: "Message another session (<session-id> <msg>; steers if busy, starts a run if idle)",
            ja: "別セッションへ送信（<session-id> <msg>；busy は差し挿し、idle は新規実行）",
        },
        "/council" => Str {
            zh: "召集 council：N 个顾问视角并行评审当前会话（<question>；需先 /advisor）",
            en: "Convene a council: N advisor perspectives review this session in parallel (<question>; /advisor first)",
            ja: "council 召集：N 個のアドバイザー視点で並行レビュー（<question>；先に /advisor）",
        },
        "/chain" => Str {
            zh: "rolling 接力链（<goal1> -> <goal2> -> ...；同一子代理逐棒续跑）",
            en: "Rolling relay chain (<goal1> -> <goal2> -> ...; one subagent resumes step by step)",
            ja: "rolling リレーチェーン（<goal1> -> <goal2> -> ...；同一サブエージェントが段階的に継続）",
        },
        "/ask" => Str {
            zh: "跨进程单轮咨询（<session-id> <question>；对端只读回答）",
            en: "Inter-process single-round ask (<session-id> <question>; peer answers read-only)",
            ja: "プロセス間単発相談（<session-id> <question>；ピアが読み取り専用で回答）",
        },
        "/handover" => Str {
            zh: "跨进程移交（<session-id>；本会话挂起，对端承接续跑）",
            en: "Inter-process handover (<session-id>; this session suspends, peer takes over)",
            ja: "プロセス間ハンドオーバー（<session-id>；このセッションは中断し、ピアが引き継ぐ）",
        },
        "/plan" => Str {
            zh: "会话模式切换（无参=进入 plan；off=回 normal；下一回合生效）",
            en: "Session mode toggle (no arg = plan; off = normal; effective next turn)",
            ja: "セッションモード切替（無引数=plan；off=normal；次ターンから有効）",
        },
        "/attach" => Str {
            zh: "连接 daemon 监看 Run 事件流（无参=本机缺省 socket）",
            en: "Attach to daemon watch of run events (no arg = default local socket)",
            ja: "daemon に接続し Run イベントを監視（無引数=既定 socket）",
        },
        "/policy" => Str {
            zh: "审批档位（auto-mode 写需同意；strict 读写都问；bypass 全放行）",
            en: "Approval policy (auto-mode: writes need approval; strict: reads and writes; bypass: allow all)",
            ja: "承認ポリシー（auto-mode は書き込みに承認、strict は読み書き、bypass は全て許可）",
        },
        "/detach" => Str {
            zh: "脱离监看（本地会话不受影响）",
            en: "Detach from watch (local session unaffected)",
            ja: "監視から切り離す（ローカルセッションは影響なし）",
        },
        "/cap" => Str {
            zh: "双面能力清单（id / 显式面 / 工具面 / 人类专属 / 代价 / 爆炸半径）",
            en: "Dual-face capability list (id / slash / tool / human-only / cost / blast radius)",
            ja: "両面ケイパビリティ一覧（id / スラッシュ / ツール / 人間専用 / コスト / 影響半径）",
        },
        "/verify" => Str {
            zh: "验证某能力的自检（无自检 ⇒ 失败）",
            en: "Verify one capability's selftest (no selftest => FAIL)",
            ja: "いずれかのケイパビリティのセルフテストを検証（無い場合 ⇒ 失敗）",
        },
        "/task" => Str {
            zh: "新建 / 流转 / 锚定 / 交接 / 接续 task",
            en: "Create / move / anchor / hand off / resume a task",
            ja: "task の作成 / 状態変更 / アンカー / 引き継ぎ / 再開",
        },
        "/tasks" => Str {
            zh: "看板视图（task 树）",
            en: "Kanban board (task tree)",
            ja: "看板ビュー（task ツリー）",
        },
        // agent-autonomy-loop S6：`/goal` `/loop`。
        "/goal" => Str {
            zh: "锚定 goal（一组 task + 迭代预算）",
            en: "Anchor a goal (task set + iteration budget)",
            ja: "goal を設定（task 群 + 反復予算）",
        },
        "/loop" => Str {
            zh: "运转 goal（机械判定下一步与停止）",
            en: "Iterate the goal (mechanical next-step and stop)",
            ja: "goal を回す（次の手と停止を機械判定）",
        },
        "/bg" => Str {
            zh: "查看后台任务输出（可滚动/搜索）",
            en: "View background task output (scroll/search)",
            ja: "バックグラウンドタスクの出力を表示（スクロール/検索）",
        },
        "/project" => Str {
            zh: "Project Harness 诊断（status 六终态与阈值 / policy 策略层序）",
            en: "Project Harness diagnostics (status: outcomes and thresholds; policy: policy layers)",
            ja: "Project Harness の診断（status：6 終状態と閾値／policy：ポリシー層序）",
        },
        "/update" => Str {
            zh: "更新官方技能（与 soxbot update skills 同路径）",
            en: "Update official skills (same as soxbot update skills)",
            ja: "公式スキルを更新（soxbot update skills と同じ経路）",
        },
        // 未登记的名字 ⇒ 空描述（不猜、不回落成中文；防漂移断言会先在下游抓红）。
        _ => Str {
            zh: "",
            en: "",
            ja: "",
        },
    };
    d.get(lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// TC-T6-1-1：三条路径都取得到词——`Str::get`（显式）/ `command_desc`（查表）/
    /// `current()`（全局态）。判据不是「能跑」，而是**每个语种都读出不同的面**：
    /// 若某个语言档写错（例如把 ja 面抄成 zh 面），本测指名哪条不符。
    #[test]
    fn strs_readable_in_all_three_languages() {
        for lang in [Lang::Zh, Lang::En, Lang::Ja] {
            assert!(!STATE_DONE.get(lang).is_empty(), "{lang:?} 状态标签非空");
            assert!(
                !command_desc("/model", lang).is_empty(),
                "{lang:?} 命令描述非空"
            );
        }
        // zh 与 en 面**必须不同**（同面 = 未翻译，是本 Epic 要消灭的形态）。
        assert_ne!(STATE_THINKING.zh, STATE_THINKING.en);
        assert_ne!(
            command_desc("/model", Lang::Zh),
            command_desc("/model", Lang::En)
        );
        assert_ne!(
            command_desc("/model", Lang::En),
            command_desc("/model", Lang::Ja)
        );
        // 未登记的命令名 ⇒ 空串三面一致（不回落成 zh，避免假翻译）。
        assert_eq!(command_desc("/nope", Lang::Zh), "");
        assert_eq!(command_desc("/nope", Lang::Ja), "");
    }

    /// TC-T6-1-2：`Str::get` 与全局态**互为独立入口**——`get` 不受全局态影响
    /// （测试要能显式指定语种，否则并行测试互踩），`current()` 跟随全局态。
    #[test]
    fn explicit_get_is_independent_of_global_state() {
        let _lock = test_lock_lang();
        let before = lang();
        set_lang(Lang::Ja);
        // 显式入口：不受全局态影响。
        assert_eq!(STATE_FAILED.get(Lang::En), "Failed");
        // 全局入口：跟随。
        assert_eq!(STATE_FAILED.current(), "失敗");
        set_lang(before); // 还原（本 crate 全局态初值为 Zh）
    }

    /// En/Ja/Zh 三语往返：`set_lang` 三臂 + `lang()` 三臂读回（B 批补——En 臂未驱动）。
    #[test]
    fn set_lang_roundtrip_all_three() {
        let _lock = test_lock_lang();
        let before = lang();
        set_lang(Lang::En);
        assert_eq!(lang(), Lang::En);
        set_lang(Lang::Ja);
        assert_eq!(lang(), Lang::Ja);
        set_lang(Lang::Zh);
        assert_eq!(lang(), Lang::Zh);
        set_lang(before);
    }

    /// TC-T6-1-3（防漂移，AC 真值）：命令描述表与 [`crate::slash::COMMANDS`]
    /// **同集同长**——两边各写一份名字列表迟早漂移（新增命令只改一处 ⇒ 菜单里
    /// 该命令描述空着，用户看不出是漏翻译还是本来没描述）。
    #[test]
    fn command_desc_covers_every_command() {
        for name in crate::slash::COMMANDS {
            for lang in [Lang::Zh, Lang::En, Lang::Ja] {
                assert!(
                    !command_desc(name, lang).is_empty(),
                    "{name} 缺 {lang:?} 面描述（COMMANDS 与描述表不同集）"
                );
            }
        }
    }

    /// **机械守卫**（Issue #214）：任何**调用 `set_lang` 的测试**都必须持 [`test_lock_lang`]。
    ///
    /// 为什么需要机械守卫：`LANG` 是进程级静态变量，`cargo test` 默认多线程并行。
    /// 一个**不持锁**的写者会从两个方向破坏并发测试——
    ///   ① 它的 `set_lang` 落进持锁测试的断言区间（读者读到错误语种）；
    ///   ② 持锁测试取锁时的「复位为 Zh」落进它的断言区间。
    /// 这类缺陷**不靠人眼发现**：它只在两个测试被调度到重叠时才红（实测 19/30 到 0/20
    /// 之间波动，取决于测试数量和线程数），漏一个写者就等于整把锁失效。
    ///
    /// 判据（文本级，**只扫描测试代码、只看代码文本**）：
    ///   · **先剥离**注释（`//`、`/* */`）与字符串字面量（`".."`）——顺序**必须**在切分之前，
    ///     否则注释里举例的 `set_lang`、守卫自测里当作夹具的源码字符串都会被当成真实调用；
    ///   · 扫描面 = `crates/shell-tui/src/**/*.rs` 里**首个** `#[cfg(test)]` **之后**的部分
    ///     （生产代码里调 `set_lang` 是正常的——cli 在 `tui_theme::init` 与
    ///     `/settings set lang` 两处靠它注入语言；那在 cli crate，不在本扫描面内）；
    ///   · 以 `#[test]` 切出每个测试函数体；
    ///   · 函数体含 `set_lang(` 且**不含** `test_lock_lang()` ⇒ 违规，指名报出；
    ///   · 扫描面为空 / 一个用例都切不出 ⇒ **判据失效**，按失败处理（fail-closed，
    ///     「没发现违规」在判据失效时没有意义）。
    ///
    /// **判据能力的验证方式**：守卫在健康仓库上只走「无违规」分支，若扫描逻辑本身
    /// 退化（正则写错、剥离失效、路径拼错），它会**恒绿**——等于没有守卫。故配套
    /// [`guard_detects_unlocked_writer_in_fixture`]：用合成夹具把「有违规」这条分支真实
    /// 跑一遍，并断言「注释里的 set_lang 不算写者」「只有生产代码 ⇒ 判据失效」。
    ///
    /// **诚实边界（不得读作「已穷尽」）**：本判据是**文本级**的，只抓「写 `set_lang`
    /// 却不持锁」这一种形态。它**不覆盖**：
    ///   (a) **读者**（断言中文文案却不持锁的测试）——这类测试不加锁只会在写者并发时红，
    ///       无法用「是否调 set_lang」机械判定。**当前状态：读者面已实测全部加锁**，
    ///       复核方法见下（探针法），但**新增**读者仍需人工加锁 + 评审把关；
    ///   (b) 经**包装函数**间接写语言（`fn set_ja() { set_lang(Lang::Ja) }` 再在测试里
    ///       调 `set_ja()`）——本判据只认测试体内的字面调用；
    ///   (c) 跨 crate（`cli` 的 `tui_style::LANG` 是**另一个**静态变量，由
    ///       `cli::tui_style::test_lock_globals` 管；两把锁互不相干，因 cargo 给每个
    ///       测试二进制独立进程）；
    ///   (d) 非 `#[test]` 的测试形态（`#[rstest]` 等宏生成的用例）——本仓未使用。
    ///
    /// **读者面怎么复核（Issue #214 用过的方法，可重复）**：静态推断不可靠
    /// （`"个"`、`"项"` 这类单字片段会把无关测试全捞进来）。可靠做法是**运行时观测**：
    /// 临时在 [`lang`] 里加一个 `thread_local` 一次性标记，首次被读时把
    /// `std::thread::current().name()`（cargo test 的线程名 = 测试全名）追加到临时文件；
    /// 跑一遍 `cargo test -p soxbot-shell-tui --lib`，得到「真的读了全局语言」的测试清单，
    /// 再与源码里含 `test_lock_lang()` 的测试做集合比对 ⇒ 差集必须为空。
    /// **用完立即删除探针**（它改的是生产函数，不得留在代码里）。
    /// 2026-11 实测：30 个读者全部持锁，差集为空。
    #[test]
    fn global_lang_writers_hold_lock() {
        use std::path::Path;

        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        assert_unlocked_writers_report(find_unlocked_writers(&src_dir));
    }

    /// 把 [`find_unlocked_writers`] 的结果转成断言（与真守卫、自测共用同一条报错口径）。
    ///
    /// 抽出来的原因：`Err` 分支（判据失效）在健康仓库里**永远不会触发**——若只在
    /// 真守卫里 `panic!`，这条 fail-closed 路径就没有任何测试能走到。把「判定 → 断言」
    /// 做成纯函数后，自测可以用夹具同时驱动 `Ok(违规)`、`Ok(空)`、`Err` 三条路径，
    /// 让「判据失效时必须失败」这件事**被测试证明**，而不是只写在注释里。
    fn assert_unlocked_writers_report(result: Result<Vec<String>, String>) {
        match result {
            Ok(violations) => assert!(
                violations.is_empty(),
                "以下测试调用了 set_lang 却未持 test_lock_lang()（进程级语言全局态 ⇒ 并行测试互踩，\
                 会随机变红且难以复现）：\n  {}\n修法：在测试体首行加 `let _lock = \
                 crate::strs::test_lock_lang();`（同模块内可省 `crate::strs::`）。",
                violations.join("\n  ")
            ),
            // 扫描面无效（空目录 / 切分判据失效）⇒ **不得**当作通过，直接判失败。
            Err(e) => panic!("守卫无法判定（不得当作通过）：{e}"),
        }
    }

    /// [`assert_unlocked_writers_report`] 的两条**失败**路径自测（用 `should_panic`）。
    ///
    /// 覆盖的是守卫的 fail-closed 语义本身：
    ///   · `Ok(有违规)` ⇒ 必须判失败（证明守卫抓到违规时真的会红）；
    ///   · `Err(..)`    ⇒ 必须判失败（证明「判据失效」不会被当成「无违规」放行）。
    #[test]
    #[should_panic(expected = "却未持 test_lock_lang()")]
    fn guard_report_fails_when_violation_found() {
        assert_unlocked_writers_report(Ok(vec!["x.rs::bad_case".to_string()]));
    }

    #[test]
    #[should_panic(expected = "守卫无法判定")]
    fn guard_report_fails_when_criteria_broken() {
        assert_unlocked_writers_report(Err("扫描面为空".to_string()));
    }

    /// **守卫的检测能力自测**（负例）：用**合成夹具**驱动 [`find_unlocked_writers`]，
    /// 断言它真的抓得到「写 `set_lang` 却不持锁」。
    ///
    /// 为什么必须有这一测：`global_lang_writers_hold_lock` 在健康仓库上只会走「无违规」
    /// 分支——若扫描逻辑本身失效（正则写错、切分判据退化、路径拼错），它会**恒绿**，
    /// 等于没有守卫。本测用夹具把「有违规」这条分支**真实跑一遍**，把恒真风险堵住。
    ///
    /// 夹具同时覆盖：嵌套目录递归、非 `.rs` 文件跳过、`#[test]` 后无 `fn` 的用例、
    /// 空扫描面（须报错而非静默通过）、目录不存在（须报错）。
    #[test]
    fn guard_detects_unlocked_writer_in_fixture() {
        // 夹具放系统临时目录，用 pid 隔离并发测试；用完删除。
        let dir = std::env::temp_dir().join(format!("soxbot-i214-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested")).expect("建夹具目录");

        // 违规夹具：调 set_lang 却不持锁。
        std::fs::write(
            dir.join("bad.rs"),
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn violating_case() {\n        set_lang(Lang::Ja);\n    }\n}\n",
        )
        .expect("写违规夹具");
        // 合规夹具（嵌套目录）：写 set_lang 且持锁 ⇒ 不报。
        std::fs::write(
            dir.join("nested/good.rs"),
            "#[cfg(test)]\nmod tests {\n    #[test]\n    fn ok_case() {\n        let _l = test_lock_lang();\n        set_lang(Lang::Ja);\n    }\n}\n",
        )
        .expect("写合规夹具");
        // 非 .rs 文件：扫描面只收 *.rs ⇒ 不参与（覆盖「非 .rs 跳过」分支）。
        std::fs::write(dir.join("nested/notes.txt"), "set_lang(Lang::Ja);").expect("写非 rs 夹具");
        // `#[test]` 之后没有 `fn`（覆盖 test_fn_name 的 None 分支 ⇒ 记 `<无法解析的用例>`）。
        std::fs::write(
            dir.join("nofn.rs"),
            "#[cfg(test)]\nmod tests {\n    #[test]\n    // 没有 fn\n    set_lang(Lang::En);\n}\n",
        )
        .expect("写无 fn 夹具");

        let found = find_unlocked_writers(&dir).expect("夹具目录应可扫描");
        assert_eq!(
            found,
            vec![
                "bad.rs::violating_case".to_string(),
                "nofn.rs::<无法解析的用例>".to_string(),
            ],
            "守卫必须抓到违规夹具（恒绿的守卫等于没有守卫）"
        );
        // 「这份清单交给断言入口必须红」由 `guard_report_fails_when_violation_found`
        // 用 `should_panic` 单独证明，这里不重复（也避免 catch_unwind 干扰 panic hook）。

        // 空扫描面 ⇒ Err（不得静默通过）。
        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).expect("建空目录");
        assert!(
            find_unlocked_writers(&empty).is_err(),
            "空扫描面必须报错，不得当作通过"
        );
        // 目录不存在 ⇒ Err（`read_dir` 失败分支）。
        assert!(
            find_unlocked_writers(&dir.join("does-not-exist")).is_err(),
            "目录不存在必须报错"
        );

        // 「有 .rs 但没有 `#[cfg(test)]`」⇒ 切不出用例 ⇒ Err（覆盖「无测试代码」的 continue
        // 分支 + 「0 用例」的 fail-closed 分支）。这证明：只放一个纯生产代码的文件，
        // 守卫不会误报「无违规」，而是明确说「判据失效」。
        let only_prod = dir.join("only_prod");
        std::fs::create_dir_all(&only_prod).expect("建纯生产代码目录");
        std::fs::write(only_prod.join("lib.rs"), "pub fn f() -> u8 { 1 }\n").expect("写生产夹具");
        assert!(
            find_unlocked_writers(&only_prod).is_err(),
            "只有生产代码、无测试 ⇒ 必须报「判据失效」，不得当作通过"
        );

        // 「只有注释里的 set_lang」⇒ 不是写者 ⇒ Ok(空)（证明注释剥离真的生效；
        // 若剥离失效，这里会被误报为违规）。
        let commented = dir.join("commented");
        std::fs::create_dir_all(&commented).expect("建注释夹具目录");
        std::fs::write(
            commented.join("c.rs"),
            "#[cfg(test)]\nmod tests {\n    // 例：set_lang(Lang::Ja);\n    #[test]\n    fn only_comment() {}\n}\n",
        )
        .expect("写注释夹具");
        assert!(
            find_unlocked_writers(&commented)
                .expect("应可扫描")
                .is_empty(),
            "注释里的 set_lang 不得被判为写者（剥离失效）"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 扫描一个源码目录，返回「调了 `set_lang` 却不持锁」的测试清单（`文件::用例名`）。
    ///
    /// 抽成独立函数是为了让**守卫的检测能力可被夹具验证**（见
    /// [`guard_detects_unlocked_writer_in_fixture`]）——守卫逻辑若内联在 `#[test]` 里，
    /// 就只能走「无违规」这一条路，无法证明它抓得到违规。
    ///
    /// 返回 `Err` 表示**判据失效**（扫描面为空 / 一个用例都没切出来）：这两种情况下
    /// 「没发现违规」没有意义，调用方必须当作失败处理（fail-closed）。
    fn find_unlocked_writers(src_dir: &std::path::Path) -> Result<Vec<String>, String> {
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        collect_rs_files(src_dir, &mut files);
        if files.is_empty() {
            return Err(format!("扫描面为空：{} 下没有 .rs", src_dir.display()));
        }

        let mut violations: Vec<String> = Vec::new();
        let mut scanned_tests = 0usize;
        for f in &files {
            let text = std::fs::read_to_string(f)
                .unwrap_or_else(|e| panic!("读不到 {}：{e}", f.display()));
            // 只扫测试代码：生产代码里 `set_lang` 是正当调用（cli 注入语言）。
            //
            // ★ 顺序很重要：**先剥离注释与字符串字面量，再切分 `#[test]`**。
            //   若先切分，守卫自测里的夹具字符串（其内容本身就是
            //   `#[cfg(test)] ... #[test] fn violating_case() { set_lang(..) }`）
            //   会被当成真实用例切出来 ⇒ 自我误报。剥离在前，夹具字符串整体消失，
            //   切分与判定就都只看真实代码。
            let code = strip_comments_and_strings(&text);
            let Some(test_part) = code.find("#[cfg(test)]").map(|i| &code[i..]) else {
                continue;
            };
            for body in split_test_bodies(test_part) {
                scanned_tests += 1;
                if body.contains("set_lang(") && !body.contains("test_lock_lang()") {
                    let name =
                        test_fn_name(&body).unwrap_or_else(|| "<无法解析的用例>".to_string());
                    violations.push(format!(
                        "{}::{name}",
                        f.strip_prefix(src_dir).unwrap_or(f).display()
                    ));
                }
            }
        }
        if scanned_tests == 0 {
            return Err("扫描到 0 个测试用例 ⇒ 切分判据失效".to_string());
        }
        Ok(violations)
    }

    /// 剔掉 `//` 行注释、`/* */` 块注释与 `".."` 字符串字面量。
    ///
    /// **诚实边界**：这是文本级近似，**不处理**原始字符串 `r".."`、字节串 `b".."`
    /// 与字符字面量 `'"'`。对本判据（只认 `set_lang(` 这一个调用）足够——那几种形态里
    /// 出现 `set_lang(` 时，它要么本就在字符串里（应被剔掉），要么是本仓未使用的写法。
    fn strip_comments_and_strings(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let mut chars = src.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '/' if chars.peek() == Some(&'/') => {
                    for x in chars.by_ref() {
                        if x == '\n' {
                            out.push(x);
                            break;
                        }
                    }
                }
                '/' if chars.peek() == Some(&'*') => {
                    chars.next();
                    let mut prev = ' ';
                    for x in chars.by_ref() {
                        if prev == '*' && x == '/' {
                            break;
                        }
                        prev = x;
                    }
                }
                '"' => {
                    // 吃到未转义的闭引号；`\\"` 的转义由 prev 判定跳过。
                    let mut prev = ' ';
                    for x in chars.by_ref() {
                        if prev != '\\' && x == '"' {
                            break;
                        }
                        prev = x;
                    }
                }
                other => out.push(other),
            }
        }
        out
    }

    /// 递归收集 `*.rs`（守卫扫描面；不引入 walkdir 依赖——本 crate 依赖白名单只有 protocol）。
    fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_rs_files(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }

    /// 按 `#[test]` 切出测试函数体（近似：切到下一个 `#[test]` 之前；够用于本判据）。
    fn split_test_bodies(test_src: &str) -> Vec<String> {
        test_src
            .split("#[test]")
            .skip(1)
            .map(str::to_string)
            .collect()
    }

    /// 从测试体里取函数名（`#[test]` 之后可能夹着 `#[should_panic]` 等属性）。
    fn test_fn_name(body: &str) -> Option<String> {
        let i = body.find("fn ")?;
        let rest = &body[i + 3..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        (!name.is_empty()).then_some(name)
    }
}
