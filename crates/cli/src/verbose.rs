//! **#124 CLI-7** `--verbose`：启动期诊断行的**纯逻辑**（口径单点在这里）。
//!
//! 为什么放 lib 而不是 bin：`cargo llvm-cov` 也把 `src/main.rs` 计入覆盖率，而 bin 内的
//! 打印胶水**没有 lib 测试面**——把「算什么」放 lib（可测）、「往哪写」留 bin（两行），
//! 是既不改阈值也不动 `coverage-ignore.txt` 的正解（见 #124 CLI-7 台账）。
//!
//! 与 pi 的差异（如实登记）：pi 的 `--verbose` 是「覆盖 `quietStartup`」；本仓**没有**
//! startup 静默机制 ⇒ 本旗**只增不减**（不会关掉任何既有输出）。

use crate::args::UiFlags;
use soxbot_runtime::config::Config;
use std::path::Path;

/// 生成 `--verbose` 的启动期诊断行（人读；**不改任何行为**）。
///
/// `extra` 是面相关的补充项（`-p` 面 = 目标长度；TUI 面 = 技能数），由调用方决定，
/// 避免本函数去猜各面持有什么。
pub fn startup_lines(
    face: &str,
    config: &Config,
    root: &Path,
    theme: Option<&str>,
    offline: bool,
    extra: &[(&str, String)],
) -> Vec<String> {
    let mut out = vec![
        format!("soxbot[verbose] 面={face} 根={}", root.display()),
        format!(
            "soxbot[verbose] 渠道={} 模型={} 思考档位={}",
            config.default_provider, config.default_model, config.default_thinking_level
        ),
        format!(
            "soxbot[verbose] 审批={:?} net.enabled={} 离线={} 会话目录={} 主题={}",
            config.approval.mode,
            config.net.enabled,
            offline,
            config.session_dir,
            theme.unwrap_or("（TUI 探测）")
        ),
    ];
    for (k, v) in extra {
        out.push(format!("soxbot[verbose] {k}={v}"));
    }
    out
}

/// `-p` 面（**没有界面**）对「只影响 TUI」的旗**如实提示不生效**；无相关旗 ⇒ `None`（不刷噪声）。
///
/// 刻意不静默：静默会让人以为 `--theme` 在 `-p` 面生效了。
pub fn ui_only_note(ui: &UiFlags) -> Option<String> {
    ui.touches_ui_only().then(|| {
        "soxbot: 提示：--theme / --use-theme / --no-themes / --tui-mode 只影响 TUI 渲染；`-p` 面无界面 ⇒ 本次不生效"
            .to_string()
    })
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
            &[("目标长度", "3 字符".into())],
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
        assert_eq!(ui_only_note(&parse(&["-p", "g"])), None);
        assert_eq!(ui_only_note(&parse(&["-p", "g", "--verbose"])), None);
        for args in [
            vec!["-p", "g", "--theme", "dark"],
            vec!["-p", "g", "--use-theme", "dark"],
            vec!["-p", "g", "--no-themes"],
            vec!["-p", "g", "--tui-mode", "fullscreen"],
        ] {
            let n = ui_only_note(&parse(&args)).expect("应提示");
            assert!(n.contains("只影响 TUI 渲染"), "{n}");
        }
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
        let lines = startup_lines("tui", &c, Path::new("/r"), Some("mine"), false, &[]);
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
