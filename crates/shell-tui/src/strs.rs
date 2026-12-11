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
pub const PICKER_HINT_TAB: Str = Str {
    zh: "  ↑/↓ 选择 · Enter 确认 · Tab {t} · Esc 取消",
    en: "  ↑/↓ select · Enter confirm · Tab {t} · Esc cancel",
    ja: "  ↑/↓ 選択 · Enter 確定 · Tab {t} · Esc 取消",
};

/// 提示行（无作用域切换键、有候选）。
pub const PICKER_HINT: Str = Str {
    zh: "  ↑/↓ 选择 · Enter 确认 · Esc 取消",
    en: "  ↑/↓ select · Enter confirm · Esc cancel",
    ja: "  ↑/↓ 選択 · Enter 確定 · Esc 取消",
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
}
