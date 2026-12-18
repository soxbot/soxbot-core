# Issue #122 — chore(tools)：工具面 v2 文档/schema/ADR/版本号收口

- 类型：chore（Epic #114 · M6 收口）
- 状态：review
- 分支：`main`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/122
- 依赖：#116–#121（均已闭合）
- 父 Epic：#114
- 版本：0.3.0（**未递增**——版本号属发布门，见 §9）
- 评级：-
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | 工具清单一致（文档 ↔ 实现） | ✅ |
| AC-2 | 组表一致（`TOOL_GROUP_NAMES` ↔ roles.md §5） | ✅ |
| AC-3 | schema 含 `net.search` | ✅ |
| AC-4 | ADR-016 / ADR-017 定稿 accepted | ✅ |
| AC-5 | 版本与 Release Note | ⏸ **移交发布门**（见 §9） |
| AC-6 | 门禁全绿 | ✅ |

## 2. 依赖图

```mermaid
flowchart LR
    T81["T8.1 文档回写"] --> T84["T8.4 版本+Note（移交发布门）"]
    T82["T8.2 schema 核验"] --> T84
    T83["T8.3 ADR 定稿"] --> T84
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T8.1 | 回写 roles.md §5 组表（含实现状态列）/ cli-surface.md H 工具行 | #116–#121 | ✅ | 主 Agent | `main` | 文档 | 以机械判据为准 |
| T8.2 | `--print-config-schema` 含 `net.search` 核验 | #119 | ✅ | 主 Agent | `main` | 核验证据 | 已由 #119 落地并实测 |
| T8.3 | 撰写 ADR-016 / ADR-017 并推进为 accepted + 索引登记 | #115/#119 | ✅ | 主 Agent | `main` | ADR | 业主 2026-10-04 已批准对应裁决 |
| T8.4 | 版本号递增 + Release Note | T8.1–8.3 | ⏸ | — | — | — | **属发布门（B 轨）**，需业主批准发布批次 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | 文档/实现逐项比对（12 工具） | 功能（人工比对） | T8.1 | ✅ | roles.md / cli-surface.md |
| AC-2 | 组表比对（`TOOL_GROUP_NAMES` = bash/fs/git/search/net/mcp） | 功能 | T8.1 | ✅ | roles.md §5 |
| AC-3 | `soxbot --print-config-schema` 含 `net.search` | 冒烟 | T8.2 | ✅ | 实测 `True` |
| AC-4 | ADR 索引状态为 accepted | 功能 | T8.3 | ✅ | decisions/README.md |
| AC-5 | tag + `docs/tasks/release-<版本>.md` | 发布门 | T8.4 | ⏸ | 待业主批准发布批次 |
| AC-6 | `gate.sh ci-check`（纯文档改动） | 门禁 | T8.1/8.3 | ✅ | 见 §5 |

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-10-04 | classify | `scripts/classify-change.sh` | `gates=ci-check`（纯文档） | - | 主 Agent |
| 2026-10-04 | ci-check | `bash scripts/gate.sh ci-check` | PASS | - | 主 Agent |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| 独立评审（MANUAL） | - | - | - |
| 业主批准 | - | - | - |
| 验收测试 | - | 评级：- | |
| 发布门 | `release-gate.sh` | ⏸ 待业主批准发布批次 | |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| - | - | 无扣分 | 0 | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
|------|------|------|
| 2026-10-04 | 创建任务文档 | #114 Epic 子 Issue 开工 |
| 2026-10-04 | 文档回写 + ADR-016/017 定稿 + schema 核验 | T8.1–T8.3 完成 |

## 9. 版本号与 Release Note（移交发布门）

**本次未递增版本号、未出 Release Note**，依据 **AGENTS.md §5**：

> 版本号在**发布门**递增，轻轨提交**不**动版本号。

AGENTS.md §1 的 B 轨（发布门）**唯一批准点 = 业主**，本项目当前**未获发布批次批准**，故：

- 版本号保持 `0.3.0`；
- 发布门（`scripts/release-gate.sh` 五步）与 `docs/tasks/release-<版本>.md` **待业主批准发布批次后执行**；
- 建议批次口径：`0.4.0`（`y` 递增 = 完成一个 Epic；本轮完成 Epic #114）。

### 发布门前置清单（提请业主）

1. 批准发布批次（触发 B 轨）；
2. 决定 `0.4.0` 版本号与 tag 时机；
3. 注意：本地 `main` 领先 `origin/main` **逾 130 提交**，远端停在 `77526ee`（2026-09-27）——推送/打 tag 属发布门前置，需业主明示批准。

## 10. 工具面 v2 收口快照（Epic #114）

| 子 Issue | 内容 | 提交 |
|---|---|---|
| #115 | 注册表单一真源 + 组词表 + 可用集同源 | `4e18e77` |
| #116 | grep 正则 | `4066f11` |
| #117 | fs_read offset/limit | `53e76b3` |
| #118 | 角色工具白名单 sidecar + fail-fast | `5c306e9` |
| #119 | web provider 抽象 | `05e4f63` |
| #120 | git 只读工具 | `cf2117f` |
| #121 | fs_patch 多文件补丁 | `c654a48` |
| #122 | 文档/schema/ADR 收口 | 本波 |

**native 工具数：10 → 12**（新增 `git`、`fs_patch`）；**组**：bash/fs/git/search/net/mcp。
**能力组可插拔**：`TOOL_TABLE` 一行 + `provider_for` 一行。
**契约级变更**：工具段随可用集裁剪（ADR-016 决策 4）。
**新增外部依赖**：`regex`、`toml`（ADR-017 台账）。
