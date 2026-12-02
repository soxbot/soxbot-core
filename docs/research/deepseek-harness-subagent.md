# DeepSeek Harness Subagent 编排研究 + soxbot 差距分析（B）

> Issue #200 · 材料：/tmp/dsh-asar/extracted/dsh/node_modules/@deepseek-ai（0.2.2-rc.3）
> 源码索引表内路径相对 `dsh/node_modules/@deepseek-ai/`

## 1. DSH 设计（源码索引）

| 包 | 角色 | 关键文件 |
|---|---|---|
| dsh-subagent | `ctx.subagents` 服务：命名 provider 注册表 + 统一 activation 管理（SubagentManager，src/manager.ts 1359 行） | src/manager.ts、src/catalog.ts |
| dsh-subagent-spawn-in-process | spawn 后端：全新空会话子 agent | src/provider.ts（prepareContinuable 返回空 seed） |
| dsh-subagent-fork-in-process | fork 后端：父会话已完成 turn 前缀为种子（切到最后一个 turn/end） | src/provider.ts |
| dsh-subagent-acp / -claude-code / -codex | 进程外一次性后端（ACP / Claude Code / Codex，不可续聊） | 各 src/provider.ts（start()） |
| dsh-tool-subagent | 模型面 subagent / subagent_fork 工具（按 provider 绑定，可多实例） | src/index.ts |
| dsh-tool-subagent-control | send_message / interrupt_agent / wait_agent / list_agents | src/index.ts |

Seam 三角色：Service Definition（接口声明）+ Service Provider（实现）+ Consumer（模型面工具）三包分离。

## 2. 关键机制精读

- **Provider 契约极简**：本地后端只实现 `prepareContinuable()`；身份预留、容量、物化、投递、冷恢复、清理全部由统一 Manager 拥有。fulfillment = publication（startActivation 返回 ⇒ 子已接受且句柄可取消）。
- **树形命名**：根固定 `lead`；全名 = 路径（reviewer/checker）；兄弟重名拒 `DUPLICATE_AGENT_NAME`；session id 才是执行身份，名字仅模型面引用（resolveName 不授权）。
- **祖先链授权**：activation 记 root + ancestors；消息/中断授权校验同树；中断需 ancestor 或 user 权限；祖先可离线而子树存活。discovery staleness 不授权——interrupt_agent 自己做权威 live-lineage 校验。
- **容量池**：maxActiveSubagents 默认 8，按树根共享池；root 不占槽；满时拒 `ACTIVATION_LIMIT_REACHED` 不排队（父等后代时不能等自己的槽）。
- **深度单调化**：delegationDepthOf = max(持久化 header 深度, 运行时选项)——冷恢复子不因新 options 自认顶层；maxDepth 默认 1（与 soxbot 一致）。
- **durable inbox + 冷恢复**：`agent/inbox/spliced` 事件流折叠为 inbox 投影；进程死后 sendMessage 只恢复目标节点（校验 descriptor + 建目录链），祖先保持离线。
- **归属与通知**：catalog 投影只记成员关系不记执行态；结算后向在线父投一条 append-only user message（stopReason 五态 completed/aborted/max-tokens/refusal/error + 最终文本 + structured result）；子最后动作是给父发消息则省略结尾避免重复。KV-cache 友好（append-only）。
- **结构化输出**：scoped structured_output 工具 + prompt 指令 + 终端 guard + 两阶段提交（staged → tools/result 权威 → committed），拒绝则重开输入。
- **控制四工具**：send_message（返回 messageId 接受回执，回复是另一条显式 send_message）、interrupt_agent（只停当前 turn，队列保留，返回=受理非安静）、wait_agent（等自己 next-step inbox，timeout 10s–1h，不消费不启动）、list_agents（快照非投递承诺）。

## 3. soxbot 对照（差距表）

| 机制 | DSH 做法（源码） | soxbot 现状 | 差距 | 影响 |
|---|---|---|---|---|
| 树形命名/发现 | lead 根 + 路径全名 + list_agents（dsh-subagent/manager.ts） | 6 位 hex handle（runtime/subagent.rs SubagentRegistry），无层级 | 大 | 多层编排不可寻址 |
| 祖先授权 | root+ancestors 校验（manager.ts） | 无树关系，registry 平铺 | 大 | 深层委派无安全模型 |
| 容量池 | 按树根共享 maxActiveSubagents=8（manager.ts） | delegate.maxConcurrent 全局并发闸（0 视作 1） | 中 | 语义不同：并发闸 vs 树级槽池 |
| 深度 | maxDepth=1 + 单调化（恢复不重置） | depth=1 结构性防环（子不注入 seam） | 小 | 一致；缺"单调化"应对未来放开深度 |
| 冷恢复 | durable inbox 投影 + 定点恢复（inbox.ts） | 子 journal 持久、可 resume（Idle 态续跑），但无 inbox 持久投影 | 中 | 进程死后续聊弱 |
| 结算通知 | stopReason 五态 + 文本去重（manager.ts） | DelegateOutcome{child_session_id,text,ok} 二元 ok | 中 | 失败语义粗糙（budget/refusal 不分） |
| 结构化输出 | 两阶段提交 + scoped 工具（subagent structured-output） | 无 | 中 | 子结果不可机读校验 |
| fork 语义 | 已完成 turn 前缀 seed（fork provider） | send Idle 态 resume = 续跑；无"fork 新枝" | 小 | 场景不同，现状够用 |
| 控制工具 | 四工具面（tool-subagent-control） | /send /wait /subagents TUI 命令 + 模型面 subagent action | 小 | 面更薄，够当前需求 |

## 4. 引入建议

| 建议 | 结论 | 理由 | 前置条件 | 预估改动面 |
|---|---|---|---|---|
| 4.1 树形命名 + list_agents 模型面工具 | 改造（先只一层命名，不做跨进程树） | 多子代理协作时模型可寻址、可发现；handle 对模型不友好 | SubagentRegistry 加 name 字段 + 查重 | core/delegate.rs + runtime/subagent.rs，~300 行 |
| 4.2 stopReason 语义化结算 | 采纳 | 五态成本低、模型可据此换方案；当前 ok 布尔丢因 | DelegateOutcome 加 enum | core+runtime，~150 行 |
| 4.3 祖先链授权 | 不采纳（暂） | 当前深度=1 无深层授权需求；引入是纯复杂度 | 深度放开时再议 | — |
| 4.4 容量池改树根共享 | 不采纳（暂） | 单树=整个进程场景下与 maxConcurrent 等价 | 多树/多根出现时 | — |
| 4.5 durable inbox 投影 + 冷恢复定点恢复 | 改造（远期） | soxbot journal 已 append-only，加 inbox 投影可行；但当前 resume 已覆盖主场景 | journal 投影框架 | runtime/subagent.rs，中期 |
| 4.6 结构化输出两阶段提交 | 改造（随 codemode） | 与 run_code/PTC 路线协同；单独引入无依附 | codemode P1 | core/tools |
| 4.7 fork（已完成 turn 前缀派生） | 不采纳 | send-resume 已覆盖"续聊子代理"；fork 的 KV 优化收益需先有前缀缓存实证 | 前缀缓存实证 | — |

差距决议：采纳 4.2；改造 4.1 / 4.5 / 4.6；不采纳 4.3 / 4.4 / 4.7。

## 5. 决议索引（AC-2 机械判据；来源：来源=§4 表格，逐条对应）

| # | 建议 | 结论： | 前置条件 |
|---|---|---|---|
| 4.1 | 树形命名 + list_agents 模型面工具 | 结论：改造（先只一层命名，不做跨进程树） | SubagentRegistry 加 name 字段 + 查重 |
| 4.2 | stopReason 语义化结算 | 结论：采纳（DelegateOutcome 加 enum） | 无 |
| 4.3 | 祖先链授权 | 结论：不采纳（暂；深度放开时再议） | 深度 > 1 需求实证 |
| 4.4 | 容量池改树根共享 | 结论：不采纳（暂；多树/多根出现时再议） | 多树场景实证 |
| 4.5 | durable inbox 投影 + 冷恢复定点恢复 | 结论：改造（远期；journal 投影框架就绪后） | journal 投影框架 |
| 4.6 | 结构化输出两阶段提交 | 结论：改造（随 codemode P1 引入） | codemode P1 |
| 4.7 | fork（已完成 turn 前缀派生） | 结论：不采纳（send-resume 已覆盖） | 前缀缓存实证后重议 |
