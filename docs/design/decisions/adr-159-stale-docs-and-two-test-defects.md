# ADR-159：过时表述批量清理 + 两个测试缺陷（丢帧读取器 / schema 断言 v4→v5）

- **状态**：accepted（轻轨，2026-12-31）
- **关联**：#232 / #233（`schema v5`）· ADR-158（`events.resume` 改 `Accepted`）
- **性质**：**零生产行为改动**（仅注释、文档、i18n 文案与两处测试）

## 1. 背景

`§5=A`（ADR-158）把 `events.resume` 的协议路由结论从 `Unsupported` 改成 `Accepted`、
`#233` 把索引库 schema 从 v4 升到 v5 之后，代码里仍有一批**读起来与实现相反**的表述，
以及两处**测试**遗留缺陷（在一次 `scoped` 局部测试里同时暴露）。

## 2. 过时表述（逐条核过事实，不是措辞洁癖）

| 位置 | 旧口径 | 与事实的冲突 | 新口径 |
| --- | --- | --- | --- |
| `crates/cli/src/main.rs` 模块头 | 「`-p` 装配后明确『执行循环未接线（T12）』exit 3」 | `-p` 早已走 `run_once_dispatch`（或 `--runtime attach`）跑完整一轮 | 「`-p` 跑一轮执行循环」 |
| `crates/cli/src/lib.rs` 模块头 | 「`-p "<goal>" [-a]`（装配侧，执行循环 → T12/T10）」 | 同上 | 「`-p "<goal>" [-a]`（跑一轮执行循环）」 |
| `crates/cli/src/lib.rs` `EXIT_RUN_NOT_WIRED` | 「`-p` 的退出码：装配完成但执行循环未接线」 | **该常量已无任何引用**（全仓 `grep` 只有定义一处）：`-p` 接线后没人用它 | **删除**（死常量；`EXIT_RUNTIME_NOT_WIRED` 保留，`runtime stop/restart/logs` 仍 exit 3 且被 `cli_entry` 判据钉住） |
| `crates/cli/src/args.rs` `Command` 文档 | 「解析结果（T9 面；执行循环属 T12/T10）」 | 同上 | 「执行循环由 `-p` / TUI 各自承接」 |
| `crates/core/src/provider/client.rs` 模块头 | 「流式只透传 delta（工具调用增量聚合属 **T12**）」 | 聚合已实现：`ToolCallAccumulator`（同文件）并在 `agent/run.rs:1299` 消费 | 「聚合由 `ToolCallAccumulator` 承担（agent 层消费）」 |
| `crates/core/src/provider/mod.rs` 模块头 | 「流式事件透传 delta（聚合属 T12）」 | 同上 | 「聚合在 `client::ToolCallAccumulator`」 |
| `crates/shell-tui/src/lib.rs` 模块头 | 「斜杠命令 **12 个**全解析（§4.7 子集）」 | `COMMANDS` 现为 **53** 条（`[&str; 53]`） | 「全表 `COMMANDS`（53 个）全解析」 |
| `crates/shell-tui/src/approval.rs` | 「与 `core::tools::PromptAnswer` 的桥接属 T9/T12」 | 桥接已在 cli 侧（`tui_session` / `attach` 各自做） | 「桥接在 cli 侧」 |
| `crates/core/src/i18n/messages.rs` `RpcDetailUnsupportedRequests` | 「该请求类型属**后续任务（T3/T8/T12）**；M1b 的 runtime 阶段提供…」 | 该文案今天仍在用，但只在「**服务端未装配该能力**」（如 `run_driver` 为 `None` ⇒ `RunStart`/`ApprovalAnswer` 回 `Unsupported`）时出现 —— 说「属后续任务（T3/T8/T12）」已不成立 | 「该请求类型当前不可用（服务端未装配对应能力，如执行核缺位）」（三语同步） |

**为什么必须改**：这些不是风格问题 —— 读 `main.rs` 模块头会以为 `-p` 还在 exit 3；
读 `provider` 会以为工具调用聚合还没做；读 `shell-tui` 会以为只有 12 个斜杠命令。
AGENTS.md §7 的判例（「文档承诺与代码不一致」）在这一侧同样成立：**文档说没有，代码有**。

## 3. 两个测试缺陷（`scoped` 局部测试里同时暴露）

### 3.1 `attach.rs` 的假 daemon 读取器丢帧 ⇒ 并发时挂死

`attach::tests::events_resume_returns_replayed_batch_and_exposes_gap` 的 `read_one`
每次从 `dec.feed()` **只取第一帧就返回**，其余帧被丢弃。客户端把 `Handshake` 与
`EventsResume` 连续 `write` 时，两者常被**合并成一次 `read`** ⇒ 第二帧丢失 ⇒
假 daemon 永久等不到 `EventsResume`。

- **实测**：`scoped` 两次都在该测试上挂起（`has been running for over 60 seconds`，
  整体 `rc=124`）；**单独跑该测试 0.04s 通过** —— 典型的并发时序缺陷。
- **修法**：加**帧队列**（`VecDeque`，同 ADR-135 §4.1 在 `protocol_runner.rs` 修过的同款）。
- 顺手 `grep` 确认：`crates/` 内没有第二处「feed 后只取第一帧」的辅助函数。

### 3.2 `project_cmd` 的 store 分节断言仍写 `schema v4`

`project_cmd::tests::store_section_reports_uninitialized_and_counts` 断言
`"[store] schema v4 |"`；而 **#233 已把 schema 升到 v5**（新增 `session_tombstones`）。

- **为什么漏了**：#233 改了 `core/src/session/store.rs` 与 `project/store.rs` 的迁移注册表，
  但 `cli/src/project_cmd.rs` 这条断言不在那次 `scoped` 的过滤串里（改的是 core 文件），
  直到本轮改 `cli/src/lib.rs` 触发 `soxbot-cli` 全库测试才暴露。
- **修法**：断言改 `schema v5 |`；同时修正该测试上方注释与 `core/src/project/mod.rs`
  模块头里「schema v4」的写法（注明「#230 起 v4；现随 #233 到 v5」）。

## 4. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/test-scoped.sh` | **PASS**（cli 91 passed · core provider 302 passed · shell-tui 374 passed） |
| `python3 scripts/check-i18n-hardcoded.py` | **0 行 == 基线 0 行** |
| `bash scripts/gate.sh ci-check` | **PASS** |
| `bash scripts/check-doc-flags.sh` | 违规 **0**（.md=280） |
| `bash scripts/check-contract-compat.sh` | **3 passed**（本篇即 L2 要求的同提交 ADR 变更） |

## 5. 边界

- **零生产行为改动**：全部为注释 / 文档 / i18n 文案 / 测试；`EXIT_RUN_NOT_WIRED` 的删除
  是删**已无引用**的 `pub const`（不是改语义）。
- **`RpcDetailUnsupportedRequests` 是 wire 可见文案**（`error.detail`）——已 `grep` 确认
  无判据或 conformance 断言旧文本；文案改为中性描述「服务端未装配对应能力」。
- **第一批之后仍留的阶段编号**：`T12/T10` 这类阶段编号在代码注释里还有若干处——那些是
  **计划指向**而非「未实现」声明。**其中 7 处经复核确与实现相反，已在 §6 一并订正**；
  剩下的（`runtime/config.rs` 的「落盘实现属 T3」、`shell-tui/lib.rs` 的「真机走查属 T13」）
  经核**成立**，保留不动。

## 6. 第二批同型残留（同一轮自查，零行为改动）

第一轮清了 9 处后，再扫一遍（`grep` 找「未实现 / 未接线 / 属 T<NN> / 落盘归 T9 / 欠账」）
又发现 7 处**与实现相反**的表述：

| 位置 | 旧口径 | 与事实的冲突 |
| --- | --- | --- |
| `runtime/server.rs`（会话管理族段注释） | 「**RunStart 仍 UNSUPPORTED**：执行核属 T2」 | 紧跟其后的 `RunStart` 分支有 `Some(handle)` 真承接（`run_driver` 装配时）；只有 `None` 才回 `UNSUPPORTED` |
| `runtime/server.rs`（`tc_ac6_1` 的文档） | 「daemon run 执行体**属 T12 欠账**，另案」 | 已实现且**有钉板**：`daemon_serve_with_driver_accepts_run_start`（本文件） |
| `core/project/memory.rs` | 「磁盘格式与持久化**归 T9**」 | 落盘已由 **#230** 完成（`project::store` 的 SQLite 两表，schema 现 v5） |
| `core/project/binding.rs` | 「落盘**归 T9 之后的存储面**」 | 同上：`session_bindings` 表（#230） |
| `core/lib.rs` | 「骨架占位……**具体实现属 T3/T4/T5/T6/T12**，T0a 只建立结构」 | 五个模块早已逐个落地 |
| `core/provider/client.rs`（`StreamEvent` 文档） | 「透传 delta；**聚合属 T12**」 | 聚合已实现（`ToolCallAccumulator`，同文件） |
| `shell-tui/event.rs` | 「桥接……**属 T9/T12**」 | 桥接已在 cli 侧 `tui_bridge::translate_run_event` |

**保留未改的**：`docs/schema/config/models-api.md` 的「bedrock/vertex 已识别未实现」（**准确**，
`ProviderApi::is_implemented()` 为假且加载期 fail-loud）、`runtime/config.rs` 的
「落盘实现属 T3 / 语义属 T8」（描述**配置层**自己的分工，成立）、`shell-tui/lib.rs` 的
「真机走查属 T13」（**计划指向**，不是「未实现」声明）。

**验证**：`scoped` **PASS**（覆盖 `project::binding` / `project::memory` /
`provider::client` / `runtime server` / `shell-tui event`）· `i18n` 0 行 · `ci-check` PASS。
