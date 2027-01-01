# 设计文档（design/）

存放系统与模块级设计文档。**架构决策记录（ADR）已建立**；`overview.md` / `architecture.md` 待技术栈与关键假设验证后填充。

## 计划结构

| 路径 | 内容 |
| ------ | ------ |
| `overview.md` | 系统总览：目标、边界、上下文图（C4-L1）、外部依赖 |
| `architecture.md` | 架构分层与组件图、部署拓扑、技术选型与理由 |
| `modules/<module>.md` | 模块设计：职责、接口、数据流、状态机、错误处理（已有：[modules/tui-layout.md](modules/tui-layout.md)、[modules/decision-routing.md](modules/decision-routing.md)） |
| `interfaces/` | 对外接口契约（API/SDK/消息协议） |
| `diagrams/issue-{ID}/` | 复杂图表的自包含 HTML（Issue 中链接引用） |
| [`decisions/`](decisions/README.md) | **架构决策记录（ADR）**：背景、选项、决策、后果、替代方案、待验证事项 |
| [`product/`](product/README.md) | **产品设计**：术语表、功能清单与 CLI/TUI 外部契约、用户与场景、各 Studio 细化 |
| [`e2e-walkthrough.md`](e2e-walkthrough.md) | **端到端真机走查手册**（T13 / #85）：真云凭证 + 真机终端的验收执行点 |
| [`eval-harness-design.md`](eval-harness-design.md) | **S 层评估 harness 设计定稿**（#204 · M5） |
| [`brand/`](brand/brand-spec.md) | **品牌规范**（sox.bot 标记 / 色彩 / 字标 / 与 FastSox 的家族边界 / 拒做清单）。几何唯一真相源 `scripts/gen-brand-assets.mjs`，位图由 `scripts/gen-brand-png.mjs` 派生 |

## 与 Issue 的关系

- Issue 中的设计是**变更提案**；被接受后沉淀到本目录成为**长期设计**。
- 本目录与 Issue 冲突时：以最新批准的 Issue 为准，并立即修正本目录（不允许长期不一致）。
- 每个设计文档必须包含：范围、依赖、失败模式、可观测性、回滚方案。

## 图表约定

- 首选 Mermaid（GitHub 原生渲染）。
- 超过 Mermaid 表达能力或需要交互的复杂图 → 自包含 HTML（内联 SVG 或 Mermaid.js），放 `diagrams/issue-{ID}/`。
- HTML 必须**离线可打开**（不依赖 CDN 时才允许引用外部资源，并在文档中标注）。
