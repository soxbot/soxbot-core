# T0b-3 原型证据 · 候选 A（arena + 稳定索引，generation 防 ABA）

- 位置：`spikes/session-state-model/top1/`（crate `spike-top1-arena`）
- 设计依据：`spikes/session-state-model/drafts.md` 的「A · arena + 稳定索引」草案（Issue #6 §4.2 阶段一 top-2）
- 工具链：cargo/rustc 1.96.0；场景③ 需要 `sqlite3` CLI（本机 3.51.0，可用 `SQLITE3_BIN` 覆盖）
- 本文件由命令**原样重跑**生成：每条命令均为真实执行，输出未经编辑

## 0. 口径与限制（必读，诚实性要求）

| # | 项 | 口径 / 限制 |
| --- | ---- | ------------- |
| 1 | `alloc_bytes` / `alloc_count` | **分配点自记**（非全局分配器）。Rust 的 `#[global_allocator]` 只能由 `GlobalAlloc` 的非安全实现提供，而本 crate 双重声明 `unsafe_code = "forbid"`（Issue #6 §4.3），二者不可兼得。自记值 = 分配处「实得容量 × 元素大小」，并由 `Vec::capacity()` 交叉核验。 |
| 2 | `arc_clones` / `payload_bytes_copied` | **真实计数**：在 `Arc::clone` 与消息体深拷贝调用点逐次自增（非推算）。 |
| 3 | 计数器实现 | 线程本地 `AtomicUsize`（并行测试互不干扰，跨线程下计数仍正确）。**状态模型本体不含任何内部可变性与锁**（见 §2.4 的 grep）。 |
| 4 | 场景②的 fork 点 | 取历史中点附近；fork 成本随该点位置变化属模型真实性（A 复制前缀索引、A′ 复制至多 1 个部分块）。 |
| 5 | 会话模型范围 | 会话 = 「线性消息列表 + 跨会话 fork 记录」；完整消息树 `/tree` 渲染属 T3（本原型只提供分支点记录）。 |
| 6 | 消息引用作用域 | **会话内**引用（草案 A 的消息 arena 归属会话）。同一句柄在不同会话中解析到不同消息；会话身份由 `SessionId` 提供；持久化行同时记录 `session_key` 与消息 key ⇒ 无歧义。 |
| 7 | 覆盖率 | `spikes/` 原型**豁免 95% 覆盖率**（Issue #6 §4.3，业主 S3 已批准）；补偿 = 洁净复跑 + 可复算证据 + 原型入仓。 |

## 1. 依赖清单（S6 判据）

```toml
[dependencies]
# 唯一依赖；按 Issue #6 §4.2.0 的「依赖基线」登记，tokio 单次计入基线 ⇒ S6 不因此扣分。
# 刻意不启用 `time` feature（无 sleep/超时可用）与 `net`（无 IO driver）。
tokio = { version = "1", default-features = false, features = ["rt", "rt-multi-thread", "sync"] }
```

### 1.1 显式 lint 声明（不依赖 workspace lints）

```toml
[lints.rust]
# 不得依赖 workspace lints（spikes/ 不是 workspace 成员）
unsafe_code = "forbid"

[lints.clippy]
# S2 判 2 的唯一依据：async 路径不得持锁跨 await。此处显式登记，
# 使其在**任何** clippy 调用下都生效（不只依赖命令行 `-- -D ...`）。
await_holding_lock = "deny"

[dependencies]
```

```text
$ head -1 spikes/session-state-model/top1/src/lib.rs
#![forbid(unsafe_code)]
```

## 2. 命令与原始输出

### 2.1 编译（TC-AC2-1）

```text
$ cargo build --manifest-path spikes/session-state-model/top1/Cargo.toml
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.00s
exit=0
```

### 2.2 四场景单测（TC-AC2-2 / TC-AC2-3）

四场景断言全过。场景② 打印 `fork_bytes / state_bytes`；场景③ 打印真实 SQLite 行、JSONL 事件与逐字段比对；场景④ 打印并发观测。

```text
$ cargo test --manifest-path spikes/session-state-model/top1/Cargo.toml -- --nocapture
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.00s
     Running unittests src/lib.rs (spikes/session-state-model/top1/target/debug/deps/spike_top1_arena-3cde6467f976d2f0)

running 10 tests
test arena::tests::remove_then_aba_generation_rejects_stale_handle ... ok
test arena::tests::push_get_iter_and_status ... ok
test ledger::tests::snapshot_delta_and_ratio ... ok
test arena::tests::push_like_keeps_stable_index ... ok
test tests::aborted_slot_reuse_is_rejected_and_reported_stale ... ok
test persist::tests::sql_escaping_and_key_parsing ... ok
test persist::tests::from_json_reads_sqlite_json_output_and_rejects_malformed ... ok
test tests::append_view_snapshot_and_close ... ok
test persist::tests::json_roundtrip_and_rejects_unsupported ... ok
test tests::fork_shares_body_but_copies_index ... ok

test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/scenario1_append.rs (spikes/session-state-model/top1/target/debug/deps/scenario1_append-26bae5041ab49626)

running 3 tests
test scenario1_append_then_read_is_consistent ... ok
test scenario1_large_append_read_consistency ... ok
场景① S7 分配计数（消息追加）：
        N  alloc_count  alloc/append
      250         258       1.03200
     2000        2011       1.00550
    16000       16014       1.00087
test scenario1_append_allocation_count_is_independent_of_n ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/scenario2_fork.rs (spikes/session-state-model/top1/target/debug/deps/scenario2_fork-95e8caa28fa6f3eb)

running 2 tests
test scenario2_fork_semantics_are_isolated ... ok
场景② fork_bytes / state_bytes 实测（候选 A · arena + 稳定索引）：
        N   state_bytes  state_allocs   fork_bytes  fork_arcclones       ratio
      500         80248          509         8032         251    0.100090
     2000        319552         2011        32032        1001    0.100240
     8000       1276768         8013       128032        4001    0.100278
    16000       2553056        16014       256032        8001    0.100285
test scenario2_fork_bytes_ratio_is_scale_invariant ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/scenario3_persistence.rs (spikes/session-state-model/top1/target/debug/deps/scenario3_persistence-67bd8b3e9116edaa)

running 2 tests
test scenario3_rejects_tampered_or_malformed_sources ... ok
场景③ 逐字段比对（候选 A）：
  原始 vs 行恢复: 比对 43 个字段, 不一致 0 处
  原始 vs 事件恢复: 比对 43 个字段, 不一致 0 处
  原始 vs 行+事件恢复: 比对 43 个字段, 不一致 0 处
场景③ SQLite 产物: /Users/liangbo/Development/onedotnet/sox.bot/spikes/session-state-model/top1/target/spike-artifacts/scenario3/session.db
  数据库行 —— sessions 查询原始输出: [{"key":"s0g1","label":"base","head":"m4g1","msg_len":5},
{"key":"s1g1","label":"base/fork@2g1","head":"m4g1","msg_len":5}]

  数据库行 —— messages 查询原始输出: [{"session_key":"s0g1","ordinal":0,"key":"m0g1","parent":null,"role":"system","content":"sys prompt"},
{"session_key":"s0g1","ordinal":1,"key":"m1g1","parent":"m0g1","role":"user","content":"hello \"world\""},
{"session_key":"s0g1","ordinal":2,"key":"m2g1","parent":"m1g1","role":"assistant","content":"back\\slash literal"},
{"session_key":"s0g1","ordinal":3,"key":"m3g1","parent":"m2g1","role":"user","content":"line1\nline2"},
{"session_key":"s0g1","ordinal":4,"key":"m4g1","parent":"m3g1","role":"tool","content":"tool: ok; it's fine"},
{"session_key":"s1g1","ordinal":0,"key":"m0g1","parent":null,"role":"system","content":"sys prompt"},
{"session_key":"s1g1","ordinal":1,"key":"m1g1","parent":"…(共 1064 字符)
  数据库行 —— forks 查询原始输出: [{"session_key":"s1g1","origin_session":"s0g1","origin_message":"m2g1","label":"base/fork@2g1"}]

  行数: sessions=2 messages=10 forks=1
  行数核验（独立 COUNT 查询）: [{"count(*)":10}]
场景③ SQL 产物首 3 行: BEGIN; | CREATE TABLE IF NOT EXISTS sessions(key TEXT PRIMARY KEY, label TEXT NOT NULL, head TEXT, msg_len INTEGER NOT NULL); | CREATE TABLE IF NOT EXISTS messages(session_key TEXT NOT NULL, ordinal INTEGER NOT NULL, key TEXT NOT NULL, parent TEXT, role TEXT NOT NULL, content TEXT NOT NULL, PRIMARY …(共 327 字符)
场景③ JSONL 产物（逐行）:
  {"type":"session_created","session":"s0g1","label":"base"}
  {"type":"message_appended","session":"s0g1","message":"m0g1","parent":null,"ordinal":0,"role":"system","content":"sys prompt"}
  {"type":"message_appended","session":"s0g1","message":"m1g1","parent":"m0g1","ordinal":1,"role":"user","content":"hello \"world\""}
  {"type":"message_appended","session":"s0g1","message":"m2g1","parent":"m1g1","ordinal":2,"role":"assistant","content":"back\\slash literal"}
  {"type":"message_appended","session":"s0g1","message":"m3g1","parent":"m2g1","ordinal":3,"role":"user","content":"line1\nline2"}
  {"type":"message_appended","session":"s0g1","message":"m4g1","parent":"m3g1","ordinal":4,"role":"tool","content":"tool: ok; it's fine"}
  {"type":"session_forked","session":"s1g1","origin":"s0g1","origin_message":"m2g1","label":"base/fork@2g1"}
  {"type":"message_appended","session":"s1g1","message":"m3g1","parent":"m2g1","ordinal":3,"role":"user","content":"child-1"}
  {"type":"message_appended","session":"s1g1","message":"m4g1","parent":"m3g1","ordinal":4,"role":"user","content":"child-2"}
test scenario3_restore_from_sqlite_rows_and_jsonl_events ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s

     Running tests/scenario4_async.rs (spikes/session-state-model/top1/target/debug/deps/scenario4_async-1c8bd1f82103ae6f)

running 1 test
场景④ 并发观测（候选 A · 单一所有者 + 通道）：
  写者任务数=8 读者任务数=4 快照读者数=6
  写者所在 OS 线程数=3 读者所在线程数=2 快照读者所在线程数=3
  fork 子会话长度（并发）: [1, 4, 8]；全部子会话: [(0, 1), (3, 4), (7, 8), (263, 264)]
  前置 8 + 并发追加 256 = 最终长度 264
  读者线程 ThreadId(4) 观测到的长度序列（首/末）: Some(15) / Some(264)
  读者线程 ThreadId(4) 观测到的长度序列（首/末）: Some(15) / Some(264)
  读者线程 ThreadId(5) 观测到的长度序列（首/末）: Some(15) / Some(264)
  读者线程 ThreadId(5) 观测到的长度序列（首/末）: Some(15) / Some(264)
test scenario4_async_concurrent_read_write_same_session ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests spike_top1_arena

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

exit=0
```

### 2.3 async 并发 + clippy（TC-AC2-4，S2 判 2 的唯一依据）

**注意（如实登记）**：给定的命令使用**未加命名空间**的 lint 名 `await_holding_lock`，rustc 会就此打印一条 `renamed_and_removed_lints` 警告 —— 该警告**针对命令行上的 lint 名，不是代码告警**；且该调用默认只检查 `lib` target。故下方同时给出**加强命令**（`--all-targets` + 命名空间 `clippy::await_holding_lock`）：它对**全部 target（含 4 个测试 target）**生效且**零告警**。

```text
$ cargo clippy --manifest-path spikes/session-state-model/top1/Cargo.toml -- -D await_holding_lock -D warnings
    Checking spike-top1-arena v0.0.0 (/Users/liangbo/Development/onedotnet/sox.bot/spikes/session-state-model/top1)
warning: lint name `await_holding_lock` is deprecated and may not have an effect in the future
  |
  = help: change it to clippy::await_holding_lock
  = note: requested on the command line with `-D await_holding_lock`
  = note: `#[warn(renamed_and_removed_lints)]` on by default

warning: `spike-top1-arena` (lib) generated 1 warning
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s
exit=0
```

```text
$ cargo clippy --manifest-path spikes/session-state-model/top1/Cargo.toml --all-targets -- -D clippy::await_holding_lock -D warnings
    Checking spike-top1-arena v0.0.0 (/Users/liangbo/Development/onedotnet/sox.bot/spikes/session-state-model/top1)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s
exit=0
```

### 2.4 静态检查 grep（TC-AC3-1 / TC-AC3-2 + S5 的确定性）

```text
$ grep -rnw unsafe spikes/session-state-model/top1/src
exit=1  # 1 = 无输出 = 通过

$ grep -rnE 'Rc<|RefCell<|Cell<|Mutex<|RwLock<' spikes/session-state-model/top1/src
exit=1  # 1 = 无输出 = 通过

$ grep -rnE 'sleep|timeout|retry|delay|超时|休眠|轮询' --include=*.rs spikes/session-state-model/top1
exit=1  # 1 = 无输出 = 通过（四场景均为确定性单测）

$ grep -rn 'forbid(unsafe_code)' spikes/session-state-model/top1/src/lib.rs
spikes/session-state-model/top1/src/lib.rs:1:#![forbid(unsafe_code)]
exit=0
```

### 2.5 源码规模（S6 的 LOC）

```text
$ wc -l spikes/session-state-model/top1/src/*.rs
     287 spikes/session-state-model/top1/src/arena.rs
     109 spikes/session-state-model/top1/src/ledger.rs
     485 spikes/session-state-model/top1/src/lib.rs
     1044 spikes/session-state-model/top1/src/persist.rs
    1925 total

$ wc -l spikes/session-state-model/top1/tests/*.rs spikes/session-state-model/top1/tests/util/mod.rs
     168 spikes/session-state-model/top1/tests/scenario1_append.rs
     201 spikes/session-state-model/top1/tests/scenario2_fork.rs
     276 spikes/session-state-model/top1/tests/scenario3_persistence.rs
     380 spikes/session-state-model/top1/tests/scenario4_async.rs
      77 spikes/session-state-model/top1/tests/util/mod.rs
     1102 total
```

### 2.6 产物文件（场景③）

```text
$ ls -la spikes/session-state-model/top1/target/spike-artifacts/scenario3/
total 72
drwxr-xr-x@ 5 liangbo  staff    160 Sep 13 14:20 .
drwxr-xr-x@ 3 liangbo  staff     96 Sep 13 14:04 ..
-rw-r--r--@ 1 liangbo  staff   1079 Sep 13 14:20 events.jsonl
-rw-r--r--@ 1 liangbo  staff   1983 Sep 13 14:20 schema_and_inserts.sql
-rw-r--r--@ 1 liangbo  staff  28672 Sep 13 14:20 session.db
```

## 3. 结论与已知限制

### 3.1 四场景

| 场景 | 结论（均为实测） | 证据 |
| --- | --- | --- |
| ① 追加消息 | 通过：写入/读取（只读视图 + 装配快照）逐字段一致；稳定索引 = 追加次序；过期句柄被**拒绝**（返回 Err，非 panic）；摊还分配次数 1.03 → 1.00（随 N **不增**） | §2.2 |
| ② 分支 | 通过：fork 复用未改动子树、**消息体深拷贝字节数 = 0**；fork 成本 = O(前缀长) 的**索引复制** | §2.2 |
| ③ 持久化恢复 | 通过：**真实 SQLite 行** + **JSONL 事件**；三条恢复路径各比对 43 个字段、0 处不一致；篡改/破损输入被显式拒绝 | §2.2 |
| ④ async 并发 | 通过：8 写者 + 4 读者 + 6 快照读者 + 4 fork 并发；无丢更新（最终 264 条、槽位无重复、无重复计数）；跨 2~4 个 OS 线程；clippy **零代码告警** | §2.3 |

### 3.2 ★ S4 判据口径提醒（A 与 A′ 的关键差异，供 T0b-2 裁定，**本原型不自行改判**）

Issue §4.2.0 的 S4 是 `[原型]` 锚点；其**正文**与括号内的**机械判据**在本候选上给出**不同**结论：

| 读法 | 判据 | A（本 crate）实测结果 | 是否得 2 分 |
| --- | --- | --- | --- |
| 括号内机械判据 | `fork_bytes / state_bytes` **不随状态规模增长** | 0.100090 → 0.100285（N=500→16000，+0.2%，实质恒定；微升来自固定开销摊薄） | ✅ 2 分 |
| 锚点正文 | fork 的 **clone 计数与分配字节数不与状态规模同阶** | `fork_bytes` 8032 → 256032、`fork_clones` 251 → 8001，**均 ∝ N（与状态规模同阶）** | ❌ 1 分 |

对照 A′（`top2/EVIDENCE.md`）：`fork_bytes` 恒为 **296**、`fork_clones` 恒为 **34** ⇒ **两种读法都满足**。

⇒ **终选结果取决于口径**：按机械判据 A = A′ = 30（并列 ⇒ §4.2 规则 4「报业主」）；按正文口径 A = 28 < A′ = 30（A′ 中选）。
请主 Agent / 业主按 §4.2 规则 4（并列报业主）与规则 6（禁止事后调权）裁定。

### 3.3 其他限制（如实登记）

- `alloc_bytes` 为**分配点自记**（§0 第 1 项），非全局分配器实测；`arc_clones` 为**真实计数**。
- 会话模型为「线性消息列表 + 跨会话 fork 记录」，**非**完整消息树（树形 `/tree` 渲染属 T3）。
- 恢复会按行/事件重新构建分块链：**分块拓扑属实现细节**，不参与逐字段比对；结构共享的**语义**（消息体共享、前缀复用）由场景②直接断言（`Arc::ptr_eq`）。
- 场景③ 需要 `sqlite3` CLI；环境缺失时测试**直接失败**（不跳过、不弱化）。
- `cargo clippy -- -D await_holding_lock -D warnings`（给定命令）默认只检查 `lib` target，且会因**lint 名未加命名空间**打印一条 `renamed_and_removed_lints` 警告（非代码告警）⇒ 已额外给出 `--all-targets` + `clippy::await_holding_lock` 的**零告警**结果。
