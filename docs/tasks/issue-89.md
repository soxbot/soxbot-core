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

### S6 验收报告（2026-09-24，test-acceptor 独立复跑）

- 评审模型：test-acceptor（独立验收，非实现者）
- 评审对象：Issue #89 @ 8a36ed0..f9e1dd4（5 笔，树净，分支 chore/89-review-leftovers）
- 结论：**干净**（0 blocker / 0 major / 2 minor）；4/4 AC 以独立复跑证据通过；零行为变更确认
- 产出文件：/tmp/issue-89-accept.md（进度留痕）；本节为台账正式记录
- 评级：**A（96/100）**——台账参考分（轻轨 A 轨不做正式评级，testing-gates §4；沿 #87 记参考分惯例）

#### 门禁执行结果

| 门禁 | 命令 | 结果 | 证据 |
|------|------|------|------|
| 全量负例回放（双 locale） | `bash scripts/negative-tests.sh` / `LC_ALL=C bash scripts/negative-tests.sh` | PASS | 两轮均 **193/0/0 rc=0**；判定行 `^\[(PASS\|FAIL)\]` 逐行 diff 为空（193=193）——较台账只记计数更强（testing-gates §8 口径） |
| 全量汇总 | `bash scripts/gate.sh all` | PASS | `GATE SUMMARY passed=10 failed=0 not_implemented=0`，rc=0 |
| 标准漂移 | `bash scripts/check-standard-drift.sh` | PASS | `标准漂移检查: OK（15 个文件与真源一致）`，rc=0 |
| 契约兼容 | `bash scripts/check-contract-compat.sh` | PASS | `passed=2 failed=0 warned=0`，rc=0（L1 治理面 / L4 conformance） |
| 审计面三口径 | `bash scripts/gate-judgment-audit.sh` | PASS | rc=0；①定稿面=1338 ②并集 N=1338 ③逐文件合计=1338 全等；超集自证旧∖新=0（PASS）——**零漂移，与 S2 预估（assert_case 零新增命中）一致** |
| 分类自检 | `bash scripts/classify-change.sh --self-test` | PASS | `passed=5 failed=0`，rc=0；第五例三元组 `contract_check=0 / files=1 / gates=locale-robust,ci-check,negative` 实测输出相符 |

#### AC 验证

| AC | 结果 | 证据 |
|----|------|------|
| AC-1 | ✅ 通过 | 独立自跑 `grep -n "sort" scripts/negative-tests.sh \| grep -v "LC_ALL=C sort"` ⇒ **9 行**；命令位 7 处 :180/:183（ni_set/passed_set 去重，函数名已对照 :178/:181 定义）/:939/:941（sort -z 快照）/:983/:1167（备份目录选择）/:1426（snap17）与 lessons.md §10.4 新文案**逐字相符**；伪命中 :1742 注释 / :4110 sed 模式串剔除口径一致；issue-87-acceptance.md :117 与 :142（F-3）两处【#89 订正】均落地（5de41aa 同提交，R5） |
| AC-2 | ✅ 通过 | `--self-test` ⇒ passed=5 failed=0；`grep -c "四例"` ⇒ 0（usage/注释/INFO 三处自述已改「五例」，7950fb0 diff 逐行核对，仅 +1 assert_case +3 处文案，无逻辑改动） |
| AC-3 | ✅ 通过 | `grep -n "改 → 提交 → 复跑" AGENTS.md` ⇒ 命中 1 处（:109）；`git show 4471c64` ⇒ **仅 1 行插入**（AGENTS.md §7）；措辞与 workflow.md §2.3（:55「次序：改 → 提交 → 复跑」）一致，fail-closed 方向未反转 |
| AC-4 | ✅ 通过 | 上表 6 项全绿：negative 193/0/0（双 locale 判定行 diff 空）、gate all 10/0/0、drift rc=0、contract-compat rc=0、审计面 N=1338 三口径零漂移 |

#### 品质维度评估（D1–D12）

| 维度 | 结论 | 问题 | 建议 |
|------|------|------|------|
| D1 功能设计 | 达标 | — | 三项文案/自检面均满足隐含语义（收窄不弱化、自检不加宽、注记不反转语义） |
| D2 代码规范 | 达标 | SC2221/2222 @classify-change.sh:122 为 #85 遗留（非本批，已登记） | 零行为变更承诺下不修，留待下轮 scripts 面 |
| D3 UI 审美 | N/A | — | — |
| D4 UX 易用性 | 达标 | — | checklist 注记让 negative 次序陷阱可被新手避免 |
| D5 生产运维便利性 | 达标 | — | 检索命令+伪命中口径入 lessons，可复跑 |
| D6 可观测性 | 达标 | — | self-test 五例输出可 grep 判定 |
| D7 可靠性 | 达标 | — | fail-closed 方向保持（干净树守卫 exit 2 注记） |
| D8 性能与资源 | N/A（零行为变更） | — | — |
| D9 安全 | 达标 | R1–R6 零触碰 | — |
| D10 兼容与迁移 | 达标 | — | 超集自证 PASS（旧面∖新面=∅），审计面无收窄 |
| D11 文档与交付 | 达标 | F-3 订正采用「原文+订正注」保留旧误数（可追溯但首读需读到注释） | 可接受；后续台账修订时以订正为准 |
| D12 测试真实性 | 达标 | — | 本节全部数字为验收官本次独立实测，非引用实现者自证 |

#### 缺陷与修正

| 编号 | 说明 | 归属 | 处理 | 复跑结果 |
|------|------|------|------|----------|
| — | 无需修正项（0B/0M） | — | — | — |

#### 反投机检查

- [x] 无跳测/禁测：negative 双 locale 两侧 skipped=0、跳过行 0
- [x] 断言有效（抽查）：7950fb0 仅新增 assert_case 第五例（期望三元组与实跑输出逐字相符）；无注释断言/空断言/删用例
- [x] 覆盖率为真实复跑数据：全部数字（9 行 grep、193/0/0×2、10/0/0、N=1338 三口径、drift/contract rc=0）均为本次独立实测
- [x] 用例与 AC 映射完整：AC-1↔TC-1、AC-2↔TC-2、AC-3↔TC-3、AC-4↔TC-4，四条均有独立复现命令

#### Findings（2 minor，非阻塞，合计 −4）

| # | 级别 | 位置 | 问题 | 影响 | 建议 |
|---|------|------|------|------|------|
| F-89-1 | minor | 过程（fastlane.md） | Issue §6 T4/m7 明文「每笔提交 fastlane 记账」，实况为 S8 合并后回填（沿 #87 惯例，S5 附记已留痕） | 承诺与实况张力；不掩盖、可追溯 | S8 合并时**必须**回填（沿 dd4fd16 先例），否则记违约 −10 |
| F-89-2 | minor | issue-87-acceptance.md:117 | 「6 处」原文保留 + 【#89 订正】7 处注释并存（历史记录式订正） | 首 grep 旧文可能读到误数 | 可接受（R5 可追溯优先）；无行动项 |

#### 评分台账

- 基础 100；扣分：F-89-1 −2（留痕充分、沿既有惯例，从轻）、F-89-2 −2（风格性）⇒ **96/100（A）**
- 投机取巧检查：零发现（无跳测/无弱化断言/无伪造数字/无引用旧报告）

#### 过程合规（R1–R6）

- R1 ✓ 无 `.github/workflows`；R2 ✓ 5 笔均 liangbo-odn <liangbo@onedotnet.com>、无 Co-authored-by；R3 ✓ 门禁全绿非跳过；R4 ✓ 台账记于 docs/tasks/issue-89.md（fastlane 行 F-89-1 顺延留痕）；R5 ✓ issue-87-acceptance F-3 同提交订正；R6 待收口关 Issue（主会话职责）
- 零行为变更确认：5 笔提交文件面 = docs/tasks/** ×2 + lessons.md + AGENTS.md + classify-change.sh（仅 self-test 段）
- S3 依据留痕：Issue 正文 §8 完整可追溯（业主「继续」+ 三默认项 A/A/A）

**结论：验收通过（A 96/100，参考分）。允许收口进入合并/关 Issue 流程；F-89-1 回填义务随 S8 落实。**

