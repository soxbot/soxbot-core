# ADR-202：测试机循环把「脏树被拒」与「negative 真失败」区分开

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-150（测试机循环两个缺陷）、ADR-124（收敛测试）

## 1. 问题（round 6 实测暴露）

测试机第 6 轮摘要：

```
TEST-MACHINE SUMMARY round=6 head=20c82875 gate_all=0 negative=2 verdict=FAIL
```

`gate_all=0`（11/11 PASS），`negative=2`。日志原文：

```
negative-tests: ERROR 工作区不干净 → 先提交（worktree 从 HEAD 建立，未提交改动不会进入）
 M scripts/gate.sh
--- negative-tests rc=2 ---
```

**根因**：`test-machine-loop.sh` 在**轮次开始时**检查一次工作区（脏 ⇒ SKIPPED），
但 `gate.sh all` 要跑几十分钟；期间开发者一改文件，`negative-tests.sh` 的干净树守卫
就返回 **rc=2**，而循环把任何非 0 都记成 `FAIL`。

⇒ **不是产品缺陷**（`negative` 根本没跑），但摘要写 `verdict=FAIL` 会让下一轮读日志的人
误以为测试失败 —— 这正是 `gate_all` / `negative` 三态语义（0 / 非 0 / SKIPPED）要避免的混淆。

## 2. 改法

`scripts/test-machine-loop.sh`：`negative-tests.sh` 返回 **rc=2** 且**此刻**工作区脏
⇒ 记 `SKIPPED`（不是 FAIL），日志写明原因：

```sh
if [ "${rc_neg}" -eq 2 ] \
  && grep -q '工作区不干净' "${neg_out}" \
  && [ "$(git status --porcelain …)" != "0" ]; then
  printf 'NOTE: 本轮 negative 因工作区变脏被拒（rc=2 + 干净树守卫）⇒ 记 SKIPPED 而非 FAIL（ADR-202）\n'
  printf 'TEST-MACHINE SUMMARY round=%s head=%s gate_all=%s negative=SKIPPED verdict=SKIPPED\n' …
  return 0
fi
```

**三合一判据**（缺一不可）：① `rc_neg = 2`　② 输出含「工作区不干净」　③ 此刻工作区确实脏。
（第一版只看 ①③，复核时 `grep -n 'exit 2' scripts/negative-tests.sh` 发现**共 9 处**
`exit 2`（mktemp / worktree add / profraw 清理 / standard-map 等）⇒ 只凭 rc=2 会把
「worktree 创建失败」也降级成 SKIPPED，故收紧为三合一。）

**不改**「轮次开始时的脏树守卫」（那是对的）；也不把 rc=2 无条件降级 ——
**只有在工作区此刻确实脏时**才记 SKIPPED。

## 3. 实测（桩脚本驱动，四例双向）

| 场景 | 结果 |
| --- | --- |
| 轮次开始即脏 | `SKIPPED: 工作区有 N 项未提交改动` · `verdict=SKIPPED` |
| 开始干净 → `gate.sh` 弄脏工作区 → `negative` rc=2 + 「工作区不干净」 | `NOTE: …因工作区变脏被拒…` · **`negative=SKIPPED verdict=SKIPPED`** |
| 工作区**干净** + `negative` rc=2（其他前置失败，输出无「工作区不干净」） | `negative=2 verdict=FAIL`（**不降级**） |
| 工作区**脏** + `negative` rc=2 但输出是「无法创建临时 git worktree」 | `negative=2 verdict=FAIL`（**不降级**：② 不满足） |
| 工作区干净 + `negative` rc=1（真失败） | `verdict=FAIL` |

（桩仓库：`git init` + `.gitignore` 含 `target/` + 桩 `gate.sh` / `negative-tests.sh`。）

## 4. 边界

- 判据是三合一（rc=2 + 输出含「工作区不干净」+ 此刻脏），但仍依赖**日志文案**：
  若将来 `negative-tests.sh` 改掉「工作区不干净」这句话，降级会静默失效
  （届时表现为 FAIL 而非 SKIPPED——**是可见的**，不是静默假绿）。
- 这只修**摘要语义**，不改变「测试机跑一轮要几十分钟、期间别改仓库」这个事实：
  真正避免的办法是让测试机跑在自己的 clone 上（当前不是——它与开发共用同一工作树）。
