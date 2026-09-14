# Issue #32 — chore(design): 分期术语收口（ADR-012 补 M1a/M1b/M1c、ADR-014 与 cli-surface 改标期次）

- 类型：chore（design；**无生产代码**）
- 状态：in_progress
- 分支：`chore/32-phasing-terms`
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/32>
- 设计文档（真源）：`docs/design/decisions/adr-012-phasing-and-verification-gates.md`（主）、`adr-014-concurrency-model.md`、`docs/design/product/cli-surface.md`
- 版本：`0.1.0-dev`（基线 `012223d`）——**本 Issue 为 chore，不单独递增 `z`**（`git-conventions §5.2`：`z` 对应 Feature / Bug）；版本随 **Epic #3（M1a）发布批次**演进，S8 复核
- 评级：-（A/B/C/D）
- 评分：100/100

> **本地真相源（R5）**：本文件与 Issue #32 正文必须一致；正文改动须同步回写此处，反之亦然。

## 1. 目标与 AC 摘要

**目标**：把「某能力属哪一期」变成**全仓可机械判定**——`M1a / M1b / M1c` 三标签为唯一口径，`M1` 退化为**汇总行**（= M1a ∪ M1b ∪ M1c），「第一期」一词从分期面退役；`cli-surface` 的 §5/§6/§7 三张表各带**独立「期次」列**并逐条赋值；由一个可复跑的判定脚本 + 负例守住。

| AC | 描述（摘要） | 状态 |
| ---- | ------ | ------ |
| AC-1 | `adr-012` 里程碑表：`M1` 行**恰 1 条**、`M1a`/`M1b`/`M1c` 行**各恰 1 条**；`M1` 行文本含 `M1a`（汇总语义） | todo |
| AC-2 | `adr-012` 的 M1a/M1b/M1c 三行**出口条件非空**且非占位（`-`/`—`/`TBD`/`待定`/`待补`） | todo |
| AC-3 | `adr-012` 中 `^- SP2` 行锚命中数 = **0**（悬空 SP2 引用已改指 **Issue #2**） | todo |
| AC-4 | 「关联」处含 `adr-014`（`M1` 与 `adr-014` 双向可达） | todo |
| AC-5 | `adr-014` 改后值：无「第一期」字面；`M1a` 出现 ≥2 次；三键行含 `M1a`；`per_run_max_agents` 行含 `M4` | todo |
| AC-5b | `cli-surface` §10 表头 + `/share` 三处 + §11.1 决议行**改后文案**：`第一期` 计数 = **0** | todo |
| AC-6 | `cli-surface` §5：存在**独立「期次」列**；期次 ∈ 枚举且无空值；命令集**完备**（集合相等）；裸 `M1` 纪律（仅汇总语义行可含 `M1`） | todo |
| AC-6b | `cli-surface` §7：列头含独立「**期次**」列；逐行取值；**四期次命令集并 = §7 表内命令全集**（集合相等） | todo |
| AC-6c | `cli-surface` §6：列头含独立「**期次**」列；**键规范写死**（取反引号内**首个空格前的 token**；短长双名取长名；裸 `--` 不计入全集）；每参数**恰好**属一期；并集 = §6 参数全集 | todo |
| AC-6d | `cli-surface` §6：**4 个超清单参数**（`--role`/`--skill`/`--no-skills`/`--no-mcp`）期次**均 = `M1c`**；且 §6 节区内命中逐字串 **`与 Epic #3 §2.3 字面的差异`**（**显式登记差异，防静默取一侧**） | todo |
| AC-7 | `cli-surface` §7：登记 `/view-prompt`；`M7` 从「来源」列移出（来源列只留来源语义） | todo |
| AC-8 | `cli-surface` §9 行：期次 = `M1c` **同格**（非裸 `M1`） | todo |
| AC-9 | `adr-012` 的 **M1a 行出口条件**至少含 `SP1`、`SP5`、`覆盖率`、`冒烟` 四关键字 | todo |
| AC-10 | **负例可触发**（防恒真三向对照）：破坏 → 非零；未破坏 → 零 | todo |
| AC-11 | `bash scripts/check-standard-drift.sh` 退出码 = **0**（本 Issue 不触碰映射面，无需 `sync`） | todo |

> 完整逐字判据（含 TC 期望值与负例清单）见 **Issue #32 正文 §3 / §5**——本表只做摘要与状态追踪。

## 2. 依赖图

```mermaid
flowchart LR
    P42["PR #42 合并<br/>（外部前置：negative-tests.sh 共写约束）"] -. 解除阻塞 .-> TX5
    TX1["TX-1 adr-012<br/>三行登记 + M1 汇总"] --> TX4
    TX2["TX-2 adr-014<br/>按值表改标"] --> TX4
    TX3["TX-3 cli-surface<br/>§5/§6/§7 期次列"] --> TX4
    TX4["TX-4 check-phasing-consistency.sh<br/>（critical）"] --> TX5
    TX4 --> TX6
    TX1 --> TX6
    TX2 --> TX6
    TX3 --> TX6
    TX5["TX-5 negative-tests.sh<br/>8 条负例"]
    TX6["TX-6 交叉核对<br/>+ 回写本文件"]
```

**并行度**（`task-tracking.md §3`）：

1. **TX-1 / TX-2 / TX-3 可并行**（分属三个文件，**同目录不做并行写者**，互不重叠）。
2. `scripts/` 是**同一目录** → **TX-4 与 TX-5 必须串行**（TX-4 先固化判据，TX-5 再加负例）。
3. **关键路径** = `TX-1/2/3 → TX-4 → TX-5`；**`TX-4` 标 `critical: true`**。
4. `TX-5` 另有**外部前置**：`scripts/negative-tests.sh` 被 **#35（PR #42）/ #39** 共写 → **必须等 PR #42 合并后再动**。

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
| ------ | ------ | ------ | ------ | -------- | ----------- | ------ | ------ |
| **TX-1** | `adr-012`：里程碑表补 M1a/M1b/M1c 三行 + 出口条件；`M1` **改汇总行**；`:5` 关联补 `adr-014`；`:76` 悬空 SP2 **改指 Issue #2**；修订记录**追加 v5**（只增不改） | - | todo | `coder` | `chore/32-phasing-terms` | 改后 `adr-012` | **critical: true**（关键路径入口）；逐字文案见 Issue §2.3 值表 (a) |
| **TX-2** | `adr-014`：全文「第一期」按**值表**改标；`concurrency.*` 三键标注期次；`per_run_max_agents` → `M4` | TX-1（仅口径依赖，**可并行**） | todo | `coder` | 同上 | 改后 `adr-014` | 逐字文案见值表 (a) |
| **TX-3** | `cli-surface`：§5 期次列按值表改标；**§6 新增独立「期次」列并逐参数赋值**（「权限与审批」组内混行须**拆行或格内注明**）；**§7 新增独立「期次」列**（「来源」列只留来源语义，`M7` 移出）+ 登记 `/view-prompt`；§9 行期次 = `M1c`；§10 表头与键；§11.1；**`/share` 三处**；**§6 写入差异登记注（含逐字串 `与 Epic #3 §2.3 字面的差异`）** | TX-1/TX-2（口径） | todo | `coder` | 同上 | 改后 `cli-surface.md` | 逐字文案见值表 (b)(c)(d)；**AC-6d② 的 grep 对象即本文件 §6** |
| **TX-4** | `scripts/check-phasing-consistency.sh`（**新建**）：AC-1..AC-9 / AC-11（**含 AC-5b/6b/6c/6d**）机械判定 + **逐条打印实际取值**；`fail-closed`；**纯本地、不调用 `gh`** | TX-1, TX-2, TX-3 | todo | `coder` | 同上 | 判定脚本 | **critical: true**；与 TX-5 **同目录 → 串行** |
| **TX-5** | `scripts/negative-tests.sh` 增 **`TC-X-1/2/7/8/9/10/11/12`**（8 条；与 Issue §5 逐条一致） | TX-4 + **PR #42 合并** | **blocked** | `coder` | 同上 | 负例用例 | **外部前置**：与 #35/#39 共写 → 见 §「已知限制」 |
| **TX-6** | 交叉核对：M1a 出口条件 ⊇ Epic #3 §9 门槛；`M1` 引用无悬空；`adr-014` ↔ `cli-surface` 口径一致；**AC-6d 的「Issue 正文侧」人工核对** | TX-1, TX-2, TX-3 | todo | `issue-reviewer` | 同上 | 核对记录（**回写本文件**） | 见 Issue §6 TX-6 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
| ---- | ---- | ---------- | ---------- | ------ | ------ |
| AC-1 | TC-X-3 | 判定脚本 | TX-1 / TX-4 | todo | |
| AC-2 | TC-X-3、TC-X-11（负例） | 判定脚本 | TX-1 / TX-4 / TX-5 | todo | |
| AC-3 | TC-X-3 | 判定脚本 | TX-1 / TX-4 | todo | |
| AC-4 | TC-X-3 | 判定脚本 | TX-1 / TX-4 | todo | |
| AC-5 | TC-X-4、TC-X-9（负例） | 判定脚本 | TX-2 / TX-4 / TX-5 | todo | |
| AC-5b | TC-X-4、TC-X-9（负例） | 判定脚本 | TX-3 / TX-4 / TX-5 | todo | |
| AC-6 | TC-X-4、TC-X-8（防自指） | 判定脚本 | TX-3 / TX-4 / TX-5 | todo | |
| AC-6b | TC-X-4、TC-X-10（负例） | 判定脚本 | TX-3 / TX-4 / TX-5 | todo | |
| AC-6c | TC-X-4 | 判定脚本 | TX-3 / TX-4 | todo | |
| AC-6d | **TC-X-4、TC-X-12（负例·防静默取一侧）** | 判定脚本 | TX-3 / TX-4 / TX-5 | todo | |
| AC-7 | TC-X-4、TC-X-8（防自指） | 判定脚本 | TX-3 / TX-4 / TX-5 | todo | |
| AC-8 | TC-X-4 | 判定脚本 | TX-3 / TX-4 | todo | |
| AC-9 | TC-X-5 | 判定脚本 | TX-1 / TX-4 | todo | |
| AC-10 | **TC-X-1 / TC-X-2 / TC-X-7**（三向对照：破坏→非零、未破坏→零） | 负例（防恒真） | TX-4 / TX-5 | todo | |
| AC-11 | TC-X-6 | drift 门禁 | TX-4 | todo | |

**覆盖率口径**（`testing-gates.md §2`）：**本 Issue 无生产代码** → 行/分支覆盖率 **N/A**；替代口径 = 判定脚本的**每一条 AC 判据**均有对应 TC（**15 条 AC ↔ 12 条 TC 全映射，无孤儿**），且脚本自身的**恒真/恒假风险**由 **8 条负例**压制。**本表不得出现「AC 无 TC」的行**（S6 逐行复核）。

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
| ------ | ------ | ------ | ------ | -------- | -------- |
| | 判定脚本（正向） | `bash scripts/check-phasing-consistency.sh` | 待 S5 | N/A（无生产代码） | |
| | 负例（8 条） | `bash scripts/negative-tests.sh` | 待 S5 | — | |
| | 标准漂移 | `bash scripts/check-standard-drift.sh` | 待 S5（**预期 rc=0**） | — | |
| | 红线机械核 | `.github/workflows` = 0 ｜ `^Co-authored-by:` = 0 ｜ 身份唯一 | 待 S5 | — | |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| S2 issue-reviewer（glm-5.3）· **第 1 轮** | `issue-reviewer` | **需修改**：1 blocker / 5 major / 8 minor / 2 nit | Issue #32 评论 #1 |
| S2 issue-reviewer（glm-5.3）· **第 2 轮**（窄） | `issue-reviewer` | **需修改**：2 blocker / 1 major / 2 minor / 1 nit（另 1 起 `pr-reviewer` 误报已由主 Agent 复跑**更正**） | Issue #32 评论 #2-#3 |
| S2 issue-reviewer（glm-5.3）· **第 3 轮**（极窄） | `issue-reviewer` | **需修改**：1 blocker / 1 major / 0 minor / 0 nit → 已修至 **v7**；评审官明示「**修后仅需对修订行做字面 diff 复核即可放行 S3**」 | Issue #32 评论 #4 |
| S3 业主批准 | 业主 | **已批准**（2026-09-14 会话「继续」= 采纳 S3 呈现中的建议 ①） | Issue #32 评论 #5 |
| S4 门禁 + 任务拆分 | 主 Agent | **本文件**（门禁可执行、AC 可追溯） | 本节 |
| S6 验收测试 | `test-acceptor` | 评级：- | |
| S7 PR 评审 | `pr-reviewer` | | |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| 2026-09-14 | S2（评审期） | **主 Agent 自请登记（过程事实，不计扣分）**：「契约-判据互斥」同族缺陷**连发 4 次**（每轮修法各引入 1 次），根因为主 Agent 的 issue 写作方式（散文逐字契约 ↔ 独立 AC 断言需字面一致）；已把「同族专项排查」固化为每轮复核的**固定核验条目** | **0**（自请登记） | 主 Agent |
| 2026-09-14 | S2（评审期） | **主 Agent 自请登记（过程事实，不计扣分）**：S2 任务书条目 10 项 → 两位评审官 **30 分钟超时**；已改用「条目 ≤5 + 明写时间预算」，其后三轮窄复核**均未再超时** | **0**（自请登记） | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
|------|------|------|
| 2026-09-14 | 创建任务文档（S4）：AC 摘要 / 依赖图 / 任务清单 / AC↔TC↔任务 映射 / 门禁与评分台账 | Issue 立案 + S3 业主批准 |

## 9. 已知限制（如实登记，**不掩饰**）

| 限制 | 说明 | 处置 |
| --- | --- | --- |
| **`scripts/negative-tests.sh` 三方共写** | 该文件同时被 **#35（PR #42）/ #39** 改动 → TX-5 若并行会冲突 | **TX-5 置 `blocked`**，**等 PR #42 合并后再动**（S3 待确认项 #2 已裁定「等」） |
| **AC-6d 的「Issue 正文侧」不可机械判定** | 判定脚本**纯本地、不调用 `gh`**（Issue §4.5 明确），Issue 正文非仓库文件 | 该侧改由 **TX-6 人工核对**（`issue-reviewer` 执行）；机械面只保留 `cli-surface §6` 侧 |
| **Epic #3 §2.3 的例外清单尚未同步** | `--role`/`--skill`/`--no-skills`/`--no-mcp` 按 §2.3 **字面**属 M1a，本 Issue 按 §2.2 **能力面**标 M1c | 属**外部口径张力**，已**显式登记**（AC-6d）+ 登记于 **Epic #3** 评论；**不阻塞本 Issue**，但 **#3 关闭前必须处置** |
| **「权限与审批」组内 M1a/M1b 混行的落文形态待定** | Issue 允许「**拆行或格内注明**」二选一（前两轮复核标 `NOT_VERIFIED`） | S5 由 `coder` 择一并**在 PR 中说明**；TX-6 复核时确认「每参数恰好属一期」仍成立 |
| **判定脚本的「引用 → 实现」同步无自动化** | 脚本按**行锚 + 字面**判据；若 `cli-surface` 表格结构被大改（列序/表头重排），脚本可能静默失真 | 缓解：`fail-closed`（结构缺失即非零）+ **8 条负例**；改表结构时须同步改脚本（已在脚本头写明） |
| **`gate.sh` 未接入本脚本** | 本 Issue 明确**不扩** `gate.sh`（S3 待确认项 #3 裁定「另案」） | 长期风险：脚本可能长期不被例行执行 → 已登记为**另案**，本文件同步记明 |

## 10. 排除项

| 项 | 理由 |
| --- | --- |
| 把 `check-phasing-consistency.sh` **并入 `gate.sh`** | `Issue #4 §4.3` 的「逐门禁判据表」是**唯一真相源**，新增第 9 类属**跨 Issue 改动** → 另案 |
| 修改 **Epic #3 正文**（含 §2.3 例外清单、§9 处置记录） | §2.3 同步义务已**登记于 Epic #3**（评论）；正文退役属 **#35 / PR #42**；§9 迁移属 **#39** —— 本 Issue 不动 |
| 修改 `docs/principles/threat-matrix.md` 或其它并发会话产物 | 属 #26 承载；本 Issue 只管分期术语 |
| 触碰 `scripts/standard-map.txt` 或 `AGENTS.global.md` | `docs/design/**` **不在映射面** → **无需 `sync`**；触碰会导致**第二处真源** |
| `M1` 的**删除** | `cli-surface:172`、`roles.md:186` 引用 `M1` → 删除会新增悬空引用（决策 1：保留为汇总行） |
| 为收口而**弱化/合并** AC、或把 8 条负例减为 1 条泛化负例 | 铁律 R3；负例的**三向对照**（破坏→非零、未破坏→零）是**防「门禁会说谎」**的唯一手段 |
