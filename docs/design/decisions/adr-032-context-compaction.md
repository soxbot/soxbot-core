# ADR-032：上下文压缩与预算管理（compaction + tool-output 预算）

- **状态**：draft（S2 评审中）
- **关联**：[adr-014](adr-014-concurrency-model.md)（Run 级串行——压缩只在 Run 边界执行）、[adr-015](adr-015-session-state-memory-model.md)（session state 内存模型）、[adr-016](adr-016-tool-registry-and-capability-governance.md)（工具输出治理同源）、[adr-030](adr-030-context-provenance.md)（`is_tool_output` 标记在压缩保留段不丢）、[adr-031](adr-031-background-task-wake.md)（Run 终止与事件派发模式复用）、#155（wire 契约——`Role::Tool` 需前导 assistant tool_calls，压缩不得拆对）
- **定位**：**通往「可从 pi 迁移」的第一块硬骨头**——长会话不压缩必然超窗，超窗即死（现状 TC-AC4-5：阻断失败）。

## 1. 背景

现状（代码事实）：

```text
run_with_history(model, history, goal)          // run.rs L134
  → messages = [system] + history + [goal]      // 全量装配，无截断
  → plan_request(estimate_tokens(...))          // capability.rs：估算 > context_window ⇒ 阻断失败
```

- **无 compaction**：core 无 compact/summarize 任何代码路径；会话历史只增不减。
- **fail-closed 已就位**：超窗是显式错误（TC-AC4-5「blocking not silent」）——这是对的底线，保留。
- **单条防线已有**：文件 read 截断（fs_tools `READ_LIMIT`）、bash 输出截断（#154 裁决 4A 口径）。
- **journal append-only**（`JournalLine`：Header/Message/Event/Run；schema v2）——磁盘真相全量保留，这为「标记式压缩」提供了天然地基。

**缺口**：任何真实工作会话（本项目单个 Issue 的台账对话就十几万 token）必然超窗；超窗后用户唯一出路是弃会话开新——丢上下文、丢连续性。pi 的对应能力 = compaction（本项目主 Agent 会话本身已被 pi 压缩过多次）。

## 2. 目标 / 非目标

**目标**：
1. 长会话在逼近窗口时**自动**压缩，压缩后继续工作（不弃会话）。
2. 压缩**可持久化**：journal 落标记，`resume` 后装配结果与当场一致。
3. 压缩**不静默丢信息**：fail-closed 红线延伸到压缩自身（压缩器失败 ⇒ 显式失败，不降级为机械截断）。
4. 单条工具输出爆炸由**独立预算防线**管（压缩管历史，预算管单条，两层正交）。
5. 全程**可观测**：事件 + `/context` 命令让用户看见占用与压缩动作。

**非目标**：
- 不做跨会话检索/RAG（历史语义检索另立 ADR）。
- 不做 mid-Run 自动压缩（Run 内超窗维持 fail-closed，见 D2）。
- 不做 embedding/向量化摘要。

## 3. 设计决策

### D1 触发策略（三层）

| 层 | 触发 | 动作 |
| --- | --- | --- |
| 自动 | Run 起飞前 estimate ≥ `compact_threshold × context_window`（默认 0.8） | 先压缩再起飞 |
| 手动 | `/compact` 命令 | 立即压缩（不管阈值） |
| 失败恢复 | Run 以 `ContextWindowExceeded` 失败 | v1：错误信息引导 `/compact`；**不自动重试**（待业主裁决 OQ-1） |

自动触发点 = 既有 `plan_request` 前置估算处（run.rs 起飞序列），不新增估算路径。

### D2 压缩执行点 = Run 边界（会话层）

- 压缩发生在**两个 Run 之间**（TUI 主循环在提交新 goal 前执行），**不在 Run 内部**。
- 理由：① ADR-014 Run 级串行 ⇒ Run 边界天然无并发；② mid-Run 压缩会改变进行中对话的语义（模型正在引用的上下文被抽走）。
- **Run 内部守卫保持现状**：每轮 estimate 超窗 ⇒ fail-closed 失败（TC-AC4-5 不回归）。Run 内增长由 D7 单条预算限幅，使「单 Run 撑爆窗口」在常规场景不可达。

### D3 压缩器 = self-summarization（模型自摘要）

- 用当前 provider 发一条**专用** summarize 请求：
  - **禁工具**（纯文本一问一答）；
  - **有界输出**：`max_tokens = compact_max_summary_tokens`（默认 4096）；
  - **结构化模板**：目标 / 约束与偏好 / 进展（已完成）/ 关键决策 / 后续步骤 / 关键上下文（六段式——与 pi 压缩摘要结构同源，已被实践验证可无损续作）。
- **失败 ⇒ fail-closed**：provider 报错 / 空输出 ⇒ 压缩失败显式报错（`CompactFailed`），**不降级为静默截断**（R3：不得为收口削弱诚实性）。用户出路：重试 `/compact` 或开新会话——两条都是显式动作。
- 嵌套压缩：输入已含上次摘要时，提示词要求**合并提炼**（旧摘要 + 新历史 → 新摘要），摘要不叠加膨胀。

### D4 保留策略（压缩点选择）

- `system` prompt **永不压缩**。
- 尾部保留：按 token 预算 `compact_keep_ratio × context_window`（默认 0.25）**从最新往回取整条消息**，不切半条。
- **配对完整性硬约束**（#155 契约）：压缩点不得落在 assistant `tool_calls` 与其 `Role::Tool` 回复**中间**——切割点如命中对内，向前退到对首。判定依据 `is_tool_output` 标记（ADR-030）+ 消息边界。
- 压缩点必须是 journal `seq` 边界（整条消息粒度）。

### D5 载体与持久化 = journal 标记（schema v2 → v3）

```rust
// model.rs JournalLine 新增变体（纯加变体 ⇒ 读 N-1 ✓；旧版读 v3 显式拒——fail-closed）
Compact {
    seq: u64,          // 行序号（journal 局部单调，同 Message.seq 口径）
    ts_ms: i64,
    cut_seq: u64,      // 压缩点：seq < cut_seq 的消息被摘要覆盖
    kept_from_seq: u64,// 保留段起点（≥ cut_seq；因配对回退可能 > cut_seq）
    summary: String,   // 六段式摘要全文
    est_tokens_before: u64,  // 诚实计量：压缩前装配估算
    est_tokens_after: u64,   // 压缩后装配估算（含摘要）
}
```

- **append-only 不改写**：历史 Message 行原样留在磁盘（真相全量）；`Compact` 是标记，装配层据此截取。
- schema v3 迁移走 `migrate.rs` 既有纪律（版本新于实现 ⇒ 显式报错）。
- **幂等**：装配只认**最后一个** `Compact` 标记（多次压缩 = 多个标记，仅末个生效）。

### D6 装配层（history assembly）

装配函数（会话层，供 `run_with_history` 调用方使用）：

```text
history_assembled = [ChatMessage::user("[〔历史压缩摘要〕\n" + summary)]  // 若存在 Compact 标记
                  + journal.messages(seq >= kept_from_seq)
```

- 摘要消息角色 = **`Role::User`** + 显式框界前缀（`is_tool_output = false`；不用 mid-conversation `Role::System`——部分 provider 只认首条 system，兼容面收窄，见 OQ-2）。
- 摘要是**自产文本**（模型写的），不适用 ADR-030 provenance 包裹；**保留段**内的工具输出边界标记原样透传（TC-9）。

### D7 工具输出统一预算（独立防线，与压缩正交）

- 现状：fs read 截断 ✓、bash 截断 ✓；**net/search 工具输出未过统一 cap**。
- 收口：全部工具输出过同一 cap 口径（复用 bash 截断实现，#154 裁决 4A 同源）；超限截断 + 尾注「已截断（原 N 字节）」。
- 单条上限默认与 bash 现值一致（不新造口径）。

### D8 事件与命令面

- `RunEvent::Compacted { est_before, est_after, kept_messages }`——TUI footer 显示「已压缩 xx%（a→b token，保留 N 条）」。
- 命令：`/compact`（手动压缩）+ `/context`（显示当前估算 / 窗口占用条 / 压缩历史）。

### D9 诚实计量

- footer 的 token 口径 = **装配后** messages 的估算（不是全量 journal——用户看见的即模型收到的）。
- 压缩请求自身的 token 消耗**计入会话台账**并显示（不隐藏成本）。
- 估算器复用 `estimate_tokens`（不新造第二口径）。

### D10 配置面

```json
{
  "compact_threshold": 0.8,        // 自动触发阈值（占 context_window 比例）
  "compact_keep_ratio": 0.25,      // 尾部保留（占窗口比例）
  "compact_max_summary_tokens": 4096
}
```

随 `Config` 走（与 `advisor_model` 等同层）；缺省即上表默认值。

## 4. 测试判据（TC）

| # | 判据 |
| --- | --- |
| TC-1 | 自动触发：mock 灌超阈值历史 → 起飞前先发 summarize 请求 → 后续 wire 请求 = summary + 保留段 + goal（逐条断言） |
| TC-2 | 配对完整性：构造 tool_calls/Tool 对跨切割点 → 切割点前移到对首，wire 无孤立 `Role::Tool` |
| TC-3 | journal 标记落盘 + `resume` 装配等价（压缩后 resume 的 history == 当场装配的 history） |
| TC-4 | schema：v2 文件被 v3 读 ✓；v3 文件被 v2 实现显式拒（fail-closed） |
| TC-5 | 压缩器失败 ⇒ `CompactFailed` 显式错误，历史零改动（不静默截断） |
| TC-6 | 嵌套压缩：二次压缩输入含旧摘要 → 输出为合并后的单摘要（不叠加） |
| TC-7 | `/compact` 手动 + `/context` 显示（TUI 命令面） |
| TC-8 | TC-AC4-5 不回归：Run 内每轮超窗仍阻断失败 |
| TC-9 | ADR-030 不回归：保留段工具输出 wire 仍带 provenance 包裹；摘要消息不包裹 |
| TC-10 | e2e：脚本灌 10 轮长历史 → 自动压缩 → 继续对话引用摘要内事实（可用性冒烟） |

## 5. 里程碑

| M | 内容 | 依赖 |
| --- | --- | --- |
| M1 | D5 journal 标记 + schema v3 + D6 装配层 + D3 压缩器 + D1 自动触发（core + runtime） | — |
| M2 | D7 工具输出统一预算收口 | M1（正交但同期收口口径） |
| M3 | D8 事件 + `/compact` `/context` 命令面 + TC-10 e2e | M1 |

## 6. 待业主裁决（OQ）

| # | 问题 | 建议 |
| --- | --- | --- |
| OQ-1 | `ContextWindowExceeded` 失败后：自动压缩+重试一次，还是仅提示 `/compact`？ | v1 仅提示（自动重试在阈值 0.8 下应不可达，属双保险） |
| OQ-2 | 摘要消息角色：`User` + 框界前缀 vs mid-conversation `System`？ | `User`（兼容面最宽） |
| OQ-3 | 默认阈值 0.8 / 保留 0.25 / 摘要上限 4096 是否合意？ | 按建议（pi 实践量级） |
| OQ-4 | 压缩请求的 token 消耗在 footer 单独标注还是并入累计？ | 并入累计 + `Compacted` 事件里带明细 |
