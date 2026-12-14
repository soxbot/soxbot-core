# Plan — 状态栏显示 intent 裁断模型（`intent-status-bar`）

> 产出自 `socratic-plan` 访谈确认稿（业主明示确认后才算定稿）；下游拆解走 `to-backlog`。

- 状态：confirmed（业主 2026-12-14 答复「按推荐」确认整稿）
- 确认日期：2026-12-14

## Plan summary

- Goal: TUI 底部 token 统计行右侧，在 intent 路由生效时显示 `裁断模型 (intent) → 执行模型 • 档位`，让业主每一眼都能看到「这一档配置下谁在裁断、谁在执行」。
- Constraints:
  - 配置态显示（D1）：只依赖 config（`decision.model`）+ 装配结果，不依赖 run 期事件时序；`IntentRouted` 事件不订阅。
  - 不造数（ADR-023 口径）：路由未启用 / 装配失败 ⇒ 不显示 intent 段。
  - 右侧 `provider/model` 写全（D2），与 `/model`、`/status` 口径一致。
  - 既有测试 `tui2_stats_line_layout_colors_and_no_fabrication` 钉的「右段右对齐 / 窄屏不溢出 / 左独宽截断」不变量必须保持。
- Acceptance criteria:
  - AC-1：`decision.enabled=true` 且装配 `Ok(Some)` ⇒ 右段 = `{{decision.model}} (intent) → {{执行模型}}` + 既有档位后缀（` • high` / ` • thinking off` / 无）。
  - AC-2：`decision` 缺段 / `enabled=false` / 装配 `Err` ⇒ 右段与改动前**逐字节相同**。
  - AC-3：`/model` 切换后右段的执行模型随之变化（`model_str` 每帧从 `config.default_*` 重算，天然满足；需测试钉住）。
  - AC-4：窄屏（右段超 avail）⇒ 走既有 `truncate_cols` 截断，`visible_cols(行) ≤ width`。
  - AC-5：`render_gallery` 若含 stats 行样例，同步加一帧「intent 生效」样例。
- Out of scope:
  - 逐轮动态（随每轮 `IntentRouted.to` 换显示）——D1 否决，不做。
  - 同 provider 省略前缀——D2 否决，不做。
  - 状态区另起一行——D3 否决，不做。
  - 装配失败时在状态栏打 ✗ 标——D4 否决，继续走瞬时事件 `IntentRoutedDisabled`。
  - `showInTui=false` 时是否隐藏 intent 段——见 Open item ❓1。
- Decisions taken:
  - D1 = **配置态**（选项：配置态 / 逐轮动态）。理由：逐轮动态有时间线约束（裁断在 run 入口发生，输入时下一轮结果未知），实际只能显示「上一轮」，语义易误导；配置态信息已足够回答「谁裁断、谁执行」。
  - D2 = **不省略 provider**（选项：写全 / 同 provider 省略）。理由：与 `/model`、`/status` 的 `provider/model` 口径一致，避免 provider 名恰等于某模型名时歧义。
  - D3 = **状态栏右侧原位**（选项：原位 / 状态区另起一行）。理由：模型信息集中原位，不增帧行数；窄屏由既有截断兜底。
  - D4 = **路由未生效时不显示 intent 段**（选项：不显示 / 显示但打 ✗）。理由：与 S3 fail-open 语义一致——路由没工作，状态栏不该声称它在工作；配置错误由既有瞬时事件提示。
- Open items: 无（原 ❓1–❓3 已于 R2 落定，见 Decisions taken）
- Decisions taken（R2 追加）:
  - ❓1 = **照常显示**：`showInTui` 管的是过程事件是否打扰，状态栏是静态配置态，两者语义不同；本需求的动机正是「每次会话都不知道是什么模型」。
  - ❓2 = **乙**：cli 侧记 `intent_active: bool`，初值 = `config.decision.enabled && decision.model 非空`；run 期收到 `IntentRoutedDisabled` 事件 ⇒ 置 false（既有事件，装配失败时恰派发一次，有测试钉「恰一次」）。不新增跨 crate 调用，复用 fail-open 的既有通知通道。
  - ❓3 = 已消解：确认时工作树仅本文件未跟踪，无在途暂存改动。
- Slices: S1 `FrameCtx` 增 `intent_model: Option<&str>` + `footer_stats_line` 拼接 + 单测（AC-1/2/4）；S2 cli 接线：`intent_active` 状态机 + `make_ctx` 传值 + `IntentRoutedDisabled` 置 false + 单测（AC-2/3）；S3 gallery 样例 + fastlane 记账（AC-5）。

## 访谈记录

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| R1 | D1 显示语义（配置态 vs 逐轮）/ D2 provider 省略 / D3 位置 / D4 未生效形态 | 「按推荐」= D1 配置态 / D2 写全 / D3 原位 / D4 不显示 |
| R2 | ❓1 showInTui / ❓2 装配判定路径 / ❓3 在途改动先收口 | 「按推荐」= ❓1 照常显示 / ❓2 乙 / ❓3 已消解 |

> 纪律：事实自己查（grep/读码/子代理），只问决策；每问带 ➡️ 推荐答案；
> 访谈结束 ≠ 开工，只有业主确认才解锁 `to-backlog` 或实现。

## 事实底稿（2026-11-xx 从代码核实，供实现时直接定位）

| # | 事实 | 位置 |
| --- | --- | --- |
| F1 | 右段拼接：`right = model` + (` • thinking off` / ` • {l}` / 无) | `crates/shell-tui/src/render.rs::footer_stats_line`（L123） |
| F2 | 右段超宽 ⇒ `truncate_cols(right, avail)`，`avail = width - left_w - 2`；左独宽 ⇒ 截左加 `...` | 同上 |
| F3 | `FrameCtx.provider_model: &'a str` 唯一消费点就是 `footer_stats_line` | `render.rs` L670 / L1136 |
| F4 | cli 每帧 `model_str = format!("{}/{}", config.default_provider, config.default_model)` 喂 `make_ctx(... &model_str ...)` | `crates/cli/src/tui_session.rs` L10559 / L10588 |
| F5 | 初始帧同样从 `config.default_*` 取 | 同上 L5264 / L5265 |
| F6 | `/model` 切换经 `apply_model_pick` 写回内存 `config`（测试钉 `config.default_model == "b1"`） | 同上 L23279 |
| F7 | 装配发生在 **runtime run 入口**：`ModelRouter::assemble(dec, models, &env, use_keychain)`；`Err` ⇒ `on_event(IntentRoutedDisabled { reason })` 后主力照跑 | `crates/runtime/src/run.rs` L2484–2489 |
| F8 | cli 已处理该事件：渲染成瞬时行 `TuiEvIntentRoutedDisabled`（有测试钉「恰一次」） | `tui_session.rs` L2063；`run.rs` L13597–13641 |
| F9 | `decision.model` 是 `Option<String>`，形如 `jingyuan/jev-latest`；缺段 ⇒ `config.decision = None` | `crates/runtime/src/config.rs::DecisionConfig` |
| F10 | `IntentRouted` 事件载荷 = `{routed, from, to, status, confidence}`，**不含**裁断模型名 | `run.rs` L2517–2524 |
| F11 | 既有钉板测试：`tui2_stats_line_layout_colors_and_no_fabrication` | `render.rs`（L2017 / L2474 附近） |
| F12 | 访谈时工作树：9 文件已暂存（agent-autonomy-loop 在途），其中 `tui_session.rs` 为 `MM`；确认时（2026-12-14）已全部收口，仅本文件未跟踪 | `git status` |
