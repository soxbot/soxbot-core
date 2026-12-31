# ADR-166：清理 3 处过期的数字事实（命令数 / schema 版本）

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=1`，`gates=ci-check,doc-flags`）
- 状态：accepted

## 1. 背景

第八轮自查，换一个维度：**文档里的「数字事实」**。前几批清的是「名称 / 路径 / 索引 / 未实现声明」，
数字类（「44 命令」「DDL（v2）」）没扫过。数字过期的特征是：**代码改了、文档的数字没跟着改**。

## 2. 本批处置（3 处）

| # | 位置 | 旧 | 实测 |
| --- | --- | --- | --- |
| ① | `docs/research/agent-orchestration-patterns.md:61` | 「**44 命令**（shell-tui/slash.rs COMMANDS）」 | `COMMANDS: [&str; 53]`（**53**）；同文件 `:94` 的「需先盘点 44 命令」同步改 53 |
| ② | `docs/schema/README.md` | 「`database/sessions.md`：会话索引库 DDL（**v2**）+ `cwd` 工作区作用域」 | `CURRENT_DB_SCHEMA_VERSION = 5`（v2→v5 经 #230 两表 + #233 tombstone）；改为「**v5**，含 `cwd`、`project_memory`/`session_bindings`、`session_tombstones`」 |

（②是 `contract_check=1` 的原因：`docs/schema/**` 属契约敏感面，故本篇同提交。）

## 3. 核对后保留（准确，不动）

| 位置 | 为何准确 |
| --- | --- |
| `docs/design/product/cli-surface.md:5`「**23 个斜杠命令**」 | 那说的是**实测 pi agent** 的 CLI 面（事实基准），不是本仓 |
| `adr-051:24`「`COMMANDS` 补全表 44 → 46」 | **历史变更记录**（当时的数字），改它就失真 |
| `docs/design/product/roles.md:79`「默认 **14** 个工具，开启后 15 个」 | 实测 `TOOL_TABLE` 14 项 + `agent::delegate` 条件注入 1 项 ⇒ 一致 |
| `docs/design/product/core-usage.md:60`「上限 `retryMaxAttempts`（缺省 **10**）」 | 与 `runtime/config.rs` 缺省一致 |
| 所有 `docs/tasks/**` 里的版本/数字 | 台账是历史流水，不做回填 |

## 4. 验证

| 命令 | 结果 |
| --- | --- |
| `bash scripts/check-doc-flags.sh` | 三判据全绿（旗标 0 · ADR 165/165 · 断链 0），.md=287 |
| `bash scripts/classify-change.sh` | `files=2 track=light contract_check=1 gates=ci-check,doc-flags` |
| `bash scripts/gate.sh ci-check` | PASS |

## 5. 边界

- **数字类无法机械守卫**：文档里的「N 命令 / 版本 vN / N 个工具」没有统一的「从代码派生」通道；
  本轮是**人工对账**（拿 `grep` 出的数字与 `COMMANDS` / `CURRENT_DB_SCHEMA_VERSION` / `TOOL_TABLE`
  逐条比）。要机械判需要给每个数字定「真源表达式」，成本高于收益。
- 本轮只扫了 `docs/design/`、`docs/schema/`、`docs/research/`；`docs/tasks/**`（台账）与
  `docs/user/**`（用户手册，另有一套）不在扫描面。
- 在这 3 处之外的数字，我**无法断言已清零**——只证明这几处是过期且已修。
