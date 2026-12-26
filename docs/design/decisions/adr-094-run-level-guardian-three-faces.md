# ADR-094：运行级守护三面统一 + 看门狗判死（`guardian_run`）

- 状态：Accepted（2026-12-26）
- 关联：`docs/tasks/plan-longrun-stability.md`（S4）、`docs/tasks/backlog-longrun-stability.md`、
  ADR-018（不静默）、ADR-030（数据边界）、`core::agent::guardian`（账本不变式）

## 背景

「整轮以错误结束 ⇒ 自动续跑」的能力在 S4 之前**只接在 TUI 一侧**
（`cli::tui_session::run_round_with_guardian`）。`-p`（`cli/src/main.rs`）与 daemon
（`runtime::run_driver`）**直调 `run_once*`**，完全没有守护。

同时 S3 已把「判死」接通（父 Run 以 `TrackedKind::Model` 入巡检、`is_failure()`
有生产消费者），但**判死只有告警文案、没有动作面**——主 Run 卡住时界面只是转圈。

## 决定

1. **守护下沉到 runtime 的单一薄入口** `guardian_run::run_with_guardian`
   （`crates/runtime/src/guardian_run.rs`）。三面（TUI / `-p` / daemon）**共用**它：
   - TUI：`cli/src/main.rs` 的 runner 闭包改调它（原 `run_round_with_guardian` 删除）；
   - `-p`：`cmd_run` 的 `run_once*` 调用改走它；
   - daemon：`run_driver` 的阻塞执行核改走它。

   同批把 `finished_backfill` / `run_round_with_backfill` / `panic_text` **一并下沉**
   （`-p` 与 daemon 由此也获得「runner panic 不得让 `Finished` 永远不到达」这条兜底），
   `cli` 侧保留同名 `pub use` re-export——既有调用点与单测不破。

2. **看门狗由薄入口自持**（每次尝试一个线程，50ms 粒度）：判据是纯函数
   `watchdog_decision(now, run_start, last_activity, idle, wall, in_tool_grace)`，
   复用 runtime 的 `idle_predicate`（与子代理看门狗、TUI 巡检同一份文本）。
   - 两轴：`Idle`（`run.idleTimeoutSecs`，缺省 300）与 `Wall`（`run.maxWallSecs`，缺省 0 = 关闭）；
   - **顺序**：墙钟优先（更硬的原因先讲）；
   - 长工具宽限窗（`ToolStarted.args.timeout`）与子代理同口径——跑 600s 命令不算卡住。

3. **取消来源要区分，但 core 契约一个字不改**（本 ADR 的核心）：
   核心不变式是 `Aborted`（业主取消 / 预算拦停）**不续跑**（`core::agent::guardian`
   的 `non_error_stops_are_not_guarded` 测试钉死）。若把看门狗判死也当 `Aborted`
   交给账本，「判死 ⇒ 续跑」永远走不通——而且**每条测试都会绿**（看起来都正常）。
   落法：
   - 看门狗在**置取消位之前**先抢占 `stall` / `wall` 旗标，抢占条件是「此刻取消位
     还没被置起」（业主先按 Esc ⇒ 我们不认领）；
   - 轮次结束后：`stall` 已认领 ⇒ 交给账本的输入映射成 `StopReason::Error`
     ⇒ `Restart{1..3}`；否则原样透传（业主取消仍是 `Aborted` ⇒ 不续跑）。

   **诚实边界**：业主 Esc 与判死同一瞬间发生，可能多续跑一次。方向是安全的一侧
   （多跑一次，而不是该停不停），窗口是一次 `load` 与一次 `store` 之间的纳秒级；
   不为此引入锁。

4. **墙钟到点不续跑**：预算已耗尽，续跑必然立刻再超。⇒ 取消 + 诚实返回
   （`RunStallDetected{axis: Wall}` 事件已告知），不进账本。

5. **续跑耗尽必须诚实告知**（旧实现 `Pause` 分支只是 `return`——事件流里什么都没有）：
   新增 `RunEvent::GuardianPaused { attempts }`。

6. **新增事件两个**（`RunEvent`）：`RunStallDetected { axis: StallAxis, secs }` 与
   `GuardianPaused { attempts }`；两者都是**进程内呈现事件**（同 `GuardianRestart`
   判例）：journal 留痕（`run.stall` / `run.guardian_paused`，存结构不存渲染句）、
   TUI 瞬时行、**不上 wire**（终局 `RunStateChanged.detail` 已承载结果）。

7. **新增配置键 `run.maxWallSecs`**（`Option<i64>`，缺省 `None` ⇒ 0 = 关闭；
   负值 `validate` fail-closed 并定位字段）。与 `run.idleTimeoutSecs` 同段、同款
   「唯一折算点」（`resolved_max_wall_secs()`）。

## 理由

- **同一事实只有一处实现**（AGENTS.md §7）：三面各自写一份守护会让「TUI 有自愈、
  daemon 没有」这种中间态长期存在；判据（idle/wall）也只该有一份文本。
- **不动 core 契约**：`StopReason` 是持久层 / RPC 契约面（`report.rs` 的五态锁测试
  钉死）。为区分取消来源新增枚举值会牵动 wire 串与持久化产物；映射在 runtime
  薄入口即可，且可单测。
- **看门狗在薄入口而非 core**：core 的取消位只在**轮边界**被轮询（阻塞在工具里的
  轮次收不到）。看门狗放在尝试外层，配合同层的工具超时（`bash` / `git_tool`）才能
  真正打断卡住的轮次；它不假装能打断工具内的阻塞。

## 后果

正面：
- 三面行为同源：`-p` / daemon / TUI 都获得看门狗 + 续跑 + 诚实暂停；
- 判死有了动作面（取消 + 交账本），不再是「只推一行红字」；
- 新增 5 条 runtime 测试 + 3 条结构断言（三面各一）+ 2 条配置测试 + 1 条 i18n 三语测试。

负面 / 代价：
- 每次尝试多一个看门狗线程（50ms 轮询，作用域内 join）；
- `-p` 与 daemon 的行为**变了**（此前整轮 Error 即止，现在会续跑 ≤3）——这是本
  计划的目的，但属于可观测行为变更，已在 fastlane 记账。

## 替代方案

- **新增 `StopReason::Stalled`**：语义最显式，但要动 wire 串、五态锁测试与持久层
  产物（拒绝：代价大于收益）。
- **各面自带看护**：改动面小，但会造出「TUI 有、daemon 没有」的中间态，正是本
  计划要消灭的形态（拒绝）。
- **`maxWallSecs` 给硬缺省值（如 4h）**：会砍掉正当长任务（长构建 / 长测试 / 大批量
  子代理）；idle 判据已能抓「真卡住」（拒绝，缺省 0 = 关闭）。

## 待验证事项

- 看门狗在「工具阻塞」场景的实际效果依赖工具自身超时（`bash` 有、`git_tool` 在
  S5 补）。若某工具既无超时又无取消检查，看门狗只能在其返回后生效——这是已知
  边界，不是遗漏。
