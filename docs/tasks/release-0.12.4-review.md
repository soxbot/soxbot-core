# Release 0.12.4 — 独立评审（MANUAL 步，只读）

- 评审对象：`git diff ee0ed5a..ae620b5`（20 笔，0.12.4 批次）+ `ae620b5..HEAD` 4 笔发布流程提交（`901a2e9` 版本/ADR-091/Release Note、`583500a` 测试锁修复、`1e491ee`/`ea3d9f6` 门禁记录）
- 参考文档：`docs/tasks/release-0.12.4.md`、`docs/design/decisions/adr-091-release-0.12.4-contract-compat.md`
- 评审方式：只读取证（`git diff` / `git show` / `grep` / `node --check`）；**未跑** `cargo test` / `gate.sh` / `release-gate.sh`（按指令）
- 评审日期：2026-12-25

## 结论

**可放行**（无阻塞 finding；有 2 条文档勘误建议在发布前顺手改，3 条低级别建议可留到下一批）。

## 评级

**B / 100 分（86 分）**

理由：6 项核查全部通过取证；代码侧无缺陷级问题（断言零删除、tar 守卫未动、无 unsafe、数字全部对得上）。
扣分集中在**文档与代码的精确性**：ADR-091 的契约面清单漏登 3 类公开项（含一处已发生的 `pub fn` 签名变化）、
`EXTRA_MODULES` 长度写错（3→13 实为 2→13）、ADR-091 的「行为变化 4 处」与 Release Note 的 6 条对不上。
这些不改变二进制行为，但削弱「ADR 是发布批次的契约真相」这一承诺。

## Findings

| id | 严重度 | 描述 | 证据 | 建议 |
| --- | --- | --- | --- | --- |
| F1 | 中（文档） | ADR-091 写 `EXTRA_MODULES` 长度 **3 → 13**，实际基线与新值分别是 `[&str; 2]` / `[&str; 13]`（2→13）。同一错误在 ADR-087 与 Release Note §6 风险表重复出现 | `adr-091…:43`、`adr-087…:93`、`release-0.12.4.md:148`；`git show ee0ed5a:crates/core/src/lib.rs` 第 52 行 = `pub const EXTRA_MODULES: [&str; 2] = [i18n::NAME, price::NAME];`；现 `crates/core/src/lib.rs:65` = `[&str; 13]` | 三处统一改为 `2 → 13`（数字是契约声明的一部分，错了会被后续批次当基线引用） |
| F2 | 中（契约清单） | ADR-091 §2「新增公开项（只增不改）」漏登 3 类公开面：① `pub fn run_once_with_prompt` **加了一个参数**（顶层参数 30 → 31，新增 `lane_c_allowed: Option<&Arc<Mutex<HashSet<String>>>>`）——这是既有公开函数的**签名变化**，不是「只增」；② core 10 个模块新增 `pub const NAME`；③ `pub trait TermBackend` 新增两个带默认实现的方法 `shows_startup_banner` / `shutdown_requested` | ① `crates/runtime/src/run.rs:5869`（新参数）、脚本核对：基线 30 个顶层参数 → 现 31；② `capabilities.rs:28`、`custom_commands.rs:17`、`encoding.rs:11`、`eval.rs:19`、`exposure.rs:21`、`hooks.rs:15`、`mcp.rs:10`、`mcp_config.rs:16`、`tasks/mod.rs:10`、`templates.rs:17`（另 `io_transient.rs:19`）；③ `crates/cli/src/tui_session.rs:245`、`:253` | ADR-091 §2 表格补三行（① 标注「参数追加，源兼容性破坏 ⇒ 本仓同批改完全部调用点」；③ 标注「trait 方法有默认实现 ⇒ 加法兼容」）；`check-contract-compat.sh` L2 只按文件面判定，不会替你发现这类漏登 |
| F3 | 低（文档） | ADR-091 §3 标题写「**行为变化 4 处**（用户可见）」，只列 /model、MCP 降级、Lane C 记忆、进程树；Release Note §1 列 6 条（多出 banner 重做 + 退出清理 socket）；Release Note §6 风险表又写「**五处**行为变化（§1 用户可见变化 1–6）」——括号里是 1–6、前面写五处，自相矛盾 | `adr-091…:48`（4 处）vs `release-0.12.4.md:58-72`（6 条）vs `release-0.12.4.md:148`（五处） | ADR-091 §3 改为「行为变化 6 处」并补 banner 与退出清理两条（它们是本批最直观的用户可见变化，缺了反而没登记）；Release Note `:148` 的「五处」改「六处」 |
| F4 | 低（代码） | `tui_signal::install()` 先 `INSTALLED.swap(true)` 再尝试 `spawn`：若首次 `spawn` 失败（返回 `false`），后续任何调用都早退返回 `true`，**报告「已安装」而实际没有信号线程**。注释说「失败不阻塞 TUI、由下次启动清扫兜底」，行为可接受，但返回值语义与调用方期望相反 | `crates/cli/src/tui_signal.rs:92-102`（`swap` 在 `install_with` 之前）；单测 `install_is_idempotent`（`:201-206`）只覆盖成功路径 | 把 `swap(true)` 挪到判定结果之后（`if spawn.is_err() { INSTALLED.store(false, …) }`），或改返回 `Result` 并把「已安装」与「本次安装失败」区分开 |
| F5 | 低（代码/文档） | `tui_signal.rs` 用 `tokio::signal::unix::*` 但**没有 `#[cfg(unix)]` 门**，而 ADR-089 §5.6 写「只在 macOS / Linux 目标编译」。现状=非 Unix 目标会在 `pub mod tui_signal;` 处编译失败（fail-loud），但这不是「按目标编译」而是「整体编不过」 | `crates/cli/src/tui_signal.rs:136-140`（无 cfg）；`crates/cli/src/lib.rs:27` `pub mod tui_signal;`；同仓既有写法有 `#[cfg(unix)]`（`crates/cli/src/intercom.rs:346`、`init.rs:463`） | 要么加 `#[cfg(unix)]` + 非 Unix 的空实现（行为与 ADR 一致），要么把 ADR-089 §5.6 的措辞改成「非 Unix 目标直接编译失败（有意 fail-loud）」 |
| F6 | 低（行为边界） | TUI 的 MCP 降级把 **`mcp.json` 解析失败**也一起吃成「降级继续」：`build_mcp_pool` 对读/解析错误同样返回 `Err`，`cmd_tui` 现在对任何 `Err` 都打警告并继续（`-p` 面仍 fail-closed 是对的）。用户配置坏了而不是「握手慢」，也被降级掉 | `crates/cli/src/main.rs:2397-2408`（`Err(e) => eprintln!(McpStartupDegraded); None`）；`crates/cli/src/main.rs:664-669`（`mcp.json` 读/解析失败走 `map_err` ⇒ `Err`）；i18n 文案已自认「修好 mcp.json 或重启后可恢复」（`crates/core/src/i18n/messages.rs:2511-2515`） | 可选：拆分「配置非法 ⇒ fail-loud」与「server 握手失败 ⇒ 降级」两类错误；若维持现状，把这条写进 Release Note §6 诚实边界 |
| F7 | 极低（注释/文案） | 代码注释里两处陈旧引用：`tui_banner.rs:4` 与 `scripts/gen-brand-banner.mjs:9` 仍写 `tui_banner_art.rs`（实际产物是 `.inc`，见 `tui_banner.rs:30` `include!("tui_banner_art.inc")`）；`tui_banner.rs:299` 测试注释写 `cols < 74`，实际常量是 `MIN_COLS_FOR_BIG = 80`（`:51`） | 上述 3 个行号；`ls crates/cli/src/tui_banner_art*` 只有 `.inc` | 顺手改 3 处字符串 |

## 逐项核查（6 项）

### 1. Release Note §1「用户可见变化」6 条 vs 代码

| # | 声称 | 代码证据 | 结论 |
| --- | --- | --- | --- |
| 1 | `/model` 无会话时自动建会话，全局 config 不动 | `crates/cli/src/tui_session.rs:6052` `apply_session_model_for_tui`；先校验模型名 `:6082`（先于建会话）、再 `create_session_in(…, Some(scope))` `:6085`、写 `session_cell` `:6088-6090`、只写会话行 `:6097`（`apply_session_model` → `set_model_override` `:6025`）；调用点三处已替换 `:8650` / `:9474` / `:11363`（picker / `/model <name>` / 另一入口）；`auto` 仍走全局臂 `:6061-6063` | 一致 |
| 2 | MCP 启动失败不再挡 TUI，`-p` 面仍 fail-closed | `crates/cli/src/main.rs:2397-2408`（TUI：`Err(e) => print McpStartupDegraded`、`None`、继续）；`:1101-1116`（`-p` / rpc：`std::process::exit(1)`，`exit(1)` 在 `:1115`）；文案 `crates/core/src/i18n/messages.rs:2511`（三语齐） | 一致（附带 F6 的边界说明） |
| 3 | Lane C 的 `a` 记忆跨轮（完整命令文本粒度） | `crates/cli/src/main.rs:2474`（会话级 `Arc<Mutex<HashSet<String>>>`）→ `:2520` 传入 `run_tui_round` → `run.rs:736` `RunOverrides.lane_c_allowed` → `run.rs:3938/4075/4680` 下传 → `run.rs:5869` 形参 → `run.rs:5993-6013` 三臂都走 `ApprovalStack::new_with_lane_c_allowed(lane_c_allowed.cloned())`；`approval.rs:872` builder / `:1075` 构造 / `:1108-1112` 注入；粒度在 `approval.rs:986-990`（`s.insert(command.to_string())`，完整命令文本）；测试 `approval.rs:2655-2722` 双断言（跨轮命中 + `new()` 不跨轮） | 一致 |
| 4 | banner 22×11 半块字符 + 三色 + 三条降级 + `--resume`/`-c` 不打 | 像素网格 `crates/cli/src/tui_banner_art.inc:8-31`（脚本核对：22 行 × 每行 22 列）；半块压行 `tui_banner.rs:114-134`（`step_by(2)` ⇒ 11 行）；`▀/▄/█` `:84-110`；三色深/浅档 `:32-42`、`region_color` `:62-75`；降级①无色 `:88-96`（`color=false` 分支）、②Apple Terminal `:147-152` + `:178`、③矮/窄 `:45`/`:51`（`20`/`80`）+ `:178` 回落 `logo_small_ascii` `:140-142`；生产入口 `:215`；调用点 `tui_session.rs:6579-6589`（条件 `session_cell.is_none()` ⇒ `--resume`/`-c` 预置会话时不打）；`node scripts/gen-brand-banner.mjs --check` → `BANNER CHECK OK` | 一致（注释陈旧见 F7） |
| 5 | 进程树保留最新、溢出标记置顶、上限 5/15 不变 | `crates/shell-tui/src/status_area.rs:479` `let budget = cap - 1;` + `:480` `flat.len().saturating_sub(budget)`（取尾窗口）；`:506-514` 标记 push 在最前；`:516-521` 窗口起点非组首时补组表头；行数上限 `:29` `MAX_LINES = 5` / `:32` `MAX_LINES_EXPANDED = 15`（本批未改）；测试 `:1159-1180` 断言首行 `… 还有 8 项`、child-9 可见、child-0/3 被隐藏 | 一致 |
| 6 | SIGTERM/SIGHUP 走正常收尾 + 启动清扫 stale socket | `crates/cli/src/main.rs:2623` `tui_signal::install()`；旗标 `crates/cli/src/tui_signal.rs:49-86`（`AtomicBool` + `SeqCst`）；`signal_thread` 监听 SIGTERM/SIGHUP/SIGINT `:115-132`、`register_signals` `:135-144`、`select!` `:155-161`；主循环每帧查询 `tui_session.rs:7212` `if backend.shutdown_requested() { break 'outer; }`（`TermBackend::shutdown_requested` `:253` 委托全局旗标）；收尾走 `:2645` `ic.stop()`（`crates/cli/src/intercom.rs:206-218`：`unregister_self` + 删 socket）；启动清扫 `main.rs:2098-2108` → `crates/runtime/src/intercom.rs:145-164`（只删 `tui-*.sock` 且探活为死） | 一致（返回值语义见 F4、跨平台见 F5） |

### 2. 数字准确性

| 项 | Release Note / ADR 声称 | 实测 | 结论 |
| --- | --- | --- | --- |
| 本批合计 | 63 文件 / +4100 −156 | `git diff --numstat ee0ed5a..ae620b5` ⇒ 63 / +4100 −156 | ✅ |
| `crates/` | 41 / +2428 −144 | 41 / 2428 / 144 | ✅ |
| `scripts/` | 6 / +498 −10 | 6 / 498 / 10 | ✅ |
| `docs/` | 16 / +1174 −2 | 16 / 1174 / 2 | ✅ |
| 三分项相加 | = 63 / +4100 −156 | 41+6+16=63；2428+498+1174=4100；144+10+2=156；`other` 桶为空（0 文件） | ✅ |
| `v0.12.3..ae620b5` | 64 文件 / +4139 −159 | 64 / +4139 −159 | ✅ |
| 笔数 | 20 笔（`ee0ed5a..ae620b5`）、`v0.12.3..HEAD` 23 笔 | `git rev-list --count` = 20 / 23 | ✅ |
| ADR-091 `EXTRA_MODULES` 长度 | **3 → 13** | 基线 `[&str; 2]` → 现 `[&str; 13]` | ❌ 见 F1 |

### 3. ADR-091 公开面登记 vs 实际新增 pub 项

命令：`git diff ee0ed5a..ae620b5 -- 'crates/**/*.rs' | grep -E '^\+.*pub (fn|struct|enum|const|mod|type|trait)'`（另补查 `pub const NAME` 与 `pub fn` 签名变化）

已登记 ✅：`pub mod tui_signal`（`crates/cli/src/lib.rs:27`）、`pub mod io_transient`（`crates/core/src/lib.rs:19`）、`RunOverrides.lane_c_allowed`（`run.rs:736`）、`BlastRadiusGate::with_lane_c_allowed`（`approval.rs:872`）、`ApprovalStack::new_with_lane_c_allowed`（`approval.rs:1075`）、`EXTRA_MODULES` 长度变化（`lib.rs:65`，数值错见 F1）。
另已核：`tui_banner.rs` 确为私有模块（`tui_session.rs:29` `mod tui_banner;`）；三份 `test_support` 均为 `#[cfg(test)]`（`crates/cli/src/lib.rs:35`、`core/src/lib.rs:35`、`runtime/src/lib.rs:51`）。

漏登（见 F2）：`run_once_with_prompt` 签名追加参数（`run.rs:5869`，顶层参数 30→31）、core 各模块新增 `pub const NAME`（10 文件）、`TermBackend` 两个新 trait 方法（`tui_session.rs:245`/`:253`）。
细节：ADR-091 把 `ShutdownFlag::reset` 列为公开项，但它带 `#[cfg(test)]`（`tui_signal.rs:70`）⇒ 不进发布二进制，建议注明。

### 4. 安全

- **tar 守卫未被削弱**：`crates/runtime/src/installer.rs` 本批只改 2 行（`git diff --stat` ⇒ `1 file changed, 2 insertions(+), 1 deletion(-)`），全在 `#[cfg(test)]` 内（`use crate::test_support::accept_with_retry;` 与 4 处夹具 `accept()` 换 `accept_with_retry`）。守卫本体与调用点未动：`check_tar_entry_names` 定义 `installer.rs:737-759`（拒绝对路径 / 盘符 / `..` 段）、调用 `installer.rs:866`（解包前 `tar -tzf` 名单检查），`run_tar_with`（`-xzf -C dest`）`:682-688` 未变，`TAR_TIMEOUT_SECS` 有界等待 `:588-679` 未变。基线同形：`git show ee0ed5a:crates/runtime/src/installer.rs` 第 866 行逐字相同。
- **`tui_signal.rs` 无 unsafe、无数据竞态**：全仓 diff 新增 `unsafe` 命中 0（唯一命中是注释 `//! # 做法（不引入新依赖、不需要 unsafe）`）；本文件 0 处 `unsafe`。并发原语只用 `AtomicBool`（`SeqCst` 读/写/交换，`:52-86`）与 `std::thread::Builder::spawn`；信号线程只置旗标、不碰终端与文件（`mark_on_signal` `:165-168`），清理全部回到主循环单路径 ⇒ 无跨线程写 stdout / 无 Drop 竞态。仅 `install()` 的 `swap` 早于 `spawn` 属逻辑瑕疵（F4），不是内存/并发安全缺陷。

### 5. 断言是否被删除或弱化（R3）

- 全 diff 中形如 `^-.*assert` 的行数 = **0**（`git diff ee0ed5a..ae620b5 | grep -c '^-.*assert'` ⇒ 0）；被删的 `#[test]` 数 = **0**；新增 `#[ignore]` = **0**。
- 逐条看被改写的断言：`crates/shell-tui/src/status_area.rs:1159-1180` 只改了 `assert!` 的**断言体**（`assert!(` 本身保留为上下文），旧断「首行是会话组表头 / 任意行含 `…`」→ 新断「首行是溢出标记且含 `还有 8 项` / 第二行是组表头 / 最新子节点可见 / 最旧两个不可见」= **更强**。
- `crates/cli/src/tui_banner.rs`、`tui_session.rs` 相关测试均为新增（半块字符、三色 SGR、无色零 ESC、20/19 行与 80/79 列边界、Apple Terminal、banner 进文档管线）。
- `583500a` 给 `s2_exit_gate_blocks_quit_until_handoff_written`（`tui_session.rs:26692`）加 `test_lock_globals()` 是**补强**（消 lang 全局 flake），未删断言。
- 夹具侧 `accept().expect("accept")` → `accept_with_retry(…)` 保持 `expect` 语义（失败仍 panic），`if let Ok(..)` → `if let Some(..)` 同样语义，非弱化。
- 结论：**未发现任何被删除或弱化的断言**。

### 6. 文档承诺但代码不存在的标识符

| 标识符 | 出处 | 代码核对 | 结论 |
| --- | --- | --- | --- |
| `apply_session_model_for_tui` | `release-0.12.4.md:149` | `tui_session.rs:6052` | ✅ 存在 |
| `McpStartupDegraded` | `release-0.12.4.md:149`、`adr-091:53`、`adr-091:67` | `main.rs:2402`；`messages.rs:2511`（三语） | ✅ 存在 |
| `TuiBannerHint` | `adr-091:67` | `messages.rs:6264`（三语） | ✅ 存在 |
| `tui_signal` / `ShutdownFlag` / `new`·`request`·`requested`·`reset` / `shutdown_requested` / `install` | `adr-091:36` | `tui_signal.rs:49,54,59,65,71,84,92`（`reset` 为 `#[cfg(test)]`） | ✅ 存在（`reset` 仅测试） |
| `io_transient` / `NAME` / `is_transient_fd_exhaustion` | `adr-091:37` | `io_transient.rs:19,26` | ✅ 存在 |
| `RunOverrides.lane_c_allowed` | `adr-091:38` | `run.rs:736` | ✅ 存在（`Default = None`，`#[derive(Default)]` `:658`） |
| `BlastRadiusGate::with_lane_c_allowed` / `ApprovalStack::new_with_lane_c_allowed` | `adr-091:39-40` | `approval.rs:872`（`#[must_use]`）、`:1075` | ✅ 存在 |
| `EXTRA_MODULES`（13 项） | `adr-091:41`、`adr-087` | `core/src/lib.rs:65-79`（13 项，逐项与 `pub const NAME` 对齐） | ✅ 存在（长度基数写错见 F1） |
| `GATE_FD_MIN=4096` | `adr-091:57` | `scripts/gate.sh:119` | ✅ 存在 |
| `--allow-untracked-sources` | `adr-091:60` | `scripts/sync-standard.sh:25,58` | ✅ 存在 |
| `target/neg-failures/` | `adr-091:58` | `scripts/negative-tests.sh:186,191` | ✅ 存在 |
| `scripts/gen-brand-banner.mjs` | `adr-091:61` | 文件存在；`--check` 实跑 → `BANNER CHECK OK` | ✅ 存在且自洽 |
| `DOCS_VERSION` 仍 2 / `*.proto` 0 改动 / `docs/user/**` 未改 | `adr-091:65` | `crates/cli/src/user_docs.rs:30` = 2；`git diff --name-only ee0ed5a..ae620b5 -- '*.proto'` 为空；`docs/user` 无 diff | ✅ 一致 |
| `i18n 新增 2 键` | `adr-091:67` | `git diff … messages.rs` 新增 `McpStartupDegraded`、`TuiBannerHint` 两键 | ✅ 一致 |
| 版本号 / `Cargo.lock` 六成员 | `adr-091:34`、§5 规则 `z` 段 | `Cargo.toml:17` = 0.12.4；`Cargo.lock` 六个 `soxbot-*` 均 0.12.4（`1206/1220/1239/1243/1251/1267` 行区） | ✅ 一致 |

## 已核对无误清单

1. Release Note §1 六条用户可见变化，逐条有 `文件:行号` 支持，无一条空头承诺。
2. 本批统计（63 / +4100 −156）与逐面（41/+2428/−144、6/+498/−10、16/+1174/−2）**完全吻合**，三分项与合计自洽，无第四桶文件。
3. `v0.12.3..ae620b5` 的 64 / +4139 −159 与 `v0.12.3..HEAD` 23 笔（3 笔属 0.12.3 收口）自洽（`ee0ed5a` 确为 0.12.3 台账提交）。
4. ADR-091 表格中 6 项公开面**全部真实存在**，位置/类型/`#[must_use]` 描述正确（仅漏登见 F2、数值见 F1）。
5. `crates/runtime/src/installer.rs` 的 tar 名单守卫（`check_tar_entry_names` + 解包前调用）本批零改动，只动了 `#[cfg(test)]` 夹具。
6. `crates/cli/src/tui_signal.rs` 零 `unsafe`、零跨线程终端写入、清理只剩一条路径。
7. 断言零删除/零弱化；无新增 `#[ignore]`；被改写的断言更强。
8. 文档提到的全部 Rust 标识符、脚本旗标、i18n 键、生成器脚本均能在代码里 grep 到并实际被引用。
9. 品牌规范例外留痕到位：`docs/design/brand/brand-spec.md` §3.1 增「界面态例外」注记并指向 ADR-088（静态标记单色规则未改）。
10. `tui_banner_art.inc` 几何与生成器自洽（`node scripts/gen-brand-banner.mjs --check` 实跑通过；22 行 × 22 列解析核对通过）。

## 未能机械验证的部分（诚实边界）

1. 按评审指令**未运行** `cargo test` / `bash scripts/gate.sh all` / `bash scripts/release-gate.sh`，故门禁结果（round 2 `passed=5 failed=0 not_implemented=0 manual=1`）与覆盖率数字仅按 Release Note 记录采信，未独立复跑。
2. `s2_exit_gate` lang-lock flake 的「5/5 全绿」结论同理未复跑，只核了修复本身（`tui_session.rs:26692-26698` 确实加了 `test_lock_globals()`）。
3. banner 在真实终端（macOS Terminal / iTerm）的观感（半块字符行间缝隙、三色对比度）只能人眼看，本次只看代码与测试断言。
4. 「MCP 首次慢 ⇒ 进不去 TUI」的根因仍是文档自认的强证据推断（未在业主机器端到端复现），评审未改变这一判断。
