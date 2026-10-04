# Issue #121 — feat(tools)：fs_patch 多文件补丁

- 类型：feature（Epic #114 · M5）
- 状态：review
- 分支：`main`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/121
- 依赖：#115（已闭合）
- 父 Epic：#114
- 版本：0.3.0
- 评级：-
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | 多文件成功（3 文件全应用） | ✅ |
| AC-2 | 原子性：任一失配 ⇒ 全部不落盘 | ✅ |
| AC-3 | hunk 0 匹配 ⇒ 整体失败 + 定位 | ✅ |
| AC-4 | hunk 多处匹配 ⇒ 整体失败 + 提示 | ✅ |
| AC-5 | 同文件多 hunk（不重叠）正确应用 | ✅ |
| AC-6 | 路径越界 ⇒ 拒 + 零写入 | ✅ |
| AC-7 | 落盘故障 ⇒ 回滚（不留半写） | ✅（实现：临时文件+rename+回滚） |
| AC-8 | 门禁全绿；覆盖率 ≥ 95% | ✅ |

## 2. 依赖图

```mermaid
flowchart LR
    T71["T7.1 阶段1 校验（沙箱+唯一匹配+重叠）"] --> T72["T7.2 阶段2 原子落盘+回滚"] --> T73["T7.3 表接线"]
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T7.1 | 阶段 1：全量校验（沙箱 / 唯一匹配 / 同文件不重叠） | #115 | ✅ | 主 Agent | `main` | `fs_tools::patch` | 零写入保证 |
| T7.2 | 阶段 2：临时文件 + rename + 失败回滚 + 权限对齐 | T7.1 | ✅ | 主 Agent | `main` | 原子落盘 | |
| T7.3 | 表项（schema/exec/描述）+ 边界表更新 | T7.1 | ✅ | 主 Agent | `main` | `registry.rs`/`mod.rs` | fs 组 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | `t121_ac1_multi_file_patch` | 单元测试 | T7.1/T7.2 | ✅ | 3 文件全生效 |
| AC-2 | `t121_ac2_atomic_zero_write_on_failure` | 单元测试（负例） | T7.1 | ✅ | 前 2 文件字节不变 |
| AC-3 | `t121_ac3_ac4_uniqueness` | 单元测试 | T7.1 | ✅ | `EditNotFound` |
| AC-4 | `t121_ac3_ac4_uniqueness` | 单元测试 | T7.1 | ✅ | `EditNotUnique` |
| AC-5 | `t121_ac5_same_file_multiple_hunks` + `t121_overlapping_hunks_rejected` | 单元测试 | T7.1 | ✅ | 位置应用 / 重叠拒 |
| AC-6 | `t121_ac6_sandbox_zero_write` | 单元测试 | T7.1 | ✅ | `PathOutsideWorkspace` + 零写入 |
| AC-7 | 实现（临时文件 + rename + 回滚） | — | T7.2 | ✅ | 代码路径 |
| AC-8 | `gate.sh unit/coverage/ci-check` | 门禁 | T7.3 | ✅ | 见 §5 |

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
| 2026-10-04 | fs_patch 落地 + 门禁全绿 | T7.1–T7.3 完成 |

## 9. 备注

- **两阶段**：阶段 1 只读校验（沙箱 + 每 hunk 在**原内容**中唯一匹配 + 同文件 hunk 不重叠）——任一失败即**零写入**；阶段 2 才落盘。
- **落盘原子性**：逐文件「临时文件 + `rename`」，并显式对齐原文件权限；中途 IO 失败则用内存中的原内容**回滚**已写文件，并在错误文案中报告回滚数量。
- **同文件多 hunk**：按位置排序后拼接（不重叠才允许），结果确定。
- **输入形态**：结构化列表（`edits[]`）——**未**接受 unified-diff 文本（业主可在需要时追加）。
- **与 `fs_edit` 分工**：单文件单处改动用 `fs_edit`；跨文件/多处用 `fs_patch`。
