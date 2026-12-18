# Issue #118 — feat(tools)：角色工具白名单 sidecar + 能力校验 fail-fast

- 类型：feature（Epic #114 · M3）
- 状态：review
- 分支：`main`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/118
- 依赖：#115（已闭合）
- 父 Epic：#114
- 版本：0.3.0
- 评级：-
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | 白名单生效：`tools_allow` 生效（可用集仅授权组） | ✅ |
| AC-2 | 纵深拒绝：执行层对未授权工具 fail-closed | ✅ |
| AC-3 | deny 优先于 allow | ✅ |
| AC-4 | 未知能力组 ⇒ fail-fast + 明确提示（列可用组） | ✅ |
| AC-5 | 向后兼容：无 sidecar ⇒ 全允许 | ✅ |
| AC-6 | 非法 sidecar（语法错）⇒ fail-loud（形状提示） | ✅ |
| AC-7 | `/view-prompt` 工具段 = 可用集（展示即实发） | ✅ |
| AC-8 | 门禁全绿；覆盖率 ≥ 95% | ✅ |

## 2. 依赖图

```mermaid
flowchart LR
    T41["T4.1 RolePolicy 解析+校验"] --> T42["T4.2 可用集接线+执行层守卫"] --> T43["T4.3 fail-fast + 两入口 + /view-prompt"]
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T4.1 | `load_role_policy`（toml sidecar）+ 组名校验 | #115 | ✅ | 主 Agent | `main` | `prompt/roles.rs` | 未知组/语法错 fail-loud |
| T4.2 | `ToolContext.role_policy` + `execute` 守卫 + 可用集接线 | T4.1 | ✅ | 主 Agent | `main` | `registry.rs`/`agent/run.rs` | `ToolErrorCode::ToolNotAllowed` |
| T4.3 | 两入口（`-p` / TUI）+ `/view-prompt` + 运行时切换 | T4.2 | ✅ | 主 Agent | `main` | `main.rs`/`tui_session.rs`/`runtime/run.rs` | 每轮重载（与 config 同构） |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | `t118_ac1_sidecar_parses_policy` / `t118_ac1_role_policy_filters_request_tools` | 单元测试 | T4.1/T4.2 | ✅ | 解析 + 请求过滤 |
| AC-2 | `t118_ac2_execution_guard_denies_unallowed` | 单元测试 | T4.2 | ✅ | `ToolNotAllowed` + 无策略不受影响 |
| AC-3 | `t115_ac4_active_set_and_deny_precedence`（复用） | 单元测试 | T4.2 | ✅ | deny 胜出 |
| AC-4 | `t118_ac4_unknown_group_fails_loud` | 单元测试 | T4.1 | ✅ | 「net-remote」+ 可用组 |
| AC-5 | `t118_ac5_missing_sidecar_is_none` | 单元测试 | T4.1 | ✅ | `Ok(None)` |
| AC-6 | `t118_ac6_bad_toml_fails_loud` | 单元测试 | T4.1 | ✅ | 形状提示 |
| AC-7 | `tc_ac3_4_*`（#115）+ `system_prompt_view` 增 `role_policy` 参 | 单元测试 | T4.3 | ✅ | 展示即实发 |
| AC-8 | `gate.sh unit/coverage/ci-check` | 门禁 | T4.3 | ✅ | 见 §5 |

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-10-04 | classify | `scripts/classify-change.sh` | `gates=unit,coverage,ci-check contract_check=0` | - | 主 Agent |
| 2026-10-04 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent |
| 2026-10-04 | coverage | `bash scripts/gate.sh coverage` | PASS | 行 95.13% | 主 Agent |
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
| 2026-10-04 | 创建任务文档 | #114 Epic 子 Issue 开工 |
| 2026-10-04 | 角色工具白名单落地 + 三闸全绿 | T4.1–T4.3 完成 |

## 9. 备注与待业主确认

- **sidecar 形态**：`~/.soxbot/roles/<name>.toml`（可选）——
  ```toml
  tools_allow = ["fs", "search"]
  tools_deny  = ["net"]
  ```
  无该文件 ⇒ 全允许（= 既有行为）。
- **新外部依赖（请业主确认）**：`toml = "=1.1.6"`（`default-features=false`，仅 `parse`+`serde`+`std`）。仓库此前无 TOML 解析能力，而 sidecar 是业主 2026 批准的 **TOML** 格式；若业主希望改 JSON sidecar 以免新增依赖，可一行切换（改扩展名 + `serde_json`），机制不变。
- **纵深防御**：守卫在 `execute()` 入口（`ToolContext.role_policy`），因此**任何**分发路径（含未来新入口）都被覆盖，而非仅在 agent 循环。
- **失败语义**：`ToolErrorCode::ToolNotAllowed`——错误入史回注模型（不致命），模型可换方案。
- **运行时切换**：TUI 下 `/role` 每轮重载 sidecar（与 `config.json` 每轮重读同构），切换即时生效。
- **后续**：角色**目录模型**（`roles/<id>/role.toml`）迁移仍登记为独立 Issue。
