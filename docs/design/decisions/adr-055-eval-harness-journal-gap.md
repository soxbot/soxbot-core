# ADR-055：S 层判卷 harness 的三段式架构与 journal 观测面缺口修复

- 状态：Accepted（2026-12-07）
- 关联：#204（Epic #202 M5）、设计定稿 `docs/design/eval-harness-design.md`

## 背景

#204 要求 S 层触发评估 harness（触发率/选择性/最优性/零介入四指标）。判卷数据源 = journal 事件。

## 决定

1. **三段式**：判卷器（`core::eval`，纯函数，Code Node 纪律——无模型参与、无 IO）
   + 执行器（`evals/` crate，**不入 workspace**，spikes/ 判例）+ 命令面（`/eval smoke`，进程隔离）。
2. **判卷数据源铁律**：只消费**落盘 journal kind**，不做事件面旁路（旁路依赖进程内状态，
   批跑进程结束后不可复查——违反 AC-5 时间戳纪律）。
3. **journal 观测面缺口修复（本 ADR 的契约兼容核心）**：实测发现 `make_journal_sink`
   的 `_ => None` 把 `DelegateVerdict`/`ConstraintLifecycle`/`SubagentStarted/Finished`/
   `SteerInjected`/`ToolsetChanged` 全部漏盘——而 #207/#208 注释宣称「journal 行是观测面」。
   本 ADR 补齐映射（新 kind：`delegate.verdict`/`constraint.lifecycle`/`subagent.started`/
   `subagent.finished`/`steer.injected`/`toolset.changed`），全部存**结构**不存渲染句
   （#169 T4-C 判例：journal 持久层不焊死语种）。
4. **`/eval` 只开 smoke 面**：真模型批跑（`batch`）是周期性动作（烧费），不经命令面触发
   （fail-loud 拒绝）——防误触，批跑由业主明示后走脚本。
5. **阈值采数前登记**（AC-5）：`evals/thresholds.json` 的 `registered_at` 必须**早于**数据
   文件 mtime——脚本机械断言；改阈值 ⇒ 必须重新采数。
6. **判卷负例自检**（AC-4）：`self_negative` 用两个判错变体跑同一输入，结论必须与真判卷器
   不同——判卷器恒真时 `check-eval-harness.sh` 必红（实测：注入恒 Pass 变体 ⇒ exit 1）。

## 契约兼容性（contract_check=1 准入说明）

- journal 新增 6 种事件 kind：**只增不改**（读取路径「只增不改」契约，schema 面向后兼容）；
- `RunEvent` 枚举不变（无新变体）；
- `core::eval` 是新增公共模块（新 surface，无既有消费方）；
- `/eval` 是新增 TUI 命令（不改既有命令语义）；
- 能力注册表不变（`/eval` 是 TUI 操作命令，不进注册表——#203 归类口径）。

L1（新增面）满足：全部为纯新增，零既有行为变更。
