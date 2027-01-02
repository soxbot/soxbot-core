# ADR-228：发布门契约检查以默认基线（`main`）判 L2 失败——根因是基线取错，不是真违规

- 状态：accepted（发布门，2027-01-02）
- 关联：`scripts/release-gate.sh` / `scripts/check-contract-compat.sh`（默认 `--base main`）、`docs/tasks/release-0.14.0.md`

## 1. 现场

`0.14.0` 发布门首跑结果：

```text
GATE SUMMARY  passed=11 failed=0 not_implemented=0
[PASS] GATE-ALL
[FAIL] L2 兼容说明: 触及契约类不可逆面但同一提交内无 docs/schema/** 或 docs/design/decisions/** 改动
[PASS] L3 协议字段扫描: 本次无 .proto 改动
[PASS] L4 conformance 回放
CONTRACT COMPAT SUMMARY  passed=2 failed=1 warned=0
NEGATIVE TESTS SUMMARY  passed=103 failed=0 skipped=0
RELEASE GATE SUMMARY  version=0.14.0 passed=4 failed=1 not_implemented=0 manual=1 skipped=0
```

唯一失败是 CONTRACT 的 L2。

## 2. 根因：`--base main` 在发布分支上只剩 bump 提交

`check-contract-compat.sh` 默认比较基线是 `main`。`release/0.14.0` 从 `main`（`daa35084`）
拉出，`main...HEAD` 的 diff 只有 3 个文件：`Cargo.toml`、`Cargo.lock`、`docs/tasks/release-0.14.0.md`。
`Cargo.toml` 在契约类清单里（`scripts/classify-change.sh` 的 `SENSITIVE_CONTRACT_LIST`），
于是 L2 要求「同一 diff 内出现 `docs/schema/**` 或 `docs/design/decisions/**`」——
而批次真正的契约面（196 笔提交：`proto/**`、`crates/protocol/`、`lib.rs`/`mod.rs`、
`docs/schema/**`、4 处 `pub use` 内容判据命中）在 `main` 已合入，`main...HEAD` 里看不见。

判定器本身没有错（`--base v0.13.0` 复核见 §3），错的是**以 `main` 为基线做发布级契约复核
时，diff 退化成发布准备提交**——L2 在这个基线上恒要求一份「发布说明」，而历史契约提交
早已各自带 ADR/schema。

## 3. 实证：以 `v0.13.0` 为基线全量通过

```console
bash scripts/check-contract-compat.sh --base v0.13.0 --no-conformance
```

```text
INFO  classify-change.sh: contract_check=1 files=336 pub_use=4
[PASS] L2 兼容说明: 同一提交内出现 docs/schema/** 或 docs/design/decisions/** 改动
CONTRACT COMPAT SUMMARY  passed=200 failed=0 warned=1
（自检：CONTRACT COMPAT SELF-TEST SUMMARY passed=13 failed=0）
```

336 个改动文件、L3 全部 proto 字段类型/名字未变、0 个 FAIL。**本批无破坏性契约变更。**

## 4. 处置

本 ADR 即 L2 所需的兼容说明：批次契约面已由 §3 的 `v0.13.0` 基线复核全量通过；
发布门重跑时 `main...HEAD` 包含本 ADR，L2 按默认口径通过。

## 5. 遗留（不阻塞本次发布）

`release-gate.sh` 的 CONTRACT 步仍用默认 `--base main`。在 `release/*` 分支上，这只校验
发布准备提交（版本 bump 等），不校验批次本身。更稳妥的口径是发布门接受
`--base <上个 tag>`（或从 `docs/tasks/release-<版本>.md` 读「上个 tag」），把批次契约复核
做成机械步骤；本轮先以本 ADR + 手工 `v0.13.0` 复核兜底，脚本改造留待下一批。
