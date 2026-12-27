# ADR-098：安全 L4 安全事件审计——`RunEvent::SecurityEvent` + journal `security.event`

- 状态：Accepted（2026-12-27）
- 关联：`docs/tasks/plan-context-injection-and-audit.md`（AC5–AC6）、
  `docs/tasks/backlog-context-injection-and-audit.md`（S9）、
  ADR-095（安全 L1 工件边界：五类事件里三类的判据来源）、
  ADR-096（安全 L3 上游可信：`ModelMismatch` 判据来源）、
  ADR-097（安全 L2 上下文注入：注入标记留痕）、
  ADR-094（三面守护：`security.event` 不上 wire 的先例）、
  `docs/principles/threat-matrix.md`（§5 模型侧威胁面）
- 触发本 ADR 的原因：`classify-change.sh` 判 `contract_check=1`（`crates/core/src/agent/mod.rs`
  的 `pub use` 面新增 `SecurityClass` / `SecurityDecision`）。另：本 ADR 记录了一处**对既有
  缺陷的修正**（`ModelMismatch` 在重试决策表里落 `_ => Retry` 兜底 ⇒ 白烧 10 次退避），
  以及一条**新增的接缝不变式**（`is_retryable()` 与 `decide()` 必须一致）。

## 背景：为什么「设防」之后还要「记账」

S6/S7/S8 三道防线都会**当场做决定**（拒绝 / 阻断 / 中和），但决定本身**不留痕**时，
业主与审计回答不了三个问题：

1. **发生过吗**（agent 是不是真的试图读 `~/.ssh` / 是不是有人往上下文里塞模板标记）；
2. **拦住了吗**（拒绝 vs 放行——尤其是 `-a` 档放行难逆操作，那是最需要可追溯的一档）；
3. **为什么**（命中哪一类：凭据形态 / 会话哨兵 / 敏感路径 / 模型被换）。

施工前实测（三条缺口都坐实）：

| # | 事实 | 定位 |
| --- | --- | --- |
| 1 | net 出域阻断**零留痕**：`http_get` 命中 `scan_outbound` 直接返 `ToolError`，因缺省 `require_approval=false`，`approve_net` 不被调用 ⇒ 无 denial 记录、无 journal 行 | `tools/net_tools.rs:239` vs `:256` |
| 2 | `ApprovalStack::contract_lines()`（含 Lane C 放行）**生产路径零调用**；`RunReport.bash_denials` 走的是 `gate.denials()` 另一条 | `agent/run.rs:2423`、`tools/approval.rs:1341` |
| 3 | 全仓**零** `security.*` journal kind（命名空间干净可占） | `grep` 全仓 |

## 决定

### 决定 1：一个事件 + 一个类型 + 一个收集器（不是五套）

新增 `RunEvent::SecurityEvent { class, subject, decision, reason, hash }`，
配 `SecurityClass`（六类）与 `SecurityDecision`（四值），以及 `SecurityRecord`
（**唯一构造点**：`subject` 截断、字段校验都在这里做）。

* **为什么不五类各造一个变体**：五类事件的字段集完全相同。各造一个会出现五份各自
  「正确」但接缝处对不齐的字段（AGENTS.md §7 判例）。统一成一个变体 + 枚举判别，
  消费方（journal sink / TUI / 交付契约）只需一处扩展。
* **`SecurityClass` 六类**（AC5 列了五类，本 ADR 补第六类）：
  `sensitive_path` / `sensitive_outbound` / `canary` / `lane_c_release` /
  `model_mismatch` / **`injection_marker`**。
  > 第六类的理由：AC3 要求「来源豁免也要记一条 `security.event`」，而 AC5 的五类里
  > 没有语义相符的类目。硬塞进别的类目会让审计面撒谎，故单列；中和（`blocked`）与
  > 豁免（`allowed_by_exemption`）共用本类，由 `decision` 区分。
* **`SecurityDecision` 四值**：`blocked`（执行前直拦）/ `denied`（审批闸门拒绝）/
  `allowed`（放行：Lane C / 业主逐条确认）/ `allowed_by_exemption`（来源豁免）。
  > 「闸门拒绝」与「执行前直拦」**刻意分列**：前者有审批通道（业主可复议），后者没有。

### 决定 2：收集器挂在**闸门**上，三个产生点共用同一个 `Arc`

`SecuritySink`（`Mutex<Vec<SecurityRecord>>`）由 `ApprovalStack` 创建一份，
传给 `LedgerGate` / `BlastRadiusGate` / `SensitiveGate` **同一个 `Arc`**。

* **为什么必须共用**：Run 循环只能通过 `self.gate`（trait 对象）取事件。若每个闸门
  各持一份，循环只看得见最外层那个 ⇒ 内层的敏感拒绝与 Lane C 放行**静默丢失**——
  正是本切片要消灭的「最危险那面留痕最弱」。
* **为什么走 `ApprovalGate` 的两个新 trait 方法**（`record_security` /
  `drain_security_events`，都有默认实现 ⇒ 既有实现零扰动）：`ctx.gate` 已是全链路
  共用的同一个对象，安全事件与拒绝台账**同源**。
* **`ApprovalStack::drain_security_events()` 委托给 `self.gate`**，不另持一份
  （否则又出现两处各自读一份拷贝——见「施工中自查到的两处偏差」）。

### 决定 3：事件在 **Run 循环**派发（产生点在工具层）

* 工具层（闸门 / `net_tools` / registry 出口）只 `record_security(...)`；
* Run 循环在**每次工具调用后** `drain_security_events()` 并逐条 `on_event`；
* `ModelMismatch` 的产生点在流错误路径 ⇒ 在 `note_model_mismatch` 里直接派发
  （判据取自 S7 的 `ProviderError::ModelMismatch`，**只翻译不另写判据**）。

### 决定 4：`subject` 与 `hash` 的纪律（**凭据原文永不落盘**）

* `subject` ≤200 字节（`SECURITY_SUBJECT_LIMIT_BYTES`，UTF-8 安全截断，**不加截断标记**
  ——本字段是机器面标识）；
* **`subject` 不得含命中原文**：命令串取首 token（`cat`）、URL 取 `host`
  （`evil.example`）——命中就在 query/参数里（`?k=sk-…` / `?x=<哨兵>`），把原文写进
  `subject` 等于把密钥又落一次盘（journal 是持久层，写进去删不掉）；
* 凭据形态 / 哨兵只留 `hash`（SHA-256 指纹）；
* `reason` 是**机器可读键**（`sensitive-outbound` / `canary-in-url` / `model-mismatch` …），
  不是渲染句（承 #169 T4-C 判例）。

### 决定 5：不上 wire/RPC（同 `RunStallDetected` 判例）

进程内呈现（TUI 瞬时行）+ journal 落盘；终局 `RunOutcome::Failed` 已随
`RunStateChanged.detail` 上 wire，无需再扩 RPC 契约面。

### 决定 6：TUI 当场可见（Q4=A 的另一半）

`tui_bridge::translate_run_event` 新增分支 → `Key::AgSecurityEvent`（zh/en/ja 三语）。
**类目与裁决用稳定短名不译**（机器面锚点，翻译会让 `grep` 与审计对不上号），只有
整句外壳按生效语言渲染。

### 决定 7（**修正既有缺陷**）：`ModelMismatch` 在重试决策表里不得落 `_ => Retry`

S7 把 `ModelMismatch` 写进了 `ProviderError::is_retryable()`（返回 `false`），
但**生产路径走的是 `RetryPolicy::decide()`**，而它当时落进 `_ => Retry` 兜底
⇒ 同一事实两处答案相反：单测在 `is_retryable` 那边绿，实跑却退避重试 10 次
（**实测 303 秒**；本轮端到端测试首次跑出 325 秒才暴露）。

修法：`decide()` 的确定性失败臂补 `ModelMismatch`；并新增接缝测试
`seam_is_retryable_agrees_with_decide` —— 对同一错误，两处必须给一致结论。

## 施工中自查到的两处偏差（如实记录）

| # | 现象 | 处置 |
| --- | --- | --- |
| 1 | 首版 `subject` 直接放 URL / 整条命令 ⇒ 原文里就含着哨兵/凭据形态，违反 AC5「只留哈希」 | 命令串取首 token、URL 取 host；两条测试加硬断言（`!subject.contains("sk-")` 等） |
| 2 | `ApprovalStack` 另持一份 `security` 字段读自己那份 ⇒ **反向验证不转红**（测试走 `stack.drain_security_events()`，生产走 `stack.gate()`） | 删字段，改为委托 `self.gate`；重跑反向验证 ⇒ 4 条转红 |

> 第 2 条是**反向验证救回来的**：一个「两处各自正确」的读法，在测试里绿、在生产里丢。

## 明确不做（诚实边界，与 plan Out of scope 一致）

- **不做内容语义判定**（不判断「这段话是不是在指使我偷密钥」）；
- **看不到的面**（ADR-095 已登记，本批不扩大承诺）：`curl -d @file` 的真实请求体、
  net 响应体、跨调用变量流、文件内容里的密钥；
- **system prompt 是否被上游改写** —— 抓不住（soxbot 只看见自己发出去的东西）；
- **`security.event` 不上 wire/RPC**；
- **不做审计查询 UI**（`/logs` 里能看到行，本批不做筛选/统计界面）；
- 不修 `check-lane-c.sh` ② 由文档注释满足的缺陷（独立条目，见 S6 的 ADR-095 记录）。

## 影响

| 面 | 变化 |
| --- | --- |
| `core::agent::events` | 新增 `RunEvent::SecurityEvent` / `SecurityClass` / `SecurityDecision` / `SecurityRecord` / `SecuritySink` / `SECURITY_SUBJECT_LIMIT_BYTES` |
| `core::tools::approval` | `ApprovalGate` 增两个默认实现方法；三闸门共用 `Arc<SecuritySink>`；四处产生点接线 |
| `core::tools::net_tools` | 出域阻断留痕（F7 缺口） |
| `core::tools::registry` | 注入标记命中留痕（中和 / 豁免各一类裁决） |
| `core::agent::run` | 每次工具调用后 drain 并派发；`note_model_mismatch` |
| `core::provider::retry` | **修缺陷**：`ModelMismatch` ⇒ `Fail`；新增接缝测试 |
| `runtime::run` | journal `security.event`（无自由文本）；RPC 投影不新增 wire 帧 |
| `cli::tui_bridge` | `AgSecurityEvent` 三语瞬时行 |
| `core::i18n` | 新增 `AgSecurityEvent`（zh/en/ja） |
