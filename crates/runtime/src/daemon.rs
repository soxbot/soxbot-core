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
use crate::server::{serve_until_shared_at, ServerIdentity};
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
    let config = Arc::new(Config::load(&paths.root().join("config.json"))?);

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
    let bus = Arc::new(EventBus::new());

    let driver =
        RunDriver::from_config(Arc::clone(&config), Arc::clone(&paths), workspace, skills);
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
        .map_err(|e| crate::error::RuntimeError::io_bare(
            crate::error::IoOp::BindUnixSocket,
            std::io::Error::other(e.to_string()),
        ))?;

    rt.block_on(async move {
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        // 信号哨兵任务：SIGTERM / ctrl_c ⇒ 触发停机（serve 循环 draining）。
        tokio::spawn(async move {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("SIGTERM handler");
            tokio::select! {
                _ = term.recv() => {},
                _ = tokio::signal::ctrl_c() => {},
            }
            let _ = shutdown_tx.send(true);
        });
        let serve = serve_until_shared_at(
            crate::paths::RuntimePaths::resolve()?.socket(),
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
