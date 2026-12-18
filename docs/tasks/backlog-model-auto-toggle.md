# Backlog — `/model auto` 作为意图路由开关（`plan-model-auto-toggle` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-model-auto-toggle.md`（状态 confirmed，2026-12-15）
- Issue：无（轻轨单元；业主未要求升格，R4 免 Issue）
- 确认日期：2026-12-15
- 状态：done（2026-12-16 记录回写；S1–S6 全部 done，末笔为 S6 文档登记 + 全量门禁收口）

## 1. 范围摘要

- Goal: 模型列表加 `auto` 保留项——选 `auto` ⇔ 意图路由开（`decision.enabled=true`）；选任何具体模型 ⇔ 路由关（`decision.enabled=false`）+ 该模型成为 `defaultModel`。一个入口同时管「路由开关」与「指定模型」，随时互切。
- Acceptance criteria: 见计划文档 AC-1–AC-5。
- Out of scope（计划文档已排除，不入板）：
  - `decision` 段 schema / `ModelRouter::assemble` 装配逻辑——零改动；
  - 既有 `/model <名>` 校验路径——零改动（只在其后追加「关路由」一步）；
  - config.json 手工编辑路径——不拦（既有 fail-open 兜底）；
  - 新配置字段 / 迁移——零新增（D1）；
  - 同 provider 省略前缀、状态区另起一行、路由关时打 ✗ 标——#218 已否决，沿用。

### 1.1 与计划文档切片的对应（按 to-backlog §1 重切：tracer bullet 先行）

计划文档的 S1 是「常量 + 谓词 + 单测」的横向层（没有可观察结果），按技能 §1 重切为端到端可见的首跳；其余切片按同一顺序加厚。

| 台账 id | 计划文档切片 | 重切说明 |
| --- | --- | --- |
| S1 | S1 + S2（文本命令半） | 合并为一条端到端：`/model auto` 从命令到落盘到回显 |
| S2 | S2（具体模型半） | 「选具体模型 ⇒ 关路由」+ 关闭回显 |
| S3 | S3 | 三个候选面（选择器 / 补全 / 循环） |
| S4 | S4 | 状态栏每帧重算 + 失败标记 |
| S5 | S5 | `--model auto` 旗标 |
| S6 | S6 | 文档 + 记账 + 全量门禁 |

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | `/model auto` 端到端：decision 段齐备时选中 ⇒ `decision.enabled=true` 落盘（`defaultModel` 不动）+ 成功回显；未齐备 ⇒ 当场拒绝、config 逐字节不变 | — | `TC-MAT-1-1`：`decision_ready()` 在 `decision` 段存在且 `model`/`low` trim 后非空 ⇒ true；缺段 / `model=None` / `low=Some("")` ⇒ false。`TC-MAT-1-2`：`/model auto`（齐备、`enabled=false`）⇒ config 落盘 `decision.enabled=true` 且 `defaultModel` 不变，回显含成功文案。`TC-MAT-1-3`：`/model auto`（未齐备）⇒ 回显 `TuiAutoUnavailable`，config 文件字节不变。`TC-MAT-1-4`：`/model <真实模型名>` 仍走原校验路径（回归：既有测试全绿） | `crates/runtime/src/config.rs`（`AUTO_MODEL` 常量 + `Config::decision_ready()` + 单测）、`crates/cli/src/tui_session.rs`（`apply_model_choice` 扩 `auto` 特判）、`crates/core/src/i18n/messages.rs`（`TuiAutoUnavailable` / `TuiAutoSelected` 三语） | M | done |
| S2 | 路由开着时选任一具体模型 ⇒ 落盘 `defaultModel=<名>` 且 `decision.enabled=false`；关闭回显在 `approvalAssist.enabled=true` 时追加「审批辅助同时停用」 | S1 | `TC-MAT-2-1`：路由开 + `/model <具体模型>` ⇒ `defaultModel=<名>` 且 `decision.enabled=false`。`TC-MAT-2-2`：路由本来就关 ⇒ 只写 `defaultModel`，config 内 `decision` 段逐字节不变。`TC-MAT-2-3`：`routing_off_note(true, cfg_after)` 在 `approvalAssist.enabled=true` ⇒ `Some` 含「审批辅助同时停用」；`approvalAssist` 缺 ⇒ `None`。`TC-MAT-2-4`：`apply_model_pick` 选别的 provider 的模型 ⇒ 同样关路由（`defaultProvider` + `defaultModel` + `enabled=false`） | `crates/cli/src/tui_session.rs`（`apply_model_choice` / `apply_model_pick` / 新纯函数 `routing_off_note`）、`crates/core/src/i18n/messages.rs`（`TuiRoutingOffNote` 三语） | M | done |
| S3 | 三个候选面都出现 `auto`（decision 齐备时）：选择器首行、`/model` 参数补全首位、`ctrl+p` 循环首位；路由开时「当前」只落在 `auto` | S1, S2 | `TC-MAT-3-1`：`open_model_picker`（齐备、路由开）⇒ `items[0]` 为 `auto`、`payloads[0]=="auto"`、`（当前）` 标记只在 `auto` 行、光标对准它。`TC-MAT-3-2`：未齐备 ⇒ 无 `auto` 行，列表与改动前逐字节相同。`TC-MAT-3-3`：`model_arg_candidates` 首位 == `auto`（齐备）/ 不含（未齐备）。`TC-MAT-3-4`：`model_cycle_candidates` 首位 == `auto`（齐备）；路由开时「当前位」= `auto` ⇒ forward 落到序列第 2 项 | `crates/cli/src/tui_session.rs`（`open_model_picker` L3975 / `model_arg_candidates` L3530 / `model_cycle_candidates` L4067）、`crates/core/src/i18n/messages.rs`（`TuiAutoDetail` 三语） | M | done |
| S4 | 状态栏 intent 段每帧从 `config.decision` 派生（热切换生效，无需重启）；`→` 后显实际执行目标（有 `high` 取 `high`，否则 `defaultModel`）；装配失败后选 `auto` 当场重置重试 | S1 | `TC-MAT-4-1`：路由开 + `decision.high` 非空 ⇒ 每帧显示 `{decision.model} (intent) → {high}`；`high` 空 ⇒ `→ {provider}/{defaultModel}`。`TC-MAT-4-2`：`/model auto` 后下一帧 intent 段出现；选具体模型后下一帧消失。`TC-MAT-4-3`：收到 `IntentRoutedDisabled` ⇒ 隐藏；再选 `auto` ⇒ 标记重置、下一帧重新装配成功则显示。`TC-MAT-4-4`：计价（cost 段）仍按 `defaultModel`，与显示目标分离。既有 #218 测试（`TC-ISB-*`）保持绿 | `crates/cli/src/tui_session.rs`（L5298 `intent_active` → `intent_failed`、L5321 / L10695 两处 `make_ctx` 调用、L5880 事件臂）、`crates/cli/src/main.rs`（`TuiInfo.intent_model` 字段退役 + 6 处测试字面量）、`crates/shell-tui/src/render.rs`（渲染层零改动，仅核对） | M | done |
| S5 | `--model auto` 作为开路由旗标：启动时应用一次（不每轮重放）；decision 未齐备 ⇒ exit 2 报错；与 `--provider` 同用 ⇒ 拒绝；`--models` 白名单跳过 `auto` | S1 | `TC-MAT-5-1`：`--model auto`（decision 齐备）⇒ 启动后 `decision.enabled=true`、`defaultModel` 未改。`TC-MAT-5-2`：`--model auto`（decision 缺段/不齐备）⇒ exit 2 + `ErrModelAutoNeedsDecision`。`TC-MAT-5-3`：`--provider x --model auto` ⇒ `ArgsError`。`TC-MAT-5-4`：`--model auto --models '*glm*'` ⇒ 不因白名单报错。`TC-MAT-5-5`：旗标只在启动应用一次——TUI 内随后 `/model <具体模型>` ⇒ 下一轮路由关（不被旗标抢回） | `crates/cli/src/args.rs`（`ModelTarget` L680 增 `auto: bool`、`target()` L694）、`crates/cli/src/main.rs`（L691 / L1538 / L1775 三处消费点）、`crates/core/src/i18n/messages.rs`（`ErrModelAutoNeedsDecision` 三语） | M | done |
| S6 | 文档登记 + 记账 + 全量门禁 | S3, S4, S5 | `TC-MAT-6-1`：`docs/design/product/cli-surface.md` 登记 `/model auto` 与 `--model auto` 语义（含「启动一次」与拒绝条件）。`TC-MAT-6-2`：`docs/tasks/fastlane.md` 每条切片追加一行（含 commit 与受影响门禁）。`TC-MAT-6-3`：`bash scripts/gate.sh all` rc=0 | `docs/design/product/cli-surface.md`、`docs/tasks/fastlane.md` | S | done |

> 纪律（to-backlog §1–§2）：
> - 每条切片独立可演示、独立可验收，大小适配单个上下文窗口；
> - `blocked_by` 只写**真实前置**，无边即并行可派（fanout 时排除有边的条目）；
> - **宽面重构例外**：本计划无（`render.rs` 渲染层零改动）。

### 2.1 TC 前缀声明

本计划用 `TC-MAT-<slice>-<n>`（Model Auto Toggle）。**已核空闲**：`grep -rn "TC-MAT" docs crates scripts` 命中 0；`gh issue list --state all --search "TC-MAT in:body"` 命中 0（2026-12-15）。

### 2.2 实现约束（从计划文档继承，防实现时跑偏）

1. **零新配置字段**（D1）：开关只写 `decision.enabled`；`defaultModel` 在选 `auto` 时**不动**（留着当回落基准）。
2. **`auto` 是保留字**（D2）：仅 `decision_ready()` 为真时进候选；未齐备 ⇒ fail-loud，不半写、不静默回落。
3. **两步顺序写**（D11）：先 `defaultModel`/`defaultProvider`，再 `decision.enabled=false`；第二步按 F4 不会因校验失败。
4. **旗标只启动应用一次**（D12）：与 `--offline` 的每轮重放不同款，代码注释须写明「避免旗标静默覆盖用户的显式选择」。
5. **`--provider` + `--model auto` 拒绝**（D13）：`auto` 没有 provider 语义。
6. **回显诚实**（D4）：开 / 关 / 拒绝三态都有回显；关路由且 `approvalAssist.enabled=true` ⇒ 追加「审批辅助同时停用」。
7. **计价与显示分离**：状态栏 `→` 后显示实际执行目标（D6），但 cost 段仍按 `defaultModel` 计价。
8. **渲染层零改动**：`footer_stats_line` 签名与分支不动（#218 机制已支持 `intent_model: Option<&str>`）。

## 3. 关键路径与并行度

- 关键路径（最长 blocked_by 链）：**S1 → S2 → S3 → S6**（四跳）。
- 可并行：**S4、S5**（都只依赖 S1，与 S2/S3 无依赖）——S1 完成后可三条并行推进（S2 / S4 / S5）。
- 依赖图：

```text
S1 ──┬── S2 ── S3 ──┐
     ├── S4 ────────┼── S6
     └── S5 ────────┘
```

> 说明：S2 / S3 / S4 都改 `crates/cli/src/tui_session.rs`，同文件顺序做（避免并行冲突）；S5 只碰 `args.rs` + `main.rs`，与三者文件无关，可真并行。

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-15 | S1 | `a8514116` | unit,coverage,ci-check,i18n | 绿 | `AUTO_MODEL` + `decision_ready()` + `apply_auto_choice`；TC-MAT-1-1~1-4 全绿；顺带修 `p2_model_picker_*` 两条既有 lang flake |
| 2026-12-15 | S2 | `27580af7` | unit,coverage,ci-check,i18n | 绿 | `turn_routing_off` + `routing_off_note`；TC-MAT-2-1~2-5 全绿；coverage 首跑遇既有 intercom flake，复跑绿 |
| 2026-12-15 | S3 | `0deba9e3` | unit,coverage,ci-check,i18n | 绿 | 选择器首行 `auto` + 路由开时「当前」只标 `auto`；补全首位；循环首位 + 当前位 = `auto`；TC-MAT-3-1~3-4 全绿；coverage 区域 94.05% |
| 2026-12-15 | S4 | `06189097` | unit,coverage,ci-check,i18n | 绿 | `intent_footer_parts` 每帧派生；`→` 后显实际执行目标（修既有 high 显示不一致）；`intent_failed` 只在配置变化时重置（D9）；TC-MAT-4-1~4-4 全绿；coverage 区域 94.05% |
| 2026-12-15 | S5 | `f890fdd0` | unit,coverage,ci-check,i18n | 绿 | `--model auto` 启动旗标：`ModelTarget.auto`、`--provider` 拒绝、白名单跳过、`apply_model_auto_or_exit` 只启动一次（结构断言 + 变异验证）；TC-MAT-5-1~5-5 全绿；coverage 区域 94.06% |
| 2026-12-15 | S6 | `bbe3f599` | ci-check（文档）；全量 `gate.sh all` | 绿 | `cli-surface.md` 登记 `/model auto` 与 `--model auto` 语义（§4 CLI-3 注 + 选择器段 + 能力表模型行）；全量 `gate.sh all` 在**干净工作树**上 passed=11 failed=0（首次在未提交的脏树上跑，negative/ledger 按设计返回 rc=2 WARN——提交后复跑 WARN 消失） |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
> 升格 Issue 的条件（发布批次 / Epic / 业主明示）见 AGENTS.md §4 R4/R6；发布批次 Release Note 引用本表 id。
