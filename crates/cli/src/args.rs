//! CLI 解析（裁定 #2：手写，零新依赖——子命令与旗标少）。
//!
//! #99-T2：`--approval-policy <auto|ask|deny|deny-readonly>` 与 `--no-approve`
//! 加入 `-p` 面；优先级链与告警见 core `policy_from_flags`（S3 决策 A）。
use soxbot_runtime::ApprovalPolicy;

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
    /// `--init [--force] [--from-pi]`：生成/覆写/迁移配置（幂等基线不变）。
    Init { force: bool, from_pi: bool },
    /// `doctor [--export]`：环境自检 + 诊断包（#107-T4）。
    Doctor { export: bool },
    /// `--print-config-schema`：导出 config.json 全量 schema（#101-T4 AC-3）。
    PrintConfigSchema,
    /// `-p "<goal>"` [-a] [--no-approve] [--approval-policy <v>] [--role <name>]：非交互执行。
    RunPrint {
        goal: String,
        policy: ApprovalPolicy,
        role: Option<String>,
        /// 技能面旗（#107-T5）。
        skills: SkillFlags,
        /// MCP 旗面（#108-T3）。
        mcp: McpFlags,
        /// 输出面（#108-T4；缺省 json=现行为零变化）。
        mode: RunMode,
    },
    /// `runtime <sub>`。
    Runtime(RuntimeSub),
    /// `config <get|set|list|path|edit>`（#107-T1；操作逻辑居 runtime::config_ops——cli 零新依赖）。
    Config(ConfigAction),
    /// `install <source>`（#107-T2/T3；三源执行居 runtime::installer）。
    Install { source: String },
    /// `update <--all|--skills|--models|--self>`（#107-T3）。
    Update { target: UpdateTarget },
    /// 默认（无参）/ `--role <name>` / `--no-skills` / `--skill <path>`：启动 TUI。
    Tui {
        role: Option<String>,
        /// 技能面旗（#107-T5）。
        skills: SkillFlags,
        /// MCP 旗面（#108-T3）。
        mcp: McpFlags,
    },
    /// `--version` / `-V` / `-v`。
    Version,
    /// `-h` / `--help`（`topic=None` 为总览；`Some(name)` 为子命令帮助）。
    Help { topic: Option<String> },
}

/// `config` 子命令动作（#107-T1 S4 定稿：get/set/list/path/edit）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigAction {
    /// 读取点路径叶值（JSON 形输出；schema 外键 fail-closed）。
    Get(String),
    /// 写入点路径（JSON 字面量优先，失败按字面字符串）；先复验后原子落盘。
    Set(String, String),
    /// 全量键值平铺 + 警告段。
    List,
    /// 打印 config.json 绝对路径。
    Path,
    /// `$EDITOR` 编辑后复验（未设 EDITOR 诚实拒）。
    Edit,
}

/// `update` 目标（#107-T3：--all|--skills|--models|--self；缺目标 fail-closed）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateTarget {
    /// 全部：skills 重拉 + models 回显 + self 回显。
    All,
    /// 按 registry 重拉已安装技能。
    Skills,
    /// models.json 诚实回显（不覆写）。
    Models,
    /// self：版本 + 升级指引，零下载零执行。
    SelfUp,
}

/// 解析错误（可操作文案由 Display 给出）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgsError {
    UnknownFlag(String),
    MissingGoal,
    MissingRuntimeSub,
    UnknownRuntimeSub(String),
    /// `--approval-policy` 缺值。
    MissingPolicyValue,
    /// `--approval-policy` 值非法（值域：auto|ask|deny|deny-readonly）。
    UnknownPolicyValue(String),
}

impl std::fmt::Display for ArgsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArgsError::UnknownFlag(a) => write!(
                f,
                "未知参数：{a}——运行 `soxbot --help` 查看全部选项"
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
            ArgsError::MissingPolicyValue => {
                write!(
                    f,
                    "--approval-policy 缺值——可用：auto|ask|deny|deny-readonly"
                )
            }
            ArgsError::UnknownPolicyValue(v) => write!(
                f,
                "--approval-policy 值非法：{v}——可用：auto|ask|deny|deny-readonly"
            ),
        }
    }
}

/// 解析参数（裁定 #2；第一个主 token 决定模式）。
/// 技能面旗（#107-T5 S4：`--skill <path>` 可重复=附加根；`--no-skills`=禁用发现）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillFlags {
    /// `--no-skills`：SkillRoots 全空（发现禁用）。
    pub no_skills: bool,
    /// 附加根清单（追加于 user/workspace 之后）。
    pub extra: Vec<String>,
}

/// 输出面（#108-T4 S4：`--mode <json|rpc>` 仅 -p 面；`--mode tui` 仅 TUI 入口；
/// 与口互斥 fail-closed；缺省 json=现行为零变化）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RunMode {
    /// 事件流 stdout + 契约（现 RunPrint 投影语义——锁定）。
    #[default]
    Json,
    /// daemon 同源 envelope 帧（`[u32 BE length][protobuf]`·`soxbot_protocol::frame`）。
    Rpc,
}

/// MCP 旗面（#108-T3 S4：`--mcp <name=path>` 可重复=多 server；`--no-mcp`=整体禁用；
/// 二者互斥 fail-closed；name 走 F4 值域）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct McpFlags {
    /// `--no-mcp`：MCP 面整体禁用（发现+桥接全跳）。
    pub no_mcp: bool,
    /// server 规格（`name=path` 原样保存；spawn 与握手在消费侧——cmd 层）。
    pub servers: Vec<String>,
}

/// `--mcp <name=path>` 值校验并入列（#108-T3：`=` 必需·两端非空·name 走 F4 值域·
/// 与 `--no-mcp` 互斥 fail-closed）。
fn mcp_push(mcp: &mut McpFlags, val: &str) -> Result<(), ArgsError> {
    if mcp.no_mcp {
        return Err(ArgsError::UnknownFlag("--mcp 与 --no-mcp 互斥".into()));
    }
    let Some((name, path)) = val.split_once('=') else {
        return Err(ArgsError::UnknownFlag(format!(
            "--mcp 需要 name=path 形：{val}"
        )));
    };
    if name.is_empty() || path.is_empty() {
        return Err(ArgsError::UnknownFlag(format!(
            "--mcp name/path 均不得为空：{val}"
        )));
    }
    if !soxbot_core::provider::keychain::valid_credential_part(name) {
        return Err(ArgsError::UnknownFlag(format!(
            "--mcp name 值域违规（F4：[A-Za-z0-9._-]{{1,128}}）：{name}"
        )));
    }
    mcp.servers.push(val.to_string());
    Ok(())
}

/// `--no-mcp` 置位（与已列 server 互斥 fail-closed）。
fn mcp_disable(mcp: &mut McpFlags) -> Result<(), ArgsError> {
    if !mcp.servers.is_empty() {
        return Err(ArgsError::UnknownFlag("--no-mcp 与 --mcp 互斥".into()));
    }
    mcp.no_mcp = true;
    Ok(())
}

/// TUI 入口旗解析（#107-T5）：首 token 已定为 TUI 面；旗可任意组合，未知旗一律拒
/// （行为收紧登记：旧版 `--role` 后的未知旗被静默吞）。
fn parse_tui_flags(
    first: &str,
    it: &mut std::iter::Peekable<std::slice::Iter<'_, String>>,
) -> Result<(Option<String>, SkillFlags, McpFlags), ArgsError> {
    let mut role: Option<String> = None;
    let mut flags = SkillFlags::default();
    let mut mcp = McpFlags::default();
    let mut tokens: Vec<String> = vec![first.to_string()];
    tokens.extend(it.cloned());
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i].clone();
        match t.as_str() {
            "--role" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag("--role 缺值".into()));
                };
                role = Some(v.clone());
            }
            s if s.starts_with("--role=") => role = Some(s["--role=".len()..].to_string()),
            "--no-skills" => flags.no_skills = true,
            "--skill" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag("--skill 缺值".into()));
                };
                flags.extra.push(v.clone());
            }
            s if s.starts_with("--skill=") => {
                flags.extra.push(s["--skill=".len()..].to_string());
            }
            "--mcp" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag("--mcp 缺值".into()));
                };
                mcp_push(&mut mcp, v)?;
            }
            s if s.starts_with("--mcp=") => mcp_push(&mut mcp, &s["--mcp=".len()..])?,
            "--no-mcp" => mcp_disable(&mut mcp)?,
            "--mode" => {
                i += 1;
                let Some(v) = tokens.get(i) else {
                    return Err(ArgsError::UnknownFlag("--mode 缺值".into()));
                };
                if v != "tui" {
                    return Err(ArgsError::UnknownFlag(format!(
                        "--mode {v} 仅 -p 面（TUI 入口只收 tui）"
                    )));
                }
            }
            s if s.starts_with("--mode=") => {
                let raw = &s["--mode=".len()..];
                if raw != "tui" {
                    return Err(ArgsError::UnknownFlag(format!(
                        "--mode {raw} 仅 -p 面（TUI 入口只收 tui）"
                    )));
                }
            }
            other => return Err(ArgsError::UnknownFlag(other.to_string())),
        }
        i += 1;
    }
    Ok((role, flags, mcp))
}

pub fn parse_args<I>(args: I) -> Result<Command, ArgsError>
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let argv: Vec<String> = args.into_iter().map(|a| a.as_ref().to_string()).collect();
    // 帮助优先（#124 CLI-2）：任一位置出现 -h/--help ⇒ 帮助（子命令面给该子命令的帮助）。
    if argv.iter().any(|a| a == "-h" || a == "--help") {
        let topic = match argv.first().map(String::as_str) {
            Some("runtime") => Some("runtime"),
            Some("doctor") => Some("doctor"),
            Some("config") => Some("config"),
            Some("install") => Some("install"),
            Some("update") => Some("update"),
            Some("--init") => Some("init"),
            _ => None,
        };
        return Ok(Command::Help {
            topic: topic.map(str::to_string),
        });
    }
    let mut it = argv.iter().peekable();
    let Some(first) = it.next() else {
        return Ok(Command::Tui {
            role: None,
            skills: SkillFlags::default(),
            mcp: McpFlags::default(),
        }); // 无参 = 默认 TUI
    };
    // TUI 入口旗（#107-T5）：--role / --no-skills / --skill 可任意组合进 TUI。
    if matches!(
        first.as_str(),
        "--role" | "--no-skills" | "--skill" | "--mcp" | "--no-mcp" | "--mode"
    ) || first.starts_with("--role=")
        || first.starts_with("--skill=")
        || first.starts_with("--mcp=")
        || first.starts_with("--mode=")
    {
        let (role, skills, mcp) = parse_tui_flags(first, &mut it)?;
        return Ok(Command::Tui { role, skills, mcp });
    }
    match first.as_str() {
        "--version" | "-V" | "-v" => Ok(Command::Version),
        "--init" => {
            let mut force = false;
            let mut from_pi = false;
            for extra in it.by_ref() {
                match extra.as_str() {
                    "--force" => force = true,
                    "--from-pi" => from_pi = true,
                    other => return Err(ArgsError::UnknownFlag(other.to_string())),
                }
            }
            Ok(Command::Init { force, from_pi })
        }
        "doctor" => {
            let mut export = false;
            for extra in it.by_ref() {
                match extra.as_str() {
                    "--export" => export = true,
                    other => return Err(ArgsError::UnknownFlag(other.to_string())),
                }
            }
            Ok(Command::Doctor { export })
        }
        "--print-config-schema" => {
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::PrintConfigSchema)
        }
        "-p" | "--print" => {
            let Some(goal) = it.next() else {
                return Err(ArgsError::MissingGoal);
            };
            let mut auto_approve = false;
            let mut no_approve = false;
            // 同旗标重复给值 ⇒ 取先出现者 + 告警（S3 决策 A 的「同级」语义）。
            let mut explicit: Option<ApprovalPolicy> = None;
            let mut role: Option<String> = None;
            let mut skills = SkillFlags::default();
            let mut mcp = McpFlags::default();
            let mut out_mode = RunMode::Json;
            while let Some(rest) = it.next() {
                match rest.as_str() {
                    "-a" => auto_approve = true,
                    "--no-approve" => no_approve = true,
                    "--no-skills" => skills.no_skills = true,
                    "--skill" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag("--skill 缺值".into()));
                        };
                        skills.extra.push(v.clone());
                    }
                    "--mcp" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag("--mcp 缺值".into()));
                        };
                        mcp_push(&mut mcp, v)?;
                    }
                    v if v.starts_with("--mcp=") => {
                        mcp_push(&mut mcp, &v["--mcp=".len()..])?;
                    }
                    "--no-mcp" => mcp_disable(&mut mcp)?,
                    "--mode" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag("--mode 缺值".into()));
                        };
                        out_mode = match v.as_str() {
                            "json" => RunMode::Json,
                            "rpc" => RunMode::Rpc,
                            "tui" => {
                                return Err(ArgsError::UnknownFlag(
                                    "--mode tui 与 -p 互斥（-p 面只收 json|rpc）".into(),
                                ));
                            }
                            other => {
                                return Err(ArgsError::UnknownFlag(format!(
                                    "--mode 未知值：{other}（json|rpc）"
                                )));
                            }
                        };
                    }
                    v if v.starts_with("--mode=") => {
                        let raw = &v["--mode=".len()..];
                        out_mode = match raw {
                            "json" => RunMode::Json,
                            "rpc" => RunMode::Rpc,
                            "tui" => {
                                return Err(ArgsError::UnknownFlag(
                                    "--mode tui 与 -p 互斥（-p 面只收 json|rpc）".into(),
                                ));
                            }
                            other => {
                                return Err(ArgsError::UnknownFlag(format!(
                                    "--mode 未知值：{other}（json|rpc）"
                                )));
                            }
                        };
                    }
                    "--role" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::UnknownFlag("--role 缺值".into()));
                        };
                        if role.is_some() {
                            eprintln!("警告：--role 重复给值，取先出现者；忽略 {v}");
                        } else {
                            role = Some(v.to_string());
                        }
                    }
                    v if v.starts_with("--role=") => {
                        let value = v["--role=".len()..].to_string();
                        if role.is_some() {
                            eprintln!("警告：--role 重复给值，取先出现者；忽略 {value}");
                        } else {
                            role = Some(value);
                        }
                    }
                    "--approval-policy" => {
                        let Some(v) = it.next() else {
                            return Err(ArgsError::MissingPolicyValue);
                        };
                        let Some(p) = ApprovalPolicy::parse(v) else {
                            return Err(ArgsError::UnknownPolicyValue(v.clone()));
                        };
                        if explicit.is_some() {
                            eprintln!("警告：--approval-policy 重复给值，取先出现者；忽略 {v}");
                        } else {
                            explicit = Some(p);
                        }
                    }
                    v if v.starts_with("--approval-policy=") => {
                        let value = &v["--approval-policy=".len()..];
                        let Some(p) = ApprovalPolicy::parse(value) else {
                            return Err(ArgsError::UnknownPolicyValue(value.into()));
                        };
                        if explicit.is_some() {
                            eprintln!("警告：--approval-policy 重复给值，取先出现者；忽略 {value}");
                        } else {
                            explicit = Some(p);
                        }
                    }
                    other => return Err(ArgsError::UnknownFlag(other.to_string())),
                }
            }
            let (mode, warnings) = soxbot_core::tools::approval::policy_from_flags(
                explicit.map(ApprovalPolicy::to_mode),
                auto_approve,
                no_approve,
                true, // -p 面恒非交互
            );
            for w in &warnings {
                eprintln!("警告：{w}");
            }
            Ok(Command::RunPrint {
                goal: goal.clone(),
                policy: ApprovalPolicy::from_mode(mode),
                role,
                skills,
                mcp,
                mode: out_mode,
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
        "install" => {
            let Some(source) = it.next() else {
                return Err(ArgsError::UnknownFlag(
                    "install 需要源（path:|git:|npm:）".into(),
                ));
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Install {
                source: source.clone(),
            })
        }
        "update" => {
            let Some(flag) = it.next() else {
                return Err(ArgsError::UnknownFlag(
                    "update 需要目标：--all|--skills|--models|--self".into(),
                ));
            };
            let target = match flag.as_str() {
                "--all" => UpdateTarget::All,
                "--skills" => UpdateTarget::Skills,
                "--models" => UpdateTarget::Models,
                "--self" => UpdateTarget::SelfUp,
                other => {
                    return Err(ArgsError::UnknownFlag(format!(
                        "update 目标未知：{other}（可用 --all|--skills|--models|--self）"
                    )));
                }
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Update { target })
        }
        "config" => {
            let Some(sub) = it.next() else {
                return Err(ArgsError::UnknownFlag(
                    "config 需要子命令：get|set|list|path|edit".into(),
                ));
            };
            let action = match sub.as_str() {
                "get" => {
                    let Some(key) = it.next() else {
                        return Err(ArgsError::UnknownFlag("config get 需要键名".into()));
                    };
                    ConfigAction::Get(key.clone())
                }
                "set" => {
                    let Some(key) = it.next() else {
                        return Err(ArgsError::UnknownFlag("config set 需要键名".into()));
                    };
                    let Some(value) = it.next() else {
                        return Err(ArgsError::UnknownFlag("config set 需要值".into()));
                    };
                    ConfigAction::Set(key.clone(), value.clone())
                }
                "list" => ConfigAction::List,
                "path" => ConfigAction::Path,
                "edit" => ConfigAction::Edit,
                other => {
                    return Err(ArgsError::UnknownFlag(format!(
                        "config 子命令未知：{other}（可用 get|set|list|path|edit）"
                    )));
                }
            };
            if let Some(extra) = it.next() {
                return Err(ArgsError::UnknownFlag(extra.clone()));
            }
            Ok(Command::Config(action))
        }
        other => Err(ArgsError::UnknownFlag(other.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #106-T7：dispatch 臂矩阵——version/init/schema/policy/runtime/负例（进程内）。
    #[test]
    fn dispatch_arms_matrix() {
        use soxbot_runtime::ApprovalPolicy;
        assert_eq!(parse_args(["--version"]), Ok(Command::Version));
        assert_eq!(parse_args(["-V"]), Ok(Command::Version));
        assert_eq!(
            parse_args(["--init"]),
            Ok(Command::Init {
                force: false,
                from_pi: false,
            })
        );
        assert_eq!(
            parse_args(["--init", "多余"]),
            Err(ArgsError::UnknownFlag("多余".into()))
        );
        assert_eq!(
            parse_args(["--print-config-schema"]),
            Ok(Command::PrintConfigSchema)
        );
        assert_eq!(
            parse_args(["--print-config-schema", "多余"]),
            Err(ArgsError::UnknownFlag("多余".into()))
        );
        assert_eq!(parse_args(["-p"]), Err(ArgsError::MissingGoal));
        assert_eq!(
            parse_args(["-p", "目标", "-a"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        assert_eq!(
            parse_args(["-p", "目标", "--no-approve"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Deny,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        assert_eq!(
            parse_args(["-p", "目标", "--approval-policy"]),
            Err(ArgsError::MissingPolicyValue)
        );
        assert_eq!(
            parse_args(["--init", "--force"]),
            Ok(Command::Init {
                force: true,
                from_pi: false,
            })
        );
        assert_eq!(
            parse_args(["--init", "--from-pi"]),
            Ok(Command::Init {
                force: false,
                from_pi: true,
            })
        );
        assert_eq!(
            parse_args(["--init", "--force", "--from-pi"]),
            Ok(Command::Init {
                force: true,
                from_pi: true,
            })
        );
        assert_eq!(
            parse_args(["doctor"]),
            Ok(Command::Doctor { export: false })
        );
        assert_eq!(
            parse_args(["doctor", "--export"]),
            Ok(Command::Doctor { export: true })
        );
        assert_eq!(
            parse_args(["--wat"]),
            Err(ArgsError::UnknownFlag("--wat".into()))
        );
    }

    /// #107-T5 TC-D2-7：TUI 技能旗面——可重复附加根/禁用发现/等号形/缺值拒/收紧登记。
    #[test]
    fn tui_skill_flags_matrix() {
        assert_eq!(
            parse_args(["--skill", "a", "--skill", "b"]),
            Ok(Command::Tui {
                role: None,
                skills: SkillFlags {
                    no_skills: false,
                    extra: vec!["a".into(), "b".into()],
                },
                mcp: McpFlags::default(),
            })
        );
        assert_eq!(
            parse_args(["--skill=dir"]),
            Ok(Command::Tui {
                role: None,
                skills: SkillFlags {
                    no_skills: false,
                    extra: vec!["dir".into()],
                },
                mcp: McpFlags::default(),
            })
        );
        assert_eq!(
            parse_args(["--no-skills", "--role", "r"]),
            Ok(Command::Tui {
                role: Some("r".into()),
                skills: SkillFlags {
                    no_skills: true,
                    extra: vec![],
                },
                mcp: McpFlags::default(),
            })
        );
        assert_eq!(
            parse_args(["--skill"]),
            Err(ArgsError::UnknownFlag("--skill 缺值".into()))
        );
        // 行为收紧（登记 #107）：TUI 旗循环内未知旗一律拒（旧版静默吞）。
        assert_eq!(
            parse_args(["--role", "r", "--wat"]),
            Err(ArgsError::UnknownFlag("--wat".into()))
        );
        assert_eq!(
            parse_args(["-p", "目标", "--skill", "d", "--no-skills"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Deny,
                role: None,
                skills: SkillFlags {
                    no_skills: true,
                    extra: vec!["d".into()],
                },
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
    }

    /// #107-T1：config 子命令解析面——五动作 + 负例（缺子命令/未知/缺键/缺值/多余参）。
    #[test]
    fn config_action_parse_matrix() {
        assert_eq!(
            parse_args(["config", "get", "defaultModel"]),
            Ok(Command::Config(ConfigAction::Get("defaultModel".into())))
        );
        assert_eq!(
            parse_args(["config", "set", "defaultModel", "gpt-x"]),
            Ok(Command::Config(ConfigAction::Set(
                "defaultModel".into(),
                "gpt-x".into()
            )))
        );
        assert_eq!(
            parse_args(["config", "list"]),
            Ok(Command::Config(ConfigAction::List))
        );
        assert_eq!(
            parse_args(["config", "path"]),
            Ok(Command::Config(ConfigAction::Path))
        );
        assert_eq!(
            parse_args(["config", "edit"]),
            Ok(Command::Config(ConfigAction::Edit))
        );
        assert!(
            parse_args(["config"])
                .unwrap_err()
                .to_string()
                .contains("需要子命令")
        );
        assert!(
            parse_args(["config", "wat"])
                .unwrap_err()
                .to_string()
                .contains("子命令未知")
        );
        assert!(
            parse_args(["config", "get"])
                .unwrap_err()
                .to_string()
                .contains("需要键名")
        );
        assert!(
            parse_args(["config", "set", "k"])
                .unwrap_err()
                .to_string()
                .contains("需要值")
        );
        assert!(
            parse_args(["config", "list", "多余"])
                .unwrap_err()
                .to_string()
                .contains("多余")
        );
    }

    /// #107-T2：install 源解析面——path 源 + 缺源/多余参负例（git/npm 值域在 installer 测）。
    #[test]
    fn install_source_parse_matrix() {
        assert_eq!(
            parse_args(["install", "path:/tmp/sk"]),
            Ok(Command::Install {
                source: "path:/tmp/sk".into()
            })
        );
        assert!(
            parse_args(["install"])
                .unwrap_err()
                .to_string()
                .contains("需要源")
        );
        assert!(
            parse_args(["install", "path:/x", "多余"])
                .unwrap_err()
                .to_string()
                .contains("多余")
        );
    }

    /// #107-T3：update 目标解析——四 flag + 缺目标/未知/多余参负例。
    #[test]
    fn update_target_parse_matrix() {
        assert_eq!(
            parse_args(["update", "--skills"]),
            Ok(Command::Update {
                target: UpdateTarget::Skills
            })
        );
        assert_eq!(
            parse_args(["update", "--all"]),
            Ok(Command::Update {
                target: UpdateTarget::All
            })
        );
        assert!(
            parse_args(["update"])
                .unwrap_err()
                .to_string()
                .contains("需要目标")
        );
        assert!(
            parse_args(["update", "--wat"])
                .unwrap_err()
                .to_string()
                .contains("目标未知")
        );
        assert!(
            parse_args(["update", "--self", "多余"])
                .unwrap_err()
                .to_string()
                .contains("多余")
        );
    }

    /// #106-T6：--role 解析面——裸启 / 等号形 / -p 循环内首值优先 / 缺值 fail-closed。
    #[test]
    fn role_flag_parse_matrix() {
        assert_eq!(
            parse_args(["--role", "architect"]),
            Ok(Command::Tui {
                role: Some("architect".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
            })
        );
        assert_eq!(
            parse_args(["--role=architect"]),
            Ok(Command::Tui {
                role: Some("architect".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
            })
        );
        assert_eq!(
            parse_args(["--role"]),
            Err(ArgsError::UnknownFlag("--role 缺值".into()))
        );
        assert_eq!(
            parse_args(["-p", "目标", "--role", "architect"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Deny,
                role: Some("architect".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
    }

    /// #106-T6：-p 循环内 --role 重复给值 ⇒ 首值优先（S3 同级语义）。
    #[test]
    fn role_flag_duplicate_first_wins() {
        assert_eq!(
            parse_args(["-p", "目标", "--role", "a", "--role", "b"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Deny,
                role: Some("a".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        assert_eq!(
            parse_args(["-p", "目标", "--role=a", "--role", "b"]),
            Ok(Command::RunPrint {
                goal: "目标".into(),
                policy: ApprovalPolicy::Deny,
                role: Some("a".into()),
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
    }

    /// 全矩阵：主路径（裁定 #2）。
    #[test]
    fn primary_paths_parse() {
        assert_eq!(
            parse_args(["--init"]),
            Ok(Command::Init {
                force: false,
                from_pi: false,
            })
        );
        assert_eq!(
            parse_args(["-p", "修复登录 bug"]),
            Ok(Command::RunPrint {
                goal: "修复登录 bug".into(),
                policy: ApprovalPolicy::Deny,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        assert_eq!(
            parse_args(["-p", "跑测试", "-a"]),
            Ok(Command::RunPrint {
                goal: "跑测试".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        assert_eq!(
            parse_args(["-p", "任务", "--no-approve"]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::Deny,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        assert_eq!(
            parse_args(["-p", "任务", "--approval-policy", "deny-readonly"]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::DenyReadonly,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        assert_eq!(
            parse_args(["-p", "任务", "--approval-policy=auto"]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        // 显式策略级联覆盖 -a（决策 A）。
        assert_eq!(
            parse_args(["-p", "任务", "-a", "--approval-policy", "deny"]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::Deny,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        assert!(matches!(
            parse_args(["-p", "任务", "--approval-policy", "yolo"]),
            Err(ArgsError::UnknownPolicyValue(_))
        ));
        assert!(matches!(
            parse_args(["-p", "任务", "--approval-policy"]),
            Err(ArgsError::MissingPolicyValue)
        ));
        // 重复给值：取先出现者（警告走 stderr，结果取 auto）。
        assert_eq!(
            parse_args([
                "-p",
                "任务",
                "--approval-policy",
                "auto",
                "--approval-policy",
                "deny"
            ]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        // 错误 Display 文案（面板可读性；各行覆盖）。
        assert!(
            parse_args(["-p"])
                .unwrap_err()
                .to_string()
                .contains("需要一个目标")
        );
        assert!(
            parse_args(["runtime"])
                .unwrap_err()
                .to_string()
                .contains("runtime 需要子命令")
        );
        assert!(
            parse_args(["runtime", "wat"])
                .unwrap_err()
                .to_string()
                .contains("未知 runtime 子命令")
        );
        assert!(
            parse_args(["-p", "x", "--wat"])
                .unwrap_err()
                .to_string()
                .contains("未知参数")
        );
        assert!(
            parse_args(["-p", "x", "--approval-policy"])
                .unwrap_err()
                .to_string()
                .contains("缺值")
        );
        assert!(
            parse_args(["-p", "x", "--approval-policy=oops"])
                .unwrap_err()
                .to_string()
                .contains("值非法")
        );
        // = 形式重复：取先出现者（警告走 stderr）。
        assert_eq!(
            parse_args([
                "-p",
                "任务",
                "--approval-policy=auto",
                "--approval-policy=deny"
            ]),
            Ok(Command::RunPrint {
                goal: "任务".into(),
                policy: ApprovalPolicy::Auto,
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
                mode: RunMode::Json,
            })
        );
        // runtime 子命令多余参数 ⇒ UnknownFlag。
        assert!(matches!(
            parse_args(["runtime", "start", "extra"]),
            Err(ArgsError::UnknownFlag(_))
        ));
        // = 形式非法值。
        assert!(matches!(
            parse_args(["-p", "任务", "--approval-policy=oops"]),
            Err(ArgsError::UnknownPolicyValue(_))
        ));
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
            Ok(Command::Tui {
                role: None,
                skills: SkillFlags::default(),
                mcp: McpFlags::default(),
            }),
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
        assert!(e.to_string().contains("--help"), "{e}");
        let e = parse_args(["-p"]).expect_err("缺 goal");
        assert_eq!(e, ArgsError::MissingGoal);
        let e = parse_args(["runtime"]).expect_err("缺 sub");
        assert_eq!(e, ArgsError::MissingRuntimeSub);
        let e = parse_args(["runtime", "dance"]).expect_err("未知 sub");
        assert!(matches!(e, ArgsError::UnknownRuntimeSub(ref s) if s == "dance"));
        let e = parse_args(["--init", "extra"]).expect_err("--init 不收参数");
        assert!(matches!(e, ArgsError::UnknownFlag(_)));
    }

    /// #108-T3 TC-D3-3/4：--mcp 旗面矩阵——形/可重复/互斥双向/F4 name/缺值缺形。
    /// #108-T8：mcp_push/mcp_disable 错误臂矩阵（互斥双向·缺 =·空段·F4 值域·超长）。
    #[test]
    fn t8_mcp_push_error_arms_matrix() {
        // 缺 =。
        let e = parse_args(["--mcp", "a"]).expect_err("缺 = 拒");
        assert!(format!("{e:?}").contains("name=path"), "{e:?}");
        // 空 name。
        let e = parse_args(["--mcp", "=p"]).expect_err("空 name 拒");
        assert!(format!("{e:?}").contains("均不得为空"), "{e:?}");
        // 空 path。
        let e = parse_args(["--mcp", "a="]).expect_err("空 path 拒");
        assert!(format!("{e:?}").contains("均不得为空"), "{e:?}");
        // F4 值域（空格 + 非法字符）。
        let e = parse_args(["--mcp", "bad name=/p"]).expect_err("F4 拒");
        assert!(format!("{e:?}").contains("值域违规"), "{e:?}");
        // 超长 name（>128）。
        let long = format!("{}=/p", "x".repeat(129));
        let e = parse_args(["--mcp", long.as_str()]).expect_err("超长拒");
        assert!(format!("{e:?}").contains("值域违规"), "{e:?}");
        // 互斥：先 --mcp 后 --no-mcp。
        let e = parse_args(["--mcp", "a=/p", "--no-mcp"]).expect_err("互斥拒");
        assert!(format!("{e:?}").contains("--no-mcp 与 --mcp 互斥"), "{e:?}");
        // 互斥：先 --no-mcp 后 --mcp。
        let e = parse_args(["--no-mcp", "--mcp", "a=/p"]).expect_err("互斥拒");
        assert!(format!("{e:?}").contains("--mcp 与 --no-mcp 互斥"), "{e:?}");
    }

    /// #108-T8：缺值/未知旗/=-形/-重复 七臂矩阵（双面）。
    #[test]
    fn t8_missing_value_and_unknown_flag_arms() {
        // TUI 面：--mode 缺值 + 未知旗。
        let e = parse_args(["--mode"]).expect_err("--mode 缺值拒");
        assert!(format!("{e:?}").contains("--mode 缺值"), "{e:?}");
        let e = parse_args(["--bogus"]).expect_err("TUI 面未知旗拒");
        assert!(format!("{e:?}").contains("--bogus"), "{e:?}");
        // -p 面：--skill/--mcp/--role 缺值。
        let e = parse_args(["-p", "x", "--skill"]).expect_err("--skill 缺值拒");
        assert!(format!("{e:?}").contains("--skill 缺值"), "{e:?}");
        let e = parse_args(["-p", "x", "--mcp"]).expect_err("--mcp 缺值拒");
        assert!(format!("{e:?}").contains("--mcp 缺值"), "{e:?}");
        let e = parse_args(["-p", "x", "--role"]).expect_err("--role 缺值拒");
        assert!(format!("{e:?}").contains("--role 缺值"), "{e:?}");
        // -p 面：--mcp= 形（mcp_push 经 = 值）。
        let e = parse_args(["-p", "x", "--mcp=bad name=/p"]).expect_err("=-形 F4 拒");
        assert!(format!("{e:?}").contains("值域违规"), "{e:?}");
        // -p 面：--role 重复给值（eprintln 警告 + 取先）。
        let cmd = parse_args(["-p", "x", "--role", "甲", "--role", "乙"]).expect("重复取先应成");
        let Command::RunPrint { role, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(role.as_deref(), Some("甲"), "取先出现者");
        // doctor 子命令未知附加旗。
        let e = parse_args(["doctor", "--bogus"]).expect_err("doctor extras 拒");
        assert!(format!("{e:?}").contains("--bogus"), "{e:?}");
        // TUI 面：--mode 整体不收（实错信息=仅 -p 面）。
        let e = parse_args(["--mode", "bogus"]).expect_err("TUI 面 --mode 拒");
        assert!(format!("{e:?}").contains("仅 -p 面"), "{e:?}");
        // -p 面：--mode= 形未知值（与空格形分臂）。
        let e = parse_args(["-p", "x", "--mode=bogus"]).expect_err("=-形 --mode 拒");
        assert!(format!("{e:?}").contains("--mode 未知值"), "{e:?}");
        // = 形 --role 重复给值（警告 + 取先）。
        // TUI 面 =-形：重复时后值覆盖（与 -p 面「取先+警告」不同语义——分臂实证）。
        let cmd = parse_args(["--role=丙", "--role=丁"]).expect("=-形重复应成");
        let Command::Tui { role, .. } = cmd else {
            panic!("应 Tui");
        };
        assert_eq!(role.as_deref(), Some("丁"), "TUI =-形后值覆盖");
        // -p 面 =-形重复：警告 + 取先（403 警告臂）。
        let cmd = parse_args(["-p", "x", "--role=戊", "--role=己"]).expect("-p =-形重复应成");
        let Command::RunPrint { role, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(role.as_deref(), Some("戊"), "-p =-形取先");
    }

    /// #108-R6 补测：--mode 旗面双口错误分支（TUI 面仅收 tui；-p 面未知值拒）。
    #[test]
    fn t_r6_mode_face_rejections() {
        let e = parse_args(["--mode=json"]).expect_err("TUI 面拒非 tui");
        assert!(
            matches!(e, ArgsError::UnknownFlag(ref m) if m.contains("仅 -p 面")),
            "{e:?}"
        );
        let e = parse_args(["-p", "目标", "--mode", "bogus"]).expect_err("-p 面未知值拒");
        assert!(
            matches!(e, ArgsError::UnknownFlag(ref m) if m.contains("未知值")),
            "{e:?}"
        );
    }

    #[test]
    fn t3_mcp_flags_matrix() {
        use crate::args::parse_args;
        // TUI 入口：--mcp 可重复 + = 形。
        let cmd = parse_args(["--mcp", "a=/x", "--mcp=b=/y"]).expect("应成");
        let Command::Tui { mcp, .. } = cmd else {
            panic!("应 TUI");
        };
        assert_eq!(mcp.servers, vec!["a=/x".to_string(), "b=/y".to_string()]);
        assert!(!mcp.no_mcp);
        // -p 口。
        let cmd = parse_args(["-p", "目标", "--mcp", "s=/p"]).expect("应成");
        let Command::RunPrint { mcp, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(mcp.servers.len(), 1);
        // --no-mcp 单用。
        let cmd = parse_args(["--no-mcp"]).expect("应成");
        let Command::Tui { mcp, .. } = cmd else {
            panic!("应 TUI");
        };
        assert!(mcp.no_mcp);
        assert!(mcp.servers.is_empty());
        // 互斥双向 fail-closed。
        assert!(parse_args(["--mcp", "a=/x", "--no-mcp"]).is_err());
        assert!(parse_args(["--no-mcp", "--mcp", "a=/x"]).is_err());
        // F4 name 值域（空格/中文/空 name）。
        assert!(parse_args(["--mcp", "a b=/x"]).is_err());
        assert!(parse_args(["--mcp", "坏=/x"]).is_err());
        assert!(parse_args(["--mcp", "=/x"]).is_err());
        // 缺 = / 缺值 / 空 path。
        assert!(parse_args(["--mcp", "/x"]).is_err());
        assert!(parse_args(["--mcp"]).is_err());
        assert!(parse_args(["--mcp", "a="]).is_err());
        // 未知旗仍拒（收紧面延续）。
        assert!(parse_args(["-p", "x", "--mcpa=b"]).is_err());
    }

    /// #108-T4 TC-D3-5：--mode 矩阵——json/rpc 缺省/互斥口/TUI 面限定。
    #[test]
    fn t4_mode_flags_matrix() {
        use crate::args::{RunMode, parse_args};
        // 缺省 json（现行为零变化）。
        let cmd = parse_args(["-p", "目标"]).expect("应成");
        let Command::RunPrint { mode, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(mode, RunMode::Json);
        // 显式 json/rpc。
        let cmd = parse_args(["-p", "目标", "--mode", "json"]).expect("应成");
        let Command::RunPrint { mode, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(mode, RunMode::Json);
        let cmd = parse_args(["-p", "目标", "--mode=rpc"]).expect("应成");
        let Command::RunPrint { mode, .. } = cmd else {
            panic!("应 RunPrint");
        };
        assert_eq!(mode, RunMode::Rpc);
        // --mode tui 与 -p 互斥。
        assert!(parse_args(["-p", "目标", "--mode", "tui"]).is_err());
        assert!(parse_args(["-p", "目标", "--mode=tui"]).is_err());
        // 未知值拒。
        assert!(parse_args(["-p", "目标", "--mode", "yaml"]).is_err());
        assert!(parse_args(["-p", "目标", "--mode"]).is_err());
        // TUI 入口：--mode tui 成；json/rpc 拒。
        let cmd = parse_args(["--mode", "tui"]).expect("应成");
        assert!(matches!(cmd, Command::Tui { .. }));
        assert!(parse_args(["--mode", "json"]).is_err());
        assert!(parse_args(["--mode", "rpc"]).is_err());
    }
}
