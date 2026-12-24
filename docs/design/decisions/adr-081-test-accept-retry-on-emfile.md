# ADR-081：测试夹具的 `accept()` 瞬时 fd 耗尽有界重试（ADR-080 的夹具侧配套）

- 状态：Accepted（2026-12-24）
- 关联：ADR-080（根因与入口侧修复）、ADR-079（取证）、`crates/runtime/src/test_support.rs`、
  `crates/runtime/src/{run.rs, intercom.rs}`、`crates/core/src/provider/oauth.rs`

## 背景

ADR-080 把「并发测试 EMFILE ⇒ `ECONNREFUSED` 假红」的根因查清，并在 `scripts/gate.sh` 入口
把 fd 软上限提升到 `GATE_FD_MIN`（默认 4096）作为主修复。ADR-080 同时把「夹具侧
`let Ok(..) = listener.accept() else { return; };` 一次失败就丢 listener」登记为**已知边界、
未闭合**：那不是根因，但是把「瞬时资源压力」放大成「永久失败」的放大器。

本 ADR 处置这条边界。

## 决策

新增测试专用模块 `crates/runtime/src/test_support.rs`（`#[cfg(test)] mod test_support;`，
不进发布二进制、不构成公开 API），提供：

```rust
pub(crate) fn accept_with_retry<T>(mut accept: impl FnMut() -> io::Result<T>) -> Option<T>
```

语义（三条，缺一不可）：

1. **只对 `EMFILE`(24) / `ENFILE`(23) 重试**（两值在 Linux 与 macOS 相同），有界退避
   （10ms 起翻倍、上限 250ms，最多 12 次，累计等待约 1s）。
2. **其它错误立即放弃**（如 `EBADF`(9)）—— 不把真实错误掩盖成慢重试。
3. **重试用尽返回 `None`**，与旧行为一致（不无限等）。

替换点（共 12 处，全部是 `#[cfg(test)]` 内的夹具）：

| 文件 | 处数 |
| --- | --- |
| `crates/runtime/src/run.rs` | 8 |
| `crates/runtime/src/intercom.rs` | 2 |
| `crates/core/src/provider/oauth.rs` | 1（+1 本地同名辅助函数，core 不能依赖 runtime） |

`crates/core/src/provider/oauth.rs` 因跨 crate 无法复用 runtime 的模块，在 `mod tests` 内
放了**语义相同的本地辅助函数**（注释互相指路）。这是有意的重复：让 core 依赖 runtime
只为测试辅助会破坏依赖方向契约（runtime → core / protocol / host）。

## 实测证据

### 1. 辅助函数语义（4 条单测，含非恒真验证）

`test_support::tests::*`：EMFILE 后重试到成功、`ENFILE` 同等对待、非瞬时错误只调一次即放弃、
持续 EMFILE 时重试次数等于上限（有界）。

### 2. 修复前 vs 修复后（`ulimit -Sn 124`，默认并发）

`ulimit -Sn 124` 是 ADR-080 记录的稳定复现条件。用同一份测试二进制对比：

| 版本 | 结果 |
| --- | --- |
| 修复前（基线） | run1 **431 passed / 62 failed**、run2 **468 passed / 25 failed** |
| 修复后 | 修复版在同等条件下**仍然失败**（465 passed / 32 failed） |

### 3. 结论：本修复的收益是**有界的**（必须如实记下）

`soft=124/128` 时，**即使有 accept 重试，测试套件仍然失败**，而且失败面很广（`journal`、
`server`、`session`、`state` 等）。原因清楚：fd 耗尽影响的不止 `accept()`，还有
`File::open` / 写日志 / 建 SQLite / `TcpStream::connect` 等路径 —— 124 这个上限已经低于
整套测试的**硬性需求**，不是任何单点重试能救的。

因此本 ADR 的定位是**放大器拆除**，不是**根因修复**：

- **根因修复** = ADR-080 的入口侧提升上限（`gate.sh` 的 `GATE_FD_MIN`，实测 4096 下连跑
  3 次均 493 passed / 0 failed）。
- **本 ADR** = 让夹具在「上限刚好够、但峰值会瞬时越界」这种**真实边界**下不再把一次
  EMFILE 变成永久失败。真实默认上限（本机 256）下修复版连跑 3 次均 **497 passed / 0 failed**。

### 4. 边界对照数据（修复版，供后人判断）

| `ulimit -Sn` | 结果 |
| --- | --- |
| 124 | FAILED（32 failed，见上） |
| 128 | FAILED（35 failed） |
| 130 | FAILED（1 failed） |
| 140 | FAILED（1–2 failed） |
| 256（本机默认） | **ok，3/3 全绿** |
| 4096（`GATE_FD_MIN`） | **ok，3/3 全绿** |

130/140 各剩 1–2 个失败，实测 panic 在 `run.rs:14803`（`续跑失败`）与 `run.rs:11842`
（`bind("127.0.0.1:0")` 处）—— 即失败点已经从 `accept()` 转移到了别处，进一步印证
「124–140 是硬性需求不足，不是单点缺陷」。

## 边界（未闭合，如实登记）

1. **本 ADR 不修 fd 压力本身**。`gate.sh` 之外直接跑 `cargo test` 仍受环境软上限约束
   （这是有意的：门禁是唯一判定入口，环境改动不该藏进测试代码）。
2. **`accept().expect("accept")` 形态（15 处）未改**：那种写法在 EMFILE 下会 panic 而不是
   静默丢 listener，症状更显眼、不会伪装成「网络错误」，因此不在本 ADR 的处置范围。
   **（后续注记：已由 ADR-082 处置——上面的「症状更显眼」只对可见性成立，对结果不成立：
   panic 同样让 mock 线程死掉、listener 被丢弃、端口关闭，客户端照样拿到 ECONNREFUSED。
   该 15 处 + 1 处 `unwrap()` 已改为 `accept_with_retry(..).expect("accept")`，
   保留 panic 语义只插入有限重试。）**
3. **`if let Ok(..) = listener.accept()` 形态（14 处）未改**：同理，它们不吞错误进
   「看起来像网络故障」的路径。
4. **不引入 `libc` 依赖**：重试判据用 `raw_os_error()` 比对 24/23 两个数值，避免为测试
   辅助新增依赖（依赖白名单断言会因此变化）。
