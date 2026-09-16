# Issue #63 — chore(principles): 快照断言脆弱面收窄（**方案 a + d**；a 的一手配置实测已完成）

- 类型：chore（**配置 + 脚本 + 断言**）
- 状态：**S4 完成**（2026-09-14；基线已实测采集，等待 S5 实现）
- 分支：`chore/63-pi-lens-snapshot-hardening`（基线 `e0db2e4` = `main`；**在独立 git worktree 中进行**，因 `#64` 的验收仍待跑）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/63>
- 设计文档（真源）：**见 Issue 正文 v3.4**（§1 背景与证据（**全实测**）/ §2 修订记录（v1→v3.4）/ §3 范围 / §4 AC-0a·0b·1·2·3·4 / §5 设计（四方案 a/b/c/d + mermaid）/ §6 测试计划 / §7 任务拆分 / §8 风险 / 立案自查 11 项）
- 版本：`0.1.0-dev`（基线 `e0db2e4`）——**S3 已裁定：不递增、不打 tag**
- 评级 / 评分：**待 S6**（台账见 §7）

> **本地真相源（R5）**：本文件与 Issue #63 正文（v3.4）必须一致。

## 1. 目标与 AC 摘要

**问题**：`scripts/sync-standard.sh` 处于 **sha256 + `:行号` 快照断言**之下。**pi-lens 的自动改写**（formatter 相位 shfmt / autofix 相位 markdownlint 等）会改 **sha256 + 行号** ⇒ **一次纯格式变更 = 一轮"全矩阵重核"**（**37 个契约口径行号引用 + `MX_SPEC` 36 条 + 1 处 sha256 + 1 处 `self-sha256` 自锚 = 75 个必改点**）。`#59` 已给出**当下处置纪律**（第 5 要素），本 Issue 处理**根因/脆弱面**。

**目标（S3 裁定：方案 a + d）**：
- **a**：用 **`.pi-lens.json`** 在本仓**关掉"改写我文件"的两个相位**（**formatter + autofix 两键都写**）⇒ 从**源头**消掉"纯格式事件"；
- **d**：把 **sha256 基准**从"原始字节"改为"**格式不敏感**"（对**结构空白**归一化）⇒ 即使**将来又冒出别的改写源**（他人手改 / 新工具 / 我们忘了关），**基准也不再漂移**；
- **b（语义锚）不选**（须改 `mx_check` + `MX_SPEC` 36 条，成本高）；**c（维持现状）不选**（#59 纪律只是兜底）。

### 1.1 S4 实测的环境事实（**写死供实现**）

| 项 | 实测值（2026-09-14，分支点 `e0db2e4`，**独立 worktree**） |
| --- | --- |
| **被快照断言保护的对象** | `scripts/sync-standard.sh` = **482 行** / sha256 = **`9f9392a56bb7c207…`**（与 `threat-matrix.md` 的基准**逐字一致** ✅） |
| 必改点构成（**现状 c**） | **75** = **37**（契约口径 `:行号` 引用，反引号限定、排 `check-standard-drift.sh:`）+ **36**（`negative-tests.sh` 内 `MX_SPEC`）+ **1**（`threat-matrix.md` 的 sha256 基准）+ **1**（`self-sha256` 自锚） |
| 计数口径 | 契约口径 × §1 = **37**；契约口径 × 全文件 = **37**（**契约引用全部位于 §1**）；窄模式 `:[0-9]{1,3}` × §1 = **38** |
| 机械执行者 | `negative-tests.sh` 的 **`TC-26-1` / `TC-26-2` / `TC-26-3` / `TC-26-3-S1`**（`#26`/`#57` 遗产） |
| **检查器基线** | `bash scripts/check-no-global-writes.sh` ⇒ **`violations=0 checked=15 rc=0`** |
| **性能基线** | `time bash scripts/check-no-global-writes.sh` ⇒ **real 0.560s** |
| **全量负例基线（双 locale）** | 默认与 `LC_ALL=C` 各：**`passed=133 failed=0 skipped=0`** |
| 漂移 | `bash scripts/check-standard-drift.sh` ⇒ **OK（13 个文件与真源一致）** |
| 门禁数 | `gate.sh`：`EXPECTED_GATE_COUNT` = **9** |
| 映射面 | `sync-standard.sh` **在** `scripts/standard-map.txt`（标准真源映射面）⇒ **改动须 `sync` + `drift` 复核**；`negative-tests.sh` / `check-no-global-writes.sh` **不在**映射面 |
| **pi-lens 配置面（一手实测，见 §1.3）** | 项目级配置文件 = **`.pi-lens.json`**（**本仓当前不存在** ⇒ 现在是"**未关**"状态）；`format.enabled` / `autofix.enabled` / `actionableWarnings.autoFix.enabled` 为 **project 作用域**（就近逐字段覆盖）；`format.mode` 为 **global**、默认 **`"deferred"`（在 `agent_end` 执行）** |

### 1.2 S3 裁定（**决策记录**，业主 2026-09-14 照准）

| # | 事项 | 裁定 | 落地要求 |
| --- | --- | --- | --- |
| **1** | **选哪个方案** | **a + d 组合**（正交可叠加：a 消源头、d 兜未来） | a 用实测到的键；d 不得弱化检出力（见 AC-2） |
| **2** | **若选 a：只关 formatter 还是连 autofix 一起关** | **两键都关**（`format.enabled` + `autofix.enabled`） | 实测两相位**独立**：单写 `format.enabled` **只停 formatter**，autofix 相位仍会改写 |
| **3** | 版本号 | **不递增、不打 tag** | — |

### 1.3 ★一手实测结论（主 Agent 实跑，4 档对照；**AC-0a / AC-0b 由此定论**）

| # | `.pi-lens.json` | 夹具（经 `write` 工具） | 实测输出 | 判定 |
| --- | --- | --- | --- | --- |
| **A** | **无**（基线） | 破损 markdown 表格 | `pi-lens applied autofix …` + `✅ Auto-fixed 1 issue(s) (markdownlint:1)` | 无配置 ⇒ **改写发生** |
| **B1** | `{"format":{"enabled":false}}` | 同上 | **`✅ Auto-fixed 1 issue(s) (markdownlint:1)` —— 改写照旧** | **`format.enabled:false` 阻止不了 autofix 相位** |
| **B2** | `{"autofix":{"enabled":false}}` | 同上 | 仅 `✓ Markdown clean`；`cat -n` 复核**文件保持破损原样** | **`autofix.enabled:false` ⇒ autofix 相位被停** |
| **C0** | 无 | `*.sh` 含 shfmt 可规范化偏离 | `write` 结果**仅** `✓ Shell clean`（无立即改写） | 与文档一致：**`write` 只立即跑 autofix；format 相位是 deferred** |

**文档权威依据（逐字）**：`pi-lens/docs/features.md`「Formatters」：「Repositories can disable **all immediate and deferred auto-format mutations** with `format.enabled: false` in `.pi-lens.json`. Likewise, `autofix.enabled: false` disables the **separate pipeline fixer phase** while **keeping formatter detection, lint dispatch, LSP synchronization, and diagnostics available**.」｜`settings.md:133`：`ignore` = 「Gitignore-style globs **excluded from every scan**」｜`settings.md:136`：`format.mode`（**global**）默认 `"deferred"` = **at `agent_end`**｜`settings.md:216` 规范示例即 `{ "format": { "enabled": false } }`｜`format.*` 键**仅** `format.enabled`(project) 与 `format.mode`(global) 两个。

**相位归属（用仓内真实事件判定）**：`git show 8a05de0` 的 hunk 是 `printf … "$0" >&2; exit 2` → **拆成两行**（纯行结构、语义等价）⇒ **formatter 相位（shfmt）**、**不是** lint fix ⇒ **要阻止"`sync-standard.sh` 被自动改写"，正确键是 `format.enabled`**。

**AC-0a 结论**：**支持** ⇒ 写 **`{"format":{"enabled":false},"autofix":{"enabled":false}}`**（**两键**，项目级、就近生效）。
**AC-0b 结论（订正）**：**不存在**"按文件只关格式化、**保留检查**"的粒度 —— `ignore` 是**全量排除（含检查）**；`format.enabled` 是**项目级全仓**；`rules.<id>.disable` 只筛诊断输出 ⇒ **原 AC-0b 的期望不成立**，真实可选只有 **(i) 全仓关格式化但保留检查** / **(ii) 全仓或按 glob 连检查一起排除**。

## 2. 依赖图

```mermaid
flowchart LR
    TW1["TW-1 端到端实测：**两键同写** 是否真能阻止 `sync-standard.sh` 被改写（AC-1 量化表）"] --> TW2["TW-2 实施 a（写 `.pi-lens.json`）+ d（格式不敏感哈希）"]
    TW2 --> TW3["TW-3 同提交重核：`threat-matrix.md` 基准 + `MX_SPEC` + `TC-26-*` + 任务文档"]
    TW2 --> AC2["AC-2 检出力不弱化（三类+★四类注入实测）"]
```

## 3. 任务清单

| Task | 内容 | 对应 AC | 实现者 | 验收 | 状态 |
| --- | --- | --- | --- | --- | --- |
| **TW-1** | **端到端实测"两键同写"**（写 `.pi-lens.json` 后，`sync-standard.sh` 的 deferred 改写是否真的不再发生）+ 补齐 **AC-1 的四方案量化表**（含**必改点数**） | AC-1 | `coder` | `pr-reviewer` | 待 S5 |
| **TW-2** | **实施 a**（提交 `.pi-lens.json`，两键）+ **实施 d**（把 sha256 基准改为**格式不敏感**；**须保检出力**，见 AC-2） | AC-2 | `coder` | `pr-reviewer` | 待 S5 |
| **TW-3** | **★同提交重核**（`#47`/`#57` 纪律）：`threat-matrix.md` 的基准 sha256 / `MX_SPEC` / `TC-26-*` / `docs/tasks/issue-63.md` | AC-2 / AC-4 | 主 Agent（`docs/**`）+ `coder` | `pr-reviewer` | 待 S5 |

**职责边界**：`coder` **只做仓库内改动并本地提交**；`gh` 写操作（Issue/PR/merge）一律由**主 Agent** 执行；**一个 worktree 一个写者**。

### 3.1 d 的设计约束（**写死，防"悄悄弱化"**）

**(d) 的归一化只允许吃掉"结构空白"，不得吃掉"字面内容"**：
- **允许归一化**：行首/行尾空白、空行、**行续 `\`+换行**、**`;` ≡ 换行**（等价切分）；
- **禁止归一化**：**引号/heredoc 内部的空白**（`echo "a  b"` vs `echo "a b"` 是**语义变化**，必须仍被检出）；
- ⇒ 实现上**必须**是"**引号感知的**空白归一化"（粗粒度引号状态机即可：`"` / `'` 配对 + `\` 转义）；**若实现者选择"简单挤空白"（`tr -s '[:space:]'`），即视为弱化检出力 ⇒ 直接不通过**。

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | 判据 | TC | Task |
| --- | --- | --- | --- |
| **AC-0a**（项目级关格式化） | 写 `.pi-lens.json` 并**实测行为变化** | 已由主 Agent 一手实测（§1.3 四档） | — |
| **AC-0b**（按文件豁免格式化） | 结论明确（键名 + 实测 / 明确"不存在"） | 已定论：**不存在**（§1.3） | — |
| **AC-1**（四方案量化） | 每方案给出收益/成本/对机械断言的影响/可逆性 + **必改点数**：**c = 75**、**a = 0**（**以两键都写为前提** ⇒ 须 TW-1 端到端实证）、**b ≈ 2**、**d 单独 ≈ 74**、**b+d ≈ 0** | TC-63-1 | TW-1 |
| **AC-2**（实施；**检出力不弱化**） | **四类注入**实测：① 删关键字 ② 行移位不改语义 ③ 语义变但关键字仍在 ④ **★字符串内空白变化（新增，must be caught）**；+ 负例 + `sync`/`drift` | TC-63-2 / TC-63-3 | TW-2 / TW-3 |
| **AC-3**（若选 c） | 决策记录成文 —— **本案选 a+d ⇒ 不适用** | — | — |
| **AC-4**（每条结论给命令 + 实测值） | 每条断言须附命令与实测输出，**不得出现无命令断言** | TC-63-4 | 全程 |

**测试计划（Issue §6）**：`TC-63-1`（配置面 + 四方案量化）｜`TC-63-2`（四类注入实测，含 ★④ 字符串内空白）｜`TC-63-3`（负例成对 + 双 locale 全量）｜`TC-63-4`（逐条命令复跑）。

**门禁启用声明**：配置 + 脚本 + 断言 ⇒ 启用 **`standard`**（含检查器）+ **`drift`**；`negative-tests.sh` **手工**（双 locale）；**不启用** Actions/CI（**R1**）。

## 5. 门禁执行记录

### 5.1 基线（**S4 采集，改前**，分支点 `e0db2e4`；**独立 worktree**）

```console
$ git worktree add -b chore/63-pi-lens-snapshot-hardening /tmp/soxbot-63 e0db2e4
$ git status --porcelain | wc -l            # 套件的干净树前置
0
$ bash scripts/check-no-global-writes.sh | tail -1
NO-GLOBAL-WRITES SUMMARY violations=0 checked=15 rc=0
$ time bash scripts/check-no-global-writes.sh
real 0m0.560s
$ bash scripts/check-standard-drift.sh | tail -1
标准漂移检查: OK（13 个文件与真源一致）
$ wc -l scripts/sync-standard.sh ; shasum -a 256 scripts/sync-standard.sh
482  5480  scripts/sync-standard.sh            # 482 行 / sha256 9f9392a56bb7c207…
$ bash scripts/run-with-timeout.sh 900 bash scripts/negative-tests.sh | tail -1
NEGATIVE TESTS SUMMARY  passed=133 failed=0 skipped=0
$ LC_ALL=C bash scripts/run-with-timeout.sh 900 bash scripts/negative-tests.sh | tail -1
NEGATIVE TESTS SUMMARY  passed=133 failed=0 skipped=0
```

### 5.2 改后（**S5 填写**）

| 项 | 期望 | 实测 | 判定 |
| --- | --- | --- | --- |
| `.pi-lens.json` 生效 | 两相位均停（端到端） | 待填 | — |
| 必改点数 | a ⇒ **0**（两键前提）；d ⇒ 基准不再随格式漂移 | 待填 | — |
| 四类注入（含 ★④） | ①–④ 各被检出 | 待填 | — |
| `drift` / `sync` | OK / 已 sync | 待填 | — |
| 全量负例（双 locale） | `133+N`/0/0 | 待填 | — |
| `gate.sh standard` | PASS | 待填 | — |

## 6. 评审与验收记录

### 6.1 立案与评审链（全在 Issue 评论）

| 阶段 | 结论 | 关键 |
| --- | --- | --- |
| **S2**（`issue-reviewer`/glm-5.3） | **需修改**（0b / **4 major** / 3 minor / 2 nit） | **F-1**「42 个引用」**范围未声明**（实为 **37**）｜**F-2**「pi-lens 配置面 0 个文件」**探查深度不足**（`-maxdepth 3` 差一层漏掉 npm 包）⇒ **方案 a 其实可行**｜**F-3** `ignore`（排除**扫描**）≠ 关**格式化**（**两个能力**）⇒ AC-0 须拆两问｜**F-4** 方案 b **不是"根治"**（sha256 锚仍在） |
| **S2b** | **需修改**（0b / **3 major** / 3 minor / 1 nit） | **M-1** 立案自查残留 v1 断言｜**M-2**「同口径 × 全文件 = 43」**不实**（实为 37）｜**M-3**「方案 d ≈ 0 点」**不实**（应 **74**，b+d 才 ≈ 0） |
| **S2c** | **需修改**（0b / **1 major** / 2 minor / 1 nit） | **R-1** §1.2 结论行仍写「42 个引用」（**修复未传播**）｜**R-2** d 的 off-by-one｜**R-3** §5 标题/mermaid 仍"三方案" ⇒ 自查 #6 变**不实** |
| **S2d** | ✅ **干净**（剩余 findings = 0） | — |
| **S2e** | **需修改**（0b / **1 major** / 3 minor / 1 nit） | **F-1** `a = 0` **未声明键集/相位前提**（两相位独立 ⇒ 单键证不出 0 点）｜**F-2** mermaid A 仍"该文件"框架｜**F-3** §1.4 能力表三处状态标记过时 |
| **S2f** | ✅ **可进入 S3**（0b / 0M / 2 minor） | **R-1** §1.4 **表头**仍写"待实测确认"（**修复未传播第 4 次**）｜**R-2** "两键 ⇒ 0 点"系**推定**未标注 ⇒ 两者**已在 v3.4 当场清零** |
| **S3**（业主） | **照准**（3 项，见 §1.2） | 业主 2026-09-14 以「继续」采纳主 Agent 建议（`a + d` / 两键都关 / 不递增） |
| **S4**（主 Agent） | **完成** | **独立 worktree** `chore/63-pi-lens-snapshot-hardening`（基线 `e0db2e4`）+ 本文件 + 基线实测（§5.1） |

### 6.2 S5 / S6 / S7 / S8（**待填**）

## 7. 评分台账 / 自请登记（**不掩饰**）

| 项 | 内容 |
| --- | --- |
| **自请登记（立案期，共 4 次同病）** | **「修复未传播」4 次**：①（M-1）改了正文忘改**自查表**；②（R-1）改了 §1.2 **表格**忘改**同节结论行**；③（R-3）改了自查 #6 忘改 **§5 标题/mermaid**；④（S2f R-1）改了表**内**三行忘改**表头**。**另一病种 2 次**：「**采信结论未按自声明口径复算**」（`43`、`73`）。**处置**：v3.4 起改术语/数字前**先 `grep -n` 出全部出现处**（含**表头/标题/前言句**等结构性位置），逐个判"改/有意保留"并报**残留计数**。**不请求豁免**。 |
| S2 扣分 | 无（S2 阶段不适用项目 §7 扣分；属"立案质量"自请登记） |
| S5/S6 扣分 | 待填 |

## 8. 变更日志

| 日期 | 阶段 | 内容 | 提交 |
| --- | --- | --- | --- |
| 2026-09-14 | S1 | 立案（v1，139 行；含立案自查 11 项） | — |
| 2026-09-14 | S2 → v2 | 4 major + 3 minor + 2 nit（含"探查深度不足"与"根治"失真） | — |
| 2026-09-14 | S2b → v3 | 3 major（采信未复算 / 自查残留 / d 收益高估）+ 3 minor + 1 nit | — |
| 2026-09-14 | S2c → v3.1 | 1 major（结论行 42→37）+ 2 minor + 1 nit | — |
| 2026-09-14 | S2d | **干净**（findings = 0） | — |
| 2026-09-14 | S2e → v3.3 | 1 major（`a=0` 补"两键"前提）+ 3 minor + 1 nit | — |
| 2026-09-14 | S2f → v3.4 | 2 minor（表头同步 / "0 点"标推定为 TW-1 责任） | — |
| 2026-09-14 | S3 | 业主**照准**（`a + d` / 两键都关 / 不递增） | — |
| 2026-09-14 | S4 | **独立 worktree** + 本文件 + 基线实测 | 本次提交 |

## 9. 已知限制与暴露的问题（**如实登记**）

1. **a 的效果边界**：`.pi-lens.json` 只对**尊重该配置的 pi-lens**生效（**别的工具/他人环境不会读它**）⇒ **a 不能覆盖"非 pi-lens 来源的改写"**；这正是要 **d** 叠加的原因。
2. **d 的检出力边界**：归一化只能吃掉**结构空白**；**引号内空白是语义**（AC-2 ★④ 强制要求检出）⇒ 实现必须是**引号感知**的；`$()` / heredoc / `[[ ]]` / `case` **不感知**（残余，须声明，**不得**写"已穷尽"）。
3. **必改点 0（方案 a）以"两键都写"为前提**，且**尚未端到端实证**（TW-1 负责）——**在此之前不得把 0 点当作已证**。
4. **AC-0b 的"按文件只关格式化"不存在**（实测）⇒ **本 Issue 只能整仓**关格式化。
5. **`sync-standard.sh` 在映射面** ⇒ 任何改动**必须 `sync` + `drift` 复核**；`d` 若改动基准**约定**，`threat-matrix.md` 的 sha256 行与 `self-sha256` 自锚**须同提交重核**（`#47`/`#57` 纪律）。
6. **本项目会话的 pi-lens 行为**：`format.mode` 默认 `deferred`（`agent_end`）⇒ **"提交后工作树变脏"是已知机制**（`#47` 第 5 要素已给处置纪律）；本 Issue 的 a 正是为**消灭该机制在"我文件"上的作用**。

## 10. 排除项（Out of scope）

- **不**选 b（语义锚）：须改 `mx_check` + `MX_SPEC` 36 条，成本高（**留在方案表内但不实施**）；
- **不**做完整的 shell/引号语义解析（超出文本级判定的既定边界）；
- **不**触碰 `#57` 运行时守卫 / `#59` 第 5 要素 / `#60` 判据 1b / `#64` 的 `{` 前缀识别；
- **不**引入 Actions/CI（**R1**）；**不**新增运行期依赖（bash 3.2 + coreutils）。
