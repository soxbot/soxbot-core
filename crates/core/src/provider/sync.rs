//! S5 `models sync`（plan Q15=A）：从聚合平台目录拉取模型列表，生成 models.json
//! **候选片段**——不直接写 models.json（唯一真源不可被工具静默改写），人工审阅合并。
//!
//! 设计：
//! - **fetcher 注入**：网络 IO 由调用方注入（`FnMut(url) -> Result<String, String>`），
//!   纯逻辑可离线测试（TC：无网络 fail-closed 不落盘，在 CLI 集成测试里断言）。
//! - **输出确定性**：模型 id 排序（BTreeMap），同一目录两次生成 byte-identical ⇒ 可 diff。
//! - **OpenAI 兼容目录格式**：`{"data": [{"id": "…"}, …]}`；缺 `data` 或条目缺 `id`
//!   ⇒ fail-closed 报错，不产出半个片段。
//! - **无凭据也 fail-closed**：目录拉取失败（超时/DNS/HTTP 非 2xx）⇒ 返回 Err，调用方退出码非 0。

use std::collections::BTreeMap;

use serde::Deserialize;

/// sync 错误（fail-closed 全家福）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncError {
    /// 目录响应不是合法 JSON。
    BadJson(String),
    /// 响应缺 `data` 数组或条目缺 `id`。
    BadShape(String),
    /// 目录为空（拉到了但一个模型都没有——疑似平台异常，宁可报错不产空片段）。
    EmptyCatalog,
    /// 网络失败（fetcher 返回的原文，原样透传给上层）。
    Network(String),
}

impl SyncError {
    /// 按语言渲染（调用点有 `lang` 时用；`Display` 是其 zh 面）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::BadJson(why) => Key::SyncErrBadJson.render(lang, &[why]),
            Self::BadShape(why) => Key::SyncErrBadShape.render(lang, &[why]),
            Self::EmptyCatalog => Key::SyncErrEmptyCatalog.render(lang, &[]),
            Self::Network(why) => Key::SyncErrNetwork.render(lang, &[why]),
        }
    }
}

impl std::fmt::Display for SyncError {
    /// zh 面（与 `ProviderError` 同款约定）。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message(crate::i18n::Lang::Zh))
    }
}

impl std::error::Error for SyncError {}

/// OpenAI 兼容目录响应的最小形状。
#[derive(Deserialize)]
struct CatalogDe {
    #[serde(default)]
    data: Vec<CatalogEntryDe>,
}

#[derive(Deserialize)]
struct CatalogEntryDe {
    id: Option<String>,
}

/// 模拟聚合平台目录 URL（`GET <base>/v1/models`）。
#[must_use]
pub fn catalog_url(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    format!("{base}/v1/models")
}

/// 真实网络 GET（30s 超时 + 8 MiB 限长；非 2xx 视为失败）。
///
/// **唯一传输点**：`http_fetch_catalog`（无鉴权）与 `http_fetch_models`（带鉴权头）
/// 都走这里——避免两处各写一遍 ureq 配置（「同一事实两个算点」纪律）。
fn http_get(url: &str, headers: &[(&str, String)], timeout_secs: u64) -> Result<String, String> {
    let config = ureq::config::Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(timeout_secs)))
        .build();
    let agent = config.new_agent();
    let mut req = agent.get(url).header("Accept", "application/json");
    for (name, value) in headers {
        req = req.header(*name, value);
    }
    let resp = req.call().map_err(|e| format!("{e}"))?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return Err(format!("HTTP {}", resp.status()));
    }
    use std::io::Read;
    let mut body = String::new();
    resp.into_body()
        .into_reader()
        .take(8 * 1024 * 1024)
        .read_to_string(&mut body)
        .map_err(|e| format!("{e}"))?;
    Ok(body)
}

/// 真实网络 fetch（CLI 用；无鉴权）。
/// 传输层细节归 core（cli 不新增依赖）。
pub fn http_fetch_catalog(url: &str) -> Result<String, String> {
    http_get(url, &[], 30)
}

/// 官方技能拉取（S5）：`GET <url>` 拿**二进制**体（tar.gz）或**短文本**体（sha）。
///
/// 与 [`http_get`] 同一份 ureq 配置口径（超时 + 限长 + 非 2xx 即失败）；
/// 差别只是返回 `Vec<u8>` 而非 `String`——tarball 不是 UTF-8。
///
/// `max_bytes` 是**硬上限**：超过即失败（不静默截断，截断的 tar.gz 必然解包失败）。
///
/// # Errors
/// 传输失败 / 非 2xx / 体超 `max_bytes` ⇒ `Err(原样 reason)`。
pub fn http_get_bytes(
    url: &str,
    headers: &[(&str, String)],
    timeout_secs: u64,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    let config = ureq::config::Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(timeout_secs)))
        .build();
    let agent = config.new_agent();
    let mut req = agent.get(url);
    for (name, value) in headers {
        req = req.header(*name, value);
    }
    let resp = req.call().map_err(|e| format!("{e}"))?;
    if !(200..300).contains(&resp.status().as_u16()) {
        return Err(format!("HTTP {}", resp.status()));
    }
    use std::io::Read;
    let mut buf = Vec::new();
    resp.into_body()
        .into_reader()
        .take(max_bytes + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("{e}"))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!("body exceeds {max_bytes} bytes"));
    }
    Ok(buf)
}

/// live `/v1/models` 的超时（秒）：向导里等它，**不拖着用户**（失败即回落目录）。
pub const LIVE_MODELS_TIMEOUT_SECS: u64 = 8;

/// 带鉴权头的 `GET <base>/v1/models`（S5 live 列表）。
///
/// 鉴权头按 `api` 分类（与 `provider/client.rs` 的取法同源）：
/// - `anthropic-messages`：`x-api-key` + `anthropic-version`；
/// - 其它（`openai-completions` 等）：`Authorization: Bearer`。
///
/// 无 key（`None`）也发请求——有些供应商的列表是公开的（如 ollama / opencode）。
/// 非 2xx / 传输失败 ⇒ `Err`（调用方据此**回落 catalog**，不是终态失败）。
pub fn http_fetch_models(
    url: &str,
    api: crate::provider::config::Api,
    api_key: Option<&str>,
) -> Result<String, String> {
    let mut headers: Vec<(&str, String)> = Vec::new();
    match api {
        crate::provider::config::Api::AnthropicMessages => {
            headers.push(("anthropic-version", "2023-06-01".to_string()));
            if let Some(k) = api_key {
                headers.push(("x-api-key", k.to_string()));
            }
        }
        _ => {
            if let Some(k) = api_key {
                headers.push(("Authorization", format!("Bearer {k}")));
            }
        }
    }
    http_get(url, &headers, LIVE_MODELS_TIMEOUT_SECS)
}

/// `/v1/models` 响应体 → 模型 id 列表（**唯一解析点**）。
///
/// 保持响应顺序、去重；缺 `data` / 条目缺 `id` / 空列表 ⇒ `Err`（fail-closed）。
///
/// # Errors
/// [`SyncError::BadJson`] / [`SyncError::BadShape`] / [`SyncError::EmptyCatalog`]。
pub fn parse_model_ids(body: &str) -> Result<Vec<String>, SyncError> {
    let cat: CatalogDe =
        serde_json::from_str(body).map_err(|e| SyncError::BadJson(e.to_string()))?;
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for entry in cat.data {
        let Some(id) = entry.id.filter(|s| !s.trim().is_empty()) else {
            return Err(SyncError::BadShape("entry missing `id`".into()));
        };
        if seen.insert(id.clone()) {
            out.push(id);
        }
    }
    if out.is_empty() {
        return Err(SyncError::EmptyCatalog);
    }
    Ok(out)
}

/// 拉目录 + 生成候选片段。
///
/// `fetch` 是网络边界：core 层不知道 HTTP 细节；测试注入假 fetch，CLI 注入真 ureq。
/// 返回的片段是**独立可 diff 的文本**：`"models": { … }` 形状（camelCase 与
/// models.json 的 ModelDe schema 一致），人工审阅后可整块粘进对应 provider。
pub fn generate_fragment<F>(fetch: F) -> Result<String, SyncError>
where
    F: FnOnce(&str) -> Result<String, String>,
{
    // 目录 URL 由调用方传（fetch 闭包已绑定 url）；这里直接消费一次。
    let body = fetch("").map_err(SyncError::Network)?;
    let parsed = parse_model_ids(&body)?;
    let mut ids = BTreeMap::new();
    for id in parsed {
        // 保守缺省：能力未知 ⇒ 全 false + 保守窗口；**人工审阅时改**——sync 不猜。
        ids.insert(
            id,
            serde_json::json!({
                "reasoning": false,
                "contextWindow": 0,
                "maxTokens": 0,
            }),
        );
    }
    // serde_json::Map 默认按 key 排序（preserve_order feature 未启用）⇒ 确定性输出。
    let models = serde_json::Value::Object(ids.into_iter().collect());
    Ok(format!(
        "{{\n  \"models\": {}\n}}\n",
        serde_json::to_string_pretty(&models).unwrap_or_default()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::accept_with_retry;

    #[test]
    fn s5_sync_generates_deterministic_fragment() {
        let fetch = |_url: &str| {
            Ok(r#"{"data":[{"id":"b-model"},{"id":"a-model"},{"id":"c-model"}]}"#.to_string())
        };
        let frag = generate_fragment(fetch).unwrap();
        // 排序 ⇒ 确定性；两次生成 byte-identical。
        let frag2 = generate_fragment(|_| {
            Ok(r#"{"data":[{"id":"c-model"},{"id":"a-model"},{"id":"b-model"}]}"#.into())
        })
        .unwrap();
        assert_eq!(frag, frag2);
        assert!(frag.contains("\"a-model\""));
        assert!(frag.contains("\"b-model\""));
        // 片段是 `models` 形状，可被 ModelsConfig 的 ModelDe schema 读回。
        assert!(frag.trim_start().starts_with('{'));
        assert!(frag.contains("\"models\""));
    }

    #[test]
    fn s5_sync_fail_closed_on_network_error() {
        let err = generate_fragment(|_| Err("dns lookup failed".into())).unwrap_err();
        assert_eq!(err, SyncError::Network("dns lookup failed".into()));
        assert!(err.to_string().contains("fail-closed"));
    }

    #[test]
    fn s5_sync_fail_closed_on_bad_json() {
        let err = generate_fragment(|_| Ok("not json".into())).unwrap_err();
        assert!(matches!(err, SyncError::BadJson(_)));
    }

    #[test]
    fn s5_sync_fail_closed_on_bad_shape() {
        let err = generate_fragment(|_| Ok(r#"{"data":[{"no_id":1}]}"#.into())).unwrap_err();
        assert!(matches!(err, SyncError::BadShape(_)));
    }

    #[test]
    fn s5_sync_fail_closed_on_empty_catalog() {
        let err = generate_fragment(|_| Ok(r#"{"data":[]}"#.into())).unwrap_err();
        assert_eq!(err, SyncError::EmptyCatalog);
    }

    #[test]
    fn s5_sync_catalog_url_strips_trailing_slash() {
        assert_eq!(
            catalog_url("https://api.example.com/"),
            "https://api.example.com/v1/models"
        );
        assert_eq!(
            catalog_url("https://api.example.com"),
            "https://api.example.com/v1/models"
        );
    }

    /// 四类错误 × 三语必须都有非空文案，且互不相同（防止漏译回落成同一串）。
    #[test]
    fn s5_sync_errors_render_in_all_three_langs() {
        use crate::i18n::Lang;
        let errs = [
            SyncError::BadJson("x".into()),
            SyncError::BadShape("y".into()),
            SyncError::EmptyCatalog,
            SyncError::Network("z".into()),
        ];
        for lang in [Lang::Zh, Lang::En, Lang::Ja] {
            let mut seen = Vec::new();
            for e in &errs {
                let msg = e.message(lang);
                assert!(!msg.trim().is_empty(), "{e:?} 缺 {lang:?} 面文案");
                seen.push(msg);
            }
            // 四条文案在同一语言内不得完全相同（否则等于没翻译）。
            let unique: std::collections::BTreeSet<_> = seen.iter().collect();
            assert_eq!(unique.len(), seen.len(), "{lang:?} 面四条文案有重复");
        }
    }

    /// `Display` 恒为 zh 面，且与 `message(Lang::Zh)` 一字不差。
    #[test]
    fn s5_sync_display_is_zh_message() {
        use crate::i18n::Lang;
        let e = SyncError::Network("boom".into());
        assert_eq!(e.to_string(), e.message(Lang::Zh));
    }

    /// 网络边界的错误语义（不依赖真实网络）：非法 URL ⇒ 返回 Err 而非 panic。
    /// 用**立即失败**的形态（非法 scheme），避免走 30s 全局超时。
    #[test]
    fn s5_sync_http_fetch_unreachable_url_is_err() {
        let r = http_fetch_catalog("not-a-valid-url");
        assert!(r.is_err(), "非法 URL 必须返回 Err");
    }

    /// `http_fetch_catalog` 的成功面与非 2xx 面——用本地 TcpListener 起一次性
    /// HTTP 服务，覆盖 2xx 读 body 与 4xx 判失败的完整路径（不打真实网络）。
    #[test]
    fn s5_sync_http_fetch_ok_and_non_2xx() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        // 起一个只服务一次请求的最小 HTTP 服务；返回 (url, join handle)。
        fn serve_once(
            status_line: &'static str,
            body: &'static str,
        ) -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let addr = listener.local_addr().expect("addr");
            let h = std::thread::spawn(move || {
                if let Some((mut stream, _)) = accept_with_retry(|| listener.accept()) {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf);
                    let resp = format!(
                        "{status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            });
            (format!("http://{addr}/v1/models"), h)
        }

        // 200 ⇒ 返回 body。
        let (url, h) = serve_once("HTTP/1.1 200 OK", r#"{"data":[{"id":"m1"}]}"#);
        let out = http_fetch_catalog(&url).expect("200 应成功");
        assert!(out.contains("m1"), "应读到 body：{out}");
        let _ = h.join();

        // 404 ⇒ Err，且带状态码。
        let (url2, h2) = serve_once("HTTP/1.1 404 Not Found", "");
        let err = http_fetch_catalog(&url2).expect_err("404 应失败");
        assert!(err.contains("404"), "错误应带状态码：{err}");
        let _ = h2.join();
    }

    /// S5：`http_get_bytes` 的三个面——**二进制**体成功读回、非 2xx 判失败、
    /// 体超 `max_bytes` 判失败（不静默截断）。
    ///
    /// 这条测试存在的理由：`runtime::installer` 的官方技能拉取用**注入式** fetch
    /// 做离线测试，若只测注入点，真实传输函数 `http_get_bytes` 会长期零覆盖
    /// （即「测试掩护下的生产缺口」）。此处用本地桩服务打到真实传输路径。
    #[test]
    fn s5_http_get_bytes_reads_binary_and_enforces_limit() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        // 返回 (url, join handle)；body 按字节给，便于构造非 UTF-8 内容。
        fn serve_bytes(
            status_line: &'static str,
            body: Vec<u8>,
        ) -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let addr = listener.local_addr().expect("addr");
            let h = std::thread::spawn(move || {
                if let Some((mut stream, _)) = accept_with_retry(|| listener.accept()) {
                    let mut buf = [0u8; 1024];
                    let _ = stream.read(&mut buf);
                    let mut resp = format!(
                        "{status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    resp.extend_from_slice(&body);
                    let _ = stream.write_all(&resp);
                }
            });
            (format!("http://{addr}/archive.tar.gz"), h)
        }

        // ① 200 且体为非 UTF-8 字节 ⇒ 原样返回（证明不是走 String 通道丢字节）。
        let raw: Vec<u8> = vec![0x1f, 0x8b, 0x08, 0x00, 0xff, 0xfe, 0x00, 0x80];
        let (url, h) = serve_bytes("HTTP/1.1 200 OK", raw.clone());
        let got = http_get_bytes(&url, &[], 5, 1024).expect("200 应成功");
        assert_eq!(got, raw, "二进制体必须逐字节原样返回");
        let _ = h.join();

        // ② 非 2xx ⇒ Err 且带状态码。
        let (url2, h2) = serve_bytes("HTTP/1.1 404 Not Found", Vec::new());
        let err = http_get_bytes(&url2, &[], 5, 1024).expect_err("404 应失败");
        assert!(err.contains("404"), "错误应带状态码：{err}");
        let _ = h2.join();

        // ③ 体超上限 ⇒ Err（不静默截断：截断的 tar.gz 必然解包失败，宁可显式报错）。
        let big = vec![0x41u8; 2048];
        let (url3, h3) = serve_bytes("HTTP/1.1 200 OK", big);
        let err = http_get_bytes(&url3, &[], 5, 1024).expect_err("超限应失败");
        assert!(
            err.contains("exceeds") && err.contains("1024"),
            "超限错误须点名上限：{err}"
        );
        let _ = h3.join();

        // ④ 连接失败（端口无人监听）⇒ Err（覆盖 `req.call()` 的 map_err 臂）。
        //    端口 1 是特权端口且无服务，连接必被拒——不依赖网络外部状态。
        let err = http_get_bytes("http://127.0.0.1:1/x", &[], 2, 1024)
            .expect_err("连接被拒应失败");
        assert!(!err.is_empty(), "连接失败须带回原因");
    }
}
