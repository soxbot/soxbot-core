# ADR-207：测试机循环「同 HEAD 已 PASS ⇒ 不再重跑」

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-124（收敛测试）、ADR-202（脏树 vs 真失败）

## 1. 问题：同一 HEAD 被反复全量重跑

日志实测（`target/test-machine/`）：

```
round 4  head=373a976e  gate_all=0 negative=0 verdict=PASS
round 8  head=c9f2bb4b  gate_all=0 negative=0 verdict=PASS
round 9  head=5d542038  gate_all=0 negative=0 verdict=PASS
round 10 head=5d542038  gate_all=SKIPPED …   ← 我在改代码，脏树
```

`test-machine-loop.sh` 每 `INTERVAL=600` 秒醒一次，**无条件**跑 `gate.sh all` +
`negative-tests.sh`。HEAD 没变也照跑 —— 每轮约 **20 分钟** + 150G `target/` 的 IO。
这一夜就这样跑了十几轮，绝大多数是「同一个 commit 再测一遍」。

## 2. 改法

在 `run_round` 的 `HEAD=` 打印之后、`gate.sh all` 之前，加**同 HEAD 已 PASS ⇒ 跳过**：

```sh
if grep -h '^TEST-MACHINE SUMMARY ' "${LOG_DIR}"/*.log 2>/dev/null \
  | grep -F "head=${head} " | grep -q 'verdict=PASS'; then
  printf 'SKIPPED: head=%s 已有 verdict=PASS 的历史轮次 ⇒ 同 HEAD 不重跑（ADR-207）\n' "${head}"
  printf 'TEST-MACHINE SUMMARY round=%s head=%s gate_all=SKIPPED negative=SKIPPED verdict=SKIPPED\n' …
  return 0
fi
```

**判据只认 PASS**（关键）：若历史里同 HEAD 是 `FAIL`，**必须重跑**（要复现失败）。
只查 `verdict=PASS` ⇒ FAIL 的 HEAD 不会被跳过。

**顺带修一个撞名缺陷**：`log="$(log_path_for "$stamp")"` 在**同秒**两次调用会撞名
（`tee` 覆盖旧日志）——真实循环间隔 600s 不会撞，但人工连跑两次 `--once` 会（实测踩到，
导致「第 2 轮看不到第 1 轮的日志 ⇒ 同 HEAD 跳过判据恒不命中」）。撞名时加 `-r<round>`。

## 3. 实测（桩驱动，双向四例）

| 场景 | 结果 |
| --- | --- |
| 第 1 轮（无历史 PASS） | 真跑：`gate_all=0 negative=0 verdict=PASS` |
| 第 2 轮，同 HEAD 且第 1 轮 PASS | **`SKIPPED: head=… 已有 verdict=PASS 的历史轮次`** |
| 同 HEAD 但上轮 **FAIL** | **仍重跑**（`verdict=FAIL`，不静默跳过） |
| 同秒两次 `--once` | 第二个日志为 `<stamp>-r1-run.log`（不覆盖） |

（桩仓库：`git init` + `.gitignore` 含 `target/` + 桩 `gate.sh` / `negative-tests.sh`。）

## 4. 边界

- 判据是「**存在**任一同 head 的 PASS」——若该行的日志被清掉，会重跑（无害，只是浪费一轮）。
- 它跳过的是**同 HEAD 的重复**，不是「跳过测试」：任何**新** commit 都会完整跑一遍。
- 与 ADR-202 的脏树 SKIPPED 区分：这里多打一行 `SKIPPED: head=… 已有 verdict=PASS`，
  日志里一眼能看出是「没必要重跑」而不是「脏树」或「失败」。
- 没做「独立 clone 隔离」：那要重建 150G `target/`（磁盘只剩 367G），成本高于收益；
  同 HEAD 跳过已把「开发与测试机共用工作树」的大部分浪费消掉（改代码 → 换 HEAD → 会重跑；
  不改代码 → 同 HEAD → 跳过）。
