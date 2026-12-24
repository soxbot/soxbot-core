# ADR-085：`accept()` 形态全量清点（第五种形态 `incoming()` + 接收者名不定的 `match`）

- 状态：Accepted（2026-12-24）
- 关联：ADR-084（`match` 两语义）、ADR-083（`if let Ok`）、ADR-082（`expect`/`unwrap`）、
  ADR-081（第一道缓冲）、ADR-080（根因与入口侧修复）

## 背景

ADR-084 收尾后仍有「是否还有第四种形态未覆盖」这个未答问题。本轮对 `crates/**/*.rs`
做**全量清点**（判据不看接收者名、不看具体写法，只看 `.accept()` 这个动作），
结论是**确实有漏网的两种写法**，共 2 处，且都在测试夹具里。

### 清点结果（清点后实测，72 行 `.accept()`）

| 类别 | 处数 | 处置 |
|---|---|---|
| 已包 `accept_with_retry` | 51 | 已改（ADR-081/082/083） |
| 注释里的 `accept()` | 6 | 非代码，不改 |
| `match` 已带 `is_transient_fd_exhaustion` 臂 | 12 | 已改（ADR-084） |
| `match` **未带**该臂 | **1** | **本轮修**（见下） |
| `for … in listener.incoming()` | **1** | **本轮修**（见下） |
| 生产代码 tokio `select! { accepted = listener.accept() => … }` | 2 | **不改，登记为边界** |
| 生产代码 `match self.listener.accept()` | 1 | **不改，登记为边界** |

### 两种漏网写法

1. **`for conn in listener.incoming()`**（`crates/core/src/tools/net_tools.rs:1004`，
   `spawn_http` 夹具）：`incoming()` 是 `accept()` 的迭代器包装，**不含 `.accept()`
   字面量**，所以前三轮按 `.accept()` 搜索时全部漏掉。旧写法
   `let Ok(mut st) = conn else { break };` 在 `EMFILE` 时 `break` ⇒ 线程结束 ⇒ listener
   被丢弃 ⇒ 客户端 `ECONNREFUSED`，与 ADR-081 的症状**逐字相同**。
2. **`match jl.accept()`**（`crates/runtime/src/run.rs:14823`，`stubs_with_sse` 夹具）：
   接收者名是 `jl` 而非 `listener`，前三轮的搜索模式 `match listener.accept()` 漏掉了它。
   旧写法 `Err(_) => return` ⇒ 同一次型后果。

这两处说明前三轮清点的**判据本身有盲区**：按「写法 + 接收者名」搜索，而不是按
「`accept` 这个动作」搜索。清点时改为**接收者无关**（`\.accept\(\)`），才暴露出来。

## 决策

1. **`net_tools.rs::spawn_http`** 改为
   `while let Some((mut st, _)) = accept_with_retry(|| listener.accept()) { … }`。
   语义与 `incoming()` 循环一致（成功即起连接线程继续下一轮），`EMFILE` 不再结束线程。
2. **`run.rs::stubs_with_sse`** 改为
   `let Some((mut sock, _)) = accept_with_retry(|| jl.accept()) else { return; };`，
   保留原「放弃即 return」语义。
3. **两处生产代码不改**（`crates/runtime/src/server.rs` 两处 tokio `select!`、
   `crates/core/src/provider/oauth.rs::wait_for_callback` 一处 `match`）：
   - `server.rs` 是**生产 accept 循环**，错误走
     `RuntimeError::io_bare(IoOp::Accept, e)` 上抛，由调用方决定重启策略；
     在循环内静默重试会改变 daemon 的失败语义（属于生产行为变更，不是夹具健壮性）。
   - `oauth.rs::wait_for_callback` 是**生产代码**，已有 `WouldBlock` 轮询 + 超时
     （`OAuthError::CallbackTimeout`）；`EMFILE` 目前落到 `OAuthError::Bind` 上抛。
     是否把 `EMFILE` 纳入轮询，是**产品决定**（用户授权等待期间 fd 耗尽该怎么表现），
     不是本轮该顺手改的。
4. **`spikes/` 两处不改**：`spikes/` 不在 workspace（`Cargo.toml` `members = ["crates/*"]`），
   不进门禁、不参与构建。

## 边界（诚实）

- **本轮只修夹具**。生产代码那 3 处 `accept()` 遇 `EMFILE` 仍会上抛错误——这是**有意保留**
  的语义，不是遗漏；要改需单独立项（涉及 daemon 重启策略与 OAuth 等待体验）。
  > **后续注记（ADR-086）**：这三处已由 ADR-086 处置——daemon accept 循环对瞬时 fd 耗尽
  > 退避重试（不上抛）、OAuth 回调等待把它与 `WouldBlock` 同等对待；判据同时收归单一真源
  > `crates/core/src/io_transient.rs`。原文保留以记录当时的理由。
- **`incoming()` 这种形态仍然无法被「按 `.accept()` 搜索」的判据自动发现**：本轮是
  人工全量清点发现的，**没有机械守卫**。若将来新增 `incoming()` 用法，仍会漏。
- 清点只覆盖 `crates/**/*.rs`，未覆盖 `scripts/`（无 Rust）与文档示例。
