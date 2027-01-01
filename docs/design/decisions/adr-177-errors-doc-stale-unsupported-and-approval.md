# ADR-177：订正 `errors.md` 的两处过时契约表述（`UNSUPPORTED` 场景 + 审批前瞻段）

- **状态**：已采纳（轻轨）
- **日期**：2027-01-01
- **关联**：#232 / ADR-176（协议锚点接入 `doc-flags`）

## 1. 问题

`docs/schema/protocol/errors.md` 是 `ErrorCode` 的契约文档，其中两处表述与实现相反（逐条读代码核实）：

| 位置 | 旧口径 | 实测 |
| --- | --- | --- |
| §ErrorCode 表 第 6 行「典型场景」 | `RunStart`/`RunCancel`/`ApprovalAnswer`/`SessionResume`/`EventsResume`（**T12/M7 前**的结构化拒绝） | 这五类**都已承接**：#193 T12 承接 `SessionResume` / `EventsResume` / `RunStart` / `ApprovalAnswer`（`run_driver` 装配后），`RunCancel` 在无匹配活动 run 时才 `UNSUPPORTED`（`RpcDetail::NoActiveCancel`）。当下真正回 `UNSUPPORTED` 的只有四类：①**服务端未装配执行核**（`serve` 时 `run_driver=None`）的 `RunStart`/`ApprovalAnswer`；②`SessionDelete` 缺 `confirm` / 有活动 run（`SessionDeleteWhileRunning`）；③`RunCancel` 的 `run_id` 不匹配活动 run；④intercom 不可用（`IntercomUnavailable`） |
| §审批时序 末两条 | 「**`ApprovalRequested` 无生产者**（run 驱动 T12 欠账），本节为**前瞻契约**」+「RPC 客户端未在线时的审批策略……**随 run 驱动的审批接线一并定稿**」 | `ApprovalRequested` **已有生产者**：`run_driver::rpc_approval_hook`（`run_driver.rs:218`，ask 档才挂），`ApprovalAnswer` 上行经 `ApprovalPending::answer` 投递（未知 `approval_id` ⇒ 结构化 `UNSUPPORTED`）；超时键 `answerTimeoutMs` **缺省不超时**、显式配置才 `Timeout`（S5 修正：不再冒充「业主拒绝」，走 distinct reason）；断线/停机/取消由 `ApprovalPending::deny_all()` 置 `Deny`（fail-closed） |

这两处同属「后续 ADR 把功能做完，前一份文档的边界段没回填」的缺陷族（ADR-162 第五批处理的同一形态），但发生在 `docs/schema/` 而不是 `docs/design/decisions/` —— 前几批自查只扫了 ADR 的「未做」段。

## 2. 改法

只改表述、零行为改动：

- **§ErrorCode 表第 6 行**：把「典型场景」换成当下真实会回 `UNSUPPORTED` 的四类（并写明哪些已承接）；
- **§审批时序末两条**：改为生效契约（生产者位置、`answerTimeoutMs` 缺省语义、`deny_all()` 清扫语义）。

`errors.md` 的错误码表行是 `check-protocol-docs.sh` 第四判据（枚举值双向）的判定对象；本轮只改「典型场景」列与正文，不改 `| N | \`CODE\` |` 的枚举行 ⇒ 判据不受影响（实测仍 65/65 对齐）。

## 3. 边界

- 只核了 `errors.md` 一份；`docs/schema/protocol/` 其余三篇（`messages.md` / `intercom.md` / `README.md`）的**语义描述**未做同口径核对（`messages.md` 的锚点与枚举值已由 `check-protocol-docs.sh` 机械覆盖）。
- 这类「文档描述与实现相反」**无法机械化**：判据只能查「锚点存在 / 枚举值对齐」，语义正确性靠人工对账。
