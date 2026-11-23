# ADR-048: daemon serve 生产装配（`runtime start` 进入 Run 执行核）

- 状态: accepted
- 日期: 2026-11-22
- 关联: Epic #194（CLI-8 T1）、#193（T12 daemon Run 通道）、ADR-005（daemon 形态）

## 背景与问题

T12（#193）交付了 daemon 侧的 Session*/RunStart/ApprovalAnswer/EventsResume 全部路由承接与执行核（`RunDriverHandle`），但生产 accept 循环（`serve_until_shared_at`）把 `run_driver` 恒传 `None`——执行核只活在测试面。`soxbot runtime start` 取得锁后直接返回，daemon「起了却不能跑 Run」（T12 侦察确认的欠账）。

## 决策

1. **`serve_until_shared_at` 穿引 `run_driver`**（新尾参，`Option<Arc<RunDriverHandle>>`）：accept 循环不再恒 `None`。既有 wait-peer / TUI intercom 调用点显式传 `None`（语义不变——该面不跑 Run）。
2. **新增 `runtime::daemon::serve_forever(lock)`**：生产装配唯一入口——
   - config（`Config::load`，fail-loud）→ `RunDriver::from_config`（approval.mode / answerTimeoutMs / steer_inbox 接线）→ `RunDriverHandle`；
   - 共享面：RunGate（config.concurrency）/ CancelRegistry / EventBus / daemon 级 SteerQueue（跨连接入队）；
   - workspace = daemon 启动时 cwd（单工作区首版，attach 客户端侧 cwd 语义属 T2 讨论）；
   - `serve_until_shared_at(..., Some(handle))` + SIGTERM/ctrl_c 哨兵 ⇒ watch 停机。
3. **锁保活语义**：`lifecycle::start` 返回的 `ExclusiveLock`（flock）移入 `serve_forever`，持有至 serve 返回——**锁存活 = daemon 存活**（E1/E2 语义不变，E3 attach 客户端探测行为不变）。
4. **CLI 接线**：`RuntimeSub::Start` 的 `BecameDaemon` 分支调用 `serve_forever`（此前「取锁即返回」）。`Attach` 分支维持现状（attach 客户端属 T2）。

## 兼容性

- 协议零改动（无 .proto 变化，无新增字段）——L3/L4 全过。
- `serve_until_shared_at` 签名加参为 **breaking Rust API 变更**，但全部调用点在本仓（runtime 内部 + 2 处测试注入点），非外部契约。
- 零配置行为：daemon 首次真正可跑 Run——新增能力，无既有行为回归（`gate.sh all` 全绿佐证）。

## 后果

- 正面：T12 三层断链在 daemon 侧完全闭合；CLI-8 T2 attach 客户端有真实服务端可连。
- 代价：`runtime start` 前台阻塞（daemon 化/detach 属 T10 lifecycle 后续；SIGTERM/ctrl_c 可停）。
