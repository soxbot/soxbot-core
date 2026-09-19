# 轻轨流水账（fastlane）

> 轻轨（A 轨）日常改动的记账载体。**每次轻轨提交追加一行**。
> 规则见 [docs/agents/templates/task-tracking.md](../agents/templates/task-tracking.md#2-流水账fastlanemd格式)。
> 一行说明不得为空；`结果` 只写 `绿` / `红`，**红则必须当场修复，不得留红行**。
> `受影响门禁` 取自 `bash scripts/classify-change.sh` 的输出。

| 日期 | commit | 说明（一行） | 受影响门禁 | 结果 |
| --- | --- | --- | --- | --- |
| 2026-09-19 | 545b3cc | 新增变更分级判定器（不可逆面单一真相源 + 四例自检） | locale-robust, ci-check | 绿 |
| 2026-09-19 | 134a169 | 新增契约兼容机械检查（四层判定 + 四例自检） | locale-robust, ci-check | 绿 |
| 2026-09-19 | 404c9e1 | 新增发布门编排（五步 + 三态判定矩阵自检） | locale-robust, ci-check | 绿 |
| 2026-09-19 | b90eea5 | 新增 appendix（教训 / 校准依据），自 workflow 与 issue-guide 迁出 | standard, ci-check | 绿 |
| 2026-09-19 | b954b07 | workflow.md 双轨重写（199 行）；修复旧文件中的失效链接 | standard, ci-check | 绿 |
| 2026-09-19 | c79aa16 | 门禁 / 角色 / 任务追踪按双轨改造 + 两种追踪载体 | standard, ci-check | 绿 |
| 2026-09-19 | 7530289 | 链接布局约定 + 标准安装布局缺陷登记 | standard, ci-check | 绿 |
| 2026-09-19 | 318dc8c | 项目 AGENTS.md 双轨登记 + R4 改写 | standard, ci-check | 绿 |
| 2026-09-19 | 28ce8ce | standard-map 纳入 appendix 两项映射 | standard | 绿 |
| 2026-09-19 | 927b3fc | tuning §4 并行与编排（自旧 workflow §4 迁入） | standard | 绿 |
| 2026-09-19 | 0fb2bf9 | 全局框架 M4/A6 + docs/tasks 索引去阶段化 | standard | 绿 |
| 2026-09-19 | 7cecb42 | 补齐既有机械断言所需的条款关键词 | standard, locale-robust | 绿 |
| 2026-09-19 | c6a88f0 | 负例断言改指条款新载体（内容未变） | locale-robust | 绿 |
| 2026-09-19 | 0641a1f | testing-gates §6 补关键词落点 | standard | 绿 |
| 2026-09-19 | dc77e92 | workflow 精简至 198 行 | standard | 绿 |
| 2026-09-19 | a867b61 | 发现项引用 #71/#72 | standard | 绿 |
| 2026-09-19 | 4ff013a | 合并到 main（--no-ff），分支已删除 | standard, drift | 绿 |

> **说明（避免与 Issue 台账双记）**：Issue #70 的提交同时出现在本流水账与 `issue-70.md`：
> 本表是 **commit 粒度**的轻轨记账（受影响门禁 + 结果），`issue-70.md` 是 **AC/TC/门禁**粒度的 Issue 台账。
> 两者**粒度不同、非重复**；#70 为双轨化试点，同时使用两个载体以对照两者分工。
