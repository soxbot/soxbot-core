# Issue #69 — 门禁判定器精度审计（子串判定分类 / 覆盖率阈值强制 / 正则与扫描面断言 / shellcheck 既有告警）

> **Issue**：https://github.com/soxbot/soxbot-core/issues/69 （`chore(scripts)`，**无标签**，沿用门禁类先例 #57/#59/#62/#64）
> **父 Epic**：无（跨 Epic 的门禁基础设施维护）｜**门槛真源**：`docs/tasks/issue-3.md §9`（业主 S3 批准）
> **来源**：Issue #67（T1）S5–S7 暴露的 **5 类"判定器与文档/意图不一致"** 实例

- 状态：**S5 进行中**（截至 `e15daa7`）：**TG-1a ✅**｜**★TG-1b1 ✅**（审计表 N=1056）｜**TG-6 ✅**｜**★TG-4a ✅**｜**★TG-4b ✅**｜**★TG-5 ✅**；余 **TG-1b2 / TG-2/3 / TG-7**
- 分支：`chore/69-gate-judgment-audit`（**worktree** `/tmp/soxbot-69`；基线 `e33b3f5` = `main`）
- 评级：**待 S6** ｜ 评分：**待 S6**（台账见 §7）

---

> ⚠️ **可追溯性（2026-09-17 登记，TG-7 必办）**：本表 `TC-G-*` 是**计划编号**；实现侧目前**只落地 `TC-G-4b`（TG-4）与 `TC-G-5`（TG-5）**，计划的 `TC-G-1/2/3/6/7/8/9/10/11` **尚未存在**。故本表 AC 行**不得据"编号已存在"判定覆盖**。另：实现侧的 `TC-G-5`（TG-5 排除正则空分支守卫）与 AC-4 计划中的 `TC-G-5`（TG-4 负例）**撞号**。⇒ **TG-7 必须**：逐条建立 计划编号 → 实际断言位置 的映射表（或重编号），并按实际断言核对 AC 覆盖，**不得沿用计划编号直接判覆盖**。

## 1. 目标与 AC 摘要

**一句话**：给门禁判定层做**可证伪的精度审计** —— 用**固定提取面**盘出 `scripts/*.sh` 里全部判定构造并按**三类 + 契约常量**分类，对 4 处已知失效点加机械守卫，使**门禁红绿与事实重新绑定**。

| AC | 判据要点（**全部确定性量**） | TC |
|----|------------------------------|-----|
| **AC-1** | **N == TG-1 定稿命令输出行数**；审计表行数 == N；**`H ∖ (C ∪ K) = ∅`**；每文件命中数（含 0）；**四项证据齐**：① 超集自证 ② 族计数+并集 N ③ 空边界声明（§4.6）④ **金丝雀反向探针** | TC-G-1 / **TC-G-11** |
| **AC-2** | A 类（位置/构造锚定）**成对双向负例**：注入真构造 ⇒ 红；仅散文提及 ⇒ 不误判 | TC-G-2 |
| **AC-3** | C 类（仓库依赖计数）**无字面量数值比较**；增删对象 ⇒ 期望随动；**契约常量清单**逐条给"为何是规格"，且与 `-eq <数字>` 全量对照的差集一致 | TC-G-3 |
| **AC-4** | **行 ≥95%（stable）+ 分支 ≥90%（nightly `--branch`）**，各自干净态；**低于阈值 ⇒ rc≠0**（负例注入下限 **M_line ≥ 63 行** / **M_branch ≥ 7 分支**，且负例**打印实测百分比并断言 < 阈值**）；缺 `--branch` 数据 ⇒ **fail-closed** | TC-G-4 / 5 / 6 |
| **AC-5** | `coverage_ignore_regex()` 是**唯一**构造点；**末位 `\|` 剥离** + 断言（非空 + 与剥离后比较） | TC-G-7 |
| **AC-6** | 报表文件集 **⊆ `git ls-files 'crates/*/src/*.rs'`**（实测 **14**），且不含 `/target/`、`crates/*/tests/`、`*.pb.rs` | TC-G-8 |
| **AC-7** | `EXPECTED_GATE_COUNT=9` **未改**；三元组 `6/0/3` + NI 集合不变；负例双 locale 全绿；`drift` OK(13) | TC-G-9 |
| **AC-8** | shellcheck（**`-S warning`**，0.11.0）按 **S3 裁定 A（修 2 条，不接入门禁）** 处置；告警集与裁定一致 | TC-G-10 |

> **量化误差声明**：全部判据为**离散/确定性量**（分类计数、rc、集合包含、百分比整数比较）；**无时钟测量** ⇒ **无量化误差**。

## 2. 依赖图（任务级，TG）

```mermaid
flowchart LR
    TG1["TG-1 提取面定稿 + 审计表<br/>（四项证据含金丝雀）"] --> TG2["TG-2 A 类锚定"]
    TG1 --> TG3["TG-3 C 类推导"]
    TG1 --> TG4["TG-4 覆盖率阈值强制"]
    TG1 --> TG5["TG-5 正则末位 | 守卫"]
    TG2 --> TG7["TG-7 文档回写"]
    TG3 --> TG7
    TG4 --> TG7
    TG5 --> TG7
    TG6["TG-6 shellcheck 修 2 条（S3 裁定 A）"] --> TG7
```

**关键路径**：`TG-1 → TG-4 → TG-7`（**TG-4 为核心风险面**）。

## 3. 任务清单

> 状态枚举：`todo` / `in_progress` / `blocked` / `review` / `done`。

| Task | 内容 | 依赖 | 负责人 | 验收人 | 状态 | 产出 |
|------|------|------|--------|--------|------|------|
| TG-1 | **提取面定稿**（七族候选 → 定稿命令）+ **审计表** + **四项证据**（① 超集自证 ② 族计数+N ③ 空边界声明 ④ **★金丝雀反向探针**）；补全 **S2e F-3/F-4** 的待补项 | — | 主 Agent | `issue-reviewer` | **TG-1a ✅ + TG-1b1 ✅**（`e15daa7`）｜**TG-1b2 待做** | 审计表 + 定稿命令 + 四项证据落盘 |
| **TG-1a** | **（TG-1 第一片，刻意做小）提取面脚本 + 四项证据中的 ①②③④**：新建 `scripts/gate-judgment-audit.sh`（定稿提取命令 + 超集自证 + 族计数/并集 N + 每文件命中数 + `--canary` 金丝雀反向探针）；**不跑长套件、不写审计表文档** | — | `coder` | 主 Agent | **done** | `scripts/gate-judgment-audit.sh`（`aa3a26d`）+ 本地证据日志 |
| **TG-1b** | **（TG-1 第二片）** 审计表文档（`H` 全量逐行 + 三类分类 + `H∖(C∪K)=∅`）+ **§4.6 空边界声明回写**（逐条验证命令 + 实测值 + 扩容路径）+ **长套件复跑**（`gate.sh all` / 负例套件 / 双段覆盖率） | TG-1a | 主 Agent | `issue-reviewer` | **TG-1b1 ✅**（`e15daa7`）｜**TG-1b2 待做** | 审计表 + §4.6 表 + 门禁日志 |
| TG-2 | **A 类（位置/构造锚定）修复** + 成对双向负例 | TG-1 | `coder` | 主 Agent | todo | `scripts/**` 改动（若有 A 类未锚定项） |
| TG-3 | **C 类（仓库依赖计数）改为从仓库推导** + 增删对象负例 | TG-1 | `coder` | 主 Agent | todo | `scripts/**` 改动（若有 C 类写死项） |
| TG-4 | **覆盖率门禁阈值强制**：行 stable ≥95% / 分支 nightly ≥90% / **缺仪器 fail-closed** / **扫描面断言** / **负例解耦** | TG-1 | 主 Agent | `issue-reviewer` | **done（TG-4a `2c3c9e2` + TG-4b `63eda14`）** | `gate.sh::probe_coverage/run_coverage` + 负例 |
| TG-5 | **排除正则末位 `\|` 守卫**（唯一构造点 + 断言） | TG-1 | `coder` | 主 Agent | **done（`a6a8934` + 修复 `4c9139e`）** | `coverage_ignore_regex()` + 负例 |
| TG-6 | **shellcheck 修 2 条**（`SC1090:1204` / `SC2034 out23b:1509`；**不接入门禁**） | S3 裁定 | 主 Agent | 主 Agent | **done**（`23d280d`） | `scripts/negative-tests.sh` 两处 + 登记 |
| TG-7 | 文档回写（`docs/agents/testing-gates.md` 的判据与负例纪律）+ 审计表定稿 | TG-2~TG-6 | 主 Agent | `issue-reviewer` | todo | 文档 |

## 4. AC ↔ TC ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 |
|----|----|----------|----------|------|
| AC-1 | TC-G-1 / TC-G-11 | 功能 / 负例 | TG-1a（证据 ①②③④）+ TG-1b（审计表 + §4.6） | in_progress |
| AC-2 | TC-G-2 | 负例 | TG-2 | todo |
| AC-3 | TC-G-3 | 负例 | TG-3 | todo |
| AC-4 | TC-G-4 / 5 / 6 | 负例 | TG-4 | todo |
| AC-5 | TC-G-7 | 功能 | TG-5 | todo |
| AC-6 | TC-G-8 | 负例 | TG-4 | todo |
| AC-7 | TC-G-9 | 功能 | 全 | todo |
| AC-8 | TC-G-10 | 功能 | TG-6 | **done**（shellcheck `-S warning` 0 告警） |

> **编号前缀 `TC-G-*`**（已核全局空闲：仓库 `TC-G-[0-9]` 0、全部 Issue 正文/评论 0、全部 PR 0）。

## 5. 门禁执行记录

### 5.1 S4 基线实测（2026-09-17；worktree `/tmp/soxbot-69` @ `e33b3f5`，工作区 0 行）

| 项 | 命令 | 结果 |
|----|------|------|
| 全量门禁 | `run-with-timeout.sh 900 bash scripts/gate.sh all` | **rc=1** ｜ **`GATE SUMMARY passed=6 failed=0 not_implemented=3`** |
| NI 集合（机械提取） | `grep -oE '^NOT IMPLEMENTED: [a-z0-9-]+' \| sed 's/.*: //' \| sort` | **`{e2e, perf, smoke}`** |
| 负例套件（默认） | `run-with-timeout.sh 900 bash scripts/negative-tests.sh` | **rc=0** ｜ **`180/0/0`**（TG-5 后新基线；TG-4b 173／TG-6 162） |
| 负例套件（`LC_ALL=C`） | 同上 + `LC_ALL=C` | **rc=0** ｜ **`180/0/0`** |
| `drift` | `bash scripts/check-standard-drift.sh` | **OK(13)** |
| **覆盖率（stable，行）** | 独立 `CARGO_TARGET_DIR` + `cargo llvm-cov --workspace --summary-only --ignore-filename-regex "<正则>"` | **Lines 1542 / 缺 13 = `99.16%`**（**≥95% ✅**） |
| **覆盖率（nightly，行+分支）** | 同上 + `cargo +nightly-2026-09-10 … --branch` | Lines 1614 / 缺 10 = **99.38%**；**Branches 44 / 缺 0 = `100.00%`**（**≥90% ✅**） |
| 排除正则（原文） | `coverage_ignore_regex()` 口径 | `/protobuf/\|/OUT_DIR/\|\.pb\.rs$`（**3 条**，**未增删**） |
| 规模 | — | `scripts/*.sh` **17**；`check-*.sh` **10**；`docs/tasks` **28**；`EXPECTED_GATE_COUNT=9`；`crates/*/src/*.rs` **14** |
| **★核心基线** | `grep -cE '\b(95\|90)\b' scripts/gate.sh` | **0** ⇒ **覆盖率门禁如今不断言任何阈值**（这正是本 Issue 要修的第 1 号失效点） |
| 七族候选族计数 | 见 §13 坐标 | **F1=285 / F2=611 / F3=73 / F4=10 / F5=8 / F6=23 / F7=2**；**并集 N = 980** |
| shellcheck | `shellcheck -S warning scripts/*.sh` | **2 条**：`negative-tests.sh:1204 SC1090` / `:1509 SC2034 out23b`（**既有**，非本 Issue 引入） |
| 环境 | — | rustc **1.96.0** ｜ cargo-llvm-cov **0.9.0** ｜ protoc **36.0** ｜ **nightly-2026-09-10 已装** ｜ shellcheck **0.11.0** |

### 5.2 本 Issue 的门禁判据（**写死**）

| 判据 | 值 |
|------|-----|
| `GATE SUMMARY` | **`passed=6 failed=0 not_implemented=3`**（**9 项构成不变**） |
| `not_implemented` 集合 | **必须恰好 `{smoke, perf, e2e}`** |
| `failed` | **= 0** |
| 负例套件 | **≥ 基线 `180/0/0`**（TG-5 起；新增用例只增不减），**双 locale**、`failed=0` |
| `drift` | **OK(13)** |
| **覆盖率（新增判据）** | **行 ≥95%（stable）且 分支 ≥90%（nightly）**；缺仪器 ⇒ **fail-closed** |
| `EXPECTED_GATE_COUNT` | **= 9**（不变） |

> **★永久纪律（沿用 Issue #67 §5.2）**：**每个 TG 收口必须跑 `gate.sh all` 并断言 `failed=0` + NI 集合**，**不得只跑 `gate.sh unit`**。
> **★纪律 3（同源）**：**改动 `scripts/` 下 `.sh` 文件集（增/删）后，必须重跑负例套件**。

### 5.3 两段式覆盖率的**可行性前提**（S3 风险表的缓解条件）

| 维度 | 工具链 | 基线实测 | 阈值 | 结论 |
|------|--------|----------|------|------|
| **行** | **stable**（§9 原文） | **99.16%** | ≥95% | ✅ **在阈值上**（余量 4.16pp） |
| **分支** | **nightly + `--branch`**（§9 原文） | **100.00%** | ≥90% | ✅ **在阈值上**（余量 10pp） |

⇒ **阈值强制不会把门禁弄红**（S3 风险 P1 的缓解条件成立）；TG-4 前须**复采**确认未回退。

### 5.4 TG-1a 门禁执行记录（2026-09-17；worktree `/tmp/soxbot-69` @ `aa3a26d`）

> 本片为 **TG-1 第一片（刻意做小）**：只交付**提取面脚本 + 四项证据**，**不跑长套件**（`gate.sh all` / 负例套件 / 覆盖率），**不写审计表文档**。

| 项 | 命令 | 结果 |
|----|------|------|
| 语法 | `bash -n scripts/gate-judgment-audit.sh` | **rc=0** |
| shellcheck | `shellcheck -S warning scripts/gate-judgment-audit.sh`（0.11.0） | **rc=0**，**零告警** |
| ① 超集自证 | `bash scripts/gate-judgment-audit.sh`（rc=0） | 旧面 **1007** / 定稿面 **1012** / `旧面 ∖ 定稿面 = 0` ⇒ **PASS** |
| ② 族计数 + 并集 N | 同上 | `F1=294 / F2=621 / F3=75 / F4=12 / F5=9 / F6=29 / F7=4 / F8=1 / F9=3`；**并集 N=1012** |
| ③ 每文件命中数（含 0） | 同上 | `git ls-files 'scripts/*.sh'` 全量 **18** 个文件（含新脚本自身）；**无 0 命中文件**；合计 **1012** == N |
| ④ 金丝雀反向探针（正向） | `bash scripts/gate-judgment-audit.sh --canary` | **rc=0**；17 类构造 **17/17 命中**；面外动作 **0 命中** |
| ④ 反向自证 R1（删 **F6**） | 临时改 `FIN` ⇒ `--canary` | **rc=1**；`FAIL 行7/8/9/10`（`cmp -s`/`diff -u`/`diff -q`/`git diff --quiet`）；命中 13/17 |
| ④ 反向自证 R2（删 **F8+F9**） | 临时改 `FIN` ⇒ `--canary` | **rc=1**；`FAIL 行16/17`（`(( ))` / `until`）；命中 15/17 |
| 还原核验 | `diff <(git show :scripts/gate-judgment-audit.sh) scripts/gate-judgment-audit.sh` | **`INDEX_MATCH_OK`**（逐字节一致）；重跑 `--canary` = 17/17 rc=0 |
| 工作区 | `git status --porcelain` | **0 行**（提交后）；**无 `canary-*` 残留** |
| 未跑（登记为 TG-1b 待办） | `gate.sh all` / 负例套件（**纪律 3**）/ 双段覆盖率 | **本片按约束未跑** |

**★定稿命令的相对差异（候选七族 → 定稿九族，三处，均为加宽）**：

| # | 差异 | 理由（脚本 `差异登记` 段同步打印） |
|---|------|--------------------------------|
| D1 | `F5` 的 `[[:space:]]+` → `[[:space:]]*` | 候选 ERE 的 `^` 分支要求 `test` 前至少一个空白 ⇒ **行首命令位置的 `test` 被漏**；实测本仓库当前 **0 行**（N 不变），属**潜在漏面**；TC-G-11 要求命中 |
| D2 | 新增 `F8`「`(( … ))` 作条件」 | §4.6 登记为**空边界**并写明「出现须扩面」；算术条件同 F2 的 `-eq/-ge/-lt` 类；实测当前 **0 行**（`$((…))` 算术展开不入 F8；全文另有 `$((` 展开但**不是判定**）；TC-G-11 要求命中 |
| D3 | 新增 `F9`「`until` 命令位置」 | §4.6 列为「TG-1 待补（S2e F-4）」且注明已含在金丝雀探针内；TC-G-11 要求命中；实测当前 **0 行** |

> **N 变更说明（R5 登记）**：§13 的 **N=980** 是**17 文件**口径；本片盘查面为 **18 文件**（**含脚本自身，不排除**）⇒ 旧面 1007、定稿面 **1012**。**新 N = 1012**（审计表行数须以此为准）。差值分解：`+27`（脚本自身命中候选七族）、`+1`（F5 加宽）、`+1`（F8）、`+3`（F9）。

### 5.5 TG-6 门禁执行记录（2026-09-17；worktree `/tmp/soxbot-69` @ `23d280d`）

- **改动**：`scripts/negative-tests.sh` **2+/1−**（**真修，非 `disable`**）：① `:1204` 有意运行时 source ⇒ 加 `# shellcheck source=/dev/null`；② `:1509` `out23b` 捕获未用 ⇒ **用进 `TC-23-2` 失败诊断**（诊断更有用）。
- **证据**：`shellcheck -S warning` **rc=0 / 0 告警**（原 2）｜`bash -n` OK｜负例**默认 `162/0/0` + `LC_ALL=C` `162/0/0`**（无回归）｜`gate.sh all` **`6/0/3`**（NI `{e2e,perf,smoke}`）｜`git status --porcelain` **0 行**｜提交 `23d280d`，已推。
- **纪律复发（如实登记）**：首次复跑套件于**脏树**得 **`rc=2`/无汇总**（套件按设计 **fail-closed**）⇒ **先提交再复跑**即全绿。**规则**：改门禁资产后**"先提交 → 再跑套件"**。
- **边界**：shellcheck **未接入 9 项门禁**（S3 裁定 A 的直接后果）⇒ 其告警不被门禁拦截（见 §10-8）；如需接入 ⇒ 另立 Issue。

### 5.6 TG-4a 门禁执行记录（2026-09-17；worktree `/tmp/soxbot-69` @ `2c3c9e2`）

- **改动**：`scripts/gate.sh` **70+/4−** —— 覆盖率判据由"报告落盘即通过"改为**阈值强制 + fail-closed + 扫描面断言**（**§9 第 1 号失效点闭合**）。
- **常量**：`COV_LINE_THRESHOLD=95`｜`COV_BRANCH_THRESHOLD=90`（**仅 nightly**）。
- **数据源**：`cargo llvm-cov report --json --summary-only` → `totals.lines/branches.percent`（**不用文本表**：实测 `--summary-only` 下 TOTAL 行仅 **13 字段**、第 3 个 `Cover`（分支）被裁掉）。
- **fail-closed**：无 JSON／数值不可解析／nightly 下 `branches.count<1` ⇒ **FAIL**。
- **扫描面**：计入 `.rs` ⊆ `git ls-files 'crates/*/src/*.rs'`（**14 ⊆ 14**）。
- **独立自证（主 Agent）**：① 正常 `rc=0`（行 99.16%）② 阈值 99.99 ⇒ `rc=1` ③ cargo stub ⇒ `rc=1` fail-closed ④ 注入 `crates/ghost/src/phantom.rs` ⇒ `rc=1` 点名 ⑤ 端到端 `gate.sh coverage` `rc=0`。
- **套件（干净树）**：`gate.sh all` **`6/0/3`**｜负例默认 `162/0/0` + `LC_ALL=C` `162/0/0`｜分支 shellcheck `-S warning` **0 告警**。
- **边界**：分支阈值仅 nightly 生效；stable 下**明确打印"未评估"**并登记 §10-8（不伪装已评估）。**TG-4b**（负例解耦：行 M≥63／分支 M≥7／扫描面污染态）未做。
- **自我纠错（纪律）**：扫描面负例清理时 `rm -rf crates/cli/tests` **连带删除既有 `crates/cli/tests/cli_entry.rs`** ⇒ 当场 `git checkout --` 恢复。**规则：清理临时污染禁止 `rm -rf` 可能含既有资产的目录。**
- **TG-4b（`63eda14`，+108 行）**：**覆盖率判据负例解耦**——以**受控 JSON** 驱动 `coverage_enforce_thresholds()`（不进 llvm-cov、不重插桩）⇒ 11 条断言、**4 组成对反向对照**（行 94.90%⇒FAIL vs 95.00%⇒PASS；nightly 分支 89.90%⇒FAIL vs 90.00%⇒PASS；扫描面污染⇒FAIL vs 去污染⇒PASS；stable 打印"未评估"且不误报）＋ 缺 JSON／缺分支仪器 **fail-closed** ＋ **判据文本与阈值常量同源**。**负例套件新基线 `173/0/0`（原 162），双 locale 各 `173/0/0`**；`gate.sh all` 仍 **`6/0/3`**（门禁总数不变）。
- **TG-5（`a6a8934` + 修复 `4c9139e`）**：**排除正则空分支守卫**。`coverage_ignore_regex()`（**唯一构造点**）由「`tr`+`sed` 隐式清洗（**只治末位**）」改为**逐行累积 + 逐行判空**；对**前导/末位/连续 `|`**（空分支 ⇒ 匹配空串 ⇒ `--ignore-filename-regex` 排除**全部**文件 ⇒ **假绿**）一律 **fail-closed**（不静默修补）；调用点亦显式阻断（原写法构造失败时会**落入「空集」分支继续**）。**真实清单零行为变更**（仍 `/protobuf/|/OUT_DIR/|\.pb\.rs$`，与旧实现逐字一致）。负例 TC-G-5：构造点/调用点**唯一性** + 三类空分支 + **旧实现反向对照**（同输入仍放出 `|foo/|/keep/`）⇒ **判据非恒真**。**负例基线 173 → 180**（双 locale 各 `180/0/0`）。**★门禁抓出我新引入的 locale 缺陷**（`（$g5_expect）` 中变量名被全角吞并）⇒ `4c9139e` 修为 `${g5_expect}`；`gate.sh all` 复验 **`6/0/3`**。

## 6. 评审与验收记录

| 阶段 | 执行者 | 结论 |
|------|--------|------|
| S2 | `issue-reviewer`（glm-5.3） | **需修改**：0 blocker / **5 major**（盘查面未闭集 / 盘查命令未登记 / AC-3 判据不可执行 + `EXPECTED_GATE_COUNT` 冲突 / 预期集合命令未登记 / **行覆盖口径擅改**）/ 4 minor / 1 nit |
| S2b | 同上 | **需修改**：**1 blocker**（ERE 用**字符类** ⇒ 漏真算子 **309** 行 + 误匹配普通选项 **141** 行）/ 2 major（预期集合 pathspec 失配；阈值负例注入规模未登记）/ 3 minor / 1 nit |
| S2c | 同上 | **需修改**：**1 blocker**（F2 自称覆盖 `test` 但 **ERE 无 `test` 记号** ⇒ 8 行真调用永不入表）/ 1 major（`cmp`/`diff` 未入族）/ 3 minor |
| S2d | 同上 | **需修改**：**1 blocker**（F6 只匹配 `-s/-q/--quiet` ⇒ **`check-coverage-ignore.sh:44` 的 `if diff -u`（覆盖率门禁唯一 PASS/FAIL 判定）在面外**）/ 3 major / 2 minor；**并给出收敛方案 (a)+(b)** |
| S2e | 同上 | **需修改**：2 major（§4.2 闭集口径行未同步；**自证表历史陈述被我全局替换改假**）/ 1 minor / 1 nit；判定"**类未完全关闭**" |
| **S2f** | 同上 | ✅ **产物干净**（0/0/0/1 nit）**+ 明确宣布「声明 ≠ 产物」类已关闭**（依据：(a) 断言改绑 + (b) 金丝雀探针；评审官**另找第 18 类构造未找到**） |
| **S3** | **业主** | ✅ **照准五项**（口径保持 §9 两段式 / shellcheck 修 2 条不接入 / 阈值不达标即门禁红 / 不接入门禁 / **金丝雀探针为 TG-1 第 4 项强制证据**） |
| S6 / S7 | — | 待做 |

## 7. 评分台账

- 基线分：**100**
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| 2026-09-17 | S1–S3 | **作者（主 Agent）自查与评审暴露的流程缺陷**（非投机取巧）：① 正文钉死实现产物（ERE）⇒ **3 轮同型复发**；② **全局替换把真历史陈述改假**；③ 表格行被机械修整行转义 ⇒ 列数检查**真空通过**；④ 文件行数用 `split` 口径（**第 4 次**）——**全部由评审链拦下并处置**，按"如实登记"记 **0 扣分**（无隐藏、无伪造、无降低门禁） | **0** | 主 Agent |

## 8. 变更日志

| 日期 | 阶段 | 内容 | 提交 |
|------|------|------|------|
| 2026-09-17 | S1 | 立案（**215 行**；8 AC / 9 TC / 7 TG；含立案自查 11 项） | — |
| 2026-09-17 | S2 → v2 | 处置 5 major + 4 minor + 1 nit（250 行；盘查面改**命令定义** + **固定 ERE** + **契约常量排除清单** + **两段式口径**） | — |
| 2026-09-17 | S2b → v3 | 处置 1 blocker + 2 major（**ERE 重设计为四族并集** + pathspec 修正 14 + 注入规模下限） | — |
| 2026-09-17 | S2c → v4 | 处置 1 blocker + 1 major（**新增 F5 `test` / F6 内容探针** ⇒ N=971；**方法钉死 + 定稿归 TG-1 + 自证**） | — |
| 2026-09-17 | S2d → v5 | 处置 1 blocker + 3 major（**F6 改任意 `cmp`/`diff` + F7 `kill -0`** ⇒ **N=980**；**采纳收敛方案 (a)+(b)：金丝雀反向探针**） | — |
| 2026-09-17 | S2e → v6c | 处置 2 major + 登记 F-3/F-4（闭集口径行同步；**恢复被全局替换改假的历史陈述**；行数口径更正 295） | — |
| 2026-09-17 | **S2f** | ✅ **产物干净 + 类已关闭** | — |
| 2026-09-17 | **S3 + S4** | 业主照准五项；建分支/worktree + 门禁基线实测 + 本文件 | 本次提交 |
| 2026-09-17 | **S5 / TG-1a** | **提取面定稿脚本 + 四项证据（①②③④）**：新建 `scripts/gate-judgment-audit.sh`；候选七族 → 定稿九族（三处差异全为加宽，逐条理由随输出）；超集自证 0；**新 N=1012**（18 文件口径）；金丝雀 17/17 + 面外 0 + **反向自证两次 FAIL**；未跑长套件（TG-1b 承接） | `aa3a26d` |
| 2026-09-17 | TG-6 | **shellcheck 2 条既有告警真修**（`source=/dev/null` 指令 + `out23b` 进诊断）⇒ `-S warning` **0 告警**；负例双 locale `162/0/0`；`23d280d` |
| 2026-09-17 | **S5 / ★TG-4a** | **覆盖率判据改为阈值强制**（行 ≥95%／nightly 分支 ≥90%）+ **缺仪器 fail-closed** + **扫描面 ⊆ `crates/*/src/*.rs`**；`gate.sh` 70+/4−；五组自证 + 三套件复跑全绿；`2c3c9e2` |
| 2026-09-17 | **S5 / ★TG-4b** | **覆盖率判据负例解耦**（受控 JSON 驱动，11 条断言、4 组成对对照、缺仪器 fail-closed、文档与常量同源）；**负例基线 162 → 173**（双 locale 各 173/0/0）；`gate.sh all` 仍 6/0/3；`63eda14` |
| 2026-09-17 | **S5 / ★TG-5** | **排除正则空分支守卫**（唯一构造点 + fail-closed；真实清单零行为变更）；TC-G-5 六断言含**旧实现反向对照**；**负例基线 173 → 180**；`a6a8934` |
| 2026-09-17 | **S5 / TG-5 修复** | **locale-robust 抓出我新引入的 `（$g5_expect）`**（变量名被全角吞并）⇒ `4c9139e` 修为 `${g5_expect}`；`gate.sh all` 复验 **`6/0/3`**；**纪律：报告中的输出必须是本次实测** |
| 2026-09-17 | **S5 / ★TG-1b1** | **门禁判定提取面审计表**落盘 `docs/agents/gate-judgment-audit.md`（九族 F1–F9 语义/正则/命中、四项证据、差异登记、§4.6 空边界结论、维护约定）；**现测 N=1056**（旧面 1051，差 0；canary 17/17）；`e15daa7` |
| 2026-09-17 | **台账订正** | TG-1b 行状态精确化为「TG-1b1 ✅ / TG-1b2 待做」；**登记 AC↔`TC-G-*` 计划编号与实现编号不一致（AC 可追溯性警示，TG-7 必办）** |

## 9. 已确认的关键门槛（业主 S3 批准）

| 项 | 值 |
|----|-----|
| 覆盖率测量口径 | **行 ≥95%（stable）/ 分支 ≥90%（nightly `--branch`）**——**保持 `docs/tasks/issue-3.md §9` 两段式**，各自干净态 |
| 阈值不达标 | **门禁红（fail-closed）**；缺仪器/缺 `--branch` 数据 ⇒ 同样红 + 安装指引 |
| shellcheck 2 条既有告警 | **修 2 条**（`negative-tests.sh:1204` / `:1509`）；**不接入门禁** |
| 门禁构成 | **9 项不变**（`EXPECTED_GATE_COUNT=9`）；如需接入 shellcheck ⇒ **另立 Issue** |
| **★金丝雀反向探针** | **TG-1 第 4 项强制证据**（17 类已知判定构造注入 ⇒ 断言定稿命令逐个命中；**并注入面外动作断言不入面**） |
| 不可改项 | **阈值不改、排除清单不扩**（R6）；探针只写**临时** `scripts/canary-*.sh` |

## 10. 已知限制与残余（**如实登记，不得读作"已穷尽"**）

1. **提取面是"文本级"的**：不解析 shell 语法 ⇒ 候选必然含非判定点（注释、示例、`[ -f ]` 存在性检查本身）；由分类与**契约常量清单**消解。**残余**：文本级 ERE 无法保证 100% 完备 ⇒ 故有**金丝雀探针**（把空边界变成**可证伪测试**）+ **§4.6 空边界声明**。
2. **§4.6 空边界为"当前 0"**：`egrep/fgrep`、内建 `hash` **调用**（词形 8 处**全在** `check-proto-repro.sh` 的注释/日志/变量名）、`-nt/-ot/-ef`、`getopts`、`(( … ))` 作条件 —— **今日 0 ≠ 永不出现**，故**逐条附验证命令**；**若出现须扩面**。
3. **`$((…))` 算术展开 145 处不是判定**（计数命令已登记）⇒ 不入面；**勿与条件位 `(( … ))` 混淆**。
4. **TG-1 待补（S2e F-3/F-4 登记）**：① **动作类条件补 3 类**（`git` 动作子命令 8 行 / 仓库脚本条件位调用 9 行 / `awk` 失败处理 1 行）——**不在 H**，不影响 `H∖(C∪K)=∅`，但"按类登记"须完整；② **空边界补行**：`until` / `select` / `expr` / `read -t` / `wait -n` / `flock -n` / `[[ -v ]]` / `sort -c` / `shasum -c`（**实测全 0**）。
5. **覆盖率两段式的耗时**：stable 行 + nightly 分支**各一次采集**（各自干净态）⇒ 门禁耗时上升；**不接 CI**（R1）。
6. **跨工具链污染**（Issue #67 §10.6-48 登记）：`target/llvm-cov-target` 共用会污染报表 ⇒ TG-4 必须用**独立 target dir** 或先 `rm -rf`。**机制未定位**。
7. **`gate.sh coverage` 的判据一旦加阈值**：**未来的覆盖率回退会被门禁拦住**（这是目的），但**误伤风险**由 §5.3 的"先测后改 + 复采"缓解。
8. **shellcheck 不接入 ⇒ 其告警仍不被门禁拦截**（S3 裁定 A 的直接后果，**已登记为已知边界**）；若将来接入 ⇒ 牵动 `EXPECTED_GATE_COUNT=9` 与 §5.2 判据 ⇒ **另立 Issue**。

## 11. 评审 findings 处置记录（唯一真源）

| 轮 | 编号 | 级别 | 处置 |
|----|------|------|------|
| S2 | F1–F5 | major | 盘查面改**命令定义**（`git ls-files 'scripts/*.sh'` = 17）；**固定 ERE 逐字登记**；AC-3 改**仅对 C 类**检查 + **契约常量排除清单**（消解 `EXPECTED_GATE_COUNT=9` 冲突）；**预期集合命令登记**；**两段式口径回到 §9** |
| S2 | F6–F9 | minor/nit | 引用真源改 `docs/tasks/issue-3.md §9`；shellcheck 口径钉死 `-S warning`；**AC-4/AC-6 负例解耦**；措辞收敛 |
| S2b | **N1** | **blocker** | **ERE 字符类 bug** ⇒ 改为**族并集**（并实测：旧 792 中 **141 全误匹配**、**309 真漏**） |
| S2b | N2 / N3 | major | 预期集合命令改 `crates/*/src/*.rs`（**14**，实测）；**注入规模下限**（`M_line ≥ 63` / `M_branch ≥ 7`，公式登记） |
| S2b | N4–N7 | minor/nit | 交叉引用 §4.4；判据改**单向** `H∖(C∪K)=∅`；登记"文件×命中数"命令；**表数逐版精确** |
| S2c | **F-1** | **blocker** | **新增 F5（内建 `test`，8 行）** ⇒ 计数 285/611/73/10/**8**/15 |
| S2c | F-2 | major | **新增 F6（`cmp`/`diff` 探针，15 行）** |
| S2c | F-3–F-5 | minor | 分支基数改 **44**（≥5，取 7 保守）；表数更正；**§4.6 空边界表** + 逐条验证命令 |
| **S2d** | **F-S2d-1** | **blocker** | **F6 改「任意 `cmp`/`diff` 调用」** ⇒ **`check-coverage-ignore.sh:44` 入面**；**新增 F7（`kill -0`）** ⇒ **N=980** |
| S2d | F-S2d-2 | major | **断言改绑 TG-1 定稿命令**（删"与候选逐字一致"）⇒ 变更通道打开 |
| S2d | F-S2d-3 | major | 动作类**按类登记**（`gh` 4 / `bash` 12；**`git diff` 归 F6**）；`kill -0` 入 F7 |
| S2d | F-S2d-4 | major | **陈旧口径全扫**（`四族`×5 / `N=960`×1 / 族计数串×1 + 另 3 处）⇒ 改净；**残留仅 1 行历史演进句** |
| S2d | F-S2d-5/6 | minor | `exit !found` 位置改 `sync-standard.sh:289`；`$((…))` **145** + 计数命令 |
| S2e | F-1 | major | §4.2「闭集口径」行**整行重写**与 AC-1 对齐 |
| S2e | F-2 | major | **恢复被我的全局替换改假的历史陈述** ⇒ `四族∖六族(v4) = 0`（评审官实测为**真**） |
| S2e | F-3/F-4 | minor/nit | **已登记进 §4.3/§4.6（TG-1 待补）** |
| **S2f** | — | — | ✅ **干净 + 「声明≠产物」类已关闭** |

## 12. 环境事实（实测 2026-09-17）

| 项 | 值 | 本 Issue 需要 | 结论 |
|----|-----|---------------|------|
| Rust | `rustc/cargo 1.96.0`（`rust-toolchain.toml` pin） | stable（**行覆盖率用**） | ✅ 就位 |
| **固定日期 nightly** | `nightly-2026-09-10-aarch64-apple-darwin`（Issue #67 TT-7 装，`llvm-tools` 齐） | **分支覆盖率** | ✅ **已装** |
| `cargo-llvm-cov` | **0.9.0** | 覆盖率 | ✅ 就位 |
| `shellcheck` | **0.11.0**（口径 **`-S warning`**） | TG-6 | ✅ 就位 |
| `protoc` | 36.0 | （本 Issue 不需要） | — |
| 系统 | macOS 26.6.2 / Apple M5 Max / 18 核 | 覆盖率耗时 | ✅ |
| **新增前置** | **无**——nightly / cargo-llvm-cov / shellcheck **均已就位** | — | ✅ |

## 13. 关键坐标（供 S5 引用）

- **提取面（七族候选）**：F1 `(^|[^[:alnum:]_])grep([[:space:]]|$)`=**285**｜F2 `\[\[?[[:space:]]|(^|[^[:alnum:]_-])-(eq|ne|lt|gt|ge|le)([^[:alnum:]_]|$)`=**611**｜F3 `(^|[[:space:]])case[[:space:]].*[[:space:]]in([[:space:]]|$)`=**73**｜F4 `command[[:space:]]+-v|type[[:space:]]+-[pP]`=**10**｜F5 `(^|[;|&(]|&&|\|\||then|do|else|elif|if|while|!)[[:space:]]+test[[:space:]]`=**8**｜F6 `(^|[^[:alnum:]_-])(cmp|diff)([[:space:]]|$)`=**23**｜F7 `(^|[^[:alnum:]_-])kill[[:space:]]+-0|kill[[:space:]]+-s[[:space:]]+0`=**2** ⇒ **并集 N = 980**
- **§9 的 4 处失效点坐标**：`gate.sh::gate_criteria()` 的 `coverage` 分支（**判据仅"工具可运行"**）；`gate.sh::coverage_ignore_regex()`（`:134-135`，**已含 `sed -e 's/|*$//'` 剥离**）；`gate.sh::run_coverage()`（**扫描面未断言**）；负例套件的**写死基线**模式（History：Issue #67 §22b）
- **关键行**：`check-coverage-ignore.sh:44`（`if diff -u`，覆盖率门禁的 **PASS/FAIL 核心判定**）｜`run-with-timeout.sh:59`（`if ! kill -0`）｜`sync-standard.sh:289`（`exit !found`）
- **覆盖率**：stable 行报告 + nightly 分支报告（TG-4 须**各自独立 `CARGO_TARGET_DIR`**）；排除正则 `/protobuf/|/OUT_DIR/|\.pb\.rs$`（载体 `scripts/coverage-ignore.txt`，**3 条，未改**）
- **shellcheck 2 条**：`scripts/negative-tests.sh:1204`（SC1090）/ `:1509`（SC2034 `out23b`）
- **门禁**：`EXPECTED_GATE_COUNT=9`（`gate.sh:35`）；`GATES_ALL` = `unit coverage conformance smoke perf e2e ci-check standard locale-robust`
