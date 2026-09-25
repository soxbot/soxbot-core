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
#[derive(Debug, Clone)]
pub struct NetConfig {
    /// 是否启用 net 工具（默认 false：不注册 + 执行报错）。
    pub enabled: bool,
    /// 拒绝域名后缀列表（例："evil.example" 匹配 host 本身与任意子域）。
    pub deny_domains: Vec<String>,
    /// 单请求总超时（秒，AC-7 默认 30）。
    pub timeout_secs: u64,
    /// 响应体字节上限（AC-7；超出即明确错误）。
    pub max_body_bytes: usize,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            deny_domains: Vec::new(),
            timeout_secs: 30,
            max_body_bytes: 2_000_000,
        }
    }
}

/// 禁用态静态（`ToolContext::with_default_gate` 默认接线用；static 保 'static 借用合法）。
pub static NET_OFF: NetConfig = NetConfig {
    enabled: false,
    deny_domains: Vec::new(),
    timeout_secs: 30,
    max_body_bytes: 2_000_000,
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
        .ok_or_else(|| ToolError::new(ToolErrorCode::InvalidParams, "URL 非法：仅允许 http/https"))?;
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
pub fn fetch(cfg: &NetConfig, gate: &dyn ApprovalGate, p: FetchParams) -> Result<String, ToolError> {
    if !cfg.enabled {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            "net 工具未启用（config net.enabled）——不注册不执行（fail-closed）",
        ));
    }
    let url = p.url.trim().to_string();
    if url.is_empty() {
        return Err(ToolError::new(
            ToolErrorCode::InvalidParams,
            "url 不能为空",
        ));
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
        .timeout_global(Some(std::time::Duration::from_secs(cfg.timeout_secs.max(1))))
        .build();
    let agent = config.new_agent();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| {
            ToolError::new(
                ToolErrorCode::NetFailed,
                format!("fetch 失败（超时/网络/降级，AC-7）：{e}"),
            )
        })?;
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
        .map_err(|e| {
            ToolError::new(ToolErrorCode::NetFailed, format!("响应体读取失败：{e}"))
        })?;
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
    let url = format!("https://html.duckduckgo.com/html/?q={}", pct_encode(q.as_bytes()));
    let page = fetch(cfg, gate, FetchParams { url })?;
    let mut out = String::new();
    let mut n = 0usize;
    // 极简锚点抽取：result__a 链接（DDG html lite 稳定形态）。
    for seg in page.split(r#"class="result__a""#).skip(1) {
        let Some(href_i) = seg.find("href=\"") else { continue };
        let rest = &seg[href_i + 6..];
        let Some(href_end) = rest.find('"') else { continue };
        let href = &rest[..href_end];
        let Some(t_i) = rest[href_end..].find('>') else { continue };
        let title_raw = &rest[href_end + t_i + 1..];
        let Some(t_end) = title_raw.find('<') else { continue };
        let title = decode_entities(title_raw[..t_end].trim());
        if title.is_empty() || href.is_empty() {
            continue;
        }
        let link = resolve_ddg_href(href);
        n += 1;
        out.push_str(&format!("{n}. {title}\n   {link}\n"));
        if n >= 5 {
            break;
        }
    }
    if n == 0 {
        return Err(ToolError::new(
            ToolErrorCode::NetFailed,
            "web 检索无结果（解析 0 条——降级语义，AC-7）",
        ));
    }
    Ok(out)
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
        if b[i] == b'%' && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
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
        let e = fetch(&cfg, &gate, FetchParams { url: "https://example.com".into() })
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
        let e = fetch(&cfg, &gate, FetchParams { url: "https://EXAMPLE.com/x".into() })
            .expect_err("本域必须拒");
        assert!(e.message.contains("域名被策略拒绝"), "{}", e.message);
        let e2 = fetch(&cfg, &gate, FetchParams { url: "https://api.example.com/v1".into() })
            .expect_err("子域必须拒");
        assert!(e2.message.contains("域名被策略拒绝"), "{}", e2.message);
        // 审批拒绝（第二层拦截）。
        struct DenyNetGate;
        impl ApprovalGate for DenyNetGate {
            fn approve_bash(&self, _c: &str) -> Decision {
                Decision::Allow
            }
            fn approve_net(&self, _h: &str, _u: &str) -> Decision {
                Decision::Deny { reason: "策略测试".into() }
            }
        }
        let open = NetConfig {
            enabled: true,
            ..NetConfig::default()
        };
        let e3 = fetch(&open, &DenyNetGate, FetchParams { url: "https://ok.org/a".into() })
            .expect_err("审批拒绝必须生效");
        assert!(e3.message.contains("网络外发被审批拒绝"), "{}", e3.message);
        // URL fail-closed：scheme 白名单 + host 空。
        for bad_url in ["ftp://x/y", "https:///path", "notaurl"] {
            let e4 = fetch(&open, &gate, FetchParams { url: bad_url.into() }).expect_err(bad_url);
            assert!(e4.message.contains("URL 非法"), "{bad_url}: {}", e4.message);
        }
        // InteractiveGate：net 走同一提示语义（Deny 分支）。
        let answered = AtomicBool::new(false);
        let ig = crate::tools::approval::InteractiveGate::new(|_c: &str| PromptAnswer::Deny);
        let _ = answered.load(Ordering::SeqCst);
        let e5 = fetch(&open, &ig, FetchParams { url: "https://ok.org/b".into() })
            .expect_err("交互拒绝必须生效");
        assert!(e5.message.contains("网络外发被审批拒绝"), "{}", e5.message);
    }

    /// host_of 解析矩阵（userinfo/端口/IPv6/大小写）。
    #[test]
    fn host_of_matrix() {
        assert_eq!(host_of("https://Example.COM/p").unwrap(), "example.com");
        assert_eq!(host_of("http://u:p@host.io:8080/x").unwrap(), "host.io");
        assert_eq!(host_of("https://[2606:4700::1]:443/").unwrap(), "2606:4700::1");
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
}
