# Issue #89 — #87 评审遗留小项清尾

> 状态：S5 实现完成（T1=5de41aa / T2=7950fb0 / T3=4471c64；树净）（S2 整改 8/8 + S3 依「继续」指示留痕，见 Issue 正文 §8 / comment）
> 范围：三项零行为变更（lessons §10.4 收窄 7 处口径 / classify self-test 第五例 / AGENTS.md §7 半句注记）+ 验收台账 F-3 误数订正（R5 同步）

## 任务表

| Task | 内容 | 判据 | 状态 |
|------|------|------|------|
| T1 | lessons.md §10.4 收窄：7 处命令位裸 sort 逐行列出 + 检索管道（仅命令位，剔除 :1742 注释/:4110 模式串）；**同提交订正 issue-87-acceptance.md F-3「6 处」→「7 处」**；sync-standard + gate standard | 文案与代码事实逐字相符；drift rc=0 | ✅ |
| T2 | classify-change.sh self-test 第五例 `scripts/foo.sh` ⇒ 三元组 `contract_check=0 / files=1 / gates=locale-robust,ci-check,negative`；三处「四例」自述（:82 usage / :289 注释 / :307 INFO）改「五例」 | `--self-test` passed=5 failed=0；无「四例」残留 | ✅ |
| T3 | AGENTS.md §7 迭代 checklist 增半句：触发 negative 须「改 → 提交 → 复跑」（干净树守卫 exit 2，fail-closed 方向）；措辞对齐 workflow.md §2.3 | grep 命中 1 处；diff 仅半句 | ✅ |
| T4 | 回归：negative 193/0/0、gate all 10/0/0、drift rc=0、check-contract-compat rc=0、审计面 N=1338 零漂移；fastlane 记账；收口 | 全绿 | ✅ |

## AC 映射

AC-1→T1（TC-1 逐字相符）；AC-2→T2（TC-2 passed=5）；AC-3→T3（TC-3 grep+diff）；AC-4→T4（TC-4 全绿 + contract-compat）。

## 审计面预估

assert_case 行**预期零新增命中**（F1–F9 正则不匹配，S2 已实测）⇒ N 维持 1338；若实施文案偏离导致命中 ⇒ 同提交回写审计表。

## 验收记录

### S5 自证（2026-09-24，主会话）
- T1：sync 1/15 → gate standard PASS → drift rc=0；文案与实测逐字相符（9 行 grep − 2 伪命中 = 7 命令位）。
- T2：`--self-test` **passed=5 failed=0**；「四例」残留 0；审计面 N=1338 零漂移（三口径全等，与 S2 预估一致）。
- T3：grep「改 → 提交 → 复跑」命中 1；diff 仅 1 行插入。
- T4：contract-compat rc=0；gate all 10/0/0；negative **193/0/0**（树净）。
- 附记：lens 报 SC2221/2222 @classify-change.sh:122（`crates/protocol/*` 先到先得致 `crates/protocol/tests/conformance/*` 永不匹配）——df987c58（#85 T13）引入，非本笔、行为无害，登记不修（零行为变更承诺）。fastlane 行随 S8 合并后回填（沿 #87 惯例）。

