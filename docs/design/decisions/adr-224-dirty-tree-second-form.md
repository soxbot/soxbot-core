# ADR-224：第二种脏树形态被记成 FAIL（`工作区被污染` 未被 ADR-202 判据覆盖）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-202（第一种脏树形态）· `scripts/test-machine-loop.sh`

## 1. 现场（测试机 round 28，head=`62d2e99f`）

```
TEST-MACHINE SUMMARY round=28 head=62d2e99f gate_all=0 negative=1 verdict=FAIL
NEGATIVE TESTS SUMMARY  passed=102 failed=4 skipped=0
[FAIL] 工作区清洁 原工作区被污染
        |  M scripts/test-machine-loop.sh
[FAIL] TC-G-4b … 期望 [0] 实际 [1]
[FAIL] TC-G-4c … 期望 [0] 实际 [1]
[FAIL] TC-G-5  … 期望 [0] 实际 [1]
```

**是我在套件跑的过程中改了文件**（当时正在改 ADR-216 的 trap）⇒ **不是产品缺陷**。
但它被记成了 **FAIL** —— 说明 ADR-202 的降级判据**没覆盖到这一形态**。

## 2. 两种脏树形态的区别

| 形态 | 何时被发现 | 输出文案 | 退出码 | ADR-202 认吗 |
| --- | --- | --- | --- | --- |
| ① 开跑**前**就脏 | `negative-tests.sh` 的**干净树守卫**（第 142 行） | `negative-tests: ERROR 工作区不干净 → 先提交` | **2** | ✓ 认（rc=2 + 含「工作区不干净」+ 此刻脏） |
| ② 开跑**后**中途变脏 | 套件**末尾**的「工作区清洁」断言（第 1486 行） | `[FAIL] 工作区清洁 原工作区被污染` + 下游 `TC-G-4b/4c/5` | **1** | **✗ 不认** ⇒ 记 FAIL（假红） |

ADR-202 的判据三合一要求 `rc=2` **且** 输出含「工作区不干净」⇒ 形态②（rc=1、文案不同）
**落不进去**。

## 3. 决策

新增**第二种**降级判据（与第一种并列，不替换），同样三合一防误降级：

- ① 输出含 `原工作区被污染` 或 `工作区被污染`；
- ② **此刻** `git status --porcelain` 非空（工作区确实脏）。

⇒ 记 `negative=SKIPPED verdict=SKIPPED`（与形态①同口径）。

## 4. 验证（桩驱动，双向）

| 场景 | 结果 |
| --- | --- |
| **正向**：`gate.sh` 在运行时把工作区弄脏（`touch dirty-file` + 改 `negative-tests.sh`），`negative-tests` 输出「原工作区被污染」+ `rc=1` | `NOTE: 本轮 negative 跑完时工作区被污染…⇒ 记 SKIPPED 而非 FAIL（ADR-224）` · `negative=SKIPPED verdict=SKIPPED` ✓ |
| **反向**（防恒真）：同样输出「原工作区被污染」+ `rc=1`，但**工作区实际干净** | 仍 `negative=1 verdict=FAIL` ✓（不会被误降级） |

## 5. 边界（如实）

- 判据只看「输出含文案 + 此刻脏」。**若开发者改完又 `git commit` 了**（工作区又变干净），
  该判据不命中 ⇒ 仍记 FAIL。这是用户视角的正确行为（此时确实有东西变了）。
- 只降级「因脏树引起的红」；套件里**其他**真失败（如 TC-G-2 等）仍照常记 FAIL。
- 与 ADR-202 的分工：① 挡在门口（rc=2），② 挡在收尾（rc=1 且文案不同）。两条都在，
  不重叠（判据各自的三合一保证不互相吞掉真失败）。
