# DeepSeek Harness 三编排平面横评 + soxbot 引入建议（C）

> Issue #200 · 材料：@deepseek-ai/dsh-workflow / dsh-workflow-ptc / dsh-tool-workflow / dsh-tool-ralph / dsh-agent-team / dsh-tool-agent-team（0.2.2-rc.3）

## 1. 三平面定位横评

| 维度 | workflow（模型写脚本编排） | ralph（固定循环迭代） | agent-team（共享任务板） |
|---|---|---|---|
| 解决什么 | 一个任务拆成多个独立子件、一个脚本协调（审计/迁移/多角度研究） | 同一不可变目标的 fresh-agent 迭代收敛 | 多个常驻子代理分工 + 共享状态 |
| 谁控制循环 | 模型写的 JS 脚本（agent/parallel/pipeline/phase/log 钩子） | 部署方固定脚本（模型只供数据） | 无循环——模型自组织 |
| 子代理寿命 | run 生命周期内；catalog continuable 可续聊 | 每轮全新（上轮只留 bounded report + workspace） | 树内常驻（send_message 续聊） |
| 跨轮记忆 | 脚本变量 + 返回值 | **workspace 即长期记忆**（会话绝不复制） | 任务板（durable CAS） |
| 隔离 | PTC Node 进程 + 会话文件沙箱策略（read-only/workspace-write 强制，danger 才可裸跑） | 同 workflow 引擎 + structured-output provider | 无进程；写并发靠 CAS |
| 失败纪律 | hook 误用/超限 = fatal 杀脚本（响亮失败）；普通子失败 agent() 返回 null 让脚本决策 | 报告校验失败 = fail 整个 workflow（不截断不冒充预算耗尽） | 类型化错误（TEAM_TASK_STALE_REVISION 等） |
| 结果面 | 前台阻塞返回 {runId, agentsStarted, result}；后台注册为 job（ring 流式输出） | complete/blocked/budget-limited 三终态 + 末轮报告 | 提交回执 = committed revision |
| 关键约束 | maxConcurrentAgents/maxTotalAgents(1000)/maxItemsPerCall(4096)；脚本不能改 provider/cap | maxRounds 256（部署天花板）；provider 必须 inheritsParentContext:false | maxTasks 256；mutation 全走 expectedRevision CAS |
| 源码索引 | dsh-workflow/src/{index,types,runtime-types}.ts；dsh-workflow-ptc/src/{host,guest,realm}.ts；dsh-tool-workflow/src/{index,record}.ts | dsh-tool-ralph/src/index.ts（固定脚本+校验） | dsh-agent-team/src/{task-board,journal,projection,task-view}.ts |

## 2. 值得记取的设计判断

- **三平面互不渗漏**：ralph 不给 agent-loop 加"模式"；workflow 的钩子不能选 provider（routing 由 deployment 固定）；team 不建第二成员权威（复用 subagent 树根）。每平面都是既有原子件的组合插件，不是新引擎。
- **显式使用门槛**：三者的 README/工具描述都写明"仅在用户明确要求时使用"——编排面是 opt-in 重火力，不做隐式路由。
- **"workspace 即记忆"**（ralph）：会话上下文不可复制，长期状态放文件系统 + bounded structured handoff——绕开上下文膨胀。
- **CAS 任务板**（team）：durable journal + expectedRevision 乐观锁 + blockedBy DAG + advisory writeScopes（重叠文件只警告不阻断）——多代理写冲突的最小机制。
- **结果永不含糊**：partial output 永不报成功；子失败 = null 让脚本决策 vs 基础设施失败 = fatal，两分明确。

## 3. soxbot 对照

| 能力 | DSH | soxbot 现状 | 差距 |
|---|---|---|---|
| 批量委派 | workflow 脚本 fan-out + 组合子 | delegate tasks[] fanout（真并发池、稳定序返回，ADR-033 M2） | 缺组合子（parallel/pipeline 已隐含）；缺脚本编排 |
| 迭代收敛 | ralph 固定循环 + bounded handoff | council（advisor 门控多模型议事）语义不同 | 无"同一目标多轮 fresh 迭代"原语 |
| 共享任务板 | team CAS board | 无 | 多子代理分工共享状态缺失 |

## 4. 引入建议

| 建议 | 结论 | 理由 | 前置条件 | 预估改动面 |
|---|---|---|---|---|
| 4.1 模型写脚本编排（workflow 平面） | 不采纳（暂） | 依赖 PTC 沙箱进程 + lossless JSON 跨 realm 传输——投入大；soxbot 现有 fanout 已覆盖多数场景 | codemode PTC 成熟 + 多子件场景实证 | 大（新引擎+沙箱） |
| 4.2 ralph 式 fresh-agent 迭代 | 改造（远期候选；先做最小版：固定轮数 + 末轮 structured report 交接，workspace 共享、会话不复制） | "不可变目标 + 预算上限 + 上下文瘦身"与 soxbot 的 bg/goal 场景互补；最小版无需 workflow 引擎 | 结构化输出（B-4.6）；场景实证 | 中（core 新工具 + runtime 循环） |
| 4.3 共享任务板（CAS） | 改造（与 4.1/B-4.1 树形命名合并考虑） | 多子代理分工是 fanout 的自然延伸；CAS + DAG 是正确最小机制，但单级树下收益有限 | B-4.1（命名/发现）+ 多轮常驻子代理场景 | 中 |
| 4.4 "三平面不渗漏"纪律 + 显式 opt-in | 采纳（设计原则，写入 docs/design 原则页） | 零代码成本，防编排功能蔓延成隐式路由 | 无 | 文档 |

差距决议：采纳 4.4（原则）；改造 4.2 / 4.3（均远期、有前置）；不采纳 4.1。

## 5. 决议索引（AC-2 机械判据；来源=§4 表格，逐条对应）

| # | 建议 | 结论： | 前置条件 |
|---|---|---|---|
| 4.1 | 模型写脚本编排（workflow 平面） | 结论：不采纳（暂；依赖 PTC，投入大） | codemode PTC 成熟 + 多子件场景实证 |
| 4.2 | ralph 式 fresh-agent 迭代（最小版） | 结论：改造（远期候选） | 结构化输出（subagent 4.6）+ 场景实证 |
| 4.3 | 共享任务板（CAS） | 结论：改造（与 subagent 4.1 合并考虑） | subagent 4.1 + 多轮常驻子代理场景 |
| 4.4 | 「三平面不渗漏」纪律 + 显式 opt-in | 结论：采纳（设计原则，写入 docs/design 原则页） | 无（零代码成本） |
