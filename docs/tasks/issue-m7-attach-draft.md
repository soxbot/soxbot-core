# epic(tui): M7 `/attach` —— TUI 跨设备监看接 daemon（R2-3）

- **状态**：已批准（S2 业主代行评审通过 + S3 业主批准，2026-11-23；同 #191~#194 先例）→ 已立案 Issue #195
- **类型**：Epic（R2-3 波次，roadmap 第二轮顺位）
- **日期**：2026-11-23
- **前置**：R2-1（#193 T12 daemon Run 通道 ✅）+ R2-2（#194 CLI-8 旗面与 attach 客户端 ✅）
- **TC 前缀**：`TC-AT`（已核空闲：代码/Issue/文档 0 命中；`TC-M7` 已被 issue-170 覆盖债务占用，故弃用）

## 1. 背景与目标

CLI-8 已把 daemon Run 通道接到 CLI 旗面（`--runtime auto|spawn|attach` + `AttachClient` 全链：握手 → Session 面 → RunStart → 事件泵 → 审批回流）。M7 把同一能力接进 **TUI**：用户在 TUI 会话内 `/attach`，即可实时监看 daemon 端 Run 过程（delta 流 + 工具调用 + 审批问询），`/detach` 回本地会话。

**一句话验收**：TUI 内 `/attach` 连 daemon，实时看到 Run 的 delta 与工具事件渲染进 viewport；`/detach` 无损回本地。

## 2. 范围

**做**：
- `slash.rs`：`SlashAction::Attach` / `SlashAction::Detach` + `COMMANDS` 41 → 42（同步 728 行常量断言与补全测试）
- TUI 分发：`/attach [socket-path]`（无参 = `runtime.sock` 缺省路径）→ 后台线程起 AttachClient 事件泵（`/ask` 判例：后台线程 + `done_tx` 回传主循环）；`/detach` 断开回本地
- **监看视图形态（唯一设计决策点，本案裁定）**：attach 激活期间，daemon 事件流**替换**本地会话渲染源（事件写入独立 `StreamBuffer`，viewport 指向监看缓冲）；`/detach` 恢复本地缓冲，本地会话状态全程不动。不做分屏/画中画（M7 范围外，GUI 承接）
- 审批问询：`ApprovalRequested` ⇒ TUI 提示行 + 按键应答（复用既有审批键位语义），经 `ApprovalAnswer` 回流

**不做**：
- 远程 `host:port` TCP attach（`AttachClient` 现 UnixStream；TCP 传输另立 feature，roadmap 挂起项登记）
- GUI attach（ADR-042 M4 线）
- daemon 侧改动（R2-1 已闭环；若测试暴露缺口按轻轨回补并记账）

## 3. 验收标准（AC）

| # | AC | 验证 |
| --- | --- | --- |
| AC-1 | `/attach` 无 daemon ⇒ fail-loud 回显（诚实降级，AC-7 同款）；本地会话零扰动 | TC-AT-1 |
| AC-2 | `/attach` 成功 ⇒ 监看态：daemon 侧 run 的 delta/tool 事件渲染进 viewport | TC-AT-2 |
| AC-3 | `/detach` ⇒ 断开 + 回本地视图，本地会话状态逐字节不变 | TC-AT-3 |
| AC-4 | 审批问询 ⇒ TUI 应答回流 daemon，run 继续/拒绝语义与 CLI 面一致 | TC-AT-4 |
| AC-5 | 监看中 socket 断开 ⇒ 事件泵收口 + 提示 + 自动回本地（不悬挂） | TC-AT-5 |
| AC-6 | 零配置行为不变：不敲 `/attach` 的 TUI 会话路径与 0.8.0 逐字节一致 | TC-AT-6 |
| AC-7 | 重复 `/attach`（已在监看态）⇒ 幂等提示不重连 | TC-AT-7 |

## 4. 设计要点

- **事件泵**：`AttachClient` 复用（`crates/cli/src/attach.rs`），但 `run()` 的直通打印不适用——TUI 侧新增**监听泵**形态：后台线程 `loop { events.recv() }` → 事件翻译为 TUI 行（delta 追加监看缓冲、ToolCall 状态行、RunStateChanged 终态回传 `done_tx`）；与 `ask_peer` 线程判例同构
- **状态持有**：TUI 主循环持 `Option<AttachWatch>`（client + 监看缓冲 + 线程 join/stop 信号）；`/detach` 与断线收口共用同一清理路径
- **线程边界**：`AttachClient` 的 reader 线程已在内部；TUI 侧只加泵线程，`stop` 用 `std::sync::atomic::AtomicBool` + Drop 兜底（与 `SpawnedDaemon` Drop 纪律同源）
- **协议面零扩帧**（`SessionMessageDelta`/`ToolCallStarted`/`RunStateChanged`/`ApprovalRequested` 全部现成）；若实现中发现缺口，扩帧需 ADR + contract-compat 同提交

## 5. 任务拆分

| Task | 内容 | 测试 |
| --- | --- | --- |
| T1 | slash.rs 扩两命令（枚举 + COMMANDS 42 + parse + as_str + 补全测试同步） | TC-AT-0 |
| T2 | AttachWatch 泵 + TUI 分发接线（attach/detach/幂等/断线收口） | TC-AT-1/2/3/5/7 |
| T3 | 审批问询 TUI 面应答回流 | TC-AT-4 |
| T4 | 端到端（daemon 子进程 + TUI 监看真链）+ cli-surface.md §6.1.1 交叉引用更新 + Epic 收口 | TC-AT-2 e2e |

## 6. 风险

| 风险 | 缓解 |
| --- | --- |
| TUI 主循环 15k+ 行，接线点选错致渲染回归 | AC-6 逐字节钉板 + 监看缓冲与本地缓冲物理隔离 |
| AttachClient 打印语义与 TUI 需求冲突 | 不改 `run()`（CLI 面不动），新增泵形态并行 |
| 事件泵线程泄漏 | Drop 兜底 + TC-AT-5 断线收口钉板 |

## 7. 决策记录

- 监看视图形态裁定：**替换式**（非分屏）——与 2026-11-23 规划讨论结论一致，分屏属 GUI M4 面
- TC 前缀弃 `TC-M7`（issue-170 占用）改 `TC-AT`（§0 留痕）
