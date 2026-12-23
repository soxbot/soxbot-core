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
所以它们会随 0.12.2 一并出现在**分发包之外**的 diff 里。**本批不把它们读作自己的改动**：
`git diff --stat v0.12.1..HEAD` 的 26 文件 / +1292 中，13 个 `docs/design/brand/**` 文件与两个生成脚本
（`scripts/gen-brand-*.mjs`，合计 15 个）属于那条线；剔除后其余为
11 文件 / +713−9。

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
   **未新增依赖、未新增传输实现**。域名 `api.github.com` 已在既有域名策略内（技能 sha 检查同域）。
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
- **版本号解析只认 `X.Y.Z`**：四段版本或预发布后缀（`-rc1`）会被判为「解析不出」⇒
  保守返回「不提示」（宁可漏报，不误报）。实测当前远端 `tag_name` 为 `v0.12.1`，符合格式。

## 兼容性结论

- **无破坏性变更**：公开面只增（一个新模块）+ 既有文案纠正；盘上与协议层零变化。
- L1 满足；L2 = 本 ADR + ADR-069。

## 验证

- 全量门禁 `gate.sh all`：`passed=11 failed=0 not_implemented=0`（于 `f97f967`）
- 契约兼容：`check-contract-compat.sh` rc=0（L2 由本 ADR + ADR-069 满足）
- 新增生产区域覆盖 92.49%（下限 90）；整体区域覆盖 94.03%（下限 94）
- 新增测试：`version_check` 7 条（含三态、env 覆盖、fetch 参数、零写盘）+
  `tui_session` 侧 poll/disabled/解析失败臂
