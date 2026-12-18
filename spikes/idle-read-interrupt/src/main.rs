//! spike #3（Issue #153）：中断阻塞读三方案验证 —— 测量驱动。
//!
//! 每次进程只跑 **1 次**（`run-all.sh` 循环 N=5）：线程/句柄增量必须在**干净进程**里
//! 测（MR-1.5），跨 run 复用进程会被上一 run 的残留线程污染。
//!
//! 输出为机读行（供 `run-all.sh` 落证据、供 §4.3 机械判定）：
//!
//! ```text
//! ENV rustc=.. os=.. ureq=3.4.2 proxy_vars=none
//! RESULT case=s1 tls=0 idle_ms=2000 elapsed_ms=2003.4 outcome=IdleTimeout frames=3 \
//!        server_closed=1 threads_pre=2 threads_post=2 threads_delta=0 fds_pre=11 fds_post=11 fds_delta=0
//! ```

mod mock;
mod s1;
mod s2;
mod s3;

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Case {
    S1,
    S2,
    S3,
}

struct Args {
    case: Case,
    idle: Duration,
    tls: bool,
    label: String,
    grace: Duration,
}

fn parse_args() -> Result<Args, String> {
    let mut case = None;
    let mut idle_ms = 2000u64;
    let mut tls = false;
    let mut label = String::new();
    let mut grace_ms = 3000u64;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--case" => {
                case = Some(match it.next().ok_or("--case 缺值")?.as_str() {
                    "s1" => Case::S1,
                    "s2" => Case::S2,
                    "s3" => Case::S3,
                    other => return Err(format!("未知 case: {other}")),
                })
            }
            "--idle-ms" => {
                idle_ms = it
                    .next()
                    .ok_or("--idle-ms 缺值")?
                    .parse()
                    .map_err(|e| format!("{e}"))?
            }
            "--tls" => tls = true,
            "--label" => label = it.next().ok_or("--label 缺值")?,
            "--grace-ms" => {
                grace_ms = it
                    .next()
                    .ok_or("--grace-ms 缺值")?
                    .parse()
                    .map_err(|e| format!("{e}"))?
            }
            other => return Err(format!("未知参数: {other}")),
        }
    }
    Ok(Args {
        case: case.ok_or("必须给 --case")?,
        idle: Duration::from_millis(idle_ms),
        tls,
        label,
        grace: Duration::from_millis(grace_ms),
    })
}

/// MR-1.5：`ps -M <pid>` 线程行数 − 表头；`lsof -p <pid>` 行数 − 表头。
/// `None` = 工具缺失/失败（按 §4.3「缺失即 Fail」处理，判定时不得当 0 用）。
fn sys_counts() -> (Option<usize>, Option<usize>) {
    let pid = std::process::id().to_string();
    let threads = std::process::Command::new("ps")
        .args(["-M", &pid])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .count()
                .saturating_sub(1)
        });
    let fds = std::process::Command::new("lsof")
        .args(["-p", &pid])
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .count()
                .saturating_sub(1)
        });
    (threads, fds)
}

/// MR-1.5 的**无偏差交叉核对**：直接数自身 `/dev/fd` 条目，不经子进程。
///
/// 为何需要：`lsof -p <self>` 由 `Command::output()` 启动，其 stdout/stderr 管道会**临时
/// 给本进程加 fd**，使被测量对象被测量行为本身污染（详见 ADR「方法论事故」）。`/dev/fd`
/// 计数无此偏差，故与登记口径**并列登记**（不得替换，只作交叉核对）。
fn fd_count_devfd() -> Option<usize> {
    std::fs::read_dir("/dev/fd").ok().map(|d| d.count())
}

fn cmd1(prog: &str, args: &[&str]) -> String {
    std::process::Command::new(prog)
        .args(args)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "?".into())
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("参数错误: {e}");
            std::process::exit(2);
        }
    };

    // MR-1.1 环境固定项登记。
    let proxy_vars = [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
    ]
    .iter()
    .filter(|k| std::env::var(k).is_ok())
    .count();
    println!(
        "ENV rustc=\"{}\" os=macOS/{} arch={} ureq=3.4.2 proxy_vars={} label={}",
        cmd1("rustc", &["-V"]),
        cmd1("sw_vers", &["-productVersion"]),
        std::env::consts::ARCH,
        if proxy_vars == 0 { "none" } else { "PRESENT!" },
        args.label
    );

    // 夹具（MR-1.2）。
    let (tls_cfg, ca_der) = if args.tls {
        match mock::tls_fixture() {
            Ok(v) => (Some(v.0), Some(v.1)),
            Err(e) => {
                eprintln!("TLS 夹具构建失败: {e}");
                std::process::exit(3);
            }
        }
    } else {
        (None, None)
    };
    let mock = match mock::start(tls_cfg) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("夹具启动失败: {e}");
            std::process::exit(3);
        }
    };
    // 两腿同 host（`127.0.0.1`）：TLS 是唯一自变量，避免 resolver confound。
    let scheme = if args.tls { "https" } else { "http" };
    let url = format!(
        "{scheme}://127.0.0.1:{}/v1/chat/completions",
        mock.addr.port()
    );

    // 基线：**在夹具线程已存在之后**取，故增量只反映客户端侧（MR-1.5）。
    let (th_pre, fd_pre) = sys_counts();
    let devfd_pre = fd_count_devfd();
    let started = Instant::now();

    // 三案（各自独立作用域，便于在取后置计数前析构）。
    let outcome: Result<(usize, &'static str), String> = match args.case {
        Case::S1 => {
            let agent = s1::make_agent(Some(args.idle), ca_der);
            let r = run_s1(&agent, &url, args.idle);
            drop(agent);
            r
        }
        Case::S2 => {
            // ★ 对照组：**不装** FixedIdle 层（产品原样），否则只是把 S1 再测一遍。
            let agent = s1::make_agent(None, ca_der);
            let r = s2::run(&agent, &url, args.idle).map(|o| (o.frames, o.reason));
            drop(agent);
            r
        }
        Case::S3 => s3::run(mock.addr, args.idle).map(|o| (o.frames, o.reason)),
    };
    let elapsed = started.elapsed();

    // 服务端侧关闭观察（MR-1.4）——须给对端一点时间把 FIN 走完。
    let closed = mock.wait_closed(args.grace);
    let (th_post, fd_post) = sys_counts();
    let devfd_post = fd_count_devfd();

    let delta = |pre: Option<usize>, post: Option<usize>| -> String {
        match (pre, post) {
            (Some(a), Some(b)) => (b as i64 - a as i64).to_string(),
            _ => "NA".to_string(),
        }
    };

    match outcome {
        Ok((frames, reason)) => println!(
            "RESULT case={} tls={} idle_ms={} elapsed_ms={:.1} outcome={} frames={} \
             server_closed={} threads_pre={:?} threads_post={:?} threads_delta={} \
             fds_pre={:?} fds_post={:?} fds_delta={} \
             devfd_pre={:?} devfd_post={:?} devfd_delta={}",
            args.label,
            args.tls as u8,
            args.idle.as_millis(),
            elapsed.as_secs_f64() * 1000.0,
            reason,
            frames,
            closed as u8,
            th_pre,
            th_post,
            delta(th_pre, th_post),
            fd_pre,
            fd_post,
            delta(fd_pre, fd_post),
            devfd_pre,
            devfd_post,
            delta(devfd_pre, devfd_post),
        ),
        Err(e) => println!(
            "RESULT case={} tls={} idle_ms={} elapsed_ms={:.1} outcome=ERROR detail=\"{}\" \
             server_closed={} threads_pre={:?} threads_post={:?} threads_delta={} \
             fds_pre={:?} fds_post={:?} fds_delta={} \
             devfd_pre={:?} devfd_post={:?} devfd_delta={}",
            args.label,
            args.tls as u8,
            args.idle.as_millis(),
            elapsed.as_secs_f64() * 1000.0,
            e.replace('"', "'"),
            closed as u8,
            th_pre,
            th_post,
            delta(th_pre, th_post),
            fd_pre,
            fd_post,
            delta(fd_pre, fd_post),
            devfd_pre,
            devfd_post,
            delta(devfd_pre, devfd_post),
        ),
    }

    for l in mock.dump() {
        println!("MOCKLOG {}", l.trim_start_matches("t="));
    }

    // S2 的泄漏线程会阻止进程正常退出：这里**不**强退，交由 run-all.sh 的 timeout 兜底，
    // 以便「进程内线程数」这一事实在退出前就已落盘（上面已打印）。
    if args.case == Case::S2 {
        println!("NOTE s2-detached-reader-thread-still-blocked exit=forced");
        std::process::exit(0);
    }
}

/// S1 的驱动：`BufReader::read_line`（与产品 `client.rs:432` 同一原语）。
fn run_s1(agent: &ureq::Agent, url: &str, idle: Duration) -> Result<(usize, &'static str), String> {
    use std::io::BufRead;

    let resp = agent
        .post(url)
        .header("Content-Type", "application/json")
        .send("{}")
        .map_err(|e| format!("send: {e}"))?;
    let mut reader = std::io::BufReader::new(resp.into_body().into_reader());
    let mut frames = 0usize;
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => return Ok((frames, "Eof")),
            Ok(_) => {
                if line.starts_with("data:") {
                    frames += 1;
                }
            }
            Err(e) => {
                // 期望：S1 使读在 T_idle 后返回错误（TimedOut / Other）。
                let kind = e.kind();
                let _ = idle;
                return Ok((
                    frames,
                    match kind {
                        std::io::ErrorKind::TimedOut => "IdleTimeout",
                        std::io::ErrorKind::WouldBlock => "IdleTimeout",
                        _ => "ReadError",
                    },
                ));
            }
        }
    }
}
