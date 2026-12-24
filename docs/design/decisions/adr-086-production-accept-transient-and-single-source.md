# ADR-086：三处生产 `accept()` 的瞬时 fd 耗尽语义 + 判据收归单一真源

- 状态：Accepted（2026-12-24）
- 关联：ADR-085（清点与「三处生产代码不改」登记）、ADR-084/083/082/081（夹具侧四轮）、
  ADR-080（根因：`EMFILE` ⇒ 丢 listener ⇒ `ECONNREFUSED`）

## 背景

ADR-085 把生产代码里三处 `accept()` 登记为边界并明说「要改需单独立项（涉及 daemon
重启策略与 OAuth 等待体验）」。业主裁定做（选 C）。本轮处理这三处，并顺手把判据
收归单一真源。

### 三处的位置与旧行为

| 位置 | 形态 | 旧行为 | 后果 |
|---|---|---|---|
| `runtime/src/server.rs:1184`（`serve_with`，`serve_until` 面） | `tokio::select!` + `accepted.map_err(..)?` | `EMFILE` ⇒ `?` 上抛 | `serve_with` 返回 Er，**accept 循环终止** |
| `runtime/src/server.rs:1282`（`serve_until_shared_at`，daemon 生产路径） | 同上 | 同上 | 同上，且是 **daemon 主循环** |
| `core/src/provider/oauth.rs:343`（`LoopbackServer::wait_for_callback`） | `match self.listener.accept()` | `EMFILE` 落到 `Err(e) => Err(OAuthError::Bind(..))` | 用户授权等待期间收到「bind: 系统 reason」——**误导**（端口早已绑好） |

## 决策

### 1. daemon accept 循环：瞬时 fd 耗尽退避重试，不上抛

先抽一个纯函数做**三态分类**（唯一判据点，可单测）：

```rust
enum AcceptOutcome<T> { Accepted(T), RetryTransient, Fatal(io::Error) }
fn classify_accept<T>(res: io::Result<T>) -> AcceptOutcome<T>
```

两处 `select!` 臂改为：

```rust
let (stream, _addr) = match classify_accept(accepted) {
    AcceptOutcome::Accepted(v) => v,
    AcceptOutcome::RetryTransient => { sleep(10ms).await; continue; }   // 不上抛
    AcceptOutcome::Fatal(e) => return Err(RuntimeError::io_bare(IoOp::Accept, e)),
};
```

**为什么这才是对的语义**：`EMFILE` 是「此刻别的线程占了 fd」，不是「daemon 该退出」。
旧路径把一次瞬时峰值放大成「daemon 进程退出 ⇒ 正在跑的 run 与所有已连客户端一起断」——
代价与原因严重不匹配。**其它错误仍原样上抛**（长连不可恢复的 `EBADF` 必须停）。

### 2. OAuth 回调等待：瞬时 fd 耗尽与 `WouldBlock` 同等对待

抽出可测判据 `callback_wait_is_retryable(&io::Error)` = `WouldBlock` **或** 瞬时 fd 耗尽；
`wait_for_callback` 的轮询臂改调它，仍受原 `deadline` 约束（**不新增超时语义**）。

理由：回调等待期间端口早已绑好——把 fd 峰值报成 `OAuthError::Bind` 是**误导性诊断**，
而且用户可能正在浏览器里点授权，白白失败一次。继续等到 `deadline`：拿到 fd 就照常收回调，
真超时仍返回 `CallbackTimeout`（原语义不变）。

### 3. 判据收归单一真源：`crates/core/src/io_transient.rs`

新增 `pub mod io_transient`，`pub fn is_transient_fd_exhaustion(&io::Error) -> bool`
（`raw_os_error()` ∈ {24, 23}）。此前的局面是「同一个事实六处各算」：

- 生产 2 处（`server.rs` 两臂、`oauth.rs`）各写一遍条件；
- 夹具 4 份各自内联 `matches!(e.raw_os_error(), Some(24) | Some(23))`。

改后：

| 位置 | 改法 |
|---|---|
| `core/src/io_transient.rs` | **唯一真源**（3 条单测） |
| `core/src/provider/oauth.rs` | `use crate::io_transient::…` |
| `runtime/src/server.rs` | `use soxbot_core::io_transient::…` |
| `core` / `runtime` / `cli` 的 `test_support.rs` | `is_transient_fd_exhaustion` 改为 `pub(crate) use …` 委托（不再抄字面量） |
| `cli/tests/rpc_mode_e2e.rs`、`cli/tests/cli_entry.rs` | 同（cli 直接依赖 `soxbot-core`） |
| `protocol/examples/loopback-server.rs` | **仍留内联副本**（叶节点 crate，只依赖 `soxbot-protocol` + `std`；依赖白名单见 Issue #4 §4.2） |

`EXTRA_MODULES` 2 → 3（追加 `io_transient::NAME`）。

## 测试与非恒真

- `io_transient::tests`（3）：EMFILE 瞬时 / ENFILE 瞬时 / 其它 errno（9、22、61、无 errno）非瞬时。
- `oauth::tests::callback_wait_*`（2）：`WouldBlock` 与 24/23 可重试；9/22/61/无 errno 立即 `Bind`。
- `server::tests::classify_accept_three_arms`（1）：Ok ⇒ Accepted、24/23 ⇒ RetryTransient、9/22 ⇒ Fatal 且保留 errno。
- `cli::test_support::tests::single_source_errno_set_and_attempt_cap`：钉「生产真源仍是 24/23」「protocol 副本逐字相同」「其余五份不得再内联」。
- **逐条反向验证（都实测变红后恢复）**：改 `io_transient.rs` 的 errno 集合 ⇒ 相等断言 FAILED；
  去掉 `callback_wait_is_retryable` 的瞬时那一半 ⇒ `callback_wait_retries_on_transient_fd_exhaustion` FAILED；
  把 `classify_accept` 的 RetryTransient 臂改成不可能命中 ⇒ `classify_accept_three_arms` FAILED。

## 边界（诚实）

- **真实 `EMFILE` 在单测里造不出来**（要先把进程 fd 占满，那样会污染同进程其它测试）⇒
  本轮覆盖的是**分类判据与三臂映射**，不是「fd 真被占满时 daemon 仍活着」的端到端复现。
  端到端只能靠 ADR-080 的入口侧提升 + ADR-081 起的夹具重试兜。
- **daemon 退避只有 10ms 固定等待**（非指数退避）：tokio 侧 `accept()` 的 `EMFILE` 不是
  busy-loop，且 daemon 的 fd 压力来自自身连接数，10ms 已足够让单连接任务收尾。
- `protocol` 示例的内联副本是**依赖白名单的硬约束**（非疏忽）；由 `single_source_*` 断言钉住。
- 生产代码其它 `accept()` 一律未动：ADR-085 全量清点后只剩这三处（余者均在夹具）。

## 影响面

- 公开面：新增 `soxbot_core::io_transient::{NAME, is_transient_fd_exhaustion}`；
  `EXTRA_MODULES` 长度变化。`crates/core/src/lib.rs` 改动 ⇒ `contract_check=1` ⇒ 本条 ADR 同批。
- 行为变化：daemon 不再因瞬时 `EMFILE` 退出；OAuth 等待期间 `EMFILE` 不再伪装成 `Bind` 错误。
  两者都是**收紧**（错判路径变少），未放宽任何真错分支。
- 未改：`RuntimeError` / `OAuthError` 变体集合、i18n 键集合、`.proto`、任何门禁阈值。
