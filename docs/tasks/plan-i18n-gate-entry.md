# Plan — i18n 门禁标准入口（`plan-i18n-gate-entry`）

> 产出自 `socratic-plan` 访谈确认稿（业主明示确认后才算定稿）；下游拆解走 `to-backlog`。

- 状态：done（2026-12-16 记录回写；S1 由 `7f2f251` 实现、S2 双文档登记完成，详见 backlog-i18n-gate-entry.md）
- 确认日期：2025-12-03（R1 四项决策全 A）

## Plan summary

- Goal: 为 `i18n` 门禁建立与 `negative` 同构的标准执行入口——`gate.sh` 增加 `i18n` 子命令（probe + run），并完成双文档登记，消除「classify 触发、执行者各自挖注释拼命令」的不一致。
- Constraints:
  - 不进 `GATES_ALL`、`EXPECTED_GATE_COUNT` 维持 10（classify-change.sh 注释 + #169 T2 留痕决策：沿用 negative 先例）；
  - R3 反假守卫：`--self-test` 必须随判定一并跑（D2）；
  - 脚本改动仅限 `scripts/gate.sh`，不改 classify-change.sh 的触发面。
- Acceptance criteria:
  1. `bash scripts/gate.sh i18n` = 判定扫描 + `--self-test`，两者全绿 exit 0，任一红 exit 非 0；
  2. `gate.sh all` 行为与计数不变（仍 10 项，i18n 不出现在输出）；
  3. testing-gates.md 门禁总表 + workflow.md §2.3 条件触发段：i18n 与 negative 并列登记（触发条件、命令、不进 GATES_ALL 的理由）；
  4. fastlane 记账一行。
- Out of scope: i18n 棘轮扫描本身的行为（`check-i18n-hardcoded.py` 不改）；GATES_ALL 结构调整；negative 门禁改造。
- Decisions taken: D1=gate.sh 加子命令不进 GATES_ALL（镜像 negative 模式，忠实 #169 T2）/ D2=判定+self-test 合并跑（R3 反假守卫）/ D3=双文档登记与 negative 口径对齐 / D4=完整全链演练（访谈→plan→backlog→轻轨）
- Open items: 无（四问全部拍板）
- Slices: S1 gate.sh i18n 子命令 / S2 双文档登记

## 访谈记录

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| R0 | 演练对象 | A（i18n 门禁入口缺口） |
| R1 | D1 / D2 / D3 / D4 | A / A / A / A |

## 事实侦查（R1 前自查）

- `gate.sh`：无 `i18n` 子命令 / probe / run 函数；未知子命令 exit 2（fail-closed，先前「fail-open」误判已纠正）；
- `GATES_ALL` 10 项不含 i18n；`negative` 同样不进、但有 `scripts/negative-tests.sh` 专门入口 + workflow.md §2.3 登记——i18n 缺的正是这两件；
- 判定命令 `python3 scripts/check-i18n-hardcoded.py` 仅存于 classify-change.sh:67 注释；workflow.md / testing-gates.md 零登记；
- R3 `--self-test` 仅 #169 T2 当天跑过，fastlane 后续均只记「0==基线」。
