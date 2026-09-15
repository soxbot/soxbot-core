# Issue #43 — fix(scripts): shell 门禁在 macOS + UTF-8 locale 下因「`$VAR` 紧邻全角字符」被并入变量名而中止

- 类型：bug（**无生产代码**；仅 shell 脚本 + 文档）
- 状态：**done**（S8 归档 2026-09-15）
- 分支：`chore/43-locale-robust`（**已合并并删除**；merge commit `deccc90`，2026-09-15T01:35:45Z）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/43>
- 设计文档（真源）：**见 Issue 正文**（§1 事实/§3 AC/§4 设计/§5 测试计划/§6 任务拆分）
- 版本：`0.1.0-dev`（基线 `b565db3`）——**本 Issue 为 bug 修复，是否递增 `z` 由 S8 复核裁定**（`git-conventions §5.2`）
- 版本裁定（S8）：**不递增、不打 tag** —— 本 Issue 仅改仓库脚本 + 文档，**不改任何产物/产品能力**；且仓库**当前 `tags = 0`**（尚无任何 tag，版本源 = `Cargo.toml` 的 `0.1.0-dev`）→ 版本随 **Epic #3（M1a）批次**演进，`z` 递增与首个 tag 的节奏自该批次开始。合并后 `main` = `deccc90`
- 评级：**B**
- 评分：**93/100**（S6 `test-acceptor` 口径；项目 `§7` 扣分台账 = **0**（无投机取巧事件））

> **本地真相源（R5）**：本文件与 Issue #43 正文必须一致；任一侧改动须同步回写。

## 1. 目标与 AC 摘要

**目标**：消除「macOS + UTF-8 locale 下 shell 门禁**假红**」——把 `scripts/*.sh` 中 **81 处**「`$VAR` 紧邻全角字符」改为 **`${VAR}` 定界**（语义零变），并新增**可机械复跑的防回归门禁**（扫描器 + 负例）+ `testing-gates.md` 双 locale 强制条款 + 接入 `gate.sh`。

| AC | 描述（摘要） | 状态 |
| ---- | ------ | ------ |
| AC-1 | 扫描器计数（`$IDENT` 后紧跟 `ord>127`，跳过 `${…}`）= **0**（改前 **81**，基线 `b565db3`）；**范围含扫描器自身、不得豁免**（自指闭环） | todo |
| AC-2 | macOS **默认 locale**、**干净工作区**：`negative-tests.sh` rc=0 且末行 `… passed=N failed=0` | todo |
| AC-3 | `LC_ALL=C` 再跑（背靠背、同机）：**判定行**（`^\[(PASS\|FAIL)\]`）与 **跳过行**（`^[[:space:]]*· .*跳过`）**两侧逐行相等**（本例跳过 4 条；**不要求**跳过数为 0） | todo |
| AC-4 | `run-epic7-acs.sh` / `run-issue13-acs.sh` / `check-task-ledger.sh` 双 locale 各跑：rc 与**逐 TC 判定行**一致 | todo |
| AC-5 | **负例（防恒真）**：把一处 `${VAR}` 改回 `$VAR` 紧邻全角 → 扫描器**非零且指名**（文件:行） | todo |
| AC-6 | `docs/agents/testing-gates.md` 含「双 locale」强制条款 **且含可复跑命令**（`bash` 与 `LC_ALL=C bash` 各一条） | todo |
| AC-7 | **逐 TC 判定行 diff 为空**（改前/改后 × 双 locale）；基线**绑定机器与平台跳过状态** | todo |

> 完整逐字判据见 **Issue #43 正文 §3**；基线定义与平台绑定见其 **AC-7 基线定义**段。

## 2. 依赖图

```mermaid
flowchart LR
    TL1["TL-1 全量 ${VAR} 定界<br/>（81 处）"] --> TL2["TL-2 新增 check-locale-robust.sh<br/>（扫描器 + 负例；含自指闭环）"]
    TL2 --> TL3["TL-3 testing-gates.md<br/>双 locale 强制条款"]
    TL3 --> TL5["TL-5 gate.sh 接入 locale-robust<br/>+ Issue #4 §4.3 判据表同步"]
    TL1 --> TL4["TL-4 双 locale 对照复跑<br/>+ 基线存档 + 逐 TC diff"]
    TL2 --> TL4
    TL3 --> TL4
    TL5 --> TL4
```

**并行度**（`task-tracking.md §3`）：

1. **TL-1 是单点前置**（改动 81 处，横跨 4 个 `.sh`）→ **必须独占**，不得与其后任务并行；
2. `scripts/` 为**同一目录** → **TL-1 → TL-2 → TL-5 严格串行**；
3. **TL-3**（`docs/agents/testing-gates.md`）与 TL-5 可分先后（TL-5 依赖 TL-3 的条款文案）；
4. **TL-4 是收口证据**，依赖 TL-1/2/3/5 全部固化；
5. **跨 Issue 串行（硬约束）**：`scripts/negative-tests.sh` 同时被 **#45**、**#39** 使用 → **次序裁定 = `#43 → #45 → #39`**（S3 裁定，见 §9）。

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 验收人 | 分支/提交 | 产出 |
| ------ | ------ | ------ | ------ | -------- | -------- | ----------- | ------ |
| **TL-1** | `scripts/*.sh` 全量 `${VAR}` 定界（**81 处**：`negative-tests` 39 / `run-epic7-acs` 18 / `run-issue13-acs` 8 / `check-task-ledger` 16） | — | todo | `coder` | `pr-reviewer` | `chore/43-locale-robust` | 改后 4 个脚本（**纯机械，逐文件复查 diff**） |
| **TL-2** | 新建 `scripts/check-locale-robust.sh`：扫描器（AC-1）+ 负例（AC-5）+ **自身全 `${VAR}` 书写**（自指闭环）+ **工作区状态仅 `[WARN]` 提示（不参与判定）** | TL-1 | todo | `coder` | `test-acceptor` | 同上 | 门禁脚本（可执行位） |
| **TL-3** | `docs/agents/testing-gates.md` 增「双 locale 一致性」强制条款（含两条可复跑命令） | TL-2 | todo | `coder` | `pr-reviewer` | 同上 | 文档 |
| **TL-5** | `gate.sh` 接入：`GATES_ALL` 增 `locale-robust` + `run_locale_robust()` + 判据串；**同步 Issue #4 §4.3 判据表**（#4 已 CLOSED → 登记评论 + 正文注记留痕） | TL-3 | todo | `coder` | `pr-reviewer` | 同上 | 改后 `gate.sh` + #4 留痕 |
| **TL-4** | 双 locale 对照复跑 + **基线存档** + **逐 TC diff** + `gate.sh all` 回归（TC-L-2/3/6） | TL-1..3, TL-5 | todo | `coder` | `test-acceptor` | 同上 | 证据（回写本文件 §5） |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
| ---- | ---- | ---------- | ---------- | ------ | ------ |
| AC-1 | TC-L-1 | 扫描器 | TL-1 / TL-2 | todo | |
| AC-2 | TC-L-2 | 功能（默认 locale） | TL-1 / TL-4 | todo | |
| AC-3 | TC-L-2 | 功能（双 locale 逐行比对） | TL-1 / TL-4 | todo | |
| AC-4 | TC-L-3 | 功能（三脚本 × 双 locale） | TL-1 / TL-4 | todo | |
| AC-5 | TC-L-4 | **负例（防恒真）** | TL-2 | todo | |
| AC-6 | TC-L-5 | 文档断言 | TL-3 | todo | |
| AC-7 | TC-L-6 | 回归（逐 TC diff） | TL-1..3 / TL-4 / TL-5 | todo | |

**覆盖率口径**（`testing-gates.md §2`）：**本 Issue 无生产代码** → 行/分支覆盖率 **N/A**；替代口径 = **7 条 AC ↔ 6 条 TC 全映射（无孤儿）** + **AC-5 负例** + **AC-7 逐 TC diff**。

## 5. 门禁执行记录

> **采集前置（必须遵守）**：① **工作区干净**（`git status --porcelain` 为空）——否则 `negative-tests.sh` / `check-task-ledger.sh` 按设计返回 **rc=2**；② 凡跑 `negative-tests.sh` 一律 **`LC_ALL=C`**（本机默认 locale 会因本 Issue 所修的缺陷在 `:874` 中止）；③ **本机 `git` 需 PATH 前置**（见 §9 环境事实）。

| 时间 | 门禁 | 命令 | 结果 | 执行人 |
| ------ | ------ | ------ | ------ | -------- |
| 2026-09-14 | **基线采集**（S4，供 AC-7） | `LC_ALL=C bash scripts/negative-tests.sh`（干净、`b565db3`） | **rc=0**，`passed=110 failed=0`；**跳过 4 条**（`TC-Y-6b/8b/10a/10b`，本机无 GNU `timeout`，见 #45） | 主 Agent |
| 2026-09-14 | **基线采集**（ledger） | `LC_ALL=C bash scripts/check-task-ledger.sh` | **rc=0**，`passed=13 failed=0` | 主 Agent |
| 2026-09-14 | **基线采集**（默认 locale，证明缺陷存在） | `bash scripts/negative-tests.sh` | **rc=1**（`:874 NL_OUT�: unbound variable`） | 主 Agent |
| 2026-09-15 | 扫描器（改后） | `bash scripts/check-locale-robust.sh` | **rc=0，`passed=5 failed=0 scanned=13 violations=0`**（含自身、无豁免）；脏树下亦 **rc=0**（工作区状态降为 `[WARN]`） | 主 Agent |
| 2026-09-15 | **双 locale 对照**（TC-L-2/3） | 默认 locale 与 `LC_ALL=C` 各跑 `negative-tests.sh` | **判定行 IDENTICAL（110）**、**跳过行 IDENTICAL（4）**；两者均 **rc=0 / `passed=110 failed=0`** | 主 Agent |
| 2026-09-15 | `gate.sh` 判据（两种 locale） | `bash scripts/gate.sh locale-robust` | **[PASS] locale-robust**，`GATE SUMMARY passed=1 failed=0 not_implemented=0` | 主 Agent |
| 2026-09-15 | **AC-7 逐 TC 比对**（修正口径：`(verdict, TC)` 元组） | 基线 `b565db3`（一致全局副本）vs 改后 | **`LC_ALL=C`：110/110 元组序列完全相等**（唯一差异是 `TC-14-11` 消息里的 `.sh` 计数 12→13，**两侧均 `[PASS]`**）｜**默认 locale：64 ⊂ 110**（改前 `:874` 中止）｜改后两侧相等 | 主 Agent |
| 2026-09-15 | **AC-4 三脚本双 locale**（S6 验收官独立补跑） | `check-task-ledger.sh` / `run-issue13-acs.sh` / `run-epic7-acs.sh` 各双 locale 各跑一次 | `check-task-ledger`：rc=0/0，判定行 IDENTICAL（`passed=13 failed=0`）｜`run-issue13-acs`：rc=0/0，判定行 IDENTICAL（`passed=10 failed=0`）｜`run-epic7-acs`（隔离模式 `PI_AGENT_DIR=<tmp> --write-real-home --no-sessions`）：rc=1/1，判定行 **IDENTICAL**（`passed=19 failed=1 skipped=3`；其中 `E10-2` 的 FAIL **与基线 `b565db3` 同口径 diff 为空 → 既存、非本分支回归**，见 §9） | `test-acceptor` |
| 2026-09-15 | `gate.sh all`（环境事实） | `bash scripts/gate.sh all` | `[FAIL] coverage`（**既存环境问题**：本机无 nightly，`issue-4.md §10.1` 已记录；本 Issue 未触碰 coverage 路径）；`locale-robust` 已纳入 `GATE SUMMARY`（9 个判据） | 主 Agent |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| S2 issue-reviewer · **第 1 轮** | `issue-reviewer` | **需修改**：0 blocker / **3 major** / 7 minor / 1 nit | Issue #43 评论 #1 |
| S2 issue-reviewer · **第 2 轮**（极窄） | `issue-reviewer` | **需修改**：0 blocker / **1 major** / 2 minor（F1/F2/F3 已修净；N1 系 v2 自引入） | Issue #43 评论 #3 |
| S3 业主批准 | 业主 | **批准**（2026-09-14「按照建议继续」）+ 次序裁定 `#43 → #45 → #39` + `gate.sh` 接入 | Issue #43 评论 #4 |
| S4 门禁 + 任务拆分 | 主 Agent | **本文件**（AC 可追溯、门禁可执行、基线已采集） | 本节 |
| S6 验收测试 | `test-acceptor`（glm-5.3，**非实现者**） | **通过 · 评级 B（93/100）**：blocker 0 / major 0 / minor 3（M-1/M-2/M-3 已在 S7 前处置）；**未发现投机取巧** | Issue #43 评论 #6 |
| S7 PR 评审 | `pr-reviewer`（glm-5.3，**独立于作者**） | **APPROVE**：0 blocker / 0 major / **1 minor（F1，Issue 正文）** / 2 nit（F2/F3）——**均已修净**（`02b4ee8`；Issue 升 **v6**） | PR #46 评论 |
| 2026-09-15 | **S7b 极窄复评 APPROVE（0/0/0/0）**：F1/F2/F3 修净（含 F2 的四路行为实测）；无新回归（`TC-AC3-2` 双 locale PASS 证明 fail-closed 未造成假红） | PR #46 评论 |
| 2026-09-15 | **S8 合并归档**：PR #46 squash 为 **`deccc90`**；**#43 关闭**；分支删除；post-merge 门禁全绿；本文件标记 `done`（含 pi-lens 的 markdownlint 格式修正） | S8 Checklist 完成 |
| S7b 极窄复评 | `pr-reviewer`（独立于作者） | **APPROVE（0/0/0/0）**：F1/F2/F3 修净（**F2 四路实测**：干净 rc=0｜脏树仅 WARN rc=0｜坏 git shim → rc=1+FAIL｜无 git → rc=1+FAIL）；**无新回归**（双 locale 均 110/0、`TC-AC3-2` 双 locale PASS） | PR #46 评论 |
| **S8 合并归档** | 主 Agent | **合并 `deccc90`**（squash + 删分支）；**#43 已关闭**（01:35:46Z）；post-merge：`drift OK` / scanner 5-0-13-0 / **negative-tests 双 locale 均 110-0** / ledger 13-0 / `gate.sh locale-robust` PASS | PR #46 |
| S7 PR 评审 | `pr-reviewer` | | |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| 2026-09-14 | S2（评审期） | **主 Agent 自请登记（过程事实，不计扣分）**：v1 → v2 为**「基线过期」自纠**（证据数字取自 pre-#42 提交，却标注为「main 现状」）；v2 → v3 为**自引入缺陷后的自纠**（AC-3 误引不存在的 `[SKIP]` 标记 + 跳过成因归因错误）。两次均由**评审官发现或与评审官同时发现**，已订正并留痕 | **0**（自请登记） | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
| ------ | ------ | ------ |
| 2026-09-14 | 创建任务文档（S4）：AC 摘要 / 依赖图（含 TL-5）/ 任务清单（含验收人）/ AC↔TC↔任务映射 / 门禁记录（含基线）/ 评审记录 / 评分台账 | Issue 立案 + S3 业主批准 |
| 2026-09-14 | 记录**环境事实**（§9）：`/usr/bin/git` 因 Xcode 许可未接受不可用 → 门禁命令需 PATH 前置 CLT 的 bin | 会话中环境突变，已现场诊断并留痕 |
| 2026-09-15 | **TL-1 完成**（`ec6451a`）：81 处 `${VAR}` 定界；**默认 locale 下 `negative-tests.sh` 由 rc=1 变 rc=0**（头号证据） | S5-1（`coder` 产出、主 Agent 独立复核） |
| 2026-09-15 | **TL-2 完成**（`0259bb1`）：新增 `check-locale-robust.sh`（扫描器含自身 + 负例 + 自指闭环） | S5-1 |
| 2026-09-15 | **重排提交** `41d8b4c`：pi-lens 在 coder 提交后重排 4 个脚本 → 逐命令比对（差异仅路径/HEAD）确认**行为等价**后单独提交 | 自动格式化与已验证产物对齐 |
| 2026-09-15 | **TL-3 完成**（`88b63e0`）：`testing-gates.md` §8「门禁须跨 locale 一致」；已 sync、`drift OK` | S5-2 |
| 2026-09-15 | **TL-5 完成**（`36e7a04`）：`gate.sh` 接入 `locale-robust`（9 个判据；`EXPECTED_GATE_COUNT` 8→9） | S5-2 |
| 2026-09-15 | **重排提交** `d254f37`：pi-lens markdownlint 修正 `testing-gates.md`（MD014，去 console 块 `$` 前缀）→ 重新 `sync`，`drift OK` | 自动格式化（标准映射面内） |
| 2026-09-15 | **TL-2 缺陷修正**（`e5071ef`）：工作区检查由 FAIL 降为 `[WARN]` —— 原写法使 `locale-robust` 在 `negative-tests` 的**按设计为脏的临时 worktree** 中恒红，致 `gate.sh` 三态计数移位、**TC-AC3-2 断言失效**；降级后套件恢复 **110/0** | 主 Agent 自查（TL-4 采证时发现） |
| 2026-09-15 | **Issue 升 v5**：AC-7 判据精化为 **`(verdict, TC 标识)` 元组**（默认 locale 侧用**子集**关系，因改前 `:874` 中止而不完整）+ **不比较消息正文**；新增 **§1.7 环境事实** | 上述两项自查发现 |
| 2026-09-15 | **TL-4 完成**：双 locale 对照（判定/跳过行均 IDENTICAL）+ 基线存档 + **逐 TC 元组比对**（C 侧 110/110 相等；默认侧 64⊂110）+ `gate.sh locale-robust` 双 locale PASS | S5-3 |
| 2026-09-15 | **S6 验收通过（评级 B / 93）**：AC-1..AC-7 全部独立复验；三重非恒真注入通过（含「弱化扫描器判据 → 负例转红」与「注入真实违规 + 脏树 → 仍 FAIL/rc=1」）；两处修正经判**非削弱**；3 项 minor（M-1/M-2/M-3）已按「无未修缺陷」处置 | S6 报告（Issue 评论） |
| 2026-09-15 | **S7 PR 评审 APPROVE**（`pr-reviewer`，独立于作者）：唯一 minor 在 Issue 正文（F1），2 nit（F2/F3）——**均已修净**；另含极强旁证：**剔除全部 `${}` 花括号 + 归一化空白后，4 个脚本与 `origin/main` 完全相等**（证明除花括号与空白外**零其他改动**） | PR #46 评论 |

## 9. 已知限制（如实登记，**不掩饰**）

| 限制 | 说明 | 处置 |
| --- | --- | --- |
| **本机 `git` 需 PATH 前置（环境突变，会话中发现）** | `/usr/bin/git` 是 Apple shim，按 `xcode-select -p`（= `/Applications/Xcode.app/Contents/Developer`）执行 Xcode 的许可检查 → **未接受许可时报错**，**`git` 与 `gh` 全部不可用**（`gh` 内部也调 git）。实测 **`/Library/Developer/CommandLineTools/usr/bin/git` 可用**（2.54.0） | **本 Issue 的所有门禁命令前置 `PATH="/Library/Developer/CommandLineTools/usr/bin:$PATH"`**（已验证 `git`/`gh`/`drift` 均恢复）。**根治 = `sudo xcode-select -s /Library/Developer/CommandLineTools`**（root 动作，**待业主执行**，不由 Agent 代做） |
| **平台绑定：`passed` 计数随 `timeout` 有无而变** | 本机 macOS **无 GNU `timeout`** → `negative-tests` 有 **4 条恒跳过** → `passed=110`；有 `timeout` 的平台该 4 条会执行 → **111** | AC-7 基线**记录机器与跳过状态**；跨机复跑以**逐行相等**为准（见 Issue AC-7 基线定义） |
| **相邻缺陷（不在本 Issue 修）** | `negative-tests.sh:1326` 裸 `timeout` → macOS 上 4 条 TC **静默跳过**（`2>/dev/null` 吞错）→ **假绿** | **已另立 Issue #45**（§1.4-5/§7 已回填编号）；次序 `#43 → #45 → #39` |
| **`gate.sh` 接入牵动已关闭 Issue 的契约产物** | `locale-robust` 判据需同步 **Issue #4 §4.3「逐门禁判据表」**，而 #4 已 CLOSED | TL-5 内**留痕**（#4 登记评论 + 正文注记）；S3 已裁定按接入执行 |
| **自指闭环依赖扫描器自身书写规范** | `check-locale-robust.sh` 自身落入扫描范围 | AC-1 明确**不得豁免**；TL-2 要求其源码**全 `${VAR}`**（其正则字面量 `$` 后随 ASCII，不触发自扫） |
| **`docs/agents/testing-gates.md` 在标准映射面内** | TL-3 改它后需 `sync-standard.sh` 同步全局副本，否则 `drift` 报红 | TL-4 收口时执行同步并复检 `drift = OK` |
| **AC-7 基线的复现须用 `PI_AGENT_DIR` 隔离（否则假红，M-2）** | 「改前」证据需**基线时点的全局副本**：若全局副本已被本分支 `sync` 更新，基线 worktree 的 `drift`（被 #32 检查器 AC-11 调用）会因「全局=新版 / 仓库内源=旧版」而**假红** → 连带 `TC-X-7`/`TC-X-8` 假红（实测 `108 passed / 2 failed`）。**正确复现法**：`PI_AGENT_DIR=<tmp>` + 用**基线版** `sync-standard.sh` 安装到该临时目录（**真实 `~/.pi/agent` 全程不动**）→ 恢复 **110/0** | 已按 S6 建议补记本行；**跨人复跑请照此** |
| **相邻既存缺陷（`E10-2`，M-3；不属本 Issue）** | `scripts/run-epic7-acs.sh` 的 `E10-2` 在**隔离模式**（`--write-real-home --no-sessions`）下 FAIL，输出「未得到数字：       1」（疑 `expect_count` 对 `wc -l` 前导空格解析、或隔离目录结构差异）。**归属已判**：基线 `b565db3` 同口径**判定行与本分支 diff 为空**，且 `git diff b565db3..HEAD -- scripts/run-epic7-acs.sh` 该用例相关行**仅空白格式差异**（`>> "$X"` → `>>"$X"`）→ **既存、非本分支回归、非 locale 问题** | 按 **R7** 已在 **Issue #45** 留登记评论（同脚本家族的相邻发现）；**如需独立处置可 spin-out**（一句即可） |
| **`gate.sh all` 的 `coverage` 判据 FAIL（既存、环境性）** | 本机**无 nightly**（仅 stable/1.96.0）→ `cargo llvm-cov` 执行失败；`issue-4.md §10.1` 已记录「C，仅限 T0a」。**与本 Issue 无关**（只新增一条判据，未触碰 coverage 路径） | 如实登记；**不得**为使 `GATES SUMMARY` 好看而改判据或改 coverage 路径 |
| **`locale-robust` 的「工作区状态」仅 WARN** | 原「硬断言干净」会使本判据在 `negative-tests` 的**按设计为脏的临时 worktree**（TC-AC3-2 用 `stub_gate` 改写 `gate.sh`）中**恒红**，并令 `gate.sh` 三态计数移位 → TC-AC3-2 失效 | 已修正（`e5071ef`）为 `[WARN]`；**判定只由 AC-1（violations）与 AC-5（负例）决定** |
| **AC-7 不能比较「完整输出」或「消息正文」** | 输出含随机临时路径与 HEAD；消息正文含环境数值（如 `TC-14-11` 的 `.sh` 计数 12→13，两侧均 `[PASS]`） | 已精化（Issue v5）：比较 **`(verdict, TC 标识)` 元组**；默认 locale 侧用**子集**关系 |

## 10. 排除项

| 项 | 理由 |
| --- | --- |
| 修改任何 **TC 判据语义/阈值** | AC-7 要求**逐 TC diff 为空**（证明"改写而非改判据"） |
| 修 `negative-tests.sh:1326` 的裸 `timeout` | 属**独立根因**，已另立 **#45**；若在本 Issue 修会**污染 AC-7 的「改前」基线** |
| 把既有的 `LC_ALL=C` 包装 / `set +u` 当修法 | §4 已列拒绝理由（改变全局 locale 语义 + 属掩盖；削弱 fail-closed） |
| 新增 CI / GitHub Actions | 铁律 **R1** |
| 改动 `gate.sh` **既有判据的判级逻辑** | S3 裁定只批准**新增一条判据**（`locale-robust`），既有判级逻辑不动 |
