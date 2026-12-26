# release-0.12.4 评审 · Round 3（只读核实）

- 仓库：`/Users/liangbo/Development/onedotnet/sox.bot`
- 分支：`release/0.12.4`；HEAD：`5a569f9`（实测 `git rev-parse --short HEAD` = `5a569f9`）
- 性质：只读核实。未跑 `cargo` / `gate.sh` / `release-gate.sh`；未改任何文件（除本报告）；未委派子代理。
- 核实范围：第二轮复评（`docs/tasks/release-0.12.4-review-round2.md`）7 条整改项的落地情况 + 1 条附带项。

## 结论：**可放行（附 1 条需登记的边界漏项）**

7 条整改项**全部闭合**（7/7），逐条带 `文件:行号` 证据。但按 ADR-093 自己写下的判据复算，
第二轮评审点名的 13 条测试里仍有 **1 条**（`d_wired_arms_dispatch_sweep`）未持锁、且不在
ADR-093 §3b 的 34 条清单内 —— 属 R2-F2 整改的**漏项**，不阻塞发布（测试 flake 风险，非功能缺陷），
但 ADR-093 §3b 的「已补 34 条」表述应补一条边界说明，或补上这 1 条锁。

## 7 条闭合表

| # | 核实项 | 期望 | 实测 | 证据（文件:行号） | 判定 |
| --- | --- | --- | --- | --- | --- |
| 1 | adr-087 含 `2→13` | 命中 | 命中 1 处 | `docs/design/decisions/adr-087-extra-modules-bidirectional-guard.md:93`（`EXTRA_MODULES` 的数组长度 2→13，是 `pub` 常量签名变化） | ✅ 闭合 |
| 2 | adr-093 `## 3b` 段列出的测试名均在 `tui_session.rs` 且函数体内含 `test_lock_globals()` | 全部持锁、0 例外 | 列出数 **34** / 已持锁数 **34** / 例外 **0**（无「未找到定义」、无「找到但无锁」） | 段范围 `adr-093-i18n-asserting-tests-must-hold-global-lock.md:61-89`；34 个 `fn` 定义均在 `crates/cli/src/tui_session.rs`，且 34 条全部带 `#[test]` 属性（无「属性被挤掉」复发） | ✅ 闭合 |
| 3 | `drain_stale_run_channels` 定义 + `do_new_session!` 宏调用 + 单测 `drain_stale_run_channels_empties_both_channels` + adr-092 含「仍未覆盖」 | 四项齐 | 四项齐 | 定义 `crates/cli/src/tui_session.rs:5698`（`pub fn drain_stale_run_channels<T, U>`，返回 `(usize, usize)`）；宏定义 `:9432`，调用 `:9454`（`let _ = drain_stale_run_channels(&ev_rx, &outcome_rx);`，注释标注 R2-F3）；单测 `:18969` `#[test]` + `:18970` `fn drain_stale_run_channels_empties_both_channels`；ADR-092 `:60` 「**仍未覆盖**：`compact_running` / `spawn_running` / `council_running` / `chain_running` / `ask_running`」 | ✅ 闭合 |
| 4 | adr-092 写「5 个调用点」「667 passed」；`grep -c 'spawn_user_message_run('` = 6 | 命中且 = 6 | 命中且 **6** | ADR-092 `:67` 「5 个调用点（2 生产 + 3 单测）」；`:88` 「`cargo test -p soxbot-cli --lib` → **667 passed** / 0 failed / 1 ignored」；`crates/cli/src/tui_session.rs` 计数 = 6，逐行拆分：定义 `:351`，调用 `:11871`、`:11917`（生产，均在 `mod tests` 起始行 `:13467` 之前）、`:14193`、`:14229`、`:14286`（单测）⇒ 1 定义 + 2 生产 + 3 单测 = 6，与「5 个调用点」自洽 | ✅ 闭合 |
| 5 | release-0.12.4.md 状态行提 round 6；§6 第 6/7 条标「已修」；§7 首项引 round 6 | 三项齐 | 三项齐 | 状态行 `docs/tasks/release-0.12.4.md:3`「状态：发布门 round 6 通过（`6a7caf8`）；两轮独立评审 finding 均已整改（待复评确认）」；§6 第 6 条 `:298`「`tui_signal` 的 `#[cfg(unix)]` 门（评审 F5，**已修**）」、第 7 条 `:301`「`tui_signal::install()` 的返回值语义（评审 F4，**已修**）」；§7 首项 `:307`「发布门 `failed=0`（**round 6**，`6a7caf8`，`passed=5 failed=0 not_implemented=0 manual=1`；round 5 为 `88a3823`）」 | ✅ 闭合 |
| 6 | 同文件含「2 中 / 4 低 / 1 极低」 | 命中 | 命中 2 处 | `docs/tasks/release-0.12.4.md:230`（§4 结论行「**可放行**，B 86/100（0 blocker / 2 中 / 4 低 / 1 极低，共 7 条 finding）」）、`:262`（§4c R2-F6 整改行「改为『2 中 / 4 低 / 1 极低』」） | ✅ 闭合 |
| 7 | `tui_signal.rs` 的 `install_is_idempotent` 带 `#[cfg(unix)]` | 命中 | 命中 | `crates/cli/src/tui_signal.rs:226` `#[cfg(unix)]`、`:227` `#[test]`、`:228` `fn install_is_idempotent()`；`:224-225` 注释写明理由（非 Unix 上 `install()` 是恒 `false` 的桩，该断言必红） | ✅ 闭合 |
| 附 | `tui_session.rs` 的 `cancel_running_detaches_and_opens_contract_grace` 带 `#[test]` | 命中 | 命中 | `crates/cli/src/tui_session.rs:18991` `#[test]`、`:18992` `fn cancel_running_detaches_and_opens_contract_grace()`；`:18989-18990` 注释说明「#152 之后丢了属性，测试收集器一直没跑它」 | ✅ 闭合 |

**闭合条数：7 / 7（附带项 1/1 亦闭合）。**

## 新发现（3 条，均不阻塞）

### N1（中 · R2-F2 整改漏项，建议修）`d_wired_arms_dispatch_sweep` 仍未持锁，且不在 ADR-093 §3b 的 34 条清单里

- 证据：`crates/cli/src/tui_session.rs:20968-20969`（`#[test]` + `fn d_wired_arms_dispatch_sweep()`），
  函数体内无 `test_lock_globals()` / `lock_colors(..)`；该测断言的探针里含 zh-only i18n 字面量：
  `:21056` `"无助手回复可复制"`（对应 `crates/core/src/i18n/messages.rs:6280` `TuiCopyNone` zh 文案）、
  `:21059` `"正在压缩上下文"`（对应 `messages.rs:6276` `TuiCompactStart` zh 文案），
  另有 `:21051-21052` `"── 状态 ──"` / `"消息：1 条"`、`:21064` `"会话（本工作区）"` 等。
- 交叉证据：该名字**出现在第二轮评审 R2-F2 的实测列**里
  （`docs/tasks/release-0.12.4-review-round2.md:48`），但 `grep -c d_wired_arms_dispatch_sweep adr-093` = **0**
  —— 即它是 R2-F2 点名却漏补的一条。
- 复算口径：按 round 2 同判据（测试体断言 zh-only i18n 字面量且自身未持锁）核对 round 2 表里点名的
  13 条 → 已持锁 **12**，未持锁 **1**（就是本条），未找到定义 0。
- 影响：并发跑测试时读全局 `lang` 可能读到别的测试留下的 `En`/`Ja` ⇒ 随机红（flake），**非功能缺陷**。
- 建议（二选一）：① 在 `:20969` 函数体首行加 `let _g = crate::tui_style::test_lock_globals();`；
  ② 若判定该测「语言面覆盖归 t178 专项」故不补（`:21053` 注释已暗示），则把 ADR-093 §3b 的措辞从
  「已同批再补 34 条」补成「+ 已知未补 1 条：`d_wired_arms_dispatch_sweep`（语言面覆盖归 t178）」，
  使清单与实测一致。

### N2（极低 · 文档自述陈旧）Release Note §4c 的 R2-F5 整改描述与当前文件内容不一致

- `docs/tasks/release-0.12.4.md:258`（R2-F5 整改列）写「状态行改『round 5 通过（`88a3823`）』……§7 首项改引 round 5」，
  但该文件现状（`:3` 状态行、`:307` §7 首项）已由后续两笔提交（`47f1599`、`5a569f9`）推进到 **round 6**。
- 即 §4c 记录的是 `6a7caf8` 当时的整改动作，未随后续更新；读起来会与状态行互相矛盾。
- 建议：在 §4c 该行末补一句「（随后由 `47f1599` / `5a569f9` 推进到 round 6）」，一行即可。

### N3（极低 · 文档未同步）ADR-092 描述的排空实现与代码形态不一致；§5 评分台账未纳入 round 2

- ADR-092 `:58-59` 仍写宏里「补了 `while ev_rx.try_recv().is_ok() {}` 与 `while outcome_rx.try_recv().is_ok() {}` 两条排空」，
  实测已抽成函数 `drain_stale_run_channels`（`tui_session.rs:5698`，宏内调用 `:9454`，单测 `:18970`）；
  ADR 未登记该函数名与单测名（`grep -c drain_stale adr-092` = 0）。
- Release Note §5（`:265-277`）的评级 **B 86/100** 与扣分台账只覆盖第一轮 F1–F7，未纳入 round 2 的
  **B 84/100** 与 7 条 R2-F*（round 2 结论见 `release-0.12.4-review-round2.md:27`），
  而 §4c `:252` 又同时写着「**需修改，B 84/100**」⇒ 同一文件内两处评级口径并存、无收敛说明。

## 取证方式（可复现）

```sh
# 1
grep -n '2→13' docs/design/decisions/adr-087-extra-modules-bidirectional-guard.md
# 2（python3 循环：抽 §3b 反引号标识符 → 在 tui_session.rs 里按括号配平取函数体 → 查 test_lock_globals()）
# 3
grep -n 'drain_stale_run_channels' crates/cli/src/tui_session.rs
grep -n '仍未覆盖' docs/design/decisions/adr-092-*.md
# 4
grep -n '5 个调用点\|667 passed' docs/design/decisions/adr-092-*.md
grep -c 'spawn_user_message_run(' crates/cli/src/tui_session.rs
# 5 / 6
grep -n 'round 6' docs/tasks/release-0.12.4.md
grep -n '2 中\|4 低\|1 极低' docs/tasks/release-0.12.4.md
# 7 / 附
grep -n -B4 'install_is_idempotent' crates/cli/src/tui_signal.rs
grep -n -B4 'cancel_running_detaches_and_opens_contract_grace' crates/cli/src/tui_session.rs
```

**未执行项（按约束）**：`cargo test` / `scripts/gate.sh` / `scripts/release-gate.sh` 均未运行 ⇒
「667 passed」「round 6 failed=0」等数字按 Release Note 与留盘日志采信，未独立复跑。
