# Issue #152 任务台账（S3）

> 远端真源：[soxbot/soxbot-core#152](https://github.com/soxbot/soxbot-core/issues/152)
> 上游评审：S2 [`issue-152-review.md`](issue-152-review.md)（需修改）→ S2.1
> [`issue-152-review-round2.md`](issue-152-review-round2.md)（**可进 S3**，blocker=0 / major=0）
> 前置 spike：**#153** `spike(provider): 中断阻塞读三方案验证`（T0，关键路径）
> 轨道：**A 轻轨**（子代理 0）｜覆盖率：本 Issue 按**发布门口径**（单元 ≥ 95%）
> 分支：`fix/152-t4-tui-self-rescue`（T4 已合并）｜T0 收口分支：`spike/153-idle-read-interrupt`（已合并删）

## 1. 任务总表

| # | 任务 | 依赖 | 状态 | 验收锚 |
| --- | --- | --- | --- | --- |
| T0 | **中断阻塞读三方案 spike** → ADR | — | ✅ **已完成**（#153 + [ADR-029](../design/decisions/adr-029-interrupt-blocking-read.md)：**S1 胜出**，`accepted`（2026-10-10 业主批准：采纳 S1 + spike 覆盖率豁免）；证据 `../design/decisions/evidence/spike-idle-read/`） | #153 判定规则（采数前登记）；机械判定唯一结论；负例 TC-AC7-1 通过 |
| T1 | `ProviderError::{Timeout, InvalidPayload, EmptyResponse}` + `DeliveryGoal` / `StreamVerdict` / `classify()` 纯函数 + `TimeoutBudget` | — | ✅ **已完成**（`f2bdb43` + `b9e5a61` → merge `dd0c642`，见 §2） | Issue §7 AC-1…AC-6 + §8 TC |
| T2 | 流层活性契约：`T_first_byte`(30s) / `T_idle`(60s) / `T_total`(300s, config 覆盖, 0 关)；**按 ADR-029 S1**（`DefaultConnector` 后追加 `FixedIdleConnector` 包装层覆写 `NextTimeout.after`；超时类别**自计时**判定——经 rustls 后 `ErrorKind` 为 `Other` 非 `TimedOut`；超时后连接被丢弃 ⇒ 重试走新连接） | T0 ✅ + T1 ✅ | ✅ **已完成**（`7c9c018` → merge `88a52b2`，见 §1.2） | AC-7…AC-11 |
| T3 | 重试器：可重试/不可重试判定 + 退避 `1s,2s,4s`（**睡眠合计上限 7s**）+ `RunEvent::Retrying` 留痕 | T2 | ✅ **已完成**（`ba09b6a` → merge `b421c35`，见 §1.3） | AC-12、AC-14 |
| **T4** | **TUI 自救兜底**（A1 三路径统一 / A2 panic 兜底 / A3 Esc 当场脱离） | **—** | ✅ **本次完成**（见 §2） | AC-7b、AC-15、AC-13 |
| T5 | 契约 ③ 渲染（超时/重试/banner/仅推理）+ journal 落盘 | T2,T3 | ✅ **已完成**（`d03ad51` → merge `dd14389`，见 §1.4） | TC-AC10-1 |
| T6 | 四面 e2e（`e2e.sh --mock-hang`）+ 文档收口 | T5 | ⏳ 未开工 | AC-15、§8 e2e 组 |

关键路径：~~T0~~✅ → ~~T1~~✅ → ~~T2~~✅ → ~~T3~~✅ → ~~T5~~✅ → ~~T6~~✅（**全部完成**）；`T4` 已完成。

## 1.1 本次交付：T1（core 侧类型与纯逻辑）

**改动面**：`crates/core/src/provider/{error,mod,stream_contract,client}.rs`（`f2bdb43` +359、`b9e5a61` +82/−25 → merge `dd0c642`）。**纯类型 + 纯函数 + 单测，零流层接线**（`with_budget` 属 T2）。

| 交付物 | 位置 | 内容 |
| --- | --- | --- |
| ① 三错误变体 | `error.rs` | `Timeout{phase, elapsed}` / `InvalidPayload{url, head_excerpt}` / `EmptyResponse{url}` + `TimeoutPhase{FirstByte, Idle, Total}`；Display 全为**可操作文案**（含下一步建议；沿 #77 红线 R13 口径） |
| ② 300B 摘要助手 | `error.rs` `truncate_utf8_head` | ≤300B、UTF-8 字符边界安全回退、超限尾加 `…`；5 项单测（ASCII/多字节/边界/极小/文案含 url） |
| ③ 交付目标 | `stream_contract.rs` `DeliveryGoal{Text,ToolCall,Either}` | 聚合级判据 `is_met(text_nonempty, tool_call_complete)`（§6.1 表）；**不得用「收到了字节」当交付**写进 doc |
| ④ 三态判定 | `stream_contract.rs` `StreamVerdict{Valid,Neutral,Invalid(InvalidReason)}` + `classify()` 纯函数 | 单载荷纯判：非空文本/Reasoning ⇒ Valid、tool_calls ⇒ Valid、合法 finish/usage ⇒ Valid；空 delta、`finish_reason:""` ⇒ Neutral；结构层无效（R1/R2/未知 `event:`）属 T2 流层（`InvalidReason::{Structural, Mismatched}` 已定义供其用） |
| ⑤ 预算类型 | `client.rs` `TimeoutBudget{first_byte,idle,total}` | 缺省 30s/60s/300s 常量 + `Default`；0 = 关闭语义写进 doc；`with_budget` 留 T2（T1 不交无行为假接口） |

### 1.1.1 实施期规格歧义处置（**显式登记，非静默变更**）

§6.7 注册文本的 `classify(&self, api, payload, goal)` 存在四处内部矛盾，实施裁定如下（`_api`/`_goal` 前缀下划线即登记形态）：

| # | 歧义 | 处置 | 依据 |
| --- | --- | --- | --- |
| 1 | 注册写「纯函数」却带 `&self` | **去 `&self`**，改自由函数 `classify(api, event, goal)` | 纯函数优先；无状态载体是自我矛盾 |
| 2 | 注册输入是 `payload: &str`，但三态判据实际锚在**解析后的事件**（`StreamEvent`） | 输入改 `&StreamEvent`；payload 字符串级判定（R1/R2/坏 JSON）属 T2 流层 | stream_contract 只做单载荷语义判，不做解析 |
| 3 | `goal` 是否参与单载荷三态 | **不参与**（保留参数占位，签名面与注册一致）：§6.3 三态判据与 goal 无关，§10 明确 reasoning 无论 goal 均为有效进度；goal 只在聚合级 `DeliveryGoal::is_met` 生效 | 避免同一 chunk 因 goal 不同在 Valid/Neutral 间漂移 ⇒ 计数器不稳定 |
| 4 | 「尚未含 id/model 的 chunk ⇒ 中性」vs「内容非空 ⇒ 有效」谁优先 | **「内容非空 ⇒ 有效」优先**；id/model 比对需要跨载荷期望值，整体属 T2 流层 | 若中性优先，纯补全型 chunk（无 id/model、只有 delta 文本）会被误判中性，在 §6.4 R3 下白白触发更早 fail-loud，`T_idle` 也会被误伤 |
| 5 | `[DONE]` 不在 §6.3 有效清单 | 判 **Valid**（协议终止符，经 `StreamEvent::Done{finish_reason:None}` 通道） | 规格缺口，实施期补齐并在模块头登记 |

### 1.1.2 测试与门禁

新增 10 项单测：`stream_contract.rs` 5 项（`tc_ac1_1_valid_signals` / `tc_ac1_2_neutral_signals` / `tc_ac1_3_done_is_valid` / `tc_ac1_4_goal_agnostic_per_chunk` / `tc_ac1_5_goal_is_met_truth_table`）+ `error.rs` 5 项（截断 ASCII/UTF-8/极小 + 三阶段文案 + 两变体文案）。`provider` 过滤 75 passed / 0 failed；`soxbot-core` lib 全量 427 passed。

门禁（`classify ⇒ track=light contract_check=0 gates=unit,coverage,ci-check`，合并后复跑）：

| 门禁 | 结果 |
| --- | --- |
| `unit` | **[PASS]**（workspace 全量） |
| `coverage` | **[PASS]** 行覆盖 **95.04%**（下限 95%）✓；扫描面断言 ✓（92 .rs ⊆ 跟踪 94） |
| `ci-check` | **[PASS]**（ALLOW-LIST 仅 informational） |

## 1.2 本次交付：T2（流层活性契约）

**改动面**：`crates/core/src/provider/{client,mod}.rs` + 新模块 `fixed_idle.rs`（`7c9c018` → merge `88a52b2`）。**B1（`T_idle` 不可实现）就此清零**。

| 交付物 | 位置 | 内容 |
| --- | --- | --- |
| ① S1 生产落地 | `fixed_idle.rs` | `FixedIdleConnector`：`DefaultConnector` 后追加 `Transport` 包装层，`await_input` 把 `NextTimeout.after` 覆写为固定 `min(T_idle, T_total)`（`reason` 保留便于诊断）；`idle=0` 不装层（看门狗关闭 = 产品原样）。零新增依赖；`ureq =3.4.2` 精确锁。`ProbeTransport` 行为单测四面：after 覆写 / reason 保留 / transmit 委派不动 / 错误透传 |
| ② 预算接线 | `client.rs` 双 transport | 持 `TimeoutBudget`（缺省 30s/60s/300s；`with_budget` 构造器），Agent 以 S1 形态组装；send 阶段 `ureq::Error::Timeout`（**结构化匹配，非 `io::ErrorKind`**——spike 副产品①）+ 自计时 ≥`T_first_byte` ⇒ `Timeout{FirstByte}` |
| ③ 流层看门狗 | `ChatStream::with_budget` | 自计时判定 `T_first_byte` / `T_idle`（**中性载荷不重置**，§6.3）/ `T_total`；每轮读前 + EOF/读错误后双检查 |
| ④ §6.4 机械判定 | `ChatStream::next` | **R1** banner（首个 `data:` 帧前 head 非空 ⇒ `InvalidPayload`，head ≤300B UTF-8 安全截断）；**R3** 5 连中性零有效 ⇒ `InvalidPayload`；EOF 零有效 ⇒ **`EmptyResponse`**（**替换 E8 的 EOF⇒Done 谎报成功**；有有效载荷时保留 llama.cpp EOF-Done 容忍——既有测试 `sse_errors_and_eof_done` 锚定） |
| ⑤ Mock 注入扩展 | `client.rs::tests` | `start_silent`（accept 后不回字节）/ `start_then_hang`（发 3 帧后静默不关）；等待循环 **EINTR 容错**——单次 read EINTR 提前关连曾致全量偶发假 Done（教训：mock 自身也要防提前断开，「客户端自述不可信」同样适用于夹具） |

### 1.2.1 测试与门禁

新增 18 项：`fixed_idle` 6（覆写/委派/透传/双构造）+ `client` 12（TC-AC1-1 耗时实测 303ms ∈ [300,450]/TC-AC2-1 已收正文保留/TC-AC3-1/3-2/4-1/11a-1/R3 正反例/head 截断/`with_budget` 零值关闭/流内 FirstByte 臂）。全量 **445 passed / 0 failed**；coverage **95.01%**（下限 95%）✓；`unit` / `coverage` / `ci-check` 三门禁 PASS；`cargo fmt --check` 提交前独立自检 ✓（T4 教训）。

### 1.2.2 实施期裁定（显式登记，非静默变更）

| # | 议题 | 裁定 | 依据 |
| --- | --- | --- | --- |
| 1 | §6.2.1 说 `T_total` 以 `min` 组合于 S1 层「每读剩余」 | S1 层取**连接期定值** `min(T_idle, T_total)`；`T_total` 的逐事件判定由流层看门狗兜底 | S1 层无逐读预算感知（Transport API 无 per-read 钩子回传剩余）；§6.2 明示「T_total 事件边界检查 + T_idle 零事件兜底，二者互补」 |
| 2 | send 阶段（响应头等待）超时的归类 | `ureq::Error::Timeout` **结构化匹配**（非 ErrorKind）+ 自计时 ≥`T_first_byte` ⇒ `Timeout{FirstByte}`；在 `stream()` 直接返回（流尚未构造） | S1 层把 RecvResponse 的 after 同样覆写 ⇒ 静默网关在 send 阶段到点；TC-AC1-1 实测 303ms |
| 3 | banner + EOF 零有效判 `InvalidPayload` 还是 `EmptyResponse` | **已见非 SSE 字节（head 非空）⇒ `InvalidPayload`**（R1 优先）；纯空体/仅心跳（head 空）⇒ `EmptyResponse` | §6.4：banner 判定优先于空响应（③ 文案不同）；AC-3 要求摘要进契约 |
| 4 | EOF 且有有效载荷 | 维持 `Done{finish_reason:None}`（llama.cpp 容忍） | 既有测试 `sse_errors_and_eof_done` 锚定，AC-13 不回归 |
| 5 | Mock 偶发假 Done（全量并发时 ~1/8） | `start_then_hang` 等待循环 EINTR 容错：单次 read Err 不提前关连 | 「客户端自述不可信，必须有对端侧独立观察」（ADR-029 §8 教训）同样适用于夹具自身 |

### 1.2.3 下一步

**T3（重试器）**：依赖已解除——`Timeout{phase}` / `InvalidPayload` / `EmptyResponse` 三类可重试错误源已就绪；§6.5 分类 + 退避 1s/2s/4s（睡眠合计 ≤7s）+ `RunEvent::Retrying` + §6.7 三处 match 点。

## 1.3 本次交付：T3（重试器）

**改动面**：6 文件——`provider/{error,client}.rs`、`agent/{run,events}.rs`、`runtime/run.rs`、`cli/tui_bridge.rs`（`ba09b6a` → merge `b421c35`）。

| 交付物 | 位置 | 内容 |
| --- | --- | --- |
| ① 重试分类 | `error.rs::is_retryable` | **可重试** = Network（连接失败/TLS/EOF）/ `Timeout{FirstByte}` / `Timeout{Idle}` / 429 / 5xx / `InvalidPayload` / `EmptyResponse`；**不可重试** = `Timeout{Total}`（剩余预算不足）/ 4xx 非 429 / Sse（协议错误 fail-loud）/ Config / CredentialRefused / EnvVarMissing / Keychain / Capability |
| ② 重试子环 | `agent/run.rs` | send 失败：同请求重发（`retry_in_progress` 门控——**不递增轮次、不重发 RoundStarted/Usage**）；流中途错误：**零有效载荷门控**（`round_text` 空 + `acc.has_pending()` false + 无 Usage）——已收 TextDelta/ToolCallDelta/Usage ⇒ **不可重试**（AC-7b：正文可能已上屏/已落盘）；退避 `RETRY_BACKOFF=[1s,2s,4s]`（合计 7s，§6.5 单一真源）最多 3 次；退避中取消 ⇒ 以真因 Failed 收口 |
| ③ 留痕 | `RunEvent::Retrying{attempt,reason}` | 每次重试必发（**禁止静默，AC-6**）；§6.7 三处 match 点全接：tui_bridge `Push("⟳ 第 N 次重试：…")`（不迁移 7 态）/ journal sink `run.retrying` 落盘（回放可见）/ RpcProjector 归入不上 wire 跳过组（§13 #3 业主裁决） |
| ④ 辅助接缝 | `client.rs` | `ToolCallAccumulator::has_pending()`（AC-7b 载荷门控）；`cfg(test) from_buf_reader`（组合层流中断注入，不发布） |

### 1.3.1 测试与门禁

新增 7 项：TC-AC5-1（fail,fail,ok ⇒ 恰 2 个 `Retrying` 且 attempt=1,2、共 3 次请求）/ TC-AC6-1（reason 非空 fail-closed）/ TC-AC7b-1 + 真实流中断配套（已收载荷 ⇒ 请求计数==1、零 Retrying、终态 Failed、已收正文事件面保留）/ 退避耗尽（持续失败 ⇒ 计数==4、恰 3 个 Retrying）/ 分类矩阵（逐变体锚定）/ 7s 退避计划 / journal `run.retrying` 落盘 + tui_bridge 提示行臂。全量 **1058 passed / 0 failed**；coverage **95.01%** ✓；unit / coverage / ci-check 三门禁 PASS；fmt 独立自检 ✓。

### 1.3.2 实施期裁定（显式登记，非静默变更）

| # | 议题 | 裁定 | 依据 |
| --- | --- | --- | --- |
| 1 | TC-B7-1 既有测试与 T3 语义冲突（单次 Network 失败现在会被重试恢复） | 测试注入改为**连续失败 4 次**（1 原始 + 3 重试），断言请求计数 2→5 | T3 后「fail 一次即 Failed」不再是预期行为——重试恢复是 §6.5 的正确行为；原测试意图（失败传播）由连续失败保留 |
| 2 | §6.5「退避 ≤ T_total 剩余预算」如何保证 | 由**分类面**保证：`T_total` 超预算本身不可重试 ⇒ 退避只会发生在 T_total 未耗尽时；且 7s 退避 ≪ 300s 缺省 T_total | 流层无跨请求预算感知（T_total 是单流口径，§6.2）；不加跨请求计数器（过度工程） |
| 3 | send 失败重试是否重新计轮次 | **不计**：`retry_in_progress` 门控跳过 rounds+=1 / RoundStarted / Usage 上报 | 重试重发等价于同一次请求（§6.5 幂等前提：零有效载荷零副作用） |
| 4 | 退避中用户按 Esc | 停止重试，以**真因 Failed** 收口（不是 Cancelled） | 取消只是打断退避等待，失败真因是 provider 错误；文案不误导 |
| 5 | 已收 Usage 但零 TextDelta/ToolCallDelta | **不可重试**（通则含 Usage，F4 显式列出） | 用量已发生 ⇒ 重放会重复计费 |

### 1.3.3 下一步

**T5（契约 ③ 渲染 + journal 落盘）**：依赖已解除——`Timeout{phase}` / `InvalidPayload`（head_excerpt）/ `EmptyResponse` / `Retrying{attempt,reason}` 数据源全就绪。

### 1.4 本次交付：T5（契约 ③ 渲染 + journal 落盘）

**改动面**：`crates/core/src/agent/{report,contract,run}.rs` + `crates/runtime/src/run.rs`（`d03ad51` +457/−5 → merge `dd14389`）。

| # | 交付物 | 内容 |
| --- | --- | --- |
| ① | RunReport 扩展 | 新增 `retry_count`（最终重试次数）/ `last_retry_reason`（末次原因）/ `risk_notes`（交付风险注记）——③ 的 T5 原料；`failure_contract` 构造点同步补零值 |
| ② | 契约 ③ 渲染（`build_contract`） | 重试台账行「重试 N 次；末次原因：…」——**成功也记**（用户有权知道这轮是重试出来的，AC-5/§6.5）；`risk_notes` 逐行渲染；顺序 = 失败原因 → 重试台账 → 风险注记 → 审批拒绝 → 取消 |
| ③ | run.rs 循环接线 | `Timeout{Total}` ⇒ ③ 注记「本轮超预算：已用 …（T_total）」（AC-11a，**不写**「仅推理」）；`length` + 零正文 + 有推理 ⇒ 失败原因「仅推理、无正文…」（AC-11b，**不写**「超预算」）；已收载荷中断 ⇒ 注记「已收部分载荷，不重试」（AC-7b）；banner/EmptyResponse 经 `failure` Display 原文透传（AC-3/AC-4 文案天然不同，含 ≤300B 摘要） |
| ④ | **T3 遗留 bug 修复** | `attempt` 原在轮循环内声明，流中途重试（`retry_in_progress; continue`）每轮重置为 0 ⇒ 可重试中途错误（banner/EOF/静默）**永不耗尽**退避（无限循环）；提升到 run 级、仅非重试轮重置（重试属同一逻辑请求） |
| ⑤ | 测试接缝 | `AgentLoop.retry_backoff`（缺省 `RETRY_BACKOFF`；测试注入零退避，重试语义不变） |

**journal 落盘（TC-AC10-1）**：零新代码——banner ⇒ `InvalidPayload` ⇒ Failed ⇒ `model_text` 空 ⇒ `persist_turn` 落 system + `[运行结论]` 契约（③ 已含摘要）⇒ AC-10 自动成立；由集成测试机械验证。

### 1.4.1 测试与门禁

新增 10 项断言/测试：契约层 5（重试台账含成功态 / 超预算+时长 / 仅推理 / 载荷注记 / 耗尽双录）+ 循环层 3（reasoning-only 真流 / 超预算注记 / banner 耗尽 4 请求 + 台账=3）+ TC-AC7b 注记断言 + **TC-AC10-1 集成**（mock TCP banner×4 连接 ⇒ journal 最后一条 system 含 `载荷无效` + 摘要 + `[运行结论]`，且全文件无「③ 未完成/风险：（无）」）。全量 **1023 passed / 0 failed**；unit / coverage / ci-check 三门禁 PASS；fmt 独立自检 ✓；clippy 零新增（5 处均为既有债）。

### 1.4.2 实施期裁定（显式登记，非静默变更）

| # | 议题 | 裁定 | 依据 |
| --- | --- | --- | --- |
| 1 | §6.5「最多 3 次」按轮还是按 run 计 | **按逻辑请求计**（非重试轮重置）——重试重发不递增轮次（T3 裁定 #3），同一逻辑请求的重试共享计数；新工具轮 = 新请求 ⇒ 重新计 3 次 | 退避语义锚定「同一请求反复失败」；跨轮累计会让 round 1 的 send 失败吃掉 round 2 的重试预算 |
| 2 | banner/EmptyResponse 的 ③ 摘要是否另立注记 | **不另立**——`failure` Display 原文已含 url + ≤300B 摘要，③ 经「失败原因：」透传；AC-3/AC-4 文案不同由变体天然保证 | 避免同一摘要重复渲染两行；`risk_notes` 只承载无法从 failure 字符串判读的结构化风险 |
| 3 | 重试成功的 ③ 是否留痕 | **留**（「重试 N 次；末次原因：…」）——③ 语义是「未完成/风险」，成功但靠重试撑住仍是交付风险 | AC-5「③ 记重试次数」不区分成败；静默重试违反 AC-6 精神 |
| 4 | T3 中途重试不耗尽 bug 的归属 | **记为 T3 遗留、T5 修复**（非新缺陷）：`attempt` 逐轮重置使中途可重试错误无限循环；T3 测试只覆盖 send 阶段耗尽，中途耗尽无测试 | 修复属 T5「③ 必写最终重试次数」的数据源正确性前提（无限重试时次数无意义）；零退避测试接缝由此引入 |
| 5 | `AgentLoop.retry_backoff` 接缝形态 | 私有字段 + `&'static [Duration]`，缺省 `RETRY_BACKOFF`；生产路径零变化 | 避免测试吃 3×7s 真实睡眠；不改 §6.5 单一真源 |

### 1.4.3 下一步

**T6（四面 e2e `e2e.sh --mock-hang` + 文档收口）**：依赖已解除——契约 ③ 渲染与 journal 落盘就绪。

### 1.5 本次交付：T6（四面 e2e + 文档回写 + T2 遗留缺口补接）

**改动面**：9 文件（`064d8ef` +361/−6 → merge `8384dfd`）——`runtime/{config,run}.rs`、`scripts/e2e.sh`、`tests/e2e/{case-tc-ac12-mock-hang.sh,mock-provider.py,README.md}`、文档 3。

| # | 交付物 | 内容 |
| --- | --- | --- |
| ① | **T2 遗留缺口补接**：`config.timeoutTotalSecs` | §6.2 裁决 (a)「300s + config 覆盖 + 0 关」业主已裁「已生效」，但 Config 从未定义该键——③ 文案「请调大 timeoutTotalSecs」指向不存在的配置。补接：`None`=300s / `Some(n>0)`=`T_total=n` / `Some(0)`=**三项全零**（关闭看门狗，回退无看门狗行为——风险表原话）；两处 transport 构造点接 `with_budget`；`config set timeoutTotalSecs <n>` 经 schema 键登记自动可用 |
| ② | `e2e.sh --mock-hang`（TC-AC12-1） | 新子命令：本地可跑、零凭证、不依赖托管 CI（R1）。四面一致断言：`-p`（json 缺省）/ `--mode json` 显式 / `--mode rpc`（结构化帧收口）/ **TUI（`--tui-mode regular` + PTY）**——四面均**预算内终态**（无「无终态驻留」）；TUI 面断言 `⟳ 第 1/3 次重试` 提示（AC-6 禁静默）+ 终态契约 ①/③ 含 banner 摘要 |
| ③ | `mock-provider.py` | 异常网关注入器（banner/empty/hang 三场景；e2e 用 banner）；**对端侧独立观察**（ADR-029 §8 教训应用）：每 accept 一行 CONN ⇒ e2e 断言请求计数 == 4 面 × 4（1 原始 + 3 重试）——客户端自述不作数 |
| ④ | 文档回写 | ADR-029 §10 实现落点表；`core-usage.md` §2.2.1 网络异常失败交付（看门狗/重试/③ 必写口径）；`cli-surface.md` §8 `timeoutTotalSecs` 配置键；`tests/e2e/README.md` 用例登记 |

### 1.5.1 测试与门禁

新增 2 项单测（预算推导三分支 / `config set` 通路 set→重载→复验→落盘 0=关）+ e2e 四面用例（~45s）。全量 **1025 passed / 0 failed**；unit / coverage / ci-check 三门禁 PASS；`e2e.sh --mock-hang` 四面 ✓（复跑验证）；fmt 独立自检 ✓（`config.rs` rustfmt 1.9.0 既有债经 stash 验证与本任务无关，未夹带）；clippy 零新增。

### 1.5.2 实施期裁定（显式登记，非静默变更）

| # | 议题 | 裁定 | 依据 |
| --- | --- | --- | --- |
| 1 | `timeoutTotalSecs=0` 关闭范围 | **三项全零**（整个看门狗关闭 = 回退 T2 前行为），非仅 `T_total` | §6.3 风险表原话「配置置 0 = 关闭看门狗（回退今日行为）」；`ChatStream::with_budget` 文档已写明三项全零等价不挂 |
| 2 | TC-AC12-1 mock 场景选型 | **banner**（异常网关代表：InvalidPayload → 重试 ×3 → 耗尽 → 契约/journal 全链，~8s/面）；hang 场景（首字节 30s × 4 ≈ 2min/面）由单元测试 TC-AC1-1 覆盖耗时预算 | e2e 预算约束（四面全跑 ≤1min）；重试/终态/契约路径两场景完全同源 |
| 3 | TUI 面的 e2e 驱动方式 | **PTY（`script -q`）+ `--tui-mode regular`**：注入 `\r` 提交目标，采集帧流断言重试提示与终态 | 实测可行（⟳ ×3 + 契约全在帧流）；AC-12 要求「四面各跑 mock 场景」，Rust 集成测试不满足「进程级四面」口径 |
| 4 | `-p` 旗序 | goal 后可跟 `--mode`（`-p` 面内旗）——`-p` 吞下一 token 为 goal，旗必须在 goal **后** | `args.rs` 解析顺序；e2e 用例钉住该行为 |

### 1.5.3 下一步

**#152 全部任务（T0–T6）完成** ⇒ 独立验收已执行：**首评 C（78/100，F5 阻塞）→ F5 修复后复验**；之后剩发布门（B 轨）与 F1 裁定（见 §3/§4.4）。

## 2. 本次交付：T4（TUI 自救兜底）

**改动面**：仅 `crates/cli/src/tui_session.rs`（+165 / −8）。**零 provider 改动**（T2/T3 尚未开始）。

| 项 | 原缺陷（file:line） | 本次修复 |
| --- | --- | --- |
| **A1** | `awaiting_contract` 只在出队路径（原 `:3308`）设，斜杠（`:3015`）与纯文本（`:3121`）**漏设** ⇒ 该轮结束后「4.5) 契约拉取」永不进入、`running` 永不清空 ⇒ **永久「思考中」** | 新增 `begin_run()` 单一入口，**三条路径统一**登记 `running` + `awaiting_contract`；结构上不可再漏 |
| **A2** | `run_round_with_backfill` 直接调 `round()`，**无 `catch_unwind`** ⇒ panic 后线程静默死亡、`Finished` 永不到达 | `catch_unwind(AssertUnwindSafe(..))` 折成 `Err("内部错误（已兜底，未挂死）：<panic 载荷>")` ⇒ 出口 `finished_backfill` 补发 `Finished(Failed)`；新增 `panic_text()` 保留原始载荷 |
| **A3** | Esc 只置 `cancel` + `Cancelled`，**不动 `running`/`awaiting_contract`** ⇒ 线程若阻塞在 provider 读上 `is_finished()` 永不为真 ⇒ Esc 后仍永久卡死 | 新增 `cancel_running()`：置旗 + **当场释放 `running`**（detach）+ 为在途契约开 **300ms 宽限**（`CANCEL_CONTRACT_GRACE`）；4.5) 门控加 `grace_expired` |

### 2.1 实施中被既有测试抓出的**设计缺陷**（重要）

首版 A3 直接清 `awaiting_contract = false`，**既有测试 `esc_in_approval_denies_and_cancels` 立即失败**：

```text
thread 'esc_in_approval_denies_and_cancels' panicked at tui_session.rs:4640:9:
取消契约应入流
```

根因：该测试按 `任务 → Enter → Esc(审批态拒绝) → Esc` 连按——第二个 Esc 落在 `running` 仍为 `Some`
的窗口内，首版 A3 把**已在途的取消契约吞掉**，违反 **AC-13（既有行为不回归）**。

**结论**：A3 必须是「**脱离运行态 + 保持契约拉取继续跑 + 宽限期内不判死**」，而不是「脱离 + 清等待」。
已按此修正（`cancel_running` 不再碰 `awaiting_contract`；宽限 300ms 后仍无契约才收尾）。

> 教训：**Issue 设计文本（§6.6 A3）未覆盖「契约已在途」这一中间态**；是**既有回归测试**而非评审拯救了它。
> 已在 fastlane 与本文留痕——这是「设计面评审」与「回归面证据」互补的又一实例。

### 2.2 测试

| 测试 | 覆盖 | 性质 |
| --- | --- | --- |
| `begin_run_sets_running_and_awaiting_contract` | A1：单一入口**同时**登记两态 | 新增·纯逻辑 |
| `cancel_running_detaches_and_opens_contract_grace` | A3：置旗 + 脱离 + 开宽限 + 幂等 | 新增·纯逻辑 |
| `run_round_with_backfill_converts_panic_to_failed_backfill` | A2：panic ⇒ `Err` + 恰补一次 `Finished(Failed)` + 保留载荷 | 新增·纯逻辑 |
| `run_round_with_backfill_wraps_and_backfills` | 既有：不 panic 路径不回归 | 既有·通过 |
| `esc_in_approval_denies_and_cancels` | 既有：审批态 Esc 后**契约仍须入流**（抓出首版 A3 缺陷） | 既有·通过 |
| `ask_bridge_deny_path` 等 226 项 | 全量回归 | 既有·通过 |

**门禁结果**（`classify-change.sh --files crates/cli/src/tui_session.rs` ⇒ `track=light contract_check=0 gates=unit,coverage,ci-check`）：

| 门禁 | 结果 |
| --- | --- |
| `unit` | **[PASS]** `passed=1 failed=0 not_implemented=0`（`soxbot-cli` 全量 229 项 + workspace 其余） |
| `coverage` | **[PASS]** 行覆盖 **95.04%**（下限 95%）✓；扫描面断言 ✓（91 个 .rs ⊆ git 跟踪 93） |
| `ci-check` | **[PASS]** `passed=1 failed=0`（ALLOW-LIST 仅 informational） |

## 3. 未决与后续

- **T0 = #153 已完成并关闭**（S1 胜出；ADR-029 `accepted` + `spikes/` 覆盖率豁免，2026-10-10 业主批准）。
- **T1–T3、T5 已完成**（§1.1–§1.3、§1.4）；**T6 已完成**（§1.5）⇒ **#152 实现面全部收口**，待业主验收与发布门。
- `T4` 已消除「panic 卡死」与「Esc 卡死」两个放大器，但**主症状（事件流中断后永久「思考中」）仍需 T2 的超时**才能根治。
- Issue §13 #5（**F2**：advisor 通道同源超时缺陷是否另立 Issue）仍待业主裁决。
- 工作树另有 4 个**与本 Issue 无关**的 `cargo fmt` 差异（`crates/cli/src/args.rs`、`crates/cli/src/main.rs`、
  `crates/shell-tui/src/backend.rs`、`crates/shell-tui/src/render.rs`），**本次未提交**（不得夹带）。

## 4. 验收记录（S6 · test-acceptor 独立验收）

- 评审模型：`test-acceptor`（独立验收官）｜对象：#152 全部交付（T0–T6）@ main `587220f`
- **结论：终评 B（88 / 100）—— 通过，允许进入 PR 阶段**（首评 C 78：F5 阻塞 + F1 待裁 → 两项均裁定/修复并验收官独立复验后终评 B；0 blocker / 0 未闭环 major / 4 minor）
- 完整报告：[`issue-152-acceptance.md`](issue-152-acceptance.md)

### 4.1 门禁复跑（验收官独立执行，非引用实现方报告）

| 门禁 | 结果 | 关键证据 |
| --- | --- | --- |
| `cargo test --workspace --lib` | **[PASS]** | 1025 passed / 0 failed（与基线一致） |
| `gate.sh unit` / `ci-check` | **[PASS]** | `passed=1 failed=0` ×2 |
| `gate.sh coverage` | **[PASS]** | 行覆盖 **95.08%**（本次复跑数字；下限 95%） |
| `e2e.sh --mock-hang` | **[PASS]** | 四面 ✓ + 对端 CONN == 16 精确断言；stdout/journal 人工复核（契约 ①/③ 含 banner 摘要、TUI `⟳ 第 1/2/3 次重试`） |
| rustfmt（交付面 12 文件） | **[PASS]** | 9 文件 rc=0；`config.rs` 4 处 diff 经**双版本对照**证实为既有债（pre-T6 `3d03bb2` 同 4 处，仅行号平移） |
| clippy（干净树 HEAD vs pre-#152 基线） | **[PASS]** | 警告集合逐条一致（11 处既有债），**零新增零删除** |
| `check-ac-tc-mapping.sh` | **[PASS]** | 仓级映射 13 AC 全有用例 |
| `negative-tests.sh`（首评 T6 漏跑补跑） | 首评 **[FAIL]** | `passed=192 failed=1`——TC-G-1 审计表漂移 +2，源头=T6（见 F5） |
| **F5 修复后验收官独立复验**（干净树 `f372a92`） | **[PASS]** | `passed=193 failed=0`；TC-G-1 [PASS]——审计表与脚本逐项同源（N=1346/F2=827/§4①[1336 1346 0]） |
| `locale-robust`（同为漏跑，补跑） | **[PASS]** | `passed=5 failed=0 violations=0`（漏跑未造成实际缺陷） |
| **F1 裁定落地后验收官独立复验**（`9de4ce0`） | **[PASS]** | `cargo test -p soxbot-core --lib f1_multiround...` PASS + 全量 core 461/0；机械锚点（round 2 重试请求携带 round 1 工具结果 `call-f1`）真实 |

### 4.2 反投机检查（全绿）

11 交付文件零 `#[ignore]`/跳测/注释断言；e2e 断言硬度核验（CONN `-eq 16` 精确、rpc 非文本字节>0、空输出必红）；`tc_t5_*` 交叉负断言；既有断言 diff 逐 hunk 人工核验（**纯 rustfmt 拆行，无削弱**）；attempt 修复回归测试走**流中途**路径（原 bug 路径）；覆盖率 95.08% 为本次复跑。

### 4.3 评分台账（终评）

| 项 | 扣分 | 说明 |
| --- | --- | --- |
| 基线 | 100 | — |
| F1（major，**已裁定 (a) 落地，闭环**） | **−5**（原 −10，裁定+测试+Issue 修订+验收官独立复验 ⇒ 回 5） | 原：§6.5 边界表第 3 行 vs T5 裁定 #1 规格冲突未闭环 + 多轮中断零测试；闭环：业主 2026-10-11 裁定 (a)——Issue §6.5 边界表第 3 行修订（round 1 完整收尾 + round 2 中断 ⇒ 按 round 2 载荷门控）+ 补测试 `f1_multiround_tool_then_zero_payload_midstream_retry`（机械锚点 = round 2 重试请求携带 round 1 工具结果）；留 −5 确保规格冲突原已发生可追溯 |
| F5（major，**已修复+验收官独立复验绿，闭环**） | **−5**（原 −10，主 Agent 修复+登记教训+验收官独立复验 193/0 ⇒ 回 5） | 原：T6 漏跑机械触发的 `negative`+`locale-robust` 门禁 + 审计表漂移 +2 红在 HEAD；闭环：主 Agent `228b26e` 同步审计表五处 + 漂移史第 11 条 + 台账 §4.4 + fastlane 教训（classify --files 必须覆盖改动全集含 scripts/）；验收官干净树 `f372a92` 独立复跑 negative 193/0；留 −5 确保漏跑事实可追溯作防回归教训 |
| F2（minor） | −1 | TUI e2e 面 `sleep 2` 固定时序（实测 4/4 稳定） |
| F3（minor） | −1 | banner 摘要「脱敏」仅实现限长（≤300B）无内容过滤 |
| F4（minor） | 0 | 观察项：e2e 仅 banner 场景（裁定 #2 已登记）；`-p`/`json` 同路径为 Issue 刻意锁定 |
| **合计** | **88** | **B**（80–89）——通过，允许进入 PR 阶段 |

**扣分裁定理由**（依 testing-gates.md §5/§7）：F5 命中 §5「门禁未执行而直接标记完成」（−10 事件扣分）、F1 属规格↔实现冲突未闭环（−10）。但两者性质为**疏漏/规格歧义**（非 §5 伪造/隐藏失败 −30 类），且均**主动登记教训**+**修正闭环成功**+**验收官独立复验绿**（§7「修正只允许加强」+「修正后重跑受影响全部门禁」已满足）。故按「事件扣分留半追溯 + 修复闭环回半」裁定。无伪造类扣分（−30 项零命中）；台账自述各项与实测一致。

### 4.5 F1 裁定落地记录（业主裁定 (a)，主 Agent 落地）

- **裁定**：业主 2026-10-11 裁定 (a)——修 Issue §6.5 边界表第 3 行向实现对齐 + 补多轮中断测试。
- **落地**（主 Agent `b2bd64a` → merge `9de4ce0`）：
  1. Issue §6.5 边界表第 3 行修订（行 243）：「round 1 完整收尾（含工具已执行）+ round 2 中断 ⇒ **按 round 2 载荷门控**：零载荷可重试/已收载荷不可重试」，含裁定出处与理由（round 1 工具结果已是既成事实，round 2 重放请求本就携带它；round 2 零载荷 ⇒ 重试与首次成功交付等价）。
  2. 补测试 `f1_multiround_tool_then_zero_payload_midstream_retry`（`crates/core/src/agent/run.rs:2584`）：round 1 工具完整收尾 → round 2 零载荷中途断流 → 重试成功 ⇒ `Succeeded`；断言 `retry_count==1`、Retrying attempt 从 1 起计（T5 裁定 #1）、**机械锚点 = round 2 重试请求携带 round 1 工具结果**（`tool_call_id=="call-f1"` wire 证据）；门控误扩（把已执行工具当副作用）⇒ 红。
  3. 台账 §1.4/§4 补记 + fastlane 记账。
- **验收官独立复验**：`cargo test -p soxbot-core --lib f1_multiround...` ⇒ PASS；全量 core lib 461/0；机械锚点经测试代码核验为真实 wire 证据（非字符串拼装）。F1 纯测试新增，不影响审计表面 ⇒ negative 无需重跑（`f372a92` 复验基线有效）。

### 4.6 验收后待办（终评后）

1. ~~F5 修复~~ ✅（主 Agent `228b26e` + 验收官独立复验 193/0）。
2. ~~F1 裁定~~ ✅（业主裁定 (a) + 主 Agent 落地 `b2bd64a` + 验收官独立复验 461/0）。
3. F2/F3/F4 minor 记录在案，不阻塞。
4. 发布门（B 轨）另行执行 `release-gate.sh` 五步 + Release Note。
5. Issue §13 #5（F2 advisor 通道另立 Issue）仍待业主裁决。

---
（下为主 Agent 在 F5/F1 落地时入库的 §4.4/§4.5 原始记录，与上文验收官终评记录互补；两处一致，不冲突。）

### 4.4 F5 修复记录（主 Agent，验收官上报后处置）

| 项 | 内容 |
| --- | --- |
| **缺陷确认** | T6（`064d8ef`）记账门禁集合 `unit,coverage,ci-check` 与 classify 机械判定不符：`classify-change.sh --files scripts/e2e.sh` ⇒ `gates=locale-robust,ci-check,negative`——`negative`/`locale-robust` 漏跑（违反「受影响门禁由脚本机械选择」）。验收官补跑：locale-robust PASS（无实际缺陷）；negative **FAIL**——TC-G-1 审计表漂移 +2（F2 族：`e2e.sh` 新增判定行未按「同一提交内同步本表」纪律回写） |
| **修复** | `docs/agents/gate-judgment-audit.md` 五处回写：§现测规模 1393→1395 / N 1344→1346；§3 F2 825→827；§4① 旧面 1334→1336 / 定稿面 1344→1346（差=0 不变）；§4② 1393→1395 / 1344→1346；§4③ 1344→1346。漂移史补记第 11 条（含漏跑成因与暴露路径）；另修验收官编辑引入的 §1.5.2 表格行换行破坏 |
| **复验** | 修复提交后干净树复跑 `negative-tests.sh`（workflow §2.3 次序：改→提交→复跑）⇒ 验收官终评 |

### 4.5 F1 裁定落地（业主裁定 (a)，2026-10-11）

| 项 | 内容 |
| --- | --- |
| **裁定** | 业主选 **(a)**：修 Issue §6.5 边界表第 3 行向实现对齐（round 1 完整收尾、round 2 中断 ⇒ **按 round 2 载荷门控**：零有效载荷可重试 / 已收载荷不可重试），理由：round 1 工具结果为既成事实，round 2 重放请求本就携带它；round 2 零载荷 ⇒ 重试与「首次成功交付」等价 |
| **Issue 修订** | #152 正文 §6.5 边界表第 3 行已改（含裁定出处与理由；**非静默变更**——本节留痕） |
| **测试补齐** | `f1_multiround_tool_then_zero_payload_midstream_retry`（`crates/core/src/agent/run.rs`）：round 1 工具完整收尾 → round 2 零载荷中途断流 → 重试成功 ⇒ `Succeeded`；断言 `retry_count==1`、Retrying attempt 从 1 起计（T5 裁定 #1 语义）、**机械锚点 = round 2 重试请求携带 round 1 工具结果**（裁定理由的 wire 证据）；若门控误扩（把已执行工具当副作用）⇒ 红 |
| **门禁** | core 461 passed（+1）；unit/coverage PASS；clippy 零新增（5 处既有）；fmt 本文件干净（全仓 fmt 债为既有不动） |
