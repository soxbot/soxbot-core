# Release Note 模板（复制为 `docs/tasks/release-<版本>.md`）

> 发布门（B 轨）的**唯一文档产出**。填写要求见
> [docs/agents/templates/task-tracking.md](../agents/templates/task-tracking.md#3-release-noterelease-版本md格式)。
> **本模板不得直接当作 Release Note 使用**——必须复制为目标文件名并逐项填写。

- 版本：`x.y.z-{commit-short-hash}`
- 用户友好版：`x-y-z`
- Tag：`v<x.y.z>`
- 分支：`release/<版本>`
- 触发条件：（`release/*` 分支 / 打 tag 前 / 业主明示）
- 日期：`YYYY-MM-DD`

## 1. 批次范围

```console
git log --oneline <上个 tag>..HEAD
```

| # | commit | 说明 |
| --- | --- | --- |
| 1 | | |

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| | `bash scripts/gate.sh all` | |

> 轻轨把完整验证推到发布前，故本批期间的定期全量门禁记录是**必需的防漂移证据**。
> 若期间未跑过 ⇒ 必须在发布门之前补跑一次并记录。

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version <版本>
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version= passed= failed= not_implemented= manual= skipped=
```

**`not_implemented` 处置**（必填，二选一）：

- [ ] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

> **不得**把 `not_implemented` 读作"通过"。接受与否必须由业主在此**明示**。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | （独立于实现者的子代理 / 人） |
| 评审范围 | 自上个 tag 以来的 diff（安全 / 资源 / 架构偏离） |
| 结论 | |
| 产出文件 | `<绝对路径>` |
| 未决 finding | （无则写"无"） |

## 5. 评分与评级

- 评级：`A / B / C / D`（口径见 [testing-gates.md](../agents/templates/testing-gates.md#4-验收评级)）
- 得分：`<score>` / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| | | | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | |
| 早期信号 | |
| 回滚方案 | |

## 7. 发布动作清单

- [ ] 发布门 `failed=0`
- [ ] 独立评审完成且无未决 finding
- [ ] `not_implemented` 已由业主明示接受（或本批无）
- [ ] 版本号已按规则递增并提交
- [ ] tag 已创建并推送
- [ ] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
