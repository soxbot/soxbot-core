# Release Note — 0.12.2（升级渠道纠正 + 启动版本提示）

> **状态：发布门通过、评审可放行（2026-12-23）** —— 发布门 round 2 `passed=5 failed=0 not_implemented=0 manual=1`（797.9 s，于 `76fcec4`）；
> 独立评审 round 2 复评 **A− 91/100，可放行**（0 blocker / 0 major / 0 minor，2 nit 备注）。
> 独立评审（MANUAL 步）的结论**以 [`docs/tasks/release-0.12.2-review.md`](release-0.12.2-review.md)（round 1）与
> [`docs/tasks/release-0.12.2-review-round2.md`](release-0.12.2-review-round2.md)（round 2）为准**（由评审方产出，实现者不预填）。

- 版本：`0.12.2`
- 用户友好版：`0-12-2`
- Tag：`v0.12.2`
- 分支：`release/0.12.2`
- 触发条件：`release/*` 分支 + 业主明示（选项 C：把本批作为 `z` 段发布）
- 日期：2026-12-23

## 1. 批次范围

```console
git log --oneline v0.12.1..HEAD
```

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `d41e460` | **本批唯一功能改动**：`update --self` 指向真实升级渠道（§见下）；新增 `runtime::version_check`；TUI 启动后台版本检查；`docs/user/README.md` 增「升级」节 + `DOCS_VERSION` 1→2；ADR-069 |
| 2 | `f97f967` | 测试补齐：`version_check` 的 disabled 臂、poll 臂、解析失败臂 |
| 3 | `224761d` | 0.12.0 / 0.12.1 的 GitHub Release 与资产台账（文档记账，上一轮工作） |
| 4 | `9297449` | 0.12.1 合并回 `main`（收口动作，上一轮） |
| 5 | `fb79b9a` / `b58ab68` / `f1196c5` | **并行品牌线**（logo 几何生成器 + 规范 + 站点接入）：不属于本批，见下方「范围必须分开读」 |

**范围统计**（按统计时点：写本 Note 时 `af738e7`）：
`git diff --stat v0.12.1..HEAD` = **26 文件 / +1292 −9**。
其中 **15 个**（13 个 `docs/design/brand/**` + `scripts/gen-brand-assets.mjs` +
`scripts/gen-brand-png.mjs`）属于**并行品牌线**——它们不在 `v0.12.1` tag 的树上
（实测 `git ls-tree -r --name-only v0.12.1 | grep -c design/brand` = **0**），
所以会随本版一并出现在 diff 里。剔除后其余为 **11 文件 / +713 −9**。

> 上两个数字随 HEAD 变动（评审期新增了本 Note、ADR-070、评审报告）。**评审时**
> （HEAD `413323e`）实测为 **30 文件 / +1509 −16**，剔除品牌线后 **15 文件 / +930 −16**。
> 范围归属判断不依赖这两个数字，依据是「品牌线只增 `docs/design/brand/**`、
> `scripts/gen-brand-*.mjs`、`docs/design/README.md`，不触碰 `crates/**`」。

> **范围必须分开读**：本批**只对 `d41e460` + `f97f967` 负责**。品牌线由另一条工作线
> （`feat/brand-logo`）合入 `main`，只增 `docs/design/brand/**`、`scripts/gen-brand-*.mjs`
> 与 `docs/design/README.md`，不触碰任何 `crates/**` 生产代码、不进二进制。
> 就**构建产物**而言，`v0.12.1` 与 `v0.12.2` 的差异就是这两笔提交（ADR-070 已登记该区分）。

**用户可见变化**（相对 v0.12.1）：

- `soxbot update --self` 第二行不再说「属包管理器职责：brew upgrade soxbot /
  cargo install soxbot-cli」——实测那两个渠道**都不存在**（crates.io 404、`
  formulae.brew.sh` 404、两个 GitHub 仓库 404）；改为指向唯一真实渠道
  `curl -fsSL https://sox.bot/install.sh | sh`（实测 HTTP 200，与仓库
  `web/install/install.sh` 逐字节相同，解析 `/releases/latest` 并做 SHA-256 校验）。
  「零下载、零执行」边界原样保留。
- TUI 启动时后台查一次新发布：**只有远端确实更新时才在会话开头推一行**
  （含上面那条升级命令）；已最新或离线**静默**。只读，不下载、不执行、不写盘。
  仅正式构建启用（`SOXBOT_BUILD_HASH` 已注入）；开发/测试构建不查，以免 93 个
  `run_tui` 测试调用点每个都等一次 6 s 超时。
- `~/.soxbot/docs/README.md` 增「升级」节，`DOCS_VERSION` 1→2
  （不递增则已装用户永远拿不到新节）。

**为什么不是「版本号硬编码比较」**（设计上的关键取舍）：原提案的字面形态是
「已安装版本 < 0.12.1 就提示升级」。把 `MIN_SAFE_VERSION` 写成常量再与
`CARGO_PKG_VERSION` 比较，在任何真实发布的二进制里**恒为假**（能运行这段代码的版本
必然更高）——一段永不触发的死代码，写进去等于伪造门禁（R3）。故改做两件真的事：
修文案 + 独立通道查 `/releases/latest`。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-23 | `bash scripts/gate.sh all`（于 `f97f967`） | `passed=11 failed=0 not_implemented=0` |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.12.2
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.12.2 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

**round 1**（2026-12-23，于 `af738e7`，耗时 **928.9 s**，峰值 RSS 17.1 MiB）：
`passed=5 failed=0 not_implemented=0 manual=1`。
MANUAL 步派独立 reviewer：**0 blocker / 2 major / 5 minor / 4 nit，B 84/100，判「需修改」**
⇒ 整改（`76fcec4`）后重跑。

**round 2**（2026-12-23，于 `76fcec4`，耗时 **797.9 s**，峰值 RSS 17.7 MiB）：

```text
RELEASE GATE SUMMARY  version=0.12.2 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

round-1 整改内容（`76fcec4`）：

- **M-1**：`Offline` 的实际覆盖不止断网——任何非 2xx（含 GitHub 匿名 API 限流 403）都折叠为
  `Offline` 并静默，且与技能 sha 检查**共用**同一域与同一匿名限额池（60 次/小时/IP）；
  已在 `version_check.rs` 模块文档 / `Offline` 变体注释 / ADR-069 / ADR-070 / Release Note /
  `cli-surface.md` 六处如实写明（并说明后果：限流窗口里用户无法区分「已是最新」与「被限流」）。
- **M-2**：删除「`api.github.com` 已在既有域名策略内」的**错述**——该传输点
  （`installer::official_fetch` → `core::provider::sync::http_get_bytes`）**不经**
  `net.denyDomains`（该策略只作用于 `fetch`/`web` 工具）；既有技能 sha 检查已如此，本批未扩大该面。
- **m-1**：新增源码结构断言 `version_check_enabled_is_bound_to_build_hash`（把
  `version_check_is_enabled()` 绑在 `has_build_hash()` 上、且 `run_tui` 真调用它）；
  **已实测非恒真**（把函数体改成 `false` 即红）。并在 `version_check_is_disabled_in_test_binary`
  注明「这条在测试二进制里必然为真，不覆盖生产臂」。
- **m-3**：`release_repo` 加 `owner/name` 形状校验（不合形状 ⇒ 回落默认，不把畸形值拼进 URL），
  新增 `release_repo_shape_validation`（12 例畸形输入）。
- **m-4**：统计数字补「统计时点」，并记入评审时 HEAD 实测值（30 文件 / +1509 −16；
  剔除品牌线 15 文件 / +930 −16）。
- **m-5**：改正错误陈述——`-rc1` 后缀**不会**「解析不出」（`split(['-','+'])` 砍掉后缀 ⇒
  `parse_version("0.12.1-rc1") == Some((0,12,1))`，按正式版比较）；已写入 ADR-069/070 与
  Release Note，并加断言锁定该行为。
- **m-2**：把 `version_check_is_enabled()` 注释里「测试动机」标注为**实现取舍**而非能力边界，
  并给出实测数字（93 调用点 / 1 定义）。
- **n-1**：删除 `parse_version_cases` 里重复的两行断言。

各步原文摘要：

- **1 PREFLIGHT**：工作区干净；触发条件 = 分支 `release/0.12.2`；Release Note 存在。
- **2 GATE-ALL**：`GATE SUMMARY  passed=11 failed=0 not_implemented=0`（rc=0）。
  逐项 `unit` / `coverage` / `conformance` / `smoke` / `perf` / `e2e` / `ci-check` /
  `standard` / `locale-robust` / `mapping` / `i18n` 全 PASS。
- **3 CONTRACT**：`CONTRACT COMPAT SUMMARY  passed=3 failed=0 warned=0` ——
  L2 由 ADR-070 + ADR-069 满足；L3 无 `.proto` 改动；L4 conformance 回放 rc=0（C-1~C-6）。
- **4 NEGATIVE**：`NEGATIVE TESTS SUMMARY  passed=92 failed=0 skipped=0`；
  `NOT-APPLICABLE count=4`（判据真源为内部流程文档，不随开源仓库分发 ⇒ 不计 passed/failed）。
- **5 MANUAL**：见 §4。

**`not_implemented` 处置**（必填，二选一）：

- [x] 本批**无** `not_implemented`；

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立只读子代理（round 1），独立于实现者 |
| 评审范围 | `v0.12.1..HEAD` diff（安全 / 资源 / 架构偏离） |
| 结论 | **round 1**：需修改，B 84/100（0 blocker / 2 major / 5 minor / 4 nit）<br>**round 2（复评）**：**可放行**，A− 91/100（0 blocker / 0 major / 0 minor 未决，2 nit 备注） |
| 产出文件 | `docs/tasks/release-0.12.2-review.md`（round 1）<br>`docs/tasks/release-0.12.2-review-round2.md`（round 2） |
| 未决 finding | **无**。round-1 的 2 major（M-1/M-2）与 5 minor（m-1..m-5）+ n-1 全部有效闭合（复评逐条核对，**无一条用「删字」方式闭合**——都是把事实说出来）；复评 0 blocker / 0 major / 0 minor，仅 2 nit 备注 |

## 5. 评分与评级

- 评级：**A−**（以 round-2 复评为准：可放行）
- 得分：**91** / 100（round 2）
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-12-23 | round 1 | M-1 `Offline` 实际覆盖含 GitHub 限流 403（文档只写「离线静默」） | −6 | 评审 round 1 |
| 2026-12-23 | round 1 | M-2 文档称域名策略生效，实际该传输点不经 `net.denyDomains` | −5 | 评审 round 1 |
| 2026-12-23 | round 1 | m-1 生产启用臂无测试覆盖（结构上观察不到） | −2 | 评审 round 1 |
| 2026-12-23 | round 1 | m-2 动机措辞（性能当设计理由）、m-3 repo 坐标无形状校验、m-4 统计数字过时、m-5 `-rc1` 行为与文档不符 | −2 | 评审 round 1 |
| 2026-12-23 | round 1 | n-1..n-4 nit | −1 | 评审 round 1 |
| 2026-12-23 | round 2 | 2 nit 备注（Release Note 统计时点标注、`parse_version` 多 `v` 前缀宽容） | −9 | 评审 round 2 |

> round-1 扣分后 84；整改关闭 2 major + 5 minor + 1 nit 后，round 2 复评回到 **A− 91/100**。
> 复评指出：整改「没有一条是用删字方式闭合的——M-1/M-2 都把事实说了出来而不是藏起来」，
> 且「未引入新的失实」。

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① 新增一次匿名只读请求（`api.github.com/.../releases/latest`，6 s 超时、64 KiB 上限、每次启动最多 1 次、零写盘）。缓解：超时/失败一律落到 `Offline` ⇒ 静默；无重试；与既有技能 sha 检查同域同量级。② 版本号解析只认 `X.Y.Z` 三段（四段/缺段/非数字 ⇒ 不提示）；**预发布后缀按正式版比较**（`parse_version("0.12.1-rc1") == Some((0,12,1))`）——需在发 rc tag 时注意。当前远端 `tag_name` 为 `v0.12.1`，符合格式。③ `Offline` 覆盖不止断网：含 GitHub 匿名 API 限流 403；且与技能 sha 检查**共用** 60 次/小时/IP 限额池（每次启动各 1 次）⇒ 限流窗口里版本提示静默且不可观测。④ 本通道**不经** `net.denyDomains` 域名策略（既有技能 sha 检查已如此）。 |
| 早期信号 | 启动时多出一行提示但远端未更新 ⇒ 检查 `parse_version`/`is_newer` 判据；启动变慢 6 s ⇒ 版本检查没落到后台线程。 |
| 回滚方案 | `git revert` `d41e460`（连带 `f97f967`）即回到 0.12.1 行为；无盘上格式变化、无迁移，回滚无残留。 |

**诚实边界（如实记录）**：

1. **对已装 0.12.0 / 0.12.1 的用户无效**：它们的二进制里没有这段代码。启动提示只对
   0.12.2 及以后生效。0.12.0 的存量用户仍靠 Release 正文与 `/releases/latest` 指向 0.12.1 兜底。
2. **正式构建 + 真实网络的 TUI 端到端未实跑**：「启动时真的推一行」只在单测层面用注入
   fetch 验证。今天跑正式构建会得到 `UpToDate` 静默（远端 latest 即 0.12.1），
   该路径本身无可观测输出，故未作为验收证据。
3. **未新增依赖**：复用既有 `installer` 的 fetch/env 注入，传输面与技能 sha 检查同域同点
   （`installer::official_fetch` → `core::provider::sync::http_get_bytes`）。
   **该传输点不经 `net.denyDomains` 域名策略**（策略只作用于 `fetch`/`web` 工具；
   既有技能 sha 检查已是同一形态，本批未扩大该面）。
4. **`Offline` 覆盖的不止断网**：非 2xx（含 GitHub 匿名 API 限流 403）/超时/坏体全部折叠为
   `Offline` 并静默，且与技能 sha 检查**共用**匿名限额池（60 次/小时/IP）——
   用户无法区分「已是最新」与「被限流」。
5. **`SOXBOT_RELEASE_REPO` 走形状校验**：必须形如 `owner/name`（`[A-Za-z0-9_.-]+`），
   不合形状 ⇒ 回落默认坐标（不把畸形值拼进 URL）。

## 7. 发布动作清单

- [x] 发布门 `failed=0`（round 2，`passed=5 failed=0 not_implemented=0 manual=1`）
- [x] 独立评审完成且无未决 finding（round-1 的 2 major + 5 minor + 1 nit 全部闭合；round-2 复评可放行）
- [x] `not_implemented` 已由业主明示接受（或本批无）—— **本批无**
- [x] 版本号已按规则递增并提交（0.12.1 → 0.12.2，`z` 段）
- [x] tag 已创建并推送（`v0.12.2` annotated → `6b74fad`，`git ls-remote` 命中 `fe9d2d83`）
- [x] 分支已删除（`release/0.12.2` was `6b74fad`；`git branch -a` 仅 `main` + `origin/main`；`git worktree list` 仅主工作树）
- [x] GitHub Release 已创建（`v0.12.2`，5 个资产，已设为 latest；见 §8）

## 8. 分发产物台账（GitHub Release `v0.12.2`）

构建基线：tag `v0.12.2`（annotated → `6b74fad`）；四目标各自从该 tag 的临时 worktree 独立构建
（`/tmp/soxbot-rel-0122`，detached HEAD `6b74fad`）。`SOXBOT_BUILD_HASH=6b74fad` 注入，
产物版本形态 `soxbot 0.12.2-6b74fad`（完整版 `x.y.z-{hash}`，符合 §5）。

| 平台 | 架构 | 资产 | 构建方式 | 大小 | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| macOS | arm64 | `soxbot-aarch64-apple-darwin.tar.gz` | 本机 `cargo build --release` | 7,106,206 | `2171f560d4a86faa5c2f6b5f43245ce42df86369ea91decc38fadc13914a8223` |
| macOS | x86_64 | `soxbot-x86_64-apple-darwin.tar.gz` | 本机交叉 `cargo build --release --target` | 7,466,438 | `890ab3a86bd56b8bb17b43382c823ca55fa5dbbe5c26219516cebcd5bd8d5b0b` |
| Linux | x86_64 | `soxbot-x86_64-linux.tar.gz` | `cargo zigbuild --target x86_64-unknown-linux-gnu.2.17` | 6,924,725 | `1bb20f2d27101d9c447b026110c943b684767b907652f1189c568688dbf83ed0` |
| Linux | aarch64 | `soxbot-aarch64-linux.tar.gz` | `cargo zigbuild --target aarch64-unknown-linux-gnu.2.17` | 6,456,626 | `13c0465ba95d966e9c33783dcfc45bfed7b29db530312c8ed71dc5c52aeee84f` |

校验文件 `SHA256SUMS.txt`（388 字节，每行 `<sha256>  <asset>`；自身 digest `ee7eadeff58d5bf06af3e09812fb4cc0cfb5d2d888bbe50cd5e04afc899baf9d`）随 Release 上传。
**设为 latest**：`gh api repos/soxbot/soxbot-core/releases/latest` → `v0.12.2`（实测）。

**验收证据（实跑，非声明）**：

1. **版本形态**：本机 `aarch64-apple-darwin` 产物实跑 `./soxbot --version` → `soxbot 0.12.2-6b74fad`。
2. **归档形态**：`tar -tzf` 四个资产**均只有一个条目 `soxbot`**。
3. **二进制形态**：`file` 实测 —— x86_64 Mach-O、x86_64 ELF（pie）、aarch64 ELF（pie）。
4. **glibc 上限**：`objdump -T` 实测两 Linux 目标最高 `GLIBC_2.17`，与平台矩阵「≥ 2.17」一致。
5. **线上端到端**：按 `web/install/install.sh` 逻辑实跑 —— 从 `/releases/latest` 解析下载基址 →
   取 `SHA256SUMS.txt` → 取资产 → 比对 SHA-256 → 解包 → 冒烟。结果 `CHECKSUM OK` +
   `soxbot 0.12.2-6b74fad`。
6. **平台大小与 digest 一致**：`gh release view v0.12.2 --json assets` 的 5 项 size 与 digest
   逐一与上表及 `SHA256SUMS.txt` 相符。

**未覆盖（如实记录）**：本机 Rosetta 不可用且无容器，故 `x86_64-apple-darwin` 与两个 Linux 目标
**只做了构建与二进制形态核验**（`file` / `objdump`），未在对应架构实跑（与 v0.12.1 / v0.11.1
既有口径一致）。**TUI 启动版本检查的正式构建 + 真实网络端到端未实跑**：今天远端 latest 即
`v0.12.2`，正式构建会得到 `UpToDate` 静默，该路径无可观测输出；「启动时推一行」仍只在单测层面
用注入 fetch 验证（见 §6 诚实边界）。
