//! CLI 解析（裁定 #2：手写，零新依赖——子命令与旗标少）。

/// `runtime` 子命令（§4.3 CLI 面）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeSub {
    Start,
    Status,
    Stop,
    Restart,
    Logs,
}

/// 解析结果（T9 面；执行循环属 T12/T10）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `--init`：生成配置（幂等）。
    Init,
    /// `-p "<goal>"` [-a]：非交互执行（装配侧；执行循环 → T12）。
    RunPrint { goal: String, auto_approve: bool },
    /// `runtime <sub>`。
    Runtime(RuntimeSub),
    /// 默认（无参）：启动 TUI（自动拉起 Runtime）。
    Tui,
    /// `--version` / `-V`。
    Version,
}

/// 解析错误（可操作文案由 Display 给出）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgsError {
    UnknownFlag(String),
    MissingGoal,
    MissingRuntimeSub,
    UnknownRuntimeSub(String),
}

impl std::fmt::Display for ArgsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArgsError::UnknownFlag(a) => write!(
                f,
                "未知参数：{a}——可用：--init / -p \"<目标>\" [-a] / runtime <start|status|stop|restart|logs> / --version；无参默认启动 TUI"
            ),
            ArgsError::MissingGoal => {
                write!(f, "-p 需要一个目标参数：soxbot -p \"<目标>\" [-a]")
            }
            ArgsError::MissingRuntimeSub => write!(
                f,
                "runtime 需要子命令：start | status | stop | restart | logs"
            ),
            ArgsError::UnknownRuntimeSub(s) => write!(
                f,
                "未知 runtime 子命令：{s}——可用：start | status | stop | restart | logs"
            ),
        }
    }
}

/// 解析参数（裁定 #2；第一个主 token 决定模式）。
pub fn parse_args<I>(args: I) -> Result<Command, ArgsError>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let argv: Vec<String> = args.into_iter().map(|a| a.as_ref().to_string()).collect();
    let mut it = argv.iter().peekable();
    let Some(first) = it.next() else {
        return Ok(Command::Tui); // 无参 = 默认 TUI
    };
    match first.as_str() {
        "--version" | "-V" => Ok(Command::Version),
        "--init" => {
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Init)
        }
        "-p" => {
            let Some(goal) = it.next() else {
                return Err(ArgsError::MissingGoal);
            };
            let mut auto_approve = false;
            for rest in it {
                if rest.as_str() == "-a" {
                    auto_approve = true;
                } else {
                    return Err(ArgsError::UnknownFlag(rest.clone()));
                }
            }
            Ok(Command::RunPrint {
                goal: goal.clone(),
                auto_approve,
            })
        }
        "runtime" => {
            let Some(sub) = it.next() else {
                return Err(ArgsError::MissingRuntimeSub);
            };
            let sub = match sub.as_str() {
                "start" => RuntimeSub::Start,
                "status" => RuntimeSub::Status,
                "stop" => RuntimeSub::Stop,
                "restart" => RuntimeSub::Restart,
                "logs" => RuntimeSub::Logs,
                other => return Err(ArgsError::UnknownRuntimeSub(other.to_string())),
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Runtime(sub))
        }
        other => Err(ArgsError::UnknownFlag(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全矩阵：主路径（裁定 #2）。
    #[test]
    fn primary_paths_parse() {
        assert_eq!(parse_args(["--init"]), Ok(Command::Init));
        assert_eq!(
            parse_args(["-p", "修复登录 bug"]),
            Ok(Command::RunPrint {
                goal: "修复登录 bug".into(),
                auto_approve: false
            })
        );
        assert_eq!(
            parse_args(["-p", "跑测试", "-a"]),
            Ok(Command::RunPrint {
                goal: "跑测试".into(),
                auto_approve: true
            })
        );
        assert_eq!(
            parse_args(["runtime", "start"]),
            Ok(Command::Runtime(RuntimeSub::Start))
        );
        assert_eq!(
            parse_args(["runtime", "status"]),
            Ok(Command::Runtime(RuntimeSub::Status))
        );
        assert_eq!(
            parse_args(Vec::<String>::new()),
            Ok(Command::Tui),
            "无参 = 默认 TUI"
        );
        assert_eq!(parse_args(["--version"]), Ok(Command::Version));
        assert_eq!(parse_args(["-V"]), Ok(Command::Version));
    }

    /// runtime 五子命令全解析（stop/restart/logs 语义归 T10，解析先行）。
    #[test]
    fn runtime_all_subs_parse() {
        for (lit, want) in [
            ("start", RuntimeSub::Start),
            ("status", RuntimeSub::Status),
            ("stop", RuntimeSub::Stop),
            ("restart", RuntimeSub::Restart),
            ("logs", RuntimeSub::Logs),
        ] {
            assert_eq!(
                parse_args(["runtime", lit]),
                Ok(Command::Runtime(want)),
                "{lit}"
            );
        }
    }

    /// 负例：未知 flag / -p 缺 goal / runtime 缺 sub / 未知 sub / --init 多参。
    #[test]
    fn negatives_are_actionable() {
        let e = parse_args(["--wat"]).expect_err("未知 flag");
        assert!(matches!(e, ArgsError::UnknownFlag(ref a) if a == "--wat"));
        assert!(e.to_string().contains("--init"), "{e}");
        let e = parse_args(["-p"]).expect_err("缺 goal");
        assert_eq!(e, ArgsError::MissingGoal);
        let e = parse_args(["runtime"]).expect_err("缺 sub");
        assert_eq!(e, ArgsError::MissingRuntimeSub);
        let e = parse_args(["runtime", "dance"]).expect_err("未知 sub");
        assert!(matches!(e, ArgsError::UnknownRuntimeSub(ref s) if s == "dance"));
        let e = parse_args(["--init", "extra"]).expect_err("--init 不收参数");
        assert!(matches!(e, ArgsError::UnknownFlag(_)));
    }
}
