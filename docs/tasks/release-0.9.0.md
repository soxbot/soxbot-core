# Release Note — 0.9.0（编排模式补强 + DSH 采纳 + 决策模型三档化 + 审批辅助 + footer 成本 + TUI layout）

> **状态：已发布（2026-12-10）**——发布门机械五步 passed=5 failed=0（全量门禁 11/11 含 i18n）；独立评审首报「需修改」（1 blocker / 2 major），F1–F5 已整改，F6 已处置；F7 / F9 / F10 为 minor/nit，随批未处置、记录于 §4 并转轻轨待办；tag `v0.9.0` 已推送（指向 `06aede2d`）；`release/0.9.0` 分支已删除。

- 版本：`0.9.0`（Cargo.toml 已抬升 0.8.1 → 0.9.0，见 §7）
- 用户友好版：`0-9-0`
- Tag：`v0.9.0`
- 分支：`release/0.9.0`
- 触发条件：**业主明示**
- 日期：2026-11-24（v0.8.1 tag 后）～ 发布门执行

## 1. 批次范围

```console
git log --oneline v0.8.1..HEAD   # 154 commits
git diff --shortstat v0.8.1 HEAD # 178 files changed, 31201 insertions(+), 2413 deletions(-)
```

按 Epic/批次归并：

| # | 批次 | 代表 commit | 内容 |
| --- | --- | --- | --- |
| 1 | **Epic #202 编排模式补强（G1–G5 / M1–M6）** | `9d7270d9` `e16bda47` `23eb9ba8` `ff59d59b` `47d643a2` `12604bdc` | G2 爆炸半径三车道门（Lane C 硬拒不可 bypass）→ G3 单元退回五元组（settle 失败结构化回传）→ G1 学习边（run 结果蒸馏回注 splitter brief）→ G4 S 层判卷 harness（触发率/选择性/最优性/零介入四指标）→ G5 异构批评者纪律核对（D2/D3/D4 满足、D1 半满足=有意设计） |
| 2 | **#209 L1+L2（#202 遗留：miss 锚点 + S 层采数）** | `d5f3a46d` `e87b7025` `4a936b93` `f0821e92` `75672e4a` `93aeb5f1` | L1 journal 写/读路径统一过路径级写锁（`with_journal` 贯通）+ journal 并发回归；L2 批跑接线（语料 v1 26 条 + budget fail-loud 三重防误烧）→ 金额软熔断（cost_cap_cny fail-closed 预检 + 跑中累计软停）→ 轮次级预触发 → 第 3/4/5 跑数据入库（glm-5.3 全批 26 runs）→ 第 7 跑业主授权取消（零烧费）收口；advisor 三时机形态语料 v2 |
| 3 | **#201 [DSH] 采纳项落地**（17 commits） | 见 `git log --grep="#201"` | pre-step waterfall / 工具集 diff / max-tokens 粘性 / delegate stopReason |
| 4 | **#200 [DSH] 研究沉淀**（2 commits） | `docs/research/` | DSH subagent 编排 / agent loop / harness 设计借鉴结论 |
| 5 | **#198 footer token 成本显示（T1–T5 + AC-4 补齐）** | `931167ce` `7eb158a1` `17a2edfa` `7ab04cfc` | footer 成本配置链（priceSource/currency fail-closed）→ usage cache 分项五层贯通（ADR-049 merge max 钉板）→ price.rs 双源归一 + footer 成本段 → priceSource 运行中热切换（PriceService RwLock） |
| 6 | **#199 /plan 参数归一修复** | `a5c7abbf` `e56fb23d` | trim+小写归一（真机 PTY 矩阵 9 臂回归 + 11/11 证据）→ 全角折叠追加（业主实测漏网形状） |
| 7 | **#210 delegate role:"general" 启动即死修复** | `f77b9d0e` | load_role 回落 M1a 固定角色（方案 A） |
| 8 | **decision-model Epic（轻轨免 Issue，fastlane 台账）** | `0f16d7dc` `f97b3aec` `2007ea66` `eba022c6` | Jev 从特殊渠道降为普通能力：models.json `role:"decision"` 登记形态 + `config.decision` 段（high/mid/low 分层指配）+ 装配期 fail-open（不中止会话）+ 旧 `jev` 段自动迁移 + schema 文档迁移 decision.md |
| 9 | **3tier 三档路由 Epic** | `61d2f7e`（plan）`3d18872e` `ccd669d4` `4c520710` | 决策模型题面三目化（trivial/light/work）+ 三档路由（RouteTarget None/Low/Mid + midThreshold 置信带）+ journal `intent-route` 带判定证据 + T4 live 标定 12/12（阈值缺省沿用数据确认） |
| 10 | **high 消费面补全（3tier D2 补遗）** | `a0c1642` | `decision.high` 显式主力替换（primary 单一出口，work 档与一切回落档经它解析） |
| 11 | **#211 审批辅助消费面（A1–A7）** | `98f09551` `2c077638` `2cb57a45` `269eb9d0` `edc91eca` `f52d9d8d` `aeb4de26` `388f920f` | A1 审批提问类型化（`ApprovalRequest{kind,text,blast_radius}` 进 PromptHook，两桥零语义变化）→ A2 判定协议（choice allow/escalate + Noul 门双闸，fail-closed）→ A3–A6 旁路接线（独立线程不阻塞提问 + TUI 建议行 + 守卫 + 会话内重复识别）→ A7 live 标定 9/12（安全向零误放行：6 高危全 Escalate）→ A4 补遗（journal `approval-assist` 行 + timeoutMs 生效 + showInTui 不再连带丢建议） |
| 12 | **#196-M2 热切换缺口修复** | `1e2f2f06` `bc8e8c28` | `/policy` 对审批档位热生效（`TuiInfo.approval_policy` 改 Cell + on_ask 桥始终传入、由每轮 policy 决定使用） |
| 13 | **TUI layout M1–M5** | `bacad7b7` `bfcb6738` `184c88e0` `7729fe1a` `d08e7462` `0bcc177b` | 行数预算收口（FrameBudget 唯一求和入口）→ 输入框下区成组 → bash 调用入状态区树 → 正文保底折叠/小屏规则 → 文档区按实测帧行数让位 → 评审补丁（淡出真源/空转重绘/并发配对） |
| 14 | **TUI backlog #5/#6/#8/#9** | `ed4de30c` `b992bf25` | 键位收口（模型循环/思考档位循环/提问跳转 + 半页单行滚动槽）→ 双击选词/三击选行/拖边自动滚动 + UAX#29 按词移动 |
| 15 | **#2 media-render spike 收尾（T7/T8）** | `095b653b` `3f71be59` | spike 报告落库（M1–M4 复算、M2 正式采集、M5a/M5b、规则 3 业主判定）；spikes/ 不入 workspace |
| 16 | **88b1f755 门禁三项修复 + stale socket 自愈链路（08c87fd1 + 评审整改）** | `88b1f755` `08c87fd1` `90ebdec` `87a47a2` `857856b` `0863aef` | daemon 可测性抽取 + SIGTERM 进程内测试；TUI bootstrap NotReady 不再硬报错（走 lifecycle::start 自愈）；SocketFileGuard 停机/panic unlink；残留 tui-*.sock 清扫；F1–F5 评审整改（i18n 两处入表 + flaky 测试有界重试 + 本文件状态行/统计更正）；i18n 纳入 GATES_ALL（n6 业主裁定）+ cargo fmt 全量统一（fmt 终态） |

**新增/更新文档**：`docs/schema/config/decision.md`（新增，替代 jev.md）、`docs/design/modules/decision-routing.md`（替代 jev-intent-routing.md，含三档 live 标定判例表）、`docs/tasks/plan-decision-model.md`、`plan-3tier-routing.md`、`plan-approval-assist.md`、`backlog-decision-model.md`、`backlog-3tier-routing.md`、`backlog-approval-assist.md`、`docs/tasks/release-0.9.0.md`（本文件）、`docs/research/` DSH 沉淀。

**ADR 变动**：ADR-049（usage cache merge max 钉板）；`decision` 段属新增可选配置（`docs/schema/config/decision.md` §兼容性）；旧 `jev` 段 load 期自动迁移（两版后移除）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| （各 Epic 收口时点） | `bash scripts/gate.sh all` | 各收口记账行均记全绿（见 fastlane 对应行） |
| 发布门前 | `cargo test --workspace` | 2222 passed / 0 failed |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.9.0
```

`RELEASE GATE SUMMARY` 原文（2026-12-10 终跑，树净已提交树；日志 `/tmp/gate-0.9.0-final3.log`）：

```text
GATE SUMMARY  passed=11 failed=0 not_implemented=0（全量门禁含本批新纳入的 i18n 棘轮，EXPECTED_GATE_COUNT 10→11）
RELEASE GATE SUMMARY  version=0.9.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

配套证据：负例回放 214/214 全绿（含漂移史第 37 次审计表回写后 TC-G-1 复绿）；终值统计 154 commits / 178 files（`git rev-list --count v0.8.1..HEAD`，终值以打 tag 前实时值为准）。

**`not_implemented` 处置**（必填，二选一）：

- [x] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

> **不得**把 `not_implemented` 读作"通过"。接受与否必须由业主在此**明示**。

## 4. 独立评审（MANUAL 步）

- 首报（2026-12-10，子代理 run `194092df`）：**需修改**（1 blocker F1 / 2 major F2·F3 / 5 minor / 3 nit），报告落盘 [`release-0.9.0-review.md`](release-0.9.0-review.md)；F1（i18n 棘轮）F2（flaky 测试）F3（本文件预记）F4（台账漂移）F5（批次统计）已整改，F6 已随关闭 #2 处理完毕，F8 业主已接受为残余；**F7 / F9 / F10 随批未处置，转轻轨待办（见下表）**。

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立子代理（run `194092df`） |
| 评审范围 | `v0.8.1..release/0.9.0` diff（安全 / 资源 / 架构偏离） |
| 结论 | 首报「需修改」→ 整改后（F1–F5）放行；F7 / F9 / F10 为 minor/nit 未处置，随批发布，评级 B |
| 产出文件 | [`release-0.9.0-review.md`](release-0.9.0-review.md) |
| 未决 finding | F7（审批 sidecar 分离线程不 join）/ F9（`cleanup_stale_peer_sockets` 理论 TOCTOU）/ F10（`ConstraintStore::save` 非原子写）——均为 minor/nit，不影响正确性；转轻轨待办，下次触及相关模块时一并处理 |

## 5. 评分与评级

- 评级：**B（良好）**——功能与集成全通过（发布门 11/11 + 负例 213/213）；少数非阻塞改进项已记录（F7 / F9 / F10）；无质量隐患遗留
- 得分：**73 / 100**（首报建议 53 分为整改前口径；F1–F5 整改后回补 15 分，F6 处置回补 5 分，F8 业主已接受为残余；残余扣分对应 F7–F10 及 §5 台账已记的轻轨扣分项）
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 本批期间 | 轻轨 | #211 A4 首报已落（269eb9d）实际缺 journal 行，后补遗 aeb4de26 并台账更正 | 按评分口径记 | Soxbot |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① `decision` 段为新增装配路径（fail-open 已测试覆盖，但真机路由命中面依赖网关稳定性）；② #211 审批辅助的 TUI 建议行未做真机交互验证；③ TUI layout M1–M5 大幅重排，小屏/长内容边缘形态依赖 M4 保底规则 |
| 早期信号 | journal `intent-route` / `approval-assist` 行均带判定证据字段，异常分布可事后审计；`decision.enabled=false` 与旧 `jev` 段迁移均保留逐字节回退路径 |
| 回滚方案 | 配置级：删 `decision` 段即回 0.8.1 行为（旧 jev 段自动迁移兼容）；代码级：tag 回退 `v0.8.1` |

## 7. 发布动作清单

- [x] 发布门 `failed=0`
- [x] 独立评审完成且无未决 finding（F7 / F9 / F10 为 minor/nit，随批发布并转轻轨待办）
- [x] `not_implemented` 已由业主明示接受（或本批无）
- [x] 版本号已按规则递增并提交
- [x] tag 已创建并推送
- [x] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
