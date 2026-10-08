# ADR-026：审批桥——**会话级**「总是允许」与常驻应答通道

- **状态**：accepted（2026-10-08 落地）
- **归属**：业主实测回流（soxbot 交互实测：长任务里 bash 逐条弹窗 + 模型报「用户拒绝了该命令」）
- **上游**：`docs/design/e2e-walkthrough.md` §4.12（审批三选一 `y`/`a`/`n`）、ADR-018/ADR-019（net 外发）、
  `crates/core/src/tools/approval.rs`（`InteractiveGate`）

## 1. 问题（业主实测 + 读码确认）

1. **「本会话总是允许」实际只管一轮**：`runtime::run_once_with_prompt` **每轮**新建
   `InteractiveGate`，其 `always_allow` 是**轮级** `AtomicBool` ⇒ 按 `a` 只对该轮剩余 bash 生效，
   下一条用户消息再问。表现：长任务里「每条命令都要审」。
2. **第二次提问拿不到应答通道**：生产 hook（`cli/src/main.rs`）把 `ans_rx` 用
   `Mutex<Option<Receiver>>::take()` 一次性取走 ⇒ 进程内**第 2 次**审批提问落到 `None` 分支，
   **静默返回 `Deny`**（不弹窗、不问人）⇒ 模型如实报「用户拒绝了该命令」，而用户从未被问。
   ——这是 fail-closed 的**过度拒绝**，且**不可观测**（用户看不到自己被"代拒"）。
3. **按 `a` 后无任何回显**：用户无从知道「以后不再问」还是「只这一次」。

## 2. 口径（本仓自定，登记与 pi 的差异）

1. **`a` = 整个 TUI 会话**（与提示语一致）：置位状态放在**进程级** `ApprovalBridge`
   （`cli/src/tui_session.rs`），由 hook 持有；置位后 hook **直接短路** `AlwaysAllow`，
   **不产生提问往返**（UI 侧零开销）。
2. **应答通道常驻**：`ans_rx` 以 `Arc<Mutex<Receiver>>` 常驻（`Receiver: !Sync` ⇒ 需要 `Mutex`
   方可满足 `PromptHook: Send + Sync`）；`recv()` 持锁，应答从 `ans_tx` 进、不经该锁。
3. **可观测**：按 `a` 即回显一行「审批：本会话后续 bash / 网络外发不再提问（退出重开恢复提问）」。
4. **与 pi 的关系**：pi **不逐条问工具调用**（`docs/security.md`：
   "it does not ask for approval before every tool call"），它的闸门是**项目信任**（`--approve`/
   `defaultProjectTrust`/`/trust`），不是逐命令审批。本 ADR 只把逐条审批做成
   **一次置位、全会话免打扰**；**缺省姿态**随后由业主裁定「对齐 PI」并落
   [ADR-027](adr-027-approval-default-parity-with-pi.md)（缺省 `auto` = 不逐条审批，
   `ask` 成为显式选择）。

## 3. 落地

| 面 | 位置 |
| --- | --- |
| 会话级置位 + 短路 | `cli::tui_session::ApprovalBridge`（`new`/`always_allow`/`decide`） |
| 生产 hook | `cli/src/main.rs`：`bridge.decide(‖ 发问 → 收答)` + 常驻 `Arc<Mutex<Receiver>>` |
| UI 回显 | `cli/src/tui_session.rs` 的 `'a' \| 'A'` 分支（StreamBuffer 一行） |
| 轮级闸门（不变） | `core::tools::approval::InteractiveGate`（`always_allow` 轮级——现在只是**冗余**保险） |

## 4. 验收

| # | 断言 | 测试 |
| --- | --- | --- |
| A1 | `y`/`n` 不置位；`a` 置位 | `tui_session::tests::approval_bridge_is_sticky_across_turns` |
| A2 | 置位后 `decide` **不调用**提问闭包且返回 `AlwaysAllow` | 同上（闭包被调用即置标志、断言未置） |
| A3 | 生产 hook 第 2 次提问仍能收到应答（旧实现 `take()` 一次性） | 读码修复 + `gate all` 全绿；hook 本体在 `main.rs`（覆盖率排除面） |
| A4 | `a` 有可见回显 | 真机 pty 走查（`docs/tasks/owner-walkthrough-tui.md` §4e） |

## 5. 未决

- 缺省是否改为「不问」（对齐 pi）——**已由业主裁定并落地**：见
  [ADR-027](adr-027-approval-default-parity-with-pi.md)（缺省 `auto`）；
- TUI 内 `/approval <auto|ask|deny-bash>` 热切（便于中途改主意）——未实现，按需另立。
