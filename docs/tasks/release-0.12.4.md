# Release Note — 0.12.4（补丁版：四个用户报的 bug + 门禁/夹具加固 + 启动 banner 重做）

> **状态：进行中（发布门待跑）** ——本文件为发布门（B 轨）唯一文档产出。
> 独立评审（MANUAL 步）的结论**以 `docs/tasks/release-0.12.4-review.md` 为准**（由评审方产出，实现者不预填）。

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

## 4. 独立评审（MANUAL 步）

（待做）

## 5. 评分与评级

（待评审）

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① 五处行为变化（§1 用户可见变化 1–6）都是放宽限制而非收紧；② 新增 `tui_signal` 信号线程依赖 tokio `signal` feature（由 workspace feature unification 提供，`cli` 的 `Cargo.toml` 未新增依赖）；③ 新增 `io_transient` 公开模块与 `RunOverrides.lane_c_allowed` 字段属公开面（ADR-091 登记）；④ `EXTRA_MODULES` 长度 3→13 是 `pub const` 签名变化。 |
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

## 7. 发布动作清单

- [x] 发布门 `failed=0`（round 2，`passed=5 failed=0 not_implemented=0 manual=1`）
- [ ] 独立评审完成且无未决 finding
- [ ] `not_implemented` 已由业主明示接受（或本批无）
- [x] 版本号已按规则递增并提交（0.12.3 → 0.12.4，`z` 段）
- [ ] tag 已创建并推送（`v0.12.4`）
- [ ] 分支已删除，合并回 `main`
- [ ] GitHub Release 与四平台资产
