# Issue #47 — chore(workflow): 明确「自动格式化发生在 `git commit` 之后」的处置纪律（提交后必检 `git status`）

- 类型：chore（**流程/文档 + 1 个负例**）
- 状态：in_progress（S4 起）
- 分支：`chore/47-autoformat-discipline`（自 `main` = `1a1c59f`）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/47>
- 设计文档（真源）：**见 Issue 正文**（**v3**：§1 事实 / §2 范围 / §3 AC-1..AC-6 / §4 设计 / §5 测试计划 / §6 任务拆分）
- 版本：`0.1.0-dev`（基线 `1a1c59f`）——纯文档 + 负例；**S3 已裁定：不递增、不打 tag**（随 **Epic #3（M1a）** 批次演进；与 `docs/tasks/issue-43.md:9` 先例一致）
- 评级：-（待 S6）
- 评分：-（待 S6）

> **本地真相源（R5）**：本文件与 Issue #47 正文必须一致（正文现为 **v3**）。

## 1. 目标与 AC 摘要

把「**pi-lens 自动重排/自动修正发生在 `git commit` 之后**」这一已反复出现的静默偏差，**钉成一条可机械执行的纪律**。

| AC | 判据摘要 |
| --- | --- |
| **AC-1** | 改后 `docs/agents/workflow.md` 含该条款**四要素**：① 触发条件（提交后发生）② 必做动作（比对等价，方法见 AC-1.1）③ 落库方式（**引用** `git-conventions.md §7`）④ **口诀「提交后必检 `git status`」** |
| **AC-1.1** | 等价比对的**机械口径**：脚本类 = **借用** `testing-gates.md §8` 的判定行提取规则（比较对象改为**重排前/后**，逐行 `diff` 为空，容忍已登记噪声）；文档类 = `git diff -w` 0 行差异或仅 lint 规则号对应改动 |
| **AC-2** | 条款含 **`scripts/standard-map.txt` 左列（真源）** 涉及时的回退：提交后**必须重新 `sync-standard.sh`** + 复检 `drift`；次序 = **先 commit 再 sync**（sync 对脏真源 fail-closed） |
| **AC-3** | `docs/agents/git-conventions.md` 含「**提交后 `git status --porcelain` 应为空**；非空即视为漏提交的变更」 |
| **AC-4** | `bash scripts/check-standard-drift.sh` → **rc=0**（两文件均在映射面内 ⇒ 必须 `sync`） |
| **AC-5** | `scripts/negative-tests.sh` 新增负例（关键词计数断言）防静默删除；**保护范围如实声明**（该脚本**不在** `gate.sh` 的 `GATES_ALL` 内 ⇒ 手工/S6 生效，**非提交期自动拦截**） |
| **AC-6** | 条款正文**不得**进 `docs/agents/AGENTS.global.md`（**该文件是仓库真源**；生成物是 `~/.pi/agent/AGENTS.md`），也不得复制进 `AGENTS.md` 索引（R6） |

## 2. 依赖图

```mermaid
flowchart LR
    TF1["TF-1 workflow.md 条款（AC-1/1.1/2）"] --> TF2["TF-2 git-conventions.md 自检口径（AC-3）"]
    TF2 --> TF3["TF-3 negative-tests.sh 负例（AC-5）"]
    TF3 --> TF4["TF-4 sync + drift 复检（AC-4）"]
```

> **依赖理由**：TF-3 的负例**断言的是 TF-1/TF-2 写入的关键词**，故必须在两处文档落地**之后**才能写断言（否则断言指向不存在的文本）。

## 3. 任务清单

| Task | 内容 | 依赖 | **实现者** | 产出 |
| --- | --- | --- | --- | --- |
| **TF-1** | `docs/agents/workflow.md` 新增**独立小标题**条款（四要素 + AC-1.1 机械口径 + AC-2 sync 回退） | — | **主 Agent**（`.pi/agents/coder.md` 第 6 条禁止子代理改 `docs/agents/**`） | 文档 |
| **TF-2** | `docs/agents/git-conventions.md` 新增「提交后工作区应为空」自检口径（引用 §7 与 workflow.md） | TF-1 | **主 Agent** | 文档 |
| **TF-3** | `scripts/negative-tests.sh` 新增负例（TC-F-4：关键词计数断言） | TF-2 | `coder` | 断言 + 证据 |
| **TF-4** | `sync-standard.sh` + `check-standard-drift.sh` 复检（映射面同步） | TF-3 | **主 Agent** | 证据 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | 测试用例 | 任务 | 类型 | 期望 |
| --- | --- | --- | --- | --- |
| AC-1 / AC-2 | TC-F-1 | TF-1 | 文档断言 | 关键词全命中（`提交后` / `git status` / `语义等价` / `sync-standard.sh` / `drift`） |
| AC-3 | TC-F-2 | TF-2 | 文档断言 | `git status --porcelain` 命中 |
| AC-4 | TC-F-3 | TF-4 | 门禁 | `check-standard-drift.sh` rc=0 |
| AC-5 | TC-F-4 | TF-3 | 机械断言 | 命中；**删除条款则转红**（非恒真） |
| AC-6 | TC-F-5 | TF-1 | 反向断言 | `docs/agents/AGENTS.global.md` 内该条款正文 **0 命中** |

## 5. 门禁执行记录

### 5.1 基线（S4 采集，**改前**）

| 项 | 命令 | 结果 |
| --- | --- | --- |
| 标准漂移 | `bash scripts/check-standard-drift.sh` | **rc=0**（OK，13 个文件与真源一致） |
| 负例套件 | `LC_ALL=C bash scripts/negative-tests.sh` | **`passed=118 failed=0 skipped=0`** |
| workflow.md 关键词 | `grep -c` 逐个 | `提交后`=**0**、`git status`=**0**、`语义等价`=**0**、`sync-standard.sh`=**0**、`drift`=**0** |
| git-conventions.md | `grep -c` | `porcelain`=**0**；`自动格式化`=**1**（既有 §7 条款，AC-3 须**引用**而非复制） |

### 5.2 改后（S5 / S6 回填）

（待填）

## 6. 评审与验收记录

### 6.1 立案与评审链（全在 Issue 评论）

| 轮次 | 执行者 | 结论 | 关键 findings |
| --- | --- | --- | --- |
| **S2** | `issue-reviewer`（glm-5.3） | 需修改（0 blocker / **4 major** / 5 minor / 3 nit） | F1 引用**不存在的 hash**；F2 计数口径未定义且数错；F3 **AC-5 无真实执行点**；F4 「比对等价」无方法 |
| **S2b** | 同上（极窄） | 仍需修改（**1 major**） | F2 未清零：按 v3 口径**全对象库**复跑 = **10 提交 / 8 事件**（我漏 `43fa8d2` 与孪生 `ae0b591`） |
| **S2c** | 同上（极窄） | **可进入 S3** ✅（1 新 minor） | §1.2 节标题残留旧计数（已修） |
| **S3** | 业主 | **照准** | 计数口径 **B**；AC-5 落点 **A**；版本 **不递增** |

### 6.2 S6 验收 / S7 评审 / S8 归档

（待填）

## 7. 评分台账 / 自请登记（**不掩饰**）

| # | 事实 | 严重性 | 处置 |
| --- | --- | --- | --- |
| 1 | v1 正文引用了**不存在的提交 hash** `ae0b589`（**凭记忆**写成，真身是孪生提交 `ae0b591`） | 证据失实 | ✅ v2 更正为 `ead95f3`；v1 错误在 §1.4 修订记录留痕 |
| 2 | v2 计数仍错（**8 提交 / 7 事件**，只因扫描仅覆盖 `git log --all` 而漏掉**悬空对象**） | 证据不完整 | ✅ v3 改为 `git log --all` ∪ `git fsck --unreachable --no-reflogs` ⇒ **10 提交 / 8 事件** |
| 3 | 我第一次独立复跑**方法有误**（awk 把 `%F %T` 按空格拆分后做字符串比较 ⇒ 上界失效、09-14 条目被排除），得到第三个错误数字 | 方法错误 | ✅ 靠"结果与两方都不一致"发现，改用 epoch 比较重跑确认；已写入 §1.4 |
| 4 | 「5 次复发」这一数值的**可能来源**：`git-conventions.md:194` 已有文本「Issue #6 期间实际发生 5 次」——v1 疑似**把它与本次窗口混记** | 归因线索 | ✅ 如实登记（本 Issue 的窗口计数与之无关） |

**根因（一句话）**：**证据靠记忆而非重跑**——恰是本 Issue 所要防的"静默偏差"的同一病理。

## 8. 变更日志

| 日期 | 变更 | 依据 |
| --- | --- | --- |
| 2026-09-15 | 建立本文件（S4：AC/依赖图/任务表/AC↔TC 映射/基线/评审链/自请登记）；分支 `chore/47-autoformat-discipline` | Issue #47 v3 + S3 照准 |
| | | |

## 9. 已知限制与暴露的问题（如实登记）

1. **AC-5 的保护强度有限**：`scripts/negative-tests.sh` **不在** `gate.sh` 的 `GATES_ALL`（9 项）内，故断言只在**手工运行与 S6 验收**时生效；**强化方案（并入 `check-standard-drift.sh` 前置断言 / 新增 gate 项）须另立 Issue**（后者会改 `EXPECTED_GATE_COUNT`）。
2. **长期证据可复现性弱**：窗口内 10 个提交中**仅 `ffe8ce7` 在 `main` 上**，其余位于已删分支或**仅存悬空对象**；⇒ 长期证据应以 **PR 页面**为准（本条本身也是本 Issue 主题的实例）。
3. **仓库卫生（本 Issue 之外，已暴露）**：本地 4 个已合并分支未删（`chore/14-standard-mechanism`、`chore/4-workspace-skeleton`、`chore/8-standard-sync`、`fix/17-post-merge-remediation`）；远端仍留 `fix/17-post-merge-remediation`（按 `git-conventions.md §2` 合并后应删）。
4. **实现者分工**：TF-1/TF-2/TF-4 由主 Agent 执行（子代理被禁止改 `docs/agents/**`），故本 Issue 的**主体实现不经 `coder`**；TF-3 为 `coder` 唯一任务。
5. **TF-3 的运行环境**：`coder` 继承默认模型 ⇒ 本次运行在**新切换的 `jingyuan`（openai-completions）**路径上（业主未要求钉模型；如实登记，避免与"模型实验"混合判断）。

## 10. 排除项（Out of scope）

- 修改 pi-lens 的自动格式化行为本身；
- 新增 CI（**R1 禁止**）；
- **修改既有条款**（本 Issue 只做**新增与引用**）；
- `check-standard-drift.sh` 的前置关键词断言、`gate.sh` 新增门禁项（见 §9.1，另立 Issue）。
