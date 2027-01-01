# ADR-201：把「R3 必跑」的自检真正接进自动路径

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-198/199/200（触发面一族）、`testing-gates.md` §9.3（负例纪律）

## 1. 问题：注释写着「必跑」，但没有任何自动路径调它

逐条实测（`grep -rn 'self-test\|self-negative' scripts/` 对照调用方）：

| 判据脚本 | 注释怎么写 | 谁在调它的自检 |
| --- | --- | --- |
| `check-i18n-hardcoded.py` | `--self-test`（反假守卫，**R3 必跑**） | **无人** |
| `check-ac-tc-mapping.sh` | 负例自检 `--self-negative` | **无人** |
| `check-capability-matrix.sh` | `--self-negative`（负例自检，**R3 必跑**） | **无人** |
| `check-lane-c.sh` | `--self-negative`（负例自检，**R3 必跑**） | **无人** |
| `check-doc-flags.sh` | `--self-negative`（负例自检，**R3 必跑**） | **无人** |
| `check-locale-robust.sh` | 负例自测 | ✓ 默认跑（`RUN_NEGCASE=1`） |

`gate.sh` 的 `run_i18n` / `run_mapping` 只跑判定（`python3 …` / `bash …`），
`grep -n 'self-test\|self-negative' scripts/gate.sh` 零命中；`negative-tests.sh`、
`test-machine-loop.sh`、`release-gate.sh` 也都不调。

**后果**：`testing-gates.md` §9.3 的「非恒真控制」在纸面上成立（脚本里有自检），
实际上**没有一次被自动执行** ⇒ 判据可以退化成恒真（例如 `run_check` 恒返回 0）
而整个门禁链一路绿。这正是前几批自查在文档侧反复抓到的那类「承诺在、执行不在」。

## 2. 改法

**判定通过后补跑自检**（判定失败就没必要再跑自检）：

| 位置 | 加的内容 |
| --- | --- |
| `gate.sh::run_mapping` | `bash check-ac-tc-mapping.sh --self-negative`（2.5s） |
| `gate.sh::run_i18n` | `python3 check-i18n-hardcoded.py --self-test`（30s） |
| `check-capability-matrix.sh` 尾部 | `self_negative`（0.2s） |
| `check-lane-c.sh` 尾部 | `bash $0 --self-negative`（35ms） |
| `check-doc-flags.sh` 尾部 | `bash $0 --self-negative`（~5s） |

**时间成本控制（业主对时间敏感）**：统一开关 **`GATE_SELF_TEST`**（默认 `1`）。
- `gate.sh all`（专用测试机 / 发布门）恒跑自检；
- 轻轨可 `GATE_SELF_TEST=0` 跳过（例如 i18n 那 30s）。
- 实测：`GATE_SELF_TEST=0` 时三个脚本自检行数 = 0；默认（未设）= 全跑。

**为什么不改成「每次必跑」**：`i18n --self-test` 单次 ~30s（主判定本身也 ~30s），
业主 2026-12 裁定「开发期不要浪费在等测试上」。开关把选择权留给调用方，
默认值仍保证「跑判定 ⇒ 顺带验证判据自身没退化」。

## 3. 实测

```
$ bash scripts/gate.sh mapping
mapping: 负例自检 ✓（假 AC 行正确拦截）
[PASS] mapping

$ bash scripts/check-capability-matrix.sh
capability-matrix: checked=11 violations=0 → PASS
capability-matrix: 负例自检通过（注入违规被检出）

$ bash scripts/check-lane-c.sh
[PASS] check-lane-c: self-negative：断言对缺接线的树可检出（反恒真成立）

$ bash scripts/check-doc-flags.sh
doc-flags 负例自检通过（…11 类注入均被检出…）

$ GATE_SELF_TEST=0 bash scripts/check-capability-matrix.sh    # 跳过自检
capability-matrix: checked=11 violations=0 → PASS             # 无自检行
```

**非恒真验证**：把 `check-capability-matrix.sh::run_check` 改成 `return 0`（判据恒真）
⇒ 自检立刻 `负例自检失效（注入违规却 PASS）→ FAIL`，**rc=1**；恢复后 rc=0。

## 4. 边界

- 自检是「判据自身没退化」的证据，**不是**「判据覆盖了所有情形」的证据。
- `GATE_SELF_TEST=0` 是逃生口：关掉它时门禁仍绿，但**判据退化成恒真也不会被发现**
  ——调用方要自己知道这个代价。
- `check-locale-robust.sh` 的负例默认跑（既有形态），本轮未动。
- ~~`check-contract-compat.sh --self-test`、`classify-change.sh --self-test`、
  `test-scoped.sh --self-test` 仍由调用方显式调用~~ → **已接**：`test-scoped.sh` 在
  ADR-200、`classify-change.sh` 与 `check-contract-compat.sh` 在 ADR-203（均为
  「改动含自身脚本时先跑自检」形态）；`release-gate.sh --self-test` 在 ADR-204。
