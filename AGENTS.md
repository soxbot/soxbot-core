# AGENTS.md

> **本项目入口 = 项目增量 + 引用**。通用条款正文（R1–R7、S0–S8、文档地图、版本号、评分机制）在**用户级全局标准**：
> `~/.pi/agent/AGENTS.md`（**源**：`docs/agents/AGENTS.global.md`，由 `scripts/sync-standard.sh` 生成）。
> 一致性由 `scripts/check-standard-drift.sh` 判定，准入判据 `scripts/gate.sh standard`。冲突时以本文件为准，但**阶段与门禁不得裁剪**。

## 0. 会话模式（最高优先级）

- 默认处于 **方案讨论模式**：只讨论规则、设计、方案，**不写任何代码、不落任何业务实现**。
- 只有业主明确说「开始迭代 / 开始实现」之后，才进入 **迭代执行模式**，并按全局标准第 2 节工作流执行。
- 一律使用**中文**回复（专业术语、代码、命令、标识符、变量名除外）。
- **每次会话开始**：先执行 `gh issue list --state open` 检查 open Issue；发现孤儿/半成品 Issue 先向业主报告并提处理建议（**铁律 R7**）。
- **逃生通道（唯一）**：`-nc`（不加载上下文文件）；**使用时必须在关联 Issue 留痕**，未留痕视为绕过流程。

## 1. 铁律与工作流（引用，不重复正文）

**铁律 R1–R7** 与 **标准工作流 S0–S8**（含各阶段门禁与失败回流）的正文见全局标准与
[workflow.md](docs/agents/workflow.md)；**本文件不重复正文**（避免双份真源）。

| 事项 | 正文位置 |
| ------ | ---------- |
| 铁律 R1–R7 | `~/.pi/agent/AGENTS.md` §1；判定证据 [docs/principles/red-lines.md](docs/principles/red-lines.md) |
| 标准工作流 S0–S8 | [docs/agents/workflow.md](docs/agents/workflow.md) |
| Issue 立案规范 | [docs/agents/issue-guide.md](docs/agents/issue-guide.md) |
| 测试门禁与验收评分 | [docs/agents/testing-gates.md](docs/agents/testing-gates.md) |
| 角色与模型 | [docs/agents/roles.md](docs/agents/roles.md) |
| 任务追踪 | [docs/agents/task-tracking.md](docs/agents/task-tracking.md) |
| Git / Commit / PR / **版本号** | [docs/agents/git-conventions.md](docs/agents/git-conventions.md) |

**本项目特殊约定**：

- **禁止 GitHub Actions / 任何 CI**（R1）：本地门禁入口 `scripts/gate.sh`（`all` 输出 `GATE SUMMARY`）。
- **提交身份**固定为下方 §2 的 `user.name` / `user.email`；**禁止 Co-authored-by**（R2）。
- **推送 / PR / 合并**一律由**主 Agent** 执行；子 Agent 只允许在各自分支本地提交。
- 标准文档自身的真源、同步与 **drift-check** 机制见 [docs/agents/standard-sync.md](docs/agents/standard-sync.md)。

## 2. Git 身份与远端

```text
remote : git@github.com:soxbot/soxbot-core.git
user   : liangbo-odn
email  : liangbo@onedotnet.com
```

每个仓库先执行：`git config user.name "liangbo-odn"`、`git config user.email "liangbo@onedotnet.com"`。

## 3. 项目定位与技术栈

**待业主确认**（下个会话讨论）。当前仓库内容：Rust workspace（`crates/`：`protocol` / `host` / `core` / `runtime` / `shell-tui` / `cli`）+ `spikes/`（一次性验证，不入 workspace）。

## 4. 文档地图

| 主题 | 位置 |
| ------ | ------ |
| 文档总索引 | [docs/README.md](docs/README.md) |
| 工作流（核心） | [docs/agents/workflow.md](docs/agents/workflow.md) |
| Issue 立案规范与模板 | [docs/agents/issue-guide.md](docs/agents/issue-guide.md) |
| 测试门禁与验收评分 | [docs/agents/testing-gates.md](docs/agents/testing-gates.md) |
| 任务追踪（`docs/tasks/`） | [docs/agents/task-tracking.md](docs/agents/task-tracking.md) |
| Git / Commit / PR / 版本号 | [docs/agents/git-conventions.md](docs/agents/git-conventions.md) |
| 红线与禁止事项 | [docs/principles/red-lines.md](docs/principles/red-lines.md) |
| 标准自身的真源与同步 | [docs/agents/standard-sync.md](docs/agents/standard-sync.md) |
| 设计 / ADR / 数据 / 部署 | [docs/design/](docs/design/README.md)、[docs/design/decisions/](docs/design/decisions/README.md)、[docs/schema/](docs/schema/README.md)、[docs/deploy/](docs/deploy/README.md) |
| 任务追踪文件 | [docs/tasks/](docs/tasks/README.md) |
| Issue / PR 模板（**非 Actions**） | [.github/](.github/ISSUE_TEMPLATE/) |
| 全局标准工作流（所有项目生效） | `~/.pi/agent/AGENTS.md`（源 [docs/agents/AGENTS.global.md](docs/agents/AGENTS.global.md)；一致性判据 `check-standard-drift.sh` / `gate.sh standard`） |

## 5. 迭代 Checklist（主 Agent 自检）

**进入迭代前**：Issue 已立案 → 已过 `issue-reviewer`（glm-5.3）→ 业主已批准 → 门禁已落地 → 任务已拆到 `docs/tasks/issue-{ID}.md` → **已建分支（非 `main`）**。

**退出迭代前**：单测覆盖 ≥95% 且 AC 全覆盖 → 验收评级 ≥ B → PR 评审干净 → **合并前已通读关联 Issue 全部评论** → Issue 关闭 → `docs/tasks` 与 Issue 状态一致 → 版本号已按规则更新 → **标准源改动已 `sync` 且 `gate.sh standard` 通过**。
