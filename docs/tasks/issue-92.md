# Issue #92 — provider openai 流式解析缺陷修复

> 根因/修法/AC 见 Issue 正文（真云批次 #91 发现；假网关字节重放 + SSE 逐块插桩定位）。

## 落地
- 修复：`parse_openai_payload` → `parse_openai_events`（返回全部事件按序）；`ChatStream.pending` 队列逐个交付；role-only/usage-only 空载荷 continue，不再制造假 Done；`[DONE]`/EOF 收尾语义不变。
- 回归测试：`openai_stream_role_only_chunk_must_not_terminate_early`（真实网关字节形状：role-only 提前收尾 / 同块 tool_calls+finish_reason / usage-only 跳过三合一）。
- 门禁：cargo test core 195/195、cli 9/9、workspace 无 FAILED、clippy 0 告警。
- 提交：`42c3fa5`（分支 chore/91-92-real-env）。

## 验收记录

### 验收测试报告（S6）

- 验收官：test-acceptor（独立复跑；非实现者）
- 验收对象：Issue #92 @ `42c3fa5`（分支 chore/91-92-real-env，main..HEAD = 6c1424b/f2818ca/42c3f a5/bac7c5b 共 4 笔）
- 结论：**干净**（0 blocker / 0 major / 2 minor，其中 1 项已在验收中闭环）
- 产出文件：本文件（验收记录节）+ 新增回归加强测试 `crates/core/tests/issue92_stream_accept.rs`（3 用例）

#### 根因声明真实性核对（独立反证）

`git show 42c3fa5` 逐行核对，两项根因声明均属实：

1. 旧 `parse_openai_payload` 末尾 `out.into_iter().next().unwrap_or(StreamEvent::Done{finish_reason:None})` —— role-only/usage-only 空载荷确实会制造假 `Done{None}` 并置 `finished=true` 提前收尾；旧注释「单载荷多事件：M1a 合并为首个」已随修复删除，`into_iter().next()` 丢事件行为已消除。
2. 新实现 `parse_openai_events` 返回全部事件按序（text/reasoning/tool_calls → Done 最后）；`ChatStream.pending`（VecDeque）逐个交付；空 Vec ⇒ `continue` 不收尾；`[DONE]` 与 EOF 兜底 `Done{None}` 语义均保留（client.rs L269-277/L246-252/L687-704，本次验收逐行读代码确认）。

#### 门禁执行结果（本次独立复跑，非 CI，非旧报告）

| 门禁 | 命令 | 结果 | 证据 |
|------|------|------|------|
| 单元/集成全量 | `cargo test --workspace` | 通过：374 passed / 0 failed（core 198 = 195 原有 + 3 验收新增；conformance 6/6 内含） | 本地实跑，2026-09-25（验收会话） |
| 静态检查 | `cargo clippy --workspace --all-targets` | 通过：0 告警，rc=0 | 同上 |
| 全量 TC 回放 | `bash scripts/negative-tests.sh` | 通过：**193 / 0 / 0**（干净树=bac7c5b 上跑；套件有干净树守卫，验收提交后复跑见下） | 同上 |
| 全量汇总 | `bash scripts/gate.sh all` | 通过：`GATE SUMMARY passed=10 failed=0 not_implemented=0` | 同上（含验收新增测试后复跑仍 10/0/0） |
| 覆盖率 | `bash scripts/gate.sh coverage` | 通过：行覆盖 95.24%（下限 95%）；非 nightly ⇒ 分支覆盖不可评估（已知边界 #69 §10-8） | 同上 |

#### AC 验证

| AC | 结果 | 证据 |
|----|------|------|
| AC-1（role-only 不提前收尾，Done 携带 finish_reason） | ✅ | 代码路径核实（空 Vec ⇒ continue）+ **验收新增直测** `issue92_role_only_then_finish_reason_chunk_not_terminated_early`：按真实网关顺序（tool_calls 流 → role-only → 独立 finish_reason 块）断言恰好 [ToolCallDelta, Done{Some("tool_calls")}]，全绿 |
| AC-2（同块 tool_calls + finish_reason 两事件按序） | ✅ | 实现侧回归 `openai_stream_role_only_chunk_must_not_terminate_early`（client.rs 内联）断言 order == [text, tool, done] 且 done_reason=="tool_calls"——旧代码该断言必红（旧首事件只出 ToolCallDelta、Done 被丢），判别力成立；本次复跑绿 |
| AC-3（usage-only 跳过，[DONE]/EOF 收尾） | ✅ | **验收新增直测**两条：usage-only→[DONE] 断言 [TextDelta, Done{None}]；usage-only→EOF 断言 EOF 兜底 Done{None}，全绿 |
| AC-4（既有 openai/anthropic 测试回归全绿） | ✅ | `cargo test --workspace` 374/0（含 anthropic 全链路 mock、sse_errors_and_eof_done、openai 全链路 mock 等既有用例）；conformance 6/6；negative 193/0/0 维持 |

#### 品质维度评估（D1–D12）

| 维度 | 结论 | 问题 | 建议 |
|------|------|------|------|
| D1 功能设计 | 达标 | 两层根因均修；收尾语义唯一化（[DONE]/EOF）设计正确 | 无 |
| D2 代码规范 | 达标 | VecDeque 缓冲职责单一；注释引用 #92 可追溯；与既有 let-chains 风格一致 | 无 |
| D3 UI 审美 | N/A | 无 UI 面 | — |
| D4 UX 易用性 | N/A | 无交互面 | — |
| D5 生产运维 | 达标 | 无新增配置/部署面 | 无 |
| D6 可观测性 | 达标 | 错误路径（坏 JSON/网络）仍 fail 终止可定位 | 无 |
| D7 可靠性 | 达标 | EOF 兜底/错误终止语义保留；[DONE] 唯一收尾源 | 无（多 choices 同块 Done 后拖尾事件属理论边界，openai 流式 n=1） |
| D8 性能与资源 | 达标 | 每 chunk 一次 Vec 分配，量级可忽略 | 无 |
| D9 安全 | 达标 | 未触及凭据/传输层；R13 fail-closed 不变 | 无 |
| D10 兼容与迁移 | 达标 | llama.cpp 无 [DONE] 的 EOF 容忍保留；anthropic 路径零改动 | 无 |
| D11 文档与交付 | 达标 | issue-92.md 落地节与实现一致；根因/修法描述准确 | 无 |
| D12 测试真实性 | **minor 扣分（已闭环）** | 实现侧回归测试字节序中 role-only/usage-only 位于 Done **之后**，修复后这两个块永不被解析（Done 出队即 finished=true）⇒ AC-1 字面 Given 与 AC-3 收尾路径未被直接断言（该测试仅在旧代码上失败，属间接锁缺陷）；测试注释「三合一」略过誉 | 已由验收官新增 `crates/core/tests/issue92_stream_accept.rs` 3 用例直测补齐（F-1） |

#### 缺陷与修正

| 编号 | 说明 | 归属 | 处理 | 复跑结果 |
|------|------|------|------|----------|
| F-1 | 回归测试未直接覆盖 AC-1 字面 Given（role-only 后随 finish_reason 块）与 AC-3 收尾路径——Done 后的块在新代码下不被解析，断言对这两块实际未走到 | 测试代码 | 验收官直接修正：新增 `crates/core/tests/issue92_stream_accept.rs`（3 用例，纯加强、零产品文件改动） | `cargo test -p soxbot-core --test issue92_stream_accept` 3/3 绿；workspace 374/0；clippy 0 告警；gate.sh all 10/0/0 |
| F-2 | （nit）测试注释宣称「role-only 与 usage-only 块不产生事件、不收尾」，实际该两块在样本字节序中位于 Done 之后、不被解析；判别力仍成立（旧代码必红） | 测试代码注释 | 已在 F-1 新测试文档注释中如实说明差异；不改原注释（避免改产品文件） | — |

#### 反投机检查

- [x] 无跳测/禁测：client.rs 测试模块无 `#[ignore]`/注释断言；grep 未见投机形态（仅 serde `skip_serializing_if` 属性）
- [x] 断言有效（抽查结果）：done_reason=="tool_calls" 精确断言对旧实现必红；验收官另加 3 条精确序列断言全绿
- [x] 覆盖率为真实复跑数据：gate.sh coverage 本次实跑 95.24% 行覆盖
- [x] 用例与 AC 映射完整：AC-1/2/3 各有直测（F-1 补齐后），AC-4 全量回归绿
- [x] 提交身份合规：4 笔均 `liangbo-odn <liangbo@onedotnet.com>`，无 Co-authored-by

#### 评级

**A（92/100）**

扣分台账：

| 项 | 扣分 | 说明 |
|----|------|------|
| D12 覆盖面（F-1） | −5 | AC-1 字面 Given/AC-3 收尾路径未被实现侧测试直接断言；验收中以 3 条新用例闭环，无遗留隐患 |
| D12 注释过誉（F-2） | −3 | 测试注释「三合一」覆盖描述与实际解析路径不符（判别力不受影响） |

理由：根因声明与修法经独立反证完全属实；四条 AC 全部有直测证据；全部门禁独立复跑绿；唯一发现的覆盖缺口属测试代码且已在验收中加强闭环（修正只加强、未削弱任何断言）；无投机取巧。次要偏差不构成质量隐患。
