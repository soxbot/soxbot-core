# 任务追踪（按轨道分载体）

> **载体随轨道走**：轻轨用流水账，发布门用 Release Note；有 Issue 流程的项目可另加 Issue 台账。
> **不再要求"每个 Issue 建一个文件"**——那是旧单轨模型的产物。

## 1. 三种载体

| 载体 | 轨道 | 文件 | 用途 | 粒度 |
| --- | --- | --- | --- | --- |
| **流水账** | A 轻轨 | `docs/tasks/fastlane.md` | 日常改动记账（日期 / commit / 一行说明 / 受影响门禁） | 一行一条 |
| **Release Note** | B 发布门 | `docs/tasks/release-<版本>.md` | 发布批次的唯一文档产出：范围、门禁结果、独立评审结论、评分 | 一批一份 |
| Issue 台账 | 可选（有 Issue 流程的项目） | `docs/tasks/issue-{ID}.md` | 复杂 Issue / Epic 的任务拆分与 AC↔TC 映射 | 一 Issue 一份 |

模板：

- 流水账：`docs/tasks/fastlane.md`（文件自带表头，直接追加）
- Release Note：复制 `docs/tasks/_TEMPLATE-release.md`
- Issue 台账：复制 `docs/tasks/_TEMPLATE.md`（仅 Issue 流程项目）

> 上列路径均为**项目根**相对路径（纯文本）——它们属项目侧产物，不在标准安装面内。

## 2. 流水账（`fastlane.md`）格式

```markdown
| 日期 | commit | 说明（一行） | 受影响门禁 | 结果 |
| --- | --- | --- | --- | --- |
| 2026-09-19 | 545b3cc | 新增变更分级判定器 | locale-robust, ci-check | 绿 |
```

规则：

1. **每次轻轨提交追加一行**（`git log` 可复核；一行说明不得为空）。
2. `受影响门禁` 取自 `scripts/classify-change.sh` 的输出；`结果` 只写 `绿` / `红`——**红则必须当场修复，不得留红行**。
3. 流水账**不做评审、不做评分**；它只保证可追溯（对应旧纪律"无 Issue 不动代码"的替代）。

## 3. Release Note（`release-<版本>.md`）格式

必须包含（骨架见 `_TEMPLATE-release.md`）：

1. **批次范围**：自上个 tag 以来的 commit 清单（`git log --oneline <last-tag>..HEAD`）。
2. **防漂移证据**：本批期间的定期全量门禁执行记录（见 [workflow.md §2.5](workflow.md#25-记账与定期全量门禁)）。
3. **发布门结果**：`RELEASE GATE SUMMARY` 原文（含 `not_implemented` 显式清单与否决理由）。
4. **独立评审结论**（MANUAL 步）：评审者、结论、产出文件路径。
5. **评分与评级**（`A/B/C/D`，满分 100；口径见 [testing-gates.md §5](testing-gates.md#5-评分与扣分)）。
6. **版本与 Tag**：`x.y.z-{commit-short-hash}` 与 tag 名。

## 4. 主 Agent 的"下一步"读取顺序

1. 读 `docs/tasks/fastlane.md` 末尾若干行 → 了解最近改动与门禁状态。
2. 若存在未归档的 `release-*.md`（无对应 tag）→ 说明**发布门进行中**，优先推进它。
3. 有 Issue 流程的项目：`ls docs/tasks/`，找出 `状态 != done` 的 `issue-*.md`。
4. 若无事可做 → 回到方案讨论模式，与业主讨论下一步。

## 5. 载体原则（重要，跨模型适用）

**Issue 正文不得作为唯一真相源。** 台账、承载表、评分、证据等需要长期沉淀的内容，
一律落在**仓库内的文档**并经提交进入版本历史；Issue 正文只保留渲染摘要与引用。

**理由**：Issue 正文**没有并发控制**——写入者「取旧正文 → 编辑 → 发布」会**静默覆盖**期间他人的发布
（lost update）。git 遇并发编辑会给冲突（可见、可解），Issue 正文只吞掉一方。
（真实事故：某项目台账因该成因被覆盖。）

## 6. 与 GitHub Issue 的同步（仅 Issue 流程项目）

每次更新 Issue 台账后必须同步：任务清单与状态、Checklist、测试报告、评分台账、验收结论。
同步用 `gh` CLI（**禁止 GitHub Actions**）：

```bash
gh issue comment <ID> --repo <owner>/<repo> --body-file /tmp/issue-<ID>-update.md
gh issue edit <ID> --repo <owner>/<repo> --body-file /tmp/issue-<ID>.md
```

> 发布门批次的对应要求见 [workflow.md §3.3](workflow.md#33-验收口径--回归口径不是新-ac-口径)：
> **验收口径 = 回归口径**，产出落在 Release Note，而不是逐改动 Issue。
