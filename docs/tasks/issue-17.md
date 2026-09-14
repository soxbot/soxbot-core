# Issue #17 · fix(workflow): #14 S7 复审整改（Linux 硬链接守卫失效 / B6 事实不符 + 小修）

- 状态：**进行中（S4 → S5）**
- 分支：`chore/17-s7-remediation`
- 里程碑：Epic #7 批 3 前置
- 版本：`0.1.0-dev`
- 所属 Epic：[#7](https://github.com/soxbot/soxbot-core/issues/7)
- 来源：[#14 S7 独立 PR 评审报告](https://github.com/soxbot/soxbot-core/issues/14#issuecomment-5658046905)

## 1. 验收标准

见 Issue #17 §3（**AC-17-1 ~ AC-17-7**）：判据 = **stdout 末行**，**以 §3.1 权威围栏块为准**（表格 code span 仅作索引）。
所有安装类命令一律使用**临时 `PI_AGENT_DIR`**，**严禁触碰真实 `~/.pi/agent`**。

## 2. 整改项承载表（A1–A7 逐行绑定，判定口径同 AC-14-8）

> 「覆盖方式」只允许三值：**已实现**（+TC）/ **已验收**（+报告路径）/ **豁免**（+业主留痕链接）。空填或写「待办」即失败。

| id | 内容 | 覆盖方式 | TC | 证据 |
| --- | --- | --- | --- | --- |
| A1 | F-1 `nlink()` 平台无关（逐分支捕获；GNU `stat -f %l` 的 stdout 泄漏不再污染） | 已实现 | TC-17-1 | `sync-standard.sh` `nlink()` 采 `local v; v="$(stat -f %l …)" \|\| v="$(stat -c %h …)" \|\| v=1`；TC-17-1a 抽函数实测单值 `2`（修复前 6 行）；TC-17-1b/1c 硬链接 fail-closed 且外部 inode 未写穿 |
| A2 | F-2 B6 行更正：草稿目录**实测存在** + 处置留痕（书面豁免） | 已实现 | TC-17-2 | `docs/tasks/issue-14.md` B6 行改为「实测存在（含 `.git/`/`docs/agents/`/`AGENTS.md`，mtime 2026-09-13 06:51）+ **书面豁免** + 批 3 前置」；TC-14-12 同步更正 |
| A3 | F-3 `AGENTS.global.md` red-lines 死链 → 真源路径 | 已实现 | TC-17-3 | 该文件 `docs/agents/red-lines.md` 命中数 = 0，改指 `docs/principles/red-lines.md`（实存） |
| A4 | F-4 `--list-orphans` 严格只读 + 语义登记 | 已实现 | TC-17-4 | 该模式改为**必在写盘阶段前退出**；空目录 0 文件（修复前写 14）、已装目录逐文件校验和不变；`docs/agents/standard-sync.md` §3 登记其只读语义 |
| A5 | F-5 外来**目录**占位 dst → fail-closed（写盘前 + 写入前复检） | 已实现 | TC-17-5 | 第二遍校验加 `[ -d "$D" ]` 拒绝 + 写前复检；TC-17-5 实测 rc≠0、写入 0、`*.tmp.*` 残留 0（修复前 rc=0、写入 14、残留 1） |
| A6 | F-8 临时文件名唯一化（`mktemp` O_EXCL） | 已实现 | TC-17-6 | 可预测的 PID 拼接名已移除，改 `mktemp "$(dirname "$D")/.sync-tmp.XXXXXXXX"`；同步后临时残留 0 |
| A7 | F-6 流程项登记（PR body 的负例计数须粘贴 `negative-tests.sh` **SUMMARY 末行原文**）+ 使 AC-17-3 可达 | 已实现 | TC-17-7 | SUMMARY 已移至**输出末行**（此前在用例清单之前 → `tail -1 \| grep 'failed=0'` 永不命中）；TC-17-7 断言行序 + 本条登记 + 承载表 A1–A7 逐行绑定 |

## 3. F-7 登记（仅登记，不改写历史提交）

合并提交的**显示名**（author name）由 GitHub 合并动作决定，本 Issue 不重写历史；如需统一显示名，属后续 Owner 决策，不在本 Issue 范围。

## 4. 实测证据

### 4.1 修复前（TDD 红，临时 worktree 于 HEAD 提交，仅含新负例）

`bash scripts/negative-tests.sh` → `NEGATIVE TESTS SUMMARY  passed=62 failed=11`（exit=1）：

| 用例 | 红结果 |
| --- | --- |
| TC-14-F8 | rc=0 → 外部被写穿（**Linux fail-open**，与 S7 一致） |
| TC-14-12 | 草稿目录处置未留痕（旧断言建立在「不存在」的失实前提上） |
| TC-17-1a | `nlink()` 行数=**6**（多行污染） |
| TC-17-1b / 1c | rc=**0**；硬链接目标**被覆盖**（写穿共享 inode） |
| TC-17-2 | B6 行未更正 |
| TC-17-3 | red-lines 仍为死链 |
| TC-17-4 | `--list-orphans` 在空目录**写了 14 个文件** |
| TC-17-5 | 目录占位 rc=**0**、写入 14、残留 1 |
| TC-17-6 | 仍使用可预测临时文件名 |
| TC-17-7 | SUMMARY 未在末行 / F-6 未登记 / 承载表未建 |

### 4.2 修复后（绿）

```text
$ bash scripts/negative-tests.sh | tail -1
NEGATIVE TESTS SUMMARY  passed=73 failed=0      # ← SUMMARY 末行原文（AC-17-3 的 tail -1 口径）
```

| 检查 | 结果 |
| --- | --- |
| AC-17-1..7（Issue #17 §3.1 围栏块，机械抽取逐条执行） | 全 `0` |
| AC-14-1..18 回归（Issue #14 §3.4 围栏块，临时 `PI_AGENT_DIR`） | **18/18** `rc=0` |
| `gate.sh standard`（临时 `PI_AGENT_DIR` 且已同步） | `[PASS]  passed=1 failed=0` |
| `gate.sh standard`（真实 `~/.pi/agent` 未同步） | `[FAIL] passed=0 failed=1` —— 与 pristine `main` 结果**完全一致** → 属**批 3 前置**，非本改动引入 |
| `gate.sh all` | `GATE SUMMARY  passed=3 failed=1 not_implemented=4`（`failed=1` 即 standard，同上环境原因） |
| R1 `.github` 改动 / R2 `co-authored` | 空 `[]` / **0** |
| 提交身份 | `liangbo-odn <liangbo@onedotnet.com>`（3/3 提交） |
| 真实 `~/.pi/agent` | 本轮**零写入**（全部用例走临时 `PI_AGENT_DIR`） |

PR：[#18](https://github.com/soxbot/soxbot-core/pull/18)（`Closes #17`）。

### 4.3 残留风险（如实声明）

1. **macOS 未实测**（本机 GNU/Linux）：`nlink()` 修复在两端均成立（macOS 走 `stat -f %l` 分支且成功即不回退），但 macOS 侧本轮未实测。
2. **AC-17-2 原文存在空过路径**：前置安装因无关原因失败时，"rc≠0 且外部未变"会**空过**（本轮实测遇到过一次：工作区脏）。已在 TC 侧加**抗空过守卫**（前置须真产出文件 + 拒绝原因须**指名硬链接/目录**）；Issue #17 的 AC 原文未改（不擅自改已批准判据），建议后续加固。
3. **F-7** 仅登记，不改写历史提交。
4. **TC-17-6** 的唯一性以「静态断言 `mktemp` 用法 + 同步后零残留」覆盖，未做并发 TOCTOU 实测。

## 5. 关闭条件

AC-17-1..7 全过 + 承载表 A1–A7 均非「待办」+ 负例套件 Linux 全绿（`failed=0`）；
PR 以 `Closes #17` 合并（**0 `Co-authored-by`**，身份 `liangbo-odn <liangbo@onedotnet.com>`）。
