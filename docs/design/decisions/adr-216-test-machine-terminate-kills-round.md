# ADR-216：测试机循环被 `kill -TERM` 停掉时必须带走正在跑的那一轮

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-212（清扫兜底）· ADR-213（guard）· ADR-214（超时包装）· ADR-215（`--daemon`）

## 1. 背景

切换测试机到 `--daemon` 形态时（ADR-215 落地后的第一次实操）**连续踩到三个缺陷**，
都是「运维以为停了循环，机器还在满负荷跑」。

### 缺陷① 杀循环不带走那一轮

`kill -TERM 50203` 后，它派生的 `run_round` 子壳变成 **ppid=1 的孤儿继续跑**
（实测 pid 84355：仍在跑 round 29 的 `gate.sh all` + `cargo test --workspace`）。

### 缺陷② 单杀 `$!` 带不走孙进程

加了 `trap` 后仍不彻底：`run_round` 内部是 `{ … } | tee "${log}"`，**`$!` 只是管道外壳**，
`gate.sh all` / `cargo test --workspace` 是它的**孙进程**（实测：TERM 掉循环后子壳 5735 仍在跑）。

### 缺陷③ 前台 `sleep` 期间 trap 不执行

`trap` 在**前台** `sleep 600` 期间**不执行**（bash 要等前台命令返回才跑 handler）⇒
`kill -TERM` 后进程还在睡、pidfile 也没删（实测 pid 9206 不响应 TERM，只能 `-KILL`）。

## 2. 决策（三处逐一修）

| # | 改法 | 为什么 |
| --- | --- | --- |
| ① | `run_round "${round}" &` + `ROUND_CHILD=$!` + `wait "${ROUND_CHILD}"` | 让 trap 能看见「当前那一轮」的进程 |
| ② | **`set -m`** 让该轮进独立进程组（pgid = 其 pid），收尾对 **`-${ROUND_CHILD}`** 发信号 | 单 pid 带不走管道里的孙进程（同 `run-with-timeout.sh` ③ 的手法；并保留单 pid 回落防御 `set -m` 未生效） |
| ③ | 休眠改**后台 `sleep` + `wait`**（`wait` 可中断），并把 `SLEEP_CHILD` 也交给 trap | 前台 sleep 会挡住 trap |

`trap cleanup_loop TERM INT` 做的事：整组 TERM → 1s 宽限 → 整组 KILL；停 `SLEEP_CHILD`；
**删 pidfile**（免得留脏 pidfile 误导运维）；打印一行说明后 `exit 0`。

## 3. 验证（实测）

| 项 | 结果 |
| --- | --- |
| 终止后无残留 | `kill -TERM 9595` ⇒ grep `test-machine-loop\|gate.sh all\|cargo test --workspace` **零命中**；pidfile 已删；输出尾 `test-machine: 收到终止信号 ⇒ 已停当前轮并清理 pidfile` |
| 可中断休眠（隔离验证） | 同形 `sleep 600 &` + `wait` + trap ⇒ `kill -TERM` 后立刻打 `TRAP_RAN` 并退出（与缺陷③ 的「完全不响应」形成对照） |
| 孤儿 | 终止后 `ps awk '$2==1'` 在 `<repo>/target/` 下 **0 个** |

## 4. 边界（如实）

- 只覆盖 `test-machine-loop.sh` 这一条循环；别的常驻脚本（若有）未逐条核。
- `set -m` 的作业控制与 `run-with-timeout.sh` 有同一个已知摩擦（bash 会往自己的 stderr
  打作业通知）—— 这里 `run_round` 的输出已被 `tee` 接管，实测未见污染。
- 若某轮已进入 `negative-tests.sh`（它会 `git worktree add` 临时树），整组终止可能留下
  临时 worktree —— 这属 `negative-tests.sh` 自己的清理责任，本轮未改。
- `--daemon` 形态下 pidfile 是唯一运维入口（`kill -TERM $(cat target/test-machine/test-machine.pid)`）。
