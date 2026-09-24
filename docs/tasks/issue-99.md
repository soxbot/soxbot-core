# Issue #99 — feat(m1b-a): queued/waiting-input + approval-policy + 越界检测 + 技能热重载

- 类型：feature
- 状态：**done**（PR #102 合并 d8f0eb7）S4 拆分完成（S3 已过审 2026-09-24 全案按建议；S5 实现启动）
- 分支：feat/99-state-approval
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/99
- 设计文档：见 Issue 正文 §4（9 态图/映射表/组合矩阵//reload 时序）+ ADR-012 M1b 行
- 版本：0.2.0（M1b 批次，Epic 完成后 y 位落定）
- 评级：-
- 评分：100/100

## S3 裁定（业主 2026-09-24「全案建议」）

A-1 `-a≡auto`（四值 `auto|ask|deny|deny-readonly`）· A-2 waiting-input=澄清问题态 · A-3 最小技能发现进本批

## 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 产出 |
| ---- | ---- | ---- | ---- | ------ | ---- |
| T1 | 状态机 9 态扩展（迁移表 + 违例负向） | - | done | coder+主 | contract.rs 243 行；core 209 测 |
| T2 | 审批四值策略 + 映射/优先级表 + args 解析 | - | done | 主（子代理超时收割） | TC-A4-1 八格 + args 矩阵 |
| T3 | 越界判定表 + fail-closed 兜底 | T2 | done | 主 | bash_assess + 闸门接线 + TC-A5/A8 |
| T4 | 技能发现模块 + /reload 接线 | - | done | coder+主（逃逸收割） | skills.rs + TC-A6-2 |
| T5 | 排队宿主（容量 16/保留语义/出队驱动） | T1 | done | 主 | TC-A1-1/2 回环 |
| T6 | 全量门禁 + conformance + coverage | T1/T3/T4/T5 | done | 主 | gate all 10/0/0 |

## AC ↔ 测试用例映射

见 Issue 正文 §5（TC-A1-1 … TC-A8-1；TC-A 前缀已核空闲）。覆盖率：总体 ≥95%，关键路径（迁移表/审批判定/越界判定）100%。

## 门禁执行记录

| 时间 | 门禁 | 结果 | 执行人 |
| ---- | ---- | ---- | ------ |
| 2026-09-24（T6/S6） | gate.sh all | 10/0/0（coverage 95.80%） | 主 |
| 2026-09-24（S7） | PR #102 评审 | PASS（2 minor） | 主（车道偏离登记） |
