//! **S3**：非阻塞 IO（`polling` 就绪通知）自管读取。
//!
//! 形态：**不用 ureq 读体**——自己连、自己写请求、`set_nonblocking(true)` + `Poller`
//! 等就绪；`T_idle` 内无任何字节 ⇒ 返回 `IdleTimeout` 并**析构 socket（真 close）**。
//!
//! 语义上它是唯一能做到「既真超时、又零泄漏」的形态，但代价是**放弃 ureq 的
//! 连接/HTTP/TLS 复用面**（https 腿需自管 TLS）⇒ MR-1.6 改动量最大。
//! 本 spike 只做 **http** 腿的最小验证（MR-1.7 只要求 S1 双态）。

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use polling::{Event, Events, Poller};

#[derive(Debug)]
pub struct Outcome {
    pub frames: usize,
    pub reason: &'static str,
}

pub fn run(addr: SocketAddr, idle: Duration) -> Result<Outcome, String> {
    let mut stream = TcpStream::connect(addr).map_err(|e| format!("connect: {e}"))?;
    stream
        .set_nonblocking(true)
        .map_err(|e| format!("set_nonblocking: {e}"))?;

    let req = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n\
         Content-Length: 2\r\nConnection: close\r\n\r\n{{}}",
        addr
    );
    write_all_nonblocking(&mut stream, req.as_bytes(), idle)?;

    let poller = Poller::new().map_err(|e| format!("poller: {e}"))?;
    // SAFETY：`add` 在 polling 3.x 标记为 unsafe，要求调用方保证「被注册的 fd 在
    // 注销前一直有效」。此处 `stream` 在整个函数作用域内始终存活，且从不 `delete`，
    // 满足该约束（进程级 spike，无跨线程注册竞争）。
    unsafe {
        poller
            .add(&stream, Event::readable(0))
            .map_err(|e| format!("poller.add: {e}"))?
    };

    let mut buf = [0u8; 4096];
    let mut events = Events::new();
    let mut frames = 0usize;
    let mut last_payload = Instant::now();

    loop {
        let idle_left = idle.saturating_sub(last_payload.elapsed());
        if idle_left.is_zero() {
            // ★ 真超时：直接返回；`stream` 随作用域析构 ⇒ FIN 发出 ⇒ 服务端侧可见关闭。
            return Ok(Outcome {
                frames,
                reason: "IdleTimeout",
            });
        }
        let n = poller
            .wait(&mut events, Some(idle_left))
            .map_err(|e| format!("poller.wait: {e}"))?;
        if n == 0 {
            return Ok(Outcome {
                frames,
                reason: "IdleTimeout",
            });
        }
        let _ready = events.iter().count(); // 必须消费以清空事件集

        match stream.read(&mut buf) {
            Ok(0) => {
                return Ok(Outcome {
                    frames,
                    reason: "Eof",
                    });
            }
            Ok(n) => {
                last_payload = Instant::now();
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                for chunk in text.split_inclusive('\n') {
                    if chunk.starts_with("data:") {
                        frames += 1;
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(e) => return Err(format!("read: {e}")),
        }
    }
}

fn write_all_nonblocking(
    stream: &mut TcpStream,
    bytes: &[u8],
    budget: Duration,
) -> Result<(), String> {
    let deadline = Instant::now() + budget;
    let mut off = 0;
    while off < bytes.len() {
        match stream.write(&bytes[off..]) {
            Ok(0) => return Err("write: 0".into()),
            Ok(n) => off += n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("write: budget exhausted".into());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(format!("write: {e}")),
        }
    }
    Ok(())
}
