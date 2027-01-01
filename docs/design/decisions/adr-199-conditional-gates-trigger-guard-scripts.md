# ADR-199：其余条件门禁的触发面补「判据自身的实现脚本」

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-198（doc-flags 族同一缺陷）、ADR-195/196/197（同族前三格）、ADR-176（同族起点）

## 1. 问题

ADR-198 只修了 `doc-flags` 一族，并在 §4 记下边界：「其它条件门禁（`i18n` /
`check-lane-c` / `capability-matrix`）的触发面**未逐条复核**是否含各自判定脚本」。

本轮逐条复核，**实测（改前）**：

| 判据实现脚本 | `classify --files` 给出的门禁 | 应有 |
| --- | --- | --- |
| `scripts/check-i18n-hardcoded.py` | `locale-robust,ci-check` | 应含 **i18n** |
| `scripts/check-standard-drift.sh` | `locale-robust,ci-check` | 应含 **standard** |
| `scripts/standard-map.txt` | `locale-robust,ci-check` | 应含 **standard** |
| `scripts/check-lane-c.sh` | `locale-robust,ci-check` | 应含 **check-lane-c** |
| `scripts/check-capability-matrix.sh` | `locale-robust,ci-check,capability-matrix` | ✓ 已有（先例） |

即：改这四份判据文件时，**对应的判据不跑** —— 改完没有任何一次验证，连
`--self-negative` / `--self-test` 都不会被触发。

## 2. 改法

`scripts/classify-change.sh::gates_for_path()` 三处触发面各加判据实现脚本：

| 门禁 | 加进去的路径 |
| --- | --- |
| `i18n` | `scripts/check-i18n-hardcoded.py` |
| `standard` | `scripts/check-standard-drift.sh`、`scripts/standard-map.txt`、`scripts/check-no-global-writes.sh` |
| `check-lane-c` | `scripts/check-lane-c.sh` |

- 新增 self-test 断言 **⑪f / ⑪g / ⑪h**（各自期望门禁集合）⇒ 自检 **32 → 35 条全过**。
- **不误伤**：`scripts/foo.sh`、`scripts/check-foo.sh` 仍只得 `locale-robust,ci-check`
  （不扩大触发面到「所有 scripts」）。
- `GATES_ALL` 与 `EXPECTED_GATE_COUNT=11` **一字未改**（轻轨不新增门禁）。

## 3. 实测

```
$ bash scripts/classify-change.sh --self-test
CLASSIFY SELF-TEST SUMMARY  passed=35 failed=0

$ classify --files scripts/check-i18n-hardcoded.py   → locale-robust,ci-check,i18n
$ classify --files scripts/check-standard-drift.sh   → locale-robust,standard,ci-check
$ classify --files scripts/standard-map.txt          → locale-robust,standard,ci-check
$ classify --files scripts/check-lane-c.sh           → locale-robust,ci-check,check-lane-c
$ classify --files scripts/foo.sh                    → locale-robust,ci-check      （不误伤）
$ classify --files scripts/check-foo.sh              → locale-robust,ci-check      （不误伤）
```

## 4. 边界

- **`conformance` 没有独立的判据实现脚本**（判定体是 `crates/protocol/tests/conformance/`
  下的 Rust 测试），它的触发面已含该目录（`proto/* | crates/protocol/* |
  crates/protocol/tests/conformance/*`），无此缺口。
- `check-lane-c` 的触发面仍**只**盯 `crates/core/src/tools/*` + 判据脚本自身（不含其它目录）；
  这是 ADR-198 同口径的「不扩大触发面」。
- `scripts/check-no-global-writes.sh`（`standard` 的静态守卫）**已加**进 `standard` 触发面 ——
  它由 `gate.sh standard` 调用，改它而不跑 `standard` 就漏验证；本轮一并补上。
- 触发面是按**文件名**列举的：以后新增判据实现脚本仍需手动加进对应那一行（同 ADR-198 §4）。
