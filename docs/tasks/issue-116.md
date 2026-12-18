# Issue #116 — feat(tools)：search_grep 正则支持

- 类型：feature（Epic #114 · M2）
- 状态：review（工程落库完成，门禁全绿；待业主收口）
- 分支：`main`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/116
- 依赖：#115（已闭合）
- 父 Epic：#114
- 版本：0.3.0（轻轨不改版本号）
- 评级：-（-）
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | 正则命中（`fn \w+_`） | ✅ |
| AC-2 | 向后兼容：不传 `regex` ⇒ 旧输出逐字节不变 | ✅ |
| AC-3 | 正则 + `case_insensitive` | ✅ |
| AC-4 | 非法正则 ⇒ `InvalidParams` fail-loud（不降级为字面） | ✅ |
| AC-5 | 锚点/字符类（`^\s*use .*;`） | ✅ |
| AC-6 | 性能：预编译一次（非逐行编译） | ✅ |
| AC-7 | 门禁：`gate.sh` 全绿；覆盖率 ≥ 95% | ✅ |

## 2. 依赖图

```mermaid
flowchart LR
    T21["T2.1 Matcher + regex 依赖"] --> T22["T2.2 GrepParams.regex + 错误码"] --> T23["T2.3 schema/描述 + 测试"]
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T2.1 | `regex = "=1.13.1"` + `Matcher`（字面/正则，预编译） | #115 | ✅ | 主 Agent | `main` | `search_tools.rs` | 业主 2026 批准新依赖 |
| T2.2 | `GrepParams.regex`（默认 false）+ 非法正则 fail-loud | T2.1 | ✅ | 主 Agent | `main` | 参数 + 错误 | 不静默降级 |
| T2.3 | `search_grep`/`search_find` schema 与描述更新 + AC 测试 | T2.2 | ✅ | 主 Agent | `main` | 表条目 + 测试 | 消除「正则 → M1b」陈旧文案 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | `t116_ac1_regex_hit` | 单元测试 | T2.1 | ✅ | `fn \w+_` 命中第 1 行、第 2 行不中 |
| AC-2 | `t116_ac2_literal_default_unchanged` | 单元测试 | T2.2 | ✅ | 字面模式元字符当普通字符 |
| AC-3 | `t116_ac3_regex_case_insensitive` | 单元测试 | T2.1 | ✅ | `(?i)` 命中 |
| AC-4 | `t116_ac4_invalid_regex_fails_loud` | 单元测试（负例） | T2.2 | ✅ | `InvalidParams` + 文案 |
| AC-5 | `t116_ac5_anchors_and_classes` | 单元测试 | T2.1 | ✅ | 锚点生效 |
| AC-6 | `t116_ac*`（同一 `Matcher` 复用） | 单元测试 | T2.1 | ✅ | 编译一次 |
| AC-7 | `gate.sh unit/coverage/ci-check` | 门禁 | T2.3 | ✅ | 见 §5 |

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-10-04 | classify | `scripts/classify-change.sh` | `gates=unit,coverage,ci-check contract_check=0` | - | 主 Agent |
| 2026-10-04 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent |
| 2026-10-04 | coverage | `bash scripts/gate.sh coverage` | PASS | 行 95.09% | 主 Agent |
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
| 2026-10-04 | 正则支持落地 + 三闸全绿 | T2.1–T2.3 完成 |

## 9. 备注

- **新外部依赖**：`regex = "=1.13.1"`（纯 Rust、线性时间、无 unsafe；`check-deps.sh` 对外部依赖只列出不断言）。依赖决策记录入 ADR-017（#122 定稿）。
- **语义边界**：单行匹配（不跨行）；如需跨行用 `(?s)`（文档已声明）。
- **观察（非本 Issue 引入）**：`cargo test -p soxbot-core` 在并行负载下曾出现 4 个 MCP 子进程夹具测试同时失败、单独复跑即通过（flaky）；已登记待排查。
- **格式**：仓库此前非 rustfmt-clean 且 fmt 未入门禁；本 Issue 未对无关文件做格式化（`cargo fmt` 的无关改写已回退）。
