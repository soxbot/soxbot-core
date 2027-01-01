# ADR-204：`release-gate.sh --self-test` 接进自动路径（ADR-203 §4 的最后一格）

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-201（5 个判据脚本自检接线）、ADR-203（`classify-change` / `check-contract-compat` 的自检）

## 1. 问题

ADR-203 §4 记了一条边界：

> `release-gate.sh --self-test` 是**发布门自己的**三态判定矩阵自检（不是判据脚本的），
> 由发布流程显式调用，本轮不动。

本轮核实：**它也没有任何自动调用点**（`grep -rn 'release-gate.sh.*--self-test' scripts/*.sh`
除自身外零命中）。实测：**16 ms / 5 条断言**：

```
[PASS] 判定矩阵 failed=0 not_implemented=0 strict=0 ⇒ rc=0 verdict=pass
[PASS] 判定矩阵 failed=0 not_implemented=3 strict=0 ⇒ rc=0 verdict=pass
[PASS] 判定矩阵 failed=0 not_implemented=3 strict=1 ⇒ rc=1 verdict=blocked:strict-notimplemented=3
[PASS] 判定矩阵 failed=2 not_implemented=0 strict=0 ⇒ rc=1 verdict=blocked:failed=2
[PASS] 判定矩阵 failed=0 not_implemented=0 strict=1 ⇒ rc=0 verdict=pass
RELEASE GATE SELF-TEST SUMMARY  passed=5 failed=0
```

即：**改三态判定矩阵（`verdict` 规则）而跑发布门时，判定矩阵自己是否退化没人验证**
—— 与 ADR-201/203 同族。

## 2. 改法

`scripts/release-gate.sh`：在 `print_plan` **之后**、`1 PREFLIGHT` **之前**跑自检：

```sh
if [ "${GATE_SELF_TEST:-1}" = "1" ]; then
  if ! bash "${ROOT_DIR}/scripts/release-gate.sh" --self-test >&2; then
    printf 'ERROR: release-gate.sh 自检失败（判定矩阵退化）→ fail-closed\n' >&2
    exit 1
  fi
fi
```

**位置的两条理由**：
- 放在 `--dry-run` 分支**之后**：dry-run 声明「未执行任何门禁」（不构成发布证据），
  不该有副作用；
- 放在 PREFLIGHT **之前**：自检是纯内存判定矩阵（16ms），先跑可让「判定矩阵退化」
  在几小时的发布门流程**开始前**就失败，而不是跑到最后才暴露。

统一开关 `GATE_SELF_TEST`（默认 1，`=0` 可关），与 ADR-201/203 同一约定。

## 3. 实测

```
$ bash scripts/release-gate.sh --dry-run
… PLAN 5 MANUAL …  RELEASE GATE SUMMARY …（无自检输出）      ← dry-run 不跑

$ bash scripts/release-gate.sh --version 0.13.0 --skip-negative --allow-dirty
… PLAN 5 MANUAL …
INFO  self-test：三态判定矩阵（默认不阻塞 not_implemented；--strict 阻塞）
[PASS] 判定矩阵 … ×5
RELEASE GATE SELF-TEST SUMMARY  passed=5 failed=0              ← 正常路径先跑自检
```

## 4. 边界

- 与 ADR-203 的「自身改动时跑」不同：这里用「**每次跑发布门时**跑」——因为自检只要 16ms
  且发布门本身就是低频重操作（数小时），多 16ms 可忽略；而且发布门的判定矩阵**没有**
  「改动列表」概念（不按 diff 选门禁）。
- 自检只证明「三态判定矩阵 5 条断言仍成立」，**不证明**发布门跑的那 11 项门禁没退化
  （那是 `gate.sh all` 的职责）。
- `release-gate.sh` 仍**不在**轻轨触发面（它是发布门专用，`classify` 不选它）——
  本轮只让它自检，不改它的触发方式。
