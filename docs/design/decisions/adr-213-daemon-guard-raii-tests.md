# ADR-213：测试里的 daemon 子进程改用 RAII 守卫回收（治本）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-212（清扫兜底）· `crates/cli/tests/cli_entry.rs` · `crates/cli/tests/ac7_events_resume_backfill.rs`

## 1. 背景

ADR-212 加了**清扫**（`sweep-orphans.sh`）兜底，但那是收尾卫生 —— 泄漏源没修，
每跑一次测试还会再攒一批。实测一次清扫抓到 30 个孤儿，其中 11 个是 `soxbot runtime start`
（最长存活 4 天 5 小时，各占一批 loopback 端口）。

**根因（逐行查证）**：`runtime start` 是**常驻**进程，测试 spawn 它后必须 kill+wait。
但 6 处 spawn 点（`cli_entry.rs` 5 + `ac7_events_resume_backfill.rs` 1）把清理写在
**函数末尾**：

```rust
let mut child = bin().args(["runtime", "start"]).spawn()?;
// … 中间一堆 assert!/expect …
let _ = child.kill();       // ← panic 时到不了这里
let _ = child.wait();
let _ = std::fs::remove_file(&socket);
```

⇒ 中途任何 `assert!` / `expect` panic，**清理被跳过** ⇒ daemon 变 `ppid=1` 孤儿继续空转。

## 2. 决策

**RAII 守卫**：`struct DaemonGuard { child: Child, socket: PathBuf }`，`Drop` 里做
`kill + wait + remove_file(socket)`。**Drop 在 panic 展开时也会跑** ⇒ 把「清理」从
「末尾的一条语句」变成「作用域的属性」（Rust 惯用的 unwind-safe 形态）。

- 两个集成测试文件各**自足一份**（集成测试各自独立链接库，看不到彼此 helper；
  `ac7_events_resume_backfill.rs` 里 `bin()` / `spawn_canned_sse_provider` 已是同型自足副本）。
- `shutdown()` 幂等；正常路径用 `finish()`（消费 self）显式收尾，`Drop` 兜底。
- 一处特例（`cli_entry.rs:1278` 的 deny-verdict 测试）需要「先杀 daemon 再 join 线程」，
  用 `guard.shutdown(); let _ = run_handle.join();` 保持原顺序。
- `run_daemon_start_locked` 需要「kill 后读 stdout/stderr（EOF 才返回）」⇒ 用
  `guard.child_mut()` 取句柄，保持原语义。

## 3. 验证

| 项 | 结果 |
| --- | --- |
| **panic 路径判据**（临时探针：造真 daemon → 打印 pid → `panic!`） | panic 后 **pid 已死**；`ppid=1` 且 argv 在本仓 `target/` 下的进程数 **0** |
| `cli_entry` 全量 | **31 passed / 0 failed**（29.29s） |
| `ac7_events_resume_backfill` | **1 passed / 0 failed** |
| 事后孤儿 | `awk '$2==1' \| grep <repo>/target/` ⇒ **0** |
| 编译警告 | 新增 **0**（`unused mut` 逐处修掉：`finish()` 消费 self 的处不需 `mut`，`shutdown()` 的处需要） |

## 4. 边界（如实）

- 只修了 `runtime start` 的 6 处 spawn（`grep` 确认 `crates/` 内 `runtime start` 的
  测试级 spawn 点就这 6 处）。
- **其他测试二进制**（`soxbot_cli-*` / `soxbot_runtime-*` 那些孤儿）**不是**这批 spawn 产生的
  —— 它们由 `cargo test` 自己拉起，孤儿成因是 cargo 被强杀（超时/取消）后子进程逃逸，
  属另一形态，本轮未查。
- `DaemonGuard` 只管「测试自己 spawn 的 daemon」；若某测试**故意**让 daemon 活到函数外
  （当前无此例），守卫会把它收掉。
- 清扫（ADR-212）保留 —— 它兜的是**外力中断**（cargo 被 kill、CI 取消）那一类，守卫兜不到。
