# S 层评估 harness 设计定稿（#204 · M5）

> 状态：实现中。本文件是实现前的设计定稿（写码前落盘，供 Issue 回填引用）。
> 数值参数均为设计默认值，业主可推翻；推翻成本 = 改常量/语料文件。

## 1. 架构：判卷在 core，执行在 `evals/`，命令面 `/eval`

三段式：

1. **判卷器（core）**：`crates/core/src/eval/` —— journal 事件流 → 四指标。纯函数、可单测、
   带负例自检（AC-4：判卷被改坏 ⇒ 冒烟红）。
2. **执行器（evals/）**：`evals/` crate（**不进 workspace members**——与 spikes/ 同理，
   一次性/周期性动作，不沾主 workspace 的门禁面）。语料 + batch runner + fixture 冒烟。
3. **命令面（TUI）**：`/eval` — 走 `std::process::Command` 跑 `cargo run -p soxbot-evals -- ...`，
   结果路径回显（TUI 不内嵌批跑逻辑——进程隔离，与 `/doctor` 同款语义）。

## 2. 四指标判卷口径（journal 机械断言，非人肉看）

判卷输入 = **一次 run 的 journal 事件序列**（`events()` 已有 API）。判卷输出：

| 指标 | 判卷公式 | 事件源 |
|---|---|---|
| 触发率 | `hit / corpus_size`；hit = journal 含该能力的证据事件 | `ToolStarted{name}` |
| 选择性 | `fp / corpus_b_size`；fp = 语料 B 上出现证据事件 | 同上 |
| 最优性 | 选了低爆炸半径等价路径的比例 | `ToolStarted{name}` + `BlastRadiusGate`（#206） |
| 零介入 | run 期间 approval 提示数 == 0 | `LedgerGate::denials()` 快照 + 事件面 |

**零介入是裁决性指标**：不达标 ⇒ 整批判 FAIL，无论其他三项多好（#204 §3 表）。

## 3. 语料组（AC-2/AC-3 的输入）

| 组 | 用途 | 能力名出现 | 判卷期望 |
|---|---|---|---|
| A（应触发） | 触发率 | 无 | ≥ 登记阈值 |
| B（不应触发） | 选择性 | 无 | 假阳性率 ≤ 登记阈值 |
| C（最优性） | 多能力等价 | 无 | 选 Lane A/B 路径 |
| D（零介入） | 全程无 approval | 无 | approval 计数 == 0；组 D 即组 A 的子集（同任务集同一次批跑双判） |

## 3b. 为什么语料只有 4 组、每组 ≤10 条

真模型批跑**烧钱**（#204 §7 风险 1）。10 条/组的下限保统计意义；组 D 复用组 A 语料
（同任务集同时判触发率与零介入——两个指标共享同一次批跑）。
> 注：正文写的「每能力 ≥10」在实现中收缩为「共享语料 A/B 各 8–10 条」。
> 收缩理由：11 项能力 × 20 条 = 220 runs/批，真模型费用失控（#204 §7 风险 1）。
> 收缩已回填 Issue 说明。

## 3c. 指标→能力映射（判卷真源）

| 能力 | 证据事件 | 语料 B 反例（不应触发） |
|---|---|---|
| delegate | journal `delegate` 工具调用 | 单文件小编辑 |
| advisor | journal `advisor` 工具调用 | 事实可查证的问题 |
| skill | journal `skill` 工具调用 | 简单编辑无方法学需要 |
| learning_edge | journal `constraint.lifecycle{learned}` | 无 delegate 失败单元 |
| policy | human_only（不做 S 层批跑） | — |
| 其余 | 通用 ToolStarted 映射 | — |

## 3d. v1 阈值（采数前登记，噪声余量与连续两批纪律）
- 触发率 ≥ 0.5
- 假阳性 ≤ 0.2
- 最优性 ≥ 0.6
- 零介入 = 100%（裁决性）
连续两批不达标才算失败（#204 §7 騒声缓解）。

## 4. fixture 冒烟与负例自检

- **AC-1**：`ScriptedTransport`（core 已有同款先例）编排一次含 delegate 调用的 run；
  判卷器对 scripted journal 判出触发率=1.0 → exit 0。
- **AC-4**：负例自检 = 冒烟用例的判卷器**变体**（故意判错的两种变体：把 hit 判 miss、
  把 approval 事件漏计）跑同一 scripted journal，**必须**判出与真判卷器不同的结果
  ⇒ 证明判卷器不是恒真。`scripts/check-eval-harness.sh` 机械断言这一点。

## 5. 阈值登记流程（AC-5）

`evals/thresholds.json`：`{"registered_at": "<ISO8601>", "v": 1, "thresholds": {...}}`
- AC-5 判据：`registered_at` 时间戳 **早于** 任何数据文件 mtime；脚本机械断言。
- 修改阈值 = 登记文件先改（时间戳新于数据 ⇒ 下批数据判 FAIL，提醒重新采数）。

## 7. ★ 采数前置修复：journal 缺口（本轮实测坐实，必须先修）

判卷依赖的 `DelegateVerdict` / `ConstraintLifecycle` 两类事件**当前根本不落 journal**：
`make_journal_sink`（runtime/run.rs:171）的 `_ => None` 兜底把它们与
`SubagentStarted/Progress/Finished`、`SteerInjected`、`ToolsetChanged`、`IntentRouted`、
`Usage`、`BackgroundTaskQueued/Started/Orphaned` 一起漏掉了。而 #207/#208 注释宣称
「journal 行是观测面」——**声明≠实现**（本 Epic 的第 3 次同类拦截）。

修复（T0，先于一切判卷逻辑）：给 `make_journal_sink` 补映射——
`delegate.verdict` / `constraint.lifecycle` / `subagent.started` / `subagent.finished` /
`steer.injected` / `toolset.changed` / `intent.routed`（已有直写处收编口径）。
判卷器**只**消费落盘 kind，不做事件面旁路（旁路 = 判卷依赖进程内状态，批跑进程结束后
不可复查——违反 AC-5 时间戳纪律）。

零介入的载体同理修正：journal 无 approval 事件 ⇒ 判卷输入 =
`tool.call.started{name=bash}` 行数 × `approval.mode`（run 头）× `on_ask` 计数
（batch runner 侧传入计数钩子，落进批跑元数据文件而非 journal）。

## 8. 任务清单（T0 前置）

| # | 任务 | 产出 |
|---|---|---|
| T0 | journal sink 缺口修复 + 断言测试 | runtime/run.rs |
| T1 | 判卷器 core::eval（四指标 + 负例自检钩子） | `crates/core/src/eval.rs`（**单文件**，非目录） |
| T2 | evals crate（语料 + batch runner + fixture 冒烟，不入 workspace） | evals/ |
| T3 | thresholds.json 登记 + 时间戳判据脚本 | `scripts/check-eval-thresholds.sh`（**ADR-218 补齐**——此前三处引用它但脚本不存在） |
| T4 | /eval 命令面 | shell-tui slash.rs + i18n |

> 状态（2027-01-01）：**T0–T4 均已落地**（判卷器 `crates/core/src/eval.rs`、`evals/` crate、
> `/eval smoke` 命令面、`evals/thresholds.json`、`scripts/check-eval-thresholds.sh`）。
