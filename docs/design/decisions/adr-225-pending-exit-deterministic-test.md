# ADR-225：给 `pending_exit` 补一条**确定性**回归测试

- 状态：accepted（轻轨，`contract_check=1`，2027-01-01）
- 关联：ADR-223（`pending_exit` 修法）· `crates/cli/src/tui_session.rs`

## 1. 为什么还要写测试

ADR-223 修了「`sb.push(提示)` 后立刻 `break 'outer` ⇒ 提示永不上屏」的三处，但
**现有测试抓不到这个回归**：

- `s2_exit_gate_blocks_quit_until_handoff_written` 走的是**成功路径**（`ExitDecision::Start`
  → `continue 'outer` ⇒ 下一轮顺带渲染）。只有当 handoff **回得极快**（高负载 / mock 极快）时
  才偶然暴露 ⇒ 测试机 round 1 那次 `frames=7`。**它是 flaky，不是确定性判据**。
- `Abandon` / `Esc` 两条路径 **完全没有测试**（`grep` 确认）。

## 2. 新测试 `s2_exit_handoff_abandon_prompt_is_painted`

**确定性**地用「失败 → 放弃」路径：

| 步 | 干什么 |
| --- | --- |
| ① | `deps()` 的 config 指向不存在的 provider ⇒ `handoff_now` **必然失败**（实测探针：`网络请求失败（https://fake.example.com/v1/…）`） |
| ② | 键序列 = `/quit` + `Enter`（起交接）→ 交接失败进 `Failed` 态 |
| ③ | `Esc` 放弃 ⇒ 走 `Key::Esc` 那条 `pending_exit` |
| ④ | 断言 **活动区帧**里含「已放弃退出交接」 |

**两个必须踩对的点（都是实测踩出来的）**：

1. **必须用 `frames_only_contain`，不能用 `frames_contain`** —— 后者还查 `docs` 与
   `dump`（退出转写），而 `dump` 在收尾时会把 `sb` 冲出来 ⇒ **判据恒真**
   （实测：回退 `pending_exit` 后用 `frames_contain` **仍通过**）。
2. **必须用答案门** `MockBackend::with_answer_gate(keys, true, "交接摘要生成失败")` ——
   否则 Esc 会在 handoff 还 `Running` 时就交付（探针实测：`Key::Esc` 分支**没被执行**），
   测不到 Abandon 路径。

## 3. 验证（双向）

| 项 | 结果 |
| --- | --- |
| 修后（`pending_exit` 在） | **1 passed**（0.03s） |
| **回退 `pending_exit`**（改回 `break 'outer`） | **立刻红**：`放弃交接的提示必须上屏（活动区帧，ADR-223）；frames=11` · **rc=101** |
| `soxbot-cli --lib` 全量 | **724 passed / 0 failed**（此前 723，+1 就是本条）→ 补第二处后 **725** |

⇒ 这条测试**有鉴别力**（回退必红），且**不依赖时序**。

## 4. 边界（如实）

- 只覆盖 `Key::Esc`（Abandon）那一条 `pending_exit`；另两条（`is_exit` 成功路径、
  `ExitDecision::Abandon`）仍靠 `s2_exit_gate_blocks_…`（仍 flaky 性质）。
- 断言的是**活动区帧**里的文案；若将来把那句提示改走 `docs`（全屏文档），判据会红 ——
  那时要同步改（这是有意的：那会改变「提示在哪上屏」的语义）。
- 失败路径靠「config 指向不存在的域名」制造 —— 若有朝一日 test 环境能解析
  `fake.example.com`，该测试会退化成「成功路径」⇒ 断言失败（fail-loud，不会静默假绿）。

## 5. 第二处 `pending_exit` 的确定性测试（同轮补齐）

三处 `pending_exit` 里，ADR-225 第一版只测了 `Key::Esc` 那处（8454）。本轮补上
**`ExitDecision::Abandon`** 那处（7405）：

**`s2_exit_handoff_abandon_via_ctrlc_prompt_is_painted`** —— 路径：
`/quit` + Enter 起交接 ⇒ 无 provider ⇒ 失败 ⇒ `Failed` 态 ⇒ `MockBackend` 空闲后
自动回 `Key::CtrlC`（`exit_when_idle=true`）⇒ **空行 CtrlC** 走 `exit_gate!` ⇒
`exit_decision(Failed)` = `Abandon` ⇒ `pending_exit` ⇒ 上屏。

**为什么这条路可达**（先查过才写）：Failed 态那个 `if let Some((tid, Failed(_)))` 块的
`_ => {}` **不 continue**（源码注释：「吞键不等于 continue」）⇒ 按键继续落到
`Key::CtrlC if line.text().is_empty() => exit_gate!()`。

**双向验证**：修后 **1 passed**；**回退 7405 的 `pending_exit`**（改回 `break 'outer`）
⇒ **立刻红**：`Abandon 的提示必须上屏（活动区帧，ADR-223）；frames=11` · rc=101。

`soxbot-cli --lib` **724 → 725 passed**。

## 6. 第三处 `pending_exit` 的确定性测试（同轮补齐，三处齐）

**`s2_exit_handoff_success_prompt_is_painted`** —— `is_exit`（8338，**成功路径**）那条，
也就是 ADR-223 的**原始 flaky**（测试机 round 1 `frames=7`）：

- 用**局部 mock provider**（`TcpListener` + canned SSE，同 `s2_exit_gate_blocks_…` 的写法）
  让 `handoff_now` **真的成功** ⇒ `write_handoff` 产 `TaskHandoffWritten` ⇒ `is_exit` ⇒ `pending_exit`；
- 断言**活动区帧**含「交接摘要已写入 task」。

**双向验证**：修后 **1 passed**；**回退 8338 的 `pending_exit`**（改回 `break 'outer`）
⇒ **立刻红**：`成功路径的提示也必须上屏（活动区帧，ADR-223）；frames=9` · rc=101。

`soxbot-cli --lib` **725 → 726 passed**。

⇒ **三处 `pending_exit` 全部有确定性回归测试**（Esc / Abandon / 成功路径），
每条都做过「回退必红」验证。ADR-223 的 flaky 不再靠时序暴露。

## 7. 测试机验证（round 7，head=`736781a8`）

```
TEST-MACHINE SUMMARY round=7 head=736781a8 gate_all=0 negative=0 verdict=PASS
NEGATIVE TESTS SUMMARY  passed=103 failed=0 skipped=0
coverage: 区域覆盖 94.30%（下限 94%）✓
```

- 新增的两条测试在**测试机上**各 ok（`…ok` 出现 5 次 = BEFORE/AFTER 各跑）：
  `s2_exit_handoff_abandon_prompt_is_painted` · `s2_exit_handoff_success_prompt_is_painted`
- `gate.sh all` **11/11 PASS**，**0 个 `[FAIL]` 行**

⇒ 不只本机通过：**那两条确定性回归测试在测试机（高负载、并发全量）也稳定通过**。
