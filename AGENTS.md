# AGENTS.md

> **本项目入口 = 项目自撰的工作流 + 项目落地值**。
> 全局 `~/.pi/agent/AGENTS.md` 自本轮起**只定义框架与元规则**（会话模式 / 语言 / 身份与远端 / 版本号惯例 / 文档目录约定 / 标准同步机制 / 非交互只读启动）——**它不再强制任何阶段、门禁、评审或 Issue 流程**。
> **本项目（sox.bot）采用双轨流程**：日常改动走**轻轨**，部署前走**发布门**。
> 流程**由本文件登记 + 模板 [docs/agents/templates/](docs/agents/templates/) 定义**；模板**未在本文件登记即不生效**。

## 0. 会话模式（最高优先级）

- 默认处于 **方案讨论模式**：只讨论规则、设计、方案，**不写任何代码、不落任何业务实现**。
- 只有业主明确说「开始迭代 / 开始实现」之后，才进入 **迭代执行模式**，并按本文件 §1 的工作流执行。
- 一律使用**中文**回复（专业术语、代码、命令、标识符、变量名除外）。
- **每次会话开始**：先执行 `gh issue list --state open` 检查 open Issue；发现孤儿/半成品 Issue 先向业主报告并提处理建议。
- **本地仓库整洁**：不随意新开分支 / worktree——能在现有分支收尾就不开新线；发现未收尾分支 / 僵尸 worktree **主动提醒业主**并提收尾建议，不静默累积。
- **会话开始仓库巡检**：每次会话开始除检查 open Issue 外，同时巡检未收尾分支（`git branch --no-merged main`）与残留 worktree（`git worktree list`），发现即报。
- **worktree 上限**：本地 worktree **默认 ≤ 4**；新开前先查 soxbot 配置文件（`~/.soxbot/config.json`）的 `MAX_WORKTREE` 项——**存在则以配置值为准，不存在用默认 4**；达到上限先清理残留、征得业主同意后再开。
- **覆盖关系**：业主 prompt 的显式指令可覆盖本节会话纪律条款；铁律 §4（R1–R6）**不可**被 prompt 覆盖。
- **逃生通道（唯一）**：`-nc`（不加载上下文文件）；**使用时必须在关联 Issue 留痕**，未留痕视为绕过约定。

## 1. 本项目工作流（双轨：轻轨 / 发布门）

本项目**采用双轨模型**（完整规则见 [workflow.md](docs/agents/templates/workflow.md)）：

| 轨道 | 适用 | 流程 | 子代理 | 业主批准 |
| --- | --- | --- | --- | --- |
| **A 轻轨**（默认） | 一切日常开发改动 | 改 → `scripts/classify-change.sh` 选门禁 → 跑该门禁 → 提交 | **0** | 否 |
| **B 发布门**（部署前） | 发布批次 / 部署 / 打 tag | `scripts/release-gate.sh` 五步 | 1 | **是**（唯一批准点） |

**触发布出门**（三者任一）：`release/*` 分支 / 打 tag 之前 / 业主明示。

- 轻轨**不新增门禁**，只选择既有门禁的子集；**受影响门禁由脚本机械选择**，不得自行判断。
- 轻轨的覆盖率口径：**有对应测试 + 不得下降**；发布门才恢复 95%/90% 硬阈值。
- 轻轨记账载体：`docs/tasks/fastlane.md`；发布门产出：`docs/tasks/release-<版本>.md`。
- **定期全量门禁（不得省略）**：每个 Epic 收口或每日跑一次 `bash scripts/gate.sh all`。

配套文档：

- 阶段定义、失败回流：[workflow.md](docs/agents/templates/workflow.md)
- 角色与模型（按轨道挂载）：[roles.md](docs/agents/templates/roles.md)
- Issue 立案规范（仅发布门 / 大设计讨论）：[issue-guide.md](docs/agents/templates/issue-guide.md)
- 任务追踪（流水账 / Release Note）：[task-tracking.md](docs/agents/templates/task-tracking.md)
- 测试门禁与验收口径：[testing-gates.md](docs/agents/templates/testing-gates.md)
- **方案访谈与任务拆解**：新需求/模糊需求先 `socratic-plan`（访谈制：决策树前沿轮次 + 事实/决策二分，产出 `docs/tasks/plan-<slug>.md` 确认稿），业主确认后 `to-backlog` 拆纵切片任务台账（`docs/tasks/backlog-<slug>.md`，模板 [docs/agents/templates/backlog-template.md](docs/agents/templates/backlog-template.md)）；台账条目即轻轨工作单元，做完打勾 + fastlane 记账（R4 免 Issue 不受影响）
- **教训与事故记录（按需读取）**：[appendix/lessons.md](docs/agents/templates/appendix/lessons.md)
- **子代理预算与编排（按需读取）**：[appendix/tuning.md](docs/agents/templates/appendix/tuning.md)
- 本项目自己的门禁判据表（唯一真相源）：[docs/principles/](docs/principles/README.md) 与 `scripts/gate.sh`

## 2. Git 身份与远端

```text
remote : git@github.com:soxbot/soxbot-core.git
user   : liangbo-odn
email  : liangbo@onedotnet.com
```

> 远端登记**以本仓库实际 `origin` 为准**（当前为 SSH；`ssh -T git@github.com` 认证通过）。
> HTTPS 等价形式 `https://github.com/soxbot/soxbot-core.git` 亦可用（凭据走 `credential.helper=osxkeychain`），
> 切换只需 `git remote set-url origin <url>`，但切换前需确认 CI/脚本无硬编码地址断言
> （已核：`scripts/` 与 `tests/` 均无硬编码 remote 断言）。
> `Cargo.toml` 的 `repository` 字段按 crates.io 惯例保持 HTTPS，与 remote 协议无关。

每个仓库先执行：`git config user.name "liangbo-odn"`、`git config user.email "liangbo@onedotnet.com"`。

## 3. 项目定位与技术栈

**待业主确认**（下个会话讨论）。当前仓库内容：Rust workspace（`crates/`：`protocol` / `host` / `core` / `runtime` / `shell-tui` / `cli`）+ `spikes/`（一次性验证，不入 workspace）。

## 4. 铁律（安全类，本项目强制）

| # | 规则 |
| --- | ------ |
| R1 | **禁止 GitHub Actions / 任何 CI pipeline**；仓库内不得存在 `.github/workflows/`（仓库级机械断言见 `scripts/gate.sh ci-check`） |
| R2 | **禁止 Co-authored-by 及任何共同作者**；提交身份 = §2 的 `user.name` / `user.email` |
| R3 | **禁止为尽快收口而跳过、弱化、伪造门禁 / 测试 / 评审** |
| R4 | **发布门前必须有 Release Note；日常改动免 Issue**（本项目自定纪律）：轻轨改动逐条记账到 `docs/tasks/fastlane.md`，发布门必须有 `docs/tasks/release-<版本>.md` |
| R5 | 远端唯一真相是 GitHub Issue / PR；本地唯一真相是 `docs/tasks/`（流水账 + Release Note + 可选 Issue 台账），两者同步 |
| R6 | **有 Issue 时必须闭合**：做完即关；不允许孤儿 Issue、不允许做一半（轻轨免 Issue，不适用本条） |

判定证据与展开：[red-lines.md](docs/principles/red-lines.md)。

## 5. 版本号规则

| 形态 | 格式 | 示例 | 使用场景 |
| ------ | ------ | ------ | ---------- |
| 完整版 | `x.y.z-{commit-short-hash}` | `1.4.0-9f2c1ab` | 构建产物、日志、诊断信息 |
| 用户友好版 | `x-y-z` | `1-4-0` | 界面展示（About / 设置页） |
| 简化版 | `V{x}.{y}` | `V1.4` | 对外宣传、演示、文档标题 |

递增：`x` 不兼容变更；`y` 完成一个 Epic / 发布批次；`z` 完成单个 Feature 或 Bug Issue。语义见 [git-conventions.md](docs/agents/templates/git-conventions.md#5-版本号)。

> **与双轨模型的关系**：版本号在**发布门**递增，轻轨提交**不**动版本号。

## 6. 文档地图

| 主题 | 位置 |
| ------ | ------ |
| 文档总索引 | [docs/README.md](docs/README.md) |
| 工作流（双轨：轻轨 / 发布门） | [docs/agents/templates/workflow.md](docs/agents/templates/workflow.md) |
| 教训与事故记录（按需读） | [docs/agents/templates/appendix/lessons.md](docs/agents/templates/appendix/lessons.md) |
| 子代理预算与编排（按需读） | [docs/agents/templates/appendix/tuning.md](docs/agents/templates/appendix/tuning.md) |
| 轻轨流水账 | [docs/tasks/fastlane.md](docs/tasks/fastlane.md) |
| Release Note 模板 | [docs/tasks/_TEMPLATE-release.md](docs/tasks/_TEMPLATE-release.md) |
| 角色与模型 | [docs/agents/templates/roles.md](docs/agents/templates/roles.md) |
| Issue 立案规范与模板 | [docs/agents/templates/issue-guide.md](docs/agents/templates/issue-guide.md) |
| 测试门禁与验收评分 | [docs/agents/templates/testing-gates.md](docs/agents/templates/testing-gates.md) |
| 任务追踪（`docs/tasks/`） | [docs/agents/templates/task-tracking.md](docs/agents/templates/task-tracking.md) |
| 方案访谈（socratic-plan）与任务拆解（to-backlog）模板 | [docs/agents/templates/plan-template.md](docs/agents/templates/plan-template.md)、[docs/agents/templates/backlog-template.md](docs/agents/templates/backlog-template.md) |
| Git / Commit / PR / 版本号 | [docs/agents/templates/git-conventions.md](docs/agents/templates/git-conventions.md) |
| 红线与禁止事项 | [docs/principles/red-lines.md](docs/principles/red-lines.md) |
| 标准自身的真源与同步 | [docs/agents/templates/standard-sync.md](docs/agents/templates/standard-sync.md) |
| 设计 / ADR / 数据 / 部署 | [docs/design/](docs/design/README.md)、[docs/design/decisions/](docs/design/decisions/README.md)、[docs/schema/](docs/schema/README.md)、[docs/deploy/](docs/deploy/README.md) |
| 竞品研究（DeepSeek Harness / socratic-plan 外部参照） | [docs/research/](docs/research/README.md)（Issue #200 起） |
| 任务追踪文件 | [docs/tasks/](docs/tasks/README.md) |
| Issue / PR 模板（**非 Actions**） | [.github/](.github/ISSUE_TEMPLATE/) |
| 全局框架与元规则（所有项目生效） | `$PI_AGENT_DIR/AGENTS.md`（默认 `~/.pi/agent/AGENTS.md`；**源** `docs/agents/AGENTS.global.md`，一致性判据 `scripts/check-standard-drift.sh` / `scripts/gate.sh standard`，**drift-check 为准入判据**） |

## 7. Checklist（主 Agent 自检，按轨道）

**轻轨（A）每次提交前**：

- `bash scripts/classify-change.sh` 已跑，受影响门禁集合已取得 → 该集合**逐条全绿**；
  （若集合含 `negative`：先提交再跑——其干净树守卫 exit 2，次序为「改 → 提交 → 复跑」，见 workflow.md §2.3）
- 若 `contract_check=1` → `bash scripts/check-contract-compat.sh` rc=0；
- `docs/tasks/fastlane.md` 已追加一行（含 commit 与受影响门禁）；
- 安全 / 资源类机械脚本绿；未改 `main` 直推（分支非 `main`）。

**发布门（B）通过前**：

- `docs/tasks/release-<版本>.md` 已按模板填写；
- `bash scripts/release-gate.sh` 输出 `failed=0`；`not_implemented` 已由业主明示接受；
- 独立评审（MANUAL 步）完成且无未决 finding；
- 本批期间定期全量门禁记录已附；覆盖率恢复硬阈值；
- 合并 / 打 tag 前已通读关联 Issue 全部评论；版本号已按 §5 递增；
- **标准源改动已 `sync` 且 `gate.sh standard` rc=0**；
- 合并后分支已删除（远端仅 `main` 与 `release/*`）。

## 8. 非交互与自动化

自动化与门禁一律只读启动；写操作需显式审批通道——细则见 [workflow.md](docs/agents/templates/workflow.md#9-非交互与自动化)。

使用中文回答用户的问题， 使用中文总结以及交付契约
还需要:
1. 写文案：文案要有自明性
2. 看方案 / 查问题时：基于我的认知背景，自明性地把方案讲清楚
3. 从会话中沉淀 Skill 时：正向描述每条规则，保持自明性，脱离当前会话上下文也能让新 AI 执行
