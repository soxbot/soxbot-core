# ADR-004：工作模型（Run→Node→Artifact→Approval），Studio 为投影

- 状态：`accepted`
- 日期：2026-09-12
- 关联：adr-002、adr-006、adr-010

## 背景

产品面向多类用户与场景，GUI 侧计划多个视图：Office Desk View、Director Studio、Sound/Music Master Studio、Drawer Studio。这些视图如果各自实现编排，会产生 N 套互不兼容的编排逻辑（失败重试、暂停恢复、跨设备续作的处理必然不一致），且移动端 attach 时**无从下手**，因为状态分散在各 GUI 内。

## 决策

> **决策**：core 只维护一套可观测任务模型，所有视图都是它的投影（projection）。

```rust
Run        // 一次任务：目标、状态、预算、发起人
 └─ Node   // 工作图节点：step / subagent / tool / 审批 / 等待
     └─ Artifact  // 产物：图片/视频/音频/文档/代码；内容寻址 + 预览元数据
Approval   // 审批闸门
```

示例（30 秒短片）：

```text
Run #a17  (目标: 生成30秒短片  状态: running  预算: 12k tokens)
 ├─ Node 1  script     [done]     → Artifact: script.md
 ├─ Node 2  storyboard [done]     → Artifact: sb/01.png … sb/06.png
 ├─ Node 3  clip-01    [done]     → Artifact: clip01.mp4 (5.2s)
 ├─ Node 4  clip-02    [running]  ← 进度 63%
 ├─ Node 5  music      [pending]  依赖 Node 1
 ├─ Node 6  compose    [pending]  依赖 3,4,5
 └─ Approval #1        [waiting]  「上传前需人工确认」
```

投影示例：

| 视图 | 同一份状态的渲染方式 |
| ------ | ---------------------- |
| Director Studio | 分镜卡片 + 时间线 + 进度条 + 审批对话框 |
| Office Desk | 节点表 + 文档产物 + 多 agent 分工视图 |
| Sound Master | 音轨节点 + 音频产物 + 试听/对比 |
| Drawer Studio | 画布 + 迭代版本树 + 参数面板 |
| 手机端 | 列表 + 进度 + 继续/中止操作 |
| TUI | 文本树 + spinner |

## 理由

- 一份编排逻辑，所有视图共享：重试/暂停/恢复/审批语义天然一致。
- 跨设备 attach 成立的前提是**状态归属 core**（adr-010）。
- 视图迭代与编排解耦：Studio 只改渲染，不动编排。
- 产物是主角（视频/音频/图片/文档），故 Artifact 必须是一等公民而非附属字段。

## 后果

### 正面

- 新增视图的成本 = 渲染层成本，不涉及编排重复实现。
- 任务可观测（进度、失败原因、依赖关系）与可恢复（持久化节点状态）。
- 审批闸门成为通用能力（对标业界产品的一致需求）。

### 负面

- 需要设计并持久化任务图（含幂等恢复、部分失败、依赖重算）。
- 节点粒度需要权衡：过粗则不可观测，过细则管理开销大。
- 产物存储与生命周期管理成为必需子系统（adr-011）。

## 替代方案

| 方案 | 未采纳原因 |
| ------ | ------------ |
| 每个 Studio 各自维护编排 | N 套逻辑、语义漂移、无法跨设备 attach |
| 仅"对话流"模型（无任务图） | 无法表达并行、依赖、审批、进度与产物关系；Studio 视图无法实现 |
| 纯 DAG 工作流引擎（无对话） | 无法表达 agent 的交互式与半结构化执行 |

## 待验证

- 任务图持久化 schema 与恢复语义（幂等边界）。
- 节点粒度标准（以"可独立观测与重试"为准）。
- 与审批闸门、预算挂载点的交互设计。
