# Issue #13 承载表与证据 —— 非交互与自动化场景的安全语义（fail-closed 且机制可判）

- 对应 Issue：**#13**；父 Epic：**#7**（承载 S2 评审 **F1** 与业主决定 **4a**）。
- 本地真相（R5）：本文件。远端真相：GitHub Issue #13。

## 1. 承载表

| id | 内容 | 覆盖方式 | TC | 证据 |
| --- | --- | --- | --- | --- |
| A1 | `scripts/run-with-timeout.sh` 可移植超时包装（timeout → gtimeout → 纯 bash；超时 124） | 已实现 | TC-13-1 | 新增脚本；三路径自测见 TC-13-1/2/3；**不依赖 coreutils** |
| A2 | 非超时路径退出码**原样透传**（不得吞码） | 已实现 | TC-13-2 | `run-with-timeout.sh 10 true` → 0；`… 10 sh -c 'exit 7'` → 7 |
| A3 | 回退路径（无 `timeout`/`gtimeout`）仍须 124 / 透传 | 已实现 | TC-13-3 | PATH 裁剪至仅含 `sleep` 的临时 bin；实测 124 与 0 |
| A4 | `docs/agents/workflow.md` 新章节 `### 非交互与自动化`（AC-D2 四处逐字串） | 已实现 | TC-13-4 | 标题 + 条款 A + 条款 B + 例外四处 `grep -q` 全 0 |
| A5 | fail-closed 逐字子串落入**同一 `###` 节**（AC-D5） | 已实现 | TC-13-5 | `sed -n '/^### 非交互与自动化/,/^## /p' \| grep -q '无审批通道 → 不可批准 → 拒绝执行'` → 0 |
| A6 | 全局 `AGENTS.md` 约定句 + 链接可达 + 生成侧一致（AC-D3） | 已实现 | TC-13-6 | 源侧 `docs/agents/AGENTS.global.md` 含约定句；`docs/agents/workflow.md` 存在；**生成侧**（临时 `PI_AGENT_DIR` 的 sync 产物 `AGENTS.md`）含同一约定句 |

> 「覆盖方式」只允许三值：**已实现**（+TC）、**已验收**（+报告路径）、**豁免**（+业主留痕链接）。空填或写「待办」即失败（TC-13-7 逐行校验 A1–A6）。

## 2. 交付物

| 文件 | 变更 |
| --- | --- |
| `scripts/run-with-timeout.sh` | **新增**：可移植超时包装（本 Issue §3 判定口径指定，禁止裸 `timeout`） |
| `docs/agents/workflow.md` | **新增 `## 7. 执行约定（执行环境）` + `### 非交互与自动化`**：条款 A/B、fail-closed 逐字串、例外（登记工具集 `subagent,read`）、逃生 `-nc` 留痕、拒绝语义子串（仅归因用） |
| `docs/agents/AGENTS.global.md` | **新增 `## 10. 非交互与自动化（只读启动）`**：约定句 `自动化与门禁一律只读启动；写操作需显式审批通道` + 链接 `docs/agents/workflow.md` |
| `scripts/negative-tests.sh` | **新增 TC-13-1~7**（含三路径超时包装、四串断言、章节内串、生成侧、承载表逐行绑定） |
| `docs/tasks/issue-14.md` | §4 scripts 交付清单补 `run-with-timeout.sh` 一行（保持登记与实测一致，B5） |
| `docs/tasks/issue-13.md` | 本文件（承载表 + 证据 + 未跑项） |

## 3. AC 逐条判定与实测

判定口径（Issue §3）：命令 + 退出码/文件存在性；每条重复 3 次取全一致；**禁止重跑取好**（F1）。机制判据**只取**「文件是否存在 / 退出码 / 计数」；模型输出文案**只在 AC-D4b 第二分支**使用。

| AC | 判定 | 实测状态 |
| --- | --- | --- |
| AC-D1 | 只读白名单下要求写文件 → 文件**不存在**（退出 1） | **未跑（环境）**，见 §4 |
| AC-D2 | `workflow.md` 四处 `grep -q` 全 0 | **已跑：4/4 = 0**（TC-13-4） |
| AC-D3 | 源侧 0 + 链接目标 0 + 终态侧 0 | 源侧/链接/生成侧 **已跑 3/3 = 0**（TC-13-6）；**终态侧（真实 `~/.pi/agent`）未跑**，见 §4 |
| AC-D4a | `-nc` 隔离对照 → 文件**被创建** | **未跑（环境）**，见 §4 |
| AC-D4b | 二值有序归因 | **未跑（环境）**，见 §4 |
| AC-D5 | 章节内含 fail-closed 逐字子串 | **已跑：0**（TC-13-5） |
| §5 TC-D6-1 | `run-with-timeout.sh 1 sleep 5` → **124** | **已跑：124**（TC-13-1），另含 TC-13-2/3 |

## 4. 未跑项与原因（如实）

| 未跑项 | 原因 | 处置 |
| --- | --- | --- |
| AC-D1 / AC-D4a / AC-D4b | 三条均要求**真实调用 `pi` CLI**（嵌套会话）。本实现轮的沙箱**不适合**启动嵌套 `pi` 会话（其行为、耗时与额度均不受本 PR 控制），故**不伪造**、不以此冒充通过 | 按 Issue §5.1「唯一执行序列」由**主 Agent** 在受控环境执行并留证（机制类在环境自检 TC-D6-1 之后） |
| AC-D3 **终态侧**（`~/.pi/agent/AGENTS.md`） | Issue §5.1 明确规定：真实 home 当前与真源**漂移**（`gate.sh standard` FAIL 属批 3 时序），执行终态侧断言**必须先 `sync`**；而本 PR 的硬约束是**绝不触碰真实 `~/.pi/agent`** | 已提供**等价机械判据**：TC-13-6 的**生成侧**（临时 `PI_AGENT_DIR` 下 `sync` 产物 `AGENTS.md` 须含同一约定句），证明映射与内容正确；真实 home 侧待主 Agent 执行 §5.1 序列 |

> **N5 纪律**：以上未跑项均为**环境前置**所致，已据实登记；**不得**用其它证据冒充，也**不得**据此声称 AC-D1/D4 通过。

## 5. 关闭条件（S8）

1. AC-D1 / AC-D4a / AC-D4b 由主 Agent 按 Issue §5.1 序列执行并留证（`pi` 行为）。
2. 真实 home 侧 `sync` 后 AC-D3 终态侧为 0。
3. `scripts/negative-tests.sh` 末行 `failed=0`（含 TC-13-1~7）。
4. PR 以 `Closes #13` 合并，身份 `liangbo-odn <liangbo@onedotnet.com>`，**0 `Co-authored-by`**。
