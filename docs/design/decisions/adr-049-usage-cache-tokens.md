# ADR-049: usage 契约扩展——StreamUsage / RunEvent::Usage / TuiEvent::Usage 增缓存分项

- 状态：**accepted**（#198 T2 交付；contract-compat L2 准入判据——契约类不可逆面变更同提交附 ADR）
- 日期：2026-11-30
- 关联：#198（footer token 成本显示）、ADR-023 D-24（footer 口径）、ADR-047（扩帧先例）、#108-T5（StreamUsage 引入）、#136 TUI-2（footer 计数段）

## 1. 背景与问题

#198 要求 footer 成本段按 input / output / cache_read / cache_write 四项计价（AC-1/AC-6），但 usage 链路五层（`StreamUsage` → `RunEvent::Usage` → `TuiEvent::Usage` → tui_bridge → footer）只有 input/output 两分项；`RunEvent::Usage` 注释明确登记「计费/缓存本仓无数据源，不显示」。provider 解析层两栈的 cache 字段**完全未接入**。

## 2. 决策

### 2.1 五层同帧扩展（Copy 结构 ⇒ 编译器强制全调用点更新）

| 层 | 扩展 | 语义 |
| --- | --- | --- |
| `StreamUsage`（core/provider/client.rs） | + `cache_read_tokens` / `cache_write_tokens: u64` | 单轮流式真值；`merge` 各分量取 max（anthropic 分块并集口径不变） |
| `RunEvent::Usage`（core/agent/events.rs） | + `cache_read` / `cache_write: u64` | 跨轮累计（同 `input`/`output` 的累计语义）；轮首估算帧与终局收口帧同链结转 |
| `TuiEvent::Usage`（shell-tui/event.rs） | + `cache_read` / `cache_write: u64` | 旁路事件（裁定 #5 不变）：状态机 `usage_cache_tokens` 新字段承接 |
| `tui_bridge`（cli） | 透传 | `translate_run_event` 一对一映射 |
| footer（shell-tui/render.rs） | `FrameCtx.usage_cache_tokens` | T4 成本段计价数据面（本 ADR 只铺数据面，成本段 T4 交付） |

### 2.2 wire 兼容性（L3/L4 论证）

- `RunEvent::Usage` 是 **core agent 进程内事件**，不直接上 wire；runtime 层映射到 `v1::BudgetUpdated`（proto 字段不动，多余分项**不透传**——`BudgetUpdated` 无 cache 字段，按 `..Default::default()` 留空）。daemon attach 面的 footer 成本展示走后续 T4 的帧扩展（届时另附 ADR/字段扫描），本 ADR 不改 `.proto`。
- 旧消费点兼容：所有既有 `RunEvent::Usage` 解构点用 `..` 或显式补 0 ⇒ 行为不变（cache=0 ⇒ 成本不计该分项，AC-6「provider 未提供分项按 0 计」）。

### 2.3 口径钉板（防两栈口径混用）

- anthropic：`input_tokens` **不含** `cache_read_input_tokens`；`cache_creation_input_tokens` = cache_write。
- openai：`prompt_tokens` **含** `prompt_tokens_details.cached_tokens`；cache_write 无此概念 ⇒ 恒 0。
- `StreamUsage::total()` **不含** cache 分项（used/上下文占用量纲不变）；成本计算（T4）按分项各自单价累加，**不得**用 `total()` 反推。

### 2.4 不造数纪律延续

分项缺失（provider 不给 / 解析不到）⇒ 0 ⇒ 呈现层不计该分项（宁缺勿假，ADR-023 同向）。

## 3. 后果

- 正向：footer 成本段（T4）有了诚实的四分项数据面；两栈 cache 字段首次接入。
- 代价：五层全部调用点同步更新（编译器强制，无遗漏风险）；`BudgetUpdated` 不承载 cache 分项（daemon attach 面成本展示待 T4 扩帧）。
- 回退：纯增量字段，revert 单提交即可。
