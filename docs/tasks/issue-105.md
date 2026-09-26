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
| 批 A | 会话与角色面——**#106**（S4 定稿 + S5 全链 T0–T6✓：T0 journal 生产接线 · T1 解析面 12→23 · T2 会话族 cell+store · T3 树导入导出 · T5 /runs /cancel · T6 /role 全链+校验前移 fail-fast · **T7 门禁**：gate all 9/1——coverage 94.68%<95% 系**结构性缺口**（测试代码计入分母；cfg(test) 无法文件级排除＝清单②同款局限），**R6 排除清单扩围申请待业主裁决**；计数修正：490→488 去双 #[test] 重复运行） | S3 | S5-T7（待业主 R6 裁决） | - | #106 S5/S7 评论 · gate all 9/1（coverage 红单项详见 #106 T7 评论） |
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
