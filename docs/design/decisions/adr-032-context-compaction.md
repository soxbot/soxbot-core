# ADR-032：上下文压缩与预算管理（compaction + tool-output 预算）

- **状态**：accepted（2026-10-13 业主批准；S2 两轮评审干净）
- **关联**：[adr-014](adr-014-concurrency-model.md)（Run 级串行——压缩只在 Run 边界执行）、[adr-015](adr-015-session-state-memory-model.md)（session state 内存模型）、[adr-016](adr-016-tool-registry-and-capability-governance.md)（工具输出治理同源）、[adr-030](adr-030-context-provenance.md)（`is_tool_output` 标记——**journal 回放路径既有缺口，本 ADR 不恶化**，见 D6/TC-9）、[adr-031](adr-031-background-task-wake.md)（Run 终止与事件派发模式复用）、#155（wire 契约）
- **定位**：**通往「可从 pi 迁移」的第一块硬骨头**——长会话不压缩必然超窗，超窗即死（现状 TC-AC4-5：阻断失败）。

> **v2 修订摘要**（2026-10-13，回应 S2 第一轮评审 1B+8M+7m+2n）：
> - **B1**：触发点改 **`run_once_in_session` 的 history 装载后、`run_with_history` 调用前**（复用 `estimate_tokens` 函数，非复用 `plan_request` 调用点）；删除「不新增估算路径」表述
> - **M1**：明确压缩操作对象 = journal Message 行（**仅 User/Assistant/System**——Tool 消息与 tool_calls 不入 journal，现状口径不变）；D4 改为泛化 **wire 合法性约束**；TC-2 改测真实边界场景
> - **M2**：连续同角色处理——保留段首条为 User ⇒ **摘要前缀合并进该条**（不新增独立 User 消息）；OQ-2 扩展
> - **M3**：TC-9 缩小为「摘要消息不包裹」；如实标注 journal 回放路径 provenance 为**既有缺口**（非本 ADR 引入，不修复，另立 Issue 待业主裁决）
> - **M4**：装配接口契约——`SessionStore::load_assembled_history()`；`run_once_in_session` 替换 `load_messages` 调用
> - **M5**：fork/import ⇒ Compact 标记**原样复制**；`copy_journal_lines` 加 Compact 匹配臂 + `append_compact`
> - **M6**：`RunEvent::Compacted` 派发点 = `run_once_in_session` 内压缩完成后、`run_with_history` 调用前（`on_event` 此时可用）
> - **M7**：小窗口回退——压缩后仍超窗 ⇒ keep_ratio 减半重试一次 ⇒ 仍超 ⇒ `CompactFailed`（提示换大窗口模型）；D10 加 `compact_min_keep_messages`
> - **M8**：TC-10 改确定性结构断言（移除模型行为断言）
> - **m1**：压缩成本记账 = `RunOnceOutcome` 新字段 `compact_cost_tokens` + 事件携带
> - **m2**：阈值 0.8 留 20% 裕量讨论（估算最坏偏差 ±20% ⇒ 实际最坏 0.96）
> - **m3**：`SlashAction::Context` 新变体（`Compact` 已在 slash.rs:18 注册，M3 接真实行为）
> - **m4**：D7 保留但 §2 明确**可独立交付**（M2 里程碑解耦）
> - **m5**：JSONL vs DB 迁移区分——Compact 纯 JSONL，**DB schema 不变（v2）**；JSONL `schema_version` 新建文件 bump v3，旧 v2 可读、v3 被旧代码 fail-closed 拒
> - **m6**：Compact 行**占一个 seq**（与 Message/Event/RunState 同口径）；`JournalLine::seq()` 加臂
> - **m7**：压缩请求复用 `timeout_budget(config)` 超时口径；超时 ⇒ `CompactFailed`；不自动重试
> - **n1**：D3 附录给出六段式 prompt 模板；TC-6 断言六段标题存在（非内容质量）
> - **n2**：§2 非目标明确 advisor 通道不参与（无状态单问一答）
>
> **v3 修订摘要**（2026-10-13，折叠 S2 第二轮 7m+1n——均为精度/枚举/覆盖补全）：
> - **m-r2-1**：`kept_from_seq` 注释改为「= cut_seq，当前合并方案下恒等，独立字段备未来扩展」
> - **m-r2-2**：D4 加限定——仅防压缩边界引入的**新**非法序列，保留段内部既有序列不处理
> - **m-r2-3**：D1 触发估算对象 = system + 装配 history + first_msg + goal 全量（与 `plan_request` 口径一致）
> - **m-r2-4**：新增 TC-13——`RunEvent::Compacted` 派发时机与 payload 断言
> - **m-r2-5**：D5 完整枚举 4 处穷尽 match 同步加臂点
> - **m-r2-6**：D9 注明 `RunOnceOutcome` 加字段的测试 mock blast radius
> - **m-r2-7**：D3/D6 压缩写入路径数据源——`load_raw_messages_with_seq()`
> - **n-r2-1**：附录 A prompt 补旧摘要识别标记

## 1. 背景

现状（代码事实）：

```text
run_once_in_session(...)                      // runtime/run.rs:784 区
  → store.load_messages(session_id)           // 全量 Vec<ChatMessage>（丢 seq/标记信息）
  → run_with_history(model, history, goal)    // core/agent/run.rs:134
      → messages = [system] + history + [goal]  // 全量装配，无截断
      → plan_request(estimate_tokens(...))      // 起飞前估算超窗 ⇒ 阻断失败（TC-AC4-5）
```

- **无 compaction**：core 无 compact/summarize 任何代码路径；会话历史只增不减。
- **fail-closed 已就位**：超窗是显式错误（TC-AC4-5「blocking not silent」）——这是对的底线，保留。
- **journal 现状口径**（v2 评审核实）：journal 只落 **User（goal）/ Assistant（文本投影）/ System（结论）** 三种 `MessageRecord`（`persist_turn` 只落 role+text）；**Tool 消息与 tool_calls 不入 journal**（Run 内瞬态）；`MessageRecord` 无 `is_tool_output` 字段（provenance 在 journal 回放路径**从未生效**——既有缺口，本 ADR 不恶化不修复，见 TC-9）。
- **journal append-only**（`JournalLine`：Header/Message/Event/RunState；非头行 seq 从 1 起严格 +1；fork/import 走 `copy_journal_lines` 穷尽 match）——「标记式压缩」有天然地基。
- **`SlashAction::Compact` 已注册**（slash.rs:18，当前无真实行为）——M3 接线即可。

**缺口**：任何真实工作会话必然超窗；超窗后唯一出路是弃会话开新。pi 的对应能力 = compaction（本项目主 Agent 会话本身已被 pi 压缩过多次）。

## 2. 目标 / 非目标

**目标**：
1. 长会话在逼近窗口时**自动**压缩，压缩后继续工作（不弃会话）。
2. 压缩**可持久化**：journal 落标记，`resume` 后装配结果与当场一致。
3. 压缩**不静默丢信息**：fail-closed 红线延伸到压缩自身（压缩器失败 ⇒ 显式失败，不降级为机械截断）。
4. 单条工具输出爆炸由**独立预算防线**管（D7——**与压缩正交、可独立交付**，M2 里程碑解耦，不阻塞 M1/M3）。
5. 全程**可观测**：事件 + `/context` 命令让用户看见占用与压缩动作。

**非目标**：
- 不做跨会话检索/RAG（历史语义检索另立 ADR）。
- 不做 mid-Run 自动压缩（Run 内超窗维持 fail-closed，见 D2）。
- 不做 embedding/向量化摘要。
- **不扩展 journal 消息口径**（不把 Tool 消息/tool_calls 纳入 journal——保持轻量；provenance 回放缺口另立 Issue，待业主裁决确认项 1）。
- **advisor 通道不参与压缩**（advisor 调用是无状态单问一答，不积累历史，ADR-031 口径）。

## 3. 设计决策

### D1 触发策略（三层）

| 层 | 触发 | 动作 |
| --- | --- | --- |
| 自动 | 会话层装配后 estimate ≥ `compact_threshold × context_window`（默认 0.8） | 先压缩再进 Run |
| 手动 | `/compact` 命令（`SlashAction::Compact` 已注册，M3 接真实行为） | 立即压缩（不管阈值） |
| 失败恢复 | Run 以 `ContextWindowExceeded` 失败 | v1：错误信息引导 `/compact`；**不自动重试**（OQ-1） |

**触发点（B1 修订）**：自动触发检查在 **`run_once_in_session`（runtime 层）的 history 装载之后、`run_with_history` 调用之前**执行。**触发估算对象（m-r2-3）= system_prompt + `load_assembled_history` 结果 + first_msg + goal 的完整装配（与 Run 内 `plan_request` 口径一致）**——避免「会话层未触发 → Run 内 plan_request 阻断」的漏判窗口。压缩因此发生在 Run 边界（会话层），与 D2 一致。

**估算精度与裕量**（m2）：`estimate_tokens` 为字符级粗估（误差最坏约 ±20%）。阈值 0.8 ⇒ 估算命中阈值时实际占用最坏 0.96，仍低于 1.0——20% 裕量即为此设计。未来引入精确 tokenizer 时可上调阈值。

### D2 压缩执行点 = Run 边界（会话层）

- 压缩发生在 `run_once_in_session` 内、`run_with_history` 调用之前——**两个 Run 之间**的会话层，不在 Run 内部。
- 理由：① ADR-014 Run 级串行 ⇒ 此点天然无并发；② mid-Run 压缩会改变进行中对话的语义。
- **Run 内部守卫保持现状**：每轮 estimate 超窗 ⇒ fail-closed 失败（TC-AC4-5 不回归）。Run 内增长由 D7 单条预算限幅。

### D3 压缩器 = self-summarization（模型自摘要）

- 用当前 provider 发一条**专用** summarize 请求：
  - **禁工具**（纯文本一问一答）；
  - **有界输出**：`max_tokens = compact_max_summary_tokens`（默认 4096）；
  - **超时**（m7）：复用 `timeout_budget(config)` 超时口径；超时 ⇒ `CompactFailed`（与 provider 报错同处理）；**不自动重试**。
  - **prompt 模板**（n1，六段式——与 pi 压缩摘要结构同源，附录 A）。
- **写入路径数据源**（m-r2-7）：压缩逻辑需带 seq 的原始行（定 `cut_seq`）——经 store 新增 `load_raw_messages_with_seq() -> Vec<(u64, MessageRecord)>` 读取，**不经** `load_assembled_history`（后者仅返回 `Vec<ChatMessage>` 无 seq，只服务消费/读取路径）。
- **失败 ⇒ fail-closed**：provider 报错 / 超时 / 空输出 ⇒ `CompactFailed` 显式报错，**不降级为静默截断**（R3）。用户出路：重试 `/compact` 或开新会话。
- **嵌套压缩**：输入已含旧摘要 ⇒ prompt 要求**合并提炼**（旧摘要 + 新历史 → 新摘要），摘要不叠加膨胀。TC-6 断言输出含六段标题（结构断言，非内容质量）。

### D4 保留策略（压缩点选择）

- `system` prompt **永不压缩**。
- 尾部保留：按 token 预算 `compact_keep_ratio × context_window`（默认 0.25）**从最新往回取整条 Message 行**，不切半条。
- **压缩点必须是 journal `seq` 边界**（整条消息粒度）。
- **泛化 wire 合法性约束**（M1 修订——原「配对完整性」基于错误 journal 模型，journal 只含 User/Assistant/System）：
  - 压缩点选择不得使装配结果产生 **wire 非法序列**——已知约束 = **连续同角色**（M2：保留段首条为 User ⇒ 摘要前缀合并，见 D6）；
  - **本约束仅防止压缩边界引入的「新」非法序列；保留段内部既有序列保持原状**（m-r2-2——既有问题，非本 ADR 引入或修复）；
  - Tool 消息与 tool_calls 不入 journal（现状），压缩操作对象仅为 Message 行——**不存在拆对问题**；
  - 未来若扩展 journal 口径（确认项 1 选 A），本约束升级为显式配对判定。
- **小窗口回退**（M7）：压缩后装配估算仍超窗 ⇒ `compact_keep_ratio` 减半重试压缩一次（下限 `compact_min_keep_messages` 条，默认 0 = 允许全压缩）；仍超窗 ⇒ `CompactFailed`（错误信息提示换更大窗口模型）。

### D5 载体与持久化 = journal 标记

```rust
// model.rs JournalLine 新增变体（serde 后向兼容：旧文件无 Compact 行，新代码读取不报错）
Compact {
    seq: u64,                 // 行序号——占一个 seq，与 Message/Event/RunState 同口径（m6）
    ts_ms: i64,
    cut_seq: u64,             // 压缩点：seq < cut_seq 的 Message 被摘要覆盖
    kept_from_seq: u64,       // 保留段起点（= cut_seq；当前合并方案下两者恒等，独立字段备未来口径扩展）
    summary: String,          // 六段式摘要全文
    est_tokens_before: u64,
    est_tokens_after: u64,    // 压缩后装配估算（含摘要）
    compact_cost_tokens: u64, // 压缩请求自身消耗（m1，诚实计量）
}
```

- **append-only 不改写**：历史 Message 行原样留在磁盘；`Compact` 是标记，装配层据此截取。
- **seq 连续性**（m6）：`Compact` 行经 `write_and_remember` 追加，`next_seq` 自增；`JournalLine::seq()` 加 `Compact` 匹配臂返回 `Some(seq)`——参与 `SessionJournal::open` 的严格 +1 校验。
- **JSONL vs DB 迁移区分**（m5）：`Compact` **纯 JSONL**，不涉及 DB ⇒ **DB schema 版本不变（v2）**；JSONL `schema_version` **新建文件 bump 到 3**；旧 v2 文件被 v3 代码正常读取（serde 兼容）；v3 文件被 v2 代码拒（`SessionJournal::open` 的 `schema_version > CURRENT` fail-closed，既有逻辑覆盖）。`migrate.rs` 不需要新增步骤。
- **幂等**：装配只认**最后一个** `Compact` 标记。
- **fork / import**（M5）：`copy_journal_lines` 新增 `Compact` 匹配臂（调用新 `append_compact`）——**标记原样复制**，fork 后装配结果与源会话一致（import 同口径）。
- **穷尽 match 同步加臂点**（m-r2-5，共 4 处）：① `JournalLine::seq()`（model.rs:308）返回 `Some(seq)`；② `SessionJournal::open` seq 连续性校验（journal.rs:156，独立 match 非调 `seq()`）；③ `copy_journal_lines` 行 match（store.rs:915）；④ `copy_journal_lines` seq 提取（store.rs:939）。建议统一走 `JournalLine::seq()` 消除重复（实现期裁量）。

### D6 装配层（history assembly）

**接口契约**（M4）：

```rust
// store.rs 新增
SessionStore::load_assembled_history(&self, session_id: &str) -> Result<Vec<ChatMessage>>
// 内部：读 journal 全量行 → 找最后一个 Compact 标记 → 按 kept_from_seq 过滤 Message 行
//      → 构造摘要消息（按下述合并规则）→ 返回装配后 history
```

`run_once_in_session` 将 `load_messages` 调用替换为 `load_assembled_history`。

**摘要消息形态**（M2 修订）：

- 无 Compact 标记 ⇒ 原样返回（零行为变化）。
- 有标记且保留段首条为 **Assistant** ⇒ 摘要作为独立消息插在最前：`Role::User` + 框界前缀 `〔历史压缩摘要〕`（`is_tool_output = false`——自产文本，不适用 ADR-030 包裹）。
- 有标记且保留段首条为 **User** ⇒ **摘要文本前缀合并进该条**（`〔历史压缩摘要〕\n{summary}\n──\n{原文}`），**不新增独立 User 消息**——避免连续 User 在 Anthropic 等严格交替 provider 上被拒（OQ-2 扩展：独立 User 消息 vs 前缀合并，建议后者为默认）。
- 保留段消息从 journal 加载 ⇒ 全部 `is_tool_output = false`（现状——provenance 包裹在 journal 回放路径从未生效，**既有缺口非本 ADR 引入**；TC-9 因此缩小断言范围，缺口修复另立 Issue，待业主确认项 1）。

### D7 工具输出统一预算（独立防线，可独立交付）

- 现状：fs read 截断 ✓、bash 截断 ✓；net/search 工具输出未过统一 cap。
- 收口：全部工具输出过同一 cap 口径（复用 bash 截断实现，#154 裁决 4A 同源）；超限截断 + 尾注。
- **与压缩正交**：M2 里程碑独立交付，不阻塞 M1/M3；实现问题互不牵连。

### D8 事件与命令面

- `RunEvent::Compacted { est_before, est_after, kept_messages, compact_cost_tokens }`。
- **派发点**（M6）：`run_once_in_session` 内压缩完成后、`run_with_history` 调用前——`on_event` 回调此时可用（`run_once_in_session` 接收该参数）。TUI footer 显示「已压缩 xx%（a→b token，保留 N 条，成本 c）」。
- 命令：`/compact`（`SlashAction::Compact` 已注册，接真实行为）+ `/context`（**`SlashAction::Context` 新变体**（m3）——解析/completion/help 表同步；显示当前估算 / 窗口占用条 / 压缩历史）。

### D9 诚实计量

- footer 的 token 口径 = **装配后** messages 的估算（用户看见的即模型收到的）。
- **压缩成本记账**（m1）：`RunOnceOutcome` 新字段 `compact_cost_tokens`（本 Run 前发生的压缩消耗，session 级累计由此聚合）；`RunEvent::Compacted` 携带明细；footer 并入累计显示（OQ-4 建议）。**实现注记**（m-r2-6）：加字段后生产构造点用 `..outcome` 展开不受影响；测试 mock 50+ 处需同步更新（建议加 `Default` 或构造 helper 减少 blast radius）。
- 估算器复用 `estimate_tokens`（不新造第二口径）。

### D10 配置面

```json
{
  "compact_threshold": 0.8,          // 自动触发阈值（占 context_window 比例；含 20% 估算裕量设计）
  "compact_keep_ratio": 0.25,        // 尾部保留（占窗口比例；小窗口回退时减半）
  "compact_max_summary_tokens": 4096,
  "compact_min_keep_messages": 0     // 保留段最少条数（0 = 允许全压缩）
}
```

随 `Config` 走；缺省即上表默认值。

## 4. 测试判据（TC）

| # | 判据 |
| --- | --- |
| TC-1 | 自动触发：mock 灌超阈值历史 → 会话层先发 summarize 请求 → 后续 wire 请求 = 摘要 + 保留段 + goal（逐条断言） |
| TC-2 | **连续同角色边界**（M1 修订）：保留段首条为 User ⇒ 摘要前缀合并且装配无连续独立 User 消息；首条为 Assistant ⇒ 独立摘要消息（M2 两种形态各测） |
| TC-3 | journal `Compact` 标记落盘（seq 连续性 ✓）+ `resume` 装配等价（压缩后 resume 的 history == 当场装配的 history） |
| TC-4 | JSONL 版本：v2 文件被 v3 代码读 ✓；v3 文件被 v2 代码显式拒（fail-closed）；DB schema 不变 |
| TC-5 | 压缩器失败（provider 报错 / 超时 / 空输出）⇒ `CompactFailed` 显式错误，journal 零改动（不静默截断） |
| TC-6 | 嵌套压缩：二次压缩输入含旧摘要 → 输出为合并后的单摘要（断言含六段标题，不叠加） |
| TC-7 | `/compact` 手动（已注册变体接真实行为）+ `/context` 显示（新变体） |
| TC-8 | TC-AC4-5 不回归：Run 内每轮超窗仍阻断失败 |
| TC-9 | **缩小范围**（M3 修订）：摘要消息 `is_tool_output = false` 不带 provenance 包裹；**不**断言保留段回放包裹（journal 回放 provenance 为既有缺口，另立 Issue） |
| TC-10 | **确定性结构断言**（M8 修订）：脚本灌 N 轮长历史 → 断言自动触发（`Compact` 标记落盘 + wire 请求含摘要 + 保留段）→ 压缩后 wire 请求 token 估算 < 压缩前 |
| TC-11 | 小窗口回退（M7）：4K 窗口 mock ⇒ keep_ratio 减半重试一次；仍超 ⇒ `CompactFailed` 带换模型提示 |
| TC-12 | fork：已压缩会话 fork 后装配与源一致（`copy_journal_lines` Compact 臂） |
| TC-13 | **事件派发**（m-r2-4）：`RunEvent::Compacted` 在 wire 请求**前**派发（时序断言），payload 含 `est_before`/`est_after`/`kept_messages`/`compact_cost_tokens` 且 `est_after < est_before` |

## 5. 里程碑

| M | 内容 | 依赖 |
| --- | --- | --- |
| M1 | D5 journal 标记 + D6 装配层（`load_assembled_history` + 合并规则）+ D3 压缩器 + D1 触发（runtime 层）+ D9 成本记账 | — |
| M2 | D7 工具输出统一预算收口（**可独立交付，与 M1/M3 解耦**） | —（正交） |
| M3 | D8 `RunEvent::Compacted` + `/compact` 接线 + `/context` 命令面 + TC-10 | M1 |

## 6. 待业主裁决（OQ / 确认项）—— 已裁决

**业主裁决（2026-10-13）：§6 全部按建议。**

| # | 问题 | 裁决 |
| --- | --- | --- |
| OQ-1 | `ContextWindowExceeded` 失败后：自动压缩+重试一次，还是仅提示 `/compact`？ | **仅提示** |
| OQ-2 | 摘要消息形态：保留段首条 User ⇒ 前缀合并（默认建议）vs 恒独立 User 消息？ | **前缀合并** |
| OQ-3 | 默认阈值 0.8 / 保留 0.25 / 摘要上限 4096 / 最少保留 0 是否合意？ | **按建议** |
| OQ-4 | 压缩请求 token 消耗：并入累计 + 事件带明细？ | **按建议**（D9 已按此落） |
| 确认-1 | journal 消息口径：B 保持轻量（Tool 不入 journal，provenance 回放缺口另立 Issue）vs A 扩展全量消息类型？ | **B**（保持轻量） |
| 确认-2 | D7 工具输出预算：保留本 ADR（M2 独立交付）vs 拆独立 ADR？ | **保留** |
| 确认-3 | 小窗口回退（M7/TC-11）：v1 纳入 vs 文档标注不支持？ | **纳入** |

## 附录 B：参数化扩展（#175，2026-10-15 追加）

v1 固定参数（OQ-3 默认值）升级为可配置，键面与匹配语义：

- **新增键**（`compact` 段，键表与校验矩阵见 [`docs/schema/config/compact.md`](../../schema/config/compact.md)）：
  `reserveTokens`（触发线/保留预算统一扣减，对齐 pi 语义）、`keepRecentTokens`（保留段 tokens 下限）、
  `modelOverrides[]`（按 provider/model 覆盖）、`branchSummary`（摘要生成独立参数，T3）。
- **取参单一真源**：`CompactConfig::params_for(provider, model)` → core `CompactParams`；
  三处取参点（run 边界自动压缩 / `/compact` 手动 / `context_snapshot`）统一走它，
  热切换模型即时生效。**零配置缺省 = v1 行为逐字节一致**（AC-3）。
- **覆盖匹配**：双精确 > 仅 provider 精确 > provider 通配；同 rank 撞号后条胜出
  （条目级整体替换，不做字段级合并）。
- **fail-closed**：数值域越界/负值在 `Config::validate` 拒且错误文案定位字段路径（AC-5）；
  覆盖条目 provider/model 双缺省拒（无效果配置）；`branchSummary.thinking` 非法档位拒。
- **AC-4 参数来源**：journal `Compact` 行型不动；压缩落盘后旁路追加 `compact.params`
  Event 行（provider/model/参数面/`source: auto|manual`）——诊断可追溯本次压缩用的
  参数与来源。

## 附录 A：压缩 prompt 模板（n1）

```text
你是对话压缩器。把以下对话历史压缩为一份结构化摘要，供后续对话继续使用。

要求：
- 保留全部可操作信息：文件路径、命令、提交哈希、Issue 编号、业主裁决、门禁结果。
- 输入中以「〔历史压缩摘要〕」开头的消息段落为上一轮压缩摘要，需与新历史合并提炼为一份新摘要（不叠加）。
- 六段结构，每段标题固定如下（空段写「无」）：
  ## 目标
  ## 约束与偏好
  ## 进展（已完成）
  ## 关键决策
  ## 后续步骤
  ## 关键上下文
- 不复述原文长段；只留事实与结论。
- 输出只有摘要本身，无前言后语。

[历史开始]
{history_text}
[历史结束]
```
