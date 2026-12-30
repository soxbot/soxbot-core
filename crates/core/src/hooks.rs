//! hooks 声明层（#173 M3 / F-4——ADR-020 声明式 + 既有原子操作）。
//!
//! 声明形态：`$SOXBOT_HOME/hooks.json`（数组；每项 = 事件匹配 + 命令 + 策略）。
//! 执行原子操作 = `std::process::Command`（**spawn 不等待**——AC-4「不阻塞 run 主路径」；
//! 等待与策略归 [`HookRunner::dispatch_async`] 的监控线程）。事件载荷经 **stdin JSON**
//! 传给 hook（结构化契约——不走 shell 拼接，杜绝注入面）。
//!
//! 事件名 = [`HookEventName`]（`RunEvent` 族的**稳定子集**——高频 delta 类
//! （TextDelta/ReasoningDelta/Usage）不进 hooks：每帧 spawn 进程是滥用面；终态与
//! 工具面才是集成点）。未知事件名 ⇒ fail-closed 报错定位（同 mcp.json 口径）。
//!
//! schema 文档：`docs/schema/config/hooks-json.md`。

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "hooks";

use serde_json::Value;

use std::sync::Arc;

/// hooks 可订阅的宿主事件（`RunEvent` 稳定子集——delta/usage 高频类排除）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEventName {
    RoundStarted,
    ToolStarted,
    ToolFinished,
    NodeStarted,
    NodeFinished,
    RunFinished,
}

impl HookEventName {
    /// JSON 声明名（稳定 wire 形——hooks.json 用；改名 = 破坏性变更）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RoundStarted => "RoundStarted",
            Self::ToolStarted => "ToolStarted",
            Self::ToolFinished => "ToolFinished",
            Self::NodeStarted => "NodeStarted",
            Self::NodeFinished => "NodeFinished",
            Self::RunFinished => "RunFinished",
        }
    }

    /// 声明名解析（未知 ⇒ `None`，由 [`parse_hooks_json`] 报错定位）。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "RoundStarted" => Self::RoundStarted,
            "ToolStarted" => Self::ToolStarted,
            "ToolFinished" => Self::ToolFinished,
            "NodeStarted" => Self::NodeStarted,
            "NodeFinished" => Self::NodeFinished,
            "RunFinished" => Self::RunFinished,
            _ => return None,
        })
    }

    /// 全部合法名（错误提示面用——fail-closed 定位到「合法值域」）。
    #[must_use]
    pub fn all() -> &'static [&'static str] {
        &[
            "RoundStarted",
            "ToolStarted",
            "ToolFinished",
            "NodeStarted",
            "NodeFinished",
            "RunFinished",
        ]
    }
}

/// hook 失败策略（AC-4：超时/失败策略生效）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HookFailurePolicy {
    /// 失败/超时只记 stderr 诊断，不影响 run（缺省）。
    #[default]
    Ignore,
    /// 失败/超时文本注入下一轮上下文（工具输出通道——供模型自省）。
    Inject,
}

/// 单条 hook 声明（解析产物）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookSpec {
    pub event: HookEventName,
    /// 命令（argv[0] + 参数数组——**不经过 shell**）。
    pub command: Vec<String>,
    /// 超时毫秒（0 = 无限等待——不推荐但允许；缺省 5000）。
    pub timeout_ms: u64,
    pub on_failure: HookFailurePolicy,
}

/// 解析错误（定位到条目与字段——同 mcp.json 口径）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HooksConfigError {
    pub field: String,
    pub reason: String,
}

impl HooksConfigError {
    fn zh(field: impl Into<String>, key: crate::i18n::Key, args: &[&str]) -> Self {
        Self {
            field: field.into(),
            reason: key.render(crate::i18n::Lang::Zh, args),
        }
    }
}

impl std::fmt::Display for HooksConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

/// 解析 `hooks.json` 正文（**纯函数**；缺 `hooks` 键视为空声明——文件存在即启用面）。
///
/// 形态：
/// ```json
/// { "hooks": [
///     { "event": "RunFinished", "command": ["/usr/local/bin/notify", "--chan", "dev"],
///       "timeoutMs": 3000, "onFailure": "ignore" }
/// ] }
/// ```
/// * 顶层须对象；`hooks` 缺失 ⇒ 空声明（合法）；非数组 ⇒ 报错；
/// * `command` **必为非空字符串数组**（argv 形——不经 shell）；
/// * `timeoutMs` 可选（u64，缺省 5000）；`onFailure` 可选（`ignore`|`inject`，缺省 ignore）；
/// * `event` 必为 [`HookEventName::all`] 之一（未知 ⇒ 报错并列出合法值域）。
///
/// # Errors
/// 任何形态违规 ⇒ [`HooksConfigError`]（定位 `hooks[<i>].<field>`）。
#[must_use]
pub fn parse_hooks_json(raw: &str) -> Result<Vec<HookSpec>, HooksConfigError> {
    let v: Value = serde_json::from_str(raw).map_err(|e| {
        HooksConfigError::zh(
            "<root>",
            crate::i18n::Key::HkReasonJsonParse,
            &[&e.to_string()],
        )
    })?;
    let obj = v.as_object().ok_or_else(|| {
        HooksConfigError::zh("<root>", crate::i18n::Key::HkReasonRootNotObject, &[])
    })?;
    let Some(hooks) = obj.get("hooks") else {
        return Ok(Vec::new()); // 文件存在但无 hooks 键 = 零声明
    };
    let arr = hooks
        .as_array()
        .ok_or_else(|| HooksConfigError::zh("hooks", crate::i18n::Key::HkReasonNotArray, &[]))?;
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let field = move |f: &str| format!("hooks[{i}].{f}");
        let def = item.as_object().ok_or_else(|| {
            HooksConfigError::zh(
                format!("hooks[{i}]"),
                crate::i18n::Key::HkReasonDefNotObject,
                &[],
            )
        })?;
        let event_name = def
            .get("event")
            .ok_or_else(|| {
                HooksConfigError::zh(field("event"), crate::i18n::Key::HkReasonMissing, &[])
            })?
            .as_str()
            .ok_or_else(|| {
                HooksConfigError::zh(field("event"), crate::i18n::Key::HkReasonNotString, &[])
            })?;
        let event = HookEventName::parse(event_name).ok_or_else(|| {
            HooksConfigError::zh(
                field("event"),
                crate::i18n::Key::HkReasonUnknownEvent,
                &[&HookEventName::all().join(" | ")],
            )
        })?;
        let command = def
            .get("command")
            .ok_or_else(|| {
                HooksConfigError::zh(field("command"), crate::i18n::Key::HkReasonMissing, &[])
            })?
            .as_array()
            .ok_or_else(|| {
                HooksConfigError::zh(
                    field("command"),
                    crate::i18n::Key::HkReasonNotStringArray,
                    &[],
                )
            })?
            .iter()
            .enumerate()
            .map(|(j, x)| {
                x.as_str().map(str::to_string).ok_or_else(|| {
                    HooksConfigError::zh(
                        field(&format!("command[{j}]")),
                        crate::i18n::Key::HkReasonNotString,
                        &[],
                    )
                })
            })
            .collect::<Result<Vec<String>, _>>()?;
        if command.is_empty() {
            return Err(HooksConfigError::zh(
                field("command"),
                crate::i18n::Key::HkReasonEmpty,
                &[],
            ));
        }
        let timeout_ms = match def.get("timeoutMs") {
            None | Some(Value::Null) => 5_000,
            Some(x) => x.as_u64().ok_or_else(|| {
                HooksConfigError::zh(field("timeoutMs"), crate::i18n::Key::HkReasonNotNumber, &[])
            })?,
        };
        let on_failure = match def.get("onFailure") {
            None | Some(Value::Null) => HookFailurePolicy::Ignore,
            Some(x) => match x.as_str() {
                Some("ignore") => HookFailurePolicy::Ignore,
                Some("inject") => HookFailurePolicy::Inject,
                _ => {
                    return Err(HooksConfigError::zh(
                        field("onFailure"),
                        crate::i18n::Key::HkReasonBadPolicy,
                        &[],
                    ));
                }
            },
        };
        out.push(HookSpec {
            event,
            command,
            timeout_ms,
            on_failure,
        });
    }
    Ok(out)
}

/// 事件载荷（stdin JSON——hook 进程的结构化契约）。
///
/// 形态：`{"event":"ToolFinished","fields":{...}}`——`fields` = `RunEvent` 变体的
/// 字段投影（snake_case；无字段变体 = 空对象）。
#[must_use]
pub fn event_payload_json(event: HookEventName, fields: Value) -> String {
    serde_json::json!({ "event": event.as_str(), "fields": fields }).to_string()
}

/// 注入文本的入口（`on_failure: inject` 策略的回传通道——调用方把它并入
/// 工具输出通道/下一轮上下文；缺省实现 = 仅诊断）。
pub type InjectSink = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// hooks 执行器（AC-4：命令按声明执行；超时/失败策略生效；**不阻塞 run 主路径**）。
///
/// `dispatch_async` = spawn + 立即返回；监控线程负责 waitpid + 超时 kill + 策略落地。
/// spawn 失败（命令不存在）同样走监控线程路径（`Err` 即失败事件——策略判定一致）。
pub struct HookRunner {
    specs: Vec<HookSpec>,
    /// `on_failure: inject` 的注入汇集（调用方传入；`Ignore` 策略不写）。
    inject_sink: InjectSink,
    /// 诊断回显（stderr 行——fail-loud 不静默；调用方传渲染闭包避免 core 依赖 cli）。
    diag: std::sync::Arc<dyn Fn(String) + Send + Sync>,
}

impl HookRunner {
    /// 装配（声明来自 [`parse_hooks_json`]）。
    #[must_use]
    pub fn new(
        specs: Vec<HookSpec>,
        inject_sink: InjectSink,
        diag: std::sync::Arc<dyn Fn(String) + Send + Sync>,
    ) -> Self {
        Self {
            specs,
            inject_sink,
            diag,
        }
    }

    /// 匹配事件的所有 hooks（供测试与诊断）。
    #[must_use]
    pub fn matched(&self, event: HookEventName) -> Vec<&HookSpec> {
        self.specs.iter().filter(|s| s.event == event).collect()
    }

    /// 异步派发：为每条匹配 hook spawn 子进程 + 监控线程；**立即返回**（AC-4 不阻塞）。
    ///
    /// `fields` = 事件字段投影（snake_case JSON）。进程 stdin 收 [`event_payload_json`]。
    pub fn dispatch_async(&self, event: HookEventName, fields: Value) {
        let payload = event_payload_json(event, fields);
        for spec in self.matched(event) {
            let command = spec.command.clone();
            let timeout = spec.timeout_ms;
            let policy = spec.on_failure;
            let sink = Arc::clone(&self.inject_sink);
            let diag = Arc::clone(&self.diag);
            let event_label = event.as_str().to_string();
            let payload = payload.clone();
            std::thread::spawn(move || {
                let outcome = run_hook_process(&command, &payload, timeout);
                match outcome {
                    Ok(()) => {}
                    Err(reason) => {
                        diag(crate::i18n::Key::HkFailLine.render(
                            crate::i18n::Lang::Zh,
                            &[&event_label, &reason, &command.join(" ")],
                        ));
                        if policy == HookFailurePolicy::Inject {
                            if let Ok(mut q) = sink.lock() {
                                q.push(
                                    crate::i18n::Key::HkInjectNote
                                        .render(crate::i18n::Lang::Zh, &[&event_label, &reason]),
                                );
                            }
                        }
                    }
                }
            });
        }
    }
}

/// 单条 hook 进程执行（spawn → 写 stdin → 等待 ≤ timeout → kill）。
/// 独立函数（纯接线，可测）。
fn run_hook_process(command: &[String], payload: &str, timeout_ms: u64) -> Result<(), String> {
    use crate::i18n::Key as k;
    use std::io::Write;
    use std::process::Stdio;
    let zh = |key: k, args: &[&str]| key.render(crate::i18n::Lang::Zh, args);
    let (mut prog, args) = command
        .split_first()
        .ok_or_else(|| zh(k::HkFailEmptyCommand, &[]))?;
    let _ = &mut prog;
    let mut child = std::process::Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| zh(k::HkFailSpawn, &[&e.to_string()]))?;
    // stdin 写入（管道破裂 = hook 不读 stdin——不因此判失败；载荷尽力而为）。
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.as_bytes());
        let _ = stdin.flush();
    }
    drop(child.stdin.take());
    // 超时 = 轮询 waitpid（try_wait；不引入 libc 依赖——零依赖纪律）。
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err(zh(k::HkFailExitCode, &[&format!("{:?}", status.code())]))
                };
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(zh(k::HkFailTimeout, &[&timeout_ms.to_string()]));
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) => return Err(zh(k::HkFailWait, &[&e.to_string()])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"{"hooks":[
        {"event":"RunFinished","command":["/usr/local/bin/notify","--chan","dev"],"timeoutMs":3000},
        {"event":"ToolFinished","command":["/bin/log.sh"],"onFailure":"inject"}
    ]}"#;

    #[test]
    fn tc_ac4_1_multi_hooks_parse() {
        let specs = parse_hooks_json(VALID).expect("合法");
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].event, HookEventName::RunFinished);
        assert_eq!(specs[0].timeout_ms, 3000);
        assert_eq!(specs[0].on_failure, HookFailurePolicy::Ignore);
        assert_eq!(specs[1].on_failure, HookFailurePolicy::Inject);
        assert_eq!(specs[1].timeout_ms, 5_000); // 缺省
    }

    #[test]
    fn tc_ac4_2_missing_hooks_key_is_empty() {
        assert!(parse_hooks_json("{}").unwrap().is_empty());
    }

    #[test]
    fn tc_ac4_3_broken_json_locates_root() {
        let e = parse_hooks_json("{bad").expect_err("fail-closed");
        assert_eq!(e.field, "<root>");
    }

    #[test]
    fn tc_ac4_4_unknown_event_lists_domain() {
        let e = parse_hooks_json(r#"{"hooks":[{"event":"TextDelta","command":["/x"]}]}"#)
            .expect_err("delta 类不进 hooks");
        assert_eq!(e.field, "hooks[0].event");
        assert!(
            e.reason.contains("RunFinished"),
            "错误须列合法值域：{}",
            e.reason
        );
    }

    #[test]
    fn tc_ac4_5_empty_command_rejected() {
        let e = parse_hooks_json(r#"{"hooks":[{"event":"RunFinished","command":[]}]}"#)
            .expect_err("fail-closed");
        assert_eq!(e.field, "hooks[0].command");
    }

    #[test]
    fn tc_ac4_6_bad_policy_rejected() {
        let e = parse_hooks_json(
            r#"{"hooks":[{"event":"RunFinished","command":["/x"],"onFailure":"retry"}]}"#,
        )
        .expect_err("fail-closed");
        assert_eq!(e.field, "hooks[0].onFailure");
    }

    #[test]
    fn tc_ac4_7_nonstring_command_item_locates_index() {
        let e = parse_hooks_json(r#"{"hooks":[{"event":"RunFinished","command":["/x",3]}]}"#)
            .expect_err("fail-closed");
        assert_eq!(e.field, "hooks[0].command[1]");
    }

    #[test]
    fn tc_ac4_13_event_name_and_display_roundtrip() {
        // as_str ⇄ parse 往返全六值（as_str 面覆盖）。
        for name in HookEventName::all() {
            let e = HookEventName::parse(name).expect("往返一致");
            assert_eq!(e.as_str(), *name);
        }
        // Display（错误回显面）。
        let e = parse_hooks_json("[1]").expect_err("fail-closed");
        let rendered = format!("{e}");
        assert!(rendered.contains("<root>"), "{rendered}");
    }

    #[test]
    fn tc_ac4_14_hooks_not_array_and_def_not_object_and_bad_timeout() {
        // hooks 非数组。
        let e = parse_hooks_json(r#"{"hooks": 3}"#).expect_err("fail-closed");
        assert_eq!(e.field, "hooks");
        // 条目非对象。
        let e = parse_hooks_json(r#"{"hooks": [3]}"#).expect_err("fail-closed");
        assert_eq!(e.field, "hooks[0]");
        // timeoutMs 非数。
        let e = parse_hooks_json(
            r#"{"hooks":[{"event":"RunFinished","command":["/x"],"timeoutMs":"soon"}]}"#,
        )
        .expect_err("fail-closed");
        assert_eq!(e.field, "hooks[0].timeoutMs");
        // 缺 event / 缺 command / event 非串 / command 项非串（补齐定位矩阵）。
        let e = parse_hooks_json(r#"{"hooks":[{"command":["/x"]}]}"#).expect_err("fail-closed");
        assert_eq!(e.field, "hooks[0].event");
        let e = parse_hooks_json(r#"{"hooks":[{"event":3,"command":["/x"]}]}"#)
            .expect_err("fail-closed");
        assert_eq!(e.field, "hooks[0].event");
        let e =
            parse_hooks_json(r#"{"hooks":[{"event":"RunFinished"}]}"#).expect_err("fail-closed");
        assert_eq!(e.field, "hooks[0].command");
    }

    #[test]
    fn tc_ac4_8_payload_shape() {
        let p = event_payload_json(HookEventName::RunFinished, serde_json::json!({"ok": true}));
        assert!(p.contains("\"event\":\"RunFinished\""));
        assert!(p.contains("\"ok\":true"));
    }

    /// AC-4 执行面：真实子进程——成功（exit 0）+ 载荷经 stdin 送达。
    // #223 M3（Windows port）：下列 hook 测试直接用 `/bin/sh` 与 shell 脚本（
    // 写文件 + chmod）——Windows 上没有 `/bin/sh`，hook 的 Windows 命令形态
    // 属另一格（ADR-121 的 shell 选择只覆盖 shell 工具，不含 hooks）。
    #[cfg(unix)]
    #[test]
    fn tc_ac4_9_hook_process_success_and_stdin_payload() {
        // cat 从 stdin 读载荷写入临时文件 = 断言「载荷经 stdin 送达」。
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("payload.json");
        let script = dir.path().join("hook.sh");
        std::fs::write(&script, format!("#!/bin/sh\ncat > {}", out.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        run_hook_process(
            &[script.display().to_string()],
            &event_payload_json(HookEventName::RunFinished, serde_json::json!({"ok": true})),
            5_000,
        )
        .expect("hook 成功");
        let got = std::fs::read_to_string(&out).unwrap();
        assert!(got.contains("\"event\":\"RunFinished\""));
    }

    /// AC-4 策略面：非零退出 = 失败（Err）；超时 kill = 失败（Err 且快）。
    #[cfg(unix)]
    #[test]
    fn tc_ac4_10_hook_failure_and_timeout() {
        // 非零退出。
        let e = run_hook_process(&["/bin/sh".into(), "-c".into(), "exit 3".into()], "", 5_000)
            .expect_err("失败");
        assert!(e.contains("退出码"), "{e}");
        // 超时：sleep 10s + timeout 100ms ⇒ ~百 ms 返回（不阻塞）。
        let t = std::time::Instant::now();
        let e = run_hook_process(&["/bin/sh".into(), "-c".into(), "sleep 10".into()], "", 150)
            .expect_err("超时");
        assert!(e.contains("超时"), "{e}");
        assert!(
            t.elapsed() < std::time::Duration::from_secs(5),
            "超时未及时 kill"
        );
    }

    /// AC-4 主路径不阻塞：dispatch_async 立即返回（即使 hook 睡 1s）。
    #[cfg(unix)]
    #[test]
    fn tc_ac4_11_dispatch_async_nonblocking() {
        let specs = parse_hooks_json(
            r#"{"hooks":[{"event":"RunFinished","command":["/bin/sh","-c","sleep 1"]}]}"#,
        )
        .unwrap();
        let sink: InjectSink = Arc::new(std::sync::Mutex::new(Vec::new()));
        let runner = HookRunner::new(specs, Arc::clone(&sink), Arc::new(|_| {}));
        let t = std::time::Instant::now();
        runner.dispatch_async(HookEventName::RunFinished, serde_json::json!({}));
        assert!(
            t.elapsed() < std::time::Duration::from_millis(300),
            "dispatch_async 阻塞了主路径"
        );
        // 注入面：Ignore 策略成功 ⇒ sink 空。
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert!(sink.lock().unwrap().is_empty());
    }

    /// AC-4 注入策略：inject 失败 ⇒ sink 收到注入文本。
    #[cfg(unix)]
    #[test]
    fn tc_ac4_12_inject_policy_on_failure() {
        let specs = parse_hooks_json(
            r#"{"hooks":[{"event":"ToolFinished","command":["/bin/sh","-c","exit 9"],"onFailure":"inject"}]}"#,
        )
        .unwrap();
        let sink: InjectSink = Arc::new(std::sync::Mutex::new(Vec::new()));
        let runner = HookRunner::new(specs, Arc::clone(&sink), Arc::new(|_| {}));
        runner.dispatch_async(
            HookEventName::ToolFinished,
            serde_json::json!({"name":"git"}),
        );
        // 等监控线程落地（有界等待）。
        for _ in 0..100 {
            if !sink.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let got = sink.lock().unwrap();
        assert!(!got.is_empty(), "inject 策略未落地");
        assert!(got[0].contains("hook ToolFinished 失败"));
    }
}
