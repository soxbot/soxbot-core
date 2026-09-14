# 标准工作流（S0 → S8）

> 本文件是流程的唯一权威定义。`AGENTS.md` 中的表只是摘要，冲突时以本文件为准。
> 适用于所有项目、所有软件类型；项目特有的技术栈细节写在该项目对应的文档里，但阶段与门禁不得裁剪。

## 1. 总览

```mermaid
flowchart TD
    S0["S0 需求讨论<br/>业主 + 主 Agent<br/><i>不写代码</i>"]
    S1["S1 立案<br/>Epic / Feature / Bug Issue<br/>设计 + 测试计划 + 图表"]
    S2["S2 Issue 评审<br/>issue-reviewer (glm-5.3)"]
    Q["向业主确认<br/>无法决定的事项"]
    S3["S3 业主过审<br/>图文总结 + 明确批准"]
    S4["S4 测试门禁 + 任务拆分<br/>docs/tasks/issue-{ID}.md"]
    S5["S5 并行实现<br/>coder × N<br/>单测覆盖 >= 95%"]
    S6["S6 验收测试<br/>test-acceptor<br/>评级 A/B/C/D"]
    S7["S7 PR + PR 评审<br/>pr-reviewer"]
    FIX["inline 修正<br/>workflow 内闭环"]
    S8["S8 合并归档<br/>关闭 Issue + 版本号"]
    NEXT(["下一个 Issue / 下一轮会话"])

    S0 --> S1 --> S2
    S2 -->|有 blocker/major 或需拍板| Q --> S1
    S2 -->|干净| S3
    S3 -->|未批准| S1
    S3 -->|批准| S4 --> S5 --> S6
    S6 -->|评级 < B 或发现缺陷| FIX --> S5
    S6 -->|评级 >= B| S7
    S7 -->|有 finding| FIX
    S7 -->|干净| S8 --> NEXT
```

**门禁原则**：门禁只能"通过"或"阻塞"，不存在"带病通过"。任何阶段发现问题，回到能修复它的最近阶段（通常 S5），而不是跳过去。

## 2. 阶段定义

### S0 前置：每次会话开始

| 项 | 内容 |
| ---- | ------ |
| 执行者 | 主 Agent |
| 动作 | `gh issue list --state open` 检查 open Issue；核对每个 open Issue 是否在正常推进 |
| 产出 | 一句状态报告（有几个 open Issue、分别是什么、是否推进） |
| 门禁 | **业主不知情存在 open Issue 时，必须先报告再动作**；发现孤儿/半成品提出处理建议（收口 / 丢弃 / 重建） |

### S0 需求讨论

| 项 | 内容 |
| ---- | ------ |
| 执行者 | 业主 + 主 Agent |
| 输入 | 业主的描述、想法、问题、参考资料 |
| 动作 | 澄清目标、范围、边界与非目标；确认约束（技术栈、性能、合规）；只讨论方案 |
| 产出 | 达成一致的需求要点（记录在会话中，S1 时落到 Issue） |
| 门禁 | 业主认可方向；**未说"开始迭代"前不得动代码** |

### S1 立案

| 项 | 内容 |
| ---- | ------ |
| 执行者 | 主 Agent |
| 输入 | S0 结论 |
| 动作 | 判定类型（Epic / Feature / Bug，判定树见 [issue-guide](issue-guide.md#1-类型判定)）；撰写 Issue 全文；生成图表 |
| 产出 | GitHub Issue（含设计、测试计划、任务草案、风险、Checklist） |
| 门禁 | 必填章节齐全；测试计划可映射到验收标准（AC）；图表能自解释 |

Issue 创建方式（**不使用 GitHub Actions，仅用 `gh` CLI**）：

```bash
gh issue create --repo <owner>/<repo> \
  --title "<type>(<scope>): <中文标题>" \
  --label "epic|feature|bug" \
  --body-file /tmp/issue-<slug>.md
```

### S2 Issue 评审

| 项 | 内容 |
| ---- | ------ |
| 执行者 | `coder` 之外的第二方：`issue-reviewer` sub-agent，**模型 glm-5.3** |
| 输入 | Issue 编号/URL + 仓库现状 |
| 动作 | 查漏补缺：设计完整性、AC 可测性、边界与异常、数据与兼容性、性能、安全、运维、遗漏的非功能需求；识别需要业主拍板的事项 |
| 产出 | 评审报告（findings 表 + 待确认清单），以评论形式回写 Issue |
| 门禁 | 无未决 `blocker` / `major`；所有需要业主决定的事项已提问 |

调用示例（主 Agent 侧）：

```text
subagent({ agent: "issue-reviewer", task: "评审 https://github.com/<owner>/<repo>/issues/12" })
```

子 Agent 遇到无法决定的事项使用 `contact_supervisor`（`reason: "need_decision"`）上报；主 Agent 汇总后向业主提问，并用 `subagent_supervisor({ action: "reply", ... })` 回复。

### S3 业主过审

| 项 | 内容 |
| ---- | ------ |
| 执行者 | 业主（主 Agent 负责呈现） |
| 动作 | 主 Agent 在 Issue 内追加**图文并茂**的总结：一句话结论、方案图、关键决策、影响面、测试与风险、待确认项 |
| 产出 | 业主明确批准（"批准 / 可以开始"等肯定答复）记录在 Issue 评论中 |
| 门禁 | **业主未明确批准，不得进入 S4** |

呈现要求：

- 图直接贴在 Issue 里（Mermaid 代码块，GitHub 原生渲染）。
- 复杂架构图生成自包含 HTML（Mermaid.js 或 SVG 内联），提交到 `docs/design/diagrams/issue-{ID}/`，在 Issue 中给出链接。
- 禁止贴无法渲染的裸图片附件路径；禁止"图在本地，业主自己看"。

### S4 测试门禁 + 任务拆分

| 项 | 内容 |
| ---- | ------ |
| 执行者 | 主 Agent |
| 动作 | ① 按 Issue 的测试计划补齐**可执行的验收测试门禁**（功能 / 性能 / 冒烟 / API 集成 / e2e 集成 / 真机或模拟器）；② 拆分任务项（含依赖、验收人、预计产出）；③ 建立 `docs/tasks/issue-{ID}.md`；④ 把任务清单回写 Issue |
| 产出 | 门禁脚本/用例骨架 + `docs/tasks/issue-{ID}.md` + Issue 内任务列表 |
| 门禁 | 每条 AC 至少对应一个门禁用例；任务粒度可独立并行、可独立验证 |

要点：

- **门禁先于实现**：测试用例骨架（可失败、可跳过标记）在 S4 就要存在，避免 S5 事后补测。
- 测试用例编号规则 `TC-<AC编号>-<序号>`，与 AC 一一对应，映射矩阵记录在 `docs/tasks/issue-{ID}.md`。
- 门禁工具链由技术栈决定，禁止使用 GitHub Actions 执行；使用本地脚本 + 本地/自建 runner。

### S5 并行实现

| 项 | 内容 |
| ---- | ------ |
| 执行者 | `coder` sub-agent × N，按依赖关系并行/串行 |
| 动作 | 实现功能 + 完整单元测试；更新 `docs/tasks/issue-{ID}.md` 状态；更新 Issue 的测试报告与 Checklist |
| 产出 | 代码 + 单测 + 覆盖率报告 + Issue 测试报告/Checklist 更新 |
| 门禁 | 单测全绿；**覆盖率 ≥ 95%**；AC 全覆盖；无跳过的测试；无 TODO 遗留型断言 |

硬性要求：

- 单测用例必须与 Issue 测试计划中的用例编号对应，禁止"为了覆盖率写空测试"。
- 必须在 Issue 中更新**测试报告**（命令、结果、覆盖率数字、用例通过清单）和 **Checklist**。
- 任何为尽快收口而绕过流程的行为：**Issue 扣 10 分/次**（记账见 [testing-gates](testing-gates.md#5-评分与扣分)）。
- 子 Agent 只允许在自己分支本地提交；`push` / PR / merge 由主 Agent 执行。

### S6 验收测试

| 项 | 内容 |
| ---- | ------ |
| 执行者 | `test-acceptor` sub-agent（不得由实现该任务的 `coder` 兼任） |
| 动作 | 独立执行功能测试与集成测试；检查品质维度；inline 修正闭环；自评 A/B/C/D |
| 产出 | 验收报告（含证据）+ 评级 + 扣分台账，回写 Issue 与 `docs/tasks/issue-{ID}.md` |
| 门禁 | **评级 ≥ B**；无未修复缺陷；无投机取巧记录 |

测试基调与评分细则见 [testing-gates.md](testing-gates.md)。核心立场：**test-acceptor 是对产品要求极高的验收官**，对功能设计、代码规范、UI 审美、UX 易用性、生产运维便利性、可观测性、可靠性等维度逐项挑剔；发现问题走 inline workflow 修正直到通过，但**严禁降低要求换通过**。一旦发现投机取巧，**Issue 整体扣 30 分**。

### S7 PR 评审

| 项 | 内容 |
| ---- | ------ |
| 执行者 | 主 Agent 提 PR；`pr-reviewer` sub-agent 评审 |
| 动作 | 代码评审 + 架构一致性核查 + 安全与资源隐患排查 + 测试真实性抽查 |
| 产出 | PR + 评审报告（findings + 结论） |
| 门禁 | 无未决 finding；主 Agent 修复后必须**重新评审**直到干净 |

评审范围至少包含：

- 是否偏离 Issue 设计与既有架构/框架；
- 安全：注入（SQL/命令/模板）、路径穿越、XSS、反序列化、鉴权与越权、密钥硬编码、依赖漏洞；
- 资源与稳定性：内存泄漏、句柄/连接未释放、无界队列与内存增长、整数/缓冲区溢出、并发竞态与死锁、超时与重试缺失；
- 可观测性：日志、指标、追踪、错误码与告警可用性；
- 测试真实性：覆盖率与用例是否与 AC 对应，是否存在被弱化的断言。

### S8 合并归档

- **合并前必须检查关联 Issue 的 open 依赖评论**（含并行会话 / Epic 级 / 外部评审输入）；**存在未决的合并前要求时不得合并**——即使本 Issue 的 S6/S7 已通过。（教训：Issue #8 在 PR #11 合并前 30 分钟收到「合并前必办清单」而未读，导致返工。）

| 项 | 内容 |
| ---- | ------ |
| 执行者 | 主 Agent |
| 动作 | 合并到 `main`、关闭 Issue、归档文档、按规则更新版本号与 Tag |
| 产出 | main 上的提交 + 关闭的 Issue + 更新后的文档/版本 |
| 门禁 | PR 干净、**Issue 已达终态（closed）**、`docs/tasks` 与 Issue 状态一致、版本号规则满足 |

## 3. 失败与回流处理

| 失败位置 | 处理 |
| ---------- | ------ |
| S1 Issue 不完整 | 补充 Issue 后重新提交 S2 评审（评审不可省略） |
| S2 有 blocker/major | 修改设计 → 重新评审；需业主决策的先提问 |
| S3 业主未批准 / 提出新需求 | 回到 S1 更新 Issue，重新走 S2/S3 |
| S5 单测不过 / 覆盖率不足 | 继续实现与补测，**禁止降低阈值**；覆盖率阈值调整必须由业主批准并记录 |
| S6 发现缺陷 | inline workflow 修正 → 重跑相关门禁；修正只允许加强，不允许削弱断言 |
| S7 有 finding | 修复 → 重新评审；同一 finding 反复出现需在 Issue 记录根因 |
| 流程被绕过 | 立即停止并记录；按评分机制扣分并说明整改动作 |
| Issue 已完成（S8 归档） | **立即关闭** Issue；`docs/tasks/issue-{ID}.md` 标记 `状态: done`；**不留 open** |
| 业主决定丢弃 Issue | **立即关闭**（`--reason "not planned"`），注明原因与取代它的 Issue；**不得留在 open** |
| 发现孤儿 / 半成品 Issue | 立即处理：能收口的收口，不能的报业主决定关闭或重建；**禁止放任** |
| 已立案 Issue 的前提被推翻 | **关闭旧 Issue 并重新立案**，不在同一 Issue 上反复改写历史（避免污染任务线与评审记录） |

> **Issue 生命周期纪律（铁律 R7）**：每个 Issue 必须有终态——完成并关闭，或由业主决定丢弃并关闭。**每次会话开始先执行 `gh issue list --state open` 检查**；发现孤儿/半成品先报告再动作。详见 [issue-guide.md#issue-生命周期与关闭纪律](issue-guide.md#9-issue-生命周期与关闭纪律)。

## 4. 并行与编排

1. **拆分依据**：先画任务依赖图（Mermaid），无依赖的任务才能并行。
2. **执行方式**：主 Agent 用一次 `subagent` workflow 调用编排多个 `coder`（`runs.all` / 分波次），不使用多个独立调用导致状态割裂。
3. **写入隔离**：同一工作目录同一时间只允许一个写者；并行写者必须使用独立 worktree/分支。
4. **依赖屏障**：上游任务的结果（接口、类型、Schema）必须先固化，下游才能启动；否则退化为串行。
5. **收口**：所有 `coder` 收口后，才允许启动 `test-acceptor`；`test-acceptor` 收口后才提 PR。
6. **升级路径**：子 Agent 阻塞时用 `contact_supervisor` 上报，不得自行猜测产品决策或降低要求。

## 5. 阶段交付物清单（DoD）

| 阶段 | 交付物 | 存放位置 |
| ------ | -------- | ---------- |
| S1 | Issue 全文（含设计与测试计划） | GitHub Issue |
| S2 | 评审报告 + 待确认清单 | Issue 评论 |
| S3 | 图文总结 + 批准结论 | Issue 评论 |
| S4 | 门禁用例 + 任务清单 | 仓库 + `docs/tasks/issue-{ID}.md` + Issue |
| S5 | 代码 + 单测 + 覆盖率 + 测试报告 | 仓库 + Issue |
| S6 | 验收报告 + 评级 + 扣分台账 | 仓库 + Issue |
| S7 | PR + 评审报告 | GitHub PR |
| S8 | 合并提交 + 版本号 + 关闭 Issue | 仓库 + GitHub |

## 6. 与其他文档的关系

- 角色与模型：[roles.md](roles.md)
- Issue 写法与模板：[issue-guide.md](issue-guide.md)
- 测试与评分：[testing-gates.md](testing-gates.md)
- 任务追踪文件：[task-tracking.md](task-tracking.md)
- Git 与版本号：[git-conventions.md](git-conventions.md)
- 红线：[../principles/red-lines.md](../principles/red-lines.md)

## 7. 执行约定（执行环境）

### 非交互与自动化

pi **没有内置沙箱与审批机制**（既无 `autoApprove` 之类的审批开关，也无强制审批通道）。因此 S0–S8 中一切「等业主批准」的门禁，在**非交互模式**（`-p` / 脚本 / 门禁）下**没有机制保证**——只能靠启动约定。本节把该语义**做实，并做成机械可判**。

**条款 A（只读启动白名单）**：非交互/自动化场景一律以只读白名单启动：`pi -p --tools read,grep,find,ls`。

**条款 B（fail-closed：不可批准即拒绝）**：需要写操作的自动化必须在**已获批准**的会话内运行；无审批通道时不可批准，故拒绝执行。裁决链逐字为：**无审批通道 → 不可批准 → 拒绝执行**。

- 运行时对写操作的拒绝语义子串为 `拒绝：无审批通道`——**仅供归因登记**（`AC-D4b` 的第二分支），**不作为任何 AC 的独立门禁判据**。

**例外（只读列举类会话）**：只读**列举类**会话（如 `subagent action=list`，其工具不在只读白名单内）**允许以登记工具集**启动；登记工具集 = `subagent,read`。例外属条款 B「已批准验收会话」场景。本行即**权威锚**（Epic #7 §4.4 为叙述性，不要求逐字一致，以免双份真源）。

**逃生（唯一）**：`-nc`（不加载上下文文件）——标准自身出错时的紧急通道。**使用时必须在关联 Issue 留痕**；未留痕的 `-nc` 视为绕过流程。

**对应的机械判据**：`AC-D1`（只读白名单下写操作被拒）／`AC-D4a`（`-nc` 隔离对照：证明拒绝来自**工具层机制**而非模型自律）／`AC-D4b`（归因登记：先判机制结果、再判文案）／`AC-D5`（本节内的 fail-closed 逐字子串）。涉及 `pi` 的机制类断言，超时**一律**使用 `scripts/run-with-timeout.sh`（**不得写裸 `timeout`**：macOS 无 GNU `timeout`，裸写不可执行）。
