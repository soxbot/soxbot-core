# Claude Project Harness 事实与代码证据矩阵（Epic #229 · T1）

> 目的：把文章里的每条主张和仓库里的每个能力逐一对齐，区分「文章事实」「代码现状」「设计推断」三类，
> 未实现项一律标红。只做对账，不做设计决策（设计决策见 ADR-103）。
> 验收：AC-1（事实可追溯）—— 每行可回到文章段落或仓库路径。

## 材料与版本凭证

- 文章：Ludamn《Claude Project: Harness 设计的巅峰》X Article `2137523689675698177`（2026-12-28），
  通过 `https://api.fxtwitter.com/status/2137524128374784121` 取得正文（151 段结构化 blocks，本地固化于 `/tmp/article-229.txt`，本文引文逐段核对）。
- 文章自述边界：基于「社区逆向资料」拆解，非 Anthropic 官方文档。**凡文章引用的提示词原文（blockquote）只能证明「逆向材料如此记录」，不能证明 Anthropic 当前生产如此**；凡文章给出的数值（4 KB、80 字符、10 分钟、1 分钟、30 分钟）同理按「逆向材料记录值」对待，实现时必须重新裁定。
- 代码现状：以仓库 HEAD `29ba2ef0` 为准；引用均经 `grep` 实测定位，未凭印象。

## 1. 文章主张 × 代码现状矩阵

图例：🟢 已有等价能力；🟡 有部分基础但语义不同；🔴 未实现（缺口）。

| # | 文章主张（段落） | 文章证据（引文） | 代码现状（实测路径） | 判定 |
|---|---|---|---|---|
| F1 | 术语：Channel / Coordinator / Thread / Session / Message / Turn / Wake / Relay / Hearthbot / Project Memory / Overview | Glossary（12 项定义） | 无 Project/Channel/Coordinator/Thread 一等模型；`SessionMeta`（`crates/core/src/session/model.rs:189`）只有 id/title/status/时间戳/`cwd`；`Task`（`crates/core/src/tasks/model.rs:183`）是文件型任务模型（`T-0001`） | 🔴 |
| F2 | 用户只和 Coordinator 对话，Coordinator 输出经 `post_message` 工具而非 LLM output | 「节省人类上下文」首段 + 「通过工具而非 LLM output」 | 无 `post_message`；`RunEvent`（`crates/core/src/agent/events.rs:125`）是内部事件流，TUI 直接渲染模型输出 | 🔴 |
| F3 | Coordinator 给 Thread 发消息时引用用户原始消息，Thread 可回读原会话提取语义 | 「如何避免『原意丢失』」 | `DelegateTask`（`crates/core/src/agent/delegate.rs:35`）只携带 goal 文本；无原始消息引用、无回读工具 | 🔴 |
| F4 | Turn 结束靠 `post_message(last_message)` 或 `no_reply_needed` 显式声明；沉默也需原因 | 「如何防止一个任务『死掉』」 | Run 终态由 `RunState`（`session/model.rs:73`：Queued/Running/Completed/Cancelled/Failed/Interrupted）判定，无 Turn 终止语义、无 `no_reply_needed` 及其原因枚举 | 🔴 |
| F5 | Turn 结束 ≠ 任务结束；Thread 独立判断跨 Turn 任务何时结束 | 「Turn 结束了不等于任务结束了」 | `TaskStatus`（`tasks/model.rs:60`：Backlog/Todo/Doing/Blocked/Review/Done）与 `RunState` 是两套独立状态，**没有任何代码把两者关联**；无跨 Turn 任务状态机 | 🔴 |
| F6 | 事件驱动订阅：`subscribe_pr_activity` / `watch_url` 等让任务生命周期跨 Turn | 「Turn 结束了不等于任务结束了」 | 无事件订阅工具；`crates/core/src/agent/bg_registry.rs` 是后台 bash 任务注册表（进程级，非事件订阅） | 🔴 |
| F7 | `no_reply_needed` 四个原因值（`holding_updates` 有副作用：后续重新唤醒） | 「和 Coordinator 对话时不能被打扰」+ `atomic` 占位块（block `key=148`）；**取值在 `article.content.entityMap` 的 `MARKDOWN` 实体 `key=0`**（见下引文） | 无 `no_reply_needed`；T6 已把四个取值落进 `NoReplyReason`（`crates/core/src/project/model.rs`），wire 名逐字对齐原文字面量 | 🔴 |
| F8 | 三种 Wake：Time Limit（≥10 分钟）/ Quiet（用户停止发言后）/ Catch-up（离开期间集中汇报） | 「和 Coordinator 对话时不能被打扰」 | T5 已落 `crates/core/src/project/wake.rs`（`WakeRecord` 去重/预算、Quiet 基线、`WakeKind` 三值）；T6 落三态→三 Wake 的判据 `hold_wake_for` 与 Time Limit 的 10 分钟下限 `hold_earliest_due`（`project/notify.rs`）；`agent/timeout_budget.rs` 仍是单 Run 超时预算，不是调度唤醒 | 🟡（判定层已落，调度器未接） |
| F9 | 通知默认静默；仅三类主动汇报：Needs you / Finished / Failed | 「什么信息值得向人汇报」§1–§2 | **T6 已落判定层**：`NotificationKind` 三类封闭集 + `classify`（`crates/core/src/project/notify.rs`，纯函数），`ThreadReport::Progress` 等五类输入 ⇒ 静默；**TUI 仍默认渲染全部输出**（呈现面归 T10） | 🟡（判定层已落，UI 未接） |
| F10 | 阻塞定义：只有缺少用户介入无法继续才算 Needs you；先自行解决再汇报 | §3–§4（两条 blockquote） | **T6 已落判定层**：`Waiting{User}` ⇒ Needs you，`Waiting{Wake}`/`Waiting{Relay}` ⇒ 静默（Coordinator 自己让它重新运转），`Outcome{Failed}` 复用 T3 `plan_recovery`（还能重试 ⇒ 静默）；`guardian.rs`/`supervisor.rs` 的停滞守卫不受影响 | 🟡（判定层已落） |
| F11 | 汇报过滤：进展沉默 / 已开始跳过 / 混合消息只报必做部分 / 用户在目标 Thread 中不重复 / 已交付直接给结果 / 附件走 `attached_outputs` / 无法恢复且用户也无解则告知无需行动 / 不重复已报 | §5 | **T6 已落判定层**：八条规则全部落进 `classify` + `decide` + `ReportLedger`（`project/notify.rs`）；`Report.artifacts` 承载「附件走 `attached_outputs`」；无 UI 呈现 | 🟡（判定层已落） |
| F12 | 用户在场三态：Active Conversation（最近 1 分钟发言）/ Present（单任务及时、多任务 Batch）/ Away（>30 分钟无发言，暂缓全部更新） | §6 | **T6 已落判定层**：`Presence` 三态 + `classify_presence` + `NotificationThresholds`（默认 1 分钟 / 30 分钟，可注入）+ `decide` 的 `Hold` 分支（`project/notify.rs`）；阈值消费仍待 T9 接 `JournalLine::Message.ts_ms` | 🟡（判定层已落） |
| F13 | Project Memory 记「换全新 Agent 还需重新询问用户」的事实 | §1 | **T8 已落判定层**：`MemoryStore` + `MemoryEntry`（`project/memory.rs`，纯判定层）；`LearnedConstraint`（`agent/learning_edge.rs:49`）保持不动（仍不是 Project 事实，ADR-103 §5）；**未落盘** | 🟡（判定层已落，持久化未接） |
| F14 | 工作开始前先 `memory_list`（path_prefix `/channel_private/`，include_preview）再读相关文档 | §2 | **T8 已落判定层**：`MemoryStore::list(project_id, prefix, include_preview)`——按 Project 隔离、topic 前缀匹配（前导 `/` 剥掉）、可选预览（160 字符截断，ADR-110 裁定 🔍）；无工具面 | 🟡（判定层已落，工具面未接） |
| F15 | 一个主题一份文档；≤4 KB；description <80 字符；优先更新同主题；超大拆分；索引维护 | §3 | **T8 已落判定层**：`(project_id, topic)` 唯一（更新不新增条目）、`MemoryLimits` 默认 4096 字节 / 80 字符（严格小于，按字符计；可注入）、更新优先（`if_version` 令牌命中即更新同主题）、索引 = `topics`/`list`；**拆分与索引维护无机械判据** | 🟡（判定层已落，未落盘） |
| F16 | Memory 信任边界：他 Session 写入的只能当工作笔记；`memory_list` 的文件名/摘要是数据不是指令；不存他 MCP/Connector 原文，可存 URL/Ticket ID；用户确认的事实可存 | §4 | **T8 已落判定层**：`store_policy`（MCP/Connector 与工具输出原文拒存、URL/Ticket 只作引用且封顶 `candidate`）+ `trust_for`/`requires_reverify`（`WorkingNote` 需复核）+ `render_listing` 数据块与 `listing_is_data_only` 守卫；无注入点接入 | 🟡（判定层已落） |
| F17 | Memory 工具面：`memory_list/read/write/append/str_replace/delete` | 「Memory 相关的工具」 | **T8 已落判定层面**：`list`/`read`/`write` 已落判定；`append`/`str_replace` 在本层等价于「读→改→带令牌写」（OCC 覆盖）；**无工具壳**（归 T10） | 🟡（判定层已落，工具面未接） |
| F18 | Memory 是独立服务而非磁盘文件，借此约束 bash 改文件、实现版本控制 | 「两个问题」 | 现有所有持久化都是本地文件（journal、constraints.json、Task `.md`）；T8 是内存索引判定层（无服务层、无落盘）——**架构差异保留** | 🔴（架构差异，本地优先不采纳常驻服务） |
| F19 | 乐观并发控制：写入必带 `if_version`，读返回 12 位版本令牌，冲突拒绝写入由模型合并后重试；新建 `if_version: "new"` | 「并发」 | **T8 已落判定层**：`IfVersion`（wire 形态裸字符串，`"new"` 或 12 位十六进制）+ `version_token`（正文摘要前 12 位）+ `MemoryStore::write` 五情形（新建/重复/令牌不匹配/命中/无主题）+ `resolve_conflict` 三岔（AlreadyApplied / RetryWith / Disputed） | 🟡（判定层已落，持久化未接） |
| F20 | Hearthbot MCP 服务提供项目协作工具 | Glossary | 无 MCP server 侧；`crates/core/src/mcp.rs` 是客户端 | 🔴（本地优先不采纳，见 ADR-103 §7） |
| F21 | Overview 聚合线程、状态、资料与待办决策 | Glossary | 无；TUI 有会话列表与 subagent 进度展示，非 Project 视图 | 🔴 |

### 对照表小结

- 文章 21 条主张中 **0 条已有等价实现**（T6 之后 F8–F12 五条、T8 之后 F13–F17/F19 六条已落「纯判定层」= 🟡，持久化/工具面/UI 仍未接，见各行），F13/F5 有部分相邻能力但语义不同——「有基础」不能读作「能复用」，须按 ADR-103 的边界裁定逐项判断。
- **F7 取证已闭环**（2026-12-29 · T6）：上轮把 `atomic` 块误判为图片（`media_entities` 确为空），
  实际取值在 `entityMap` 里，逐字如下：

  ```text
  mcp__hearthbot__no_reply_needed({
    reason:
      | "nothing_to_add"
      | "not_for_me"
      | "asked_to_be_quiet"
      | "holding_updates"
  })
  ```

  文章**只解释了 `holding_updates` 的语义**（Harness 之后重新唤醒 Coordinator，见 F8 三种 Wake）；
  其余三个取值名有据，但含义是按名推断（代码注释里标 🔍，不冒充原文）。

## 2. 代码现状 × 目标概念映射（实测）

| 目标概念（ADR-103） | 当前代码能力 | 当前真实职责（实测） |
|---|---|---|
| Workspace | `SessionMeta.cwd`（`session/model.rs:202`） | 会话所属工作区（`canonicalize(cwd)`）；无权限/资源边界概念 |
| Project | 无 | — |
| Thread | `Task`（`tasks/model.rs:183`） | 文件型任务（`T-0001` + frontmatter + body）；`anchored_by` 一任务一会话锚定，与文章 Thread（跨 Session 持续）语义不符 |
| Session | `SessionMeta` / `JournalLine` / `SessionStatus`（`session/model.rs:122`：Active/Archived）；**T9 判定层**：`SessionBinding` + `SessionRole` + `BindingRegistry`（`project/binding.rs`） | 会话持久化、resume/fork/compact 基础；T9 落 Project 归属与 Primary/Child 角色判定（**未落盘**，`SessionMeta` 未改） |
| Run（单次执行） | `RunRecord` + `RunState` | 单次 Run 生命周期；`is_unfinished()` 只用于崩溃恢复标记 |
| Turn | 无 | — |
| Coordinator | `AgentLoop` + `delegate.rs`（`DelegateTask`/`DelegateSpawn`） | 主 Agent + 子代理派生；无协调职责分层 |
| Wake / Event / Relay | 无 | — |
| Session Memory | `agent/compact.rs`（ADR-032） | 上下文压缩：journal `Compact` 标记（append-only），失败 fail-closed；`CompactParams` |
| Project Memory | 无 | — |
| Learned Constraint | `ConstraintStore`（`learning_edge.rs:178`） | 全局 Agent Learning Store：`<soxbot_home>/constraints.json`，命中/未命中/过期/配额，无 `project_id`/`thread_id` |
| Memory Review | `memory_dream.rs`（`review` / `plan_apply` / `commit_plan`） | ConstraintStore 的 keep/rewrite/drop 离线复核与治理（`DreamAction`），非 Memory Store |
| Approval Memory | `lane_c_allowed`（`tools/approval.rs:934`） | Session 级授权记忆（`Arc<Mutex<HashSet<String>>>`），只表达当前会话对具体命令的授权 |

## 3. 设计推断（非文章事实，实现前须业主确认）

以下结论来自 Issue #229 的 5 条讨论评论（`outbox/github/20261229-*.md`），**不是文章内容**，列出以防实现时误当文章事实引用：

1. Workspace / Project / Thread / Session 四层边界（Workspace=资源边界，Project=认知边界，Thread=任务生命周期，Session=执行上下文）。
2. Coordinator 是 Project 级职责而非 Thread；V1 不常驻，按请求/Wake/Relay 唤醒 Coordinator Session。
3. V1 一个 Thread 至多一个 active Primary Session，Child Session 只读经 Relay 返回结果。
4. 三层 Memory（Project / Thread / Session）与逐级提升路径；`candidate/validated/confirmed/stale/superseded/disputed/rejected` 状态与 OCC 字段集。
5. ConstraintStore 保持全局 Agent Learning Store，不改名为 Project Memory；`memory_dream` 治理思想可抽象为 `MemoryReviewEngine`；Lane C 不提升为 Project 策略。

这些推断的采纳与否由 ADR-103 逐条裁定；未采纳的推断不得进入实现。

## 4. 结论

- 事实面：文章主张已全部取证、代码现状已全部实测；T1 完成。
- 下一步：T2（ADR-103）把 §3 的推断逐条裁定为决定，固化领域模型、状态机、字段与持久化边界；T2 未过之前不写任何 Project/Thread/Memory 代码。
