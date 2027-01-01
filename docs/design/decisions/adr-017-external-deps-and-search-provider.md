# ADR-017：外部依赖引入与检索 provider 抽象

- 状态：`accepted`（业主 2026-10-04 批准：放开 `regex`；准许 HTML 解析库；检索 provider 抽象）
- 日期：2026-10-04
- 关联：Issue #114（工具面 v2 Epic）、Issue #116（grep 正则）、Issue #118（角色 sidecar）、Issue #119（web provider 抽象）

## 背景

工具面 v2 出现三类对**外部 crate** 的真实需求：

1. **grep 正则**（`#116`）：既有实现是字面子串匹配，文档长期登记「正则 → M1b」；而编码检索（`fn \w+_`、`TODO|FIXME`、`^\s*use `）无法表达。自写正则会引入灾难性回溯与语法残缺风险。
2. **角色 sidecar**（`#118`）：业主批准的角色工具策略文件格式是 **TOML**（`roles/<name>.toml`），仓库此前无 TOML 解析能力。
3. **检索来源**（`#119`）：`web` 硬编码抓 DuckDuckGo HTML 并按字符串切选择器，无法替换来源。

项目既有纪律是**「零新依赖」**（`search_tools` 手写 fnmatch、`net_tools` 不引 `url` crate），依赖治理由 `scripts/check-deps.sh` 机械断言——但它**只断言 workspace 成员之间的内部边**，外部 crate 仅列出不断言。因此**外部依赖的引入没有机械闸门，必须由 ADR 逐项登记**。

## 决策

1. **引入 `regex`**（`crates/core`，`=1.13.1`）用于 `search_grep` 的 `regex=true` 分支。默认仍为字面匹配（向后兼容）；非法正则 **fail-loud**，不降级。
2. **引入 `toml`**（`crates/core`，`=1.1.6`，`default-features=false`，仅 `parse`+`serde`+`std`）用于角色 sidecar 解析。
3. **不引入 HTML 解析库**：`DuckDuckGoHtml` 保留手写解析；鲁棒性由「解析 0 条 ⇒ 明确错误」兜底（选择器漂移不会被静默吞掉）。业主批准的 HTML 解析库**暂未使用**，保留在需要时引入的余地。
4. **检索 provider 抽象**：`trait SearchProvider` + `provider_for(id)` 注册表；内置 `ddg`（默认，零 API key）与 `searxng`（实例 JSON API，需 `baseUrl`）。未知 provider ⇒ fail-closed。
5. **统一外发防线**：`fetch` 与所有 provider 共用 `http_get`（域名策略 → 外发审批 → 重试 → 状态 → 限长读取），审批不可绕过。
6. **凭据口径不变**（R13）：仅 `$ENV_VAR` 或 `keychain://…`；明文 ⇒ 配置校验拒绝。
7. **依赖登记义务**：此后每引入一个外部 crate，须在本 ADR 的「外部依赖台账」追加一行（名称 / 版本 / 用途 / 替代方案评估）。
8. **引入 `image`**（`crates/core`，`=0.25.10`，`default-features=false`，仅 `png`+`jpeg`+`gif`+`webp` 四个编解码 feature）用于 #125 MM-3（#131）DEC 层的**降采样**（业主 2026-10-05 批准 (a)）。

## 外部依赖台账

| crate | 版本 | 用途 | 替代方案评估 |
|---|---|---|---|
| `regex` | `=1.13.1` | `search_grep` 正则 | 自写子集引擎：语法残缺 + 回溯风险，维护成本高于引入 |
| `toml` | `=1.1.6`（`parse`/`serde`/`std`） | 角色 sidecar `roles/<name>.toml` | 改 JSON sidecar（零新依赖），但偏离业主批准的 TOML 格式 |
| `image` | `=0.25.10`（`png`/`jpeg`/`gif`/`webp`） | #131 DEC 层降采样（缩图须「解码→缩放→重编码」） | ① 零依赖自写：不可行——PNG 重编码要 deflate、JPEG 要 DCT 编码器；且自写 PNG 即便用 stored deflate，3000×2000 重新编码后仍**超 5 MiB 体积上限**（业主已裁口径），反而更糟。② 只引 `png`+`jpeg-decoder`：覆盖不到 WebP/GIF（#131 AC-1 四格式均要）。③ 改口径为「超 2000px 一律 fail-loud」：需业主改 #131 §4.2 裁定。业主选①(a)（批准 `image`） |
| `getrandom` | `=0.4.3`（crates/core） | #223 Windows 移植：OAuth PKCE verifier 的跨平台随机源（`fresh_verifier` 在 Unix 用 `/dev/urandom`、Windows 走 `getrandom::fill`） | ① 只保留 `/dev/urandom`：Windows 无该路径 ⇒ PKCE 不可用；② 用 `uuid` v4 拼 32 字节：每 v4 仅 122 位随机、需拼 4 个且语义失真（UUID 不是 CSPRNG 接口）；③ 自写 Win32 API：workspace `unsafe_code="forbid"` ⇒ 不可行。`getrandom` 已由 `uuid` 传递引入（**非新 crate**），直接依赖只是把该调用合法化 |
| `unicode-segmentation` | `=1.13.3`（crates/shell-tui） | UAX#29 词边界——编辑器「按词移动 / 删词」（backlog#8/#9，D-57 变更，对齐 pi `Intl.Segmenter`） | ① ASCII 面手写即可（实测等价），但 CJK/组合字符的正确边界必须走 UAX#29；② 自写 UAX#29 表：复杂度与维护成本高；③ 不引 ⇒ 按词移动对日文/中文/emoji 组合字会切错。已在本仓（`b992bf25`）引入并带注释，本次补登记 |
| （未引入）HTML 解析库 | — | DDG 结果抽取 | 手写解析 + 「0 条 ⇒ 明确错误」兜底已满足当前鲁棒性要求 |

既有外部依赖（供对照，非本 ADR 引入）：`rusqlite`（bundled）、`serde`/`serde_json`、`uuid`、`ureq`（rustls，core 异步零引入）、`tempfile`（dev）、`tokio`、`crossterm`、`crossterm_winapi`（crossterm 传递依赖显式化）、`unicode-width`、`prost`、`prost-build`、`rquickjs`、`rustix`。

## 理由

- **`regex`**：纯 Rust、线性时间保证（无灾难性回溯）、无 `unsafe`，且是 grep 语义的事实标准；自写引擎的长期成本与风险更高。
- **`toml`**：业主批准的 sidecar 格式即 TOML；换 JSON 属无谓的设计偏离。
- **不引 HTML 库**：DDG 抓取本就是脆弱来源（选择器可漂移），换解析库不能消除脆弱性；显式错误 + provider 可替换（decision 4）才是正确出口。
- **provider 抽象**：把「来源」变成配置，抓取型脆弱性因此可被替换为 API 型来源，而非被解析器掩盖。

## 后果

**正面**
- grep 覆盖编码检索的真实需求；DDG 之外可切 searxng。
- 角色工具策略以声明式文件表达（TOML 可读、可 diff）。
- 外部依赖有了**显式登记处**（本 ADR 台账），补上 `check-deps.sh` 不覆盖的一环。

**负面 / 代价**
- 依赖树体积与审计面增加（`regex` + `toml` 及其传递依赖）；`toml` 引入了 `winnow` 等传递依赖。
- DDG 路径的脆弱性**未消除**，只是被显式化（0 条 ⇒ 报错）。

## 替代方案

| 方案 | 未采纳原因 |
|---|---|
| 自写正则引擎 | 语法残缺、回溯风险、维护成本高于收益 |
| JSON sidecar（零新依赖） | 偏离业主批准的 TOML 格式；机制不变，可一行切换 |
| 引 HTML 解析库重构 DDG | 不消除来源脆弱性（选择器仍会变）；收益不抵新依赖 |
| provider 抽象但只留 DDG | 无法满足「≥2 实现」与可替换性目标 |

## 待验证事项

- searxng 公共实例对 `format=json` 的支持差异（许多实例默认关闭）——真机验证时需记录口径。
- 若 DDG 漂移频率上升，评估启用 HTML 解析库或默认切到 API 型 provider。
