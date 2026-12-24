# ADR-080：`gate.sh` 入口提升 fd 软上限（并发测试 EMFILE ⇒ ECONNREFUSED 假红的根因修复）

- 状态：Accepted（2026-12-24）
- 关联：ADR-079（同一 flake 的取证）、`scripts/gate.sh`、`scripts/negative-tests.sh`（TC-FD-1）

## 背景：一个「看起来像网络故障」的门禁偶发红

`TC-AC3-2` 的 `91/1` 偶发，直接成因在 ADR-079 里已由失败现场定位到 `unit` 门禁：

```
thread 'run::tests::delegate_resume_no_role_with_budget_guard' panicked at run.rs:11520:
resume 成功：网络请求失败（http://127.0.0.1:54044/…）：io: Connection refused (os error 61)
```

症状是 `ECONNREFUSED`（os error 61），看起来像「本地 mock server 没起来」。ADR-079 当时
把确定性机理登记为「仍未定位」。本轮把它查清了。

## 根因：fd 耗尽 ⇒ `accept()` EMFILE ⇒ mock 线程丢掉 listener ⇒ 客户端 ECONNREFUSED

因果链（每一环都实测过）：

1. `cargo test --workspace` 并发跑全 workspace 测试，大量用例各自
   `TcpListener::bind("127.0.0.1:0")` 起 mock HTTP server、开 SQLite、起子进程。
2. macOS 的 fd **soft 上限默认仅 256**。
3. 并发峰值逼近上限时，mock server 线程里的 `listener.accept()` 返回
   `Os { code: 24, kind: Uncategorized, message: "Too many open files" }`（EMFILE）。
4. 该线程的写法是 `let Ok((mut sock, _)) = listener.accept() else { return; }` ——
   一失败就 `return`，**listener 随线程结束一起被丢弃**，端口被关闭。
5. 客户端（同一测试里的 run 链路）重试同一端口 ⇒ `ECONNREFUSED`。

实测证据：

- `ulimit -Sn 124` + `cargo test -p soxbot-runtime --lib`：**稳定复现**。插桩诊断打印
  `accept#2 失败：Os { code: 24, … "Too many open files" }`，紧接着就是客户端的
  `Connection refused (os error 61)`。`ulimit -n 128` 同样复现（大量 `Too many open files`）。
- `ulimit -n 140 / 150 / 200 / 256`：493 passed / 0 failed。
- `ulimit -n 4096`：**连跑 3 次 493 passed / 0 failed**。
- 本机 `ulimit -Sn` = **256**、`ulimit -Hn` = unlimited —— 即**默认配置就贴着危险线**，
  这解释了为何它只是「偶发」（取决于并发峰值是否恰好越过 256）。

顺带澄清 ADR-079 的一条排除结论：那里写「`ulimit -n` 耗尽会 101 failed、症状不同，已排除」。
**这个排除是错的**——当时压到 96 太狠，暴露的是另一批症状；真正的危险带是 **124–130 附近**，
表现为 `accept()` EMFILE ⇒ ECONNREFUSED。ADR-079 的原文保留（不篡改历史），以本条为准。

## 决策

在 `scripts/gate.sh` 的**入口**（`all` 与每个单门禁子命令）调用 `ensure_fd_budget()`：

- 读 `ulimit -Sn`；已 ≥ `GATE_FD_MIN`（默认 **4096**，可用同名环境变量覆盖）⇒ 静默返回。
- 否则读到 `ulimit -Hn`，目标值取 `min(GATE_FD_MIN, hard)`，执行 `ulimit -n <目标>`，
  再读回 soft 并打印一行诊断（提升成功 ⇒ 打印 `旧 → 新`；提升失败 ⇒ 打印警告）。
- **不 fail-closed**：拿不到 fd 预算不等于「测试该红」。硬上限不足时降到硬上限 + 警告，
  退出码不变（否则某些受限环境会把全部 11 个门禁判红，那才是真正的哑巴门禁）。

### 三条实现约束（都是踩过之后写下的）

1. **函数必须在当前 shell 调用，不得放进 `$( )`。** `ulimit` 只作用于当前 shell；一旦调用方
   写成 `x=$(ensure_fd_budget)`，函数体跑在命令替换开的子 shell 里，提升随子 shell 退出而
   消失，且**无任何报错**。故本函数**不产出 stdout**（诊断走 stderr），成功与否只反映在
   调用者的 `ulimit -Sn` 上。`TC-FD-1` 用「同一 shell 内调用后读 `ulimit -Sn`」锁这条。
2. **不把整段测试包进 `$( )` 再读 `ulimit`** —— 命令替换会开子 shell，读回来的永远是外层值。
   负例组用临时文件回传诊断、在同一 shell 内读 `ulimit -Sn`（这一坑在本组自测时踩了两次）。
3. **`ulimit -Sn 124` 会连带把 hard 降到 124**（soft 不得高于 hard）⇒ 想构造「soft 低、
   hard 高」必须显式设 `ulimit -Hn` 后再设 soft，否则 `ulimit -n 4096` 会 `Operation not permitted`。

## 这不是判据放宽

- 没有跳测、没有改断言、没有动任何阈值（94% 区域 / 90% 增量 / 90% 分支原封不动）。
- 改的是**环境预算**：让「环境不足」不再伪装成「测试失败」。ADR-079 记的失败现场里，
  那条 panic 指向的代码本身没有任何问题。

## 负例覆盖：TC-FD-1

`scripts/negative-tests.sh` 新增 TC-FD-1（**刻意放在开源守卫之外**，判据只依赖
`scripts/gate.sh` 的 `ensure_fd_budget`，不读内部流程文档），8 条断言：

1. 判据函数定义唯一（恰 1 处）；启动路径确实调用它（防死函数）。
2. (i) soft 124 + hard unlimited ⇒ 提升到 4096，并打印 `软上限 … →` 诊断。
3. (ii) soft 已足 ⇒ 不改动、不打印（静默）。
4. (iii) hard 1024 < 目标 ⇒ 降到 1024 并打印警告（不 fail-closed）。

**非恒真已验证**：把 `ulimit -n "${want}"` 改成 no-op 后实测 **5 passed / 3 failed**
（(i) 的提升、(i) 的诊断、(iii) 的降级三条转红），恢复后 **8 passed / 0 failed**。

## 边界（未做 / 不承诺）

- **只在 `gate.sh` 入口提升**：直接跑 `cargo test`（不经 gate.sh）仍受环境 soft 上限约束。
  这是有意的——门禁是唯一的判定入口，不该把环境改动藏进测试代码。
- **没有改 mock server 的 `accept()` 错误处理**（29 处 `listener.accept()`，其中 7 处是
  `else { return; }` 或 `break`）。严格说「一次 EMFILE 就永久丢 listener」本身也是脆弱写法，
  但那是测试夹具的健壮性问题，与本次根因（fd 预算不足）不同层；改它要动 7 处夹具，
  收益远小于改入口一处。**登记为已知边界，未读作已闭合。**
- **`ulimit -Hn` 为硬性低值的环境**（如容器 `--ulimit nofile=1024:1024`）只能拿到 1024，
  会打印警告。是否足够取决于并发度，未做压测标定。
- 本修复**不解释** `TC-AC3-2 M2 复用未生效` 的**另一个**成因（BEFORE 的 `unit` 失败导致
  没有 coverage JSON）——那条是纯派生：unit 红了就必然没有 JSON。根因是 unit 偶发红，
  也就是本条。
