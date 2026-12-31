//! `smoke-host` —— #172 T3 冒烟宿主（AC-2 的「真实 server 侧」）
//!
//! 直调生产同源的 [`soxbot_runtime::server::serve_until`]（CLI 侧的 daemon 接线**已存在**：
//! `soxbot runtime start` 走 `daemon::serve_forever`；冒烟**不伪造**「CLI 起的 daemon」，
//! 如实以 serve_until 为宿主并登记缺口）。
//!
//! 用法：`SOXBOT_HOME=<隔离目录> cargo run -p soxbot-runtime --example smoke-host -- <socket_path>`
//! * 隔离 `SOXBOT_HOME` 由**调用方（冒烟脚本）**在 shell 层设置——工作区 `unsafe_code = "forbid"`
//!   ⇒ 本 host 不能 `env::set_var`（edition 2024 unsafe）；继承环境即可隔离。
//! 生命周期：绑定 socket 后常驻，stdin EOF ⇒ 优雅停机（shutdown watch）。

use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use soxbot_runtime::cancel::CancelRegistry;
use soxbot_runtime::config::ConcurrencyConfig;
use soxbot_runtime::dispatch::EventBus;
use soxbot_runtime::queue::RunGate;
use soxbot_runtime::server::{ServerIdentity, serve_until};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(socket_path) = args.find(|a| !a.starts_with("--")) else {
        eprintln!("usage: smoke-host <socket_path>");
        std::process::exit(2);
    };

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(async move {
        let identity = Arc::new(ServerIdentity::m1a("smoke-host"));
        let gate = Arc::new(RunGate::new(&ConcurrencyConfig {
            max_concurrent_runs: 1,
            per_session_max: 1,
            queue_policy: soxbot_runtime::config::QueuePolicy::Fifo,
        }));
        let cancel = Arc::new(CancelRegistry::new());
        let bus = Arc::new(EventBus::new());
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        // stdin EOF ⇒ 停机（父进程（冒烟脚本）关闭管道 = 受控收尾信号）。
        let mut stdin_eof = {
            let (tx, rx) = tokio::sync::watch::channel(false);
            std::thread::spawn(move || {
                let mut buf = [0u8; 64];
                let _ = std::io::stdin().read(&mut buf); // EOF ⇒ 返回
                let _ = tx.send(true);
            });
            rx
        };

        let server = tokio::spawn(serve_until(
            socket_path.clone(),
            identity,
            gate,
            cancel,
            bus,
            shutdown_rx,
        ));

        // 就绪探针：socket 文件出现即就绪（bounded——不裸 sleep 等待）。
        let mut waited = 0u64;
        while !std::path::Path::new(&socket_path).exists() {
            if waited > 10_000 {
                eprintln!("smoke-host: socket 未在 10s 内就绪");
                std::process::exit(1);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            waited += 20;
        }
        println!("READY");

        tokio::select! {
            _ = stdin_eof.changed() => {}
            r = server => {
                if let Ok(Err(e)) = r {
                    eprintln!("smoke-host: serve_until 错误：{e}");
                    std::process::exit(1);
                }
            }
        }
        let _ = shutdown_tx.send(true);
    });
}
