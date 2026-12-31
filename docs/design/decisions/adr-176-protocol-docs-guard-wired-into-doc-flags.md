# ADR-176：协议 IDL ⇄ 契约文档锚点对齐接入 `doc-flags`（补 15 个缺失锚点）

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=1`，`gates=ci-check,doc-flags`）
- 状态：accepted

## 1. 发现：一个「声明为门禁、实际无调用点」的脚本

`scripts/check-protocol-docs.sh`（Issue #172 T2 交付，2026-11）做的是**双向**校验：
`Envelope.oneof body` 的成员 ⇄ `docs/schema/protocol/messages.md` 的 `### <Name>` 锚点。

实跑它：**FAIL**，报 **15 个 body 成员缺锚点**（#232 M2/M3 与 #233/#234 新增的消息）：
`ConfigGet` / `ConfigSet` / `ModelsList` / `SkillsList` / `RolesList` / `DoctorGet` /
`SessionRename` / `SessionDelete` / `ConfigValue` / `ModelsPage` / `SkillsPage` /
`RolesPage` / `DoctorReport` / `BackgroundTaskEvent` / `ReasoningDelta` / `Compacted`。

**为什么长期没被发现**：它**从未出现在任何门禁或 `classify-change.sh` 里**
（`git log -S "check-protocol-docs" -- scripts/classify-change.sh scripts/gate.sh` **零命中**）。
它的头部注释与 fastlane 台账都写着「由受影响门禁调用方显式执行」——那句是**愿望**不是事实。
ADR-156 §4 也登记过「这 15 条改动前就缺锚点」，但当时只是记了一笔，没修。

## 2. 补锚点（15 条）

按方向分两节追加到 `messages.md` 末尾：

- **客户端 → 服务端（102..109）**：`ConfigGet` / `ConfigSet` / `ModelsList` / `SkillsList` /
  `RolesList` / `DoctorGet` / `SessionRename` / `SessionDelete` —— 每条写**语义 + 错误面**
  （如 `SessionDelete` 的三道闸：`confirm` 非 true ⇒ `DECODE_ERROR` 零删除；不存在 ⇒ `NOT_FOUND`；
  有活动 run ⇒ `UNSUPPORTED`；并写明物理删除 + tombstone 留痕）。
- **服务端 → 客户端（152..159）**：`BackgroundTaskEvent` / `ReasoningDelta` / `Compacted` /
  `ConfigValue` / `ModelsPage` / `SkillsPage` / `RolesPage` / `DoctorReport`。

**顺带修正 3 处过时表述**：`AgentSpawned` / `AgentMessage` / `AgentCompleted` 原写「**只定义不产生**
（M4 预留 ②）」，而 ADR-132（M3）已把它们投影出来（`SubagentStarted/Progress/Finished`）⇒
改为「**M3 起已产生**」，并写明 `SubagentHeartbeat` **仍不上 wire**（有反向断言钉住）。

**结果**：`check-protocol-docs.sh` **PASS**：`oneof 成员 65/65 锚点对齐；ErrorCode 8 值对齐`。

## 3. 挂进门禁（既有 `doc-flags`，不新增门禁）

`check-doc-flags.sh` 新增**第五判据** `protocol_docs_check`（`GATES_ALL` 与
`EXPECTED_GATE_COUNT=11` 一字未改）：

- 直接调 `scripts/check-protocol-docs.sh`，把 rc 归纳进 `run_check` 的失败条件；
- 输出行 `doc-flags: 协议 IDL ⇄ messages.md 锚点对齐 OK`（失败时打印 rc 并点名缺失成员）；
- 可用 `DOC_FLAGS_SKIP_PROTO=1` 隔离；
- 触发面扩到 **`*.md` | `crates/cli/src/args.rs` | `proto/*`** —— `proto/*` 原本**不在**触发面
  （改 proto 由 `conformance` 兜），但第五判据的判定对象正是「proto 成员 ⇄ md 锚点」，
  只改 proto 不改 md 恰是它的失败面 ⇒ 不挂等于漏掉一半触发面。已加进 `gates_for_path`，
  并把 self-test 用例 ①（proto）的期望从 `scoped,conformance,ci-check` 改为
  `scoped,conformance,ci-check,doc-flags`；`--self-test` **28/28** 仍全过。

**反假守卫（R3）**：`--self-negative` 从 9 臂扩到 **10 臂**——新增 ⑩：临时删掉
`### ArtifactsList` 锚点 ⇒ 断言 `protocol_docs_check` 报 `__PROTODOC__2__` 且**指名**
`ArtifactsList`；`trap` 保证还原（含异常退出）。10 臂全过。

## 4. 边界（诚实登记）

- **只查锚点存在**，不查文档描述的**正确性**（字段名/错误码语义写错仍靠人工）；
- `proto/*` 改动**不触发** `doc-flags`（只有 `*.md` 与 `args.rs` 触发）——
  也就是说「改了 proto 忘了补锚点」仍要等到改到 md 才会被抓住；
- 该脚本的 `ErrorCode ⇄ errors.md` 那一半判据（8 值）同时被接入（同一次调用）；
- 本轮没追查「#172 T2 当时为什么没挂进门禁」的根因（台账已散失）。

## 5. 同族第 16 批

「**脚本存在但没被调用**」是这类缺陷的新形态：ADR-152/153/158/161 清理的是
「注释/文档说没做、实际已做」，本轮是「**校验器说自己在门禁里、实际没人调它**」。
共同点还是那句——**同一个事实写两处、只改一处**（脚本头部与台账写了「已挂门禁」，脚本本身没挂）。
