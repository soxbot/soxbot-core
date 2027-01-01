# ADR-203：把剩下两个「判据自身」的自检接进自动路径（ADR-201 §4 的续）

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-201（同族第一格：5 个脚本的自检接线）、ADR-200（`test-scoped.sh` 形态）

## 1. 问题

ADR-201 把 5 个判据脚本的自检接进了自动路径，并在 §4 如实登记了边界：

> `check-contract-compat.sh --self-test`、`classify-change.sh --self-test`、
> `test-scoped.sh --self-test` 仍由调用方显式调用（前者在 `contract_check=1` 流程里、
> 后两者是判定器/局部测试本体）——本轮未把它们接进自动路径。

`test-scoped.sh` 在 ADR-200 已接（改动含自身时先跑）。本轮核实剩下两个：

```
$ grep -rn "classify-change.sh.*--self-test" scripts/*.sh | grep -v "^scripts/classify-change.sh"
（无输出）
$ grep -rn "check-contract-compat.sh.*--self-test" scripts/*.sh | grep -v "^scripts/check-contract-compat.sh"
（无输出）
```

⇒ **没有任何自动路径调它们的自检**。两个自检都很快：

| 自检 | 耗时 |
| --- | --- |
| `classify-change.sh --self-test`（36 条断言） | 657 ms |
| `check-contract-compat.sh --self-test`（13 条断言） | 165 ms |

## 2. 改法

**改动含自身脚本时，先跑自检**（同 ADR-200 的 `test-scoped.sh` 形态，不动其它触发路径）：

| 文件 | 接入点 |
| --- | --- |
| `classify-change.sh` | `MODE=run` 的 `decide` 之后：`LIST` 含 `scripts/classify-change.sh` ⇒ `bash $0 --self-test` |
| `check-contract-compat.sh` | 末尾（SUMMARY 之后）：`LIST` 含 `scripts/check-contract-compat.sh` ⇒ `bash $0 --self-test` |

统一开关 `GATE_SELF_TEST`（默认 `1`，`=0` 可关），与 ADR-201 同一约定。

## 3. 实测

```
$ bash scripts/classify-change.sh --files scripts/classify-change.sh
CLASSIFY DECISION files=1 track=light contract_check=1 gates=locale-robust,ci-check
AFFECTED scripts/classify-change.sh gates=locale-robust sensitive=1
… CLASSIFY SELF-TEST SUMMARY  passed=36 failed=0        ← 自动跑了

$ bash scripts/classify-change.sh --files scripts/foo.sh      # 不误触发
AFFECTED scripts/foo.sh gates=locale-robust sensitive=0       ← 无自检输出

$ bash scripts/check-contract-compat.sh --files scripts/check-contract-compat.sh --no-conformance
… CONTRACT COMPAT SELF-TEST SUMMARY  passed=13 failed=0 warned=0   ← 自动跑了
```

## 4. 边界

- 只在「改动**含**该脚本」时触发（不是每次调用都跑）——这是刻意的：这两个脚本被高频调用
  （每次 classify / 每次契约检查），每次都跑自检会把秒级工具变成两倍耗时。
  代价：**判据退化而无人改动它时，自检不会自己发现**（要靠测试机 `gate.sh all` 或人工
  显式跑 `--self-test`）。与 ADR-201 的「判定通过后必跑」不同，这里用的是 ADR-200 的
  「自身改动时跑」形态。
- ~~`release-gate.sh --self-test` 是**发布门自己的**三态判定矩阵自检（不是判据脚本的），
  由发布流程显式调用，本轮不动。~~ → **已接**（ADR-204）：发布门每次运行先跑自检。
