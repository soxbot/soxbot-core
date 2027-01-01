# ADR-223：退出交接的提示可能永不上屏（`break` 早于渲染）

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：`crates/cli/src/tui_session.rs`（S2 退出强制交接）· **测试机 round 1 的 FAIL**

## 1. 现场（测试机 round 1，head=`0e1190f3`）

```
[FAIL] unit（判据已满足但执行失败）
failures:
---- tui_session::tests::s2_exit_gate_blocks_quit_until_handoff_written stdout ----
panicked at crates/cli/src/tui_session.rs:28146:9:
退出应被拦截并提示生成中；frames=7
test result: FAILED. 722 passed; 1 failed
```

**当日本机复现不了**（单跑 5 次、全量 cli lib 5 次全绿）⇒ 当时判成「并发 flaky」。
**本轮回头看代码，发现是真缺陷**：

## 2. 根因

TUI 主循环里，退出交接有两条路径在「`sb.push(提示)`」之后**立刻 `break 'outer`**：

```rust
// ① handoff 回来且是退出交接（8327 行）
sb.push(&…);                       // 提示进了 StreamBuffer
if is_exit { break 'outer; }        // ← 直接跳出去，本轮渲染被跳过

// ② ExitDecision::Abandon（7396 行）
sb.push(&TaskExitHandoffNone…);
break 'outer;                      // ← 同上
```

而**渲染在循环尾部**（`paint_document` / `backend.draw`，13313+ 与 13732 行）——
`break 'outer` 直接绕过它 ⇒ **提示从未被画到屏上**。

**为什么平时看不出来**：`ExitDecision::Start` 那条路是 `continue 'outer`（下一轮会渲染），
所以「正在为锚定的 task … 生成交接摘要」这条提示**通常**能看到 —— 只有当
**handoff 在下一轮之前就完成**（mock provider 回得极快 / 机器负载高），
`handoff_rx.try_recv()` 先命中、走 ① 那条 `break 'outer` ⇒ 提示被跳过。
这正是 `frames=7`（帧数少、提示没出现）的成因。

## 3. 决策

新增 `pending_exit: bool`：

- 那两处 `break 'outer` 改为 **`pending_exit = true; frame_dirty = true;`**（不 `break`）；
- **循环尾部渲染完之后**再 `if pending_exit { break 'outer; }`。

⇒ 提示必然随本轮上屏，之后才退出。

## 4. 验证（实测）

| 项 | 结果 |
| --- | --- |
| 编译 | `cargo check -p soxbot-cli --tests` **0 error** |
| `s2_exit_gate` 两条 | **2 passed** |
| `soxbot-cli --lib` 全量 | **723 passed / 0 failed**（修前修后都是；本机复现不出该竞态） |

**诚实边界**：**本机没能复现「修前必红」**（5 次全量 + 5 次单跑都绿；测试机那轮是
高负载下发生）。所以这条修法的证据是**代码路径分析**（`sb.push` 后 `break 'outer`
确实绕过渲染）+ 测试通过，**不是**「修前红 → 修后绿」的对照实验。

## 5. 边界（如实）

- 只改「提示能不能上屏」这一条；没动退出交接的业务语义（摘要仍写盘、仍放行）。
- `ExitDecision::Break`（无锚定 task 直接退出）仍 `break 'outer` —— 那条**没有提示要上屏**，
  保持原样。
- 「测试机那轮到底是不是这个 bug」：不能 100% 断言（`frames=7` 只是与这条路径一致；
  也可能是同测的其它并发因素）。但这条路径**确实是缺陷**，与判据无关。

## 6. 同类第三处（同轮补齐，ADR-225）

上轮只修了 `break 'outer` 的**两处**（`is_exit` 那处与 `ExitDecision::Abandon`）。
本轮用机械扫描找同类（`sb.push` 之后 6 行内有 `break 'outer`）⇒ **又发现一处**：

| 位置 | 场景 |
| --- | --- |
| `tui_session.rs:8450`（`Key::Esc`） | 退出交接失败态下按 Esc 放弃 ⇒ `sb.push(TaskExitHandoffNone)` 后**立刻 `break 'outer`** |

⇒ 那行「已放弃退出交接」提示同样**永不上屏**。改法与上轮一致
（`pending_exit = true; frame_dirty = true;`）。

**新的机械扫描结果：0 处剩余**（`sb.push` + 6 行内 `break 'outer` 只有这三处，
已全部改为 `pending_exit`）。

## 7. 测试机验证（round 4，head=`c46ea772`）

ADR-223 落盘时标的诚实边界是「**本机没能复现修前必红**」⇒ 缺「修后绿」的在机证据。
**本轮补上了**：

```
TEST-MACHINE SUMMARY round=4 head=c46ea772 gate_all=0 negative=0 verdict=PASS
NEGATIVE TESTS SUMMARY  passed=103 failed=0 skipped=0
```

- `gate.sh all` **11/11 PASS**（0 个 `[FAIL]` 行）
- 那条曾经红的测试 **BEFORE/AFTER 各 ok 一次**：
  `test tui_session::tests::s2_exit_gate_blocks_quit_until_handoff_written ... ok`（×2）
- 本机加固：该测试连跑 **30 次 30 通过**

⇒ 「修后绿」有了**在测试机（高负载、并发全量）**的证据；「修前必红」仍只有
代码路径分析（无法回退到旧代码在测试机上复跑）。
