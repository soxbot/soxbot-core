# T0b 阶段一：8 个候选的接口草案（`[草案]` 锚点的证据源）

> 用途：阶段一（T0b-2a）按已批准的 `[草案]` 锚点，对**本文件**逐格 grep/计数打分。
> **字段约定（统一可提取，勿改字段名）**：`dependencies` / `state` / `sharing` / `locks` / `non_send` / `fork` / `append` / `persistence` / `unsafe` / `concurrency`。
> 基线：T0a 依赖集（空）＋ `tokio`（单次计入）。`dependencies` **只列超出基线的 crate**。
> 提交前状态：**这是设计草案，不是实现**；四场景的实证在阶段二（T0b-3）进行。

> **勘误（S7/M1）**：下方各候选的签名清单应含 **`close(&mut self, SessionId)`**（槽位回收 + generation 失效）。两原型均已实现，但 ADR 契约与草案清单此前均漏收录；已补入 ADR-015「接口契约」第 7 项。

---

## A · arena + 稳定索引

```text
dependencies: []
state:        Arena { slots: Vec<Option<SessionSlot>>, free: Vec<SlotIdx> }
              SessionId { slot: u32, generation: u32 }   // generation 防 ABA
              SessionSlot { messages: Arena<MessageSlot>, branches: Vec<MsgId> }
sharing:      single-owner（同一会话同一时刻只被一个任务持有）
locks:        none
non_send:     no
fork:         structural-sharing（复用未改动子树，仅复制索引）
append:       O(1)
persistence:  sqlite-rows + jsonl-events
unsafe:       none
concurrency:  none（多任务并发由外部编排提供，例如与 B 的通道组合 ⇒ 候选 A′）
```

签名（T3/T4 操作清单 6 项）：`create(&mut self) -> SessionId`；`append(&mut self, SessionId, Message) -> MsgId`；`fork(&mut self, SessionId, MsgId) -> SessionId`；`restore(store, SessionId) -> Session`；`view(&self, SessionId) -> SessionView<'_>`；`snapshot(&self, SessionId) -> SnapshotRef`。

## A′ · A + C 混合（主状态可变 + 历史结构共享）

```text
dependencies: []
state:        Arena（同 A，承载"当前会话"）
              + History { im: Arc<MessageNode> }      // 历史用结构共享持久化树
sharing:      single-owner
locks:        none
non_send:     no
fork:         structural-sharing（从历史树分叉，仅复制索引）
append:       O(1)
persistence:  sqlite-rows + jsonl-events
unsafe:       none
concurrency:  none（同 A）
```

签名：同 A；额外 `history(&self, SessionId) -> HistoryView`。

## B · actor / 消息通道

```text
dependencies: []
state:        私有于 actor 任务：State { ... }（不对外暴露可变引用）
sharing:      message-passing（外部仅经通道访问）
locks:        none
non_send:     no
fork:         deep-clone（在 actor 内执行，克隆全量状态）
append:       O(1)
persistence:  sqlite-rows + jsonl-events
unsafe:       none
concurrency:  channel（每会话一个任务；请求-响应）
```

签名：`create(tx) -> ()`；`append(tx, SessionId, Message) -> oneshot<MsgId>`；`fork(tx, SessionId, MsgId) -> oneshot<SessionId>`；`restore(tx, SessionId)`；`view(tx, SessionId) -> oneshot<SessionView>`；`snapshot(tx, SessionId) -> oneshot<SnapshotRef>`。

## C · 不可变快照 + 结构共享（`im` 风格）

```text
dependencies: [crate:im]
state:        Session { messages: im::Vector<Message>, tree: im::HashMap<MsgId, MsgId> }
sharing:      immutable-snapshot（每次写返回新版本）
locks:        none
non_send:     no
fork:         structural-sharing
append:       O(log n)
persistence:  sqlite-rows + jsonl-events
unsafe:       none
concurrency:  none
```

签名：`create() -> Session`；`append(&Session, Message) -> (Session, MsgId)`；`fork(&Session, MsgId) -> Session`；`restore(store) -> Session`；`view(&Session) -> SessionView<'_>`；`snapshot(&self) -> Session`（值语义即快照）。

## D · `Rc<RefCell<State>>`（ADR-001 点名路线）

```text
dependencies: []
state:        Rc<RefCell<SessionState>>
sharing:      shared-mutable（单线程内共享可变）
locks:        none（用 RefCell 运行时借用检查）
non_send:     yes（Rc/RefCell 非 Send）
fork:         deep-clone
append:       O(1)
persistence:  sqlite-rows + jsonl-events
unsafe:       none
concurrency:  single-thread-only（无法跨任务共享）
```

签名：`create() -> Rc<RefCell<SessionState>>`；`append(&Rc<RefCell<SessionState>>, Message)`；`fork(&Rc<RefCell<SessionState>>, MsgId) -> Rc<RefCell<SessionState>>`；`restore(store) -> Rc<RefCell<SessionState>>`；`view(&Rc<RefCell<SessionState>>) -> Ref<'_, SessionView>`；`snapshot(&Rc<RefCell<SessionState>>) -> SessionState`。

## E · `Arc<Mutex<State>>`（粗粒度锁）

```text
dependencies: []
state:        Arc<Mutex<SessionState>>
sharing:      shared-mutable（跨任务共享）
locks:        across-await（状态访问需持 Mutex；异步路径上存在持锁等待）
non_send:     no
fork:         deep-clone（持锁期间执行）
append:       O(1)
persistence:  sqlite-rows + jsonl-events
unsafe:       none
concurrency:  shared-lock
```

签名：`create() -> Arc<Mutex<SessionState>>`；`append(&Arc<Mutex<SessionState>>, Message)`；`fork(&Arc<Mutex<SessionState>>, MsgId) -> Arc<Mutex<SessionState>>`；`restore(store) -> Arc<Mutex<SessionState>>`；`view(&Arc<Mutex<SessionState>>) -> MutexGuard<'_, SessionState>`；`snapshot(&Arc<Mutex<SessionState>>) -> SessionState`。

## F · DB-as-truth（SQLite 即真相源，内存仅缓存）

```text
dependencies: [crate:rusqlite]
state:        Store { conn: rusqlite::Connection }（无内存权威状态）
sharing:      external-store（真相在 SQLite）
locks:        sync-only（连接仅在同步段使用；异步段不持锁）
non_send:     no
fork:         structural-sharing（SQLite 内部复制引用行，不复制消息体）
append:       O(1)（单行插入）
persistence:  sqlite-rows + jsonl-events
unsafe:       none
concurrency:  db-transaction
```

签名：`create(&Store) -> SessionId`；`append(&Store, SessionId, Message) -> MsgId`；`fork(&Store, SessionId, MsgId) -> SessionId`；`restore(&Store, SessionId) -> ()`；`view(&Store, SessionId) -> SessionView`；`snapshot(&Store, SessionId) -> SessionId`。

## G · 现成库路线（`slotmap`）

```text
dependencies: [crate:slotmap]
state:        SlotMap<SessionKey, SessionSlot>   // 代际 key 由库提供
sharing:      single-owner
locks:        none
non_send:     no
fork:         deep-clone
append:       O(1)
persistence:  dto-adapter（需把 SlotMap 映射为可序列化 DTO）
unsafe:       none
concurrency:  none
```

签名：同 A（`SessionKey` 替代 `SessionId`）。

---

## 阶段一字段矩阵（T0b-2a 的原始证据）

| 候选 | dependencies | non_send | locks | fork | append | persistence | unsafe | 基线外新增 crate 数 |
| ------ | -------------- | ---------- | ------- | ------ | -------- | ------------- | -------- | --------------------- |
| A | [] | no | none | structural-sharing | O(1) | sqlite-rows+jsonl-events | none | 0 |
| A′ | [] | no | none | structural-sharing | O(1) | sqlite-rows+jsonl-events | none | 0 |
| B | [] | no | none | deep-clone | O(1) | sqlite-rows+jsonl-events | none | 0 |
| C | [im] | no | none | structural-sharing | O(log n) | sqlite-rows+jsonl-events | none | 1 |
| D | [] | **yes** | none | deep-clone | O(1) | sqlite-rows+jsonl-events | none | 0 |
| E | [] | no | **across-await** | deep-clone | O(1) | sqlite-rows+jsonl-events | none | 0 |
| F | [rusqlite] | no | sync-only | structural-sharing | O(1) | sqlite-rows+jsonl-events | none | **2**（rusqlite + 其外部依赖族按 crate 计 2） |
| G | [slotmap] | no | none | deep-clone | O(1) | dto-adapter | none | 1 |

> **说明**：F 的"新增 crate 数"按**直接依赖声明数**计 1；若按传递依赖族计则远超 2 → **此口径差异会影响 F 的 S6 得分，属需要判定的口径问题**（阶段一必须给出裁决，否则 F 的 S6 有裁量空间）。

---

## T0b-2a 阶段一评分结果（`[草案]` 锚点，机械推导）

**权重**：S1=3 / S2=3 / S3=2 / S4=2 / S5=2 / S6=2 / S7=1（满分 **30**）。
**判定命令**：下表的每格由本文件各候选的字段机械导出（字段 → 分值映射见文首「口径」与 Issue §4.2 的 `[草案]` 锚点表）。

| 候选 | S1 | S2 | S3 | S4 | S5 | S6 | S7 | 总分 | 证据摘要 |
| ------ | ---- | ---- | ---- | ---- | ---- | ---- | ---- | ------ | ---------- |
| A | 2 | 2 | 2 | 2 | 2 | 2 | 2 | **30** | 无 unsafe/内部可变性与锁；structural-sharing；O(1)；sqlite+jsonl；0 新依赖 |
| A′ | 2 | 2 | 2 | 2 | 2 | 2 | 2 | **30** | 同 A；历史结构共享（dependencies 声明为空） |
| B | 2 | 2 | 2 | 1 | 1 | 2 | 2 | **26** | 无锁；fork=deep-clone；需通道/async runtime 才能测 |
| C | 2 | 2 | 2 | 2 | 2 | 1 | 1 | **27** | im 为 Send 无内部可变性；structural-sharing；新增 1 依赖；O(log n) |
| D | 1 | 0 | 2 | 1 | 2 | 2 | 2 | **19** | Rc<RefCell> 非 Send → S2=0；deep-clone |
| E | 1 | 0 | 2 | 1 | 2 | 2 | 2 | **19** | Mutex 跨 await → S2=0；deep-clone |
| F | 2 | 1 | 2 | 2 | 2 | 0 | 2 | **23** | sync-only 锁 → S2=1；structural-sharing；新增≥2（rusqlite 族）→ S6=0 |
| G | 2 | 2 | 1 | 1 | 2 | 1 | 2 | **24** | dto-adapter → S3=1；deep-clone → S4=1；新增 1 依赖 |

**排名**：A(30) ＞ A′(30) ＞ C(27) ＞ B(26) ＞ G(24) ＞ F(23) ＞ D(19) ＞ E(19)

**结论（阶段一）**：

- **top-2 = A、A′**，二者**并列满分 30**。
- 并列处置依据（Issue §4.2 规则 3/4）：首名并列且**恰好为 2 个候选** → 直接构成 top-2，**无需扩 top-3、无需报业主**（"并列第 2 名无法确定"的升级条件未触发）。
- **阶段二将对 A 与 A′ 各建一个原型**（4 场景含 async），按 `[原型]` 锚点终评。

**区分度验证**：两个"朴素方案" D（`Rc<RefCell>`）与 E（`Arc<Mutex>`）得 **19 分**，与 top-2 相差 **11 分** —— 说明 `[草案]` 锚点**确实有区分力**（S2 权重 3 上 D/E 直接归零：非 `Send` / 跨 `await` 持锁）。

**F 的口径敏感性（如实登记）**：F 的"新增 crate 数"若按**直接依赖**计 1 → S6=1 → 总分 **25**；按**传递依赖族**计 ≥2 → S6=0 → 总分 **23**。两种口径下 F 均**不在 top-2**（最优也仅第 4 名），故**该口径争议不影响本次结论**；无需为此升级业主（待阶段二结束后若 F 仍无关，则在 ADR 中登记为已评估口径）。
