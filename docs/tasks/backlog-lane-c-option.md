# Backlog — Lane C 由硬拒改为可放行（`plan-lane-c-option` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-lane-c-option.md`
- 确认日期：2026-07-19
- 状态：done（S1–S5 全部落地；§5 遗留两项已于收口切片解决）

## 1. 范围摘要

- Goal: Lane C 操作不再被代码写死拒绝；有交互面时一律给出「放行 / 拒绝」选项，bypass 档直接放行，无交互面保持硬拒。
- Acceptance criteria: 见计划稿 AC-1 至 AC-6。
- Out of scope: Lane A / Lane B 行为；非 bash 工具的审批；缺省档位（仍为 bypass）。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | 删除 `laneCConfirm` 配置键：配置文件残留该键被忽略并提示一行，不报错；「写该键判 Lane C」规则随之移除 | — | `cargo test -p soxbot-runtime config` 中 laneCConfirm 相关用例改写为「残留键忽略」；`blast_radius.rs` 的 `t_lcc_4_*` 五个用例删除，`cargo test lane_c` 绿 | `crates/runtime/src/config.rs`、`crates/runtime/src/error.rs`、`crates/core/src/tools/blast_radius.rs`、`crates/core/src/i18n/messages.rs` | M | done |
| S2 | 交互档（`ask` / `auto` / `strict`）命中 L1–L6 时弹确认框：`y` 放行本条、`n` 拒绝、`a` 放行并按完整命令文本记住本条；非交互面仍硬拒 | S1 | `approval.rs` 新增用例：三档各弹一次；`a` 后同命令不再问、不同命令仍问；`deny-bash` 与无 TTY 硬拒；`cargo test -p soxbot-core approval` 绿 | `crates/core/src/tools/approval.rs`、`crates/core/src/tools/blast_radius.rs`、`crates/core/src/i18n/messages.rs` | M | done |
| S3 | 命令替换体内含 Lane C 命令时弹同一确认框，框内展示原始完整命令并附一行「含命令替换，执行结果取决于 `…` 内的输出」 | S2 | `approval.rs` 新增用例：`echo $(git push origin --delete x)` 弹框且文案含替换提示；`t_lcc_7_1` 改为断言询问而非硬拒 | `crates/core/src/tools/approval.rs`、`crates/core/src/i18n/messages.rs` | S | done |
| S4 | `bypass` 档下 Lane C 直接放行；`/policy` 视图与帮助文本明示「bypass = 含难逆操作在内全部放行」 | S2 | `approval.rs` 用例：bypass 下 `rm -rf /tmp/x` 得 `Allow`；`messages.rs` 的 `TuiPolicyView` 三语文案更新且有断言 | `crates/core/src/tools/approval.rs`、`crates/core/src/i18n/messages.rs`、`crates/runtime/src/run.rs` | S | done |
| S5 | ADR 与文档同步：新 ADR 记录本次裁决（取代 ADR-052 的「Lane C 不开道」与 ADR-059 的配置键），`run.rs` 注释、`fastlane.md` 记账 | S1, S3, S4 | `docs/design/decisions/` 新增 ADR 并在 README 登记；ADR-052 / ADR-059 标注被取代；`bash scripts/gate.sh standard` rc=0 | `docs/design/decisions/`、`crates/runtime/src/run.rs`、`docs/tasks/fastlane.md` | S | done |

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
| 2026-12-16 | S1 删除 `laneCConfirm` 配置键（残留键忽略+告警；「写该键判 Lane C」规则移除） | `9f7681d5` + `fecd61df` | unit,coverage,ci-check,i18n,check-lane-c,negative,locale-robust | 绿 | 门禁脚本第⑥条断言同批反转 |
| 2026-12-16 | S2+S3+S4 交互三档弹确认 / 命令文本粒度记忆 / 嵌套体提示 / bypass 放行 / 放行留痕进契约 | `fa839f67` | unit,coverage,ci-check,i18n,check-lane-c,negative,locale-robust | 绿（区域 94.08%） | 新增 `t221_*` 12 例；`t206_ac1`/`t196_m2`/`t219` 随语义改写 |
| 2026-12-16 | S5 ADR-060 + ADR-052/059 修订注记 + README 登记 + `/policy` 三语 | `7f42c107` | standard,check-lane-c,i18n,unit | 绿 | `gate.sh standard` rc=0 |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
> 升格 Issue 的条件（发布批次 / Epic / 业主明示）见 AGENTS.md §4 R4/R6；发布批次 Release Note 引用本表 id。

## 5. 遗留与待办（诚实留痕）

| 项 | 状态 | 说明 |
| --- | --- | --- |
| TUI 生产桥 `ApprovalBridge` 的 always 短路覆盖 core 层记忆 | **已解决（收口切片）** | 新增 `ApprovalBridge::decide_lane_c_aware`：`ApprovalRequest::is_lane_c()` 为真时无视会话级置位、照常问 UI，且答 `a` 不置位（Lane C 记忆归 core 按完整命令文本管）；非 Lane C 请求维持原短路语义。`TuiApprovalAlways` 三语文案同步明示例外。测试：`approval_bridge_lane_c_bypasses_session_short_circuit`（cli）+ `t221_request_is_lane_c_criterion`（core）。详见 ADR-060「后果」 |
| `auto-mode` / `strict` 档在 TUI 下没有接 UI 桥 | **已解决（收口切片）** | `main.rs` 接桥门控由「仅 `ask`」扩为 `Ask`/`AutoFs`/`Strict` 三档；`auto`（bypass）与 `deny*` 维持无桥。**行为变化如实登记**：这两档的 fs 写接桥后也会弹确认——本就是这两档的设计语义（`AutoFsGate`/`StrictGate` 要求 fs 写同意），旧门控属接线缺口。`-p` 非交互路径不受影响。测试：`auto_mode_and_strict_bridge_lane_c_prompts`（cli） |
| `check-phasing-consistency.sh` 报 AC-6c③ 两处 FAIL | **已修（`69d66293`）** | 根因是 `bbe3f599`（model-auto-toggle S6）在 `cli-surface.md` §6 模型行加的说明文字用了反引号（`` `auto` ``），被 `extract_params` 当成参数 ⇒ 期望表 43 对不上 44，连带 negative TC-X-7/8 报红。修法 = 文档侧去掉反引号（散文不计入参数表），**未**改脚本期望表。修正后 negative 214/214 绿 |
