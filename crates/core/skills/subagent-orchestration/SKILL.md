---
name: subagent-orchestration
description: 子代理编排与多 Agent 协作：subagent 委派、intercom 跨会话通信、蜂群协作的编排原则与能力边界。当任务适合拆给子代理并行推进，或需要跨会话协调时触发。
---

# 子代理编排与多 Agent 协作（subagent / intercom / 蜂群）

> **用途**：subagent 委派、intercom 跨会话通信、蜂群多 agent 协作的提示面。
> **状态**：能力基建排 v0.6（ADR-033）；本技能先放提示面占位，能力落地后引导主 agent 使用。

## 核心概念

### 子代理（Subagent）
- **独立 Run**：子 agent 有独立 session / 独立 context window / 可选独立 model。
- **上下文隔离**：子 agent 不继承主会话历史（除非显式 fork）。
- **结果汇合**：子 Run 结束后摘要注入主会话。

### 蜂群（Swarm）
- **council**：多个 advisor 并行评审同一决策，supervisor 汇总。
- **rolling fanout**：一组子 agent 轮流执行长任务。
- **mission**：多 agent 共享目标 / 预算 / 进度。

### Intercom（跨会话通信）
- 本机多 soxbot 进程间消息传递。
- 原语：`send(to, msg)` / `ask(to, msg)` / `handover(to, task)`。

## 使用时机

- **子代理**：子任务独立性强、上下文不重叠（如「评审这个文件」「跑这组测试」）。
- **蜂群**：需要多视角（council 评审）/ 长任务分片（rolling fanout）。
- **Intercom**：跨工作区协作 / planner-worker 模式。

## 编排原则

1. **bounded handoff**：子任务有明确边界（goal + 验收标准），不无限委派。
2. **深度与预算限制**：子 agent 可再派子，但有深度上限 + 工具调用预算。
3. **写操作隔离**：并发子 agent 不共享 cwd（worktree 隔离或受控共享）。
4. **安全治理**：子 agent 工具集受限（不可任意提权）；并发上限防 fork 炸弹。

## 当前状态（v0.5）

soxbot 现状：单 agent + advisor 单轮顾问。多 agent 基建未落地（ADR-033 proposed，排 v0.6）。
本技能作为提示面占位，在能力落地后引导主 agent：
- 遇到可委派的独立子任务时，建议使用 subagent。
- 需要多视角时，建议 council 模式。
- 跨工作区协作时，建议 intercom。

## 参考

- ADR-033：子代理编排与多 Agent 协作（方案先行，排 v0.6）。
- pi-subagents skill：对标参考（bounded handoff / council / fanout）。
