# Backlog — Lane C 由硬拒改为可放行（`plan-lane-c-option` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-lane-c-option.md`
- 确认日期：2026-07-19
- 状态：in_progress

## 1. 范围摘要

- Goal: Lane C 操作不再被代码写死拒绝；有交互面时一律给出「放行 / 拒绝」选项，bypass 档直接放行，无交互面保持硬拒。
- Acceptance criteria: 见计划稿 AC-1 至 AC-6。
- Out of scope: Lane A / Lane B 行为；非 bash 工具的审批；缺省档位（仍为 bypass）。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | 删除 `laneCConfirm` 配置键：配置文件残留该键被忽略并提示一行，不报错；「写该键判 Lane C」规则随之移除 | — | `cargo test -p soxbot-runtime config` 中 laneCConfirm 相关用例改写为「残留键忽略」；`blast_radius.rs` 的 `t_lcc_4_*` 五个用例删除，`cargo test lane_c` 绿 | `crates/runtime/src/config.rs`、`crates/runtime/src/error.rs`、`crates/core/src/tools/blast_radius.rs`、`crates/core/src/i18n/messages.rs` | M | done |
| S2 | 交互档（`ask` / `auto` / `strict`）命中 L1–L6 时弹确认框：`y` 放行本条、`n` 拒绝、`a` 放行并按完整命令文本记住本条；非交互面仍硬拒 | S1 | `approval.rs` 新增用例：三档各弹一次；`a` 后同命令不再问、不同命令仍问；`deny-bash` 与无 TTY 硬拒；`cargo test -p soxbot-core approval` 绿 | `crates/core/src/tools/approval.rs`、`crates/core/src/tools/blast_radius.rs`、`crates/core/src/i18n/messages.rs` | M | todo |
| S3 | 命令替换体内含 Lane C 命令时弹同一确认框，框内展示原始完整命令并附一行「含命令替换，执行结果取决于 `…` 内的输出」 | S2 | `approval.rs` 新增用例：`echo $(git push origin --delete x)` 弹框且文案含替换提示；`t_lcc_7_1` 改为断言询问而非硬拒 | `crates/core/src/tools/approval.rs`、`crates/core/src/i18n/messages.rs` | S | todo |
| S4 | `bypass` 档下 Lane C 直接放行；`/policy` 视图与帮助文本明示「bypass = 含难逆操作在内全部放行」 | S2 | `approval.rs` 用例：bypass 下 `rm -rf /tmp/x` 得 `Allow`；`messages.rs` 的 `TuiPolicyView` 三语文案更新且有断言 | `crates/core/src/tools/approval.rs`、`crates/core/src/i18n/messages.rs`、`crates/runtime/src/run.rs` | S | todo |
| S5 | ADR 与文档同步：新 ADR 记录本次裁决（取代 ADR-052 的「Lane C 不开道」与 ADR-059 的配置键），`run.rs` 注释、`fastlane.md` 记账 | S1, S3, S4 | `docs/design/decisions/` 新增 ADR 并在 README 登记；ADR-052 / ADR-059 标注被取代；`bash scripts/gate.sh standard` rc=0 | `docs/design/decisions/`、`crates/runtime/src/run.rs`、`docs/tasks/fastlane.md` | S | todo |

> 纪律（to-backlog §1–§2）：
> - 每条切片独立可演示、独立可验收，大小适配单个上下文窗口；
> - `blocked_by` 只写**真实前置**，无边即并行可派（fanout 时排除有边的条目）；
> - **宽面重构例外**：无法切片的全局改动走 expand→contract，记为单条任务并注明序列。

## 3. 关键路径与并行度

- 关键路径：S1 → S2 → S3 / S4 → S5
- 可并行：S3 与 S4（互不依赖，均只前置 S2）

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| | | | | | |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
> 升格 Issue 的条件（发布批次 / Epic / 业主明示）见 AGENTS.md §4 R4/R6；发布批次 Release Note 引用本表 id。
