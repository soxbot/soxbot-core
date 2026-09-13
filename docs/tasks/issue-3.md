# Issue #3 — M1a 最小可用闭环（协议 + Runtime + 会话 + 模型 + 工具 + TUI）

- 类型：epic
- 状态：in_progress（S4 门禁与任务拆分）
- 分支：待各子 Issue 创建时确定（`feat/<子IssueID>-<slug>` / `chore/<子IssueID>-<slug>`）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/3>
- 里程碑：M1a · 最小可用闭环
- 设计文档：见 Issue #3 正文（§4.1–§4.13）+ `docs/design/product/*` + `docs/design/decisions/adr-0*`
- 版本：0.1.0（M1a 首个可闭合阶段）
- 评级：-（A/B/C/D）
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
| ---- | ------ | ------ |
| AC-1 | Runtime 生命周期（单实例 / stale lock / attach / 恢复语义） | todo |
| AC-2 | 协议往返（§4.11 测量规格：首事件 <30ms、吞吐丢失=0、取消 ≤100ms 且活动任务数=0、conformance C-1~C-6） | todo |
| AC-3 | 会话与上下文装配（发现规则 / byte-identical / `/view-prompt`） | todo |
| AC-4 | Provider（云 jingyuan + 本地 llama.cpp / 能力校验） | todo |
| AC-5 | 工具与沙箱（fs/search 越界拒绝；bash 审批唯一闸门） | todo |
| AC-6 | TUI 7 态状态机 | todo |
| AC-7 | CLI（`--init` 幂等且可用 / `-p` / `-a` / 默认启动 TUI） | todo |
| AC-8 | 最小交付契约 3 项（含失败路径） | todo |
| AC-9 | 覆盖率与 AC↔TC 映射 | todo |
| AC-10 | 端到端冒烟（≤5 分钟） | todo |
| AC-11 | 多会话并存（两客户端互不串扰 + 排队可见） | todo |
| AC-12 | 上下文用量一行可见 | todo |

## 2. 依赖图（任务级）

```mermaid
flowchart LR
    T0a["T0a 骨架"] --> T0b["T0b 内存模型 ADR"]
    T0a --> T1["T1 协议"]
    T0a --> T3["T3 会话"]
    T0a --> T5["T5 Provider"]
    T0a --> T6["T6 工具与沙箱"]
    T0b --> T3
    T1 --> T2["T2 Runtime"]
    T1 --> T7["T7 TUI"]
    T2 --> T7
    T3 --> T4["T4 指令装配"]
    T4 --> T12["T12 agent 执行循环"]
    T5 --> T12
    T6 --> T12
    T6 --> T8["T8 审批"]
    T7 --> T8
    T2 --> T9["T9 CLI"]
    T7 --> T9
    T8 --> T9
    T12 --> T10["T10 交付契约"]
    T11["T11 门禁（贯穿）"]
    T10 --> T13["T13 端到端验收"]
    T11 --> T13
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 子 Issue | 产出 |
| ------ | ------ | ------ | ------ | -------- | ---------- | ------ |
| T0a | workspace 与 crate 骨架 + 门禁基础设施 | — | in_progress | 主 Agent | **[#4](https://github.com/soxbot/soxbot-core/issues/4)**（已创建） | 可编译 workspace + 门禁脚本 |
| T0b | ★ 会话状态内存模型 ADR | T0a | blocked | 主 Agent（独立评审） | 待建（波次 1） | 新 ADR + 原型证据 |
| T1 | 协议：IDL + 帧编解码 + 版本协商 + conformance | T0a | blocked | 主 Agent | 待建（波次 1） | `protocol` crate + C-1~C-6 |
| T2 | Runtime：生命周期与单实例 | T1 | blocked | 主 Agent | 待建（波次 1） | `runtime` crate |
| T3 | 会话：SQLite+JSONL、schema 版本与迁移 | T0a,T0b | blocked | 主 Agent | 待建（波次 2） | `core/session` |
| T4 | 指令装配 + 发现规则 + `/view-prompt` | T3 | blocked | 主 Agent | 待建（波次 2） | `core/prompt` |
| T5 | Provider（云 + 本地 llama.cpp） | T0a | blocked | 主 Agent | 待建（波次 2） | `core/provider` |
| T6 | 工具与路径沙箱 + 审批钩子 | T0a | blocked | 主 Agent | 待建（波次 2） | `host` + `core/tools` |
| T7 | TUI 7 态 + 流式 + 用量一行 | T1,T2 | blocked | 主 Agent | 待建（波次 3） | `shell-tui` |
| T8 | 审批（交互 + 非交互 `-a`） | T6,T7 | blocked | 主 Agent | 待建（波次 3） | 审批闭环 |
| T9 | CLI 面与 `--init` | T2,T7,T8 | blocked | 主 Agent | 待建（波次 3） | `cli` crate |
| T12 | ★ agent 执行循环与 Run 状态机 | T4,T5,T6 | blocked | test-acceptor | 待建（波次 3） | `core/agent` |
| T10 | 最小交付契约（成功 + 失败） | T12 | blocked | 主 Agent | 待建（波次 3） | 交付输出 |
| T11 | 门禁落地（§4.11 规格） | 贯穿 | in_progress | 主 Agent | 波次 1 起建骨架 | `tests/` + 脚本 |
| T13 | 端到端验收（独立执行） | T1–T12 | blocked | test-acceptor | 待建（波次 4） | 验收报告 + README |

> **波次与子 Issue 创建策略**：**每波开工前才创建该波子 Issue**（R7：不允许孤儿）。Epic 关闭时序 = 全部子 Issue 终态后才可关。
>
> **状态枚举**（来自 `docs/agents/task-tracking.md §2`）：`todo` / `in_progress` / `blocked` / `review` / `done`。
> **创建时机**：波次开工时创建该波全部子 Issue；任务完成只解除下游依赖阻塞。

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
| ---- | ---- | ---------- | ---------- | ------ | ------ |
| AC-1 | TC-AC1-1~6 | 真机 | T2 | todo | |
| AC-2 | TC-AC2-1~5（含 conformance C-1~C-6） | 协议一致性 / 性能 | T1, T2, T11 | todo | |
| AC-3 | TC-AC3-1~4 | 集成 / 功能 / 单元 | T3, T4 | todo | |
| AC-4 | TC-AC4-1~5 | e2e / 功能 | T5 | todo | |
| AC-5 | TC-AC5-1~5 | 功能 / 安全 | T6, T8 | todo | |
| AC-6 | TC-AC6-1~2 | 真机 | T7 | todo | |
| AC-7 | TC-AC7-1~4 | 功能 / e2e / 真机 | T9 | todo | |
| AC-8 | TC-AC8-1~2 | 功能 | T10, T12 | todo | |
| AC-9 | TC-AC9-1~2 | 功能 | T11 | todo | |
| AC-10 | TC-AC10-1 | 冒烟 | T11, T13 | todo | |
| AC-11 | TC-AC11-1~3 | 功能 | T2, T7 | todo | |
| AC-12 | TC-AC12-1 | 功能 | T7 | todo | |
| §4.9 边界 | TC-F11-1~6 | 功能 | 多任务 | todo | |

**合计**：12 个 AC、45 条 TC（含 TC-F11×6）。

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-09-13 | S4 门禁落地 | 骨架未建（T0a） | 待执行 | - | 主 Agent |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| S2 issue-reviewer（第 1 轮） | glm-5.3 | 需修改：3 blocker / 14 major / 4 minor / 2 nit | [#issuecomment-5649798530](https://github.com/soxbot/soxbot-core/issues/3#issuecomment-5649798530) |
| S2 issue-reviewer（第 2 轮） | glm-5.3 | 需修改：0 blocker / 1 major / 5 minor / 3 nit（R1 已补） | [#issuecomment-5649823627](https://github.com/soxbot/soxbot-core/issues/3#issuecomment-5649823627) |
| S3 业主批准 | 业主 | ✅ **批准**（7 项 A + 2 项 B，含立案自查清单与覆盖率排除清单） | [#issuecomment-5649829575](https://github.com/soxbot/soxbot-core/issues/3#issuecomment-5649829575) |
| S6 验收测试 | test-acceptor | - | |
| S7 PR 评审 | pr-reviewer | - | |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| — | — | 无扣分事件 | 0 | 主 Agent |

## 8. 变更日志

| 时间 | 变更 | 原因 |
| ------ | ------ | ------ |
| 2026-09-13 | 立案（S1） | 业主选择方案 A：立案 M1a Epic 并拆子 Issue |
| 2026-09-13 | S2 第 1 轮评审 → 修订 v2 | 3 blocker / 14 major / 4 minor / 2 nit |
| 2026-09-13 | S2 第 2 轮复核 → 修订 v3 | 0 blocker / 1 major / 5 minor / 3 nit |
| 2026-09-13 | S3 业主批准；建立本任务文档（S4） | 进入 S4 门禁与任务拆分 |
| 2026-09-13 | 流程补充：`issue-guide §10 立案自查清单`（业主批准） | 同类 blocker 连续三次复发的固化措施 |
| 2026-09-13 | 子 Issue #4（T0a）S2 两轮通过（第 2 轮**干净**）→ 业主 S3 批准 | 波次 1 首项开工 |

## 9. 已确认的关键门槛（业主 S3 批准）

| 项 | 值 |
| ---- | ----- |
| SP1 口径 | M1a 以 Rust↔Rust 实测过阈值；跨语言 → M2 前 |
| 本地 provider | llama.cpp 0.3.0（已装）+ `~/models/Qwen3.6-35B-…Q5_K_M.gguf` |
| 云 provider | jingyuan（`$JINGYUAN_API_KEY`） |
| 非交互审批 | `-a/--approve` 进 M1a；`-p` 默认 `deny-bash` |
| 交付契约口径 | M1a = 3 项（结论 / 产物路径 / 未完成与风险） |
| 覆盖率 | 行 ≥95% / 分支 ≥90%，**不豁免** |
| 覆盖率排除清单（**已锁定**） | protobuf 生成绑定 / derive 产物 / 平台样板；**新增需重新申请** |
| 立案自查清单 | 强制（`issue-guide §10`） |
