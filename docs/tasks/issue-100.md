# Issue #100 — M1b 批次 B（Run 图多节点编排 + Artifact 库 + 会话恢复 journal 重放）

- 类型：feature
- 状态：**done**（PR #103 合并 caebc0c · S6 A− 91/100 · S7 PASS）
- 分支：`feat/100-run-graph`
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/100
- 设计文档：见 Issue 正文（§4，含 §4.5 传播矩阵）+ ADR-012 v6（M1b 行，D-4 措辞已同步）+ cli-surface + core-usage L138
- 版本：随 Epic #98 收口统一抬（M1a 惯例）
- 评级：-
- 评分：100/100

## 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 产出 |
| ---- | ---- | ---- | ---- | ------ | ---- |
| T1 | protocol orchestration 定形：mode 保持 string + 值域 sequential + 未知 fail-closed + conformance 更新（AC-2） | - | done | 主 | proto 三件套 + parse_orchestration_mode + TC-B2-1（4 测）+ 路由补臂 |
| T2 | Run 图结构 + 非法图校验（环/悬空 edge/重复 id/自引用/树互证，fail-closed）（AC-8） | T1 | done | 主 | runtime/src/graph.rs（树×DAG 双结构解耦）+ TC-B8-1 六测 + server.rs 路由补臂 |
| T3 | runtime 拓扑驱动：入度调度（sequential 单飞行）+ 失败/取消传播矩阵 + 审批继承（AC-1/AC-7） | T2 | done | 主 | run_graph_with_selected + NodeAccounting 台账 + RunEvent 节点变体 + Node.goal=5 + TC-B1-1/2 + TC-B7-1/2 |
| T4 | Artifact 库：原位文件 + 库内索引（哈希/版本/missing）+ artifact:// 段值白名单（AC-3/AC-4） | T2 | done | 主 | session/artifact.rs（FNV-1a 64 指纹·登记/解析/审计/清理/持久化）+ TC-B3-1/2 + TC-B4-1（驱动接线随 T5/T7） |
| T5 | journal 重放器 + resume：状态恢复一致 + 显式续跑闸门 + 未知事件 fail-closed + M1a 兼容（AC-5/AC-6） | T3 | done | 主 | session/resume.rs（fail-closed 白名单）+ run_graph_resume_with_selected（指纹不动点·裁决即回填）+ TC-B5-1/2 + TC-B6-1 |
| T6 | TUI 节点计数呈现（{done}/{total} render 纯逻辑）（§4.6） | T3 | done | 主 | TuiEvent::NodeProgress + TuiState.node_progress + render 计数段 + bridge 翻译 + RunEvent 事件携带 done/total + TC-B10-1 |
| T7 | 门禁收口：gate all（coverage ≥95%）+ conformance + 负向套件（AC-9） | T1–T6 | done | 主 | gate all 10/0/0 · coverage 95.62%；节点事件 journal 生产接线登记为 daemon 侧（M1c/M4 面），重放器消费就绪 |

> AC/设计/测试计划以 Issue 正文为真源（S4 定稿版）；四裁定 D-1..D-4 与 F-1…F-16 清零见 Issue S4 评论（2026-09-24）。
