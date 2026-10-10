# Issue #152 任务台账（S3）

> 远端真源：[soxbot/soxbot-core#152](https://github.com/soxbot/soxbot-core/issues/152)
> 上游评审：S2 [`issue-152-review.md`](issue-152-review.md)（需修改）→ S2.1
> [`issue-152-review-round2.md`](issue-152-review-round2.md)（**可进 S3**，blocker=0 / major=0）
> 前置 spike：**#153** `spike(provider): 中断阻塞读三方案验证`（T0，关键路径）
> 轨道：**A 轻轨**（子代理 0）｜覆盖率：本 Issue 按**发布门口径**（单元 ≥ 95%）
> 分支：`fix/152-t4-tui-self-rescue`（T4 已合并）｜T0 收口分支：`spike/153-idle-read-interrupt`（已合并删）

## 1. 任务总表

| # | 任务 | 依赖 | 状态 | 验收锚 |
| --- | --- | --- | --- | --- |
| T0 | **中断阻塞读三方案 spike** → ADR | — | ✅ **已完成**（#153 + [ADR-029](../design/decisions/adr-029-interrupt-blocking-read.md)：**S1 胜出**，`accepted`（2026-10-10 业主批准：采纳 S1 + spike 覆盖率豁免）；证据 `../design/decisions/evidence/spike-idle-read/`） | #153 判定规则（采数前登记）；机械判定唯一结论；负例 TC-AC7-1 通过 |
| T1 | `ProviderError::{Timeout, InvalidPayload, EmptyResponse}` + `DeliveryGoal` / `StreamVerdict` / `classify()` 纯函数 + `TimeoutBudget` | — | ⏳ 未开工 | Issue §7 AC-1…AC-6 + §8 TC |
| T2 | 流层活性契约：`T_first_byte`(30s) / `T_idle`(60s) / `T_total`(300s, config 覆盖, 0 关)；**按 ADR-029 S1**（`DefaultConnector` 后追加 `FixedIdleConnector` 包装层覆写 `NextTimeout.after`；超时类别**自计时**判定——经 rustls 后 `ErrorKind` 为 `Other` 非 `TimedOut`；超时后连接被丢弃 ⇒ 重试走新连接） | **T1**（T0 ✅） | ⏳ 待 T1 | AC-7…AC-11 |
| T3 | 重试器：可重试/不可重试判定 + 退避 `1s,2s,4s`（**睡眠合计上限 7s**）+ `RunEvent::Retrying` 留痕 | T2 | ⏳ 未开工 | AC-12、AC-14 |
| **T4** | **TUI 自救兜底**（A1 三路径统一 / A2 panic 兜底 / A3 Esc 当场脱离） | **—** | ✅ **本次完成**（见 §2） | AC-7b、AC-15、AC-13 |
| T5 | 契约 ③ 渲染（`Retrying` 提示沿用既有文本块样式）+ 文档 | T3 | ⏳ 未开工 | AC-14 |
| T6 | 四面 e2e（`e2e.sh --mock-hang`）+ 文档收口 | T5 | ⏳ 未开工 | AC-15、§8 e2e 组 |

关键路径：~~T0~~✅ → **T2 → T3 → T5 → T6**；`T1` 与 T0 解耦（现役前置），`T4` 已完成。

## 2. 本次交付：T4（TUI 自救兜底）

**改动面**：仅 `crates/cli/src/tui_session.rs`（+165 / −8）。**零 provider 改动**（T2/T3 尚未开始）。

| 项 | 原缺陷（file:line） | 本次修复 |
| --- | --- | --- |
| **A1** | `awaiting_contract` 只在出队路径（原 `:3308`）设，斜杠（`:3015`）与纯文本（`:3121`）**漏设** ⇒ 该轮结束后「4.5) 契约拉取」永不进入、`running` 永不清空 ⇒ **永久「思考中」** | 新增 `begin_run()` 单一入口，**三条路径统一**登记 `running` + `awaiting_contract`；结构上不可再漏 |
| **A2** | `run_round_with_backfill` 直接调 `round()`，**无 `catch_unwind`** ⇒ panic 后线程静默死亡、`Finished` 永不到达 | `catch_unwind(AssertUnwindSafe(..))` 折成 `Err("内部错误（已兜底，未挂死）：<panic 载荷>")` ⇒ 出口 `finished_backfill` 补发 `Finished(Failed)`；新增 `panic_text()` 保留原始载荷 |
| **A3** | Esc 只置 `cancel` + `Cancelled`，**不动 `running`/`awaiting_contract`** ⇒ 线程若阻塞在 provider 读上 `is_finished()` 永不为真 ⇒ Esc 后仍永久卡死 | 新增 `cancel_running()`：置旗 + **当场释放 `running`**（detach）+ 为在途契约开 **300ms 宽限**（`CANCEL_CONTRACT_GRACE`）；4.5) 门控加 `grace_expired` |

### 2.1 实施中被既有测试抓出的**设计缺陷**（重要）

首版 A3 直接清 `awaiting_contract = false`，**既有测试 `esc_in_approval_denies_and_cancels` 立即失败**：

```text
thread 'esc_in_approval_denies_and_cancels' panicked at tui_session.rs:4640:9:
取消契约应入流
```

根因：该测试按 `任务 → Enter → Esc(审批态拒绝) → Esc` 连按——第二个 Esc 落在 `running` 仍为 `Some`
的窗口内，首版 A3 把**已在途的取消契约吞掉**，违反 **AC-13（既有行为不回归）**。

**结论**：A3 必须是「**脱离运行态 + 保持契约拉取继续跑 + 宽限期内不判死**」，而不是「脱离 + 清等待」。
已按此修正（`cancel_running` 不再碰 `awaiting_contract`；宽限 300ms 后仍无契约才收尾）。

> 教训：**Issue 设计文本（§6.6 A3）未覆盖「契约已在途」这一中间态**；是**既有回归测试**而非评审拯救了它。
> 已在 fastlane 与本文留痕——这是「设计面评审」与「回归面证据」互补的又一实例。

### 2.2 测试

| 测试 | 覆盖 | 性质 |
| --- | --- | --- |
| `begin_run_sets_running_and_awaiting_contract` | A1：单一入口**同时**登记两态 | 新增·纯逻辑 |
| `cancel_running_detaches_and_opens_contract_grace` | A3：置旗 + 脱离 + 开宽限 + 幂等 | 新增·纯逻辑 |
| `run_round_with_backfill_converts_panic_to_failed_backfill` | A2：panic ⇒ `Err` + 恰补一次 `Finished(Failed)` + 保留载荷 | 新增·纯逻辑 |
| `run_round_with_backfill_wraps_and_backfills` | 既有：不 panic 路径不回归 | 既有·通过 |
| `esc_in_approval_denies_and_cancels` | 既有：审批态 Esc 后**契约仍须入流**（抓出首版 A3 缺陷） | 既有·通过 |
| `ask_bridge_deny_path` 等 226 项 | 全量回归 | 既有·通过 |

**门禁结果**（`classify-change.sh --files crates/cli/src/tui_session.rs` ⇒ `track=light contract_check=0 gates=unit,coverage,ci-check`）：

| 门禁 | 结果 |
| --- | --- |
| `unit` | **[PASS]** `passed=1 failed=0 not_implemented=0`（`soxbot-cli` 全量 229 项 + workspace 其余） |
| `coverage` | **[PASS]** 行覆盖 **95.04%**（下限 95%）✓；扫描面断言 ✓（91 个 .rs ⊆ git 跟踪 93） |
| `ci-check` | **[PASS]** `passed=1 failed=0`（ALLOW-LIST 仅 informational） |

## 3. 未决与后续

- **T0 = #153 已完成**（S1 胜出，ADR-029 `accepted`，2026-10-10 业主批准 + spike 覆盖率豁免）⇒ T2 的机制障碍已清除，等 **T1** 完成后 T2 可开工。
  业主尚需批准两项（R6 不可自批）：ADR-029 `proposed`→`accepted`；`spikes/` 覆盖率豁免（不批准则 spike 代码移出仓库、保留日志与结论）。
- `T4` 已消除「panic 卡死」与「Esc 卡死」两个放大器，但**主症状（事件流中断后永久「思考中」）仍需 T2 的超时**才能根治。
- Issue §13 #5（**F2**：advisor 通道同源超时缺陷是否另立 Issue）仍待业主裁决。
- 工作树另有 4 个**与本 Issue 无关**的 `cargo fmt` 差异（`crates/cli/src/args.rs`、`crates/cli/src/main.rs`、
  `crates/shell-tui/src/backend.rs`、`crates/shell-tui/src/render.rs`），**本次未提交**（不得夹带）。
