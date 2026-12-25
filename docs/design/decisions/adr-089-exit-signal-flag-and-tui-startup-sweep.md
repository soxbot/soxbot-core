# ADR-089 退出信号（SIGTERM / SIGHUP）+ TUI 启动清扫：根治孤儿 socket

- 日期：2026-12-25
- 状态：已实施
- 关联：业主 2026-12 排查（`~/.soxbot/runtime/` 下 35 个 `tui-*.sock` 中 23 个孤儿；
  业主选定方案 **B = A（启动清扫）+ 信号处理**）

## 1. 问题

`~/.soxbot/runtime/tui-<pid>.sock` 与 `~/.soxbot/sessions/active/<session_id>.json`
在 TUI 被 **SIGTERM / SIGHUP**（关终端标签页、`kill`）结束时不清理，永久残留。

实测基线（本机）：35 个 `tui-*.sock` 中 **23 个孤儿**（对应进程已不存在）；4 条
`sessions/active/*.json` 指向已死 pid。

## 2. 根因（两层，互相放大）

1. **清理挂在 `Drop` 上**：`IntercomRuntime::stop()`（`crates/cli/src/intercom.rs:217`）
   删 socket + 注销注册条目，`Drop` 也调 `stop()`，但只在**正常返回**时运行。进程被信号
   直接终止 ⇒ `Drop` 不执行。cli 侧原**没有任何信号处理器**
   （`git grep SignalKind -- crates/cli` 零命中；只有 `runtime/src/daemon.rs:115` 有）。
2. **兜底清扫只在 daemon 路径**：`cleanup_stale_peer_sockets`
   （`crates/runtime/src/intercom.rs:145`）只在 `daemon.rs:49` 的 `serve_forever_at` 调用
   （即 `soxbot runtime start` 的路径）。TUI 启动走 `lifecycle::start` →
   `StartOutcome::BecameDaemon`（`main.rs:2085`），**永不进入** `serve_forever_at`
   （`TuiRuntimeStartedLocal` 正是在说 service loop 还是 T10、TUI 先本地跑）⇒
   只用 TUI 的用户那里，这个兜底**一次都没执行过**。

## 3. 决定（两条，各自独立起作用）

### 3.1 TUI 启动时自己清扫（`main.rs`，`BecameDaemon` 分支）

在打印 `TuiRuntimeStartedLocal` 之后调 `cleanup_stale_peer_sockets(paths/runtime)`，
扫到就打印 `RuntimeStalePeerSwept`（复用既有 i18n 键，不新增文案）。

**为什么这个时机是安全的**（两条前提都实测过）：

- 本进程此时**持 `runtime.lock`**（唯一正当清扫者），且自己的 socket 尚未 bind
  （`IntercomRuntime::start` 在下方）⇒ 不会误删自己；
- **探活即真相**：刚 `bind` 但还没 `accept` 的 socket 在 macOS 上 `connect` 仍成功
  ⇒ 并行 TUI 的活 socket 不会被误判为 stale。

### 3.2 退出信号走旗标，不回主循环抢终端

新增 `crates/cli/src/tui_signal.rs`：后台线程 `select!` 监听 SIGTERM / SIGHUP / SIGINT，
收到就置一个 `AtomicBool`；TUI 主循环每帧（`poll_key` 16ms 超时）在顶部查一次，
为真就 `break 'outer` ⇒ 走与 `/quit` **完全相同**的收尾路径（`leave` 退屏 +
`cmd_tui` 的 `intercom.as_mut().stop()` 删 socket + 注销注册条目）。

**为什么不在信号处理器里直接清理**：

- 信号处理器里直接删文件 = 与主线程/渲染线程抢 stdout，会把屏幕写乱；
- 直接 `exit` 同样跳过 `Drop`，等于没修；
- 每帧查旗标的成本是一次原子读，可忽略。

**为什么注意不套 `exit_gate!`**：那条门会再起交接线程干活（退出交接语义），
与「收到 SIGTERM 要马上走」相悖。

## 4. 实测（不是声明）

| 场景 | 结果 |
|---|---|
| SIGTERM（隔离 HOME，PTY 驱动） | 进程 **exit code 0**（非 -15），`tui-*.sock` 清空、`active/*.json` 清空 |
| SIGHUP（同装置） | 同上，exit code 0，socket 与 active 清空 |
| 启动清扫（预置 3 个 stale socket） | 打印 `soxbot runtime: swept 3 stale TUI socket(s)`，3 个全删 |
| 本进程自己的 socket | 保留（未被误删） |
| 回归 | `cargo test -p soxbot-cli --lib` **659 passed / 0 failed**（新增 1 条） |

## 5. 边界（未闭合，如实登记）

1. **`sessions/active/*.json` 不归 `cleanup_stale_peer_sockets` 管**（它只碰
   `runtime/tui-*.sock`）——实测里 2 条 stale active 条目在启动清扫后仍在。剔除它们的是
   `scan_peers`（下次 `/peers` 或 `list_peers` 时探活即删）。**本轮未改**：把「删条目」
   塞进 `cleanup_stale_peer_sockets` 会改变它的语义与既有测试断言（它明确只删 socket）。
2. **SIGINT 的语义**：信号线程把 SIGINT（Ctrl+C）也当退出信号——但 TUI 在 raw mode 下
   Ctrl+C 不产生 SIGINT（终端把它作为字节给程序，由程序自己处理两步 Ctrl+C 退出）。
   所以这条臂只在「非 raw mode 窗口」（终端初始化前/后）或外部 `kill -INT` 时生效。
3. **旗标只在主循环顶部查**：若主循环被长期阻塞（如某个同步 `recv()`），退出会延迟。
   正常路径延迟 < 20ms（`poll_key` 16ms）。
4. **`std::process::exit` 路径（`TuiExit::Error`）与 SIGKILL 仍不清理**——前者是既有的
   fail-loud 路径（`main.rs` 2627），后者不可捕获。这两条的兜底就是 3.1 的启动清扫。
5. **依赖说明**：`tui_signal.rs` 用了 `tokio::signal::unix` 与 `tokio::runtime::Builder`。
   cli 的 `Cargo.toml` 只声明 `tokio` 的 `sync` feature——这里靠 workspace feature 统一
   （`soxbot-runtime` 已启用 `signal`/`rt-multi-thread`/`net`/`time`，外加 cli 侧自己的
   `tokio::runtime::Builder::new_current_thread` 既有用法）。若哪天 runtime 去掉 `signal`
   feature，本模块编译失败（**fail-loud**，不会静默退化成不装信号）。
6. **只在 macOS / Linux 目标编译**：用 `tokio::signal::unix`，Windows 目标需另行分支
   （当前发布矩阵不含 Windows，与 Issue #223 的 Windows 移植一并处理）。
