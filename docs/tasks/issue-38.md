# Issue #38 任务文档（本地真相源，R5）

对应 Issue：**#38**「接管并发会话的另一项独有产物 —— `docs/agents/workflow.md` 的『子代理条目预算』规则」。
来源：Issue #26 的逐格复核发现；原文存在于分支 `fix/17-post-merge-remediation`（PR #21，**已关闭不合并**）。

## 承载表

| id | 内容 | 覆盖方式 | TC | 证据 |
| --- | --- | --- | --- | --- |
| A1 | 从该分支取出规则**原文**并做**阈值逐项复核** | 已实现（+证据） | AC-SB-3 | 见下「阈值复核表」；原文摘录见 PR body |
| A2 | 落地到 `docs/agents/workflow.md` **§4 并行与编排**（唯一真源） | 已实现（+TC） | AC-SB-1 / AC-SB-2 | 本节为 §4 内的 `###` 子节；`AGENTS.global.md` **不重复正文** |
| A3 | 依据改为**可追溯**（30 分钟默认时限 + 实测超时角色），并**如实标注样本边界** | 已实现（+证据） | AC-SB-3 | 规则内「依据（可追溯）」三条 |
| A4 | 合并后由主 Agent 重新同步（`workflow.md` 属映射内） | 待合并后执行（**本 PR 不做**） | AC-SB-4 | PR body 已注明；本分支上 `check-standard-drift.sh` 会报 1 条漂移（**预期**） |

## 阈值复核表（AC-SB-3 的核心）

| 原文表述 | 依据核查 | 处置 |
| --- | --- | --- |
| 「**30 分钟**」（超时口径） | ✅ **可追溯**：pi-subagents 默认前台运行时限＝30 分钟（`agents.md` 原文：*Foreground launches use 30 minutes when neither the call nor agent provides a timeout*；`configuration.md` 的 `timeoutMs` 可覆盖该兜底）。本机 3 次超时运行的 `timeoutMs` 实测均为 `1800000` | **保留**，并**改为指向该默认时限**（原文未说明 30 分钟的来源） |
| 「`test-acceptor` 与 `coder` 共 **3 次** 30 分钟超时」 | ⚠️ **部分不实**：本机保留记录中确为 **3 次**超时，但角色是 `coder`、`test-acceptor`、`pr-reviewer`（**各 1 次**）——**第三个是 `pr-reviewer` 而非 `coder` 的第 2 次**；且 `coder`/`test-acceptor` 两次发生于**另一项目**，本项目那次为 `pr-reviewer` ；另实测有 **1 次 `oracle` 以 1794s 擦边完成**（距 1800s 上限仅 ~6 秒，**未超时**） | **修正**为实测角色分布；**不写项目名/绝对路径**（`workflow.md` 属映射内，须避免项目专有字面量） |
| 「无一例外都是**广范围**任务」＋「**条目数是唯一的显著变量**」 | ❌ **不成立**：n=3；其中 `coder` 那次的任务条目为 **T1–T4（4 项）**，**已在建议范围内**；`pr-reviewer` 那次的根因是**串行长时子命令**（多次真实模型会话累积墙钟），非条目数 | **删除该因果断言**；改为**如实标注样本边界**（n=3 不足以支持该结论），并**新增第 5 条**：长时子命令计入预算 |
| 「N 建议 **≤ 5**」/"条目数 > 5 必须拆" | ⚠️ **无精确依据**（原引用的"3–4 项一次通过"未在保留记录中留下可复核样本） | **保留数值但降级为"建议"**（显式标注为操作约定、非统计阈值）；把"必须拆"改为**基于时限**的可追溯表述（"预计在默认时限内完不成 → 拆") |

## 统计口径（可复核；**避免宽口径假阳性**）

```text
口径：status.json 中 `state=failed` 且 (lastUpdate-startedAt)/1000 ≈ timeoutMs(1800s) → 真超时
实测：3 次（coder / test-acceptor / pr-reviewer 各 1）＋ 1 次 oracle 擦边完成（1794s，state=complete）
陷阱：不得用 `grep -l 'timed out'` 宽口径——**正在运行**的任务会把任务提示文本回显进 status.json → 假阳性
      （本次宽口径一度给出 4 次，经严格口径修正为 3 次）
```

## 证据（本分支实测）

```text
AC-SB-1  grep -q '子代理条目预算' docs/agents/workflow.md ; echo $?      → 0
AC-SB-2  workflow.md 计数=1 ｜ AGENTS.global.md 计数=0（无第二真源）
AC-SB-3  见上「阈值复核表」（30 分钟可指到 harness 文档；其余按实况修正）
AC-SB-4  （待合并后 resync）本分支预期漂移=1（仅 workflow.md）
AC-SB-5  本文件
回归     隔离模式 run-epic7-acs.sh → 见 PR body；negative-tests.sh → 见 PR body
红线     .github diff=0 ｜ ^Co-authored-by:=0 ｜ 身份唯一
AC-E10   映射内文本无项目专有字面量（soxbot-core / soxbot -p 等）→ 见 PR body 实测
```

## 排除项

| 项 | 理由 |
| --- | --- |
| PR #21 的其它改动（与 main 重复或冲突） | 本 Issue 只接管该单项规则 |
| 任何回退 #13 条款 A 的语义 | Issue 明令禁止 |
| 把该规则同时写进 `AGENTS.global.md` | 会造成**第二处真源**（AC-SB-2 禁止）；该文件是映射生成物 |
