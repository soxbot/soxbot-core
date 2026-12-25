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

## 4. 已核不属同类（不补锁）

- `args.rs::t8_mcp_push_error_arms_matrix`：显式 `e.message(Lang::Zh)`，不经全局语言。
- `cli_entry.rs::t169_entry_faces_zh_wording_is_frozen`：子进程（`SOXBOT_HOME`），
  进程内全局态互不影响。
- `tui_document.rs` 的 `set_lang` 测试：经 `lock_colors(..)` 已持锁（守卫认可的第三种形态）。

## 5. 边界（未闭合）

- 现有守卫 `tui_style::lang_writers_hold_lock` 只检查**写** `set_lang` 的测试是否持锁；
  它**不检查读**（断言 i18n 文案）的测试。本轮靠人工脚本筛出 11 条，**无机械守卫**。
  要补需扩展该守卫到「断言 zh-only 字面量 ⇒ 必须持锁」，属独立改动。
- 测试名与行号在后续改动中会漂移；本文档记录的是本次实测值。
