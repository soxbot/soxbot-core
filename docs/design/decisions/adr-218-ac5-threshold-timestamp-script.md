# ADR-218：AC-5 时间戳判据脚本（三处引用、零处存在）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：`evals/thresholds.json` · `docs/design/eval-harness-design.md` §5 · `evals/src/main.rs:110`

## 1. 背景

**三处文字都指向同一个脚本，而那个脚本不存在**：

| 位置 | 原话 |
| --- | --- |
| `evals/thresholds.json` 的 `notes` | 「修改本文件 = 阈值变更 ⇒ 数据文件必须重新采集（**`check-eval-thresholds.sh` 机械断言** `registered_at` 早于数据 mtime）」 |
| `docs/design/eval-harness-design.md` §5 | 「AC-5 判据：`registered_at` 时间戳 **早于** 任何数据文件 mtime；**脚本机械断言**」 |
| `evals/src/main.rs:110` | 「AC-5：…（**脚本面另有机械断言**；此处双保险）」 |

实测 `ls scripts/check-eval*` ⇒ 只有 `check-eval-harness.sh`，**`check-eval-thresholds.sh` 不存在**；
`grep -rn 'check-eval-thresholds'` 只命中上面那两处文字（第三处写的是「脚本面」没点名）。

而且 `check-eval-harness.sh` 里的「AC-5 时间戳序」只在**自造夹具**（`$TMP/thresholds.json` +
`$TMP/input.json`）上验过 —— 真实 `evals/thresholds.json` 与真实数据的时间戳序**没有任何机械断言**。
`evals/src/main.rs` 的 fail-closed 在 `grade` 里（是运行时判据，不是门禁面）。

## 2. 决策

补上 `scripts/check-eval-thresholds.sh`，并把它接进 `check-eval-harness.sh`（让引用链闭合）。

**判据（fail-closed）**：
- ① `evals/thresholds.json` 存在且 `registered_at` 可解析（ISO8601，python3 `fromisoformat`）；
- ② 对每个数据文件（`evals/batch-run/**/input.json`），其 **mtime 必须晚于** `registered_at`；
  违反 ⇒ 该数据是用旧阈值判的 ⇒ 必须重新采数；
- ③ **找不到数据文件 ⇒ exit 2**（fail-closed，防「扫到 0 个所以看起来通过」）。

**`--self-test`（反假，双向）**：造一好一坏两个临时数据文件，断言好数据不被误判、坏数据被检出。

**接线**：`check-eval-harness.sh` 末尾加第 3 项（`if ! sh "$ROOT/scripts/check-eval-thresholds.sh"`）。

## 3. 验证（实测）

| 项 | 结果 |
| --- | --- |
| 真实面 | `bash scripts/check-eval-thresholds.sh` ⇒ `数据文件 7 个，时间戳违规 0 个` + `[PASS]` |
| 反假自测 | `--self-test` ⇒ `SELF-TEST passed=2 failed=0`（坏数据被检出 ⇒ 非恒真） |
| 整链 | `sh scripts/check-eval-harness.sh` ⇒ AC-1 冒烟 PASS + AC-4 负例 PASS + **AC-5 真实面 PASS** |
| 文档纠偏 | 设计定稿 T3 的产出名（`scripts/check-eval-thresholds.sh`）**从此真实存在**；T1 的 `crates/core/src/eval/` 改为 `crates/core/src/eval.rs`（**单文件**，非目录）；补 T0–T4 均已落地的状态行 |

## 4. 边界（如实）

- 判据只比 **mtime vs `registered_at`**，不校验「连续两批不达标才算失败」（那属 `batch` 的判定口径，
  在 `evals/src/batch.rs`，不在本脚本）。
- 不校验 `thresholds` 的**数值**是否与设计定稿 §3d 一致（数值是业主可推翻的默认值）。
- 依赖 python3（与 `check-doc-flags.sh` 同口径）——无 python3 ⇒ `reg_at` 返非 0 ⇒ fail-closed。
- 本脚本**仍未接进任何门禁**（`check-eval-harness.sh` 同样没有门禁调用点，这是既有状态：
  它的注释写着「不进提交门禁防烧费/flaky」）。故 AC-5 的机械断言仍是**手工入口**。
