# AGENTS.md（全局标准工作流）

> 本文件是**所有项目**的通用工作流标准（用户级全局上下文）。项目内的 `AGENTS.md` 只做项目落地与索引，冲突时以项目文件为准，但**阶段与门禁不得裁剪**。
> 详细规则在 `~/.pi/agent/docs/agents/`（下表可点开；相对路径基于本文件所在目录）。
>
> **本源工件**：本文件由仓库 `docs/agents/AGENTS.global.md` 生成（映射见 `scripts/standard-map.txt`）。
> **禁止手工编辑**全局副本：一致性由 `scripts/check-standard-drift.sh` 判定，`scripts/gate.sh standard` 为准入判据。

## 0. 会话模式（最高优先级）

- 默认处于 **方案讨论模式**：只讨论规则、设计、方案，**不写任何代码**、不落任何业务实现。
- 只有业主明确说「开始迭代 / 开始实现」之后，才进入 **迭代执行模式**，并按本文件第 2 节工作流执行。
- 一律使用**中文**回复（专业术语、代码、命令、标识符、变量名除外）。
- **每次会话开始**：先执行 `gh issue list --state open` 检查 open Issue；发现孤儿/半成品 Issue 先向业主报告并提处理建议（铁律 R7）。
- **逃生通道（唯一）**：`-nc`（不加载上下文文件）—— 用于在标准自身出错时紧急绕过。**使用时必须在关联 Issue 留痕**；未留痕的 `-nc` 视为绕过流程。

## 1. 铁律（违反即流程事故）

| # | 规则 |
| --- | ------ |
| R1 | **禁止 GitHub Actions / 任何 CI pipeline**；仓库内不得存在 `.github/workflows/`，门禁只能本地或自建 runner 执行 |
| R2 | **禁止 Co-authored-by 及任何共同作者**；提交身份必须与业主指定的 `git config user.name/user.email` 一致 |
| R3 | **禁止为尽快收口而跳过、弱化、伪造门禁/测试/评审**；发现即按评分机制扣分 |
| R4 | **无 Issue 不动代码**：每个改动先有 GitHub Issue（epic / feature / bug） |
| R5 | 远端唯一真相是 GitHub Issue/PR，本地唯一真相是 `docs/tasks/issue-{ID}.md`，两者必须同步 |
| R6 | 文档全部位于 `docs/`；`AGENTS.md` 只做索引，细节写进 `docs/agents/` |
| R7 | **Issue 必须闭合**：做完即关；业主决定丢弃的立即关闭并注明原因；**不允许孤儿 Issue，不允许做一半的 Issue**；**每次会话开始先检查 open Issue**（详 [issue-guide](docs/agents/issue-guide.md#9-issue-生命周期与关闭纪律)） |

全文与判定证据：[red-lines.md](docs/principles/red-lines.md)

## 2. 标准工作流（S0 → S8）

| 阶段 | 名称 | 执行者 | 门禁（不通过则阻塞） |
| ------ | ------ | -------- | ---------------------- |
| S0 | 需求讨论 | 业主 + 主 Agent | 业主认可方向；未说"开始迭代"前不落码 |
| S1 | 立案 | 主 Agent | Issue 必填章节齐全（设计 + 测试计划 + 图表） |
| S2 | Issue 评审 | `issue-reviewer`（**glm-5.3**） | 无未决 blocker/major；待定事项已提问 |
| S3 | 业主过审 | 业主 | 业主明确批准（图文并茂总结已贴 Issue） |
| S4 | 测试门禁 + 任务拆分 | 主 Agent | 门禁可执行、AC 可追溯、`docs/tasks/issue-{ID}.md` 已建 |
| S5 | 并行实现 | `coder` × N | 单测全绿、覆盖 ≥95%、AC 全覆盖、Issue 报告已更新 |
| S6 | 验收测试 | `test-acceptor` | **评级 ≥ B**、无未修缺陷、无投机取巧 |
| S7 | PR 评审 | `pr-reviewer` | 无未决 finding（含安全与资源隐患） |
| S8 | 合并归档 | 主 Agent | PR 干净、**合并前已通读关联 Issue 全部评论**、文档与版本号已更新、Issue 已关闭 |

完整定义（阶段输入/产出、失败回流、并行编排）：[workflow.md](docs/agents/workflow.md)

## 3. 角色与模型

| 角色 | 定义（用户级） | 模型 | 独立性要求 |
| ------ | ---------------- | ------ | ------------ |
| `issue-reviewer` | `~/.pi/agent/agents/issue-reviewer.md` | **`jingyuan/glm-5.3`（强制）** | 独立于 Issue 撰写者 |
| `coder` | `~/.pi/agent/agents/coder.md` | 继承默认 | — |
| `test-acceptor` | `~/.pi/agent/agents/test-acceptor.md` | **`jingyuan/glm-5.3`（强制）** | **不得是实现者本人** |
| `pr-reviewer` | `~/.pi/agent/agents/pr-reviewer.md` | **`jingyuan/glm-5.3`（强制）** | 独立于 PR 作者 |

项目可用 `.pi/agents/*.md` 覆盖同名角色。角色详情、权限边界与 `contact_supervisor` 上报协议：[roles.md](docs/agents/roles.md)

## 4. 身份与远端（2A：**全局保留**）

按业主裁决 **2A**，身份与邮箱**全量全局保留**（不因去项目化而改成占位符）：

| 项 | 值 |
| --- | --- |
| `user.name` | 业主指定；本机默认 `liangbo-odn` |
| `user.email` | 业主指定；本机默认 `liangbo@onedotnet.com` |

**远端 / 仓库名 / 项目名**属**项目专有值**，由**该项目的 `AGENTS.md`** 提供；标准正文使用 `<OWNER>/<REPO>`、`<REMOTE_URL>` 等占位符（替换清单：`scripts/standard-replacements.txt`）。
身份来源优先级：项目本地 `git config` > 全局 `git config`。详见 [git-conventions.md](docs/agents/git-conventions.md#1-身份与远端)

## 5. 文档与目录约定（项目侧）

| 位置 | 内容 |
| ------ | ------ |
| `AGENTS.md` | 项目入口，简短，只做索引 |
| `docs/agents/` | 工作流、角色、Issue 规范、测试门禁、任务追踪、Git 约定 |
| `docs/design/` | 架构、模块、接口设计、图表（`diagrams/issue-{ID}/`） |
| `docs/principles/` | 设计原则、红线、编码规范、评审准则 |
| `docs/schema/` | 数据模型、迁移、消息与配置 Schema |
| `docs/deploy/` | 部署、环境、运维、可观测性、回滚 |
| `docs/tasks/` | 每个 Issue 一份 `issue-{ID}.md` 追踪文件 |
| `.github/ISSUE_TEMPLATE/` | Epic / Feature / Bug 模板（**不是** Actions） |

## 6. 版本号规则

| 形态 | 格式 | 示例 | 用途 |
| ------ | ------ | ------ | ------ |
| 完整版 | `x.y.z-{commit-short-hash}` | `1.4.0-9f2c1ab` | 构建产物、日志、诊断（Bug 报告必填） |
| 用户友好版 | `x-y-z` | `1-4-0` | 界面展示（About / 设置页） |
| 简化版 | `V{x}.{y}` | `V1.4` | 对外宣传、演示、文档标题 |

递增：`x` 不兼容变更；`y` 完成一个 Epic / 发布批次；`z` 完成单个 Feature 或 Bug Issue。详见 [git-conventions.md](docs/agents/git-conventions.md#5-版本号)

## 7. 评分机制（每个 Issue 满分 100）

| 事件 | 扣分 |
| ------ | ------ |
| S5 实现阶段投机取巧/绕过流程（每次） | −10 |
| S6 验收阶段投机取巧/降低要求换通过（每次） | −30 |
| 伪造测试报告/覆盖率/隐藏失败 | −30 并按流程事故升级 |

验收评级 A ≥ 90 / B 80–89 / C 70–79 / D < 70；**评级 < B 不得进入 S7**。详见 [testing-gates.md](docs/agents/testing-gates.md)

## 8. 新项目落地 Checklist（主 Agent 必做）

1. `git init -b main`，配置 `origin` 与业主指定的 `user.name/user.email`。
2. 在项目根建立 `AGENTS.md`（**项目增量 + 引用**：远端/身份/项目名/会话模式；通用条款正文引用全局标准，不重复）。
3. 建立 `.github/ISSUE_TEMPLATE/`（epic/feature/bug）与 PR 模板。
4. 与业主确认技术栈后，填充 `docs/design/`、`docs/schema/`、`docs/deploy/` 与项目专属原则。
5. 完成上述步骤后，才从 S0 开始第一个正式 Issue。

## 9. 标准自身的真源与同步

标准文档的**唯一真源在本仓 `docs/`**；`~/.pi/agent/` 是**机械生成的派生副本**：

- 生成：`scripts/sync-standard.sh`（`--dry-run` / `--uninstall` / 自动备份 / 提交级溯源）
- 判定：`scripts/check-standard-drift.sh` → `scripts/gate.sh standard`
- **改完真源必须重新同步**，否则 `gate.sh standard` 失败——这是**设计意图**，不是故障。
- 契约细节：[standard-sync.md](docs/agents/standard-sync.md)

## 10. 非交互与自动化（只读启动）

- **自动化与门禁一律只读启动；写操作需显式审批通道**。启动白名单：`pi -p --tools read,grep,find,ls`。
- 无审批通道时**不可批准 → fail-closed 拒绝执行**（非交互/自动化下禁止把批准实现为交互提示）。只读**列举类**会话的例外与**登记工具集**、逃生 `-nc` 的留痕要求，以及 `AC-D1..AC-D5` 的机械判据，见 [workflow.md](docs/agents/workflow.md) 的「非交互与自动化」一节。
