# ADR-083：`if let Ok(..) = listener.accept()` 形态的夹具也做瞬时 fd 耗尽重试（ADR-082 边界的收尾）

- 状态：Accepted（2026-12-24）
- 关联：ADR-082（`expect`/`unwrap` 形态）、ADR-081（第一道缓冲）、ADR-080（根因与入口侧修复）、
  `crates/{core,runtime}/src/test_support.rs`

## 背景

ADR-082 的「边界」第 2 条登记了最后一支未改形态：**`if let Ok((..)) = listener.accept()`**
（当时统计 14 处），理由是「失败时是静默跳过整个服务体，症状与 panic / 丢 listener 后继续
服务都不同，且未观察到由它们引起的假红」。

这个理由**只对「症状可见性」成立**，对**结果**不成立——而且比 panic 更糟：

```rust
if let Ok((mut s, _)) = listener.accept() {
    // 整个服务体
}
// 线程结束 ⇒ listener 被丢弃 ⇒ 端口关闭
```

`if let` 与 `let Ok(..) else { return }` 的区别只是**少了一条日志**。线程照样结束、
listener 照样被丢弃、端口照样关闭，客户端重试照样拿到 `ECONNREFUSED`。**「静默」不是
更安全的症状，而是更难诊断的症状**：没有 panic 就没有日志，失败原因完全不可见。

本 ADR 处置这 14 处。

## 决策

把 `if let Ok((..)) = listener.accept() { … }` 改为
`if let Some((..)) = accept_with_retry(|| listener.accept()) { … }`：

- **保留「失败即跳过服务体」的语义**：重试用尽仍返回 `None`（与原 `Err` 走同一臂），
  服务体不执行、线程结束——**行为逐字不变**；
- **只在放弃前插入 EMFILE/ENFILE 的有限重试**，判据与 ADR-081/082 逐字相同
  （10ms 起翻倍、上限 250ms、最多 12 次、其它错误立即放弃）；
- **不新增副本**：本次全部复用已存在的两份 `test_support`（core / runtime），
  未新建文件。故 ADR-082 的「四份副本相等断言」无需扩充。

### 改动清单（14 处，实测清点）

| 文件 | 处数 | 说明 |
| --- | --- | --- |
| `crates/core/src/provider/sync.rs` | 2 | `serve_once` / `serve_bytes` 两个一次性 HTTP 桩 |
| `crates/core/src/provider/catalog.rs` | 1 | 目录拉取桩 |
| `crates/runtime/src/run.rs` | 1 | `dream_tests` 的 SSE 桩 |
| `crates/runtime/src/intercom.rs` | 9 | `tests2` 的 Unix socket 桩 |
| `crates/runtime/src/installer.rs` | 1 | `s5_official_fetch_hits_real_transport` 的 sha 桩 |

`crates/core/src/provider/sync.rs` 与 `catalog.rs` 新增 `use crate::test_support::accept_with_retry;`；
`run.rs`（`dream_tests`）、`intercom.rs`（`tests2`）、`installer.rs`（`tests`）各加一行 `use`。

## 实测证据

1. **清点**：改前 `if let Ok((..)) = listener.accept()` = **14** 处；改后 = **0** 处，
   `if let Some((..)) = accept_with_retry(|| listener.accept())` = **14** 处。
2. **编译**：`cargo test -p soxbot-core -p soxbot-runtime --lib --no-run` 通过。
3. **回归**：`cargo test -p soxbot-core --lib provider::` = **266 passed / 0 failed**（1 ignored）；
   `cargo test -p soxbot-runtime --lib intercom::tests2` = **14 passed / 0 failed**；
   `dream_tests` = **9 passed / 0 failed**；`installer::tests::s5_official_fetch` = **1 passed**。
4. **格式**：`cargo fmt --check` 在这 5 个文件上的差异条目数**改前改后都是 30**
   （既有差异，与本改动无关）；本改动未引入新的格式偏差。

## 边界（未闭合，如实登记）

1. **本 ADR 仍不修 fd 压力本身**（根因修复是 ADR-080 的入口侧提升上限）。
2. **`match listener.accept() { … }` 形态（20 处）仍未改**。逐处实测清点其错误臂，分两类：
   - **11 处已有重试循环**：错误臂是
     `Err(ref e) if e.kind() == WouldBlock => { sleep; continue; }`——它们重试的是
     `WouldBlock`（非阻塞轮询）而非 `EMFILE`，遇 `EMFILE` 仍走 `Err(_) => break`；
   - **9 处显式放弃**：`Err(_) => break` / `return`（含 `crates/core/src/provider/jev.rs`、
     `crates/runtime/src/router.rs`、`crates/cli/src/{onboard.rs, intercom.rs}`、
     `crates/cli/tests/cli_entry.rs`、`crates/protocol/examples/loopback-server.rs`）。
   要动它们需要先区分「轮询循环型」与「一次型」两种语义（前者把 `EMFILE` 也纳入
   `continue` 才合理，后者才该换成重试），属独立判断，**不宜与本次机械替换混在一起**。

   > **后续注记（ADR-084，2026-12-24）**：本条的分类**数字有误**——逐处重核后是
   > **轮询型 12 处、一次型 8 处**：`crates/cli/tests/cli_entry.rs` 与
   > `crates/protocol/examples/loopback-server.rs` 都带 `WouldBlock` 臂，属轮询型，
   > 不该计入「显式放弃」。20 处已全部处置（轮询型把 `EMFILE`/`ENFILE` 纳入
   > `continue`；一次型换 `accept_with_retry`），详见 ADR-084。原文保留以存当时判断。
3. **`ulimit -Sn` 低于套件硬性需求（实测 124–140）时本 ADR 救不了**（ADR-081 §3 有对照数据）。
4. **「静默」这一性质本身未被消除**：`if let Some(..)` 走 `None` 臂时仍不打印任何东西。
   本次只保证「瞬时压力不再导致它走 `None` 臂」；若重试用尽（真的耗尽），
   症状仍是静默的。这与原行为一致，未恶化也未改善。
