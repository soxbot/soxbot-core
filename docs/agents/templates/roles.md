# Sub-Agent 角色与模型

> 角色定义文件默认安装在用户级 `~/.pi/agent/agents/*.md`（**全项目生效**）；项目可用 `.pi/agents/*.md` 覆盖同名角色。本文件说明每个角色的职责、模型、权限边界与升级协议，是编排（谁做、谁审、谁不能兼任）的依据。
>
> **与轨道模型的关系**：角色挂载见 [workflow.md §6](workflow.md#6-角色挂载按轨道)。

## 1. 角色总表（按轨道挂载）

> **挂载原则**：角色随**轨道**启用，不随"每个 Issue"启用。
> **轻轨默认 0 子代理**（主 Agent 直接实现 + 跑受影响门禁）；
> 子代理只在**发布门**与**大设计讨论**出场。

| 角色 | 定义文件 | 模型 | 挂载轨道 | 是否可写 | 必须独立于 |
| ------ | ---------- | ------ | ------ | ---------- | ------------ |
| `issue-reviewer` | `.pi/agents/issue-reviewer.md` | **`jingyuan/glm-5.3`**（强制） | 发布门 / 大设计讨论（**按需**；轻轨不启用） | 否（只读） | 被评审对象的撰写者 |
| `coder` | `.pi/agents/coder.md` | 继承当前默认模型 | 轻轨（**可选**，默认 0）/ 发布门多任务 | 是（仅自己分支） | — |
| `test-acceptor` | `.pi/agents/test-acceptor.md` | **`jingyuan/glm-5.3`**（thinking: high） | 发布门 | 仅测试代码/测试基建 | **实现者** |
| `pr-reviewer` | `.pi/agents/pr-reviewer.md` | **`jingyuan/glm-5.3`**（thinking: high） | 发布门（可与 `test-acceptor` **合并为同一次评审**） | 否（只读） | PR 作者 |

内置角色（按需使用，不替代以上强制角色）：

| 内置 | 用途 |
| ------ | ------ |
| `scout` | 冷启动了解代码库：入口、数据流、风险点 |
| `researcher` | 外部事实调研（官方文档、规范、基准），需 pi-web-access |
| `oracle` | 决策有风险时的第二意见（只读、不改码） |
| `reviewer` | 轻量代码评审（`pr-reviewer` 不覆盖的临时场景） |
| `worker` | 无对应自定义角色时的通用实现兜底 |

## 2. 模型配置

- **评审类角色锁定 glm-5.3**：`issue-reviewer`、`test-acceptor`、`pr-reviewer` 的 frontmatter 均已写死 `model: jingyuan/glm-5.3`（后两者另加 `thinking: high`）。
  上述锁定**在角色被启用时生效**（即发布门 / 大设计讨论）；调用时不得覆盖为更弱模型。
- 仅 `coder` 继承当前会话默认模型；需要指定时在调用参数中传 `model: "provider/id"`，或修改对应 `.pi/agents/*.md` 的 frontmatter。
- 需要额外推理强度时使用 thinking 档位（`off/minimal/low/medium/high/xhigh/max`），如 `model: "jingyuan/glm-5.3:high"`。
- 模型不可用时的处理：**阻塞并报告业主**，不允许静默换模型继续（否则发布门评审失效）。

## 3. 权限边界（frontmatter `tools`）

| 角色 | 允许的工具 | 说明 |
| ------ | ------------ | ------ |
| `issue-reviewer` | `read, grep, find, ls, bash, contact_supervisor` | `bash` 仅用于 `gh issue view/comment`、`git log/show` 等只读命令 |
| `coder` | `read, edit, write, bash, grep, find, ls, contact_supervisor` | `bash` 可用于构建与测试；**禁止 `git push`** |
| `test-acceptor` | `read, edit, write, bash, grep, find, ls, contact_supervisor` | 改动范围限测试相关文件；产品代码缺陷需走修正闭环 |
| `pr-reviewer` | `read, grep, find, ls, bash, contact_supervisor` | `bash` 仅用于 `gh pr diff/view`、`git diff`、依赖审计等只读命令 |

共同约束：

- 子 Agent **不得** `git push`、不得创建/合并 PR、不得 `git push --force`、不得改写他人提交。
- 子 Agent **不得**修改 `AGENTS.md`、`docs/agents/**`、`.pi/agents/**`（流程与规则文件），除非任务明确要求。
- 需要联网核查（CVE、官方文档）的评审角色，可在启动时通过 `extensions` / `subagentOnlyExtensions` 传入 `pi-web-access`；未加载时以本地证据为准并如实标注"未联网核查"。

## 4. 升级（上报）协议

```mermaid
sequenceDiagram
    participant O as 业主
    participant M as 主 Agent
    participant C as 子 Agent

    C->>M: contact_supervisor(reason="need_decision", 问题+选项+建议)
    M->>O: 汇总提问（附上下文与影响）
    O->>M: 决策
    M->>C: subagent_supervisor(action="reply", replyTo, message)
    C->>C: 按决策继续
```

规则：

1. 子 Agent 遇到**产品/需求/取舍类**问题必须上报，禁止自行猜测。
2. 子 Agent 遇到**技术实现细节**问题可自主决策，但必须在产出中说明决策与理由。
3. 上报内容必须包含：背景、可选方案、各自影响、推荐项与理由。禁止只抛问题不给选项。
4. 主 Agent 必须在同一轮内处理 pending 请求（`subagent_supervisor({ action: "pending" })`），不得长期悬挂。
5. 评审类角色反馈的 `blocker`/`major` finding 不得被"忽略式通过"；如业主决定不修，须在任务台账 / Release Note 中记录决策与风险接受人。

## 5. 编排模式

| 场景 | 模式 |
| ------ | ------ |
| 轻轨日常改动 | **不派发子代理**（0 个）：主 Agent 直接实现 + 跑受影响门禁 |
| 发布门独立评审 | 单次 `subagent({ agent, task })`，可 `async: true`；`test-acceptor` 与 `pr-reviewer` **可合并为同一次独立评审**（仍须独立于实现者） |
| 大设计讨论 | 单次 `issue-reviewer`（只读） |
| 多任务并行实现 | 一次 workflow 调用：`runs.all([...])` 或分波次 `runs.run` + 依赖屏障 |
| 续评 | 修复后用 `runs.run(newKey, { resume: runId, task })` 续评；每个新 pass 用新 key |

编排细则见 [appendix/tuning.md §4](appendix/tuning.md#4-并行与编排派发子代理时)。

## 6. 角色扩展（未来）

新增角色时必须：

1. 在 `.pi/agents/` 增加定义文件，`advertise: true` 便于父 Agent 发现；
2. 在本文件登记职责、模型、权限边界、独立性要求；
3. 在 [workflow.md](workflow.md) 对应**轨道**声明执行者；
4. 同步更新项目根 `AGENTS.md` 的文档地图（如需；纯文本路径，不作相对链接）。
