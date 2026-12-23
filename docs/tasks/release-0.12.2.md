# Release Note — 0.12.2（升级渠道纠正 + 启动版本提示）

> **状态：发布门进行中** —— 本文件为发布门（B 轨）唯一文档产出。
> 独立评审（MANUAL 步）的结论**以 `docs/tasks/release-0.12.2-review.md` 为准**（由评审方产出，实现者不预填）。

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

**范围统计**：`git diff --stat v0.12.1..HEAD` = **26 文件 / +1292 −9**。
其中 **15 个**（13 个 `docs/design/brand/**` + `scripts/gen-brand-assets.mjs` +
`scripts/gen-brand-png.mjs`）属于**并行品牌线**——它们不在 `v0.12.1` tag 的树上
（实测 `git ls-tree -r --name-only v0.12.1 | grep -c design/brand` = **0**），
所以会随本版一并出现在 diff 里。剔除后其余为 **11 文件 / +713 −9**。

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

（待填 —— 发布门当前执行中）

## 4. 独立评审（MANUAL 步）

（待填 —— 见 `docs/tasks/release-0.12.2-review.md`）

## 5. 评分与评级

（待填）

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① 新增一次匿名只读请求（`api.github.com/.../releases/latest`，6 s 超时、64 KiB 上限、每次启动最多 1 次、零写盘）。缓解：超时/失败一律落到 `Offline` ⇒ 静默；无重试；与既有技能 sha 检查同域同量级。② 版本号解析只认 `X.Y.Z`：四段版本或 `-rc1` 后缀会被判「解析不出」⇒ 保守不提示（宁可漏报不误报）。当前远端 `tag_name` 为 `v0.12.1`，符合格式。 |
| 早期信号 | 启动时多出一行提示但远端未更新 ⇒ 检查 `parse_version`/`is_newer` 判据；启动变慢 6 s ⇒ 版本检查没落到后台线程。 |
| 回滚方案 | `git revert` `d41e460`（连带 `f97f967`）即回到 0.12.1 行为；无盘上格式变化、无迁移，回滚无残留。 |

**诚实边界（如实记录）**：

1. **对已装 0.12.0 / 0.12.1 的用户无效**：它们的二进制里没有这段代码。启动提示只对
   0.12.2 及以后生效。0.12.0 的存量用户仍靠 Release 正文与 `/releases/latest` 指向 0.12.1 兜底。
2. **正式构建 + 真实网络的 TUI 端到端未实跑**：「启动时真的推一行」只在单测层面用注入
   fetch 验证。今天跑正式构建会得到 `UpToDate` 静默（远端 latest 即 0.12.1），
   该路径本身无可观测输出，故未作为验收证据。
3. **未新增依赖**：复用既有 `installer` 的 fetch/env 注入，域名 `api.github.com` 已在
   既有域名策略内。

## 7. 发布动作清单

- [ ] 发布门 `failed=0`
- [ ] 独立评审完成且无未决 finding
- [ ] `not_implemented` 已由业主明示接受（或本批无）
- [x] 版本号已按规则递增并提交（0.12.1 → 0.12.2，`z` 段）
- [ ] tag 已创建并推送
- [ ] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
- [ ] GitHub Release 已创建（含 4 平台资产 + `SHA256SUMS.txt`，设为 latest）
