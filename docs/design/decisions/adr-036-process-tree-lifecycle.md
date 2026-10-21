# ADR-036：进程树生命周期控制（spawn 自成进程组 + 整组回收 + 超时不丢输出）

- 状态：`accepted`（2026-10-22 业主裁定「开始 A」：P0-1/P0-2/P0-3/P0-4/P0-5 一片走轻轨，P1 另立 Issue）
- 日期：2026-10-22
- 关联：[ADR-031](adr-031-background-task-wake.md)（D1 / m3 的**兑现**——超时走 `BashConfig` 与
  「超时 ⇒ kill ⇒ `task.finished`(124)」此前是**纸面承诺**）、[ADR-023](adr-023-tui-presentation-fidelity.md)
  （过程可见性，P1 面）、[ADR-029](adr-029-interrupt-blocking-read.md)（同属「不永久阻塞」家族）

## 1. 背景：一次真实的「卡住」

业主实测：`scripts/gate.sh coverage` 运行后**一直等不到结果**。取证（`165d8bbf` 会话 journal，
2026-10-21 17:28–18:19）：

| 事实 | 数据 |
| --- | --- |
| 前台 `bash` 跑 `gate.sh coverage` | 三次 `dur` = 120022 / 120007 / 120012 ms ——**精确等于 120s 上限**，全部被杀 |
| 后台 `bash_bg` 跑同一条命令 | `bg-7`(18:00:25) / `bg-10`(18:19:01) **从未发出 `task.finished`**；其余 8 个都回了 |
| 同命令成功时耗时 | `bg-9` = **110036 ms** |
| `gate.sh coverage` 自身耗时 | 两次 `cargo llvm-cov --lib --tests`（`gate.sh:262` html + `:185` json） |

即：**命令耗时下限（110–115s）与工具超时上限（120s）只差 5–10 秒**，并行负载下必然越过。

### 1.1 根因一：超时只杀直接子进程，孙进程逃逸

`bash_tool.rs` 旧实现 spawn `sh -c <cmd>`（未 `setsid`、未 `process_group(0)`），
超时只 `child.kill()` ——**只杀那个 `sh`**。实测复现：

```
kill 掉外层 sh 后:
74479     1 sh -c sh -c "sleep 120"   ← 挂到 PID 1
74480 74479 sleep 120
```

`cargo` / `rustc` 继续运行并**握着 stdout/stderr 管道写端**，于是：

- 前台：`read_capped` 读不到 EOF ⇒ 读线程永不返回 ⇒ `join()` 永久阻塞；
- 后台（ADR-031）：监控线程 `child.wait_with_output()` 等的是**管道 EOF** ⇒
  `TaskFinished` **永远 send 不出去**（`bg-7`/`bg-10` 的形态）。

雪崩链条：**第一次 120s 超时 → `sh` 死了但 `cargo` 活着占着 `target/` 构建锁 →
后续 `gate.sh coverage` 启动即静默阻塞在锁上 → 又 120s → 又泄漏一个**。

### 1.2 根因二：超时分支丢弃全部已捕获输出

旧超时分支在 `join()` **之前**就 `return Err`，已捕获的 stdout/stderr **全部丢弃**，
模型只看到一句「bash 超时被终止」。这是「一直等不到结果」最直接的来源：
**结果其实产生了，但被扔了**。

### 1.3 根因三：取消不达执行核

`ToolContext` 里没有 cancel，`bash_tool::execute` 签名里也没有；`cancel_running`
（`tui_session.rs:1806`）只把 UI 从 running 态脱离，**子进程照跑**。
而轮询循环本来就有 20ms 节拍——加一次 `cancel.load()` 是零成本，之前没加。

### 1.4 根因四：宣称与实现漂移

| 宣称 | 实际 |
| --- | --- |
| `schema_bash` 超时文案写「请拆小命令或**加超时参数**」 | schema 只有 `command`，**没有 `timeout`** ⇒ 模型会去传不存在的参数，白费一轮 |
| ADR-031 m3：「超时 ⇒ kill ⇒ `task.finished`(exit_code=124)……超时走 `BashConfig.timeout`」 | `BgTaskRegistry::new` 只收 `output_dir` + `sandbox_root`，**完全没接 `BashConfig`**；`grep timeout` 在 `bg_registry.rs` **0 命中** ⇒ **后台任务永不超时、永不回报** |
| `gate.sh` 的 4 处 `cargo llvm-cov … 2>/dev/null` | cargo 的 `Blocking waiting for file lock on build directory` 走 stderr ⇒ **被吃掉**，卡在锁上时零证据（grep 全部日志 0 命中：不是没发生，是没留痕） |

## 2. 决策

### 2.1 P0-1：spawn 即独立进程组（`tools::proc`）

新增 `crates/core/src/tools/proc.rs`：

| 函数 | 语义 |
| --- | --- |
| `spawn_shell(cmd, cwd)` | `sh -c` + `process_group(0)`（**pgid = child pid**）+ `stdin(null)` |
| `signal_group(pgid, sig)` | `kill -s <sig> -- -<pgid>`（`--` 防负号被当选项；`/bin/kill` 而非 shell 内置） |
| `group_alive(pgid)` | `kill -0 -- -<pgid>` |
| `terminate_group(pgid, grace)` | TERM → 宽限轮询 → **KILL 兜底** |
| `recv_with_deadline(rx, t)` | 带上限收结果，**永不永久阻塞** |

**为何用 `process_group(0)` 而非 `unsafe { pre_exec(setsid) }`**：
`Command::process_group` 是稳定 API，**不需要 `unsafe`**——而本仓
`workspace.lints.rust.unsafe_code = "forbid"` 是硬约束。语义上 `setpgid(0,0)`
已足够建立「可寻址的回收单位」；`setsid` 的额外收益（脱离控制终端）本场景用不到。

**`stdin(null)` 的理由**：`sh -c` 里若有等输入的命令（`cat`、交互式提示），继承宿主
stdin 会**永久阻塞**——与「卡住」同类。置 null ⇒ 立刻 EOF。

### 2.2 P0-2：超时不丢输出

`abort_with_output()`：**先整组收尸 → 带上限 `join` → 把已产生的 stdout/stderr
并入错误文案**。错误文案含「已运行 N.Ns」与「已整组终止」，
并在有输出时附 `--- 终止前已产生的输出 ---` 段。

`join_with_deadline()` 用 `recv_with_deadline`（`DRAIN_TIMEOUT` = 5s）兜底：
即便有后代脱离进程组仍握管道，也**不会再次永久阻塞**（此时该流标注「未关闭」）。

### 2.3 P0-3：`bash_bg` 真超时（兑现 ADR-031 m3）

- `BgTaskRegistry` 新增 `timeout: Duration` 字段；
- `from_bash_config(output_dir, sandbox_root, &BashConfig)` —— **与 `bash` 同一超时真源**；
- 监控线程**不再用 `wait_with_output`**（它等管道 EOF），改为
  「独立读线程 + 20ms 轮询 `try_wait` + 到期整组终止 + 上限收尸」⇒
  `task.finished` **必定发出**，超时以 **exit_code = 124** 收口 + `[超时]` 前缀；
- `kill_all()` 改整组终止。

### 2.4 P0-4：`timeout` 参数与文案一致（`bash` 与 `bash_bg` 同形）

- `BashParams.timeout: Option<u64>`（秒，选填）；缺省 = `BashConfig.timeout`；
- 上限 `MAX_TIMEOUT_SECS = 3600`，超上限**收紧并如实留痕**（不静默）；
- `schema_bash` / `schema_bash_bg` **都**声明 `timeout`——满足 ADR-031 D1
  「schema 对齐 bash」（同能力组参数形态一致）；
- `bash_bg` 的 `timeout` 随任务进 pending 队列（`register_with_timeout`），
  避免「排队后提升时用错超时口径」。

### 2.5 P0-5：工具可取消

- `ToolContext.cancel: Option<&AtomicBool>` + `with_cancel()` 构建式接缝
  （`None` ⇒ 既有调用点与测试行为不变）；
- `bash_tool::execute(..., cancel: &AtomicBool)` 在既有 20ms 轮询拍上检查；
- `AgentLoop` 组装 `ToolContext` 时传 `Some(cancel)` ⇒ TUI 的 Esc（`cancel_running`
  置位同一个 `Arc<AtomicBool>`）**真的会停子进程**；
- 取消文案同样**带已产生输出**。

## 3. 后果

**正面**：

- 「卡住」的三条成因（杀错进程 / 丢输出 / 不可见）中，前两条**结构性消除**；
- ADR-031 m3 从纸面承诺变为**可执行断言**（`p0_3_timeout_emits_task_finished_with_124`）；
- 后台任务不再可能「永不回报」——收尸路径全部有 deadline。

**代价 / 边界（诚实登记）**：

1. **进程组只覆盖同组后代**。若命令自行 `setsid` 脱离（部分守护化工具），仍会逃逸——
   属 M1b 越界/逃逸检测范围，本 ADR **不宣称覆盖**；
2. **Windows 无进程组语义**：`signal_group` 恒返回 `false`，回落 `Child::kill`
   （需 Job Object，属 M1b）；
3. 超时错误仍是 `ToolErrorCode::BashFailed`（不新增错误码——避免扩张对外契约面）；
4. **P1 面未做**（另立 Issue）：TUI 运行中耗时显示、等待提示按阶段分段、
   `gate.sh` 的 `2>/dev/null` 与 `run-with-timeout` 包装、coverage 两遍测试合并。

## 4. 替代方案

| 方案 | 为何不选 |
| --- | --- |
| A. 只调大工具超时（如 120s → 600s） | 治标：超时仍只杀 `sh`，孙进程照样逃逸占构建锁；且让真卡死的命令多耗 8 分钟 |
| B. 引 `nix` / `libc` 用 `killpg` | 违反依赖白名单（core 只允许 `[host]` + 既有白名单）；`kill -s … -- -<pgid>` 已够用 |
| C. `unsafe { pre_exec(setsid) }` | `unsafe_code = "forbid"`；`process_group(0)` 已满足需求 |
| D. 后台任务改线程池 + 全局看门狗 | 改动面远超本缺陷；`BgTaskRegistry` 的 per-task 监控线程已足够 |

## 5. 验收

新增/加固用例（全部随本片提交）：

| 用例 | 断言 |
| --- | --- |
| `p0_1_child_leads_own_process_group` | `ps -o pgid=` == child pid |
| `p0_1_kills_grandchildren_not_just_shell` | 组内 ≥2 成员 → 终止后**无存活成员**（轮询采样，避免 fork 竞态） |
| `p0_1_timeout_leaves_no_orphan_children` | 超时后孙进程 `kill -0` 失败 |
| `p0_1_background_grandchild_reaped` | 后台任务超时后孙进程被回收 |
| `p0_2_timeout_preserves_captured_output` | 超时错误文案含 `BEFORE-TIMEOUT` + `终止前已产生的输出` + `已运行` |
| `p0_2_pipe_eof_after_group_kill` | 整组回收后读线程**立即** EOF（10s 上限内） |
| `p0_3_timeout_emits_task_finished_with_124` | `task.finished` 照常到达 + `exit_code == 124` + 保留部分输出 |
| `p0_3_from_bash_config_shares_timeout` | `registry.timeout() == BashConfig.timeout` |
| `p0_4_per_call_timeout_overrides_config` | 参数 1s 覆盖 config 120s |
| `p0_4_timeout_above_cap_is_clamped_and_disclosed` | 超上限收紧 + 留痕 |
| `p0_4_schema_declares_timeout_param` | `bash` schema 含 `timeout` |
| `p0_5_cancel_terminates_child` | 取消后整组终止 + 带回已产生输出 + 远早于超时 |
| `stdin_is_null_so_reading_commands_do_not_hang` | `cat` 立即 EOF 退出 |

**回归纪律**：`bg_registry` 的既有测试把无界 `loop { try_recv }` 改为
`wait_finished(reg, secs)`（有界）——测试自身也不许无限等待，否则一旦回归就挂死
整个套件，与「`gate.sh coverage` 卡住」是**同一种失效形态**。
