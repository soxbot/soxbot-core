# Backlog — Lane C 人工确认通道 + L2 匹配收紧（`plan-lane-c-confirm-channel` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-lane-c-confirm-channel.md`
- Issue：#217（已于 2026-12-14 关闭，completed；见 §4 关闭记录）
- 确认日期：2026-12-14
- 状态：done（2026-12-14）

## 1. 范围摘要

- Goal: 修正 L2（`git push --delete`）的子串误伤，并给 Lane C 各条目增加「由业主在 `config.json` 里开启人工确认」的通道；未配置时行为与现状逐条一致。
- Acceptance criteria: 见计划文档 §Acceptance criteria 的 AC-1–AC-7。
- Out of scope: 补 `-d` / `:ref` 两种删除写法（另立 Issue）；Lane C 整体开关 / 命令行旗标 / 环境变量；`-p` 非交互面确认通路；`laneCConfirm` 以外的配置写入审计。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | 六条白名单改为结构化匹配：只读命令与 `echo` 输出的字面串不再被判 Lane C；六条真实命令仍各自命中 | — | `TC-LCC-1-1`~`1-3`：`grep`/`echo` 含 Lane C 字面串 ⇒ `classify` ≠ `Lane::C`；`TC-LCC-1-4`：六条真实命令 ⇒ `Lane::C` 且 `lane_c_reason` 含对应 L 编号；`TC-LCC-1-5`：远端删除的两种参数顺序与多个引用 ⇒ L2。既有 `lane_c_whitelist_hits` 保留并扩充，`negative_set_no_false_lane_c` 全绿 | `crates/core/src/tools/blast_radius.rs` | L | done |
| S2 | `config.json` 写 `"approval": {"laneCConfirm": ["L2"]}` 可被解析；写 `["L9"]` 或 `["l2"]` 判配置无效并报错 | — | `TC-LCC-2-1`：合法值解析成功且回读一致；`TC-LCC-2-2`：非法 L 编号 / 非数组 / 空串 ⇒ `Config::load` 或 `validate` 返 `Err`（fail-closed，不静默忽略）；`TC-LCC-2-3`：**不写该键** ⇒ 缺省为空集且行为不变 | `crates/runtime/src/config.rs` | S | done |
| S3 | 配置 `["L2"]` 后，交互档下弹一次确认：选 `y` 放行、选 `n` 拒绝、选 `a` 被拒并提示不接受会话级放行 | S2 | `TC-LCC-3-1`：`Interactive` + `AllowOnce` ⇒ `Decision::Allow`；`TC-LCC-3-2`：`Interactive` + `Deny` ⇒ `Deny`；`TC-LCC-3-3`：`Interactive` + `AlwaysAllow` ⇒ `Deny` 且理由含「会话级」语义键；`TC-LCC-3-4`：五种非交互档 + 配置 `["L2"]` ⇒ 仍 `Deny` 且理由含「非交互档」；`TC-LCC-3-5`：交互档 + 配置 `["L2"]` 下 L1 命令（`git push --force`）仍硬拒（未配置条目不受影响） | `crates/core/src/tools/approval.rs`、`crates/core/src/i18n/messages.rs` | M | done |
| S4 | Agent 试图写入 `approval.laneCConfirm` 的命令被判 Lane C 硬拒 | S1 | `TC-LCC-4-1`：`soxbot config set approval.laneCConfirm '["L2"]'` ⇒ `Lane::C`；`TC-LCC-4-2`：`echo '{"laneCConfirm":["L2"]}' > ~/.soxbot/config.json` ⇒ `Lane::C`；`TC-LCC-4-3`：只读的 `cat ~/.soxbot/config.json` / `soxbot config get approval.mode` ⇒ **不**判 Lane C（防误伤） | `crates/core/src/tools/blast_radius.rs` | M | done |
| S5 | ADR-059 落盘、ADR-052 带修订注记、`/policy` 视图如实说明新语义（三语） | S1, S2, S3, S4 | `TC-LCC-5-1`：`gate.sh standard` rc=0；`TC-LCC-5-2`：`/policy` 视图三语均不含「任何档位一律硬拒」的绝对表述，且说明「未配置时硬拒 / 配置后可人工确认」；`TC-LCC-5-3`：ADR-052 头部有指向 ADR-059 的修订注记 | `docs/design/decisions/adr-059-*.md`、`adr-052-lane-c-hard-deny.md`、`crates/core/src/i18n/messages.rs` | M | done |
| S6 | 改动 `crates/core/src/tools/` 下文件时 `classify-change.sh` 自动选中 `check-lane-c.sh` 并跑绿 | S1, S2, S3, S4, S5 | `TC-LCC-6-1`：`classify-change.sh --files "crates/core/src/tools/approval.rs"` 输出含 `check-lane-c`；`TC-LCC-6-2`：`--files "crates/core/src/agent/run.rs"` 输出**不含**它（不扩大触发面）；`TC-LCC-6-3`：`check-lane-c.sh --self-negative` rc=0（反恒真）；`TC-LCC-6-4`：`classify-change.sh --self-test` 七例仍全绿 | `scripts/classify-change.sh`、`scripts/check-lane-c.sh`、`scripts/gate.sh` | M | done |

> 纪律（to-backlog §1–§2）：
> - 每条切片独立可演示、独立可验收，大小适配单个上下文窗口；
> - `blocked_by` 只写**真实前置**，无边即并行可派（fanout 时排除有边的条目）；
> - **宽面重构例外**：无法切片的全局改动走 expand→contract，记为单条任务并注明序列。

### 2.1 TC 前缀声明

本计划用 `TC-LCC-<slice>-<n>`（Lane C Confirm）。**已核空闲**：`grep -rn "TC-LCC" --include=*.md --include=*.rs --include=*.sh .`（排除 `target/`）命中 0；`gh issue list --state all --search "TC-LCC in:body"` 命中 0（2026-12-14）。

## 3. 关键路径与并行度

- 关键路径（最长 blocked_by 链）：**S2 → S3 → S5 → S6**（4 跳）。
- 可并行：**S1 与 S2 无依赖**，可同时开工；**S4 只依赖 S1**，S1 完成即可并行推进，与 S2/S3 无冲突（改的是 `blast_radius.rs` 的匹配表，S2/S3 改的是 `config.rs` / `approval.rs`）。
- 收口顺序：S5 需 S1–S4 全部落地（要如实描述最终语义）；S6 最后（门禁接线要跑在已完成的树上）。

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-14 | S1 | 9f097bc1 | unit,coverage,i18n,check-lane-c | 绿 | `split_tokens` 引号感知切词 + 命令位/参数位判定；补 `git push -d`；新增 4 测试（TC-LCC-1-1~1-5） |
| 2026-12-14 | S2 | 9f097bc1 | unit,coverage,i18n | 绿 | `ApprovalConfig` 去掉 `Copy` 加 `lane_c_confirm: Vec<String>`；`validate_lane_c_confirm` fail-closed；新增 `ConfigKind::LaneCConfirmInvalid` + 三语文案 + schema；3 测试 |
| 2026-12-14 | S3 | 9f097bc1 | unit,coverage,i18n,check-lane-c | 绿 | `BlastRadiusGate::with_lane_c_confirm` builder（保留 `wrap` 形态供门禁断言）；`ApprovalStack::new_with_lane_c_confirm`；`AllowOnce` 直接放行不再问内层；6 测试（TC-LCC-3-1~3-5 + 补充） |
| 2026-12-14 | S4 | 9f097bc1 | unit,coverage,i18n,check-lane-c | 绿 | `lane_c_confirm_write` = 写类 ∧ 含键名；`soxbot config get` 显式豁免；不占 L 编号（理由键 `BlastLaneWhyLaneCConfirmWrite`）；2 测试 |
| 2026-12-14 | S5 | 9f097bc1 | standard,ci-check | 绿 | ADR-059 新建；ADR-052 头部修订注记；README 索引；`/policy` 视图三语修订 |
| 2026-12-14 | S6 | 9f097bc1 | locale-robust,negative,check-lane-c | 绿 | `classify-change.sh` 对 `crates/core/src/tools/*` 选中 `check-lane-c`（self-test 7→9 例）；与 negative 同形态直接调脚本，**不进 gate.sh**（TC-G-9 独立对照要求判据分支数 == GATES_ALL 词数；首次接线进 gate.sh 导致负例 TC-G-9/TC-G-1 转红，已回退） |
| 2026-12-14 | **复核修复**（code-review 四维审查） | 见 fastlane | unit,coverage,i18n,locale-robust,ci-check,negative,check-lane-c,contract | 绿 | **B1（blocker，安全回归）**：S1 只看整串首 token，`ls && git push --force …` / `env X=1 git push --force` / `(git push --force)` 判 **Lane A 直放**（旧子串实现反而能拦）。修复 = 按 `assess_bash::split_segments` 同口径**逐段判定**（`pub(crate)`）+ 剥前缀 wrapper（`env`/赋值/`sudo`/`command`/`xargs`/子壳/`then`）；换行规范化为 `;`；L4 仍整串判定（`|` 是切段符）。顺带补两处漏判：`rm -fr`/`-r -f`/`--recursive --force` 旗标等价类、`git push origin +<ref>` 强制推等价写法。**B2（blocker，功能失效）**：`new_with_lane_c_confirm` 在 `crates/runtime/src/run.rs` 零引用——配置项解析/校验都通但运行时永远传空集，交互档确认通道永不生效（S3 单测直接构造 stack 故全绿）。修复 = 三分支改调 `new_with_lane_c_confirm`，`check-lane-c.sh` 新增第⑥条结构断言防再次静默丢失。新增 3 测试（`t_lcc_review_*`）。既有缺口（非 #217 引入，单独登记）：L6 `kill`/`pkill` 旧版也只看首部，本次逐段判定已顺带覆盖 |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
> 升格 Issue 的条件（发布批次 / Epic / 业主明示）见 AGENTS.md §4 R4/R6；发布批次 Release Note 引用本表 id。

### 4.1 关闭记录（2026-12-14）

- 业主在会话中明示批准后，#217 按 R6 关闭（completed）。
- Issue §8 Checklist：6 项已勾；其余 4 项（单元测试 ≥ 95%、验收评级 ≥ B、PR 评审、版本号）为发布门口径，轻轨不适用，保留未勾并在 Issue 内逐条注明原因。
- 关闭评论列出了交付物、复核修复的两项 blocker、门禁结果与遗留项。
- 遗留给后续（不阻塞关闭）：`lane_c_decision` 以理由首词作为 L 编号的隐式约定、`split_tokens` 不识别反引号、区域覆盖仅高出下限 0.01 个百分点。

## 5. 实现约束（从计划文档继承，防实现时跑偏）

1. **判据不得用子串匹配**：`echo "git push origin --delete x"` 同样含 `git push` 与 `--delete` 两个子串。L2 须判定「命令以 `git` 起头（允许 `git -C <dir>` 等前置选项）→ `push` 是第一个子命令 → `--delete` 位于参数位」；L1、L3–L6 同此原则，判定真实命令形态而非文本出现。
2. **`AlwaysAllow` 不得用于本通道**：其语义是「本会话后续不再问」，等于变相整段放开 L2。
3. **未知键保留不报错**是既有前向兼容约定（`config.rs` 明确不得加 `deny_unknown_fields`）——但 `laneCConfirm` 一旦出现，其**值**必须严格校验。
4. **`check-lane-c.sh` 的白名单真相源地位不变**：`APPROVED_LANES` 仍是 L1–L6 的唯一真相源；本计划**不新增** L 条目，只改匹配精度与确认通路。
5. **每次改动审批核心后必须跑 `check-lane-c.sh` 手动一次**，直到 S6 接线完成。
6. **S1 的体量已从 M 调为 L**（六条逐一改结构化判定，远大于原估的单条）：实现时若单个上下文窗口装不下，可按 L1–L2 / L3–L6 拆成两个提交，但仍属同一切片、共用一组验收。
