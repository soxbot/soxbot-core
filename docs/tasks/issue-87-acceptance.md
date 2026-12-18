# Issue #87 验收测试报告（S6 · test-acceptor）

- 验收模型：test-acceptor（独立于实现者；本报告全部结论 = 本次实测复跑，未引用任何旧报告充当证据）
- 验收对象：Issue #87（TW-1 清零 + TW-2 接入，方案 C）@ `chore/87-negative-gate` `180e51d`（11 笔提交，基线锚 `main@5d9244c`；全分支 diff = 9 文件：4 脚本 + 5 文档）
- 结论：**B（89/100）** —— AC-1..AC-4 全部以独立复跑证据通过、断言零弱化（多处加强）、双 locale 全量对照一致、审计面零漂移、过程合规（R1–R6）零触碰；4 项非阻塞 finding 已登记（F-1 遗留 worktree / F-2 台账演练口径不精确 / F-3 lessons 声明过宽 / F-4 基线复现耦合全局标准态）。**允许进入 PR 阶段**（B ≥ B 门槛）。
- 产出文件：本文件（`docs/tasks/issue-87-acceptance.md`）
- 日期：2026-09-24｜环境：macOS，默认 locale `en_US.UTF-8`（§8 对照侧 `LC_ALL=C`）

---

## 0. 执行清单结果总览（按委派任务 8 面）

| # | 面 | 结果 | 证据 |
|---|------|------|------|
| 1 | AC-1 全套独立复跑 | **`NEGATIVE TESTS SUMMARY passed=193 failed=0 skipped=0`**（en_US.UTF-8 与 LC_ALL=C 两侧均 193/0/0） | `/tmp/issue-87-acc-negative.log`、`/tmp/issue-87-acc-negative-C.log` |
| 2 | 四族逐条转绿 + 断言未弱化 | 21 条基线 FAIL 对应用例**逐条**本次实测 PASS；diff 抽查 5595ea8/b568b42/4321575 三笔断言零弱化（族(d) delta 断言属**加强**） | §2.1、§2.2 |
| 3 | 非恒真证据三件套 | 台账三件套核对 + **②锚扰动独立重演成功**（NI 层拦截 + 内部一致性 fail-closed + TC-G-9 三重失配）；③合成 NI 四象限在套件内自证（日志证据行齐） | §2.3 |
| 4 | AC-2 双向演练 | `--files` 四向 + 真实未暂存变更双向（`--base HEAD` 隔离）均符合；`gate.sh all` **10/0/0 rc=0**；gate.sh 逻辑零改动（diff 仅 usage 注记） | §2.4 |
| 5 | AC-3 发布门第 4 步 | release-gate.sh **零改动**；`:201` PLAN 文案 = `:294` 实跑命令；workflow/testing-gates 双轨口径与实测调度一致 | §2.5 |
| 6 | AC-4 锚安全 | TC-G-9 在 HEAD 绿（锚=10、10 元白名单、branches=10、independent）；加 fake-gate 不同步锚 ⇒ 必红（独立重演） | §2.3/§2.6 |
| 7 | TW-2 附带面 | `gate.sh standard` PASS、`check-standard-drift.sh` rc=0、`sync-standard.sh`「无变更（共 15 个文件）」；审计面复跑 N=1338/25 文件、`--classify` rc=0 未归类=0；lessons §10 四条×5 要素完整 | §1、§2.7 |
| 8 | 过程合规 | 11 笔提交全 `liangbo-odn <liangbo@onedotnet.com>`、零 Co-authored-by、提交信息规范、无 `.github/workflows`、ci-check rc=0 | §3 |

---

## 1. 门禁执行结果

| 门禁 | 命令 | 结果 | 证据 |
|------|------|------|------|
| 全量负例（默认 locale） | `bash scripts/negative-tests.sh` | **`passed=193 failed=0 skipped=0`** | `/tmp/issue-87-acc-negative.log` |
| 全量负例（C locale，§8 对照） | `LC_ALL=C bash scripts/negative-tests.sh` | **`passed=193 failed=0 skipped=0`**；判定行 193 行两侧 `diff` 为空、跳过行两侧均 0 行 | `/tmp/issue-87-acc-negative-C.log` |
| 全量门禁 | `bash scripts/gate.sh all` | **`GATE SUMMARY passed=10 failed=0 not_implemented=0`**（rc=0；negative 不在 all 集合，计数维持 10） | 本次终端实测 |
| 标准漂移 | `bash scripts/gate.sh standard` / `bash scripts/check-standard-drift.sh` | PASS / rc=0 | 本次终端实测 |
| 标准同步状态 | `bash scripts/sync-standard.sh` | 「无变更（全局标准已与真源一致，共 15 个文件）」，仓内零副本改动 | 本次终端实测 |
| 判据审计面 | `bash scripts/gate-judgment-audit.sh`（+ `--classify`） | rc=0；**并集 N=1338、文件 25、逐文件合计 1338**（与审计表登记一致，零漂移）；`--classify` rc=0、未归类=0、K6o=4 | 本次终端实测 |
| 禁止 CI 路径 | `bash scripts/gate.sh ci-check` | rc=0（无 `.github/workflows`） | 本次终端实测 |
| 基线锚复跑（main@5d9244c） | 临时 worktree 全套 | `passed=171 failed=22 skipped=0`；22 = 21（四族等价集，族(d) 1 行被环境翻绿）+ 2（TC-X-7/8 环境性假红）——**根因已归因**（见 §2.8 / F-4），非本分支回归 | `/tmp/issue-87-acc-baseline.log`（worktree 用后已移除） |
| 覆盖率 | — | N/A（chore：全分支零 Rust 代码变更；`git diff main..HEAD --stat` = 4 脚本 + 5 文档） | §0 |

> 基线 worktree 与锚扰动 worktree 均已 `git worktree remove --force`；`git worktree list` 仅剩主仓与既有遗留 `/private/tmp/probe87`（见 F-1，非本次验收产物）。两轮全套（双 locale）+ `gate.sh all` 复跑后主仓树均保持干净。

## 2. AC 验证

### 2.1 AC-1：全套 193/0/0 + 四族逐条转绿

本次独立复跑（默认 locale）`passed=193 failed=0 skipped=0`，`[FAIL]` 计数 0、跳过行 0。基线 21 FAIL 四族对应用例**逐条**实测（grep 本次日志）：

| 族 | 用例 | 本次结果 |
|---|---|---|
| (a) ×12 | TC-8-2 / TC-8-10 / TC-14-2 / TC-14-3 / TC-14-6 / TC-14-F7 / TC-14-F8 / TC-17-1b / TC-17-1c / TC-17-5 / TC-17-6 / TC-23-2 | 12/12 全 PASS |
| (b) ×1 | TC-G-9 | PASS×1（`EXPECTED_GATE_COUNT=10`｜GATES_ALL 实际 10｜集合=[ci-check conformance coverage e2e locale-robust mapping perf smoke standard unit]｜缺判据 0｜分支对照 independent） |
| (c) ×1 | TC-G-1 | PASS×2（表 N=1338、文件 25、合计 1387、逐族 F1=382 F2=818 F3=109 F4=14 F5=9 F6=40 F7=6 F8=5 F9=4、§4① [1328 1338 0] 与脚本实测逐项同源；`--classify` 子空间 rc=0） |
| (d) ×7 | TC-AC3-2 | PASS×7（打桩前非零 / 目标 synth-ni 机械选定 / 不在 passed / passed 10→11 / NI 1→0 / 迁入 passed / 移出 NI）+ TC-AC3-2-S1 补充 PASS×4 |

### 2.2 反投机：断言未弱化（三笔关键 diff 逐条抽查）

- **5595ea8（族a）**：处方表 12 条与实 diff 逐条对上——9 处埋障/断言点改 `$G_DST_WF`/`$G_DST_ROLES`（map 右列机械派生）；TC-8-10/TC-14-2 **断言不动**（真因为间接用例）；TC-17-6 属改断言但语义保留（「同步成功 + roles.md 落位正确 + 无残留」，夹具随 map 派生，非改恒真）。`map_dst`/`map_src` fail-closed + 启动期正反例自证（未知 src rc=1 → exit 2）。TC-8-2 断言由 `grep -q` 改 `grep -qF`（字面量，防 BRE 陷阱，属加强）。
- **b568b42（族b）**：锚仍为**独立硬编码**（`=10` + 10 元白名单字面量，未动态派生，AC-4 约束保留）；ko 分支文案陈旧期望（10→independent）修正；ok 文案登记集同步补 mapping。无断言削弱。
- **4321575（族d）**：7 行断言语义**全保留**；两条 delta 断言由 `assert_eq`（成功路径只打点不入账）改为 `if/ok/ko`（成功计入 [PASS] 台账）——属**加强**；空 TARGET_GATE 下 case 模式空转致次生假红的修复属真缺陷修复（收拢进 else 分支，空门禁名不再进入任何 case 匹配）；注入器三改点自证 + sha256 前后对照，fail-closed。
- 辅助笔：389dde3（locale 违规单行修复）、3a0f22d（审计表回写同提交 + K6 登记 3 条）、0836c4d/5ecd7c7/bbeae08（TW-2）diff 均核对，无越界。

### 2.3 非恒真证据三件套（台账核对 + ② 独立重演）

- **① 复埋障 3 红精确命中**：台账记录（/tmp/issue-87-tw1-progress.md；证据 worktree 已清理）；本次以 §2.2 diff 审查 + 派生断言结构复核佐证（埋障点全部经 map 派生 ⇒ 埋错路径必漂移出判定面）。
- **② 锚扰动——本次独立重演**（临时 worktree `/tmp/issue-87-acc-evi`，HEAD=180e51d + 扰动提交，用后 `remove --force`）：向 gate.sh `GATES_ALL` 追加 `fake-gate`（不同步计数/锚/判据）后：
  - a) `gate.sh all` **即刻退化**：`probe_fake-gate: command not found` → `NOT IMPLEMENTED: fake-gate 缺失: 未登记的判据`（gate_criteria 落 `*)` 分支）→ `内部一致性失败：实际执行 11 个门禁，期望 10 个 → fail-closed`，**rc=2**，`GATE SUMMARY passed=10 failed=0 not_implemented=1`（未登记门禁被 NI 层拦截，多重锁第一层）；
  - b) 按 TC-G-9 原判定管道隔离复算 ⇒ **三重失配**：`decl=10 vs 词数=11 ✗`｜集合含 `fake-gate` ∉ 10 元白名单 ✗｜`gate_criteria 分支 10 vs 词数 11（mismatch）✗` ⇒ TC-G-9 必红（第二层）。
- **③ 合成 NI 四象限**：4321575 内置自证，本次日志证据行齐（注入 sha256 前后对照 + 三改点自证；打桩前 NI=[synth-ni] rc=1；打桩后 passed 10→11 / NI 1→0；TC-AC3-2-S1 注入必败用例 ⇒ failed 计数语义保留）。

### 2.4 AC-2：轻轨接入（双向 + 计数面）

- `--files` 四向：`scripts/gate.sh` → `locale-robust,ci-check,negative`（含 ✓）；`scripts/negative-tests.sh` → 含 ✓；`README.md` → `ci-check`（不含 ✓）；`tools/foo.sh`（scripts 外 .sh）→ `locale-robust,ci-check`（不含 ✓）。
- 真实未暂存变更双向（`--base HEAD` 隔离，避免默认模式 `main...HEAD` 分支 diff 支配；用后即复原，树净）：A1 `scripts/gate.sh` 追加一行 → `gates=locale-robust,ci-check,negative` ✓；A2 `README.md` 追加一行 → `gates=ci-check` 不含 ✓。
- 计数面：`gate.sh all` → **10/0/0（rc=0）**；`git diff main..HEAD -- scripts/gate.sh` = **仅 usage 轻轨注记 4 行**，`GATES_ALL`/`EXPECTED_GATE_COUNT`/`gate_criteria` 零改动（TC-G-9 本次 PASS 佐证）。
- ⚠ 台账口径注记（F-2）：实现台账 T10「真实未暂存变更演练 A2 → gates=ci-check」未记录隔离方式——默认模式（`main...HEAD` ∪ 工作树 diff）在 11 提交分支上恒含 negative，无法得出该输出；结论本身正确（--files / --base HEAD 双向均已独立复现），属**证据方法学记录不精确**。

### 2.5 AC-3：发布门第 4 步 + 文档一致性

- `release-gate.sh` 全分支**零改动**；`:201` PLAN 文案「`scripts/negative-tests.sh`（全量 TC 回放）」与 `:294` 实跑命令逐字一致。
- `workflow.md` §2.3「条件触发门禁」段（仅 scripts/** 机械触发、不进 all 集合、已提交树上跑）与 §2.5「全量门禁补跑负例」条，均与本次实测调度行为一致；`testing-gates.md` §1 表「全量 TC 回放（negative）」行 A（条件触发）+ B（发布门第 4 步）双轨口径与实际一致。
- `AGENTS.md` 无逐门禁清单 → 同步点⑤不适用（台账判断正确）。

### 2.6 AC-4：锚安全（加门禁不同步锚必红）

- HEAD 上 TC-G-9 绿（§2.1）；
- 「加第 11 门禁不同步锚」场景 = §2.3 ② 独立重演（fake-gate：NI 拦截 + 三重失配，TC-G-9 必红）。

### 2.7 TW-2 附带面

- `sync-standard.sh` 复跑 → 「无变更（全局标准已与真源一致，共 15 个文件）」（TW-2 T9 首轮同步后状态稳定）；`gate.sh standard` PASS（含 `NO-GLOBAL-WRITES violations=0 checked=24`）；`check-standard-drift.sh` rc=0；同步后 `git status` 干净（仓内零副本改动）。
- 审计面前后对照复跑：`gate-judgment-audit.sh` ⇒ N=1338 / 25 文件 / 逐文件合计 1338，与 `docs/agents/gate-judgment-audit.md` 登记值一致（T7 拆双分支后**审计面零漂移**声明复核成立）；`--classify` rc=0、未归类=0、K6o=4。
- `lessons.md` §10 四条（heredoc 展开时机 / 私有符号不被 glob 继承 / AC-Y-8 字段口径 / sort collation 折叠）逐条核对：**五要素齐**（触发条件/机制/实证/强制动作/口诀），①④ 含本机实证命令与输出；10.4 的 Z9 折叠例与 lessons 纪律自洽（唯「全部 sort 均带 LC_ALL=C」声明口径过宽，见 F-3）。

### 2.8 基线锚复核（22 vs 21 的归因）

main@5d9244c 独立复跑 = `passed=171 failed=22`，其中：
- **21 条等价集**：族(a) 12 + TC-G-9 1 + TC-G-1 1 + 族(d) **6**（台账登记 7；差的 1 行 =「打桩前 all 竟为零」，本次因 standard 门禁在基线 worktree 失败（9/1/0）使 `RC_BEFORE=1` 被环境翻绿）；
- **2 条环境性假红**：TC-X-7 / TC-X-8（正向对照跑 `check-phasing-consistency.sh`，其 AC-11 调 `check-standard-drift.sh`——**全局标准目录**（~/.pi/agent）现为**分支态**（T9 已同步），与 main 真源 diff ⇒ `DRIFT: docs/agents/templates/workflow.md` ⇒ rc=1 ⇒ 假红。实测复现：基线 worktree 内 `check-standard-drift.sh` 输出 DRIFT、`check-phasing-consistency.sh` `[FAIL] AC-11 标准漂移检查 rc=1（期望 0）`）。
- 归因结论：**非本分支回归**——22−21 的全部差量（+2 假红、−1 翻绿）同源于「全局标准目录已随 TW-2 前移到分支态」这一可变共享状态；四族构成与 Issue 登记一致。该耦合已登记为 F-4（测量复现性）。

### 2.9 AC 逐条结论

| AC | 结果 | 证据 |
|----|------|------|
| AC-1（21 基线清零，193/0/0） | **通过** | §2.1（双 locale 两侧 193/0/0；四族逐条 PASS） |
| AC-2（轻轨条件接入，方案 C） | **通过** | §2.4（双向演练 + 10/0/0 + gate.sh 逻辑零改动） |
| AC-3（发布门第 4 步不受影响 + 文档一致） | **通过** | §2.5 |
| AC-4（TC-G-9 锚安全：加门禁不同步锚必红） | **通过** | §2.1（HEAD 绿）+ §2.3②（扰动必红，独立重演） |

## 3. 反投机检查

- [x] **无跳测/禁测**：两侧全量 `skipped=0`、跳过行 0；全分支 diff 无 skip/xfail/注释断言/删用例（族(d) 重设计为等价迁移 + 加强）。
- [x] **断言有效（抽查）**：§2.2 三笔关键 diff 逐条对照；锚扰动独立重演证明 TC-G-9 非恒真；TC-AC3-2 注入器三改点自证 + sha256 对照；map 派生启动正反例自证。
- [x] **覆盖率为真实复跑数据**：全部数字（193/0/0 ×2 locale、10/0/0、N=1338、drift rc=0、sync 15 文件）均为本次实测；chore 无 Rust 变更，覆盖率口径 N/A。
- [x] **用例与 AC 映射完整**：AC-1↔TC-8/14/17/23 族+TC-G-9+TC-G-1+TC-AC3-2（§2.1 表）；AC-2↔classify 双向演练+gate.sh all 计数；AC-3↔release-gate 文案/实跑一致；AC-4↔TC-G-9 锚+扰动重演。
- [x] **门禁真实执行**：无任何「未跑先勾」；issue-87.md 验收记录区由实现者预填的 TW-1/TW-2 证据行，本次已由验收官独立复跑全部覆盖确认（评级行此前未勾，本次由验收官落笔）。
- [x] **LC_ALL=C 纪律**：套件内 94 处 `LC_ALL=C`；§8 双 locale **全量**复跑判定行逐行 diff 为空（193=193）——较 #63 的三层替代证据更强；6 处无前缀 sort 均在纯 ASCII 面（见 F-3）。**【#89 订正】实为 7 处命令位裸 sort**（:180/:183/:939/:941/:983/:1167/:1426；原记录 2+2+2+1 分组误数为 6）。

## 4. 品质维度评估（D1–D12）

| 维度 | 结论 | 问题 | 建议 |
|------|------|------|------|
| D1 功能设计 | **达标** | — | AC-1..4 全部独立复跑证据；结构性根因（夹具沉旧路径）以 map 机械派生根治，非逐条打补丁 |
| D2 代码规范 | **达标** | — | map 派生函数 fail-closed + 启动自证；注入器自证；注解形态描述避免自指命中；判定行一条一 claim（K6 可归类） |
| D3 UI 审美 | N/A（无 UI） | — | — |
| D4 UX 易用性 | 达标 | — | 触发口径（仅 scripts/**）、gate.sh usage 注记、workflow.md 次序说明（先提交后跑）齐备；报文可定位（逐用例 [PASS]/[FAIL] + 打点行） |
| D5 生产运维便利性 | 基本达标 | F-1 遗留 worktree `/private/tmp/probe87` | 合并前 remove；回滚 = git revert（11 笔干净链） |
| D6 可观测性 | **达标** | — | 判定行逐条 + sha256 前后对照 + 审计表 N 漂移史机器问责（TC-G-1 接入） |
| D7 可靠性 | 基本达标 | F-4 基线复现耦合全局标准可变态 | 基线复跑建议隔离 PI_AGENT_DIR（临时全局副本）后再测历史态 |
| D8 性能与资源 | **达标** | — | 全套 ≈6 分钟/次（双 locale 共 3 轮全程无异常）；临时目录/worktree 用后即清 |
| D9 安全 | **达标** | — | R1/R2/R3 实测绿；注入面全部限于临时 worktree/tempdir，无主仓写入 |
| D10 兼容与迁移 | **达标** | — | 审计面 1271→1329→1338 同提交回写、K6 30→32 连续；GATE_ORDER 尾部追加不破坏既有序；release-gate/drift/sync/standard-map 零改动 |
| D11 文档与交付 | 有瑕疵 | F-2 台账演练口径；F-3 lessons 声明过宽 | PR 描述补注；下轮订正 |
| D12 测试真实性 | **达标** | — | §3 全项核对；三件套含 ② 独立重演；双 locale 全量一致；基线偏差主动归因而非抹平 |

## 5. 评分与扣分台账

| # | 事项 | 扣分 | 依据 |
|---|------|------|------|
| F-1 | 遗留 worktree `/private/tmp/probe87`（5595ea8，detached）未清理——`git worktree list` 可见；台账声称证据 worktree「均已 remove --force」，该残留与声明不符（环境收尾瑕疵，不影响任何门禁） | **−2**（D5） | 合并前 `git worktree remove --force /private/tmp/probe87` |
| F-2 | TW-2 台账 T10「真实未暂存变更演练 A2 → gates=ci-check」未记录隔离方式：默认模式取 `main...HEAD` ∪ 工作树 diff，在 11 提交分支上**恒含 negative**，按字面无法复现该输出（实际须 `--files` 或 `--base HEAD`）；行为结论本身正确且本次双向复现，属**证据方法学记录不精确**（与 #63 F-2 同病族：台账精度） | **−4**（D11/D12） | PR 描述补注实际隔离方式；下轮台账模板加「演练命令原文」字段 |
| F-3 | `lessons.md` §10.4「本仓负例套件内**全部**集合比对 sort 均带 LC_ALL=C 前缀」声明过宽：实测 negative-tests.sh 有 **7 处** sort 无该前缀（【#89 订正：原误记 6】ni_set/passed_set :180/:183、备份目录选择 :983/:1167、sort -z 快照 :939/:941、snap17 :1426；另 :1742 注释与 :4110 模式串为非命令位伪命中），均在**纯 ASCII 面**（门禁名/路径/locale 不折叠 ASCII 差异），实际无害——但「全部」与实测不符 | **−2**（D11） | 声明改「集合语义比对处均带；ASCII 确定性面除外」或补齐前缀 |
| F-4 | 基线锚复现耦合**全局标准目录**可变态：TW-2 同步后全局=分支态 ⇒ main@5d9244c 基线复跑得 22 而非 21（TC-X-7/8 假红 + 族(d) 1 行翻绿，§2.8 已归因）。属套件设计固有（drift 判据对照真实全局目录），非实现缺陷；但「历史基线可原样复现」不成立，验收/回溯口径须带环境归因 | **−3**（D7/D12） | 基线复跑先用 `PI_AGENT_DIR` 指向临时全局副本（sync 到目标历史态）再测，实现 hermetic |
| — | fastlane.md 无 #87 条目 | 0（不计入） | 本仓惯例合并时回填（#63 同口径）；**合并步骤须补** |
| — | issue-87.md 验收记录区证据行由实现者预填 | 0（nit） | 本次验收官已独立复跑全覆盖并落最终评级 |

**总分 100 − 11 = 89 ⇒ 评级 B**（A ≥ 90 需「无可挑剔项」；F-2 属证据口径精度瑕疵、F-4 属复现性耦合，不满足 A 定义；无 blocker/major）。

## 6. 缺陷与修正

| 编号 | 说明 | 归属 | 处理 | 复跑结果 |
|------|------|------|------|----------|
| F-1 | 遗留 worktree probe87 | 环境/测试基建 | 登记待清（验收官不代清他人活动产物）；合并前由实现角色 remove | 待清后 `git worktree list` 复核 |
| F-2 | 台账演练口径不精确 | 交付文档（/tmp 台账 + issue-87.md 摘述） | 登记不改（结论已独立复现）；PR 描述补注 | N/A |
| F-3 | lessons 声明过宽 | 标准真源（lessons.md §10.4） | 登记为非阻塞改进项（下轮标准面改动时一并订正；属 docs/agents/templates/**，验收官不得改） | N/A |
| F-4 | 基线复现环境耦合 | 套件设计（非本分支缺陷） | 登记改进建议（PI_AGENT_DIR 隔离）；本次验收已按「环境归因 + 四族等价集」口径确认基线 | N/A |

> 无产品代码缺陷需上报修正闭环；本次验收未修改任何产品/测试文件（含 negative-tests.sh）——全部以复跑与重演取证。

## 7. 待业主确认（≤3 条，含默认推荐）

| # | 事项 | 选项 | 影响 | 默认推荐 |
|---|------|------|------|----------|
| 1 | F-1 遗留 worktree 是否合并前清理 | A. 实现角色 remove；B. 保留观察 | 无门禁影响 | **A**（一行命令，消除收尾瑕疵） |
| 2 | F-3 lessons「全部 sort」声明是否本批订正 | A. 本批随验收提交一并订正（改一行 + sync + standard 复跑）；B. 下轮标准面改动时订正 | 订正须动 `docs/agents/templates/**` + sync-standard（15 文件面） | **B**（非阻塞、避免为 nit 扩大标准同步面；PR 描述注明） |
| 3 | 基线锚口径（F-4）：22≠21 已归因为环境耦合，是否在 Issue 收口评论中正式登记该口径 | A. 收口评论登记「基线锚绑定全局标准态，历史复现须先归因」；B. 追加 hermetic 改造任务（新 Issue） | A 零成本；B 涉套件设计 | **A**（B 可另立案，不阻塞本 Issue） |

## 8. 已核对项

- [x] AC 可测性（AC-1..4 均有机械判据 + 本次复跑输出）
- [x] 边界与异常（空 NI 集合判 FAIL 拒绝「观测值充数」；注入未命中三改点 fail-closed；空 TARGET_GATE 收敛；未知 map src 拒绝）
- [x] 数据兼容与迁移（审计面/ K6 漂移史同提交连续；无 schema 变更）
- [x] 性能与容量（全套 ≈6 分钟，双 locale 3 轮全程稳定）
- [x] 安全（R1 无 workflows、R2 身份合规、注入面隔离、fail-closed 全链）
- [x] 可观测性与运维（判定行/打点行/汇总三态；N 漂移机器问责）
- [x] 测试计划覆盖 AC（§3 映射）
- [x] 任务拆分（双 TW 依赖串行执行，diff 面 9 文件全在界内，无越界）

## 9. 回执

- 命令与产物：`/tmp/issue-87-acc-negative.log`（HEAD 全量·默认 locale 193/0/0）、`/tmp/issue-87-acc-negative-C.log`（HEAD 全量·LC_ALL=C 193/0/0）、`/tmp/issue-87-acc-baseline.log`（main 基线 171/22，归因见 §2.8）；进度 `/tmp/issue-87-accept-progress.md`。
- 环境收尾：基线与锚扰动两个演练 worktree 均已 `remove --force`；主仓工作区 clean、无 staged 文件；遗留 `/private/tmp/probe87` 登记 F-1 待清。
- 覆盖率：chore（脚本/文档），无 Rust 代码变更，覆盖率口径不适用；替代证据 = 全套负例双 locale + gate.sh all 10/0/0 + 审计面 N=1338 零漂移。
- 遗留（非本变更回归）：无；fastlane 记账按本仓惯例合并时回填（合并步骤须补一条 #87）。
