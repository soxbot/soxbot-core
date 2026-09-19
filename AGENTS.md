# AGENTS.md

> **本项目入口 = 项目自撰的工作流 + 项目落地值**。
> 全局 `~/.pi/agent/AGENTS.md` 自本轮起**只定义框架与元规则**（会话模式 / 语言 / 身份与远端 / 版本号惯例 / 文档目录约定 / 标准同步机制 / 非交互只读启动）——**它不再强制任何阶段、门禁、评审或 Issue 流程**。
> **本项目（sox.bot）是重流程项目**：工作流**由本文件定义**，并**选用**通用模板 [docs/agents/templates/](docs/agents/templates/)（S0–S8 工作流、角色与模型、Issue 规范、测试门禁、任务追踪、Git 约定）；模板**未在本文件登记即不生效**。

## 0. 会话模式（最高优先级）

- 默认处于 **方案讨论模式**：只讨论规则、设计、方案，**不写任何代码、不落任何业务实现**。
- 只有业主明确说「开始迭代 / 开始实现」之后，才进入 **迭代执行模式**，并按本文件 §1 的工作流执行。
- 一律使用**中文**回复（专业术语、代码、命令、标识符、变量名除外）。
- **每次会话开始**：先执行 `gh issue list --state open` 检查 open Issue；发现孤儿/半成品 Issue 先向业主报告并提处理建议。
- **逃生通道（唯一）**：`-nc`（不加载上下文文件）；**使用时必须在关联 Issue 留痕**，未留痕视为绕过约定。

## 1. 本项目工作流（S0 → S8，本项目自定）

本项目**沿用全档流程**（阶段名与门禁以模板 [workflow.md](docs/agents/templates/workflow.md) 为准）：

`S0 需求讨论 → S1 立案（Issue + 设计 + 测试计划）→ S2 Issue 评审（issue-reviewer）→ S3 业主过审 → S4 拆任务 + 落地门禁 → S5 并行实现（coder × N）→ S6 验收测试（test-acceptor，评级 ≥ B）→ S7 PR 评审（pr-reviewer）→ S8 合并归档 + 关闭 Issue`

- 阶段定义、失败回流、并行编排：[workflow.md](docs/agents/templates/workflow.md)
- 角色与模型：[roles.md](docs/agents/templates/roles.md)
- Issue 立案规范：[issue-guide.md](docs/agents/templates/issue-guide.md)
- 任务追踪（`docs/tasks/issue-{ID}.md`）：[task-tracking.md](docs/agents/templates/task-tracking.md)
- 测试门禁与验收口径：[testing-gates.md](docs/agents/templates/testing-gates.md)
- 本项目自己的门禁判据表（唯一真相源）：[docs/principles/](docs/principles/README.md) 与 `scripts/gate.sh`

## 2. Git 身份与远端

```text
remote : git@github.com:soxbot/soxbot-core.git
user   : liangbo-odn
email  : liangbo@onedotnet.com
```

每个仓库先执行：`git config user.name "liangbo-odn"`、`git config user.email "liangbo@onedotnet.com"`。

## 3. 项目定位与技术栈

**待业主确认**（下个会话讨论）。当前仓库内容：Rust workspace（`crates/`：`protocol` / `host` / `core` / `runtime` / `shell-tui` / `cli`）+ `spikes/`（一次性验证，不入 workspace）。

## 4. 铁律（安全类，本项目强制）

| # | 规则 |
| --- | ------ |
| R1 | **禁止 GitHub Actions / 任何 CI pipeline**；仓库内不得存在 `.github/workflows/`（仓库级机械断言见 `scripts/gate.sh ci-check`） |
| R2 | **禁止 Co-authored-by 及任何共同作者**；提交身份 = §2 的 `user.name` / `user.email` |
| R3 | **禁止为尽快收口而跳过、弱化、伪造门禁 / 测试 / 评审** |
| R4 | **无 Issue 不动代码**（本项目自定纪律）：每个改动先有 GitHub Issue |
| R5 | 远端唯一真相是 GitHub Issue / PR；本地唯一真相是 `docs/tasks/issue-{ID}.md`，两者同步 |
| R6 | **Issue 必须闭合**：做完即关；不允许孤儿 Issue、不允许做一半 |

判定证据与展开：[red-lines.md](docs/principles/red-lines.md)。

## 5. 版本号规则

| 形态 | 格式 | 示例 | 使用场景 |
| ------ | ------ | ------ | ---------- |
| 完整版 | `x.y.z-{commit-short-hash}` | `1.4.0-9f2c1ab` | 构建产物、日志、诊断信息 |
| 用户友好版 | `x-y-z` | `1-4-0` | 界面展示（About / 设置页） |
| 简化版 | `V{x}.{y}` | `V1.4` | 对外宣传、演示、文档标题 |

递增：`x` 不兼容变更；`y` 完成一个 Epic / 发布批次；`z` 完成单个 Feature 或 Bug Issue。语义见 [git-conventions.md](docs/agents/templates/git-conventions.md#5-版本号)。

## 6. 文档地图

| 主题 | 位置 |
| ------ | ------ |
| 文档总索引 | [docs/README.md](docs/README.md) |
| 工作流（本项目的 S0–S8） | [docs/agents/templates/workflow.md](docs/agents/templates/workflow.md) |
| 角色与模型 | [docs/agents/templates/roles.md](docs/agents/templates/roles.md) |
| Issue 立案规范与模板 | [docs/agents/templates/issue-guide.md](docs/agents/templates/issue-guide.md) |
| 测试门禁与验收评分 | [docs/agents/templates/testing-gates.md](docs/agents/templates/testing-gates.md) |
| 任务追踪（`docs/tasks/`） | [docs/agents/templates/task-tracking.md](docs/agents/templates/task-tracking.md) |
| Git / Commit / PR / 版本号 | [docs/agents/templates/git-conventions.md](docs/agents/templates/git-conventions.md) |
| 红线与禁止事项 | [docs/principles/red-lines.md](docs/principles/red-lines.md) |
| 标准自身的真源与同步 | [docs/agents/templates/standard-sync.md](docs/agents/templates/standard-sync.md) |
| 设计 / ADR / 数据 / 部署 | [docs/design/](docs/design/README.md)、[docs/design/decisions/](docs/design/decisions/README.md)、[docs/schema/](docs/schema/README.md)、[docs/deploy/](docs/deploy/README.md) |
| 任务追踪文件 | [docs/tasks/](docs/tasks/README.md) |
| Issue / PR 模板（**非 Actions**） | [.github/](.github/ISSUE_TEMPLATE/) |
| 全局框架与元规则（所有项目生效） | `$PI_AGENT_DIR/AGENTS.md`（默认 `~/.pi/agent/AGENTS.md`；**源** `docs/agents/AGENTS.global.md`，一致性判据 `scripts/check-standard-drift.sh` / `scripts/gate.sh standard`，**drift-check 为准入判据**） |

## 7. 迭代 Checklist（主 Agent 自检）

**进入迭代前**：Issue 已立案 → 已过 `issue-reviewer` → 业主已批准 → 门禁已落地 → 任务已拆到 `docs/tasks/issue-{ID}.md` → 已建分支（非 `main`）。

**退出迭代前**：单测覆盖 ≥95% 且 AC 全覆盖 → 验收评级 ≥ B → PR 评审干净 → 合并前已通读关联 Issue 全部评论 → Issue 关闭 → `docs/tasks` 与 Issue 状态一致 → 版本号已按 §5 更新 → **标准源改动已 `sync` 且 `gate.sh standard` 通过**。

## 8. 非交互与自动化

自动化与门禁一律只读启动；写操作需显式审批通道——细则见 [workflow.md](docs/agents/templates/workflow.md)。
