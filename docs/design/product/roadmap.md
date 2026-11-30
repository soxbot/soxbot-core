# 产品 Roadmap——对齐「pi agent 标的」的差距收口计划

> 状态：**active**（业主 2026-11 会话批准立项）
> 来源：`vs-pi-agent.md` §4.1 差距快照 + 2026-11 差距复盘（快照后 CLI 面 / 多模态 / 压缩骨架 / 可靠性 / provenance 已追平，复盘重对账为准）。
> 定位：soxbot = coding agent + harness，可作 **agent core** 集成到其他应用；对标 pi agent。
> 规则：本表只管**路线与优先级**；每个 Issue 的 AC / 测试计划 / 评审是各自唯一的验收真相源（issue-guide.md）。

## 0. 主判断

- 「更好的 pi」半场：基本用法差距已收口，剩 **扩展生态 + RPC 深度**。
- 「agent core 集成」半场：**当前最薄的一层**（RPC 面窄、无契约文档、无参考客户端），且不依赖扩展机制——性价比最高，列 Wave 1。
- 产品化欠账：0.5.0 发布门收口（见 Wave 0）先钉死「在用的版本」。

## Wave 0 —— 在途收口（已收官：2026-11 第三轮发布门 v0.6.0 交付）

| 项 | 类型 | 状态 |
| --- | --- | --- |
| 0.5.0 发布门收口 | 发布门 | ✅ 已收口（v0.5.0 已发布）；后续 0.6.0 / 0.7.0 发布门亦已交付（0.7.0 = ADR-043/044 两 Epic 收口） |
| #112 epic(polish-cli) TUI 呈现层 + 全切换热生效 | epic | ✅ 已收口（业主实测验证通过） |
| #169 epic(i18n) 第二刀 | epic | ✅ 已收口（验证通过） |

> Wave 0 不是独立工作线——**发布门收口是 Wave 1 开工的准入**。本轮（第一轮四波次）已整体收官，见下方状态。

## Wave 1 —— agent core 主攻（✅ 已收官：#171/#172 全部 closed as completed）

| # | 标题 | 类型 | 依赖 |
| --- | --- | --- | --- |
| [#171](https://github.com/soxbot/soxbot-core/issues/171) | epic(agent-core): RPC 命令面加宽——steer/队列/状态读取/热切换与会话树 RPC | epic | Wave 0（#112 P2 热切换基建为 T3 前置） |
| [#172](https://github.com/soxbot/soxbot-core/issues/172) | chore(agent-core): RPC 契约规格文档 + TypeScript 参考客户端 | chore | #171 消息面定稿（T1 依赖） |

> 里程碑判据：集成方**不读 soxbot 源码**即可经 RPC 驱动一个 agent（插话/排队/读状态/热切模型/树操作），且有 TS 参考客户端实证。

## Wave 2 —— 扩展生态（✅ 已收官：#173 M1–M4 全落地，ADR-033 已转 accepted；#174 交付）

| # | 标题 | 类型 | 依赖 |
| --- | --- | --- | --- |
| [#173](https://github.com/soxbot/soxbot-core/issues/173) | epic(ext): 扩展形态补齐——mcp.json / 自定义斜杠 / hooks / 子 agent 完整化（M1→M4） | epic | ADR-033 转 accepted（M4 前置，**待业主裁定**） |
| [#174](https://github.com/soxbot/soxbot-core/issues/174) | feature(protocol): 工具暴露治理——exposure 档位 / tool_search / deferred | feature | #173 M1（mcp.json 先行，多 server 场景才成立） |

## Wave 3 —— 长会话与模型面（✅ 已收官：#175/#176/#179 交付）

| # | 标题 | 类型 | 依赖 |
| --- | --- | --- | --- |
| [#175](https://github.com/soxbot/soxbot-core/issues/175) | feature(compaction): 压缩参数化（reserve/keepRecent/modelOverrides/branchSummary） | feature | #112 P2 热切换基建 |
| [#176](https://github.com/soxbot/soxbot-core/issues/176) | feature(models): provider 矩阵加宽（本地模型 / 云专有 / auth 命令 / 分类器模型） | feature | 无硬依赖 |
| [#179](https://github.com/soxbot/soxbot-core/issues/179) | feature(reliability): 编排层 transient 错误重试（backlog 第 6 项设计议题转正） | feature | 无硬依赖；T1 ADR 与 ADR-031/#152 语义合并 |

## Wave 4 —— 体验与分发（✅ 已收官：#177/#178 交付；brew 评估结论「暂缓」）

| # | 标题 | 类型 | 依赖 |
| --- | --- | --- | --- |
| [#177](https://github.com/soxbot/soxbot-core/issues/177) | feature(ux): prompt 模板复用 + 键位自定义 | feature | 注册面接口与 #173 M2 对齐 |
| [#178](https://github.com/soxbot/soxbot-core/issues/178) | chore(distribution): 安装脚本 / cargo install 面 / brew 摊子评估 | chore | 无硬依赖；brew 实施待业主裁定 |

```mermaid
flowchart TD
    W0[Wave 0 发布门收口 + #112/#169 验证] --> W1
    subgraph W1[Wave 1 agent core 主攻]
        I171[#171 RPC 命令面] --> I172[#172 契约文档+TS 客户端]
    end
    I171 --> W2
    subgraph W2[Wave 2 扩展生态]
        I173[#173 扩展形态 M1→M4] --> I174[#174 工具暴露治理]
    end
    W2 --> W3
    subgraph W3[Wave 3 长会话与模型面]
        I175[#175 压缩参数化]
        I176[#176 provider 矩阵]
        I179[#179 编排层重试]
    end
    W3 --> W4
    subgraph W4[Wave 4 体验与分发]
        I177[#177 模板+键位]
        I178[#178 分发]
    end
```

## 第二轮（R2）—— daemon Run 通道主攻（2026-11-30 立项：业主裁定主攻 T12，方案讨论产出）

> 主攻理由：daemon 起了却不能跑 Run 是「agent core」故事最明显的断链——protocol `Run*` 消息族当年已预留（含 `RunAsk` 审批回流 + capability 防呆），断链集中在 runtime 装配层（server.rs 只答 `DebugTasks`，Session/Run 全部结构化 UNSUPPORTED）与 CLI attach 客户端。CLI-8 / M7 `/attach` / GUI attach 三条线全等它，且无未决设计问题。

| 波次 | 内容 | 类型 | 依赖 | 状态 |
| --- | --- | --- | --- | --- |
| **R2-1** | **T12a**：`Session*` 面（建/开/恢复/列表）+ `RunStart`/`RunCancel` 执行核接线（复用 `AgentLoop` 管线）+ 事件回流（`RunStateChanged`/agent 事件流）——**daemon 能跑一次 Run** | epic | 无（protocol 已备） | ✅ 已收官（#193 closed 2026-11-22；T1–T5 全落地，ADR-046/047） |
| **R2-2** | **CLI-8**：`--runtime <auto\|spawn\|attach>` / `--runtime-url` + attach 客户端（本地 socket / `host:port`） | feature | R2-1 | ✅ 已收官（#194 closed 2026-11-23；ADR-048） |
| **R2-3** | **M7 `/attach`**：TUI 跨设备监看接 daemon | feature | R2-2 | ✅ 已收官（#195 closed 2026-11-24） |
| **R2-4** | **发布门 0.8.0** + #172 契约文档补 `Run*` 族 | chore | R2-1 主干落地后 | ✅ 已收官（v0.8.1 已发布并打 tag；#172 契约文档 47/47 锚点对齐） |

**穿插小片（不占波次，随时插）**：#2 spike 方案讨论（唯一 open Issue）；MM-5 `ctrl+v` 粘贴图片（与 #2 渲染路径共用，宜同议）；ADR-020 索引漂移修正（`decisions/README.md` 标 proposed，实为 accepted）；`ctrl+z`/`ctrl+g`（低优）。

**立案时需定死的三个设计点**：① attach 端事件粒度（只状态变化 vs 含 stream delta——倾向按 pi RPC 口径）；② daemon 并发模型（首版倾向单会话串行，会话树 fork 已有底子）；③ 审批回流闭环（`RunAsk` → 客户端应答 → 执行核——需定超时/断线 fail-closed 语义）。

## 未立案项（明确挂起，防止遗忘）

| 项 | 挂起理由 | 唤醒条件 |
| --- | --- | --- |
| F-6 a2a（agent 间通信） | 丙类，四家均无通用形态，交业主裁定 | 业主明示需求 |
| codemode（QuickJS 沙箱） | ~~依赖 #173 + #174~~ **P1 已落地**（P0 spike #191 → ADR-045 → Epic #192 T1–T5 全部收口，`code` 动态条目 + `tools.codeTool` 配置启用；CVE 审计通过） | 已收官；P2（并行/deferred 脚本面/usage 上卷）与 P3（models/store）待需求驱动 |
| npm 包分发 / Pi Packages 式包生态 | 依赖 #173 扩展机制 + #178 分发基础 | #178 收口后 |
| Windows 专项（powershell 工具）/ tmux / 终端专有键位（Kitty/iTerm2/Ghostty）/ Android·Termux | P3，按场景驱动 | 业主实际场景出现 |
| F-1「TOOL_TABLE 动态化」的深度重构 | 已并入 #173 M1 | — |

## 待业主裁定清单

| # | 事项 | 默认推荐（不回复则按此执行） |
| --- | --- | --- |
| 1 | ADR-033（子 agent 完整形态）转 accepted——#173 M4 前置 | 转 accepted，M4 与 M1~M3 解耦推进——✅ 已裁定（2026-11-08，d58aefa 前批次留痕） |
| 2 | brew formula 是否实施——#178 T3 评估产出后裁定 | 先完成评估，评估结论为「formula 可行」则实施——✅ 已裁定（评估结论「暂缓」，#178 T3） |
| 3 | 0.5.0 发布门收口节奏 | 立即收口（Wave 1 准入）——✅ 已裁定并执行（2026-11） |

## 维护纪律

- 每个 Issue 收口（closed as completed）后更新对应行状态；Epic 内里程碑进度在各 Issue 内记账。
- 本表与 `backlog.md` 的关系：backlog 第 6 项已转正为 #179，其余 5 项已完成——**backlog 清空后由本 roadmap 接管序列**；新临时项仍先进 backlog、成型后入本表。
- 波次顺序可按业主指令调整；调整需在本文件留痕（谁/何时/为什么）。

## 变更记录

| 日期 | 变更 |
| --- | --- |
| 2026-11 | 初版：9 项立案（#171–#179），四波次 + 挂起清单 + 裁定清单 |
| 2026-11-30 | 第一轮四波次整体收官（#171–#179 + 追加 #182–#186 ADR-043 立案项全部 closed as completed）；三项业主裁定闭环（ADR-033 转 accepted / brew 评估「暂缓」 / 0.5.0 收口）；v0.5.0–v0.7.0 三轮发布门交付；状态行随收口更新 |
| 2026-11-30 | **第二轮立项**：业主裁定主攻 daemon Run 通道（T12a → CLI-8 → M7 /attach → 发布门 0.8.0），R2-1~R2-4 波次落盘；穿插小片与三个立案设计点登记 |
| 2026-11-30 | **第二轮整体收官**：R2-1（#193，2026-11-22）/ R2-2（#194，2026-11-23）/ R2-3（#195，2026-11-24）三个 Issue 全 closed as completed；R2-4 发布门以 v0.8.1 交付（tag 在位，#172 契约文档 47/47 锚点对齐 `check-protocol-docs.sh` PASS）。波次表回写 ✅ 状态列。剩余对齐 pi 差距转入 R3 候选（#198 footer 成本 / MM-5 粘贴图片 / TUI backlog 残余） |
