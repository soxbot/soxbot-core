# 文档总索引（docs/）

本项目所有文档都放在 `docs/` 下。`AGENTS.md` 只做入口索引，**细节一律写在这里**。

## 目录结构

| 目录 | 用途 | 状态 |
| ------ | ------ | ------ |
| [agents/](agents/) | 全局框架真源 `AGENTS.global.md` + [`templates/`](agents/templates/)（通用工作流模板：角色、Issue 规范、测试门禁、任务追踪、Git 约定） | 已建立 |
| [design/](design/) | 架构设计、模块设计、接口设计、关键时序与状态机；[decisions/](design/decisions/README.md) 为架构决策记录（ADR） | ADR 已建立，其余待填充 |
| [design/product/](design/product/README.md) | **产品设计**：术语表、CLI/TUI 契约、主流程与交付契约、画像、入口职责、角色矩阵 | 已建立 |
| [principles/](principles/) | 设计原则、红线与禁止事项、编码规范、评审准则 | 部分建立 |
| [schema/](schema/) | 数据模型、数据库/消息/配置 Schema 与迁移说明 | 待填充 |
| [deploy/](deploy/) | 部署架构、环境说明、运维手册、可观测性与回滚预案（现含 [platform-matrix.md](deploy/platform-matrix.md) 三平台产物矩阵） |
| [research/](research/README.md) | **竞品研究**：外部产品深研 + soxbot 差距分析与引入决议（首份：[deepseek-harness-subagent.md](research/deepseek-harness-subagent.md) / [deepseek-harness-agent-loop.md](research/deepseek-harness-agent-loop.md) / [deepseek-harness-orchestration-planes.md](research/deepseek-harness-orchestration-planes.md)，Issue #200） |
| [tasks/](tasks/) | 每个 Issue 一份任务追踪文档 `issue-{ID}.md` | 已建立 |

仓库级模板（**非 GitHub Actions**）：`../.github/ISSUE_TEMPLATE/`（epic / feature / bug）、`../.github/pull_request_template.md`。

> 本套工作流的**唯一真源在本仓 `docs/`**；用户级全局位置（`~/.pi/agent/AGENTS.md`、`docs/agents/`、`docs/principles/`、`agents/`）是**机械生成的派生副本**。
> 生成：`scripts/sync-standard.sh`；**一致性判定**：`scripts/check-standard-drift.sh` → `scripts/gate.sh standard`（**drift-check 为准入判据**）。
> 改完真源必须重新同步，否则 `gate.sh standard` 失败——这是**设计意图**。契约见 [agents/standard-sync.md](agents/standard-sync.md)。

## agents/ 文档清单

| 文档 | 内容 |
| ------ | ------ |
| [workflow.md](agents/workflow.md) | **标准工作流 S0–S8**：阶段、门禁、失败处理、并行编排、交付物 |
| [roles.md](agents/roles.md) | Sub-Agent 角色定义、模型配置、权限边界、升级（上报）协议 |
| [issue-guide.md](agents/issue-guide.md) | Issue 分类判定、必填章节、Epic/Feature/Bug 模板、图表规范、评审报告格式 |
| [testing-gates.md](agents/testing-gates.md) | 验收测试门禁清单、单测覆盖率要求、验收品质维度与 A/B/C/D 评分、扣分机制 |
| [gate-judgment-audit.md](agents/gate-judgment-audit.md) | **门禁判定提取面审计表**（Issue #69/TG-1b）：九族 F1–F9 判定语义与正则、四项自证证据、差异登记、§4.6 空边界结论 |
| [task-tracking.md](agents/task-tracking.md) | `docs/tasks/issue-{ID}.md` 结构、状态机、依赖与并行度规则 |
| [git-conventions.md](agents/git-conventions.md) | 分支、Commit、PR、Merge、版本号与 Tag 规则 |

## 文档编写约定

1. 目录内必须有 `README.md` 作为索引；新增文档必须登记到索引与 [AGENTS.md](../AGENTS.md#3-文档地图)。
2. 文件名使用小写 kebab-case；中文正文，专业术语保留英文。
3. 图表优先使用 Mermaid（可直接在 GitHub Issue/PR 中渲染）；复杂架构图可生成独立 HTML（见 [issue-guide.md](agents/issue-guide.md#图表规范)）。
4. 任何"临时决定"必须落文档，不允许只存在于会话上下文中。
