# 证据索引：spike #3「中断阻塞读三方案验证」（Issue #153）

> 归属：**#153**（T0 前置 spike，服务于 [#152](https://github.com/soxbot/soxbot-core/issues/152) 的 blocker **B1**）
> 结论 ADR：[adr-029](../../adr-029-interrupt-blocking-read.md)
> 可复跑入口：`spikes/idle-read-interrupt/run-all.sh`（跑矩阵）+ `judge.py`（机械判定）

## 1. 文件清单

| 文件 | 内容 | 对应 AC / MR |
| --- | --- | --- |
| `s1-http.log` | S1（http 腿）×5 原始日志：ENV + MOCK 服务端侧时序 + RESULT 行 | AC-1/2/3/4、MR-1.1~1.5、MR-1.7 |
| `s1-https.log` | S1（https 腿，自签 CA 夹具）×5 | 同上（MR-1.7 双态） |
| `s2-http.log` | S2（reader 线程 + `recv_timeout`）×5（**含泄漏证据**） | AC-1/2/3/4 |
| `s3-http.log` | S3（非阻塞 IO + `polling`）×5 | 同上 |
| `s1-http-idle60s.log` | MR-1.3 线性确认：`T_idle = 60s` 复跑 1 次 | AC-2 |
| `judgement.md` | **AC-5 机械判定**（由 `judge.py` 从上述日志生成，非手写） | AC-2/3/4/5 |
| `judgement-negative-tc-ac7-1.md` | **负例 TC-AC7-1**：故意抽掉 MR-1.5 ⇒ 不判「可用」 | AC-7 |

## 2. 环境固定项（MR-1.1）

```text
rustc      1.96.0 (ac68faa20 2026-05-25)
macOS      26.6.2 / aarch64
ureq       =3.4.2（与产品同锁，Cargo.lock 同版本）
代理变量   无（HTTP_PROXY/HTTPS_PROXY/ALL_PROXY/小写同名 全未设）
夹具端口   每次运行 bind 127.0.0.1:0（临时端口；避免 TIME_WAIT 冲突）
静默期     每案前 30s（§4.4）
T_idle     实验 2s；线性确认 60s
```

## 3. 数据摘要（详见 `judgement.md`）

| 案 | N | 耗时中位数 | /T_idle | ≤1.5× | 服务端侧关闭 | threads Δ | fds Δ | devfd Δ |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `s1-http` | 5 | 2003.4 ms | 1.002 | ✓ | **是** ×5 | −1 | −1 | −1 |
| `s1-https` | 5 | 2005.5 ms | 1.003 | ✓ | **是** ×5 | −1 | −1 | −1 |
| `s2-http` | 5 | 2011.3 ms | 1.006 | ✓ | **否** ×5 | **+1** | **+3** | **+3** |
| `s3-http` | 5 | 2002.4 ms | 1.001 | ✓ | **是** ×5 | −1 | −1 | −1 |
| `s1-http-idle60s` | 1 | 60003.4 ms | 1.000 | ✓ | **是** ×1 | −1 | −1 | −1 |

- **耗时三案都「准」**——差异只在**关闭**与**泄漏**两列：S2 使服务端**永远看不到关闭**、
  且**永久留下 1 个阻塞线程 + 3 个 fd**（`BufReader::read_line` 无法被安全终止）。
- `threads/fds Δ = −1` 的读法：夹具线程在观察到对端关闭后自行退出（释放 1 线程 + 1 socket fd），
  故为负；口径为「**增量 ≤ 0**」，负值合规。
- `fds(lsof)` 与 `devfd(/dev/fd)` 两列**刻意并列**：前者是 #153 登记口径，但由
  `Command::output()` 启动 `lsof` 时会为被测进程临时加管道 fd（自污染）；后者无偏差。
  两者在本矩阵中**结论一致**。

## 4. 三个方法论事故（如实登记，勿删）

| # | 事故 | 症状 | 处置 |
| --- | --- | --- | --- |
| M1 | **S2 误用 S1 的 Agent** | 首版 S2 复用 `s1::make_agent(idle, ..)`，即**装了 FixedIdle 层** ⇒ S2 被量成「S1 又跑一遍」：`outcome=ReadError`、`server_closed=1`、Δ 全负——**假通过** | `make_agent(Option<Duration>, ..)`：`None` = 产品原样。修正后 S2 露出真相（未关闭 + 泄漏） |
| M2 | **`lsof` 自污染 fd 计数** | `lsof -p <self>` 的 stdout/stderr 管道给本进程 +2 fd ⇒ `fds Δ` 偏高（S1-https 曾出现假 `+2`） | 增列 `/dev/fd` 无偏差计数并列登记（不替换登记口径） |
| M3 | **resolver 混淆变量** | https 腿原用 `localhost`（触发 DNS socket 常驻 +1 fd），http 腿用 `127.0.0.1` ⇒ TLS 与「域名解析」两个自变量混在一起 | 证书 SAN 同时含 `localhost`/`127.0.0.1`，两腿统一走 `127.0.0.1` ⇒ TLS 成为唯一自变量 |

> **M1 教训**：三案若不严格隔离自变量，「对照组」会被悄悄换成「实验组」而**产出假阳性结论**。
> 这正是 §4.3 要求「机械判定 + 服务端侧独立证据」的价值——客户端自述曾显示 S2「全绿」。

## 5. 未采信项声明（AC-3 口径）

- 「连接已关闭」**只**采信 mock **服务端侧** `read` 的返回值（`Ok(0)` 或关闭类 `Err`），
  逐条带时间戳记录在上表各 log 的 `MOCK peer-closed ...` 行。
- 客户端侧的 `outcome` 字段**仅**用于区分「读返回错误 / 读到 EOF / 未超时」，
  不作为「关闭」证据。
- TLS 腿的服务端侧观测量形式为
  `peer closed connection without sending TLS close_notify`（rustls 对端未发关闭通知即断开）
  ——**同样是「对端已断开」的服务端侧证据**，且是**期望**行为（客户端超时后直接析构 socket，
  不发 TLS close_notify）。
