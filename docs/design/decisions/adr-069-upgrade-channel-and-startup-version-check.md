# ADR-069：升级渠道文案修正与启动版本检查（0.12.2 契约说明）

- 状态：Accepted（2026-12-23）
- 关联：ADR-068（0.12.1 契约说明；本批为它之后的独立轻轨批次）、ADR-067、`docs/design/product/cli-surface.md` §8

## 背景

0.12.1 发布后，本批做两件本该早做的事，都是**兑现既有承诺**而非新增能力：

1. **`update --self` 的升级指引是假的**。文案写 `brew upgrade soxbot / cargo install soxbot-cli`，
   实测两者都不存在（`crates.io/api/v1/crates/soxbot-cli` 404、`formulae.brew.sh` 404、
   `homebrew-soxbot` / `homebrew-tap` 仓库均 404）。唯一可用渠道是
   `curl -fsSL https://sox.bot/install.sh | sh`（实测 200，与仓库 `web/install/install.sh`
   逐字节相同，解析 `releases/latest` 并做 SHA-256 校验）。这是「面上承诺但做不到」，
   而且正好在用户问「怎么升级」的唯一入口上。
2. **已装用户收不到「有新版本」**。`v0.12.0` 缺官方技能解包守卫（ADR-068 记录），
   而**已装机的二进制不能被后续代码改动**——只能让未来版本主动提示。

## 为什么不是「版本号硬编码比较」

原提案的字面形态是「已安装版本 < 0.12.1 就提示升级」（把 `MIN_SAFE_VERSION` 写成常量再与
`CARGO_PKG_VERSION` 比）。这**在任何真实发布的二进制里恒为假**（能运行这段代码的版本必然
高于常量），是一段永不触发的死代码 —— 写进去等于伪造门禁（R3）。因此本批改做两件真的事：
修文案 + 独立通道查 `releases/latest`。

## 契约面清单

1. **新增公开模块 `soxbot_runtime::version_check`**（`crates/runtime/src/lib.rs` 加 `pub mod`）：
   - 常量：`RELEASE_REPO`、`RELEASE_REPO_ENV`（`SOXBOT_RELEASE_REPO`，镜像/自建用）、
     `VERSION_CHECK_TIMEOUT_SECS = 6`、`VERSION_CHECK_MAX_BYTES = 64 * 1024`。
   - 纯函数：`release_repo`、`latest_release_url`、`parse_tag_name`、`parse_version`、`is_newer`。
   - 三态原语：`VersionCheck { UpToDate, Update { current, latest }, Offline }` 与
     `check_latest_version_status(paths, fetch, env, current)`。
   - **只增不改**：既有模块与签名零变化（`installer::check_official_update_status` 等不动）。
   - 消费方仅本 workspace（`cli`）；不对外发布 crate。
2. **新增 i18n 键 1 个**：`RtInstVersionCheckHint`（zh/en/ja 齐全，编译器强制）。
   **改写既有键 1 个**：`UpdateSelfManager` —— 文案从「属包管理器职责」改为指名真实渠道
   `curl -fsSL https://sox.bot/install.sh | sh`。键名不变、占位符个数不变（0），
   因此既有调用点与 arity 断言不受影响；变更的只是文案内容（这是本次的目的）。
3. **`update --self` 输出形态变化**（用户可见）：第二行不再是 brew/cargo，而是安装器命令；
   第三行「零下载、零执行」保持原样（边界未被削弱）。
4. **TUI 启动新增一条独立后台检查**（`crates/cli/src/tui_session.rs`）：
   - 与技能检查**同构但独立通道**（判据不同：技能 = commit sha，版本 = 发布 tag；
     离线语义不同：技能告警、版本静默）。
   - **只在 `Update` 时推一行**；`UpToDate` / `Offline` 静默。
   - 仅正式构建启用：`version_check_is_enabled()` = `crate::has_build_hash()`（`SOXBOT_BUILD_HASH`
     已注入）。开发二进制与测试二进制不查 —— 否则 `run_tui` 的 93 个测试调用点每个都要等
     一次 6 s 超时（**实现取舍**，不是能力边界：`run_tui` 实测 93 个调用点 / 1 处定义）。
     这一臂的"绑定"由源码结构断言 `version_check_enabled_is_bound_to_build_hash` 钉住
     （测试二进制永不注入 build hash ⇒ 行为测试结构上观察不到生产臂，见评审 m-1）。
   - 线程回收沿用 m3 的 `StartupCheckGuard`（Drop 即 join），不新增回收机制、不改 `run_tui` 签名。
   - **不下载、不执行、不写任何文件**（有测试断言根目录在检查前后不存在）。
5. **用户文档 `docs/user/README.md` 新增「升级」节** ＋ `DOCS_VERSION` 1 → 2：
   按既有判据（版本标记不同 ⇒ 重写），已装用户下一次 `--init`/启动会拿到新版文档。
   **不改这个常量就永远看不到新节**，所以它必须跟着改。
6. **无网络面新增**（就匿名请求面而言）：新请求打到
   `https://api.github.com/repos/soxbot/soxbot-core/releases/latest`，6 s 超时、64 KB 上限、
   每次启动最多 1 次（与既有技能 sha 检查同量级）。复用 `installer::official_fetch/official_env`，
   未新增传输实现、未新增依赖。
   **该传输点不经 `net.denyDomains` 域名策略**（见「诚实边界」）；
   `SOXBOT_RELEASE_REPO` 走 `owner/name` 形状校验（不合形状回落默认，不把畸形值拼进 URL）。
7. **无可逆面**：`*.proto` 零改动；`config.json` 无新键；`models.json` 无变化；
   磁盘布局无变化（版本检查不写盘）。

## 诚实边界

- **对已装的 0.12.0 无效**：它的二进制里没有这段代码。0.12.0 的存量暴露面只能靠
  Release 正文与 `/releases/latest` 指向 0.12.1 兜底（0.12.0 用户不会收到启动提示）。
- **未在真机做端到端**：「启动时真的推了一行」只在单测层面用注入 fetch 验证过；
  完整 TUI 交互（正式构建 + 真实网络）未实跑。
- **解析判据只认 `X.Y.Z`**：四段版本 / 缺段 / 非数字 ⇒ `None`（不猜）。
  **前导 `v`/`V` 是全部剥掉而非恰剥一个**（如实记录，复评 nit）：
  `trim_start_matches(['v','V'])` ⇒ `parse_version("vv0.12.1") == Some((0, 12, 1))`。
  这是既有取舍（不为此加分支），行为由 `parse_version_cases` 断言钉死；
  本仓 tag 约定是单个 `v` 前缀（AGENTS.md §5），远端 `tag_name` 实测 `v0.12.1`。
  **预发布后缀不是「解析不出」**（如实记录，评审 m-5）：`-` 与 `+` 之后的内容被
  `split(['-', '+'])` 砍掉，所以 `parse_version("0.12.1-rc1") == Some((0, 12, 1))`，
  预发布 tag 会**按正式版参与比较**。当前不产生这种 tag（本仓 tag 约定是 `v{x}.{y}.{z}`，
  AGENTS.md §5；且输入取自 `GET /releases/latest`，该端点默认排除 prerelease）。
- **`Offline` 的实际覆盖范围比「离线」宽**（评审 M-1）：任何非 2xx——包含
  **GitHub 匿名 API 限流 403**——都会折叠为 `Offline` 并静默；且它与启动时的技能 sha 检查
  **共用**同一个域（`api.github.com`）与同一个匿名限额池（60 次/小时/IP，每次启动各 1 次）。
  后果：限流窗口里用户会看到技能检查的一行告警、而版本提示静默，且**无法区分**
  「已是最新」与「被限流」。
- **本通道不经 `net.denyDomains` 域名策略**（评审 M-2）：它复用 `installer::official_fetch`
  → `core::provider::sync::http_get_bytes`（直接发请求），而该策略的唯一执行点是
  `core::tools::net_tools`（只作用于 `fetch`/`web` 工具）。既有技能 sha 检查已是同一形态，
  本批未扩大该面（新增的是同域、6 s、64 KiB 的一次只读 GET），但文档**不得**把它读作
  「在域名策略内」。若要让这两条启动通道纳入域名策略，那是另一个设计决定
  （会同时改变 0.12.1 已有行为），已登记为已知边界。
