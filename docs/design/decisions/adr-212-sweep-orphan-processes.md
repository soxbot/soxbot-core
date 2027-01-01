# ADR-212：门禁收尾回收测试残留的孤儿进程

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：`scripts/sweep-orphans.sh`（新）· `scripts/gate.sh`（收尾调用）

## 1. 背景

一次实测清扫抓到 **30 个**测试残留的孤儿进程，最长存活 **4 天 5 小时**：

| 类型 | 数量 |
| --- | --- |
| `target/debug/soxbot runtime start`（测试拉起的 daemon） | 11 |
| `target/debug/deps/soxbot_cli-*` | 5 |
| `target/neg-cache/.../soxbot_cli-*` | 5 |
| `target/{debug,llvm-cov-target}/deps/soxbot_runtime-*` | 7 |
| `tee .../target/gate-logs/unit-run.log` | 2 |

**共同特征**：`ppid=1`（父进程已退 ⇒ 孤儿），argv 全部落在本仓 `target/` 下。
其中 11 个 `runtime start` 还各占着一批 loopback 监听端口（清理后 `lsof | grep -ci soxbot` = 0）。

**成因**：测试代码会 spawn `soxbot runtime start` 与测试二进制；部分用例在失败 / 超时路径上
没有 kill+wait，或 kill 的是 cargo 而孙进程逃逸 ⇒ 变成 ppid=1 的孤儿继续空转。
（与 `run-with-timeout.sh` ③ 记录的「杀父不杀孙」是同一形态。）

## 2. 决策

新增 `scripts/sweep-orphans.sh`，由 `gate.sh` 在**打印 `GATE SUMMARY` 之后**调用。

### 2.1 判据（三重，全部满足才杀）

| # | 判据 | 为什么 |
| --- | --- | --- |
| ① | `ppid == 1` | 父进程已退出 ⇒ 不可能是当前活跃测试的子进程 |
| ② | argv 落在 `<repo>/target/` 下（相对 `./target/` 亦算） | 只碰本仓构建产物 |
| ③ | 若 argv 含 `runtime start` ⇒ `SOXBOT_HOME` 必须是**临时目录**（`…/T/tmp.*` / `/tmp/…` / `/var/folders/…/T/…`）；取不到 ⇒ **跳过**（fail-closed） | **安全闸**：用户自己的 daemon（`SOXBOT_HOME` 未设或指向 `~/.soxbot`）ppid 也可能是 1（`nohup … &` 后 shell 退出），清掉它会让真实会话断线 |

`SOXBOT_HOME` 取法：Linux 读 `/proc/<pid>/environ`；Darwin 用 `ps -E -p <pid>`（实测可用）。

### 2.2 接线位置（为什么在 `GATE SUMMARY` 之后）

`negative-tests.sh` 与 `release-gate.sh` 都按 `grep '^GATE SUMMARY' | tail -1` 取摘要行。
清扫输出若排在摘要之前，会污染解析 ⇒ **必须排在摘要之后**。
清扫失败只告警、**不改门禁结论**（它不是判据，是卫生）。

开关 `GATE_SWEEP_ORPHANS=0` 可关（默认 1）。

### 2.3 不新增门禁

`GATES_ALL` 与 `EXPECTED_GATE_COUNT=11` 一字未改（AGENTS.md §1「轻轨不新增门禁」）。

## 3. 验证

| 项 | 结果 |
| --- | --- |
| `sweep-orphans.sh --self-test`（造真孤儿，双向） | **4/4 PASS**：① 普通孤儿被枚举并回收 ② `runtime start` 被识别 ③ 非临时 `SOXBOT_HOME` 的 `runtime start` **未被杀** |
| `--dry-run`（当前无残留） | `回收=0 跳过（用户 daemon）=0` |
| `gate.sh ci-check` | 仍只有**一行** `GATE SUMMARY`，且以它收尾（解析未受影响） |
| `gate-judgment-audit.sh --classify` | 未归类=0 · C违规=0 |
| `check-locale-robust.sh` | 5/5（scanned=41） |

**误杀排除实测**：机器上另有两个别的项目的进程 argv 里含 `target/`（seedance-proxy /
oneshot-server）——判据用**本仓绝对前缀**匹配，`回收=0` 证实不误杀。

## 4. 边界（如实）

- 判据按 **argv 字符串**匹配本仓 `target/` 前缀；若某进程把本仓路径当**参数**传递（非可执行路径），
  会被误判。当前实测无此例；`runtime start` 另有 ③ 兜底。
- 只清 `ppid=1`。**父进程仍活着但不再管它**的「半孤儿」不在范围内。
- 自测会用 `sleep 300` 造孤儿；**子进程必须重定向 stdout/stderr**，否则它继承调用方输出管道，
  `| tail` 这类调用会一直等不到 EOF 而挂死（本轮实测踩到：第一次自测 120s 超时并留下 2 个 `sleep 300`）。
- 清扫是**收尾卫生**，不替代「测试用例自己该 kill+wait」；根因仍在那些用例上。
