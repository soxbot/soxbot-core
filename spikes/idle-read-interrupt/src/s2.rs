//! **S2**：独立 reader 线程 + 消费侧 `recv_timeout`。
//!
//! 形态：主线程用 `recv_timeout(T_idle)` 等「下一行」；到点即向调用方返回 `IdleTimeout`。
//! **但**阻塞在 `BufReader::read_line` 上的 reader 线程**无法被回收**（Rust 无安全线程终止），
//! 它继续持有 `BodyReader` ⇒ 连接不会被 `close`。
//!
//! 这正是 #153 §4.3 规则 3 预设的形态：「仅 S2 可用（MR-1.5 增量 > 0）⇒ 提交业主判定」。
//! 本模块**刻意不做**任何补救，以得到未加修饰的测量值。

use std::io::BufRead;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use ureq::Agent;

#[derive(Debug)]
pub struct Outcome {
    /// 读到 `data:` 帧的条数。
    pub frames: usize,
    /// 结束原因（`IdleTimeout` / `Eof` / `ServerError`）。
    pub reason: &'static str,
}

pub fn run(agent: &Agent, url: &str, idle: Duration) -> Result<Outcome, String> {
    let resp = agent
        .post(url)
        .header("Content-Type", "application/json")
        .send("{}")
        .map_err(|e| format!("send: {e}"))?;

    let reader = std::io::BufReader::new(resp.into_body().into_reader());
    let (tx, rx) = mpsc::channel::<String>();

    // ★ 泄漏点：该线程在 idle 超时后仍阻塞在 read_line 上，且无人能 join/终止它。
    std::thread::spawn(move || {
        let mut r = reader;
        loop {
            let mut line = String::new();
            match r.read_line(&mut line) {
                Ok(0) => {
                    let _ = tx.send("\u{0}EOF".to_string());
                    break;
                }
                Ok(_) => {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(format!("\u{0}ERR{e}"));
                    break;
                }
            }
        }
    });

    let mut frames = 0usize;
    loop {
        match rx.recv_timeout(idle) {
            Ok(l) if l.starts_with('\u{0}') => {
                return Ok(Outcome {
                    frames,
                    reason: if l.contains("EOF") {
                        "Eof"
                    } else {
                        "ServerError"
                    },
                });
            }
            Ok(l) => {
                if l.starts_with("data:") {
                    frames += 1;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                return Ok(Outcome {
                    frames,
                    reason: "IdleTimeout",
                });
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Ok(Outcome {
                    frames,
                    reason: "Eof",
                });
            }
        }
    }
}
