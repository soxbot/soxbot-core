# ADR-038：协议层文案出清（T5-G）——结构化过协议层、渲染上移消费边

- 状态：**accepted**（业主 2026-11-02 批准 T5-G 立项：「按建议继续」）
- 关联：Epic #169（i18n）T5-G、ADR-005（Shell 契约）、ADR-037（message catalog 形态）
- 日期：2026-11-03

## 背景

i18n 棘轮（Issue #169 §4.4）扫描 `crates/*/src/**/*.rs` 的裸 CJK 界面文案。T5-F 把 `Lang`
下移 protocol 后，最后一块架构障碍面是 **protocol 的 6 行 wire 载荷预拼 zh 串**：

* `Negotiation::Reject.hint`（`mismatch_hint` / `malformed_hint` 两条模板）
* `Negotiation::AcceptDegraded.reason`（`degraded_reason` 一条模板）
* `events_resume_reply` 的 `message` / `detail` 字面量
* `parse_orchestration_mode` 的 `Err(String)` 预拼 zh

这些串随 `HandshakeRejected.hint` / `HandshakeAck.reason` / `Warning.message` / `Error.*`
帧**直接上 wire**——它们是协议载荷，不是终端 UI 文案。

## 决策

1. **`Negotiation` 全结构化**：`Reject` 删 `hint: String`（保留 `error`/`client_version`/
   `server_version`，信息完备）；`AcceptDegraded` 的 `reason: String` 改为携带
   `client_version`/`server_version` 两个结构化字段。
2. **渲染上移消费边，wire 字节逐字节不变**：
   * `runtime::server` 的 reject hint 本就走自家 `RpcDetail::VersionMismatch.zh()`（negotiate
     的 hint 在 runtime 侧是死载荷）；降级 reason 新增 catalog 键 `RpcDetailDegradedReason`；
     warning 正文经 `warning_event(渲染闭包)` 注入。
   * `response(reason渲染, hint渲染)` / `warning_event(reason渲染)` 改为**接受渲染闭包**——
     协议层是叶子（`ALLOWED_INTERNAL_DEPS = []`），不得依赖 `core::i18n`，故文案面由调用方
     注入；loopback 对端（conformance 唯一对端，examples 在棘轮扫描面外）持本地副本。
   * `events_resume_reply(seq, message, detail)` 文案参数化。
   * `parse_orchestration_mode` 的 `Err(String)` 改为结构化 `OrchestrationModeError{mode}`；
     runtime/graph 边经新键 `OrchestrationModeInvalid` 恒 zh 渲染。
3. **zh 真源以「迁移参照常量」留在 protocol**（`DEGRADED_REASON_ZH` 等 4 条）：协议层不能依赖
   文案表，而 wire 载荷字节必须稳定 ⇒ 真源留在协议层、消费端**逐字节复刻**（runtime 走
   catalog 键、loopback/测试持同形副本）。这些常量按**机器协议真源**登记进扫描器豁免
   （`PROTOCOL_SENTINELS`，逐字匹配、反假守卫同既有哨兵规则）。
4. **棘轮同步下调**：303 → 297（protocol 6 → 0）；self-test ⑤（非恒真守卫）要求基线随实测
   下降，已同步。

## 兼容性（contract 门禁 L2 判据）

* **wire 字节不变**：C-1~C-6 全绿（6/6），`HandshakeRejected.hint` / `HandshakeAck.reason` /
  `Warning.message` 的内容与迁移前逐字节一致（conformance + runtime golden 断言锁定）。
* **Rust API 破坏面**（workspace 内全部消化，无外部消费者）：
  * `Negotiation::Reject{hint}` → 删字段；`AcceptDegraded{reason}` → 改双版本串字段；
  * `Negotiation::response()` → 加 2 个渲染闭包参数；`warning_event()` → 加 1 个；
  * `events_resume_reply(seq, since_seq)` → 改 `(seq, message, detail)`（`since_seq` 并入
    detail 文本，由调用方拼）；
  * `parse_orchestration_mode` 返回类型 `Result<(), String>` → `Result<(), OrchestrationModeError>`。
* **conformance 语义不变**：C-2 的「hint 非空 + 含双方版本串」由 loopback 副本继续满足。

## 后果

正面：protocol 扫描面裸 CJK 归零（6 → 0）；文案形态单一真源（结构化字段 + 消费边渲染）；
i18n Epic 的架构障碍面清零，剩余仅 cli（#112 协调区 246）与 shell-tui（51，等 #112 走查）。

负面/代价：消费端三处副本需保持逐字节一致（由 conformance wire 断言 + runtime golden 表
锁定，漂移即红）；渲染闭包让 `response()` 签名变长（可读性代价换契约清洁）。

替代方案（已否）：① hint/reason 留在协议层恒 zh（登记判例即可）——棘轮永远卡 6 行，且
「协议层持界面文案」与本 Epic 方向相悖；② hint 结构化进 `.proto`（新 message）——改 IDL，
收益不成比例（hint 本就是人类可读提示，字段级结构化无消费方）。

## 待验证事项

* M4（parallel 编排）落地时若 hint 需多语化，消费边只需换渲染闭包实现（协议层不动）——
  本决策为此预留了注入点。
