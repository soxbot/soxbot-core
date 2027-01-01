# ADR-215：`test-machine-loop.sh --daemon` 真正脱离调用方

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：`scripts/test-machine-loop.sh`

## 1. 背景

**现场（实测）**：用 `sh -c 'cd … && nohup bash scripts/test-machine-loop.sh > … & sleep 3; ps …'`
启动测试机循环，**Agent 的工具调用挂了 2 小时 00 分 43 秒**（pid 50201 是那层 `sh -c`，
fd 1/2 是工具管道）。

**根因**：`nohup … &` **没有两层脱离** ——

1. 循环体仍是 `sh -c` 的**子进程**；
2. macOS 的 `/bin/sh` 退出前会等它 ⇒ `sh -c` 不退出；
3. `sh -c` 仍持有调用方的 **stdout 管道** ⇒ 调用方等 EOF ⇒ **挂死**。

`nohup` 只挡 SIGHUP，**不解决**「父壳等子进程」与「子进程持有 fd 1/2」这两件事。

## 2. 决策

给 `test-machine-loop.sh` 加 **`--daemon`**：以脱离形态启动后**立即返回**。

三件事缺一不可：

| # | 动作 | 为什么 |
| --- | --- | --- |
| ① | **新会话**（`setsid`） | 脱离调用方的进程组 —— 否则调用方**整组终止**（`run-with-timeout.sh` 超时就是这么干的）会把 daemon 一起带走（实测 `setsid=0` 时 pgid 仍是父壳的） |
| ② | **三 fd 重定向**（`0</dev/null 1>OUT 2>&1`） | 不持有调用方的 stdout/stderr ⇒ 调用方立刻能收 EOF（这是 2 小时挂死的直接原因） |
| ③ | **pidfile**（`target/test-machine/test-machine.pid`） | 运维可 `kill -TERM $(cat …)`；**幂等**：pidfile 指向存活进程 ⇒ 拒绝再起（rc=2），避免两条循环抢同一个 `target/` 与工作树 |

**`setsid` 的三级回落**（实测 macOS **没有** `setsid` 命令）：

| 顺序 | 方式 | 实测 |
| --- | --- | --- |
| ① | `setsid`（Linux / util-linux） | 本机不可用（`command -v setsid` rc=1） |
| ② | **`python3 -c 'os.setsid(); os.execvp(...)'`** | ✅ 本机走这条（`方式=python3`） |
| ③ | 纯 `nohup` + `&`（仍重定向三 fd） | 兜底：调用方不会挂，但可能同会话 |

**参数重建**：子进程参数**从解析后的变量重建**（`--interval` / `--ref` / `--no-fetch` 非默认值时），
不是 `"$@"` —— 参数在解析时已被 `shift` 消费干净，直接传 `"$@"` 会得到一个**无参数**的子进程。
（用字符串拼接而非数组追加：`arr+=(x)` 是 bash 4 特性，本仓要求 bash 3.2 兼容。）

## 3. 验证（实测）

| 项 | 结果 |
| --- | --- |
| **立即返回**（这是核心目标） | `time bash scripts/test-machine-loop.sh --daemon` ⇒ **real 0m0.017s** |
| **脱离进程组** | `ps -eo pid=,ppid=,pgid=` ⇒ 启动的 79623：**ppid=1、pgid=79623（= 自身 pid）** ⇒ 已脱离调用方进程组 |
| **--dry-run 不产生副作用** | `--daemon --dry-run` ⇒ 只打印「会 setsid 脱离并写 pidfile …」，rc=0，不起进程 |
| **幂等** | pidfile 写 `50203`（存活）⇒ `test-machine: 已在运行（pid=50203…）` + **rc=2**，不再起第二条 |
| 清理 | 实测用的两个实例（79400 / 79623）已 `kill -TERM` 停掉，原有循环 50203 未受影响 |

## 4. 边界（如实）

- `--daemon` 与 `--once` 同时给时，`--once` 先判 ⇒ **只跑一轮并退出**（不 daemon 化）。
  这是有意的：`--once` 的语义是「跑一轮」，不该被 daemon 化掩盖。
- 日志/输出落 `target/test-machine/test-machine.out`（daemon 形态下无终端可看）。
  轮次日志仍在 `target/test-machine/<时间戳>-run.log`（不变）。
- 退出码 2 = 已在运行 / 前置不满足（与既有的 rc=2 口径一致）。
- 未做：pidfile 陈旧判定（pid 已死但文件还在）走「`kill -0` 失败 ⇒ 允许启动」，
  **不删**旧 pidfile（下一次启动会覆盖）。
- 现有那个循环（pid 50203）是**旧启动方式**（`sh -c` 那层已被我 kill，循环体被 init 接管）。
  下次重启时用 `--daemon` 即可。
