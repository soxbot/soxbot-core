# ADR-070：0.12.2 发布批次的契约兼容说明

- 状态：Accepted（2026-12-23）
- 关联：`docs/tasks/release-0.12.2.md`、ADR-069（本批功能面的契约说明）、ADR-068 / ADR-066（同判例先例）

## 背景

0.12.2 是 `z` 段版本：相对 `v0.12.1` tag 的**用户可见变化**只有一件事——
升级渠道从「写错的包管理器命令」改为真实可用的安装器，并新增启动时的版本提示。
其余变化是并行的**品牌素材线**与两版的 GitHub Release 记账（见下「批次范围必须分开读」）。

## 批次范围必须分开读（如实记录）

`git log --oneline v0.12.1..HEAD` 含三类提交，来源不同：

| 类别 | 提交 | 是否本批功能面 |
| --- | --- | --- |
| 升级渠道 + 启动版本检查 | `d41e460`、`f97f967` | **是**（本批唯一功能改动） |
| 0.12.0 / 0.12.1 GitHub Release 与资产台账 | `224761d` | 否，文档记账（上一轮） |
| 0.12.1 合并回 `main` | `9297449` | 否，收口动作 |
| 品牌素材（logo / 生成器 / 规范） | `fb79b9a`、`b58ab68`、`f1196c5` | 否，**并行的品牌线**（另一条工作线合入 `main`） |

品牌线提交不在 `v0.12.1` tag 的树上（实测 `git ls-tree -r --name-only v0.12.1 | grep -c design/brand` = 0），
所以它们会随 0.12.2 一并出现在**分发包之外**的 diff 里。**本批不把它们读作自己的改动**。

**范围统计（按统计时点，评审 m-4 已纠正过时数字）**：

| 时点 | `git diff --stat v0.12.1..<tree>` 全量 | 剔除品牌线（16 文件 / +580 −0：13 个 `docs/design/brand/**` + 2 个 `scripts/gen-brand-*.mjs` + `docs/design/README.md`） |
| --- | --- | --- |
| `f97f967`（本批功能面最后一笔） | **26 文件 / +1292 −9** | **10 文件 / +712 −9** |
| `af738e7`（写本 Note 时） | 30 文件 / +1485 −16 | 14 文件 / +905 −16 |
| 评审时 HEAD（`413323e`） | **30 文件 / +1509 −16** | **14 文件 / +929 −16** |

差异来自评审/整改期新增的文档（本 ADR、Release Note 本身、评审报告）。数字随 HEAD 变动，
**不是**范围归属判断；归属判断依据是「品牌线只增 `docs/design/brand/**` 与
`scripts/gen-brand-*.mjs` 与 `docs/design/README.md`，不触碰任何 `crates/**`」。

说明：品牌线只增 `docs/design/brand/**`、`scripts/gen-brand-*.mjs` 与
`docs/design/README.md`，不触碰任何 `crates/**` 生产代码，也不进二进制（无 `include_str!`）。
因此对**构建产物**而言，`v0.12.1` 与 `v0.12.2` 的差异就是 `d41e460` + `f97f967`。

## 契约面清单

1. **版本号**：`workspace.package.version` 0.12.1 → 0.12.2；`Cargo.lock` 六个 workspace 成员同步。
   递增段位 = `z`：缺陷修复 + 命令文案纠正，对外能力集合不变（无新资源面、无新协议）。
2. **新增公开模块 `soxbot_runtime::version_check`**（`crates/runtime/src/lib.rs` 加 `pub mod`）：
   详见 **ADR-069**。要点：纯函数 + 三态原语（`VersionCheck::{UpToDate, Update, Offline}`），
   只增不改，既有模块签名零变化；消费方仅本 workspace 的 `cli`，本仓 crate 不对外发布。
3. **新增 1 个 i18n 键 `RtInstVersionCheckHint`**（zh/en/ja 齐全，编译器强制）。
4. **改写既有 i18n 键 `UpdateSelfManager`**（键名与占位符个数均不变，仅换文案）：
   旧文案承诺 `brew upgrade soxbot` / `cargo install soxbot-cli`，实测两者都不存在
   （crates.io 404、formulae.brew.sh 404、对应 GitHub 仓库 404）；新文案指向唯一真实渠道
   `curl -fsSL https://sox.bot/install.sh | sh`。
   **这是去掉假承诺**，不是新增承诺 —— 判据：`install.sh` 实测 HTTP 200 且与仓库
   `web/install/install.sh` 逐字节相同，它解析 `/releases/latest` 并做 SHA-256 校验。
5. **`update --self` 输出形态变化**（用户可见）：第二行由包管理器命令改为安装器命令；
   第三行「零下载、零执行」不变（边界未被削弱）。
6. **新增一次匿名只读网络请求**：`GET https://api.github.com/repos/soxbot/soxbot-core/releases/latest`
   （6 s 超时、64 KiB 上限、零写盘、每次启动最多 1 次）。复用既有 `installer` 的 fetch/env 注入，
   **未新增依赖、未新增传输实现**。传输面与既有技能 sha 检查**同域同点**
   （`installer::official_fetch` → `core::provider::sync::http_get_bytes`）；该传输点
   **不经** `net.denyDomains` 域名策略（该策略只作用于 `fetch`/`web` 工具）——既有技能 sha
   检查已是同一形态，本批未扩大该面（新增的只是同域、6 s、64 KiB 一次只读 GET）。
7. **用户文档**：`docs/user/README.md` 增「升级」节，`DOCS_VERSION` 1 → 2（否则已装用户永远拿不到新版文档）。
   文档仍是 `include_str!` 进二进制（离线可读、随版本同步）。
8. **无可逆面变化**：`*.proto` 改动数为 0；`config.json` 无新键、无改名；`models.json` 无变化；
   磁盘布局无变化（版本检查不写盘，有测试断言）。

## 诚实边界

- **对已装 0.12.0 / 0.12.1 的用户无效**：它们的二进制里没有这段代码。启动版本提示只对
  0.12.2 及以后的版本生效。0.12.0 的存量用户仍依赖 Release 正文与 `/releases/latest`
  指向 0.12.1 兜底。
- **正式构建 + 真实网络的 TUI 端到端未实跑**：「启动时真的推了一行」只在单测层面用
  注入 fetch 验证。今天跑正式构建会得到 `UpToDate` 静默（远端 latest 即 0.12.1），
  这条路径本身没有可观测输出，故未作为验收证据。
- **版本号解析只认 `X.Y.Z` 三段**：四段 / 缺段 / 非数字 ⇒ `None`（不猜）。
  **预发布后缀不是「解析不出」**（评审 m-5）：`-`/`+` 之后被 `split(['-','+'])` 砍掉，
  所以 `parse_version("0.12.1-rc1") == Some((0, 12, 1))`，预发布 tag 按**正式版**参与比较。
  当前不产生这种 tag（tag 约定 `v{x}.{y}.{z}`，且输入取自 `GET /releases/latest`，该端点
  默认排除 prerelease）。
- **`Offline` 覆盖的不止断网**（评审 M-1）：任何非 2xx（含 **GitHub 匿名限额 403**）都折叠为
  `Offline` 并静默，且与技能 sha 检查**共用**同一个域与同一个匿名限额池
  （60 次/小时/IP，每次启动各 1 次）⇒ 限流窗口里用户无法区分「已是最新」与「被限流」。
- **启动两条通道都不经 `net.denyDomains` 域名策略**（评审 M-2；既有技能检查已如此，非本批新增面）。

## 兼容性结论

- **无破坏性变更**：公开面只增（一个新模块）+ 既有文案纠正；盘上与协议层零变化。
- L1 满足；L2 = 本 ADR + ADR-069。

## 验证

- 全量门禁 `gate.sh all`：`passed=11 failed=0 not_implemented=0`（于 `f97f967`）
- 契约兼容：`check-contract-compat.sh` rc=0（L2 由本 ADR + ADR-069 满足）
- 新增生产区域覆盖 92.49%（下限 90）；整体区域覆盖 94.03%（下限 94）
- 新增测试：`version_check` 7 条（含三态、env 覆盖、fetch 参数、零写盘）+
  `tui_session` 侧 poll/disabled/解析失败臂
