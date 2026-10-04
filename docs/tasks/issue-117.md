# Issue #117 — feat(tools)：fs_read offset/limit 定位读

- 类型：feature（Epic #114 · M2）
- 状态：review（工程落库完成，门禁全绿；待业主收口）
- 分支：`main`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/117
- 依赖：#115（已闭合）
- 父 Epic：#114
- 版本：0.3.0
- 评级：-
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | `offset=1000, limit=50` ⇒ 仅第 1000–1049 行（0 基） | ✅ |
| AC-2 | 不传参数 ⇒ 与旧输出逐字节相同 | ✅ |
| AC-3 | offset 越界 ⇒ 空结果 + 明确提示 | ✅ |
| AC-4 | limit 超上限 ⇒ 钳制 + 提示 | ✅ |
| AC-5 | 与 256KB 字节上限交互 | ✅ |
| AC-6 | 大文件可用（不整体入上下文） | ✅ |
| AC-7 | 门禁全绿；覆盖率 ≥ 95% | ✅ |

## 2. 依赖图

```mermaid
flowchart LR
    T31["T3.1 ReadParams + read_slice"] --> T32["T3.2 边界/字节上限/兼容 + 表内 schema"]
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T3.1 | `ReadParams{offset,limit}` + `read_slice`（0 基切片） | #115 | ✅ | 主 Agent | `main` | `fs_tools.rs` | 输出保持裸内容（保护 fs_edit） |
| T3.2 | 越界/钳制/字节上限/兼容 + 表内 schema/描述 | T3.1 | ✅ | 主 Agent | `main` | 边界 + `registry.rs` | `MAX_LINES=2000` |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | `t117_ac1_offset_limit_slice` / `t117_ac1_tail_has_note` | 单元测试 | T3.1 | ✅ | 恰 50 行 / 尾段注记 |
| AC-2 | `t117_ac2_no_params_unchanged` | 单元测试 | T3.2 | ✅ | 逐字节 `hello\nworld\n` |
| AC-3 | `t117_ac3_offset_out_of_range` | 单元测试 | T3.2 | ✅ | 「超出文件总行数 100」+ 合法范围 |
| AC-4 | `t117_ac4_limit_clamped_with_note` | 单元测试 | T3.2 | ✅ | 「limit 已钳制到上限 2000」 |
| AC-5 | `t117_ac5_byte_cap_still_applies` | 单元测试 | T3.2 | ✅ | 单行 300KB ⇒ 截断标记 |
| AC-6 | `t117_ac6_empty_file_slice` | 单元测试 | T3.1 | ✅ | 空文件诚实空面 |
| AC-7 | `gate.sh unit/coverage/ci-check` | 门禁 | T3.2 | ✅ | 见 §5 |

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-10-04 | classify | `scripts/classify-change.sh` | `gates=unit,coverage,ci-check contract_check=0` | - | 主 Agent |
| 2026-10-04 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent |
| 2026-10-04 | coverage | `bash scripts/gate.sh coverage` | PASS | 行 95.12% | 主 Agent |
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
| 2026-10-04 | offset/limit 落地 + 三闸全绿 | T3.1–T3.2 完成 |

## 9. 备注

- **语义**：`offset` 为 **0 基行号**；`limit` 缺省/超限均钳制到 `MAX_LINES=2000`；定位读恒附「共 N 行；本次返回第 a–b 行」注记（模型可据此判断是否读完）。
- **兼容**：仅 `offset`/`limit` 均为 `None` 时走旧路径（全文 ≤256KB），逐字节不变。
- **顺手修复（存量 flaky）**：`crates/runtime/src/lock.rs::lock_is_released_after_drop` 未使用同文件既有的 `acquire_until_not_held` 有界重试助手 ⇒ 在 llvm-cov 并行负载下偶发失败（macOS close→重取瞬时 Held）。改用该助手（语义不弱化：持续 Held 仍判失败），消除门禁抖动。
