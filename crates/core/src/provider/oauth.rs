//! OAuth 引擎（`plan-onboard-provider-login` S4 / D7）。
//!
//! 两条公开可跑的授权流（**不借用第三方 client_id**，D9）：
//!
//! - **回环 PKCE**（OpenRouter 无 client_id）：生 `code_verifier`/`code_challenge`（S256）
//!   → 在 `127.0.0.1:<任意空闲端口>` 起一次性回调 → 浏览器打开 `authorize_url`
//!   → 收到 `?code=` → `POST` 交换（一次）→ 得到 API key。
//! - **设备码**（Qwen Coder，RFC 8628）：`POST device/code` → 打印 `verification_uri_complete`
//!   → 按 `interval` 轮询 `token` 端点，直到 `authorization_pending` 结束。
//!
//! 三条纪律：
//!
//! 1. **纯逻辑可离线测**：HTTP 是注入的 `HttpExchange`（`ureq` 在 [`UreqExchange`]），
//!    轮询的 `sleep` 与「现在」也是注入的 —— 超时/慢下来/拒绝/成功全部可单测，不碰网络。
//! 2. **凭据不落日志**：`device_code` / `code_verifier` / `access_token` 不进任何文案
//!    （错误消息只带 OAuth 的 `error` 标识与 HTTP 状态）。
//! 3. **零新依赖**：`ureq`（core 已有）+ `std::net::TcpListener` + 本仓 `encoding`。

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::encoding::{base64url_encode_nopad, sha256_bytes};

/// OAuth 流程错误（**不含凭据**：只有 OAuth `error` 标识 / 状态码 / 阶段名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OAuthError {
    /// HTTP 传输失败（`{}` = 底层 reason，原样）。
    Network(String),
    /// 非 2xx（状态码 + 可选 OAuth `error` 标识，**不含响应体其它部分**）。
    Http { status: u16, error: Option<String> },
    /// 响应不是预期 JSON 形状。
    BadJson(String),
    /// 授权被拒绝 / 过期 / 用户取消（`{}` = 原因标识）。
    Denied(String),
    /// 回调没在期限内到达（`{}` = 等待秒数）。
    CallbackTimeout(u64),
    /// 回调到达但缺少 `code`（用户拒绝或服务端错误）。
    CallbackNoCode(String),
    /// 等用户点「授权」时超时（`{}` = 秒数）。
    DeviceTimeout(u64),
    /// 本地回环端口无法绑定（`{}` = 系统 reason）。
    Bind(String),
    /// 密码学随机源不可用（`{}` = 系统 reason）。**必须 fail-closed**：不降级到弱随机。
    Random(String),
}

impl OAuthError {
    /// 简短原因串（供上层拼进三语文案；**绝不含凭据**）。
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::Network(why) => format!("network: {why}"),
            Self::Http { status, error } => match error {
                Some(e) => format!("HTTP {status}: {e}"),
                None => format!("HTTP {status}"),
            },
            Self::BadJson(why) => format!("bad json: {why}"),
            Self::Denied(why) => format!("denied: {why}"),
            Self::CallbackTimeout(secs) => format!("no callback within {secs}s"),
            Self::CallbackNoCode(why) => format!("callback without code: {why}"),
            Self::DeviceTimeout(secs) => format!("not approved within {secs}s"),
            Self::Bind(why) => format!("bind: {why}"),
            Self::Random(why) => format!("no cryptographic randomness: {why}"),
        }
    }
}

impl std::fmt::Display for OAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detail())
    }
}

impl std::error::Error for OAuthError {}

/// 一次 HTTP 交换（注入面：单测可脚本化，生产走 [`UreqExchange`]）。
///
/// `body` 是 `application/x-www-form-urlencoded` 形式（授权码换 key 走 JSON，见 [`json_post`]）。
pub trait HttpExchange {
    /// `POST url`，`form` 为键值对；返回 `(状态码, 响应体)`。
    ///
    /// # Errors
    /// 传输失败（DNS/TLS/连接/超时）——**非 2xx 是 `Ok`**（上层按 OAuth 语义解析）。
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, String), String>;
    /// `POST url`，JSON 体；返回 `(状态码, 响应体)`。
    ///
    /// # Errors
    /// 传输失败（同上）。
    fn post_json(&self, url: &str, body: &serde_json::Value) -> Result<(u16, String), String>;
    /// `POST url`，JSON 体 + `Authorization: Bearer` 头（Code Assist 等需要鉴权的端点）。
    ///
    /// 缺省实现忽略鉴权头（旧测试替身不用改）；生产实现 [`UreqExchange`] 覆盖。
    ///
    /// # Errors
    /// 传输失败（同上）。
    fn post_json_bearer(
        &self,
        url: &str,
        bearer: &str,
        body: &serde_json::Value,
    ) -> Result<(u16, String), String> {
        let _ = bearer;
        self.post_json(url, body)
    }
}

/// 生产实现：`ureq`（30s 超时，非 2xx 不报错）。
#[derive(Debug, Clone, Copy, Default)]
pub struct UreqExchange;

impl UreqExchange {
    fn agent() -> ureq::Agent {
        ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .new_agent()
    }
    fn read_body(resp: ureq::http::Response<ureq::Body>) -> Result<(u16, String), String> {
        let status = resp.status().as_u16();
        let mut body = String::new();
        use std::io::Read as _;
        resp.into_body()
            .into_reader()
            .take(1024 * 1024)
            .read_to_string(&mut body)
            .map_err(|e| e.to_string())?;
        Ok((status, body))
    }
}

impl HttpExchange for UreqExchange {
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, String), String> {
        let agent = Self::agent();
        let resp = agent
            .post(url)
            .header("Accept", "application/json")
            .send_form(form.iter().copied())
            .map_err(|e| e.to_string())?;
        Self::read_body(resp)
    }

    fn post_json(&self, url: &str, body: &serde_json::Value) -> Result<(u16, String), String> {
        let agent = Self::agent();
        let resp = agent
            .post(url)
            .header("Accept", "application/json")
            .send_json(body)
            .map_err(|e| e.to_string())?;
        Self::read_body(resp)
    }

    fn post_json_bearer(
        &self,
        url: &str,
        bearer: &str,
        body: &serde_json::Value,
    ) -> Result<(u16, String), String> {
        let agent = Self::agent();
        let resp = agent
            .post(url)
            .header("Accept", "application/json")
            .header("Authorization", &format!("Bearer {bearer}"))
            .send_json(body)
            .map_err(|e| e.to_string())?;
        Self::read_body(resp)
    }
}

/// 轮询/等待的可注入时钟（单测不真等）。
pub trait PollClock {
    /// 当前时刻。
    fn now(&self) -> Instant;
    /// 等待（生产 = `std::thread::sleep`；单测 = 记录并立即返回）。
    fn sleep(&mut self, dur: Duration);
    /// 用户在等设备码时是否要求取消（交互输入线程可置位）。
    fn cancelled(&self) -> bool {
        false
    }
}

/// 生产时钟。
#[derive(Debug, Clone, Copy, Default)]
pub struct RealClock;

impl PollClock for RealClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn sleep(&mut self, dur: Duration) {
        std::thread::sleep(dur);
    }
}

/// PKCE 对（RFC 7636）：`verifier` 保密，`challenge` 公开（进授权 URL）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PkcePair {
    pub verifier: String,
    pub challenge: String,
}

/// 生成 PKCE 对：32 随机字节 ⇒ base64url（43 字符，满足 43–128 要求）+ S256 挑战。
///
/// 随机源：`/dev/urandom`（macOS/Linux 都有）；**读失败 ⇒ fail-closed 返回 `Err`**。
/// PKCE 的安全性完全依赖 verifier 不可预测，因此绝不降级到时间/pid 派生的弱随机
/// （0.11.1 评审 round 3 BLOCKER）。
///
/// # Errors
/// 系统随机源不可用（[`OAuthError::Random`]）。
pub fn pkce_pair() -> Result<PkcePair, OAuthError> {
    let verifier = fresh_verifier()?;
    let challenge = base64url_encode_nopad(&sha256_bytes(verifier.as_bytes()));
    Ok(PkcePair {
        verifier,
        challenge,
    })
}

/// 随机 `code_verifier`（43 字符 base64url）。
///
/// **随机源（#223 M3 跨平台）**：
/// * **Unix**：`/dev/urandom`（macOS/Linux 都有）。
/// * **Windows**：`getrandom::fill`（`RtlGenRandom` / `ProcessPrng` 的 Rust 绑定；
///   Windows 上**没有** `/dev/urandom` —— 原实现硬编码该路径，OAuth 在 Windows 上
///   必然失败（实测：`no cryptographic randomness: The system cannot find the path
///   specified. (os error 3)`）。
///
/// 两条路都是 **OS 级 CSPRNG**，失败一律 fail-closed 返回 `Err`；绝不降级到时间/pid
/// 派生的弱随机（0.11.1 评审 round 3 BLOCKER）。
///
/// # Errors
/// 系统随机源不可用（[`OAuthError::Random`]）——**不降级**为弱随机。
pub fn fresh_verifier() -> Result<String, OAuthError> {
    let mut buf = [0u8; 32];
    fill_random(&mut buf).map_err(|e| OAuthError::Random(e.to_string()))?;
    Ok(base64url_encode_nopad(&buf))
}

/// 用 OS 的密码学随机源填满 `buf`（跨平台，#223 M3）。
///
/// Unix 走 `/dev/urandom`（保持既有实现与既有回归守卫），非 Unix 走 `getrandom`。
#[cfg(unix)]
fn fill_random(buf: &mut [u8]) -> std::io::Result<()> {
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(buf))
}

/// Windows：`getrandom::fill` 直读 OS CSPRNG（无 `/dev/urandom`）。
#[cfg(not(unix))]
fn fill_random(buf: &mut [u8]) -> std::io::Result<()> {
    getrandom::fill(buf).map_err(|e| std::io::Error::other(e.to_string()))
}

/// 从 HTTP 回调请求行里取 query 参数（`GET /callback?code=…&state=… HTTP/1.1`）。
///
/// 只解析第一行；非 `GET` 或缺 `/` ⇒ `None`。百分号解码做最小实现（`%XX` + `+`）。
#[must_use]
pub fn parse_callback_query(request_head: &str) -> Option<Vec<(String, String)>> {
    let first = request_head.lines().next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    if !method.eq_ignore_ascii_case("GET") {
        return None;
    }
    let (_, query) = target.split_once('?')?;
    let mut out = Vec::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        out.push((percent_decode(k), percent_decode(v)));
    }
    Some(out)
}

/// 最小百分号解码（`+` ⇒ 空格；非法 `%` 原样）。
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => {
                let hi = hex_val(b[i + 1]);
                let lo = hex_val(b[i + 2]);
                match (hi, lo) {
                    (Some(h), Some(l)) => {
                        out.push((h << 4) | l);
                        i += 3;
                    }
                    _ => {
                        out.push(b[i]);
                        i += 1;
                    }
                }
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// 回环回调服务：绑 `127.0.0.1:0`，收一次 GET 后回一个极简 HTML 并退出。
#[derive(Debug)]
pub struct LoopbackServer {
    listener: TcpListener,
    /// 实际端口（进授权 URL 的 `callback_url`）。
    pub port: u16,
}

impl LoopbackServer {
    /// 绑定任意空闲端口。
    ///
    /// # Errors
    /// 端口无法绑定（极少见；系统资源/策略）。
    pub fn bind() -> Result<Self, OAuthError> {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .map_err(|e| OAuthError::Bind(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| OAuthError::Bind(e.to_string()))?
            .port();
        Ok(Self { listener, port })
    }

    /// `http://127.0.0.1:<port>/callback`（进授权 URL）。
    #[must_use]
    pub fn callback_url(&self) -> String {
        format!("http://127.0.0.1:{}/callback", self.port)
    }

    /// 等回调（最多 `timeout`）；返回 query 参数表。
    ///
    /// # Errors
    /// 超时（[`OAuthError::CallbackTimeout`]）或 accept 失败。
    pub fn wait_for_callback(
        &self,
        timeout: Duration,
    ) -> Result<Vec<(String, String)>, OAuthError> {
        self.listener
            .set_nonblocking(true)
            .map_err(|e| OAuthError::Bind(e.to_string()))?;
        let deadline = Instant::now() + timeout;
        loop {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    // 读请求头（小缓冲，一次读够第一行即可）。
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                    // 回一个极简页面（浏览器里看到「可以关闭」）。
                    let body = "<!doctype html><meta charset=utf-8><title>soxbot</title>\
                                <p>Authorization received. You can close this tab.</p>";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    if let Some(q) = parse_callback_query(&head) {
                        return Ok(q);
                    }
                    // 非 GET / 无 query（如 favicon 请求）⇒ 继续等真正的回调。
                    continue;
                }
                // ADR-086：瞬时 fd 耗尽（`EMFILE`/`ENFILE`）与 `WouldBlock` 同等对待。
                // 授权等待期间一次 fd 峰值不得把整个 OAuth 流变成 `OAuthError::Bind`
                // ——那是误导（端口早已绑好，此刻是在等浏览器回调），而且用户可能
                // 正在浏览器里点授权。继续等到 `deadline`，拿到 fd 就照常收回调。
                Err(ref e) if callback_wait_is_retryable(e) => {
                    if Instant::now() >= deadline {
                        return Err(OAuthError::CallbackTimeout(timeout.as_secs()));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(OAuthError::Bind(e.to_string())),
            }
        }
    }
}

/// 回调等待循环遇到该错误时是否应继续等（而不是上抛 `OAuthError::Bind`）。
///
/// 两类（ADR-086）：非阻塞轮询的 `WouldBlock`，以及**瞬时 fd 耗尽**（`EMFILE`/`ENFILE`）。
/// 其它错误一律上抛——端口早已绑好，真错（如 listener 被关闭）不该被伪装成「继续等」。
#[must_use]
fn callback_wait_is_retryable(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::WouldBlock
        || crate::io_transient::is_transient_fd_exhaustion(e)
}

/// 查 query 参数（同名取第一个）。
#[must_use]
pub fn query_get<'a>(q: &'a [(String, String)], key: &str) -> Option<&'a str> {
    q.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

// ───────────────────────── OpenRouter：PKCE 回环 ─────────────────────────

/// OpenRouter 授权页（**无 client_id**；官方 PKCE 文档）。
pub const OPENROUTER_AUTH_URL: &str = "https://openrouter.ai/auth";
/// 用 `code` + `code_verifier` 换 API key。
pub const OPENROUTER_EXCHANGE_URL: &str = "https://openrouter.ai/api/v1/auth/keys";

/// 构造 PKCE 授权 URL（`callback_url` / `code_challenge` / S256）。
///
/// `authorize_url` 来自 catalog（OpenRouter 无 client_id；其它 PKCE 供应商可带各自端点）。
#[must_use]
pub fn pkce_authorize_url(
    authorize_url: &str,
    callback_url: &str,
    challenge: &str,
    state: &str,
) -> String {
    // 手拼 query（不引 url crate）：三个参数都需百分号编码。
    format!(
        "{authorize_url}?callback_url={}&code_challenge={}&code_challenge_method=S256&state={}",
        pct_encode(callback_url),
        pct_encode(challenge),
        pct_encode(state),
    )
}

/// 最小百分号编码（unreserved `A-Za-z0-9-._~` 之外全部 `%XX`）。
#[must_use]
pub fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char);
            }
            other => {
                out.push('%');
                out.push_str(&format!("{other:02X}"));
            }
        }
    }
    out
}

/// 用授权码换 API key（`POST /api/v1/auth/keys`，JSON 体）。
///
/// # Errors
/// 传输失败 / 非 2xx（带 OAuth `error` 标识）/ 响应缺 `key`。
pub fn pkce_exchange_key(
    http: &dyn HttpExchange,
    exchange_url: &str,
    code: &str,
    verifier: &str,
) -> Result<String, OAuthError> {
    let body = serde_json::json!({
        "code": code,
        "code_verifier": verifier,
        "code_challenge_method": "S256",
    });
    let (status, text) = http
        .post_json(exchange_url, &body)
        .map_err(OAuthError::Network)?;
    if !(200..300).contains(&status) {
        let err = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("message").or(Some(e)))
                    .and_then(|m| m.as_str().map(str::to_string))
            });
        return Err(OAuthError::Http { status, error: err });
    }
    #[derive(Deserialize)]
    struct KeyResp {
        key: Option<String>,
    }
    let parsed: KeyResp =
        serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
    match parsed.key.filter(|k| !k.trim().is_empty()) {
        Some(k) => Ok(k),
        None => Err(OAuthError::BadJson("response has no `key`".into())),
    }
}

/// 回环 PKCE 一次完整流程的**纯逻辑**（HTTP 与回调查询由调用方喂）。
///
/// 返回 API key。这个函数不做 IO —— `onboard` 负责起 [`LoopbackServer`] 并开浏览器；
/// 单测直接把 query 喂进来。
///
/// # Errors
/// 回调无 `code` / 无 `state` / state 不符 / 交换失败。
pub fn complete_pkce(
    http: &dyn HttpExchange,
    exchange_url: &str,
    verifier: &str,
    expected_state: &str,
    callback_query: &[(String, String)],
) -> Result<String, OAuthError> {
    // state **必须存在且匹配**：缺字段不得跳过 CSRF 校验（0.11.1 评审 round 3 MINOR）。
    let state = query_get(callback_query, "state")
        .ok_or_else(|| OAuthError::CallbackNoCode("state missing from callback".to_string()))?;
    if state != expected_state {
        return Err(OAuthError::CallbackNoCode(format!(
            "state mismatch (got {state:?})"
        )));
    }
    let code = query_get(callback_query, "code").ok_or_else(|| {
        let err = query_get(callback_query, "error").unwrap_or("no `code` in callback");
        OAuthError::CallbackNoCode(err.to_string())
    })?;
    if code.trim().is_empty() {
        return Err(OAuthError::CallbackNoCode("empty `code`".into()));
    }
    pkce_exchange_key(http, exchange_url, code, verifier)
}

// ───────────────────────── Qwen Coder：设备码（RFC 8628） ─────────────────────────

/// Qwen Coder 设备码端点（公开：qwen-code 开源仓 `oauth-config.ts` getQwenOAuthConfig）。
///
/// 2026-12-21 实查：旧端点 `chat.qwen.ai/api/v1/oauth2/token` 被阿里云 WAF 拦成 405
/// （device/code 仍 200，token 恒 405 ⇒ 设备码流程走不通）；qwen-code 已迁到
/// `auth.qwen.ai` + client_id `qwen-code-cli` + scope `model:invoke profile:read`。
pub const QWEN_DEVICE_CODE_URL: &str = "https://auth.qwen.ai/api/oauth/device/code";
/// Qwen Coder token 端点（轮询 / 刷新）。
pub const QWEN_TOKEN_URL: &str = "https://auth.qwen.ai/api/oauth/token";
/// Qwen CLI 的公开 client_id（qwen-code 仓库源码里的常量）。
pub const QWEN_CLIENT_ID: &str = "qwen-code-cli";
/// Qwen 设备码 scope（qwen-code 源码）。
pub const QWEN_SCOPE: &str = "model:invoke profile:read";
/// 设备码 grant type（RFC 8628）。
pub const DEVICE_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// `device/code` 响应（RFC 8628 §3.2）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceCode {
    /// 轮询时要带的 device code（**凭据等价物，不进日志**）。
    pub device_code: String,
    /// 给用户看的短码（`ABCD-1234`）。
    pub user_code: String,
    /// 用户要打开的地址。
    pub verification_uri: String,
    /// 带预填的完整地址（有则优先给用户）。
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    /// 本授权请求的有效期（秒）。
    pub expires_in: u64,
    /// 建议轮询间隔（秒；缺省 5）。
    #[serde(default)]
    pub interval: Option<u64>,
}

impl DeviceCode {
    /// 给用户打开的 URL（优先 complete）。
    #[must_use]
    pub fn best_url(&self) -> &str {
        self.verification_uri_complete
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.verification_uri)
    }
}

/// 设备码轮询结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceToken {
    /// access token（**凭据，不进日志**）。
    pub access_token: String,
    /// refresh token（可能没有）。
    pub refresh_token: Option<String>,
    /// 寿命（秒）；`None` = 服务端没给。
    pub expires_in: Option<u64>,
}

/// 设备码轮询的单步结果（内部）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePoll {
    /// 还没批准/授权完成。
    Pending,
    /// 服务端要求慢下来（`slow_down`）——间隔 +5s（RFC 8628 §3.5）。
    SlowDown,
    /// 批准了。
    Approved(DeviceToken),
}

/// 请求设备码（`POST device/code`，form 编码）。
///
/// # Errors
/// 传输失败 / 非 2xx / 缺必填字段。
pub fn request_device_code(
    http: &dyn HttpExchange,
    device_code_url: &str,
    client_id: &str,
    scope: &str,
    challenge: &str,
) -> Result<DeviceCode, OAuthError> {
    let (status, text) = http
        .post_form(
            device_code_url,
            &[
                ("client_id", client_id),
                ("scope", scope),
                ("code_challenge", challenge),
                ("code_challenge_method", "S256"),
            ],
        )
        .map_err(OAuthError::Network)?;
    if !(200..300).contains(&status) {
        let err = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str().map(str::to_string)));
        return Err(OAuthError::Http { status, error: err });
    }
    let dc: DeviceCode =
        serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
    if dc.device_code.trim().is_empty() || dc.user_code.trim().is_empty() {
        return Err(OAuthError::BadJson(
            "device/code response missing device_code/user_code".into(),
        ));
    }
    Ok(dc)
}

/// 轮询一次 token 端点。
///
/// # Errors
/// 传输失败 / 非「pending」类的非 2xx（`access_denied`、`expired_token`…）/ 响应形状不符。
pub fn poll_device_token_once(
    http: &dyn HttpExchange,
    token_url: &str,
    client_id: &str,
    device_code: &str,
    verifier: &str,
) -> Result<DevicePoll, OAuthError> {
    let (status, text) = http
        .post_form(
            token_url,
            &[
                ("grant_type", DEVICE_GRANT_TYPE),
                ("client_id", client_id),
                ("device_code", device_code),
                ("code_verifier", verifier),
            ],
        )
        .map_err(OAuthError::Network)?;
    if (200..300).contains(&status) {
        #[derive(Deserialize)]
        struct Tok {
            access_token: Option<String>,
            refresh_token: Option<String>,
            expires_in: Option<u64>,
        }
        let t: Tok = serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
        return match t.access_token.filter(|s| !s.is_empty()) {
            Some(access_token) => Ok(DevicePoll::Approved(DeviceToken {
                access_token,
                refresh_token: t.refresh_token.filter(|s| !s.is_empty()),
                expires_in: t.expires_in,
            })),
            None => Err(OAuthError::BadJson(
                "token response missing access_token".into(),
            )),
        };
    }
    // RFC 8628 §3.5：400 + authorization_pending / slow_down ⇒ 继续等。
    let err = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str().map(str::to_string)));
    match (status, err.as_deref()) {
        (400, Some("authorization_pending")) => Ok(DevicePoll::Pending),
        (400 | 429, Some("slow_down")) => Ok(DevicePoll::SlowDown),
        _ => Err(OAuthError::Http { status, error: err }),
    }
}

/// 轮询直到批准 / 超时 / 取消。
///
/// 时间全部来自 [`PollClock`]：`deadline = now + expires_in`；每步间隔 `interval`
/// （`slow_down` 时 +5s，RFC 8628 §3.5）。`timeout_secs` 覆盖（取 `expires_in` 与之较小）。
///
/// # Errors
/// 见 [`OAuthError`]：`DeviceTimeout` / `Denied` / `Http` / `Network` / `BadJson`。
pub fn poll_device_token(
    http: &dyn HttpExchange,
    clock: &mut dyn PollClock,
    token_url: &str,
    client_id: &str,
    dc: &DeviceCode,
    verifier: &str,
    timeout_secs: u64,
) -> Result<DeviceToken, OAuthError> {
    let cap = dc.expires_in.min(timeout_secs.max(1));
    let deadline = clock.now() + Duration::from_secs(cap);
    let mut interval = Duration::from_secs(dc.interval.unwrap_or(5).max(1));
    loop {
        if clock.cancelled() {
            return Err(OAuthError::Denied("cancelled".into()));
        }
        match poll_device_token_once(http, token_url, client_id, &dc.device_code, verifier)? {
            DevicePoll::Approved(t) => return Ok(t),
            DevicePoll::Pending => {}
            DevicePoll::SlowDown => interval += Duration::from_secs(5),
        }
        if clock.now() >= deadline {
            return Err(OAuthError::DeviceTimeout(cap));
        }
        clock.sleep(interval);
    }
}

/// 落盘的 OAuth 凭据（`models.json` 的 `auth: {kind:"oauth", account}` 指向的条目内容）。
///
/// **存的是 JSON 字符串**（凭据存储的值是单字符串）：`access_token` + 可选 `refresh_token`
/// + 可选过期时刻（Unix 秒）。`select_with_store` 读它时只取 `access_token`。
///
/// 为什么不是裸 token：设备码流程的 access token **会过期**（Qwen 给的 `expires_in`），
/// 过期要靠 refresh token 续；只存裸 token 等于用户过几小时就「登录失效」。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredOAuthToken {
    /// Bearer 用的 access token（**凭据**）。
    pub access_token: String,
    /// 续期用（可能没有：OpenRouter PKCE 换到的是一次性 API key，不会过期）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// 过期时刻（Unix 秒；`None` = 不过期/未知）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
    /// ChatGPT 订阅：`chatgpt-account-id`（进请求头；**不是凭据**）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Code Assist：`cloudaicompanionProject`（进请求体；**不是凭据**）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

impl StoredOAuthToken {
    /// 序列化成凭据存储的字符串值。
    ///
    /// # Errors
    /// 序列化失败（纯数据，几乎不可能）。
    pub fn encode(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    /// 从凭据存储的字符串值解析。
    ///
    /// 兼容两种形态：**JSON 对象**（新）与**裸 token 串**（旧的 `$VAR`/纯串写入）。
    /// 裸串 ⇒ `access_token` 就是它，没有 refresh / expiry。
    #[must_use]
    pub fn decode(raw: &str) -> Self {
        let t = raw.trim();
        if t.starts_with('{') {
            if let Ok(tok) = serde_json::from_str::<Self>(t) {
                if !tok.access_token.trim().is_empty() {
                    return tok;
                }
            }
        }
        Self {
            access_token: raw.to_string(),
            refresh_token: None,
            expires_at: None,
            account_id: None,
            project: None,
        }
    }

    /// 现在（Unix 秒）。
    #[must_use]
    pub fn now_unix() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }

    /// 是否已过期（留 60s 余量）。
    #[must_use]
    pub fn is_expired(&self, now: u64) -> bool {
        matches!(self.expires_at, Some(at) if now + 60 >= at)
    }
}

/// 用 refresh token 续期（Qwen 设备码 / 一般 OAuth）。
///
/// # Errors
/// 传输失败 / 非 2xx（`invalid_grant` 等）/ 响应缺 `access_token`。
pub fn refresh_device_token(
    http: &dyn HttpExchange,
    token_url: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<DeviceToken, OAuthError> {
    let (status, text) = http
        .post_form(
            token_url,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("client_id", client_id),
            ],
        )
        .map_err(OAuthError::Network)?;
    if !(200..300).contains(&status) {
        let err = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str().map(str::to_string)));
        return Err(OAuthError::Http { status, error: err });
    }
    #[derive(Deserialize)]
    struct Tok {
        access_token: Option<String>,
        refresh_token: Option<String>,
        expires_in: Option<u64>,
    }
    let t: Tok = serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
    match t.access_token.filter(|s| !s.is_empty()) {
        Some(access_token) => Ok(DeviceToken {
            access_token,
            refresh_token: t.refresh_token.filter(|s| !s.is_empty()),
            expires_in: t.expires_in,
        }),
        None => Err(OAuthError::BadJson(
            "refresh response missing access_token".into(),
        )),
    }
}

/// 把刷新结果并进已存 token（保留原 refresh token——服务端不一定回新的）。
#[must_use]
pub fn merge_refreshed(old: &StoredOAuthToken, new: &DeviceToken, now: u64) -> StoredOAuthToken {
    StoredOAuthToken {
        access_token: new.access_token.clone(),
        refresh_token: new
            .refresh_token
            .clone()
            .or_else(|| old.refresh_token.clone()),
        expires_at: new.expires_in.map(|s| now + s),
        account_id: old.account_id.clone(),
        project: old.project.clone(),
    }
}


// ─────────────────── OpenAI 订阅（ChatGPT）：设备码 + 授权码换 token ───────────────────

/// OpenAI 订阅 OAuth 的 issuer（`auth.openai.com`；codex 的默认 issuer）。
pub const OPENAI_AUTH_BASE: &str = "https://auth.openai.com";
/// 设备码申请端点（`POST {issuer}/api/accounts/deviceauth/usercode`，JSON `{client_id}`）。
pub const OPENAI_DEVICE_USERCODE_URL: &str =
    "https://auth.openai.com/api/accounts/deviceauth/usercode";
/// 设备码轮询端点（`POST {issuer}/api/accounts/deviceauth/token`）。
pub const OPENAI_DEVICE_TOKEN_URL: &str = "https://auth.openai.com/api/accounts/deviceauth/token";
/// 授权码换 token 端点（`POST {issuer}/oauth/token`，form）。
pub const OPENAI_OAUTH_TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
/// 浏览器登录页的授权端点（`GET {issuer}/oauth/authorize`）。
pub const OPENAI_AUTHORIZE_URL: &str = "https://auth.openai.com/oauth/authorize";
/// 设备码换 token 时用的固定 `redirect_uri`（codex 设备码流程用 `{issuer}/deviceauth/callback`）。
pub const OPENAI_DEVICE_REDIRECT_URI: &str = "https://auth.openai.com/deviceauth/callback";
/// codex 的公开 client_id（codex 开源仓 `login/src/auth/manager.rs:2022` 的常量）。
pub const OPENAI_CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
/// 设备码页面（用户输入短码的地址）。
pub const OPENAI_DEVICE_VERIFY_URL: &str = "https://auth.openai.com/codex/device";
/// ChatGPT 后端的 Responses 根（`{base}/responses`）。
pub const OPENAI_CHATGPT_BASE_URL: &str = "https://chatgpt.com/backend-api/codex";

/// 设备码短码响应（`POST /api/accounts/deviceauth/usercode`）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OpenAiUserCode {
    /// 设备认证会话 id（**凭据等价物，不进日志**）。
    pub device_auth_id: String,
    /// 用户要输入的短码。
    pub user_code: String,
    /// 轮询间隔（秒）。服务端可能给字符串 —— 这里按字符串解析后再转 u64。
    #[serde(default, deserialize_with = "de_duration_secs")]
    pub interval: u64,
    /// 过期时刻（RFC 3339 文本；只透传，不解析时间）。
    #[serde(default)]
    pub expires_at: Option<String>,
}

/// 服务端把 `interval` 当字符串发（`"5"`）；也容忍数字。
fn de_duration_secs<'de, D>(d: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumOrStr {
        N(u64),
        S(String),
    }
    match NumOrStr::deserialize(d)? {
        NumOrStr::N(n) => Ok(n),
        NumOrStr::S(s) => s.trim().parse::<u64>().map_err(serde::de::Error::custom),
    }
}

/// 1) 申请 OpenAI 设备码（`POST /api/accounts/deviceauth/usercode`，JSON `{client_id}`）。
///
/// # Errors
/// 传输失败 / 非 2xx / 缺必填字段。
pub fn request_openai_user_code(
    http: &dyn HttpExchange,
    client_id: &str,
) -> Result<OpenAiUserCode, OAuthError> {
    request_openai_user_code_at(http, OPENAI_DEVICE_USERCODE_URL, client_id)
}

/// 同 [`request_openai_user_code`]，但端点可指定（测试用本地 stub）。
///
/// # Errors
/// 同 [`request_openai_user_code`]。
pub fn request_openai_user_code_at(
    http: &dyn HttpExchange,
    usercode_url: &str,
    client_id: &str,
) -> Result<OpenAiUserCode, OAuthError> {
    let body = serde_json::json!({ "client_id": client_id });
    let (status, text) = http
        .post_json(usercode_url, &body)
        .map_err(OAuthError::Network)?;
    if !(200..300).contains(&status) {
        let err = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("code").or(Some(e)))
                    .and_then(|c| c.as_str().map(str::to_string))
            });
        return Err(OAuthError::Http { status, error: err });
    }
    let uc: OpenAiUserCode =
        serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
    if uc.device_auth_id.trim().is_empty() || uc.user_code.trim().is_empty() {
        return Err(OAuthError::BadJson(
            "usercode response missing device_auth_id/user_code".into(),
        ));
    }
    Ok(uc)
}

/// 设备码轮询的单步结果（OpenAI 自有形状——不遵循 RFC 8628）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenAiDevicePoll {
    /// 还没批准（服务端回 403/404）。
    Pending,
    /// 批准了：拿到授权码（还要再换一次 token）。
    Approved(OpenAiDeviceAuth),
}

/// 设备码批准后拿到的授权码三元组（`POST /api/accounts/deviceauth/token` 的响应）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OpenAiDeviceAuth {
    /// 授权码（**凭据等价物，不进日志**）。
    pub authorization_code: String,
    /// 服务端给的 PKCE challenge/verifier（**服务端生成**，不是客户端生成）。
    #[serde(default)]
    pub code_challenge: String,
    /// 见上。
    #[serde(default)]
    pub code_verifier: String,
}

/// 3) 轮询一次设备码 token 端点（`POST /api/accounts/deviceauth/token`，JSON `{device_auth_id,user_code}`）。
///
/// # Errors
/// 传输失败 / 非「pending」类的非 2xx / 响应形状不符。
pub fn poll_openai_device_token_once(
    http: &dyn HttpExchange,
    device_auth_id: &str,
    user_code: &str,
) -> Result<OpenAiDevicePoll, OAuthError> {
    poll_openai_device_token_once_at(http, OPENAI_DEVICE_TOKEN_URL, device_auth_id, user_code)
}

/// 同 [`poll_openai_device_token_once`]，端点可指定。
///
/// # Errors
/// 同 [`poll_openai_device_token_once`]。
pub fn poll_openai_device_token_once_at(
    http: &dyn HttpExchange,
    token_url: &str,
    device_auth_id: &str,
    user_code: &str,
) -> Result<OpenAiDevicePoll, OAuthError> {
    let body = serde_json::json!({
        "device_auth_id": device_auth_id,
        "user_code": user_code,
    });
    let (status, text) = http
        .post_json(token_url, &body)
        .map_err(OAuthError::Network)?;
    if (200..300).contains(&status) {
        let auth: OpenAiDeviceAuth =
            serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
        if auth.authorization_code.trim().is_empty() {
            return Err(OAuthError::BadJson(
                "deviceauth/token response missing authorization_code".into(),
            ));
        }
        return Ok(OpenAiDevicePoll::Approved(auth));
    }
    // codex 语义：403/404 ⇒ 还没批准（继续等）。
    let err = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.get("code").or(Some(e)))
                .and_then(|c| c.as_str().map(str::to_string))
        });
    match (status, err.as_deref()) {
        (403 | 404, None) | (403 | 404, Some("deviceauth_not_found"))
        | (403 | 404, Some("deviceauth_pending")) => Ok(OpenAiDevicePoll::Pending),
        _ => Err(OAuthError::Http { status, error: err }),
    }
}

/// 轮询直到批准 / 超时 / 取消（OpenAI 设备码；默认 15 分钟上限，同 codex）。
///
/// # Errors
/// 见 [`OAuthError`]：`DeviceTimeout` / `Denied` / `Http` / `Network` / `BadJson`。
pub fn poll_openai_device_token(
    http: &dyn HttpExchange,
    clock: &mut dyn PollClock,
    uc: &OpenAiUserCode,
    timeout_secs: u64,
) -> Result<OpenAiDeviceAuth, OAuthError> {
    poll_openai_device_token_at(http, clock, OPENAI_DEVICE_TOKEN_URL, uc, timeout_secs)
}

/// 同 [`poll_openai_device_token`]，端点可指定。
///
/// # Errors
/// 同 [`poll_openai_device_token`]。
pub fn poll_openai_device_token_at(
    http: &dyn HttpExchange,
    clock: &mut dyn PollClock,
    token_url: &str,
    uc: &OpenAiUserCode,
    timeout_secs: u64,
) -> Result<OpenAiDeviceAuth, OAuthError> {
    let cap = timeout_secs.max(1);
    let deadline = clock.now() + Duration::from_secs(cap);
    let interval = Duration::from_secs(uc.interval.max(1));
    loop {
        if clock.cancelled() {
            return Err(OAuthError::Denied("cancelled".into()));
        }
        match poll_openai_device_token_once_at(http, token_url, &uc.device_auth_id, &uc.user_code)? {
            OpenAiDevicePoll::Approved(a) => return Ok(a),
            OpenAiDevicePoll::Pending => {}
        }
        if clock.now() >= deadline {
            return Err(OAuthError::DeviceTimeout(cap));
        }
        clock.sleep(interval);
    }
}

/// OpenAI 授权码换 token 的结果：token + 从 `id_token` 解出的 `chatgpt_account_id`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenAiExchange {
    /// access / refresh / expires_in。
    pub token: DeviceToken,
    /// `chatgpt-account-id` 请求头要用的账号 id（`id_token` 里没带 ⇒ `None`）。
    pub account_id: Option<String>,
}

/// 用授权码换 token（`POST {issuer}/oauth/token`，form；OpenAI 设备码流程的最后一步）。
///
/// `verifier` 来自设备码响应（服务端给的，不是本机生成的）。
///
/// # Errors
/// 传输失败 / 非 2xx / 响应缺 `access_token`。
pub fn exchange_openai_code(
    http: &dyn HttpExchange,
    code: &str,
    verifier: &str,
) -> Result<OpenAiExchange, OAuthError> {
    exchange_openai_code_at(http, OPENAI_OAUTH_TOKEN_URL, code, verifier)
}

/// 同 [`exchange_openai_code`]，端点可指定。
///
/// # Errors
/// 同 [`exchange_openai_code`]。
pub fn exchange_openai_code_at(
    http: &dyn HttpExchange,
    token_url: &str,
    code: &str,
    verifier: &str,
) -> Result<OpenAiExchange, OAuthError> {
    let (status, text) = http
        .post_form(
            token_url,
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", OPENAI_DEVICE_REDIRECT_URI),
                ("client_id", OPENAI_CLIENT_ID),
                ("code_verifier", verifier),
            ],
        )
        .map_err(OAuthError::Network)?;
    if !(200..300).contains(&status) {
        let err = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("code").or(Some(e)))
                    .and_then(|c| c.as_str().map(str::to_string))
            });
        return Err(OAuthError::Http { status, error: err });
    }
    #[derive(Deserialize)]
    struct Tok {
        access_token: Option<String>,
        refresh_token: Option<String>,
        expires_in: Option<u64>,
        id_token: Option<String>,
    }
    let t: Tok = serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
    match t.access_token.filter(|s| !s.is_empty()) {
        Some(access_token) => {
            let account_id = t
                .id_token
                .as_deref()
                .and_then(chatgpt_account_id_from_jwt);
            Ok(OpenAiExchange {
                token: DeviceToken {
                    access_token,
                    refresh_token: t.refresh_token.filter(|s| !s.is_empty()),
                    expires_in: t.expires_in,
                },
                account_id,
            })
        }
        None => Err(OAuthError::BadJson(
            "openai token response missing access_token".into(),
        )),
    }
}

/// 从 OpenAI id_token 的 JWT 载荷里取 `chatgpt_account_id`
/// （`https://api.openai.com/auth` 声明下的 `chatgpt_account_id`）。
///
/// 返回 `None` = 载荷没有该声明（不是错误：老 token 可能没带）。
/// **只做 base64url 解码 + JSON 取值，不验签**（我们不需要信任它，只用它对上头）。
#[must_use]
pub fn chatgpt_account_id_from_jwt(jwt: &str) -> Option<String> {
    let mut parts = jwt.split('.');
    let (_h, payload) = (parts.next()?, parts.next()?);
    let bytes = crate::encoding::base64url_decode_nopad(payload).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    v.get("https://api.openai.com/auth")?
        .get("chatgpt_account_id")?
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

/// 解析 id_token 的 `chatgpt_account_id`（直接允许拿完整 token 响应对象调用）。
#[must_use]
pub fn chatgpt_account_id_from_token_response(text: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let id_token = v.get("id_token")?.as_str()?;
    chatgpt_account_id_from_jwt(id_token)
}

// ─────────────────── Google Gemini（Code Assist）：授权码 PKCE ───────────────────

/// Google OAuth 授权页。
pub const GOOGLE_AUTHORIZE_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
/// Google OAuth token 端点。
pub const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// Google OAuth client_id 的环境变量名。
///
/// **仓库里不放 client 凭据**（GitHub Push Protection 会把明文 client_secret 字面量判为
/// Google OAuth Client Secret 并拒绝推送）。取值来自 `gemini-cli` 公开源码中的
/// installed-app client（计划稿 D9 修订：官方开源客户端公开值）。
pub const GOOGLE_CLIENT_ID_ENV: &str = "SOXBOT_GOOGLE_OAUTH_CLIENT_ID";
/// Google OAuth client_secret 的环境变量名（同上；仓库里不放明文）。
pub const GOOGLE_CLIENT_SECRET_ENV: &str = "SOXBOT_GOOGLE_OAUTH_CLIENT_SECRET";

/// Google OAuth client 的一对值（`client_id` + `client_secret`）。
///
/// Google 的 token 端点**强制**要 `client_secret`（实测缺它 → HTTP 400
/// `client_secret is missing.`），所以两者都必须给，不能只给 client_id。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleClient {
    /// `…apps.googleusercontent.com`。
    pub client_id: String,
    /// installed-app client 的 secret。
    pub client_secret: String,
}

impl GoogleClient {
    /// 用环境变量查表函数解析（**纯函数**，测试可直接传 map，不改环境变量）。
    ///
    /// 两个变量都要非空；缺任一 ⇒ `None`（fail-closed，不猜默认值）。
    #[must_use]
    pub fn from_lookup(lookup: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        let client_id = lookup(GOOGLE_CLIENT_ID_ENV).filter(|s| !s.trim().is_empty())?;
        let client_secret = lookup(GOOGLE_CLIENT_SECRET_ENV)
            .filter(|s| !s.trim().is_empty())?;
        Some(Self {
            client_id: client_id.trim().to_string(),
            client_secret: client_secret.trim().to_string(),
        })
    }

    /// 读真实环境（生产入口）。
    #[must_use]
    pub fn from_env() -> Option<Self> {
        Self::from_lookup(&|name| std::env::var(name).ok())
    }
}
/// Code Assist 的 scope（cloud-platform + email + profile）。
pub const GOOGLE_SCOPE: &str =
    "https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/userinfo.email https://www.googleapis.com/auth/userinfo.profile";
/// Code Assist 的 API 根。
pub const CLOUDCODE_BASE_URL: &str = "https://cloudcode-pa.googleapis.com";

/// 构造 Google 授权 URL（PKCE S256；`access_type=offline` 才能拿 refresh token）。
///
/// 只带 `client_id`（授权页不需要 secret；secret 只在 token 端点用）。
#[must_use]
pub fn google_authorize_url(
    client_id: &str,
    callback_url: &str,
    challenge: &str,
    state: &str,
) -> String {
    format!(
        "{GOOGLE_AUTHORIZE_URL}?response_type=code&client_id={}&redirect_uri={}&scope={}\
         &access_type=offline&prompt=consent&code_challenge_method=S256&code_challenge={}&state={}",
        pct_encode(client_id),
        pct_encode(callback_url),
        pct_encode(GOOGLE_SCOPE),
        pct_encode(challenge),
        pct_encode(state),
    )
}

/// 用 Google 授权码换 token（`POST {token}`，form；带 client_id + client_secret）。
///
/// # Errors
/// 传输失败 / 非 2xx / 响应缺 `access_token`。
pub fn google_exchange_code(
    http: &dyn HttpExchange,
    client: &GoogleClient,
    code: &str,
    verifier: &str,
    callback_url: &str,
) -> Result<DeviceToken, OAuthError> {
    google_exchange_code_at(http, GOOGLE_TOKEN_URL, client, code, verifier, callback_url)
}

/// 同 [`google_exchange_code`]，端点可指定。
///
/// # Errors
/// 同 [`google_exchange_code`]。
pub fn google_exchange_code_at(
    http: &dyn HttpExchange,
    token_url: &str,
    client: &GoogleClient,
    code: &str,
    verifier: &str,
    callback_url: &str,
) -> Result<DeviceToken, OAuthError> {
    let (status, text) = http
        .post_form(
            token_url,
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("client_id", client.client_id.as_str()),
                ("client_secret", client.client_secret.as_str()),
                ("redirect_uri", callback_url),
                ("code_verifier", verifier),
            ],
        )
        .map_err(OAuthError::Network)?;
    if !(200..300).contains(&status) {
        let err = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str().map(str::to_string)));
        return Err(OAuthError::Http { status, error: err });
    }
    #[derive(Deserialize)]
    struct Tok {
        access_token: Option<String>,
        refresh_token: Option<String>,
        expires_in: Option<u64>,
    }
    let t: Tok = serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
    match t.access_token.filter(|s| !s.is_empty()) {
        Some(access_token) => Ok(DeviceToken {
            access_token,
            refresh_token: t.refresh_token.filter(|s| !s.is_empty()),
            expires_in: t.expires_in,
        }),
        None => Err(OAuthError::BadJson(
            "google token response missing access_token".into(),
        )),
    }
}

/// 用 refresh token 续期（Google：带 `client_id` + `client_secret`）。
///
/// # Errors
/// 传输失败 / 非 2xx（`invalid_grant` 等）/ 响应缺 `access_token`。
pub fn google_refresh_token(
    http: &dyn HttpExchange,
    client: &GoogleClient,
    refresh_token: &str,
) -> Result<DeviceToken, OAuthError> {
    let (status, text) = http
        .post_form(
            GOOGLE_TOKEN_URL,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("client_id", client.client_id.as_str()),
                ("client_secret", client.client_secret.as_str()),
            ],
        )
        .map_err(OAuthError::Network)?;
    if !(200..300).contains(&status) {
        let err = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str().map(str::to_string)));
        return Err(OAuthError::Http { status, error: err });
    }
    #[derive(Deserialize)]
    struct Tok {
        access_token: Option<String>,
        refresh_token: Option<String>,
        expires_in: Option<u64>,
    }
    let t: Tok = serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
    match t.access_token.filter(|s| !s.is_empty()) {
        Some(access_token) => Ok(DeviceToken {
            access_token,
            refresh_token: t.refresh_token.filter(|s| !s.is_empty()),
            expires_in: t.expires_in,
        }),
        None => Err(OAuthError::BadJson(
            "google refresh response missing access_token".into(),
        )),
    }
}

/// Code Assist 的 `loadCodeAssist`（拿 `cloudaicompanionProject` 与 tier）。
///
/// 返回 `(project_id, tier)`；`project_id` 可能为 `None`（自由 tier 没项目）。
///
/// # Errors
/// 传输失败 / 非 2xx / 响应形状不符。
pub fn cloudcode_load_code_assist(
    http: &dyn HttpExchange,
    bearer: &str,
    project_hint: Option<&str>,
) -> Result<(Option<String>, Option<String>), OAuthError> {
    cloudcode_load_code_assist_at(
        http,
        &format!("{CLOUDCODE_BASE_URL}/v1internal:loadCodeAssist"),
        bearer,
        project_hint,
    )
}

/// 同 [`cloudcode_load_code_assist`]，端点可指定。
///
/// # Errors
/// 同 [`cloudcode_load_code_assist`]。
pub fn cloudcode_load_code_assist_at(
    http: &dyn HttpExchange,
    url: &str,
    bearer: &str,
    project_hint: Option<&str>,
) -> Result<(Option<String>, Option<String>), OAuthError> {
    let body = serde_json::json!({
        "cloudaicompanionProject": project_hint,
        "metadata": {
            "ideType": "IDE_UNSPECIFIED",
            "platform": "PLATFORM_UNSPECIFIED",
            "pluginType": "GEMINI",
        },
    });
    let (status, text) = http
        .post_json_bearer(&url, bearer, &body)
        .map_err(OAuthError::Network)?;
    if !(200..300).contains(&status) {
        let err = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("status"))
                    .and_then(|s| s.as_str())
                    .map(str::to_string)
            });
        return Err(OAuthError::Http { status, error: err });
    }
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| OAuthError::BadJson(e.to_string()))?;
    let project = v
        .get("cloudaicompanionProject")
        .and_then(|p| p.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);
    let tier = v
        .get("currentTier")
        .and_then(|t| t.get("id"))
        .and_then(|i| i.as_str())
        .map(str::to_string);
    Ok((project, tier))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::accept_with_retry;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    /// 脚本化 HTTP：按顺序吐预设响应，并记录请求（断言 URL/表单）。
    struct ScriptedHttp {
        posts: RefCell<Vec<(String, String)>>,
        replies: RefCell<VecDeque<(u16, String)>>,
    }
    impl ScriptedHttp {
        fn new(replies: Vec<(u16, String)>) -> Self {
            Self {
                posts: RefCell::new(Vec::new()),
                replies: RefCell::new(replies.into()),
            }
        }
    }
    impl HttpExchange for ScriptedHttp {
        fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<(u16, String), String> {
            self.posts
                .borrow_mut()
                .push((url.to_string(), format!("{form:?}")));
            self.replies
                .borrow_mut()
                .pop_front()
                .ok_or("no scripted reply".into())
        }
        fn post_json(&self, url: &str, body: &serde_json::Value) -> Result<(u16, String), String> {
            self.posts
                .borrow_mut()
                .push((url.to_string(), body.to_string()));
            self.replies
                .borrow_mut()
                .pop_front()
                .ok_or("no scripted reply".into())
        }
    }

    /// 虚拟时钟：`sleep` 直接推进 `now`（不真等）。
    struct FakeClock {
        now: Instant,
        slept: Vec<Duration>,
        cancel_after: Option<usize>,
        calls: usize,
    }
    impl FakeClock {
        fn new() -> Self {
            Self {
                now: Instant::now(),
                slept: Vec::new(),
                cancel_after: None,
                calls: 0,
            }
        }
    }
    impl PollClock for FakeClock {
        fn now(&self) -> Instant {
            self.now
        }
        fn sleep(&mut self, dur: Duration) {
            self.calls += 1;
            self.slept.push(dur);
            self.now += dur;
        }
        fn cancelled(&self) -> bool {
            matches!(self.cancel_after, Some(n) if self.calls >= n)
        }
    }

    #[test]
    fn pkce_has_no_weak_random_fallback() {
        // 钉住：`fresh_verifier` 只有 `/dev/urandom` 一条路，返回 `Result`；
        // 源码里不得再出现时间/pid/栈地址兜底（round 3 BLOCKER 的回归守卫）。
        let src = include_str!("oauth.rs");
        assert!(src.contains("File::open(\"/dev/urandom\")"));
        // 拆开放：避免 `include_str!` 把本断言自身的字面量也算成命中。
        let fallback_marker = concat!("wrapping_mul(63641362", "23846793005)");
        assert!(!src.contains(fallback_marker), "不得恢复弱随机兜底");
        // 函数签名必须是 Result：失败向上传播（不是静默字符串）。
        let sig = "pub fn fresh_verifier() -> Result<String, OAuthError>";
        assert!(src.contains(sig), "签名必须 fail-closed 可失败");
        // `pkce_pair` 同理。
        assert!(src.contains("pub fn pkce_pair() -> Result<PkcePair, OAuthError>"));
    }

    #[test]
    fn pkce_pair_is_well_formed_and_challenge_derives_from_verifier() {
        let p = pkce_pair().expect("urandom 必须可用");
        assert_eq!(p.verifier.len(), 43, "32 字节 base64url 无填充 = 43 字符");
        assert!(!p.verifier.contains('='));
        assert_eq!(
            p.challenge,
            base64url_encode_nopad(&sha256_bytes(p.verifier.as_bytes()))
        );
        let p2 = pkce_pair().expect("urandom 必须可用");
        assert_ne!(p.verifier, p2.verifier, "每次授权都要新 verifier");
    }

    #[test]
    fn authorize_url_encodes_all_parameters() {
        let url = pkce_authorize_url(
            OPENROUTER_AUTH_URL,
            "http://127.0.0.1:41234/callback",
            "abc-_",
            "st 1",
        );
        assert!(url.starts_with("https://openrouter.ai/auth?"), "{url}");
        assert!(
            url.contains("callback_url=http%3A%2F%2F127.0.0.1%3A41234%2Fcallback"),
            "{url}"
        );
        assert!(url.contains("code_challenge_method=S256"), "{url}");
        assert!(url.contains("state=st%201"), "{url}");
        // 无 client_id（OpenRouter PKCE 不需要）
        assert!(!url.contains("client_id"), "{url}");
    }

    #[test]
    fn exchange_sends_verifier_and_returns_key() {
        let http = ScriptedHttp::new(vec![(200, r#"{"key":"sk-or-v1-abc"}"#.into())]);
        let key = pkce_exchange_key(&http, OPENROUTER_EXCHANGE_URL, "the-code", "the-verifier")
            .expect("key");
        assert_eq!(key, "sk-or-v1-abc");
        let posts = http.posts.borrow();
        assert_eq!(posts[0].0, OPENROUTER_EXCHANGE_URL);
        assert!(
            posts[0].1.contains("\"code\":\"the-code\""),
            "{}",
            posts[0].1
        );
        assert!(
            posts[0].1.contains("\"code_verifier\":\"the-verifier\""),
            "{}",
            posts[0].1
        );
        assert!(
            posts[0].1.contains("\"code_challenge_method\":\"S256\""),
            "{}",
            posts[0].1
        );
    }

    #[test]
    fn exchange_maps_http_error_to_oauth_error() {
        let http = ScriptedHttp::new(vec![
            (
                403,
                r#"{"error":{"message":"Invalid code or code_verifier"}}"#.into(),
            ),
            (200, r#"{"nope":1}"#.into()),
            (200, r#"{"key":""}"#.into()),
        ]);
        let e = pkce_exchange_key(&http, OPENROUTER_EXCHANGE_URL, "c", "v").unwrap_err();
        assert_eq!(
            e,
            OAuthError::Http {
                status: 403,
                error: Some("Invalid code or code_verifier".into())
            }
        );
        assert!(matches!(
            pkce_exchange_key(&http, OPENROUTER_EXCHANGE_URL, "c", "v"),
            Err(OAuthError::BadJson(_))
        ));
        assert!(matches!(
            pkce_exchange_key(&http, OPENROUTER_EXCHANGE_URL, "c", "v"),
            Err(OAuthError::BadJson(_))
        ));
    }

    #[test]
    fn complete_pkce_checks_state_and_code() {
        let http = ScriptedHttp::new(vec![(200, r#"{"key":"sk-or-v1-k"}"#.into())]);
        let q: Vec<(String, String)> =
            vec![("code".into(), "c1".into()), ("state".into(), "s1".into())];
        assert_eq!(
            complete_pkce(&http, OPENROUTER_EXCHANGE_URL, "v", "s1", &q).unwrap(),
            "sk-or-v1-k"
        );
        // state 不符 ⇒ 拒绝（CSRF 防护）
        let e = complete_pkce(&http, OPENROUTER_EXCHANGE_URL, "v", "other", &q).unwrap_err();
        assert!(matches!(e, OAuthError::CallbackNoCode(_)), "{e:?}");
        // 回调带 error、无 code ⇒ 拒绝并带原因
        let q_err: Vec<(String, String)> = vec![
            ("error".into(), "access_denied".into()),
            ("state".into(), "s1".into()),
        ];
        let e = complete_pkce(&http, OPENROUTER_EXCHANGE_URL, "v", "s1", &q_err).unwrap_err();
        assert!(matches!(e, OAuthError::CallbackNoCode(ref why) if why == "access_denied"));
        // 缺 state ⇒ 拒绝（不得跳过 CSRF 校验）
        let q_nostate: Vec<(String, String)> = vec![("code".into(), "c1".into())];
        let e = complete_pkce(&http, OPENROUTER_EXCHANGE_URL, "v", "s1", &q_nostate).unwrap_err();
        assert!(
            matches!(e, OAuthError::CallbackNoCode(ref why) if why.contains("state missing")),
            "{e:?}"
        );
    }

    #[test]
    fn parse_callback_query_handles_encoding_and_only_get() {
        let head = "GET /callback?code=ab%20c&state=x+y HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
        let q = parse_callback_query(head).expect("query");
        assert_eq!(query_get(&q, "code"), Some("ab c"));
        assert_eq!(query_get(&q, "state"), Some("x y"));
        assert!(parse_callback_query("POST /callback?code=a HTTP/1.1").is_none());
        assert!(parse_callback_query("GET /callback HTTP/1.1").is_none());
        assert!(parse_callback_query("").is_none());
    }

    #[test]
    fn loopback_server_receives_code_on_its_port() {
        let srv = LoopbackServer::bind().expect("bind");
        assert!(srv.port > 0);
        assert_eq!(
            srv.callback_url(),
            format!("http://127.0.0.1:{}/callback", srv.port)
        );
        let url = srv.callback_url();
        let t = std::thread::spawn(move || {
            // 先发一个 favicon 样式的非回调请求（必须被忽略继续等），再发真回调。
            if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", srv.port)) {
                let _ = s.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n");
                let _ = s.flush();
            }
            std::thread::sleep(Duration::from_millis(80));
            if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", srv.port)) {
                let _ = write!(
                    s,
                    "GET /callback?code=xyz&state=st HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
                );
                let _ = s.flush();
                let mut resp = String::new();
                let _ = s.read_to_string(&mut resp);
                assert!(resp.contains("200 OK"), "{resp}");
            }
        });
        let q = srv
            .wait_for_callback(Duration::from_secs(5))
            .expect("callback");
        t.join().expect("thread");
        assert_eq!(query_get(&q, "code"), Some("xyz"));
        assert_eq!(query_get(&q, "state"), Some("st"));
        assert!(url.ends_with("/callback"));
    }

    #[test]
    fn loopback_server_times_out_when_nobody_calls() {
        let srv = LoopbackServer::bind().expect("bind");
        let e = srv
            .wait_for_callback(Duration::from_millis(120))
            .unwrap_err();
        assert!(matches!(e, OAuthError::CallbackTimeout(_)), "{e:?}");
    }

    /// ADR-086：回调等待把「瞬时 fd 耗尽」与 `WouldBlock` 同等对待 ⇒ 继续等。
    ///
    /// 非恒真：把 `is_transient_fd_exhaustion` 那半个条件去掉 ⇒ 本断言红
    /// （而 `WouldBlock` 仍绿，所以它测的正是新增的那一半）。
    #[test]
    fn callback_wait_retries_on_transient_fd_exhaustion() {
        assert!(callback_wait_is_retryable(&std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "would block"
        )));
        assert!(callback_wait_is_retryable(&std::io::Error::from_raw_os_error(24)));
        assert!(callback_wait_is_retryable(&std::io::Error::from_raw_os_error(23)));
    }

    /// 真错不得被伪装成「继续等」：`EBADF`/`ECONNABORTED` 之类必须上抛 `Bind`。
    #[test]
    fn callback_wait_fails_fast_on_real_errors() {
        for code in [9, 22, 61] {
            assert!(
                !callback_wait_is_retryable(&std::io::Error::from_raw_os_error(code)),
                "errno {code} 不得被当作可继续等待"
            );
        }
        assert!(!callback_wait_is_retryable(&std::io::Error::other("x")));
    }

    #[test]
    fn device_code_parses_and_rejects_error() {
        let ok = r#"{"device_code":"dc","user_code":"UC","verification_uri":"https://chat.qwen.ai/authorize","verification_uri_complete":"https://chat.qwen.ai/authorize?user_code=UC","expires_in":900}"#;
        let http = ScriptedHttp::new(vec![(200, ok.into())]);
        let dc = request_device_code(
            &http,
            QWEN_DEVICE_CODE_URL,
            QWEN_CLIENT_ID,
            QWEN_SCOPE,
            "chal",
        )
        .expect("device code");
        assert_eq!(dc.user_code, "UC");
        assert_eq!(dc.best_url(), "https://chat.qwen.ai/authorize?user_code=UC");
        let posts = http.posts.borrow();
        assert_eq!(posts[0].0, QWEN_DEVICE_CODE_URL);
        assert!(posts[0].1.contains(QWEN_CLIENT_ID), "{}", posts[0].1);
        assert!(
            posts[0].1.contains("code_challenge_method"),
            "{}",
            posts[0].1
        );

        // 缺 user_code ⇒ BadJson（不产生半个设备码）
        let bad = ScriptedHttp::new(vec![(
            200,
            r#"{"device_code":"dc","user_code":"","verification_uri":"u","expires_in":1}"#.into(),
        )]);
        assert!(matches!(
            request_device_code(&bad, QWEN_DEVICE_CODE_URL, QWEN_CLIENT_ID, QWEN_SCOPE, "c"),
            Err(OAuthError::BadJson(_))
        ));
        // 非 2xx
        let err = ScriptedHttp::new(vec![(500, r#"{"error":"server"}"#.into())]);
        assert!(matches!(
            request_device_code(&err, QWEN_DEVICE_CODE_URL, QWEN_CLIENT_ID, QWEN_SCOPE, "c"),
            Err(OAuthError::Http { status: 500, .. })
        ));
    }

    #[test]
    fn device_token_polling_covers_pending_slow_down_approved_timeout_and_denied() {
        let dc = DeviceCode {
            device_code: "dc".into(),
            user_code: "UC".into(),
            verification_uri: "https://u".into(),
            verification_uri_complete: None,
            expires_in: 60,
            interval: Some(2),
        };

        // pending, slow_down, pending, approved
        let http = ScriptedHttp::new(vec![
            (400, r#"{"error":"authorization_pending"}"#.into()),
            (400, r#"{"error":"slow_down"}"#.into()),
            (400, r#"{"error":"authorization_pending"}"#.into()),
            (
                200,
                r#"{"access_token":"at","refresh_token":"rt","expires_in":3600}"#.into(),
            ),
        ]);
        let mut clock = FakeClock::new();
        let tok = poll_device_token(
            &http,
            &mut clock,
            QWEN_TOKEN_URL,
            QWEN_CLIENT_ID,
            &dc,
            "v",
            60,
        )
        .expect("approved");
        assert_eq!(tok.access_token, "at");
        assert_eq!(tok.refresh_token.as_deref(), Some("rt"));
        // 间隔序列：pending→sleep 2 → slow_down（+5 ⇒ 7）→ sleep 7 → pending → sleep 7 → approved
        assert_eq!(
            clock.slept,
            vec![
                Duration::from_secs(2),
                Duration::from_secs(7),
                Duration::from_secs(7)
            ]
        );

        // 一直 pending ⇒ 到 deadline 后 DeviceTimeout（不是死循环）
        let http = ScriptedHttp::new(vec![
            (400, r#"{"error":"authorization_pending"}"#.into());
            40
        ]);
        let mut clock = FakeClock::new();
        let e = poll_device_token(
            &http,
            &mut clock,
            QWEN_TOKEN_URL,
            QWEN_CLIENT_ID,
            &dc,
            "v",
            60,
        )
        .unwrap_err();
        assert!(matches!(e, OAuthError::DeviceTimeout(_)), "{e:?}");
        assert!(
            clock.slept.len() <= 31,
            "60s/2s 内必须停：{}",
            clock.slept.len()
        );

        // access_denied ⇒ Denied 类错误（不透明地等）
        let http = ScriptedHttp::new(vec![(400, r#"{"error":"access_denied"}"#.into())]);
        let mut clock = FakeClock::new();
        let e = poll_device_token(
            &http,
            &mut clock,
            QWEN_TOKEN_URL,
            QWEN_CLIENT_ID,
            &dc,
            "v",
            60,
        )
        .unwrap_err();
        assert_eq!(
            e,
            OAuthError::Http {
                status: 400,
                error: Some("access_denied".into())
            }
        );

        // 用户取消（时钟报告 cancelled）⇒ Denied("cancelled")
        let http = ScriptedHttp::new(vec![(400, r#"{"error":"authorization_pending"}"#.into())]);
        let mut clock = FakeClock::new();
        clock.cancel_after = Some(1);
        let e = poll_device_token(
            &http,
            &mut clock,
            QWEN_TOKEN_URL,
            QWEN_CLIENT_ID,
            &dc,
            "v",
            60,
        )
        .unwrap_err();
        assert_eq!(e, OAuthError::Denied("cancelled".into()));
    }

    #[test]
    fn stored_token_round_trips_and_tolerates_bare_strings() {
        let tok = StoredOAuthToken {
            access_token: "at".into(),
            refresh_token: Some("rt".into()),
            expires_at: Some(1_700_000_000),
            account_id: None,
            project: None,
        };
        let enc = tok.encode().expect("encode");
        assert_eq!(StoredOAuthToken::decode(&enc), tok);
        // 裸 token 串（旧形态/OpenRouter API key）：整个串即 access_token，无过期。
        let bare = StoredOAuthToken::decode("sk-or-v1-abc");
        assert_eq!(bare.access_token, "sk-or-v1-abc");
        assert_eq!(bare.refresh_token, None);
        assert_eq!(bare.expires_at, None);
        assert!(!bare.is_expired(StoredOAuthToken::now_unix()));
        // 损坏 JSON ⇒ 退化为裸串（不 panic）
        assert_eq!(StoredOAuthToken::decode("{broken").access_token, "{broken");
        // 过期判定留 60s 余量
        let exp = StoredOAuthToken {
            access_token: "x".into(),
            refresh_token: None,
            expires_at: Some(1000),
            account_id: None,
            project: None,
        };
        assert!(exp.is_expired(940));
        assert!(!exp.is_expired(930));
    }

    #[test]
    fn refresh_and_merge_keep_old_refresh_token_when_server_omits_it() {
        let old = StoredOAuthToken {
            access_token: "old".into(),
            refresh_token: Some("rt-old".into()),
            expires_at: Some(10),
            account_id: Some("acct-1".into()),
            project: Some("proj-1".into()),
        };
        // 服务端不回新 refresh token ⇒ 沿用旧的；过期时刻 = now + expires_in
        let new = DeviceToken {
            access_token: "new".into(),
            refresh_token: None,
            expires_in: Some(3600),
        };
        let merged = merge_refreshed(&old, &new, 1000);
        assert_eq!(merged.access_token, "new");
        assert_eq!(merged.refresh_token.as_deref(), Some("rt-old"));
        assert_eq!(merged.expires_at, Some(4600));
        // 服务端给了新的 ⇒ 用新的
        let new2 = DeviceToken {
            access_token: "new2".into(),
            refresh_token: Some("rt-new".into()),
            expires_in: None,
        };
        let m2 = merge_refreshed(&old, &new2, 1000);
        assert_eq!(m2.refresh_token.as_deref(), Some("rt-new"));
        assert_eq!(m2.expires_at, None);
    }

    #[test]
    fn refresh_device_token_posts_refresh_grant() {
        let http = ScriptedHttp::new(vec![(
            200,
            r#"{"access_token":"a2","expires_in":60}"#.into(),
        )]);
        let t =
            refresh_device_token(&http, QWEN_TOKEN_URL, QWEN_CLIENT_ID, "rt-1").expect("refresh");
        assert_eq!(t.access_token, "a2");
        assert_eq!(t.refresh_token, None);
        assert_eq!(t.expires_in, Some(60));
        let posts = http.posts.borrow();
        assert_eq!(posts[0].0, QWEN_TOKEN_URL);
        assert!(posts[0].1.contains("refresh_token"), "{}", posts[0].1);
        assert!(posts[0].1.contains("rt-1"), "{}", posts[0].1);

        let bad = ScriptedHttp::new(vec![(400, r#"{"error":"invalid_grant"}"#.into())]);
        let e = refresh_device_token(&bad, QWEN_TOKEN_URL, QWEN_CLIENT_ID, "rt").unwrap_err();
        assert_eq!(
            e,
            OAuthError::Http {
                status: 400,
                error: Some("invalid_grant".into())
            }
        );
    }

    #[test]
    fn percent_decode_and_callback_query_edge_cases() {
        // 非法 / 截断的 % 序列原样保留，不 panic、不吞字符。
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("a%ZZ"), "a%ZZ");
        assert_eq!(percent_decode("%e4%b8%ad"), "中");
        // 空 pair 被跳过；没有 `=` 的 pair 取值空串。
        let q = parse_callback_query("GET /callback?&&code=x&flag HTTP/1.1").expect("parse");
        assert!(q.iter().any(|(k, v)| k == "code" && v == "x"));
        assert!(q.iter().any(|(k, v)| k == "flag" && v.is_empty()));
        // 没有 query 串 ⇒ None。
        assert!(parse_callback_query("GET /callback HTTP/1.1").is_none());
    }

    #[test]
    fn complete_pkce_rejects_empty_code_and_reports_denial() {
        let http = ScriptedHttp::new(vec![]);
        let e = complete_pkce(
            &http,
            "http://example.invalid/x",
            "v",
            "st",
            &[
                ("code".to_string(), "   ".to_string()),
                ("state".to_string(), "st".to_string()),
            ],
        )
        .unwrap_err();
        assert!(
            matches!(e, OAuthError::CallbackNoCode(ref m) if m.contains("empty")),
            "{e:?}"
        );
        assert!(http.posts.borrow().is_empty(), "no HTTP call on empty code");
        let e2 = complete_pkce(
            &http,
            "http://example.invalid/x",
            "v",
            "st",
            &[
                ("error".to_string(), "access_denied".to_string()),
                ("state".to_string(), "st".to_string()),
            ],
        )
        .unwrap_err();
        assert!(
            matches!(e2, OAuthError::CallbackNoCode(ref m) if m.contains("access_denied")),
            "{e2:?}"
        );
        // state 存在且匹配才放行（不匹配是 CSRF 拒绝）。
        let e3 = complete_pkce(
            &http,
            "http://example.invalid/x",
            "v",
            "st",
            &[
                ("state".to_string(), "other".into()),
                ("code".into(), "c".into()),
            ],
        )
        .unwrap_err();
        assert!(
            matches!(e3, OAuthError::CallbackNoCode(ref m) if m.contains("state mismatch")),
            "{e3:?}"
        );
    }

    #[test]
    fn token_responses_missing_access_token_are_rejected() {
        let http = ScriptedHttp::new(vec![(200, r#"{"expires_in":60}"#.into())]);
        let e = request_device_code(&http, "http://x/device", "cid", "scope", "chal").unwrap_err();
        assert!(matches!(e, OAuthError::BadJson(_)), "{e:?}");
        // scripted 回的 JSON 没有 device_code ⇒ 报错而不是静默等到超时。
        let http2 = ScriptedHttp::new(vec![(400, r#"{"error":"invalid_grant"}"#.into())]);
        let e2 = refresh_device_token(&http2, "http://x/token", "cid", "rt").unwrap_err();
        assert_eq!(
            e2,
            OAuthError::Http {
                status: 400,
                error: Some("invalid_grant".into())
            }
        );
    }

    #[test]
    fn stored_token_tolerates_garbage_and_empty_access_token() {
        // 非 JSON 串 ⇒ 当作裸 access token（OpenRouter 的一次性 key）。
        let t = StoredOAuthToken::decode("sk-or-v1-plain");
        assert_eq!(t.access_token, "sk-or-v1-plain");
        // 是 JSON 但 access_token 为空 ⇒ 回落成裸串（不把空串当凭据）。
        let t2 = StoredOAuthToken::decode(r#"{"access_token":"  ","refresh_token":"rt"}"#);
        assert_eq!(
            t2.access_token,
            r#"{"access_token":"  ","refresh_token":"rt"}"#
        );
        // 是 JSON 但形状不对（缺 access_token）⇒ 同样回落成裸串。
        let t3 = StoredOAuthToken::decode(r#"{"refresh_token":"rt"}"#);
        assert_eq!(t3.access_token, r#"{"refresh_token":"rt"}"#);
    }

    #[test]
    fn real_clock_advances_and_default_cancel_is_false() {
        let c = RealClock;
        let t0 = c.now();
        let mut c2 = RealClock;
        c2.sleep(Duration::from_millis(1));
        assert!(c2.now() >= t0);
        assert!(!RealClock.cancelled(), "default `cancelled` is false");
    }

    #[test]
    fn oauth_error_detail_covers_every_variant() {
        // 每个变体的 detail() 都要能渲染（既无空串也无 panic），且无凭据泄漏。
        let cases = vec![
            (OAuthError::Network("dns".into()), "network: dns"),
            (
                OAuthError::Http {
                    status: 500,
                    error: None,
                },
                "HTTP 500",
            ),
            (
                OAuthError::Http {
                    status: 404,
                    error: Some("not_found".into()),
                },
                "HTTP 404: not_found",
            ),
            (OAuthError::BadJson("shape".into()), "bad json: shape"),
            (OAuthError::Denied("expired".into()), "denied: expired"),
            (OAuthError::CallbackTimeout(7), "no callback within 7s"),
            (
                OAuthError::CallbackNoCode("no code".into()),
                "callback without code: no code",
            ),
            (OAuthError::DeviceTimeout(900), "not approved within 900s"),
            (OAuthError::Bind("addr in use".into()), "bind: addr in use"),
        ];
        for (e, want) in cases {
            assert_eq!(e.detail(), want);
            assert!(e.to_string().contains(want), "{e}");
        }
    }

    #[test]
    fn device_and_refresh_responses_without_access_token_are_rejected() {
        // 轮询拿到的 200 缺 access_token ⇒ BadJson（不是伪造一个空 token）。
        let http = ScriptedHttp::new(vec![(200, r#"{"expires_in":60}"#.into())]);
        let dc = DeviceCode {
            device_code: "dc".into(),
            user_code: "UC".into(),
            verification_uri: "http://x/verify".into(),
            verification_uri_complete: None,
            expires_in: 600,
            interval: Some(1),
        };
        let mut clock = FakeClock::new();
        let e = poll_device_token(&http, &mut clock, "http://x/token", "cid", &dc, "v", 10)
            .unwrap_err();
        assert!(
            matches!(e, OAuthError::BadJson(ref m) if m.contains("access_token")),
            "{e:?}"
        );
        // 刷新拿到的 200 缺 access_token ⇒ 同样 BadJson。
        let http2 = ScriptedHttp::new(vec![(200, r#"{"expires_in":60}"#.into())]);
        let e2 = refresh_device_token(&http2, "http://x/token", "cid", "rt").unwrap_err();
        assert!(
            matches!(e2, OAuthError::BadJson(ref m) if m.contains("access_token")),
            "{e2:?}"
        );
    }

    /// 最小 HTTP 服务器：按预设回复响应，并记录收到的请求（生产 `UreqExchange` 的实跑测试）。
    fn spawn_http_stub(
        replies: Vec<(u16, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stub");
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (status, body) in replies {
                let Some((mut stream, _)) = accept_with_retry(|| listener.accept()) else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    match stream.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                                let cl = head
                                    .lines()
                                    .find_map(|l| {
                                        l.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .and_then(|v| v.trim().parse::<usize>().ok())
                                    })
                                    .unwrap_or(0);
                                if buf.len() >= pos + 4 + cl {
                                    seen.push(String::from_utf8_lossy(&buf).to_string());
                                    break;
                                }
                            }
                        }
                    }
                }
                let reason = if status == 200 { "OK" } else { "ERR" };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
            seen
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    #[test]
    fn ureq_exchange_posts_form_and_json_to_a_real_socket() {
        let (base, handle) = spawn_http_stub(vec![
            (200, r#"{"access_token":"tok","expires_in":60}"#.into()),
            (200, r#"{"key":"sk-or-v1-key"}"#.into()),
        ]);
        let http = UreqExchange;
        let (st, body) = http
            .post_form(&format!("{base}/token"), &[("grant_type", "device_code")])
            .expect("post_form");
        assert_eq!(st, 200);
        assert!(body.contains("access_token"), "{body}");
        let (st2, body2) = http
            .post_json(
                &format!("{base}/auth/keys"),
                &serde_json::json!({"code":"c"}),
            )
            .expect("post_json");
        assert_eq!(st2, 200);
        assert!(body2.contains("sk-or-v1-key"), "{body2}");
        let seen = handle.join().expect("stub thread");
        assert_eq!(seen.len(), 2);
        assert!(
            seen[0].contains("grant_type"),
            "form body must be sent: {}",
            seen[0]
        );
        assert!(
            seen[1].contains("code"),
            "json body must be sent: {}",
            seen[1]
        );
    }

    #[test]
    fn oauth_error_detail_never_contains_secrets_or_bodies() {
        // 错误串只含状态码/OAuth 标识，不含任意响应体（红线：不泄漏凭据/载荷）。
        let e = OAuthError::Http {
            status: 403,
            error: Some("invalid_grant".into()),
        };
        assert_eq!(e.detail(), "HTTP 403: invalid_grant");
        assert!(e.to_string().contains("403"));
        let e2 = OAuthError::Network("connection refused".into());
        assert!(e2.detail().contains("network"));
    }

    /// **S4**：`percent_decode` 的非法转义必须**逐字节原样保留**（不能吞字符，
    /// 否则 query 里的 `state` 会静默变短 ⇒ CSRF 比对莫名失败）。
    #[test]
    fn percent_decode_keeps_invalid_escapes_verbatim() {
        // 非法十六进制 ⇒ 保留 `%` 本身，后续字符照常走。
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%2"), "%2");
        // 合法转义 + `+`。
        assert_eq!(percent_decode("a%20b+c"), "a b c");
        assert_eq!(percent_decode("%41%42"), "AB");
        // 混合：合法段被解开，非法段原样留下。
        assert_eq!(percent_decode("%41%zz"), "A%zz");
    }

    /// **S4**：`parse_callback_query` 的拒绝面——非 GET、缺 query、空 pair 都要如实处理，
    /// 不能把 favicon 之类的请求当成回调（回环服务靠它继续等待真正的回调）。
    #[test]
    fn parse_callback_query_rejects_non_callbacks() {
        // 非 GET
        assert!(parse_callback_query("POST /callback?code=x HTTP/1.1").is_none());
        // 没有 query
        assert!(parse_callback_query("GET /callback HTTP/1.1").is_none());
        // 空请求头 / 只有一行
        assert!(parse_callback_query("").is_none());
        assert!(parse_callback_query("GET").is_none());
        // 空 pair 被跳过，其余照常解析。
        let q = parse_callback_query("GET /cb?&&code=v&state=s& HTTP/1.1").expect("ok");
        assert_eq!(query_get(&q, "code"), Some("v"));
        assert_eq!(query_get(&q, "state"), Some("s"));
        assert_eq!(q.len(), 2, "空 pair 不入结果");
        // 无 `=` 的键 ⇒ 值当空串（不丢键）。
        let q2 = parse_callback_query("GET /cb?flag HTTP/1.1").expect("ok");
        assert_eq!(query_get(&q2, "flag"), Some(""));
    }

    /// **S4**：`best_url()` 是设备码流程打印给用户的地址——`verification_uri_complete`
    /// 缺失或为空串时必须回落到 `verification_uri`，不能给出空地址让人无从下手。
    #[test]
    fn best_url_falls_back_when_complete_uri_is_absent_or_blank() {
        let mut dc = DeviceCode {
            device_code: "dc".into(),
            user_code: "UC".into(),
            verification_uri: "https://chat.qwen.ai/authorize".into(),
            verification_uri_complete: None,
            expires_in: 900,
            interval: Some(2),
        };
        assert_eq!(dc.best_url(), "https://chat.qwen.ai/authorize", "缺省回落");

        dc.verification_uri_complete = Some(String::new());
        assert_eq!(
            dc.best_url(),
            "https://chat.qwen.ai/authorize",
            "空串也回落"
        );

        dc.verification_uri_complete = Some("https://chat.qwen.ai/authorize?user_code=UC".into());
        assert_eq!(
            dc.best_url(),
            "https://chat.qwen.ai/authorize?user_code=UC",
            "有就用完整的"
        );
    }

    // ─────────── OpenAI 订阅设备码 / Google Code Assist PKCE（C） ───────────

    #[test]
    fn openai_usercode_parses_string_interval_and_rejects_bad_shape() {
        let http = ScriptedHttp::new(vec![
            (
                200,
                r#"{"device_auth_id":"d1","user_code":"ABCD-1234","interval":"5","expires_at":"2026-12-21T06:57:48Z"}"#.into(),
            ),
            (200, r#"{"interval":"5"}"#.into()),
        ]);
        let uc = request_openai_user_code(&http, OPENAI_CLIENT_ID).expect("usercode");
        assert_eq!(uc.device_auth_id, "d1");
        assert_eq!(uc.user_code, "ABCD-1234");
        assert_eq!(uc.interval, 5, "服务端把 interval 当字符串发");
        // 缺 device_auth_id / user_code ⇒ BadJson（不是默认值蒙混）。
        let e = request_openai_user_code(&http, OPENAI_CLIENT_ID).unwrap_err();
        assert!(matches!(e, OAuthError::BadJson(_)), "{e:?}");
        let posts = http.posts.borrow();
        assert!(posts[0].0.ends_with("/api/accounts/deviceauth/usercode"));
        assert!(posts[0].1.contains(OPENAI_CLIENT_ID), "{}", posts[0].1);
    }

    #[test]
    fn openai_device_poll_treats_403_404_as_pending_and_returns_auth() {
        let http = ScriptedHttp::new(vec![
            (404, r#"{"error":{"code":"deviceauth_not_found"}}"#.into()),
            (403, r#"{}"#.into()),
            (
                200,
                r#"{"authorization_code":"ac1","code_challenge":"cc","code_verifier":"cv"}"#.into(),
            ),
        ]);
        assert_eq!(
            poll_openai_device_token_once(&http, "d", "UC").unwrap(),
            OpenAiDevicePoll::Pending
        );
        assert_eq!(
            poll_openai_device_token_once(&http, "d", "UC").unwrap(),
            OpenAiDevicePoll::Pending
        );
        let auth = poll_openai_device_token_once(&http, "d", "UC").unwrap();
        match auth {
            OpenAiDevicePoll::Approved(a) => {
                assert_eq!(a.authorization_code, "ac1");
                assert_eq!(a.code_verifier, "cv");
            }
            _ => panic!("应当批准"),
        }
        // 其它状态码 ⇒ 直接报错（不静默当 pending 无限等）。
        let bad = ScriptedHttp::new(vec![(500, r#"{"error":{"code":"boom"}}"#.into())]);
        let e = poll_openai_device_token_once(&bad, "d", "UC").unwrap_err();
        assert!(
            matches!(e, OAuthError::Http { status: 500, .. }),
            "{e:?}"
        );
    }

    #[test]
    fn openai_device_poll_loop_times_out_and_honours_cancel() {
        // 一直 pending ⇒ 到 deadline 报 DeviceTimeout（虚拟时钟，不真等）。
        let http = ScriptedHttp::new(vec![
            (404, r#"{"error":{"code":"deviceauth_not_found"}}"#.into());
            8
        ]);
        let uc = OpenAiUserCode {
            device_auth_id: "d".into(),
            user_code: "UC".into(),
            interval: 1,
            expires_at: None,
        };
        let mut clock = FakeClock::new();
        let e = poll_openai_device_token(&http, &mut clock, &uc, 3).unwrap_err();
        assert_eq!(e, OAuthError::DeviceTimeout(3), "{e:?}");
        assert!(!clock.slept.is_empty(), "应当轮询过");

        // 取消 ⇒ Denied("cancelled")。
        let http2 = ScriptedHttp::new(vec![]);
        let mut clock2 = FakeClock::new();
        clock2.cancel_after = Some(0);
        let e2 = poll_openai_device_token(&http2, &mut clock2, &uc, 3).unwrap_err();
        assert_eq!(e2, OAuthError::Denied("cancelled".into()));
    }

    #[test]
    fn openai_exchange_code_posts_form_and_reads_tokens() {
        let http = ScriptedHttp::new(vec![(
            200,
            r#"{"access_token":"at","refresh_token":"rt","expires_in":3600}"#.into(),
        )]);
        let ex = exchange_openai_code(&http, "ac1", "cv").expect("exchange");
        let tok = ex.token;
        assert_eq!(tok.access_token, "at");
        assert_eq!(tok.refresh_token.as_deref(), Some("rt"));
        assert_eq!(tok.expires_in, Some(3600));
        let posts = http.posts.borrow();
        assert!(posts[0].0.ends_with("/oauth/token"));
        assert!(posts[0].1.contains("grant_type"), "{}", posts[0].1);
        assert!(posts[0].1.contains("code_verifier"), "{}", posts[0].1);
        assert!(posts[0].1.contains(OPENAI_CLIENT_ID), "{}", posts[0].1);
    }

    #[test]
    fn chatgpt_account_id_is_read_from_the_nested_jwt_claim() {
        // 造一个带 `https://api.openai.com/auth` 声明的 JWT（无需真签名——只解载荷）。
        let payload = r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acct-42"}}"#;
        let b64 = base64url_encode_nopad(payload.as_bytes());
        let jwt = format!("hdr.{b64}.sig");
        assert_eq!(
            chatgpt_account_id_from_jwt(&jwt).as_deref(),
            Some("acct-42")
        );
        // 缺声明 / 坏 base64 / 形状不对 ⇒ None（不是 panic，不是空串）。
        assert_eq!(chatgpt_account_id_from_jwt("hdr.e30.sig"), None);
        assert_eq!(chatgpt_account_id_from_jwt("not-a-jwt"), None);
        assert_eq!(chatgpt_account_id_from_jwt("a.!!!.c"), None);
        // 从完整 token 响应里取（外层多一层 JSON 包装）。
        let resp = format!(r#"{{"id_token":"{jwt}","access_token":"at"}}"#);
        assert_eq!(
            chatgpt_account_id_from_token_response(&resp).as_deref(),
            Some("acct-42")
        );
        assert_eq!(chatgpt_account_id_from_token_response("{}"), None);
    }

    /// 测试用 Google client（**与真实值无关**：仓库里不放任何 client 凭据）。
    fn test_google_client() -> GoogleClient {
        GoogleClient {
            client_id: "test-client-id.apps.googleusercontent.com".into(),
            client_secret: "test-client-secret".into(),
        }
    }

    #[test]
    fn google_client_requires_both_env_vars() {
        let both = |k: &str| match k {
            GOOGLE_CLIENT_ID_ENV => Some("id-1".to_string()),
            GOOGLE_CLIENT_SECRET_ENV => Some("sec-1".to_string()),
            _ => None,
        };
        let c = GoogleClient::from_lookup(&both).expect("both present");
        assert_eq!(c.client_id, "id-1");
        assert_eq!(c.client_secret, "sec-1");
        // 缺 secret ⇒ None（fail-closed，不猜默认值）。
        let only_id = |k: &str| (k == GOOGLE_CLIENT_ID_ENV).then(|| "id-1".to_string());
        assert_eq!(GoogleClient::from_lookup(&only_id), None);
        // 缺 id ⇒ None。
        let only_secret =
            |k: &str| (k == GOOGLE_CLIENT_SECRET_ENV).then(|| "sec-1".to_string());
        assert_eq!(GoogleClient::from_lookup(&only_secret), None);
        // 空白串视同缺失。
        let blank = |_: &str| Some("   ".to_string());
        assert_eq!(GoogleClient::from_lookup(&blank), None);
    }

    #[test]
    fn google_authorize_url_has_pkce_and_offline_consent() {
        let url = google_authorize_url(&test_google_client().client_id, "http://127.0.0.1:1234/callback", "chal", "st");
        assert!(url.starts_with(GOOGLE_AUTHORIZE_URL), "{url}");
        assert!(url.contains("code_challenge_method=S256"), "{url}");
        assert!(url.contains("code_challenge=chal"), "{url}");
        assert!(url.contains("access_type=offline"), "{url}");
        assert!(url.contains("prompt=consent"), "{url}");
        assert!(url.contains("state=st"), "{url}");
        assert!(
            url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A1234%2Fcallback"),
            "{url}"
        );
    }

    #[test]
    fn google_exchange_and_refresh_post_with_client_credentials() {
        let http = ScriptedHttp::new(vec![
            (
                200,
                r#"{"access_token":"ga","refresh_token":"gr","expires_in":3600}"#.into(),
            ),
            (200, r#"{"access_token":"ga2","expires_in":3600}"#.into()),
        ]);
        let client = test_google_client();
        let tok = google_exchange_code(&http, &client, "code1", "ver", "http://127.0.0.1:9/cb")
            .expect("exchange");
        assert_eq!(tok.access_token, "ga");
        assert_eq!(tok.refresh_token.as_deref(), Some("gr"));
        let refreshed = google_refresh_token(&http, &client, "gr").expect("refresh");
        assert_eq!(refreshed.access_token, "ga2");
        let posts = http.posts.borrow();
        assert!(
            posts[0].1.contains(client.client_secret.as_str()),
            "{}",
            posts[0].1
        );
        assert!(
            posts[1].1.contains(client.client_secret.as_str()),
            "{}",
            posts[1].1
        );
        assert!(posts[1].1.contains("grant_type"), "{}", posts[1].1);
        assert!(posts[1].1.contains("refresh_token"), "{}", posts[1].1);
    }

    #[test]
    fn cloudcode_load_code_assist_reads_project_and_tier() {
        let http = ScriptedHttp::new(vec![
            (
                200,
                r#"{"cloudaicompanionProject":"proj-1","currentTier":{"id":"free-tier"}}"#.into(),
            ),
            (200, r#"{"currentTier":{"id":"free-tier"}}"#.into()),
            (403, r#"{"error":{"status":"PERMISSION_DENIED"}}"#.into()),
        ]);
        let (project, tier) =
            cloudcode_load_code_assist(&http, "tok", None).expect("loadCodeAssist");
        assert_eq!(project.as_deref(), Some("proj-1"));
        assert_eq!(tier.as_deref(), Some("free-tier"));
        // 没有项目（自由 tier）⇒ None（不是错误）。
        let (project2, _) = cloudcode_load_code_assist(&http, "tok", None).expect("no project");
        assert_eq!(project2, None);
        // 非 2xx ⇒ Http 错误（带 status 标识）。
        let e = cloudcode_load_code_assist(&http, "tok", None).unwrap_err();
        assert!(
            matches!(e, OAuthError::Http { status: 403, .. }),
            "{e:?}"
        );
        let posts = http.posts.borrow();
        assert!(posts[0].0.ends_with("v1internal:loadCodeAssist"), "{}", posts[0].0);
        assert!(posts[0].1.contains("PLUGIN_TYPE") || posts[0].1.contains("GEMINI"));
    }

    #[test]
    fn openai_usercode_http_and_badjson_errors() {
        let h = ScriptedHttp::new(vec![
            (400, r#"{"error":{"code":"invalid_client"}}"#.into()),
            (200, r#"{"user_code":"UC"}"#.into()),
        ]);
        let e = request_openai_user_code(&h, OPENAI_CLIENT_ID).unwrap_err();
        assert!(
            matches!(e, OAuthError::Http { status: 400, ref error } if error.as_deref() == Some("invalid_client")),
            "{e:?}"
        );
        let e2 = request_openai_user_code(&h, OPENAI_CLIENT_ID).unwrap_err();
        assert!(matches!(e2, OAuthError::BadJson(_)), "{e2:?}");
    }

    #[test]
    fn openai_device_poll_approved_and_missing_code_errors() {
        let http = ScriptedHttp::new(vec![
            (
                200,
                r#"{"authorization_code":"","code_verifier":"v"}"#.into(),
            ),
            (
                200,
                r#"{"authorization_code":"ac","code_verifier":"v"}"#.into(),
            ),
        ]);
        let e = poll_openai_device_token_once(&http, "d", "UC").unwrap_err();
        assert!(matches!(e, OAuthError::BadJson(_)), "{e:?}");
        // 批准（直接给结果，不经过超时分支）。
        let uc = OpenAiUserCode {
            device_auth_id: "d".into(),
            user_code: "UC".into(),
            interval: 1,
            expires_at: None,
        };
        let mut clock = FakeClock::new();
        let a = poll_openai_device_token(&http, &mut clock, &uc, 5).expect("approved");
        assert_eq!(a.authorization_code, "ac");
        assert!(clock.slept.is_empty(), "一次就批准 → 没睡过");
    }

    #[test]
    fn openai_exchange_http_and_missing_token_errors() {
        let h = ScriptedHttp::new(vec![
            (400, r#"{"error":{"code":"invalid_grant"}}"#.into()),
            (200, r#"{"expires_in":60}"#.into()),
        ]);
        let e = exchange_openai_code(&h, "c", "v").unwrap_err();
        assert!(
            matches!(e, OAuthError::Http { status: 400, ref error } if error.as_deref() == Some("invalid_grant")),
            "{e:?}"
        );
        let e2 = exchange_openai_code(&h, "c", "v").unwrap_err();
        assert!(matches!(e2, OAuthError::BadJson(_)), "{e2:?}");
    }

    #[test]
    fn google_exchange_and_refresh_http_and_missing_token_errors() {
        let h = ScriptedHttp::new(vec![
            (400, r#"{"error":"invalid_grant"}"#.into()),
            (200, r#"{"expires_in":60}"#.into()),
            (401, r#"{"error":"invalid_grant"}"#.into()),
            (200, r#"{"expires_in":60}"#.into()),
        ]);
        let client = test_google_client();
        let e = google_exchange_code(&h, &client, "c", "v", "http://cb").unwrap_err();
        assert!(
            matches!(e, OAuthError::Http { status: 400, ref error } if error.as_deref() == Some("invalid_grant")),
            "{e:?}"
        );
        let e2 = google_exchange_code(&h, &client, "c", "v", "http://cb").unwrap_err();
        assert!(matches!(e2, OAuthError::BadJson(_)), "{e2:?}");
        let e3 = google_refresh_token(&h, &client, "rt").unwrap_err();
        assert!(matches!(e3, OAuthError::Http { status: 401, .. }), "{e3:?}");
        let e4 = google_refresh_token(&h, &client, "rt").unwrap_err();
        assert!(matches!(e4, OAuthError::BadJson(_)), "{e4:?}");
    }

    #[test]
    fn openai_usercode_interval_accepts_numeric_form_too() {
        // `#[serde(untagged)] NumOrStr::N` 臂：服务端给数字时也要能读。
        let http = ScriptedHttp::new(vec![(
            200,
            r#"{"device_auth_id":"d","user_code":"UC","interval":7}"#.into(),
        )]);
        let uc = request_openai_user_code(&http, OPENAI_CLIENT_ID).expect("numeric interval");
        assert_eq!(uc.interval, 7);
    }

    #[test]
    fn ureq_exchange_bearer_sends_authorization_header() {
        let (base, handle) = spawn_http_stub(vec![(200, r#"{"ok":true}"#.into())]);
        let http = UreqExchange;
        let (st, body) = http
            .post_json_bearer(&format!("{base}/x"), "tok-9", &serde_json::json!({"a":1}))
            .expect("bearer post");
        assert_eq!(st, 200);
        assert!(body.contains("true"), "{body}");
        let seen = handle.join().expect("stub");
        assert!(
            seen[0].to_ascii_lowercase().contains("authorization: bearer tok-9"),
            "{}",
            seen[0]
        );
    }
}
