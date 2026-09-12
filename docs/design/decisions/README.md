# 架构决策记录（ADR）

本目录记录**不可逆或高代价**的架构决策。每条 ADR 包含：背景、决策、理由、后果（正面/负面）、替代方案、待验证事项。

## 状态约定

| 状态 | 含义 |
| ------ | ------ |
| `accepted` | 业主已批准，可据此实现 |
| `proposed` | 已给出建议与理由，**待业主拍板**或待 spike 结论 |
| `superseded by adr-XXX` | 被后续 ADR 取代（不删除历史） |
| `rejected` | 曾评估但未采纳（保留理由，避免重复讨论） |

## 索引

| ADR | 标题 | 状态 |
| ----- | ------ | ------ |
| [adr-001](adr-001-rust-as-core-language.md) | 核心实现语言选择 Rust（放弃 C++） | accepted |
| [adr-002](adr-002-process-topology.md) | 进程拓扑：core 作为 library + daemon，单机单 runtime | accepted |
| [adr-003](adr-003-agent-abstraction-composition.md) | Agent 抽象：正交能力组合，放弃继承链 | accepted |
| [adr-004](adr-004-work-model-and-studio-projection.md) | 工作模型：Run→Node→Artifact→Approval，Studio 为投影 | accepted |
| [adr-005](adr-005-shell-contract-protocol.md) | Shell 契约：语言中立 IDL + 版本协商 + IPC | accepted |
| [adr-006](adr-006-client-layering-reuse.md) | 客户端分层复用 L1–L4（引擎/预览/UI/外壳） | accepted |
| [adr-007](adr-007-shared-ui-framework.md) | 共享 UI 框架选型：Compose MP vs Flutter | **proposed** |
| [adr-008](adr-008-media-engine.md) | 媒体引擎自建（ffmpeg + OS 硬编解码 + wgpu）与许可策略 | accepted |
| [adr-009](adr-009-office-document-preview.md) | 办公文档：生成 OOXML，预览走"转换后查看" | accepted |
| [adr-010](adr-010-mobile-attach-session-ownership.md) | 移动端为 attach 客户端；会话归属单一 runtime | accepted |
| [adr-011](adr-011-storage-offline-and-budget.md) | 存储、离线算力与预算策略 | accepted |
| [adr-012](adr-012-phasing-and-verification-gates.md) | 分期与验证门禁（spike 清单 + 里程碑） | accepted |

## 待决事项

- **ADR-007**（UI 框架）依赖 SP6（打包/冷启动）与 SP7（CJK IME/文本渲染）两项 spike 的结论。

## 关联文档

- 设计总览：[../README.md](../README.md)
- 标准工作流：[../../agents/workflow.md](../../agents/workflow.md)
- 测试门禁：[../../agents/testing-gates.md](../../agents/testing-gates.md)
