# ADR-028：双模型协作第一轴——**advisor 顾问工具**（主模型自主咨询更强模型）

- **状态**：accepted（2026-10-09，业主裁定 D1~D7 全默认，[#151](https://github.com/soxbot/soxbot-core/issues/151) 三轮评审干净）
- **归属**：[#151](https://github.com/soxbot/soxbot-core/issues/151)（feat(model): advisor 顾问工具）
- **上游**：业主提案「决策点咨询更强模型」→ Issue #151 立案 → D1~D7 裁决（comment `6080692938`）

## 1. 背景

sox.bot 当前是**单模型** agent loop（主模型独占决策 + 工具执行）。业主提出：**关键决策点
能否显式咨询一个更强模型**（例如主模型是轻量档、顾问是重量档），形成「双模型协作」。

这不是「换模型」（`/model` 已支持），而是**主模型在执行过程中主动唤起一个顾问模型做一次
只读咨询**，拿到建议后由**主模型自己**决定是否采纳——主模型始终是执行唯一主体。

## 2. 决策（D1~D7，业主全默认裁决）

| # | 决策点 | 选择 | 理由 |
| --- | ------ | ------ | ------ |
| D1 | 执行形态 | **agent-loop 拦截**（非独立进程） | 顾问复用主 loop 的 transport/凭据/journal；不新增进程拓扑 |
| D2 | Declined 回执 | **内置模板**（非报错） | 顾问拒绝时给出结构化建议而非 panic；主模型可据此调整 |
| D3 | rank | **声明制 `Option<u32>`**（可选） | 不强制所有模型声明；声明时做配对校验，未声明则跳过 |
| D4 | 触发 | **模型自主**（prompt 不写硬规则） | 由主模型判断「何时需要咨询」；避免规则引擎化 |
| D5 | 启停 | **工具选择层 `active_tool_defs`**（非 config 旗标） | 复用 #115 三面同源注入；未配置 ⇒ 三面逐字节不变 |
| D6 | 审批 | **免审批**（只读子会话） | 顾问无工具、无副作用 ⇒ 无需审批闸门 |
| D7 | 记账 | **`advising.finished` + `/runs` 单列** | 顾问 token 独立可审计；不混入主模型 usage |

## 3. 注入面（F8 闭合：同一模式 × 3 调用点）

`advisor_tool_def()` 是**静态构造器**（不在 `TOOL_TABLE` / `Registry::build`），由各调用点
**输入侧 push** 到 `active_tool_defs` 的入参 `defs`——`active_tool_defs` 签名**零变化**。

| 调用点 | 文件:行 | 注入内容 |
| ------ | ------ | ------ |
| ① request.tools | `agent/run.rs:202` | `defs.push(advisor_tool_def())` |
| ② 系统提示工具段 | `runtime/run.rs` `run_once_with_prompt`（`assembly.rs:287 tools_section`） | `all_defs` push 后传入 `assemble_system_prompt_with` |
| ③ `/view-prompt` | `runtime/run.rs:848` | 同 ①② |

**未配置顾问 ⇒ 三面逐字节与现状一致**（AC-11 零回归）：`advisor_tool_def()` 仅在
`advisor.is_some()` 时 push。

## 4. 与 Claude（Anthropic）的差异表

sox.bot 的 advisor 与 Claude Code 的子代理（sub-agent）是两种不同的「多实体协作」设计；
差异登记如下（**≥4 条**，逐条附理由）：

| # | 维度 | sox.bot advisor（#151） | Claude Code 子代理 | 差异理由 |
| --- | ------ | ------ | ------ | ------ |
| 1 | **协作轴** | 双**模型**协作（主+顾问，可跨 provider/跨档） | 单模型多**代理**（同模型，任务分片） | sox.bot 的轴是「能力互补」（轻量主模型 + 重量顾问），不是「任务分片」 |
| 2 | **触发方** | 主模型**自主**调用 `advisor` 工具（D4） | 主代理**显式 spawn** 子代理（预设任务） | sox.bot 让主模型判断「这一步值不值得咨询更强模型」，不预设何时问 |
| 3 | **顾问权限** | **只读、无工具、全量会话**（D6 免审批） | 子代理有**完整工具集**（可读写执行） | sox.bot 顾问只「看 + 建议」，执行权始终在主模型；隔离副作用 |
| 4 | **回执** | **三态**（Done / Declined / Error）诚实回主模型（D2） | 子代理返回结果（成功/失败二态） | sox.bot 的 Declined 不静默——顾问「拒绝」也是一种信号，主模型可据此调整 |
| 5 | **配对** | **rank 声明制**（顾问 rank ≥ 主模型，D3） | 无 rank 概念 | sox.bot 防止「弱问强」无意义调用（轻量问更轻量没意义） |
| 6 | **记账** | `advising.finished` journal 事件 + `/runs` **单列**（D7） | 子代理 token 合并入主代理 | sox.bot 顾问 token **独立可审计**，不混入主模型 usage（成本归因清晰） |

## 5. 后果

### 正面

- 主模型可在关键决策点获得更强模型的只读建议，**不放弃执行权**；
- 跨 provider 协作（如 openai 主模型 + anthropic 顾问）开箱即用；
- 未配置 ⇒ 零回归（AC-11 三面逐字节不变）；
- 顾问 token 独立记账，成本归因清晰。

### 负面

- 顾问调用有**额外延迟与 token 成本**（主模型须等顾问完成才能继续）；
- rank 是声明制，**未声明 rank 的模型不校验**（依赖 models.json 作者自觉）；
- 顾问只读无工具 ⇒ 不能让顾问代为执行（这是设计意图，非缺陷）。

## 6. 替代方案（未采纳）

- **A 独立进程顾问**：拓扑复杂、凭据/journal 要跨进程同步——D1 否决（复用 agent loop）。
- **B 规则触发**（「每 N 步必问」）：规则引擎化、僵化——D4 否决（模型自主）。
- **C 顾问有工具**：副作用扩散、审批复杂——D6 否决（只读免审批）。
- **D rank 强制声明**：存量模型全部要改 models.json——D3 否决（可选声明制）。

## 7. 待验证

- **T5 真机 PTY 冒烟**（TC-SMK-1）：双真模型（openai 主 + anthropic 顾问）端到端走通；
- **顾问 Declined 可复现性**：真实模型在何种 prompt 下 Declined（当前靠内置模板兜底）。
