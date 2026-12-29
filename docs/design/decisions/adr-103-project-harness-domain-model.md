# ADR-103：Project Harness 领域模型——Workspace / Project / Thread / Session / Memory 的边界与状态机

- 状态：Accepted（2026-12-29）
- 关联：Epic #229 T2；事实依据 `docs/research/issue-229-claude-project-harness.md`（T1）；修订 `docs/tasks/issue-229.md` §1 的对齐结论（采纳 §3 推断的裁定结果，不推翻文章事实）
- 轨道：轻轨（纯设计文档，不改业务代码）

## 背景

文章《Claude Project: Harness 设计的巅峰》描述的是一套减少人类注意力负担的 Harness：
Channel 承载消息/线程/配置/共享记忆，Coordinator 唯一对人，Thread 跨 Turn 持续，Wake 唤醒
Turn，`post_message`/`no_reply_needed` 显式结束 Turn，Project Memory 以主题文档 + OCC 共享。

T1 实测：21 条文章主张 0 条有等价实现；相邻能力（`Task`、`ConstraintStore`、
`memory_dream`、`lane_c_allowed`、journal/compact）语义均不同。直接实现会把「有基础」误读成
「能复用」，并把讨论评论里的推断误当文章事实。

本 ADR 把评论推断逐条裁定为决定，固化：① 四层边界与归属；② Coordinator / Turn / Wake /
Relay 的职责与状态机；③ 三层 Memory、提升路径与 OCC；④ 与现有代码的映射（哪些复用、哪些
保持不动、哪些另建）。T3–T11 的实现均以本 ADR 为准；与本 ADR 冲突的实现不得合入。

## 决定

### 1. 四层边界（采纳评论推断 1，修正台账 §1 的 Channel 命名）

```text
Workspace
├── Project A
│   ├── Coordinator（职责，非 Thread；V1 不常驻，每次由请求 / Relay / Wake 唤醒一个 Coordinator Session）
│   ├── Thread 1 ── Primary Session + Child Sessions（只读，经 Relay 返回结果）
│   ├── Thread 2 ── Primary Session
│   └── Project Memory（主题文档 + OCC）
└── Project B
```

- **Workspace** = 资源与权限边界：文件系统、仓库、worktree、工具、sandbox、approval。
  现有代码对应：`SessionMeta.cwd`（`session/model.rs:202`）只是「会话所属工作区」，
  不构成边界；Workspace 边界由现有 sandbox/approval/sensitive 闸门执行，本 ADR 不改其语义。
- **Project** = 认知边界：instructions、knowledge、threads、Project Memory、继承策略。
  归属规则：① Project 默认隔离——默认不能互相读取 instructions、memory、Thread 历史、
  私有 knowledge；② V1 一个 Project 默认绑定一个主 Workspace，跨 Workspace 访问必须显式授权；
  ③ 文件存在于 Workspace 中不自动成为 Project knowledge。
- **Thread** = 任务的持续生命周期：保存原始意图、进度、状态、事件、阻塞、结果。
  Thread 身份跨 Session 存续；Session 结束 ≠ Thread 完成。
- **Session** = 一次具体的 Agent 执行上下文：prompt、模型运行状态、工具调用、journal、
  checkpoint。Session 可 resume、fork、compact 或重建，不能成为唯一事实源。

**裁定（不采纳）**：`Task`（`tasks/model.rs:183`）不是 Thread。理由：`anchored_by` 是一任务
一会话锚定、文件型 frontmatter 模型，与「Thread 跨 Session 持续、由 Coordinator 派发」
的生命周期冲突；Thread 是新一等模型，`Task` 保持原用途（任务板），两者不互转、不改名。

### 2. Coordinator、Turn、Wake、Relay（采纳评论推断 2）

- **Coordinator**：Project 级协调职责，不是普通 Thread，不拥有 Thread 生命周期。
  职责：接收新请求、判新建或继续 Thread、拆分任务并启动/恢复 Worker Session、监听 Thread
  状态、接收 Relay 结果、判断是否需要用户介入、汇总并通知 `Needs you / Finished / Failed`。
- **Turn**：Session 内的一轮执行（输入事件 → 装配上下文 → 模型推理 → 工具调用 → 结果 /
  新事件 / 等待状态）。Turn 结束只表示这一轮执行结束，下一状态必须显式落入：
  `继续执行` / `等待 Wake` / `等待用户` / `已完成` / `失败` / `取消`（六态，见 §4）。
- **Wake**：让 Thread 在未来条件满足时重新获得执行机会的调度记录，不是执行上下文。
  V1 至少实现一种：Time Limit Wake（到时唤醒，含预算与最大次数）、Quiet Wake（用户无新
  消息时继续推进，须有时间预算、最大次数、取消、审计）、Catch-up Wake（用户回来时汇总）。
  Wake 触发后由调度器根据 Thread 状态创建或恢复 Session；`Wake triggered` ≠
  `Thread resumed successfully`。
- **Relay**：Thread 之间传递结果或请求的机制，目标是 Thread 而不是具体 Session。
  至少表达 `source_thread`、`target_thread`、`message`、`event_type`、`correlation_id`、
  `requires_reply`、`provenance`。需要继续处理用 `post_message` 语义；只记录、不需要对方
  再次执行用 `no_reply_needed` 语义，避免无限互相唤醒。`Relay delivered` ≠ 目标 Thread 已处理。

**裁定（不采纳）**：Coordinator V1 不常驻；不引入 Hearthbot MCP 服务（文章 F20）。本地优先
实现：Coordinator 职责由运行时在 Project 内按需唤醒 Coordinator Session 执行；项目协作工具
走本地工具面，不走 MCP server。`no_reply_needed` 的四个原因值（文章 F7）已于 T6 取证：
正文块只放了 `atomic` 占位符，取值实际在 `article.content.entityMap` 的 `MARKDOWN` 实体里，
即 `nothing_to_add` / `not_for_me` / `asked_to_be_quiet` / `holding_updates`
（仅 `holding_updates` 有「之后重新唤醒」副作用，且文中明述）。

### 3. 并行 Session 与三层 Memory（采纳评论推断 3、4）

- **Primary / Child**：一个 Thread 至多一个 active Primary Session；Child Session 只读
  （调查 / 测试 / 审查 / 实验），经 Relay 返回结果，不能直接结束 Thread 或覆盖 Thread
  主状态；只有 Primary Session / Coordinator 能改变 Thread 主状态；不支持多个 Primary
  同时运行；不允许多个 Session 无条件写同一 worktree 或同一条 Memory。
  有不同完成标准、失败处理、权限边界或独立生命周期的工作单元应拆成多个 Thread。
- **三层 Memory**：Project Memory（跨 Thread 可复用的长期事实、架构决策、稳定约束、已确认
  项目知识；不直接写 Session 上下文、未验证猜测、临时调试输出、单 Thread 待办、无来源结论）；
  Thread Memory（单个任务的持续状态：original intent、当前状态、已完成、决策、阻塞、
  pending actions、next action、结果；支持跨 Session 继续，不自动升级为 Project Memory）；
  Session Memory（一次执行的临时工作台：当前 prompt、工具结果、临时推理、未确认假设；
  经 journal + checkpoint 部分持久化，不成为长期事实源）。
- **提升路径**（窄 → 宽，逐级）：`Session observation → Thread Memory → Project Memory
  candidate →（审核）→ Project Memory`。禁止从 Session 自动泄漏到 Project。
- **读取规则**：`confirmed` / `validated` 可进普通上下文；`candidate` 只进审核 / Coordinator
  上下文；`disputed` 显式展示冲突；`stale` 默认不注入，必要时作历史参考；`superseded`
  保留审计、不作当前事实。
- **Memory 记录字段**（至少）：`project_id`、`topic`、`summary`、`content`、`source_refs`、
  `provenance`、`confidence`、`status`、`version`、`created_at`、`updated_at`、`updated_by`。
  状态集：`candidate` / `validated` / `confirmed` / `stale` / `superseded` / `disputed` / `rejected`。
  变更事件至少保留：`propose / validate / confirm / update / supersede / mark_stale /
  reject / dispute / resolve`。
- **OCC**：正式写入必须同时经过 Project 权限校验、topic 写入范围校验、provenance 检查、
  状态转移检查、`if_version` 校验。三类版本：`entry_version`（单条 OCC 版本）、
  `project_memory_revision`（Project Memory 全局修订号）、`source_version`（来源文件 /
  commit / Thread 版本）。冲突处理：重新读取 → 比较旧版本 / 新版本 / candidate →
  字段无冲突则以最新版本重提交合并结果；语义冲突则标 `disputed` 交 Coordinator 或用户。
  风险分级：低风险且机械验证 / 权威文档已明确的事实可自动确认；中风险设计归纳先写
  `candidate` 等 Coordinator；涉及权限、安全、数据保留、外部系统、Project 级模型或工具
  策略的须用户确认。职责：Worker 发现、Primary 归纳、Coordinator 项目级收口。
- **Compact 边界**（采纳评论推断，文章无此段）：Compact 只重新组织 Session 上下文，
  不改变 Thread 真实状态，不把未验证推测变成事实；摘要须区分 confirmed facts /
  observations / hypotheses / decisions / pending actions / unresolved conflicts，并保留
  原始意图、当前状态、已确认决策、未完成动作、阻塞与等待条件、关键来源、Workspace /
  branch / worktree / changed files / artifacts。Session 失败 ≠ Thread 失败，按失败类型决定
  重试 / 换模型 / 等待用户 / 标记 Thread failed；未完成的副作用工具调用不盲目重试。

### 4. 状态机（T4 的契约先行，AC-4 的前置）

每个非终态必须有可达的迁往终态路径，并有测试断言出口存在（AGENTS.md §7 判例）。

**Turn 终态**：`继续执行` / `等待 Wake` / `等待用户` / `已完成` / `失败` / `取消`。
`等待 Wake` 与 `等待用户` 是非终态：前者由 Wake 触发新 Turn，后者由用户消息触发新 Turn；
二者均须记录等待条件与超时（无超时即孤儿，T5 守卫）。

**Thread 状态**：`open`（已创建、未派发）→ `active`（Primary Session 执行中）→
`waiting`（等待 Wake / 等待用户 / 等待 Relay 回复）→ `active`（被唤醒）→
`completed` / `failed` / `cancelled`（终态）。`open` 可直接 `cancelled`；`waiting` 超时
未唤醒转 `failed`（原因：Wake 超时），不得静默停留。

**Session 状态**：复用现有 `SessionStatus`（Active/Archived）与 `RunState`
（Queued/Running/Completed/Cancelled/Failed/Interrupted）——Session 层不新增状态枚举；
Thread 与 Session 的状态**不得互推**：Session `Completed` 不把 Thread 标 `completed`，
Thread `waiting` 不把 Session 标 `Archived`。

### 5. 现有代码映射（裁定哪些保持不动）

| 概念 | 裁定 | 理由 |
|---|---|---|
| `ConstraintStore` / `LearnedConstraint` | **保持不动**：仍是全局 Agent Learning Store（`<soxbot_home>/constraints.json`，无 `project_id`/`thread_id`） | 语义是失败结算蒸馏出的行为约束，不是 Project 事实；改名即误导。未来只允许 `LearnedConstraint → 审核、归纳 → Project Memory candidate`，不允许自动升级 |
| `memory_dream` | **保持不动**：仍是离线复核治理流程 | `review`/`plan_apply`/`commit_plan` 的 keep/rewrite/drop 思想可抽象为 `MemoryReviewEngine`（`ConstraintReview` / `ProjectMemoryReview`），但不把 `memory_dream` 本身改造成 Memory Store |
| `lane_c_allowed` | **保持不动**：仍是 Session 级授权记忆 | 只表达当前会话对具体命令的授权选择；不代表用户/ Project/ 其他 Thread/ 其他 Workspace 永远允许。Project 级授权另建 `ProjectApprovalPolicy`，不提升 Lane C |
| journal / compact | **保持不动**：Session 审计与上下文压缩 | Thread Memory 是恢复的事实基线，Journal 是执行记录，Checkpoint 是恢复索引；三者分层不合并。恢复流程：读 Thread 状态 → 查 Primary Session 与执行租约 → 读 Thread Memory → 读最近有效 Checkpoint → 补 Journal 摘要 → 合并 Wake/Relay → 创建或恢复 Session → 新 Turn |
| `Task` / `TaskStore` | **保持不动**：任务板原用途 | 见 §1 裁定；Thread 是新模型 |
| 审批 / sandbox / sensitive / blast_radius | **保持不动**：唯一安全闸门 | Project 级策略只能收紧，不能绕过；T9 覆盖矩阵按此核对 |

### 6. 持久化边界

- Project / Thread / Thread Memory / Project Memory / Wake / Relay 是新持久化面，存储格式与
  迁移策略在 T8/T9 定案前不写代码；旧 session/config/journal 必须可读，迁移失败保留原数据
  并 fail-closed（AC-9）。—— 判定层已定（见下），**磁盘格式与库表改动仍未定**：
  T8（ADR-110）与 T9（ADR-111）均只落纯判定层，不建库、不改 `SessionMeta` / DB schema v3。
- Project Memory 文档粒度与大小上限（文章记录值：主题唯一、≤4 KB、description <80 字符）
  在 T8 按本 ADR §3 的字段集重新裁定数值 —— 已裁定，见
  [adr-110](adr-110-project-memory-judgment-layer.md)：主题唯一（`(project_id, topic)`
  唯一键，更新不新增条目）、阈值收进可注入的 `MemoryLimits`（默认仍为文章记录值
  4096 字节 / 80 字符，description 严格小于、按字符计）；版本令牌 12 位十六进制；
  七态状态机 + 读取规则 + 信任边界 + 确认策略 + 冲突解决三岔。
- 通知分类（Needs you / Finished / Failed）、在场三态（Active Conversation / Present /
  Away）与时间阈值（文章记录值：1 分钟 / 30 分钟）在 T6 重新裁定 —— 已裁定，见
  [adr-108](adr-108-notification-classification-and-presence.md)：三类封闭集、三态判据、
  阈值收进可注入的 `NotificationThresholds`（默认仍为文章记录值 1 分钟 / 30 分钟）、
  `decide` 的 Silent/Report/Hold 决策与理由码。

## 后果

- T3–T11 的实现全部以本 ADR 为契约先行：先有模型与状态机测试，再有代码。
- `docs/tasks/issue-229.md` §1 的「Project → Coordinator → Thread → Session/Turn」链路
  保留，但术语统一为本 ADR 的 Workspace/Project/Thread/Session；Channel 概念并入 Project
  （文章 Glossary 的 Channel 即本 ADR 的 Project；Workspace 是文章未单列的资源边界层）。
- 明确不做：Claude 服务端兼容、云端同步、团队/组织共享、完整 GUI Project 管理器、
  Coordinator 常驻、Hearthbot MCP 服务、ConstraintStore 改名、Lane C 提升。
- 已闭环（T6）：`no_reply_needed` 四个原因值的原文取证（ADR-107）；通知阈值已裁定
  （ADR-108，默认采纳 1 分钟 / 30 分钟并收进可注入结构体）。已闭环（T8）：Memory 大小上限
  与 description 限制已裁定（ADR-110，默认采纳 4 KB / 80 字符并收进可注入的
  `MemoryLimits`，description 严格小于）。已闭环（T9）：Session 归属与策略继承的判定表
  （ADR-111：`SessionBinding` 未归属形态、同 Thread 至多一个 active Primary、四层×四类
  策略矩阵——model/role 最具体优先、tools 逐层收紧、approval 取最严；旧会话迁移不猜 Project）。
- 已闭环（#230 落盘面）：**存储载体与库表改动已裁定**（ADR-115）——`index.db` schema
  v3→v4 纯加 `project_memory` 与 `session_bindings` 两表（`sessions` 一字未改），判定仍只有
  一处（落盘面调判定层函数），OCC 令牌换真 SHA-256，旧会话登记为未归属（幂等/不猜）。
- 尚未定：T10 的 CLI/TUI 接线面（#231：`/view-prompt`、`/project` 斜杠、`WakeRecord` 生成、
  `sweep_wait::Escalate` → `classify`）。
