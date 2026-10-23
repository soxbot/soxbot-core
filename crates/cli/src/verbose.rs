//! **#124 CLI-7** `--verbose`：启动期诊断行的**纯逻辑**（口径单点在这里）。
//!
//! 为什么放 lib 而不是 bin：`cargo llvm-cov` 也把 `src/main.rs` 计入覆盖率，而 bin 内的
//! 打印胶水**没有 lib 测试面**——把「算什么」放 lib（可测）、「往哪写」留 bin（两行），
//! 是既不改阈值也不动 `coverage-ignore.txt` 的正解（见 #124 CLI-7 台账）。
//!
//! 与 pi 的差异（如实登记）：pi 的 `--verbose` 是「覆盖 `quietStartup`」；本仓**没有**
//! startup 静默机制 ⇒ 本旗**只增不减**（不会关掉任何既有输出）。

use crate::args::UiFlags;
use soxbot_core::i18n::{Key, Lang};
use soxbot_runtime::config::Config;
use std::path::Path;

/// 生成 `--verbose` 的启动期诊断行（人读；**不改任何行为**）。
///
/// `extra` 是面相关的补充项（`-p` 面 = 目标长度；TUI 面 = 技能数），由调用方决定，
/// 避免本函数去猜各面持有什么；**键名也按语言取**（调用方传 `Key::…get(lang)`）。
///
/// # i18n（Epic #169 T3）
///
/// 行**形制**（`soxbot[verbose] …`、`=` 分隔）是机器可读的诊断格式，进表；
/// 三个**值**面（`面=`/`根=`/`渠道=`…）按语言取词。`审批=` 仍是枚举 `Debug` 形态
/// （`Auto` 等是标识符，同旗标名不翻译——与 `help.rs` 的 [`Text::Lit`](crate::help::Text)
/// 同口径）。
pub fn startup_lines(
    face: &str,
    config: &Config,
    root: &Path,
    theme: Option<&str>,
    offline: bool,
    extra: &[(&str, String)],
    lang: Lang,
) -> Vec<String> {
    let theme_text = theme.unwrap_or(Key::VerboseThemeProbed.get(lang));
    let root_text = root.display().to_string();
    let approval = format!("{:?}", config.approval.mode);
    let mut out = vec![
        Key::VerboseFaceRoot.render(lang, &[face, &root_text]),
        Key::VerboseProviderModelThinking.render(
            lang,
            &[
                &config.default_provider,
                &config.default_model,
                &config.default_thinking_level,
            ],
        ),
        Key::VerboseApprovalNet.render(
            lang,
            &[
                &approval,
                &config.net.enabled.to_string(),
                &offline.to_string(),
                &config.session_dir,
                theme_text,
            ],
        ),
    ];
    for (k, v) in extra {
        // 行形制三语同形（且无 CJK）⇒ 保留字面量，不进表（否则触发「三语互不相同」守卫）。
        out.push(format!("soxbot[verbose] {k}={v}"));
    }
    out
}

/// `-p` 面（**没有界面**）对「只影响 TUI」的旗**如实提示不生效**；无相关旗 ⇒ `None`（不刷噪声）。
///
/// 刻意不静默：静默会让人以为 `--theme` 在 `-p` 面生效了。
///
/// ★ 与其余面同款：`soxbot: ` 前缀含二进制名（机器标识符），由调用点拼。
pub fn ui_only_note(ui: &UiFlags, lang: Lang) -> Option<String> {
    ui.touches_ui_only()
        .then(|| Key::VerboseUiOnlyNote.get(lang).to_string())
}

/// `--offline` 落地：强制 `net.enabled=false`（覆盖盘上配置）。
/// 返回**是否真的改了**（旗没给、或原先已是 false ⇒ `false`）——供调用方按需报告。
pub fn apply_offline(config: &mut Config, offline: bool) -> bool {
    if offline && config.net.enabled {
        config.net.enabled = false;
        true
    } else {
        false
    }
}

/// 同 [`apply_offline`]，但**返回克隆**：供 `Arc<Config>` 持有方使用
/// （换 `Arc` 而非搞内部可变性；离线态是进程级的**最终生效值**，不写回盘）。
pub fn offline_config(config: &Config, offline: bool) -> Config {
    let mut c = config.clone();
    apply_offline(&mut c, offline);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 夹具 = `--init` 的规范 config.json 形状（`init.rs::config_json` 同源键名）；
    /// 用 `from_json_validated` 构造，顺带证明该形状可解析（不另造一份临时结构体字面量）。
    fn cfg() -> Config {
        Config::from_json_validated(
            r#"{
  "schema_version": 1,
  "defaultProvider": "prov",
  "defaultModel": "mod",
  "defaultThinkingLevel": "off",
  "sessionDir": "/tmp/s",
  "approval": { "mode": "ask" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "/tmp/l" }
}"#,
        )
        .expect("夹具可解析")
    }

    /// 关键状态逐项落到行里；`net.enabled` 与 `离线` 是**两个独立字段**
    ///（前者是最终生效值，后者是旗——`--offline` 时前者必为 false，但二者不合并成一行）。
    #[test]
    fn t124_cli7_verbose_lines_carry_resolved_state() {
        let mut c = cfg();
        c.net.enabled = false;
        let lines = startup_lines(
            "-p",
            &c,
            Path::new("/root"),
            None,
            true,
            &[(Key::VerboseKeyGoalChars.get(Lang::Zh), "3 字符".into())],
            Lang::Zh,
        );
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(
            lines[0].contains("面=-p") && lines[0].contains("/root"),
            "{lines:?}"
        );
        assert!(
            lines[1].contains("渠道=prov") && lines[1].contains("模型=mod"),
            "{lines:?}"
        );
        assert!(lines[2].contains("net.enabled=false"), "{lines:?}");
        assert!(lines[2].contains("离线=true"), "{lines:?}");
        assert!(lines[2].contains("主题=（TUI 探测）"), "{lines:?}");
        assert!(lines[3].contains("目标长度=3 字符"), "{lines:?}");
    }

    /// `-p` 面提示：**有** TUI-only 旗才提示（含 `--use-theme`），无旗不刷噪声。
    #[test]
    fn t124_cli7_ui_only_note_only_when_flag_present() {
        let parse = |args: &[&str]| match crate::args::parse_args(args).expect("解析") {
            crate::args::Command::RunPrint { ui, .. } => ui,
            _ => panic!("应 RunPrint"),
        };
        assert_eq!(ui_only_note(&parse(&["-p", "g"]), Lang::Zh), None);
        assert_eq!(
            ui_only_note(&parse(&["-p", "g", "--verbose"]), Lang::Zh),
            None
        );
        for args in [
            vec!["-p", "g", "--theme", "dark"],
            vec!["-p", "g", "--use-theme", "dark"],
            vec!["-p", "g", "--no-themes"],
            vec!["-p", "g", "--tui-mode", "fullscreen"],
        ] {
            let n = ui_only_note(&parse(&args), Lang::Zh).expect("应提示");
            assert!(n.contains("只影响 TUI 渲染"), "{n}");
        }
    }

    /// #169 T3：`--verbose` 启动行与 `-p` 面提示**跟随语言**（en/ja 面不得留中文）。
    ///
    /// `lang=zh` 面由 `t124_cli7_verbose_lines_carry_resolved_state` 逐字冻结（AC-10）。
    #[test]
    fn t169_verbose_lines_and_note_follow_the_language() {
        // 与 `core::i18n::messages::is_cjk` 同口径（只查汉字/假名，不查 `⇒`/`→` 类符号）。
        let cjk = |c: char| {
            matches!(c as u32,
                0x3040..=0x30ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff)
        };
        let c = cfg();
        // en 面：不得含 CJK（唯一的「应当纯英文」消费面）。
        // ★ ja 面**不能**按 CJK 判——日文合法使用汉字（`ルート`/`テーマ` 里就有），
        //   照抄成「ja 不得含 CJK」就是**假守卫**（与 `messages.rs`
        //   `english_face_has_no_cjk` 的登记同款）。ja 面改判「与 zh 面不同」。
        let en_lines = startup_lines(
            "tui",
            &c,
            Path::new("/r"),
            None,
            false,
            &[(Key::VerboseKeyRenderMode.get(Lang::En), "fullscreen".into())],
            Lang::En,
        );
        let en_joined = en_lines.join("\n");
        assert!(
            en_lines.iter().all(|l| !l.chars().any(cjk)),
            "en 面启动行不得含 CJK：{en_joined}"
        );
        assert!(
            en_joined.contains("render mode") && en_joined.contains("provider=prov"),
            "{en_joined}"
        );
        // ja 面：逐行与 zh 面不同（证明真的取日语词，而非回落中文）。
        let zh_lines = startup_lines(
            "tui",
            &c,
            Path::new("/r"),
            None,
            false,
            &[(Key::VerboseKeyRenderMode.get(Lang::Zh), "fullscreen".into())],
            Lang::Zh,
        );
        let ja_lines = startup_lines(
            "tui",
            &c,
            Path::new("/r"),
            None,
            false,
            &[(Key::VerboseKeyRenderMode.get(Lang::Ja), "fullscreen".into())],
            Lang::Ja,
        );
        assert_eq!(zh_lines.len(), ja_lines.len());
        for (z, j) in zh_lines.iter().zip(&ja_lines) {
            assert_ne!(z, j, "ja 面必须与 zh 面不同（否则是未翻译）：{z}");
        }
        assert!(ja_lines.join("\n").contains("テーマ"), "{ja_lines:?}");
        // 提示行同口径（en 面不得含 CJK）。
        let parse = |args: &[&str]| match crate::args::parse_args(args).expect("解析") {
            crate::args::Command::RunPrint { ui, .. } => ui,
            _ => panic!("应 RunPrint"),
        };
        let en = ui_only_note(&parse(&["-p", "g", "--theme", "dark"]), Lang::En).expect("应提示");
        assert!(!en.chars().any(cjk), "en 面提示不得含 CJK：{en}");
        assert!(en.contains("only affect TUI rendering"), "{en}");
    }

    /// `--offline` 落地三分支：旗未给不动 / 旗给了且原为 true ⇒ 改 + 报 true /
    /// 旗给了但已是 false ⇒ 报 false（幂等，不虚报「改了」）。
    #[test]
    fn t124_cli7_apply_offline_branches() {
        let mut c = cfg();
        assert!(c.net.enabled, "缺省应为 true（ADR-018）");
        assert!(!apply_offline(&mut c, false), "旗未给 ⇒ 不改");
        assert!(c.net.enabled);
        assert!(apply_offline(&mut c, true), "原先 true ⇒ 改并报 true");
        assert!(!c.net.enabled);
        assert!(!apply_offline(&mut c, true), "已是 false ⇒ 幂等报 false");
        // 克隆路径等价，且**不动原实例**
        let mut orig = cfg();
        orig.net.enabled = true;
        let off = offline_config(&orig, true);
        assert!(!off.net.enabled && orig.net.enabled, "克隆路径不得改原实例");
        assert!(offline_config(&orig, false).net.enabled);
    }

    /// TUI 面：主题名落行；`extra` 为空则不追加（行数随 `extra` 走，不塞占位）。
    #[test]
    fn t124_cli7_verbose_theme_and_empty_extra() {
        let c = cfg();
        let lines = startup_lines(
            "tui",
            &c,
            Path::new("/r"),
            Some("mine"),
            false,
            &[],
            Lang::Zh,
        );
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[2].contains("主题=mine"), "{lines:?}");
        assert!(lines[2].contains("离线=false"), "{lines:?}");
        // `net.enabled` 默认 true（ADR-018）⇒ 行里如实反映（不是硬编码）。
        assert!(
            lines[2].contains(&format!("net.enabled={}", c.net.enabled)),
            "{lines:?}"
        );
    }
}
