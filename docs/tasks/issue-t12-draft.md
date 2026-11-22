# T12 Epic 草案：daemon Run 通道——Session* 面 + RunStart 执行核 + 事件回流（R2-1）

> 类型：Epic（feature(runtime)）。对应 roadmap 第二轮 R2-1；后续 R2-2（CLI-8）/ R2-3（M7 `/attach`）另行立案。
> 立案日期：2026-11-30。评审：S2 =【业主代行 / issue-reviewer 待补】；S3 =【业主批准待补】。

## 1. 背景与动机

daemon（`runtime/src/server.rs`）是「agent core」故事的关键一环，但当前**起了却不能跑 Run**：

- **protocol 层红利**：`Run*` 消息族当年已预留且现成——`SessionCreate/List/Get/Resume`（client.proto:23–47）、`RunStart`（含 `Orchestration` 预留位）、`RunCancel`（**已在位**：#101 ★T5 路由回执）、`RunStateChanged` / `SessionMessageDelta` / `ToolCallStarted` 等服务端事件流消息齐备；`RunAsk` 有 capability 协商防呆（旧端解码 body=None 静默丢帧 ⇒ 禁发）。
- **runtime 主断链**：#171/#101 已承接 `RunSteer` / `RunFollowUp` / `QueueClear` / `GetState` / `GetMessages` / `SessionFork/Tree/Import` / `RunCancel` 路由（精确到 server.rs:321–563），但 **`SessionCreate/List/Get/Resume` 四请求 + `RunStart` 执行核 + 事件回流**仍走 server.rs:565–569 的结构化 `UNSUPPORTED` 臂；:2176 留痕「daemon run 执行体属 T12 欠账，另案」。
- **CLI 断链**：`--runtime` / `--runtime-url` 零旗面（业主裁定 (b) 2026-10-05：「不留一半可用的假旗面」，整件后置 T12；cli-surface.md §6.1）。
- **下游全线等待**：CLI-8 旗面、M7 `/attach`（跨设备监看）、GUI attach（ADR-042 M4）全压在本 Epic 上。

## 2. 范围（In / Out）

**In**：
1. `SessionCreate` / `SessionList` / `SessionGet` / `SessionResume` 四请求的路由承接（复用 `SessionStore`，对齐 #171 T2 状态族先例）。
2. `RunStart` 执行核：复用 `AgentLoop` 管线（含 `RunGate` 并发闸、审批闸门、journal 落盘），跑一次完整 Run。
3. 事件回流：`RunStateChanged` / `SessionMessageDelta` / `ToolCallStarted/Finished` 等服务端事件经事件流下发。
4. 审批回流闭环：执行核 ask 档 → `RunAsk` 下发 → `ApprovalAnswer` 上行 → 执行核续跑；断线/超时 fail-closed。
5. daemon 并发模型：**首版单会话串行**（`RunGate` 已有闸门语义），多 Run 并行后置。

**Out（另行立案 / 后置）**：
- CLI-8 旗面与 attach 客户端（R2-2）；
- M7 `/attach` TUI 侧（R2-3）；
- 多 Run 并行 / 跨会话并发调度；
- `EventsResume`（事件续传）——M3 承接，本 Epic 只保证事件流不丢语义（结构化 UNSUPPORTED 保持）；
- #172 契约文档 `Run*` 族补全（R2-4）。

## 3. AC（验收标准）

- **AC-1**：`SessionCreate` 经 daemon 真建会话（`SessionStore` 落盘可查），`SessionList/Get/Resume` 对齐进程内语义（列表含 archived 过滤、Get 返回 meta、Resume 返回会话态）。
- **AC-2**：`RunStart` 经 daemon 真跑一次 Run：goal 经 `AgentLoop` 完整执行，journal 落盘，结束态经 `RunStateChanged(Succeeded/Failed)` 回流。
- **AC-3**：事件回流——Run 期间 agent 事件（delta / tool call / state change）按服务端事件流下发，seq 单调；客户端断线重连前的语义由既有 `EventsResume` UNSUPPORTED 显式拒绝兜底（不静默丢）。
- **AC-4**：审批闭环——ask 档下执行核阻塞等 UI 应答的形态在 daemon 侧等价成立：`RunAsk` 下发 → `ApprovalAnswer` 上行 → 放行/拒绝生效；**应答超时或连接断 ⇒ fail-closed 拒绝**（distinct reason，不冒充用户拒绝——沿用 codemode T2 `PendingGate` 语义先例）。
- **AC-5**：并发闸门——`RunGate` 语义保持：超并发 ⇒ 排队；`RunCancel` 未知 id ⇒ 结构化 Unsupported（既有钉板不回归）。
- **AC-6**：零配置不变——不配置/不连 daemon 的单机路径逐字节不变（现有 736 core 测试 + daemon 测试不回归）。
- **AC-7**：诚实降级——未承接的消息保持结构化 `UNSUPPORTED`（无 `_ =>` 兜底原则不破坏），新增承接项逐一移出 UNSUPPORTED 臂并有路由测试。

## 4. 设计要点（侦察后收敛）

1. **路由接线**：server.rs `handle_request` 的纯函数路由扩臂——四个 Session 请求臂复用 `SessionStore`（`meta_to_wire` 同源）；`RunStart` 臂注入执行核。
2. **执行核形态**：`RunStart` → 经 `RunGate` 取 permit → spawn tokio task 跑 `AgentLoop`（runtime 已是 tokio 侧，与 core 的无 tokio 不冲突——**执行核在 runtime 层组装**）→ 事件经 channel 回流到服务端事件流。参考既有 `crate::run` 模块的 Run 驱动面。
3. **审批桥**：core 的 `ApprovalGate` trait 已有同步 ask 档；daemon 侧实现一个 **`RpcApprovalGate`**（实现 `ApprovalGate`：ask 时经 channel 向事件流发 `RunAsk`，然后阻塞等 `ApprovalAnswer` 上行——与 TUI 的 mpsc 阻塞桥同构；断线/超时 ⇒ `Decision::Deny`）。
4. **事件 seq**：服务端事件流已有 `EventSeq` 盖章机制（negotiate.rs:589 判例），回流事件沿用同源盖章。
5. **测试编号**：`TC-DR`（已核空闲：docs/ 全库 0 命中）；形式：单测（路由臂）+ 集成（真 socket 端到端：握手 → SessionCreate → RunStart → 事件回流 → RunStateChanged 终态）。

## 5. 任务拆分（T1–T5）

- **T1**：Session* 四请求路由承接（SessionStore 接线 + 路由测试 + UNSUPPORTED 臂收缩）。
- **T2**：RunStart 执行核（RunGate + AgentLoop 管线组装 + RunStateChanged 终态回流）。
- **T3**：事件回流通道（delta / tool call 事件 + EventSeq 盖章 + 断线 fail-closed 语义）。
- **T4**：审批闭环（`RpcApprovalGate` + `RunAsk`/`ApprovalAnswer` 往返 + 超时/断线 fail-closed 钉板）。
- **T5**：端到端集成（真 socket 全链路）+ 文档（cli-surface.md §6.1 状态更新 + fastlane 记账 + ADR 若有架构决定则补）。

## 6. 风险与缓解

| 风险 | 缓解 |
| --- | --- |
| 执行核 spawn 后 RunGate permit 泄漏（panic/断连） | permit 生命周期绑定 task join；cancel 路径已有 #101 钉板 |
| `RunAsk` 下发后客户端永不应答 ⇒ 执行核挂死 | AC-4 超时 fail-closed（超时值进配置，默认 120s，登记 i18n 键） |
| 事件回流与 journal 序列不一致 | EventSeq 与 journal seq 同源（单一真源），钉板断言单调性 |
| 零配置路径回归 | AC-6 钉板：daemon 不启动时 core/runtime 全量测试逐字节不变 |

## 7. 覆盖率口径

轻轨口径（有对应测试 + 不下降）；本 Epic 落在 runtime crate，随发布门恢复 95%/90% 硬阈值（R2-4 发布门验收）。
