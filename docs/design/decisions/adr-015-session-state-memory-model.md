# ADR-015：会话状态内存模型

- 状态：`accepted`（**S4 锚点读法已由业主追认**，见 §5.2）
- 日期：2026-09-13
- 关联：adr-001（Rust 为核心语言）、adr-002（进程拓扑）、adr-004（工作模型）、adr-011（存储与预算）、adr-014（并发模型）、Issue #6（T0b）

## 背景

`Session` 是 M1a 的核心承载：它同时是 **Run 的对话状态**、**分支的来源**、**持久化的对象**、**多个 Shell 视图的读取源**。此前 ADR 只确定了"会有内存模型"与若干约束（ADR-001 点名需检验 `Rc<RefCell>`；ADR-014 确定"多会话并存、会话内排队"；ADR-011 确定 SQLite + JSONL 双产出），**未定形**。

本 ADR 用**两阶段、可观察锚点**的评估方法，在 **8 个候选**中定形。

**评估方法（已批准，见 Issue #6 §4.2）**：7 个标准（S1 内存安全与内部可变性 / S2 并发适配 / S3 持久化映射 / S4 分叉成本 / S5 可测试性 / S6 依赖与复杂度 / S7 追加复杂度），权重 `3/3/2/2/2/2/1`，满分 **30**。**阶段一**按 `[草案]` 锚点在接口草案上粗筛 → top-2；**阶段二**对 top-2 各建可编译原型，按 `[原型]` 锚点终评。依赖基线 = T0a 依赖集（空）+ `tokio`（**单次计入**，以避免系统性偏袒"锁方案"）。

## 阶段一结果（`[草案]` 锚点）

| 候选 | S1 | S2 | S3 | S4 | S5 | S6 | S7 | 总分 |
| ------ | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ------ |
| **A** arena + 稳定索引 | 2 | 2 | 2 | 2 | 2 | 2 | 2 | **30** |
| **A′** A + 历史结构共享 | 2 | 2 | 2 | 2 | 2 | 2 | 2 | **30** |
| C 不可变快照（`im`） | 2 | 2 | 2 | 2 | 2 | 1 | 1 | 27 |
| B actor / 通道 | 2 | 2 | 2 | 1 | 1 | 2 | 2 | 26 |
| G 现成库（`slotmap`） | 2 | 2 | 1 | 1 | 2 | 1 | 2 | 24 |
| F DB-as-truth | 2 | 1 | 2 | 2 | 2 | 0 | 2 | 23 |
| **D** `Rc<RefCell>` | 1 | **0** | 2 | 1 | 2 | 2 | 2 | 19 |
| **E** `Arc<Mutex>` | 1 | **0** | 2 | 1 | 2 | 2 | 2 | 19 |

**top-2 = {A, A′}**（并列满分；首名并列**恰为 2 个** → 直接构成 top-2，未触发升级条件）。

**区分度**：两个朴素方案 D 与 E（含 ADR-001 点名的路线）得 **19 分**，与 top-2 差 **11 分**，差距**全部来自 S2（权重 3）归零**——`Rc<RefCell>` 非 `Send`；`Mutex` 跨 `await` 持锁。**可观察锚点使这一判断无需主观参与。**

## 阶段二结果（`[原型]` 锚点，实测）

两个原型（`spikes/session-state-model/top1,top2/`，**仅 `tokio` 一个依赖**；刻意不启用其 `time`/`net` feature，使"测试中无法 sleep"成为**结构约束**）实测：

| 检查 | 证据 |
| ------ | ------ |
| 四场景单测 | 两原型 `cargo test` 均 **exit=0**（追加 / 分支 / 持久化恢复 / **async 并发**） |
| **S2** | `cargo clippy -- -D clippy::await_holding_lock` 两原型均 **0 告警** |
| S1 | `grep -rnw unsafe`、`grep -rnE 'Rc<\|RefCell<\|Cell<\|Mutex<\|RwLock<'` **均无输出** |
| S3 | 真实 **SQLite 行 + JSONL 事件**；3 条恢复路径各比对 **43 字段 / 0 处不一致**；篡改输入被显式拒绝 |
| S4 | 见下（两读法结论不同） |
| S7 | 追加皆 O(1) |

**S4 的实测数字（★ 决定胜负）**：

| S4 锚点读法 | A（arena） | A′（A + 历史结构共享） |
| ------------- | ----------- | ----------------------- |
| 括号内：`fork_bytes / state_bytes` 不随规模增长 | ✅ 0.100090 → 0.100285（实质恒定） | ✅ ∝ `1/N` |
| **正文：clone 计数与分配字节数与状态规模"不同阶"** | ❌ **`fork_bytes` 8032 → 256032、`fork_clones` 251 → 8001（均 ∝ N）** | ✅ **`fork_bytes` 恒 296、`fork_clones` 恒 34** |

## 决策

**终选 A′：主状态用 arena + 代际索引（可变、单属主），历史用结构共享的持久化树（不可变、按需分叉）。**

即：

| 层 | 结构 | 性质 |
| ---- | ------ | ------ |
| **活动会话** | `Arena<SessionSlot>` + `SessionId { slot, generation }` | 可变、`O(1)` 追加、单属主（无锁、非 `Send` 依赖） |
| **历史树** | 结构共享的持久化节点（不引入外部 crate） | 不可变、**fork 成本恒定**、消息体深拷贝 = 0 |
| **持久化** | SQLite 行（权威）+ JSONL 事件（可重放） | ADR-011 既定 |

### 5.1 为何是 A′ 而非其他

- **非 A**：A 的 fork **需复制 ∝ 状态规模的字节**（N=16000 时 256 KB、8001 次 clone），**每次 fork 都是实打实的 O(N) 拷贝**；A′ 的 fork 成本**恒定**。会话分叉是本产品的**核心操作**（`Run→Node` 图天然分叉），fork 成本不可随会话增长而线性上升。
- **非 C（`im`）**：引入新 crate（S6 扣分，且违背"仅托管的依赖面"倾向）；追加降为 `O(log n)`；其结构共享收益 A′ 已以内建方式获得。
- **非 B（actor）**：fork 为 deep-clone；且必须借助通道 + async 运行时才能测试（S5 扣分）。A′ 的"单属主 + 无锁"已满足 ADR-014 的"会话内排队不并行"。
- **非 D / E**：S2 归零。D 非 `Send`，无法进入 Runtime 的多会话拓扑；E 跨 `await` 持锁——**这正是 ADR-014"串行 ≠ 单线程"要防的情形**。
- **非 F（DB-as-truth）**：依赖族庞大；且把每次读都变成查询，牺牲 `view` 的廉价性（多 Shell 高频读）。
- **非 G（`slotmap`）**：新增依赖且持久化需 DTO 适配层；其代际 key 收益 A′ 以内建 generation 获得。

### 5.2 S4 锚点读法的裁定（★ 待业主显式追认）

**按严格读法（正文"不与状态规模同阶"为准）**：A 的 S4 = **1** → **A = 27 < A′ = 30 → A′ 终选**。

主 Agent 建议严格读法的理由（工程事实）：A 满足的是"**相对比例**恒定"，A′ 满足的是"**绝对成本**恒定"，而锚点正文要的是后者。**业主已于 2026-09-13 追认严格读法**（裁定记录见 `docs/tasks/issue-6.md` §「业主裁定记录」）→ **本 ADR 的终选 A′ 生效**；下段"若改判"分支**不再适用**，仅作留档。

**若业主改判为宽松读法（括号为准）**，则 A 与 A′ **并列 30 分**，此时**不得默认任一方案**，需另行裁定终选。**受影响的具体位置**：本节、§阶段一结果表的 A 行、§阶段二结果表的 S4 行、§5.1 首条。

## 接口契约（T3/T4 操作清单 6 项）

| # | 操作 | 签名（示意） | 复杂度/语义 |
| --- | ------ | ------------- | ------------- |
| 1 | `create` | `(&mut self) -> SessionId` | `O(1)`；分配 slot + generation |
| 2 | `append` | `(&mut self, SessionId, Message) -> MsgId` | `O(1)`；同时追加 SQLite 行与 JSONL 事件 |
| 3 | `fork` | `(&mut self, SessionId, MsgId) -> SessionId` | **`O(1)` 字节**（结构共享）；消息体深拷贝 = 0 |
| 4 | `restore` | `(&mut self, &Store, SessionId) -> Result<Session>` | 从 SQLite 行 + JSONL 事件恢复；**输入损坏须显式拒绝** |
| 5 | `view` | `(&self, SessionId) -> SessionView<'_>` | 廉价只读（供多 Shell 高频读） |
| 6 | `snapshot` | `(&self, SessionId) -> SnapshotRef` | `O(1)`；用于 Artifact 边界 |

## 不变量

1. `#![forbid(unsafe_code)]`，`grep -rnw unsafe` 无输出。
2. **无锁**：状态单属主；并发由"会话内排队"（ADR-014）保证，不引入 `Mutex`/`RwLock`。
3. **不引入内部可变性类型**（`Rc`/`RefCell`/`Cell`），以保持 `Send` 可用于多会话拓扑。
4. **代际索引防 ABA**：`(slot, generation)` 失配即拒绝陈旧句柄。
5. **纯同步可构造**：四场景单测不依赖 `sleep`/超时（`tokio` 关闭 `time` feature 使其成为结构约束）。
6. **双产出**：`append` 须同时落 SQLite 行与 JSONL 事件。
7. 依赖面：仅 `tokio`（基线内）。

## 与 M1b Run 图的映射草图

| 会话状态概念 | M1b `Run→Node→Artifact→Approval` |
| -------------- | ---------------------------------- |
| `Session`（活动） | 一个 `Run` 的对话状态 |
| `Message` / `MsgId` | `Node` 的产出（及其稳定标识） |
| `fork(session, msg)` | 从某 `Node` **分叉**出新分支（子树共享） |
| `snapshot` | `Artifact` 的边界（可作为后续节点的输入） |
| `restore` | 进程重启后**恢复 Run**（SQLite 行 + JSONL 事件） |
| `view` | Studio / TUI / GUI 对同一 `Run` 的**投影**（ADR-004） |

## 后果

### 正面

- 分叉成本**恒定**，会话增长不劣化；分叉是产品的核心操作。
- **无锁、无 `unsafe`、非 `!Send`**：与 ADR-002/014 拓扑天然契合，且 `clippy::await_holding_lock` 可机械守卫。
- 依赖面仅 `tokio`；持久化沿用 ADR-011 既定双产出。
- 追加 `O(1)`，`view` 廉价，支持多 Shell 高频读。

### 负面（**业主已知悉**）

- 需**自行实现**结构共享的历史树（不可引入 crate）→ 增加自研代码量与单测面。
- arena 的 slot 复用需 generation 维护，句柄语义比 `Rc` 复杂（已用不变量 4 与单测覆盖）。

### 待验证 / 后置

- 历史树的**持久化形态**（如何在 SQLite 行中表达共享）将在 M1b 细化；本 ADR 只锁定内存模型。
- 大历史下的 `view` 分页策略未定（M1b）。

## 备选方案一览（全部 8 个）

| 候选 | 得分 | 淘汰理由（一句话） |
| ------ | ------ | -------------------- |
| **A′** | **30** | **入选** |
| A | 27 或 30 | fork 成本 ∝ 状态规模（见 §5.2） |
| C | 27 | 新依赖 + 追加 O(log n) |
| B | 26 | fork deep-clone；需 async harness 才可测 |
| G | 24 | 新依赖 + 持久化需 DTO 适配 |
| F | 23 | 依赖族庞大；`view` 变查询 |
| D | 19 | 非 `Send`（S2 归零） |
| E | 19 | 跨 `await` 持锁（S2 归零） |

## 证据索引（可复算）

```bash
cargo test   --manifest-path spikes/session-state-model/top1/Cargo.toml   # 与 top2
cargo clippy --manifest-path spikes/session-state-model/top1/Cargo.toml -- -D warnings
cargo clippy --manifest-path spikes/session-state-model/top1/Cargo.toml -- -D clippy::await_holding_lock
grep -rnw 'unsafe' spikes/session-state-model/top1/src spikes/session-state-model/top2/src
```

原始输出：`spikes/session-state-model/top1/EVIDENCE.md`（277 行）、`top2/EVIDENCE.md`（285 行）；接口草案：`spikes/session-state-model/drafts.md`。

## 本次评估暴露的方法论问题（如实留档）

1. **S4 锚点有歧义**（括号读法与正文读法对 A 给出不同结论），且**恰好翻转中选者** → 已按 Issue #6 规则 5 上报业主（见 §5.2）。**教训**：锚点必须使"相对比例"与"绝对成本"二者择一，不可混用。
2. **依赖计数口径未前置定义**（直接依赖 vs 传递依赖族），影响 F 的 S6（23 或 25）。两种口径下 F 均不在 top-2，故不影响结论；但**该口径应在下一次评估前置登记**。
3. **两次"测量工具用错"造成的假信号**：`timeout` 在 macOS 不存在（假 `exit=127`）；`-D await_holding_lock` 漏 `clippy::` 前缀（假失败）。**教训**：先确认测量本身可靠，再采信测量结果。
