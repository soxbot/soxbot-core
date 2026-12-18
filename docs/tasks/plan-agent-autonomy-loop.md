# Plan — 自主迭代闭环（`agent-autonomy-loop`）

> 产出自 `socratic-plan` 访谈确认稿（业主明示确认后才算定稿）；下游拆解走 `to-backlog`。

- 状态：interview（16 项决策已收敛，待业主终审确认）
- 确认日期：—（确认后填写）

## Plan summary

- Goal: 让 soxbot 成为「路径清晰、少干预、检查廉价」的自主迭代 harness：以看板（task 树）为真相源，会话锚定主 task，`/loop` `/goal` 驱动 task 树收敛，守护机制保障 API 中断下不散架，profile/fallback 实现模型自由，全程以分级检查 + token 基线度量守住效率。
- Constraints: 轻轨流程（0 子代理、业主不批准每次改动）；本仓 R1–R6；模型侧优化因素除外。
- Acceptance criteria:
  1. 看板可创建/查询/流转 task，`/tasks` 可渲染看板视图；task 无 `acceptance` 不许进 `todo`（机械校验）。
  2. 会话可锚定主 task；退出前必须产出交接摘要（锚定/已完成/剩余/下一步）；下次会话可从看板接续。
  3. `/goal` 停止条件机械判定：全部 done 或预算（迭代数/token/时长，三者可配）耗尽；不依赖模型自评。
  4. 检查分级：L0 每迭代跑机械便宜集（受影响面自动选择，沿用 classify-change.sh 范式）；L1 收口跑全量；L2 发布前跑真云验收。L0 超时/超预算视为门禁故障：降级记账 + 收口补跑，不静默跳过（不违反 R3）。
  5. 守护：运行级续跑 ≤3 次（指数退避）→ 切 fallback profile（仅安全点）→ 仍败则暂停等业主；请求级 10 次重试为既有能力，不重造。
  6. `soxbot models sync` 可从聚合平台目录生成 models.json 候选片段，人工审阅合并；models.json 仍是唯一真源。
  7. 基线度量：perf.sh 扩展 token 口径（复用 price.rs 的四档单价），建立每迭代 token/耗时基线；暂不设硬阈值。
- Out of scope: GitHub/GitLab/Azure DevOps/Jira 适配器（后置）；蜂群/多代理编排（M4/M5，见 `docs/design/product/multi-agent.md`）；M1a 真云验收批次本身（与本计划并行，Q1=B）；模型侧优化（业主明示排除）。
- Decisions taken:
  - Q1=B 并行节奏：M1a 真云验收与 M2 新线并行；理由：验收不阻塞新能力。
  - Q2=A 看板载体：内置文本看板先行，三方适配器后置；理由：零依赖、可离线测试、本仓有活样板。
  - Q3=A profile 粒度：全局 `defaultModel` + 可选 profile，Task 级可覆盖；理由：规划/执行分诊又保留简单路径。
  - Q4=A 守护重试：运行级续跑 ≤3 → 切 profile → 暂停等业主；理由：兼顾自治与止损。
  - Q5=A 效率度量：先建基线，暂不设硬阈值；理由：没基线无法谈「更省」。
  - Q6=A 看板位置：仓库内为默认真相源（`.soxbot/tasks/`），位置可按项目配置覆盖；理由：任务史与实现 commit 绑定，符合 R5。
  - Q7=A 文件粒度：一任务一文件 + frontmatter，看板视图程序汇总渲染；理由：并行零冲突，ID/路径稳定可锚定。
  - Q8=A 分类体系：层级 `roadmap(可选)→epic→task`、类型 `feature|bug|chore|spike`、状态 `backlog→todo→doing→blocked→review→done` 三轴分离；理由：四方平台 backlog 均为队列而非类型。
  - Q9=A fallback 链：每个 profile 显式声明 `fallback: [<profile>…]`，只沿链向下切，禁止自动升级到更贵/更强模型；理由：成本可控、行为可预期。
  - Q10=A 切换时机：仅安全点切换（工具结果落盘后、下一次模型调用前）；流中断先续跑，续跑仍败再切；理由：检查点状态一致。
  - Q11=A 会话收口：宽松 + 强制交接；未完成 task 留在看板，结束前必出交接摘要；理由：看板是真相源，会话是易耗品。
  - Q12=A 验证分级：L0 每迭代 / L1 收口 / L2 发布；理由：与双轨纪律同构，零新概念。
  - Q13=A 检查成本预算：L0 设上限，超限视为门禁故障 → 降级 + 记账 + 收口补跑；理由：检查太贵本身也是故障。
  - Q14=A 停止条件：目标 = 一组 task 的 done + 各自 acceptance 全绿；停止 = 全部 done 或预算耗尽；理由：机械判定，不靠模型自评。
  - Q15=A 目录同步：`soxbot models sync` 离线拉取生成候选片段，人工审阅合并；理由：离线可测可审查。
  - Q16=A 首切片：看板最小闭环先行；理由：loop 与蜂群的共同地基。
- Open items: ❓ `.soxbot/tasks/` 目录名是否沿用（备选 `docs/tasks/` 风格）；❓ task ID 生成规则（自增 `T-0042` vs 哈希/日期）；❓ 三轴字段在 frontmatter 中的确切键名与封闭词表。三项均为细节命名，拆解阶段可定，不阻塞确认。
- Slices: S1 看板最小闭环（task 文件读写 + `/tasks` 视图 + 三轴校验）→ S2 会话锚定与交接摘要 → S3 分级检查与 token 基线度量 → S4 守护续跑（journal 检查点 + 续跑 + 安全点切换）→ S5 profile/fallback 与 `models sync` → S6 `/loop` `/goal` 引擎。S4 与 S5 可并行；S6 依赖 S1–S5 全部。

## 访谈记录

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| R1 | Q1 并行节奏 / Q2 看板载体 / Q3 profile 粒度 / Q4 守护重试 / Q5 效率度量 | 1B 2A 3A 4A 5A |
| R2 | Q6 看板位置 / Q7 文件粒度 / Q8 分类体系 / Q9 fallback 链 / Q10 切换时机 / Q11 会话收口 | 全 A |
| R3 | Q12 验证分级 / Q13 检查成本预算 / Q14 停止条件 / Q15 目录同步 / Q16 首切片 | 全部按推荐（A） |

> 纪律：事实自己查（grep/读码/子代理），只问决策；每问带推荐；访谈结束 ≠ 开工，业主确认后解锁 `to-backlog` 拆解（台账落 `docs/tasks/backlog-agent-autonomy-loop.md`）。
