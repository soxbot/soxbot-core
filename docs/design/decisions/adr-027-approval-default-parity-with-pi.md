# ADR-027：审批缺省姿态——**对齐 pi**（缺省不逐条审批）

- **状态**：accepted（2026-10-08，业主裁定「对齐 PI」）
- **归属**：业主实测回流续（先修桥见 [ADR-026](adr-026-approval-bridge-session-scope.md)，再定**缺省姿态**）
- **上游**：pi `docs/security.md`（"it does not ask for approval before every tool call"）、
  `docs/design/e2e-walkthrough.md` §4.12（审批三选一）、`crates/core/src/tools/approval.rs`

## 1. 背景

业主实测：「我们现在是每个工具都要审核？」。ADR-026 修掉了两个**实现缺陷**（`a` 只管一轮、
第 2 次提问静默代拒），但**缺省姿态本身**仍是「逐条问 bash」——这不是 pi 的行为。业主裁定：**对齐 pi**。

## 2. pi 的实际口径（实测读源码/文档）

1. pi **不对每次工具调用征求批准**（`docs/security.md` 首句明文）；
2. pi 唯一的闸门是**项目信任**：进入含项目本地配置/扩展的目录时问**一次**「是否加载项目本地文件」，
   由 `--approve` / `defaultProjectTrust` / `/trust` 控制——不是逐命令审批；
3. pi 的 `-a/--approve` 含义是「信任该项目本地文件」，**不是**「bash 自动放行」。

## 3. 决策

1. **配置三态**：`approval.mode` = `auto` | `ask` | `deny-bash`，**缺省 `auto`**（= 不逐条审批）。
   - `auto`：bash 自动放行（对齐 pi）；`ask`：交互逐条 `y`/`a`/`n`（**显式选择**才有）；
     `deny-bash`：一律拒绝（最严；agent 须换方案或如实上报）。
   - 迁移：键名不变，老值 `ask` / `deny-bash` 仍合法 ⇒ **老 config 不会被静默改语义**；
     只有**未写该键**的新建 config 会拿到 `auto`。业主既有 config 由业主决定（本次已按裁定改为 `auto`）。
2. **TUI 面**：策略由 `config.approval.mode` 决定（`main.rs` → `TuiInfo.approval_policy`）；
   **只有 `ask` 才装 `on_ask` 桥**（`y`/`a`/`n` + 台账 + 交付契约第 3 项仍在），
   `auto` / `deny-bash` 走无桥路径。
3. **`-p` 非交互面**：旗标链 `--approval-policy` > `-a/--approve` > `--no-approve` > **缺省 `auto`**。
   严格模式必须**显式**给出：`--no-approve` 或 `--approval-policy deny`。
4. **旧口径改判（明说）**：§4.12 曾定「`-p` 缺省 `deny-bash`」（Issue-3 F3），
   现由业主改判为「缺省 `auto`」；TC-AC5-4 的旧期望随之改判为「**显式** deny 才 DenyBash」。
   交付契约第 3 项（拒绝台账）语义不变，只是缺省下不再产生拒绝。
5. **删除与缺省姿态冲突的死代码**：`approval_mode_from_flags()`、`ApprovalStack::from_flags()`
   （无生产调用、语义与 `policy_from_flags` 重复）已删；`policy_from_flags` 是唯一真相源。

## 4. 风险与回退（不得淡化）

- bash **无路径沙箱**，审批曾是它唯一的闸门（§4.6）。缺省不问 ⇒ agent 可在**本账号权限内**执行任意命令。
- 回退开关（任选一）：`~/.soxbot/config.json` 的 `approval.mode = "deny-bash"`（TUI 面）；
  `-p` 加 `--no-approve`（或 `--approval-policy deny`）。
- 本仓**仍不实现** pi 的「项目信任」面（本仓无「项目本地可执行配置」概念）⇒ **pi 的闸门在本仓无对应物**，
  这是**登记在案的差异**，不是遗漏。

## 5. 落地

| 面 | 位置 |
| --- | --- |
| 三态 + 缺省 + 映射 | `runtime::config::ApprovalMode`（`Auto`/`Ask`/`DenyBash` + `to_policy()`），样例与 schema 同步 |
| 旗标链 | `core::tools::approval::policy_from_flags(explicit, auto, no_approve)`（缺省 `AutoApprove`） |
| 文案 | `ApprovalMode::label()`（auto = 「bash 自动允许（缺省，对齐 pi；-a 显式同义）」，deny = 「bash 一律拒绝（--no-approve / --approval-policy deny）」） |
| TUI 接线 | `main.rs`：`approval_policy = config.approval.mode.to_policy()`，`on_ask` 仅 `ask` 时给；`TuiInfo.approval_policy` → `run_tui` 传入 runner |
| CLI | `args.rs`：`policy_from_flags(..., no_approve)`（去掉 `non_interactive` 参数） |

## 6. 验收

| # | 断言 | 测试 |
| --- | --- | --- |
| A1 | 缺省（不给旗标）⇒ `auto` | `approval::tests::tc_a4_1_policy_from_flags_cascade` |
| A2 | `--no-approve` ⇒ deny；显式 > `-a` > `--no-approve` 级联与告警不变 | 同上 |
| A3 | `approval.mode` 三态解析 + `to_policy()` 映射 | `config::tests::approval_mode_maps_to_policy_and_default_is_auto` |
| A4 | `-p` 无审批旗标 ⇒ `Auto`（5 处期望更新） | `args::tests::primary_paths_parse` 等 |
| A5 | 策略原样入 runner；`auto` 档**不给桥**、**不出现审批态** | `tui_session::tests::approval_policy_reaches_runner_and_auto_has_no_bridge` |
| A6 | `ask` 档桥与台账不退化 | `ask_bridge_*`、`tc_ac5_*` 全绿 |
| A7 | 真机（release + 真实模型 + pty）：缺省 `auto` 跑 bash **不弹窗**、契约上屏、journal 无审批事件 | 2026-10-08 实测：`LONGMARK…` 180 字符命令 exit 0；`等待审批` 0 次 |
| A8 | 真机：`ask` 档弹窗（选项独占一行、`a` 可见）⇒ 按 `a` ⇒ 回显「不再提问」；**换一条用户消息不再弹**且命令仍执行 | 同上实测：第 2 条 `等待审批` 0 次、bash 再跑一次、journal「拒绝」0 |

> **真机验证脚本**：`/tmp/appr_v3.py`（pty + 真实 provider；原始输出 `/tmp/v3_ask.raw`）。
> **顺带修正两处失真文案**（实测回流）：① 基座提示与 bash 工具描述都宣称「（每次执行前）需审批」，
> 缺省已不问 ⇒ 会让模型自己复述审批流程（实测出现过）；② 审批提示把 `y/a/n` 排在长命令之后 ⇒
> 选项被挤出屏幕（用户看不到 `a`）⇒ 改「选项独占一行」并统一到 `shell_tui::approval::approval_prompt_line`。

## 7. 未决

- pi 的「项目信任」面是否补（本仓无对应概念）——未立项；
- TUI 内 `/approval`（`auto` / `ask` / `deny-bash`）热切（便于中途改主意）——未实现，按需另立。
