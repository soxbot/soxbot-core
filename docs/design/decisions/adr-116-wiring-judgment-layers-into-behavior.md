# ADR-116：#231 接线面——把 T3–T9 判定接进真行为

- 状态：已采纳
- 日期：2026-12-30
- 任务：#231（W1–W5）
- 前置：ADR-103（领域模型）、ADR-108（通知）、ADR-109（上下文/来源）、ADR-111（归属/策略）、ADR-115（落盘面）
- 轨道：轻轨（`contract_check=1`，本 ADR 与代码同提交）

## 1. 背景

Epic #229 的 T3–T11 落了纯判定层（`crates/core/src/project/` 9 个模块 + 133 单测），
#230 落了落盘面。但**没有一处代码按判定去做**：`/view-prompt` 不消费 `plan_context`、
`WakeRecord` 没人生成、`sweep_wait::Escalate` 不调 `classify`、没有 `/project` 斜杠、
`resolve_policy` 零调用点。判定是死的。

本轮把五处接起来（W1–W5），**不改判定层的语义**（那是 T3–T9 + ADR-114 已定的）。

## 2. 五条接线（每条一个「同一事实两个计算点」的判断）

### W1 上下文计划驱动层 5（AC-1）

**接线前**：`prompt::assembly::render_context_files` 自己算一遍「预算 / 优先级 / oversized」，
`project::context::plan_context` 又算一遍——两份实现，各有一套测试，接缝处没有相等断言。
`view_matches_assembly` 因此只能拿**测试里手拼的文本**当判据对象（真实装配文本它拿不到）。

**接线后**：层 5 的字节由 `plan_context` 产出（`assemble` → `render_context_files` →
`plan_context` → `ContextPlan::render_injected` 的形态），`/view-prompt` 的诊断行来自同一个
`ContextPlan::view()`。判据对象从「手拼文本」变成**装配层真的产出的那一段**。

三条裁定：

| # | 裁定 | 理由 |
| --- | --- | --- |
| 1 | **选择序 = 优先级序**（`items`：rank ↑ / level ↓ / source_id ↑）；**呈现序 = discovery 约定**（rank ↑ / level **↑** / source_id ↑，外层在前、最内层最后） | 预算是「先装谁」，呈现是「读起来谁最具体」。`prompt::discovery` 的既有裁决是「最内层最后追加」——接线不得把它翻成 rank 序（否则 `discovery_order_reflected_in_prefix` 会红，用户也会读到反的规则层次） |
| 2 | 用户级 `level = 0`，**项目级从 1 起**、由外向内递增 | 用户级与最外层若同为 0，排序退化成按 `source_id`（含临时目录名）⇒ **不稳定**；实测全量测试并发跑时红过一条（单跑绿）。层级必须唯一编码位置 |
| 3 | **provenance 行只进 `/view-prompt` 诊断视图，不进层 5 字节** | 层 1–5 的字节形状由**黄金前缀快照**钉死（`golden_prefix_literal_snapshot`），加行会破它。AC-8 要求的是「视图与实发一致」，由 `view_matches_assembly(实发文本)` 判；实发文本走 `render_injected` 时才带 provenance，层 5 仍保持原样 |

`ContextItem` 新增 `note: Option<String>`（承接 discovery 的 `AGENTS.override.md` 注记）与
`with_note()`；`render_injected()` 把 provenance + `### context file i: <path>`（含 `（note）`）
+ 正文拼出来，`oversized` 就地截断到预算字节（按字符边界回退）。

**裁定 3 已在上一次提交后收口（2026-12-30，ADR-117）**：层 5 现在**就是**
`ContextPlan::render_injected()` 的输出（`render_context_files` 只做
discovery → 项 → `plan_context`，**不再自己排版**）。因此：

- **唯一渲染器**：`render_injected`；
- **层 5 的字节带 provenance 行**（`[kind] source @ version (N bytes)`），
  `/view-prompt` 视图里同样看得见（同一份 `ContextPlan`）；
- AC-8 的判据对象 = **装配层真实产出的那段字节**（`segments[4].content`），
  不再是手拼文本——`tc_ac1_1_context_plan_drives_assembly_and_view_matches` 钉住。

原先「层 5 不含 provenance（保黄金前缀快照）」的裁定**已被推翻**：黄金前缀快照
（`golden_prefix_literal_snapshot`）的 fixture 是**空上下文文件**（`fixture(&[])`），
层 5 在那条快照里是占位 `(no context files)`，加 provenance 行**不会**破它——
之前的顾虑基于「层 5 有文件时形状被钉死」，实际并无此钟。

### W2 `Hold` → 真 `WakeRecord`（AC-2）

**接线前**：`notify::decide` 返回 `Hold{wake, quiet_since_ms}` 只是**打算**暂存汇报；
没人把它变成 `WakeRecord` 之前等待悬在半空——`WakeRegistry` 里没有这一条，到期不会有人被唤醒。

**接线后**：`notify::hold_wake_record(decision, wake_id, thread_id, now_ms, thresholds)`：
`hold_wake_params` 定「Quiet+基线 / 回退 TimeLimit」→ 定 `due_ms` → `WakeRecord::new(.., max_fires=1)`。
`due_ms` 取 `now + 10 分钟下限`（TimeLimit）或 `now + 1`（事件驱动的 Quiet/CatchUp，
`WakeRecord::new` 要求 `due > created`）。传错决策（不是 Hold）⇒ `Err`，不 panic。

### W3 `sweep_wait::Escalate` → `classify`（AC-3）

**接线前**：`SweepAction::Escalate` 没人消费——等用户等超时的升级通知永远发不出去，
或调用方「裸发」一条（绕过分类）。

**接线后**：`wake::escalate_report(action) -> Result<Option<Report>, NotifyError>`：
`Escalate` ⇒ `ThreadReport::Waiting{User{..}}` ⇒ **NeedsYou**（action_required）；
`FailThread` ⇒ `Outcome{Failed, recoverable:false, attempts: MAX}` ⇒ **Failed**
（`plan_recovery` 判 Terminal ⇒ 报）；`Orphaned` ⇒ `Unrecoverable` ⇒ **Failed** 且
`action_required=false`（无人可解，只告知）；`Healthy` ⇒ `Progress` ⇒ **None**（静默）。

> 注意 `FailThread` 那一路的 `action_required = true`（T6 ADR-108 §3 已定：`Failed` 来自
> `ThreadOutcome::Failed` 时是「需要你处理」；「无需行动」是 `Unrecoverable` 那一路）。

### W4 TUI `/project` 斜杠（AC-4）

`shell-tui`：`SlashAction::Project`（`/project`）+ `COMMANDS` 52→53 + `strs` 三语描述。
`cli`：诊断文本从 `main.rs` 抽进 lib 的 `project_cmd::project_diagnostics` +
`parse_project_action`（**一份渲染两处调**），CLI 的 `cmd_project` 与 TUI 的 `SA::Project`
都调它。两处分派面（主面 + 运行中面）都接上；未知子动作 ⇒ `TuiProjectUsage`（fail-loud，
不静默当 status）。

### W5 `resolve_policy` 接进 `agent::run`（AC-5）

**接线前**：`project::binding::resolve_policy` 零调用点（只有 `cmd_project policy` 诊断用）。

**接线后**：`AgentLoop` 新增 `policy_stack: PolicyStack`（缺省空栈）+ `with_policy_stack()` +
`effective_policy()` + `effective_allows_tool()`；`effective_toolset()` 在既有
`active_tool_defs`（角色/CLI 层）之后再按生效工具策略裁减（`deny` 优先、`allow: Some(空)` = 全禁）。

**只读**：本 ADR 不把生效 `approval` 接进审批闸门（闸门仍是既有唯一安全面）。
空栈 ⇒ `tools_from` 为空 ⇒ **提前返回、逐字节不变**（零行为变化）。

两层策略并存（诚实登记）：`project::binding::ToolPolicy`（Project 栈，**工具名**、逐层收紧）
与 `tools::registry::RolePolicy`（角色/CLI 旗标，**组**语义）——两者是「都放行才放行」的
交集，不是同一层的重复实现。W5 只接前者，**不改**后者的既有判定。

## 3. 测试（5 条，AC 逐条对应）

| 测试 | AC | 钉住什么 |
| --- | --- | --- |
| `tc_ac1_1_context_plan_drives_assembly_and_view_matches` | AC-1 | 层 5 由 `plan_context` 驱动；呈现序外层在前；`view_matches_assembly(实发)` 三判据；去 provenance ⇒ 假 |
| `tc_ac1_1_context_plan_oversized_still_truncates_in_place` | AC-1 | 预算裁定由 `plan_context` 给；oversized 就地截断 + 标记不丢 |
| `tc_ac2_1_hold_becomes_a_real_wake_record_for_each_presence` | AC-2 | 四种在场态各一条 Hold → `WakeRecord`；Quiet 无基线回退 TimeLimit；都能进 `WakeRegistry`；传错决策 ⇒ Err |
| `tc_ac3_1_escalate_goes_through_notify_classify` | AC-3 | Escalate ⇒ NeedsYou；FailThread ⇒ Failed(action_required)；Orphaned ⇒ Failed(无需行动)；Healthy ⇒ 静默 |
| `tc_ac4_1_tui_project_slash_uses_the_same_diagnostics` | AC-4 | `/project` 解析；TUI 与 CLI 文本**相等**；未知子动作 fail-loud；i18n 三语齐 |
| `tc_ac5_1_agent_loop_reads_effective_policy` | AC-5 | 空栈零变化；Project allow + Thread deny ⇒ 交集收紧；来源层记全；与 `RolePolicy` 两层 |

（`tc_ac4_1_status/policy_diagnostics_are_stable` 与 `parse_project_action_is_fail_loud`
在 `crates/cli/src/project_cmd.rs`。）

## 4. 后果

- 判定层到行为的五条缝都接上了；`crates/core/src/project/` 的模块数不变（无新增判定模块）。
- `AgentLoop` 新增一个字段（`policy_stack`）与三个方法（`with_policy_stack` /
  `effective_policy` / `effective_allows_tool`）——公开面新增，不改既有签名。
- `SlashAction` 新增 `Project` 变体、`COMMANDS` 52→53、i18n 新增 `TuiProjectUsage`。
- **仍未做（诚实登记）**：
  - `EffectivePolicy.approval` / `model` / `role` **未接**进闸门或选模（只读它们的诊断面）；
    接线这些会改审批行为，按 #231 §7 的风险表属「中/高」，需单独裁定。
  - ~~`/view-prompt` 的**层 5 字节**仍不含 provenance（裁定 3）；带 provenance 的实发形态见
    `ContextPlan::render_injected`，尚未接进 TUI 的 `/view-prompt` 输出。~~
    → **已做**（ADR-117）：层 5 改由 `render_injected` 出字节（**唯一渲染器**），provenance 行进实发。
  - ~~`soxbot project status` 的库面（读 `project_memory` / `session_bindings`）未接——
    目前只报判定层阈值与枚举。~~
    → **已做**（ADR-118）：`ProjectStore::read_snapshot`（只读、不建库不迁移）+ `[store]` 分节。
