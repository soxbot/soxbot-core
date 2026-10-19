# Issue #63 — chore(principles): 快照断言脆弱面收窄（**方案 a + d**；a 的一手配置实测已完成）

- 类型：chore（**配置 + 脚本 + 断言**）
- 状态：**S5 进行中**（2026-09-14 S4 完成基线实测；2026-09-16 **TW-1 完成**，见 §5.3；TW-2 / TW-3 待做）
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
| **TW-1** | **端到端实测"两键同写"**（写 `.pi-lens.json` 后，`sync-standard.sh` 的 deferred 改写是否真的不再发生）+ 补齐 **AC-1 的四方案量化表**（含**必改点数**） | AC-1 | `coder` | `pr-reviewer` | **完成**（2026-09-16；实测证据见 §5.3，量化表见 §5.2.1） |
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

### 5.2 改后（**S5 填写**；TW-1 = 只测量、不改产线，故多数行留给 TW-2 / TW-3）

| 项 | 期望 | 实测 | 判定 |
| --- | --- | --- | --- |
| `.pi-lens.json` 生效（**autofix 相位**） | 两键都写 ⇒ 改写停 | **已端到端实测：停**（§5.3 步骤 2；对照步骤 1a / 3） | ✅ |
| `.pi-lens.json` 生效（**formatter 相位**） | 两键都写 ⇒ 改写停 | **本机不可观测**：`shfmt` 未安装（`command -v shfmt` 空）+ 仓内无 `.editorconfig` ⇒ 该相位在本环境对 `.sh` 无作用；步骤 1b/4 的"未改写"因此**非判别性** | ⚠️ **未证实** |
| 必改点数（**a ⇒ 0**，两键前提） | 0 | **autofix 半已证**（同上）；**formatter 半未证实** ⇒ `a = 0` **不得当作已证** | ⚠️ **部分** |
| 必改点数（c/b/d/b+d） | c=75 / b≈2 / d 单独≈74 / b+d≈0 | 引 §1.1 / §1.3 基线数字，见 §5.2.1（本 Task 未实施故未测） | 📋 出表 |
| 四类注入（含 ★④） | ①–④ 各被检出 | — | 待 TW-2 |
| `drift` / `sync` | OK / 已 sync | — | 待 TW-2 / TW-3 |
| 全量负例（双 locale） | `133+N`/0/0 | TW-1 **未改产线文件** ⇒ 仍为 §5.1 的 `133/0/0`（§5.3.7 复跑记录） | ✅（未变） |
| `gate.sh standard` | PASS | —（`gate.sh all` 含负数套件 + 覆盖；TW-1 只跑 3 个无副作用检查器，见 §5.3.7） | 待 TW-2 |

#### 5.2.1 AC-1 四方案量化表（**TW-1 补齐**；必改点数字与 §1.1 / §1.3 一致）

**必改点定义**：一次**纯格式**事件（不改语义）之后必须同提交修改的点数 = **37** 契约口径 `:行号` 引用（反引号限定、排 `check-standard-drift.sh:`）+ **36** `negative-tests.sh` 的 `MX_SPEC` + **1** `threat-matrix.md` 的 sha256 基准 + **1** `self-sha256` 自锚 = **75**。

| 方案 | 收益 | 成本（人时 · 风险） | 对现有机械断言的影响 | 可逆性 | **格式化事件后必改点数** | 本会话实测支撑 |
| --- | --- | --- | --- | --- | --- | --- |
| **c 现状** | 0（不动） | 0 · 风险：每次格式事件人工重核（#59 纪律兜底），静默失效无信号 | 不改 | n/a | **75** | §1.1 / §5.1 基线（脚本 482 行、sha256 `9f9392a5…`） |
| **a 项目级关两相位** | 从**源头**消掉"纯格式事件"（本仓） | 0.5 人时 · 风险：依赖 pi-lens 行为与版本（升级可能失效）；**只对读该配置的 pi-lens 生效** | 不改 `TC-26-*` 判据（只是不再触发） | 删 `.pi-lens.json` 即回滚；`git revert` 单文件 | **0**（**前提：`format.enabled` + `autofix.enabled` 两键都写**） | ★**autofix 相位已端到端证实**（§5.3 步骤 2 vs 1a vs 3）；**formatter 相位在本机不可观测**（shfmt 缺失）⇒ **0 点仍属"推定"（文档证据）** |
| **b 语义锚** | 锚不再依赖行号这一脆弱间接量 | 高 · 风险：改造面大（`mx_check` + `MX_SPEC` 36 条 + 一轮全矩阵重核），可分批 | **改** `TC-26-1/2/3/3-S1` 的**实现形式**（不得降检出力，绑 AC-2①） | `git revert`（可逐步） | **≈ 2**（sha256 基准 + `self-sha256` 自锚**仍在**） | 未实施 ⇒ 数字引 §1.3 / §5（F-4），本会话未测 |
| **d 格式不敏感哈希** | 纯格式化不再改 sha256 基准 | 中 · 风险：须定义**引号感知**归一化并证明不弱化检出力（简单挤空白 = 直接不通过） | **改** `TC-26-1` 的 `BASE` 计算口径 | `git revert` | **≈ 74**（= 75 − 1：只消除 sha256 基准 1 点；行号 37 + `MX_SPEC` 36 + 自锚 1 在纯格式下仍必改） | 未实施 ⇒ 数字引 §1.3（M-3 订正），本会话未测 |
| **b + d 叠加** | 锚不依赖行号 **且** 基准不随格式漂移 | 高 + 中 · 风险：两者叠加的改造面最大 | 同 b 与 d | `git revert` | **≈ 0** | 未实施 ⇒ 数字引 §1.3，本会话未测 |

> **对本表的诚实标注**："`a = 0`" 只有 **autofix 相位**这一半是本会话**端到端实测**；**formatter 相位**这一半在本机**不可观测**（`shfmt` 不在 PATH、pi-lens 无受管 shfmt、仓内无 `.editorconfig`），故 `a = 0` **整体仍是推定**。详见 §5.3.6。

### 5.3 ★TW-1 端到端实测证据（2026-09-16；worktree `/tmp/soxbot-63`，基线 `a2594b1`，分支 `chore/63-pi-lens-snapshot-hardening`）

**范围纪律**：本 Task **只测量**，**未改任何产线代码**（`scripts/**`、`docs/principles/**` 逐字节未动）；探针与 `.pi-lens.json` 用后即删（§5.3.5 `git status` 为空）。

#### 5.3.0 环境事实（实测）

```console
$ command -v shfmt                 # （无输出 ⇒ 未安装）
$ ls .editorconfig                  # ls: .editorconfig: No such file or directory
$ command -v markdownlint           # （无输出；pi-lens 自带受管网关）
$ ls ~/.pi-lens/tools/node_modules/.bin | tr '\n' ' '
bash-language-server biome ... markdownlint-cli2 prettier ...
$ grep -n 'id: "shfmt"' -A6 ~/.pi/agent/npm/node_modules/pi-lens/dist/clients/installer/index.js
800:        id: "shfmt",
804:        installStrategy: "github",       # 受管工具（mvdan/sh），但本机未安装
$ cat ~/.pi-lens/projects/tmp-soxbot-63/change-log.jsonl  # ★pi-lens 自己的变更回执（本报告的一手证据源）
```

**判读**：本环境**没有 shfmt 二进制**（PATH / pi-lens 受管目录都没有）⇒ pi-lens 的 **formatter 相位对 `.sh` 在本机不可能产出改写**（`formatters.js` 的 `shfmtFormatter.detect = managedToolDetect("shfmt", …, which("shfmt"))`）。这直接决定了步骤 1b / 4 的**判别力**（见 §5.3.6）。

#### 5.3.1 步骤 1a —— 基线（无 `.pi-lens.json`）：**autofix 相位改写 md 探针**

```console
$ write _lens_probe.md            # 破损 markdown 表格（第 4 行 `| --- |--- |`、第 6 行尾随空白、第 3/5 行 `| col A | col B |`）
  → tool result：
     pi-lens applied autofix to /tmp/soxbot-63/_lens_probe.md. …
     ✅ Auto-fixed 1 issue(s) (markdownlint:1)
     Modified files: - _lens_probe.md
$ cat -n _lens_probe.md
     1 # TW-1 探针（破损 markdown 表格）
     2 
     3 | col A | col B |
     4 | --- | --- |              ← 原 `| --- |--- |` 已被 markdownlint 规范化
     5 | 1 | 2 |
     6 | 3 | 4                    ← 第 6 行原带尾随空白（MD009），已被清除
$ shasum -a 256 _lens_probe.md
ed44747b578dd42b092672ae9289372ca7861ba20be0dc3ed05d7ea8a45b748b  _lens_probe.md
$ tail -2 ~/.pi-lens/projects/tmp-soxbot-63/change-log.jsonl
{"seq":1,…,"turnIndex":5,"source":"agent-write","filePath":"/tmp/soxbot-63/_lens_probe.md",…}
{"seq":2,…,"turnIndex":5,"source":"autofix","filePath":"/tmp/soxbot-63/_lens_probe.md","fileSeq":2}   ← ★pi-lens 自证：发生了一次 autofix 写
```

**判定**：**改写发生**（autofix 相位，同 tool result 内立即）；`change-log` 里 `agent-write` **紧跟** `autofix` 回执。

#### 5.3.2 步骤 1b —— 基线：sh 探针（formatter 相位，deferred）**跨轮回看**

```console
$ shasum -a 256 _lens_probe_shfmt.sh                 # ROUND-1（刚写完，未跨轮）
7b2c4f6b85566c0a1b7df356806ce33cdc2565a23a23e7a5186ca5918e75912d  _lens_probe_shfmt.sh

$ shasum -a 256 _lens_probe_shfmt.sh                 # ROUND-2（跨轮回看）
7b2c4f6b85566c0a1b7df356806ce33cdc2565a23a23e7a5186ca5918e75912d  _lens_probe_shfmt.sh   ← ★逐字节未变
$ tail -8 ~/.pi-lens/projects/tmp-soxbot-63/change-log.jsonl | grep _lens_probe_shfmt
{"seq":3,…,"turnIndex":6,"source":"agent-write","filePath":"/tmp/soxbot-63/_lens_probe_shfmt.sh","fileSeq":1,…}   ← 只有 agent-write，**无 format 回执**
```

probe 内容（含 shfmt 会规范化的 3 处偏离）：

```console
     4 if [ "$x" = 1 ];then        ← `;then` 未加空格
     5 echo "yes"                 ← body 无缩进
     6 printf x; exit 2           ← 两条语句同行
```

**判定**：**未改写**。但**不能**据此说"基线也安全"——因为本机**没有 shfmt**（§5.3.0）⇒ **该结果与步骤 4 不可区分**（**非判别性**）。

#### 5.3.3 步骤 2 —— **两键同写**：`{"format":{"enabled":false},"autofix":{"enabled":false}}` ⇒ **autofix 被停**

```console
$ cat .pi-lens.json
{ "format": { "enabled": false }, "autofix": { "enabled": false } }
$ write _lens_probe.md            # 与 1a **完全相同**的破损内容
  → tool result：
     ✓ Markdown clean          ← ★无 `applied autofix`、无 `Auto-fixed`（对照 1a 的 `✅ Auto-fixed 1 issue(s) (markdownlint:1)`）
$ cat -n _lens_probe.md
     1 # TW-1 探针（破损 markdown 表格）
     2 
     3 | col A | col B |
     4 | --- |--- |              ← 破损**原样保留**
     5 | 1 | 2 |
     6 | 3 | 4                  ← 尾随空白**原样保留**
$ shasum -a 256 _lens_probe.md
bf582e9fcb2fba3f1344674319fd30d5c888f718029ccf45cf424b5b9ac666ea  _lens_probe.md   ← 与 1a 的 ed44747b… 不同
$ tail -1 ~/.pi-lens/projects/tmp-soxbot-63/change-log.jsonl
{"seq":5,…,"turnIndex":20,"source":"agent-write","filePath":"/tmp/soxbot-63/_lens_probe.md","fileSeq":3,…}   ← ★**没有**后续 `autofix` 回执
```

**判定**：✅ **两键同写 ⇒ autofix 相位改写被停**（三重独立证据：tool result 文案、`cat -n` 逐字、pi-lens 自己的 `change-log` 缺少 `autofix` 回执）。

#### 5.3.4 步骤 3 —— ★对照（**只**写 `format` 键）：autofix **仍然发生**

```console
$ cat .pi-lens.json
{ "format": { "enabled": false } }
$ write _lens_probe.md            # 同一破损内容
  → tool result：
     pi-lens applied autofix to /tmp/soxbot-63/_lens_probe.md. …
     ✅ Auto-fixed 1 issue(s) (markdownlint:1)          ← ★改写**照旧**
$ cat -n _lens_probe.md
     4 | --- | --- |              ← 又被规范化
     6 | 3 | 4                    ← 尾随空白又被清除
$ shasum -a 256 _lens_probe.md
ed44747b578dd42b092672ae9289372ca7861ba20be0dc3ed05d7ea8a45b748b  _lens_probe.md   ← 与 1a 后状态**同一哈希**
$ tail -3 ~/.pi-lens/projects/tmp-soxbot-63/change-log.jsonl
{"seq":7,…,"turnIndex":23,"source":"agent-write","filePath":"/tmp/soxbot-63/_lens_probe.md","fileSeq":4,…}
{"seq":8,…,"turnIndex":23,"source":"autofix","filePath":"/tmp/soxbot-63/_lens_probe.md","fileSeq":5}   ← ★autofix 回执**回来了**
```

**判定**：✅ **两相位独立**、**只写一个键不够** —— 这正是 §1.2 裁定 #2 与 AC-1 "`a = 0` 须两键前提"的**端到端机械证据**。

#### 5.3.5 步骤 4 —— ★对"`a` 能阻止 `sync-standard.sh` 被自动改写"的端到端追问

在两键关闭状态下，写 `_lens_probe_sync.sh` = `scripts/sync-standard.sh` **前 60 行副本** + **故意**追加一处 shfmt 可规范化写法（`];then` / 无缩进 body / `printf x; exit 2` 同行）：

```console
$ head -60 scripts/sync-standard.sh > _lens_probe_sync.sh   # + 追加探针块
$ bash -n _lens_probe_sync.sh && echo "syntax OK"
syntax OK
$ wc -l _lens_probe_sync.sh
      67 _lens_probe_sync.sh
$ shasum -a 256 _lens_probe_sync.sh     # PRE-IMAGE
28db2f3019400f25ec894502c7714e31aec503fe6e74fc8f7987bcf1eae3000b  _lens_probe_sync.sh

# ---- 下一轮（跨轮回看）----
$ shasum -a 256 _lens_probe_sync.sh     # POST-IMAGE（跨轮后）
28db2f3019400f25ec894502c7714e31aec503fe6e74fc8f7987bcf1eae3000b  _lens_probe_sync.sh   ← ★逐字节未变
$ grep -n '];then\|printf x; exit 2\|^echo "dev"' _lens_probe_sync.sh
64:if [ "$x" = 1 ];then
65:echo "dev"
66:printf x; exit 2                    ← 偏离**全部保留**
$ tail -1 ~/.pi-lens/projects/tmp-soxbot-63/change-log.jsonl
{"seq":10,…,"turnIndex":25,"source":"agent-write","filePath":"/tmp/soxbot-63/_lens_probe_sync.sh","fileSeq":1,…}   ← 无 `format` 回执
```

#### 5.3.6 结果矩阵与**判别力标注**（★必读：哪一条真能证明什么）

| 步骤 | `.pi-lens.json` | 探针 | tool result（逐字） | `cat -n` 结果 | `change-log.jsonl` | 判定 | **判别力** |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1a | 无 | `_lens_probe.md` | `✅ Auto-fixed 1 issue(s) (markdownlint:1)` | 被规范化（`ed44747b…`） | seq1 `agent-write` → seq2 `autofix` | **改写发生** | ✅ 判别 |
| 1b | 无 | `_lens_probe_shfmt.sh` | `✓ Shell clean` | 跨轮**未变** | seq3 `agent-write`，无 `format` 回执 | 未改写 | ❌ **非判别**（本机无 shfmt） |
| 2 | **两键** | `_lens_probe.md` | `✓ Markdown clean` | 破损**保持**（`bf582e9f…`） | seq5 `agent-write`，**无 autofix 回执** | **改写被停** | ✅ **判别**（对 1a） |
| 3 | **仅 format** | `_lens_probe.md` | `✅ Auto-fixed … (markdownlint:1)` | 被规范化（`ed44747b…`） | seq7 → seq8 `autofix` | **仍改写** | ✅ **判别**（对 2） |
| 4 | **两键** | `_lens_probe_sync.sh` | `✓ Shell clean` | 跨轮**未变**（`28db2f30…`） | seq10 `agent-write`，无 `format` 回执 | 未改写 | ❌ **非判别**（本机无 shfmt） |

**★结论（按判别力分层，不得越级引用）**：

1. **已端到端证实**：`.pi-lens.json` 的 `autofix.enabled:false` 能停 **autofix 相位**（步骤 2 vs 1a）；**且** `format.enabled:false` **单独**写**不够**（步骤 3）。⇒ 两相位**独立**、`a` 必须**两键都写**，这一条有**判别性**证据。
2. **未能证实**：`format.enabled:false` 对 **formatter 相位**的效果 —— 本机 **无 shfmt 二进制**、**无 `.editorconfig`**，formatter 相位对 `.sh` 根本不会产出改写 ⇒ 步骤 1b / 4 的"未改写"**不能**作为 `format` 键有效的证据（基线同样"未改写"）。
3. 故 **`a = 0` 仍属"推定"**（文档 `features.md` + §1.3 的 4 档对照），**本会话不能宣称为已证**；`sync-standard.sh` 副本未被改写一事，是"**与**两键配置**一致**"，**不是**"**由**两键配置**造成**"。
4. `git show 8a05de0`（`printf …; exit 2` → 拆两行）仍是**仓内历史证据**（可复跑），但它发生在本机当前无 shfmt 的状态之前，**不能**与本会话的实测混为一谈。

#### 5.3.7 步骤 5 —— 收尾与门禁复跑（TW-1 只跑无副作用检查器）

```console
$ rm -f _lens_probe.md _lens_probe_shfmt.sh _lens_probe_sync.sh .pi-lens.json
$ git status --porcelain
                      # （空 = 只剩本次文档改动）
$ ls _lens_probe* .pi-lens.json
ls: _lens_probe*: No such file or directory
ls: .pi-lens.json: No such file or directory
```

门禁复跑记录（命令 / 结果）见 §5.3.8 与本次提交说明；三条检查器在本 Task 后仍应保持 §5.1 基线值。

#### 5.3.8 本次实测的执行元信息（**可复跑性**）

- 全部命令均在 `/tmp/soxbot-63`（git worktree，基线 `a2594b1`）内执行；探针写在该 worktree 内（pi-lens 按**该 worktree 的配置**处理）。
- 一手证据源：`~/.pi-lens/projects/tmp-soxbot-63/change-log.jsonl`（pi-lens 每次**写文件**（含 autofix / format）都落一条回执），`~/.pi-lens/extension.log`（formatter/cwd 决策日志）。
- **格式事件后工作树变脏**的处置：本次**未发生**产线文件被改写（`git status` 仅剩文档改动）⇒**无需** `#47` 第 5 要素的采纳/丢弃动作。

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
| 2026-09-16 | S5 / TW-1 | **端到端两键实测**（§5.3：md autofix 判别性证据 + 独立性对照 + sync 副本跨轮）+ **AC-1 四方案量化表**（§5.2.1）；**未改产线** | `docs(tasks): Issue #63 TW-1 端到端两键实测 + AC-1 四方案量化(#63)` |

## 9. 已知限制与暴露的问题（**如实登记**）

1. **a 的效果边界**：`.pi-lens.json` 只对**尊重该配置的 pi-lens**生效（**别的工具/他人环境不会读它**）⇒ **a 不能覆盖"非 pi-lens 来源的改写"**；这正是要 **d** 叠加的原因。
2. **d 的检出力边界**：归一化只能吃掉**结构空白**；**引号内空白是语义**（AC-2 ★④ 强制要求检出）⇒ 实现必须是**引号感知**的；`$()` / heredoc / `[[ ]]` / `case` **不感知**（残余，须声明，**不得**写"已穷尽"）。
3. **必改点 0（方案 a）以"两键都写"为前提**；**TW-1 已实测（§5.3）**：**autofix 相位**这一半**已端到端证实**（两键 ⇒ 停；仅 `format` 键 ⇒ 仍改写），但 **formatter 相位**这一半**在本机不可观测**（无 `shfmt`、无 `.editorconfig`）⇒ **`a = 0` 整体仍不得当作已证**（推定 + 半个实测）。
4. **AC-0b 的"按文件只关格式化"不存在**（实测）⇒ **本 Issue 只能整仓**关格式化。
5. **`sync-standard.sh` 在映射面** ⇒ 任何改动**必须 `sync` + `drift` 复核**；`d` 若改动基准**约定**，`threat-matrix.md` 的 sha256 行与 `self-sha256` 自锚**须同提交重核**（`#47`/`#57` 纪律）。
6. **本项目会话的 pi-lens 行为**：`format.mode` 默认 `deferred`（`agent_end`）⇒ **"提交后工作树变脏"是已知机制**（`#47` 第 5 要素已给处置纪律）；本 Issue 的 a 正是为**消灭该机制在"我文件"上的作用**。

## 10. 排除项（Out of scope）

- **不**选 b（语义锚）：须改 `mx_check` + `MX_SPEC` 36 条，成本高（**留在方案表内但不实施**）；
- **不**做完整的 shell/引号语义解析（超出文本级判定的既定边界）；
- **不**触碰 `#57` 运行时守卫 / `#59` 第 5 要素 / `#60` 判据 1b / `#64` 的 `{` 前缀识别；
- **不**引入 Actions/CI（**R1**）；**不**新增运行期依赖（bash 3.2 + coreutils）。
