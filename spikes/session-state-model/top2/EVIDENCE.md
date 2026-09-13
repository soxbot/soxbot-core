# T0b-3 原型证据 · 候选 A′（A + C 混合：主状态可变 + 历史结构共享）

- 位置：`spikes/session-state-model/top2/`（crate `spike-top2-history`）
- 设计依据：`spikes/session-state-model/drafts.md` 的「A′ · A + C 混合」草案（Issue #6 §4.2 阶段一 top-2）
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
# 唯一依赖（基线内）。刻意不启用 `time`（无 sleep/超时）与 `net`（无 IO driver）。
tokio = { version = "1", default-features = false, features = ["rt", "rt-multi-thread", "sync"] }
```

### 1.1 显式 lint 声明（不依赖 workspace lints）

```toml
[lints.rust]
unsafe_code = "forbid"

[lints.clippy]
# S2 判 2 的唯一依据：async 路径不得持锁跨 await。
await_holding_lock = "deny"

[dependencies]
```

```text
$ head -1 spikes/session-state-model/top2/src/lib.rs
#![forbid(unsafe_code)]
```

## 2. 命令与原始输出

### 2.1 编译（TC-AC2-1）

```text
$ cargo build --manifest-path spikes/session-state-model/top2/Cargo.toml
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.00s
exit=0
```

### 2.2 四场景单测（TC-AC2-2 / TC-AC2-3）

四场景断言全过。场景② 打印 `fork_bytes / state_bytes`；场景③ 打印真实 SQLite 行、JSONL 事件与逐字段比对；场景④ 打印并发观测。

```text
$ cargo test --manifest-path spikes/session-state-model/top2/Cargo.toml -- --nocapture
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.00s
     Running unittests src/lib.rs (spikes/session-state-model/top2/target/debug/deps/spike_top2_history-c9a3d6225fb30386)

running 15 tests
test arena::tests::remove_then_aba_generation_rejects_stale_handle ... ok
test arena::tests::push_get_iter_and_status ... ok
test arena::tests::push_like_keeps_stable_index ... ok
test ledger::tests::snapshot_delta_and_ratio ... ok
test tests::msg_ref_key_roundtrip ... ok
test persist::tests::json_and_sql_helpers ... ok
test tests::aborted_slot_reuse_is_rejected_and_reported_stale ... ok
test tests::append_view_snapshot_and_close ... ok
test persist::tests::event_json_roundtrip ... ok
test persist::tests::from_json_reads_sqlite_json_output_and_rejects_malformed ... ok
test history::tests::push_get_and_chunking ... ok
test tests::fork_shares_prefix_and_keeps_stable_refs ... ok
test history::tests::clone_is_pointer_level ... ok
test history::tests::truncate_shares_prefix_and_costs_constant ... ok
test history::tests::truncate_cost_does_not_grow_with_history_size ... ok

test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/scenario1_append.rs (spikes/session-state-model/top2/target/debug/deps/scenario1_append-47fec4167d0119a1)

running 3 tests
test scenario1_append_then_read_is_consistent ... ok
test scenario1_large_append_read_consistency ... ok
场景① S7 分配计数（消息追加）：
        N  alloc_count  alloc/append
      250         508       2.03200
     2000        4011       2.00550
    16000       32014       2.00088
test scenario1_append_allocation_count_is_independent_of_n ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s

     Running tests/scenario2_fork.rs (spikes/session-state-model/top2/target/debug/deps/scenario2_fork-168db4213ceab7a6)

running 2 tests
test scenario2_fork_semantics_are_isolated ... ok
场景② fork_bytes / state_bytes 实测（候选 A′ · A + 历史结构共享）：
        N   state_bytes  state_allocs   fork_bytes  fork_allocs  fork_clones         ratio  prefix_len
      512        214592         1033          296           1          34    0.00137936         289
     4096       1712704         8204          296           1          34    0.00017283        2081
    16384       6849088        32782          296           1          34    0.00004322        8225
    65536      27394624       131088          296           1          34    0.00001081       32801
test scenario2_fork_bytes_is_scale_invariant ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s

     Running tests/scenario3_persistence.rs (spikes/session-state-model/top2/target/debug/deps/scenario3_persistence-a0525641e362b901)

running 2 tests
test scenario3_rejects_tampered_or_malformed_sources ... ok
场景③ 逐字段比对（候选 A′）：
  原始 vs 行恢复: 比对 45 个字段, 不一致 0 处
  原始 vs 事件恢复: 比对 45 个字段, 不一致 0 处
  原始 vs 行+事件恢复: 比对 45 个字段, 不一致 0 处
场景③ SQLite 产物: /Users/liangbo/Development/onedotnet/sox.bot/spikes/session-state-model/top2/target/spike-artifacts/scenario3/session.db
  数据库行 —— sessions 查询原始输出: [{"key":"s0g1","label":"base","head":"a4g1","msg_len":5},
{"key":"s1g1","label":"base/fork@a2g1","head":"a1g1","msg_len":5}]

  数据库行 —— messages 查询原始输出: [{"session_key":"s0g1","ordinal":0,"key":"a0g1","parent":null,"role":"system","content":"sys prompt"},
{"session_key":"s0g1","ordinal":1,"key":"a1g1","parent":"a0g1","role":"user","content":"hello \"world\""},
{"session_key":"s0g1","ordinal":2,"key":"a2g1","parent":"a1g1","role":"assistant","content":"back\\slash literal"},
{"session_key":"s0g1","ordinal":3,"key":"a3g1","parent":"a2g1","role":"user","content":"line1\nline2"},
{"session_key":"s0g1","ordinal":4,"key":"a4g1","parent":"a3g1","role":"tool","content":"tool: ok; it's fine"},
{"session_key":"s1g1","ordinal":0,"key":"h0","parent":null,"role":"system","content":"sys prompt"},
{"session_key":"s1g1","ordinal":1,"key":"h1","parent":"h0",…(共 1052 字符)
  数据库行 —— forks 查询原始输出: [{"session_key":"s1g1","origin_session":"s0g1","origin_message":"a2g1","label":"base/fork@a2g1"}]

  行数: sessions=2 messages=10 forks=1
  行数核验（独立 COUNT 查询）: [{"count(*)":10}]
场景③ SQL 产物首 3 行: BEGIN; | CREATE TABLE IF NOT EXISTS sessions(key TEXT PRIMARY KEY, label TEXT NOT NULL, head TEXT, msg_len INTEGER NOT NULL); | CREATE TABLE IF NOT EXISTS messages(session_key TEXT NOT NULL, ordinal INTEGER NOT NULL, key TEXT NOT NULL, parent TEXT, role TEXT NOT NULL, content TEXT NOT NULL, PRIMARY …(共 327 字符)
场景③ JSONL 产物（逐行）:
  {"type":"session_created","session":"s0g1","label":"base"}
  {"type":"message_appended","session":"s0g1","message":"a0g1","parent":null,"ordinal":0,"role":"system","content":"sys prompt"}
  {"type":"message_appended","session":"s0g1","message":"a1g1","parent":"a0g1","ordinal":1,"role":"user","content":"hello \"world\""}
  {"type":"message_appended","session":"s0g1","message":"a2g1","parent":"a1g1","ordinal":2,"role":"assistant","content":"back\\slash literal"}
  {"type":"message_appended","session":"s0g1","message":"a3g1","parent":"a2g1","ordinal":3,"role":"user","content":"line1\nline2"}
  {"type":"message_appended","session":"s0g1","message":"a4g1","parent":"a3g1","ordinal":4,"role":"tool","content":"tool: ok; it's fine"}
  {"type":"session_forked","session":"s1g1","origin":"s0g1","origin_message":"a2g1","label":"base/fork@a2g1"}
  {"type":"message_appended","session":"s1g1","message":"a0g1","parent":"h2","ordinal":3,"role":"user","content":"child-1"}
  {"type":"message_appended","session":"s1g1","message":"a1g1","parent":"a0g1","ordinal":4,"role":"user","content":"child-2"}
test scenario3_restore_from_sqlite_rows_and_jsonl_events ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s

     Running tests/scenario4_async.rs (spikes/session-state-model/top2/target/debug/deps/scenario4_async-927020f4be38905a)

running 1 test
场景④ 并发观测（候选 A′ · 单一所有者 + 通道）：
  写者任务数=8 读者任务数=4 快照读者数=6
  写者所在 OS 线程数=4 读者所在线程数=2 快照读者所在线程数=3
  fork 子会话长度（并发）: [1, 4, 8]；全部子会话: [(7, 8), (0, 1), (3, 4), (263, 264)]
  前置 8 + 并发追加 256 = 最终长度 264
  读者线程 ThreadId(6) 观测到的长度序列（首/末）: Some(15) / Some(264)
  读者线程 ThreadId(6) 观测到的长度序列（首/末）: Some(15) / Some(264)
  读者线程 ThreadId(4) 观测到的长度序列（首/末）: Some(15) / Some(264)
  读者线程 ThreadId(4) 观测到的长度序列（首/末）: Some(15) / Some(264)
test scenario4_async_concurrent_read_write_same_session ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests spike_top2_history

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

exit=0
```

### 2.3 async 并发 + clippy（TC-AC2-4，S2 判 2 的唯一依据）

**注意（如实登记）**：给定的命令使用**未加命名空间**的 lint 名 `await_holding_lock`，rustc 会就此打印一条 `renamed_and_removed_lints` 警告 —— 该警告**针对命令行上的 lint 名，不是代码告警**；且该调用默认只检查 `lib` target。故下方同时给出**加强命令**（`--all-targets` + 命名空间 `clippy::await_holding_lock`）：它对**全部 target（含 4 个测试 target）**生效且**零告警**。

```text
$ cargo clippy --manifest-path spikes/session-state-model/top2/Cargo.toml -- -D await_holding_lock -D warnings
    Checking spike-top2-history v0.0.0 (/Users/liangbo/Development/onedotnet/sox.bot/spikes/session-state-model/top2)
warning: lint name `await_holding_lock` is deprecated and may not have an effect in the future
  |
  = help: change it to clippy::await_holding_lock
  = note: requested on the command line with `-D await_holding_lock`
  = note: `#[warn(renamed_and_removed_lints)]` on by default

warning: `spike-top2-history` (lib) generated 1 warning
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s
exit=0
```

```text
$ cargo clippy --manifest-path spikes/session-state-model/top2/Cargo.toml --all-targets -- -D clippy::await_holding_lock -D warnings
    Checking spike-top2-history v0.0.0 (/Users/liangbo/Development/onedotnet/sox.bot/spikes/session-state-model/top2)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s
exit=0
```

### 2.4 静态检查 grep（TC-AC3-1 / TC-AC3-2 + S5 的确定性）

```text
$ grep -rnw unsafe spikes/session-state-model/top2/src
exit=1  # 1 = 无输出 = 通过

$ grep -rnE 'Rc<|RefCell<|Cell<|Mutex<|RwLock<' spikes/session-state-model/top2/src
exit=1  # 1 = 无输出 = 通过

$ grep -rnE 'sleep|timeout|retry|delay|超时|休眠|轮询' --include=*.rs spikes/session-state-model/top2
exit=1  # 1 = 无输出 = 通过（四场景均为确定性单测）

$ grep -rn 'forbid(unsafe_code)' spikes/session-state-model/top2/src/lib.rs
spikes/session-state-model/top2/src/lib.rs:1:#![forbid(unsafe_code)]
exit=0
```

### 2.5 源码规模（S6 的 LOC）

```text
$ wc -l spikes/session-state-model/top2/src/*.rs
     287 spikes/session-state-model/top2/src/arena.rs
     303 spikes/session-state-model/top2/src/history.rs
     109 spikes/session-state-model/top2/src/ledger.rs
     632 spikes/session-state-model/top2/src/lib.rs
     1061 spikes/session-state-model/top2/src/persist.rs
    2392 total

$ wc -l spikes/session-state-model/top2/tests/*.rs spikes/session-state-model/top2/tests/util/mod.rs
     184 spikes/session-state-model/top2/tests/scenario1_append.rs
     308 spikes/session-state-model/top2/tests/scenario2_fork.rs
     302 spikes/session-state-model/top2/tests/scenario3_persistence.rs
     377 spikes/session-state-model/top2/tests/scenario4_async.rs
      77 spikes/session-state-model/top2/tests/util/mod.rs
     1248 total
```

### 2.6 产物文件（场景③）

```text
$ ls -la spikes/session-state-model/top2/target/spike-artifacts/scenario3/
total 72
drwxr-xr-x@ 5 liangbo  staff    160 Sep 13 14:20 .
drwxr-xr-x@ 3 liangbo  staff     96 Sep 13 14:14 ..
-rw-r--r--@ 1 liangbo  staff   1078 Sep 13 14:20 events.jsonl
-rw-r--r--@ 1 liangbo  staff   1973 Sep 13 14:20 schema_and_inserts.sql
-rw-r--r--@ 1 liangbo  staff  28672 Sep 13 14:20 session.db
```

## 3. 结论与已知限制

### 3.1 四场景

| 场景 | 结论（均为实测） | 证据 |
| --- | --- | --- |
| ① 追加消息 | 通过：写入/读取（只读视图 + 装配快照）逐字段一致；过期句柄被**拒绝**（返回 Err，非 panic）；摊还分配次数 2.03 → 2.00（随 N **不增**）——比 A 高一倍是**两套表示**的写放大代价 | §2.2 |
| ② 分支 | 通过：fork 走 `History::truncate` **整块结构共享**；`fork_bytes`/分配次数/clone 计数**在 N=512→65536 上完全恒定**；消息体深拷贝 = 0 | §2.2 |
| ③ 持久化恢复 | 通过：**真实 SQLite 行**（`h{i}` 前缀 + `a{slot}g{gen}` 自有）+ **JSONL 事件**；三条恢复路径各比对 45 个字段、0 处不一致；key 形状与 `inherited` 不一致被显式拒绝 | §2.2 |
| ④ async 并发 | 通过：8 写者 + 4 读者 + 6 快照读者 + 4 fork 并发；无丢更新（最终 264 条、槽位无重复）；跨 2~4 个 OS 线程；clippy **零代码告警** | §2.3 |

### 3.2 ★ A′ 相对 A 的关键差异（供 T0b-2 评分）

| 指标 | A（top1） | A′（top2） |
| --- | --- | --- |
| `fork_bytes` 随 N | ∝ N（8032 → 256032） | **恒定 296** |
| fork 分配次数 / clone 计数 | ∝ N（1 → 8001 clones） | **恒定 1 / 34** |
| `fork_bytes / state_bytes` | ≈ 0.100（恒定） | 0.00138 → 0.0000108（∝ 1/N） |
| 每次追加摊还分配次数 | 1.03 → 1.00 | 2.03 → 2.00（**写放大 2x**，两套表示） |

→ A′ 的 fork 成本为 **O(1)**（与状态规模无关），A 为 **O(前缀长)**。

**S4 判据口径提醒**：Issue §4.2.0 的 S4 正文（"clone 计数与分配字节数不与状态规模同阶"）与括号内机械判据
（"`fork_bytes / state_bytes` 不随状态增长"）对 **A** 给出**不同**结论（A 的 ratio 恒定但绝对值 ∝ N）。
若按机械判据 ⇒ A = A′ = 30 并列（§4.2 规则 4 应**报业主**）；若按正文 ⇒ A = 28 < A′ = 30。
**本原型不自行改判**，请主 Agent / 业主裁定（§4.2 规则 4 / 规则 6）。

### 3.3 其他限制（如实登记）

- `alloc_bytes` 为**分配点自记**（§0 第 1 项），非全局分配器实测；`arc_clones` 为**真实计数**。
- 会话模型为「线性消息列表 + 跨会话 fork 记录」，**非**完整消息树（树形 `/tree` 渲染属 T3）。
- **引用作用域**：`MsgRef` 是会话内引用；`Base(i)` 指向继承的共享前缀、`Arena(idx)` 指向自有 arena。
  持久化行用 `h{i}` / `a{slot}g{gen}` 编码并校验「key 形状 ↔ inherited」一致性。
- 恢复会按行/事件重新构建分块链：**分块拓扑属实现细节**，不参与逐字段比对（`chunk_count` 已从 `compare` 移除，避免假阳性）；
  结构共享的**语义**由场景②直接断言（`Arc::ptr_eq` 前缀共享 + fork 成本恒定）。
- 场景③ 需要 `sqlite3` CLI；环境缺失时测试**直接失败**（不跳过、不弱化）。
- `cargo clippy -- -D await_holding_lock -D warnings`（给定命令）默认只检查 `lib` target，且会因**lint 名未加命名空间**打印一条 `renamed_and_removed_lints` 警告（非代码告警）⇒ 已额外给出 `--all-targets` + `clippy::await_holding_lock` 的**零告警**结果。
