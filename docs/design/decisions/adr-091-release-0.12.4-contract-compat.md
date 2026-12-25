# ADR-091：0.12.4 发布批次的契约兼容说明

- 状态：Accepted（2026-12-25）
- 关联：`docs/tasks/release-0.12.4.md`、ADR-081 ~ ADR-090（本批逐条决定）、ADR-076（0.12.3 同形说明）

## 背景

0.12.4 是 `z` 段补丁版：相对 `v0.12.3` 共 **20 笔**，含四类内容——
① 业主报的四个 bug 修复（`/model` 无会话、MCP 启动挡住 TUI、启动 banner、Lane C 会话级记忆）；
② 门禁/夹具加固（fd 预算、accept 重试六轮、i18n 扫描面、负例留痕与失败现场）；
③ 启动 banner 重做（大号半块字符 + 三色 + 降级）；
④ 退出信号处理 + 启动清扫、状态区进程树保留最新行。

## 批次范围

`git log --oneline v0.12.3..HEAD` 共 23 笔，其中 3 笔（`c851de4` 合并、`339b901`、`ee0ed5a`）
属于 **0.12.3 收口**，不是本批改动。**本批 = 20 笔**（`ee0ed5a..ae620b5`）：

| 面 | 文件 | 行 |
| --- | --- | --- |
| 本批 20 笔合计 | **63** | **+4100 −156** |
| 仅 `crates/` | 41 | +2428 −144 |
| 仅 `scripts/` | 6 | +498 −10 |
| 仅 `docs/` | 16 | +1174 −2 |

（三项相加 = 63 文件 / +4100 −156，与首行一致。数字是 `ee0ed5a..ae620b5` 的实测；
随 HEAD 前进（加 ADR/Release Note）会变，**范围归属不依赖数字**，依据是逐笔 `git show --stat`。）

## 契约面清单

1. **版本号**：`workspace.package.version` 0.12.3 → 0.12.4；`Cargo.lock` 六个 workspace 成员同步。
   段位 = `z`（缺陷修复，无新能力面）。

2. **新增公开项**（只增不改）：

   | 项 | 位置 | 说明 |
   | --- | --- | --- |
   | `pub mod tui_signal` | `crates/cli/src/lib.rs` | `ShutdownFlag`（`new/request/requested/reset`）、`shutdown_requested()`、`install()` |
   | `pub mod io_transient` | `crates/core/src/lib.rs` | `NAME`、`is_transient_fd_exhaustion(&io::Error) -> bool` |
   | `RunOverrides.lane_c_allowed` | `crates/runtime/src/run.rs` | `Option<Arc<Mutex<HashSet<String>>>>`，新字段（`Default` 为 `None`） |
   | `BlastRadiusGate::with_lane_c_allowed` | `crates/core/src/tools/approval.rs` | `#[must_use]` builder |
   | `ApprovalStack::new_with_lane_c_allowed` | 同上 | 与原 `new` 同构 + 注入共享集合 |
   | `EXTRA_MODULES` 长度 **2 → 13** | `crates/core/src/lib.rs` | `pub const` 签名变化（补登 10 个既有模块 + 新 `io_transient`；评审 F1 改正：原写 3→13 有误） |

   `crates/cli/src/tui_banner.rs` 是**私有模块**（`tui_session.rs:29` 的 `mod tui_banner;`），
   不构成公开面；`test_support` 三份均为 `#[cfg(test)]`，不进发布二进制；
   `ShutdownFlag::reset` 亦为 `#[cfg(test)]`（`tui_signal.rs:70`），不进发布二进制。

   **补充登记（评审 F2 补漏）**，以下三类公开面变化同样在本批发生：

   | 项 | 位置 | 说明 |
   | --- | --- | --- |
   | `pub fn run_once_with_prompt` **参数追加** | `crates/runtime/src/run.rs:5869` | 顶层参数 30 → 31，新增 `lane_c_allowed: Option<&Arc<Mutex<HashSet<String>>>>` —— **这是既有公开函数的签名变化，不是「只增」**；本仓全部调用点同批改完（`crates/cli/src/main.rs`、`run_tui_round` 等），无外部调用方（crate 不对外发布） |
   | 10 个 core 模块新增 `pub const NAME` | `capabilities.rs:28`、`custom_commands.rs:17`、`encoding.rs:11`、`eval.rs:19`、`exposure.rs:21`、`hooks.rs:15`、`mcp.rs:10`、`mcp_config.rs:16`、`tasks/mod.rs:10`、`templates.rs:17`（另新模块 `io_transient.rs:19`） | 纯新增常量，无签名变化 |
   | `pub trait TermBackend` 新增 2 个方法 | `crates/cli/src/tui_session.rs:245`、`:253` | `shows_startup_banner` / `shutdown_requested`，**均有默认实现** ⇒ 加法兼容，既有实现无需改动 |

3. **行为变化 6 处**（用户可见；评审 F3 改正：原写 4 处，漏了 banner 重做与退出清理）：

   - **`/model` 无活跃会话时自动建会话**：旧行为 fail-loud 拒绝（`model switch requires an active
     session`）；新行为先校验模型名（非法仍拒绝且不留空会话），再按 `/new` 同一路径建会话并写模型。
     **隔离语义不变**：仍只写会话行，不碰全局 config。
   - **MCP 启动失败不再阻塞 TUI**：旧行为 `exit(1)`；新行为打印 `McpStartupDegraded` 警告后继续进入
     TUI（该组 MCP 工具本次跳过）。**`-p` 面仍 fail-closed 不变**。
   - **Lane C 的 `a`（本会话总是允许）真正跨轮**：旧行为记忆只在单轮有效（每轮新建 `ApprovalStack`）；
     新行为由调用方注入共享集合跨轮复用。粒度仍是**完整命令文本**（不变）。
   - **状态区进程树超出上限时保留最新**：旧行为保留最旧 N 条、`… 还有 N 项` 在末尾（最新被挤出）；
     新行为保留最后 N 条、标记在首行。行数上限（折叠 5 / 展开 15）不变。
   - **启动 banner 重做**（业主 2026-12 需求）：纯 ASCII 5 行小版 → **22 列 × 11 行半块字符**（`▀▄█`）
     + 三色（深/浅两档）+ 三条降级（`NO_COLOR` / Apple Terminal / 矮窄终端）。`--resume`、`-c`
     预置会话时不打。**例外**：三色与品牌规范 §3.1「标记永远单色」的冲突已由业主明示并在
     `docs/design/brand/brand-spec.md` §3.1 增「界面态例外」注记（ADR-088）。
   - **退出时清理 peer socket**：SIGTERM / SIGHUP 现在走与 `/quit` 相同的正常收尾路径（删
     `tui-<pid>.sock` + 注销 `sessions/active/*.json`）；TUI 启动时另清扫一次 stale socket
     （`cleanup_stale_peer_sockets`）。旧行为下这些只能靠 Drop，被 kill 时不执行，实测一台机器
     35 个 socket 里 23 个是孤儿（ADR-089）。

4. **判据面（`scripts/**`，不进二进制）**：`gate.sh` 入口提升 fd 软上限（`GATE_FD_MIN=4096`）；
   `negative-tests.sh` 编译缓存跨运行复用 + 失败现场保留（`target/neg-failures/`）；
   `check-i18n-hardcoded.py` 的 `target` 排除改为按相对 root 的路径分量（旧实现是子串匹配，
   root 在 `target/` 下时整棵受管面被判掉）；`sync-standard.sh` 新增 `--allow-untracked-sources`；
   新增 `scripts/gen-brand-banner.mjs`。

5. **无可逆面变化**：`*.proto` 改动数 **0**；`config.json` 无新键无改名；`docs/user/**` 未改
   （`DOCS_VERSION` 仍 2）；i18n 新增 2 键（`McpStartupDegraded`、`TuiBannerHint`，三语齐）。

## 诚实边界

- **banner 三色违反品牌规范 §3.1 的原文**（「标记永远单色」）：业主明示选三色，已在
  `docs/design/brand/brand-spec.md` §3.1 增「界面态例外」注记并指向 ADR-088；**静态标记
  （favicon / 页头 / 社交图 / 印刷）的单色规则一字未改**。
- **MCP 启动失败的根因是强证据推断**：代码里 `build_mcp_pool` 失败即 `exit(1)` 是确定性事实，
  且形态（首次慢 → 失败、第二次有缓存 → 成功）吻合，但未在业主机器上端到端复现。
- **`accept()` 瞬时 fd 耗尽的修复是「消除放大环节」**：真实 fd 需求不足（`ulimit -Sn` 124–140）
  时仍会失败（ADR-081 §3 有对照数据）；根因修复是 ADR-080 的入口侧提升。
- **`incoming()` 形态无机械守卫**（ADR-085）：将来新增 `incoming()` 用法按 `.accept()` 搜索仍会漏。
- **六份 `accept` 判据副本靠字面量断言一致**（ADR-086 已收归 `io_transient` 单点，仅
  `protocol/examples/loopback-server.rs` 因依赖白名单仍留内联副本）。

## 兼容性结论

- **无破坏性变更**：公开面只增不改；四处行为变化都是「把不合理限制去掉」或「不再因外部失败
  挡住房门」，无数据格式变化、无迁移。
- L1 满足；L2 = 本 ADR + ADR-081 ~ ADR-090。

## 验证

- 全量门禁 `gate.sh all`：`passed=11 failed=0 not_implemented=0`
- 契约兼容：`check-contract-compat.sh` rc=0
- 区域覆盖 94.05%（下限 94）；新增生产代码区域覆盖见 §3 发布门记录
