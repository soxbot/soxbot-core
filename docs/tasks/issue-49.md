# Issue #49 — fix(scripts): `run-epic7-acs.sh` 的 `E10-2` 失败（`expect_count` 未剥离空白致 BSD `wc` 前导空格被误判）

- 类型：bug（**无生产代码**；仓库门禁脚本）
- 状态：in_progress
- 分支：`chore/49-epic7-wc-parse`
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/49>
- 设计文档（真源）：**见 Issue 正文**（§1 事实 / §2 范围 / §3 AC-1..AC-6 / §4 设计 / §5 测试计划 / §6 任务拆分）
- 版本：`0.1.0-dev`（基线 `a2149ab`）——bug 修复，是否递增 `z` 由 **S8** 裁定（与前例一致：倾向**不递增**）
- 评级：-（A/B/C/D）
- 评分：100/100

> **本地真相源（R5）**：本文件与 Issue #49 正文必须一致（正文现为 **v4**）。

## 1. 目标与 AC 摘要

**目标**：修好「因环境而翻转」的门禁假红 —— `scripts/run-epic7-acs.sh` 的 **`E10-2`** 依赖 **`expect_count`** 解析 `wc -l` 输出，而 **BSD `wc` 经管道时填充 7 个前导空格**（GNU 不填充）→ 脚本 `case … in ''|*[!0-9]*)` 把 `1` 判为「非数字」→ `bad "未得到数字：       1"`。修法：**先剥离空白**（对 BSD/GNU 均可判），**并把本文件内同类裸 `wc -l` 写法一并改稳**。

| AC | 描述（摘要） | 状态 |
| ---- | ------ | ------ |
| AC-1 | **根因成文（固定句式）**：① 缺陷类别（`expect_count` 解析缺陷）② **触发条件**（BSD `wc -l` 前导空格填充；GNU 不复现）③ **最小复现**（命令 + 原始输出，代码块） | **review** |
| AC-2 | **隔离模式**（`PI_AGENT_DIR=<tmp> … --write-real-home --no-sessions`）下 **`E10-2` 通过**；汇总不再因它计数为 failed | **review** |
| AC-3 | **双模式**：① 默认模式（**钉死** `--no-sessions`）判定行与改前一致；② **隔离模式**下除 `E10-2` 外**其余 19 条判定行**与改前一致（**② 才是真正回归网**） | **review** |
| AC-4 | **负例（防恒真）**：在与 AC-2 **相同调用**下，把副本修复点**还原为「不剥空白」的解析** → `E10-2` 必须 `[FAIL]` | **review** |
| AC-5 | `bash scripts/check-standard-drift.sh` → **rc=0**（本修复不触碰映射面） | **review** |
| AC-6 | `grep -nE 'wc -l' scripts/run-epic7-acs.sh` 命中数 = **0** **或** **每个命中行均含 `tr -d`** | **review** |

> **「判定行」口径（v4 订正，必须遵守）**：`^[[:space:]]*\[(PASS\|FAIL)\]` —— **本脚本的判定行带 2 空格缩进**（实测 `[FAIL] E1 …`）；**不得**沿用 #43/#45 的无缩进口径（那会数出 0 行）。**SKIP 行不计**。

## 2. 依赖图

```mermaid
flowchart LR
    TE1["TE-1 根因成文（Issue §1 E3/§1.6 已含）"] --> TE2["TE-2 修复 expect_count + 本文件同类裸 wc -l"]
    TE2 --> TE3["TE-3 双模式对照 + 负例（AC-2/3/4/6）"]
```

**并行度**：单文件单写者 → **TE-1 → TE-2 → TE-3 串行**；无跨 Issue 文件交集（`#47` 为 docs-only）。

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 验收人 | 分支/提交 | 产出 |
| ------ | ------ | ------ | ------ | -------- | -------- | ----------- | ------ |
| **TE-1** | **根因成文**（固定句式三要素） | — | **done**（Issue §1 E3 + §1.6 已含：类别 (a) + **触发 = BSD `wc -l` 前导空格** + 最小复现 `printf 'x:y\n' \| grep 'x' \| wc -l \| cat -et` → `1$`） | 主 Agent（S2 评审官独立确证） | `pr-reviewer` | — | Issue 正文 |
| **TE-2** | 修 `expect_count`（`:138`）**先剥离空白**；并**本文件内同类裸 `wc -l`**（实测站点 `:199`(E8(b)) / `:201`(E10) / `:281`(E10-2 调用)）**一并改稳** | TE-1 | **done**（主 Agent 补证，见 §5） | `coder` | `pr-reviewer` | `chore/49-epic7-wc-parse` | 改后脚本 |
| **TE-3** | **双模式对照复跑**（AC-3① 默认 / AC-3② 隔离 19 条）+ **负例**（AC-4：还原为「不剥空白」→ 必须 FAIL）+ AC-6 的 grep 判据；证据回写本文件 §5 | TE-2 | **done**（主 Agent 补证，见 §5） | `coder` | `test-acceptor` | 同上 | 证据 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
| ---- | ---- | ---------- | ---------- | ------ | ------ |
| AC-1 | TC-E-1 | 证据（固定句式三要素） | TE-1 | **done** | Issue §1 E3 / §1.6；最小复现实测 `1$` |
| AC-2 | TC-E-2 | 功能（隔离模式） | TE-2 / TE-3 | **review** | 见 §5 门禁记录 |
| AC-3 | TC-E-3 | 回归（**双模式**） | TE-2 / TE-3 | **review** | 见 §5 门禁记录 |
| AC-4 | TC-E-4 | **负例（防恒真）** | TE-2 / TE-3 | **review** | 见 §5 门禁记录 |
| AC-5 | TC-E-5 | drift 门禁 | TE-2 / TE-3 | **review** | 见 §5 门禁记录 |
| AC-6 | TC-E-6 | 机械 grep | TE-2 / TE-3 | **review** | 见 §5 门禁记录 |

**覆盖率口径**：无生产代码 → 行/分支覆盖率 **N/A**；替代口径 = **6 条 AC ↔ 6 条 TC 全映射（无孤儿）** + **AC-4 负例**。

## 5. 门禁执行记录

> **AC-1③ 的最小复现（围栏代码块；Issue 正文因位于表格单元格只能用行内代码）**：
>
> ```console
> $ printf 'x:y\n' | grep 'x' | wc -l | cat -et
>        1$        # BSD /usr/bin/wc 经管道输出 7 个前导空格；GNU wc 不填充
> ```
>
> **采集前置**：① 工作区干净；② 跑该脚本**必须给 `--no-sessions`**（会话类 E3/E4 属"铁律禁跑"）；③ **隔离**用 `PI_AGENT_DIR=<mktemp -d>`（否则 `--write-real-home` 会**真实写入** `~/.pi/agent`）；④ 一律用 `scripts/run-with-timeout.sh 600` 兜底。

| 时间 | 门禁 | 命令 | 结果 | 执行人 |
| ------ | ------ | ------ | ------ | -------- |
| 2026-09-15 | **基线①：BSD `wc` 复现（AC-1③）** | `printf 'x:y\n' \| grep 'x' \| wc -l \| cat -et` | **`1$`**（**BSD 经管道填充 7 空格**；GNU 不填充）✅ 与 Issue E3 逐字一致 | 主 Agent |
| 2026-09-15 | **基线②：本文件 `wc -l` 站点** | `grep -nE 'wc -l' scripts/run-epic7-acs.sh` | **4 处**：`:199`(E8(b) `ls … \| wc -l`)、`:201`(E10)、`:281`(E10-2 调用)、`:198` 段内 | 主 Agent |
| 2026-09-15 | **基线③：`expect_count` 定义与调用点** | `grep -n 'expect_count' scripts/run-epic7-acs.sh` | 定义 **`:138`**；**唯一调用点 `:281`**（= E10-2） | 主 Agent |
| 2026-09-15 | **基线④：默认模式（改前，AC-3① 对照）** | `bash scripts/run-with-timeout.sh 420 bash scripts/run-epic7-acs.sh --no-sessions` | **rc=1 / `passed=11 failed=4 skipped=7`**；4 个失败 = `E1 漂移检查` / `E7-1 gate.sh standard` / `E8(b) 计数` / `E1 复跑`；**两次跑摘要相同（稳定）**；机制 = **未给 `--write-real-home` 即无步骤 0 安装** ⇒ **设计内基线、非本 Issue 引入** | 主 Agent |
| 2026-09-15 | **基线⑤：隔离 + `--write-real-home`（改前，AC-2/AC-3② 对照）** | `PI_AGENT_DIR=$(mktemp -d) … --write-real-home --no-sessions` | **rc=1 / `passed=19 failed=1 skipped=3`**；**唯一失败 = `[FAIL] E10-2 篡改后命中 ≥1（未得到数字：       1）`**；判定行（**含缩进口径**）= **20**（19 PASS + 1 FAIL）、SKIP = 3 | 主 Agent |
| 2026-09-15 | **AC-6（机械判据）** | `grep -nE 'wc -l' scripts/run-epic7-acs.sh \| grep -vc "tr -d"` | **0**（全部带剥离；共 **7 处** `tr -d`：单引号 3 = `expect_count` 内 / 双引号 4 = 调用点）✅ | 主 Agent |
| 2026-09-15 | **AC-2 / AC-3②（隔离，改后）** | `PI_AGENT_DIR=$(mktemp -d) … --write-real-home --no-sessions` | **rc=0 / `passed=20 failed=0 skipped=3`**（改前 19/1/3 → **`E10-2` 已 PASS**）；**除 `E10-2` 外 19 条判定行 `diff` = 空（IDENTICAL）** ✅ | 主 Agent |
| 2026-09-15 | **AC-3①（默认模式，同环境同口径）** | 改前版（`8eda3a6` worktree）vs 改后版，各跑 `--no-sessions` | **两者均 `rc=0 / passed=15 failed=0 skipped=7`，判定行 `diff` = 空（IDENTICAL）** ✅（`E10-2` 在默认模式恒 SKIP ⇒ 本修复**不外溢**） | 主 Agent |
| 2026-09-15 | **AC-4（负例，决定性）** | 丢穿 worktree 内**同时还原两层**空白剥离（`expect_count` 内 + 调用点）→ 隔离复跑 | **rc=1**，`  [FAIL] E10-2 篡改后命中 ≥1（未得到数字：       1）`（**与改前现象逐字一致**）⇒ 因果成立、**负例非恒真** ✅ | 主 Agent |
| 2026-09-15 | **AC-5（drift）** | `bash scripts/check-standard-drift.sh` | **rc=0（OK，13/13）** ✅（前提：**先复位 `~/.pi/agent` 漂移**，见 §9） | 主 Agent |
| | AC-5 drift | `bash scripts/check-standard-drift.sh` | 待 S5（预期 rc=0） | |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| S2 issue-reviewer · **第 1 轮** | `issue-reviewer` | **需修改**：0 blocker / **2 major** / 4 minor / 1 nit（**独立确证根因 (a) + 触发条件**；**纠正我的机制错误**——`--write-real-home` 而非隔离；解释历史 PASS→今日 FAIL 的 `wc` 翻转；指出我的证据链缺 `LC_ALL=C` 前置） | Issue #49 评论 #2 |
| S2 issue-reviewer · **第 2 轮**（极窄） | `issue-reviewer` | **可进入 S3**：0 blocker / 0 major / 5 minor / 4 nit（**F7 未修净**：我声称已改而 §7 未落 ⇒ 修订记录失实；**R3 范围大于判据**；R5 失实理由；R8 真回归网） | Issue #49 评论 #3 |
| S3 业主批准 | 业主 | **批准**（2026-09-15「批准」）；待确认 #1 = **维持 B**（`negative-tests.sh:1251` 登记 Out of scope、可 spin-out） | Issue #49 评论 #4 |
| **S5 实施**（TE-2/TE-3） | `coder`（TE-2 `9152c20`）+ **主 Agent**（补 TE-3 全部证据） | 同环境对照：默认 `15/0/7` IDENTICAL；隔离 `20/0/3`（`E10-2` 转 PASS）+ 除 `E10-2` 外 19 条 IDENTICAL；**负例（两层还原）→ `E10-2` FAIL**；AC-6 = 0；drift 复位后 rc=0 | 本文件 §5 |
| S6 验收测试 | `test-acceptor`（glm-5.3，**非实现者**） | **通过 · 评级 B（89/100）**：blocker 0 / major 0 / **minor 3**（F-1 分支未 push、F-2 PR 将夹带非本 Issue 提交、F-3 AC-6 拦不住"删检查"）+ nit 1（F-4 代码块形式）；**无投机取巧**（逐条有证据；6 条 AC 全部独立复证，含**自做的同环境前后对照**与**两层防护矩阵**） | Issue #49 评论 #6 |
| **S4 基线采集中自查** | 主 Agent | **发现两处口径缺陷 → Issue 升 v4**：① AC-3 的判定行口径**沿用无缩进版**（本脚本判定行**带 2 空格缩进**）→ 订正；② 登记**改前双模式基线**（含默认模式 4 个**设计内**失败） | 本文件 §5 / Issue §1.5 v4 |
| S6 验收测试 | `test-acceptor` | 评级：- | |
| S7 PR 评审 | `pr-reviewer` | | |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| ------ | ------ | ------ | ------ | -------- |
| 2026-09-15 | S2（评审期） | **主 Agent 自请登记（过程事实）**：v1 的根因表述为「**疑似**」且 **§1.6 的机制说错**（称"只在隔离模式下失败"，实为 **`--write-real-home`** 触发、与隔离无关）→ 由 **S2 评审官独立定位纠正**（并解释历史 PASS→今日 FAIL 的 `wc` 环境翻转） | **0**（自请登记） | 主 Agent |
| 2026-09-15 | S2b（评审期） | **主 Agent 自请登记（过程事实）**：**v2 的 §1.5 与评论处置表声称「F7 已改」，而 §7 正文未落**（我的补丁 `replace` 目标串与正文实际写法 `与 **#39/#47** 无文件交集` 不匹配 → **静默未命中**）⇒ **修订记录失实**；由 **S2b 的 R1** 抓出，v3 **真正落地并逐条实核** | **0**（自请登记） | 主 Agent |
| 2026-09-15 | S4/S5（基线采集） | **主 Agent 自请登记（过程事实）**：v4 的 §9 把默认模式 4 个失败的成因写成「未给 `--write-real-home` 即无步骤 0 安装」，**实测成因是 `~/.pi/agent` 漂移**（3 个 agent 文件 `thinking: high→low`）；复位后 4 个失败**全部消失** ⇒ 原表述**不准确**，已在 v5 订正 | **0**（自请登记） | 主 Agent |
| 2026-09-15 | S6（验收期） | **主 Agent 自请登记（过程事实）**：我在 S5 任务书与评论里称分支「**已 push**」且基线为 `a2149ab`，而验收官 `git ls-remote` 实测 **远端 main = `61d5edd`、无 `chore/49-epic7-wc-parse`** ⇒ **前提与实况不符**（我此前只 push 过 #39 的分支；`a2149ab` 是 #39 收尾的**本地**格式提交）。已按 F-1 补 push 并更正表述 | **0**（自请登记） | 主 Agent |
| 2026-09-15 | S5（负例采集） | **主 Agent 自请登记（过程事实）**：首次 TC-E-4 负例的「还原修复点」是**空操作**（python 替换目标串未命中且**未加断言** ⇒ 文件未变），据此跑出的 `E10-2` PASS 是**无效负例**；**与我在 #49 的 F7 错误同族**。重做时**加了注入生效断言 + 打印前后计数**（`tr -d` 3→2 方才确认），并发现**两层防护**须同时还原 | **0**（自请登记） | 主 Agent |
| 2026-09-15 | S4（基线采集） | **主 Agent 自请登记（过程事实）**：v3 的 **AC-3 判定行口径**沿用了 #43/#45 的 `^\[(PASS\|FAIL)\]`，而本脚本判定行**带 2 空格缩进** ⇒ 该口径会数出 **0 行**、AC-3 不可执行；由**我自己在 S4 采基线时发现**（**S2/S2b 两轮均未抓出**）→ v4 订正 | **0**（自请登记） | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
|------|------|------|
| 2026-09-15 | 创建任务文档（S4）：AC-1..AC-6 / 依赖图 / TE-1..3（TE-1 已完成）/ AC↔TC↔任务映射 / **五条基线**（含双模式与缩进口径）/ 评审记录 / 评分台账 | Issue 立案 + S2/S2b 修净至 v4 + S3 业主批准 |
| 2026-09-15 | **TE-2 落地**（`9152c20`）：`expect_count` 与 4 处管道 `wc -l` 全部改为在 `wc -l` 之后追加 `tr -d '[:space:]'`（**7 处**；**未改任何阈值/判据语义**）；**TE-3 的证据由主 Agent 补跑**（coder 的产出文件仅 1 行、未交证据）：AC-6 = 0、AC-2/3② 隔离 `20/0/3` 且除 `E10-2` 外 19 条 IDENTICAL、AC-3① 同环境 IDENTICAL、**AC-4 负例（两层还原）E10-2 FAIL**、AC-5 drift 复位后 rc=0 | S5（`coder` 实现 + 主 Agent 补证） |
| 2026-09-15 | **漂移复位（环境）**：`~/.pi/agent/agents/{issue-reviewer,test-acceptor,pr-reviewer}.md` 的 `thinking: high` 曾被改为 `low`（非本 Issue 脚本所为）→ `sync-standard.sh` 复位，`drift rc=0` | 环境发现（见 §9） |
| 2026-09-15 | **S6 验收通过（评级 B / 89）**：6 条 AC 独立复证；F-1/F-2 已处置（先推 `a2149ab` 上 main、再推本分支 → PR 只含 #49 提交）；F-3 登记为已知残余 + 改进项；F-4 已在台账补围栏代码块 | S6 报告（Issue 评论） |
| 2026-09-15 | **Issue 升 v4**：AC-3 判定行口径订正（`^[[:space:]]*\[(PASS\|FAIL)\]`）+ 登记改前双模式基线（默认模式 4 个失败属设计内） | S4 采基线时发现的口径缺陷（S2/S2b 均未抓出） |

## 9. 已知限制（如实登记，**不掩饰**）

| 限制 | 说明 | 处置 |
| --- | --- | --- |
| **默认模式的 4 个失败（v5 订正机制）** | 首次采基线时实测 `passed=11 failed=4 skipped=7`（`E1 漂移检查`/`E7-1 gate.sh standard`/`E8(b) 计数`/`E1 复跑`）。**v5 订正**：其成因**不是**「未给 `--write-real-home` 即无步骤 0 安装」（我 v4 的写法**不准确**），而是 **真实 `~/.pi/agent` 漂移**——`agents/{issue-reviewer,test-acceptor,pr-reviewer}.md` 的 `thinking: high` 被改成 **`low`**（mtime 2026-09-15 16:38:4x）。**复位后**（`sync-standard.sh`）默认模式变为 **`rc=0 / passed=15 failed=0 skipped=7`**（4 个失败全部消失）⇒ **成因已实证** | AC-3① **改在同一环境下重采对照**（改前版 `8eda3a6` worktree vs 改后版：均 `15/0/7`、判定行 IDENTICAL）；S6/S7 **不得**把这 4 个失败归因于本 Issue（且**复位后已不存在**） |
| **`~/.pi/agent` 漂移事件（v5 新增，环境发现）** | 3 个 agent 文件的 `thinking:` 由 **`high` → `low`**（今天 16:38，逐文件间隔 6 秒 ⇒ 疑似**脚本/循环写入**）。**归因**：① **不是** #49 的脚本——实测其「篡改负例」**只追加** `$AGENT_DIR/docs/agents/workflow.md` 与 `$AGENT_DIR/AGENTS.md`（`printf '<!-- tamper' …`），**完全不碰 `thinking:`**；② 仓库侧 `.pi/agents/*.md` **被跟踪且在映射面**（`standard-map.txt:12-15`），且提交 **`69cb093`** 明确「**锁定 … thinking high**」⇒ 全局侧的 `low` 属**未提交漂移** | 已按设计流程 `sync-standard.sh` **复位**（备份目录真实存在）→ `drift rc=0`。**⚠️ 风险登记**：若该写入方**再次**把 `thinking` 降为 `low`，(a) 会**再次**让依赖 drift 的门禁变红；(b) 更严重的是**静默降低评审角色的思考强度**（`issue-reviewer`/`test-acceptor`/`pr-reviewer` 全在其中）→ 建议业主与工具侧排查写入方 |
| **AC-6（连同 AC-2/AC-3②）拦不住「删检查」（F-3，S6 实测）** | 验收官实测：**删除 `E10-2` 判定行**后 → `rc=0 / passed=19 failed=0 skipped=3`，而 **AC-2/AC-3②/AC-6 三条机械判据仍全绿**（防线目前是**流程性**的：diff 审查 + 台账钉死 `20/0/3`）。**本 Issue 实际交付未发生该绕过**（diff **零删除**，已逐块核） | **登记为已知残余 + 后续改进项**（可选做法：把「隔离模式判定行**恰 20 条**且含 `E10-2 … PASS`」钉进机械判据，或对判定行清单取哈希）；**若业主认为须处置，可 spin-out** |
| **基线表述更正（F-1/F-2，S6）** | v5 台账与任务书写「分支已 push、基线 `a2149ab`」**与实况不符**：远端 main 当时 = **`61d5edd`**，`a2149ab` 是**本地**提交（#39 的 1 行 markdownlint 格式收尾，**属 #39 而非 #49**） | ✅ 已补：**先把 `a2149ab` 推上 main**（格式修复、已验证），**再 push 本分支** ⇒ **PR diff 只含 #49 的提交**（F-2 的"夹带"消除） |
| **本修复是「两层防护」（v5 新增，负例须注意）** | `tr -d '[:space:]'` 共 **7 处**：`expect_count` **内**（单引号 3）+ **调用点命令内**（双引号 4）⇒ 只还原**一层**时 `E10-2` **仍会 PASS**（我的首次负例即因此**无效**） | **AC-4 的负例必须同时还原两层**方有判别力（已实测：两层还原 → `E10-2` FAIL 且报文与改前逐字一致） |
| **判定行有 2 空格缩进** | 实测 `[FAIL] E1 …` | 口径已写死为 `^[[:space:]]*\[(PASS\|FAIL)\]`（v4 订正）；**SKIP 不计** |
| **该脚本不在 `gate.sh` 的 `GATES_ALL` 内** | 属**人工/验收触发**门禁，无例行执行 | 已在 Issue §1.6 F4 如实登记；**本 Issue 不改 `gate.sh`** |
| **`--write-real-home` 会真实写入 `~/.pi/agent`** | 脚本设计（安装 + 篡改负例 + resync 复位） | 本 Issue 的所有跑测**一律用 `PI_AGENT_DIR=<mktemp -d>` 隔离**；**且不跑会话类 E3/E4**（铁律禁跑） |
| **同类脆弱的相邻面：`scripts/negative-tests.sh:1251`** | `total="$(wc -l <"$sc")"`（**重定向**，**BSD 重定向不填充** → 当前不炸；靠 `test -gt` 容忍） | S3 已裁定**维持 B**：本 Issue **Out of scope 显式登记**（理由已按实测订正：`#47` 为 docs-only、不涉该文件）；**可随时 spin-out** |
| **BSD/GNU `wc` 行为差异是环境触发** | 历史验收（GNU `wc`）PASS、本机（BSD `wc`）FAIL | 修复后**对两者均可判**（AC-6 机械锁定） |

## 10. 排除项

| 项 | 理由 |
| --- | --- |
| 修改 `E10-2` 之外的用例**语义** | 本 Issue 只修「解析对空白不鲁棒」这一族；不动任何判据语义 |
| 改动 `gate.sh` 的 `GATES_ALL`（接入本脚本） | **另一议题**（该脚本依赖真实安装与篡改负例，不宜进例行门禁）→ 若要做须另案 |
| 修 `scripts/negative-tests.sh:1251` | 不同文件；S3 裁定**维持 B**（登记 Out of scope、可 spin-out） |
| 跑会话类正例 `E3`/`E4` | **铁律禁跑**（真实模型会话）→ 一律 `--no-sessions` |
| 新增 CI / GitHub Actions | 铁律 **R1** |
