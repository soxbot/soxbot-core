# S6 独立验收报告 · Issue #8（标准工作流同步与漂移检测机制）

- 验收人：test-acceptor（独立于 coder；未采信任何自报，全部结论为本次独立复跑）
- 验收对象：提交 `45df737`（main，主体实现，PA-3 已由主 Agent 记录、业主裁定中）+ 分支 `chore/8-standard-sync`（`7f92daf`，PR #11）
- 验收基线：worktree @ `7f92dafdb4761c56b4814a429046dc1b5a640078`（独立于被回合外格式化污染的主工作区）
- 日期：2026-09-13
- **评级：B（89/100）—— 达到 S7 门槛**

## 0. 洁净基线

主工作区（`/Users/liangbo/Development/onedotnet/sox.bot`）**非洁净**：`scripts/{check-standard-drift,gate,sync-standard}.sh` 被回合外自动格式化改动（beautysh 风格，`bash -n` 三文件全部通过、逐行核对 diff 为**纯格式等价**，语义无变化）。按任务约定记录、不视为实现者改动、不计扣分；**未纳入本次验收证据链**——所有门禁在独立 worktree（`/tmp/issue8-accept`，detached HEAD `7f92daf`）复跑。

## 1. 门禁执行结果（本次独立复跑）

| 门禁 | 命令 | 结果 | 证据 |
| ------ | ------ | ------ | ------ |
| 漂移检查 | `scripts/check-standard-drift.sh` | **PASS** exit=0 | `标准漂移检查: OK（7 个文件与真源一致）` |
| standard | `scripts/gate.sh standard` | **PASS** exit=0 | `[PASS] standard`，`passed=1 failed=0 not_implemented=0` |
| 全部门禁 | `scripts/gate.sh all` | **PASS**（4 项已实现全过）exit=1（4 项未实现按设计 fail-closed） | `[PASS] unit / coverage / ci-check / standard`；`GATE SUMMARY passed=4 failed=0 not_implemented=4`（conformance/smoke/perf/e2e 为 T1/T11/T13 起的前置门禁，非本 Issue 范围） |
| 单测回归 | `cargo test --workspace`（经 gate unit） | **PASS** | 全绿 |
| 覆盖率 | `cargo llvm-cov report --summary-only`（本次复跑） | **PASS** | `TOTAL 117 行 100.00% / 23 分支 100.00%`（本 Issue 未新增 Rust 产品代码，仅两 spike 测试 util 加注释） |
| spike top1 | `cargo test`（spikes/session-state-model/top1） | **PASS** | 10+3+2+2+1 = 18 tests ok |
| spike top2 | `cargo test`（spikes/session-state-model/top2） | **PASS** | 15+3+2+2+1 = 23 tests ok |
| R1 无 CI | `ls .github/workflows` 等 7 类 | **PASS** | 全部 `No such file or directory`（ci-check 亦逐项 `[ OK ]`） |
| R2 身份 | `git log 45df737^..7f92daf` | **PASS** | 两提交均 `liangbo-odn <liangbo@onedotnet.com>`，无 Co-authored-by 尾注 |

## 2. 逆向验证（防恒真 / 防恒非零）

| # | 项目 | 结论 | 证据 |
| --- | ------ | ------ | ------ |
| 1 | 真的会失败吗：篡改全局 `roles.md`（追加一行） | **检出** | `DRIFT: docs/agents/roles.md ≠ docs/agents/roles.md` + diff 输出，drift exit=1，`gate.sh standard` `[FAIL]`；`sync-standard.sh` 后 sha 恢复 `f93c10145b02`，drift exit=0 |
| 2 | 真的会通过吗（防哑巴门禁） | **通过** | 同步后 drift exit=0、`[PASS] standard`（见上表） |
| 3① | 映射指向不存在真源 | **fail-closed** | drift：`DRIFT: 真源缺失 docs/agents/nope.md` exit=1；sync：`ERROR: 真源缺失` exit=1 |
| 3② | 映射表空/全注释 | **fail-closed** | 脚本层：`ERROR: 映射表为空` exit=1；probe 层（清空真实映射表实测）：全注释→`映射表无有效条目 → fail-closed`、0 字节→`映射表为空`、不存在→`缺少映射表`，均 `NOT IMPLEMENTED` exit=1 |
| 3③ | `PI_AGENT_DIR` 指向不存在目录 | **fail-closed** | drift：`DRIFT: 全局目录不存在` exit=1；sync：`ERROR` exit=1 |
| 3④ | 映射行缺目标字段 | **fail-closed** | 两脚本均 `ERROR: 映射行缺少目标: docs/agents/roles.md` exit=1 |
| 4 | 解析健壮性（CRLF/行尾空格/行首空格/无 TAB/第三列/空白行） | **无绕过** | CRLF 正确剥离→OK；行尾空格→`全局副本缺失`（非零）；行首空格→`真源缺失`（非零）；空格分隔→`缺少目标`（非零）；多余第三列→dst 含残留 tab 报`全局副本缺失`（非零）；空白行+TAB→`缺少目标`（非零）。**全部非零退出，无一静默忽略**；错误信息可读性见 F6 |
| 5 | 备份与回滚 | **真实** | sync 前备份被覆盖文件：`.standard-backup-20260913-230534/docs/agents/roles.md` 内容为篡改前状态（含篡改行，可完整恢复） |
| 6 | 幂等性 | **通过** | 连续两次 sync 均报`无变更`；全局目录所有文件 sha256 前后完全一致 |
| 7 | `--dry-run` 不写盘 | **通过** | 制造漂移后 dry-run：列出 1/7 待变更、`未写盘` exit=0；所有相关文件 sha256 前后一致、备份目录数量不变、drift 仍非零；实际 sync 后修复 |

## 3. AC 逐条核对

| AC | 结果 | 证据 |
| ---- | ------ | ------ |
| AC-1 映射表 + sync（dry-run/备份/溯源清单） | ✅ | §2 逆向 5/6/7；`standard-map.txt` 7 条 TAB 分隔；`.standard-version` 含 repo_head/synced_at/每文件 sha256 |
| AC-2 drift-check 逐字节、fail-closed | ✅ | §2 逆向 1/3①②③④；核心 `cmp -s` 逐字节 |
| AC-3 真源与全局逐字节一致（7/7） | ✅ | drift OK；另手工 `cmp` git-conventions 两侧 IDENTICAL，sha `edc81617…` 相同 |
| AC-4 gate.sh standard 三态、GATES_ALL 8 项 | ✅ | `[PASS]`；`NOT IMPLEMENTED` 路径实测（3②）；`EXPECTED_GATE_COUNT=8` 与 `GATES_ALL` 一致，内部一致性自检在 |
| AC-5 负向测试全过 | ✅（本次独立复跑） | §2 逆向 1/3/4 全部非零退出且指名原因 |
| AC-6 全局副本不含项目专有值 | ⚠️ 部分 | 任务指定 grep（`soxbot-core\|git@github.com:soxbot`）无输出 ✅；但全局 `git-conventions.md:8-9` 含真实业主身份 `liangbo-odn` / `liangbo@onedotnet.com`（标注"业主指定；本机默认"）——见 F2，需业主裁定口径 |
| AC-7 文档说明"仓库=真源/全局=生成物" | ⚠️ 部分 | 说明仅存在于 `docs/tasks/issue-8.md` §5 与 PR 描述；`docs/agents/` 内**零处**提及 sync/drift/真源关系（T8-6 明确要求落在 docs/agents/）——见 F1 |
| AC-8 独立验收 ≥ B | ✅ | 本报告，B |

## 4. 品质维度评估

| 维度 | 结论 | 问题 | 建议 |
| ------ | ------ | ------ | ------ |
| D1 功能设计 | 良好 | 设计中的"替换表"改为直接去项目化（结果等价、更简单），但属未明示的设计偏离（F7） | 在 Issue/任务文档补记偏离理由 |
| D2 代码规范 | 良好 | `probe_standard` 硬编码映射表路径、不认 `STANDARD_MAP`，与两脚本的覆盖口径不一致（F4） | probe 读同一环境变量 |
| D3 UI 审美 | N/A（脚本/文档交付） | — | — |
| D4 UX 易用性 | 良好 | 报错信息含不可见空白字符（F6）；失败提示已给出修复动作（"运行 sync-standard.sh"）✓ | 报错时引用可见化（`<%q>`） |
| D5 生产运维便利性 | 良好 | 备份/回滚/dry-run 齐备 ✓；`.standard-version` 溯源可失真（F3） | sync 前检查工作区干净或记录 dirty 标志 |
| D6 可观测性 | 良好 | 溯源清单有 sha256 ✓；但 repo_head 与内容可矛盾（F3） | 同 F3 |
| D7 可靠性 | 优秀 | fail-closed 全路径实证；幂等；无绕过 | — |
| D8 性能与资源 | N/A（7 个小文件 cmp/cp） | — | — |
| D9 安全 | 良好 | 真实 remote/项目名已占位化 ✓；业主真实身份仍以"本机默认"留存全局副本（F2，业主自用机器，风险低） | 业主裁定 |
| D10 兼容与迁移 | 良好 | CRLF 映射表兼容；bash 3.2 特性约束遵守；收敛前备份 3 份历史目录在位 | — |
| D11 文档与交付 | **不足** | T8-6 要求的真源关系文档未落 `docs/agents/`（F1） | 补一小节说明 + 改后须 sync 警示 |
| D12 测试真实性 | 良好 | 负向用例本次全部独立复跑通过、无跳测/禁测/伪造；但负向用例未自动化进 `negative-tests.sh` 可复跑框架（F5），且 AC-6/AC-7 自报 ✅ 高于实情 | 补自动化负向用例 |

## 5. 缺陷与修正记录

| 编号 | 严重度 | 位置 | 说明 | 处理 |
| ------ | -------- | ------ | ------ | ------ |
| F1 | minor（建议 PR 内修复） | `docs/agents/*` | 真源关系/改后须 sync 的说明缺失（T8-6 交付不完整，自报 ✅ 高估） | 上报主 Agent，补文档后复核（改动将使 drift 检出→需重新 sync，机制自洽） |
| F2 | minor（业主裁定） | `docs/agents/git-conventions.md:8-9`（真源侧） | 全局副本含真实业主身份字面量，TC-6"真实 email"字面未满足 | 上报业主裁定口径（占位符化 vs 修订 TC-6） |
| F3 | minor | `scripts/sync-standard.sh` | sync 基于工作区而非提交对象：实测 manifest `repo_head=45df737` 而 git-conventions sha=`edc816…` 与 `git show 45df737:…`（`a5d20f…`）矛盾 → 溯源失真 | 上报主 Agent |
| F4 | minor | `scripts/gate.sh:probe_standard` | probe 不认 `STANDARD_MAP`，probe/run 可检查不同映射表 | 上报主 Agent |
| F5 | nit | `scripts/negative-tests.sh` | standard 门禁负向用例未入既有自动化框架 | 上报主 Agent（可作为后续 Issue） |
| F6 | nit | 两脚本报错路径 | 含空格/tab 的非法行报错不可见化 | 上报主 Agent |
| F7 | nit | 任务文档 T8-1 自报 | "映射/替换表" 实无替换表（改为直接去项目化），自报描述不准确 | 记录即可 |

产品代码缺陷一律未自行修改（本验收只读 + 独立复跑）。

## 6. 反投机检查

- [x] 无跳测/禁测/注释断言/空断言（cargo test 全量执行、无 ignore 残留；shell 门禁无跳过逻辑）
- [x] 覆盖率为本次真实复跑数据（`cargo llvm-cov report` 本会话输出 TOTAL 100%/100%）
- [x] TC-1~TC-6 与 AC-1~AC-7 映射完整且逐条独立复跑（§2/§3）
- [x] 失败如实记录：`gate.sh all` exit=1（4 项 not_implemented 为设计内前置门禁，非本 Issue 缺陷）；AC-6/AC-7 部分满足如实标注
- [x] 无伪造报告/引用旧证据：全部输出为 2026-09-13 本会话产生
- 自报与实情的三处偏差（AC-6 口径、AC-7 位置、T8-1 描述）属**高估而非投机**（未削弱任何断言/门禁），按 D11/D12 扣分、不按 −30 投机条款处理

## 7. 评分台账（满分 100）

| 项 | 扣分 | 依据 |
| ---- | ------ | ------ |
| F1 文档交付缺口（AC-7 部分 + 自报高估） | −3 | D11 |
| F2 全局副本含真实身份（TC-6 字面未满足） | −2 | D1/D9/D12 |
| F3 `.standard-version` 溯源失真（实测矛盾证据） | −2 | D5/D6 |
| F4 probe 不认 STANDARD_MAP（口径不一致） | −1 | D2 |
| F5 负向用例未自动化 | −2 | D12 |
| F7 设计偏离未明示 + T8-1 自报不准确 | −1 | D1/D11 |
| **合计** | **−11** | **89/100 → B** |

PA-3（`45df737` 直推 main）已由主 Agent 记录、业主裁定中，按任务指示不重复报告、不重复扣分（避免双重追责）；若业主裁定追加扣分，在本分数之上另计。

## 8. 结论

**通过（B，89/100）≥ B 门槛，可进入 S7。** 核心机制（映射、单向生成、逐字节漂移检测、fail-closed、备份、幂等、dry-run）经独立逆向验证全部成立，无恒真/恒非零、无绕过路径；回归全绿；R1/R2 合规。F1 建议随 PR #11 一并补齐（文档小改动，机制会自动强制重新 sync，自洽闭环）。

## 9. 验收副作用记录（如实）

- 全局 `~/.pi/agent/.standard-version` 因验收中的修复性 sync 被更新（`repo_head` 由 `45df737` 修正为实际的 `7f92daf`，文件 sha 全部不变，7/7 一致）；全局 7 个副本文件 sha256 与验收前快照**逐字节一致**，现场已复原。
- 新增备份目录 2 个（`.standard-backup-20260913-230534/230922`），为机制设计内产物，保留可供回滚。
- 临时 worktree `/tmp/issue8-accept` 与快照 `/tmp/issue8-global-snapshot` 待清理。
