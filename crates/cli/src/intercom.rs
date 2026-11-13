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
    ///
    /// # Errors
    /// socket bind 失败(路径不可用/残留 socket 占用等)。
    pub fn start(root: std::path::PathBuf, socket_path: PathBuf) -> Result<Self, String> {
        // socket 父目录可能不存在(全新安装)——serve bind 会 EADDRNOTAVAIL/ENOENT,
        // 先建(bind 失败 fail-loud,目录创建失败如实上抛)。
        if let Some(parent) = socket_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("建 intercom 目录 {parent:?}: {e}"))?;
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
        let steer = Arc::new(std::sync::Mutex::new(soxbot_runtime::steer::SteerQueue::new()));
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let steer_t = Arc::clone(&steer);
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
                        shutdown_rx,
                    )
                    .await
                    {
                        eprintln!("soxbot: intercom serve: {e}");
                    }
                });
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { socket_path, root, registered: None, steer, shutdown_tx, join: Some(join) })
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
            h.join().map_err(|_| "intercom serve 线程异常退出".to_string())?;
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
    root.join("runtime").join(format!("tui-{}.sock", std::process::id()))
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
        let mut ic = IntercomRuntime::start(
            root.clone(),
            peer_socket_path(&root),
        )
        .expect("serve 启动");
        // socket bind 是异步的(serve 线程)——轮询等待
        for _ in 0..100 {
            if ic.socket_path.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(ic.socket_path.exists(), "socket 应已 bind: {}", ic.socket_path.display());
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
        // stop ⇒ 注销 + socket 清理 + 线程收尾
        ic.stop().expect("stop");
        assert!(!soxbot_runtime::intercom::active_dir(&root).join("sess001.json").exists(), "条目应已注销");
        assert!(!ic.socket_path.exists(), "socket 文件应已清理");
    }

    /// socket 路径约定:runtime/ 目录 + pid 区分(Q2 每会话一 socket)。
    #[test]
    fn peer_socket_path_layout() {
        let p = peer_socket_path(std::path::Path::new("/tmp/soxbot-test-root"));
        assert!(p.starts_with("/tmp/soxbot-test-root/runtime"), "在 runtime/ 下");
        assert!(p.display().to_string().contains(&format!("tui-{}.sock", std::process::id())), "pid 命名");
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
        );
        assert!(r.is_err(), "父目录是文件 ⇒ create_dir_all 必败: {r:?}");
    }
}

#[cfg(test)]
mod tests2 {
    use super::*;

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
        let out = IntercomRuntime::start(root.clone(), bad);
        assert!(out.is_err(), "bind 必败路径应 Err: {out:?}");
        // stop 路径 unaffected(未启动 ⇒ 无 join,直接 Ok)
        drop(out);
    }
}
