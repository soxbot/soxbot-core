//! daemon 生产装配（CLI-8 T1，#194）。
//!
//! `soxbot runtime start` 取得锁后进入本模块的 [`serve_forever`]：装 config /
//! RunDriverHandle / 共享 steer 队列，运行 [`serve_until_shared_at`] accept 循环
//! 直到 SIGTERM / ctrl_c（T10 `stop` 属后续——当前以信号收尾）。
//!
//! 锁语义：`ExclusiveLock`（flock）由本函数持有直至返回——**锁保活 = daemon 存活**
//!（`lifecycle::start` 的 E1/E2 语义不变）。
//!
//! 与 TUI wait-peer 面（`serve_until_shared` 恒 `run_driver=None`）的差异：本装配
//! 注入 `Some(handle)` ⇒ RunStart / ApprovalAnswer 真承接（T12-T2 执行核）。

use std::sync::Arc;

use crate::cancel::CancelRegistry;
use crate::config::Config;
use crate::dispatch::EventBus;
use crate::paths::RuntimePaths;
use crate::queue::RunGate;
use crate::run_driver::{RunDriver, RunDriverHandle};
use crate::server::{ServerIdentity, serve_until_shared_at};
use crate::steer::SteerQueue;

/// 生产装配并阻塞运行 daemon serve 循环（SIGTERM / ctrl_c 停机）。
///
/// # Errors
/// config 加载失败 / store 打开失败 / socket bind 失败 ⇒ [`crate::error::RuntimeError`]
///（fail-loud——R3：环境故障显式暴露，不静默降级）。
///
/// # Panics
/// 信号注册失败（环境不支持 ⇒ daemon 无法受控停机，早失败）。
pub fn serve_forever(lock: crate::lock::ExclusiveLock) -> Result<(), crate::error::RuntimeError> {
    let paths = Arc::new(RuntimePaths::resolve()?);
    serve_forever_at(paths, lock)
}

/// [`serve_forever`] 的装配体（路径由调用方注入——可测性抽取：进程内测试用临时
/// root 直接驱动生产装配，无需改环境变量；`serve_forever` 仅负责 `resolve()`）。
///
/// # Errors
/// 同 [`serve_forever`]。
///
/// # Panics
/// 同 [`serve_forever`]。
///
/// 启动清扫（可测性抽取，0.9.0 delta 评审 N5）：封装「清扫 + 提示行」——清扫数
/// 返回给调用方，提示行走 i18n 表（F1 整改口径；lang 沿 config.lang 判定链）。
fn sweep_stale_peer_sockets(paths: &RuntimePaths, lang_override: Option<&str>) -> usize {
    let swept = crate::intercom::cleanup_stale_peer_sockets(&paths.root().join("runtime"));
    if swept > 0 {
        let lang = soxbot_core::i18n::resolve_lang(lang_override).lang;
        eprintln!(
            "{}",
            soxbot_core::i18n::Key::RuntimeStalePeerSwept.render(lang, &[&swept.to_string()])
        );
    }
    swept
}

fn serve_forever_at(
    paths: Arc<RuntimePaths>,
    lock: crate::lock::ExclusiveLock,
) -> Result<(), crate::error::RuntimeError> {
    let config = Arc::new(Config::load(&paths.root().join("config.json"))?);

    // 启动清扫（2026-12-10 业主裁定「stale 自愈」）：残留 TUI peer socket
    // （上次 TUI 被杀未清理）探活不达即删——持锁者是唯一正当清扫者；
    // I/O 面 best-effort，不阻塞启动。
    // 清扫数由 sweep_stale_peer_sockets 内部消费（提示行）；此处丢弃即可。
    let _swept = sweep_stale_peer_sockets(&paths, config.lang.as_deref());

    // 工作区 = daemon 启动时的 cwd（RunStart 的工具执行根；attach 客户端侧 cwd
    // 语义属 CLI-8 T2 讨论——daemon 单工作区首版，诚实留痕）。
    let workspace =
        Arc::new(std::env::current_dir().unwrap_or_else(|_| paths.root().to_path_buf()));
    let skills = Arc::new(soxbot_core::prompt::SkillRoots::from_layout(
        paths.root(),
        &workspace,
    ));

    // daemon 级共享 steer 队列（#171 T1：跨连接入队；RunOverrides 排水口）。
    let steer = Arc::new(std::sync::Mutex::new(SteerQueue::new()));

    let gate = Arc::new(RunGate::new(&config.concurrency));
    let cancel_reg = Arc::new(CancelRegistry::new());
    let bus = Arc::new(EventBus::with_backpressure(
        // **#232 T7（AC-6）**：容量来自 `run.eventCapacity`（缺省 256）——它同时是
        // `EventsResume` 的**历史窗口**大小（ADR-136 §4 登记的那条边界现在可配）。
        config.run.resolved_event_capacity(),
        // **#232 T7（AC-6）**：背压策略也接配置（`run.eventBackpressure`，缺省 drop-oldest）。
        config.run.resolved_event_backpressure(),
    ));

    let driver = RunDriver::from_config(Arc::clone(&config), Arc::clone(&paths), workspace, skills);
    let driver = RunDriver {
        steer_inbox: Some(Arc::clone(&steer)),
        ..driver
    };
    let handle = Arc::new(RunDriverHandle::new(
        driver,
        Arc::clone(&gate),
        Arc::clone(&cancel_reg),
        Arc::clone(&bus),
    ));

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            crate::error::RuntimeError::io_bare(
                crate::error::IoOp::BindUnixSocket,
                std::io::Error::other(e.to_string()),
            )
        })?;

    rt.block_on(async move {
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        // 信号哨兵任务：SIGTERM / ctrl_c ⇒ 触发停机（serve 循环 draining）。
        // Windows（#223 M2）没有 SIGTERM（tokio::signal::unix 在那边不存在），
        // 只监听 ctrl_c（Ctrl+C / Ctrl+Break 的控制台关闭由 OS 直接终止进程）。
        tokio::spawn(async move {
            #[cfg(unix)]
            {
                let mut term =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                        .expect("SIGTERM handler");
                tokio::select! {
                    _ = term.recv() => {},
                    _ = tokio::signal::ctrl_c() => {},
                }
            }
            #[cfg(not(unix))]
            {
                let _ = tokio::signal::ctrl_c().await;
            }
            let _ = shutdown_tx.send(true);
        });
        let serve = serve_until_shared_at(
            paths.socket(),
            Arc::new(ServerIdentity::m1a("daemon")),
            gate,
            cancel_reg,
            bus,
            steer,
            None, // intercom 执行核（wait-peer 面不挂——CLI-8 范围外）
            shutdown_rx,
            paths,
            Some(handle),
        );
        let result = serve.await;
        // serve 返回（停机 / bind 失败）后 drop 锁（flock 释放）。
        drop(lock);
        result
    })
}

#[cfg(test)]
mod tests {
    use super::{serve_forever_at, sweep_stale_peer_sockets};
    use crate::paths::RuntimePaths;
    use std::sync::Arc;

    /// 临时 root + 最小 config.json（必填字段对齐 schema required，同 server.rs test_paths 口径）。
    fn test_root(tag: &str) -> Arc<RuntimePaths> {
        let d = std::env::temp_dir().join(format!(
            "rt-d-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).expect("mkdir");
        std::fs::write(
            d.join("config.json"),
            serde_json::json!({
                "schema_version": 1,
                "defaultProvider": "openai",
                "defaultModel": "gpt-test",
                "defaultThinkingLevel": "off",
                "sessionDir": "sessions",
                "approval": {"mode": "ask"},
                "concurrency": {"max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo"},
                "logging": {"level": "info", "dir": "logs"}
            })
            .to_string(),
        )
        .expect("write config");
        Arc::new(RuntimePaths::from_root(d))
    }

    /// N5（0.9.0 delta 评审）：启动清扫可测性抽取的直接测试——stale 命中返回计数；
    /// 无残留返回 0；目录缺失不炸（提示行分支与清扫同 fn，region 覆盖由此达）。
    #[test]
    fn sweep_stale_peer_sockets_counts_dead_only() {
        let paths = test_root("sweep");
        std::fs::create_dir_all(paths.root().join("runtime")).expect("mkdir");
        let stale = paths.root().join("runtime").join("tui-777777.sock");
        std::fs::write(&stale, b"dead").expect("冒充死 socket");
        assert_eq!(sweep_stale_peer_sockets(&paths, None), 1, "清扫 1 个 stale");
        assert!(!stale.exists(), "stale 已删");
        assert_eq!(sweep_stale_peer_sockets(&paths, None), 0, "幂等：再扫 0");
        // 目录缺失 ⇒ 0 不炸。
        let empty = test_root("sweep-empty");
        assert_eq!(sweep_stale_peer_sockets(&empty, None), 0);
    }

    /// 锁文件缺失（父目录不可创建）⇒ fail-loud，装配体不被调用。
    #[test]
    fn serve_forever_at_missing_config_fails_loud() {
        let paths = test_root("nocfg");
        std::fs::remove_file(paths.root().join("config.json")).expect("rm config");
        let lock =
            match crate::lock::try_acquire(&paths.root().join("daemon.lock")).expect("lock io") {
                crate::lock::LockOutcome::Acquired(l)
                | crate::lock::LockOutcome::StaleTakenOver(l) => l,
                crate::lock::LockOutcome::Held => panic!("锁不应被占"),
            };
        // Config::load 缺文件 ⇒ Err（R3 fail-loud：环境故障显式暴露，不静默降级）。
        let r = serve_forever_at(Arc::clone(&paths), lock);
        assert!(r.is_err(), "缺 config.json 必须失败，实得 Ok");
    }

    /// 生产装配全路径：config 装载 → RunDriver 构造 → serve 循环 bind socket →
    /// SIGTERM 哨兵触发 graceful 停机 ⇒ Ok 返回 + flock 释放。
    #[test]
    fn serve_forever_at_serves_then_sigterm_ok() {
        let paths = test_root("sigterm");
        let lock_path = paths.root().join("daemon.lock");
        let lock = match crate::lock::try_acquire(&lock_path).expect("lock io") {
            crate::lock::LockOutcome::Acquired(l) | crate::lock::LockOutcome::StaleTakenOver(l) => {
                l
            }
            crate::lock::LockOutcome::Held => panic!("锁不应被占"),
        };
        let socket = paths.socket();
        let pid = std::process::id();
        // 哨兵线程：等 socket 就绪后向自身发 SIGTERM（触发 serve_forever_at 的信号哨兵）。
        let ready_sock = socket.clone();
        std::thread::spawn(move || {
            for _ in 0..200 {
                if ready_sock.exists() {
                    // 让 accept 循环先进入 select!（bind 完成 ≠ 已在 select 等待）。
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let _ = std::process::Command::new("kill")
                        .args(["-TERM", &pid.to_string()])
                        .status();
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        });
        let r = serve_forever_at(paths, lock);
        assert!(r.is_ok(), "SIGTERM 停机应 Ok 返回，实得 {r:?}");
        // flock 已释放：可再次取得（残留锁文件 ⇒ StaleTakenOver 是 E2 正确语义，两臂皆可）。
        // F2（0.9.0 评审）：macOS 下 close fd → 立即重取偶现瞬时 Held（内核 flock
        // 释放传播竞争，lock.rs #112-P4c 同因先例）⇒ 有界重试容忍瞬时态；
        // 持续 Held（真持有者未退）仍判失败——语义不弱化。
        let mut again = crate::lock::LockOutcome::Held;
        for _ in 0..10 {
            match crate::lock::try_acquire(&lock_path).expect("lock io 2") {
                crate::lock::LockOutcome::Held => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                ok => {
                    again = ok;
                    break;
                }
            }
        }
        assert!(
            again.acquired(),
            "serve 返回后锁必须已释放（有界重试后仍 Held 判失败），实得 {again:?}"
        );
    }
}
