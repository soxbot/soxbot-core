# ADR-214：`test-scoped.sh` 的 `cargo test` 套上超时包装（整组回收）

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-212（清扫兜底）· ADR-213（daemon 守卫治本）· `scripts/run-with-timeout.sh`（既有机制）

## 1. 背景

ADR-212 的清扫实测抓到 30 个孤儿，其中 **17 个是测试二进制**（`soxbot_cli-*` /
`soxbot_runtime-*`，最长存活 1 天 16 小时）。ADR-213 只治了 `runtime start` 的 6 处
spawn（`Drop` 守卫）；这批**不是**它产生的，是另一形态。

**根因**：`scripts/test-scoped.sh`（轻轨默认门禁 `scoped` 的实现）**裸跑** `cargo test`：

```bash
cargo test -p "${pkg}" ${one_target} 2>&1 | tee "${log}"
```

调用方被强杀（超时 / 取消 / 终端关掉）时，死的是 `cargo`，**真正在跑的测试二进制
孤儿化继续空转**（ppid=1）。`run-with-timeout.sh` 早已解决这个问题（`set -m` 让被包装
命令进独立进程组、超时对 `-PGID` 发信号 ⇒ 孙进程一并收掉；TC-13-9 已钉住该语义），
但 `test-scoped.sh` **没接它**。

对照：`gate.sh` 的 `unit` / `coverage` 早就接了（`gate_run` + `GATE_CMD_TIMEOUT`，ADR-167 T3）；
漏的是**轻轨这条最常跑的路径**。

## 2. 决策

给 `test-scoped.sh` 套上 `run-with-timeout.sh`，**六处** `cargo test` 执行点全部覆盖：

| 处 | 形态 |
| --- | --- |
| `--full` ×2 | `exec run-with-timeout.sh <T> cargo test --workspace` |
| 单 target | `run_cargo "${log}" cargo test -p "${pkg}" ${one_target}` |
| 单过滤串 | `run_cargo "${log}" cargo test -p "${pkg}" "${one_filter}"` |
| 回落整包 ×2 | `run_cargo "${log}" cargo test -p "${pkg}"` / 直接包装 |

新增辅助：

```bash
SCOPED_CMD_TIMEOUT="${SCOPED_CMD_TIMEOUT:-${GATE_CMD_TIMEOUT:-1800}}"
run_cargo() { local log="$1"; shift
  "${SCRIPT_DIR}/run-with-timeout.sh" "${SCOPED_CMD_TIMEOUT}" "$@" 2>&1 | tee "${log}"
  return "${PIPESTATUS[0]}"; }
```

- 预算与 `gate.sh` **同口径**（`GATE_CMD_TIMEOUT`，缺省 1800s），`SCOPED_CMD_TIMEOUT` 可覆盖。
- 返回码透传（`PIPESTATUS[0]`）⇒ **124 = 超时**与原语义一致。
- 回落整包那处**复用同一个 `${log}`**（此前我写成 `${log}.full` ⇒ 会漏删临时文件，已改回）。

## 3. 验证

| 项 | 结果 |
| --- | --- |
| `test-scoped.sh --self-test` | **8/8**（映射断言全过，未受影响） |
| `--dry-run`（`cli_entry.rs`） | `cargo test -p soxbot-cli --test cli_entry` |
| 实跑 scoped（`cli_entry.rs`） | **31 passed / 0 failed**（29.51s，经超时包装） |
| **超时整组回收判据**（`SCOPED_CMD_TIMEOUT=1` + `sh -c "sh -c 'sleep 1401' & sleep 1401"`） | **rc=124** 且残留 `sleep 1401` = **0** ⇒ 孙进程一并收掉 |

## 4. 边界（如实）

- 只覆盖 `test-scoped.sh`。`negative-tests.sh` 里若有裸跑 cargo 的地方**本轮未逐条核**
  （它多数走 `gate.sh`，但 `TC-AC3-3` 那类「人为令 cargo test 失败」是直接调）。
- `run-with-timeout.sh` 的 ① ② 两条委托路径（GNU `timeout` / `gtimeout`）**自身即
  `setpgid` 后按组发信号** ⇒ 无需额外处理（脚本注释已写明）。
- 若某环境既无 `timeout` 又无 `gtimeout`，走纯 bash 回退（已由 TC-13-9 钉住整组回收）。
- 超时预算 1800s 是「永不无限挂起」的兜底，**不是**性能阈值；`SCOPED_CMD_TIMEOUT` 可调。

## 5. 同族补完（本轮后续）

全仓 `grep` 找出**其余 3 处裸跑 `cargo test`**（同族、同样会留孤儿），一并接上：

| 位置 | 门禁 | 改法 |
| --- | --- | --- |
| `gate.sh::run_conformance` | `conformance`（`gate.sh all` 的一员） | `run-with-timeout.sh $GATE_CMD_TIMEOUT cargo test --workspace --test conformance` |
| `perf.sh::perf_guard` | `perf`（`gate.sh all` 的一员） | `perf_guard` 内改为经包装执行（`GATE_CMD_TIMEOUT`，缺省 1800） |
| `check-lane-c.sh` ④ | `check-lane-c`（条件门禁） | 经 `${ROOT_DIR}/scripts/run-with-timeout.sh` |

实测三处行为不变：`gate.sh conformance` PASS · `check-lane-c.sh` 全绿（含 self-negative）·
`perf.sh` 全部通过。

**未接的两处（经核属合理）**：`gate.sh` 的 `cargo llvm-cov report --json/--html`
（纯报告生成，不起测试二进制）· `load-flake-repro.sh`（人工诊断脚本，非门禁）。

