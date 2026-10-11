# Issue #152 验收测试报告（S6）

- 评审模型：`test-acceptor`（独立验收官；非本 Issue 任何交付的实现者）
- 评审对象：Issue #152 全部交付（T0–T6）@ main `587220f`（T1 `dd0c642` / T2 `88a52b2` / T3 `b421c35` / T5 `d03ad51` / T6 `064d8ef`）
- 结论：**有条件通过——C（78 / 100）：0 blocker / 2 major / 4 minor；门禁面存在 1 处未修复红灯（F5），修复+复验后可复评至 B（约 88）**
- 产出文件：本文件（`docs/tasks/issue-152-acceptance.md`）
- 验收范围：15 条 AC 全验；T0–T6 全部交付；门禁为**本次独立复跑**数据（非引用旧报告）

---

## 1. 门禁执行结果（全部本次独立复跑）

| 门禁 | 命令 | 结果 | 证据（关键输出） |
|------|------|------|------|
| 单元基线 | `cargo test --workspace --lib` | **[PASS]** | `total passed=1025 failed=0`（与台账基线 1025/0 一致） |
| 单元门禁 | `bash scripts/gate.sh unit` | **[PASS]** | `GATE SUMMARY passed=1 failed=0 not_implemented=0` |
| 覆盖率门禁 | `bash scripts/gate.sh coverage` | **[PASS]** | `coverage: 行覆盖 95.08%（下限 95%）✓`；扫描面 `计入 93 个 .rs ⊆ git 跟踪 95`（**本次复跑数字**，非引用） |
| CI 禁令 | `bash scripts/gate.sh ci-check` | **[PASS]** | `passed=1 failed=0`（ALLOW-LIST 仅 informational） |
| e2e 四面 | `bash scripts/e2e.sh --mock-hang` | **[PASS]** | 四面 ✓（`-p` rc=1+契约①/③含 banner 摘要 / json 同 / rpc rc=1+非空结构化帧 261B / TUI `⟳ 第 1/3 次重试`+终态契约）；**对端观察 ✓ 请求计数 4 面 × 4 = 16** |
| rustfmt | `rustfmt --edition 2024 --check <11 个交付文件>` | **[PASS]** | 交付面 9 文件 rc=0 干净；`runtime/src/config.rs` 4 处 diff 经**双版本对照**验证为既有债（pre-T6 `3d03bb2` 同样 4 处 hunk，仅行号平移 8 行）——非本次引入，不计 |
| clippy | 干净树 HEAD `587220f` vs pre-#152 基线 `6ccf0ed` 全量对照 | **[PASS]** | 两版本警告集合**逐条一致（11 处均为既有债，零新增零删除）**（`git worktree` 干净树复跑，不受工作树 4 个 fmt 债文件干扰） |
| AC↔TC 映射 | `bash scripts/check-ac-tc-mapping.sh` | **[PASS]** | `13 个 AC 全部有用例且编号一致 ✓`（仓级映射面） |
| 全量 TC 回放（negative）（**T6 漏跑，验收官补跑**） | `bash scripts/negative-tests.sh`（干净树 `587220f`） | **[FAIL]** | `NEGATIVE TESTS SUMMARY passed=192 failed=1 skipped=0`——**TC-G-1 审计表漂移：表 N=1344/合计=1393/F2=825 vs 实测 N=1346/合计=1395/F2=827（+2 全在 F2 族）**；漂移源头确证为 T6（见 F5）；桩内其余 `[FAIL]` 行为负例预期转红证据 |

e2e 产物人工复核（非只看绿行）：`-p`/`json` 面 stdout 为完整交付契约（① `Run 失败：流载荷无效…：<!DOCTYPE html>…e2e-gateway-banner-page…` + ③ 失败原因 + ③ `重试 3 次；末次原因：…`，**无**「③ 未完成/风险：（无）」空成功形态）；TUI 帧流含 `⟳ 第 1/2/3 次重试`、`运行失败：流载荷无效…` 终态行；rpc 面 261B 非文本结构化帧。

## 2. AC 验证（15 条全验）

| AC | 结果 | 证据（测试 + 断言要点） |
|----|------|------|
| AC-1 首字节超时 | ✅ | `tc_ac1_1_first_byte_timeout`（client.rs:2705）：`Mock::start_silent` + 实测耗时 `took ∈ [300,450]ms` + phase==FirstByte；TUI 面由 e2e 面四佐证（终态行 + 离开思考中） |
| AC-2 流中途停住 | ✅ | `tc_ac2_1_idle_timeout_after_frames`（client.rs:2732）：3 帧后静默 ⇒ `Timeout(Idle)`；**已收正文保留** `assert_eq!(text, "甲乙丙")`；负例控制 `Done ⇒ panic("静默流不得产 Done")` |
| AC-3 banner 非 SSE | ✅ | `tc_ac3_1_banner_is_invalid_payload`（`!saw_done`——**不得**产 Done/谎报成功）+ TC-AC3-2 head_excerpt ≤300B 含 `<!DOCTYPE`；e2e 四面 ③ 含 banner 摘要（人工复核 stdout） |
| AC-4 空响应 | ✅ | `tc_ac4_1_empty_body_is_empty_response`（变体区分于 InvalidPayload；Display 文案天然不同） |
| AC-5 重试成功 | ✅ | `tc_ac5_1_retry_twice_then_succeed`（run.rs:2226）：恰 2 个 `Retrying` attempt=[1,2]、served==3；契约层 `tc_t5_retry_count_in_contract_even_on_success`（**成功也记**「重试 2 次」+ 末次原因） |
| AC-6 重试禁静默 | ✅ | `tc_ac6_1_retrying_carries_reason`（reason 非空 fail-closed）+ e2e TUI 面 `⟳ 第 1/3 次重试` 帧断言（grep 硬断言） |
| AC-7 已执行工具不重试 | ✅* | 单轮门控证据：`tc_t3_midstream_error_no_retry`（真实 IO 错误 + 已收载荷 ⇒ served==1、零 Retrying、risk_note 断言）；**多轮字面场景见 F1（规格冲突待裁）** |
| AC-7b 仅收载荷不重试 | ✅ | `tc_ac7b_1_payload_received_no_retry`（served==1 断言内嵌于 transport：第二次请求即 panic）+ `risk_notes` 含「已收部分载荷，不重试」断言（run.rs:2455） |
| AC-8 Esc 真取消 | ✅ | T4 `cancel_running_detaches_and_opens_contract_grace`（置旗+detach+300ms 宽限+幂等）+ 既有回归 `esc_in_approval_denies_and_cancels`（首版 A3 缺陷由此抓出） |
| AC-9 panic 兜底 | ✅ | `run_round_with_backfill_converts_panic_to_failed_backfill`（panic ⇒ `Err` 含原始载荷 + **恰一次** `Finished(Failed)`） |
| AC-10 banner 不当成功 | ✅ | `tc_ac10_1_banner_journal_has_invalid_payload_excerpt`（真 TCP + 真 `run_once` + journal 落盘读回：最后一条 system 含 `[运行结论]`+`载荷无效`+摘要；**负断言** `!raw.contains("③ 未完成/风险：（无）")`） |
| AC-11a 总预算超时 | ✅ | `tc_ac11a_1_total_budget_timeout` + `t5_total_budget_note_reaches_contract`（含「超预算」+「已用 300s」+ **负断言** `!text.contains("仅推理")` + `retry_count==0`） |
| AC-11b 仅推理无正文 | ✅ | `t5_reasoning_only_length_fails_with_reasoning_note`（真 SSE 流 reasoning+`finish_reason:"length"` ⇒「仅推理、无正文」+ **负断言** `!text.contains("超预算")`） |
| AC-12 四面一致 | ✅ | `bash scripts/e2e.sh --mock-hang` 本次复跑四面全过 + 对端 CONN==16 硬断言（见 §1） |
| AC-13 既有不回归 | ✅ | 1025/0 全绿 + 既有 provider 断言 diff 对照（§5 第 4 条：`6ccf0ed..587220f` 改动仅 rustfmt 拆行，表达式/期望值/文案逐字节不变）+ `sse_errors_and_eof_done` 仍绿 |

## 3. 品质维度评估（D1–D12）

| 维度 | 结论 | 问题 | 建议 |
|------|------|------|------|
| D1 功能设计 | 达标 | F1：§6.5 边界表「round 2 不可重试」与实现/T5 裁定 #1 冲突未闭环 | 业主/主 Agent 显式裁定（见 Findings F1） |
| D2 代码规范 | 达标 | 无（交付面 fmt 干净、clippy 零新增、`RETRY_BACKOFF` 单一真源、注释锚定 #152 章节） | — |
| D3 UI 审美 | 达标 | 重试提示沿用既有文本块样式（`⟳` 前缀），未引入新组件（§5 Out of scope ⑤ 遵守） | — |
| D4 UX 易用性 | 达标 | 重试可感知（提示行含原因+建议）、可取消（Esc/退避中取消以真因收口）、可配置（`timeoutTotalSecs`）；成功也记重试（诚实交付） | — |
| D5 生产运维 | 达标 | `config set timeoutTotalSecs <n>` 通路有测试；置 0 回滚（三项全零=关看门狗）；文档三处回写 | — |
| D6 可观测性 | 达标 | journal `run.retrying` 落盘可回放；failure Display 可操作文案；`Retrying` 不上 wire 属业主裁决 (a)（非缺陷） | — |
| D7 可靠性 | 达标 | 看门狗三阶段全部**自计时**（spike 副产品①落实）；panic 兜底/Esc detach/宽限期；mock EINTR 容错 | F1 多轮边界补裁定+测试 |
| D8 性能与资源 | 达标 | e2e 四面总时长 ~45s 预算内；TC-AC1-1 耗时断言通过；无无界循环（attempt 提升修复有回归测试） | — |
| D9 安全 | 达标 | `head_excerpt` ≤300B UTF-8 边界安全；URL 透出不含凭据；banner 摘要**限长**（未见主动内容脱敏，见 F3） | 摘要可加控制字符过滤 |
| D10 兼容与迁移 | 达标 | AC-13 逐项验证；wire 面零变更；config 向后兼容（None=缺省预算）；默认启用看门狗属 Issue 裁决 (a) 已生效 | — |
| D11 文档与交付 | 达标 | ADR-029 §10 实现落点表、core-usage §2.2.1、cli-surface §8、tests/e2e/README 四处与实现核对一致 | — |
| D12 测试真实性 | **优秀** | 全部证据为本次独立复跑；对端侧独立观察（CONN==16 精确断言，多/少皆红）；负例控制普遍（`Done⇒panic`、`!contains` 反断言、既有断言 fmt-only 验证） | — |

## 4. Findings

| # | 严重级别 | 位置 | 问题 | 影响 | 建议 |
|---|----------|------|------|------|------|
| F1 | major（**非阻塞，须发布门前显式裁定**） | `crates/core/src/agent/run.rs:313/315`（`round_text`/`acc` 轮级作用域）+ `:372-390`（`got_payload` 轮级门控）+ `:184-196`（attempt run 级、非重试轮重置） | **规格↔实现冲突未闭环**：Issue §6.5 边界表第 3 行明文「round 1 已执行工具、round 2 中断 ⇒ round 2 **不可重试**（重放会携带 round 1 工具结果，可能重复规划）」；实现按 T5 裁定 #1「新工具轮 = 新逻辑请求 ⇒ 重新计 3 次」允许 round 2（零 round-2 载荷时）重试。两项裁定互相矛盾且均未引用对方；AC-7 字面场景（「已执行工具，随后断流 ⇒ 请求计数==1」）单轮物理不可达（工具执行需流收尾），只能按多轮语义读——该读法下实现会给 round 2 重试 ⇒ 字面 AC-7 不被满足；且**多轮中断场景零测试覆盖**（现有测试均为单轮门控） | 安全面实测分析：round 2 重试仅在 round 2 **零载荷**时发生（无 round-2 副作用产生），重发与「首次成功交付」等价，重复副作用风险≈0；但规格冲突本身构成验收债 | 业主三选一：(a) 修 Issue §6.5 边界表第 3 行向实现对齐（补多轮测试锚定）；(b) 改实现按边界表门控（run 级「已执行工具」标志）；(c) 维持实现 + 台账显式裁定登记。**推荐 (a)**：实现语义更安全合理（重试等价于首次成功交付），但须补一条多轮中断测试（round 1 执行工具 → round 2 零载荷断流 ⇒ served 断言 + ③ 注记断言）后闭环 |
| F2 | minor | `tests/e2e/case-tc-ac12-mock-hang.sh:75`（TUI 面） | TUI 面以固定 `sleep 2` 等待启动后注入回车——启动慢于 2s 时首轮丢失（本次复跑 4/4 稳定通过） | 低（实测稳定）；CI 弱化风险 | 可改为就绪探针（如轮询首帧出现） |
| F3 | minor | `crates/core/src/provider/error.rs`（`truncate_utf8_head`） | §6.4 要求 banner 摘要「脱敏、限长」——实现只做**限长**（≤300B）+ UTF-8 安全，无内容脱敏（控制字符/凭据模式过滤） | 低（banner 为网关页，非凭载体；URL 不含凭据） | 若后续出现含凭据 banner 再补过滤；记录即可 |
| F4 | minor | `tests/e2e/case-tc-ac12-mock-hang.sh` | e2e 仅覆盖 banner 场景（hang/empty 由单测覆盖，台账裁定 #2 已登记）；`-p` 与 `--mode json` 为同一路径（Issue §8 刻意的同路径锁定，非缺陷） | 无 | 记录即可 |
| **F5** | **major（阻塞 PR，须修复后复验）** | ①`scripts/classify-change.sh --files scripts/e2e.sh` ⇒ `gates=locale-robust,ci-check,negative`，但 T6（`064d8ef`）记账门禁为 `unit,coverage,ci-check`——**机械选择的门禁集合被违反，`negative` 与 `locale-robust` 被漏跑**（workflow「受影响门禁由脚本机械选择，不得自行判断」）；最后一次 negative 全量跑为 release-0.4.0 批（193/0，2026-10-08，T6 之前），此后零记录；②验收官补跑 negative（干净树 `587220f`）⇒ **红**：TC-G-1 审计表漂移（表 N=1344/合计=1393/F2=825 vs 实测 1346/1395/827，+2 全在 F2 族）；③漂移源头确证：审计表最后同步于 `5acd29a`，`git log 6ccf0ed..587220f -- 'scripts/*.sh'` 唯一动 scripts 的提交即 T6 `064d8ef`——T6 的 `e2e.sh --mock-hang` 新增 F2 族判定行未按「同一提交内同步本表」纪律回写 `docs/agents/gate-judgment-audit.md`（该文件属 `docs/agents/**`，验收官禁改） | 干净树 HEAD 存在红门禁（未修复缺陷）；派生值漂移正是 §9.2 机器拦截设计要抓的形态——拦截器工作了，但 T6 的漏跑让它红在 main 上未被及时发现 | **修复（主 Agent）**：同步 `gate-judgment-audit.md`（N/合计/F2 及对应 §4 行）+ 台账补记 T6 门禁集合违规 + fastlane 登记；修后验收官重跑 `negative-tests.sh` 复验至绿 |

**扣分台账**（基线 100）：F1 −10（规格冲突未闭环 + 多轮边界零测试）；F5 −10（**按扣分表**：实现阶段绕过流程——机械选择的门禁集合被违反、门禁未执行而标记完成，负例门禁红在 HEAD）；F2 −1（e2e 时序脆弱性）；F3 −1（脱敏仅限长）⇒ **78 / 100 → C**。
**另**：无伪造类扣分（−30 项零命中，见 §5）；台账自述与实测无不符项。

### 待业主确认（2 条）

| # | 事项 | 选项 | 影响 | 默认推荐 |
|---|------|------|------|----------|
| 1 | F1 多轮重试边界（§6.5 边界表第 3 行 vs T5 裁定 #1） | (a) 修 Issue 正文向实现对齐 + 补多轮测试 (b) 改实现按边界表门控 (c) 维持实现 + 台账裁定登记 | 重复工具副作用风险面（实测分析≈0）vs 规格一致性 | **(a)** |
| 2 | F5 审计表同步（`docs/agents/gate-judgment-audit.md`）修复时机 | (a) 主 Agent 立即同步 + 复跑 negative 至绿后再进 PR（**推荐**） (b) 与 F1 一并在发布门前处理 | PR 进入门槛（C→复评 B 的条件） | **(a)** |

### 已核对项

- [x] AC 可测性（15/15 有可复现证据；AC-7 字面物理矛盾已在 F1 记录）
- [x] 边界与异常（退避耗尽/退避中取消/已收 Usage/EINTR mock/宽限期）
- [x] 数据兼容与迁移（config 三分支 + `config set` 通路测试 + AC-13）
- [x] 性能与容量（耗时断言 + e2e 预算内）
- [x] 安全（摘要限长/UTF-8/无凭据透出）
- [x] 可观测性与运维（journal `run.retrying` + Display 可操作文案 + 文档三处）
- [x] 测试计划覆盖 AC（TC↔AC 映射 + 仓级映射门禁绿）
- [x] 任务拆分依赖正确（T0 关键路径先决，T4 并行）

## 5. 反投机检查

1. **无跳测/禁测/空断言**：11 个交付文件逐一扫描 `#[ignore]`/`#[skip]`/`xfail`/注释断言/空断言 ⇒ **全部 0**。
2. **T6 e2e 断言硬度**：`-p` 面 = rc==1 **且** `① 结论：`+`载荷无效`+`e2e-gateway-banner-page` 三正断言 + `! '③ 未完成/风险：（无）'` 负断言（空输出必红）；rpc 面 = rc==1 + 非空 + **非文本字节 >0**（纯文本冒充结构化帧必红）；TUI 面 = `⟳ 第 1`/`⟳ 第 3`/`③`/banner 四断言；对端 CONN **`-eq 16` 精确相等**（重试多于/少于 4 皆红，客户端自述不作数——ADR-029 §8 教训真实落实）。**可绕过性：未发现**。
3. **T5 契约测试真断言**：`tc_t5_*` 5 项全部含正断言，其中 AC-11a/11b 两项含**交叉负断言**（`!contains("仅推理")` ↔ `!contains("超预算")`）——两文案互斥被机器锚定；循环层 4 项走真 `AgentLoop::run`（真 SSE 文本/真 transport），非字符串拼装。
4. **既有断言未削弱**：`git diff 6ccf0ed..587220f` 中 provider/client.rs 既有测试断言改动**逐 hunk 人工核验**——全部为 rustfmt 拆行（表达式、期望值、失败文案逐字节不变），无语义变化（AC-13 断言强度不降）。
5. **attempt 提升修复防回归真实性**：`t5_banner_retry_exhausted_contract_carries_excerpt` 走**流中途**失败路径（transport 返回 `Ok(stream)`，banner 在迭代中判错——正是原 bug 的路径，send 阶段测试覆盖不到）；断言 `served==4` + `retry_count==3` + 末次原因含「载荷无效」+ 契约含摘要——若 attempt 逐轮重置回归，`served` 将无界增长 ⇒ 必红。
6. **覆盖率为本次真实复跑**：`gate.sh coverage` 由验收官独立执行 ⇒ **95.08%**（台账各期 95.01–95.04%，本次更高——新增测试面真实）。
7. **TC↔AC 映射完整**：仓级 `check-ac-tc-mapping.sh` 绿；#152 专属 TC（18 条）经测试名与断言内容逐条定位（`tc_ac1_1_*`/`tc_ac2_1_*`/`tc_ac3_1_*`/`tc_ac4_1_*`/`tc_ac5_1_*`/`tc_ac6_1_*`/`tc_ac7b_1_*`/`tc_ac10_1_*`/`tc_ac11a_1_*` + t5_* 循环层 + tui_session T4 三项 + e2e TC-AC12-1）。
8. **negative-tests 补跑结果（T6 漏跑，验收官补跑）**：T6 改 `scripts/e2e.sh` ⇒ 按轻轨规则该门禁机械触发，但 T6 记账门禁集合无 negative（见 F5）；验收官在干净树 `587220f` 补跑 ⇒ `passed=192 failed=1`——**唯一 FAIL = TC-G-1 审计表漂移（F5，系 T6 引入，非既有债）**；日志中桩内 `[FAIL] conformance` 行为负例预期转红证据（非门禁失败）。另补跑 `locale-robust`（同为漏跑）⇒ **PASS**（5/5、violations=0）——漏跑未造成实际 locale 缺陷。

## 6. 缺陷与修正

| 编号 | 说明 | 归属 | 处理 | 复跑结果 |
|------|------|------|------|----------|
| F1 | 多轮重试边界规格冲突未闭环 + 多轮场景零测试 | 产品代码/规格（**非本次验收可改**） | 上报主 Agent（`contact_supervisor`，2026-10-11 已发）待业主裁定；裁定 (a) 后补多轮中断测试 | —（待裁定后补测试复跑） |
| **F5** | T6 漏跑机械触发的 `negative`（与 `locale-robust`）门禁 + 审计表漂移 +2 红在干净树 HEAD | **产品交付面（docs/agents/gate-judgment-audit.md 同步 + 台账补记）——验收官禁改 `docs/agents/**`，须主 Agent 修复** | 已上报主 Agent（同 F1 一并）；修复 = 同步审计表（N 1344→1346、合计 1393→1395、F2 825→827 及 §4 对应行）+ 台账/fastlane 补记 T6 门禁集合违规 | **待修后重跑 `negative-tests.sh` 复验至绿** |
| F2/F3/F4 | minor 观察项 | 测试基建/记录 | 记录不改（修正只允许加强，此三项不构成断言缺口） | — |

## 7. 结论与评级

- **评级：C（78 / 100）—— 不得进入 PR 阶段（评级 < B）；修复 F5 并复验后可复评**
- **C 的构成**：干净树 HEAD 存在**未修复的红门禁**（F5：negative/TC-G-1——T6 漏跑机械触发的门禁集合 + 审计表派生值漂移未同一提交同步）；外加 F1（多轮重试边界规格冲突未闭环 + 零测试，major）。二者均为可快速修复/裁定的非功能性缺陷，**功能面 15/15 AC 本次独立复跑全过**。
- **复评路径（预估 B ≈ 88）**：① 主 Agent 同步 `docs/agents/gate-judgment-audit.md`（+台账补记）⇒ 验收官重跑 `negative-tests.sh` 至绿（扣分 −10 留台账记录，不随修复消除）；② F1 业主裁定（推荐 (a)：修 Issue §6.5 边界表第 3 行 + 补一条多轮中断测试）；③ 两者闭环后复评。**发布门前必须双双闭环。**
- 理由展开：15/15 AC 在可行解读下全部有本次独立复跑证据；其余门禁 8 项全绿（含对端侧独立观察）；测试真实性优秀（负例控制普遍、精确计数断言、既有断言强度不降、零跳测）；D1–D12 除 F1/F5 外全达标。
- 与台账自述对账：全量 1025/0 ✅、coverage 95.01→本次 95.08 ✅、e2e 四面 ✅、fmt 交付面干净 ✅、clippy 零新增（双版本对照证实）✅——自述各项均与实测一致；**但 T6 记账的门禁集合本身漏项（F5）**。
- 遗留（不属本次扣分）：工作树 4 个 fmt 债文件（`args.rs`/`main.rs`/`backend.rs`/`render.rs`，既有债，台账已登记独立收口）；Issue §13 #5（F2 advisor 通道另立 Issue）仍待业主裁决。

> 复现口径：本报告全部命令见 §1；环境 `cargo 1.96.0` / `rustfmt 1.9.0` / macOS；e2e 用例需先 `cargo build -p soxbot-cli` 保证 HEAD 一致（验收官已执行）。
