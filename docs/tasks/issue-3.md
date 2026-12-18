# Issue #3 — M1a 最小可用闭环（协议 + Runtime + 会话 + 模型 + 工具 + TUI）

- 类型：epic
- 状态：done（S8 收官：T0a–T14 全 done + #91 真环境验收全过 + #97 走查通过；2026-09 业主确认）
- 分支：待各子 Issue 创建时确定（`feat/<子IssueID>-<slug>` / `chore/<子IssueID>-<slug>`）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/3>
- 里程碑：M1a · 最小可用闭环
- 设计文档：见 Issue #3 正文（§4.1–§4.13）+ `docs/design/product/*` + `docs/design/decisions/adr-0*`
- 版本：0.1.0（M1a 首个可闭合阶段）
- 评级：-（A/B/C/D）
- 评分：100/100

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 |
| ---- | ------ | ------ |
| AC-1 | Runtime 生命周期（单实例 / stale lock / attach / 恢复语义） | **done**（#74 T2） |
| AC-2 | 协议往返（§4.11 测量规格：首事件 <30ms、吞吐丢失=0、取消 ≤100ms 且活动任务数=0、conformance C-1~C-6） | **done**（T1，conformance C-1~C-6 全绿） |
| AC-3 | 会话与上下文装配（发现规则 / byte-identical / `/view-prompt`） | **done**（#75 T3 + #76 T4） |
| AC-4 | Provider（云 jingyuan + 本地 llama.cpp / 能力校验） | **core 侧 done**（#77；e2e 真云/真 llama.cpp → T13） |
| AC-5 | 工具与沙箱（fs/search 越界拒绝；bash 审批唯一闸门） | **core 侧 done**（#78；交互/`-a` 装配 → T8） |
| AC-6 | TUI 7 态状态机 | **core 侧 done**（#79；真机走查 → T13） |
| AC-7 | CLI（`--init` 幂等且可用 / `-p` / `-a` / 默认启动 TUI） | todo |
| AC-8 | 最小交付契约 3 项（含失败路径） | todo |
| AC-9 | 覆盖率与 AC↔TC 映射 | todo |
| AC-10 | 端到端冒烟（≤5 分钟） | todo |
| AC-11 | 多会话并存（两客户端互不串扰 + 排队可见） | **done**（#74 T2 语义；UI 呈现承接 #79） |
| AC-12 | 上下文用量一行可见 | **渲染侧 done**（#79；数据源接线 → T12） |

### 1.1 M1a 相对 `cli-surface` 的子集（期次镜像）

> **镜像源**：`docs/design/product/cli-surface.md`（§5 子命令 / §6 全局参数 / §7 斜杠命令）。
> **期次口径**：唯一口径 = `M1a` / `M1b` / `M1c`（`M1` 退化为汇总行）；术语收敛见姊妹 Issue **#32**。
> **软依赖**：本表**随 #32 的落地值刷新**（当前镜像的是 #32 落地前的现状）。

| `cli-surface` 项 | M1a |
| ------------------ | ----- |
| §5 子命令 `config` / `install` / `update` / `doctor` / `gui` | ❌ → M1c/M2 |
| §5 `runtime <start/stop/status/restart/logs>` | ✅ 全含（**五**子命令） |
| §5 `--init` 的 `--force` / `--from-pi` | ❌ → M1c（M1a 仅最小幂等 init） |
| §6 全局参数 | ✅ 除 `--mode json/rpc`（→M1c）、`--approval-policy`（→M1b）、`--mcp`（→M1c）；**新增采用 `-a/--approve`** |
| §7 斜杠命令 | ✅ `/new` `/resume` `/model` `/thinking` `/settings` `/compact` `/copy` `/quit` `/status` `/logs` `/reload` `/view-prompt`（新增，见 §4.4）；❌ `/role` `/runs` `/cancel` `/artifact` 等 → M1b/M1c（`Esc` 承担取消） |

## 2. 依赖图（任务级）

```mermaid
flowchart LR
    T0a["T0a 骨架"] --> T0b["T0b 内存模型 ADR"]
    T0a --> T1["T1 协议"]
    T0a --> T3["T3 会话"]
    T0a --> T5["T5 Provider"]
    T0a --> T6["T6 工具与沙箱"]
    T0b --> T3
    T1 --> T2["T2 Runtime"]
    T1 --> T7["T7 TUI"]
    T2 --> T7
    T3 --> T4["T4 指令装配"]
    T4 --> T12["T12 agent 执行循环"]
    T5 --> T12
    T6 --> T12
    T6 --> T8["T8 审批"]
    T7 --> T8
    T2 --> T9["T9 CLI"]
    T7 --> T9
    T8 --> T9
    T12 --> T10["T10 交付契约"]
    T11["T11 门禁（贯穿）"]
    T10 --> T13["T13 端到端验收"]
    T11 --> T13
```

## 3. 任务清单

> **本表是任务台账的唯一真源**（Epic #3 正文 §6 已退役为引用）。

| Task | 内容 | 依赖 | 状态 | 负责人 | 验收人 | 子 Issue | 分支/提交 | 产出 | 备注 |
| ------ | ------ | ------ | ------ | -------- | -------- | ---------- | ---------- | ------ | ------ |
| T0a | workspace 与 crate 骨架 + 门禁基础设施 | — | done | 主 Agent | 主 Agent（已闭：S6 由 #4 承载，评级 A） | **[#4](https://github.com/soxbot/soxbot-core/issues/4)** | — | 可编译 workspace + 门禁脚本 | critical: true |
| T0b | ★ 会话状态内存模型 ADR | T0a | done | 主 Agent | 独立评审（业主 / 第二方） | **[#6](https://github.com/soxbot/soxbot-core/issues/6)** | — | 新 ADR + 原型证据 | critical: true |
| T1 | 协议：IDL + 帧编解码 + 版本协商 + conformance | T0a | **done** | 主 Agent | 主 Agent | **[#67](https://github.com/soxbot/soxbot-core/issues/67)** | squash `74f53e2`（PR #68，S6 B/89 / S7 APPROVE） | `protocol` crate + C-1~C-6 + 固定日期 nightly 的安装与版本记录（**仅覆盖率门禁**使用） | 粒度例外：>1 次 coder 会话；理由=协议 / 编解码 / conformance 与版本协商三块同源耦合；是否在波次内再拆=否 |
| T2 | Runtime：生命周期、单实例、**IPC 服务端与事件分发、会话级队列与全局信号量（`concurrency.*`）**、stale 判定、attach 重试、日志、恢复语义 | T1 | **done** | 主 Agent | 主 Agent | **[#74](https://github.com/soxbot/soxbot-core/issues/74)** | 分支已删；合并 **`3896225`**（--no-ff）；9 模块 / 76 单测 / 覆盖率 95.54% | `runtime` crate | 粒度例外：>1 次 coder 会话；理由=生命周期与单实例、IPC 事件分发、会话级队列与全局信号量三块强耦合；是否在波次内再拆=否 |
| T3 | 会话：SQLite+JSONL、schema 版本与迁移 | T0a, T0b | **done** | 主 Agent | 主 Agent | **[#75](https://github.com/soxbot/soxbot-core/issues/75)** | 分支已删；合并 **75b2872**（--no-ff）；5 模块 / 61 单测 / 覆盖率 95.89% | `core/session` | critical: true |
| T4 | 指令装配 + 发现规则 + `/view-prompt` | T3 | **done** | 主 Agent | 主 Agent | **[#76](https://github.com/soxbot/soxbot-core/issues/76)** | 分支已删；合并 **6ad8393**（--no-ff）；4 模块 / 80 单测 / 覆盖率 96.19% | `core/prompt` | critical: true |
| T5 | Provider（云 + 本地 llama.cpp） | T0a | **done** | 主 Agent | 主 Agent | **[#77](https://github.com/soxbot/soxbot-core/issues/77)** | 分支已删；合并 **a166926**（--no-ff）；5 模块 / +39 测试（core 100 全绿）/ 覆盖率 95.95% | `core/provider` | — |
| T6 | 工具与路径沙箱 + 审批钩子 | T0a | **done** | 主 Agent | 主 Agent | **[#78](https://github.com/soxbot/soxbot-core/issues/78)** | 分支已删；合并 **3a0f6bb**（--no-ff）；host 侧接线属 T8（裁定①）；+60 测试（core 160 全绿）/ 覆盖率 95.66% | `core/tools` | — |
| T7 | TUI 7 态 + 流式 + **排队一行提示** + 用量一行 | T1, T2 | **done** | 主 Agent | 主 Agent | **[#79](https://github.com/soxbot/soxbot-core/issues/79)** | 分支已删；合并 **faee3da**（--no-ff）；+27 测试（shell-tui）/ 覆盖率 95.61%；粒度例外未动用（单会话完成） | `shell-tui` | 粒度例外：>1 次 coder 会话；理由=7 态机 / 流式渲染 / 排队提示 / 用量一行共用同一渲染循环；是否在波次内再拆=否 |
| T8 | 审批（交互 + 非交互 `-a`） | T6, T7 | **done** | 主 Agent | 主 Agent | **[#80](https://github.com/soxbot/soxbot-core/issues/80)** | 分支已删；合并 **2b2b3db**（--no-ff）；+10 测试；真机 y/a/n → T13；CLI flag 接线 → T9 | 审批闭环 | — |
| T9 | CLI 面与 `--init` | T2, T7, T8 | **done** | 主 Agent | 主 Agent | **[#81](https://github.com/soxbot/soxbot-core/issues/81)** | 分支已删；合并 **8555fab**（--no-ff）；+17 测试（cli）/ 覆盖率 95.11%；白名单 7→8 边（cli→shell-tui）；真机 TUI 走查 → T13；粒度例外未动用 | `cli` crate | 粒度例外：>1 次 coder 会话；理由=CLI 面与 `--init` 幂等向导共用同一入口；是否在波次内再拆=否 |
| T12 | ★ agent 执行循环与 Run 状态机 | T4, T5, T6 | **done** | 主 Agent | test-acceptor | **[#82](https://github.com/soxbot/soxbot-core/issues/82)** | 分支已删；合并 **68710b8**（--no-ff）；+23 测试（core 188）/ 覆盖率 95.30%；粒度例外未动用；验收角色按业主轻轨裁定自验（test-acceptor 未动用） | `core/agent` | critical: true；粒度例外：>1 次 coder 会话；理由=装配→provider→工具→迭代→交付的单循环，拆开无法独立验证；是否在波次内再拆=否 |
| T10 | 最小交付契约（成功 + 失败） | T12 | **done** | 主 Agent | 主 Agent | **[#83](https://github.com/soxbot/soxbot-core/issues/83)** | 分支已删；合并 **bc3e92d**（--no-ff）；+11 测试（工作区 363）/ 覆盖率 95.19%；-p 真执行全通 | 交付输出 | critical: true |
| T11 | 门禁落地（§4.11 规格） | 贯穿 | **done** | 主 Agent | 主 Agent | **[#84](https://github.com/soxbot/soxbot-core/issues/84)**（波次 4 子 Issue 已兑现） | 分支已删；合并 **69b7918**（--no-ff）；+6 测试（工作区 366）/ Run 级测量 3 项 + AC-9 机械核验 + gate 7/0/3 | `tests/` + 脚本 | 贯穿（gating T13）；粒度例外：>1 次 coder 会话；理由=门禁 harness 五类脚本与报告共用同一测量规格；是否在波次内再拆=否 |
| T13 | 端到端验收（独立执行） | T1–T12 | **done（可本地部分）** | test-acceptor | 业主 | **[#85](https://github.com/soxbot/soxbot-core/issues/85)** | 分支已删；合并 **f889609**（--no-ff）；gate **10/0/0**；30s 全样本缺口=0（bench/evidence）；真机/真云执行 → 验收批次（手册 docs/design/e2e-walkthrough.md） | 验收报告 + README | critical: true |
| T14 | 门禁证据落文档：SP1/SP5 的实测结论与测量方法写入对应 ADR / docs（`adr-012` 决策 1 要求） | T11 | **done** | 主 Agent | issue-reviewer | **[#86](https://github.com/soxbot/soxbot-core/issues/86)** | 分支已删；合并 **5f4f773**（--no-ff）；adr-012 v6「M1a 实测证据」节 + adr-003/005 待验证收口 | 证据段落 | — |

**列语义（写死）**：

- **`负责人`** = **实现者**（取值仅限 `主 Agent` / `coder`；**T13 例外**：其产出是验收报告，负责人为 `test-acceptor`）；
- **`验收人`** = **任务级验收者**（`!= S6 的独立验收官`；S6 由 `test-acceptor` 对**整个 Issue** 独立执行）；
- **`备注`** = `critical: true`（关键路径，集合写死 = 实算最长链 `{T0a, T0b, T3, T4, T12, T10, T13}`，共 7 项）、
  `粒度例外：>1 次 coder 会话；理由=<…>；是否在波次内再拆=<是/否>`（集合写死 = `{T1, T2, T7, T9, T11, T12}`）、
  以及 T11 专属的 `贯穿（gating T13）`（**不并入 CP 集合**）。

> **波次与子 Issue 创建策略**：**每波开工前才创建该波子 Issue**（R7：不允许孤儿）。Epic 关闭时序 = 全部子 Issue 终态后才可关。
>
> **状态枚举**（来自 `docs/agents/task-tracking.md §2`）：`todo` / `in_progress` / `blocked` / `review` / `done`。
> **创建时机**：波次开工时创建该波全部子 Issue；任务完成只解除下游依赖阻塞。

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
| ---- | ---- | ---------- | ---------- | ------ | ------ |
| AC-1 | TC-AC1-1~6 | 真机 | T2 | **done**（#74；#75 补 E5 恢复语义：recover ⇒ interrupted 且 session.get 可见）
| AC-2 | TC-AC2-1~5（含 conformance C-1~C-6） | 协议一致性 / 性能 | T1, T2, T11, T13 | **done**（T1 帧层 perf + #84 Run 级测量：首事件<30ms/吞吐缺口=0/取消≤100ms + #85 30s 全样本 30000 events 缺口=0，bench/evidence） | |
| AC-3 | TC-AC3-1~4 | 集成 / 功能 / 单元 | T3, T4 | **done**（#75 TC-AC3-1 + #76 TC-AC3-2/3/4：黄金前缀快照 / 发现规则 / 能力变体；`/view-prompt` 命令接线属 T7） | |
| AC-4 | TC-AC4-1~5 | e2e / 功能 | T5 | **core 侧 done**（#77：models.json/R13/能力校验 TC-AC4-4~5 语义/流式+mock 全链路）；TC-AC4-1/2 e2e → T13；TC-AC4-3 `/model` → T7 | |
| AC-5 | TC-AC5-1~5 | 功能 / 安全 | T6, T8 | **core 侧 done**（#78：TC-AC5-1/2/4/5 语义全落地 + TC-AC5-3 trait 语义；交互弹窗与 `-a` CLI 装配 → T8） | |
| AC-6 | TC-AC6-1~2 | 真机 | T7 | **核心侧 done**（#79：7 态迁移表 + 7 态文案互异 + Esc 级联取消机测代理）；**真机走查 → T13 验收批次**（手册就绪 docs/design/e2e-walkthrough.md，#85） | |
| AC-7 | TC-AC7-1~4 | 功能 / e2e / 真机 | T9 | **装配侧 done**（#81：TC-AC7-1 幂等二进制级 ✓；TC-AC7-3 装配侧 exit 3 诚实声明；TC-AC7-4 bootstrap 机测代理）；TC-AC7-2「可用」e2e 用例就绪（tests/e2e/，scripts/e2e.sh --real）+ 真机 TUI → 验收批次 | |
| AC-8 | TC-AC8-1~2 | 功能 | T10, T12 | **done**（#82 原料 + #83 契约：成功/失败/取消均 3 项齐全；TC-AC8-2 已产出产物保留断言 ✅） | |
| AC-9 | TC-AC9-1~2 | 功能 | T11 | **done**（#84：coverage 报告落盘断言 + 映射矩阵机械核验含负例自检） | |
| AC-10 | TC-AC10-1 | 冒烟 | T11, T13 | **done（脚本+断言点齐备）**（#85：smoke.sh 五断言 + --real 真执行 → 验收批次，5 分钟预算） | |
| AC-11 | TC-AC11-1~3 | 功能 | T2, T7 | **done**（#74，任务计数/排队/取消语义；T7 承接 UI 呈现）
| AC-12 | TC-AC12-1 | 功能 | T7 | **done**（#79 渲染 + #82 数据源：Usage 事件随轮次上报估算用量） | |
| §4.9 边界 | TC-F11-1~6 | 功能 | 多任务 | **done**（#85 归位：1=C-2 别名 tc_f11_1 + 2/3/4 改名 + 5 已在 + 6 新增图结构测试） | |

**合计**：12 个 AC、46 条 TC（含 TC-F11×6）。

## 5. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
| ------ | ------ | ------ | ------ | -------- | -------- |
| 2026-09-13 | S4 门禁落地 | 骨架未建（T0a） | 待执行 | - | 主 Agent |
| 2026-09-14 | 台账收口（#35） | `bash scripts/check-task-ledger.sh`（--online） | **PASS**（passed=13 failed=0） | 不适用（本 Issue 无生产代码） | 主 Agent |
| 2026-09-14 | 台账收口（#35） | `bash scripts/negative-tests.sh` | **PASS**（passed=106 failed=0；含 TC-Y-1~13） | 不适用 | 主 Agent |
| 2026-09-14 | 台账收口（#35） | `bash scripts/check-standard-drift.sh` | rc=0（AC-Y-12 不劣化） | 不适用 | 主 Agent |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| S2 issue-reviewer（第 1 轮） | glm-5.3 | 需修改：3 blocker / 14 major / 4 minor / 2 nit | [#issuecomment-5649798530](https://github.com/soxbot/soxbot-core/issues/3#issuecomment-5649798530) |
| S2 issue-reviewer（第 2 轮） | glm-5.3 | 需修改：0 blocker / 1 major / 5 minor / 3 nit（R1 已补） | [#issuecomment-5649823627](https://github.com/soxbot/soxbot-core/issues/3#issuecomment-5649823627) |
| S3 业主批准 | 业主 | ✅ **批准**（7 项 A + 2 项 B，含立案自查清单与覆盖率排除清单） | [#issuecomment-5649829575](https://github.com/soxbot/soxbot-core/issues/3#issuecomment-5649829575) |
| S6 验收测试 | test-acceptor | - | |
| S7 PR 评审 | pr-reviewer | - | |

## 7. 评分台账

- 基线分：100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| — | — | 无扣分事件 | 0 | 主 Agent |

- 覆盖率门槛：见 **§9**（行 ≥95% / 分支 ≥90%，含 `nightly` / `stable` 限定）。

**覆盖率排除清单（★ 登记，`docs/agents/testing-gates.md §2` 要求）**

| 排除项 | 理由 |
| -------- | ------ |
| `protocol` 的 protobuf **生成绑定**（prost 产物） | 生成代码，非手写逻辑；纳入统计会使数字失真 |
| `#[derive(...)]` 宏展开产物 | 同上 |
| 平台样板（如 CLI 参数解析的纯声明部分） | 无独立逻辑；其行为由端到端用例覆盖 |

> 排除项一经业主确认即**锁定**；新增排除必须重新申请（R6 红线：不得为达标而临时扩大排除）。
>
## 8. 变更日志

| 时间 | 变更 | 原因 |
| ------ | ------ | ------ |
| 2026-09-13 | 立案（S1） | 业主选择方案 A：立案 M1a Epic 并拆子 Issue |
| 2026-09-13 | S2 第 1 轮评审 → 修订 v2 | 3 blocker / 14 major / 4 minor / 2 nit |
| 2026-09-13 | S2 第 2 轮复核 → 修订 v3 | 0 blocker / 1 major / 5 minor / 3 nit |
| 2026-09-13 | S3 业主批准；建立本任务文档（S4） | 进入 S4 门禁与任务拆分 |
| 2026-09-13 | 流程补充：`issue-guide §10 立案自查清单`（业主批准） | 同类 blocker 连续三次复发的固化措施 |
| 2026-09-13 | 子 Issue #4（T0a）S2 两轮通过（第 2 轮**干净**）→ 业主 S3 批准 | 波次 1 首项开工 |
| 2026-09-14 | **任务台账收口（#35）**：正文 §6/§6.1/§6.2/§8 退役为引用；台账 §3 列语义（10 列）/状态/承载/门槛收口；新增判定脚本与负例 | 业主裁定 R-b=A（载体原则）；审计发现 M2/M3/M4 等 |
| 2026-09-14 | **#3 S0 讨论 + T1 立案（S1）**：环境事实重核（§12.1，订正 Xcode/nightly）；T1 子 Issue **#67** 立案（8 AC / 20 TC / 8 TT） | 业主"开始 #3"⇒ 采纳 S0 五项建议（范围原样 / wave1={T1,T2} / 本地 provider 不阻塞 / 一任务一 Issue / 门禁 T1 起用） |
| 2026-09-17 | **T1 闭合**：子 Issue **#67** 走完 S0→S8（S6 **B/89**、S7 **APPROVE**），squash 合并 **`74f53e2`**（PR #68）；协议契约（IDL/帧/协商/conformance + 覆盖率 行 99.38%/分支 100%）落地 | 波次 1 首项完成 ⇒ 下一步 **T2 Runtime** |

## 9. 已确认的关键门槛（业主 S3 批准）

| 项 | 值 |
| ---- | ----- |
| SP1 口径 | M1a 以 Rust↔Rust 实测过阈值；跨语言 → M2 前 |
| 本地 provider | llama.cpp 0.3.0（已装）+ `~/models/Qwen3.6-35B-…Q5_K_M.gguf` |
| 云 provider | jingyuan（`$JINGYUAN_API_KEY`） |
| 非交互审批 | `-a/--approve` 进 M1a；`-p` 默认 `deny-bash` |
| 交付契约口径 | M1a = 3 项（结论 / 产物路径 / 未完成与风险） |
| 覆盖率 | 行 ≥95%（**stable 工具链**）；分支 ≥90%（**仅 `gate.sh coverage` 门禁、固定日期 nightly**，见 Issue #4 S3 裁定 A）；不豁免 |
| 覆盖率排除清单（**已锁定**） | protobuf 生成绑定 / derive 产物 / 平台样板；**新增需重新申请** |
| 立案自查清单 | 强制（`issue-guide §10`） |

## 10. 迁移落点（自 Epic #3 正文退役）

### 10.1 需回写的文档（原正文 §6.2，F16）

| 文档 | 变更 |
|------|------|
| **ADR-012** | 登记 **M1 内部拆为 M1a/M1b/M1c**（ADR-014 已把 A 判为第一期必须；本次仅细化 M1 内部）；并记录 SP5 的分期（前缀稳定→M1a；cache hit 量化→M1b） |
| **cli-surface.md** | 标注 M1a 子集边界（§2.3 已列）；`-a/--approve` 提前到 M1a |

### 10.2 Checklist（原正文 §8）

- [ ] T0a workspace 与 crate 骨架
- [ ] **T0b 会话状态内存模型 ADR（独立评审通过）**
- [ ] T1 协议与帧 + conformance C-1~C-6
- [ ] T2 Runtime 生命周期与单实例（含 stale/attach/恢复语义）
- [ ] T3 会话与持久化（含 schema 版本与迁移）
- [ ] T4 指令装配 + 上下文文件发现规则 + `/view-prompt`
- [ ] T5 Provider（云 + 本地 llama.cpp）
- [ ] T6 工具与路径沙箱（含 bash 边界声明）
- [ ] T7 TUI 7 态 + 用量一行
- [ ] T8 审批（交互 + 非交互 `-a`）
- [ ] T9 CLI 面与 `--init`
- [ ] **T12 agent 执行循环与 Run 状态机**
- [ ] T10 最小交付契约（成功 + 失败）
- [ ] T11 门禁落地（§4.11 规格）
- [ ] T13 端到端验收（`test-acceptor` 独立执行）
- [ ] 覆盖率达标（行 95% / 分支 90%）+ 排除清单已确认
- [ ] 文档回写（ADR-012、cli-surface）
- [ ] issue-reviewer 评审通过（glm-5.3，含复核）
- [ ] 业主批准（S3）
- [ ] 验收评级 ≥ B
- [ ] PR 评审干净
- [ ] **全部子 Issue 终态后关闭本 Epic（R7）**

## 11. 评审 findings 处置记录

### 11.1 第 1 轮（glm-5.3）

| # | 级别 | 处置 |
| --- | ------ | ------ |
| F1 | **blocker** | ✅ 已消解：新增 **§4.11 门禁测量规格**（harness = 合成事件源 + 单调时钟 + 落盘；每指标给定样本量/warmup/统计口径/判定式；传输矩阵 = stdio + UDS；"无残留任务"用 `debug.tasks` 活动任务数=0 机械判定；"无丢失"用序号连续性断言）+ **§4.2 conformance 用例清单 C-1~C-6** |
| F2 | **blocker** | ✅ 已消解：附录登记实测环境——**本地 = llama.cpp 0.3.0（已装）+ `~/models/Qwen3.6-35B-...Q5_K_M.gguf`（已就位）**，**云 = jingyuan（`JINGYUAN_API_KEY` 已设置）**；"新增前置"改为对应条目，AC-4 可执行 |
| F3 | **blocker** | ✅ 已消解：新增 **§4.12 非交互审批语义**——`-a/--approve` 提前进 M1a；`-p` 默认策略 `deny-bash`（拒绝后换方案并写入交付契约第 3 项，**不静默绕过**）；冒烟脚本用 `-a` 并在报告声明；补 TC-AC5-4/5 |
| F4 | major | ✅ 已消解：§4.4 增**上下文文件发现规则表**（文件集/搜索范围/优先级/缺失行为/长度上限）+ TC-AC3-3；TC-AC3-2 改**黄金前缀 byte-identical 快照**；`/view-prompt` 纳入斜杠子集 |
| F5 | major | ✅ 已消解：§4.4 增加**能力变体模拟测试**（同 schema + 不同 Capabilities → 工具定义段 byte-identical）；显式声明 **SP5 在 M1a 的可判定子集 = 前缀稳定，cache hit 量化 → M1b**，并回写 ADR-012 |
| F6 | major | ✅ 已消解：§4.2 新增**预留表**（`orchestration` 字段 / `agent.*` 事件定义与透传 / **未知事件类型语义**（conformance C-4）/ 事件流落盘 + `events.resume` 预留 / 单节点图结构）+ TC-F11-6 结构测试 |
| F7 | major | ✅ 已消解：§4.3 增**边缘语义表**（flock 选型 + stale 判定 + attach 重试窗口 3s/100ms + **恢复语义 = 会话可恢复、Run 不自动续跑** + status 含活动任务数）+ TC-AC1-2 改为第二客户端 attach、新增 TC-AC1-5/6 |
| F8 | major | ✅ 已消解：新增 **AC-11 多会话并存** + TC-AC11-1/2/3；`concurrency.*` 配置键进 §4.10 schema；AC-1 的 status 增"活动任务数" |
| F9 | major | ✅ 已消解：§4.6 增**安全边界声明**——bash **不受路径沙箱约束、审批是唯一闸门**（M1b 再加越界检测），并入 §7 风险表（高/中） |
| F10 | major | ✅ 已消解：新增 **§4.10 数据模型与迁移**（SQLite+JSONL、`schema_version`、N-1 兼容规则、迁移 + 备份 + 回滚 + 导出兜底、落盘时机）+ `config.json` 的 M1a 子集 schema + TC-F11-4 |
| F11 | major | ✅ 已消解：补 6 类失败路径用例（TC-F11-1~6）与 TC-AC4-5、TC-AC7-2、TC-AC11-2/3；§4.11 明确 `--init` 的"可用"判据与**冒烟断言点 + 所用模型 + 5 分钟预算** |
| F12 | major | ✅ 已消解：§8 增**覆盖率排除清单**（protobuf 生成绑定 / derive 产物 / 平台样板）及理由，并声明"一经确认即锁定，新增需重新申请" |
| F13 | major | ✅ 已消解：T0 拆为 **T0a（骨架）+ T0b（会话状态内存模型 ADR）**；T0b 产出**新 ADR**（候选对比 + 选定标准 + 最小原型证据），验收人 = **独立评审**，并入 Checklist 独立项与波次 1 |
| F14 | major | ✅ 已消解：新增 **T12「agent 执行循环与 Run 状态机」**（装配→provider→工具→迭代→交付；取消级联；异常汇聚），依赖 T4/T5/T6，验收人 `test-acceptor`；并补 **§6.1 Task↔子 Issue 映射 + 子 Issue 独立走完整流程 + Epic 关闭时序** |
| F15 | major | ✅ 已消解：§4.7 统一 **7 态**（含 `producing`），明确 `queued`/`waiting-input` 推迟到 M1b；AC-6 与图一致；TC-AC6-1 按 7 态走查 |
| F16 | major | ✅ 已消解：新增 **§6.2 需回写文档**，登记 ADR-012 的 M1a/M1b/M1c 与 SP5 分期；本 Issue 引用之 |
| F17 | minor | ✅ 已消解：§0/§1 措辞改为"查代码/改文件/跑命令"；§2.2 显式把 `web`/`fetch` 归 M1b |
| F18 | minor | ✅ 已消解：§4.5 明确 **M1a 凭据仅 `$ENV_VAR`**，keychain → M1b（§2.2 亦列） |
| F19 | minor | ✅ 已消解：§7 增**体量/工期风险**（引 ADR-001 的 ~105,700 行实测）、**TUI CJK 宽度与 resize 风险**；新增 **§4.13 结构化日志**（JSONL、位置、轮转、脱敏）+ TC-F11-5 |
| F20 | minor | ✅ 已消解：新增 **§2.3 M1a 相对 cli-surface 的子集声明**（逐项列出含/不含与归属期次） |
| N1 | nit | ✅ 已消解：§4.12 统一审批键为 **y/a/n**，并声明 M1a 不含 `e`（→M1b） |
| N2 | nit | ✅ 已消解：§3 AC 表改为 **Given / When / Then** 结构 |

### 11.2 第 2 轮针对性复核（glm-5.3）处置

| # | 级别 | 处置 |
| --- | ------ | ------ |
| R1 | **major** | ✅ 已消解：新增 **TC-AC3-4**（同一 schema + 两组不同 `Capabilities` 过滤 → **工具定义段 byte-identical**），并在 AC-3 判据中引用——SP5 在 M1a 的判定部分（ADR-012 v3 登记为"M1a 可判定"）现在有门禁证据 |
| R2 | minor | ✅ 已消解：TC-AC5-4/5 的"对应 AC"由 `AC-5/AC-12` 更正为 **`AC-5/AC-7`**（与用例内容一致） |
| R3 | minor | ✅ 已消解：§4.10 回滚行的兜底导出改用 **`--export <in> [out]`**（pi 既有参数，`cli-surface §6`）——**不新增 CLI 子命令**，与 scope 铁律一致 |
| R4 | minor | ✅ 已消解：§4.2 的 **C-6 定值帧上限 = 4 MiB**，期望改为可机械判定 |
| R5 | minor | ✅ 已消解：`core-usage.md §4` 增**状态分期注记**（M1a = 7 态；queued/waiting-input → M1b）——文档侧已提交 |
| N1 | nit | ✅ 已消解：§1 目标 3 措辞更正为"**本地/局域网 provider**" |
| N2 | nit | ✅ 已消解：§2.3 的 runtime 行补 **start**（五子命令） |
| N3 | nit | ✅ 已消解：§4.3 状态图对 `attaching → running` 加注释（**此处 running 指客户端就绪**，与 runtime 的 running 区分） |

## 12. 环境事实（实测，2026-09-13）

| 项 | 值 |
| ---- | ----- |
| 系统 | macOS 26.6.2（M5 Max / 18 核 / 128GB） |
| Rust | rustc / cargo 1.96.0 |
| 其他 | Xcode 26.6 / Swift 6.3.3 / Homebrew 6.0.21 —— ⚠️ **2026-09-14 重核发现不准**（当前仅 CommandLineTools，见 §12.1） |
| **本地推理栈** | **llama.cpp 0.3.0**（`/opt/homebrew/bin/llama-server` 等全套） |
| **本地模型** | `~/models/Qwen3.6-35B-Claude-4.7/Qwen3.6-35B-A3B-Claude-4.7-Opus-Reasoning-Distilled.Q5_K_M.gguf` |
| **云 provider** | **jingyuan**（`JINGYUAN_API_KEY` 已设置，经 `$ENV_VAR` 注入） |
| 凭据策略 | M1a 仅 `$ENV_VAR`（禁明文，R13）；keychain → M1b |
| 已有 | Developer ID 证书（`OneDotNet LtD (3P689D2R6H)`）；公证凭据缺失（不影响本期） |
| **本 Issue 新增前置** | **无**——本地栈与模型已就位、云 key 已设置，无需新装任何东西 |

### 12.1 重核（2026-09-14；Epic #3 S0 要求"S4 前须重核 §12"）

| 项 | §12（2026-09-13） | **今日实测（2026-09-14）** | 判定 |
| ---- | ---- | ---- | ---- |
| 系统 | macOS 26.6.2 / M5 Max / 18 核 | 26.6.2 / Apple M5 Max / 18 核 | ✅ 一致 |
| Rust | 1.96.0 | rustc/cargo 1.96.0；rust-toolchain.toml pin 1.96.0 + rustfmt/clippy/llvm-tools-preview | ✅ 一致（且已 pin） |
| **Xcode** | Xcode 26.6 / Swift 6.3.3 | **xcode-select -p = /Library/Developer/CommandLineTools；xcodebuild 报 "requires Xcode"** | ⚠️ **§12 不准**（仅 CLT）：**M1a 无影响**（纯 Rust，无 Swift 目标）；**M2 起（原生 UI）必须补装 Xcode** |
| 本地推理栈 | llama.cpp 0.3.0 | ✅ /opt/homebrew/bin/llama-server → Cellar/llama.cpp/0.3.0 | ✅ 一致 |
| 本地模型 | ~/models/Qwen3.6-35B-….Q5_K_M.gguf | ✅ 存在（**23 GB**） | ✅ 一致 |
| 云 provider | jingyuan（key 已设） | ✅ JINGYUAN_API_KEY 已设（68 字符） | ✅ 一致 |
| **固定日期 nightly** | §12 未记录 | **未安装**（rustup 仅 stable/1.96.0）；cargo-llvm-cov 已装 | ⚠️ **分支覆盖率门禁（≥90 百分比）的硬前置** ⇒ 列为 **T1 交付项**（Epic §3 T1 行原文已含"固定日期 nightly 的安装与版本记录"） |
| 仓库起点 | — | workspace 6 crate（13 个 .rs / 439 行骨架）；tests/ 仅占位 README；gate.sh **9 项**（EXPECTED_GATE_COUNT=9 自校验）；drift OK | ✅ T1/T2 起点就绪 |

**⇒ 结论**：**无阻塞项**；两处需订正（Xcode、nightly），其中 nightly 已并入 **T1 的交付范围**（见 Issue #67 §9）。
