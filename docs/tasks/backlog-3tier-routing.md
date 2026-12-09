# Backlog — 三档路由（`plan-3tier-routing` 拆解）

> 产出自 `socratic-plan` 确认稿（docs/tasks/plan-3tier-routing.md，业主裁定 1A/2A/3A/4A/5A）+ `to-backlog`。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-3tier-routing.md`
- 确认日期：2026-07-25
- 状态：done（2026-07-25）

## 1. 范围摘要

- Goal: 激活 `decision.mid` 档——决策模型题面改三目（trivial/light/work），概率分层门槛防下探误判，journal/TUI 观测面加 tier 与 error 证据，`mid` 未配时行为与两档版逐字节等价。
- Acceptance criteria:
  - `ROUTE_OPTIONS` 三目落地，Noul 门语义不变（两发架构、双闸采信不动）；
  - light 档双条件放行：`relevance ≥ threshold && choice_prob ≥ midThreshold`；模糊带取高档；`mid` 未配 ⇒ light 恒回落主力；
  - `midThreshold` 新键（缺省 0.85）全链校验（known_keys / json_schema / value_domain）；
  - journal `intent-route` 行含 `tier`（low/mid/high）与 `error`（拦截/失败证据）；TUI 行同步；
  - live 标定判例入档：寒暄→trivial、单文件小改→light、跨仓重构→work，标定不足不发版（R3）；
  - `mid` 缺省 = None 时，路由行为与两档版逐字节等价（回归测试钉板）。
- Out of scope:
  - #211 审批辅助消费面（另行切片）；
  - 两次判定串联/并联架构（D1 已裁定三目单发）；
  - mid/low 跨 provider 混搭校验（维持允许）。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| T1 | 题面三目化：`ROUTE_OPTIONS` 扩为三目，题面指令/注释/常量文档更新；解析面 label 值域随常量走 | — | wire 测试更新（候选集三目）；全 workspace 测试绿 | `crates/core/src/provider/jev.rs` + wire 测试 | S | done (`3d18872`) |
| T2 | tracer bullet：三档路由 path——`map_route` 三分支（low/mid/主力），light 双条件（D3/D4），mid 未配回落主力；`midThreshold` 键全链（config 解析 + known_keys + json_schema + value_domain 校验） | T1 | 单测：三分支判定矩阵（trivial/light/work × prob/relevance 边界）；mid=None 回归等价钉板 | `crates/runtime/src/{config,router}.rs` | M | done (`3d18872`) |
| T3 | 观测面：journal `intent-route` 行加 `tier` + `error` 字段；TUI 行同步 | T2 | journal 断言：tier 字段值正确、error 含拦截证据（relevance/choice）；TUI 行含档位 | `crates/runtime/src/run.rs`、TUI 行文案 | S | done (`3d18872`；TUI 行 target 面已随三档变化） |
| T4 | live 标定：真实端点跑三目判例集（寒暄/单文件小改/跨仓重构/off-topic 各≥3 例），判例与阈值结论入档 `docs/design/modules/decision-routing.md`；区分度不足时记录并暂停发版 | T2 | 判例表落档；threshold/midThreshold 缺省值经数据确认或标注「沿用，待数据」 | 无代码（判例文档 + 必要时题面微调） | M | done (`c477a9c`) |
| T5 | 收口：`decision.md` schema 键表加 midThreshold + 三档语义；`decision-routing.md` 设计补 D11（三档裁定）；文档索引同步；fastlane 记账 | T3, T4 | 文档无死链；`scripts/gate.sh` 相关门禁绿 | `docs/schema/config/decision.md`、`docs/design/modules/decision-routing.md`、`fastlane.md` | S | done (`c477a9c`) |

## 3. 关键路径与并行度

- 关键路径：T1 → T2 → {T3, T4} → T5
- 可并行：T3 / T4（均只依赖 T2；T4 需要真实端点，建议业主在场时跑）
- 备注：T4 是 D1 裁定的软门禁——标定判例不足时按 R3 暂停，不弱化验收。

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-07-25 | T4 live 标定 | （随 T5 提交） | — | 12/12 全对；threshold=0.7 / midThreshold=0.85 数据确认沿用 | 探针一次性已删；见 decision-routing.md §三档 live 标定 |
| 2026-07-25 | T5 收口 | c477a9c | docs | 台账全 done，文档索引同步 | Epic 收口 |
