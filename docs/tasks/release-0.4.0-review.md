# PR 评审报告 — sox.bot 0.4.0 发布门 §4（独立评审 MANUAL 步）

- 评审对象：PR #无（直推 main；0.4.0 发布门批次 `git log 8c07424..HEAD`，289 commits / 211 files）
- Issue：#114 / #125 / #124 / #136（草案已过）+ #152 / ADR-030 / resume / #154（追加项，本次重点）
- 版本：`0.4.0-{待发布门抬升}`（当前 workspace 仍为 `0.3.0`，未打 tag）
- 评审者：独立子代理（第三方；非实现者）
- 评审范围：聚焦草案后追加项（#152 reliability 大修 T0-T6 / ADR-030 provenance / regular resume 回放修复 / e2e 挂载 / holon 学习）；4 个 Epic 轻审（子 Issue 全闭合 + 门禁绿）
- 结论：**有条件通过**（0 blocker / 0 major / 4 minor / 2 nit）

> 门禁状态（引用，非本次复跑）：`negative-tests.sh` 193/0（release-gate step 4 验证，2026-10-11）；`ci-check` 本次复跑 PASS；`gate.sh all` 10/0/0（台账 2026-10-08）；coverage 95.08%（#152 S6 验收官独立复跑）。

---

## Findings

| # | 严重级别 | 文件:行 | 问题 | 证据 | 影响 | 建议 |
|---|----------|---------|------|------|------|------|
| F1 | minor | `crates/core/src/provider/client.rs:838-855`（`OpenAiCompletions::with_budget` / `AnthropicMessages::with_budget`） | **T_first_byte 未在 socket 层精确执行**：`idle_floor = min(T_idle, T_total)` 用于 SO_RCVTIMEO（所有读，含响应头等待阶段），`T_first_byte=30s` 仅用于错误分类（`elapsed >= first_byte`），不参与 socket 超时设定。缺省预算下（first_byte=30s / idle=60s / total=300s），静默网关的首字节实际超时为 60s 而非 30s。 | `with_budget` 的 `idle_floor` 计算不含 `first_byte`：`(false, false) => budget.idle.min(budget.total)`。ADR-029 §6 已写明「首字节前用 T_first_byte、之后切 T_idle」为同层表达方式，但实现取固定值。测试 `tc_ac1_1_first_byte_timeout` 用 `TINY_BUDGET{first_byte=300ms, idle=300ms}` ——两者相等故未暴露差异。 | 低（安全方向偏长：用户多等 30s；分类正确；非数据损坏）。UX 层面首字节超时比设计晚一倍。 | 后续可在 `FixedIdle::await_input` 内按 `got_first_byte` 切换 `after` 值（首字节前用 `min(first_byte, total)`、后用 `min(idle, total)`）；当前形态在 ADR-029 §6 已登记为「可用同层表达」，属已知简化非缺陷。 |
| F2 | minor | `crates/core/src/provider/client.rs:19-28`（`TOOL_OUTPUT_BANNER_TOP/BOT` 常量） | **ADR-030 边界哨兵可被注入文本模仿**：边界文案为源码公开常量（开源仓库），注入者可读源码得知哨兵值并在工具输出中伪造 `〔工具输出结束〕` 提前闭合边界，其后注入指令性文本。 | `TOOL_OUTPUT_BANNER_BOT = "〔工具输出结束〕"` 为字面量常量；ADR-030 §4 已自述「边界文本本身可能被模仿……弱密码学保证，如实记录」。 | 低（ADR 定位为「缓解」非「防住」，注意力锚定降低注入成功率而非零信任边界）。注入者须精确匹配哨兵串且模型仍可能识别嵌套边界。 | 如需加强：(a) 边界行加随机 nonce（每请求生成，注入者不可预知）；(b) 演进到方案 C（协议层 `origin` 字段，wire 侧结构化隔离）。当前已诚实标注限制，不阻塞发布。 |
| F3 | minor | `crates/core/src/agent/run.rs:244/326`（`std::thread::sleep(retry_backoff[…])`） | **退避睡眠期间取消检查延迟**：`sleep(4s)` 后才 `cancel.load()`，用户 Esc 后须等满当前退避档才生效（最坏 4s）。 | send 阶段重试：`std::thread::sleep(self.retry_backoff[(attempt-1)]); if cancel.load() { break Err(e) }`；流中途重试同构。 | 低（最长 4s 不可取消窗口；非死锁；用户可感知延迟）。 | 可改为分段 sleep 循环（如每 100ms 检查一次 cancel），或用 `Condvar::wait_timeout`。当前 4s 上限在可接受范围。 |
| F4 | minor | `crates/core/src/provider/error.rs:69-71`（`truncate_utf8_head`） | **banner 摘要无内容脱敏**：`InvalidPayload.head_excerpt` 直接截取响应体前 300B，不做控制字符过滤或凭据模式过滤。网关错误页理论上可含敏感信息（虽 banner 场景下概率低）。 | `truncate_utf8_head` 只做限长 + UTF-8 边界安全，无内容过滤。#152 验收 F3 已登记为 minor。 | 低（banner 为网关 HTML 页，非凭据载体；URL 不含 API key——key 在 header）。 | 若后续出现含凭据的 banner 再补过滤；记录即可。 |
| N1 | nit | `tests/e2e/case-tc-ac12-mock-hang.sh:75`（TUI 面 `sleep 2`） | TUI 面以固定 `sleep 2` 等待启动后注入回车，启动慢于 2s 时首轮丢失。验收报告 F2 已登记。 | `run_tui_face` 内 `{ sleep 2; printf '写一首俳句\r' …}`。 | 极低（实测 4/4 稳定通过）。 | 可改为就绪探针（轮询首帧出现）。 |
| N2 | nit | `crates/core/src/provider/client.rs:621`（`from_sse_text` doc 重复） | `ChatStream::from_sse_text` 文档注释出现两段重复的「测试支持：直接从 SSE 文本构造流」描述。 | diff 中 `+    /// 测试支持：直接从 SSE 文本构造流（走真实解析路径）。` 出现两次。 | 无（纯文档重复，不影响行为）。 | 删除重复段。 |

---

## 追加项逐项评审

### 1. #152 reliability 大修（T0-T6）

**设计一致性**：ADR-029（S1 FixedIdle 包装层）+ #152 §6.2/§6.3/§6.4/§6.5 的三级超时 + 三态分类 + 重试子环在实现中一致落地：
- `fixed_idle.rs`：`FixedIdleConnector` 在 `DefaultConnector` 后追加 `Transport` 包装层，`await_input` 覆写 `NextTimeout.after` 为固定值，`reason` 保留——与 ADR-029 §3 唯一改动点吻合。
- `stream_contract.rs`：`classify()` 纯函数 + `DeliveryGoal::is_met` 聚合判据；§6.7 五处规格歧义显式裁定并登记（去 `&self`、输入改 `&StreamEvent`、goal 不参与单载荷、内容非空优先、`[DONE]` 判 Valid）——全部非静默。
- `error.rs`：`ProviderError::{Timeout, InvalidPayload, EmptyResponse}` + `is_retryable()` 纯分类；可重试/不可重试边界与 §6.5 一致（T_total 不可重试、429/5xx 可、4xx 非 429 不可）。
- `client.rs`：`ChatStream::with_budget` 看门狗全自计时（spike 副产品①：经 rustls 后 ErrorKind=Other 不可依赖）；R1 banner / R3 5 连中性 / EOF 零有效判定到位。
- `run.rs`：重试子环 attempt 提升到 run 级（T5 修复 T3 遗留 bug——逐轮重置致无限循环）；零有效载荷门控（AC-7b）；`Retrying` 事件禁静默（AC-6）。

**安全**：
- 重试注入风险：**无**。重试仅在零有效载荷时触发（send 阶段失败或流中途零载荷），已收载荷（TextDelta/ToolCallDelta/Usage）不可重试（正文可能已上屏/已落盘）。重试重发同一请求（含 round 1 工具结果——F1 裁定 (a)），不执行新工具调用。
- `head_excerpt` ≤300B 限长 + UTF-8 安全（F4：无内容脱敏，minor）。

**资源与稳定性**：
- 重试资源泄漏：**无**。超时后连接被丢弃（ADR-029 §7②），重试走新连接。`ChatStream` drop 时底层连接随之释放。mock 等待循环 EINTR 容错（单次 read 错误不提前关连）。
- idle read 超时合理性：缺省 60s 合理（业主已裁 #152 §13 #1）；`timeoutTotalSecs` 可配置覆盖；`Some(0)` 三项全零关闭看门狗（回退 T2 前行为）。
- T_first_byte 精度（F1，minor）：socket 层用 `min(T_idle, T_total)` 而非 `T_first_byte`，首字节实际超时 60s 而非 30s（安全方向偏长）。
- 退避取消延迟（F3，minor）：`thread::sleep` 期间不检查 cancel，最长 4s 不可取消窗口。
- panic 兜底（T4）：`catch_unwind` + `finished_backfill` 补发 `Finished(Failed)`——线程静默死亡根修。

**测试真实性**（抽查）：
- `tc_ac1_1_first_byte_timeout`：真 TCP（`Mock::start_silent`）+ 真 transport + 实测耗时 `∈ [300,450]ms`——非 mock 时钟。
- `tc_ac2_1_idle_timeout_after_frames`：真 TCP（`start_then_hang` 发 3 帧后静默）+ 已收正文保留断言 `"甲乙丙"` + `Timeout(Idle)` + 负断言 `Done ⇒ panic`。
- `tc_ac5_1_retry_twice_then_succeed`：`FlakyTransport` fail×2→ok，断言 served==3 + attempts==[1,2]。
- `tc_ac7b_1_payload_received_no_retry`：transport 内嵌 `assert_eq!(n, 0)`——第二次请求即 panic（门控失效必红）。
- `f1_multiround_tool_then_zero_payload_midstream_retry`：round 1 工具完整收尾 → round 2 零载荷断流 → 重试成功；**机械锚点 = round 2 重试请求携带 round 1 工具结果**（`tool_call_id=="call-f1"` wire 证据）——非字符串拼装。
- `retry_classification_matrix`：逐变体锚定（Network/FirstByte/Idle 可重试；Total/4xx/Sse 不可）。
- e2e `case-tc-ac12-mock-hang.sh`：四面（-p/json/rpc/TUI-PTY）+ 对端 CONN==16 精确断言（ADR-029 §8 教训落实：客户端自述不作数）。
- **无跳测/空断言/注释断言/期望值改实现输出**（#152 S6 验收 §5 反投机检查 10 条全过）。

**结论**：#152 实现与设计一致，安全无 blocker，资源无泄漏，测试真实。F1（T_first_byte 精度）为已知简化（ADR-029 §6 登记），不阻塞。

### 2. ADR-030 provenance（工具输出包边界）

**设计一致性**：ADR-030 方案 B（装配层文本边界）在 `client.rs` 的 `openai_content` / `anthropic_content` 落地：
- `Role::Tool` 消息在 wire 拼装层包 `TOOL_OUTPUT_BANNER_TOP` + 原文 + `TOOL_OUTPUT_BANNER_BOT`。
- 非 Tool 角色不包边界（指令通道保持原样）。
- journal / TUI 保持原文（边界只在 wire 层加）。
- `AnthropicBlock::ToolResult.content` 由 `&'a str` 改 `Cow<'a, str>` 以容纳 Owned 边界文本。

**安全**：
- 边界绕过（F2，minor）：哨兵为公开常量，注入者可伪造闭合边界。ADR-030 §4 已诚实标注「弱密码学保证」「缓解非防住」。
- 正向验证：工具输出含边界 + 原文；负向验证：用户消息不含边界（不误伤指令通道）。

**测试真实性**：
- `adr030_tool_output_banner_wraps_wire_only`：to_value 层——原文不污染 + openai/anthropic 双 wire 含边界 + 用户消息不包边界。
- `adr030_banner_in_raw_http_body_both_transports`：抓真实 HTTP 请求体（mock 500，走完整 serde+发送路径）——比 to_value 更端到端。
- e2e `case-adr030-provenance.sh`：真实 soxbot 二进制 + mock tool-call provider + 抓第 2 请求 wire body + grep 哨兵 + 正负双向断言 + 临时 HOME 幂等。

**结论**：ADR-030 落地与设计一致，F2（边界绕过）为 ADR 已知限制，不阻塞。

### 3. regular resume 回放修复

**修复正确性**：`tui_session.rs` 的 `resume_into` 此前 `fullscreen &&` 守卫短路——regular 模式只回显「已切换」不回放历史。修复：新增 `replay_to_stream`（与全屏 `replay_session` 同源 `TuiDocument::from_journal`），渲染行推进 scrollback。双模式化（fullscreen=文档替换、regular=流回放）。

**测试**：+2 测试（流回放含空会话 0 块诚实 / 坏 journal 告警 / 行宽 ≤80；regular 分支 + 全屏分支不回归）。

**结论**：修复正确，无安全/资源问题。

### 4. e2e 挂载

- `e2e.sh --mock-hang`（TC-AC12-1）+ `e2e.sh --adr030` 子命令登记。
- self-check 增文件存在性检查（`case-adr030-provenance.sh` + `mock-tool-call.py` + `case-tc-ac12-mock-hang.sh` + `mock-provider.py`）。
- 审计表漂移史第 11/12 次回写（N 1344→1348）——T6 漏跑被 TC-G-1 机械拦截后补回写（#152 S6 F5 闭环）。
- testing-gates.md §10 通用 e2e 模式登记。

**结论**：挂载完整，审计表同源。

### 5. holon 学习落地（#154）

- 立案 #154（后台任务句柄 `wake=task_result`）。
- ADR-030 草案（provenance）参考 holon 文章信任拓扑。
- 参考书目登记进 ADR README。
- **零业务代码**（纯设计层）。

**结论**：无评审对象（零代码），设计登记完整。

### 6. 四 Epic 轻审（#114 / #125 / #124 / #136）

- 子 Issue 全闭合（#115-#122 / #129-#133 / CLI-1~CLI-8 / #137-#141）。
- 门禁绿（台账 2026-10-08 `gate.sh all` 10/0/0、coverage 95.27%）。
- ADR 齐全（ADR-016~028）。
- schema 迁移（v1→v2 纯加列 `cwd`，`default_migrations()` 注册表完整，迁移前自动 `.bak`）。
- 协议字段新增纯增量（`ToolCallFinished.duration_ms` 字段号 5、`BudgetUpdated.input/output_tokens` 字段号 5/6——原 `reserved 5..15` 首槽，旧消费端忽略即可）。

**结论**：子 Issue 闭合 + 门禁绿 + ADR 齐全，轻审通过。

---

## 已核对

- [x] 设计一致性 / [x] 安全 / [x] 资源与稳定性 / [x] 性能
- [x] 可观测性 / [x] 配置与回滚 / [x] 测试真实性 / [x] 红线合规

### 安全核对明细
- 注入：ADR-030 边界为注意力锚定（非安全边界），F2 已登记；重试无注入面（零载荷才重试）。
- 鉴权与越权：角色工具策略 `RolePolicy::allows` 三面同源（prompt / request.tools / 执行层纵深拒绝）；CLI 工具选择合流。
- 数据安全：API key 仅内存 / `$ENV_VAR` / `keychain://`；`head_excerpt` ≤300B 限长（F4：无内容脱敏）；URL 不含凭据。
- 依赖：`regex`/`toml`/`image`/`rustix` 均有 ADR 登记（ADR-017）；`image` default-features=false 仅四编解码 feature；`ureq =3.4.2` 精确锁（ADR-029 §6 unversioned::transport 不跟随 semver）。

### 资源核对明细
- 重试无连接泄漏（超时后连接丢弃，重试走新连接）。
- `catch_unwind` 兜底 panic（线程不静默死亡）。
- `CANCEL_CONTRACT_GRACE=300ms` 宽限期防在途契约丢失。
- mock 等待循环 EINTR 容错。
- 退避上限 3 次 / 合计 7s（`RETRY_BACKOFF` 单一真源）。

### 测试真实性核对明细
- 真实 TCP mock（非 mock 时钟）：`start_silent` / `start_then_hang` / `FlakyTransport` / `DualTransport`。
- 实测耗时断言：`tc_ac1_1` ∈ [300,450]ms。
- 对端侧独立观察：e2e CONN==16 精确断言（ADR-029 §8 教训）。
- 负断言普遍：`Done ⇒ panic` / `!contains("仅推理")` ↔ `!contains("超预算")` 交叉 / `!contains("③ 未完成/风险：（无）")`。
- 机械锚点非字符串拼装：F1 测试的 `tool_call_id=="call-f1"` wire 证据。
- 无跳测/空断言/注释断言（#152 S6 §5 反投机检查 10 条全过）。

### 红线合规
- R1 无 CI pipeline（`ci-check` PASS）。
- R2 提交身份 = liangbo-odn / liangbo@onedotnet.com（git log 核对）。
- R3 无跳过/弱化/伪造门禁（F5 漏跑已闭环：验收官独立复跑 negative 193/0 绿）。
- R4 Release Note 在位（`docs/tasks/release-0.4.0.md`）。
- R5 远端 Issue / 本地 docs/tasks 同步。
- R6 #152 已闭合（S6 终评 B 88/100）；#153 已闭合；#155 立案（不阻塞 0.4.0）。

---

## 须向业主明示的未决项

| # | 项 | 现状 | 建议 |
|---|------|------|------|
| U1 | **F1：T_first_byte 精度** | socket 层用 `min(T_idle, T_total)` 而非 `T_first_byte`；缺省首字节实际超时 60s 非 30s | ADR-029 §6 已登记为「可用同层表达」；如需精确 30s，后续在 `FixedIdle::await_input` 内按 `got_first_byte` 切换 after 值。**不阻塞 0.4.0 发布。** |
| U2 | **F2：ADR-030 边界绕过** | 哨兵为公开常量，注入者可伪造闭合边界 | ADR-030 §4 已诚实标注「弱密码学保证」「缓解非防住」。如需加强可加随机 nonce 或演进到方案 C（协议层 origin 字段）。**不阻塞 0.4.0 发布。** |
| U3 | **#155 advisor 通道缺活性看门狗** | 立案未实现（#152 同源缺陷；`execute_advisor` 缺重试子环 + 交付有效性判定） | Release Note §4.1 G9 已申报「#151 上线前须修；不阻塞 0.4.0」。**不阻塞 0.4.0 发布。** |
| U4 | **ADR-030 模型概率行为 spike** | 20 条注入样例拒答率量化未做 | ADR-030 §5 待验证事项 2；机械验证已完成（e2e + 单测）。**业主决定是否做；不阻塞。** |
| U5 | **版本号未抬升 / tag 未打** | workspace 仍 `0.3.0`；`v0.4.0` tag 未打 | 发布门通过后按 §5 抬升 `0.3.0 → 0.4.0` + 打 tag（沿用 0.2.0/0.3.0 惯例可后置）。 |

---

## 评分与评级

- 评级：**B+（有条件通过）**
- 得分：92 / 100
- 扣分台账：

| 阶段 | 事由 | 扣分 |
|------|------|------|
| F1 | T_first_byte 未在 socket 层精确执行（已知简化，ADR 登记） | -2 |
| F2 | ADR-030 边界哨兵可被模仿（ADR 已标注限制） | -2 |
| F3 | 退避睡眠期间取消检查延迟（最长 4s） | -2 |
| F4 | banner 摘要无内容脱敏（限长已做） | -1 |
| N1 | e2e TUI 面固定 sleep 2 时序脆弱 | -0.5 |
| N2 | from_sse_text doc 重复 | -0.5 |

> 无 blocker / 无 major / 无造假扣分。所有 minor/nit 均为已知限制或改进项，不影响发布安全性。

---

## 最终结论

**有条件通过**——0 blocker / 0 major / 4 minor / 2 nit。

追加项（#152 reliability 大修 + ADR-030 provenance + regular resume + e2e 挂载 + holon 学习）实现与设计一致，安全无 blocker，资源无泄漏，测试真实（真 TCP mock + 实测耗时 + 对端独立观察 + 负断言普遍 + 机械锚点非字符串拼装）。4 个 Epic 子 Issue 全闭合 + 门禁绿。

所有 minor/nit 均为已知限制或改进项（ADR 已登记 / 验收报告已记录），**不阻塞 0.4.0 发布**。业主须明示接受的未决项见上表（U1-U5），其中 U3（#155 advisor 看门狗）须在 #151 上线前修。

建议：业主批准发布门后，抬升版本号 `0.3.0 → 0.4.0` + 打 tag `v0.4.0`。
