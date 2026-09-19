# 任务追踪（docs/tasks/issue-{ID}.md）

> 远端由 GitHub Issue 跟踪，本地由 `docs/tasks/issue-{ID}.md` 跟踪。
> 主 Agent 通过本目录即可知道"接下来做什么"。

## 1. 文件规则

| 规则 | 说明 |
| ------ | ------ |
| 命名 | `issue-{ID}.md`，`{ID}` 必须等于 GitHub Issue 编号（如 `issue-12.md`） |
| 位置 | `docs/tasks/` 根目录，不再分层 |
| 时机 | S4 创建；S5 每个任务项提交时更新；S6/S7/S8 更新状态与结论 |
| 同步 | 每次更新本文件后，必须同步更新 Issue 中的任务清单/Checklist（R5） |
| 归档 | Issue 关闭后文件保留（作为历史），在文件头部标记 `状态: done` |
| 模板 | 复制 [\_TEMPLATE.md](_TEMPLATE.md) |

## 2. 任务状态机

```mermaid
stateDiagram-v2
    [*] --> todo
    todo --> in_progress: coder 领取
    in_progress --> blocked: 需要决策/依赖未就绪
    blocked --> in_progress: 决策到位/依赖解除
    in_progress --> review: 实现+单测完成
    review --> in_progress: 门禁不通过
    review --> done: 门禁通过(单测全绿+覆盖>=95%+AC覆盖)
    done --> [*]
```

| 状态 | 含义 | 允许的下一步 |
| ------ | ------ | -------------- |
| `todo` | 已拆分，未开始 | `in_progress` |
| `in_progress` | 正在实现 | `review` / `blocked` |
| `blocked` | 被阻塞（依赖/决策） | `in_progress` |
| `review` | 已提测（本地门禁） | `done` / `in_progress` |
| `done` | 门禁通过 | 仅允许因后续发现缺陷而回退 |

## 3. 依赖与并行度

```mermaid
flowchart LR
    T1["T1 数据模型/Schema"] --> T2["T2 后端接口"]
    T1 --> T3["T3 前端页面"]
    T2 --> T4["T4 集成与 e2e"]
    T3 --> T4
```

规则：

1. 每个 Issue 至少一张依赖图（Mermaid）。
2. 无依赖的任务并行；有依赖的必须等上游**产出固化**（接口/类型/Schema 已提交）后再启动。
3. 同一目录同一时间只允许一个写者；并行任务使用独立 worktree/分支。
4. 关键路径上的任务必须标注 `critical: true`，优先保障资源。
5. 任务粒度要求：单个任务可在一次 `coder` 会话内完成，并且可以独立验证。

## 4. 文件结构

```markdown
# Issue #{ID} — <标题>

- 类型：epic / feature / bug
- 状态：todo / in_progress / blocked / review / done
- 分支：<branch>
- 设计文档：<Issue 链接 / docs/design/...>
- 版本：x.y.z-{short-hash}
- 评分：<score>/100（评级：A/B/C/D）

## 1. 目标与 AC 摘要
（引用 Issue 的 AC 列表）

## 2. 依赖图
（Mermaid）

## 3. 任务清单
| Task | 内容 | 依赖 | 状态 | 负责人(agent) | 分支/提交 | 产出 | 备注 |
|------|------|------|------|---------------|-----------|------|------|

## 4. AC ↔ 测试用例 ↔ 任务 映射
| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|

## 5. 门禁执行记录
| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|

## 6. 评审与验收记录
| 阶段 | 执行人 | 结论 | 链接 |
|------|--------|------|------|
| S2 issue-reviewer | | | |
| S3 业主批准 | | | |
| S6 验收 | | 评级 | |
| S7 PR 评审 | | | |

## 7. 评分台账
| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|

## 8. 变更日志
| 时间 | 变更 | 原因 |
|------|------|------|
```

## 5. 主 Agent 的"下一步"读取顺序

1. `ls docs/tasks/` → 找出 `状态 != done` 的 Issue 文件；
2. 打开状态为 `in_progress` / `blocked` 的文件，读取任务清单中未完成项；
3. 若存在多条 `todo`，按依赖图与 `critical` 标记决定并行/串行；
4. 若所有任务为 `done` 但 Issue 未关闭 → 进入 S6；
5. 若本目录无进行中的文件 → 回到 S0，与业主讨论下一个 Issue。

## 6. 与 GitHub Issue 的同步清单

每次更新本文件必须同步：

- [ ] Issue 正文的任务清单与状态
- [ ] Issue 的 Checklist 勾选
- [ ] Issue 的测试报告（命令、结果、覆盖率）
- [ ] Issue 的评分台账（如有扣分）
- [ ] Issue 的验收报告与评级（S6）
- [ ] 结论性评论（S2/S3/S6/S7）

同步方式使用 `gh` CLI（禁止 GitHub Actions）：

```bash
gh issue comment <ID> --repo <owner>/<repo> --body-file /tmp/issue-<ID>-update.md
gh issue edit <ID> --repo <owner>/<repo> --body-file /tmp/issue-<ID>.md
```

## 载体原则（#19 新增）

**Issue 正文不得作为唯一真相源。** 台账、承载表、评分、证据等需要长期沉淀的内容，一律落在仓库内的任务文档（`docs/tasks/issue-{ID}.md`）并经 PR 提交；Issue 正文只保留渲染摘要与引用。

理由：Issue 正文**没有并发控制**，写入者「取旧正文 → 编辑 → 发布」会**静默覆盖**期间他人的发布（lost update）。git 遇并发编辑会给冲突（可见、可解），Issue 正文只吞掉一方。2026-09-14T02:35:16Z 台账事故即此成因。
