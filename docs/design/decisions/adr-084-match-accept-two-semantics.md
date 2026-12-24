# ADR-084：`match listener.accept()` 两种语义的收尾（轮询型纳入 `EMFILE` 重试、一次型改 `let-else`）

- 状态：Accepted（2026-12-24）
- 关联：ADR-083（`if let Ok` 形态）、ADR-082（`expect`/`unwrap` 形态）、ADR-081（第一道缓冲）、
  ADR-080（根因与入口侧修复）、`crates/{core,runtime,cli}/src/test_support.rs`

## 背景

ADR-083 的「边界」第 2 条登记了最后一支未改形态：**`match listener.accept() { … }`**，
当时清点为 20 处，并分成两类：11 处「已有重试循环」（`WouldBlock` 臂）、9 处「显式放弃」
（`Err(_) => break/return`）。本 ADR 逐处重核后**修正了那份分类**：

| 语义 | 处数 | 错误臂现状 | 遇 `EMFILE` 的后果 |
|---|---|---|---|
| **轮询型** | **12** | `WouldBlock => { sleep; continue/break }`，另有 `Err(_) => break` | 落入 `Err(_) => break` ⇒ **监听循环提前收线**（端口仍在，但后续连接无人 accept） |
| **一次型** | **8** | `Err(_) => return/break` | 线程结束 ⇒ listener 被丢弃 ⇒ 端口关闭 ⇒ 客户端 `ECONNREFUSED` |

ADR-083 把 `cli_entry.rs` 与 `loopback-server.rs` 归到了「显式放弃」，实际两处都带
`WouldBlock` 臂，属轮询型；相应地「显式放弃」只有 8 处。**分类错了会让改法错**：
轮询型不该换成一次性重试（它本来就在循环里，把 `EMFILE` 纳入 `continue` 即可），
一次型才该换成 `accept_with_retry`。

两类后果不同，但都会把**一次瞬时 fd 压力**放大成**持续的服务不可用**：

- 轮询型：`Err(_) => break` 让监听线程退出循环 ⇒ 后续轮次连接虽然能建立（端口仍在 listen
  队列里），却**永远没人 accept**，客户端表现为超时或读到空；
- 一次型：listener 随线程丢弃 ⇒ 端口关闭 ⇒ `ECONNREFUSED`(61)，伪装成「网络请求失败」。

## 决策

1. **轮询型（12 处）**：在 `match listener.accept()` 里、`Err(_) => break` 之前插入一条臂：
   ```rust
   Err(ref e) if is_transient_fd_exhaustion(e) => {
       std::thread::sleep(Duration::from_millis(10));
       continue; // 或原循环体末尾的 `break` 语义位置，按各站点保持
   }
   ```
   即：`EMFILE`/`ENFILE` 与 `WouldBlock` **同等对待**（都是「现在拿不到，等一会再来」），
   其它错误仍走原 `Err(_)` 分支（不放宽真错）。
2. **一次型（8 处）**：改为 `let Some((..)) = accept_with_retry(|| listener.accept()) else { … };`，
   保留原有 `return` / `break` 的语义与位置（重试用尽仍走原分支，行为逐字不变）。
3. **判据单点化**：`is_transient_fd_exhaustion` 从三份 `test_support.rs` 的私有函数升为
   `pub(crate)`（轮询型站点需要直接调它）。
4. **新增两份自足副本**：`crates/cli/tests/cli_entry.rs`（集成测试，看不到库的 `cfg(test)` 模块）
   与 `crates/protocol/examples/loopback-server.rs`（conformance 对端，只依赖 `soxbot-protocol`
   + `std`，依赖白名单见 Issue #4 §4.2）。两份都只用到判据函数本身。
5. **相等断言从 4 份扩到 6 份**：`crates/cli/src/test_support.rs` 的断言改名
   `all_copies_agree_on_errno_set_and_attempt_cap`，把六份源码的
   `Some(24) | Some(23)` 字面量逐一比对；带 `MAX_ATTEMPTS` 的四份另比上限 12。

## 实测证据

1. **清点**：改前 `match listener.accept()` = 20 处；改后 20 处全部带
   `is_transient_fd_exhaustion` 臂或已换 `let-else`，无遗漏（逐站点脚本核对）。
2. **分类**：轮询型 12（`runtime/run.rs` 10、`cli/tests/cli_entry.rs` 1、
   `protocol/examples/loopback-server.rs` 1）；一次型 8（`runtime/run.rs` 4、
   `core/provider/jev.rs` 1、`runtime/router.rs` 1、`cli/onboard.rs` 1、`cli/intercom.rs` 1）。
3. **编译**：`cargo build -p soxbot-runtime --tests`、`-p soxbot-cli --tests`、
   `-p soxbot-protocol --examples` 全部通过。
4. **回归**：`soxbot-runtime --lib` **497 passed / 0 failed**；`soxbot-cli --lib`
   **643 passed / 0 failed**（1 ignored）；`soxbot-protocol` 全套 50 passed / 0 failed；
   `soxbot-cli --test rpc_mode_e2e` 2 passed；`cli_entry::attach_watch_approval_answer_roundtrip`
   1 passed；`provider::jev` 25 passed；`router::` 17 passed。
5. **非恒真（相等断言）**：把 `loopback-server.rs` 的 `Some(24) | Some(23)` 改成 `Some(24)`
   ⇒ `all_copies_agree_on_errno_set_and_attempt_cap` **FAILED**（4 passed / 1 failed）；
   恢复后 5 passed / 0 failed。
6. **格式**：`cargo fmt --check` 全仓差异条目**改前改后逐文件一致**（既有差异，未新增）。

## 边界（未闭合，如实登记）

1. **本 ADR 仍不修 fd 压力本身**（根因修复是 ADR-080 的入口侧提升上限）。
2. **`ulimit -Sn` 低于套件硬性需求（实测 124–140）时本 ADR 救不了**（ADR-081 §3 有对照数据）。
3. **轮询型里仍有 `Err(_) => break`**：非瞬时错误（如 `EBADF`）依旧会让监听循环退出。
   这是原语义，本 ADR 未放宽——「真错就该停」与「瞬时压力不该停」是两件事。
4. **`accept().expect()` / `if let Ok` / `match` 三类之外还有别的 `accept()` 用法**未系统清点：
   本 ADR 只处置 ADR-083 登记的那 20 处 `match` 形态。
5. **六份副本仍是六份**：`#[cfg(test)]` 跨包不可见与依赖白名单是硬约束，无法共享实现；
   相等断言只能钉住字面量，钉不住「行为」本身（行为由各自模块的单测钉）。
