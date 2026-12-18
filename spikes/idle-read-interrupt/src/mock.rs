//! 固定夹具：mock TCP server（可选 TLS）。
//!
//! 规格（Issue #153 §4.2 MR-1.2 **登记后不得静默变更**）：
//! `accept` → 写 3 个合法 SSE 帧 → **静默且不 `close`**。
//!
//! MR-1.4「服务端侧关闭」证据**只**采信本模块的记录：对端读返回 `Ok(0)` 或
//! `Err(ECONNRESET/EPIPE/关闭通知)` ⇒ 记「已关闭」。客户端自述一概不采。
//!
//! 帧形（与产品 provider 的 wire 面同形，`crates/core/src/provider/client.rs:1038`）：
//! `data: {"choices":[{"delta":{"content":"N"}}]}\n\n` ×3
//! 响应头**不带** `Content-Length`、**不用** chunked ⇒ 客户端视作
//! `BodyMode::CloseDelimited`（只能靠对端关闭收尾）——正是「静默不关」的场景。

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// 夹具对外句柄。
pub struct Mock {
    pub addr: SocketAddr,
    /// **服务端侧**观察到的「对端已关闭」（MR-1.4 唯一采信来源）。
    pub closed: Arc<AtomicBool>,
    /// 服务端侧带时间戳的原始日志（AC-1）。
    pub log: Arc<Mutex<Vec<String>>>,
}

pub fn start(tls: Option<Arc<rustls::ServerConfig>>) -> std::io::Result<Mock> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let closed = Arc::new(AtomicBool::new(false));
    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let (c, l) = (closed.clone(), log.clone());
        std::thread::spawn(move || serve(listener, tls, c, l));
    }
    Ok(Mock { addr, closed, log })
}

impl Mock {
    /// 等「服务端侧关闭」到点（上限 `grace`），返回是否观察到关闭。
    pub fn wait_closed(&self, grace: Duration) -> bool {
        let deadline = std::time::Instant::now() + grace;
        while std::time::Instant::now() < deadline {
            if self.closed.load(Ordering::SeqCst) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        self.closed.load(Ordering::SeqCst)
    }

    pub fn dump(&self) -> Vec<String> {
        self.log.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

fn now() -> String {
    let d = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    format!("t={}.{:03}", d.as_secs(), d.subsec_millis())
}

fn push(log: &Arc<Mutex<Vec<String>>>, msg: String) {
    let line = format!("{} {}", now(), msg);
    println!("MOCK {line}");
    if let Ok(mut g) = log.lock() {
        g.push(line);
    }
}

fn serve(
    listener: TcpListener,
    tls: Option<Arc<rustls::ServerConfig>>,
    closed: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<String>>>,
) {
    let (sock, peer) = match listener.accept() {
        Ok(v) => v,
        Err(e) => {
            push(&log, format!("accept-failed err={e}"));
            return;
        }
    };
    push(&log, format!("accept peer={peer}"));

    match tls {
        Some(cfg) => {
            let conn = match rustls::ServerConnection::new(cfg) {
                Ok(c) => c,
                Err(e) => {
                    push(&log, format!("tls-config-failed err={e}"));
                    return;
                }
            };
            let mut s = rustls::StreamOwned::new(conn, sock);
            // SO_RCVTIMEO 是 **socket 级** 选项，克隆 fd 上设置同样作用于 rustls 正在读的
            // 原始 fd；同时避开「`&mut s` 与 `&s.sock` 同时借用」的冲突。
            let probe = match s.sock.try_clone() {
                Ok(p) => p,
                Err(e) => {
                    push(&log, format!("try_clone-failed err={e}"));
                    return;
                }
            };
            drive(&mut s, &probe, &closed, &log);
        }
        None => {
            let mut s = sock;
            let probe = match s.try_clone() {
                Ok(p) => p,
                Err(e) => {
                    push(&log, format!("try_clone-failed err={e}"));
                    return;
                }
            };
            drive(&mut s, &probe, &closed, &log);
        }
    }
}

fn drive<S: Read + Write>(
    s: &mut S,
    sock: &TcpStream,
    closed: &Arc<AtomicBool>,
    log: &Arc<Mutex<Vec<String>>>,
) {
    // 1) 读请求头（best effort；夹具不解析请求内容）。
    sock.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut buf = [0u8; 4096];
    let mut head = Vec::new();
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 64 * 1024 {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => head.extend_from_slice(&buf[..n]),
            Err(e) => {
                push(log, format!("head-read-err err={e}"));
                break;
            }
        }
    }
    push(log, format!("request-head-bytes={}", head.len()));

    // 2) 响应头 + 3 个合法 SSE 帧。
    let mut payload = String::from(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: text/event-stream\r\n\
         Cache-Control: no-cache\r\n\
         Connection: close\r\n\r\n",
    );
    for i in 0..3 {
        payload.push_str(&format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{i}\"}}}}]}}\n\n"
        ));
    }
    if let Err(e) = s.write_all(payload.as_bytes()) {
        push(log, format!("write-err err={e}"));
        return;
    }
    let _ = s.flush();
    push(log, format!("frames-sent=3 bytes={} → 静默", payload.len()));

    // 3) 静默：不再写任何字节，也不主动 close；阻塞读以观察**对端**关闭（MR-1.4）。
    sock.set_read_timeout(Some(Duration::from_secs(120))).ok();
    loop {
        match s.read(&mut buf) {
            Ok(0) => {
                closed.store(true, Ordering::SeqCst);
                push(log, "peer-closed observed=read-returned-0".into());
                break;
            }
            Ok(n) => {
                push(log, format!("unexpected-client-bytes n={n}"));
            }
            Err(e) => {
                closed.store(true, Ordering::SeqCst);
                push(log, format!("peer-closed observed=read-err err={e}"));
                break;
            }
        }
    }
}

/// TLS 夹具：自签 CA + 由其签发的 `localhost` 叶证书。
///
/// 返回 `(服务端 rustls 配置, CA 证书 DER)`；客户端须把 `CA DER` 作为信任根，
/// 否则 `https://localhost:<port>` 的校验会失败（MR-1.7 的 https 腿）。
pub fn tls_fixture() -> std::io::Result<(Arc<rustls::ServerConfig>, Vec<u8>)> {
    use rcgen::{
        BasicConstraints, Certificate, CertificateParams, ExtendedKeyUsagePurpose, IsCa,
        KeyUsagePurpose,
    };

    let mut ca_params = CertificateParams::new(Vec::<String>::new());
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca = Certificate::from_params(ca_params)
        .map_err(|e| std::io::Error::other(format!("rcgen ca: {e}")))?;

    // SAN 同时含 `localhost` 与 `127.0.0.1`：**两腿都用 `127.0.0.1`**，以消除
    // 「域名解析」这一与 TLS 无关的混淆变量（首版 https 腿用 `localhost`，
    // 引入 1 个 mDNSResponder resolver socket ⇒ 假阳性 +1 fd）。
    let mut leaf_params =
        CertificateParams::new(vec!["localhost".to_string(), "127.0.0.1".to_string()]);
    leaf_params.is_ca = IsCa::NoCa;
    leaf_params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let leaf = Certificate::from_params(leaf_params)
        .map_err(|e| std::io::Error::other(format!("rcgen leaf: {e}")))?;

    let leaf_der = leaf
        .serialize_der_with_signer(&ca)
        .map_err(|e| std::io::Error::other(format!("rcgen sign: {e}")))?;
    let key_der = leaf.get_key_pair().serialize_der();
    let ca_der = ca
        .serialize_der()
        .map_err(|e| std::io::Error::other(format!("rcgen ca der: {e}")))?;

    let certs = vec![rustls::pki_types::CertificateDer::from(leaf_der)];
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
        key_der,
    ));
    let cfg = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| std::io::Error::other(format!("rustls server cfg: {e}")))?;

    Ok((Arc::new(cfg), ca_der))
}
