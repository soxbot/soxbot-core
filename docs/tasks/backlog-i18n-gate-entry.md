# Backlog: i18n 门禁标准入口（plan-i18n-gate-entry）

> **Plan**: [docs/tasks/plan-i18n-gate-entry.md](plan-i18n-gate-entry.md)（已过确认门）
> **Status**: done（2026-12-16 记录回写；S1 实际由 0.9.0 发布门期间 `7f2f251` 实现，S2 本轮补登）
> **Created**: 2025-12-03

## 台账

| id | slice | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | `gate.sh` 新增 `i18n` 子命令：`probe_i18n` + `run_i18n`（判定 + `--self-test` 随跑），未知子命令仍 fail-closed | — | `bash scripts/gate.sh i18n` 判定+self-test 全绿 exit 0；故意破坏则非 0；`gate.sh all` 仍 10 项不含 i18n | `scripts/gate.sh` | S | todo |
| S2 | 双文档登记：testing-gates.md 门禁总表加一行 + workflow.md §2.3 条件触发段 i18n 与 negative 并列 | S1 | 两文档含 i18n 入口口径；`standard` 门禁同步后 rc=0 | `docs/agents/templates/testing-gates.md`、`docs/agents/templates/workflow.md` | S | todo |

## 关键路径

`S1 → S2`（串行，无并行机会——S2 的文档口径依赖 S1 的实际入口行为）。

## 执行记录

- 2026-12-10 `7f2f251`：S1 落地（见台账；当时未回写本文件）。
- 2026-12-16：S2 落地——双文档登记 + 状态回写（S1→done、文件头 Status→done、plan 状态→done）。
