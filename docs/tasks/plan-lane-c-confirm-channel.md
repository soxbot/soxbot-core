# Plan — Lane C 人工确认通道 + L2 匹配收紧（`lane-c-confirm-channel`）

> 产出自 `socratic-plan` 访谈确认稿（业主明示确认后才算定稿）；下游拆解走 `to-backlog`。

- 状态：confirmed
- 确认日期：2026-12-14
- 立案：#217（2026-12-14 定稿后立案）

## 范围变更记录

| 日期 | 变更 | 依据 |
| --- | --- | --- |
| 2026-12-14 | D4 的适用范围从「只收紧 L2」扩大到「L1–L6 六条一起从子串匹配改为结构化匹配」 | 立案取证时实测：一条写临时文件的命令因正文含强推字面串被判 L1 硬拒（`bash_denied`）。证明误伤是子串匹配机制的共性，非 L2 独有；只修 L2 会留下同型缺陷，且本方案的测试用例本身无法经 bash 写入。此项为定稿后新证据引出的范围变更，已在 #217 正文 §4.2 写明 |

## Plan summary

- Goal: ① 修正 Lane C 的子串匹配误伤（L1–L6 六条共性——只读命令、文档/测试里的字面串都会被判硬拒）；② 给 Lane C 的各条目增加一条「由业主在配置文件里开启人工确认」的通道，未配置时行为与现在完全一致。
- Constraints:
  - 缺省行为不变：配置文件不写 `approval.laneCConfirm` 时，六档 × L1–L6 仍逐条硬拒（ADR-052 的缺省语义保持）。
  - 通道只能由业主亲手编辑 `config.json` 开启；Agent 写入该键的动作本身判 Lane C。
  - 放行只认交互档下的一次性同意（`AllowOnce`）；`AlwaysAllow`、`Deny`、超时、非交互档一律按硬拒处理。
  - L2 的判定收紧后，真实的 `git push ... --delete` 仍必须命中 L2；不得改成子串匹配 `git push`（会误伤 grep / echo）。六条同理：改为结构化判定，真实命令仍被拦、文本出现不再误伤。
  - 修订 ADR-052 须以新 ADR（059）记录，并在 ADR-052 加修订注记。
  - 审批核心改动必须正负例齐全；拒绝文案三语齐全。
- Acceptance criteria:
  1. **匹配收紧**：`grep -rn "push --delete" docs/`、`echo` 含 Lane C 字面串的文本均不判 Lane C；白名单六条对应的真实命令（含 `git push origin --delete x`、`git push origin --delete a b`）仍判 Lane C 且理由含对应 L 编号。
  2. **未配置 ⇒ 与现状一致**：`t206_ac1_lane_c_denied_in_all_modes` 的断言主体不改，六档 × 白名单逐条硬拒。
   3. **配置 `["L2"]` + 交互档**：`AllowOnce` ⇒ 放行；`Deny` ⇒ 硬拒；`AlwaysAllow` ⇒ 拒，且理由文案说明「Lane C 不接受会话级放行」。
  4. **配置 `["L2"]` + 非交互档**（含 bypass）：L2 仍硬拒，拒绝理由写明「当前非交互档」；其他未配置的 L 条目（如 L1）在交互档下也仍硬拒。
  5. **防自启**：`soxbot config set approval.laneCConfirm …` 及任何改写该键的动作判 Lane C。
  6. **门禁接线**：改动 `crates/core/src/tools/` 下文件时，`classify-change.sh` 自动选中 `check-lane-c.sh`；其 `--self-negative` 能检出缺接线的树。
  7. **拒绝文案可区分**：未配置 / 非交互档 / 用户拒绝 / 会话级放行被拒，四种原因文案可区分，三语齐全。
- Out of scope:
  - 补 L2 的 `-d` / `:ref` 两种删除写法（另立 Issue，按 ADR-052「漏项由 S 层评估后补」流程）。
  - Lane C 整体开关、命令行旗标、环境变量。
  - `-p` 非交互面新增确认通路。
  - agent 配置写入动作的通用审计面（本方案只针对 `laneCConfirm` 一个键）。
- Decisions taken:
  - D1=1A：两件事都做（修 L2 误伤 + 加确认通道），解耦分切片交付。理由：误伤是已证实的缺陷且修法明确，加通道涉及 ADR 修订，两者可分开交付。
  - D2=2A：按 L 编号逐条可配置（如只给 L2 开，L1/L3–L6 仍硬拒）。理由：L2 删已合并分支与 `push --force` 覆写历史不是一个量级，按条开放风险最小。
  - D3=3A：授权写在 `config.json`。理由：可审计、可版本化，必须由业主亲手编辑才生效。
  - D4=4A：Lane C 判定收紧为结构化匹配（原始答复为「`git push` 的参数位含 `--delete`」，定稿后按「范围变更记录」扩大到六条）。理由：精确缩小拦截面，真正的难逆命令仍被拦。
  4A 的实现约束（定稿时补充，不改变决策）：**不得**以子串 `git push` 作为判据——`echo "git push origin --delete x"` 同样含该子串，仍会被误伤。判据须为「命令以 `git` 起头，`push` 是其第一个子命令，`--delete` 位于参数位」。六条同此口径。
  - D5=5A：仅交互档 + 一次性同意（`AllowOnce`）放行，其余一律硬拒。理由：`auto` 档效果与现状一致，只有人在场时才可能放行。
  - D6=6A：未配置即硬拒。理由：不改变任何现有用户的行为。
  - D7=7A：只收紧匹配，不扩大拦截范围（不补 `-d` / `:ref` 等新写法）。理由：范围最小，先解决已证实的问题。**答复原文为「只收紧 L2」；定稿后范围扩为六条，见「范围变更记录」。该变更只扩大了「收紧」的适用对象，未改变本条「不扩大拦截范围」的本意。**
  - D8=8A：新写 ADR-059 修订 ADR-052，并在 ADR-052 加修订注记。理由：变更历史可追溯。
  - D9=9A：`check-lane-c.sh` 接入 `classify-change.sh`，改动 `crates/core/src/tools/` 下文件时自动选中。理由：本次改动正落在它的职责范围内，而它现在不会自动运行。
- Open items:
  - ❓ 配置键名——**已拍板**：`approval.laneCConfirm`，值为 L 编号数组（如 `["L2"]`）。
  - ❓ ADR 编号——**已拍板**：059（当前最大为 058，立案时复核一次）。
- Slices:
  - S1 Lane C 匹配收紧（`blast_radius.rs`，L1–L6 六条），补正负例。
  - S2 配置字段 `laneCConfirm` 解析与校验（非法 L 编号 ⇒ 配置无效）。
  - S3 `BlastRadiusGate` 确认通路：命中已配置条目且为交互档时弹询问，仅 `AllowOnce` 放行；补拒绝文案三语键。
  - S4 防自启：Agent 写 `approval.laneCConfirm` 判 Lane C。
  - S5 ADR-059 + ADR-052 修订注记 + `/policy` 帮助文案同步。
  - S6 `check-lane-c.sh` 接入 `classify-change.sh` 并补负例。
  - 依赖：S3 依赖 S2；S4 依赖 S1（需在收紧后的匹配器上判定）；S5、S6 依赖 S1–S4 完成。

## 访谈记录

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| R1 | D1 / D2 / D3 / D4 | 1A / 2A / 3A / 4A |
| R2 | D5 / D6 / D7 / 9（门禁接线） | 5A / 6A / 7A / 8A / 9A |
| 定稿 | 键名 `approval.laneCConfirm`、ADR 编号 059 | 「定稿」 |

> 纪律：事实自己查（grep/读码/子代理），只问决策；每问带 ➡️ 推荐答案；
> 访谈结束 ≠ 开工，只有业主确认才解锁 `to-backlog` 或实现。

## 取证事实（定稿时核实，供拆解与实现时直接引用）

| 事实 | 出处 |
| --- | --- |
| L2 当前判定 = 小写后同时含 `push` 与 `--delete`（纯子串，不分语境） | `crates/core/src/tools/blast_radius.rs` `lane_c_hit` 的 `RemoteDelete` 臂 |
| `git push origin -d feat`、`git push origin :feat` 现在即不判 Lane C（既存漏判，本方案不处理） | 同上（两种写法都不含 `--delete`） |
| Lane C 拒绝在 `BlastRadiusGate`，包在 `LedgerGate` 内层、所有档位的内层闸门之外 | `approval.rs` `ApprovalStack::new` |
| 六档 = `Interactive` / `AutoApprove` / `Auto` / `Strict` / `DenyReadonly` / `DenyBash`；只有 `Interactive` 有询问通路 | `approval.rs` `ApprovalMode` |
| `PromptAnswer` 三值 = `AllowOnce` / `AlwaysAllow` / `Deny` | `approval.rs` |
| 六档 × 白名单硬拒的既有测试 = `t206_ac1_lane_c_denied_in_all_modes` | `approval.rs` |
| 配置结构 `ApprovalConfig` 目前只有 `mode` 与 `answer_timeout_ms` 两个字段；未知键保留不报错（前向兼容，不得加 `deny_unknown_fields`） | `crates/runtime/src/config.rs` |
| TUI 每轮重读 `config.json`（热生效） | `crates/cli/src/main.rs`（`#112-P1` 注释处） |
| `check-lane-c.sh` 未被 `gate.sh` / `classify-change.sh` / `release-gate.sh` 引用，目前只能手动触发 | 三份脚本全文检索 |
| 白名单真相源 = `check-lane-c.sh` 的 `APPROVED_LANES`（L1–L6 六条） | `scripts/check-lane-c.sh` |
| `/policy` 帮助文案写的是「任何档位硬拒」，本方案落地后需同步 | `messages.rs` `TuiPolicyView` |
| ADR-052 状态为「已接受（业主裁决，#206）」；决定第 1、3 条即「任何档位硬拒」 | `docs/design/decisions/adr-052-lane-c-hard-deny.md` |

## 关于 `/policy` 旧文案的更正说明

本方案初稿曾称 `/policy` 文案「三年前」 originate，该说法无证据支持，已撤回；`git log` 未找到支持该说法的提交记录。`TuiPolicyView` 的文案只按上表「需同步」处理。

## 关于上一轮输出损坏的说明

本会话此前有一条回复在写入文件前中断，其中「方案文件、Issue、台账都已就绪」的说法不成立。本文件是其后按业主「确认，继续」的指令补写；在此之前未创建任何文件或 Issue。
