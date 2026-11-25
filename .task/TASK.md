# M2 任务包：三档审批模式 + fs 闸门挂点（Epic #196）

## 目标（≤5 条目）
1. `crates/core/src/tools/approval.rs`：新增 `ApprovalMode::Strict`（严格档：bash+net+fs 读写全需同意，fs 读支持会话级 always-allow 短路，复用 `InteractiveGate` 的 `PromptAnswer::AlwaysAllow + AtomicBool` 机制）；新增 `ApprovalMode::Auto`（auto 档：fs 读放行、fs 写/bepatch/edit 需同意、bash/net 维持 AutoApprove 现状）。**保留** `AutoApprove` 作为 bypass 兼容别名（label 改为 Bypass，行为不变）。
2. `crates/core/src/tools/fs_tools.rs` + `registry.rs`：`ApprovalGate` trait 增加 `approve_fs_read(&self, path)` / `approve_fs_write(&self, path)`（默认 Allow，不破坏现有 gate 实现）；`exec_fs_read`/`exec_fs_list`/`exec_fs_read_rich`/`exec_search_*`/`exec_git` 前咨询 `approve_fs_read`；`exec_fs_write`/`exec_fs_edit`/`exec_fs_patch` 前咨询 `approve_fs_write`。
3. `crates/runtime/src/run.rs` `ApprovalPolicy`：`parse()` 增加 `"strict"` 与 `"auto"` 两个新字面值映射（注意：现有 `"auto"` 已映射 AutoApprove——按业主裁定旧 `auto` 保留为 bypass 兼容名，所以 parse 里 `"auto"` 不变，新增 `"strict"`；`to_mode`/`from_mode` 同步覆盖新变体）。
4. TUI `/policy` slash 命令：真源在 `crates/shell-tui/src/slash.rs`（`COMMANDS` 表）+ `crates/cli/src/tui_session.rs` 分发；新增 `/policy <auto|strict|bypass>`，写 config `approval.mode` 热生效（参照 `/model` 的 config_ops 热生效先例）。字面值映射：`auto`→Auto 新档、`strict`→Strict、`bypass`→AutoApprove（兼容别名）。
5. 测试：每条新行为至少 1 条钉板（Strict 读放行+always-allow 短路 / Strict 写审批 / Auto 写需同意 / Auto 读放行 / bypass 别名行为不变）；i18n 三语键（Key 枚举 + 三语表，恒 zh 对齐 intercom 判例）。

## 约束
- 全部改动限 `crates/core/src/tools/`、`crates/runtime/src/run.rs`、`crates/cli/src/args.rs`（如需）、`crates/shell-tui/src/slash.rs`、`crates/cli/src/tui_session.rs`、i18n 表。
- **不碰** `crates/core/src/tools/sandbox.rs`（M3 领地）。
- 不碰 `docs/tasks/fastlane.md`（主会话收口时统一记账）。
- ASCII/全英文约束只约束 base prompt；代码注释可中文（仓库惯例）。
- base prompt v8（Data safety 段）已在 main，worktree 是从 `e5c4618` 切出的**旧基**——开工前先 `git merge main`（fast-forward 到 80c1e30）。

## 完成判据
- `cargo test -p soxbot-core tools:: -p soxbot-runtime -p soxbot-cli` 全绿
- `bash scripts/gate.sh unit` PASS
- 报告写入 `/Users/liangbo/Development/onedotnet/soxbot-m2/.task/REPORT.md`
