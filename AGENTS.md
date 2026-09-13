# AGENTS.md

本文件是 AI Agent 的唯一入口，**保持简短**。所有细节都在 `docs/` 下，按需跳转。
项目定位与技术栈：**待业主确认**（下个会话讨论）。

## 0. 会话模式（最高优先级）

- 默认处于 **方案讨论模式**：只讨论规则、设计、方案，**不写任何代码、不落任何业务实现**。
- 只有业主明确说「开始迭代 / 开始实现」之后，才进入 **迭代执行模式**，并按本文件第 2 节工作流执行。
- 一律使用中文回复（专业术语、代码、命令、标识符、变量名除外）。
- **每次会话开始**：先执行 `gh issue list --state open` 检查 open Issue；发现孤儿/半成品 Issue 先向业主报告并提处理建议（铁律 R7）。

## 1. 铁律（违反即流程事故）

| # | 规则 | 细节 |
| --- | ------ | ------ |
| R1 | **禁止 GitHub Actions / 任何 CI pipeline**，仓库内不得存在 `.github/workflows/` | [red-lines](docs/principles/red-lines.md) |
| R2 | **禁止 Co-authored-by 及任何共同作者**；commit、PR 必须且只能使用 `liangbo-odn <liangbo@onedotnet.com>` | [git-conventions](docs/agents/git-conventions.md) |
| R3 | **禁止为尽快收口而跳过、弱化、伪造门禁/测试/评审**；发现即按评分机制扣分 | [testing-gates](docs/agents/testing-gates.md#5-评分与扣分) |
| R4 | **无 Issue 不动代码**：每个改动先有 GitHub Issue（epic / feature / bug），再实现 | [issue-guide](docs/agents/issue-guide.md) |
| R5 | 远端唯一真相是 GitHub Issue/PR，本地唯一真相是 `docs/tasks/issue-{ID}.md`，两者必须同步 | [task-tracking](docs/agents/task-tracking.md) |
| R6 | 文档全部位于 `docs/`；`AGENTS.md` 只做索引，内容写进 `docs/agents/` | 本文件第 3 节 |
| R7 | **Issue 必须闭合**：做完即关；业主决定丢弃的立即关闭并注明原因；**不允许孤儿 Issue，不允许做一半的 Issue**；**每次会话开始先检查 open Issue** | [issue-guide](docs/agents/issue-guide.md#9-issue-生命周期与关闭纪律) |

## 2. 标准工作流（S0 → S8）

> 完整定义 / 门禁 / 失败处理见 [docs/agents/workflow.md](docs/agents/workflow.md)

| 阶段 | 名称 | 执行者 | 关键产出 | 门禁（不通过则阻塞） |
| ------ | ------ | -------- | ---------- | ---------------------- |
| S0 | 需求讨论 | 业主 + 主 Agent | 达成一致的方案要点（无代码） | 业主认可方向 |
| S1 | 立案 | 主 Agent | GitHub Issue + 设计 + 测试计划 + 图表 | Issue 必填章节齐全 |
| S2 | Issue 评审 | `issue-reviewer`（**glm-5.3**） | 评审报告 + 待业主确认清单 | 无未决 blocker/major |
| S3 | 业主过审 | 业主 | Issue 内图文总结 + 业主批准 | 业主明确批准 |
| S4 | 门禁与拆任务 | 主 Agent | `docs/tasks/issue-{ID}.md` + Issue 内任务清单 + 可执行测试门禁 | 门禁可执行、AC 可追溯 |
| S5 | 并行实现 | `coder` × N（按依赖并行） | 代码 + 单测（覆盖 ≥95%）+ Issue 测试报告/Checklist | 单测全绿、覆盖 ≥95%、AC 全覆盖 |
| S6 | 验收测试 | `test-acceptor`（**glm-5.3**） | 验收报告 + 评级 A/B/C/D + 扣分台账 | **评级 ≥ B** |
| S7 | PR 评审 | `pr-reviewer`（**glm-5.3**） | PR + 评审报告 | 无未决 finding（含安全问题） |
| S8 | 合并归档 | 主 Agent | merge、关闭 Issue、文档归档、版本号 | PR 干净、**Issue 已达终态** |

并行与编排方式：见 [docs/agents/workflow.md#4-并行与编排](docs/agents/workflow.md)。

## 3. 文档地图

| 主题 | 位置 |
| ------ | ------ |
| 文档总索引 | [docs/README.md](docs/README.md) |
| 工作流（核心） | [docs/agents/workflow.md](docs/agents/workflow.md) |
| Sub-Agent 角色与模型 | [docs/agents/roles.md](docs/agents/roles.md) |
| Issue 立案规范与模板 | [docs/agents/issue-guide.md](docs/agents/issue-guide.md) |
| 测试门禁与验收评分 | [docs/agents/testing-gates.md](docs/agents/testing-gates.md) |
| 任务追踪（`docs/tasks/`） | [docs/agents/task-tracking.md](docs/agents/task-tracking.md) |
| Git / Commit / PR / 版本号 | [docs/agents/git-conventions.md](docs/agents/git-conventions.md) |
| 红线与禁止事项 | [docs/principles/red-lines.md](docs/principles/red-lines.md) |
| 设计文档 | [docs/design/](docs/design/README.md) |
| 架构决策记录（ADR） | [docs/design/decisions/](docs/design/decisions/README.md) |
| 产品设计（用法/CLI/Studio） | [docs/design/product/](docs/design/product/README.md) |
| 设计原则 | [docs/principles/](docs/principles/README.md) |
| 数据 Schema | [docs/schema/](docs/schema/README.md) |
| 部署与运维 | [docs/deploy/](docs/deploy/README.md) |
| 任务追踪文件 | [docs/tasks/](docs/tasks/README.md) |
| Issue / PR 模板（非 Actions） | [.github/](.github/ISSUE_TEMPLATE/) |
| 全局标准工作流（所有项目生效） | `~/.pi/agent/AGENTS.md` + `~/.pi/agent/docs/agents/` |

## 4. 版本号规则

| 形态 | 格式 | 示例 | 使用场景 |
| ------ | ------ | ------ | ---------- |
| 完整版 | `x.y.z-{commit-short-hash}` | `1.4.0-9f2c1ab` | 构建产物、日志、诊断信息 |
| 用户友好版 | `x-y-z` | `1-4-0` | 界面展示（如 About 视图） |
| 简化版 | `V{x}.{y}` | `V1.4` | 对外宣传、演示、文档标题 |

语义与递增规则见 [docs/agents/git-conventions.md#版本号](docs/agents/git-conventions.md)。

## 5. Git 身份与远端

```text
remote : git@github.com:soxbot/soxbot-core.git
user   : liangbo-odn
email  : liangbo@onedotnet.com
```

每个仓库先执行：`git config user.name "liangbo-odn"`、`git config user.email "liangbo@onedotnet.com"`。
推送、PR、合并一律由主 Agent 统一执行；子 Agent 只允许在各自分支本地提交。

## 6. 迭代 Checklist（主 Agent 自检）

**进入迭代前**：`gh issue list --state open` 已检查且无孤儿/半成品 → Issue 已立案 → 已过 `issue-reviewer`（glm-5.3）→ 业主已批准 → 门禁已落地 → 任务已拆到 `docs/tasks/issue-{ID}.md`。
**退出迭代前**：单测覆盖 ≥95% 且 AC 全覆盖 → 验收评级 ≥ B → PR 评审干净 → **Issue 已关闭** → `docs/tasks` 与 Issue 状态一致 → 版本号已按规则更新。
