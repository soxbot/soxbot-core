# Release 0.12.4 — 独立评审（第二轮，只读）

- 评审对象：`git log --oneline 1e491ee..HEAD`（`0ea3405` / `ea3d9f6` / `d91530b` / `88a3823` / `6d4e607`）
  - 代码/文档提交：`d91530b`（运行中 `/new` 立即生效 + `session_epoch` 守卫，ADR-092）、
    `88a3823`（11 条中文 i18n 断言测试补 `test_lock_globals`，ADR-093）、
    `0ea3405`（上轮 F1–F7 整改 + 评审报告落盘）、`6d4e607`（Release Note §3 记 round 3–5）
  - 复核对象：第一轮 finding F1–F7 的整改是否真实落地（`docs/tasks/release-0.12.4-review.md`、Release Note §4b）
- 评审方式：只读取证（`git show` / `git diff` / `grep` / `sed` / 自写 Python 静态扫描 / `node scripts/gen-brand-banner.mjs --check`）；
  **未跑** `cargo test` / `gate.sh` / `release-gate.sh`（按指令）
- 评审日期：2026-12-25

## 结论

**需修改**（无代码级阻塞；需修改的是**本轮文档中的事实性陈述**——3 条中等级 finding 全部是
「文档说做了 / 说成立，实测不是」这一类）。

具体：上轮 F1 的整改自称「三处统一改为 2 → 13」，但 `ADR-087:93` 仍是 `3→13`（没改到）；
ADR-093 的「同类判据」按它自己写下的判据复算，仍有 17 条同类未持锁测试留在文件里；
ADR-092 声称「旧 run 的**一切**迟到输出作废」，而 `do_new_session!` 并不排空 `ev_rx`/`outcome_rx`
也不清 `compact_running`/`spawn_running`，已在队列里的迟到输出仍会落进新会话。

这三条都不改二进制行为（ADR-093 那条影响的是**覆盖率插桩跑**的假红概率，属门禁稳定性），
但都在「ADR / Release Note 是发布批次真相」的承诺面内，发布前应改文档措辞。

## 评级

**B / 100 分（84 分）**

- 代码侧（`d91530b` 的宏与代次守卫、`88a3823` 的 11 处补锁）取证全部通过，无缺陷级问题；
  断言零删除、无新增 `#[ignore]`、两条新测试的断言面比声称的更实。
- 扣分集中在**文档陈述与代码事实的落差**：ADR-087 漏改一处（F1 未闭合）、
  ADR-093 判据不可复算、ADR-092 机制表述过强、Release Note §6 两条诚实边界仍写「未修」而代码已修。
- 扣分台账：

| 事由 | 扣分 |
| --- | --- |
| R2-F1 F1 整改自称三处，实测只改两处（`ADR-087:93` 仍 `3→13`） | −5 |
| R2-F2 ADR-093 判据不可复算：同类未持锁测试仍有 17 条 | −4 |
| R2-F3 ADR-092「一切迟到输出作废」过强：`ev_rx`/`outcome_rx` 未排空 | −4 |
| R2-F4 ADR-092 三处数字/条数不准（调用点数、检查点数、passed 数） | −2 |
| R2-F5–R2-F7 低/极低（Release Note §6/§7 陈旧、严重度计数、`tui_signal` 测试未 cfg 门） | −1 |

## Findings

| id | 严重度 | 描述 | 证据（文件:行号） | 建议 |
| --- | --- | --- | --- | --- |
| R2-F1 | 中（文档 / 上轮 F1 未闭合） | Release Note §4b 写 F1「**三处**（ADR-091、ADR-087、本 Note §6）统一改为 **2 → 13**」，但 `0ea3405` 只改了 ADR-091 与 Release Note §6；**ADR-087 未改**，仍写「`EXTRA_MODULES` 的数组长度 3→13」 | `docs/design/decisions/adr-087-extra-modules-bidirectional-guard.md:93`（仍 `3→13`）；`git show --stat 0ea3405` 的文件清单里**没有** adr-087；正确值见 `git show ee0ed5a:crates/core/src/lib.rs` 第 52 行 = `pub const EXTRA_MODULES: [&str; 2]` | 改 `adr-087:93` 为 `2→13`（或注明「原写 3→13 有误，见 ADR-091」），并把 §4b 的「三处」核成「已改三处」 |
| R2-F2 | 中（文档 / 门禁稳定性） | ADR-093 §3 声称「同批把**另外 10 条**同类测试一并补锁（判据：测试体断言了『zh 与 ja 不同』的 i18n 文案字面量，且自身未持锁）」。按**它自己写下的判据**在 `crates/cli/src/tui_session.rs` 复算，仍有 **17 条**未持锁的同类测试（下表列出前 10）。因此「11 条」不是该判据的全量结果，而是人工挑选的子集；`coverage` 步的假红概率只被削掉一部分 | 未持锁且断言 zh-only i18n 字面量：`role_slash_switch_and_fail_closed`（`:20644` `已切换角色：architect` / `TuiRoleSet` `messages.rs:6235`）、`runs_and_cancel_echo_state`（`:21715` `运行中 0 · 排队 0` / `TuiRunsLine` `:5995`）、`t8_slash_safe_arms_marathon`（`:17743`）、`t_p3_queue_preview_lines`（`:23676` / `TuiQueueRow` `:5929`）、`tui4_ctrl_o_expands_live_tool_block`（`:24409` / `TuiToolOutState` `:5977`）、`ev_bg_task_failed_shows_red_event_line`（`:25382` / `TuiEvBgFailed` `:2681`）、`ev_bg_task_orphaned_shows_red_event_line`（`:25441` / `TuiEvBgOrphaned` `:2688`）、`ev_subagent_failed_shows_red_event_line`（`:25469` / `TuiEvSubagentFailed` `:2749`）、`p4c_skill_invocation_injects_goal_into_runner`（`:21077` / `TuiSkillOne` `:6284`）、`p4c_skill_goal_is_one_user_message_in_order`（`:23465` / `TuiSkillGoalHdr` `:5858`）、`d_wired_arms_dispatch_sweep`（`:20999` / `TuiSessThisWs` `:5868`）、`replay_to_stream_renders_history_into_stream`（`:27419` / `TuiRestoredHdr` `:5878`）、`resolve_session_target_branches`（`:27376` / `TuiContNoneHere` `:5891`）等 | 二选一：① 把 ADR-093 的判据措辞改成「人工抽样 11 条，非全量」，并列出**已知未补锁的清单**（诚实边界）；② 真的按判据全量补锁（或给 `lang_writers_hold_lock` 加「读者」面守卫，ADR-093 §5 已承认缺这条） |
| R2-F3 | 中（机制 / 文档一致性） | ADR-092 与提交信息称「旧 run 的**迟到输出作废**」「旧 run 的一切迟到输出作废」。实际机制只拦**代次自增之后**的 send：`do_new_session!` 既不排空 `ev_rx`，也不排空 `outcome_rx`，也不清 `compact_running` / `spawn_running` / `council_running` / `login_oauth_rx`。后果有两处：① 帧内 `ev_rx` 排空（`tui_session.rs:7473`）在 `/new` 处理（`:9549` / `:11304`）**之前**执行 ⇒ 代次自增前已入队的事件会在下一帧排空，落进刚清空的新会话文档；② 旧 run 已送进 `outcome_rx` 的契约因宏把 `awaiting_contract=false` 而无人拉取，**留在通道里**，被下一轮的 `while let Ok(Some(contract)) = outcome_rx.try_recv()`（`:12730`）当成本轮契约回显 | 宏体 `tui_session.rs:9410-9489`（对 `ev_rx` / `outcome_rx` / `compact_running` / `spawn_running` 的 grep 计数 = **0**）；排空点 `:7473`（帧首 ev 排空，早于 `:9549` 的 `/new` 臂）、`:12730`（契约拉取）；其它结果通道轮询 `:7920`（spawn_done）、`:8115`+`:8131`（compact）、`:7031` / `:12328`（handoff） | 最低成本：在宏里补 `while ev_rx.try_recv().is_ok() {}` 与 `while outcome_rx.try_recv().is_ok() {}`（并清 `compact_running` / `spawn_running`），或把 ADR-092 的措辞降级为「代次自增之后的输出作废；已在通道里的在途输出仍可能落入新会话（已知边界）」 |
| R2-F4 | 低（文档数字） | ADR-092 三处数字与代码/实测不符：①「`spawn_user_message_run` 签名 +1 参数……**4 个调用点（2 生产 + 2 单测）**」——实际 `d91530b` 里是 **5** 个调用点（2 生产 `:11843`/`:11889` + 3 单测 `:14165`/`:14201`/`:14258`，第 3 个就是本笔新增的代次守卫测试）；②「并在**三处**检查」下面只列了 **2** 条（`on_event` 转发前 / `emit_effective_model` 之前）；③「`cargo test -p soxbot-cli --lib` → **666 passed** / 0 failed / 1 ignored」——`d91530b` 该库测试总数是 **667**（round 4 现场日志 `test result: FAILED. 666 passed; 1 failed; 1 ignored` ⇒ 总数 667），全绿应为 667 passed | ADR-092 `:47-50`（「三处检查」+ 两条 bullet）、`:58`（「4 个调用点」）、`:79`（「666 passed」）；`crates/cli/src/tui_session.rs:375`/`:12456`/`:12792`/`:12867`（4 处 `ep_at_spawn` 捕获，这条与 ADR 一致）；`target/neg-failures/20261225-171906-47691/tc-ac3-2-before.log:4204`（`666 passed; 1 failed`） | 改 `:47` 的「三处」为「两处（共 4 个效应：事件转发 / 生效模型回显 / 会话 id 回写 / 契约投递）」；`:58` 改「5 个调用点（2 生产 + 3 单测）」；`:79` 改「667 passed」 |
| R2-F5 | 低（文档陈旧 / 自相矛盾） | Release Note 的**状态行**与**§6 诚实边界第 6、7 条**仍描述整改前的状态：状态行写「进行中（发布门待跑）」（§3 已记 round 5 通过）；§6-6 写「`tui_signal` **无** `#[cfg(unix)]` 门……非 Unix 目标会直接编译失败」，§6-7 写 `install()` 的 `swap` 早于 `spawn`「**未在本批修**」——而 `0ea3405` 已经加了 `#[cfg(unix)]` + `#[cfg(not(unix))]` 桩、也改成了「先尝试再置位」，与 §4b 的 F4/F5 整改行**直接冲突**；§7 勾选项写「发布门 `failed=0`（**round 2**……）」，实际通过轮次是 round 5（`88a3823`） | `docs/tasks/release-0.12.4.md:3`（状态行）、`:267-271`（§6 第 6、7 条）、`:275`（§7 引 round 2）；代码已改：`crates/cli/src/tui_signal.rs:92`（`#[cfg(unix)] pub fn install`）、`:115`（`#[cfg(not(unix))] pub fn install() -> bool { false }`）、`:101-112`（先 `install_with` 后 `INSTALLED.store(true)`） | 状态行改为「发布门 round 5 通过（`88a3823`），MANUAL 待完成」；§6 第 6、7 条删掉或改写为「已修（见 §4b F4/F5）」；§7 首项改引 round 5 |
| R2-F6 | 低（文档算术） | Release Note §4 的 finding 严重度汇总写「0 blocker / **2 中 / 3 低 / 1 极低**，共 7 条」，但按第一轮报告的表格，F3/F4/F5/F6 四条都是「低」⇒ 应为 **2 中 / 4 低 / 1 极低** | `docs/tasks/release-0.12.4.md:214`；第一轮报告 `docs/tasks/release-0.12.4-review.md` 的 findings 表（F3 低、F4 低、F5 低、F6 低（边界）、F7 极低） | 改「3 低」为「4 低」 |
| R2-F7 | 极低（代码 / 测试门） | `tui_signal.rs` 的生产侧补了 `#[cfg(unix)]` 门与 `#[cfg(not(unix))]` 桩，但 `#[cfg(test)] mod tests` 没有跟着加门：其中 `install_is_idempotent` 断言 `install()` 首次返回 `true`，而非 Unix 桩恒返回 `false` ⇒ 非 Unix 目标上这条测试必红（编译通过、测试失败） | `crates/cli/src/tui_signal.rs:192`（`#[cfg(test)] mod tests`，无 `#[cfg(unix)]`）、`:224-227`（`install_is_idempotent` 断言 `assert!(install(), ...)`）、`:115-117`（桩返回 `false`） | 给 `install_is_idempotent`（或整个 `mod tests`）加 `#[cfg(unix)]`；或按 ADR-089 §5.6「只发布 macOS / Linux」在注释里显式留痕「非 Unix 测试面不保证」 |

## 逐项核查结果（必查项 1–6）

### 1. ADR-092 / ADR-093 的陈述 vs 代码事实

**ADR-092（`d91530b`）**：

| 陈述 | 实测 | 结论 |
| --- | --- | --- |
| 抽出共用宏 `do_new_session!`，**两个入口同一实现**，与既有 `do_reload!` 同址（`Key::Enter` 分支的宏定义区） | 宏定义 `tui_session.rs:9409-9490`（体 `:9410-9489`），紧邻 `macro_rules! do_reload!`（`:9380`）；使用点两处：`:9549`（`if running.is_some()` 块内 `SA::New`）、`:11304`（非运行态 `SA::New`）；旧的非运行态内联实现已被删（diff 里 −43 行） | ✅ 一致 |
| 运行期斜杠分支此前**缺 `SA::New` 臂** ⇒ 落 `_ => handled = false` ⇒ 被当对话文本 `run_queue.push_back` | `0ea3405:crates/cli/src/tui_session.rs` 的 `SA::New` 只在 `:11184`（非运行态）出现 1 次；`_ => handled = false` 在 `:9951`（当前行号），随后落 `run_queue.push_back`（`:9968`） | ✅ 一致（缺陷形态成立） |
| `session_epoch: Arc<AtomicU64>` 定义在 `run_tui` 内，每次 `/new` 自增 | `:7000`（`Arc::new(AtomicU64::new(0))`）、`:9426`（`fetch_add(1, SeqCst)`） | ✅ 一致 |
| **4 处** run 线程 spawn 捕获 `ep_at_spawn`（`spawn_user_message_run` + 3 处内联） | `:375`（`spawn_user_message_run`）、`:12456`、`:12792`、`:12867` —— 恰好 4 处，每处都有 `ep_at_spawn` 捕获 | ✅ 一致（数字对得上） |
| 守卫位置：`on_event` 转发前 + `emit_effective_model` 之前（代次变了 ⇒ `return`，不回显生效模型、不写 `session_cell`、不投递契约） | 4 处都在 `on_event` 闭包内做 `== ep_at_spawn` 判断，且 runner 返回后做 `!= ep_at_spawn ⇒ return`（早于 `emit_effective_model` / `cell_t.lock()` 回写 / `outcome_t.send`） | ✅ 一致；但「三处检查」的**计数**与下文 2 条 bullet 不符（R2-F4） |
| 立即生效：`cancel_running` + `Cancelled` → `AckReturn` 回 idle，不排 ack 窗口 | 宏内 `:9413-9418`：`cancel_running(&mut running, &mut contract_grace)` → `m.handle(Cancelled)` → `m.handle(AckReturn)` → `pending_ack = None`；`cancel_running` 定义 `:5674-5688`（置旗标 + 当场 `*running = None` + 开宽限） | ✅ 一致 |
| 丢弃 `run_queue` 并**如实回显一行** `TuiAbortHint` | 宏内 `:9422-9424`（`dropped += run_queue.len(); run_queue.clear()`）、`:9445-9454`（`dropped > 0` 才 `paint(ToolErr, TuiAbortHint)`）；`TuiAbortHint` 键存在（`crates/core/src/i18n/messages.rs:5956`，三语） | ✅ 一致 |
| 清活块/瞬时行/工具态 10 项（`live_thinking`…`first_event_at`） | 宏内 `:9435-9444` 十项齐全（`live_thinking`/`live_tool`/`thinking_open`/`producing_open`/`thinking_started_at`/`current_tool`/`events`/`retry_ev_count`/`intent_failed`/`first_event_at`），与 ADR 列举逐项对得上 | ✅ 一致 |
| 清屏 + `on_resize` + 建新会话 | 宏内 `:9428-9433`（`committed_lines=0`、全屏重建 `doc`/`viewport`、`sb = StreamBuffer::new()`）、`:9472`（`backend.on_resize()`）、`:9456-9468`（`create_session_in` + 写 `session_cell`）、`:9473-9476`（`TuiNewSessOk` 回显） | ✅ 一致 |
| 新测试 `slash_new_during_run_takes_effect_immediately`（runner 慢 300ms，4 条断言） | `:21336-21408`：`Duration::from_millis(300)`；断言 `exit == Quit`、`goals == ["跑一轮"]`、`frames_contain("新会话")`、`on_resize_called()` —— 4 条与 ADR 逐条对应 | ✅ 一致 |
| 新测试 `session_epoch_guard_discards_stale_run_output`（三个守卫各一条） | `:14230-14282`：断言 `ev_rx.try_recv().is_err()`、`cell == Some("new-sess")`、`outcome_rx.try_recv().is_err()` —— 3 条齐全；实现手法是 runner 内 `fetch_add(1)` 模拟 `/new` | ✅ 一致 |
| `queued_input_auto_dequeues_in_order` 的期望去掉 `/new` | diff 里 `.chain(text_keys("/new"))` 与 `["你好","第二","/new","/nosuch"]` 两处被改；新期望 `["你好","第二","/nosuch"]`，注释引 ADR-092 | ✅ 一致（属**改动**断言，非删除；已由上面两条新测试补位） |
| `cargo test -p soxbot-cli --lib` → 666 passed / 0 failed / 1 ignored | 该提交的库测试总数 = 667（round 4 现场 `666 passed; 1 failed; 1 ignored`）；round 5 全绿日志 `667 passed` | ❌ 数字错（R2-F4 ③） |
| 「4 个调用点（2 生产 + 2 单测）」 | 5 个（2 生产 + 3 单测） | ❌ 数字错（R2-F4 ①） |

**ADR-093（`88a3823`）**：

| 陈述 | 实测 | 结论 |
| --- | --- | --- |
| round 4 唯一失败在 `4 NEGATIVE`：`TC-AC3-2 M2 复用未生效`；根因在 `coverage` 步 `tui5_outcome_notice_lines` 挂 | 现场 `target/neg-failures/20261225-171906-47691/tc-ac3-2-before.log:4197` `panicked at crates/cli/src/tui_session.rs:24179:9` + `:4204` `666 passed; 1 failed`；`forensics-summary.txt` 记 `FAILED_CASES= TC-AC3-2 M2 复用未生效…`，`HEAD=d91530b…` | ✅ 一致 |
| 失败断言 = `TuiAbortHint` 的中文文案，键在 `messages.rs:5956`，三语不同 | `d91530b:crates/cli/src/tui_session.rs:24179` = `assert!(cancelled.frames_contain("已中止：响应不完整"), "中止提示行")`；`messages.rs:5956` `TuiAbortHint = { zh: "已中止：响应不完整（Ctrl+C/Esc 取消）", en: "Aborted…", ja: "中止: 応答が不完全…" }` | ✅ 一致（行号精确到 `:9` 列也对） |
| 该测试**未持** `test_lock_globals()`，基线 `ee0ed5a` 同样未持 | `ee0ed5a:crates/cli/src/tui_session.rs:23393` 函数体首行即 `use soxbot_core::agent::RunOutcome;`（无锁）；现 `:24176` 已有 `let _g = crate::tui_style::test_lock_globals();` | ✅ 一致（既有缺陷判断成立） |
| 同批补锁**另外 10 条** + 主条 = 11 条，判据是「断言 zh 与 ja 不同的 i18n 字面量且未持锁」 | `git show 88a3823` 新增 `test_lock_globals` **11 处**，对应 11 个测试函数（`spawn_delegate_run_delivers_outcome_via_done_channel`、`unknown_slash_command_echoes_hint`、`theme_switch_view_reject_and_hot_install`、`model_switch_validates_against_models_json`、`t_d_resume_or_list`、`t_d_config_set_and_settings`、`tui5_outcome_notice_lines`、`tui4_ctrl_t_hides_live_thinking_block`、`p2_session_picker_items_scope_and_labels`、`p2_picker_flow_resume_and_model`、`p2_picker_works_in_fullscreen_too`）；逐条核过：**每条都断言中文 i18n 文案**（如 `已切换角色` / `已生效` / `中止提示行` / `会话（本工作区）` 等），与「每条都是断言中文 i18n 文案的测试」相符 | ✅ 数量与性质都对得上；但**判据不全量**（R2-F2） |
| 「未改判据、未放宽任何断言、未动门禁阈值」 | diff 只有 23 行新增（11 行 `let _g = …` + 12 行注释），无删除、无改动任何 `assert` 字面量；阈值/脚本零改动 | ✅ 一致 |
| §4「已核不属同类」三条：`args.rs::t8_mcp_push_error_arms_matrix`（显式 `Lang::Zh`）、`cli_entry.rs::t169_…`（子进程）、`tui_document.rs` 的 `set_lang` 测试（经 `lock_colors`） | `crates/cli/src/args.rs:3340-3346` 确实用 `e.message(Lang::Zh)` 不经全局；`crates/cli/tests/cli_entry.rs:570` 走子进程 + `SOXBOT_HOME`；`crates/cli/src/tui_document.rs:1473-1474` `doc6_row_cache_hits_and_invalidations` 首行 `let _g = lock_colors(true);` | ✅ 一致（三条排除理由都成立） |
| §5「`lang_writers_hold_lock` 只查写者、不查读者，本轮靠人工脚本筛出 11 条，无机械守卫」 | `crates/cli/src/tui_style.rs:905-1010` 守卫注释与实现均只认 `set_lang(`；其诚实边界 (a) 段自陈「读者面不覆盖」 | ✅ 一致（诚实边界表述准确——只是「11 条」这个数被它自己的判据反驳，见 R2-F2） |

### 2. 断言只增不减、不弱化

- `git diff 1e491ee..HEAD | grep '^-.*assert'` ⇒ **0 行**；被删的 `#[test]` ⇒ **0**；新增 `#[ignore]` ⇒ **0**。
- `crates/` 侧新增 `assert` 行 **7** 行（新测试 + 补锁）。
- 唯一被**改动**的断言字面量：`queued_input_auto_dequeues_in_order` 的期望 `["你好","第二","/new","/nosuch"]`
  → `["你好","第二","/nosuch"]`（`tui_session.rs:18496-18500`）。这是**缩小**期望列表——但方向是「`/new` 不再属于回落排队族」，
  且 ADR-092 明确登记、由 `slash_new_during_run_takes_effect_immediately` 接替覆盖。**判为可接受**，但记录：
  「`grep '^-.*assert'=0`」这个机械判据看不到这种「保留 `assert_eq!`、只改字面量」的弱化形态，属该判据的已知盲区。
- 两条新测试的断言强度高于旧期望：`slash_new_during_run_takes_effect_immediately` 同时钉住「`/new` 不入 goal」
  与「`on_resize` 被调用」；`session_epoch_guard_discards_stale_run_output` 三条独立断言（事件 / cell / 契约）。

### 3. ADR-092 关键机制是否真实

- **共用宏两入口**：`macro_rules! do_new_session`（`tui_session.rs:9409`），两个 `SA::New => do_new_session!()`（`:9549`、`:11304`）。✅
- **`session_epoch` 守卫接在 4 处 spawn**：`:375`（`spawn_user_message_run`）、`:12456`、`:12792`、`:12867`，
  每处都有 `let ep = Arc::clone(&session_epoch); let ep_at_spawn = ep.load(SeqCst);`。✅
- **on_event / 回写点都接了**：4 处 `on_event` 闭包内 `if ep.load(SeqCst) == ep_at_spawn { tx.send(..) }`；
  runner 返回后 `if ep.load(SeqCst) != ep_at_spawn { return; }`（早于 `emit_effective_model`、`cell_t.lock()` 回写、`outcome_t.send`）。✅
- **但机制不覆盖「已在通道里的输出」**：宏不排空 `ev_rx` / `outcome_rx`，也不清 `compact_running` / `spawn_running`；
  帧内 ev 排空（`:7473`）早于 `/new` 处理（`:9549`），契约拉取（`:12730`）会在下一轮把留在通道里的旧契约当本轮契约回显。⇒ R2-F3。

### 4. ADR-093 的补锁是否真做了 11 条、每条都是中文 i18n 断言

- `git show 88a3823 | grep -c '^+.*test_lock_globals'` ⇒ **11**。✅
- 11 个函数逐一核过：每条测试体里都有对中文 i18n 字面量的 `frames_contain` / `assert_eq!`（例如
  `unknown_slash_command_echoes_hint` 断 `"新会话"`、`t_d_resume_or_list` 断 `"本工作区"`/`"位置未知"`、
  `p2_picker_works_in_fullscreen_too` 断 `"会话（本工作区）"`/`"已取消选择"`、`tui5_outcome_notice_lines` 断 `"中止提示行"`）。✅
- 补锁后这些测试的 `let _g` 都放在函数体**首行**（在 `deps()` / `MockBackend::new` 之前），符合 `test_lock_globals()` 的
  「持锁即复位基线」语义（`tui_style.rs:70-88`）。✅
- 同类未持锁仍有 17 条 ⇒ R2-F2（不影响「11 条都真做了」这一事实，影响「11 条是否穷尽」这一暗示）。

### 5. Release Note §3 的 round 3 / 4 / 5 记录 vs 实际失败 / 整改 / 通过

| 轮次 | 记录 | 可核部分 | 结论 |
| --- | --- | --- | --- |
| round 3（`0ea3405`，`passed=3 failed=2`） | GATE-ALL `coverage` 挂 `slash_new_clears_content_area`，`panicked at tui_session.rs:21123`；NEGATIVE `passed=99 failed=0 skipped=1` rc=2（`TC-M7 ④` skip） | `0ea3405:crates/cli/src/tui_session.rs:21123` = `assert!(`（on_resize 那条，文案在 `:21125`）⇒ 行号对得上；`scripts/negative-tests.sh:1136` 的 `skipped` 分支 + `:5437-5440` `skipped>0 ⇒ exit 2` ⇒ 计数链条成立；`passed=3` 与 `release-gate.sh` 的 `ok`/`bad` 计数（PREFLIGHT 2 + CONTRACT 1 = 3）自洽 | ✅ 相符（该轮日志未留盘，按代码与计数规则复核） |
| round 4（`d91530b`，`passed=4 failed=1`） | GATE-ALL `coverage` `666 passed; 1 failed`；NEGATIVE `TC-AC3-2 M2 复用未生效`；现场 `20261225-171906-47691` 的 BEFORE `passed=8 failed=1 not_implemented=3` | 现场日志逐项对上：`tc-ac3-2-before.log:4197`（panic 位置 + 文案）、`:4204`（`666 passed; 1 failed; 1 ignored`）、`:4367`（`GATE SUMMARY passed=8 failed=1 not_implemented=3`）、`forensics-summary.txt`（`HEAD=d91530b…` + `FAILED_CASES= TC-AC3-2 M2 复用未生效…`） | ✅ 相符（本轮有实物证据） |
| round 5（`88a3823`，`passed=5 failed=0`） | GATE-ALL 11/0/0、CONTRACT 3/0/0、NEGATIVE 100/0/0 | 无该轮日志留盘（`target/gate-logs/` 现存为 HEAD 一次运行）；按指令**未复跑**；`passed=5` 与 `release-gate.sh` 计数规则自洽（PREFLIGHT 2 + GATE-ALL 1 + CONTRACT 1 + NEGATIVE 1） | ⚠️ 未能独立复验（诚实边界）；记录自身自洽 |

### 6. 任一失实 / 夸大 / 与代码不符

- ADR-092：三处数字/条数不准（R2-F4）、机制表述过强（R2-F3）。
- ADR-093：判据自称可复算，实测不是全量（R2-F2）。
- Release Note §4b：F1 自称「三处统一改为 2→13」实为两处（R2-F1）；§4 严重度计数（R2-F6）；
  §6 第 6/7 条与 §7 首项陈旧（R2-F5）。
- ADR-091（`0ea3405` 版）抽查无新增失实：`2 → 13`、`run_once_with_prompt` 30 → 31（脚本实测：基线 30 个顶层参数 → 现 31）、
  10 个 `pub const NAME` 行号（`capabilities.rs:28`、`custom_commands.rs:17`、`encoding.rs:11`、`eval.rs:19`、`exposure.rs:21`、
  `hooks.rs:15`、`mcp.rs:10`、`mcp_config.rs:16`、`tasks/mod.rs:10`、`templates.rs:17`）、`TermBackend` 两个方法
  （`tui_session.rs:245` / `:253`）、`io_transient.rs:19` —— 逐条 grep 命中。✅
- F7 整改抽查：`tui_banner.rs:4` 已改 `.inc`、`:299` 已改 `MIN_COLS_FOR_BIG`（常量 `:51` = 80）、
  `scripts/gen-brand-banner.mjs:9` 已改 `.inc`；`node scripts/gen-brand-banner.mjs --check` 实跑 → `BANNER CHECK OK`。✅

## 上轮 F1–F7 是否闭合

**未全部闭合**——F1 **未闭合**（`ADR-087:93` 仍写 `3→13`，Release Note §4b 却称「三处统一改为 2→13」）；
F2、F3、F4、F5、F7 **已闭合**（逐条核过 ADR-091 §2 三行补充表、§3「6 处」、`tui_signal.rs` 先尝试后置位 +
`#[cfg(unix)]`/`#[cfg(not(unix))]` 桩、3 处注释改写）；F6 **按约定登记为边界**（`release-0.12.4.md` §6 第 5 条）；
但 F4/F5 的**边界条目**在 §6 第 6、7 条仍写「未修」，与整改事实冲突（R2-F5）⇒ F4/F5 的代码整改闭合、文档留痕自相矛盾。

## 未能机械验证的部分（诚实边界）

1. 按评审指令**未运行** `cargo test` / `bash scripts/gate.sh all` / `bash scripts/release-gate.sh`，
   故 round 5 的 `passed=5 failed=0` 与「666/667 passed」类结论按 Release Note 与留盘日志采信，未独立复跑。
2. ADR-092 / ADR-093 的「反向验证非恒真」（删掉 `SA::New` 臂后该测 FAILED；注入 `set_lang(Lang::En)` 后同 panic 形态）
   未复现——两次验证都需要真跑测试。
3. ADR-093 的「同类未持锁仍有 17 条」是**静态文本级**扫描（按 zh 字面量匹配 i18n 键 + 函数体内是否持锁），
   与第一轮 `tui_style.rs:905-1010` 注释里记的教训一致：静态推断会高估读者数（体含中文 ≠ 断言依赖语种）。
   但本报告列出的每一条我都核到了**具体 i18n 键**（zh 与 en/ja 三语互异）与**具体断言行**，不是「含中文注释」的粗筛。
4. round 3 的失败日志未落盘（`target/gate-logs/` 只剩最近一次），该轮记录只能靠行号与计数规则交叉复核。
