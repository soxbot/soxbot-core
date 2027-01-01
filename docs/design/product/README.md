# 产品设计（product/）

本目录定义**产品是什么、怎么用**——即"以终为始"里的"终"。技术架构见 [`../decisions/`](../decisions/README.md)。

## 设计原则

1. **先定用法，再定实现**。功能清单、启动方式、`/command` 是产品的外部契约；技术方案从它反推。
2. **Studio 是视图，不是 agent**；**Role 是 agent 的上下文/提示配置**。两者正交，见下。
3. **生成靠 Agent，编辑靠 Studio**。Agent 产出资产（Artifact），Studio 把资产编辑能力整合进一个视图。
4. **CLI/TUI 优先**：第一期先让 CLI/TUI 达到 pi agent 规模；GUI 与 Studio 在其后。
5. **配置即数据**：角色、技能、provider/模型都是可编辑的数据文件，不改代码即可扩展。
6. **Surface 归属铁律**：**CLI/TUI 与 pi agent 同级**（只做简单功能：对话 + 工具 + 配置 + 一次性执行）；**可视化、编辑、批量编排、资产管理一律归 GUI/Studio**。
   判定问句：**"这项能力 pi agent 有没有？没有且不是 daemon 架构强制的，就不许进 CLI/TUI。"**
   注意：**"概念存在于 core" 与 "表面不暴露" 不矛盾**（`Run`/`Artifact` 在 core 必须有，但可视化与管理归 GUI）。

## 关键边界澄清（业主 2026-09-12 确认）

| 概念 | 定义 | 不是什么 |
|------|------|----------|
| **Studio** | 按某类职业工作习惯组织的**视图**：`Director Studio` = 视频生成 + 后期剪辑；`Office Desk` = 文档办公；`Sound Master` = 音乐编排；`Drawer` = 绘画/图片编辑。底层调用 **Agent 生成资产**，Studio 负责**把资产编辑能力整合进一个视图** | **不是 agent**；**没有独立后端**；不自己生成内容 |
| **Role** | Agent 的一个角色 = **上下文 / instruction / prompt 的差异**（外加工具白名单、skill 集合、预算策略） | 不是视图；不是能力开关；不是独立进程 |

因此：**同一份 Run 状态**，换 Studio 就是换投影（导演看时间线与分镜，办公看文档与表格）；换 Role 就是换"谁在执行"（同一个 Studio 里可以让"剪辑师"或"导演"角色来干活）。

## 文档清单

| 文档 | 内容 |
| ------ | ------ |
| [glossary.md](glossary.md) | **术语表**（英文主键 + 中文显示名 + 关键区分） |
| [cli-surface.md](cli-surface.md) | **功能清单 + CLI 启动方式/参数 + TUI `/command` + 配置布局 + roadmap 映射** |
| [tui-alignment-pi-codex.md](tui-alignment-pi-codex.md) | **TUI 对齐总账**：pi 1.3.0 / codex-cli 0.146 ↔ soxbot 逐项判定（对齐/有意偏离/缺口）+ 优先级 backlog + 本域验收口径 |
| [multi-agent.md](multi-agent.md) | **多 Agent 协作**（Agent Team / Swarm / Supervisor / Debate）——设计定稿，实现后置 M4 |
| [personas.md](personas.md) | **用户与场景**：7 个画像 × 入口映射、成功标准、**弃用触发点**、跨画像 5 条产品底线 |
| [core-usage.md](core-usage.md) | **端到端主流程**：交付契约（成功/失败）、8 阶段流程、TUI 状态机、产物落盘、场景走查 |
| [surfaces.md](surfaces.md) | **入口与视图职责**：6 个入口的职责卡（含"不做什么"）、投影矩阵、**编辑回写模型** |
| [roles.md](roles.md) | **角色与技能矩阵**：角色数据模型、14 个内置角色的能力矩阵、技能目录、扩展路径 |
| [vs-pi-agent.md](vs-pi-agent.md) | **与 pi agent 的差距对照**（研究快照）：双方能力面、真差距/反超/内部落差、优先级建议、扩展机制选型待裁 |
| [roadmap.md](roadmap.md) | **产品 Roadmap**（active）：对齐 pi agent 标的的差距收口计划（Wave 0–3）；只定路线与优先级 |
| `studios/*.md`（待建） | 逐 Studio 细化（office-desk / director / sound-master / drawer） |

## 设计顺序

```text
① 术语表 ✅ → ② 功能/CLI/TUI 契约 ✅ → ③ 端到端主流程 ✅ → ④ 用户与场景 ✅ → ⑤ 入口与视图职责 ✅
→ ⑥ 角色与技能矩阵 ✅ → ⑦ 逐 Studio 细化 → ⑧ 跨设备/协作/审批/预算的用户可见形态

> **M1 的设计阻塞项已清零**（①②③④⑤⑥ 均完成）。⑦⑧ 不阻塞 M1（Studio 属 M3+，跨设备属 M7），
> 可在进入 M3 之前补齐。

> 顺序微调说明：原计划"先 personas 再主流程"，实际执行时**先做了主流程**——因为主流程会把 `Run`/`Artifact`/`Approval` 变成用户可见的东西，personas 可从中自然导出。
```
