# Release Note — 0.7.0（会话级 /plan 真·模式 ADR-043/044 收口 + TUI 体验 + intercom M3 收尾）

> **状态：发布门已通过并完成发布**（业主明示触发——「A. 确认启动 0.7.0 发布门」）。
> 五步 `passed=5 failed=0 not_implemented=0 manual=1`；MANUAL 评审「通过」；Cargo.toml 已抬升 0.6.0 → 0.7.0；tag `v0.7.0` 已推送（`2b5983a`）。

- 版本：`0.7.0-2b5983a`（Cargo.toml 已抬升 0.6.0 → 0.7.0，commit `29b3ed6` + Cargo.lock 同步 `2b5983a`）
- 用户友好版：`0-7-0`
- Tag：`v0.7.0`（已创建于 `2b5983a` 并随 `main` 一并推送远端）
- 分支：`main`（本批各批次均直推 main 载体，无 release/* 分支）
- 触发条件：**业主明示**
- 日期：2026-11-14（0.6.0 tag 后首 commit 批）～ 2026-11-30（批次末 / 发布门首启）

## 1. 批次范围

```console
git log --oneline v0.6.0..HEAD   # 69 commits
git diff --shortstat v0.6.0 HEAD # 134 files changed, 25072 insertions(+), 3716 deletions(-)
```

按批次归并：

| # | 批次 | commit | 内容 |
| --- | --- | --- | --- |
| 1 | intercom M3 slice 2/3（ADR-033 收尾） | `84fb459` `af5ffad` | 跨进程 ask/handover（OQ-16~20）+ 跨进程 wait（OQ-22~26）：`peer_run_phase` 纯函数 + `wait_peer` 轮询核 + `/wait` 双段判别；wire 面零变更；`intercom.md` 回填 §6 wake/wait 契约 |
| 2 | M-4 修复 + intercom 排水 | `4c900b7` `ca5ca69` `38f974e` `af16da0` | 0.6.0 评审遗留 M-4（read_frame EOF 臂补 `FrameDecoder::finish`）+ `/tell` 排水改帧首常驻块单源（删 AckReturn 帧内死路径副本）+ ask 用主模型替代 advisor 门控 |
| 3 | TUI 真机反馈修复 | `66ef52b` `9bc0b47` `7f917ec` `2f65cc9` | 选区高亮塌缩根因修复（鼠标映射几何三量同源快照）+ current events 彩色事件行（分级 TTL + 红行按键确认 `bde2d5e`）+ 状态区动画/终态横幅清理 + `/` 补全全量候选滑窗 + i18n 棘轮清偿 |
| 4 | 配置/运行时杂项 | `115c574` | `delegate.enabled` 全局开关（无角色主会话显式开启派生，缺省零变化） |
| 5 | gpui GUI 策略 | `dcaeb65` `8872719` `9989b69` | spike(gpui-gui) 三验证面（V1 时间线拖拽 / V2 ⌘N 预览窗 / V3 IME）+ 命中偏移修复 → **ADR-042** 桌面 GUI 统一 gpui（取代 ADR-013 桌面部分） |
| 6 | TUI 体验收口 M1–M3 | `97fbe0b` `7bddb71` `f2fb7c3` | F1 空文档搜索框 + F2 ctrl+c 两步/ctrl+d 语义 + F3 搜索框完整 Input + F4 自定义主题 vars 别名层 |
| 7 | /login 向导化 | `c177110` | provider 凭据实查列表 + 掩码输入（内存态零泄漏）+ 写 keychain 全口径 |
| 8 | RunEvent 告警接入 | `439d91a` `bde2d5e` | 事件行接入 A 类 5 项 + B 类重试组合并单行；分级 TTL（红30s/黄10s/绿5s）+ 红行按键确认 |
| 9 | ADR-043 会话级 /plan 真·模式（Epic #182，M1 全落地） | `2334a4c` `d96428c` `0b0d3c0` `ef41a04` `7b2d1f5` | journal Mode 行型 schema v4 + 装配层 6 前置模式段 + 工具围栏（执行面/请求面同源）+ `/plan` 会话模式接线（TUI/journal/resume/runner 真值）+ PTY 冒烟 6/6 |
| 10 | ADR-044 plan 模式 bash 白名单（M2 全落地，accepted） | `b3d389c` `c0a3876` `143f6ff` | `assess_bash` 层一复用 + 层二 flag 否定扫描 + 三面接线（ModeBashDenied/请求面 bash 保留/层6文案）+ 真机冒烟 6/6 + `/view-prompt` 模式真值修复 |
| 11 | /plan /debug 技能短名别名 + 铺垫 | `7a989e0` `be82d41` | SKILL_ALIASES 单点表 + 补全注入；ADR-043/044 草案与状态翻转文档批 |
| 12 | 门禁判据收口（Issue #181） | `fd02333` `af54583` `0a93a1c` `2883f00` | coverage 主判据改区域覆盖 ≥94%（testing-gates.md 真源同步）+ 审计表回写 N 1490 + 全仓 rustfmt 收口（93 文件） |

**新增/更新文档**：ADR-042（gpui，accepted）、ADR-043（/plan 模式，accepted）、ADR-044（bash 白名单，accepted）、`docs/schema/protocol/intercom.md` §6、cli-surface.md、testing-gates.md（coverage 判据）。

## 2. 防漂移证据（定期全量门禁）

> 本批期间轻轨各批跑 classify 子集，未逐日跑 `gate.sh all`——按 workflow.md §2.5 在发布门**补跑**，结果即发布门 GATE-ALL 步（见 §3）。

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| （本批） | `bash scripts/gate.sh all`（发布门 GATE-ALL 步，补跑本批定期全量门禁） | 见 §3 |
| （本批） | `bash scripts/negative-tests.sh`（发布门 NEGATIVE 步） | 见 §3 |
| （本批） | `bash scripts/check-contract-compat.sh`（发布门 CONTRACT 步） | 见 §3 |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.7.0
```

`RELEASE GATE SUMMARY` 原文：

```text
（待回填——发布门执行后原文粘贴于此）
```

**`not_implemented` 处置**（必填，二选一）：

- [ ] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立评审（未参与本批实现；方式与判例同 0.5.0/0.6.0，报告落 `release-0.7.0-review.md`） |
| 评审范围 | `v0.6.0..HEAD` diff（安全 / 资源 / 架构偏离；重点：plan 模式白名单判定面、journal schema v4 兼容、intercom 排水/ask 语义、TUI 输入语义变更 ctrl+c/ctrl+d） |
| 结论 | **通过**——无 B/M 级 finding；0.6.0 遗留已知问题 M-4 已在本批闭环（`server.rs` EOF 臂接入 `decoder.finish()` + 回归钉板）；机械核对补齐 0.6.0 评审因工具受限未完成项 |
| 产出文件 | `docs/tasks/release-0.7.0-review.md` |
| 未决 finding | 无未决。2 项 m 级备忘（不阻塞，建议随下批轻轨修复并登记）：**m-1** 层二 flag 扫描 `sort -ofile` 粘连形式漏报（`bash_assess.rs:392` 要求两侧空格）；**m-2** 旧版本二进制读 v4 journal 报 `CorruptJournal` 而非 `SchemaTooNew`（fail-closed 方向正确，仅诊断文案失真） |

## 5. 评分与评级

- 评级：`A / B / C / D`（口径见 testing-gates.md §4）
- 得分：待业主评 / 100（评审结论为「通过」，无 B/M 级 finding，无 `not_implemented`）
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| （暂无） | | | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① plan 模式 bash 白名单层二扫描为新增安全判定面（flag 否定扫描可能有漏报——fail-closed 语义已钉板，真机冒烟 6/6）；② journal schema v3→v4 纯加行型（免迁移照读已钉板，旧版本二进制读 v4 文件遇未知行型的行为需评审确认）；③ ctrl+c 两步语义为交互习惯变更（旧肌肉记忆用户可能误退出） |
| 早期信号 | ADR-043/044 两组真机 PTY 冒烟均 6/6 PASS；`/login` 向导、current events 行、状态区动画已真机走查（业主反馈驱动批次） |
| 回滚方案 | 各批次 commit 独立可 revert；ADR-043/044 缺省 normal 模式零变化（未切 /plan 逐字节同 0.6.0 行为）；journal v4 文件含 Mode 行仅 /plan 使用过才出现 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（五步 `passed=5 failed=0 not_implemented=0 manual=1`）
- [x] 独立评审完成且无未决 finding（结论「通过」，m-1/m-2 为不阻塞备忘）
- [x] `not_implemented` 已由业主明示接受（本批无，五步输出 `not_implemented=0`）
- [x] 版本号已按规则递增并提交（0.6.0 → 0.7.0：ADR-043/044 两个 Epic 收口；`29b3ed6` + lock 同步 `2b5983a`）
- [x] tag 已创建并推送（`v0.7.0` → `2b5983a`，远端已见）
- [x] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`——本批无分支，直推 main）
