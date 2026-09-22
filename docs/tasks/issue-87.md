# Issue #87 — 全套负例接门禁 + 21 条基线清零

> 立案：GitHub Issue #87（S2 评审已整改，S3 业主拍板：接入点 **C** / TC-G-9 锚源 **A** / 同 Issue 双 **TW**）。
> 前侧基线锚：`main@5d9244c`（评审官独立复跑：passed=172 failed=21 skipped=0）。

## 背景要点（订正后）

- `release-gate.sh:294` **已在跑** `negative-tests.sh`；缺口为**日常/轻轨门禁**。
- 21 = [FAIL] 输出行数（非逻辑用例数）：**族(a) 夹具埋障 ×12**、**族(b) TC-G-9 ×1**（锚 9→10）、**族(c) TC-G-1 ×1（复合：c1 审计表滞后 + c2 分类器未归类 3 行）**、**族(d) TC-AC3-2 ×7 行**（含 2 行空 TARGET_GATE 桩次生失效）。

## TW 拆分（TW-2 依赖 TW-1，禁止并行）

### TW-1 清零（对应 AC-1）

| # | 族 | 任务 | 验收判据 |
| --- | --- | --- | --- |
| T1 | (a) | 12 条夹具修复：路径从 `scripts/standard-map.txt` **机械派生**（含全局侧 `templates/` 同深度双口径）；逐条先判定「改路径 vs 改断言」（TC-17-6 属断言语义，真因 roles.md 落新路径） | 12 行转绿；重埋障任选 2 条必红（非恒真证据） |
| T2 | (b) | TC-G-9 硬编码锚更新为 10（含 mapping）+ 集合白名单同步；**保留独立锚，禁止动态派生** | 新锚对「加第 11 门禁不同步」再破坏必红（AC-4） |
| T3 | (c1) | TC-G-1 审计表回写（表 N/文件数/逐族 F1–F9/§4① 与实测对齐，同提交） | TC-G-1 中审计表侧断言转绿 |
| T4 | (c2) | `gate-judgment-audit.sh --classify` 未归类 3 行处置：分类器补形态或 override 登记（与审计表 §4.1 同步） | `--classify` rc=0、未归类=0 |
| T5 | (d) | TC-AC3-2 注入式重设计：重建可注入面（合成 NI 门禁/空 TARGET_GATE case 匹配缺陷修复），**不删断言** | 7 行全部转绿；注入合成 NI 后 delta 断言必红（非恒真证据） |
| T6 | 汇总 | 全套 `passed=193 failed=0 skipped=0`（AC-1 退出判据） | ✅ 193/0/0 @4321575 |

**实施纪律**：`negative-tests.sh` 有干净树守卫——**先提交再跑全套**；全套 ~6–7 分钟；集合比对一律 `LC_ALL=C`。

### TW-2 接入（对应 AC-2/3；依赖 TW-1 全绿）

| # | 任务 | 验收判据 |
| --- | --- | --- |
| T7 | `classify-change.sh` GATE_ORDER 增 `negative`（仅 `scripts/**` 变更触发） | 对 scripts 变更输出含 negative；对非 scripts 变更不含 ✅（0836c4d：真实未暂存变更演练 A1 scripts/gate.sh → gates=locale-robust,ci-check,negative / A2 README.md → gates=ci-check；`--files` 另证 scripts/negative-tests.sh 含、tools/foo.sh（scripts 外 .sh）不含；审计面零漂移 N=1338） |
| T8 | M6 同步点核对表逐项勾：gate.sh usage（如适用）、release-gate.sh 计划文案、workflow.md、testing-gates.md | 文档与实际调度一致 ✅（5ecd7c7 + bbeae08：① gate.sh usage 增 negative 轻轨注记（不改 GATES_ALL，计数 10）；② release-gate.sh 第 4 步 PLAN 文案与实跑一致→不改；③ workflow.md §2.3/§2.5 增补；④ testing-gates.md §1 表改双轨口径行；⑤ AGENTS.md 无逐门禁清单→不适用） |
| T9 | lessons.md 登记 4 条实证教训（heredoc 引号 / 私有 import 不被 glob 继承 / AC-Y-8 字段口径 / `sort` collation 折叠）→ `sync-standard.sh` → `gate.sh standard` PASS | sync 15/15、drift rc=0 ✅（bbeae08：lessons.md §10 四条均含本机实证（sort 折叠 Z9 例 en_US.UTF-8 ⇒ 1 行 vs C ⇒ 2 行）；sync 首轮 3/15 更新、复跑「无变更，共 15 个文件」；`gate.sh standard` PASS；`check-standard-drift.sh` rc=0；仓内零副本改动） |
| T10 | 全量门禁补跑演练 + `gate.sh all` 10/0/0 维持 | 不新增判据、计数不变 ✅（`gate.sh all` → `GATE SUMMARY passed=10 failed=0 not_implemented=0`；negative-tests 全套 `passed=193 failed=0 skipped=0` @bbeae08，终认证见验收记录） |

## 验收记录（S6 test-acceptor）

> 完整报告：`docs/tasks/issue-87-acceptance.md`（12 维评级表 + 扣分台账 + 证据清单；全部结论 = 2026-09-24 验收官独立复跑）。

- [x] TW-1：全套独立复跑 `passed=193 failed=0 skipped=0`（默认 locale 与 LC_ALL=C 双侧，判定行 diff 为空）；四族 21 条逐条转绿、断言零弱化（4321575 delta 断言属加强）；非恒真②锚扰动**独立重演**（fake-gate ⇒ NI 拦截 rc=2 + TC-G-9 三重失配）
- [x] TW-2：AC-2 双向演练（--files 四向 + --base HEAD 未暂存双向）+ `gate.sh all` 10/0/0 + gate.sh 逻辑零改动；AC-3 release-gate 零改动作实一致；AC-4 锚安全；standard/drift/sync/审计面 N=1338 全复跑绿
- [x] 评级：**B（89/100）**——4 项非阻塞 finding（F-1 遗留 worktree probe87 / F-2 台账演练口径 / F-3 lessons 声明过宽 / F-4 基线复现耦合全局标准态），详见报告 §5；**允许进入 PR 阶段**
- 基线锚口径：main@5d9244c 复现 22≠21 已归因为环境耦合（全局标准目录已同步至分支态 ⇒ TC-X-7/8 假红 + 族(d) 1 行翻绿；四族等价集不变，非本分支回归）

## 状态

- [x] S2 评审（81f0f0c3，2B/6M/5m/2nit 已整改）
- [x] S3 业主过审（同意默认：C/A/A）
- [x] S4 建分支 `chore/87-negative-gate`
- [x] S5 TW-1 实现（T1–T6 全绿：5595ea8/389dde3/b568b42/3a0f22d/4321575）
- [x] S5 TW-2 实现（T7–T10 全绿：0836c4d/5ecd7c7/bbeae08 + 收口台账提交）
- [x] S6 验收（B 89/100，`docs/tasks/issue-87-acceptance.md`；双 locale 全量 193/0/0）
- [ ] S7 PR 评审
- [ ] S8 合并 + 关 Issue
