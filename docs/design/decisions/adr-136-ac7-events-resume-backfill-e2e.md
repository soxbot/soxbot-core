# ADR-136：#232 AC-7 第三句达成——重开客户端经 `EventsResume` 补齐（+ `is_rpc_reply` 真缺陷）

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232（执行核统一）· ADR-135（M4 起点）· ADR-132（M3 投影）

## 1. 背景

AC-7 原文（Issue #232 §3）：

> 另起一个 TUI 并跑一轮对话，随后杀掉 TUI 进程 ⇒ 该 run 在 daemon 进程内执行；
> 杀 TUI 后 run 继续到终态；**重开 TUI 能 `EventsResume` 补齐**。

前两句已由 `case-tc-ac7-3-kill-tui-run-continues.sh` 实测。第三句此前只有
**单元判据**（假 daemon 驱动 `run_via_protocol` 的重连路径，ADR-135 §4.1）——
缺的是「**真 daemon 侧的历史回放面真的可用**」这条证据。

## 2. 裁定

### 2.1 新增集成判据 `crates/cli/tests/ac7_events_resume_backfill.rs`

真 daemon（子进程 `runtime start`）+ 真协议客户端（`AttachClient`，真 socket 真帧）
+ mock provider（canned SSE，哨兵「回放哨兵」）：

1. 客户端 A 连上 → `SessionCreate` → `RunStart` → **在终态到达前丢弃连接**（= 杀 TUI）；
2. 等 daemon 把该轮跑完（会话 journal 落盘有行）；
3. **重开的客户端 B** 连上，**轮询** `EventsResume{since_seq: 0}` 直到看到终态
   （真实重开场景里那一刻 run 可能还没跑完，所以必须轮询而非一次取完）；
4. 断言四条：
   - `gap_from == 0`（无缺口，回放完整）；
   - 回放**非空**且 `last_seq > 0`（daemon 侧历史保留了那一轮）；
   - 回放里**含该轮终态** `RunStateChanged{Succeeded}`（「补齐」的核心）；
   - 回放里**含该轮正文**（mock 哨兵「回放哨兵」）—— 证明补的是**那一轮**，不是别的；
   - **不丢帧**：回放帧的 `seq` 严格单调递增（无重复、无空洞）。

**为什么「轮询」而不是「一次取完」**：重开 TUI 是随时发生的。那一刻 run 可能还在
跑 —— 于是它要一直补齐（`since_seq` 跟着已收到的最大 seq 前进）。这条测试把这个
真实语义钉住（初版只取一次 ⇒ 实测只拿到 `RunStateChanged{Running}` 一帧）。

### 2.2 顺带修掉一个**真缺陷**：`is_rpc_reply` 把 `BudgetUpdated` 当成 RPC 应答

写这条测试时实测报错：

```
events.resume reply unexpected body: Some(BudgetUpdated(BudgetUpdated { … }))
```

根因：`crates/cli/src/attach.rs::is_rpc_reply` 把 `Body::BudgetUpdated` 列进了
「RPC 应答体」。但 `BudgetUpdated` 是**服务端→客户端的事件**（`negotiate.rs` 的
服务端方向臂，与 `SessionMessageDelta` / `RunStateChanged` 同类）。

后果：`AttachClient::request()` 循环里遇到事件帧会**跳过**，但遇到被误列的
`BudgetUpdated` 就**当成应答返回** ⇒ 调用方拿到一个不是应答的 body ⇒
**真正的应答永远等不到**（本次实测就是 `events_resume` 被一帧预算更新截胡）。

**为什么之前没暴露**：`EventsResume` 是 #232 AC-7 才接的客户端方法；在此之前
`request()` 的调用面（`session_create`/`session_get`/`session_list`）在服务端
通常先回应答再发预算更新，撞不上这个顺序。

**修法**：从 `is_rpc_reply` 里删掉 `BudgetUpdated`，并在注释里写明「方向真源是
`negotiate.rs`，此处与之对齐」。

**判据（反向对照，防恒真）**：`budget_updated_is_an_event_not_an_rpc_reply`
—— 断言 `BudgetUpdated` **不是** RPC 应答，且同族的 `SessionMessageDelta` /
`RunStateChanged` / `ToolCallStarted` / `ApprovalRequested` / `Warning` 也都不是。
它与既有的 `is_rpc_reply_covers_events_resumed_and_m2_replies`（应答都得在）
**两侧互补**：只加应答不删事件 = 恒真，必须两侧都有。

## 3. 结果

- **AC-7 三句全部有真证据**：① 执行核在 daemon 内（`case-tc-ac7-1`）② protocol
  模式 TUI 跑通一轮（`case-tc-ac7-2`）③ 杀 TUI 后 run 继续到终态（`case-tc-ac7-3`）
  ④ **重开客户端经 `EventsResume` 补齐**（本 ADR，`ac7_events_resume_backfill.rs`）。
- `scripts/e2e.sh --self-check` 已登记该用例（缺文件即 fail）。
- 实测：`soxbot-cli` **719 passed**（lib）+ **31 passed**（cli_entry）+ **1 passed**
  （ac7_events_resume_backfill）；`attach::` 7 passed。

## 4. 不做 / 边界（如实记）

- 本条证的是「**重开客户端**能补齐」——用 `AttachClient` 直接驱动协议面，**没有**
  再起一个真 TUI 进程去断言「屏上把回放显示出来」。
  ~~TUI 的显示路径仍走 `replay_session`（读本地 journal），**不消费** `EventsResume`
  的回放批次 —— 这是 M4 主体的一部分，尚未做~~
  → **已做**：真 TUI 进程重开 e2e（ADR-140）；TUI 协议模式**优先**消费 `EventsResume`
  回放批次（`fetch_replay_document`，ADR-141/143）；e2e 断言③「删掉本地 journal 后
  重开仍见正文」把这条钉死。
- `EventsResume` 的历史窗口是 `EventBus::capacity`（内存，容量上限由
  `EventBus::new` 决定）——**窗口滑过之后**重开就补不齐（`gap_from != 0` 的
  fail-closed 路径，已有判据）。跨重启的历史补齐不在本 ADR 范围。
- 被杀那一轮在 TUI 屏上的显示仍未断言（ADR-135 §4 已登记）。

## 5. 遗留（#232 仍 open）

~~本节四条：M4 主体 / M5 / AC-2 / 旧账~~ → **全部已做或已拆出**（2026-12-31 复核）：
- M4 主体 → ADR-141/142/143/145　·　M5 → ADR-138　·　AC-2 → ADR-148（5 → 1）
- `ArtifactCreated` → ADR-147（已接）　·　事件容量 → ADR-137　·　
  `session.delete` → **#233**（待业主裁定）　·　`ArtifactsList` → **#234**
- **#232 已于 2026-12-31 关闭**（AC-3 6/8，两项拆出）。
