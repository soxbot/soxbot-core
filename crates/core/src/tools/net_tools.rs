//! 网络工具（#100 后 M1b 批 C T1，Issue #101）：`fetch`（网页抓取）与 `web`（检索）。
//!
//! 设计裁定（#101 S4 定稿）：
//! - **C-2 fail-closed**：外发默认走审批——`ApprovalGate::approve_net` 默认实现拒绝，
//!   仅显式覆写的闸门放行（对齐 core-usage P4「外发」与 DenyBashGate 先例）。
//! - **域名策略第二层**：`NetConfig::deny_domains` 后缀匹配（在审批之前拦截，AC-1）。
//! - **禁用时不注册**：`enabled=false`（默认）⇒ 工具不进 prompt（`is_net_tool` 过滤）
//!   且执行直接报错（纵深防御）。
//! - **AC-7 降级语义**：超时/网络错误/非 2xx 一律返回明确 `ToolError`，不挂死不静默。

use super::approval::{ApprovalGate, Decision};
use super::error::{ToolError, ToolErrorCode};

/// 网络工具配置（T4 接 config schema；默认禁用 = fail-closed）。
/// serde camelCase（#101-T4：config.json `net` 段直接内嵌本类型；缺字段走 Default）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetConfig {
    /// 是否启用 net 工具（默认 false：不注册 + 执行报错）。
    pub enabled: bool,
    /// 拒绝域名后缀列表（例："evil.example" 匹配 host 本身与任意子域）。
    pub deny_domains: Vec<String>,
    /// 单请求总超时（秒，AC-7 默认 30）。
    pub timeout_secs: u64,
    /// 响应体字节上限（AC-7；超出即明确错误）。
    pub max_body_bytes: usize,
    /// 传输层错误重试次数（AC-7/F9：≤2 次；GET 幂等；策略/审批/状态/超限不重试）。
    pub max_retries: u32,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            deny_domains: Vec::new(),
            timeout_secs: 30,
            max_body_bytes: 2_000_000,
            max_retries: 2,
        }
    }
}

/// 禁用态静态（`ToolContext::with_default_gate` 默认接线用；static 保 'static 借用合法）。
pub static NET_OFF: NetConfig = NetConfig {
    enabled: false,
    deny_domains: Vec::new(),
    timeout_secs: 30,
    max_body_bytes: 2_000_000,
    max_retries: 2,
};

/// net 工具名判定（AgentLoop prompt 过滤「禁用不注册」用）。
pub fn is_net_tool(name: &str) -> bool {
    name == "fetch" || name == "web"
}

impl NetConfig {
    /// 域名策略第二层：host 本身或以 `.host` 结尾即拒（大小写不敏感）。
    pub fn denies(&self, host: &str) -> bool {
        let h = host.to_ascii_lowercase();
        self.deny_domains
            .iter()
            .any(|d| h == *d || h.ends_with(&format!(".{d}")))
    }
}

/// fetch 工具参数。
#[derive(Debug, serde::Deserialize)]
pub struct FetchParams {
    /// 完整 URL（仅 http/https）。
    pub url: String,
}

/// web 工具参数。
#[derive(Debug, serde::Deserialize)]
pub struct WebParams {
    /// 检索词。
    pub query: String,
}

/// 从 URL 提取 host（手工解析，fail-closed：非 http/https 或权威段为空即错）。
/// 无新增依赖纪律：不引 url crate（F11）。
pub fn host_of(url: &str) -> Result<String, ToolError> {
    let bad = |m: &str| {
        ToolError::new(
            ToolErrorCode::InvalidParams,
            format!("URL 非法（fail-closed）：{m}"),
        )
    };
    let after_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| {
            ToolError::new(ToolErrorCode::InvalidParams, "URL 非法：仅允许 http/https")
        })?;
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("缺少 host"))?;
    // 去 userinfo（@ 后取段）与端口（末个冒号；IPv6 字面量按 [..] 处理）。
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("").to_string()
    } else {
        match host_port.rsplit_once(':') {
            Some((h, _port)) => h.to_string(),
            None => host_port.to_string(),
        }
    };
    if host.is_empty() {
        return Err(bad("host 为空"));
    }
    Ok(host.to_ascii_lowercase())
}

/// fetch：抓取 URL 文本（审批闸门 → 域名策略 → 限长读取 → 降级语义）。
pub fn fetch(
    cfg: &NetConfig,
    gate: &dyn ApprovalGate,
    p: FetchParams,
) -> Result<String, ToolError> {
    if !cfg.enabled {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            "net 工具未启用（config net.enabled）——不注册不执行（fail-closed）",
        ));
    }
    let url = p.url.trim().to_string();
    if url.is_empty() {
        return Err(ToolError::new(ToolErrorCode::InvalidParams, "url 不能为空"));
    }
    let host = host_of(&url)?;
    // 第二层：域名策略（先于审批，省一次交互）。
    if cfg.denies(&host) {
        return Err(ToolError::new(
            ToolErrorCode::DomainDenied,
            format!("域名被策略拒绝：{host}（deny_domains）"),
        ));
    }
    // 第一层：外发审批（C-2 fail-closed）。
    if let Decision::Deny { reason } = gate.approve_net(&host, &url) {
        return Err(ToolError::new(
            ToolErrorCode::NetDenied,
            format!("网络外发被审批拒绝：{reason}"),
        ));
    }
    let config = ureq::config::Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(
            cfg.timeout_secs.max(1),
        )))
        .build();
    let agent = config.new_agent();
    // AC-7/F9 重试环：仅传输层错误（超时/连接）重试 ≤max_retries 次；GET 幂等；
    // 策略/审批拒绝、状态异常、体超限不重试（各自即时降级）。
    let mut resp = None;
    let mut last_err = String::new();
    for _attempt in 0..=cfg.max_retries {
        match agent.get(&url).call() {
            Ok(r) => {
                resp = Some(r);
                break;
            }
            Err(e) => last_err = format!("{e}"),
        }
    }
    let resp = match resp {
        Some(r) => r,
        None => {
            return Err(ToolError::new(
                ToolErrorCode::NetFailed,
                format!(
                    "fetch 失败（重试 {} 次后降级，AC-7）：{last_err}",
                    cfg.max_retries
                ),
            ));
        }
    };
    if !(200..300).contains(&resp.status().as_u16()) {
        return Err(ToolError::new(
            ToolErrorCode::NetFailed,
            format!("fetch HTTP 状态异常：{}（{url}）", resp.status()),
        ));
    }
    // 限长读取：max+1 探测越界（AC-7 上限语义）；status 已检，此后消费 body。
    use std::io::Read;
    let mut buf = Vec::new();
    resp.into_body()
        .into_reader()
        .take(cfg.max_body_bytes as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| ToolError::new(ToolErrorCode::NetFailed, format!("响应体读取失败：{e}")))?;
    if buf.len() > cfg.max_body_bytes {
        return Err(ToolError::new(
            ToolErrorCode::NetFailed,
            format!(
                "响应体超上限：{} > {} 字节（max_body_bytes）",
                buf.len(),
                cfg.max_body_bytes
            ),
        ));
    }
    let text = String::from_utf8_lossy(&buf);
    // 输出截断（防上下文爆炸；保留头部）。
    const MAX_OUT: usize = 20_000;
    if text.len() > MAX_OUT {
        let cut = text
            .char_indices()
            .nth(MAX_OUT / 4)
            .map(|(i, _)| i)
            .unwrap_or(MAX_OUT);
        return Ok(format!(
            "{}\n…[截断：全文 {} 字符，仅展示前段]",
            &text[..cut],
            text.chars().count()
        ));
    }
    Ok(text.into_owned())
}

/// web：检索（DuckDuckGo HTML Lite，零 API key；审批+策略同 fetch）。
/// AC-7 降级：无结果/解析异常 ⇒ 明确错误，不编造。
pub fn web(cfg: &NetConfig, gate: &dyn ApprovalGate, p: WebParams) -> Result<String, ToolError> {
    if !cfg.enabled {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            "net 工具未启用（config net.enabled）——不注册不执行（fail-closed）",
        ));
    }
    let q = p.query.trim();
    if q.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            "query 不能为空",
        ));
    }
    let url = format!(
        "https://html.duckduckgo.com/html/?q={}",
        pct_encode(q.as_bytes())
    );
    let page = fetch(cfg, gate, FetchParams { url })?;
    let rows = parse_ddg_results(&page);
    if rows.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::NetFailed,
            "web 检索无结果（解析 0 条——降级语义，AC-7）",
        ));
    }
    let mut out = String::new();
    for (i, (title, link)) in rows.iter().enumerate() {
        out.push_str(&format!("{}. {title}\n   {link}\n", i + 1));
    }
    Ok(out)
}

/// DDG html lite 结果抽取（**纯函数**：锚点 `class="result__a"` 段 → (标题, 还原后链接)，
/// 最多 5 条——解析与传输解耦，独立可测）。
fn parse_ddg_results(page: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for seg in page.split(r#"class="result__a""#).skip(1) {
        let Some(href_i) = seg.find("href=\"") else {
            continue;
        };
        let rest = &seg[href_i + 6..];
        let Some(href_end) = rest.find('"') else {
            continue;
        };
        let href = &rest[..href_end];
        let Some(t_i) = rest[href_end..].find('>') else {
            continue;
        };
        let title_raw = &rest[href_end + t_i + 1..];
        let Some(t_end) = title_raw.find('<') else {
            continue;
        };
        let title = decode_entities(title_raw[..t_end].trim());
        if title.is_empty() || href.is_empty() {
            continue;
        }
        rows.push((title, resolve_ddg_href(href)));
        if rows.len() >= 5 {
            break;
        }
    }
    rows
}

/// DDG 跳转链还原：`//duckduckgo.com/l/?uddg=<enc>` → 真实 URL；其余原样。
fn resolve_ddg_href(href: &str) -> String {
    let clean = href.trim_start_matches('/');
    if let Some(rest) = clean.strip_prefix("duckduckgo.com/l/?") {
        for kv in rest.split('&') {
            if let Some(v) = kv.strip_prefix("uddg=") {
                return pct_decode(v);
            }
        }
    }
    href.to_string()
}

/// 极简 HTML 实体解码（&amp; &lt; &gt; &quot; &#x27;）。
fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
}

/// 百分号编码（RFC 3986 unreserved 保留，其余转 %XX——零依赖）。
fn pct_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for &b in bytes {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                s.push(b as char)
            }
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// 百分号解码（uddg 参数还原；非法序列按字面保留）。
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        if b[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::approval::{AllowAllGate, PromptAnswer};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// TC-C1-1（#101 AC-1）：禁用 ⇒ 执行即拒（fail-closed），与注册过滤口径一致。
    #[test]
    fn tc_c1_1_disabled_rejects() {
        let cfg = NetConfig::default();
        let gate = AllowAllGate;
        let e = fetch(
            &cfg,
            &gate,
            FetchParams {
                url: "https://example.com".into(),
            },
        )
        .expect_err("禁用必须拒");
        assert!(e.message.contains("未启用"), "{}", e.message);
        let e2 = web(&cfg, &gate, WebParams { query: "x".into() }).expect_err("禁用必须拒");
        assert!(e2.message.contains("未启用"), "{}", e2.message);
        // 注册过滤判定：禁用时两工具都不进 prompt。
        assert!(is_net_tool("fetch") && is_net_tool("web") && !is_net_tool("bash"));
    }

    /// TC-C1-2（#101 AC-1）：域名策略拦截 + 审批拒绝 + URL fail-closed 逐格。
    #[test]
    fn tc_c1_2_policy_and_gate_and_url() {
        // 域名策略（先于审批）：deny 本域与子域。
        let cfg = NetConfig {
            enabled: true,
            deny_domains: vec!["example.com".into()],
            ..NetConfig::default()
        };
        let gate = AllowAllGate;
        let e = fetch(
            &cfg,
            &gate,
            FetchParams {
                url: "https://EXAMPLE.com/x".into(),
            },
        )
        .expect_err("本域必须拒");
        assert!(e.message.contains("域名被策略拒绝"), "{}", e.message);
        let e2 = fetch(
            &cfg,
            &gate,
            FetchParams {
                url: "https://api.example.com/v1".into(),
            },
        )
        .expect_err("子域必须拒");
        assert!(e2.message.contains("域名被策略拒绝"), "{}", e2.message);
        // 审批拒绝（第二层拦截）。
        struct DenyNetGate;
        impl ApprovalGate for DenyNetGate {
            fn approve_bash(&self, _c: &str) -> Decision {
                Decision::Allow
            }
            fn approve_net(&self, _h: &str, _u: &str) -> Decision {
                Decision::Deny {
                    reason: "策略测试".into(),
                }
            }
        }
        let open = NetConfig {
            enabled: true,
            ..NetConfig::default()
        };
        let e3 = fetch(
            &open,
            &DenyNetGate,
            FetchParams {
                url: "https://ok.org/a".into(),
            },
        )
        .expect_err("审批拒绝必须生效");
        assert!(e3.message.contains("网络外发被审批拒绝"), "{}", e3.message);
        // URL fail-closed：scheme 白名单 + host 空。
        for bad_url in ["ftp://x/y", "https:///path", "notaurl"] {
            let e4 = fetch(
                &open,
                &gate,
                FetchParams {
                    url: bad_url.into(),
                },
            )
            .expect_err(bad_url);
            assert!(e4.message.contains("URL 非法"), "{bad_url}: {}", e4.message);
        }
        // InteractiveGate：net 走同一提示语义（Deny 分支）。
        let answered = AtomicBool::new(false);
        let ig = crate::tools::approval::InteractiveGate::new(|_c: &str| PromptAnswer::Deny);
        let _ = answered.load(Ordering::SeqCst);
        let e5 = fetch(
            &open,
            &ig,
            FetchParams {
                url: "https://ok.org/b".into(),
            },
        )
        .expect_err("交互拒绝必须生效");
        assert!(e5.message.contains("网络外发被审批拒绝"), "{}", e5.message);
    }

    /// host_of 解析矩阵（userinfo/端口/IPv6/大小写）。
    #[test]
    fn host_of_matrix() {
        assert_eq!(host_of("https://Example.COM/p").unwrap(), "example.com");
        assert_eq!(host_of("http://u:p@host.io:8080/x").unwrap(), "host.io");
        assert_eq!(
            host_of("https://[2606:4700::1]:443/").unwrap(),
            "2606:4700::1"
        );
        assert_eq!(host_of("https://a.b").unwrap(), "a.b");
        assert!(host_of("https://").is_err());
    }

    /// pct 编解码往返（中文/空格/保留符）。
    #[test]
    fn pct_roundtrip() {
        let src = "rust 错误处理 a.b~c";
        let enc = pct_encode(src.as_bytes());
        assert!(!enc.contains(' ') && !enc.contains('错'));
        assert_eq!(pct_decode(&enc), src);
    }

    // ── T2（#101 AC-7/F9/F14）：可靠性矩阵与真网门禁 ──

    use std::io::{Read as _, Write as _};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering as AO};

    /// 测试用迷你 HTTP 服务器：**每连接独立线程**执行 behavior（阻塞型 behavior
    /// 不得拖住 accept 环——TC-C7-1 超时重试依赖并发 accept）。
    fn spawn_http(
        behavior: impl Fn(usize, &mut TcpStream) + Send + Sync + 'static,
    ) -> (SocketAddr, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let hits = Arc::new(AtomicUsize::new(0));
        let h2 = hits.clone();
        let bh = Arc::new(behavior);
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut st) = conn else { break };
                let n = h2.fetch_add(1, AO::SeqCst);
                let bh2 = bh.clone();
                std::thread::spawn(move || bh2(n, &mut st));
            }
        });
        (addr, hits)
    }

    fn read_request(st: &mut TcpStream) {
        let mut buf = [0u8; 2048];
        let _ = st.read(&mut buf); // 吞掉请求头避免 RST
    }

    fn write_response(st: &mut TcpStream, status_line: &str, body: &[u8], extra: &str) {
        let head = format!(
            "{status_line}\r\nContent-Length: {}\r\nContent-Type: text/plain{extra}\r\n\r\n",
            body.len()
        );
        let _ = st.write_all(head.as_bytes());
        let _ = st.write_all(body);
        let _ = st.flush();
    }

    fn enabled_cfg(timeout: u64, cap: usize) -> NetConfig {
        NetConfig {
            enabled: true,
            timeout_secs: timeout,
            max_body_bytes: cap,
            ..NetConfig::default()
        }
    }

    /// TC-C7-1（#101 AC-7/F9）：传输失败重试环 + 状态/超限不重试 + 成功路径。
    /// T7 补盖：resolve_ddg_href（uddg 还原 + 非 DDG 原样透传）。
    #[test]
    fn ddg_href_restore_and_passthrough() {
        assert_eq!(
            resolve_ddg_href("//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa%20b&rut=x"),
            "https://example.com/a b"
        );
        assert_eq!(
            resolve_ddg_href("//duckduckgo.com/l/?rut=x&uddg=a%2Bb"),
            "a+b"
        );
        assert_eq!(
            resolve_ddg_href("https://direct.example.com/"),
            "https://direct.example.com/",
            "非跳转链接原样透传"
        );
    }

    /// T7 补盖：decode_entities（六实体全覆盖）。
    #[test]
    fn decode_entities_matrix() {
        assert_eq!(
            decode_entities("a&amp;b&lt;c&gt;d&quot;e&#x27;f&#39;g"),
            "a&b<c>d\"e'f'g"
        );
    }

    /// T7 补盖：denies（精确 + 子域 + 大小写归一 + 放行）。
    #[test]
    fn denies_matrix() {
        let cfg = NetConfig {
            enabled: true,
            deny_domains: vec!["evil.com".into(), "banned.io".into()],
            timeout_secs: 5,
            max_body_bytes: 1024,
            max_retries: 1,
        };
        assert!(cfg.denies("evil.com"), "精确命中");
        assert!(cfg.denies("sub.evil.com"), "子域命中");
        assert!(cfg.denies("EVIL.COM"), "大小写归一");
        assert!(cfg.denies("x.BANNED.io"), "子域+大小写");
        assert!(!cfg.denies("evildomain.com"), "非子域不命中（前缀陷阱）");
        assert!(!cfg.denies("safe.com"), "放行");
    }

    /// #108-T8 波4：fetch 空校验 + host_of 空 host + ddg 畸形段 continue 臂矩阵。
    #[test]
    fn t8_fetch_and_parse_virgin_arms() {
        let gate = AllowAllGate;
        // fetch：url 空白（enabled 路径下的空参校验）。
        let e = fetch(
            &enabled_cfg(1, 1_000),
            &gate,
            FetchParams {
                url: "   ".into(),
            },
        )
        .expect_err("空 url 拒");
        assert!(e.message.contains("url 不能为空"), "{}", e.message);
        // host_of：authority 缺失 ⇒「缺少 host」；authority 在但 host 段空 ⇒「host 为空」。
        let e = host_of("https:///x").expect_err("无 authority 拒");
        assert!(e.message.contains("缺少 host"), "{e:?}");
        let e = host_of("https://:8080/x").expect_err("空 host 拒");
        assert!(e.message.contains("host 为空"), "{e:?}");
        // parse_ddg_results：段=标记之间文本 ⇒ 畸形尾段逐一 continue（不 panic、不计入）。
        let m = r#"class="result__a""#;
        let malformed = format!(
            "prefix{m} seg-no-href {m} href=\"unterm-eof{m} href=\"a\" tail-no-gt-eof{m} href=\"a\">title-till-eof"
        );
        let rows = parse_ddg_results(&malformed);
        assert!(rows.is_empty(), "畸形段全丢弃：{rows:?}");
        // 段语义注记：尾段无终结符会被后继锚点"补全"（算法链吸语义）——
        // 隔离判定须以"整页"为单位（此处 4 continue 臂已达测点）。
    }

    /// T7 补盖：parse_ddg_results 纯函数（混合跳转/直链/噪声段 + 5 条截断）。
    #[test]
    fn ddg_results_parse_fixture() {
        let html = r#"<div><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fa.io%2Fx&amp;rut=1">A &amp; B</a></div>
<span>noise</span>
<a class="result__a" href="https://direct.io/">直链</a>
<a class="result__a" href="">空链丢弃</a>
"#;
        let rows = parse_ddg_results(html);
        assert_eq!(rows.len(), 2, "噪声段与空链丢弃");
        assert_eq!(rows[0], ("A & B".into(), "https://a.io/x".into()));
        assert_eq!(rows[1], ("直链".into(), "https://direct.io/".into()));
        // 截断：>5 条只取 5。
        let many = r#"class="result__a""#.to_string()
            + &"<a class=\"result__a\" href=\"https://x.io/\">t</a>".repeat(7);
        assert_eq!(parse_ddg_results(&many).len(), 5);
    }

    #[test]
    fn tc_c7_1_retry_and_degrade_matrix() {
        let gate = AllowAllGate;
        // a) 连接拒绝 ⇒ 重试 2 次后降级（端口 1 无监听，即时失败）。
        let e = fetch(
            &enabled_cfg(2, 1_000_000),
            &gate,
            FetchParams {
                url: "http://127.0.0.1:1/x".into(),
            },
        )
        .expect_err("必须降级");
        assert!(e.message.contains("重试 2 次"), "{}", e.message);
        // b) 404 ⇒ 状态异常即时降级、不重试（hits==1）。
        let (addr, hits) = spawn_http(|_n, st| {
            read_request(st);
            write_response(st, "HTTP/1.1 404 Not Found", b"nope", "");
        });
        let e2 = fetch(
            &enabled_cfg(3, 1_000_000),
            &gate,
            FetchParams {
                url: format!("http://{addr}/missing"),
            },
        )
        .expect_err("404 必须降级");
        assert!(e2.message.contains("HTTP 状态异常：404"), "{}", e2.message);
        assert_eq!(hits.load(AO::SeqCst), 1, "状态异常不得重试");
        // c) 永不响应 ⇒ 超时重试（hits==3 = 1 初次 + 2 重试）。
        let (addr3, hits3) = spawn_http(|_n, _st| {
            std::thread::sleep(std::time::Duration::from_secs(5));
        });
        let e3 = fetch(
            &enabled_cfg(1, 1_000_000),
            &gate,
            FetchParams {
                url: format!("http://{addr3}/slow"),
            },
        )
        .expect_err("超时必须降级");
        assert!(e3.message.contains("重试 2 次"), "{}", e3.message);
        assert_eq!(hits3.load(AO::SeqCst), 3, "超时应重试 2 次（1+2）");
        // d) 体超限 ⇒ 即时降级不重试（hits==1）。
        let big = vec![b'x'; 3_000_000];
        let (addr4, hits4) = spawn_http(move |n, st| {
            if n == 0 {
                read_request(st);
                write_response(st, "HTTP/1.1 200 OK", &big, "");
            }
        });
        let e4 = fetch(
            &enabled_cfg(5, 1_000_000),
            &gate,
            FetchParams {
                url: format!("http://{addr4}/big"),
            },
        )
        .expect_err("超限必须降级");
        assert!(e4.message.contains("超上限"), "{}", e4.message);
        assert_eq!(hits4.load(AO::SeqCst), 1, "超限不得重试");
        // e) 200 成功路径。
        let (addr5, hits5) = spawn_http(|_n, st| {
            read_request(st);
            write_response(st, "HTTP/1.1 200 OK", b"hello-fetch", "");
        });
        let ok = fetch(
            &enabled_cfg(3, 1_000_000),
            &gate,
            FetchParams {
                url: format!("http://{addr5}/ok"),
            },
        )
        .expect("200 必须成功");
        assert!(ok.contains("hello-fetch"), "{ok}");
        assert_eq!(hits5.load(AO::SeqCst), 1);
    }

    /// TC-C1-3（#101 F14，真网 e2e——`cargo test -- --ignored tc_c1_3` 显式执行）。
    #[test]
    #[ignore = "真网门禁：需外网可达（沿用 #91 真云批模式）"]
    fn tc_c1_3_real_net_fetch() {
        let gate = AllowAllGate;
        let ok = fetch(
            &enabled_cfg(15, 1_000_000),
            &gate,
            FetchParams {
                url: "https://example.com".into(),
            },
        )
        .expect("真网 fetch");
        assert!(ok.contains("Example Domain"), "{ok}");
    }

    /// TC-C1-4（#101 F14，禁网负向——`-- --ignored tc_c1_4` 显式执行）：
    /// 不可路由地址 ⇒ 超时窗口内明确降级错误（不挂死）。
    #[test]
    #[ignore = "真网门禁：需网络栈（行为=明确错误非挂死）"]
    fn tc_c1_4_offline_negative() {
        let gate = AllowAllGate;
        let started = std::time::Instant::now();
        let e = fetch(
            &enabled_cfg(2, 1_000_000),
            &gate,
            FetchParams {
                url: "http://10.255.255.1:81/x".into(),
            },
        )
        .expect_err("不可路由必须降级");
        assert!(e.message.contains("重试"), "{}", e.message);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(15),
            "不得挂死"
        );
    }
}
