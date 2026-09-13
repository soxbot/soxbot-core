# T0b-5 独立洁净复跑评审报告（Issue #6 · ADR-015 会话状态内存模型）

- 评审人：`test-acceptor`（glm-5.3，独立于 coder 与主 Agent 的实现/自证）
- 评审对象：HEAD `a2be9f2d5b1edb92f01f28de093cd48535341dc0`
- 日期：2026-09-13
- 方法：**不采信任何自报**（`EVIDENCE.md`、ADR-015 的数字、coder 陈述一律不复用）；全部数字由本轮独立复跑/独立探针重新测出。
- 环境：rustc 1.96.0 (ac68faa20 2026-05-25)、cargo 1.96.0、sqlite3 3.51.0（macOS /usr/bin/sqlite3）；未使用 GNU `timeout`（macOS 不存在）；lint 一律带 `clippy::` 前缀。

---

## 0. 洁净基线（第一步）

```text
$ git rev-parse HEAD
a2be9f2d5b1edb92f01f28de093cd48535341dc0
$ git status --short
（无输出 ⇒ 工作区干净）
```

`spikes/**/target/` 为 `.gitignore` 忽略的构建产物（`git ls-files spikes/ | grep -c target` = 0，git 跟踪 26 个源码/文档文件）。复跑前执行了 `cargo clean`（top1 删除 188.5MiB / top2 删除 194.4MiB），**全部构建与测试从零开始**。

## 1. A 组 · 机械门禁（逐条命令 + 原始输出摘要）

| # | 命令 | 结果 | 原始输出（关键行） |
| --- | ------ | ------ | -------------------- |
| A1 | `cargo test --manifest-path spikes/session-state-model/top1/Cargo.toml` | ✅ exit=0 | lib 10 passed；scenario1 3 passed；scenario2 2 passed；scenario3 2 passed；scenario4 1 passed；doc-tests 0 —— **18 用例 0 failed 0 ignored** |
| A2 | `cargo test --manifest-path spikes/session-state-model/top2/Cargo.toml` | ✅ exit=0 | lib 15 passed；scenario1 3；scenario2 2；scenario3 2；scenario4 1 —— **23 用例 0 failed 0 ignored** |
| A3 | `cargo clippy --manifest-path .../top1/Cargo.toml -- -D warnings` | ✅ exit=0 | `Finished dev profile … 0.65s`，零告警 |
| A4 | `cargo clippy --manifest-path .../top2/Cargo.toml -- -D warnings` | ✅ exit=0 | `Finished dev profile … 0.62s`，零告警 |
| A5 | `cargo clippy --manifest-path .../top1/Cargo.toml -- -D clippy::await_holding_lock` | ✅ exit=0 | 零告警 |
| A6 | `cargo clippy --manifest-path .../top2/Cargo.toml -- -D clippy::await_holding_lock` | ✅ exit=0 | 零告警 |
| A7 | `grep -rnw 'unsafe' top1/src top2/src` | ✅ 无输出（exit=1） | — |
| A8 | `grep -rnE 'Rc<\|RefCell<\|Cell<\|Mutex<\|RwLock<' top1/src top2/src` | ✅ 无输出（exit=1） | — |

**加强复跑（本评审自行追加，非任务给定命令）**：

| # | 命令 | 结果 |
| --- | ------ | ------ |
| A9/A10 | `cargo clippy --all-targets -- -D warnings`（top1/top2） | ✅ exit=0 ×2（覆盖 4 个测试 target，杜绝"只查 lib"的盲区） |
| A11/A12 | `cargo clippy --all-targets -- -D clippy::await_holding_lock`（top1/top2） | ✅ exit=0 ×2 |
| A13 | `grep -rnw 'unsafe'` + 内部可变性 grep 扩到 **src+tests 全部 .rs** | ✅ 均无输出 |
| A14 | `grep -rnE '#\[ignore\|unwrap_or(true)\|assert!(true)\|assert!()\|//\s*assert'`（弱化手段扫描） | ✅ 无输出 |
| A15 | `grep -rnE 'sleep\|timeout\|retry\|delay\|超时\|休眠\|轮询'`（S5 确定性） | ✅ 无输出 |
| A16 | 单次全量 `cargo test` 计时（S5 <30s 判据） | ✅ top1 全量 2.29s / top2 0.21s（含编译） |

> 注：`Arc<` 的出现仅为 `Arc<MessageBody>` / `Arc<SessionSnapshot>` / `Arc<HistoryNode>`（共享指针，非内部可变性，不在 Issue 锚点禁用清单内）。

## 2. B 组 · 独立重算 S4（★ 不引用 EVIDENCE.md 任何数字）

**探针**：`/tmp/s4-probe`（独立 crate，path 依赖两个被评审原型，仅调用公开 API + 公开 `ledger` 模块；不修改任何被评审代码）。规模点 5 个（512 / 4096 / 16384 / 65536 / 131072），fork 点 3 种策略（N/2、N/2+33 块内偏移、N/4），比任务要求的 3 规模点更宽。

### 2.1 候选 A（top1 · arena + 稳定索引）——fork 成本**随 N 线性增长（证实）**

```text
A    N=   512 fork@  N/2 state_bytes=    81376 fork_bytes=     8224 fork_clones=   257 ratio=0.101062
A    N=  4096 fork@  N/2 state_bytes=   647648 fork_bytes=    65568 fork_clones=  2049 ratio=0.101240
A    N= 16384 fork@  N/2 state_bytes=  2589152 fork_bytes=   262176 fork_clones=  8193 ratio=0.101259
A    N= 65536 fork@  N/2 state_bytes= 10355168 fork_bytes=  1048608 fork_clones= 32769 ratio=0.101264
A    N=131072 fork@  N/2 state_bytes= 20709856 fork_bytes=  2097184 fork_clones= 65537 ratio=0.101265
A    N=   512 fork@N/2+33 state_bytes=    81376 fork_bytes=     9280 fork_clones=   290
A    N=131072 fork@N/2+33 state_bytes= 20709856 fork_bytes=  2098240 fork_clones= 65570
A    N=   512 fork@   N/4 state_bytes=    81376 fork_bytes=     4128 fork_clones=   129
A    N=131072 fork@   N/4 state_bytes= 20709856 fork_bytes=  1048608 fork_clones= 32769
```

**判读**：`fork_bytes` 从 8224 增至 2097184（×255，与 N ×256 同阶）；`fork_clones` = **fork 前缀长 + 1** 逐点精确（257=256+1、65537=65536+1、129=128+1）。结构性自检：8224 = 257 节点 × 32 字节/`Slot<MessageNode>` —— 与代码结构精确吻合（记账无操纵）。**A 的 fork 成本 ∝ 状态规模（前缀长度），EVIDENCE 的"∝ N"声称被独立证实。** `fork_bytes/state_bytes` 比值 ≈ 0.101 恒定——恰说明"括号读法"（相对比例）与"正文读法"（绝对成本）对 A 给出不同结论，与 ADR §5.2 的分歧登记一致。

### 2.2 候选 A′（top2 · arena + 历史结构共享）——fork 成本**恒定（证实）**

```text
A'   N=   512 fork@  N/2 state_bytes=   214592 fork_bytes=      40 fork_clones=     2
A'   N=  4096 fork@  N/2 state_bytes=  1712704 fork_bytes=      40 fork_clones=     2
A'   N= 16384 fork@  N/2 state_bytes=  6849088 fork_bytes=      40 fork_clones=     2
A'   N= 65536 fork@  N/2 state_bytes= 27394624 fork_bytes=      40 fork_clones=     2
A'   N=131072 fork@  N/2 state_bytes= 54788672 fork_bytes=      40 fork_clones=     2
A'   N=   512 fork@N/2+33 state_bytes=   214592 fork_bytes=     304 fork_clones=    35
A'   N=  4096 fork@N/2+33 state_bytes=  1712704 fork_bytes=     304 fork_clones=    35
A'   N= 16384 fork@N/2+33 state_bytes=  6849088 fork_bytes=     304 fork_clones=    35
A'   N=  65536 fork@N/2+33 state_bytes= 27394624 fork_bytes=     304 fork_clones=    35
A'   N=131072 fork@N/2+33 state_bytes= 54788672 fork_bytes=     304 fork_clones=    35
A'   N=   512 fork@   N/4 state_bytes=   214592 fork_bytes=      40 fork_clones=     2
A'   N=131072 fork@   N/4 state_bytes= 54788672 fork_bytes=      40 fork_clones=     2
```

**判读**：全部 5 个规模点上 `fork_bytes` **逐字节恒定**（块边界 40 / 块内偏移 304），`fork_clones` 恒定（2 / 35 ≤ CHUNK+2=66）。结构性自检：304 = 33 指针 × 8 字节 + 40 字节 `HistoryNode`（胖指针 16+8+8+判别 8）—— 精确吻合。语义自检：fork 后父子会话第 63 条消息体 `Arc::ptr_eq == true`（**结构共享直接证据**）。**A′ 的 fork 成本与状态规模无关，"恒定"声称被独立证实。**

### 2.3 与 EVIDENCE.md 声称的一致性（差异均为 fork 点选择差异，可完全解释）

| 项 | EVIDENCE 声称 | 我的独立数字 | 一致性 |
|----|---------------|--------------|--------|
| A 的 fork ∝ N | N=500→16000: fork_bytes 8032→256032，clones 251→8001 | N=512→131072: 8224→2097184，clones 257→65537 | ✅ 同构（32 字节/节点、clones=前缀+1；斜率完全一致） |
| A′ 的 fork 恒定 | 恒 296 字节 / 34 clones（fork@块内偏移 32） | 恒 304 / 35（fork@偏移 33）、恒 40 / 2（块边界） | ✅ 恒定性一致；数值差 296→304 = (33−32)×8 逐字节可解释 |

**结论：无重大 finding。EVIDENCE 的 S4 数字真实、可复算。** 按业主裁定的**严格读法**（正文"不与状态规模同阶"）：A 的 fork 字节数与 clone 计数均与状态规模同阶 ⇒ A 的 S4=1、A=30−2=**28**（注：ADR 原文写 27，属算式错误，见 F7）；A′ 恒定 ⇒ S4=2、A′=30——**终选 A′ 的工程依据被我的独立数字支持。**

## 3. C 组 · 反作弊抽查（6 项，逐项附证据）

| # | 检查 | 结论 | 证据 |
| --- | ------ | ------ | ------ |
| C-1 | 四场景测试**有真实断言**（非打印+`assert!(true)`） | ✅ 通过 | 逐个读源码：场景①断言内容/顺序/parent 链/slot 序号/越界与过期句柄拒绝（`matches!` 断言错误种类）；场景②断言父子隔离（长度/内容集合/分支记录）、`payload_bytes_copied==0`、ratio 上界、fork_bytes/clones 跨规模恒等、反向核验 state_bytes 随 N 增长；场景③断言 SQLite 回读==导出行（`assert_eq!`）、JSONL 回读==写出、3 条恢复路径 `is_equal()` 且字段数 ≥40、6 类篡改/破损输入显式拒绝；场景④断言无丢更新（最终长度/applied 计数）、槽位无重复、读视图单调、fork 子会话长度、`max_concurrent≥2`。**无空断言。** |
| C-2 | 无 `#[ignore]` / 弱化 `#[allow]` / `unwrap_or(true)` / 注释断言 | ✅ 通过（1 nit） | A14 grep 无输出；唯一 allow 为 `tests/util/mod.rs:1` 的 `#![allow(dead_code)]`（掩盖未使用的 `run_sqlite_available` 工具函数——非断言弱化，nit F6）。`Cargo.toml` 无 lint 弱化，反而显式 `unsafe_code="forbid"` + `await_holding_lock="deny"`（比命令行更强：任何 clippy 调用都生效） |
| C-3 | 场景④**真的多任务并发**（非顺序 await） | ✅ 通过 | 源码：`new_multi_thread().worker_threads(4)` runtime；8 writer + 4 reader + 3 forker + 6 snapshot reader + 1 owner 任务同时 `tokio::spawn`。**确定性并行证明** `prove_parallel_execution(8)`：同步自旋 + `AtomicUsize` 峰值计数，断言 ≥2（单线程 runtime 结构上不可能通过）。我的复跑输出：`峰值=2`，写者分布 3 个 OS 线程、读者 3 线程、快照读者 3 线程 |
| C-4 | A 与 A′ **真的不同** | ✅ 通过 | `diff -rq`：top2 独有 `src/history.rs`（303 行，分块结构共享链）；`lib.rs` fork 实现不同（复制索引前缀 vs `History::truncate` 块复用）；`persist.rs` key 编码不同（`h{i}`/`a{slot}g{generation}`）；`arena.rs`/`ledger.rs` 相同（A′=A+History，共享组件一致合理）。行为差异由 B 组独立数字证实（线性 vs 恒定）；指针共享 `ptr_eq=true` 证实历史树真实存在 |
| C-5 | 依赖**仅 tokio** 且未启用 `time` feature | ✅ 通过 | 两 `Cargo.toml`：`tokio = { version = "1", default-features = false, features = ["rt", "rt-multi-thread", "sync"] }` —— **无 `time`、无 `net`**。`Cargo.lock`：直接依赖仅 tokio，传递仅 pin-project-lite。"测试中无法 sleep 成为结构约束"成立（grep sleep/timeout 无输出佐证） |
| C-6 | 场景③**真的**产出 SQLite 行 + JSONL 事件 + 逐字段比对 + 篡改拒绝 | ✅ 通过 | 我的复跑产物（clean 后由本轮测试重新生成）：`session.db` 28672 字节、`schema_and_inserts.sql`、`events.jsonl`；我用**独立 sqlite3 命令**读取核验 10 行消息（含引号/反斜杠/换行内容正确）。逐字段比对：**top1 43 字段 ×3 条路径 0 不一致；top2 45 字段 ×3 条路径 0 不一致**（我的 `--nocapture` 复跑输出）。篡改拒绝 6 类用例真实存在（篡改 content→restore 失败、丢事件→ordinal 报错、坏 JSON、非数组、缺字段、类型不符、篡改稳定索引）且全部通过 |

**记账诚实性交叉验证**（本评审自行追加）：ledger 为"分配点自记"插桩，存在少记作弊的理论空间。我用代码结构独立推算：A 的 fork_bytes = 前缀节点数 × 32 字节（`Slot<MessageNode>` 实际大小）—— 8224=257×32 精确吻合；A′ 的 304 = 33×8+40（`HistoryNode` 实际大小 40）精确吻合。**记账无操纵。**

## 4. D 组 · ADR-015 事实性主张逐条核对

| 主张 | 核对结果 |
| ------ | ---------- |
| 接口契约 6 项（create/append/fork/restore/view/snapshot） | ✅ 两原型 lib.rs 一一对应（`create`/`append`/`fork`/`restore`+`from_rows`+`from_events`/`view`/`snapshot`），签名与 ADR 示意一致（示意级差异：restore 为关联函数、append 带role/content 参数） |
| 不变量 1（forbid unsafe + grep 无输出） | ✅ 复跑证实（A7）；`Cargo.toml` + `lib.rs:1` 双重声明 |
| 不变量 2（无锁、单属主） | ✅ grep 无 Mutex/RwLock；场景④ owner 任务独占状态，无锁通道架构 |
| 不变量 3（不引入 Rc/RefCell/Cell） | ✅ A8/A13 无输出（Arc 为共享指针非内部可变性，不在锚点禁用清单） |
| 不变量 4（代际索引防 ABA） | ✅ `Arena::remove` 递增 generation；`aborted_slot_reuse_is_rejected_and_reported_stale` 用例（两原型）断言 Stale 拒绝；消息 arena 恒 generation=1 在 lib.rs **如实注释**（只追加不回收） |
| 不变量 5（纯同步可构造、无 sleep） | ✅ tokio 无 `time` feature（结构约束）+ A15 grep 无输出 + 单次全量测试 2.29s ≪ 30s |
| 不变量 6（append 须同时落 SQLite 行与 JSONL 事件） | ⚠️ **F2**：原型的 `append()` 仅改内存；双产出由场景③**显式导出路径**（`export_rows` + 事件构造）验证，非 append 内建。ADR 未在"待验证/后置"标注此缺口（该性质属 T3 待实现，ADR 措辞易被误读为已验证） |
| 不变量 7（依赖面仅 tokio） | ✅ C-5 |
| 阶段一结果表（8 候选 × 7 标准逐格） | ✅ 与 `drafts.md` 的字段矩阵逐格一致；我抽查全部 56 格的锚点映射（S1 unsafe/内部可变性、S2 non_send/locks、S3 persistence、S4 fork、S5 concurrency、S6 依赖数、S7 复杂度），全部可由草案字段机械导出；F 的 S6 口径敏感性（23 vs 25）被如实登记且两口径均不改变 top-2 |
| 阶段二结果表（四场景 exit=0 / clippy 零告警 / S1 grep / S3 双产出 / S4 / S7 O(1)） | ✅ 全部由我的复跑独立证实；S3 行"43 字段"对 top1 准确，top2 实测 45（F5 nit，方向保守）；S7 由场景①的 alloc/append 摊还断言证实（A≈1.0、A′≈2.0 次/条且不随 N 增长——A′ 的写放大代价被如实断言） |
| M1b Run 图映射草图 | ✅ 存在（6 行映射表：Session↔Run、Message↔Node、fork↔分叉、snapshot↔Artifact、restore↔恢复、view↔投影），自洽可读 |
| S4 读法裁定（§5.2）与业主裁定记录一致 | ✅ `docs/tasks/issue-6.md`「业主裁定记录」确认严格读法 → A=27 < A′=30 → 终选 A′；我的独立数字支持该裁定（注：27 为共同算式错误，正确为 28，见 F7——但 28 与 27 均不影响"A < A′"的裁定方向；裁定记录与 ADR 之间数字一致） |
| 「未纳入评分的已知路线及原因」章节 | ⚠️ **F3**：ADR 无该显式章节（grep "未纳入" 无匹配）。8 个已知候选全部参评、该表事实为空集，但 TC-AC4-1 机械判据要求"章节齐全（含该表）"——哪怕显式写"无" |

### D 组新发现：S6 的 LOC 锚点未执行（★ F1，major）

Issue §4.2.0 S6 的 0 分锚点：「超出基线 ≥2 个新依赖，**或原型 LOC > 500**」。实测（`find src -name '*.rs' | xargs wc -l`）：

```text
top1/src: 1925 行    top2/src: 2392 行    （HEAD a2be9f2）
EVIDENCE §2.5 登记的重排前数字：top1 1619 / top2 2029 —— 同样 > 500
```

- **两个原型的 LOC 均超 500**（且为满足 S6 的"零新依赖"锚点，手写了 JSON 解析器 + SQL 生成器（persist.rs 各 1044/1061 行）——S6 的两个 0 分触发器互相排他：引入 rusqlite/serde 可降 LOC 但新依赖 ≥2，同样 0 分。这是锚点设计问题）。
- EVIDENCE §2.5 **如实登记了 LOC 数字**（无隐藏、无造假），但未将其与 S6 判分关联；ADR 亦未登记分歧或豁免理由。S6 的 1/2 分锚点标 `[草案]`（依赖数）而 0 分锚点含"原型 LOC"（阶段二对象）——**锚点登记本身存在阶段标注歧义**。
- **按规则 5 保守处置**：S6 格作者=2、独立复算=0 → 取低分 0 → **A′ = 30−4 = 26，A = 28−4 = 24 → 中选者仍为 A′**（两原型同判 0，均匀减分，排序不变；26−24=2 分落入 Issue §4.4"差距 ≤2"条款，具体证据已具备：fork 成本 ∝N vs 恒定 + 会话分叉为核心操作，见 ADR §5.1 与本报告 §2 的独立数字）→ 不触发"翻转须报业主"，但**分歧格必须记录**（AC-1 的通过标准是"逐格一致，**或按规则 5 降分后中选者不变**"——降分成立、中选不变成立，缺的是分歧格登记这一步）。
- ⚠️ **F7（新发现，勘误同步）**：ADR §5.2 与「备选方案一览」的 **A=27 为算式错误**：S4 由 2→1 在权重 2 下损失 2 分，A = 30−2 = **28**。`docs/tasks/issue-6.md` 变更日志中主 Agent 自己写的"正文口径 A=28 < A′=30"是对的，与 ADR 的 27 **内部不一致**。本报告 v1.0 沿用了 ADR 的错误基数（27−4=23），已勘误为 28−4=**24**（与主 Agent 独立复算一致）；教训：独立复算必须覆盖**总分算式**，不能只复算实测数据。各口径下结论稳健：严格+S6=2 → 28<30；严格+S6=0 → 24<26；宽松读法已被业主裁定排除——**终选 A′ 在全部有效口径下成立**。

## 5. 反投机检查结论

- [x] 无跳测/禁用（A14 无输出；`Cargo.toml` 无 lint 弱化）
- [x] 断言有效（C-1 抽查全部四场景源码；断言密集且含错误种类断言）
- [x] 覆盖率为真实复跑数据（`cargo clean` 后从零复跑；18/23 用例全绿；数字为本轮 `--nocapture` 输出）
- [x] 用例与 AC 映射完整（TC-AC1-0/1a/1b、TC-AC2-1~4、TC-AC3-1/2、TC-AC4-1/2、TC-AC5-1/2、TC-AC6-1 均有对应执行证据；TC-AC4/5/6 的文档核对由本报告 D 组承担）
- [x] 失败如实记录（本评审未发现被隐藏的失败；coder 在 `docs/tasks/issue-6.md` §8 如实登记了实现期 3 次门禁失败的修正）

**舞弊指控：无。** 未发现任何跳测、弱化、造假或隐藏失败。EVIDENCE 的全部关键数字（S4 表、43/45 字段比对、并发观测）经我的独立复算证实为真。唯一的评分争议（F1）伴随如实登记的原始数据（LOC 数字公开写在 EVIDENCE §2.5），不构成投机取巧。

## 6. 缺陷列表（含严重度）

| # | 严重度 | 缺陷 | 证据/复现 | 处置建议 |
| --- | -------- | ------ | ----------- | ---------- |
| F1 | **major** | S6 的 0 分锚点「原型 LOC > 500」未触发/未处置：两原型 src LOC 1925/2392 > 500，ADR 报 A′=30（S6=2）；分歧格未按规则 5 登记；锚点自身阶段标注歧义（0 分含"原型 LOC"而 1/2 分标 `[草案]`） | `find spikes/session-state-model/top{1,2}/src -name '*.rs' \| xargs wc -l`；EVIDENCE §2.5 | 主 Agent 修正 ADR：补记 S6 分歧格（作者 2 / 复算 0 → 取 0 → A′=26 > A=24，中选不变），并将"LOC 触发器的阶段适用性 + S6 两触发器互相排他"写入「方法论问题」章节；随后本评审复核 |
| F7 | minor（并入 F1 一并修） | ADR §5.2 与「备选方案一览」的 **A=27 为算式错误**（应为 28 = 30−2；S4 权重 2、2→1 损失 2 分）；与 `docs/tasks/issue-6.md` 变更日志的"A=28"自相矛盾。不翻转任何口径下的排序 | ADR §5.2 原文"A 的 S4 = 1 → A = 27"；算式：(2·3+2·3+2·2+1·2+2·2+2·2+2·1) = 28 | 修正 ADR 全部 A 分数（27→28）并同步重算 S6 处置后分数（24/26）；修正后本评审复核算式 |
| F2 | minor | ADR 不变量 6「append 须同时落 SQLite 行与 JSONL 事件」超出原型验证范围（原型 append 仅内存，双产出由显式导出路径验证），未在"待验证/后置"标注 | 读 top{1,2} `SessionStore::append`（无 IO）；场景③走 `export_rows` | ADR 不变量 6 标注"（T3 实现项，原型验证的是导出/恢复路径）"或移入"待验证" |
| F3 | minor | ADR 缺「未纳入评分的已知路线及原因」显式章节（TC-AC4-1 要求章节齐全；8 候选已全参评，表为空集但应显式存在） | `grep -n 未纳入 docs/design/decisions/adr-015-*.md` 无匹配 | ADR 增补该章节（内容可为"无：8 个已知路线全部参评"） |
| F4 | nit | EVIDENCE §2.5 的 LOC 为格式重排（5b90c05）前旧值（1619/2029 vs HEAD 1925/2392），未随重排更新；方向不变（均 >500） | 对比 EVIDENCE §2.5 与 `wc -l` 实测 | 重跑 `wc -l` 更新 EVIDENCE（或注明"重排前口径"） |
| F5 | nit | ADR 阶段二表 S3 行"43 字段"为 top1 数字；top2 实测 45 字段（方向保守） | 我的 `--nocapture` 复跑输出 | 改为"43 / 45 字段" |
| F6 | nit | `tests/util/mod.rs` 用 `#![allow(dead_code)]` 掩盖未使用的 `run_sqlite_available`（两原型同） | grep allow | 删除该函数或移除 allow |

## 7. 残余风险

1. **S6 锚点设计的系统性风险**（F1 的根因）：LOC>500 与"零新依赖"两触发器互相排他——任何满足"真实 SQLite+JSONL 双产出 + 逐字段恢复比对"的原型要么引入依赖、要么手写序列化推高 LOC。后续评估（M1b 等）前置登记锚点时应消除此类互斥。
2. **A′ 的写放大**（已如实登记）：每条消息 ≈2 次分配（A 为 1 次）、state_bytes ≈ 2.6×（N=512：214592 vs 81376）。fork 恒定优势的代价，ADR「负面」章节已列自研历史树代码量，但未列写放大数字——T3 落地时需在预算内复核。
3. `prove_parallel_execution` 的自旋预算（2×10⁸ 次）：在 4-worker runtime 下确定可达成 ≥2，但在单核/极端负载机器上存在理论 flake 空间（预算耗尽则断言失败）——对 CI-less 本地门禁可接受。
4. 原型的 `History::get` 为 O(块数)=O(n/64)：大历史下的读路径与 `view` 分页已在 ADR「待验证」登记，属已知后置项。

## 8. 品质维度评估（12 维）与评级

| 维度 | 结论 | 问题 |
| ------ | ------ | ------ |
| D1 功能设计 | ✅ 强 | AC-1/2/3/5 证据充分；S4 判据经独立重算支持终选；F1 影响 ADR 数字叙述 |
| D2 代码规范 | ✅ 强 | 模块边界清晰（arena/ledger/persist/history）、注释含口径声明、错误类型化；F6 |
| D3 UI 审美 | N/A | 无 UI（一次性 spike） |
| D4 UX 易用性 | N/A | 同上 |
| D5 生产运维 | N/A（正向） | 一次性原型不入生产；产物（SQL/JSONL/DB）可复现 |
| D6 可观测性 | ✅ | ledger 记账 + 场景打印 + EVIDENCE 落盘；记账经结构性推算交叉验证 |
| D7 可靠性 | ✅ 强 | 异常路径覆盖突出：ABA/Stale 拒绝、越界句柄、6 类篡改/破损输入显式拒绝、并发无丢更新断言 |
| D8 性能与资源 | ✅ | B 组独立证实 O(1) 追加 / A′ 恒定 fork；写放大如实登记（残余风险 2） |
| D9 安全 | ✅ | 无 unsafe；SQL 转义覆盖引号/反斜杠/换行；零新依赖面 |
| D10 兼容与迁移 | ✅ | spike 可丢弃、不入 workspace、回滚=删除；不触碰已合并代码 |
| D11 文档与交付 | ✅ | ADR/EVIDENCE/drafts/task 四层文档可复算；F3/F4/F5 轻微缺口 |
| D12 测试真实性 | ✅ 最强项 | 反作弊 6 项全过；无跳测无弱化；独立复算全部证实 |

### 评级：**B**（86/100，有条件放行）

**理由**：

- 功能与集成**全通过**：A 组 12 条命令（含加强版）零失败；B 组独立重算证实 S4 的全部关键声称；C 组反作弊 6 项零发现；D 组 ADR 事实主张除 F1/F2/F3 外全部核实。
- **无质量隐患遗留于代码/测试本身**——测试真实性（D12）为本案最强项，无任何投机取巧证据。
- 未达 A 的原因：F1（major）——评分矩阵 S6 格未按前置登记锚点执行且未登记分歧格，ADR 的"满分 30"叙述在严格读法下不成立（保守处置后 A′=26，仍为最高分、终选不变）。ADR 是本案核心交付物，其评分数字必须修正后才算"文档与运维就绪"。
- 未达 C 的原因：不存在未修复的**功能/测试/安全**缺陷；F1 经规则 5 机械处置后结论不变（A′ 终选成立），属"非阻塞改进项已记录"范畴——但**必须在进入 S7 前修正**（F1 必修；F2/F3 一并修；F4~F6 可延后）。

### 扣分台账（累计）

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| ------ | ------ | ------ | ------ | -------- |
| 2026-09-13 | S2/R3 | §10 处置表两次失实（既有台账） | −10 | 主 Agent（自记） |
| 2026-09-13 | S6 验收 | F1：S6 LOC 锚点未执行且分歧格未按规则 5 登记（**非投机类**——LOC 已如实登记于 EVIDENCE，属锚点执行遗漏 + 登记歧义；按验收缺陷酌情计，不适用 −10/−30 投机条款） | −4 | test-acceptor |
| | | **合计** | **−14 → 86/100** | |

## 9. 结论

**通过（有条件）**。终选 **A′（arena + 代际索引 + 历史结构共享）** 的工程依据（fork 成本恒定 vs A 的 ∝N）被本评审的独立重算**完全证实**；四场景、机械门禁、反作弊检查全部独立复跑通过；无舞弊。

**进入 S7 的前置条件**（F1 必修，由主 Agent 修正后本评审复核）：

1. ADR-015 补记 S6 分歧格与规则 5 保守处置（A′=26 > A=24，中选不变），修正 A=27→28 的算式错误（F7），并将"LOC 触发器阶段歧义 + S6 双触发器互斥"写入「方法论问题」章节；S6 处置后 26−24=2 分落入 §4.4"差距 ≤2"条款——需显式登记"为何不选次优"的具体证据（fork ∝N vs 恒定，已有独立数字支撑）；
2. ADR 增补「未纳入评分的已知路线及原因」章节（F3）；不变量 6 标注 T3 待实现（F2）；
3. （可延后）EVIDENCE LOC 更新（F4）、S3 字段数更正（F5）、util 死代码清理（F6）。

---

## 勘误记录（v1.1，2026-09-13）

- **数字更正**：本报告 v1.0 的 "A = 27−4 = 23" 系沿用 ADR-015 §5.2 的算式错误基数（27）；正确算式为 A = 30−2 = **28**（S4 权重 2、由 2→1 损失 2 分），S6 规则 5 取低分后 A = 28−4 = **24**。与主 Agent 独立复算（A=24/A′=26）一致；**A′=26 > A=24，终选 A′ 不变**。涉及位置：§2.3、§4（F1/F7）、§6、§9。原 v1.0 见本地提交 3109437（留档不改写历史）。
- **新增 F7**：ADR 的 A=27 算式错误（见 §4/§6）。本评审的教训已写入 §4：独立复算必须覆盖总分算式，不能只复算实测数据。
- 评级与扣分不变：**B（86/100）**；F1 的 −4 覆盖"评分矩阵执行与登记缺陷"族（F7 并入 F1 修正清单，不另扣分）。

*本报告的全部数字均为 2026-09-13 于 HEAD `a2be9f2` 的独立复跑/独立探针输出；探针源码 `/tmp/s4-probe/src/main.rs`（不入仓）。*
