# Issue #115 — chore(tools)：工具注册表单—单一真源 + 组词表 + 可用集同源（S1/S2/S4 地基）

- 类型：chore（工具面 v2 Epic #114 的 M1 地基）
- 状态：review（工程落库完成，门禁全绿；待业主收口）
- 分支：`main`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/115
- 设计文档：见 Issue 正文（§4 设计）
- 父 Epic：#114
- 版本：0.3.0（轻轨不改版本号）
- 评级：-（chore 走机械 AC）
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | 单一真源：名字/schema/分发/组归属由表派生且一致；新增假工具仅改表一处 | ✅ |
| AC-2 | 组词表同源：`groups_of` 与 `capabilities_content` 均由 `TOOL_GROUP_NAMES` 派生；`M1A_TOOL_GROUPS` 硬编码消除 | ✅ |
| AC-3 | 可用集同源：prompt 工具段 == `request.tools`（net 关闭 ⇒ 二者均不含 net） | ✅ |
| AC-4 | deny 语义：deny 优先；执行层对未授权工具纵深拒绝（fail-closed） | ✅（机制；执行层守卫挂 #118） |
| AC-5 | 前缀稳定性：同一角色/net/MCP ⇒ 前缀 byte-identical | ✅ |
| AC-6 | 门禁：`gate.sh` 全绿；覆盖率 ≥ 95% | ✅ |

## 2. 依赖图

```mermaid
flowchart LR
    T11["T1.1 TOOL_TABLE"] --> T12["T1.2 TOOL_GROUPS"] --> T13["T1.3 active_tool_defs 同源"] --> T14["T1.4 ADR-016 + 判据修订"]
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T1.1 | `TOOL_TABLE`/`ToolSpec`，`tool_names`/`tool_defs`/`execute` 三处派生 | - | ✅ | 主 Agent | `main` | `registry.rs` | 10 工具表化 |
| T1.2 | `TOOL_GROUP_NAMES` + `group_of`/`tools_in_group`；`tool_groups_of` 改派生 | T1.1 | ✅ | 主 Agent | `main` | 组词表 | `M1A_TOOL_GROUPS` 删除 |
| T1.3 | `active_tool_defs` 可用集 + prompt/request 同源接线（`AgentLoop.role_policy` 接缝） | T1.1/1.2 | ✅ | 主 Agent | `main` | `active_tool_defs` | `system_prompt_view` 增 net 参数 |
| T1.4 | AC-3-4 判据修订（同可用集 byte-identical）+ 文档注释 | T1.3 | ✅ | 主 Agent | `main` | 判据 + 注释 | ADR-016 待 #122 定稿 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | `t115_ac1_table_is_single_source_of_truth` | 单元测试 | T1.1 | ✅ | 表→四者一致 |
| AC-1 | `t115_ac1_unknown_tool_is_unknown_not_vacuous` | 单元测试（负例） | T1.1 | ✅ | 未登记必报「未知」 |
| AC-2 | `t115_ac2_group_table_is_single_source` | 单元测试 | T1.2 | ✅ | 组词表派生 |
| AC-3 | `t115_ac3_request_tools_share_available_set` | 单元测试（集成） | T1.3 | ✅ | net 开关双向 |
| AC-4 | `t115_ac4_active_set_and_deny_precedence` | 单元测试 | T1.3 | ✅ | deny 优先 |
| AC-5 | `tc_ac3_4_same_available_set_identical_and_trimming_visible` | 单元测试 | T1.4 | ✅ | 同可用集 byte-identical |
| AC-6 | `gate.sh unit/coverage/ci-check` | 门禁 | T1.4 | ✅ | 见 §5 |

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-10-04 | classify | `scripts/classify-change.sh` | `gates=unit,coverage,ci-check contract_check=0` | - | 主 Agent |
| 2026-10-04 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent |
| 2026-10-04 | coverage | `bash scripts/gate.sh coverage` | PASS | 行 95.06%（≥95%） | 主 Agent |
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
| - | - | 无扣分 | 0 | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
|------|------|------|
| 2026-10-04 | 创建任务文档 | #114 Epic 拆分子 Issue 后开工 |
| 2026-10-04 | 表驱动重构落地 + 三闸全绿 | T1.1–T1.4 完成 |

## 9. 变更要点（工程交接）

- `crates/core/src/tools/registry.rs`：`TOOL_TABLE`/`ToolSpec`/`TOOL_GROUP_NAMES`/`tool_names`/`tool_defs`/`group_of`/`tools_in_group`/`RolePolicy`/`active_tool_defs`。
- `crates/core/src/agent/run.rs`：`AgentLoop.role_policy` 接缝（默认 None）；`request.tools` 改走 `active_tool_defs`。
- `crates/runtime/src/run.rs`：`tool_groups_of` 改派生；`system_prompt_view` 增 `net` 参数；run/视图共用可用集。
- `crates/core/src/prompt/{builtin,assembly,mod}.rs`：`M1A_TOOL_GROUPS` 删除，能力段改用 `TOOL_GROUP_NAMES`；`TC-AC3-4` 判据修订。
- **契约级变更**：prompt 工具段随可用集裁减（业主 2026 裁定 2）⇒ ADR-016（#122 定稿）。
- **未改**：`ToolContext`/`execute`/`tool_defs` 对外签名不变（内部表化）。
