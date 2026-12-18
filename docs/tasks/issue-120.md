# Issue #120 — feat(tools)：git 只读工具

- 类型：feature（Epic #114 · M5）
- 状态：review
- 分支：`main`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/120
- 依赖：#115（已闭合）
- 父 Epic：#114
- 版本：0.3.0
- 评级：-
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | `status` 结构化输出 | ✅ |
| AC-2 | `diff`（可选 path） | ✅ |
| AC-3 | `log`（可选 `-n <k>`） | ✅ |
| AC-4 | `show` / `blame` / `branch`（列举） | ✅ |
| AC-5 | 写子命令拒绝 + 指向 `bash` + 审批 | ✅ |
| AC-6 | 任意 shell / 非白名单开关拒绝（数组传参） | ✅ |
| AC-7 | 非仓库 ⇒ 明确错误 | ✅ |
| AC-8 | 输出上限截断 | ✅ |
| AC-9 | 路径沙箱约束 | ✅ |
| AC-10 | 门禁全绿；覆盖率 ≥ 95% | ✅ |

## 2. 依赖图

```mermaid
flowchart LR
    T61["T6.1 GitParams + 白名单 + 数组执行"] --> T62["T6.2 边界（沙箱/非仓库/输出上限/参数）"] --> T63["T6.3 表接线 + 组词表 git"]
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T6.1 | `git_tool::execute`：只读子命令白名单 + 开关白名单 + `Command` 数组传参 | #115 | ✅ | 主 Agent | `main` | `git_tool.rs` | 不经 shell |
| T6.2 | 沙箱/非仓库/输出上限/参数上限/`-n` 值校验 | T6.1 | ✅ | 主 Agent | `main` | 边界 | fail-closed |
| T6.3 | 表项（schema/exec/描述）+ `TOOL_GROUP_NAMES` 增 `git` + 黄金快照同步 | T6.1 | ✅ | 主 Agent | `main` | `registry.rs`/`assembly.rs` | 11 工具 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1..AC-4 | `t120_readonly_subcommands_work` | 功能（真实临时仓库） | T6.1 | ✅ | 6 子命令均可用 |
| AC-5 | `t120_write_subcommands_rejected` | 单元测试 | T6.1 | ✅ | 5 写命令全拒 + 指向 bash |
| AC-6 | `t120_unknown_flags_and_injection_rejected` | 单元测试（负例） | T6.1 | ✅ | 未知开关/注入串/branch 位置参数/`-n` 非法/参数过多 |
| AC-7 | `t120_non_repo_reports_clearly` | 单元测试 | T6.2 | ✅ | 「非 git 仓库」 |
| AC-8 | `t120_output_truncated` | 单元测试 | T6.2 | ✅ | 截断标记 |
| AC-9 | `t120_path_outside_rejected` | 单元测试 | T6.2 | ✅ | `PathOutsideWorkspace` |
| AC-10 | `gate.sh unit/coverage/ci-check` | 门禁 | T6.3 | ✅ | 见 §5 |

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-10-04 | classify | `scripts/classify-change.sh` | `gates=unit,coverage,ci-check contract_check=0` | - | 主 Agent |
| 2026-10-04 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent |
| 2026-10-04 | coverage | `bash scripts/gate.sh coverage` | PASS | 行 95.13%（首跑因新文件未跟踪被扫描面断言拦下，提交后复跑通过） | 主 Agent |
| 2026-10-04 | ci-check | `bash scripts/gate.sh ci-check` | PASS | - | 主 Agent |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| 独立评审（MANUAL） | - | - | - |
| 业主批准 | - | - | - |
| 验收测试 | - | 评级：- | |
| 发布门 | `release-gate.sh` | - | |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| 2026-10-04 | coverage 首跑 | 新文件未跟踪被「扫描面断言」拦下——**门禁按设计工作**（非缺陷）；流程教训：新增源文件须先提交再跑 coverage | 0 | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
|------|------|------|
| 2026-10-04 | 创建任务文档 | #114 Epic 子 Issue 开工 |
| 2026-10-04 | git 只读工具落地 + 门禁全绿 | T6.1–T6.3 完成 |

## 9. 备注

- **免审批**：只读子命令不触发 bash 审批（与「读操作免审批」口径一致）；**写操作仍走 `bash` + 审批**，防线不搬家。
- **白名单两层**：子命令白名单（`status/diff/log/show/blame/branch`）+ 每子命令开关白名单；`branch` **不授权位置参数**（位置参数会创建/删除分支）。
- **不经 shell**：参数以数组传给 `git`，注入面为零；`GIT_PAGER=cat` / `GIT_TERMINAL_PROMPT=0` 防挂死。
- **流程教训**：coverage 门禁的「扫描面断言」要求计入文件必须已被 git 跟踪 ⇒ 新增源文件时**先提交再跑 coverage**（本次首跑失败即此因，非测试缺陷）。
