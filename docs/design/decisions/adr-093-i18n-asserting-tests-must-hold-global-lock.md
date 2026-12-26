# ADR-093：断言中文 i18n 文案的测试必须持全局语言锁（11 条补锁）

- 日期：2026-12-25
- 状态：已采纳
- 关联：ADR-089（退出信号与全局旗标污染）、`tui_style::test_lock_globals`、
  发布门 0.12.4 round 4 的 NEGATIVE 失败现场
  `target/neg-failures/20261225-171906-47691`

## 1. 背景：round 4 被什么拦下

`release-gate.sh --version 0.12.4` round 4（HEAD `d91530b`）结果为
`passed=4 failed=1 not_implemented=0 manual=1`。唯一失败在 `4 NEGATIVE`：

```
TC-AC3-2 M2 复用未生效（AFTER 未复用 BEFORE 的 JSON；期望 marker 未出现）
```

根因在 `2 GATE-ALL` 的 `coverage` 步：插桩全量测试里挂了一条

```
test tui_session::tests::tui5_outcome_notice_lines ... FAILED
panicked at crates/cli/src/tui_session.rs:24179:9: 中止提示行
```

`coverage` 失败 ⇒ 未产出 JSON ⇒ AFTER 无法复用 ⇒ `TC-AC3-2` 的 M2 断言失败。
`TC-M7 ④` 也在 round 3 因同样的连锁被判 skip（`skipped>0 ⇒ rc=2`）。

## 2. 根因：读全局语言却没持锁

`tui5_outcome_notice_lines` 断言三条中文文案，其中
`cancelled.frames_contain("已中止：响应不完整")` 的文案来自
`i18n::Key::TuiAbortHint`（`crates/core/src/i18n/messages.rs:5956`，三语不同）。
该测试**没有**持 `tui_style::test_lock_globals()`。

并发运行时，同 crate 内持锁的测试会临时把全局语言切成 `Ja`/`En`
（`tui_theme.rs` 的 `t_i18n_init_wires_lang_into_global_state`、
`t_i18n_init_does_not_churn_revision`，以及 `tui_document.rs` 的 `doc6_*` 等）。
不持锁的读者在这些窗口内读到外语 ⇒ 断言失败。

**确定性复现**（本轮实测）：在 `tui5_outcome_notice_lines` 开头临时插入
`set_lang(Lang::En)` 后单跑，得到与失败现场**完全相同的 panic 形态**
（`panicked at ...: 中止提示行`，`0 passed; 1 failed`）。恢复后 5/5 通过。

**既有性**：基线 `ee0ed5a` 的同一测试同样未持锁（`git show ee0ed5a:...` 已核），
故这是既有缺陷，不是 0.12.4 批次引入。单跑 5/5、全量 cli lib 3/3、
并发语言测试 6/6 均通过，属高并发插桩下的概率性失败。

## 3. 决定

1. `tui5_outcome_notice_lines` 补 `let _g = crate::tui_style::test_lock_globals();`。
2. 同批把**另外 10 条**同类测试一并补锁（判据：测试体断言了「zh 与 ja 不同」的
   i18n 文案字面量，且自身未持锁）：
   `spawn_delegate_run_delivers_outcome_via_done_channel`、
   `unknown_slash_command_echoes_hint`、`theme_switch_view_reject_and_hot_install`、
   `model_switch_validates_against_models_json`、`t_d_resume_or_list`、
   `t_d_config_set_and_settings`、`tui4_ctrl_t_hides_live_thinking_block`、
   `p2_session_picker_items_scope_and_labels`、`p2_picker_flow_resume_and_model`、
   `p2_picker_works_in_fullscreen_too`。
3. 未改判据、未放宽任何断言、未动门禁阈值。

## 3b. 第二轮复评 R2-F2 的更正（2026-12-25）

原 §3 写「同批把**另外 10 条**同类测试一并补锁（判据：测试体断言了「zh 与 ja 不同」的
 i18n 文案字面量，且自身未持锁）」——**该判据并非全量**。第二轮独立评审按同一判据
复算，指出仍有未持锁的同类测试（举出 17 条）；本轮自查（模板片段匹配 + 逐条看断言行）
得到更宽的候选集，已**同批再补 34 条**锁（`let _g = crate::tui_style::test_lock_globals();`）。

已补锁（本轮 34 条）：`chain_done_render_arms`、
`s4_slash_cancel_subagent_routes_by_handle`、`s5_slash_bg_routes_and_reports_missing_file`、
`slash_send_wait_subagents_deterministic_arms`、`slash_guard_arms_walkthrough`、
`t8_slash_safe_arms_marathon`、`t8_store_armed_export_import_nodes`、
`esc_in_approval_denies_and_cancels`、`queue_full_rejects_17th_input`、
`role_slash_switch_and_fail_closed`、`p4c_unknown_slash_fails_loud_without_run`、
`slash_arm_honest_branches`、`quit_during_run_exits_instead_of_queueing`、
`reload_during_run_reloads_instead_of_queueing`、`runs_and_cancel_echo_state`、
`d_reload_error_arm`、`d_store_unavailable_arms`、`d_copy_via_cmd_arms`、
`t_d_logs_summary`、`tui4_ctrl_o_expands_live_tool_block`、
`tui4_failed_tool_shows_error_text`、`ev_bg_task_failed_shows_red_event_line`、
`ev_bg_task_ok_is_silent`、`ev_bg_task_orphaned_shows_red_event_line`、
`ev_subagent_failed_shows_red_event_line`、`s2_task_handoff_end_to_end_writes_summary`、
`resolve_session_target_branches`、`replay_to_stream_renders_history_into_stream`、
`p4a_tui_submit_splits_at_path_into_attachments`、
`p2_picker_model_typing_filters_and_switches`、
`tc_obs_8_tool_running_hint_says_tool_not_connecting`、`t_p3_queue_preview_lines`、
`p4c_skill_goal_is_one_user_message_in_order`、`p4c_skill_invocation_injects_goal_into_runner`。

**措辞更正**：「11 条」是当时的**人工抽样**，不是判据的全量结果；本轮补后**仍不声称穷尽**
（判据本身靠静态文本匹配，会漏会误；真正的闭合靠 §5 的机械守卫）。

**round 3 评审 N1 补记（2026-12-25）**：上述 34 条里**漏了 1 条**——
`d_wired_arms_dispatch_sweep`（`crates/cli/src/tui_session.rs`，断言 `无助手回复可复制`、
`正在压缩上下文`、`状态`头、`消息：1 条` 等 zh-only 文案）。该名出现在 round 2 点名列里，
却未进本节清单。已补锁（`let _g = crate::tui_style::test_lock_globals();`），
故 **实补 35 条**、本节原列 34 条 + 本条 = 35。

## 4. 已核不属同类（不补锁）

- `args.rs::t8_mcp_push_error_arms_matrix`：显式 `e.message(Lang::Zh)`，不经全局语言。
- `cli_entry.rs::t169_entry_faces_zh_wording_is_frozen`：子进程（`SOXBOT_HOME`），
  进程内全局态互不影响。
- `tui_document.rs` 的 `set_lang` 测试：经 `lock_colors(..)` 已持锁（守卫认可的第三种形态）。

## 5. 边界（未闭合）

- 现有守卫 `tui_style::lang_writers_hold_lock` 只检查**写** `set_lang` 的测试是否持锁；
  它**不检查读**（断言 i18n 文案）的测试。本轮（§3b）已按静态判据再补 34 条锁（连同 round 3 N1 的 1 条共 35 条），
  但**仍无机械守卫** —— 新增测试若断言中文 i18n 文案而不持锁，门禁拦不住。
  要闭合需扩展该守卫到「断言 zh-only 字面量 ⇒ 必须持锁」，属独立改动。
- 测试名与行号在后续改动中会漂移；本文档记录的是本次实测值。
