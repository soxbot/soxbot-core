# Release Note — 0.6.0（ADR-033 子代理编排收口：/spawn · D2 handoff · intercom · council · rolling fanout）

> **状态：发布门运行中**（2026-11-14 业主明示触发——「A. 起草 Release Note 进发布门」）。
> 按 AGENTS.md §5「版本号在发布门递增」，发布门通过后抬升 Cargo.toml 0.5.0 → 0.6.0 + 打 tag v0.6.0。

- 版本：`0.6.0-{commit-short-hash}`（**待抬升**：Cargo.toml 0.5.0 → 0.6.0，发布门五步通过后提交）
- 用户友好版：`0-6-0`
- Tag：`v0.6.0`（版本抬升提交后打 tag 并 push）
- 分支：`main`（本批各批次均直推 main 载体，无 release/* 分支）
- 触发条件：**业主明示**（2026-11-14）
- 日期：2026-11-11（批次首 commit）～ 2026-11-14（发布门首启）

## 1. 批次范围

```console
git log --oneline v0.5.0..HEAD   # 33 commits
git diff --shortstat v0.5.0 HEAD # 57 files changed, 14439 insertions(+), 3435 deletions(-)
```

按批次归并（业主裁定顺序 C→B→A→M4；批次前另有 M2 批量 fanout / D5 护栏 / roles sidecar / TUI 视觉 / adaptive thinking / 标准同步 / #169/#112 收口 7 组杂项，见 §1.1）：

| # | 批次 | commit | 内容 |
| --- | --- | --- | --- |
| 1 | C 批 /spawn | `e465686` | TUI `/spawn` 手动发起面（OQ-3 手动半边）：`SlashAction::Spawn` + runtime `run_delegate_spawn`（墙钟/token/C4 skip_recover/深度=1，origin=`tui:/spawn` 留痕）+ cli 消歧 `[role:]goal` + 独立 done 通道 + Esc 取消 + busy 拒 + 角色三重校验 fail-loud/fail-closed + i18n 9 键；**移除假护栏**（maxSubagents/maxConcurrent 对单发直调无语义，ADR-018 诚实口径） |
| 2 | B 批 D2 流式 handoff | `6d04654` | `RunOverrides.steer_inbox`（默认 None 零破坏）→ `SteerInjector::Shared` → core `steer_source` seam（#171，零 core 生产改动）；新 `runtime/subagent.rs`（`SubagentRegistry` 三态 busy/idle/exited，`fresh_handle` 进程原子序号 6 位 hex）+ `run_delegate_spawn_registered` + `run_delegate_resume`（role 重载 fail-closed、预算每 resume 独立、origin=`tui:/send`）+ TUI `/send /wait /subagents`（三态路由 pi-subagent 对标：idle 开新轮 / busy 插话 / follow-up 排队）+ `/spawn` 注册制化 |
| 3 | A 批 M3 intercom slice 1 | `98f26ae` | 新 `runtime/intercom.rs`（注册目录 `~/.soxbot/sessions/active/<sid>.json` 原子写 + `scan_peers` 探活剔 stale + `tell_peer` 同步客户端三态）+ `serve_until_shared`（调用方持共享 `Arc<Mutex<SteerQueue>>`）+ 新 `cli/intercom.rs`（`IntercomRuntime`：独立线程 bind+serve+注册/注销，bind 前建父目录）+ TUI `/peers /tell` + i18n 10 键 + 主 Run overrides 穿共享队列 + idle 排水自动开新轮（M3 Q1：`delegate.intercom.autoRun` 缺省 true）；**实测撞出并修复两个真协议 bug**：`server.rs read_frame` 粘包丢帧（一次 feed 多帧只取第一帧 → 加 pending 队列）、`tell_peer` 把握手 Ack 当终帧（先消费 Ack 再等业务应答）；兼容说明 `docs/schema/protocol/intercom.md` |
| 4 | M4 slice 1 council | `08d4323`（评审修 `b11252a`） | core `agent/council.rs`（工具定义 question 必填 + 三视角 correctness/risk/simplicity + `assemble_report` 稳定序拼装）+ #155 咨询核抽出 `advisor_consult_round` 单源 + 公开 `run_council`（thread::scope N 路并行 + Mutex 槽稳定序，`ChatTransport: Send+Sync` 使并行可原生进行）+ 拦截臂 advisor 同构（免审批 D6、无工具防环、fail-closed）+ `council_members` 门控（未配置 ⇒ 逐字节零变化）+ runtime `delegate.councilMembers`（缺省 3，0=关闭）+ `run_council_manual` 手动入口（门控链 fail-loud：disabled/无 advisor/rank 拒/无会话）+ TUI `/council <question>`（COMMANDS 32 条 + 三语）+ 独立 done 通道 + Esc 取消链 |
| 5 | M4 slice 2 rolling fanout | `7b13a50`（评审修 `b11252a`） | runtime `run_delegate_chain`（单线程顺序接力：首棒 `run_delegate_spawn` 新子代理、后续棒 `run_delegate_resume` **同一子会话续跑**，OQ-15）+ `delegate.chainMaxSteps`（缺省 16 超限拒）+ `RunOverrides.origin_label`（链棒 journal origin 如实标 `tui:/chain`）+ resume 棒补发 `SubagentStarted/Finished` 观测面（不新增 RunEvent 变体，§7.3）+ OQ-14 失败路径 = 透传跳过（失败文本逐棒如实透传，首棒 Err 未建子会话时后续棒记「no child session」原因不静默）+ TUI `/chain <goal1> -> <goal2> ...`（COMMANDS 38 条）+ `start_chain` 两臂单源 + Esc 整链终止 + `chain_done_render` 回执核独立函数 + 整链一条 registry 条目全程可见 |

### 1.1 杂项批次（同窗，均已在 fastlane 逐条记账）

| 批次 | commit | 一行说明 |
| --- | --- | --- |
| M2 批量 fanout | `51cdb36` + `943bf2e` | delegate 并行 fanout（路线甲 tasks 数组）+ C4 修复 + TC-M3 真并发断言入面 |
| D5 护栏 | `80d0031` + `f291a30` | delegate 预算/并发护栏前移（`delegate.maxSubagents/maxConcurrent/timeoutSecs/maxTokens`），业主裁定 B→A |
| roles 示例 sidecar | `19a61bd` + `9250cb0` + `3989e3c` | init roles sidecar + 修 negative 门禁盲区回归 + TC-G-1 第 28 次回写 |
| TUI 视觉 | `2e880f4` + `fc107ff` | subagent/后台任务树形状态区（D1 观测面）+ 工具回显两处视觉修复 |
| 远端同步 | `74e1cf1` + `113cf43` | remote 切 SSH + AGENTS §2 登记对齐 |
| adaptive thinking | `5bdec62` + `9f1d728` + `0d84b33` | anthropic adaptive thinking 面适配 + merge + 记账 |
| 标准同步 | `78b7894` + `5e22130` + `d470123` | coverage 插桩产物新鲜度守卫 + TC-G-1 第 27 次回写 |
| #169/#112 收口 | `9c1eb38` + `fd141ee` | 两 epic A 路径收口留痕 |

**新增/更新文档**：`docs/schema/protocol/intercom.md`（M3 兼容说明）；ADR-033 保持 accepted（M4 council/rolling 落地为其最后两块，mission 业主裁定延后 OQ-12）。

## 2. 防漂移证据（定期全量门禁）

> 本批期间（2026-11-11～14）轻轨各批跑 classify 子集（unit/coverage/i18n/contract/ci-check），未跑 `gate.sh all`——按 workflow.md §2.5 在发布门**补跑**，结果即发布门 GATE-ALL 步（见 §3）。

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-11-14 | `bash scripts/gate.sh all`（发布门 GATE-ALL 步，补跑本批定期全量门禁） | **passed=10 failed=0 not_implemented=0**（unit / coverage / conformance / smoke / perf / e2e / ci-check / standard / locale-robust / mapping） |
| 2026-11-14 | `bash scripts/negative-tests.sh`（发布门 NEGATIVE 步） | 第 1 次 rc=1（TC-M3 拦截 C 批漏登）→ 补登 `54cd0c2` 后 rc=0（全量 TC 回放含 TC-G-5 六项） |
| 2026-11-14 | `bash scripts/check-contract-compat.sh`（发布门 CONTRACT 步） | rc=0（L1 未触及不可逆面 + L4 conformance 回放 C-1~C-6） |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.6.0
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.6.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
```

> 共三轮：第 1 轮 NEGATIVE 步 rc=1 阻塞（TC-M3 拦截 C 批漏登，`54cd0c2` 补登）；第 2 轮五步机械步全绿后 MANUAL 评审有条件通过（5 项 M，M-1/M-2 阻塞）→ 修复（`4c9de28`）+ 复核成立（`16fe017`）；第 3 轮（最终）五步机械步全绿 + MANUAL 闭环。

**`not_implemented` 处置**（必填，二选一）：

- [x] 本批**无** `not_implemented`（`not_implemented=0`，无需业主豁免）；

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | **独立子代理（非实现者）**——按 0.5.0 判例用 `soxbot -p` 真实模型独立会话执行（只读白名单 `fs_read/fs_write/search_*` + `--approval-policy deny --offline`） |
| 评审范围 | 自 v0.5.0 以来的 diff（安全 / 资源 / 架构偏离；重点：council 并行核 / 链接力取消传播 / intercom 协议面 / config 新键 fail-closed 语义） |
| 结论 | **有条件通过——无 B 级**；5 项 M + 5 项 m。其中 M-1/M-2（config 文档契约与机械行为不一致：钳制口径失实、声称的 maxConcurrent 闸不存在）为阻塞项，已按评审推荐方案 A（改文档就实）修复；M-3（首棒 Err 观测面幽灵 Started）随批修复 + 钉板；M-5（chainMaxSteps=0 哨兵未文档化）随批补 doc；M-4（server EOF 半帧不判 TRUNCATED_FRAME）登记为已知问题（见 §6）；5 项 m 级不阻塞 |
| 产出文件 | `docs/tasks/release-0.6.0-review.md` |
| 未决 finding | **M-4 未决**（协议语义缺口，下批轻轨修——`FrameDecoder::finish()` 生产路径结构性不可达，诊断面失去协议错误信号）；其余已修/已登记 |

## 5. 评分与评级

- 评级：`A / B / C / D`（口径见 testing-gates.md §4）
- 得分：待评 / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| （暂无） | | | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① council N 路并行的 token 成本放大（同上下文 ×N，上限 8 路不受 `maxConcurrent` 约束）；② 链接力 Esc 取消后 registry 迁移依赖 done 轮询收口（评审已核实设计成立）；③ intercom 为生产首接线（`serve_until_shared`），#108 期仅 example 调用 |
| 早期信号 | 真机 `/council` `/chain` `/peers` `/tell` 四命令尚未真机验证（发布门收口前建议业主实测）；链棒失败透传文案是否可读 |
| 已知问题 | **M-4（评审未决）**：`server.rs read_frame` EOF 臂不调用 `FrameDecoder::finish()`——对端异常断连留下的半帧被静默当正常关闭，`TRUNCATED_FRAME` 判定在生产路径结构性不可达（诊断面失去协议错误信号，无正确性影响）；下批轻轨修复 |
| 回滚方案 | `git revert` 各批次 commit（`08d4323`/`7b13a50`/`98f26ae`/`6d04654`/`e465686` 均独立可回）；config 新键（`councilMembers`/`chainMaxSteps`）缺省行为 = 未配置零变化 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（第 3 轮：passed=5 failed=0 not_implemented=0 manual=1）
- [x] 独立评审完成——首轮有条件通过（M-1/M-2 阻塞）→ 修复 + 复核成立；**未决仅 M-4**（已登记 §6 已知问题段，业主接受下批轻轨修复路径）
- [x] `not_implemented` 已由业主明示接受（或本批无）——本批无（`not_implemented=0`），无需豁免
- [x] 版本号已按规则递增并提交（0.5.0 → 0.6.0：完成 ADR-033 子代理编排 Epic，`a0a4dc1`）
- [x] tag 已创建并推送（`v0.6.0` → `origin`，2024-11-14）
- [x] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
- [x] **M-4 处置已由业主明示：接受**（下批轻轨修复；本条勾选即 0.6.0 正式收口）
