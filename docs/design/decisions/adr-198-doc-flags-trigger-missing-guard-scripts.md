# ADR-198：`doc-flags` 触发面补「判据自身的实现脚本」

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-195（第十判据）、ADR-196（补 `sync-standard.sh` 触发面）、ADR-197（补 `Cargo.toml` 触发面）、ADR-176（补 `proto/*` 触发面）

## 1. 问题

`doc-flags` 的十判据由三个脚本实现：`scripts/check-doc-flags.sh`（判据本体）、
`scripts/check-protocol-docs.sh`（第五判据的判定体）、`scripts/check-threat-matrix.sh`
（第十判据的判定体）。

**实测（改前）**：

```
$ classify-change.sh --files scripts/check-doc-flags.sh
gates=locale-robust,ci-check            ← 不含 doc-flags

$ classify-change.sh --files scripts/check-protocol-docs.sh
gates=locale-robust,ci-check            ← 不含 doc-flags

$ classify-change.sh --files scripts/check-threat-matrix.sh
gates=locale-robust,ci-check            ← 不含 doc-flags
```

即：**改判据自身时，判据不跑**——改完没有任何一次验证（连 `--self-negative` 都不会被触发）。

这是同一缺陷族的第四格：判据挂上了，**触发面**缺一半（ADR-176 补 `proto/*`、
ADR-196 补 `sync-standard.sh`、ADR-197 补 `crates/*/Cargo.toml`）。

**先例**：`capability-matrix` 的触发面本来就含 `scripts/check-capability-matrix.sh`
（`scripts/classify-change.sh:407`），即「判据实现脚本变动 ⇒ 判据必跑」这个形态在本仓已有先例。

## 2. 改法

`scripts/classify-change.sh` 的 `doc-flags` 触发面加三个脚本：

```
*.md | crates/cli/src/args.rs | proto/* | scripts/sync-standard.sh
     | crates/*/Cargo.toml | Cargo.toml
     | scripts/check-doc-flags.sh | scripts/check-protocol-docs.sh | scripts/check-threat-matrix.sh
```

- 新增 self-test 断言 **⑪d**（`scripts/check-doc-flags.sh` ⇒ 含 doc-flags）与
  **⑪e**（`scripts/check-protocol-docs.sh` ⇒ 含 doc-flags）⇒ 自检 **30 → 32 条全过**。
- 不扩大其它触发面：其它 `scripts/*.sh` 仍只挂 `locale-robust`（断言 ⑤ 覆盖）。
- 不进 `GATES_ALL`（轻轨不新增门禁）；`EXPECTED_GATE_COUNT=11` 一字未改。

## 3. 实测

```
$ bash scripts/classify-change.sh --self-test
CLASSIFY SELF-TEST SUMMARY  passed=32 failed=0

$ classify-change.sh --files scripts/check-doc-flags.sh
gates=locale-robust,ci-check,doc-flags
$ classify-change.sh --files scripts/check-protocol-docs.sh
gates=locale-robust,ci-check,doc-flags
$ classify-change.sh --files scripts/check-threat-matrix.sh
gates=locale-robust,ci-check,doc-flags
```

## 4. 边界

- 触发面是**按文件名**列举的：以后新增判据实现脚本（第四个判定体）**仍要手动加进这一行**；
  没有「`scripts/check-*.sh` 一律触发」的通配（那会把 `check-capability-matrix.sh` /
  `check-lane-c.sh` / `check-eval-harness.sh` 等一并拖进 doc-flags，触发面会无谓扩大）。
- 本轮只补 `doc-flags` 一族；其它条件门禁（`i18n` / `check-lane-c` / `capability-matrix`）
  的触发面**未逐条复核**是否含各自判定脚本。
