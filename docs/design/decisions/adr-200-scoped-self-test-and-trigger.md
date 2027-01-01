# ADR-200：`scoped` 判据补自检 + 触发面补自身实现脚本

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-198（doc-flags 族第一格）、ADR-199（第二~五格）、ADR-124（`scoped` 门禁本体）

## 1. 问题

`scoped` 是轻轨**默认**门禁（`crates/* | proto/* | tests/* | Cargo.toml | Cargo.lock`），
它的实现脚本 `scripts/test-scoped.sh` 有两个缺口：

1. **没有自检**（同族脚本都有：`classify-change.sh --self-test`、
   `check-doc-flags.sh --self-negative`、`check-i18n-hardcoded.py --self-test`、
   `check-capability-matrix.sh --self-negative`、`check-lane-c.sh --self-negative`）。
   `test-scoped.sh` 只有 `--dry-run`（人工用），**没有任何可重复跑的判据**——
   映射规则写错（例如 `--lib` 收窄失效退化成整包）不会有任何东西报出来。
2. **改它时 `scoped` 不触发**（同 ADR-198/199 族）：
   ```
   $ classify --files scripts/test-scoped.sh
   gates=locale-robust,ci-check          ← 不含 scoped
   ```
   而且即便挂上触发面，`scoped` 会走「无 Rust 测试面 ⇒ 无需跑」直接 rc=0，
   **自检仍不会跑**。

## 2. 改法

1. **`scripts/test-scoped.sh` 新增 `--self-test`**（8 条断言，秒级、不跑 cargo）：
   做法是用 `--dry-run` **重入本脚本**，断言映射结果。正反成对：

   | # | 改动文件 | 断言（dry-run 输出含） |
   | --- | --- | --- |
   | ① | `crates/core/src/project/notify.rs` | `cargo test -p soxbot-core project::notify` |
   | ② | `crates/core/src/lib.rs` | `cargo test -p soxbot-core --lib` |
   | ③ | `crates/cli/src/main.rs` | `cargo test -p soxbot-cli --bin soxbot` |
   | ④ | `crates/core/tests/issue229_negative.rs` | `cargo test -p soxbot-core --test issue229_negative` |
   | ⑤ | `crates/protocol/tests/conformance/main.rs` | `cargo test -p soxbot-protocol --test conformance` |
   | ⑥ | `Cargo.toml`（反向） | `DRY-RUN: cargo test --workspace`（不静默收窄） |
   | ⑦ | `docs/README.md`（反向） | `无需跑`（不误跑测试） |
   | ⑧ | `tests/conformance/c-1-*.rs`（反向） | `cargo test -p soxbot-protocol（整包`（非独立 target ⇒ 整包） |

2. **`scoped` 自己会跑自检**：当改动文件含 `scripts/test-scoped.sh` 时，
   在「无 Rust 测试面」早退**之前**先 `bash "$0" --self-test`（`--dry-run` 时打印
   `DRY-RUN: bash scripts/test-scoped.sh --self-test`）。

3. **`classify-change.sh` 触发面**：`scoped` 的路径分支加 `scripts/test-scoped.sh`
   + self-test 断言 **⑪i**（自检 **35 → 36 条全过**）。

## 3. 实测

```
$ bash scripts/test-scoped.sh --self-test
test-scoped self-test: passed=8 failed=0

$ classify --files scripts/test-scoped.sh
gates=scoped,locale-robust,ci-check

$ bash scripts/test-scoped.sh --files scripts/test-scoped.sh
… test-scoped self-test: passed=8 failed=0
test-scoped: 本次改动无 Rust 测试面（无 crates/**/src 或 crates/**/tests）⇒ 无需跑

$ classify --files scripts/foo.sh          # 不误伤
gates=locale-robust,ci-check
```

**非恒真验证**：把 `--lib` 收窄临时改成空串（退化成整包）⇒ 自检立刻
`passed=7 failed=1`（② 报出）；恢复后 `passed=8 failed=0`。

## 4. 边界

- 自检断言的是**映射输出**（dry-run 文本），不是「真跑了正确的测试」；
  cargo 侧的真伪仍由 `scoped` 本身（真跑）与测试机全量承担。
- 断言用子串匹配（`case … in *"$3"*`），若 `--dry-run` 输出措辞改动需同步改断言
  ——但措辞改动本身会让 ②~⑧ 变红，属可见的（不是静默）。
- 触发面仍是按文件名列举：以后新增判据实现脚本仍需手动加进对应那一行（同 ADR-198/199）。
