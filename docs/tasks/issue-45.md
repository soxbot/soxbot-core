# Issue #45 — fix(scripts): `negative-tests` 在 macOS 上因裸 `timeout` 不可用而静默跳过 4 条 TC

- 类型：bug（**无生产代码**；仓库门禁脚本 + 一处文档同步）
- 状态：**done**（S8 归档 2026-09-15）
- 分支：`chore/45-timeout-skip`（**已合并并删除**；merge commit `d0692c1`，2026-09-15T03:38:18Z）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/45>
- 设计文档（真源）：**见 Issue 正文**（§1 事实 / §3 AC-1..AC-6 / §4 设计 / §5 测试计划 / §6 任务拆分）
- 版本：`0.1.0-dev`（基线 `b2c2912`）——bug 修复，是否递增 `z` 由 **S8** 裁定（与 #43 的裁定口径保持一致：倾向**不递增**）。**S8 裁定：不递增、不打 tag** —— 本 Issue 仅改仓库门禁脚本 + 文档，**不改任何产物/产品能力**；且仓库当前 `tags = 0`。合并后 `main` = `d0692c1`
- 评级：**A**
- 评分：**96/100**（S6 `test-acceptor` 口径；项目 `§7` 扣分台账 = **0**（无投机取巧事件））

> **本地真相源（R5）**：本文件与 Issue #45 正文必须一致（正文现为 **v2**）。

## 1. 目标与 AC 摘要

**目标**：消除 macOS 上的「**假绿**」——把 `scripts/negative-tests.sh:1326` 的**裸 `timeout`** 改用项目**已有的**可移植包装 `scripts/run-with-timeout.sh`（#13 的 AC-D1/D4 产物），让 **4 条恒静默跳过的 TC**（`TC-Y-6b/8b/10a/10b`）**真正执行**；并让「跳过」**不再静默**（`SUMMARY` 增 `skipped=N`、`skipped>0 → exit 2`、stderr 不再被无条件丢弃）。

| AC | 描述（摘要） | 状态 |
| ---- | ------ | ------ |
| AC-1 | **唯一判据命令**：`grep -n '\btimeout ' scripts/*.sh \| grep -v 'run-with-timeout' \| grep -v 'gtimeout' \| grep -vE ':[0-9]+:[[:space:]]*#'` → **命中 = 0** | **review** |
| AC-2 | macOS + `LC_ALL=C` + 干净树：**跳过行数 = 0** **或** `SUMMARY skipped=N` 且 N = 跳过行数 且每行跳过都有原因；**「静默跳过」必 FAIL** | **review** |
| AC-3 | `SUMMARY` 含 `skipped=N`（**行尾追加**，不改既有字段位置/格式）；**`skipped>0` → 套件退出码 = 2**（fail-closed，与 `FAIL` 的 exit 1 区分）；`skipped=0` → rc=0 | **review** |
| AC-4 | 该处 **stderr 不再被无条件丢弃**；失败可见（由 TC-T-3 承载） | **review** |
| AC-5 | **负例（防恒真）**：移走包装/裁剪 `PATH` → **失败可见且非零**（封死"改完仍静默"） | **review** |
| AC-6 | **双环境**（**两侧显式构造**：有 `timeout` 侧 = `PATH` 前置**透传假 `timeout`**；无侧 = `PATH` 裁剪）→ **判定行逐行一致**（跳过数均 0） | **review** |

> **「判定行」定义**（AC-6/TC-T-5 用）：`^\[(PASS|FAIL)\]` 行 **+** 末行 `SUMMARY` 行；**排除**含 `mktemp` 随机路径与 `HEAD=<hash>` 的行。

## 2. 依赖图

```mermaid
flowchart LR
    TT1["TT-1 :1326 改用 run-with-timeout.sh"] --> TT2["TT-2 stderr 不再静默 + 失败可见"]
    TT2 --> TT3["TT-3 SUMMARY 增 skipped + 跳过必打原因 + skipped>0 → exit 2<br/>+ 同步 testing-gates.md:175（删过时示例 + 勘误 111→114）"]
    TT1 --> TT4["TT-4 双环境对照复跑 + 证据回写"]
    TT3 --> TT4
```

**并行度**：`scripts/` 与 `docs/agents/` 均**单写者** → **TT-1 → TT-2 → TT-3 严格串行**；TT-4 收口。
**跨 Issue 串行（硬约束）**：`scripts/negative-tests.sh` 的写者次序 = **#43（已合并 `deccc90`）→ 本 Issue → #39**。

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 验收人 | 分支/提交 | 产出 |
| ------ | ------ | ------ | ------ | -------- | -------- | ----------- | ------ |
| **TT-1** | `:1326` 的 `timeout 90 gh …` 改用 `<repo>/scripts/run-with-timeout.sh 90 gh …`（保留 90 秒预算与既有语义：超时 124 / 未超时透传） | — | **done** | `coder` | `pr-reviewer` | `chore/45-timeout-skip` @ `fd6200c` | 改后脚本 |
| **TT-2** | **消除静默**：该处 stderr 不再无条件 `2>/dev/null`（捕获后在失败时打印） | TT-1 | **done** | `coder` | `pr-reviewer` | 同上 @ `c8ce77a` | 同一脚本 |
| **TT-3** | `SUMMARY` 增 `skipped=N`（**行尾追加**）；**每处跳过必须打印原因**；**`skipped>0 → exit 2`**；**并同步 `docs/agents/testing-gates.md:175`**（本 Issue 落地后该「跨平台跳过差异」示例**过时** → 按 S3 裁定 #2(A) **删去数字只留机制说明，不写 114**）→ 改后 `sync-standard.sh` + 复检 `drift` | TT-2 | **done** | `coder` | `test-acceptor` | 同上 @ `9cf35c3` | 脚本 + 文档 |
| **TT-4** | **双环境对照复跑**（AC-6）+ **基线对照**（改前 `110/4 跳过` → 改后 `114/0`）+ 证据回写本文件 §5 | TT-1..3 | **done**（主 Agent 采证，见 §5/§8） | `coder` | `test-acceptor` | 同上 | 证据 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
| ---- | ---- | ---------- | ---------- | ------ | ------ |
| AC-1 | TC-T-1 | 机械 grep | TT-1 | **done** | 唯一命令命中 = **0**（`scripts/*.sh` 已无裸 `timeout`） |
| AC-2 | TC-T-2 | 功能 + SUMMARY | TT-1 / TT-3 | **done** | `LC_ALL=C bash scripts/negative-tests.sh` → 跳过行 = **0**（正则 `^[[:space:]]*· .*跳过`） |
| AC-3 | TC-T-2 | 功能 + 退出码 | TT-3 | **done** | `SUMMARY  passed=114 failed=0 skipped=0` 且 rc=**0**；真实尾行源码抽取对照：FAIL=1/SKIPPED=2 → 1，FAIL=0/SKIPPED=2 → **2**，FAIL=3 → 1 |
| AC-4 | TC-T-3 | 功能（失败可见） | TT-2 | **done（机制级）** | 源码抽取 + 必败 `gh` stub（rc=127）→ 输出 `! 取正文失败（gh issue view 3）：rc=127；stderr 首行=…`；BODYF 为空 |
| AC-5 | TC-T-4 | **负例（防恒真）** | TT-1 / TT-2 | 部分（机制级） | 必败 `gh` 已证「失败可见且非零语义可见」；**裁 `PATH` 移走包装**的完整复跑归 **TT-4** |
| AC-6 | TC-T-5 | 跨环境一致 | TT-1..3 / TT-4 | NOT_VERIFIED（TT-4） | 本卡片未跑双环境（时间预算）；归 TT-4 |

**覆盖率口径**：**无生产代码** → 行/分支覆盖率 **N/A**；替代口径 = **6 条 AC ↔ 5 条 TC 全映射（无孤儿）** + **AC-5 负例**。

## 5. 门禁执行记录

> **采集前置（必须遵守）**：① **工作区干净**（脏树 → `negative-tests`/`check-task-ledger` 按设计 **rc=2**）；② macOS 上跑 `negative-tests` 一律 **`LC_ALL=C`**（本 Issue 修的正是默认 locale 下的静默跳过，但**默认 locale 也会因 `:874` 之外的原因**受影响吗？→ **不会**：#43 已修好 `$VAR` 陷阱，默认 locale 现可跑；为与既有基线口径一致仍以 `LC_ALL=C` 为主）；③ **本机 `git` 需 PATH 前置** CLT 的 bin（见 §9）。

| 时间 | 门禁 | 命令 | 结果 | 执行人 |
| ------ | ------ | ------ | ------ | -------- |
| 2026-09-15 | **基线采集**（改前，供 AC-6/台账） | `LC_ALL=C bash scripts/negative-tests.sh`（干净、`b2c2912`） | **rc=0**，`passed=110 failed=0`，**跳过 4 条**（`TC-Y-6b/8b/10a/10b`） | 主 Agent |
| 2026-09-15 | 锚点定位（写死供实现） | `grep -n '\btimeout ' scripts/negative-tests.sh` / `grep -n 'NEGATIVE TESTS SUMMARY'` | 裸 `timeout` 在 **`:1326`**；`SUMMARY` printf 在 **`:1687`（单行）**；4 处跳过分支在 `:1402/:1425/:1456/:1468` | 主 Agent |
| 2026-09-15 | AC-1 机械判据（TT-1） | 见 AC-1 唯一命令 | **命中 = 0**（rc=1 from grep = 无命中） | coder |
| 2026-09-15 | `bash -n` 语法 | `bash -n scripts/negative-tests.sh` | **OK（rc=0）** | coder |
| 2026-09-15 | 全量负例套件（TT-1..3） | `LC_ALL=C bash scripts/negative-tests.sh`（**干净树**，3m03s） | 首次：`passed=112 failed=2 skipped=0` **rc=1**（TC-X-7/X-8 —— **因果已定位**：文档已改但**尚未 `sync`** → `drift` 红 → TC-X-7/8 依设计失败）；`sync` 后复跑：**rc=0**，`passed=114 failed=0 skipped=0`，跳过行 **0**，FAIL 行 **0** | coder |
| 2026-09-15 | 4 条此前恒跳过的 TC | `grep -E '^\[(PASS\|FAIL)\].*TC-Y-(6b\|8b\|10a\|10b)'` | **4/4 `[PASS]`**（TC-Y-6b / TC-Y-8b / TC-Y-10a / TC-Y-10b，macOS 首次真正执行） | coder |
| 2026-09-15 | 跨 Issue 闸门 locale-robust | `bash scripts/check-locale-robust.sh` | **rc=0**，`violations=0`（passed=5 failed=0 scanned=13） | coder |
| 2026-09-15 | `sync` + `drift` 复检（TT-3 改文档后） | `bash scripts/sync-standard.sh` → `bash scripts/check-standard-drift.sh` | sync rc=0（1/13 文件）；drift **OK（13 个文件与真源一致）rc=0** | coder |
| 2026-09-15 | AC-3 退出码语义（源码抽取对照） | 抽取**真实尾行**（`:1713`+）以 FAIL/SKIPPED 组合执行 | FAIL=0,SKIPPED=0→**0**；FAIL=1,SKIPPED=2→**1**；FAIL=0,SKIPPED=2→**2**；FAIL=3→**1** | coder |
| | 双环境对照（AC-6 / TC-T-5） | 见 TC-T-5 | 待 TT-4 | |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| S2 issue-reviewer（glm-5.3） | `issue-reviewer` | **需修改**：0 blocker / **2 major** / 3 minor / 1 nit（**兼容性实测通过**：唯一活断言 `TC-17-7` 比对源码行号 → 行尾追加安全） | Issue #45 评论 #2 |
| S3 业主批准 | 业主 | **批准**（2026-09-15「继续」）+ 待确认 #1 = **A**（`skipped>0` → exit 2）、#2 = **A**（删数字只留机制说明） | Issue #45 评论 #3 |
| S4 门禁 + 任务拆分 | 主 Agent | **本文件**（AC 可追溯、门禁可执行、基线已采集） | 本节 |
| S6 验收测试 | `test-acceptor`（glm-5.3，**非实现者**） | **通过 · 评级 A（96/100）**：blocker 0 / major 0 / minor 0 / **nit 3**（M-1/M-2 登记 + 指定载体，M-3 已修）；**未发现投机取巧**（R3 重点：Run C 移走包装 → `failed=3 skipped=4` → **rc=1** 而非 2 ⇒ **真失败不会被降格为「跳过」**） | Issue #45 评论 #5 |
| S7 PR 评审 | `pr-reviewer`（glm-5.3，**独立于作者**） | **APPROVE（干净）**：0 blocker / 0 major / 0 minor / **5 nit**（均非阻塞）——含**退出码矩阵直测**（`(3,4)→1`、`(0,4)→2`、`(0,0)→0`）、**会计恒等** 107+3+4=114、`TC-17-7` 行号关系未破坏、双环境判定行各 114 行 `diff` 为空；nit 3/4 于 S8 归档时顺带处置 | PR #48 评论 |
| **S8 合并归档** | 主 Agent | **合并 `d0692c1`**（squash + 删分支）；**#45 已关闭**（03:38:19Z）；post-merge：`drift OK` / scanner `violations=0` / **`negative-tests` 114-0-0**（新基线） | PR #48 |
| S6 验收测试 | `test-acceptor` | 评级：- | |
| S7 PR 评审 | `pr-reviewer` | | |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| 2026-09-15 | S2（评审期） | **主 Agent 自请登记（过程事实，不计扣分）**：v1 的 `passed=111` 是**从 #43 照抄的未实测数字**（实为 `110+4=114`），由 S2 的 F3 订正。**该错误最初由我在 #43 的 TL-3 写入 `testing-gates.md:175`**，且**逃过了 #43 的 S6/S7/S7b 三道门禁**（它们验判据与门禁、未验文档示例里的算术）→ 属**真实逃逸**，如实登记 | **0**（自请登记） | 主 Agent |
| 2026-09-15 | S5（证据采集） | **主 Agent 自请登记（过程事实，不计扣分）**：我做 AC-6「有 `timeout`」侧实验时，首次的假垫片是 `exec "$@"` —— **既忽略 `timeout` 的 `<秒>` 首参**（把 `90` 当命令执行 → rc=127 → 4 条跳过）**又不实现超时语义**（致 `TC-13-1/13-2` FAIL）⇒ 我一度据其得出「两环境不一致」的**错误中间结论**。**该结果是我夹具的缺陷、不是实现缺陷**；重做为忠实垫片（真正计时 + `143→124` 映射，且**先自测与 GNU 语义一致**）后两侧一致。教训：**模拟平台语义的夹具，必须先对其自身做语义自测**再用于判定 | **0**（自请登记） | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
| ------ | ------ | ------ |
| 2026-09-15 | 创建任务文档（S4）：AC 摘要 / 依赖图 / 任务清单（含验收人）/ AC↔TC↔任务映射 / 基线采集与锚点定位 / 评审记录 / 评分台账 | Issue 立案 + S2 修净至 v2 + S3 业主批准 |
| 2026-09-15 | **TT-1 完成**（`fd6200c`）：`:1341` 取正文改用 `scripts/run-with-timeout.sh`（保留 90s；124/透传契约不变） | S5（`coder` 产出、主 Agent 复核） |
| 2026-09-15 | **TT-2 完成**（`c8ce77a`）：stderr 捕获并打印（`BODY_ERR="$(… 2>&1 >"…body.md")"` + `BODY_WHY` 带 rc 与 stderr 首行） | S5 |
| 2026-09-15 | **TT-3 完成**（`9cf35c3`）：`SUMMARY` **行尾**追加 `skipped=%s`（单行、行号关系不变）；4 处跳过经统一 helper 打印原因并计数；**`skipped>0 → exit 2`**（FAIL 优先 exit 1）；**同步 `testing-gates.md` 过时示例**（按 S3 裁定删数字只留机制）+ `sync` + `drift OK` | S5 |
| 2026-09-15 | **TT-4 完成（主 Agent 采证）**：改后 **114/0/0**（跳过 0）｜**AC-6 双环境元组相等**｜**注入实验** rc=2 / `skipped=4` / 原因可见（AC-2/3/4）｜AC-1 = 0｜跨 Issue 闸门 `violations=0`｜`drift OK` | S5-4 |
| 2026-09-15 | **S6 验收通过（评级 A / 96）**：AC-1..AC-6 逐条独立复核；**4 次自行注入**全部被抓（locale 闸门 / 裸 timeout / 跳过可见 rc=2 / 移走包装 rc=1）；`exit 2` 不吞 FAIL；3 条 nit 已处置（M-1 文案精度、M-2 Issue 措辞教训、M-3 台账口径） | S6 报告（Issue 评论） |
| 2026-09-15 | **S7 PR 评审 APPROVE（干净，0/0/0/5 nit）**：退出码矩阵直测证明 `FAIL>0` 优先 `exit 1`；AC-1 判据非恒真（改回裸 `timeout` 即命中）；`TC-17-7` 未破坏；双环境判定行一致 | PR #48 评论 |
| 2026-09-15 | **S8 合并归档**：PR #48 squash 为 **`d0692c1`**；**#45 关闭**；分支删除；post-merge 门禁全绿（`drift OK`、scanner 0、**negative-tests 114/0/0**）；本文件标记 `done`（头部评级/评分回填为 **A/96**——S7 nit-3）；顺带精简 `testing-gates.md` 汇总计数行措辞（S7 nit-4）+ `sync` 复检 | S8 Checklist 完成 |
| 2026-09-15 | **TT-1/TT-2/TT-3 落地**：`fd6200c`（TT-1 包装）/ `c8ce77a`（TT-2 非静默）/ `9cf35c3`（TT-3 skipped + exit 2 + 文档）；§3/§4/§5 回写证据；本行所在提交 = 任务文档回写 | coder 执行 TT-1..TT-3（S5） |

## 9. 已知限制（如实登记，**不掩饰**）

| 限制 | 说明 | 处置 |
| --- | --- | --- |
| **本机 `git` 需 PATH 前置**（会话中发现的环境突变） | `/usr/bin/git` 是 Apple shim，按 `xcode-select -p`（= Xcode.app）做许可检查 → 未接受时报错，`git`/`gh` 全失效；**CLT 的 git 可用** | 所有门禁命令前置 `PATH="/Library/Developer/CommandLineTools/usr/bin:$PATH"`；**根治 = `sudo xcode-select -s /Library/Developer/CommandLineTools`（业主动作）** |
| **本 Issue 落地后 macOS 的 `passed` 由 `110` → `114`** | 4 条 TC 现在真的执行（各 +1 ok） | 台账写明；**并同步 `testing-gates.md:175`**（TT-3）——该处「跨平台跳过差异」示例将过时 |
| **`skipped>0 → exit 2` 是新增语义** | 离线/无 `gh` 环境下跑套件将返回 **2**（fail-closed，与 `FAIL` 的 1 区分） | 已按 S3 裁定 **A** 落地；属**有意**的 fail-closed（对齐全项目门禁哲学，`TC-Y-8a` 先例） |
| **相邻缺陷（不属本 Issue）**：`run-epic7-acs.sh` 的 `E10-2` 在隔离模式下既存 FAIL | 经基线对照判**非 #43 回归**、非 locale 问题；疑 `expect_count` 对 `wc -l` 前导空格解析 | 已按 R7 登记在 **#45 评论**（**可 spin-out**），本 Issue 不修（不同脚本/机制） |
| **`docs/agents/testing-gates.md` 在标准映射面内** | TT-3 改它后必须 `sync-standard.sh`，否则 `drift` 报红 | TT-3 已把「改后 sync + 复检 drift」写成要求 |
| **该 4 条 TC 从未在 macOS 上执行过** | 真正执行后**可能暴露既有失败** | 已写入 Issue §7 与本节：**暴露即价值**；若暴露 → **另立 Issue 修**，**不得 revert 本修复以恢复"绿"** |
| **（S6 nit M-1）失败诊断行标签在「包装缺失」场景归因不精确** | Run C（移走 `run-with-timeout.sh`）时打印 `取正文失败（gh issue view 3）：rc=127`，而实际失败者是 **wrapper 本身**（**同行 stderr 首行已显示真实根因** `…/run-with-timeout.sh: No such file or directory`） | **不改码**（S6 明示「无需修正闭环」，根因可定位）；**登记为后续顺带改进项**：由**下一个触及 `negative-tests.sh` 的 Issue（#39）**改成 `取正文失败（run-with-timeout 90 gh …）`——**R7 载体已指定** |
| **（S6 nit M-2）AC-5 的子条款在「移走包装」场景不可逐字验证** | AC-5 原文要求「给出与 `TC-13-3` 一致的语义」，而 `TC-13-3` **自身因缺包装而 ko** → 该子条款不可逐字验证（核心要求「可见 + 非零 + 不静默」已实测满足） | **教训登记（Issue 措辞层）**：负例判据**不得依赖被测对象存在**；后续立案时避免同类写法（**不改本 Issue 正文**——已经 S2/S3 通过） |

## 10. 排除项

| 项 | 理由 |
| --- | --- |
| 修 `run-epic7-acs.sh` 的 `E10-2` | 不同脚本/机制（属相邻缺陷，已在 #45 评论登记，可 spin-out） |
| 修改任何 TC 的**判据语义** | 本 Issue 只让既有 TC **真正执行** + 让跳过**可见** |
| 自造超时包装 | 项目**已有** `scripts/run-with-timeout.sh`（#13 的 AC-D1/D4），其契约已被 `TC-13-1/2/3` 断言 |
| 把 `skipped>0` 放宽为 rc=0 | S3 已裁定 **A（exit 2）**；放宽会与「门禁不说谎」的立论不闭环 |
| 新增 CI / GitHub Actions | 铁律 **R1** |
| 改动 `scripts/negative-tests.sh` 中**与本次无关**的既有断言 | 保持变更最小；`TC-17-7` 只受影响于「SUMMARY 行号关系」，已确认不受影响 |
