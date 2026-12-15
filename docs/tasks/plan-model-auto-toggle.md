# Plan — `/model auto` 作为意图路由开关（model-auto-toggle）

> 产出自 `socratic-plan` 访谈（2026-12-15；业主 shorthand：R1 = 1A 2A 3A 4A 5A 6A；R2 = 7A 8A 9B 10A；R3 = 「可以定稿」）。

- 状态：confirmed
- 确认日期：2026-12-15

## Plan summary

- Goal: 在模型列表加 `auto` 保留项——选 `auto` ⇔ 意图路由开（`decision.enabled=true`）；选任何具体模型 ⇔ 路由关（`decision.enabled=false`）+ 该模型成为 `defaultModel`。一个入口同时管「路由开关」与「指定模型」，随时互切。
- Constraints:
  - 零新配置字段——复用 `decision.enabled` + `defaultModel`，无迁移、无 schema 变更。
  - `auto` 是**保留字**：仅当 `decision` 段已配置（`model` + `low` 齐备）时出现在候选/命令面；未配置时 `/model auto` 当场拒绝（fail-loud，不静默）。
  - 既有 `/model <名>` 行为逐字节不变（校验 → 写 `defaultModel` → 热生效，同一条 `apply_model_choice` 路径）。
  - i18n：新增回显文案三语进表（`Key` 枚举编译期强制，棘轮不破）。
- Acceptance criteria:
  - AC-1 选择器：`/model` 弹出的列表首行出现 `auto`（decision 段配置齐备时）；选中 ⇒ `decision.enabled=true` 落盘，回显路由已开。
  - AC-2 选择具体模型 ⇒ `defaultModel=<名>` 落盘且 `decision.enabled=false`（两键一次回显，落盘走既有 `config_ops::set` 原子写）。
  - AC-3 文本命令 `/model auto` 与选择器同语义、同落盘路径；decision 段未配置 ⇒ 明确报错拒绝，不半写。
  - AC-4 状态栏：路由开 ⇒ `decision.model (intent) → 实际执行模型`（既有 #218 渲染机制，无需改动）；路由关 ⇒ intent 段消失、只显执行模型。
  - AC-5 路由关时 `approvalAssist` 随停（复用同一 router，业主知情接受，回显提示「审批辅助同时停用」）。
- Out of scope:
  - `decision` 段 schema / `ModelRouter::assemble` 装配逻辑——零改动。
  - 既有 `/model <名>` 校验路径——零改动（只在其后追加「关路由」一步）。
  - config.json 手工编辑路径——不拦（既有 fail-open 兜底）。
- Decisions taken:
  - D1 = **开关落 `decision.enabled`**（A）：选 auto ⇒ enabled=true；选具体模型 ⇒ enabled=false + defaultModel=<名>。零新字段、零迁移。
  - D2 = **auto 保留字、条件出现**（A）：仅 `decision.model` + `decision.low` 齐备时入候选；未齐备时命令报错，不静默。
  - D3 = **双入口同落盘**（A）：选择器行 + `/model auto` 文本命令走同一条 `apply_model_choice` 扩展路径。
  - D4 = **回显诚实**（A）：开/关/拒绝三态都有明确回显；关路由时若 `approvalAssist.enabled=true`，回显追加「审批辅助同时停用」。
  - D5 = **`ctrl+p` 循环含 `auto`**（Q4A）：`auto` 排首位（与选择器同序同源）。
  - D6 = **状态栏 `→` 后显实际执行目标**（Q5A）：有 `high` 取 `high`，否则 `defaultModel`；计价仍按 `defaultModel`。
  - D7 = **开关落 `decision.enabled`**（Q1A）/ **auto 条件出现**（Q2A）/ **双入口**（Q3A）/ **approvalAssist 随停**（Q6A）。
  - D8（7A）· 选择器里只标 `auto` 行为「当前」；`defaultModel` 行不标（路由开时它只是回落备忘）。
  - D9（8A）· 装配失败后用户再选 `auto` ⇒ 重置失败标记、下一轮重新装配（无需重启会话）。
  - D10（9B）· `--model auto` 也是开路由的旗标（业主选 B，非推荐 A）。
  - D11（10A）· 「选具体模型 = 关路由」保持两步顺序写（先 `defaultModel`/`defaultProvider`，再 `decision.enabled=false`）。
  - D12（❓1 取推荐 A）· `--model auto` **只在启动时应用一次**，不每轮重放：TUI 里之后 `/model <具体模型>` 写盘 `decision.enabled=false` ⇒ 下一轮热读后路由真的关掉，旗标不抢回。与 `--offline` 的「每轮重放」不同款，须在代码注释写明理由。
  - D13（❓2 无异议）· `--provider` 与 `--model auto` 同用 ⇒ fail-loud 拒绝（`auto` 没有 provider 语义）。
- Open items: 无（❓1 取推荐 A；❓2 按 fail-loud 拒绝；业主 R3 回「可以定稿」，未改选推荐值）。
- Slices:
  - S1 runtime/config：`AUTO_MODEL` 保留字常量 + `Config::decision_ready()` 谓词（`decision` 段存在且 `model`/`low` 非空）+ 单测矩阵。
  - S2 cli 落盘路径：`apply_model_choice` / `apply_model_pick` 扩 `auto` 特判与「选具体模型 ⇒ 关路由」；`routing_off_note(enabled_before, config_after)` 纯函数 + 单测。
  - S3 cli 三个候选面：选择器 `auto` 行（含当前标记，D8）+ `/model` 参数补全 + `ctrl+p` 循环序列首位（含「当前位 = 路由开时取 auto」）。
  - S4 状态栏每帧重算：`intent_model` 从 `config.decision` 每帧派生（热切换），显示目标按 D6 取 `high` 或 `defaultModel`（计价仍按 `defaultModel`，两变量分开）；`intent_active` 收缩为 `!intent_failed`，选 `auto` 时重置（D9）。
  - S5 CLI 旗 `--model auto`（args 解析 + `main.rs` 三处消费点）+ 单测。
  - S6 文档与记账：`docs/design/product/cli-surface.md`（`--model auto` / `/model auto` 语义）+ `fastlane.md` 逐条记账。

## 已决项 ❓1 / ❓2（R3 落定）

`--model auto` 是进程级旗标，而 TUI 每轮重读盘上 config（#112-P1 热生效）。R3 定稿取值：

- **❓1 取 A：只在启动时应用一次**（不每轮重放）。TUI 里之后 `/model <具体模型>` 写盘 `decision.enabled=false` ⇒ 下一轮热读后路由真的关掉，旗标不抢回。与 `--offline` 的「每轮重放」不同款，须在代码注释写明理由（避免旗标静默覆盖用户的显式选择）。`-p` 面只有一轮，两种取值等价。
- **❓2 取 fail-loud 拒绝**：`--provider` 与 `--model auto` 同用 ⇒ 报错拒绝（`auto` 没有 provider 语义）。

## 实现要点（供落地时直接照做）

| 面 | 改动 | 依据 |
| --- | --- | --- |
| 谓词 | `Config::decision_ready(&self) -> bool`：`decision` 存在 && `model`/`low` trim 后非空（不看 `enabled`，那是开关本身） | Q2A |
| 写 auto | `config_set_key(paths, "decision.enabled", "true", config)`；`defaultModel` 不动 | D1 |
| 写具体模型 | 既有 `apply_model_choice` 写完 `defaultModel` 后，若原先 `decision.enabled` 为真 ⇒ 追加 `config_set_key(paths, "decision.enabled", "false", config)` | D11 |
| 拒绝 | `decision_ready()==false` 时选 `auto` ⇒ 返回新文案键 `TuiAutoUnavailable`（三语），不动 config | Q2A |
| 关闭提示 | `routing_off_note(before_enabled, &config) -> Option<String>`：`before_enabled && !now && approvalAssist.enabled` ⇒ 追加「审批辅助同时停用」 | Q6A |
| 候选 | `open_model_picker` 首行 `auto`（payload `auto`）；`model_arg_candidates` 前置 `auto`；`model_cycle_candidates` 前置 `auto` | Q3A / Q4A |
| 当前位 | 选择器：路由开 ⇒ 只有 `auto` 标 `（当前）`；循环：路由开 ⇒ `cur = "auto"` | D8 |
| 状态栏 | 每帧 `intent_model = intent_initial_model(config.decision.as_ref())`；显示目标 = `decision.high` 非空取它、否则 `provider/defaultModel`；`TuiInfo.intent_model` 字段随之退役（6 处测试字面量同步） | Q5A |
| 失败标记 | `intent_active` → `intent_failed: bool`；`IntentRoutedDisabled` ⇒ true；选 `auto` ⇒ false | Q8A |
| 旗标 | `ModelTarget` 增 `auto: bool`；`--model auto` ⇒ 不写 `defaultModel`、置 `decision.enabled=true`（`decision` 缺失 ⇒ exit 2 报错）；`--provider` 同用 ⇒ 拒绝；`--models` 白名单对 `auto` 跳过 | D10 |
| i18n | 新键：`TuiAutoUnavailable` / `TuiAutoSelected` / `TuiRoutingOffNote` / `TuiAutoDetail` / `ErrModelAutoNeedsDecision`（均三语，`Key` 枚举编译期强制） | 棘轮门禁 |

## 事实底稿（从代码核实）

| # | 事实 | 位置 |
| --- | --- | --- |
| F1 | 路由开关 = `decision.enabled`；缺段/`false` ⇒ `ModelRouter::assemble` 返回 `Ok(None)`，主力照跑 | `crates/runtime/src/router.rs:95-97` |
| F2 | `apply_model_choice` 是 `/model <名>` 的唯一落盘路径：先 `validate_model_choice` 再 `config_ops::set("defaultModel")` | `crates/cli/src/tui_session.rs:4035` |
| F3 | `config_ops::set` 点路径写叶子值，tmp+rename 原子写，写后 `Config::from_json_with_warnings` 全量复验 | `crates/runtime/src/config_ops.rs:132-165` |
| F4 | `Config::validate` 在 `decision.enabled=false` 时跳过 decision 段检查 ⇒ 写 `enabled=false` 不会因 low/high 校验失败被卡 | `crates/runtime/src/config.rs:1073` |
| F5 | footer intent 段（`{decision.model} (intent) → {执行模型}`）由 #218 渲染机制每帧从 config 取，路由关即消失 | `crates/cli/src/tui_session.rs:5295-5321`、`crates/shell-tui/src/render.rs:124` |
| F6 | `approvalAssist` 复用 `decision.model` 同一决策模型；`decision.enabled=false` ⇒ router 不装配 ⇒ 审批辅助同停（既有依赖，非本改动引入） | `crates/runtime/src/router.rs:89`、`config.rs:193-196` |

## 访谈记录

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| R1 | 开关落点 / auto 出现条件 / 双入口 / ctrl+p 循环含 auto / 状态栏实显目标 / approvalAssist 随停告知 | 1A 2A 3A 4A 5A 6A（全按推荐） |
| R2 | 7A / 8A / 9B（`--model auto` 为开路由旗标）/ 10A | 7A 8A 9B 10A |
| R3 | ❓1 `--model auto` 生命周期（A 启动时一次 / B 每轮重放）+ ❓2 `--provider` 与 `--model auto` 同用 | 「可以定稿」——❓1 取推荐 A；❓2 无异议 ⇒ fail-loud 拒绝 |
