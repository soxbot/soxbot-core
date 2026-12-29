# ADR-113：Epic #229 收口——安全负例面与全量门禁（T11）

- 状态：已采纳
- 日期：2026-12-29
- 任务：#229 T11（依赖 T3–T10）
- 落地：`crates/core/tests/issue229_negative.rs`（11 条集中负例）
- 轨道：轻轨（测试面 + 全量门禁记录）

## 1. 决定

T11 的产出是「安全负例、全量门禁与 Epic 收口：跨 Project 泄漏、越权策略、坏迁移、
孤儿任务、重复 Wake 负例；独立评审与 `gate.sh all`；AC-7/AC-9/AC-10」。

本 ADR 做两件事：**把分散在各模块的负例集中成一份可一眼读完的清单**，并**记录全量
门禁的实测结果**。

## 2. 集中负例面（11 条，全部断言「拒绝」）

文件：`crates/core/tests/issue229_negative.rs`（集成测试，走公开 API）。

| # | 负例 | 断言 |
| --- | --- | --- |
| 1 | 跨 Project 知识泄漏 | 别家声明的路径 ⇒ `KnowledgeDenial::CrossProject{owner}`；未声明 ⇒ `NotDeclared` |
| 2 | 跨 Project 记忆泄漏 | 读别家主题 ⇒ `MemoryError::CrossProject{owner}`；`list`/`topics` 只列本 Project |
| 3 | 跨 Project 归属泄漏 | 读别家 Session ⇒ `BindingError::CrossProject{owner}`；未归属 ⇒ `UnassignedSession`；跨 Project 改绑被拒 |
| 4 | 越权策略（审批） | Session 层想 `Interactive` ⇒ 仍是 `Strict`，来源仍是 `Global` |
| 5 | 越权策略（工具） | 任一层 `deny` 生效；两层 `allow` 取交集；`tools_from` 记三层 |
| 6 | Child 越权 | Child 不能改 Thread 主状态；同 Thread 第二个 Primary 被拒；Child 不能 fork 出 Primary |
| 7 | 坏迁移 | 失败项收集 ⇒ `requires_rollback`；空 id 是失败项；迁移结果 `project_id == None`（不猜 Project）；模型选择不丢 |
| 8 | 孤儿任务 | 无等待记录 ⇒ `Orphaned`；等用户超时 ⇒ `Escalate`；等 Wake 超时 ⇒ `FailThread`；未到期 ⇒ `Healthy` |
| 9 | 重复 Wake / 重复事件 | 同 `wake_id` 二次 `insert` ⇒ `DuplicateWake`；同 `(event_id, thread_id)` 二次 `dispatch` ⇒ `EventDelivery::Duplicate` |
| 10 | 重复通知 | 同 `(thread, kind)` 二次 `record` ⇒ `false`（AC-6「不重复已报」）；不同 kind 各自可报 |
| 11 | 记忆 OCC 静默覆盖 | 错令牌 ⇒ `VersionConflict{expected, actual}` 且正文不动；语义冲突 ⇒ `ConflictResolution::Disputed` |

**非恒真说明**：每条都断言一个**具体的错误值**（不是「`is_err()`」）。若判据被改成
「放行」，断言立即红。第 9 条实测暴露过我的假设错误——第二次 `dispatch` 返回
`vec![EventDelivery::Duplicate]` 而不是空列表；按真实语义修正（这是 T5 的设计：
「不唤醒」用显式 `Duplicate` 表达，而不是静默无返回）。

## 3. 全量门禁（`bash scripts/gate.sh all`）

实测：**passed=11 failed=0 not_implemented=0**（退出码 0），耗时 324s。

| 门禁 | 结果 |
| --- | --- |
| unit | ✓（全量 `cargo test --workspace`） |
| coverage | ✓ 区域覆盖 94.40% ≥ 94；新增生产区域 98.97% ≥ 90 |
| conformance | ✓ C-1~C-6 |
| smoke | ✓ |
| perf | ✓ |
| e2e | ✓ |
| ci-check | ✓（无 CI 路径，R1） |
| standard | ✓（标准无漂移） |
| locale-robust | ✓ 5/5 |
| i18n | ✓ 硬编码 0 行 == 基线 0 行 |
| mapping | ✓ 13 个 AC 全有用例且编号一致 |

## 4. 独立评审与未决项（诚实边界）

**独立评审已闭环**（2026-12-29 补）：起 `reviewer` 子代理对 `d0b49056..d51fadc9` 做了
只读独立评审，产出 2 blocker / 7 major / 8 minor / 7 条一致性项；**14 条已修**
（含 2 条安全类：`ToolPolicy` 交集空提权、`MemoryWrite.trust` 可伪造；1 条交叉接缝：
`Quiet` Wake 缺基线），1 条（`sha256_hex` 改名）登记为预存问题。
详见 [adr-114](adr-114-independent-review-fixes.md)。

**未关 Epic**（R6）：Epic #229 还有未落盘的判定层与未接线面（见 ADR-109 §7、
ADR-110 §10、ADR-111 §6、ADR-112 §4 各自登记的「未接」清单）。Epic 收口需要的
**落盘面**（Project / Thread / Project Memory / Session 归属的存储载体与库表改动）
不在 T3–T11 的判定层范围内——它是下一批工作的前置。

**AC-10 的 deferred 项**：`mapping` 门禁显示 `TC_AC10_` 为 `deferred → T13`
（smoke gate 槽位存在）——这是 Epic #3 的 AC-10，不是本 Epic #229 的 AC-10；
记录在此以免误读。

## 5. 后果

- T3–T11 的判定层与最小表面全部落地并提交：T3 `model.rs`、T4 `turn.rs`、T5 `wake.rs`、
  T6 `notify.rs`、T7 `context.rs`、T8 `memory.rs`、T9 `binding.rs`、T10 CLI 只读诊断、
  T11 集中负例。
- 下一步（不属于本 Epic 的 T 系列）：**落盘面**——Project / Thread / Project Memory /
  Session 归属的存储与迁移执行；以及 `/view-prompt` 与 `/project` 的 TUI 接线。
