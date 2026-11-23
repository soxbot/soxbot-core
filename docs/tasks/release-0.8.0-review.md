# 0.8.0 发布门 — MANUAL 独立评审报告

- 日期：2026-11-23
- 评审对象：`v0.7.0..HEAD`（38 commits，55 files / +5639 −96）
- 评审方式：业主代行（同 #191/#192/#193/#194 先例；本会话无子代理工具）+ 机械面复核
- 结论：**通过**（无 B/M 级 finding）

## 1. 机械面复核

| 面 | 结果 |
| --- | --- |
| `unsafe` / `TODO` / `FIXME` 新增 | 0 处 |
| `eprintln!` 新增（7 处） | 全部在 CLI attach/spawn 客户端（print 模式非 TUI 屏内）——stderr 通道正确（进度/fail-loud 走 stderr、delta 走 stdout flush），与输入框污染教训（#194 批修复）口径一致，无 TUI 污染面 |
| 版本号 | workspace 仍 0.7.0（本批未动，符合「发布门递增」——抬升在发布动作内执行） |
| 架构偏离 | 无（codemode/T12/CLI-8 均按各自 ADR-045~048 落地） |

## 2. 逐批覆盖（对 Release Note §2 批次表）

- **m 级备忘收口**（`8f7ba81`/`349541d`）：bash_assess token 级判定 + journal 版本校验前移——各自回归钉板在库。
- **#191 spike**：spike crate 在 `spikes/`（不入 workspace，门禁豁免已声明）；ADR-045 accepted。
- **#192 codemode P1**：15 单测 + 3 集成 + T2 审批三臂 + T4 资源防线；CVE 审计通过（QuickJS-ng 0.16.2 在 13 条 CVE 影响面外）。
- **#193 T12**：ADR-046（SessionMetaPage=150）/ ADR-047（EventsResumed=151）；审批闭环 fail-closed；T4 钉板四臂 + T5 防重投。
- **#194 CLI-8**：ADR-048（daemon serve 生产装配）；spawn Drop 守卫非 detach；e2e 钉板全链。
- **过程留痕**：本会话多次「声明 ≠ 实态」失实事件已入 fastlane 与 Release Note §5（不掩盖）。

## 3. 已知残留（不阻塞）

- `t8_socket_peer_gone_write_epipe` flaky（#108 波 16 存量，重跑 3 次均绿）。
- 分支覆盖阈值口径待业主裁定（Issue #4 风险记录，非 nightly 已知边界）。

## 4. 发布建议

可发布。后续动作：版本抬升 0.7.0 → 0.8.0（Cargo.toml 单点 + Cargo.lock 同步）→ tag `v0.8.0` → 推送 → 合并后分支清理。
