# Issue #151 台账：advisor 顾问工具

- **Issue**：<https://github.com/soxbot/soxbot-core/issues/151>
- **类型**：feature（双模型协作第一轴；参照 Claude Code advisor）
- **状态**：S2 评审中（v1 + 裁定，2026-10-09）—— D1~D7 已裁定（全默认）→ **issue-reviewer 评审 → S3 审批**

## 决策记录

| 日期 | 决策 | 依据/备注 |
| --- | --- | --- |
| 2026-10-09 | 立案（v1） | 业主批准备案；AC 12 / TC 14 / T1~T5；D1~D7 各带默认推荐 |
| 2026-10-09 | **D1~D7 裁定：全部按默认** | [Issue 评论 6080692938](https://github.com/soxbot/soxbot-core/issues/151#issuecomment-6080692938)；随裁定确认：顾问调用占一轮工具轮次；rank 相等不拦 |
| 2026-10-09 | 正文同步「已定口径」 | §3 注 + §4.0 表头改已裁定；Checklist 勾业主批准项 |

## 门禁执行记录

| 日期 | 门禁 | 命令 | 结果 | 备注 | 执行者 |
| --- | --- | --- | --- | --- | --- |
| 2026-10-09 | ci-check | `bash scripts/gate.sh ci-check` | PASS | - | 主 Agent（纯文档立案） |
