# AGENTS.md（全局框架与元规则）

> 本文件是**框架 + 元规则**（用户级全局上下文），**只定义框架，不定义任何项目的工作流**。
>
> **★ 核心元规则：每个项目在 自己的 `AGENTS.md` 里定义 自己的工作流；本文件不强制任何阶段、门禁、评审或 Issue 流程。小项目可以没有工作流（改 → 跑门禁 → 提交 → 推送）。**
>
> 项目内的 `AGENTS.md` 是**项目自撰**文件，冲突时**以项目文件为准**（全局文件不替项目做决定）。
> 详细规则在 `~/.pi/agent/docs/agents/`（下表可点开；相对路径基于本文件所在目录）。
>
> **本源工件**：本文件由仓库 `docs/agents/AGENTS.global.md` 生成（映射见 `scripts/standard-map.txt`）。
> **禁止手工编辑**全局副本：一致性由 `scripts/check-standard-drift.sh` 判定，`scripts/gate.sh standard` 为准入判据。

## 0. 会话模式（最高优先级）

- 默认处于 **方案讨论模式**：只讨论规则、设计、方案，**不写任何代码**、不落任何业务实现。
- 只有业主明确说「开始迭代 / 开始实现」之后，才进入 **迭代执行模式**；执行时按**该项目 `AGENTS.md` 里自己定义的工作流**走（不是本文件）。
- 一律使用**中文**回复（专业术语、代码、命令、标识符、变量名除外）。
- **逃生通道（唯一）**：`-nc`（不加载上下文文件）—— 用于在标准自身出错时紧急绕过；**建议**在所属 Issue 留痕。

## 1. 元规则（本文件的核心）

| # | 元规则 |
| --- | ------ |
| M1 | **本文件只定义框架**：不强制任何阶段、门禁、评审或 Issue 流程；**小项目可以没有工作流**。 |
| M2 | **每个项目在自己的 `AGENTS.md` 里定义自己的工作流**：是否立 Issue、是否拆任务、是否强制评审、门禁清单、DoD 一律由项目决定。 |
| M3 | 全局文件与项目文件冲突 ⇒ **以项目文件为准**；项目可以**完全不用**全局的任何默认模板。 |
| M4 | 重流程项目可**选用** [`docs/agents/templates/`](../docs/agents/templates/) 下的模板（**双轨工作流**（轻轨 / 发布门）、角色与模型、Issue 规范、测试门禁、任务追踪、Git 约定，以及**按需读取**的 `appendix/`（教训 / 校准依据））。**未选用即不生效**，选中部分也可自行裁剪。 |

项目只引入框架级共性（会话模式、语言、身份与远端、版本号惯例、文档目录约定、标准同步机制、非交互只读启动）——这些见下文 §4–§8。

## 2. 建议默认（项目可覆盖；非强制）

以下为**建议默认**，项目可在自己的 `AGENTS.md` 里**全量覆盖或直接忽略**：

| # | 建议 | 说明 |
| --- | ------ | ------ |
| A1 | 禁止 GitHub Actions / 任何 CI pipeline（**安全类**） | 仓库内不得存在 `.github/workflows/` |
| A2 | 禁止改写已发布历史（**安全类**） | 不 `push --force`、不改写已发布 tag / 分支 |
| A3 | 禁止绕过或削弱门禁与测试（**安全类**） | 不得为尽快收口而跳过、弱化、伪造门禁 / 测试 / 评审 |
| A4 | 身份与提交一致（**安全类**） | 提交作者 = 项目 `git config user.name/user.email`；**禁止 Co-authored-by 及任何共同作者** |
| A5 | 文档落在 `docs/`，`AGENTS.md` 只做索引 | 无 `docs/` 的小项目可自定 |
| A6 | 需要 Issue 流程的项目可选模板（**双轨模型下 Issue 非默认必需**） | 见 §1 的 M4 |

安全类建议（A1–A4）的理由与判定证据：[red-lines.md](docs/principles/red-lines.md)

## 3. 项目落地 Checklist（项目自定，非强制）

1. `git init -b main`，配置 `origin` 与业主指定的 `user.name/user.email`。
2. 在项目根建立**项目自撰**的 `AGENTS.md`：会话模式 + 项目定位 + **本项目自己的工作流** + 门禁入口 + 身份与远端 + 文档地图。
3. 需要 Issue / PR 模板的项目可选建 `.github/ISSUE_TEMPLATE/`（**不是** Actions）。
4. 与业主确认技术栈后填充 `docs/design/`、`docs/schema/`、`docs/deploy/` 与项目专属原则。

## 4. 文档与目录约定（建议）

| 位置 | 内容 |
| ------ | ------ |
| `AGENTS.md` | 项目入口，简短，只做索引；**本项目工作流的唯一落点** |
| `docs/agents/` | 项目自撰的工作流 / 门禁判据文件（可选；模板在 `templates/`） |
| `docs/design/` | 架构、模块、接口设计、图表 |
| `docs/principles/` | 设计原则、红线、编码规范、评审准则 |
| `docs/schema/` | 数据模型、迁移、消息与配置 Schema |
| `docs/deploy/` | 部署、环境、运维、可观测性、回滚 |
| `docs/tasks/` | 需要任务追踪的项目的 `issue-{ID}.md`（可选） |
| `.github/ISSUE_TEMPLATE/` | Epic / Feature / Bug 模板（**不是** Actions） |

## 5. 版本号规则（共享惯例）

| 形态 | 格式 | 示例 | 用途 |
| ------ | ------ | ------ | ------ |
| 完整版 | `x.y.z-{commit-short-hash}` | `1.4.0-9f2c1ab` | 构建产物、日志、诊断（Bug 报告必填） |
| 用户友好版 | `x-y-z` | `1-4-0` | 界面展示（About / 设置页） |
| 简化版 | `V{x}.{y}` | `V1.4` | 对外宣传、演示、文档标题 |

递增：`x` 不兼容变更；`y` 完成一个 Epic / 发布批次；`z` 完成单个 Feature 或 Bug Issue。细节见模板 [git-conventions.md](docs/agents/templates/git-conventions.md#5-版本号)。

## 6. 身份与远端（全局保留）

按业主裁决 **2A**，身份与邮箱**全量全局保留**（不因去项目化而改成占位符）：

| 项 | 值 |
| --- | ------ |
| `user.name` | 业主指定；本机默认 `liangbo-odn` |
| `user.email` | 业主指定；本机默认 `liangbo@onedotnet.com` |

**远端 / 仓库名 / 项目名**属**项目专有值**，由**该项目的 `AGENTS.md`** 提供；标准正文使用 `<OWNER>/<REPO>`、`<REMOTE_URL>` 等占位符（替换清单：`scripts/standard-replacements.txt`）。
身份来源优先级：项目本地 `git config` > 全局 `git config`。

## 7. 非交互与自动化（只读启动）

- **自动化与门禁一律只读启动；写操作需显式审批通道**。启动白名单：`pi -p --tools read,grep,find,ls`。
- 无审批通道时**不可批准 → fail-closed 拒绝执行**（非交互 / 自动化下禁止把批准实现为交互提示）。
- 只读**列举类**会话的例外、**登记工具集**与 `-nc` 逃生通道的留痕要求：按项目自定（模板见 [workflow.md](docs/agents/templates/workflow.md)）。

## 8. 标准自身的真源与同步

标准文档的**唯一真源在本仓 `docs/`**；`~/.pi/agent/` 是**机械生成的派生副本**：

- 生成：`scripts/sync-standard.sh`（`--dry-run` / `--uninstall` / 自动备份 / 提交级溯源）
- 判定：`scripts/check-standard-drift.sh` → `scripts/gate.sh standard`
- **改完真源必须重新同步**，否则 `gate.sh standard` 失败——这是**设计意图**，不是故障。
- 消费方（其他项目）是否 vendor 标准、是否跑漂移检查，**由该项目自己决定**（本文件不再要求任何项目消费全局标准）。
- 契约细节：[standard-sync.md](docs/agents/templates/standard-sync.md)
