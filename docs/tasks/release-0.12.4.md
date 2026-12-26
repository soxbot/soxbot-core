# Release Note — 0.12.4（补丁版：四个用户报的 bug + 门禁/夹具加固 + 启动 banner 重做）

> **状态：已发布（2026-12-26）；tag `v0.12.4` → `8d9633e`，`--no-ff` 合并 = `9662fab`。发布门 round 8 通过（`d0f9aba`，该提交与本 tag 在代码面上零差异）；四轮独立评审均无未决 blocker** ——本文件为发布门（B 轨）唯一文档产出。
> 独立评审（MANUAL 步）的结论**以 `docs/tasks/release-0.12.4-review.md`（round 1）、`…-review-round2.md`、`…-review-round3.md`（7/7 闭合）、`…-review-round4.md`（闭合确认）为准**（均由评审方产出，实现者不预填）。

- 版本：`0.12.4`
- 用户友好版：`0-12-4`
- Tag：`v0.12.4`
- 分支：`release/0.12.4`
- 触发条件：`release/*` 分支 + 业主明示（选项 C：把这批收成补丁版）
- 日期：2026-12-25

## 1. 批次范围

```console
git log --oneline v0.12.3..HEAD
```

`v0.12.3..HEAD` 共 23 笔，其中 3 笔属于 0.12.3 收口（非本批）：`c851de4` 合并、
`339b901` 清单勾选、`ee0ed5a` 资产台账。**本批 = 第 4–23 笔，共 20 笔**（`ee0ed5a..ae620b5`）：

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `6378c86` | `sync-standard.sh` 加 `--allow-untracked-sources` + `gate.sh`/`release-gate.sh` 失败留痕 |
| 2 | `28f18fa` | negative：`TC-SU-1` 覆盖 `--allow-untracked-sources`（92 → 96） |
| 3 | `ebf3453` | ADR-077 边界注记 |
| 4 | `03de35a` | `check-i18n-hardcoded.py` 的 `target` 排除改为相对 root 的路径分量 |
| 5 | `0f08b11` | negative：失败现场保留 `target/neg-failures/`（ADR-079） |
| 6 | `2b08161` | ADR-079 记首次实战取证（`unit` 偶发） |
| 7 | `e6b4d13` | `gate.sh` 入口提升 fd 软上限（`GATE_FD_MIN=4096`，ADR-080） |
| 8 | `96c161c` | runtime 夹具 `accept()` 对 EMFILE/ENFILE 有界重试（ADR-081） |
| 9 | `56ab078` | `accept().expect()/.unwrap()` → 重试（core/runtime/cli 各一份 `test_support`，ADR-082） |
| 10 | `40ad43b` | `if let Ok(..) = accept()` → 重试（ADR-083） |
| 11 | `b769c96` | `match accept()` 两类语义（轮询型 12 + 一次型 8，ADR-084） |
| 12 | `aceed19` | 清点补漏：`incoming()` 与 `jl.accept()`（ADR-085） |
| 13 | `a90f275` | 生产 `accept()` 瞬时 fd 耗尽重试 + 判据单一真源 `io_transient`（ADR-086） |
| 14 | `ec8f262` | 补登 10 个未列模块 + `EXTRA_MODULES` 双向守卫（ADR-087） |
| 15 | `af93bd1` | **四个用户报的 bug**（`/model` 免会话、Lane C 会话级记忆、启动 banner、MCP 启动降级） |
| 16 | `f78c36d` | banner 重做：22×11 半块字符 + 三色 + 三条降级（ADR-088） |
| 17 | `94d4f89` | 生成物改为 `.inc` 片段（coverage-debt SF 面） |
| 18 | `a306e41` | 品牌规范 §3.1 登记界面态例外（ADR-088） |
| 19 | `75e1688` | 退出信号 + TUI 启动清扫 stale socket（ADR-089） |
| 20 | `ae620b5` | 状态区进程树保留最新行、溢出标记置顶（ADR-090） |

**范围统计**（本批 20 笔 `ee0ed5a..ae620b5`，实测）：

| 区间 | 文件 | 行 |
| --- | --- | --- |
| 本批 20 笔 | **63** | **+4100 −156** |
| `v0.12.3..ae620b5`（含 3 笔 0.12.3 收口） | 64 | +4139 −159 |

逐面（本批 20 笔）：`crates/` 41 文件 **+2428 −144**、`scripts/` 6 文件 **+498 −10**、
`docs/` 16 文件 **+1174 −2**（三项相加 = 63 文件 / +4100 −156，与首行一致）。

> 数字是 `ee0ed5a..ae620b5` 的实测；随 HEAD 前进（加 ADR / 本 Note）会变，
> **范围归属不依赖数字**，依据是逐笔 `git show --stat`。

**用户可见变化**（相对 v0.12.3）：

1. **`/model` 在无活跃会话时可用**：原先报 `model switch requires an active session`；
   现在先校验模型名再按 `/new` 同路径建会话并写入，全局 config 不动（隔离语义不变）。
2. **MCP 启动失败不再挡住 TUI**：原先 `build_mcp_pool` 任一失败即 `exit(1)`；
   现在打一行 `⚠ MCP 未就绪 … 本次跳过该组工具` 警告后照常进 TUI。`-p` 面仍 fail-closed。
3. **Lane C 的「本会话总是允许」（`a`）真正跨轮**：原先每轮新建 `ApprovalStack`，记忆一轮即失；
   现在由会话持有共享集合跨轮复用（粒度仍是完整命令文本）。
4. **启动 banner 重做**：22 列 × 11 行半块字符（`▀▄█`）logo + 版本 + 提示行，三色
   （深底 coral/blue/yellow，浅底另取一档）；`NO_COLOR` 只出字符、Apple Terminal 与
   矮/窄屏回落小号 ASCII。**`--resume` / `-c` 时不打**（顶部留给回放历史）。
5. **状态区进程树改为保留最新**：超出上限时画面显示最后 N 条，`… 还有 N 项` 挪到**首行**
   （原先保留最旧 N 条、标记在末尾，最新的看不到）。行数上限（折叠 5 / 展开 15）不变。
6. **退出时清理 socket**：SIGTERM / SIGHUP 现在走正常收尾（删 `tui-<pid>.sock` 与
   `sessions/active/*.json` 条目）；TUI 启动时还会清扫一次 stale socket。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-25 | `bash scripts/gate.sh all`（于 `ae620b5`，写本 Note 前） | `passed=11 failed=0 not_implemented=0` |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.12.4
```

**round 1**（2026-12-25，于 `901a2e9`，耗时 **725.0 s**，峰值 RSS 15.8 MiB）：

```text
RELEASE GATE SUMMARY  version=0.12.4 passed=4 failed=1 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 阻塞（failed）
```

阻塞项 = `4 NEGATIVE`：`NEGATIVE TESTS SUMMARY  passed=99 failed=2 skipped=0`，
失败用例 = `TC-AC3-2` 的 AFTER 汇总断言（`passed（+1）期望 [10] 实际 [9]` / `failed（不变）期望 [0] 实际 [1]`）。
`GATE-ALL 11/0/0`、`CONTRACT 3/0/0` 全绿。

**失败现场已保留**（`target/neg-failures/20261225-132937-20941/`，ADR-079 首次在发布门内实战）：

- BEFORE：`GATE SUMMARY passed=9 failed=0 not_implemented=3`（符合 TC-AC3-2 注入合成 NI 门禁后的期望）
- AFTER：`GATE SUMMARY passed=9 failed=1 not_implemented=2` ⇒ **AFTER 的 `unit` 挂了**
- `tc-ac3-2-after.log` 指名：`tui_session::tests::s2_exit_gate_blocks_quit_until_handoff_written`
  panicked at `crates/cli/src/tui_session.rs:26781`：`退出应被拦截并提示生成中；frames=7`
  （`test result: FAILED. 664 passed; 1 failed`）

**根因（确定性，非概率推断）**：该测试断言中文提示 `"正在为锚定的 task"`，却**没有持
`crate::tui_style::test_lock_globals()`**（同文件里其它文案断言都持锁，如
`tui_session.rs:19492` 等处注释「文案断言:防并发 set_lang flake」）。并发测试里
`tui_document.rs` 等会 `set_lang(Ja)` / `set_lang(En)`，全局语种被换掉 ⇒ 该测试读到英文文案。
**确定性验证**：在测试首行注入 `set_lang(Lang::En)` ⇒ 同一条断言、同一 panic 形态立刻变红
（`frames=9`）；不注入时全量 cli lib 跑 3 次挂 1 次。

**这是既有 flaky，不是本批引入**：`docs/tasks/fastlane.md` 2026-12-13 条目已把它与
`tc_tsf_defect_1_answer_gate_rearms_every_approval_round` 一起登记为「根因②（cli 帧序时序竞态）未修」；
2026-12-19 条目称已修（「断言中文提示却未持 `test_lock_globals()`」），**实际只修了别的测试**
（`9fb8e8ad` 的 diff 里两处 `test_lock_globals()` 都不属于本测试）。

**整改**（`583500a`）：在该测试首行加 `let _g = crate::tui_style::test_lock_globals();`，
并注明理由。**验证**：全量 `cargo test -p soxbot-cli --lib` 连跑 **5/5 全绿**
（665 passed / 0 failed），单跑通过。重跑发布门（round 2）。

**round 2**（2026-12-25，于 `1e491ee`，耗时 **525.6 s**，峰值 RSS 14.8 MiB）：

```text
RELEASE GATE SUMMARY  version=0.12.4 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

- **1 PREFLIGHT**：工作区干净；触发条件 = 分支 `release/0.12.4`；Release Note 存在。
- **2 GATE-ALL**：`passed=11 failed=0 not_implemented=0`（rc=0）。
- **3 CONTRACT**：`passed=3 failed=0 warned=0`（L2 由 ADR-091 + ADR-081~090 满足；L3 无 `.proto` 改动；L4 conformance rc=0）。
- **4 NEGATIVE**：`passed=100 failed=0 skipped=0`（本批无新增负例；上一批 92 → 96 → 100 已稳定）。
- **5 MANUAL**：见 §4。

`not_implemented` 处置：**本批无**。重跑无新增 finding。

**round 3**（2026-12-25，于 `0ea3405`，耗时 **797.5 s**）——**阻塞**：

```text
RELEASE GATE SUMMARY  version=0.12.4 passed=3 failed=2 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 阻塞（failed）
```

- `2 GATE-ALL passed=10 failed=1`：`coverage` 步挂了一条
  `tui_session::tests::slash_new_clears_content_area`（`panicked at tui_session.rs:21123`：
  `/new 必须触发 backend.on_resize 清除物理屏幕`）。
- `4 NEGATIVE passed=99 failed=0 skipped=1`，**rc=2**：连带 —— `TC-M7 ④`（真 profdata 报告）
  因没有 profdata 被判 skip，而 `skipped>0 ⇒ exit 2`。

**根因（产品缺陷，不是测试问题）**：运行期斜杠分支（`if running.is_some()` 块）**没有
`SA::New` 臂**，`/new` 落 `_ => handled = false` 被当作**对话文本入队** —— 用户敲的 `/new`
变成一句发给模型的话、屏幕不清、会话不切。Mock 的 `poll_key` 在有可交付键时不 sleep，
`/new` 有时落运行期分支（红）、有时落非运行期分支（绿），这就是那条既有 flake 的成因
（fastlane 2026-12-14 已登记）。

**整改**（`d91530b`，ADR-092）：抽出共用宏 `do_new_session!`（两个入口同一实现：立即
`cancel_running` + 当场回 idle、丢弃 `run_queue` 并如实回显一行、清活块/瞬时行/工具态、
清屏 + `on_resize`、建新会话）；新增会话代次守卫 `session_epoch`（4 处 run 线程 spawn 捕获
代次，在 `on_event` 转发与模型/会话回写/契约投递前各查一次）⇒ 旧 run 的迟到输出作废且
不会把旧会话 id 写回 `session_cell`。新增 2 条测试并**反向验证非恒真**。

**round 4**（2026-12-25，于 `d91530b`，耗时 **630.8 s**）——**阻塞**：

```text
RELEASE GATE SUMMARY  version=0.12.4 passed=4 failed=1 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 阻塞（failed）
```

- `2 GATE-ALL passed=10 failed=1`：`coverage` 步 `test result: FAILED. 666 passed; 1 failed`，
  红的是 `tui_session::tests::tui5_outcome_notice_lines`
  （`panicked at crates/cli/src/tui_session.rs:24179: 中止提示行`）。
- `4 NEGATIVE passed=99 failed=1`：`TC-AC3-2 M2 复用未生效`（AFTER 未复用 BEFORE 的 JSON）。
  连带链：`coverage` 失败 ⇒ 未产出 JSON ⇒ AFTER 无法复用 ⇒ M2 断言失败。

**失败现场**（`target/neg-failures/20261225-171906-47691/`，ADR-079 留痕机制第二次实战）
给出了 BEFORE 汇总 `passed=8 failed=1 not_implemented=3` 与 `coverage` 的完整日志。

**根因（确定性复现）**：该测试断言 `i18n::Key::TuiAbortHint` 的中文文案
（`crates/core/src/i18n/messages.rs:5956`，三语不同），却**没有持
`tui_style::test_lock_globals()`**。并发时持锁测试会临时把全局语言切成 `Ja`/`En`
（`tui_theme.rs::t_i18n_init_wires_lang_into_global_state` 等）⇒ 断言读到外语。
**确定性验证**：在测试首行临时注入 `set_lang(Lang::En)`，单跑得到与现场**完全相同的 panic
形态**（`panicked at ...: 中止提示行`，`0 passed; 1 failed`）；恢复后 5/5 通过。
**既有性**：基线 `ee0ed5a` 的同一测试同样未持锁 ⇒ 既有缺陷，非本批引入。

**整改**（`88a3823`，ADR-093）：该测试补锁，并**同批**按同类判据（断言「zh 与 ja 不同」的
i18n 字面量且自身未持锁）补锁另外 10 条 —— `spawn_delegate_run_delivers_outcome_via_done_channel`、
`unknown_slash_command_echoes_hint`、`theme_switch_view_reject_and_hot_install`、
`model_switch_validates_against_models_json`、`t_d_resume_or_list`、
`t_d_config_set_and_settings`、`tui4_ctrl_t_hides_live_thinking_block`、
`p2_session_picker_items_scope_and_labels`、`p2_picker_flow_resume_and_model`、
`p2_picker_works_in_fullscreen_too`。未改判据、未放宽断言、未动阈值。

**round 5**（2026-12-25，于 `88a3823`，耗时 **420.8 s**，峰值 RSS 15.6 MiB）——**通过**：

```text
RELEASE GATE SUMMARY  version=0.12.4 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

- **1 PREFLIGHT**：工作区干净；触发条件 = 分支 `release/0.12.4`；Release Note 存在。
- **2 GATE-ALL**：`passed=11 failed=0 not_implemented=0`（rc=0）。
- **3 CONTRACT**：`passed=3 failed=0 warned=0`。
- **4 NEGATIVE**：`passed=100 failed=0 skipped=0`（rc=0）。
- **5 MANUAL**：见 §4。

`not_implemented` 处置：**本批无**。

**round 6**（2026-12-25，于 `6a7caf8`，耗时 **455.8 s**，峰值 RSS 15.7 MiB）——**通过**：

```text
RELEASE GATE SUMMARY  version=0.12.4 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

- **1 PREFLIGHT**：工作区干净；触发条件 = 分支 `release/0.12.4`。
- **2 GATE-ALL**：`passed=11 failed=0 not_implemented=0`（rc=0）。
- **3 CONTRACT**：`passed=3 failed=0 warned=0`。
- **4 NEGATIVE**：`passed=100 failed=0 skipped=0`（rc=0）。
- **5 MANUAL**：见 §4 与 §4c。

本轮为第二轮复评 finding 整改后的重跑（`6a7caf8`：R2-F1..R2-F7）。
`not_implemented` 处置：**本批无**。

**round 7**（2026-12-26，于 `d0f9aba`，**未通过**，耗时约 10 分钟）——**阻塞**：

```text
GATE SUMMARY  passed=11 failed=0 not_implemented=0
CONTRACT COMPAT SUMMARY  passed=3 failed=0 warned=0
NEGATIVE TESTS SUMMARY  passed=99 failed=2 skipped=0
RELEASE GATE SUMMARY  version=0.12.4 passed=4 failed=1 not_implemented=0 manual=1 skipped=0
```

- **1 PREFLIGHT**：通过。
- **2 GATE-ALL**：`passed=11 failed=0 not_implemented=0`（rc=0）。
- **3 CONTRACT**：`passed=3 failed=0 warned=0`。
- **4 NEGATIVE**：`passed=99 failed=2`（rc=1）。
- **5 MANUAL**：未执行（前序阻塞）。

失败项（唯一根因）：`TC-AC3-2` 的 **BEFORE 快照**里 `unit` 门禁偶发红了一次
（`passed=8 failed=1 not_implemented=3`），使 BEFORE 的 `failed` 从期望的 0 变成 1，
于是 `TC-AC3-2` 的「`failed`（不变）期望 [0] 实际 [1]」两条断言同时失败。

- BEFORE 的红项记在即场留痕里：`m3s3_wait_peer_no_run_returns_immediately`
  报 `resume 成功：网络请求失败 … io: Connection refused (os error 61)`。
- **不是代码回归**：同一提交（`d0f9aba`）上主仓 `gate.sh all` = 11/0/0；
  单独跑该用例 **10/10 通过**；连续 6 轮重跑 `soxbot-cli` 的 `intercom` 相关面全绿。
  即期窗口内 11 轮里只中 1 轮（≈9%），属已登记的既存 socket 竞态族
  （`docs/tasks/fastlane.md` 曾在 `5893eac` 等批次把 `m3s3_wait_peer_*` 记为既有 flake）。
- **未做任何判据放宽**：既没跳过、也没弱化 `TC-AC3-2`，也没有调低 NEGATIVE 的断言口径；
  处置方式是**重跑**（round 8）。

**round 8**（2026-12-26，于 `d0f9aba`，耗时 **440.4 s**，峰值 RSS 15.7 MiB）——**通过**：

```text
RELEASE GATE SUMMARY  version=0.12.4 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

- **1 PREFLIGHT**：工作区干净；触发条件 = 分支 `release/0.12.4`。
- **2 GATE-ALL**：`passed=11 failed=0 not_implemented=0`（rc=0）。
- **3 CONTRACT**：`passed=3 failed=0 warned=0`。
- **4 NEGATIVE**：`passed=100 failed=0 skipped=0`（rc=0）。
- **5 MANUAL**：见 §4 与 §4d。

round 7 → round 8 之间**零代码改动**（仅重跑）；`d0f9aba` 与 round 8 的受门禁树逐字节相同。
`not_implemented` 处置：**本批无**。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立子代理（发布门 MANUAL 步，独立于实现者） |
| 评审范围 | `ee0ed5a..ae620b5`（本批 20 笔）+ `ae620b5..HEAD` 4 笔发布流程提交 |
| 结论 | round 1 **可放行** B 86/100；round 2 **需修改** B 84/100；round 3 **可放行**（7/7 闭合 + N1–N3 不阻塞）；round 4 **可放行但有 3 条不阻塞项**（N1–N3 闭合 3/3，R4-1..R4-3 为文档口径）。**最终评级：可放行** |
| 产出文件 | `docs/tasks/release-0.12.4-review.md`（round 1）、`…-review-round2.md`、`…-review-round3.md`、`…-review-round4.md` |
| 未决 finding | **无**（F1–F7、R2-F1..R2-F7、N1–N3 均已整改；R4-1/R4-2 已改、R4-3 已登记） |

评审逐项核查结果（全部带 `文件:行号` 证据）：6 条用户可见变化与代码一致；本批 63 文件 /
+4100 −156 与逐面数字全部吻合；`installer.rs` 的 tar 守卫本批零改动（只动了 `#[cfg(test)]`
夹具）；`tui_signal.rs` 零 `unsafe`、零跨线程终端写；断言零删除零弱化（`grep -c '^-.*assert'`=0）。

## 4b. finding 整改

| id | 严重度 | 事由 | 整改 |
| --- | --- | --- | --- |
| F1 | 中 | ADR-091 写 `EXTRA_MODULES` 长度 `3 → 13`，实测基线 `[&str; 2]`（`git show ee0ed5a:crates/core/src/lib.rs:52`） | 三处（ADR-091、ADR-087、本 Note §6）统一改为 **2 → 13**。**注：ADR-087 当时漏改，已由第二轮复评 R2-F1 指出并补改（见 §4c）** |
| F2 | 中 | ADR-091 §2 漏登 3 类公开面：`run_once_with_prompt` **参数追加**（30 → 31）、10 个 core 模块新增 `pub const NAME`、`TermBackend` 新增 2 个 trait 方法 | ADR-091 §2 补三行表格（含「签名变化不是只增」的明示）；另注明 `ShutdownFlag::reset` 是 `#[cfg(test)]` |
| F3 | 低 | ADR-091 §3 写「行为变化 4 处」，本 Note §1 列 6 条、§6 又写「五处」 | ADR-091 §3 改「6 处」并补 banner 与退出清理两条；本 Note §6 改「六处」 |
| F4 | 低 | `tui_signal::install()` 先 `swap(true)` 再 `spawn` ⇒ spawn 失败时后续调用误报 `true` | 改为**先尝试再置位**（只有 spawn 成功才 `INSTALLED.store(true)`）；`tui_signal` 6/0 通过 |
| F5 | 低 | `tui_signal.rs` 用 `tokio::signal::unix` 却无 `#[cfg(unix)]` 门 | 给 `install` / `signal_thread` / `register_signals` 加 `#[cfg(unix)]`，并补 `#[cfg(not(unix))] pub fn install() -> bool { false }` 桩 |
| F6 | 低（边界） | MCP 降级把 `mcp.json` 解析失败也一起吃成「降级继续」 | **未改**（`-p` 面仍 fail-closed；TUI 面降级）；记入 §6 诚实边界第 5 条 |
| F7 | 极低 | 3 处陈旧注释（`tui_banner_art.rs` 应为 `.inc`；`cols < 74` 应为 `MIN_COLS_FOR_BIG`=80） | 已改（`tui_banner.rs:4`、`:299`、`scripts/gen-brand-banner.mjs:9`）；`node scripts/gen-brand-banner.mjs --check` → `BANNER CHECK OK` |

## 4c. 第二轮复评（round 2）finding 与整改

第二轮独立评审（`docs/tasks/release-0.12.4-review-round2.md`）：**需修改，B 84/100**，
7 条 finding（R2-F1..R2-F7），无 blocker。逐条核实后均属实，均已整改：

| id | 严重度 | 事由 | 整改 |
| --- | --- | --- | --- |
| R2-F1 | 中 | 上轮 F1 自称「三处统一改为 2→13」，实测 `adr-087:93` 仍写 `3→13`（`0ea3405` 只改了两处） | `adr-087:93` 改为 `2→13` 并加勘误注（指向 R2-F1） |
| R2-F2 | 中 | ADR-093 自称的判据并非全量：仍有未持锁的同类测试（评审举 17 条） | 按判据**再补 34 条锁**（`tui_session.rs`），ADR-093 新增 §3b 列出清单并明写「11 条是抽样、不声称穷尽」。（**再加 round 3 N1 的 1 条 ⇒ 实补 35**，见 §4d 与 `adr-093:94`） |
| R2-F3 | 中 | ADR-092 称「旧 run 的一切迟到输出作废」过强：`do_new_session!` 不排空 `ev_rx`/`outcome_rx` | 宏里补两条排空（`while ev_rx.try_recv().is_ok() {}` / `outcome_rx`），ADR-092 补「仍未覆盖：并行后台态（compact/spawn/council/chain/ask）」 |
| R2-F4 | 低 | ADR-092 三处数字不准（4 个调用点应为 5；「三处检查」只列 2 条；`666 passed` 应为 667） | 三处均改正（两处检查共 4 个效应 / 5 个调用点 2 生产+3 单测 / 667 passed） |
| R2-F5 | 低 | Release Note 状态行与 §6 第 6、7 条、§7 首项仍描述整改前状态 | 状态行改「round 5 通过（`88a3823`）」；§6 第 6/7 条改为「已修」并指向 §4b F4/F5；§7 首项改引 round 5。（**随后由 `47f1599` / `5a569f9` 推进到 round 6** —— 见状态行与 §7 现文） |
| R2-F6 | 低 | §4 finding 严重度汇总写「3 低」，实为 4 低 | 改为「2 中 / 4 低 / 1 极低」 |
| R2-F7 | 极低 | `tui_signal.rs` 的 `mod tests` 未跟 `#[cfg(unix)]` 门：非 Unix 下 `install_is_idempotent` 必红 | 给该测试加 `#[cfg(unix)]` 并注理由 |

## 4d. 第三轮复评（round 3）

第三轮独立评审（`docs/tasks/release-0.12.4-review-round3.md`，子代理产出）：**可放行**，
7/7 前轮整改项闭合，另提 3 条**不阻塞**新发现：

| id | 严重度 | 事由 | 处置 |
| --- | --- | --- | --- |
| N1 | 中（不阻塞） | `d_wired_arms_dispatch_sweep` 断言的是 zh-only i18n 文案（`无助手回复可复制`、`正在压缩上下文`、`── 状态 ──`、`消息：1 条`），却未持 `test_lock_globals()`；且它不在 ADR-093 §3b 的 34 条清单里 | **已修**（`d0f9aba`）：给该测试补全局锁；ADR-093 §3b 补记它并明写「§3b 是**按判据扫出的清单**，不是穷尽声明；`读`类测试的漏锁在机械上拦不住（见 §5 边界）」 |
| N2 | 低 | §4c 的 R2-F5 行仍写「§7 首项改引 round 5」，与当时状态行（round 6）不一致 | 该行补「随后由 `47f1599` / `5a569f9` 推进到 round 6」，保留当时事实；现文状态行/§7 已再推进到 **round 8**（见 §3） |
| N3 | 低 | §5 原只记 round 1 的评级，而 §4c 写「需修改，B 84/100」，同文件两处口径并存 | §5 改为**三轮评级表**（round 1 B 86 / round 2 B 84 / round 3 可放行）并明写「最终评级：可放行（round 3）」 |

N1 的补锁已实测：669 passed / 0 failed（`cargo test -p soxbot-cli --lib`），
且新增锁不改变断言文本（只加 `let _g = test_lock_globals();`）。

## 4e. 第四轮复评（round 4）

第四轮独立评审（`docs/tasks/release-0.12.4-review-round4.md`）：**可放行但有 3 条不阻塞项**。
这是**只读闭合确认**（明确未跑 `cargo test` / `gate.sh` / `release-gate.sh`），
判定 N1/N2/N3 **3/3 全部闭合**（逐条带 `文件:行号` 证据），并复算 round 7/8 叙述与失败现场自洽。
另提 3 条不阻塞新发现：

| id | 严重度 | 事由 | 处置 |
| --- | --- | --- | --- |
| R4-1 | 低 | **N3 的三轮表自身引入口径错**：§5 把 round 1 结论记为「需修改」，而 round 1 报告原文（`release-0.12.4-review.md` §结论）是「**可放行**」，且与本文件 §4 结论行矛盾 | **已改**：§5 表 round 1 行改为「**可放行**（原文；有 2 条文档勘误建议）」；删掉「round 1/round 2 的『需修改』」这句错误归并，并加注说明本轮更正 |
| R4-2 | 极低 | 「34 / 35 条补锁」计数同文件并存未同步 | **已改**：§4c 的 R2-F2 行加脚注「再加 round 3 N1 的 1 条 ⇒ 实补 35」；`adr-093:106` 改为「再补 34 条（连同 N1 的 1 条共 35 条）」 |
| R4-3 | 极低 | `3445b0f` 提交信息把报告路径写成 `documents/…`，实为 `docs/tasks/…` | **仅登记**（历史不可改写）：提交内容与仓库状态不受影响，此处如实留痕 |

这三条均**不涉及代码、不涉及门禁、不阻塞发布**；R4-1/R4-2 已在本批同一次文档提交中修正
（并触发 `classify → doc-flags` 复核）。**最终评级仍为「可放行」**。

## 5. 评分与评级

**三轮评审的口径收敛**（round 3 评审 N3 指出：本节原只记第一轮，而 §4c 又写「需修改，B 84/100」，
同文件两处口径并存）：

| 轮次 | 报告 | 结论 | 得分 | finding |
| --- | --- | --- | --- | --- |
| round 1 | `docs/tasks/release-0.12.4-review.md` | **可放行**（原文；有 2 条文档勘误建议） | **B 86/100** | F1–F7（2 中 / 4 低 / 1 极低），无 blocker |
| round 2 | `docs/tasks/release-0.12.4-review-round2.md` | 需修改 | **B 84/100** | R2-F1..R2-F7，无 blocker |
| round 3 | `docs/tasks/release-0.12.4-review-round3.md` | **可放行** | 未给分 | 7/7 整改项闭合 + N1/N2/N3 三条不阻塞项 |
| round 4 | `docs/tasks/release-0.12.4-review-round4.md` | **可放行但有 3 条不阻塞项** | 未给分 | N1–N3 闭合确认 3/3；R4-1..R4-3 均为文档/提交信息口径 |

**最终评级：可放行（round 3）**。round 1 为「可放行 + 7 条建议」、round 2 为「需修改」
（已由 `0ea3405` 闭环）、round 3 复算 7/7 通过；本节按时间顺序保留历次得分作为扣分台账的上文。

> **round 4 复评（新发现 1）已更正本表**：原把 round 1 结论误记为「需修改」，
> 与 round 1 报告原文（`docs/tasks/release-0.12.4-review.md` §结论「**可放行**」）及本文件 §4 结论行矛盾。

- 扣分台账（round 1）：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-12-25 | 发布门 MANUAL | F1 `EXTRA_MODULES` 长度写错（3→13 实为 2→13，三处重复） | −4 | 独立评审 |
| 2026-12-25 | 发布门 MANUAL | F2 ADR-091 漏登 3 类公开面（含一处既有公开函数签名变化） | −5 | 独立评审 |
| 2026-12-25 | 发布门 MANUAL | F3 行为变化计数前后矛盾（4 处 / 5 处 / 6 条） | −2 | 独立评审 |
| 2026-12-25 | 发布门 MANUAL | F4–F7 低级别（install 返回值语义、缺 cfg(unix)、MCP 降级边界、陈旧注释） | −3 | 独立评审 |

- 扣分台账（round 2）：R2-F1/F2/F3 为文档与判据精确性问题（其中 R2-F2 的判据不全 ⇒ 再补 35 条锁），
  R2-F4..R2-F7 为低级别 ⇒ 合计 B 84/100（详见 `release-0.12.4-review-round2.md`）。

- 扣分台账（round 3）：无得分，3 条新发现均「不阻塞」；其中 **N1 已修**（补 `d_wired_arms_dispatch_sweep` 锁，
  见 ADR-093 §3b 补记）、N2/N3 为文档口径修正（本节与 §4c 即其整改）。

- 扣分台账（round 4）：无得分（只读闭合确认），N1–N3 闭合 3/3；3 条新发现 R4-1..R4-3
  均为文档口径与提交信息拼写，已修正或登记（见 §4e），不降低「可放行」结论。

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① 六处行为变化（§1 用户可见变化 1–6）都是放宽限制而非收紧（评审 F3 改正：原写「五处」）；② 新增 `tui_signal` 信号线程依赖 tokio `signal` feature（由 workspace feature unification 提供，`cli` 的 `Cargo.toml` 未新增依赖）；③ 新增 `io_transient` 公开模块与 `RunOverrides.lane_c_allowed` 字段属公开面（ADR-091 登记）；④ `EXTRA_MODULES` 长度 **2→13** 是 `pub const` 签名变化（评审 F1 改正）；⑤ `run_once_with_prompt` 追加一个参数（30→31）是既有公开函数的签名变化（评审 F2 补登，见 ADR-091 §2）。 |
| 早期信号 | TUI 启动后 banner 不开 / 颜色不对 ⇒ 查 `NO_COLOR`、`TERM_PROGRAM=Apple_Terminal`、窗口 <80×20；`/model` 无会话仍报错 ⇒ 查 `apply_session_model_for_tui`；MCP 仍挡住启动 ⇒ 查 `cmd_tui` 的 `McpStartupDegraded` 分支。 |
| 回滚方案 | `git revert` 本批逐笔，或整体 revert 20 笔；无盘上格式变化、无迁移，回滚无残留。 |

**诚实边界（如实记录）**：

1. **banner 三色违反品牌规范 §3.1 原文**（「标记永远单色」）：已由业主明示选三色，并在
   `docs/design/brand/brand-spec.md` §3.1 增「界面态例外」注记指向 ADR-088；静态标记单色规则未改。
2. **MCP 启动失败的根因是强证据推断**：`build_mcp_pool` 失败即 `exit(1)` 是代码里的确定性事实，
   形态与业主描述吻合，但未在业主机器上端到端复现。
3. **`accept()` 瞬时 fd 耗尽的修复只消除放大环节**：`ulimit -Sn` 124–140 区间仍会失败
   （ADR-081 §3 有对照数据）；根因修复是 ADR-080 的入口侧提升。
4. **`v0.12.0` tag 仍不含解包守卫**（不可变历史，未移动）；`/releases/latest` 将指向 0.12.4。
5. **MCP 降级的边界（评审 F6）**：TUI 面对 `build_mcp_pool` 的**任何** `Err` 都降级继续——
   这包括 `mcp.json` 读取/解析失败（配置坏了，不是「握手慢」）。文案已自认「修好 mcp.json 或重启后可恢复」。
   `-p` 面仍 fail-closed。若希望「配置非法 ⇒ fail-loud」与「握手失败 ⇒ 降级」分开，属下一批。
6. **`tui_signal` 的 `#[cfg(unix)]` 门（评审 F5，已修）**：`tokio::signal::unix` 只在该目标存在 ⇒
   `install` / `signal_thread` / `register_signals` 已加 `#[cfg(unix)]`，并补
   `#[cfg(not(unix))] pub fn install() -> bool { false }` 桩（行为与 ADR-089 §5.6 一致）。
7. **`tui_signal::install()` 的返回值语义（评审 F4，已修）**：`INSTALLED.store(true)` 已挪到
   `install_with` 之后——只有 spawn 成功才置位（原先 `swap(true)` 在前 ⇒ spawn 失败后
   后续调用会误报「已安装」）。

## 7. 发布动作清单

- [x] 发布门 `failed=0`（**round 8**，`d0f9aba`，`passed=5 failed=0 not_implemented=0 manual=1`；round 7 于同提交因既有 socket flake 阻塞，零代码改动重跑通过 —— 见 §3）
- [x] 独立评审完成且无未决 finding（四轮：round 1 可放行 / round 2 需修改 / round 3 可放行 / round 4 可放行但有 3 条不阻塞项；N1–N3 闭合 3/3，R4-1..R4-3 均已修正或登记 —— 见 §4/§4d/§4e）
- [x] `not_implemented` 已由业主明示接受（或本批无）—— **本批无**（round 8 为 `not_implemented=0`）
- [x] 版本号已按规则递增并提交（0.12.3 → 0.12.4，`z` 段）
- [x] tag 已创建并推送（`v0.12.4`，annotated，指向 `8d9633e`，远端对象 `de911b7b…`）
- [x] 分支已删除，合并回 `main`（`--no-ff` 合并 = `9662fab`，合并树与 tag 树逐字节一致）
- [ ] GitHub Release 与四平台资产（尚未创建）
