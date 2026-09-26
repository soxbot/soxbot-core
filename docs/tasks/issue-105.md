# Issue #105 — epic(m1c): M1c 可扩展自用——技能管理面 · MCP · 角色 · 子命令族 · 机器面

- 状态：**S3 过审完成**（业主 2026-09-24 三提案照准：批次 A/B/C + MCP=client·stdio·tools 桥接 + rpc 复用 envelope 41/42；批 A #106 / 批 B #107 / 批 C #108 已立案 → 各批 S4 设计定稿待启动）
- Epic：https://github.com/soxbot/soxbot-core/issues/105
- 设计文档：ADR-012 M1c 行 · cli-surface §5/§6/§7 M1c 标记项 · core-usage
- 版本目标：**0.3.0**（Epic 收口发布门统一抬）

## 台账

| T | 内容 | 依赖 | 状态 | 角色 | 证据 |
| --- | ------ | ------ | ------ | ------ | ------ |
| S1 | 立案：Epic #105 + 本台账（范围/AC/设计/待确认项） | - | done | 主 | 本文件 + #105 |
| S2 | 标准同步检查 | S1 | done | 主 | check-standard-drift.sh OK（15 文件一致，rc=0） |
| S3 | 业主三提案照准 + 批次子 Issue 立案 | S2 | done | 业主+主 | Epic #105 S3 留痕评论 · #106/#107/#108 |
| 批 A | 会话与角色面——**#106**（S4 定稿 + S5 进行中：T1 解析面✓ + **S4 前提修正**：生产 journal 未接线实锤 ⇒ 补 T0✓（run_once 包裹持久化 + session_id 回填，runtime 106/0）· T2 fork/clone/name 接线进行中） | S3 | S5-T2 | - | #106 S4/S5 评论 · bac4fef |
| 批 B | 子命令族与技能包管理——**#107** | S3 | todo | - | - |
| 批 C | MCP + 机器面 + 移交收口——**#108** | S3 | todo | - | - |

## 移交项对照（来自 Epic #98 收口）

| 项 | 归属 |
| --- | --- |
| F7 p99 基线对照 bench | 批 C |
| 流式 usage 解析（计费/预算面） | 批 C |
| SP5 命中率 0% 复测 | 观察项（provider 支持缓存后），不设任务 |
| events.resume 协议面 | 维持 UNSUPPORTED 至 M7（D-4） |
| #2 media-render spike | 维持原状（业主裁定） |
