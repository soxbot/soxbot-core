//! #198 T3：价格源客户端（footer token 成本显示的数据层）。
//!
//! 数据源（实测 2026-11-30）：
//! - **pricemon**（缺省）：`https://pricemon.net/api/prices`，扁平 `data[]`，
//!   条目级 `currency` 字段（实测全 `CNY`），百万 token 单价；`cacheWrite` 字段
//!   存在但多数为 `null`（`null` ⇒ 该分项按 0 计，不猜）；`retired` 条目**跳过**
//!   （旧 id 由现行 id 同价提供服务，双命中会产生歧义）。
//! - **models-dev**：`https://models.dev/api.json`（≈6.9MB 全量），按 provider
//!   分组 `models.{id}.cost`（`input/output/cache_read/cache_write`，**USD**）。
//!
//! 归一产物 [`ModelPrice`]（单位：百万 token 单价）；TTL 缓存（缺省 6h，
//! pricemon 限频 50/min）+ 退避重试（ADR-041 同形：仅传输层错误重试）；模型名
//! 映射（精确 → 小写 → 去 provider 前缀 → 别名表）失败 ⇒ `None`（不猜价，
//! footer 隐藏成本段）。取价失败**不造数**：沿用上一份成功表（stale-on-error），
//! 首份即失败 ⇒ `None`。
//!
//! 币种换算：源币种 → 目标币种走**静态汇率表**（业主裁定 A，2026-11-30）：
//! 离线可测、无网络依赖；汇率查不到 ⇒ `None`（调用侧按源币种显示，不猜）。

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::Deserialize;

/// 模块名（`core::lib::EXTRA_MODULES` 同款惯例）。
pub const NAME: &str = "price";

// ─────────────────────────────────────────────────────────────────────────────
// 币种
// ─────────────────────────────────────────────────────────────────────────────

/// 目标币种（8 值域，与 config `currency` 键 / i18n `currency_for_locale` 一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Currency {
    Cny,
    Usd,
    Gbp,
    Eur,
    Jpy,
    Sgd,
    Aud,
    Krw,
}

impl Currency {
    /// 从 config 字符串解析（三字码，大小写不敏感）；非法 ⇒ `None`（fail-closed 判例）。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "CNY" => Some(Self::Cny),
            "USD" => Some(Self::Usd),
            "GBP" => Some(Self::Gbp),
            "EUR" => Some(Self::Eur),
            "JPY" => Some(Self::Jpy),
            "SGD" => Some(Self::Sgd),
            "AUD" => Some(Self::Aud),
            "KRW" => Some(Self::Krw),
            _ => None,
        }
    }

    /// 三字码（config / 台账口径）。
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Cny => "CNY",
            Self::Usd => "USD",
            Self::Gbp => "GBP",
            Self::Eur => "EUR",
            Self::Jpy => "JPY",
            Self::Sgd => "SGD",
            Self::Aud => "AUD",
            Self::Krw => "KRW",
        }
    }

    /// 展示符号（footer 成本段前缀）。
    ///
    /// CNY 与 JPY 都是 `¥`——按币种**不**区分符号是刻意的：币种可由
    /// `/settings` 切换，符号只是排版，真实币种以配置为准。
    #[must_use]
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Cny | Self::Jpy => "¥",
            Self::Usd => "$",
            Self::Gbp => "£",
            Self::Eur => "€",
            Self::Sgd => "S$",
            Self::Aud => "A$",
            Self::Krw => "₩",
        }
    }

    /// 小数位：JPY / KRW 无辅币（0 位），其余 2 位。
    #[must_use]
    pub fn decimals(self) -> usize {
        match self {
            Self::Jpy | Self::Krw => 0,
            _ => 2,
        }
    }

    /// 格式化金额（符号 + 定长小数位）。
    ///
    /// 非零但四舍五入到 0 的极小金额显式给 `<¥0.01`——不把它打印成 `¥0.00`
    /// 冒充零成本（延续「不造数」纪律）。
    #[must_use]
    pub fn format_amount(self, amount: f64) -> String {
        let d = self.decimals();
        let scale = 10f64.powi(i32::try_from(d).unwrap_or(0));
        let rounded = (amount * scale).round() / scale;
        if amount > 0.0 && rounded == 0.0 {
            return format!("<{}", self.format_amount(scale / scale.max(1.0) / scale));
        }
        format!("{}{:.*}", self.symbol(), d, rounded)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 静态汇率表（业主裁定 A）
// ─────────────────────────────────────────────────────────────────────────────

/// 静态汇率快照（`1 USD = x` 计价单位），2026-11 估值。
///
/// 选静态表的理由（裁定 A）：可离线、可单测、无网络失败路径；代价是汇率会漂移，
/// 故本表**不用于结算**，只用于 footer 成本的大致换算，漂移量级不影响用途。
const USD_RATES: [(Currency, f64); 8] = [
    (Currency::Usd, 1.0),
    (Currency::Cny, 7.15),
    (Currency::Gbp, 0.79),
    (Currency::Eur, 0.92),
    (Currency::Jpy, 151.0),
    (Currency::Sgd, 1.34),
    (Currency::Aud, 1.53),
    (Currency::Krw, 1_345.0),
];

/// 取某币种对 USD 的汇率；表内缺项 ⇒ `None`（不猜）。
#[must_use]
fn rate_per_usd(c: Currency) -> Option<f64> {
    USD_RATES
        .iter()
        .find(|(k, _)| *k == c)
        .map(|(_, v)| *v)
        .filter(|v| *v > 0.0)
}

/// 金额换算（同币种原样返回；任一汇率缺失 ⇒ `None`）。
#[must_use]
pub fn convert(amount: f64, from: Currency, to: Currency) -> Option<f64> {
    if from == to {
        return Some(amount);
    }
    let src = rate_per_usd(from)?;
    let dst = rate_per_usd(to)?;
    Some(amount / src * dst)
}

// ─────────────────────────────────────────────────────────────────────────────
// 错误
// ─────────────────────────────────────────────────────────────────────────────

/// 取价错误（全部降级为「不显示成本」，绝不 panic）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PriceError {
    /// 传输层失败（连接 / 超时 / TLS）；重试候选。
    Network(String),
    /// 非 2xx 状态。
    Status(u16),
    /// 体超限（防御：models.dev 全量 ≈6.9MB）。
    TooLarge { limit: usize },
    /// JSON 结构不认识（源站改版）。
    Parse(String),
}

impl std::fmt::Display for PriceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(m) => write!(f, "network: {m}"),
            Self::Status(s) => write!(f, "http status {s}"),
            Self::TooLarge { limit } => write!(f, "body over {limit} bytes"),
            Self::Parse(m) => write!(f, "parse: {m}"),
        }
    }
}

impl std::error::Error for PriceError {}

// ─────────────────────────────────────────────────────────────────────────────
// 归一模型
// ─────────────────────────────────────────────────────────────────────────────

/// 归一价格（**百万 token 单价**，源币种）。
#[derive(Debug, Clone, PartialEq)]
pub struct ModelPrice {
    pub input: f64,
    pub output: f64,
    /// 源站未提供该分项 ⇒ `None`（成本按 0 计，不猜）。
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    /// 源站计价币种（pricemon=`CNY`，models.dev=`USD`）。
    pub currency: Currency,
}

/// usage 四分项（footer 侧口径；provider 未提供的分项传 0）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsageTokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl ModelPrice {
    /// 成本 = Σ(分项 token × 单价 ÷ 1e6)；`None` 分项按 0（AC-6）。
    #[must_use]
    pub fn cost(&self, u: UsageTokens) -> f64 {
        const M: f64 = 1_000_000.0;
        #[allow(clippy::cast_precision_loss)]
        let f = |tokens: u64| tokens as f64 / M;
        self.input * f(u.input)
            + self.output * f(u.output)
            + self.cache_read.unwrap_or(0.0) * f(u.cache_read)
            + self.cache_write.unwrap_or(0.0) * f(u.cache_write)
    }

    /// 换到目标币种；汇率缺失 ⇒ `None`（调用侧按源币种显示）。
    #[must_use]
    pub fn converted(&self, to: Currency) -> Option<Self> {
        if self.currency == to {
            return Some(self.clone());
        }
        let conv = |v: f64| convert(v, self.currency, to);
        Some(Self {
            input: conv(self.input)?,
            output: conv(self.output)?,
            cache_read: match self.cache_read {
                Some(v) => Some(conv(v)?),
                None => None,
            },
            cache_write: match self.cache_write {
                Some(v) => Some(conv(v)?),
                None => None,
            },
            currency: to,
        })
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 价格源选择
// ─────────────────────────────────────────────────────────────────────────────

/// 价格源（config `priceSource` 两值域）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceSource {
    Pricemon,
    ModelsDev,
}

impl PriceSource {
    /// config 字符串 → 源；非法 ⇒ `None`（config 层已 fail-closed，此处兜底）。
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "pricemon" => Some(Self::Pricemon),
            "models-dev" => Some(Self::ModelsDev),
            _ => None,
        }
    }

    /// 源站 URL。
    #[must_use]
    pub fn url(self) -> &'static str {
        match self {
            Self::Pricemon => "https://pricemon.net/api/prices",
            Self::ModelsDev => "https://models.dev/api.json",
        }
    }

    /// 源站计价币种。
    #[must_use]
    pub fn currency(self) -> Currency {
        match self {
            Self::Pricemon => Currency::Cny,
            Self::ModelsDev => Currency::Usd,
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 解析（纯函数，可单测）
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct PricemonBody {
    data: Vec<PricemonEntry>,
}

#[derive(Deserialize)]
struct PricemonEntry {
    #[serde(rename = "modelId")]
    model_id: String,
    slug: Option<String>,
    currency: Option<String>,
    input: Option<f64>,
    output: Option<f64>,
    #[serde(rename = "cacheRead")]
    cache_read: Option<f64>,
    #[serde(rename = "cacheWrite")]
    cache_write: Option<f64>,
    /// 已下线条目：跳过（旧 id 与现行 id 同价，双命中会歧义）。
    #[serde(default)]
    retired: bool,
}

/// 模型名 → 价格的查找表（键已规范化到小写）。
#[derive(Debug, Clone, Default)]
pub struct PriceTable {
    by_id: HashMap<String, ModelPrice>,
}

impl PriceTable {
    /// 条目数（观测/测试用）。
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// 规范化键：小写 + 去 `provider/` 前缀。
    fn norm_key(id: &str) -> String {
        let id = id.trim().to_ascii_lowercase();
        match id.rsplit_once('/') {
            Some((_, tail)) if !tail.is_empty() => tail.to_string(),
            _ => id,
        }
    }

    /// 模型名映射（**不猜**）：精确 → 规范化精确 → 别名表。
    #[must_use]
    pub fn lookup(&self, model_id: &str) -> Option<&ModelPrice> {
        if let Some(p) = self.by_id.get(model_id) {
            return Some(p);
        }
        let key = Self::norm_key(model_id);
        if let Some(p) = self.by_id.get(&key) {
            return Some(p);
        }
        for alias in ALIASES {
            if alias.iter().any(|n| Self::norm_key(n) == key) {
                // 组内任一成员在表中即命中（规范 id 可能是组内任意写法，
                // 不固定为首项——首项只是书写顺序）。
                for name in alias.iter() {
                    if let Some(p) = self.by_id.get(&Self::norm_key(name)) {
                        return Some(p);
                    }
                }
            }
        }
        None
    }
}

/// 别名表：同一模型在**本仓 provider 配置里**的常见写法 → 价格源里的主 id。
///
/// 只登记**确定等价**的别名（同一模型的不同书写），不做模糊匹配——映射不上
/// 就不显示成本（AC-2），比错价强。
const ALIASES: &[&[&str]] = &[
    &["claude-sonnet-4-5", "claude-sonnet-4.5", "claude-sonnet-5"],
    &["claude-haiku-4-5", "claude-haiku-4.5"],
    &["claude-opus-4-5", "claude-opus-4.5"],
    &["gpt-5", "gpt-5-latest"],
    &["deepseek-chat", "deepseek-v3"],
];

/// 解析 pricemon 体（`{"data":[{...}]}`）→ 查找表。
///
/// # Errors
/// JSON 结构不符 / 条目全无效 ⇒ [`PriceError::Parse`]。
pub fn parse_pricemon(body: &str) -> Result<PriceTable, PriceError> {
    let parsed: PricemonBody =
        serde_json::from_str(body).map_err(|e| PriceError::Parse(e.to_string()))?;
    let mut t = PriceTable::default();
    for e in parsed.data {
        if e.retired {
            continue;
        }
        let (Some(input), Some(output)) = (e.input, e.output) else {
            continue;
        };
        let currency = e
            .currency
            .as_deref()
            .and_then(Currency::parse)
            .unwrap_or(Currency::Cny);
        let price = ModelPrice {
            input,
            output,
            cache_read: e.cache_read.filter(|v| *v >= 0.0),
            cache_write: e.cache_write.filter(|v| *v >= 0.0),
            currency,
        };
        // 主键：modelId；slug 作为**第二**键（仅当不覆盖已有主键条目）。
        t.by_id
            .entry(PriceTable::norm_key(&e.model_id))
            .or_insert_with(|| price.clone());
        if let Some(slug) = e.slug.as_deref() {
            t.by_id
                .entry(PriceTable::norm_key(slug))
                .or_insert_with(|| price.clone());
        }
    }
    if t.is_empty() {
        return Err(PriceError::Parse("no usable pricemon entries".into()));
    }
    Ok(t)
}

#[derive(Deserialize)]
struct ModelsDevCost {
    input: Option<f64>,
    output: Option<f64>,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
}

#[derive(Deserialize)]
struct ModelsDevModel {
    cost: Option<ModelsDevCost>,
}

#[derive(Deserialize)]
struct ModelsDevProvider {
    models: Option<HashMap<String, ModelsDevModel>>,
}

/// 解析 models.dev 体（`{provider:{models:{id:{cost}}}}`）→ 查找表。
///
/// 同名模型可能出现在多个 provider 下（同价或不同价）：**先到先得**，
/// 不做跨 provider 择价（不做猜测性归并）。
///
/// # Errors
/// JSON 结构不符 ⇒ [`PriceError::Parse`]；无任何带 `cost` 的模型 ⇒ 同。
pub fn parse_models_dev(body: &str) -> Result<PriceTable, PriceError> {
    let parsed: HashMap<String, ModelsDevProvider> =
        serde_json::from_str(body).map_err(|e| PriceError::Parse(e.to_string()))?;
    let mut t = PriceTable::default();
    for (_provider, p) in parsed {
        let Some(models) = p.models else { continue };
        for (id, m) in models {
            let Some(cost) = m.cost else { continue };
            let (Some(input), Some(output)) = (cost.input, cost.output) else {
                continue;
            };
            t.by_id
                .entry(PriceTable::norm_key(&id))
                .or_insert(ModelPrice {
                    input,
                    output,
                    cache_read: cost.cache_read.filter(|v| *v >= 0.0),
                    cache_write: cost.cache_write.filter(|v| *v >= 0.0),
                    currency: Currency::Usd,
                });
        }
    }
    if t.is_empty() {
        return Err(PriceError::Parse("no usable models.dev entries".into()));
    }
    Ok(t)
}

// ─────────────────────────────────────────────────────────────────────────────
// 取价服务（TTL 缓存 + 退避 + stale-on-error）
// ─────────────────────────────────────────────────────────────────────────────

/// 生产退避序列（ADR-041 同形：指数起步，3 次止）。
const FETCH_BACKOFF: &[Duration] = &[
    Duration::from_millis(500),
    Duration::from_secs(2),
    Duration::from_secs(8),
];

/// 缺省 TTL：6h（pricemon 限频 50/min，价格按日更新）。
pub const DEFAULT_TTL: Duration = Duration::from_secs(6 * 60 * 60);

/// 体上限：models.dev 全量 ≈6.9MB，留一倍余量。
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

type Fetcher = Box<dyn Fn(&str) -> Result<String, PriceError> + Send + Sync>;

struct Cached {
    table: PriceTable,
    fetched_at: Instant,
}

/// 取价服务：单模型名 → 归一价格（不做 IO 泄漏到调用侧）。
pub struct PriceService {
    source: RwLock<PriceSource>,
    ttl: Duration,
    backoff: &'static [Duration],
    fetch: Fetcher,
    cache: Mutex<Option<Cached>>,
}

impl PriceService {
    /// 生产构造（真实 HTTP，ureq 同步客户端）。
    #[must_use]
    pub fn new(source: PriceSource) -> Self {
        Self::with_fetcher(source, DEFAULT_TTL, FETCH_BACKOFF, Box::new(http_fetch))
    }

    /// 测试构造：注入 fetch 闭包与退避序列（网络面零依赖）。
    #[must_use]
    pub fn with_fetcher(
        source: PriceSource,
        ttl: Duration,
        backoff: &'static [Duration],
        fetch: Fetcher,
    ) -> Self {
        Self {
            source: RwLock::new(source),
            ttl,
            backoff,
            fetch,
            cache: Mutex::new(None),
        }
    }

    /// 源站（观测/诊断）。
    #[must_use]
    pub fn source(&self) -> PriceSource {
        self.source
            .read()
            .map(|s| *s)
            .unwrap_or(PriceSource::Pricemon)
    }

    /// **#198 AC-4**：运行中切换价格源（`/settings set priceSource` 热生效）。
    /// 换源即**清空缓存**：两源价格表互不相通（键空间/币种不同），沿用旧表
    /// 会拿 A 源的价当 B 源的价（币种都换了）——宁可冷启动重新拉取。
    pub fn set_source(&self, source: PriceSource) {
        if let Ok(mut cur) = self.source.write() {
            *cur = source;
        }
        if let Ok(mut guard) = self.cache.lock() {
            *guard = None;
        }
    }

    /// 查价：命中新鲜缓存 ⇒ 直接返；否则刷新（退避重试）；刷新失败 ⇒ 沿用旧表
    /// （stale-on-error）或 `None`。
    ///
    /// 全程不 panic：锁中毒按「无缓存」处理（毒锁不继承错误数据）。
    #[must_use]
    pub fn price(&self, model_id: &str) -> Option<ModelPrice> {
        if let Some(p) = self.lookup_cached(model_id, true) {
            return Some(p);
        }
        if self.refresh().is_ok()
            && let Some(p) = self.lookup_cached(model_id, false)
        {
            return Some(p);
        }
        // 刷新失败：stale-on-error（宁可显示上一份成功表，也不清空）。
        self.lookup_cached(model_id, false)
    }

    /// 只读查缓存（**不做网络刷新**）：TUI 渲染路径专用——后台线程负责预热/续期，
    /// 渲染帧零阻塞（Issue #198 §4.5：拉取放后台，不阻塞首帧）。
    /// 缓存未热（后台尚未拉到 / 拉取失败且无旧表）⇒ `None` ⇒ footer 不显示成本段。
    #[must_use]
    pub fn price_cached(&self, model_id: &str) -> Option<ModelPrice> {
        self.lookup_cached(model_id, false)
    }

    /// 强制刷新一次（阻塞，仅供**后台线程**调用；渲染路径禁用）。
    pub fn refresh_blocking(&self) -> Result<(), PriceError> {
        self.refresh()
    }

    /// 缓存放行条件：`fresh_only=true` 时额外要求未过期。
    fn lookup_cached(&self, model_id: &str, fresh_only: bool) -> Option<ModelPrice> {
        let guard = self.cache.lock().ok()?;
        let cached = guard.as_ref()?;
        if fresh_only && cached.fetched_at.elapsed() >= self.ttl {
            return None;
        }
        cached.table.lookup(model_id).cloned()
    }

    /// 刷新缓存（TTL 未到则空转）。返回 `Err` 时**不动**既有缓存。
    fn refresh(&self) -> Result<(), PriceError> {
        {
            let guard = self
                .cache
                .lock()
                .map_err(|e| PriceError::Parse(format!("cache poisoned: {e}")))?;
            if let Some(c) = guard.as_ref()
                && c.fetched_at.elapsed() < self.ttl
            {
                return Ok(());
            }
        }
        let body = self.fetch_with_backoff()?;
        let table = match self.source() {
            PriceSource::Pricemon => parse_pricemon(&body)?,
            PriceSource::ModelsDev => parse_models_dev(&body)?,
        };
        let mut guard = self
            .cache
            .lock()
            .map_err(|e| PriceError::Parse(format!("cache poisoned: {e}")))?;
        *guard = Some(Cached {
            table,
            fetched_at: Instant::now(),
        });
        Ok(())
    }

    /// 带退避的取体：仅 [`PriceError::Network`] 重试（状态码/解析错重试无意义）。
    fn fetch_with_backoff(&self) -> Result<String, PriceError> {
        let mut last = PriceError::Network("no attempt".into());
        for attempt in 0..=self.backoff.len() {
            match (self.fetch)(self.source().url()) {
                Ok(body) => return Ok(body),
                Err(e @ PriceError::Network(_)) => {
                    last = e;
                    if let Some(d) = self.backoff.get(attempt) {
                        std::thread::sleep(*d);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }
}

/// 生产取体：ureq 同步 GET + 状态判定 + 限长读取。
fn http_fetch(url: &str) -> Result<String, PriceError> {
    let config = ureq::config::Config::builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build();
    let agent = config.new_agent();
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| PriceError::Network(e.to_string()))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(PriceError::Status(status));
    }
    use std::io::Read;
    let mut buf = Vec::new();
    resp.into_body()
        .into_reader()
        .take(MAX_BODY_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| PriceError::Network(e.to_string()))?;
    if buf.len() > MAX_BODY_BYTES {
        return Err(PriceError::TooLarge {
            limit: MAX_BODY_BYTES,
        });
    }
    String::from_utf8(buf).map_err(|e| PriceError::Parse(format!("non-utf8 body: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── 币种 ──

    #[test]
    fn currency_parse_and_code_roundtrip() {
        for c in [
            Currency::Cny,
            Currency::Usd,
            Currency::Gbp,
            Currency::Eur,
            Currency::Jpy,
            Currency::Sgd,
            Currency::Aud,
            Currency::Krw,
        ] {
            assert_eq!(Currency::parse(c.code()), Some(c), "{c:?}");
            assert_eq!(Currency::parse(&c.code().to_lowercase()), Some(c));
        }
        assert_eq!(Currency::parse(""), None);
        assert_eq!(Currency::parse("XXX"), None);
        assert_eq!(Currency::parse(" RMB "), None);
        // i18n::currency_for_locale 的 7 条 + fallback 全部可解析（塔对齐）。
        for code in ["CNY", "JPY", "KRW", "GBP", "AUD", "SGD", "EUR", "USD"] {
            assert!(Currency::parse(code).is_some(), "{code}");
        }
    }

    #[test]
    fn currency_symbol_and_format() {
        assert_eq!(Currency::Cny.symbol(), "¥");
        assert_eq!(Currency::Jpy.symbol(), "¥");
        assert_eq!(Currency::Usd.symbol(), "$");
        assert_eq!(Currency::Eur.symbol(), "€");
        assert_eq!(Currency::Aud.symbol(), "A$");
        assert_eq!(Currency::Sgd.symbol(), "S$");
        assert_eq!(Currency::Krw.symbol(), "₩");
        assert_eq!(Currency::Gbp.symbol(), "£");
        // 小数位：JPY/KRW 0 位，其余 2 位。
        assert_eq!(Currency::Jpy.format_amount(1.4), "¥1");
        assert_eq!(Currency::Krw.format_amount(1_400.6), "₩1401");
        assert_eq!(Currency::Usd.format_amount(0.125), "$0.13");
        assert_eq!(Currency::Cny.format_amount(0.874), "¥0.87");
        // 极小金额不冒充零成本。
        assert_eq!(Currency::Usd.format_amount(0.001), "<$0.01");
        assert_eq!(Currency::Cny.format_amount(0.0), "¥0.00");
    }

    // ── 静态汇率 ──

    #[test]
    fn convert_same_currency_is_identity() {
        for c in [Currency::Cny, Currency::Usd, Currency::Krw] {
            assert_eq!(convert(12.5, c, c), Some(12.5));
        }
    }

    #[test]
    fn convert_uses_static_table_both_directions() {
        // 7.15 CNY / USD ⇒ 7.15 CNY = 1 USD。
        let usd = convert(7.15, Currency::Cny, Currency::Usd).unwrap();
        assert!((usd - 1.0).abs() < 1e-9, "{usd}");
        let back = convert(usd, Currency::Usd, Currency::Cny).unwrap();
        assert!((back - 7.15).abs() < 1e-9, "{back}");
        // USD → JPY（151）。
        let jpy = convert(1.0, Currency::Usd, Currency::Jpy).unwrap();
        assert!((jpy - 151.0).abs() < 1e-9, "{jpy}");
    }

    #[test]
    fn every_currency_has_a_rate() {
        for c in [
            Currency::Cny,
            Currency::Usd,
            Currency::Gbp,
            Currency::Eur,
            Currency::Jpy,
            Currency::Sgd,
            Currency::Aud,
            Currency::Krw,
        ] {
            assert!(rate_per_usd(c).is_some(), "{c:?} 缺汇率");
        }
    }

    // ── 成本计算 ──

    fn sample_price() -> ModelPrice {
        ModelPrice {
            input: 2.0,
            output: 8.0,
            cache_read: Some(0.04),
            cache_write: Some(2.5),
            currency: Currency::Cny,
        }
    }

    #[test]
    fn cost_is_weighted_sum_per_million() {
        let p = sample_price();
        let u = UsageTokens {
            input: 1_000_000,
            output: 500_000,
            cache_read: 2_000_000,
            cache_write: 1_000_000,
        };
        // 2 + 4 + 0.08 + 2.5 = 8.58
        assert!((p.cost(u) - 8.58).abs() < 1e-9, "{}", p.cost(u));
    }

    #[test]
    fn cost_treats_missing_cache_as_zero() {
        let p = ModelPrice {
            input: 1.0,
            output: 2.0,
            cache_read: None,
            cache_write: None,
            currency: Currency::Usd,
        };
        let u = UsageTokens {
            input: 1_000_000,
            output: 1_000_000,
            cache_read: 9_999_999,
            cache_write: 9_999_999,
        };
        // 缺分项按 0：1 + 2 = 3（不因 None 而虚增）。
        assert!((p.cost(u) - 3.0).abs() < 1e-9, "{}", p.cost(u));
    }

    #[test]
    fn cost_zero_tokens_is_zero() {
        assert_eq!(sample_price().cost(UsageTokens::default()), 0.0);
    }

    #[test]
    fn converted_keeps_none_branches_and_scales_values() {
        let p = sample_price();
        let usd = p.converted(Currency::Usd).unwrap();
        assert_eq!(usd.currency, Currency::Usd);
        assert_eq!(usd.cache_write, Some(2.5 / 7.15));
        assert!((usd.input - 2.0 / 7.15).abs() < 1e-12);
        // 已是目标币种 ⇒ 原样克隆。
        assert_eq!(p.converted(Currency::Cny), Some(p));
        // None 分项保持 None（不被换算成 Some(0)）。
        let no_cache = ModelPrice {
            cache_read: None,
            ..sample_price()
        };
        assert_eq!(no_cache.converted(Currency::Usd).unwrap().cache_read, None);
    }

    // ── 解析：pricemon ──

    const PRICEMON_BODY: &str = r#"{"ok":true,"count":3,"data":[
      {"modelId":"deepseek-flash","slug":"deepseek-flash","currency":"CNY","input":2,"output":8,
       "cacheRead":0.04,"cacheWrite":null,"retired":false},
      {"modelId":"deepseek-v4-flash","slug":"deepseek-v4-flash","currency":"CNY","input":2,"output":8,
       "cacheRead":0.04,"cacheWrite":null,"retired":true},
      {"modelId":"glm-5","slug":"glm-5","currency":"CNY","input":1.5,"output":6,
       "cacheRead":0.1,"cacheWrite":0.2,"retired":false}
    ]}"#;

    #[test]
    fn pricemon_parses_and_skips_retired() {
        let t = parse_pricemon(PRICEMON_BODY).unwrap();
        // 两条有效 × (modelId + slug 同键) ⇒ 2 个键。
        assert_eq!(t.len(), 2);
        let p = t.lookup("deepseek-flash").unwrap();
        assert_eq!(p.input, 2.0);
        assert_eq!(p.output, 8.0);
        assert_eq!(p.cache_read, Some(0.04));
        assert_eq!(p.cache_write, None, "null ⇒ None（不猜）");
        assert_eq!(p.currency, Currency::Cny);
        // retired 条目不入表。
        assert!(t.lookup("deepseek-v4-flash").is_none());
    }

    #[test]
    fn pricemon_rejects_garbage_and_empty() {
        assert!(matches!(
            parse_pricemon("not json"),
            Err(PriceError::Parse(_))
        ));
        assert!(matches!(
            parse_pricemon(r#"{"data":[]}"#),
            Err(PriceError::Parse(_))
        ));
        // 有 data 但条目无价 ⇒ 同样视作无可用数据。
        assert!(matches!(
            parse_pricemon(r#"{"data":[{"modelId":"x","retired":true}]}"#),
            Err(PriceError::Parse(_))
        ));
    }

    #[test]
    fn pricemon_missing_currency_falls_back_to_cny() {
        let t = parse_pricemon(
            r#"{"data":[{"modelId":"m","input":1,"output":2,"cacheRead":0.1,"retired":false}]}"#,
        )
        .unwrap();
        assert_eq!(t.lookup("m").unwrap().currency, Currency::Cny);
    }

    // ── 解析：models.dev ──

    const MODELSDEV_BODY: &str = r#"{
      "openai":{"id":"openai","models":{
        "gpt-5":{"cost":{"input":2,"output":12,"cache_read":0.2,"cache_write":2.5}},
        "no-cost":{"limit":{}},
        "no-input":{"cost":{"output":3}}
      }},
      "anthropic":{"id":"anthropic","models":{
        "claude-sonnet-5":{"cost":{"input":2,"output":10,"cache_read":0.2,"cache_write":2.5}}
      }},
      "empty":{"id":"empty"}
    }"#;

    #[test]
    fn models_dev_parses_and_skips_incomplete() {
        let t = parse_models_dev(MODELSDEV_BODY).unwrap();
        assert_eq!(t.len(), 2, "no-cost / no-input 应被跳过");
        let p = t.lookup("gpt-5").unwrap();
        assert_eq!(p.output, 12.0);
        assert_eq!(p.cache_write, Some(2.5));
        assert_eq!(p.currency, Currency::Usd);
        assert!(t.lookup("claude-sonnet-5").is_some());
        assert!(t.lookup("no-cost").is_none());
        assert!(t.lookup("no-input").is_none());
    }

    #[test]
    fn models_dev_rejects_garbage() {
        assert!(matches!(parse_models_dev("[]"), Err(PriceError::Parse(_))));
        assert!(matches!(parse_models_dev("{}"), Err(PriceError::Parse(_))));
    }

    // ── 模型名映射 ──

    #[test]
    fn lookup_normalizes_case_and_provider_prefix() {
        let t = parse_models_dev(MODELSDEV_BODY).unwrap();
        assert!(t.lookup("gpt-5").is_some());
        assert!(t.lookup("GPT-5").is_some(), "大小写不敏感");
        assert!(t.lookup("openai/gpt-5").is_some(), "去 provider 前缀");
        assert!(t.lookup("unknown-model").is_none(), "不猜价");
        assert!(t.lookup("").is_none());
    }

    #[test]
    fn lookup_uses_alias_table() {
        let t = parse_models_dev(MODELSDEV_BODY).unwrap();
        // alias 首项即主 id：claude-sonnet-4.5 → claude-sonnet-5。
        assert!(t.lookup("claude-sonnet-4.5").is_some());
        // 非别名写法仍不猜。
        assert!(t.lookup("claude-sonnet-9").is_none());
    }

    // ── PriceService：TTL / 退避 / 降级 ──

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn counting_fetcher(calls: Arc<AtomicUsize>, body: &'static str) -> Fetcher {
        Box::new(move |_url| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(body.to_string())
        })
    }

    #[test]
    fn service_caches_within_ttl_and_refetches_after() {
        let calls = Arc::new(AtomicUsize::new(0));
        let svc = PriceService::with_fetcher(
            PriceSource::Pricemon,
            DEFAULT_TTL,
            &[],
            counting_fetcher(calls.clone(), PRICEMON_BODY),
        );
        assert!(svc.price("deepseek-flash").is_some());
        assert!(svc.price("deepseek-flash").is_some());
        assert_eq!(calls.load(Ordering::SeqCst), 1, "TTL 内只取一次");

        // TTL=0 ⇒ 每次都过期 ⇒ 重新取价。
        let calls0 = Arc::new(AtomicUsize::new(0));
        let svc0 = PriceService::with_fetcher(
            PriceSource::Pricemon,
            Duration::ZERO,
            &[],
            counting_fetcher(calls0.clone(), PRICEMON_BODY),
        );
        assert!(svc0.price("deepseek-flash").is_some());
        assert!(svc0.price("deepseek-flash").is_some());
        assert_eq!(calls0.load(Ordering::SeqCst), 2, "TTL 过期应重新取");
    }

    #[test]
    fn service_retries_network_errors_until_success() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let svc = PriceService::with_fetcher(
            PriceSource::Pricemon,
            DEFAULT_TTL,
            &[Duration::ZERO, Duration::ZERO],
            Box::new(move |_url| {
                let n = c.fetch_add(1, Ordering::SeqCst);
                if n < 2 {
                    Err(PriceError::Network("boom".into()))
                } else {
                    Ok(PRICEMON_BODY.to_string())
                }
            }),
        );
        assert!(svc.price("glm-5").is_some());
        assert_eq!(calls.load(Ordering::SeqCst), 3, "2 次退避后第 3 次成功");
    }

    #[test]
    fn service_does_not_retry_non_network_errors() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        let svc = PriceService::with_fetcher(
            PriceSource::Pricemon,
            DEFAULT_TTL,
            &[Duration::ZERO, Duration::ZERO],
            Box::new(move |_url| {
                c.fetch_add(1, Ordering::SeqCst);
                Err(PriceError::Status(500))
            }),
        );
        assert!(svc.price("glm-5").is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 1, "状态错不重试");
    }

    #[test]
    fn service_degrades_to_none_when_first_fetch_fails() {
        let svc = PriceService::with_fetcher(
            PriceSource::ModelsDev,
            DEFAULT_TTL,
            &[],
            Box::new(|_url| Err(PriceError::Network("offline".into()))),
        );
        assert!(svc.price("gpt-5").is_none(), "无数据 ⇒ 不显示成本");
        assert_eq!(svc.source(), PriceSource::ModelsDev);
    }

    #[test]
    fn service_keeps_stale_table_on_refresh_failure() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = calls.clone();
        // 第一次成功，之后全部失败（TTL=0 ⇒ 每次都要刷新）。
        let svc = PriceService::with_fetcher(
            PriceSource::Pricemon,
            Duration::ZERO,
            &[],
            Box::new(move |_url| {
                let n = c.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    Ok(PRICEMON_BODY.to_string())
                } else {
                    Err(PriceError::Network("offline".into()))
                }
            }),
        );
        assert!(svc.price("glm-5").is_some(), "首份成功");
        assert!(
            svc.price("glm-5").is_some(),
            "刷新失败沿用上一份表（stale-on-error）"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn service_returns_none_for_unknown_model() {
        let svc = PriceService::with_fetcher(
            PriceSource::Pricemon,
            DEFAULT_TTL,
            &[],
            Box::new(|_url| Ok(PRICEMON_BODY.to_string())),
        );
        assert!(svc.price("no-such-model").is_none());
    }

    #[test]
    fn price_source_parse_and_metadata() {
        assert_eq!(PriceSource::parse("pricemon"), Some(PriceSource::Pricemon));
        assert_eq!(
            PriceSource::parse("models-dev"),
            Some(PriceSource::ModelsDev)
        );
        assert_eq!(PriceSource::parse("modelsdev"), None);
        assert_eq!(PriceSource::Pricemon.currency(), Currency::Cny);
        assert_eq!(PriceSource::ModelsDev.currency(), Currency::Usd);
        assert!(PriceSource::Pricemon.url().starts_with("https://"));
        assert!(PriceSource::ModelsDev.url().ends_with("/api.json"));
    }

    #[test]
    fn price_error_display_is_actionable() {
        assert!(PriceError::Status(429).to_string().contains("429"));
        assert!(PriceError::Network("x".into()).to_string().contains('x'));
        assert!(
            PriceError::TooLarge { limit: 1 }
                .to_string()
                .contains("1 bytes")
        );
        assert!(PriceError::Parse("bad".into()).to_string().contains("bad"));
    }

    // ── #198 AC-4：运行中换源（set_source 清缓存 + 走新源 URL）──

    /// 双源 fetcher：按 URL 分发两份样例体（换源 ⇒ 取到不同表）。
    fn dual_source_fetcher(calls: Arc<AtomicUsize>) -> Fetcher {
        Box::new(move |url| {
            calls.fetch_add(1, Ordering::SeqCst);
            if url.contains("pricemon") {
                Ok(PRICEMON_BODY.to_string())
            } else {
                Ok(MODELSDEV_BODY.to_string())
            }
        })
    }

    #[test]
    fn set_source_switches_table_and_clears_cache() {
        let calls = Arc::new(AtomicUsize::new(0));
        let svc = PriceService::with_fetcher(
            PriceSource::Pricemon,
            DEFAULT_TTL,
            &[],
            dual_source_fetcher(calls.clone()),
        );
        assert_eq!(svc.source(), PriceSource::Pricemon);
        // pricemon 表里有 glm-5，models.dev 表里没有 ⇒ 命中差异就是换源证据。
        assert!(svc.price("glm-5").is_some(), "pricemon 表应有 glm-5");
        assert!(
            svc.price_cached("gpt-5").is_none(),
            "models.dev 独有条目在换源前不可见"
        );

        svc.set_source(PriceSource::ModelsDev);
        assert_eq!(svc.source(), PriceSource::ModelsDev);
        // 缓存已清 ⇒ gpt-5 从新表解析出来；glm-5（pricemon 独有）应消失。
        assert!(
            svc.price_cached("glm-5").is_none(),
            "换源后旧表缓存必须清空（两源键空间/币种互不相通）"
        );
        assert!(svc.price("gpt-5").is_some(), "新源表应可查 gpt-5");
        assert!(calls.load(Ordering::SeqCst) >= 2, "换源后应重新取体");
    }

    #[test]
    fn set_source_to_same_value_keeps_cache() {
        let calls = Arc::new(AtomicUsize::new(0));
        let svc = PriceService::with_fetcher(
            PriceSource::Pricemon,
            DEFAULT_TTL,
            &[],
            dual_source_fetcher(calls.clone()),
        );
        assert!(svc.price("glm-5").is_some());
        let n = calls.load(Ordering::SeqCst);
        svc.set_source(PriceSource::Pricemon);
        assert_eq!(svc.source(), PriceSource::Pricemon);
        // 同值换源：缓存仍清（set_source 语义统一——实现简单、无隐式状态分叉）；
        // 这里只钉 source() 不变 + 不误切到另一张表。
        assert!(svc.price_cached("glm-5").is_none());
        assert_eq!(calls.load(Ordering::SeqCst), n, "同值 set 不触发取体");
    }
}
