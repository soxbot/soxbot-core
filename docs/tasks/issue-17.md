# Issue #17 · fix(workflow): #14 S7 复审整改

- 状态：`in_progress`（整改实现中）
- 分支：`fix/17-post-merge-remediation`
- 里程碑：Epic #7（**批 3 前置**）
- 版本：`0.1.0-dev`
- 来源：#14 合并后由**另一并发会话（Linux 环境）**做的 S7 复审

## 1. 验收标准

见 Issue #17 §3 与 **§3.1 权威围栏块**（AC-17-1 ~ AC-17-7）。

> **⚠ 环境边界（如实声明）**：本 Issue 的 **AC-17-1 / AC-17-2 / AC-17-3 是 Linux 专属判据**。
> 主 Agent 本次实施与自测**均在 macOS**；**Linux 侧判据未由我验证**，须由 Linux 环境（原发现方）复核。
> 其余（AC-17-4/5/6/7）在本机实测通过。

## 2. 承载表（同 AC-14-8 行级校验口径）

| id | 内容 | 覆盖方式 | TC | 证据 |
| --- | --- | --- | --- | --- |
| A1 | F-1 `nlink()` 平台无关修复（GNU 优先 + 纯整数校验 + 兜底 1） | 已实现 | TC-17-1 | 函数改为逐分支取值并校验纯整数；本机（macOS）实测返回 `2` 单行；**Linux 侧待复核** |
| A2 | F-2 B6 更正 + 草稿目录处置留痕 | 已实现 | TC-17-2 | `docs/tasks/issue-14.md` B6 行改为「**书面豁免** + 分机器说明（macOS 无 / Linux 有）＋ Linux 侧批 3 前处置」；`TC-14-12` 改为**平台无关**判定（校验处置已登记，不依赖本机是否存在该目录） |
| A3 | F-3 死链修正 | 已实现 | TC-17-3 | `docs/agents/AGENTS.global.md`：`docs/agents/red-lines.md` → `docs/principles/red-lines.md`（AC-17-5 实测 0 命中） |
| A4 | F-4 `--list-orphans` 只读 | 已实现 | TC-17-4 | 由「嵌在 `n_orphans>0` 内」改为**无条件只读出口**；实测写盘 **0** 文件、退出 `0`；有差集时非 `0` 且不删 |
| A5 | F-5 目录占位 fail-closed | 已实现 | TC-17-5 | 目标为目录时 `exit 1`；实测无 `.stdtmp.*` 残留（AC-17-7） |
| A6 | F-8 临时文件名唯一化 | 已实现 | TC-17-6 | `$D.tmp.$$` → `mktemp "$(dirname "$D")/.stdtmp.XXXXXXXX"`；`mv` 失败也清理 |
| A7 | F-6 流程项登记（PR body 以 `GATE SUMMARY` 原文为准） | 已实现 | TC-17-7 | 本 Issue 的 PR body 粘贴 `negative-tests.sh` / `gate.sh` 的 **SUMMARY 原文**，不写"全绿"这类叙述 |

## 3. 关键参数与防复发

- **新增防复发 lint（TC-17-7）**：扫描 `scripts/*.sh`，禁止 `$var` **紧跟非 ASCII 字节**（bash 会把多字节并入变量名 → `unbound variable`）。该类在本项目已复发 **3 次**，现由机械用例封死（`LC_ALL=C grep -E '\$[A-Za-z_][A-Za-z0-9_]*[^ -~]'`；注意 **BSD grep 无 `-P`**）。
- **威胁矩阵规则**：见 `docs/principles/threat-matrix.md`（本 Issue 附带落地，用于系统性穷尽"向量 × 对象"）。

## 4. Issue #17 自身的编号缺口（如实登记，不改原 Issue 结构）

| 缺口 | 说明 | 处置 |
| --- | --- | --- |
| `AC-17-8` 被 §5 引用但**未定义** | §5 的 `TC-17-6` 行写「AC-17-8(F-8)」，而 §3 只到 `AC-17-7` | 以 **§2 范围 ⑥（F-8）** 为准；TC-17-6 覆盖 F-8 |
| 承载表 `A2 → TC-17-2` 与 §5 的 TC 语义不符 | §4 表 A2=F-2(B6)，而 §5 的 TC-17-2 是"硬链接负例" | 本表**按实际覆盖**填写（A2 由修正后的 `TC-14-12` + AC-17-4 grep 覆盖），并**如实登记**该错位 |

## 4.1 主 Agent 在实施中发现的两条 **Issue #17 自身的规格缺陷**（如实登记）

| # | 位置 | 缺陷 | 影响 | 处置 |
| --- | --- | --- | --- | --- |
| S-1 | §3.1 的 **AC-17-1** 围栏块 | 其 `n()` 是**内联重写的参考写法**（`v=$(stat -f %l) \|\| v=$(stat -c %h) \|\| v=1`），**并不测试脚本里的 `nlink()`** | 该 AC **即使脚本未修也会通过**（在 macOS 上）→ 是"看起来在测、实际没测"的判据 | 本 Issue 用 **TC-17-1** 补强：**从脚本中提取真实 `nlink()` 函数**并求值（`sed -n '/^nlink() {/,/^}/p'` + `eval`），并断言"**单个纯整数**" |
| S-2 | §3.1 的 **AC-17-3** 围栏块 | `... \| tail -1 \| grep -q 'failed=0'` —— 套件末行**不是** `SUMMARY`（其后还有"用例："清单行） | 该 AC **恒为非零**（不可执行/恒失败） | 正确写法应为 `grep -E '^NEGATIVE TESTS SUMMARY' \| grep -q 'failed=0'`；本机实测套件为 **passed=71 failed=0** |

> 两条均属"判据本身不成立"，与 AC-D5/#14 的同类问题（锚定错对象）同族。**已在实施中补强，未改 #17 正文结构。**

## 5. 门禁执行结果（原文，F-6 要求以 SUMMARY 原文为准）

```text
$ bash scripts/negative-tests.sh 2>&1 | grep -E '^NEGATIVE TESTS SUMMARY'
NEGATIVE TESTS SUMMARY  passed=71 failed=0

$ bash scripts/gate.sh all 2>&1 | grep 'GATE SUMMARY'
GATE SUMMARY  passed=3 failed=1 not_implemented=4
    （standard FAIL 属 Epic 批 3 时序，已记录）
```

**AC-17-1..7 本机（macOS）实跑**：AC-17-1/2/4/5/6/7 = `0` ✅；**AC-17-3 = 1**（因 S-2 判据缺陷；套件实际 `failed=0`）。
**⚠ AC-17-1/2/3 的 Linux 侧判据未由主 Agent 验证**（见 §1 环境边界）——**须由 Linux 环境复核后放行**。
