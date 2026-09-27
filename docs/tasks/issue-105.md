# Issue #105 — epic(m1c): M1c 可扩展自用——技能管理面 · MCP · 角色 · 子命令族 · 机器面

- 状态：**批 A #106 已收官**（2026-09-25：PR #109 → main `1d313cf`，验收 A− 90/100；R6 coverage 扩围申请持续待业主）→ **下一批 B #107（S4 定稿待启动）**；批 C #108 排后；Epic 收口发布门抬 0.3.0
- Epic：https://github.com/soxbot/soxbot-core/issues/105
- 设计文档：ADR-012 M1c 行 · cli-surface §5/§6/§7 M1c 标记项 · core-usage
- 版本目标：**0.3.0**（Epic 收口发布门统一抬）

## 台账

| T | 内容 | 依赖 | 状态 | 角色 | 证据 |
| --- | ------ | ------ | ------ | ------ | ------ |
| S1 | 立案：Epic #105 + 本台账（范围/AC/设计/待确认项） | - | done | 主 | 本文件 + #105 |
| S2 | 标准同步检查 | S1 | done | 主 | check-standard-drift.sh OK（15 文件一致，rc=0） |
| S3 | 业主三提案照准 + 批次子 Issue 立案 | S2 | done | 业主+主 | Epic #105 S3 留痕评论 · #106/#107/#108 |
| 批 A | 会话与角色面——**#106** ✅（T0–T7 全链：T0 journal 生产接线 · T1 解析面 12→23 · T2 会话族 cell+store · T3 树导入导出 · T5 /runs /cancel 单飞 · T6 /role 全链+校验前移 fail-fast · T7 门禁 gate all **9/1**——coverage 94.68%<95% 结构性缺口（测试代码入分母·cfg(test) 不可文件级排除），**R6 扩围申请持续待业主裁决**；S6 验收 **A− 90/100**（issue-106-acceptance.md·代行同口径）；计数修正 490→488 去双 #[test]） | done | S8 | PR #109 | 合并 `1d313cf` · #106 已闭 · 分支已删 |
| 批 B | 子命令族与技能包管理——**#107**（S4 定稿：config get/set/list/path/edit 全复用 from_json_with_warnings+json_schema 零第二解析 · install 三源 path/git/npm shell-out 直 exec 零新 crate+包代码零执行+registry trace · update 三面（models 诚实回显/self 零执行边界）· doctor 同源自检+导出 redact · --init --force(.bak)/--from-pi(映射不搬密钥) · --skill/--no-skills+/skills #25 · /login //logout 走 CredentialStore（F4 值域+ENV>keychain 终局）；TC-D2-1~8 · 底座五项实盘核查全锤实） | S4–T7 | done | **A− 90** | T7 gate all **9/1**（coverage 93.96%<95% 结构缺口延续登记·R6 待裁）·提交 T1 `034efa5`/T2 `75a1ece`/T3 `28393c8`/T4 `74696dc`/T5 `8b71478`/T6 `9805b75`/S6 `35cdec4` · **PR #110 合并** · 验收档 issue-107-acceptance.md |
| 批 C | MCP（client·stdio·tools 桥接·零新依赖）+ --mode json\|rpc（envelope 同源）+ F7 p99 bench + 流式 usage——**#108** | S4 | done | - | S4 定稿 #108 评论（底座五项实盘核查·语义矩阵·TC-D3-1~8·AC 五条）|

## 移交项对照（来自 Epic #98 收口）

| 项 | 归属 |
| --- | --- |
| F7 p99 基线对照 bench | 批 C |
| 流式 usage 解析（计费/预算面） | 批 C |
| SP5 命中率 0% 复测 | 观察项（provider 支持缓存后），不设任务 |
| events.resume 协议面 | 维持 UNSUPPORTED 至 M7（D-4） |
| #2 media-render spike | 维持原状（业主裁定） |
