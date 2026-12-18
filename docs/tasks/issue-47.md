# Issue #47 — chore(workflow): 明确「自动格式化发生在 `git commit` 之后」的处置纪律（提交后必检 `git status`）

- 类型：chore（**流程/文档 + 1 个负例**）
- 状态：**done**（S8 归档 2026-09-15）
- 分支：`chore/47-autoformat-discipline`（**已合并并删除**；merge commit **`4ccd6dc`**，2026-09-15T14:16:11Z）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/47>
- 设计文档（真源）：**见 Issue 正文**（**v3**：§1 事实 / §2 范围 / §3 AC-1..AC-6 / §4 设计 / §5 测试计划 / §6 任务拆分）
- 版本：`0.1.0-dev`（基线 `1a1c59f`）——纯文档 + 负例；**S3 已裁定：不递增、不打 tag**（随 **Epic #3（M1a）** 批次演进；与 `docs/tasks/issue-43.md:9` 先例一致）
- 评级：**B**
- 评分：**89/100**（S6 `test-acceptor` 口径；项目 `§7` 扣分台账 = **0**（无投机取巧事件））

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

### 5.2 改后（S5 记录；`main` 侧另见 §6.2）

| 项 | 命令 | 结果 |
| --- | --- | --- |
| **双 locale 全量** | `LC_ALL=C bash scripts/negative-tests.sh` | **rc=0** ｜ `passed=120 failed=0 skipped=0`（基线 118 → **+2**，恰为新增 2 用例） |
| 同上 | `bash scripts/negative-tests.sh`（默认 locale） | **rc=0** ｜ `passed=120 failed=0 skipped=0` |
| 语法 | `bash -n scripts/negative-tests.sh` | OK |
| 新代码 locale 合规 | `bash scripts/check-locale-robust.sh` | `passed=5 failed=0 scanned=14 **violations=0**`（全部 `${VAR}` 定界） |
| 标准漂移（AC-4） | `bash scripts/check-standard-drift.sh` | **rc=0**（13/13 与真源一致） |
| 静态 | `shellcheck -S warning scripts/negative-tests.sh` | **新代码 0 告警**；既有 2 条（`:878` SC1090、`:1183` SC2034）**非本次引入**，按纪律只报告不改 |
| 新增判定行 | `grep -E 'TC-F-[45]'` | `[PASS] TC-F-4（AC-5）… porcelain=1` ｜ `[PASS] TC-F-5（AC-6）…（特征串 0 命中；同组串在 workflow.md 均 ≥1 ⇒ 探针非恒真）` |

**非恒真证据（主 Agent 独立复现）**：我自己抽取判定块（**行 1821..1891**，71 行，`bash -n` OK）、自写驱动、**4 场景注入**：

| 场景 | 注入 | 判定 |
| --- | --- | --- |
| 0 | 无（真实文件副本） | **双 PASS**（passed=2 failed=0） |
| 1 | 删 `workflow.md` 的「语义等价」 | **仅 TC-F-4 FAIL**（报文含真实计数 `workflow.md[语义等价=0]`）⇒ 失败**精确指向**该用例 |
| 2 | `AGENTS.global.md` 追加条款正文 | **TC-F-5 FAIL**（`实际命中[提交后必检=1 重排前=1 比对等价=1]`） |
| 3 | 删 `AGENTS.global.md` | **TC-F-5 FAIL**（`存在=no`）⇒ **fail-closed，未假绿** |
| 4 | 恢复 | **双 PASS** |

全程在 `mktemp` 副本内操作 ⇒ **仓库 0 改动**（`git status` 0 行）。

**未启用的门禁（与 Issue §5 声明一致）**：`unit` / `coverage` / `conformance` / `smoke` / `perf` / `e2e`（本 Issue 无生产代码与测试目标变更）。**覆盖率口径**：`testing-gates.md` 的 95% 阈值针对 Rust 单测；本 Issue 的替代证据 = **用例计数 118→120** + 判定行逐条 PASS + 上表注入实验。

## 6. 评审与验收记录

### 6.1 立案与评审链（全在 Issue 评论）

| 轮次 | 执行者 | 结论 | 关键 findings |
| --- | --- | --- | --- |
| **S2** | `issue-reviewer`（glm-5.3） | 需修改（0 blocker / **4 major** / 5 minor / 3 nit） | F1 引用**不存在的 hash**；F2 计数口径未定义且数错；F3 **AC-5 无真实执行点**；F4 「比对等价」无方法 |
| **S2b** | 同上（极窄） | 仍需修改（**1 major**） | F2 未清零：按 v3 口径**全对象库**复跑 = **10 提交 / 8 事件**（我漏 `43fa8d2` 与孪生 `ae0b591`） |
| **S2c** | 同上（极窄） | **可进入 S3** ✅（1 新 minor） | §1.2 节标题残留旧计数（已修） |
| **S3** | 业主 | **照准** | 计数口径 **B**；AC-5 落点 **A**；版本 **不递增** |

### 6.2 S5 / S6 / S7 / S8

| 阶段 | 执行者 | 记录 |
| --- | --- | --- |
| **S5 实现** | 主 Agent（TF-1/TF-2/TF-4）+ `coder`（TF-3） | 提交：`3484c01`（任务文档）/ `09bd43e`（TF-1）/ `c6f0d5b`（TF-2）/ **`5692da0`（TF-3，+87 行，仅 `scripts/negative-tests.sh`，0 删除）**；**先 commit 再 sync** → `sync` 同步 2/13 → `drift` rc=0 → **`git status` 0 行**（本 Issue 新纪律当场应用） |
| **S6 验收** | `test-acceptor`（glm-5.3，非实现者） | **通过 · 评级 B（89/100）**：0 blocker / 0 major / **1 minor（D-1）** / 3 nit（N-1/N-2/N-3）；**无投机取巧**；**两次全量套件级注入**（临时 worktree + 隔离 `PI_AGENT_DIR`）：注入 A（整条条款缺失）→ `rc=1 passed=118 failed=2`（TC-F-4 + TC-F-5，后者为探针自检 fail-closed）；注入 B（正文混入 `AGENTS.global.md`）→ `rc=1 passed=119 failed=1`（**恰 TC-F-5**） |
| **S7 评审** | `pr-reviewer`（glm-5.3，独立于作者） | **APPROVE（干净，合并就绪）**：0 blocker / 0 major / 1 minor（=D-1，已登记、判非 blocker）/ 3 nit（已登记）；**最小必修集 = 无**。首次派发**因超时失败**（主 Agent 预算错误，见 §7 第 8 条），重派后 **≈12 分钟**完成（预算 30 分钟）；**补第三种注入范围**（只删「机械口径」块）⇒ `rc=1 passed=119 **failed=1**` **恰 TC-F-5**、TC-F-4 保持 PASS、**无连带假红** ⇒ 与 S6（`failed=2`）、主 Agent（`failed=1`）构成**三方矩阵**，证明两断言**均非恒真且响应精确**；**PR 描述数字逐条吻合，无夸大/漏报** |
| **S8 归档** | 主 Agent | **合并 `4ccd6dc`**（squash + 删分支）；**#47 已关闭**（14:16:12Z）；post-merge：`negative-tests`(LC_ALL=C) **120/0/0** ｜ `drift` **OK** ｜ `locale-robust` **violations=0**；本文件标记 `done`（评级/评分 **B/89**） |

## 7. 评分台账 / 自请登记（**不掩饰**）

| # | 事实 | 严重性 | 处置 |
| --- | --- | --- | --- |
| 1 | v1 正文引用了**不存在的提交 hash** `ae0b589`（**凭记忆**写成，真身是孪生提交 `ae0b591`） | 证据失实 | ✅ v2 更正为 `ead95f3`；v1 错误在 §1.4 修订记录留痕 |
| 2 | v2 计数仍错（**8 提交 / 7 事件**，只因扫描仅覆盖 `git log --all` 而漏掉**悬空对象**） | 证据不完整 | ✅ v3 改为 `git log --all` ∪ `git fsck --unreachable --no-reflogs` ⇒ **10 提交 / 8 事件** |
| 3 | 我第一次独立复跑**方法有误**（awk 把 `%F %T` 按空格拆分后做字符串比较 ⇒ 上界失效、09-14 条目被排除），得到第三个错误数字 | 方法错误 | ✅ 靠"结果与两方都不一致"发现，改用 epoch 比较重跑确认；已写入 §1.4 |
| 4 | 「5 次复发」这一数值的**可能来源**：`git-conventions.md:194` 已有文本「Issue #6 期间实际发生 5 次」——v1 疑似**把它与本次窗口混记** | 归因线索 | ✅ 如实登记（本 Issue 的窗口计数与之无关） |

| 5 | **我的验证脚本**抽取判定块时边界少一行（`awk` 取到 TC-F-4 的 `fi`，未取 TC-F-5 的）⇒ 一度出现"TC-F-5 未执行"的假象 | 验证方法缺陷 | ✅ 靠 `bash -n` + "应有 2 条判定行"的期望不符发现，改取**第 2 个 `fi`** 后 4 场景全部符合预期 |
| | | | |

| 6 | **S6 报告 artifact 缺陷**：验收官**两次**自称「完整报告已写入产出文件（>240 行）」，而**两次实际产出文件均为 14–16 行摘要（≈2 KB）** ⇒ 自述与 artifact 不符 | 验收产物质量（非交付缺陷） | ✅ 主 Agent **自行复跑其关键断言**后处置：同步 `cmp` 字节比较 ✅ / diff 恰 4 文件 265 新增 0 删除 ✅ / `GATES_ALL`=9 且 `gate.sh` 引 negative=0 ✅ / 身份唯一·无 CI·版本未递增 ✅ / **全量注入 (a) 实测 `failed=1`**（与它的 `failed=2` 系**注入范围不同**，非矛盾）✅ |
| 7 | 我复跑的注入 (a) 得 `failed=1`，与 S6 报的 `failed=2` 不一致 | 口径差异（注入范围） | ✅ 已在 §9.5 按**两种范围分别给数**并说明机制；S6 报告**未交代其注入范围**，属其报告粒度不足（并入第 6 条） |
| | | | |

| 8 | **S7 首次派发的预算错误（主 Agent）**：我给 `pr-reviewer` 派了 **4–5 条长时子命令**（2 次全量套件各 ~3.5 分钟 + 它自造注入再一次全量 + drift/locale）却**按默认 30 分钟**上限派发 ⇒ **子进程超时失败（1800000ms）**，**无结论产出**。**违反的恰是本仓 `workflow.md` 自己写的条款**：「长时子命令计入预算——任务若含多次长时子命令，必须在派发时按总墙钟估算并给出每步上限」。它还**留下临时 worktree `/private/tmp/wt47rev`**（超时致清理中断） | 派发错误（流程） | ✅ 清理残留 worktree（`worktree remove --force` + `prune`）并核对**仓库 tracked 文件零改动**；**重派 S7b**：显式逐条墙钟预算（全量 1 次 ≤5 分钟 / drift+locale ≤2 分钟 / 注入 1 次 ≤10 分钟 / 分析 ≤12 分钟）+「**第 20 分钟停止启动新命令、第 30 分钟必须落盘**」纪律 + `timeoutMs` 提到 **40 分钟** + 要求它清理自有产物 ⇒ 12 分钟完成 |
| 9 | S7 报告自称「本报告 ≥100 行实测」，实际产出文件 **64 行** | 自报数字小出入（报告实质完整） | ✅ 如实登记；报告含 Findings 表 / 原始证据 / 逐条 AC / 结论，**不影响其结论**（对比 S6 artifact 仅 14–16 行，本次已属完整） |
| | | | |

**根因（一句话）**：**证据靠记忆而非重跑**——恰是本 Issue 所要防的"静默偏差"的同一病理。

## 8. 变更日志

| 日期 | 变更 | 依据 |
| --- | --- | --- |
| 2026-09-15 | 建立本文件（S4：AC/依赖图/任务表/AC↔TC 映射/基线/评审链/自请登记）；分支 `chore/47-autoformat-discipline` | Issue #47 v3 + S3 照准 |
| 2026-09-15 | **S5 完成**：TF-1（`09bd43e`）TF-2（`c6f0d5b`）TF-3（`5692da0`，+87 行仅 `negative-tests.sh`）；`sync` 2/13 → `drift` rc=0；双 locale `negative-tests` **120/0/0**；主 Agent 独立复现 4 场景注入（非恒真） | Issue #47 §5/§6 计划 |
| 2026-09-15 | **S6 通过（B/89）**：D-1/N-1/N-2/N-3 处置（N-1 按注入范围双口径订正）；登记 S6 报告 artifact 缺陷（两次自称 >240 行、实际 14–16 行）；PR #52 建立 | S6 报告（Issue 评论） |
| 2026-09-15 | **S7 首次派发超时失败**（主 Agent 预算错误，见 §7 第 8 条）→ 清理残留 worktree → **重派 S7b：APPROVE（干净）**，最小必修集 = 无 | S7b 报告（Issue 评论） |
| 2026-09-15 | **S8 归档**：PR #52 squash 为 **`4ccd6dc`**；**#47 关闭**；post-merge 门禁全绿；本文件标记 `done` | S8 Checklist 完成 |

## 9. 已知限制与暴露的问题（如实登记）

1. **AC-5 的保护强度有限**：`scripts/negative-tests.sh` **不在** `gate.sh` 的 `GATES_ALL`（9 项）内，故断言只在**手工运行与 S6 验收**时生效；**强化方案（并入 `check-standard-drift.sh` 前置断言 / 新增 gate 项）须另立 Issue**（后者会改 `EXPECTED_GATE_COUNT`）。
2. **长期证据可复现性弱**：窗口内 10 个提交中**仅 `ffe8ce7` 在 `main` 上**，其余位于已删分支或**仅存悬空对象**；⇒ 长期证据应以 **PR 页面**为准（本条本身也是本 Issue 主题的实例）。
3. **仓库卫生（本 Issue 之外，已暴露）**：本地 4 个已合并分支未删（`chore/14-standard-mechanism`、`chore/4-workspace-skeleton`、`chore/8-standard-sync`、`fix/17-post-merge-remediation`）；远端仍留 `fix/17-post-merge-remediation`（按 `git-conventions.md §2` 合并后应删）。
4. **实现者分工**：TF-1/TF-2/TF-4 由主 Agent 执行（子代理被禁止改 `docs/agents/**`），故本 Issue 的**主体实现不经 `coder`**；TF-3 为 `coder` 唯一任务。
5. **注入证据的强度边界（TF-3 报告 R-3）**：coder 的注入实验是「**判定代码级**」（抽取判定块 + 篡改输入），**不是**「全量套件级」（篡改仓库 → 全量转红）。主 Agent 已独立复现同一方法（见 §5.2）。若 S6 验收要求更强证据，配方为：临时 worktree 内 ① 拷入本提交的脚本 ② 篡改 `workflow.md` 并提交 ③ 用 `PI_AGENT_DIR=<临时全局目录> sync-standard.sh` 使 drift 不连带假红 ④ 跑全量 ⇒ 结果**取决于注入范围**（两方各自实测）：
   - **(a) 只删非探针关键词**（如「语义等价」）⇒ **`rc=1`、`passed=119 failed=1`（仅 `TC-F-4`）** —— **主 Agent 实测**；
   - **(b) 删去整条条款**（连带删掉 TC-F-5 探针的 4 个特征串）⇒ **`rc=1`、`passed=118 failed=2`（`TC-F-4` **+** `TC-F-5`）** —— **S6 验收官实测**；其中 `TC-F-5` 变红是**探针鉴别力自检 fail-closed 的设计后果**（若条款被整条删除而 TC-F-5 仍绿，反倒说明探针恒真）。
   - 成本 ≈ 3.5 分钟/次。⚠️ **篡改时不得留 `*.bak`**：套件的**干净树前置**会直接 `exit 2`（主 Agent 首跑即被此拦下，属该前置有效性的旁证）。
6. **AC-6 的覆盖面残余（TF-3 报告 R-4）**：Issue §3 AC-6 的判据文字还提到「**也不得把正文复制进 `AGENTS.md` 索引**」，而 Issue §5 给 TC-F-5 的落点只有 `AGENTS.global.md` ⇒ **仓库根 `AGENTS.md` 未被机械断言覆盖**（现状实测 `提交后必检`=0 / `比对等价`=0 / `提交后自动格式化的处置`=0，故当前无实际违反）。coder **未擅自扩面**，如实登记；是否补断言由后续 Issue 决定。
7. **TF-3 的运行环境**：`coder` 继承默认模型 ⇒ 本次运行在**新切换的 `jingyuan`（openai-completions）**路径上（业主未要求钉模型；如实登记，避免与"模型实验"混合判断）。

## 10. 排除项（Out of scope）

- 修改 pi-lens 的自动格式化行为本身；
- 新增 CI（**R1 禁止**）；
- **修改既有条款**（本 Issue 只做**新增与引用**）；
- `check-standard-drift.sh` 的前置关键词断言、`gate.sh` 新增门禁项（见 §9.1，另立 Issue）。
