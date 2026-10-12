# Issue #151 台账：advisor 顾问工具

- **Issue**：<https://github.com/soxbot/soxbot-core/issues/151>
- **类型**：feature（双模型协作第一轴；参照 Claude Code advisor）
- **状态**：T1~T4 已实现并合并（10 提交链，见下）；T5 真机冒烟 ✅（2026-10-12）——待独立验收 ≥ B 后收口

## 决策记录

| 日期 | 决策 | 依据/备注 |
| --- | --- | --- |
| 2026-10-09 | 立案（v1） | 业主批准备案；AC 12 / TC 14 / T1~T5；D1~D7 各带默认推荐 |
| 2026-10-09 | **D1~D7 裁定：全部按默认** | [Issue 评论 6080692938](https://github.com/soxbot/soxbot-core/issues/151#issuecomment-6080692938)；随裁定确认：顾问调用占一轮工具轮次；rank 相等不拦 |
| 2026-10-09 | 正文同步「已定口径」 | §3 注 + §4.0 表头改已裁定；Checklist 勾业主批准项 |
| 2026-10-09 | 第 1 轮评审（glm-5.3） | **0 blocker / 0 major / 5 minor / 2 nit**；报告评论 6080824894；12 代码锚点实测核对全过；D1~D7 裁定与正文无矛盾 |
| 2026-10-09 | 正文修 v2 | F1 ADR→028；F2 白名单显式登记 + 补登 `tool.call.finished`；F3/F4 §4.1 注入路径段；F5 rank 触发点 5 处；F6 行号；F7 Declined 放行注 |
| 2026-10-09 | 第 2 轮评审（glm-5.3） | **1 major / 2 nit**：F8 注入路径只覆盖 request.tools 面（漏系统提示工具段面 ⇒ #115 三判定点 desync）；F6 第 1 轮行号误判被 v2 盲从；F9 `-nt advisor` 语义错。报告评论 6080963381 |
| 2026-10-09 | 正文修 v3 | F8：**同一注入模式 × 3 调用点**（`agent/run.rs:202` / `runtime/run.rs:848`/`1142` 均输入侧 push）；F6 回改 44；F9 改 `-xt advisor` + 三面同步断言；F5 并为 4 处 |
| 2026-10-09 | **教训**：评审 findings 同样要实测复核再落笔 | 第 1 轮 F6 误判 `config.rs:42`，v2 未复核即盲从改错（原 44 才对）——「不盲从」不仅对顾问/模型，也对评审员 |
| 2026-10-09 | 第 3 轮评审（glm-5.3） | **干净（0 blocker / 0 major / 0 minor）——可以进入 S3**；F8/F6/F9 逐条闭合判定表全过；报告评论 6081235141 |
| 2026-10-09 | 第 3 轮 run 异常处置 | 两次收尾异常（末条 bash exit 1 无输出；续跑最终回复空响应）——**run 状态 ≠ 评审结论**：采信前逐条核对报告内实测证据（主 Agent 另抽查 F8 证据链 `runtime/run.rs:1138-1143`，成立） |
| 2026-10-12 | **S3 实现：T1~T4 完成并合并** | 10 提交链：`3d03bb2`（T1 数据模型：ModelDef.rank + Config.advisor_model）→ `80f050b`（T2 agent 侧核心）→ `166df10`（T2 注入点②③ F8 闭合）→ `d14967e`（T1 /advisor + --advisor）→ `2a4de23`（T3 journal 回放 + 补登 tool.call.finished）→ `0ef53c6`（T1 rank 配对校验）→ `52da254`（T4 ADR-028）→ `d0a1524`（T3 TUI 渲染 + /runs 单列）→ `e6fdeea`（T3 收尾 Match1 臂 + TC-AC4/AC-8） |
| 2026-10-12 | **T5 真机冒烟 ✅（TC-SMK-1）** | 主 glm-5.3 + 顾问 glm-5.3（同名自咨询，issue 边界允许）；`-p --advisor`；证据：rc=0 / journal `tool.call.started(name=advisor)` + `tool.call.finished(ok=true，完整意见)` + `advising.finished{model,status:reviewed,tokens:0}`；主模型结论明确引用顾问（「顾问意见已收到。我基本认同…」）；**tokens 0 = provider 无 usage 真值诚实回落**（既有批 C 边界 `runtime/run.rs:153`「流式 usage 面再议」，非 #151 引入；AC-9 口径「无真值 ⇒ 不造数」） |

## 门禁执行记录

| 日期 | 门禁 | 命令 | 结果 | 备注 | 执行者 |
| --- | --- | --- | --- | --- | --- |
| 2026-10-09 | ci-check | `bash scripts/gate.sh ci-check` | PASS | - | 主 Agent（纯文档立案） |
