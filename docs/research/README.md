# 竞品研究（research/）

外部产品深研笔记：每份固定四段结构（DSH/竞品设计 → 机制精读 → soxbot 对照 → 引入建议决议），结论可追溯到竞品源码路径与本仓库模块。**研究不承载实现**——采纳/改造条目按需另立 feature/epic Issue。

## 文档清单

| 文档 | 研究对象 | Issue | 结论摘要 |
| ------ | ------ | ------ | ------ |
| [deepseek-harness-subagent.md](deepseek-harness-subagent.md) | DeepSeek Harness（dsh 0.2.2-rc.3）subagent 编排（seam 三角色 / SubagentManager / 控制四工具） | #200 | 采纳 stopReason 语义化；改造树形命名、durable inbox、结构化输出；不采纳祖先授权、容量池、fork |
| [deepseek-harness-agent-loop.md](deepseek-harness-agent-loop.md) | dsh-agent-loop（turn/step 状态机 / inbox 双队列 / 请求冻结 / 取消） | #200 | 采纳 pre-step waterfall、工具集 diff 通知、max-tokens 粘性；改造步级 steer、双队列；不采纳 inbox 投影、in-history prompt |
| [deepseek-harness-orchestration-planes.md](deepseek-harness-orchestration-planes.md) | dsh workflow / ralph / agent-team 三编排平面 | #200 | 采纳「三平面不渗漏 + 显式 opt-in」设计原则；改造 ralph 最小版、CAS 任务板（均远期）；不采纳 workflow 平面 |
| [agent-orchestration-patterns.md](agent-orchestration-patterns.md) | Google 十大 Agent 模式 × Hanako《Loops and Graphs》（2026-12-06） | #202 | 四大缺口：学习边蒸馏（G1）、爆炸半径三车道（G2）、单元退回五元组（G3）、`/` 命令验证矩阵（G4）+ G5 异构批评者核对（#205 已核对：D2/D3/D4 满足，D1 半满足=有意设计，验收闸门场景才需补强）；不采纳迭代精修/显式协调者/蜂群多轮化 |
| [issue-229-claude-project-harness.md](issue-229-claude-project-harness.md) | Claude Project Harness 设计（Ludamn X Article `2137523689675698177`，经 FxTwitter API 取正文） | #229 | 21 条文章主张逐条对账代码：0 条等价实现；`Task`/`ConstraintStore`/`memory_dream`/`lane_c_allowed` 语义均不同，须按 ADR-103 边界裁定；`no_reply_needed` 四原因值已从 `entityMap` 取证（`nothing_to_add` / `not_for_me` / `asked_to_be_quiet` / `holding_updates`） |

## 材料与版本凭证

- 解包路径：`/tmp/dsh-asar/extracted/dsh/node_modules/@deepseek-ai`（340 包；`/tmp` 可能被清理，笔记内已固化包名 + 相对路径）
- 版本：桌面版 `0.2.2-rc.3`（以 `dsh/package.json` 为准）；上游 `github.com/deepseek-ai/deepseek-harness`（MIT）
- 边界：发布产物无 `.git`，结论以发布产物为证据源

## 决议去向（R6 记账）

- **近端采纳**（无前置条件，可直接立案实现）：agent-loop 4.3 / 4.5 / 4.6、subagent 4.2 —— 待业主裁定立案节奏。
- **远期改造**（有前置条件，前置满足前不立案）：subagent 4.1 / 4.5 / 4.6、agent-loop 4.1 / 4.2、planes 4.2 / 4.3。
- **暂不做**：其余不采纳条目（理由见各笔记 §4/§5）。
- **设计原则条目**（planes 4.4）：待 `docs/principles/architecture-principles.md` 建立时收编（该页当前处于「待填充」清单中，见 [principles/README.md](../principles/README.md)）。

## 编写要求

1. 每份笔记必须含对照表（竞品做法 + 源码路径 | soxbot 现状 | 差距 | 影响）与逐条结论枚举（采纳/改造/不采纳 + 理由 + 前置条件 + 预估改动面）。
2. 源码定位写「包名 + 文件相对路径」，不依赖 `/tmp` 绝对路径。
3. 新增研究必须登记本索引与 [docs/README.md](../README.md)、[AGENTS.md](../../AGENTS.md) 文档地图。
