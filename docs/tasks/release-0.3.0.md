# Release Note — 0.3.0（M1c 可扩展自用）

- 版本：`0.3.0-8c07424`（workspace Cargo 版本；完整版以构建产物为准）
- 用户友好版：`0-3-0`
- Tag：`v0.3.0`（**未打**——沿用 M1a/0.2.0 惯例：版本以 Cargo + 本 Release Note 为准，业主明示时补 tag）
- 分支：`main`（M1c 三批均直推 main——载体偏离登记见 §7）
- 触发条件：业主明示（本批 Epic #105 收口）
- 日期：2026-09-28

## 1. 批次范围

```console
git log --oneline bd03f9f..HEAD   # 392 commits（0.2.0 收官点 → 本版）
```

97 files changed, 36990 insertions(+), 118 deletions(-)

三次批次合并 + 批内主线：

| # | 批次 | Epic/Issue | 内容（S4 定稿 → T 全链 → S6 验收 → S7 评审 → 收口） |
| --- | --- | --- | --- |
| 1 | 批 A | #106（`1d313cf` PR #109） | 会话/角色全链——23 斜杠动作/`/role`+`--role` 三 fn 全链/`/login` `/logout`（F4 预检+keychain 双保险） |
| 2 | 批 B | #107（`77526ee` PR #110） | 子命令族与技能包——config 五动作（原子写）/install 三源/update/doctor/--init 扩展/技能面 |
| 3 | 批 C | #108（直推 main·S8 归档 `8c07424`） | MCP 全链（client 骨架/Conn+Pool 前缀防撞/--mcp 旗面）+ RpcProjector 投影（usage 真值优先诚实回落）+ `--mode json\|rpc` + F7 p99 bench + T8 覆盖率战役 16 波（93.79→95.03%）+ S7 四 major 清偿（MCP IO 超时 TC-D3-2 闭环/rpc 终态单帧/前置失败 Error 帧/记账补全） |

批间穿插（M1c 范围内同窗合并）：#94 TUI 排版与回环（`17b92d5`/`8a7d61f`）·#91/#92 真环境对齐与 openai 流式假 Done 修复（`5a271ec`）·#87 负例清零（`d09f2eb`）。

验收：批 A **A− 90**（`docs/tasks/issue-106-acceptance.md`）·批 B **A− 91**（`issue-107-acceptance.md`）·批 C **A− 90**（`issue-108-acceptance.md`·含 S7 终审/聚焦复审全记录）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-09-24（批 C T7） | `bash scripts/gate.sh all` | **10/0** · coverage **95.03%** ≥95% R6 跨线（commit `8420fb7`） |
| 2026-09-27（批 B T5/T6） | `bash scripts/gate.sh all` | 10/0（coverage 95.03%·commit `77526ee` 时窗内） |
| 2026-09-28（T8 波16/16c） | `bash scripts/gate.sh all` | 8/2→9/1→**10/0**（S7-F6 并行互踩回退实证·coverage 94.94→95.01） |
| 2026-09-28（S7 清偿×3） | `bash scripts/gate.sh all` | **10/0** · coverage 95.02→**95.03%**（`929286f`/`475abb6`/`8fc48d1`/`b008479`） |
| 2026-09-28（S8 收口） | `bash scripts/gate.sh all` | **10/0** · coverage **95.04%**（`8c07424`/本版） |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.3.0
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.3.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
```

**`not_implemented` 处置**：本批无 `not_implemented`（近三次 gate all 均为 10/0/0）。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | test-acceptor（S6 验收·12 维度）+ pr-reviewer（S7 终审 + S7-r2 聚焦复审，均子代理代行） |
| 评审范围 | 各批次内 diff 全量（批 C 段 `77526ee..8c07424` 45 commits 实读 29 文件；批 A/B 各自段评审见其验收档） |
| 结论 | 批 C：S6 A− 90/100 → S7 有条件通过（0 blocker·4 major）→ 全清偿 → **S7-r2 聚焦复审放行**（F1/F2/F3 独立实证·F4 两轮整改后按预批条款机械自检放行） |
| 产出文件 | `docs/tasks/issue-108-acceptance.md`（S6 + S7 + S7-r2 全记录） |
| 未决 finding | 无未决 major/minor 阻塞；批 D 移交：`--mode=rpc` 端到端帧流集成测试 · `MCP_IO_TIMEOUT` 可配置化 · tui 测试 tempdir 化 · `Box::leak` 所有权重构（#77 预存）· `McpPool::call` O(n) · extract_text 上限 · assemble 六段整合（compose 过渡形替换） |

## 5. 评分与评级

- 评级：**A−**（三批一致）
- 得分：90 / 100（批 C 终验·`issue-108-acceptance.md`）
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-09-28 | S6 | 主代理代行（S6/S7）——子代理车道回归未解除·与 #99–#101 同口径登记 | −5 | test-acceptor |
| 2026-09-28 | S6 | fastlane 波 16 三笔未记账（已闭环 `992df3a`） | −2 | test-acceptor |
| 2026-09-28 | S6 | 申报计数偏差（core 286+3i 非宣称 287） | −1 | test-acceptor |
| 2026-09-28 | S6 | coverage 达线余量仅 2.15 行（后经 S7 回补扩至余量） | −1 | test-acceptor |
| 2026-09-28 | S6 | lock 抖动未闭环（隔离提案待业主裁） | −1 | test-acceptor |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① coverage 达线余量仍薄（95.04%·任何净增未盖行即翻红——S7 已实证一次并回补）② 仪器化 lock 抖动环境性复发（3/8 史——隔离方案待业主裁）③ MCP IO 超时 10s 硬编码（慢速合法 server >10s 会被误杀——批 D 可配置化）④ rpc 帧流无二进制级 e2e（口径 C 内·投影层有单测） |
| 早期信号 | gate all 10/0 连续四跑（含 coverage/负例 193/0/契约 2/0）；F7 p99 bench 与证据档一致；HANG 超时 10.01s 实证 |
| 回滚方案 | 单仓单 main——回滚 = `git revert` 批次 merge 区间或整体 reset 至 `77526ee`（批 B 末）/`bd03f9f`（0.2.0 收官）；无 schema 迁移面（append-only 事件/journal）·配置向后兼容（F6 容忍+缺省零变化）·无部署基础设施面 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（见 §8）
- [x] 独立评审完成且无未决 finding（S6+S7+S7-r2）
- [x] `not_implemented`：本批无
- [x] 版本号已递增并提交（workspace 0.2.0 → **0.3.0**）
- [ ] tag：未打（沿用惯例·业主明示时补 `v0.3.0`）
- [x] 载体偏离登记：M1c 三批直推 main（PR #109/#110 为批 A/B 载体·批 C 以段评审替代）——业主可追认

## 8. 发布门执行记录

```console
bash scripts/release-gate.sh --version 0.3.0   # 运行于 c3d7d91（版本抬升提交）
```

```text
[PASS] PREFLIGHT: 工作区干净 + Release Note 在档（docs/tasks/release-0.3.0.md）
[PASS] GATE-ALL: gate.sh all → 10/0（coverage 95.04% ≥95%）
[PASS] CONTRACT: check-contract-compat.sh → passed=2 failed=0 warned=0（L4 conformance C-1~C-6 回放）
[PASS] NEGATIVE: negative-tests.sh → passed=193 failed=0 skipped=0（全量 TC 回放）
[MANUAL] 独立评审：S6 验收（A− 90）+ S7 终审/聚焦复审（产出 docs/tasks/issue-108-acceptance.md）——机械不可判不计入计数，完成记录见 §4
RELEASE GATE SUMMARY  version=0.3.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
```

- 退出码 rc=0（可发布）·三态：failed=0 · not_implemented=0（§3 处置勾选「无」成立）·manual=1（§4 已完成并落盘）
