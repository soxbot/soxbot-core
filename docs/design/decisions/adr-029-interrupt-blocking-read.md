# ADR-029：中断阻塞读的机制选型——**固定空闲超时的 Transport 包装层**（S1）

- **状态**：accepted（2026-10-10，业主批准：采纳 S1 + `spikes/` 覆盖率豁免一并批准，[#153](https://github.com/soxbot/soxbot-core/issues/153) 评论留痕）
- **归属**：[#153](https://github.com/soxbot/soxbot-core/issues/153)（spike：中断阻塞读三方案验证）
- **服务对象**：[#152](https://github.com/soxbot/soxbot-core/issues/152) blocker **B1**（`T_idle` 无法实现）
- **证据**：[evidence/spike-idle-read/](evidence/spike-idle-read/README.md)（可复跑夹具 + N=5 原始日志 + 机械判定 + 负例）
- **上游裁决**：`T_idle` 缺省 60s / `T_total` 300s 由业主已裁（#152 §13 #1、#3）

## 1. 背景

#152 要求「上一次**有效载荷** → 下一次**有效载荷**」超时 `T_idle`（缺省 60s）即判失败。
但产品的流读取是**阻塞** `BufReader::read_line`（`crates/core/src/provider/client.rs:432`），
deadline 无处可查；而 ureq 既有的 `timeout_recv_body` 是**总预算**（源码注释
`config.rs:813`：「Max **total** duration for receiving the response body」），
**无法表达 idle 语义**。这就是 #152 的 blocker **B1**：机制未定 ⇒ `T_idle` 不可实现。

## 2. 侦察结论（本 ADR 的事实基础，逐条对 `ureq-3.4.2` 源码核对）

读超时链路是**真实存在**的，只是被**deadline 语义**绑死：

```text
run.rs:678   let timeout = timings.next_timeout(Timeout::RecvBody);
   │         （timings.rs:151：after = deadline − now，每次读**递减**；起算点 = 上一阶段完成时刻，
   │           读循环内**不重置** ⇒ 总预算语义）
   ▼
connection.maybe_await_input(timeout)
   ▼
RustlsTransport::await_input        tls/rustls.rs:261 → self.stream.get_mut().set_timeout(timeout)
   ▼
TcpTransport::await_input           transport/tcp.rs:250 → maybe_update_timeout(.., TcpStream::set_read_timeout)
   ▼
SO_RCVTIMEO                         每次 read(2) 重新计时 ⇒ **正是 idle 语义的原生载体**
```

关键事实：

1. SO_RCVTIMEO 通路**已在**，ureq 每次读都会按传入的 `NextTimeout` 设置它；
   `maybe_update_timeout` **只在值变化时**才调 syscall。
2. `NextTimeout { after, reason }`、`Transport`、`Connector`、`DefaultConnector`、`Agent::with_parts`
   **都是公开 API**。
3. `Timeout::RecvBody` 的 deadline 在**整个体读阶段固定**，故「固定 `T_idle`」与「deadline 剩余」
   的唯一差别就是**是否每次读重置**——这正是我们可以覆写的那一个字段。

## 3. 决策

**在 `DefaultConnector` 之后追加一层 `Transport` 包装，把 `NextTimeout.after` 覆写为固定 `T_idle`。**

```rust
// 生产形态（约 60 行；零新增依赖；完全走 ureq 公开 API）
let connector = DefaultConnector::default().chain(FixedIdleConnector { idle: T_idle });
let agent = Agent::with_parts(config, connector, DefaultResolver::default());
```

```rust
impl<In: Transport> Transport for FixedIdle<In> {
    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        // ★ 唯一改动点：after 换成固定值（保留原 reason 便于诊断）
        self.inner.await_input(NextTimeout { after: self.idle, reason: timeout.reason })
    }
    // buffers / transmit_output / is_open / is_tls 全部直接委派
}
```

置于**默认链末尾**（而非替代 TCP/TLS 连接器）的理由：自动继承 socks / CONNECT 代理 /
TCP / rustls 整条既有链，`http://` 与 `https://` **同形**，改动面最小。

## 4. 证据（N=5，`T_idle = 2s`；完整表见 [judgement.md](evidence/spike-idle-read/judgement.md)）

| 案 | 耗时中位数 | /T_idle | ≤1.5× | 服务端侧关闭 | threads Δ | fds Δ | devfd Δ | 改动量 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **S1 http** | 2003.4 ms | 1.002 | ✓ | **是** ×5 | −1 | −1 | −1 | **73 行 · 0 新依赖** |
| **S1 https** | 2005.5 ms | 1.003 | ✓ | **是** ×5 | −1 | −1 | −1 | 同上（同代码路径） |
| S2 | 2011.3 ms | 1.006 | ✓ | **否** ×5 | **+1** | **+3** | **+3** | 67 行 · 0 新依赖 |
| S3 | 2002.4 ms | 1.001 | ✓ | **是** ×5 | −1 | −1 | −1 | 91 行 · **+`polling`** |
| S1 @ `T_idle=60s` | 60003.4 ms | 1.000 | ✓ | **是** ×1 | −1 | −1 | −1 | —（线性确认） |

机械判定（§4.3 登记规则，脚本套用）：**规则 1 命中 S1-http / S1-https / S3；规则 2 取改动量最小者
⇒ S1 胜出**。规则 3/4/5/6 均未命中。负例 TC-AC7-1（抽掉 MR-1.5）**正确地拒判「可用」**、落规则 6。

## 5. 被否方案与理由

| 案 | 形态 | 否决理由（机械可核） |
| --- | --- | --- |
| **S2** | 独立 reader 线程 + 消费侧 `recv_timeout` | **未过规则 1**：Rust 无安全线程终止 ⇒ `read_line` 无法被唤醒，**服务端永远看不到关闭**（0/5），且**永久留 1 线程 + 3 fd**（5/5 一致）。与 #152「根治卡死」直接冲突（把「卡住 TUI」换成「悄悄泄漏线程」） |
| **S3** | 非阻塞 IO（`polling`）自管读取 | 过判据但**输在规则 2**：91 行 > 73 行，且**新增依赖 `polling`**，更要放弃 ureq 的**连接复用 / HTTP 语义 / TLS**（https 腿需自管 TLS）⇒ 风险面远大于收益 |

## 6. 后果

### 正面

- `T_idle` 可**精确实现**：实测 `≈1.00 × T_idle`（2s → 2003 ms；60s → 60003 ms），
  且**每次收到有效载荷后 SO_RCVTIMEO 自动重新计时** = 真正的 idle 语义。
- **真关连接**：超时后连接**不被复用**（服务端侧 5/5 观察到断开）⇒ 后续重试必然走新连接，
  不会踩半死连接（#152 §6.5 重试器的前提）。
- **零泄漏**（线程/fd 增量 ≤ 0）、**零新增依赖**、**改动面最小**、**双态（http/https）同形**。
- 同一个包装层是 `T_total` 的**天然落点**：把 `after` 取
  `min(T_idle, T_total 剩余预算)` 即可同时表达两级超时（#152 §6.2 的三级超时中，
  `T_first_byte` 亦可用「首字节前用 `T_first_byte`、之后切 `T_idle`」在同一处表达）。

### 负面 / 边界

- **连接不可复用**：超时后该连接被丢弃（非「poisoned 但仍复用」）。这是**期望**行为，
  但需在 #152 T2 中确认「不复用」不会影响正常路径的 keep-alive 收益——正常路径（不超时）
  不受影响，因为 `after` 从不为 0。
- **本结论仅声称 macOS/aarch64**（`rustc 1.96.0`、`ureq =3.4.2`）。SO_RCVTIMEO 语义在 Linux
  一致，但**未实测**，不得据此声称跨平台成立。
- **依赖 ureq 的公开但不稳 semver 面**：`unversioned::transport::*` 本身的文档标注为
  「transport does not (yet) follow semver」。故 T2 落地时应**锁 `ureq =3.4.2`**（产品已是精确锁）
  并在升级 ureq 时把本 ADR 的实测夹具作为回归手段。
- 只解决 **idle**；`T_total` / `T_first_byte` 需在同一包装层内组合（见上）。

## 7. 待验证事项（交 #152 T2）

1. 与 T2 的**重试器**组合：超时后新连接重试是否满足 §6.5 的「零有效载荷零副作用」前提。
2. `min(T_idle, T_total 剩余)` 的三级超时组合在**长会话**下的行为（本 spike 未测多级组合）。
3. 超时错误如何映射到 #152 §6.7 的 `ProviderError::Timeout { phase, elapsed }`：
   实测读返回的是 `io::ErrorKind::Other`（rustls 包裹后**不是** `TimedOut`），
   故 T2 **不得**依赖 `ErrorKind` 判定，应改为「**本层自己计时**」判定超时类别。
   （这是本 spike 的一条**重要副产品**：`outcome=ReadError` 而非 `TimedOut`。）
4. 跨平台：Linux 复跑同一夹具（不在本 spike 范围）。

## 8. 方法论事故（如实留痕，详见证据 README §4）

首版实验有三处自变量污染，**其中 M1 曾产出假阳性结论**：

- **M1**：S2 复用了 S1 的 Agent（装上了 FixedIdle 层）⇒ S2 被量成「S1 再跑一遍」，
  客户端自述显示「全绿」。修正为对照组后才暴露真相（未关闭 + 泄漏）。
- **M2**：`lsof -p <self>` 由 `Command::output()` 启动时给被测进程临时加管道 fd ⇒ 自污染；
  增列 `/dev/fd` 无偏差计数并列登记。
- **M3**：https 腿用 `localhost` 引入 resolver socket（+1 fd），与 http 腿的 `127.0.0.1` 不同源；
  统一为 `127.0.0.1`（证书 SAN 同时含两者）以消除混淆变量。

> **教训**：三案的「对照组」若不严格隔离，会**静默变成实验组**；「客户端自述」不可作为通过证据，
> 必须要有**对端侧的独立观察**（本文即 `server_closed`）。此点已回灌 #152 的测试计划口径。

## 9. 对 #152 的影响（回填用）

#152 §6.2.1「中断阻塞读」由「**待定**」改为：

> 采用 **ADR-029 S1**：在 `DefaultConnector` 之后追加 `FixedIdleConnector`（`Transport` 包装层），
> 把体读阶段每次读的 `NextTimeout.after` 覆写为固定 `T_idle`（`T_total`/`T_first_byte` 以 `min`
> 组合于同层）；SO_RCVTIMEO 由 ureq 既有通路落到 socket。超时类别**由本层自计时判定**，
> **不依赖** `io::ErrorKind`（实测为 `Other` 而非 `TimedOut`）。超时后连接被丢弃，重试走新连接。

## 10. 实现落点（#152 T6 回写）

| 机制 | 落点 | 说明 |
| --- | --- | --- |
| S1 包装层 | `crates/core/src/provider/fixed_idle.rs`（`FixedIdleConnector`） | 体读阶段每次读 `NextTimeout.after` 覆写为 `min(T_idle, T_total)`（连接期定值，T2 裁定 #1） |
| 流层看门狗 | `crates/core/src/provider/client.rs::ChatStream::with_budget`（`TimeoutBudget` 30s/60s/300s） | 超时类别**自计时**判定（`Timeout{FirstByte/Idle/Total}` / `InvalidPayload` / `EmptyResponse`）；中性载荷不重置 `T_idle`；预算全零 = 不挂 |
| 重试 | `crates/core/src/provider/retry.rs`（ADR-041 Amended 单点判定）+ `agent/run.rs`（§6.5） | 决策器 `RetryPolicy::decide` + 退避序列 X 10 档（≤10 次，**按逻辑请求计**——非重试轮重置，T5 裁定 #1）+ `RunEvent::Retrying` 禁静默 |
| 配置覆盖 | `config.json` 的 `timeoutTotalSecs`（`crates/runtime/src/config.rs` + `runtime/run.rs::timeout_budget`） | `n>0` 覆写 `T_total`；`0` 三项全零 = 关闭看门狗（回退无看门狗行为） |
| 四面 e2e | `scripts/e2e.sh --mock-hang`（TC-AC12-1） | mock 异常网关（banner）× 四面（`-p`/json/rpc/TUI-PTY）终态齐备 + 对端侧连接计数独立观察（本 ADR §8 教训的应用） |
