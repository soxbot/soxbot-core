# Issue #151 台账：advisor 顾问工具

- **Issue**：<https://github.com/soxbot/soxbot-core/issues/151>
- **类型**：feature（双模型协作第一轴；参照 Claude Code advisor）
- **状态**：S2 评审中（v2，2026-10-09）—— 第 1 轮 0 blocker / 0 major / 5 minor / 2 nit（F1~F7 已修入 v2）→ **第 2 轮评审 → S3 审批**

## 决策记录

| 日期 | 决策 | 依据/备注 |
| --- | --- | --- |
| 2026-10-09 | 立案（v1） | 业主批准备案；AC 12 / TC 14 / T1~T5；D1~D7 各带默认推荐 |
| 2026-10-09 | **D1~D7 裁定：全部按默认** | [Issue 评论 6080692938](https://github.com/soxbot/soxbot-core/issues/151#issuecomment-6080692938)；随裁定确认：顾问调用占一轮工具轮次；rank 相等不拦 |
| 2026-10-09 | 正文同步「已定口径」 | §3 注 + §4.0 表头改已裁定；Checklist 勾业主批准项 |
| 2026-10-09 | 第 1 轮评审（glm-5.3） | **0 blocker / 0 major / 5 minor / 2 nit**；报告评论 6080824894；12 代码锚点实测核对全过；D1~D7 裁定与正文无矛盾 |
| 2026-10-09 | 正文修 v2 | F1 ADR→028；F2 白名单显式登记 + 补登 `tool.call.finished`；F3/F4 §4.1 注入路径段；F5 rank 触发点 5 处；F6 行号；F7 Declined 放行注 |

## 门禁执行记录

| 日期 | 门禁 | 命令 | 结果 | 备注 | 执行者 |
| --- | --- | --- | --- | --- | --- |
| 2026-10-09 | ci-check | `bash scripts/gate.sh ci-check` | PASS | - | 主 Agent（纯文档立案） |
