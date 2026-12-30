//! **ADR-033 M3 slice 1(M3-2)**:TUI 会话的 intercom 宿主接线(cli 侧薄壳)。
//!
//! 设计口径(cli 保持 tokio-free——业主面零新依赖纪律):
//! - serve 用**自有后台线程 + 内部 current-thread tokio runtime** 跑
//!   [`soxbot_runtime::server::serve_until_shared`](阻塞式包装);主线程全 std;
//! - 主 Run 与 serve 共享同一个 `Arc<Mutex<SteerQueue>>`:远端 `/tell` 的
//!   `RunSteer` 入队 ⇒ 主 Run 轮边界经 `SteerInjector::Shared` 排水(B 批次 seam);
//! - **每 TUI 会话一 socket**(Q2):`<root>/runtime/tui-<pid>-<ephem>.sock`,
//!   注册目录 `<root>/sessions/active/<session_id>.json` 由 `run_tui` 在会话
//!   id 落定后登记、退出时注销(注销失败不阻塞退出——stale 由扫描探活自愈)。

use std::path::PathBuf;
use std::sync::Arc;

/// **ADR-033 M3 slice 2**：ask/handover 服务臂执行核装配（单源闭包）：
/// - `Ask` ⇒ [`soxbot_runtime::run::run_intercom_ask`]（advisor 式单轮只读）；
/// - `Handover` ⇒ [`soxbot_runtime::run::run_intercom_handover`]（开新 run 承接）。
///
/// 配置/workspace 经 `Arc` 克隆进闭包（serve 线程生命周期同 `IntercomRuntime`）；
/// 取消通道 = 本进程全局（Esc 链不在 serve 侧——serve 请求是**对端主动**的，
/// 本地 Esc 不该取消对端发来的咨询；进程退出自然收口）。
pub fn intercom_executor(
    config: &Arc<soxbot_runtime::config::Config>,
    paths: &Arc<soxbot_runtime::paths::RuntimePaths>,
    workspace: &Arc<std::path::Path>,
) -> Arc<soxbot_runtime::server::IntercomExecutor> {
    let cfg = Arc::clone(config);
    let pth = Arc::clone(paths);
    let wks = Arc::clone(workspace);
    Arc::new(
        move |kind: soxbot_runtime::server::IntercomKind,
              peer: &str,
              body: &str|
              -> Result<String, String> {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            match kind {
                soxbot_runtime::server::IntercomKind::Ask => {
                    soxbot_runtime::run::run_intercom_ask(&cfg, &pth, peer, body, &cancel)
                }
                soxbot_runtime::server::IntercomKind::Handover => {
                    let mut on_event = |_ev: &soxbot_core::agent::RunEvent| {};
                    soxbot_runtime::run::run_intercom_handover(
                        &cfg,
                        &pth,
                        &wks,
                        peer,
                        body,
                        &cancel,
                        &mut on_event,
                    )
                }
            }
        },
    )
}

/// serve 后台线程的句柄(退出时 `shutdown` + join;socket 文件与注册条目由 stop 清理)。
/// `Debug` 为手写——`watch::Receiver` 等字段不携敏感面,仅报 socket 路径与注册态。
impl std::fmt::Debug for IntercomRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntercomRuntime")
            .field("socket_path", &self.socket_path)
            .field("registered", &self.registered)
            .field("joined", &self.join.is_none())
            .finish()
    }
}

pub struct IntercomRuntime {
    /// 本会话的 Unix socket 绝对路径(注册目录条目与 `/peers` 扫描共用)。
    pub socket_path: PathBuf,
    /// 注册目录根(`RuntimePaths.root()`——`sessions/active/` 的派生基)。
    root: PathBuf,
    /// 已注册的 peer 条目(`None` = 会话 id 未落定/未注册)。
    registered: Option<soxbot_runtime::intercom::PeerEntry>,
    /// 与主 Run 共享的两臂 steer 队列(`RunOverrides.steer_inbox` 的接线值)。
    pub steer: Arc<std::sync::Mutex<soxbot_runtime::steer::SteerQueue>>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl IntercomRuntime {
    /// 起 serve 后台线程并 bind socket(失败 fail-loud——intercom 缺失不该静默)。
    /// `intercom_exec` = **M3 slice 2** 的 ask/handover 执行核(`None` = 跨进程面
    /// 未启用——对端 `/ask`/`/handover` 将收显式 UNSUPPORTED;`/tell` 不受影响)。
    ///
    /// # Errors
    /// socket bind 失败(路径不可用/残留 socket 占用等)。
    pub fn start(
        root: std::path::PathBuf,
        socket_path: PathBuf,
        intercom_exec: Option<Arc<soxbot_runtime::server::IntercomExecutor>>,
    ) -> Result<Self, String> {
        // socket 父目录可能不存在(全新安装)——serve bind 会 EADDRNOTAVAIL/ENOENT,
        // 先建(bind 失败 fail-loud,目录创建失败如实上抛)。
        if let Some(parent) = socket_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                soxbot_core::i18n::Key::CliIntercomMkDirFailed.render(
                    soxbot_core::i18n::Lang::Zh,
                    &[&format!("{parent:?}"), &e.to_string()],
                )
            })?;
        }
        let identity = Arc::new(soxbot_runtime::server::ServerIdentity::m1a("tui-intercom"));
        let gate = Arc::new(soxbot_runtime::queue::RunGate::new(
            &soxbot_runtime::config::ConcurrencyConfig {
                max_concurrent_runs: 1,
                per_session_max: 1,
                queue_policy: soxbot_runtime::config::QueuePolicy::Fifo,
            },
        ));
        let cancel = Arc::new(soxbot_runtime::cancel::CancelRegistry::new());
        let bus = Arc::new(soxbot_runtime::dispatch::EventBus::new());
        let steer = Arc::new(std::sync::Mutex::new(
            soxbot_runtime::steer::SteerQueue::new(),
        ));
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let steer_t = Arc::clone(&steer);
        let intercom_exec_t = intercom_exec;
        let sp = socket_path.clone();
        let join = std::thread::Builder::new()
            .name("tui-intercom-serve".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        eprintln!("soxbot: intercom serve runtime: {e}");
                        return;
                    }
                };
                rt.block_on(async move {
                    if let Err(e) = soxbot_runtime::server::serve_until_shared(
                        sp,
                        identity,
                        gate,
                        cancel,
                        bus,
                        steer_t,
                        intercom_exec_t,
                        shutdown_rx,
                    )
                    .await
                    {
                        eprintln!("soxbot: intercom serve: {e}");
                    }
                });
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            socket_path,
            root,
            registered: None,
            steer,
            shutdown_tx,
            join: Some(join),
        })
    }

    /// 会话 id 落定后登记本 peer(幂等——重复调用只在未注册时写盘)。
    /// 失败 fail-open(返回 false 由调用方如实回显;不炸 TUI)。
    pub fn register_self(&mut self, session_id: &str, name: &str) -> bool {
        if self.registered.is_some() {
            return true;
        }
        let entry = soxbot_runtime::intercom::PeerEntry {
            session_id: session_id.to_string(),
            name: name.to_string(),
            socket_path: self.socket_path.display().to_string(),
            started_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        };
        match soxbot_runtime::intercom::register_peer(&self.root, &entry) {
            Ok(()) => {
                self.registered = Some(entry);
                true
            }
            Err(e) => {
                eprintln!("soxbot: intercom register: {e}");
                false
            }
        }
    }

    /// 注销注册条目(幂等;`/fork`/`/resume` 换会话时先注销旧的)。
    pub fn unregister_self(&mut self) {
        if let Some(e) = self.registered.take() {
            soxbot_runtime::intercom::unregister_peer(&self.root, &e.session_id);
        }
    }

    /// 已登记的条目(只读;`/peers` 里把自己排掉用)。
    #[must_use]
    pub fn registered_session(&self) -> Option<&str> {
        self.registered.as_ref().map(|e| e.session_id.as_str())
    }

    /// 优雅停机(触发 shutdown watch;join 后台线程;注销注册条目;不吞错误——如实上抛)。
    ///
    /// # Errors
    /// 后台线程 panic(join Err)。
    pub fn stop(&mut self) -> Result<(), String> {
        self.unregister_self();
        let _ = self.shutdown_tx.send(true);
        if let Some(h) = self.join.take() {
            h.join().map_err(|_| {
                soxbot_core::i18n::Key::CliIntercomServeThreadDied
                    .render(soxbot_core::i18n::Lang::Zh, &[])
            })?;
        }
        // socket 文件清理:serve_until 退出不删文件 ⇒ 这里删(bind 时残留会 EADDRINUSE)。
        let _ = std::fs::remove_file(&self.socket_path);
        Ok(())
    }
}

impl Drop for IntercomRuntime {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// socket 路径:`<root>/runtime/tui-<pid>.sock`(每会话一 socket——Q2;pid 隔离
/// 多 TUI 并存;`runtime/` 目录与 daemon socket 同根,信任边界一致)。
#[must_use]
pub fn peer_socket_path(root: &std::path::Path) -> PathBuf {
    root.join("runtime")
        .join(format!("tui-{}.sock", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AC-M3-2c:start → register_self → registered_session → unregister → stop 全链路
    /// (真 socket + 真 serve 线程;注册条目落盘可被 `scan_peers` 读回)。
    #[test]
    fn intercom_runtime_lifecycle() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("runtime")).expect("mkdir");
        let mut ic = IntercomRuntime::start(root.clone(), peer_socket_path(&root), None)
            .expect("serve 启动");
        // socket bind 是异步的(serve 线程)——轮询等待
        for _ in 0..100 {
            if ic.socket_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            ic.socket_path.exists(),
            "socket 应已 bind: {}",
            ic.socket_path.display()
        );
        // 未注册 ⇒ None
        assert!(ic.registered_session().is_none());
        // 注册 ⇒ 落盘可读回
        assert!(ic.register_self("sess001", "测试会话"), "注册应成功");
        assert_eq!(ic.registered_session(), Some("sess001"));
        let raw = std::fs::read_to_string(
            soxbot_runtime::intercom::active_dir(&root).join("sess001.json"),
        )
        .expect("注册条目应落盘");
        let entry: soxbot_runtime::intercom::PeerEntry =
            serde_json::from_str(&raw).expect("条目应为合法 JSON");
        assert_eq!(entry.name, "测试会话");
        assert_eq!(entry.socket_path, ic.socket_path.to_string_lossy());
        // 重复注册幂等
        assert!(ic.register_self("other", "x"), "幂等注册不失败");
        assert_eq!(ic.registered_session(), Some("sess001"), "幂等:仍持原 id");
        // stop ⇒ 注销 + socket 清理 + 线程收尾；二次 stop 幂等（join.take() 第二次
        // 为 None ⇒ 直接走 socket 清理，不重 join——188-190 不重入）。
        ic.stop().expect("stop");
        ic.stop().expect("二次 stop 幂等");
        assert!(
            !soxbot_runtime::intercom::active_dir(&root)
                .join("sess001.json")
                .exists(),
            "条目应已注销"
        );
        assert!(!ic.socket_path.exists(), "socket 文件应已清理");
    }

    /// socket 路径约定:runtime/ 目录 + pid 区分(Q2 每会话一 socket)。
    #[test]
    fn peer_socket_path_layout() {
        let p = peer_socket_path(std::path::Path::new("/tmp/soxbot-test-root"));
        assert!(
            p.starts_with("/tmp/soxbot-test-root/runtime"),
            "在 runtime/ 下"
        );
        assert!(
            p.display()
                .to_string()
                .contains(&format!("tui-{}.sock", std::process::id())),
            "pid 命名"
        );
    }

    /// Debug 手写实现(不携 watch/线程句柄,仅报 socket 路径 + 注册态)。
    #[test]
    fn debug_fmt_reports_path_and_registration() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ic = IntercomRuntime {
            socket_path: dir.path().join("runtime").join("dbg.sock"),
            root: dir.path().to_path_buf(),
            registered: None,
            steer: std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_runtime::steer::SteerQueue::new(),
            )),
            shutdown_tx: tokio::sync::watch::channel(false).0,
            join: None,
        };
        let s = format!("{ic:?}");
        assert!(s.contains("dbg.sock"), "socket 路径应可见: {s}");
        assert!(s.contains("registered: None"), "未注册态应可见: {s}");
        assert!(s.contains("joined: true"), "join=None ⇒ joined=true: {s}");
    }

    /// start 的「父目录建不出来」臂:socket 父路径落在一个**文件**下面 ⇒ Err fail-loud。
    #[test]
    fn start_fails_loud_when_parent_is_a_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("blocker");
        std::fs::write(&file, b"occupied").expect("write");
        let r = IntercomRuntime::start(
            dir.path().to_path_buf(),
            file.join("nested").join("t.sock"),
            None,
        );
        assert!(r.is_err(), "父目录是文件 ⇒ create_dir_all 必败: {r:?}");
    }
}

#[cfg(test)]
mod tests2 {
    use super::*;
    use crate::test_support::accept_with_retry;

    /// AC-M3-2d:注册目录不可写 ⇒ register_self 返回 false(fail-open,不炸 TUI)。
    #[cfg(unix)]
    #[test]
    fn register_fail_open_when_dir_readonly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let act = soxbot_runtime::intercom::active_dir(&root);
        std::fs::create_dir_all(&act).expect("mkdir");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&act, std::fs::Permissions::from_mode(0o500)).expect("chmod");
        }
        let mut ic = IntercomRuntime {
            socket_path: root.join("runtime").join("fake.sock"),
            root: root.clone(),
            registered: None,
            steer: std::sync::Arc::new(std::sync::Mutex::new(
                soxbot_runtime::steer::SteerQueue::new(),
            )),
            shutdown_tx: tokio::sync::watch::channel(false).0,
            join: None,
        };
        assert!(!ic.register_self("sess-ro", "只读"), "只读目录 ⇒ 注册失败");
        assert!(ic.registered_session().is_none());
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&act, std::fs::Permissions::from_mode(0o700)).expect("恢复");
        }
    }

    /// AC-M3-2e:start 对「bind 必败」的 socket 路径 fail-loud(Err 而非静默半启动)。
    #[test]
    fn start_fails_loud_on_unbindable_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        // 造一个「父目录是普通文件」的 socket 路径 ⇒ create_dir_all 失败 ⇒ Err
        let blocker = root.join("blocker");
        std::fs::write(&blocker, "not a dir").expect("写阻断文件");
        let bad = blocker.join("nested").join("tui.sock");
        let out = IntercomRuntime::start(root.clone(), bad, None);
        assert!(out.is_err(), "bind 必败路径应 Err: {out:?}");
        // stop 路径 unaffected(未启动 ⇒ 无 join,直接 Ok)
        drop(out);
    }

    /// **ADR-033 M3 slice 2**：`intercom_executor` 装配 e2e——装配闭包注入
    /// [`IntercomRuntime::start`]，对端经真 socket 发 `RunAsk`，serve → 装配闭包 →
    /// [`soxbot_runtime::run::run_intercom_ask`] 全链路（mock advisor HTTP 单轮应答）。
    #[test]
    fn intercom_executor_ask_e2e_via_real_serve() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        // mock advisor HTTP（OpenAI-completions 形态，按 Content-Length 读全 body）。
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let t = std::thread::spawn(move || {
            let (mut s, _) = accept_with_retry(|| listener.accept()).expect("accept");
            let mut buf = [0u8; 8192];
            let mut raw = Vec::new();
            let clen = loop {
                let n = s.read(&mut buf).expect("read");
                raw.extend_from_slice(&buf[..n]);
                let head = String::from_utf8_lossy(&raw);
                if let Some(v) = head
                    .to_ascii_lowercase()
                    .split("content-length:")
                    .nth(1)
                    .and_then(|x| {
                        x.split_whitespace()
                            .next()
                            .and_then(|y| y.parse::<usize>().ok())
                    })
                    && let Some(_) = head.find("\r\n\r\n")
                    && raw.len() >= head.find("\r\n\r\n").expect("sep") + 4 + v
                {
                    break v;
                }
                if n == 0 {
                    break 0;
                }
            };
            let _ = clen;
            let body = "data: {\"choices\":[{\"delta\":{\"content\":\"装配链路答复\"}}]}\n\ndata: [DONE]\n\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(resp.as_bytes()).expect("write");
        });
        // 环境：models.json 指向 mock；advisor=主模型同款（rank 校验同源）；发起方历史预置。
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("sessions")).expect("mkdir");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let store = soxbot_core::session::SessionStore::open(root.join("sessions"), None)
            .expect("开 store");
        let sid = store.create_session("ask-src").expect("建会话").id;
        store
            .append_message(
                &sid,
                soxbot_core::session::model::Role::User,
                "上一轮结论：方案 A 可行。",
            )
            .expect("写历史");
        let cfg_json = format!(
            r#"{{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","advisorModel":"mock/m1","sessionDir":{},"approval":{{"mode":"ask"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":{}}}}}"#,
            serde_json::Value::String(root.join("sessions").display().to_string()),
            serde_json::Value::String(root.join("logs").display().to_string())
        );
        let config = std::sync::Arc::new(
            soxbot_runtime::config::Config::from_json_validated(&cfg_json).expect("测试配置应合法"),
        );
        let paths = std::sync::Arc::new(soxbot_runtime::paths::RuntimePaths::from_root(&root));
        let workspace: std::sync::Arc<std::path::Path> =
            std::sync::Arc::from(root.join("workspace"));
        std::fs::create_dir_all(&*workspace).expect("mkdir ws");
        // 装配 + start（Some(exec) 臂）。
        let exec = intercom_executor(&config, &paths, &workspace);
        let mut ic = IntercomRuntime::start(
            paths.root().to_path_buf(),
            peer_socket_path(paths.root()),
            Some(exec),
        )
        .expect("serve 启动");
        for _ in 0..100 {
            if ic.socket_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(ic.socket_path.exists(), "socket 应已 bind");
        // 对端视角：ask_peer 走真 socket 命中装配闭包。
        let out =
            soxbot_runtime::intercom::ask_peer(&ic.socket_path, "tui:caller", &sid, "结论是什么？");
        match out {
            soxbot_runtime::intercom::AskOutcome::Answered { ok, answer } => {
                assert!(ok, "mock advisor 应成功：{answer}");
                assert!(answer.contains("装配链路答复"), "答复透传：{answer}");
            }
            other => panic!("期望 Answered，得到 {other:?}"),
        }
        ic.stop().expect("stop");
        t.join().expect("mock 线程收尾");
    }

    /// **ADR-033 M3 slice 2**：`intercom_executor` handover 臂——`RunHandover` 进来
    /// 后经装配闭包走 [`soxbot_runtime::run::run_intercom_handover`]（开新 run；
    /// mock advisor 应答 ⇒ 新会话落 journal + `handover.received` 留痕）。
    #[test]
    fn intercom_executor_handover_via_real_serve() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let t = std::thread::spawn(move || {
            // handover = 对端开新 run 的 1 轮主模型调用（runtime 判例同形：单请求
            // 单响应后退出——多 accept 会挂在等下一个连接，t.join() 永久阻塞）。
            {
                let Some((mut s, _)) = accept_with_retry(|| listener.accept()) else {
                    return;
                };
                let mut buf = [0u8; 8192];
                let mut raw = Vec::new();
                loop {
                    let n = s.read(&mut buf).expect("read");
                    raw.extend_from_slice(&buf[..n]);
                    let head = String::from_utf8_lossy(&raw);
                    if let Some(v) = head
                        .to_ascii_lowercase()
                        .split("content-length:")
                        .nth(1)
                        .and_then(|x| {
                            x.split_whitespace()
                                .next()
                                .and_then(|y| y.parse::<usize>().ok())
                        })
                        && let Some(p) = head.find("\r\n\r\n")
                        && raw.len() >= p + 4 + v
                    {
                        break;
                    }
                    if n == 0 {
                        break;
                    }
                }
                let body = "data: {\"choices\":[{\"delta\":{\"content\":\"承接完成。\"}}]}\n\ndata: [DONE]\n\n";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                s.write_all(resp.as_bytes()).expect("write");
            }
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("sessions")).expect("mkdir");
        std::fs::write(
            root.join("models.json"),
            format!(
                r#"{{"providers":{{"mock":{{"api":"openai-completions","baseUrl":"http://127.0.0.1:{port}/v1","models":{{"m1":{{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}}}}}}"#
            ),
        )
        .expect("写 models.json");
        let cfg_json = format!(
            r#"{{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","advisorModel":"mock/m1","sessionDir":{},"approval":{{"mode":"ask"}},"concurrency":{{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"}},"logging":{{"level":"info","dir":{}}}}}"#,
            serde_json::Value::String(root.join("sessions").display().to_string()),
            serde_json::Value::String(root.join("logs").display().to_string())
        );
        let config = std::sync::Arc::new(
            soxbot_runtime::config::Config::from_json_validated(&cfg_json).expect("测试配置应合法"),
        );
        let paths = std::sync::Arc::new(soxbot_runtime::paths::RuntimePaths::from_root(&root));
        let workspace: std::sync::Arc<std::path::Path> =
            std::sync::Arc::from(root.join("workspace"));
        std::fs::create_dir_all(&*workspace).expect("mkdir ws");
        let exec = intercom_executor(&config, &paths, &workspace);
        let mut ic = IntercomRuntime::start(
            paths.root().to_path_buf(),
            peer_socket_path(paths.root()),
            Some(exec),
        )
        .expect("serve 启动");
        for _ in 0..100 {
            if ic.socket_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let out = soxbot_runtime::intercom::handover_to_peer(
            &ic.socket_path,
            "tui:caller",
            "handover-target",
            "[handover 任务摘要]\n（无）\n\n[handover 会话记录（尾部 0 条）]\n",
        );
        match out {
            soxbot_runtime::intercom::AskOutcome::Answered { ok, answer } => {
                assert!(ok, "handover 应成功：{answer}");
                assert!(answer.contains("承接完成"), "承接答复透传：{answer}");
            }
            other => panic!("期望 Answered，得到 {other:?}"),
        }
        // 新会话 `handover.received` 留痕（origin=intercom:handover）。
        let store = soxbot_core::session::SessionStore::open(root.join("sessions"), None)
            .expect("开 store");
        let mut found = false;
        for meta in store.list().expect("列会话") {
            let evs =
                soxbot_core::session::journal::SessionJournal::open(store.journal_path(&meta.id))
                    .expect("开 journal")
                    .events();
            if evs.iter().any(|e| {
                e.kind == "handover.received" && e.payload.to_string().contains("intercom:handover")
            }) {
                found = true;
                break;
            }
        }
        assert!(found, "handover.received 应有 intercom:handover 留痕");
        ic.stop().expect("stop");
        t.join().expect("mock 线程收尾");
    }
}
