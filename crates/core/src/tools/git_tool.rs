//! `git` 工具组（#120）：**只读**子命令白名单。
//!
//! 设计纪律：
//! - 子命令白名单（[`READONLY_SUBCOMMANDS`]），写操作（commit/push/checkout…）**一律拒**，
//!   并提示走 `bash` + 审批（写路径的防线不搬家）；
//! - 开关按子命令白名单（[`allowed_flags`]），其余以 `-` 开头的一律拒；
//! - `branch` 的位置参数会**创建/删除分支** ⇒ 不授权位置参数（只支持列举）；
//! - 参数以**数组**传给 `Command`（绝不拼 shell），杜绝注入；
//! - 路径受 workspace 沙箱约束；输出有上限（防上下文爆炸）。
//!
//! 只读 ⇒ 不走 bash 审批（与「读操作免审批」口径一致）；写操作仍走 `bash`。

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use super::error::{ToolError, ToolErrorCode, ToolErrorKind};
use super::sandbox::PathSandbox;

/// 输出上限（防上下文爆炸）。
const MAX_OUT: usize = 200_000;
/// 附加参数个数上限。
const MAX_ARGS: usize = 6;

#[derive(Debug, Deserialize)]
pub struct GitParams {
    /// 只读子命令（见 [`READONLY_SUBCOMMANDS`]）。
    pub subcommand: String,
    /// 附加参数（开关白名单 + 受限位置参数）。
    #[serde(default)]
    pub args: Vec<String>,
    /// 仓库内起始目录（相对 workspace；缺省 = workspace 根）。
    #[serde(default)]
    pub path: Option<String>,
}

/// 只读子命令白名单（写操作一律不在内）。
pub const READONLY_SUBCOMMANDS: [&str; 6] = ["status", "diff", "log", "show", "blame", "branch"];

/// 每子命令允许的开关（其余以 `-` 开头一律拒）。
#[must_use]
fn allowed_flags(sub: &str) -> &'static [&'static str] {
    match sub {
        "status" => &["--short", "--porcelain", "--branch"],
        "diff" => &[
            "--stat",
            "--cached",
            "--staged",
            "--name-only",
            "--no-color",
        ],
        "log" => &[
            "--oneline",
            "--stat",
            "--decorate",
            "--name-only",
            "--no-color",
        ],
        "show" => &["--stat", "--name-only", "--no-color"],
        "blame" => &["--no-color"],
        "branch" => &["--list", "-a", "-r", "--all", "--no-color"],
        _ => &[],
    }
}

/// 是否允许位置参数（ref/路径）。
///
/// `branch` 的位置参数会建/删分支，故**不授权**（只支持列举）。
#[must_use]
fn allows_positional(sub: &str) -> bool {
    matches!(sub, "diff" | "log" | "show" | "blame")
}

/// `git` 工具执行（只读；沙箱内）。缺省语种 = zh；生产走 [`execute_with`]（#169 T5-E）。
pub fn execute(sandbox: &PathSandbox, p: GitParams) -> Result<String, ToolError> {
    execute_with(sandbox, p, crate::i18n::Lang::Zh)
}

/// [`execute`] 的显式语种变体（#169 T5-E）：生产派发注入 `ctx.lang`。
pub fn execute_with(
    sandbox: &PathSandbox,
    p: GitParams,
    lang: crate::i18n::Lang,
) -> Result<String, ToolError> {
    let sub = p.subcommand.trim();
    if !READONLY_SUBCOMMANDS.contains(&sub) {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::GitSubNotAllowed {
                subcommand: sub.to_string(),
                allowed: READONLY_SUBCOMMANDS.join(" ").to_string(),
            },
        ));
    }
    if p.args.len() > MAX_ARGS {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::GitTooManyArgs {
                count: p.args.len().to_string(),
                max_args: MAX_ARGS.to_string(),
            },
        ));
    }
    let flags = allowed_flags(sub);
    let allow_pos = allows_positional(sub);
    // argv：`--no-pager` 先行；数组传参（不经 shell）。
    let mut argv: Vec<String> = vec!["--no-pager".into(), sub.to_string()];
    let mut i = 0usize;
    while i < p.args.len() {
        let a = p.args[i].trim().to_string();
        if a.starts_with('-') {
            // `-n <k>`（log 条数）特例：开关 + 紧随的十进制值。
            if a == "-n" {
                let Some(v) = p.args.get(i + 1) else {
                    return Err(ToolError::new(
                        ToolErrorCode::InvalidParams,
                        ToolErrorKind::GitNNeedsNumber,
                    ));
                };
                if !v.chars().all(|c| c.is_ascii_digit()) || v.is_empty() {
                    return Err(ToolError::new(
                        ToolErrorCode::InvalidParams,
                        ToolErrorKind::GitNNotNonNegative {
                            value: v.to_string(),
                        },
                    ));
                }
                argv.push("-n".into());
                argv.push(v.trim().to_string());
                i += 2;
                continue;
            }
            if a == "--" {
                // pathspec 分隔符：其后参数均为数据（数量仍受 MAX_ARGS 约束）。
                argv.push(a);
                i += 1;
                continue;
            }
            if !flags.contains(&a.as_str()) {
                return Err(ToolError::new(
                    ToolErrorCode::InvalidParams,
                    ToolErrorKind::GitFlagNotAllowed {
                        subcommand: sub.to_string(),
                        arg: a.to_string(),
                        allowed: if flags.is_empty() {
                            crate::i18n::Key::TlGitEmpty.get(lang).to_string()
                        } else {
                            flags.join(" ")
                        }
                        .to_string(),
                    },
                ));
            }
            argv.push(a);
        } else {
            if !allow_pos {
                return Err(ToolError::new(
                    ToolErrorCode::InvalidParams,
                    ToolErrorKind::GitPositionalRejected {
                        subcommand: sub.to_string(),
                        arg: a.to_string(),
                    },
                ));
            }
            argv.push(a);
        }
        i += 1;
    }
    let cwd = resolve_cwd(sandbox, p.path.as_deref())?;
    // 仓库前置检查（fail-closed：非仓库给出明确错误，而非 git 的原始噪声）。
    let probe = run_git(&["rev-parse".to_string(), "--git-dir".to_string()], &cwd)?;
    if !probe.ok {
        return Err(ToolError::new(
            ToolErrorCode::NotFound,
            ToolErrorKind::GitNotRepo {
                cwd: cwd.display().to_string(),
                detail: first_line(&probe.stderr).to_string(),
            },
        ));
    }
    let out = run_git(&argv, &cwd)?;
    if !out.ok {
        return Err(ToolError::new(
            ToolErrorCode::Io,
            ToolErrorKind::GitFailed {
                subcommand: sub.to_string(),
                detail: first_line(&out.stderr).to_string(),
            },
        ));
    }
    Ok(truncate(out.stdout, lang))
}

/// 起始目录：受沙箱约束；必须是已存在目录。
fn resolve_cwd(sandbox: &PathSandbox, path: Option<&str>) -> Result<PathBuf, ToolError> {
    let cwd = match path {
        Some(rel) => sandbox.ensure_inside(Path::new(rel))?,
        None => sandbox.root().to_path_buf(),
    };
    if !cwd.is_dir() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            ToolErrorKind::GitStartNotDir {
                cwd: cwd.display().to_string(),
            },
        ));
    }
    Ok(cwd)
}

struct GitOut {
    ok: bool,
    stdout: String,
    stderr: String,
}

/// 执行 git（数组参数；禁分页/禁交互提示——失败即降级，不挂死）。
fn run_git(args: &[String], cwd: &Path) -> Result<GitOut, ToolError> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| {
            ToolError::new(
                ToolErrorCode::Io,
                ToolErrorKind::GitRunFailed {
                    cwd: cwd.display().to_string(),
                    source: e.to_string(),
                },
            )
        })?;
    Ok(GitOut {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

fn first_line(s: &str) -> String {
    s.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or(crate::i18n::Key::TlGitNoStderr.get(crate::i18n::Lang::Zh))
        .to_string()
}

/// UTF-8 安全截断（超上限 + 标记）。
fn truncate(mut s: String, lang: crate::i18n::Lang) -> String {
    if s.len() > MAX_OUT {
        let mut end = MAX_OUT;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.push_str(&crate::i18n::Key::TlGitTruncated.render(lang, &[&MAX_OUT.to_string()]));
    }
    let trimmed = s.trim_end();
    if trimmed.is_empty() {
        crate::i18n::Key::TlGitNoOutput.get(lang).to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 建一个真实 git 仓库（提交首版）。
    fn repo() -> (tempfile::TempDir, PathSandbox) {
        let d = tempfile::tempdir().expect("tmpdir");
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(d.path())
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .output()
                .expect("git");
            assert!(out.status.success(), "git {args:?}: {:?}", out);
        };
        run(&["init", "-q"]);
        std::fs::write(d.path().join("a.txt"), "首行\n").expect("写");
        run(&["add", "a.txt"]);
        run(&["commit", "-q", "-m", "首提交"]);
        let s = PathSandbox::new(d.path()).expect("沙箱");
        (d, s)
    }

    fn p(sub: &str, args: &[&str]) -> GitParams {
        GitParams {
            subcommand: sub.to_string(),
            args: args.iter().map(|s| (*s).to_string()).collect(),
            path: None,
        }
    }

    /// #120 TC-AC1-1/AC-2-1/AC-3-1/AC-4-1：只读子命令均可用。
    #[test]
    fn t120_readonly_subcommands_work() {
        let (d, s) = repo();
        let out = execute(&s, p("status", &["--short"])).expect("status");
        assert!(out.contains("a.txt") || out.contains("无输出"), "{out}");
        std::fs::write(d.path().join("a.txt"), "改行\n").expect("改");
        let out = execute(&s, p("diff", &[])).expect("diff");
        assert!(out.contains("改行"), "{out}");
        let out = execute(&s, p("log", &["--oneline"])).expect("log");
        assert!(out.contains("首提交"), "{out}");
        let out = execute(&s, p("branch", &["--list"])).expect("branch");
        assert!(
            out.contains("无输出") || out.contains('m') || !out.is_empty(),
            "{out}"
        );
        let out = execute(&s, p("show", &["--stat"])).expect("show");
        assert!(out.contains("a.txt"), "{out}");
        let out = execute(&s, p("blame", &["a.txt"])).expect("blame");
        assert!(out.contains("首行") || out.contains("改行"), "{out}");
    }

    /// #120 TC-AC5-1：写子命令一律拒（并指向 bash + 审批）。
    #[test]
    fn t120_write_subcommands_rejected() {
        let (_d, s) = repo();
        for bad in ["commit", "push", "checkout", "reset", "rm"] {
            let e = execute(&s, p(bad, &[])).expect_err("写命令必拒");
            assert_eq!(e.code, ToolErrorCode::InvalidParams);
            assert!(
                e.message.message(crate::i18n::Lang::Zh).contains("bash")
                    && e.message.message(crate::i18n::Lang::Zh).contains("审批"),
                "{e}"
            );
        }
    }

    /// #120 TC-AC6-1：任意开关/位置参数（含注入串）被白名单拦截。
    #[test]
    fn t120_unknown_flags_and_injection_rejected() {
        let (_d, s) = repo();
        // 非白名单开关。
        let e = execute(&s, p("status", &["--upload-pack=evil"])).expect_err("未知开关必拒");
        assert!(
            e.message
                .message(crate::i18n::Lang::Zh)
                .contains("未授权开关"),
            "{e}"
        );
        // status 不接受位置参数（注入串以 `;` 开头）。
        let e2 = execute(&s, p("status", &["; rm -rf /"])).expect_err("位置参数必拒");
        assert!(
            e2.message
                .message(crate::i18n::Lang::Zh)
                .contains("不接受位置参数"),
            "{e2}"
        );
        // branch 位置参数（会创建分支）必须拒。
        let e3 = execute(&s, p("branch", &["新分支"])).expect_err("branch 位置参数必拒");
        assert!(
            e3.message
                .message(crate::i18n::Lang::Zh)
                .contains("只支持列举"),
            "{e3}"
        );
        // `-n` 缺值/非数字。
        let e4 = execute(&s, p("log", &["-n"])).expect_err("-n 缺值拒");
        assert!(
            e4.message.message(crate::i18n::Lang::Zh).contains("数字"),
            "{e4}"
        );
        let e5 = execute(&s, p("log", &["-n", "x"])).expect_err("-n 非数字拒");
        assert!(
            e5.message
                .message(crate::i18n::Lang::Zh)
                .contains("非负整数"),
            "{e5}"
        );
        // `-n <k>` 合法路径。
        let out = execute(&s, p("log", &["-n", "1", "--oneline"])).expect("log -n 1");
        assert!(out.contains("首提交"), "{out}");
        // 参数过多。
        let many: Vec<&str> = vec!["a"; MAX_ARGS + 1];
        let e6 = execute(&s, p("log", &many)).expect_err("参数过多");
        assert!(
            e6.message
                .message(crate::i18n::Lang::Zh)
                .contains("参数过多"),
            "{e6}"
        );
    }

    /// #120 TC-AC7-1：非 git 仓库 ⇒ 明确错误。
    #[test]
    fn t120_non_repo_reports_clearly() {
        let d = tempfile::tempdir().expect("tmpdir");
        let s = PathSandbox::new(d.path()).expect("沙箱");
        let e = execute(&s, p("status", &[])).expect_err("非仓库必报");
        assert_eq!(e.code, ToolErrorCode::NotFound);
        assert!(
            e.message
                .message(crate::i18n::Lang::Zh)
                .contains("非 git 仓库"),
            "{e}"
        );
    }

    /// #120 TC-AC9-1：路径越界 ⇒ 沙箱拒绝。
    #[test]
    fn t120_path_outside_rejected() {
        let (_d, s) = repo();
        let e = execute(
            &s,
            GitParams {
                subcommand: "status".into(),
                args: vec![],
                path: Some("../outside".into()),
            },
        )
        .expect_err("越界必拒");
        assert_eq!(e.code, ToolErrorCode::PathOutsideWorkspace);
    }

    /// #120 TC-AC8-1：输出上限截断（直接测截断器）。
    #[test]
    fn t120_output_truncated() {
        let big = "x".repeat(MAX_OUT + 100);
        let out = truncate(big, crate::i18n::Lang::Zh);
        assert!(out.contains("已截断"), "应标记");
        assert!(out.len() < MAX_OUT + 200);
        assert_eq!(truncate(String::new(), crate::i18n::Lang::Zh), "（无输出）");
    }
}
