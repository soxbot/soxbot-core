# ADR-082：`accept().expect("accept")` 形态的夹具也做瞬时 fd 耗尽重试（ADR-081 的收尾）

- 状态：Accepted（2026-12-24）
- 关联：ADR-081（夹具侧第一道缓冲）、ADR-080（根因与入口侧修复）、ADR-079（取证）、
  `crates/{core,runtime,cli}/src/test_support.rs`、`crates/cli/tests/rpc_mode_e2e.rs`

## 背景

ADR-081 把「一次 EMFILE 变成永久失败」的放大器拆掉了一半，并在「边界」第 2 条如实登记：
**`accept().expect("accept")` 形态（当时统计 15 处）未改**，理由是「它 panic 而不是静默丢
listener，症状更显眼、不会伪装成网络错误」。

这个理由只对「症状可见性」成立，对**结果**不成立：panic 一样让 mock server 线程死掉、
listener 被丢弃、端口关闭，客户端重试仍会拿到 `ECONNREFUSED`。区别只是日志里多一条
panic，**测试结果同样是红**。也就是说，那 15 处仍会把瞬时资源压力记成被测逻辑的失败。

本 ADR 处置这剩下的 15 处（实测清点后为 15 处 `expect("accept")` + 1 处 `unwrap()`）。

## 决策

把 `accept().expect("accept")` 全部改为 `accept_with_retry(|| listener.accept()).expect("accept")`：

- **保留 panic 语义**：重试用尽仍 panic（与原行为一致），因此闭包返回类型不变、
  测试的既有断言无需改动；
- **只在 panic 前插入 EMFILE/ENFILE 的有限重试**，判据与 ADR-081 逐字相同
  （10ms 起翻倍、上限 250ms、最多 12 次、其它错误立即放弃）。

### 为何每个 crate 各有一份（四份副本）

`#[cfg(test)]` 模块跨包不可见：`soxbot-runtime` 的测试看不到 `soxbot-core` 的
`#[cfg(test)]` 模块，反之亦然；集成测试（`crates/cli/tests/*.rs`）链接的是已编译的库，
更看不到库的 `cfg(test)` 模块。因此**无法**共享一个函数，只能各留一份：

| 位置 | 覆盖的调用点 |
| --- | --- |
| `crates/core/src/test_support.rs`（新） | `provider/client.rs` 4 处 |
| `crates/runtime/src/test_support.rs`（ADR-081 已有） | `run.rs` 8 处（含 1 处 `unwrap()`） |
| `crates/cli/src/test_support.rs`（新） | `tui_session.rs` 2 处、`intercom.rs` 1 处 |
| `crates/cli/tests/rpc_mode_e2e.rs`（内联副本） | 本文件 1 处 |

这是本仓既有先例（`provider/client.rs` 的 `Mock` 与 `rpc_mode_e2e.rs` 的 `start_mock`
同构而各自自足），不是新发明的模式。

### 同一事实四处计算 ⇒ 必须相等

四份副本各自维护同一判据（errno 集合 + 重试上限）。每份自己的单测只能保证**本份内部
自洽**：若某份把 errno 集合或上限改歪，**它自己的单测照样全绿**（因为它测的就是它自己），
接缝处才会互相抬杠。按本仓纪律（`docs/agents/AGENTS.md` §7「改了某个事实怎么算 ⇒ 找第二处
同类计算点」），补一条相等断言：

`crates/cli/src/test_support.rs::tests::all_four_copies_agree_on_errno_set_and_attempt_cap`
用 `include_str!` 把四份源码拉出来，逐一断言仍含 `Some(24) | Some(23)` 与
`const MAX_ATTEMPTS: u32 = 12;`。

**非恒真已实测**：把 `crates/runtime/src/test_support.rs` 的 errno 集合改成 `Some(24)`
（去掉 `ENFILE`）⇒ 该断言 FAILED（4 passed / 1 failed）；恢复后 5 passed / 0 failed。

## 实测证据

1. **编译**：`cargo test --workspace --no-run` 通过（全 26 个测试可执行文件产出）。
2. **新模块单测**：core 4/0、cli 5/0（4 条语义断言 + 1 条四处相等断言）。
3. **非恒真（语义断言）**：把 `crates/core/src/test_support.rs` 的
   `is_transient_fd_exhaustion` 改成恒 `false` ⇒ **3 条断言转红**
   （`retries_through_emfile_and_succeeds`、`treats_enfile_same_as_emfile`、
   `persistent_exhaustion_gives_up_after_bounded_retries`），
   仅 `non_transient_error_fails_fast` 仍绿（它断言的是「立即放弃」，恒 false 恰好符合）；
   恢复后 4/0。

## 边界（未闭合，如实登记）

1. **本 ADR 仍不修 fd 压力本身**。根因修复是 ADR-080 的入口侧提升上限
   （`gate.sh` 的 `GATE_FD_MIN`）；本 ADR 是夹具侧的第三道缓冲。
2. **`if let Ok(..) = listener.accept()` 形态（14 处）仍未改**：它们失败时是「静默跳过
   整个服务体」而非 panic 或丢 listener 后继续服务——症状与本次两类都不同，且当前实测
   未观察到由它们引起的假红。保留为已登记边界。
   **后续（ADR-083）**：该边界已处置。复查发现「静默」不是更安全的症状——`if let`
   与 `let Ok(..) else { return }` 的差别只是少一条日志，线程照样结束、listener 照样
   被丢弃、端口照样关闭。14 处已全部改为 `if let Some(..) = accept_with_retry(..)`。
3. **`ulimit -Sn` 低于测试套件硬性需求（实测 124–140）时，本 ADR 救不了**：那属于
   「需求本身不够」，不是单点重试能解决的（ADR-081 §3 已有对照数据）。
4. **四份副本的相等断言只比对字面量**（errno 集合与上限数字），不比对其余实现细节
   （退避曲线、`is_transient_fd_exhaustion` 的签名）。这是有意的：断言若比对整段函数体，
   任何无关的格式改动都会让它变红，反而会被后来者删掉。
