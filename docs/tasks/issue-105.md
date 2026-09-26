# Issue #105 — epic(m1c): M1c 可扩展自用——技能管理面 · MCP · 角色 · 子命令族 · 机器面

- 状态：**S1 立案完成**（Epic #105 已建 · 提案稿含三处**待业主确认**：§2 批次划分 / §4.2 MCP 范围 / §4.3 rpc 协议复用）
- Epic：https://github.com/soxbot/soxbot-core/issues/105
- 设计文档：ADR-012 M1c 行 · cli-surface §5/§6/§7 M1c 标记项 · core-usage
- 版本目标：**0.3.0**（Epic 收口发布门统一抬）

## 台账

| T | 内容 | 依赖 | 状态 | 角色 | 证据 |
| --- | ------ | ------ | ------ | ------ | ------ |
| S1 | 立案：Epic #105 + 本台账（范围/AC/设计/待确认项） | - | done | 主 | 本文件 + #105 |
| S2 | 标准同步检查（无标准源改动则零动作） | S1 | todo | 主 | - |
| S3 | 业主确认三提案项（批次划分/MCP 范围/rpc 协议）→ 批次子 Issue 立案 | S2 | todo | 业主 | - |
| 批 A | 会话与角色面（斜杠族 + /runs /cancel + --role） | S3 | todo | - | - |
| 批 B | 子命令族与技能包管理（config/install/update/doctor/--init 扩展 + /login /logout） | S3 | todo | - | - |
| 批 C | MCP + 机器面（--mcp/--mode）+ M1b 移交收口（F7 bench/流式 usage） | S3 | todo | - | - |

## 移交项对照（来自 Epic #98 收口）

| 项 | 归属 |
| --- | --- |
| F7 p99 基线对照 bench | 批 C |
| 流式 usage 解析（计费/预算面） | 批 C |
| SP5 命中率 0% 复测 | 观察项（provider 支持缓存后），不设任务 |
| events.resume 协议面 | 维持 UNSUPPORTED 至 M7（D-4） |
| #2 media-render spike | 维持原状（业主裁定） |
