//! TUI 会话回环（#94）：7 态机 + 行编辑 + run 驱动 + 审批桥。
//!
//! 依赖注入面（可测性）：`TermBackend`（终端 IO 薄壳）与 `RunFn`（run 驱动）
//! 均为注入项——生产装配见 `main.rs::cmd_tui`；测试用 Mock 驱动全回环。

use std::sync::Arc;
use std::time::Duration;

use soxbot_core::agent::RunEvent;
use soxbot_core::tools::approval::PromptHook;
use soxbot_runtime::config::Config;
use soxbot_runtime::paths::RuntimePaths;
use soxbot_runtime::run::RunOnceOutcome;
use soxbot_shell_tui::backend::{Key, Terminal};
use soxbot_shell_tui::render::StreamBuffer;
use soxbot_shell_tui::state::StateMachine;

/// 终端后端抽象（生产 = crossterm `Terminal`；测试 = Mock）。
pub trait TermBackend {
    fn draw(&mut self, m: &StateMachine, stream: &StreamBuffer, line: &str) -> std::io::Result<()>;
    fn poll_key(&mut self, timeout: Duration) -> std::io::Result<Option<Key>>;
    fn leave(&mut self) -> std::io::Result<()>;
}

impl TermBackend for Terminal {
    fn draw(&mut self, m: &StateMachine, stream: &StreamBuffer, line: &str) -> std::io::Result<()> {
        Terminal::draw(self, m, stream, line)
    }
    fn poll_key(&mut self, timeout: Duration) -> std::io::Result<Option<Key>> {
        Terminal::poll_key(self, timeout)
    }
    fn leave(&mut self) -> std::io::Result<()> {
        Terminal::leave(self)
    }
}

/// run 驱动（生产 = `run_once` 装配；测试 = Mock）。
pub type RunFn = dyn Fn(
        &str,
        bool,
        &std::sync::atomic::AtomicBool,
        &mut dyn FnMut(&RunEvent),
        Option<PromptHook>,
    ) -> Result<RunOnceOutcome, String>
    + Send
    + Sync;

/// 回环退出原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiExit {
    /// 正常退出（/quit 或 Ctrl+C）。
    Quit,
    /// 终端读取失败（fail-closed，调用方 exit 1）。
    Error(String),
}

/// TUI 会话回环：事件泵 + 键路由 + 契约拉取 + 审批桥（#94）。
pub fn run_tui(
    backend: &mut dyn TermBackend,
    config: Arc<Config>,
    paths: Arc<RuntimePaths>,
    workspace: Arc<std::path::Path>,
    runner: Arc<RunFn>,
) -> TuiExit {
    let mut m = StateMachine::new();
    let mut sb = StreamBuffer::new();
    let mut line = String::new();
    let _ = backend.draw(&m, &sb, &line);

    let (ev_tx, ev_rx) = std::sync::mpsc::channel::<RunEvent>();
    let (outcome_tx, outcome_rx) = std::sync::mpsc::channel::<Option<String>>();
    let (ask_tx, ask_rx) = std::sync::mpsc::channel::<String>();
    let (ans_tx, ans_rx) = std::sync::mpsc::channel::<soxbot_core::tools::approval::PromptAnswer>();
    // 审批应答桥：run 线程闭包经 Arc<Mutex<Option<Receiver>>> 单次取应答通道。
    let ans_rx_bridge: std::sync::Arc<
        std::sync::Mutex<
            Option<std::sync::mpsc::Receiver<soxbot_core::tools::approval::PromptAnswer>>,
        >,
    > = std::sync::Arc::new(std::sync::Mutex::new(Some(ans_rx)));

    let mut running: Option<(
        Arc<std::sync::atomic::AtomicBool>,
        std::thread::JoinHandle<()>,
    )> = None;
    let mut approval_wait: Option<
        std::sync::mpsc::Sender<soxbot_core::tools::approval::PromptAnswer>,
    > = None;
    let mut pending_ack: Option<std::time::Instant> = None;
    let mut awaiting_contract = false;

    'outer: loop {
        // 1) 运行事件 → 7 态机（翻译层纯逻辑见 tui_bridge）
        while let Ok(ev) = ev_rx.try_recv() {
            match crate::tui_bridge::translate_run_event(&ev, &m.state()) {
                crate::tui_bridge::UiAction::Push(t) => sb.push(&t),
                crate::tui_bridge::UiAction::Transition(t) => {
                    let _ = m.handle(t.clone());
                    if matches!(
                        t,
                        soxbot_shell_tui::event::TuiEvent::RunCompleted
                            | soxbot_shell_tui::event::TuiEvent::RunFailed
                    ) {
                            awaiting_contract = true;
                    }
                }
                crate::tui_bridge::UiAction::Multi(v) => {
                    for a in v {
                        match a {
                            crate::tui_bridge::UiAction::Push(t) => sb.push(&t),
                            crate::tui_bridge::UiAction::Transition(t) => {
                                let _ = m.handle(t);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        // 2) 审批提问 → approval 态
        while let Ok(q) = ask_rx.try_recv() {
            sb.push(&format!(
                "⚠ bash 审批：{q}\n  y=允许一次  a=本会话允许  n=拒绝\n"
            ));
            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalRequired);
            approval_wait = Some(ans_tx.clone());
        }
        // 3) 键盘
        let key = match backend.poll_key(Duration::from_millis(30)) {
            Ok(Some(k)) => k,
            Ok(None) => Key::Other,
            Err(e) => {
                let _ = backend.leave();
                return TuiExit::Error(format!("终端读取失败：{e}"));
            }
        };
        match key {
            Key::CtrlC => break 'outer,
            Key::Esc => {
                if approval_wait.take().is_some() {
                    let _ = ans_tx.send(soxbot_core::tools::approval::PromptAnswer::Deny);
                    let _ = m.handle(soxbot_shell_tui::event::TuiEvent::Cancelled);
                } else if let Some((c, _)) = &running {
                    c.store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = m.handle(soxbot_shell_tui::event::TuiEvent::Cancelled);
                } else {
                    line.clear();
                }
            }
            Key::Enter => {
                if approval_wait.is_some() {
                    continue; // 审批态：仅 y/a/n 作答
                }
                if running.is_some() {
                    continue; // 运行中不接受新提交（queued 属 M1b）
                }
                let parsed = match soxbot_shell_tui::input::apply_key(&mut line, Key::Enter) {
                    soxbot_shell_tui::input::EditOutcome::Submitted(p) => p,
                    _ => continue,
                };
                match parsed {
                    Ok(soxbot_shell_tui::slash::ParsedInput::Empty) => {}
                    Ok(soxbot_shell_tui::slash::ParsedInput::Command(
                        soxbot_shell_tui::slash::SlashAction::Quit,
                    )) => break 'outer,
                    Ok(soxbot_shell_tui::slash::ParsedInput::Command(other)) => {
                        sb.push(&format!("（/{other:?} M1b 起可用；/quit 退出）\n"));
                    }
                    Ok(soxbot_shell_tui::slash::ParsedInput::Text(goal)) => {
                        let _ = m.handle(soxbot_shell_tui::event::TuiEvent::UserSubmitted);
                        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
                        let cancel_thread = Arc::clone(&cancel);
                        let tx = ev_tx.clone();
                        let outcome_t = outcome_tx.clone();
                        let atx = ask_tx.clone();
                        let bridge = Arc::clone(&ans_rx_bridge);
                        let _config = Arc::clone(&config);
                        let _paths = Arc::clone(&paths);
                        let _workspace = Arc::clone(&workspace);
                        let runner = Arc::clone(&runner);
                        let handle = std::thread::spawn(move || {
                            let mut on_event = |ev: &RunEvent| {
                                let _ = tx.send(ev.clone());
                            };
                            let ask = move |cmd: &str| {
                                let _ = atx.send(cmd.to_string());
                                let rx = bridge.lock().ok().and_then(|mut g| g.take());
                                match rx {
                                    Some(rx) => rx.recv().unwrap_or(
                                        soxbot_core::tools::approval::PromptAnswer::Deny,
                                    ),
                                    None => soxbot_core::tools::approval::PromptAnswer::Deny,
                                }
                            };
                            let r = runner(
                                &goal,
                                false,
                                &cancel_thread,
                                &mut on_event,
                                Some(Arc::new(ask)),
                            );
                            // 交付契约走专用 outcome 通道（#94：与 RunEvent 队列解耦）。
                            let _ = outcome_t.send(match r {
                                Ok(o) => Some(o.contract),
                                Err(e) => Some(format!("Run 前置失败：{e}")),
                            });
                        });
                        running = Some((cancel, handle));
                    }
                    Err(e) => sb.push(&format!("输入解析失败：{e}\n")),
                }
            }
            Key::Char(c) => {
                if let Some(atx) = approval_wait.take() {
                    match c {
                        'y' | 'Y' => {
                            let _ = atx.send(soxbot_core::tools::approval::PromptAnswer::AllowOnce);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalAllowed);
                        }
                        'a' | 'A' => {
                            let _ =
                                atx.send(soxbot_core::tools::approval::PromptAnswer::AlwaysAllow);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalAllowed);
                        }
                        'n' | 'N' => {
                            let _ = atx.send(soxbot_core::tools::approval::PromptAnswer::Deny);
                            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::ApprovalDenied);
                        }
                        _ => approval_wait = Some(atx), // 非 y/a/n 不消费
                    }
                } else {
                    if soxbot_shell_tui::input::apply_key(&mut line, Key::Char(c))
                        == soxbot_shell_tui::input::EditOutcome::Quit
                    {
                        break 'outer;
                    }
                }
            }
            Key::Backspace => {
                let _ = soxbot_shell_tui::input::apply_key(&mut line, Key::Backspace);
            }
            Key::Other | Key::Resize => {}
        }
        // 4.5) 契约拉取： Finished 后持续拉取 outcome 通道直至收到（线程退出兜底）。
        if awaiting_contract {
            let mut got = false;
            while let Ok(Some(contract)) = outcome_rx.try_recv() {
                sb.push(&format!("\n{contract}"));
                got = true;
            }
            let thread_done = running.as_ref().is_none_or(|(_, h)| h.is_finished());
            if got || thread_done {
                awaiting_contract = false;
                pending_ack = Some(std::time::Instant::now());
                running = None;
            }
        }
        // 5) done/failed 展示后回 idle（1.2s 短暂展示，裁定 #3 双通道）
        if let Some(t) = pending_ack
            && t.elapsed() >= Duration::from_millis(1200)
        {
            let _ = m.handle(soxbot_shell_tui::event::TuiEvent::AckReturn);
            pending_ack = None;
        }
        let _ = backend.draw(&m, &sb, &line);
    }
    let _ = backend.leave();
    TuiExit::Quit
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_shell_tui::render;

    /// Mock 终端：脚本化按键 + 帧记录 + release 门（脚本耗尽且放行 ⇒ CtrlC）。
    struct MockBackend {
        keys: std::sync::Mutex<std::collections::VecDeque<Key>>,
        frames: std::sync::Mutex<Vec<String>>,
        /// 空闲帧计数（队列空 && exit_when_idle ⇒ 计满 30 帧 ≈1s 发 CtrlC——
        /// 保证契约先上屏再退出，#94）。
        idle_ticks: std::sync::Mutex<u32>,
        exit_when_idle: bool,
        /// 审批门控：true ⇒ y 键等帧里出现「等待审批」才放行（模拟真人看到提示再按）。
        gate_y_on_approval: bool,
    }
    impl MockBackend {
        fn new(keys: Vec<Key>, exit_when_idle: bool) -> Self {
            Self::with_gate(keys, exit_when_idle, false)
        }
        fn with_gate(keys: Vec<Key>, exit_when_idle: bool, gate_y_on_approval: bool) -> Self {
            Self {
                keys: std::sync::Mutex::new(keys.into_iter().collect()),
                frames: std::sync::Mutex::new(Vec::new()),
                idle_ticks: std::sync::Mutex::new(0),
                exit_when_idle,
                gate_y_on_approval,
            }
        }
        fn last_frame(&self) -> Option<String> {
            self.frames.lock().unwrap().last().cloned()
        }
        fn frames_contain(&self, kw: &str) -> bool {
            self.frames.lock().unwrap().iter().any(|f| f.contains(kw))
        }
    }
    impl TermBackend for MockBackend {
        fn draw(
            &mut self,
            m: &StateMachine,
            stream: &StreamBuffer,
            line: &str,
        ) -> std::io::Result<()> {
            let frame = render::build_frame(
                stream.text(),
                m.queued_notice,
                m.usage,
                m.state(),
                line,
                80,
                24,
            );
            self.frames.lock().unwrap().push(frame);
            Ok(())
        }
        fn poll_key(&mut self, _t: Duration) -> std::io::Result<Option<Key>> {
            let mut q = self.keys.lock().unwrap();
            if let Some(k) = q.front()
                && self.gate_y_on_approval
                && matches!(k, Key::Char('y'))
                && !self
                    .frames
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|f| f.contains("等待审批"))
            {
                return Ok(None); // y 等 approval 态出现（模拟真人节奏）
            }
            if let Some(k) = q.pop_front() {
                return Ok(Some(k));
            }
            if self.exit_when_idle {
                let mut t = self.idle_ticks.lock().unwrap();
                *t += 1;
                // 空转时让出 CPU（插桩下线程启动/事件到达需要真实时间）；
                // 200 帧 × 2ms ≈ 400ms——run 线程在此之前必已完成 emit+send。
                std::thread::sleep(Duration::from_millis(2));
                if *t > 200 {
                    return Ok(Some(Key::CtrlC)); // 契约/收尾已上屏，安全退出
                }
            }
            Ok(None)
        }
        fn leave(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn deps() -> (Arc<Config>, Arc<RuntimePaths>, Arc<std::path::Path>) {
        let cfg_json = r#"{
            "schema_version": 1,
            "defaultProvider": "jingyuan",
            "defaultModel": "glm-5.3",
            "defaultThinkingLevel": "off",
            "sessionDir": "/tmp/n94-test-home/sessions",
            "approval": { "mode": "ask" },
            "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
            "logging": { "level": "info", "dir": "/tmp/n94-test-home/logs" }
        }"#;
        (
            Arc::new(Config::from_json_validated(cfg_json).expect("测试配置应合法")),
            Arc::new(RuntimePaths::from_root(std::path::PathBuf::from(
                "/tmp/n94-test-home",
            ))),
            Arc::<std::path::Path>::from(std::path::PathBuf::from("/tmp")),
        )
    }

    fn text_keys(s: &str) -> Vec<Key> {
        s.chars().map(Key::Char).collect()
    }

    /// 全链路：键入 → 提交 → 流式 → 契约 → 回 idle → CtrlC 退出。
    #[test]
    fn full_conversation_shows_stream_and_contract() {
        let mut backend = MockBackend::new(
            text_keys("你好").into_iter().chain([Key::Enter]).collect(),
            true,
        );
        let (config, paths, workspace) = deps();
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invoked2 = Arc::clone(&invoked);
        let runner: Arc<RunFn> = Arc::new(move |goal, _auto, _cancel, on_event, _ask| {
            invoked2.store(true, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(goal, "你好");
            on_event(&RunEvent::Usage {
                used: 291,
                limit: 1000,
            });
            on_event(&RunEvent::TextDelta("你好！".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            // UI 以 idle 帧 + 线程退出判定收尾（exit_when_idle），无需显式放行。
            Ok(RunOnceOutcome {
                ok: true,
                contract:
                    "── 交付契约 ──\n① 结论：你好！\n② 产物：（无产物）\n③ 未完成/风险：（无）\n"
                        .into(),
            })
        });
        let exit = run_tui(&mut backend, config, paths, workspace, runner);
        assert_eq!(exit, TuiExit::Quit);
        assert!(invoked.load(std::sync::atomic::Ordering::SeqCst));
        assert!(backend.frames_contain("思考中"), "thinking 态应出现");
        assert!(
            backend.frames_contain("结论：你好！"),
            "契约应上屏：{:?}",
            backend.last_frame()
        );
        assert!(backend.frames_contain("待命"), "回 idle 应出现");
    }

    /// Esc 运行态取消：级联 failed → idle。
    #[test]
    fn esc_cancels_running_task() {
        let mut backend = MockBackend::new(
            text_keys("任务")
                .into_iter()
                .chain([Key::Enter, Key::Esc])
                .collect(),
            true,
        );
        let (config, paths, workspace) = deps();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _auto, cancel, on_event, _ask| {
            while !cancel.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Cancelled,
            ));
            Ok(RunOnceOutcome {
                ok: false,
                contract: "── 交付契约 ──\n① 结论：Run 已取消\n② 产物：（无产物）\n③ 未完成/风险：（无）\n".into(),
            })
        });
        let exit = run_tui(&mut backend, config, paths, workspace, runner);
        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("失败"), "取消应级联 failed 态");
        assert!(
            backend.frames_contain("Run 已取消"),
            "取消契约应上屏：{:?}",
            backend.last_frame()
        );
    }

    /// 审批 y 路径：bash 提问 → approval 态 → y → 工具继续 → 完成。
    #[test]
    fn approval_yes_path() {
        let mut backend = MockBackend::with_gate(
            text_keys("run")
                .into_iter()
                .chain([Key::Enter, Key::Char('y')])
                .collect(),
            true,
            true,
        );
        let (config, paths, workspace) = deps();
        let runner: Arc<RunFn> = Arc::new(move |_goal, _auto, _cancel, on_event, ask| {
            // 先 ToolStarted（真实形状：bash 审批前必有工具调用，否则
            // Thinking 态下 ApprovalRequired 为非法迁移被吞 ⇒ 死锁）。
            on_event(&RunEvent::ToolStarted {
                name: "bash".into(),
            });
            let answer = match ask.as_deref() {
                Some(h) => h("ls -la"),
                None => soxbot_core::tools::approval::PromptAnswer::Deny,
            };
            assert_eq!(
                answer,
                soxbot_core::tools::approval::PromptAnswer::AllowOnce
            );
            on_event(&RunEvent::TextDelta("已执行。".into()));
            on_event(&RunEvent::Finished(
                soxbot_core::agent::RunOutcome::Succeeded,
            ));
            Ok(RunOnceOutcome {
                ok: true,
                contract:
                    "── 交付契约 ──\n① 结论：完成\n② 产物：（无产物）\n③ 未完成/风险：（无）\n"
                        .into(),
            })
        });
        let exit = run_tui(&mut backend, config, paths, workspace, runner);
        assert_eq!(exit, TuiExit::Quit);
        assert!(backend.frames_contain("等待审批"), "approval 态应出现");
        assert!(
            backend.frames_contain("完成"),
            "y 放行后应完成：{:?}",
            backend.last_frame()
        );
    }

    /// 斜杠 /quit：不经 run 驱动直接退出。
    #[test]
    fn slash_quit_exits_without_runner() {
        let mut backend = MockBackend::new(
            text_keys("/quit").into_iter().chain([Key::Enter]).collect(),
            false,
        );
        let (config, paths, workspace) = deps();
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let invoked2 = Arc::clone(&invoked);
        let runner: Arc<RunFn> = Arc::new(move |_goal, _auto, _cancel, _on_event, _ask| {
            invoked2.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(RunOnceOutcome {
                ok: true,
                contract: String::new(),
            })
        });
        let exit = run_tui(&mut backend, config, paths, workspace, runner);
        assert_eq!(exit, TuiExit::Quit);
        assert!(
            !invoked.load(std::sync::atomic::Ordering::SeqCst),
            "/quit 不得触发 run"
        );
    }
}
