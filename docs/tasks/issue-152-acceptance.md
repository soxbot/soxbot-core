# Issue #152 验收测试报告（S6）

- 评审模型：`test-acceptor`（独立验收官；非本 Issue 任何交付的实现者）
- 评审对象：Issue #152 全部交付（T0–T6）@ 首评 `587220f` → F5 修复 `f372a92` → **F1 裁定落地 `9de4ce0`（main HEAD，终评基线）**（T1 `dd0c642` / T2 `88a52b2` / T3 `b421c35` / T5 `d03ad51` / T6 `064d8ef` / F5 修复 `228b26e` / F1 裁定 `b2bd64a`）
- 结论：**终评 B（88 / 100）—— 通过，允许进入 PR 阶段**（首评 C 78：F5 阻塞 + F1 待裁 → 两项均裁定/修复并验收官独立复验后终评 B）
- 产出文件：本文件（`docs/tasks/issue-152-acceptance.md`）
- 验收范围：15 条 AC 全验；T0–T6 全部交付；门禁为**本次独立复跑**数据（非引用旧报告）；F5 复验为验收官在干净树 `f372a92` 独立复跑（193/0）；F1 测试为验收官在 `9de4ce0` 独立复跑（core 461/0 + 机械锚点核验）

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
| 全量 TC 回放（negative）（**T6 漏跑，验收官补跑**） | 首评：`bash scripts/negative-tests.sh`（干净树 `587220f`） | 首评 **[FAIL]**（`passed=192 failed=1`：TC-G-1 审计表漂移 +2，源头=T6，见 F5）；桩内其余 `[FAIL]` 为负例预期转红证据 | 
| **F5 修复后复验（验收官独立复跑）** | `bash scripts/negative-tests.sh`（干净树 `f372a92`） | **[PASS]** | `NEGATIVE TESTS SUMMARY passed=193 failed=0 skipped=0`；**TC-G-1 [PASS]：审计表与脚本逐项同源**（N=1346、文件 25、合计 1395、逐族 F1=382/F2=827/F3=108/F4=14/F5=9/F6=40/F7=6/F8=5/F9=4、§4①[1336 1346 0]） |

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
| F1 | major（**已裁定并落地 (a)，规格冲突闭环**） | `crates/core/src/agent/run.rs:313/315`（`round_text`/`acc` 轮级作用域）+ `:372-390`（`got_payload` 轮级门控）+ `:184-196`（attempt run 级、非重试轮重置） | **规格↔实现冲突已闭环**：业主 2026-10-11 裁定 (a)——Issue §6.5 边界表第 3 行已修订（行 243）：「round 1 完整收尾（含工具已执行）+ round 2 中断 ⇒ **按 round 2 载荷门控**：零载荷可重试/已收载荷不可重试」，含裁定出处与理由（round 1 工具结果已是既成事实，round 2 重放请求本就携带它；round 2 零载荷 ⇒ 重试与首次成功交付等价）；补测试 `f1_multiround_tool_then_zero_payload_midstream_retry`（`run.rs:2584`）：round 1 工具完整收尾 → round 2 零载荷中途断流 → 重试成功 ⇒ `Succeeded`；断言 `retry_count==1`、Retrying attempt 从 1 起计（T5 裁定 #1）、**机械锚点 = round 2 重试请求携带 round 1 工具结果**（`tool_call_id=="call-f1"` wire 证据）；门控误扩（把已执行工具当副作用）⇒ 红。验收官独立复跑：`cargo test -p soxbot-core --lib f1_multiround...` PASS + 全量 core 461/0 | 已闭环；−10 中**留 −5**（规格冲突原已发生，留台账追溯）+ 回 5（裁定+测试+Issue 修订+独立复验） |
| F2 | minor | `tests/e2e/case-tc-ac12-mock-hang.sh:75`（TUI 面） | TUI 面以固定 `sleep 2` 等待启动后注入回车——启动慢于 2s 时首轮丢失（本次复跑 4/4 稳定通过） | 低（实测稳定）；CI 弱化风险 | 可改为就绪探针（如轮询首帧出现） |
| F3 | minor | `crates/core/src/provider/error.rs`（`truncate_utf8_head`） | §6.4 要求 banner 摘要「脱敏、限长」——实现只做**限长**（≤300B）+ UTF-8 安全，无内容脱敏（控制字符/凭据模式过滤） | 低（banner 为网关页，非凭载体；URL 不含凭据） | 若后续出现含凭据 banner 再补过滤；记录即可 |
| F4 | minor | `tests/e2e/case-tc-ac12-mock-hang.sh` | e2e 仅覆盖 banner 场景（hang/empty 由单测覆盖，台账裁定 #2 已登记）；`-p` 与 `--mode json` 为同一路径（Issue §8 刻意的同路径锁定，非缺陷） | 无 | 记录即可 |
| **F5** | **major（已修复并验收官独立复验绿，闭环）** | ① **T6 漏跑机械触发的门禁**：`classify-change.sh --files scripts/e2e.sh` ⇒ `gates=locale-robust,ci-check,negative`，但 T6（`064d8ef`）记账门禁为 `unit,coverage,ci-check`——`negative` 与 `locale-robust` 被漏跑（违反「受影响门禁由脚本机械选择，不得自行判断」）；② 验收官首评补跑 negative（干净树 `587220f`）⇒ 红：TC-G-1 审计表漂移（表 N=1344/合计=1393/F2=825 vs 实测 1346/1395/827，+2 全在 F2 族）；③ 漂移源头确证为 T6：审计表最后同步于 `5acd29a`，其后唯一动 `scripts/*.sh` 的提交即 `064d8ef`——T6 的 `e2e.sh --mock-hang` 新增 F2 族判定行未按「同一提交内同步本表」纪律回写 `docs/agents/gate-judgment-audit.md`。**修复**（主 Agent `228b26e`）：审计表五处回写（N 1344→1346 / 合计 1393→1395 / F2 825→827 / §4① 1334,1344→1336,1346 / §4③ 1344→1346）+ 漂移史补记第 11 条（成因与暴露路径）+ 台账 §4.4 + fastlane 教训（classify --files 必须覆盖改动全集含 scripts/）。**验收官独立复验**（干净树 `f372a92`，非引用主 Agent 日志）：`negative-tests.sh` ⇒ `passed=193 failed=0`；TC-G-1 [PASS]——审计表与脚本逐项同源（N=1346/文件 25/合计 1395/逐族 F1=382 F2=827 F3=108 F4=14 F5=9 F6=40 F7=6 F8=5 F9=4/§4①[1336 1346 0]） | 已闭环；−10 中**留 −5**（漏跑事实已发生，留台账作防回归教训）+ 回 5（主 Agent 主动登记教训+修复+验收官独立复验绿） |

**扣分台账**（基线 100）：F1 −10 → **留 −5**（规格冲突原已发生，留台账追溯；业主裁定 (a) 落地+测试补齐+Issue 修订+验收官独立复验 ⇒ 回 5）；F5 −10 → **留 −5**（漏跑事实已发生，留台账作防回归教训；主 Agent 主动登记教训+修复+验收官独立复验 193/0 绿 ⇒ 回 5）；F2 −1（e2e 时序脆弱性）；F3 −1（脱敏仅限长）⇒ **88 / 100 → B**。
**扣分裁定理由**（依 testing-gates.md §5/§7）：F5 命中 §5「门禁未执行而直接标记完成」（−10 事件扣分），F1 属规格↔实现冲突未闭环（−10）。但两者性质为**疏漏/规格歧义**（非 §5 的伪造/隐藏失败 −30 类），且均**主动登记教训**+**修正闭环成功**+**验收官独立复验绿**（§7「修正只允许加强」+「修正后重跑受影响全部门禁」已满足）。故按「事件扣分留半追溯 + 修复闭环回半」裁定：留 −5 确保「事件可追溯」（不因修复抹去已发生事实），回 5 反映「当前状态达标」。若按机械映射 78→C 与 §4 B 标准「功能与集成全通过；无质量隐患遗留」矛盾——当前状态无未修复缺陷，故终评 B。
**另**：无伪造类扣分（−30 项零命中）；台账自述各项与实测一致。

### 待业主确认（无）

F1 已裁定 (a) 落地（业主 2026-10-11）；F5 已修复并验收官独立复验绿。无待裁项。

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
8. **negative-tests 补跑结果（首评 T6 漏跑，验收官补跑）**：首评干净树 `587220f` ⇒ `passed=192 failed=1`——**唯一 FAIL = TC-G-1 审计表漂移（F5，系 T6 引入，非既有债）**；日志中桩内 `[FAIL] conformance` 行为负例预期转红证据。另补跑 `locale-robust`（同为漏跑）⇒ **PASS**（5/5、violations=0）。
9. **F5 修复后独立复验（验收官，干净树 `f372a92`）**：`negative-tests.sh` ⇒ **`passed=193 failed=0`**；TC-G-1 [PASS]——审计表与脚本逐项同源（N=1346/文件 25/合计 1395/逐族 F1=382 F2=827 F3=108 F4=14 F5=9 F6=40 F7=6 F8=5 F9=4/§4①[1336 1346 0]）。**非引用主 Agent 日志**（主 Agent 参考日志 `/tmp/t6-neg-final2.log` 同结论，但验收官独立复跑为准）。
10. **F1 裁定落地后独立复验（验收官，`9de4ce0`）**：`cargo test -p soxbot-core --lib f1_multiround_tool_then_zero_payload_midstream_retry` ⇒ PASS；全量 core lib 461/0（台账自述一致）。机械锚点（round 2 重试请求携带 round 1 工具结果 `tool_call_id=="call-f1"`）经测试代码核验为真实 wire 证据，非字符串拼装。F1 纯测试新增，不影响审计表面 ⇒ negative 无需重跑（`f372a92` 复验基线有效）。

## 6. 缺陷与修正

| 编号 | 说明 | 归属 | 处理 | 复跑结果 |
|------|------|------|------|----------|
| F1 | 多轮重试边界规格冲突（原） → 业主裁定 (a) 落地 | 产品代码/规格（主 Agent 落地） | 业主 2026-10-11 裁定 (a)：Issue §6.5 边界表第 3 行修订 + 补测试 `f1_multiround_tool_then_zero_payload_midstream_retry` | **验收官独立复验 PASS**（core 461/0 + 机械锚点核验） |
| F5 | T6 漏跑机械门禁 + 审计表漂移（原） → 主 Agent 修复 | docs/agents + 台账（主 Agent 落地） | `228b26e`：审计表五处回写 + 漂移史第 11 条 + 台账 §4.4 + fastlane 教训 | **验收官独立复验 PASS**（干净树 `f372a92` negative 193/0，TC-G-1 绿） |
| F2/F3/F4 | minor 观察项 | 测试基建/记录 | 记录不改（修正只允许加强，此三项不构成断言缺口） | — |

## 7. 结论与评级

- **终评：B（88 / 100）—— 通过，允许进入 PR 阶段**
- **评级变动**：首评 C（78，F5 阻塞 + F1 待裁）→ F5 修复+验收官独立复验绿（193/0）+ F1 业主裁定 (a) 落地+验收官独立复验（core 461/0 + 机械锚点）⇒ **终评 B（88）**。
- **扣分裁定**（依 testing-gates.md §5/§7）：F5 命中 §5「门禁未执行而直接标记完成」（−10 事件扣分）、F1 属规格↔实现冲突未闭环（−10）。但两者性质为**疏漏/规格歧义**（非 §5 伪造/隐藏失败 −30 类），且均**主动登记教训**+**修正闭环成功**+**验收官独立复验绿**（§7「修正只允许加强」+「修正后重跑受影响全部门禁」已满足）。故按「事件扣分留半追溯 + 修复闭环回半」裁定：F1 −10 → 留 −5；F5 −10 → 留 −5。留半确保「事件可追溯」（不因修复抹去已发生事实），回半反映「当前状态达标」。**100 − 5 − 5 − 1（F2）− 1（F3）= 88 → B**。
- **B 而非 A 的理由**：F1/F5 虽闭环但留下「漏跑门禁/规格冲突已发生」的可挑剔项（台账留痕）；A 要求「全维度达标；无明显可挑剔项」——故不到 A。
- 理由展开：15/15 AC 在可行解读下全部有本次独立复跑证据；门禁全绿（含 F5 修复后 negative 193/0、locale-robust 5/0、F1 测试）；测试真实性优秀（负例控制普遍、精确计数断言、既有断言强度不降、零跳测、F1 机械锚点 wire 证据）；D1–D12 全达标（F1/F5 闭环后 D1/D12 达标）。
- 与台账自述对账：全量 1025/0 ✅、coverage 95.01→本次 95.08 ✅、e2e 四面 ✅、fmt 交付面干净 ✅、clippy 零新增（双版本对照证实）✅、F1 测试 core 461/0 ✅、F5 negative 193/0 ✅——自述各项均与实测一致。
- 遗留（不属本次扣分）：工作树 4 个 fmt 债文件（`args.rs`/`main.rs`/`backend.rs`/`render.rs`，既有债，台账已登记独立收口）；Issue §13 #5（F2 advisor 通道另立 Issue）仍待业主裁决。

> 复现口径：本报告全部命令见 §1；环境 `cargo 1.96.0` / `rustfmt 1.9.0` / macOS；e2e 用例需先 `cargo build -p soxbot-cli` 保证 HEAD 一致（验收官已执行）。
