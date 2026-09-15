# Issue #54 — chore(repo): 清理已合并的残留分支 + 离线分支卫生检查

- 类型：chore（**仓库卫生 + 脚本 + 文档 + 负例**）
- 状态：**in progress**（S4 完成：本文件建立 + 基线采集）
- 分支：`chore/54-branch-hygiene`（基于 `main` = **`a67da32`**）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/54>
- 设计文档（真源）：**见 Issue 正文**（**v3**：§1 事实 / §2 范围 / §3 AC-1..AC-6 / §4 设计 / §5 测试计划 / §6 任务拆分 / §7 风险）
- 版本：`0.1.0-dev`（基线 `a67da32`）——纯仓库卫生 + 脚本 + 文档；**S3 已裁定：不递增、不打版本 tag**（归档 tag 属**仓库卫生**用途，非版本 tag）
- 评级：**待 S6**
- 评分：**待 S6**

> **本地真相源（R5）**：本文件与 Issue #54 正文必须一致（正文现为 **v3**）。

## 1. 目标与 AC 摘要

把 `git-conventions.md §2` 早已存在但**从未被核验**的「合并后删除分支」规则，变成**可核验的执行点**：清理残留分支、清掉会误导判断的**过期 remote-tracking 引用**（#47 的 S2 曾据此误判"这些 hash 只在远端特性分支"）、并为不可复现的历史提交 hash 留**归档 tag**。

| AC | 判据摘要 |
| --- | --- |
| **AC-1** | 本地与远端**均只剩 `main`**；前 3 个分支用**权威判据**证明已合并（`gh pr view <N>` = MERGED **且** `git merge-base --is-ancestor <mergeCommit> main`）；`fix/17` 用**取代证据链**（PR #18/#41）证明 + **`archive/fix-17-post-merge-remediation` tag 存在**兜底 |
| **AC-2** | `scripts/check-branch-hygiene.sh` → **rc=0**；**只查本地、不联网**（**不得**出现 `ls-remote`/`fetch`/`gh`）；非 main 分支非空时输出 `[WARN]`；**如实声明判据边界**（squash 合并后 `git branch --merged main` **不可靠**，实测仅输出 `main` ⇒ 只报存在性、**拒绝伪造"是否已合并"判据**）；**如实声明不在 `GATES_ALL`（9 项）内** ⇒ 手工/S8 收口 |
| **AC-3** | `docs/agents/workflow.md` 的 **`## 5. 阶段交付物清单（DoD）`** 的 **S8 行**（实测 `:273`）含「**合并后删除分支**」与「**本地 `git branch` 无残留**」（关键词：`删除分支`、`git branch`） |
| **AC-4** | `bash scripts/check-standard-drift.sh` → **rc=0**（`workflow.md` 在映射表**第 4 行** ⇒ 必须 `sync`） |
| **AC-5** | `scripts/negative-tests.sh` 新增负例：① AC-3 关键词断言；② **临时 git 仓库构造"存在非 main 分支" ⇒ 脚本确实输出 `[WARN]`**（非恒真）；③ **全量回归** `120/0/0` → **`121/0/0`**（`passed` 增量 = 新增用例数，`failed=0 skipped=0`） |
| **AC-6** | 删除**之前**：4 个分支的 HEAD hash（`e522c61`/`f93cd50`/`4264383`/`bd03f9f`）**已记入本 Issue 评论**；`fix/17` 的归档 tag **已创建**（并可回滚） |

### 1.1 事实基线（**逐条实测**，2026-09-15，`main` = `a67da32`）

| 分支 | HEAD | 对应 PR | PR 状态 | `mergeCommit` 在 `main`？ |
| --- | --- | --- | --- | --- |
| `chore/14-standard-mechanism` | `e522c61` | **#16** | MERGED | ✅ `e698479` |
| `chore/4-workspace-skeleton` | `f93cd50` | **#5** | MERGED | ✅ `0178dbd` |
| `chore/8-standard-sync` | `4264383` | **#11**（**不是 #8**；`#8` 是 Issue 号） | MERGED | ✅ `b1b01ae` |
| **`fix/17-post-merge-remediation`** | `bd03f9f` | **#21** | **CLOSED、`mergeCommit=null`（从未合并）** | ❌（`main..fix/17` = **10 个提交**） |

**该未合并分支的处置依据**：其 tip 中的「子代理条目预算」规则已随 **PR #41**（merge `012223d`）进入主线、`issue-17` 留痕已随 **PR #18**（merge `9cd4304`）进入主线；但关于 `legacy-20260912` 迁移的**复核结论是否定性的**（`docs/tasks/issue-14.md:85-89`：目录不存在、指纹不可复核 ⇒ 不作为事实登记）⇒ **删除安全性由归档 tag 兜底**，**不依赖**"内容已被取代"的强度。

**过期 remote-tracking 引用（本 Issue 要清的真实靶子）**：`origin/chore/47-autoformat-discipline` —— 远端分支已删，本地引用仍在（`git branch -r` 实测）。

## 2. 依赖图

```mermaid
flowchart LR
    TB1["TB-1 记录 hash → 打 tag → 删分支 → prune（AC-1/AC-6）"] --> TB2["TB-2 check-branch-hygiene.sh（AC-2）"]
    TB2 --> TB3["TB-3 workflow.md S8 行 + sync（AC-3/AC-4）"]
    TB3 --> TB4["TB-4 negative-tests.sh 负例（AC-5）"]
```

> **依赖理由**：① TB-2 的脚本要在**已清理干净**的仓库上验证「干净态 rc=0」（否则首跑就 WARN，无法区分）；② TB-4 的负例**断言 TB-3 写入的关键词**且**驱动 TB-2 的脚本**（临时仓库场景），必须等两者落地；③ TB-1 的删除动作必须在 `chore/54-branch-hygiene` 提交之后执行（本分支自身不能被删）。

## 3. 任务清单

| Task | 内容 | 依赖 | **实现者** | 验收 |
| --- | --- | --- | --- | --- |
| **TB-1** | 记录 4 个 HEAD hash 到 Issue → 打 `archive/fix-17-post-merge-remediation` tag → 删本地 4 分支 → 删远端 `fix/17` → `git remote prune origin` | — | **主 Agent**（远端写操作，**子代理禁做**） | `test-acceptor` |
| **TB-2** | 新增 `scripts/check-branch-hygiene.sh`（离线 warn-only + 判据边界声明 + `GATES_ALL` 声明） | TB-1 | `coder` | `pr-reviewer` |
| **TB-3** | `docs/agents/workflow.md` 的 S8 行（`:273`）增两项 + `sync-standard.sh` | TB-2 | **主 Agent**（`.pi/agents/coder.md` 第 6 条禁子代理改 `docs/agents/**`） | `pr-reviewer` |
| **TB-4** | `scripts/negative-tests.sh` 新增负例（**范围以 AC-5 为准**：AC-3 关键词断言 + 临时仓库 WARN 场景 + 计数增量；**不含** TC-B-1 的 PR/tag 判据——那属 S8 手工核对） | TB-3 | `coder` | `test-acceptor` |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | 测试用例 | 任务 | 类型 | 期望 |
| --- | --- | --- | --- | --- |
| AC-1 / AC-6 | TC-B-1 | TB-1 | 事实 + 手工核对 | 本地/远端只剩 `main`；4 个 hash 已记入 Issue；tag 存在 |
| AC-2 | TC-B-2 | TB-2 | 脚本 | 干净态 **rc=0**；临时仓库造分支 ⇒ **输出 `[WARN]`**（非恒真）；脚本内 `ls-remote`/`fetch`/`gh` **0 命中** |
| AC-3 / AC-4 | TC-B-3 | TB-3 | 文档断言 + 门禁 | S8 行内 `删除分支`/`git branch` 命中；`drift` rc=0 |
| AC-5 | TC-B-4 | TB-4 | 机械断言 + 回归 | 关键词命中；**删条款则转红**（非恒真）；`120 → 121`、`failed=0 skipped=0` |

## 5. 门禁执行记录

### 5.1 基线（S4 采集，**改前**）

| 项 | 命令 | 结果 |
| --- | --- | --- |
| 标准漂移 | `bash scripts/check-standard-drift.sh` | **rc=0**（`OK`，13 个文件与真源一致） |
| 负例套件 | `LC_ALL=C bash scripts/run-with-timeout.sh 600 bash scripts/negative-tests.sh`（**干净树**，`b0`=分支建立时） | **rc=0** ｜ **`passed=120 failed=0 skipped=0`** ｜ 墙钟 **208s** |
| **AC-3 关键词现状** | `awk '/^## 5\. 阶段交付物清单/,/^## 6\./' docs/agents/workflow.md \| grep -c …` | `删除分支`=**0**、`git branch`=**0**（须由 TB-3 供给 ⇒ 断言非恒真） |
| 锚点定位（写死供实现） | `grep -n` | `## 5. 阶段交付物清单（DoD）` = **`:262`**；**S8 行 = `:273`**（现值「合并提交 + 版本号 + 关闭 Issue」）；`## 6.` = `:275` |
| 残留分支现状 | `git branch` / `git branch -r` / `git tag` | 本地 **4 个残留 + 1 本工作分支**；远端 **1 个残留 + 1 个过期引用**（`origin/chore/47-autoformat-discipline`）；**`tags = 0`** |
| 待删分支 HEAD | `git rev-parse --short` | `e522c61` / `f93cd50` / `4264383` / `bd03f9f` |

### 5.2 改后（S5 记录；`main` 侧另见 §6.2）

| 项 | 命令 | 结果 |
| --- | --- | --- |
| ⏳ 待 S5 回填 | — | — |

## 6. 评审与验收记录

### 6.1 立案与评审链（全在 Issue 评论）

| 轮次 | 执行者 | 结论 | 关键 findings |
| --- | --- | --- | --- |
| **S2** | `issue-reviewer`（glm-5.3） | 需修改（**1 blocker** / 3 major / 3 minor / 1 nit） | **F1（blocker）**：`fix/17-post-merge-remediation` **从未合并**（其 PR 是 **#21 CLOSED**，而原文称"其 PR 均 MERGED"）；F2 PR 编号错（`#8`→**#11**）；F3 AC-2 要求离线但设计图用 `git ls-remote`；F4 「内容已入主线」判据不可执行（`git apply --check --reverse` 对 4 分支**全 rc=1**）；F5 数字错（`6`→**7 提交 / 5 事件**）；F6 HEAD hash 未记录；F7 warn-only 会误报 S5 特性分支 |
| **中途裁定 1** | 业主（经 `subagent_supervisor` 请示）→ 主 Agent 定案 | **方案 B** | `fix/17` **先打归档 tag 再删**；**实际动作留到 S8 且须 S3 批准**（本仓 `tags = 0`） |
| **中途裁定 2** | 同上 | **方案 A** | 新脚本**纯手工/S8 运行** + **如实声明不在 `GATES_ALL`**（与 #47 AC-5 同款） |
| **S2b** | 同上（极窄） | **可进入 S3** ✅（1 minor / 2 nit） | `gh pr view 5/11/16` = MERGED 且 mergeCommit **均为 main 祖先**；`pr view 21` = **CLOSED/mc=null**；`merge-base --is-ancestor bd03f9f main` = **NO**；无 ref 提交 **7 个 / 5 事件**；4 个 HEAD 与 v2 一致；`--merged` 仅 `main`、`apply --check --reverse` 全 rc=1、`branch -r` 含过期引用 —— **逐条复跑属实** |
| **v3** | 主 Agent | minor/nit **已修净** | 取代证据强度改如实（否定性复核）；AC-3/TC-B-3 锚点精确到 **S8 行**；TB-4 范围收窄 |
| **S3** | 业主 | **照准（2026-09-15）** | 归档 tag + 删分支批准；**版本不递增** |

### 6.2 S5 / S6 / S7 / S8

| 阶段 | 执行者 | 记录 |
| --- | --- | --- |
| **S5 实现** | — | ⏳ 待执行 |
| **S6 验收** | — | ⏳ 待执行 |
| **S7 评审** | — | ⏳ 待执行 |
| **S8 归档** | — | ⏳ 待执行 |

## 7. 评分台账 / 自请登记（**不掩饰**）

| # | 事实 | 严重性 | 处置 |
| --- | --- | --- | --- |
| 1 | v1 正文称「`fix/17-post-merge-remediation` 的 PR **#17 已合并**、残留分支**其 PR 均 MERGED**」——**实为 PR #21 CLOSED、从未合并**（`merge-base --is-ancestor bd03f9f main` = NO，`main..fix/17` = 10 提交） | **证据失实（blocker）** | ✅ S2 抓出 → v2 更正 + 改为**方案 B**（归档 tag 兜底）；v1 措辞在 Issue 修订记录留痕 |
| 2 | v1 把 `chore/8-standard-sync` 的合并 PR 写成 **#8**（实为 **#11**；`#8` 是 Issue 号） | 证据失实（major） | ✅ v3 更正 |
| 3 | v1 的"内容已入主线"判据（**逐 hunk 比对**）**实测不可执行**（`apply --check --reverse` 对 4 分支全 rc=1） | 方法错误（major） | ✅ v2 改为**权威判据**（PR 记录 + `is-ancestor`） |
| 4 | v1 称 #47 的 10 个 style 提交中「6 个无任何 ref」——**两个口径都对不上**（实际 **7 提交 / 5 事件**） | 计数错误（minor） | ✅ v3 更正，并预判删除后 **9/10** |

## 8. 变更日志

| 日期 | 变更 | 依据 |
| --- | --- | --- |
| 2026-09-15 | 建立本文件（S4：AC/事实基线/依赖图/任务表/AC↔TC 映射/基线/评审链/自请登记）；分支 `chore/54-branch-hygiene`（`main` = `a67da32`）；基线采集完成（`drift` OK、`negative 120/0/0`、S8 行 `:273`） | Issue #54 v3 + S3 照准 |

## 9. 已知限制与暴露的问题（如实登记）

1. **AC-2 的保护强度有限**：`check-branch-hygiene.sh` **不在** `gate.sh` 的 `GATES_ALL`（9 项）内（**S3 裁定 A**）⇒ 只在**手工/S8 收口**时生效，**非提交期自动拦截**；强化（并入 `GATES_ALL`）会改 `EXPECTED_GATE_COUNT`，须另立 Issue。
2. **`git branch --merged main` 在 squash-merge 下不可用**：实测输出**仅 `main`**，而 #5/#11/#16 三支均已合并 ⇒ 本 Issue **明确拒绝**把该命令当作"是否已合并"的判据（宁可只做 warn-only 存在性检查）。
3. **TB-1 含不可逆动作**：删除远端 `fix/17` 后，其 10 个未合并提交在远端不再可达（**归档 tag 须同时推送到远端**才能真正兜底——这是本 Issue 执行时必须显式做的一步，已记入 §5.2/S8 报告）。
4. **绕过 `negative-tests.sh` 的清理不可检出**：若有人直接 `git branch -D` 而不跑脚本，本 Issue 无拦截能力（同 §9.1 的边界）。
5. **实现者分工**：TB-1/TB-3 由主 Agent 执行（远端写操作 + `docs/agents/**` 禁改），`coder` 只做 TB-2/TB-4。

## 10. 排除项（Out of scope）

- 改变 squash-merge 策略；
- 新增 CI（**R1 禁止**）；
- 清理**别的项目**的分支；
- 删除 `main` / `origin/main`；
- 把 `check-branch-hygiene.sh` 并入 `gate.sh` 的 `GATES_ALL`（见 §9.1，另立 Issue）。
