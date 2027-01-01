# ADR-226：那条 flaky 测试的断言改用 `frames_only_contain`（原判定「恒真」已撤回，见 §5）

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-223（`pending_exit` 修法）· ADR-225（确定性回归测试）· `crates/cli/src/tui_session.rs`

> ⚠️ **本文的「恒真」判定已撤回**（见 §5 更正）。原判认为「`frames_contain` 会查 `dump`
> ⇒ 断言恒真」，**实测不成立**：regular 模式下 `docs`/`dump` 都为空，`frames_contain`
> 与 `frames_only_contain` **等价**。**改动保留**（语义更准），但 §1 的机制解释作废。

## 1. 问题

`s2_exit_gate_blocks_quit_until_handoff_written`（ADR-223 的**原始 flaky**，测试机 round 1
`frames=7`）的断言用的是：

```rust
assert!(backend.frames_contain("正在为锚定的 task"), "…；frames={:?}", …);
```

而 `frames_contain` **不只查活动区帧** —— 它同时查 `docs` 与 `dump`（**退出转写**）：

```rust
self.frames.lock()…iter().any(…) || self.docs_contain(kw) || self.dumped()…any(…)
```

**`dump` 在收尾时会把 `sb` 整个冲出来** ⇒ 只要 `sb` 里 push 过那行文案，`dump` 里就有它
⇒ **断言恒真**。这正是 ADR-225 里实测过的：回退 `pending_exit` 后 `frames_contain` 仍通过。

反过来说：这条断言**根本测不到「提示是否真的上了屏」**（那才是 ADR-223 的缺陷面）。
它的红/绿只取决于 handoff 的**时序**（`frames=7` 那次），不是判据。

## 2. 决策

把断言换成 **`frames_only_contain`**（只看活动区帧）：

```rust
// ★ frames_only_contain（只看活动区帧），不是 frames_contain：
//   后者还查 docs 与 dump（退出转写），而 dump 在收尾时会把 sb 冲出来 ⇒ 断言恒真。
assert!(backend.frames_only_contain("正在为锚定的 task"), "…");
```

（同一文件里 `s2_exit_gate_passes_through_without_anchor` 的**反向**断言保持
`!frames_contain(...)` —— 那个方向「不误报」没有恒真问题。）

## 3. 验证（实测）

| 项 | 结果 |
| --- | --- |
| 强化后 | `s2_exit_gate` **2 passed** |
| **回退 `pending_exit`（is_exit 那处）后再跑** | 这条**仍通过**（本机复现不出时序竞态）· 而 ADR-225 的新测试 `s2_exit_handoff_success_prompt_is_painted` **变红**（`frames=9`） |
| `soxbot-cli --lib` 全量 | **726 passed / 0 failed** |

⇒ 对照证明：**旧断言没有鉴别力（恒真），新断言有**（同一次回退下新测试红、旧测试绿）。

## 4. 边界（如实）

- 强化后这条测试**仍可能偶发红**（时序竞态还在，只是断言换成了正确的那条）——
  **确定性覆盖**由 ADR-225 的三条新测试承担（那条 flaky 留着无害，它现在至少**不恒真**）。
- 只改了**正向**断言的 API；反向那处（`!frames_contain`）未动（它不恒真）。
- 同族审计：`frames_contain` 在 ≤3 处被用作**正向**断言时需逐个确认会不会碰 dump；
  本轮只核了这一处（`grep` 显示本文件只有这两处）。

## 5. ⚠️ 更正（同轮自查）：**机制解释错了**

ADR-226 的 §1 说「`dump` 在收尾时会把 `sb` 整个冲出来 ⇒ 断言恒真」。**实测不成立**：

- 探针（在 `s2_exit_gate_blocks_quit_until_handoff_written` 里读 `backend.dumped()`）：
  `dump_is_some=true` 但 **`docs_n=0`**（`doc` 空）⇒ `dump` 是 **`Some([])`（长度 0）**；
- 原因：`flush_sb_to_doc(&mut sb, &mut doc, 0)` **只在 `if fullscreen` 里调用**
  （`tui_session.rs:13757-13762`），而这条测试用 `.regular()`（`fullscreen=false`）
  ⇒ `doc` 始终为空 ⇒ `leave_dump` 拿到的 `lines` 是空数组。

⇒ **在 regular 模式下 `frames_contain` 与 `frames_only_contain` 等价**（`docs` 与 `dump`
都空，只有 `frames` 有内容）。所以「改 API 修恒真」这个理由**站不住**。

**那么这次改动还算不算数？**
- 改 `frames_only_contain` **仍是对的**（语义更精确：这条断言要的就是「活动区帧」），
  但它**不是**在修一个恒真缺陷 —— 只是把意图写准。
- ADR-226 里「回退 `pending_exit` 后 `frames_contain` 仍通过」这个**实测**是对的；
  但那次通过的原因**不是** dump 恒真，而是**本机复现不出那个时序竞态**
  （同轮回退时 ADR-225 的新测试 `s2_exit_handoff_success_prompt_is_painted` 红了）。

**结论**：ADR-226 的**改动保留**（更精确），但**理由要改成**「语义写准 + 与 ADR-225
的新测试同口径」；「恒真」这个判定**撤回**。
