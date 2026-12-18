# Plan — intent 路由免重判 + 每轮结束回显执行模型（`intent-cache-echo`）

> 产出自 `socratic-plan` 访谈确认稿（业主明示确认后才算定稿）；下游拆解走 `to-backlog`。

- 状态：待业主定稿（R1 已答全推荐；等最终确认后进 `to-backlog`）
- 确认日期：—（待）

## Plan summary

- Goal: 两件事——① intent 路由的「配置未变 = 跳过判定」：同一会话内，若路由相关配置与上一轮判定完全一致，则不再向裁断模型发请求，直接沿用上一轮分档结果；② 每个 turn 结束后，TUI 回显本轮实际使用的模型名（`provider/model`），让「始终用哪个模型」一眼可见。
- Constraints:
  - fail-open 语义不变（ADR-0197/D3：路由永不使会话变差）；缓存读失败/不存在 ⇒ 照常判定，绝不静默。
  - 零配置不变式不破：`decision` 缺段/`enabled=false` ⇒ 行为逐字节不变（不写缓存、不显示 intent 段）。
  - 派生链（`overrides.model_spec` 显式指定）路径不参与缓存（现状即跳过路由）。
  - 缓存**不存凭据、不存消息文本**——只存配置签名与分档结论（R13 口径同 `ModelRouter` Debug 手写判例）。
  - i18n：回显文案三语入 `messages.rs` 表（zh/en/ja），不自造裸字符串。
  - R1（无 CI）/R2（提交身份）/轻轨记账（`docs/tasks/fastlane.md`）照常规。
- Acceptance criteria:
  - AC-1：同会话连续两轮、路由相关配置未变 ⇒ 第二轮**零**裁断请求（mock transport 计数）；journal 出现 `intent-route` 行且带 `"cached": true`（或等价标记）。
  - AC-2：配置任一相关字段变化（`decision.model/low/mid/high/threshold/midThreshold/enabled/timeoutMs`）或主力模型变化（`defaultProvider/defaultModel`）⇒ 缓存失效、重新判定。
  - AC-3：跨会话 / 缓存文件缺失或损坏 ⇒ 照常判定（fail-open），不回退报错。
  - AC-4：每个 run 结束（含失败/取消终态）后，TUI 会话流恰回显一行本轮生效模型（路由命中显示便宜模型，回落显示主力；`provider/model` 写全，与 `/model`、`/status` 口径一致）。
  - AC-5：`decision` 未启用时回显仍出现（显示主力模型）——回显与路由开关解耦（Q3=A 已裁定）。
  - AC-6：既有钉板不破：`run.rs` 的 AC-5「每 run 至多一条 intent-route 行」、AC-9 `showInTui` 闸门、`tui2_stats_line_layout_colors_and_no_fabrication` 全绿；轻轨门禁集合逐条全绿 + 覆盖率不降。
- Out of scope:
  - 判定携带会话摘要（提升判定质量）——方向不同，不做。
  - 裁断窗口（方案 B，N 轮后停判）——业主已选 A，不做。
  - 缓存跨进程/跨机器持久化 beyond 会话级文件——不做。
  - 回显放在状态栏/统计行——Q2=A 已裁定（会话流逐轮一行，不动状态栏）。
  - `/intent` 类新命令（手动清缓存）——Q5=A 已裁定不做。
- Decisions taken:
  - D1 = **方案 A（配置未变 = 跳过判定）**（业主 2026-12-17 明示「A」）。备选 B（裁断窗口）/ C（带会话摘要）/ D（只修回显）未选。
  - D2（Q1）= **A：签名 = `decision` 全字段 + `defaultProvider/defaultModel` + API key 存在性**（不存 key 值）。
  - D3（Q2）= **A：会话流逐轮一行**（如 `⟳ 模型：qwen4-35b`），不动状态栏钉板。
  - D4（Q3）= **A：所有 run 都回显**（路由未启用也显示主力模型，与开关解耦）。
  - D5（Q4）= **A：缓存载体 = 会话 journal**（`intent-route` 行加 `cached:true` + 每轮末写生效模型结论行；回放即真相源）。
  - D6（Q5）= **A：不做手动失效命令**（配置变化/换会话自然失效）。
- Open items: 无（❓ 已全部关闭；待业主一句「定稿」）
- Slices:（待 Q1–Q5 落定后按 `to-backlog` 拆；粗粒度预判）
  - S1 runtime：路由判定结果缓存（会话级）+ `apply_intent_routing` 接线 + 缓存失效判据 + 单测（AC-1/2/3/6）。
  - S2 core+cli：生效模型随 `Finished` 回显（事件或事件载荷扩展）+ TUI 渲染一行 + i18n 三语 + 单测（AC-4/5/6）。
  - S3 记账：`fastlane.md` 追加 + `classify-change.sh` 门禁集合全绿。

## 事实底稿（2026-12-17 从代码/盘核实，供实现时直接定位）

| # | 事实 | 位置 |
| --- | --- | --- |
| F1 | `apply_intent_routing` 在两个 run 入口各调一次：`run_once`（L2874）与 `run_once_in_session`（L3391）；每次先 `ModelRouter::assemble` 再 `router.verdict(goal)` | `crates/runtime/src/run.rs` |
| F2 | `verdict` = `JevTransport::route`，**每次判定发两发 HTTP**（choice 三目 + companion Noul 门，各自超时） | `crates/core/src/provider/jev.rs` L206–237 |
| F3 | `assemble` 三档选型 + 工具面校验；`low/mid/high` 均须 `supports_tools`；凭据取自 decision provider 段 | `crates/runtime/src/router.rs` L89–160 |
| F4 | 判定结果载荷 = `IntentRouteTrace {routed, status, confidence, journal, from, to}`；journal 行 `intent-route` 每 run 至多一条（AC-5 钉板测试 L13714–13740） | `run.rs` L2500–2533 |
| F5 | `showInTui=true` ⇒ 派发 `IntentRouted{routed,from,to,status,confidence}`；`false` ⇒ 不派发（AC-9 钉板 L13792+） | `run.rs` L2517–2524 |
| F6 | TUI 对 `IntentRouted` 的处理：命中上屏；未命中**不上屏**（业主 2026-12-16 裁定——「未命中是设计内默认路径」），仅 `Unavailable` 打 warn | `crates/cli/src/tui_session.rs` L2136–2168 |
| F7 | 状态栏已显示配置态 `裁断模型 (intent) → 执行模型`（plan-intent-status-bar 已落地；`intent_active` 状态机随 `IntentRoutedDisabled` 翻转） | `tui_session.rs` L2427/L5571 |
| F8 | TUI 终态臂 `RunEvent::Finished(outcome)` 位于 `tui_session.rs` L6095；`finished_backfill`（L4745）保证每 run 恰一次 Finished；`RunOnceOutcome{contract,model_text,ok,session_id,compact_cost_tokens}` **不含模型字段** | `run.rs` L41–56 |
| F9 | `RunOutcome` 三态 `Succeeded/Failed/Cancelled`（events.rs）；事件枚举无「本轮执行模型」字段——回显需扩展载荷或新增事件 | `crates/core/src/agent/events.rs` |
| F10 | 缓存落点候选：`SessionJournal::open(path)` + `events()` 回放可重建（读面现成）；或独立小文件于 `config.session_dir`；路径基准 `RuntimePaths`（`SOXBOT_HOME` 可覆盖，测试可隔离） | `crates/core/src/session/journal.rs` L72/L460；`crates/runtime/src/paths.rs` |
| F11 | 配置签名输入面：`DecisionConfig` 全字段 + `defaultProvider/defaultModel` + （Q1 若选含凭据）API key 存在性（**不存 key 值**） | `crates/runtime/src/config.rs::DecisionConfig` |
| F12 | 盘上现状：`decision.enabled=false`、`decision.model=jingyuan/jev-latest`、`defaultModel=qwen4-35b`；`~/.soxbot/sessions` 现存会话均无 `intent-route` 行（历史命中 0 的记录见 plan-intent-status-bar 判例） | `~/.soxbot/config.json`；`grep -rl intent-route` |
| F13 | 审批辅助（#211 A3）复用同一 transport，但判定发生在**审批提问时**而非 run 入口，不受本缓存影响（保持现状） | `run.rs` L4782–4834 |

## R1 问题清单（本轮前沿：全部决策互不依赖，一批答完）

**Q1. 缓存失效签名包含什么？**
- A. 路由配置段（`decision` 全字段）+ 主力模型（`defaultProvider/defaultModel`）+ API key **存在性**（不存值） ← ➡️ 推荐：签名不含 key 值，key 轮换/换 provider 由存在性+配置面兜住；改动面最小且无凭据入盘风险
- B. A + key 的哈希（每次判定多读一次 keychain，防「key 换了但文件没变」）
- C. 更宽：整个 config.json 内容哈希（任何配置变化都重判——过敏感，与 A 无关的改动也触发）

**Q2. 回显落点与形态？**
- A. 会话流逐轮一行，如 `⟳ 模型：qwen4-35b`（角色色/暗色，不刷状态栏） ← ➡️ 推荐：与「每轮结束回显」诉求字面一致；不动既有状态栏布局（plan-intent-status-bar 钉板不变量）
- B. 复用/扩展 `IntentRouted` 瞬时行（命中/未命中都上屏模型名）——与业主 2026-12-16「未命中不上屏」裁定相抵，需重新裁定
- C. 状态栏追加——每轮结束改状态栏，语义混杂（配置态 vs 本轮事实）

**Q3. 回显范围？**
- A. 所有 run 都回显（路由未启用也显示主力模型） ← ➡️ 推荐：「始终用哪个模型」正是诉求本身；与路由开关解耦后语义更简单
- B. 仅 `decision.enabled=true` 时回显（未启用则静默）

**Q4. 缓存载体？**
- A. 会话 journal 内加事件行（`intent-route` 行追加 `cached:true` 字段 + 每轮末写一条「生效模型」结论行，回放即真相源） ← ➡️ 推荐：零新文件、回放/审计同一真源、`SessionJournal::open` 读面现成；代价是读缓存要 open journal（每轮一次，可接受）
- B. 会话目录下独立缓存文件（`<session>.route-cache.json`）——读快，但多一份真相源要与 journal 对账
- C. 进程内内存缓存（TUI 单进程）——零 I/O，但 daemon/多进程场景失效，且重启即丢

**Q5. 是否需要手动失效通道（如 `/intent-refresh` 强制重判）？**
- A. 不需要——配置变化与换会话即自然失效 ← ➡️ 推荐：Q1 签名已覆盖全部配置路径（`config_ops::set` 单点写盘），新命令增加面板复杂度
- B. 需要——加一个 slash 命令强制下一轮重判（+1 切片工作量）

## 访谈记录

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| 前置 | 路由开销方案 A/B/C/D + 回显落点 | 「A」= 配置未变跳过判定（其余待 R1） |
| R1 | Q1 签名范围 / Q2 回显落点 / Q3 回显范围 / Q4 缓存载体 / Q5 手动失效 | 「全部按推荐」⇒ Q1=A / Q2=A / Q3=A / Q4=A / Q5=A（2026-12-17） |

> 纪律：事实自己查（grep/读码/盘核实），只问决策；每问带 ➡️ 推荐答案；
> 访谈结束 ≠ 开工，只有业主确认才解锁 `to-backlog` 或实现。