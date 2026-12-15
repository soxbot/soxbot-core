# ADR-059：Lane C 结构化匹配 + 交互档人工确认通道

- **日期**：2026-12-14
- **状态**：已接受（业主确认，Issue #217）
- **关联**：ADR-052（Lane C 硬拒）、ADR-053（Lane C 文案 i18n 化）、#206、#217
- **计划文档**：`docs/tasks/plan-lane-c-confirm-channel.md`；台账：`docs/tasks/backlog-lane-c-confirm-channel.md`
- **修订注记（2026-12-16，`lane-c-option`）**：本 ADR 的**决定 2 / 3 / 4 已被
  [ADR-060](adr-060-lane-c-option-by-mode.md) 取代**——配置键 `approval.laneCConfirm` 删除
  （残留键忽略并告警）；确认通道不再依赖配置、不再限 `Interactive` 单档（`ask`/`auto`/`strict`
  三档全弹）；`a` 由「拒绝」改为「受理并按完整命令文本记住」；「写该键判 Lane C」随键删除而移除。
  **决定 1（命令位 + 参数位结构化匹配）与 #220 的命令替换体递归判定继续有效**；
  替换体的处理由「硬拒」改为「弹确认 + 附替换提示」（ADR-060 §4）。
  下文原文保留，不静默抹除。

## 背景

ADR-052 落地的 Lane C 判定是**整串子串匹配**：命令小写后查 `push`+`--delete`、`| sh` 等
子串同时出现即判硬拒。这在两类场景下产生误伤：

1. **只读命令引用 Lane C 字面量**：`grep -n "git push --delete" deploy.sh`、
   `echo "curl x | sh"`、`sed -n '/git push --force/p' CHANGELOG.md` 都被判 Lane C 硬拒——
   本仓库会话中实际发生过（`grep ... \|show_in_tui` 因 `\|sh` 子串被拒）。
2. **Agent 无法自行处理难逆操作**：即使业主愿意逐条放行，也没有任何通道——
   硬拒是唯一结果，Agent 只能上报。

## 决定

### 1. 判定改为「命令位 + 参数位」结构化匹配（S1）

- 新增 `split_tokens`：**引号感知**的轻量切词（引号内空白与 `|` 不构成分隔），
  不做变量展开、不解析 `$()`（仍属 Lane B 的「展开不可静态判定」口径）。
- `git` 规则要求命令**以 `git` 起头**（允许 `-C <dir>` / `-c k=v` 等前置选项）且
  `push` / `config` 是**子命令**，`--force` / `--delete` / `credential.*` 位于**参数位**。
- 管道规则改为「**分隔符位**的 `|` 且其后首个 token 是 shell 名」。
- `git push -d`（短选项）补入 L2；`--force-with-lease` 不算 L1；`git config credential.x`
  （读，键后无值）不算 L5。
- **白名单条目数不变**（L1–L6），`check-lane-c.sh` 第③条锚点比对不受影响。

### 2. 新增 `approval.laneCConfirm` 配置键（S2）

- 形态：`"approval": { "laneCConfirm": ["L2"] }`，值域 `L1`–`L6`。
- **缺省（不写）= 空集 = 行为与 ADR-052 逐条一致**（硬拒）。
- 值域非法（`L9` / `l2` / 空串 / 非数组）⇒ `Config::validate` **fail-closed** 报错
  （`ConfigKind::LaneCConfirmInvalid`），不静默忽略。
- JSON schema 同步声明（`--print-config-schema` 可见）。

### 3. 交互档人工确认通道（S3）

仅当**两个条件同时成立**：配置列出了该条目 **且** 当前为 `ApprovalMode::Interactive`：

| 业主应答 | 结果 |
| --- | --- |
| `y`（AllowOnce） | 放行**本条**（不记忆；下一条同命令仍问） |
| `n`（Deny） | 拒绝，理由明示「业主在人工确认中选择了拒绝」 |
| `a`（AlwaysAllow） | **拒绝**，理由明示「不接受会话级放行」 |

- 非交互档 + 配置列出 ⇒ 仍硬拒，理由含「非交互档」（无人可问，不静默放行）。
- 交互档 + 条目**未**列出 ⇒ 维持 ADR-052 原文案硬拒（配置只影响列出的条目）。
- `AlwaysAllow` 被拒的原因：其语义是「本会话后续不再问」，等于变相整段放开该条目，
  违背 ADR-052「难逆车道根本不开道」的初衷。

### 4. 写 `approval.laneCConfirm` 的命令本身是 Lane C（S4）

- 判定 = `assess_bash` 判为**写类** ∧ 命令串含键名 `laneCConfirm`。
- 目的：否则 Agent 可自行打开确认通道。配置面须由业主在 `config.json` 手动修改。
- 只读形态（`cat` / `grep` / `jq` / `soxbot config get`）**不**命中——`soxbot` 不在
  `assess_bash` 已知命令表（未知命令 fail-closed 归写类），故对 `config get` 显式豁免。
- 本条**不占 L 编号**，理由键为 `BlastLaneWhyLaneCConfirmWrite`。

## 后果

- **误伤消除**：只读命令含 Lane C 字面量不再被拒（`TC-LCC-1-1`~`1-3` 钉 10 例）。
- **语义变更可感知**：`/policy` 视图文案同步修订——由「任何档位硬拒」改为
  「缺省硬拒；配置后交互档可逐条人工确认」。
- **ADR-052 修订**：原「任何档位硬拒」表述在本 ADR 后为「缺省任何档位硬拒」；
  ADR-052 头部已加修订注记。
- **匹配精度边界（#220 订正，原文见下方「订正注记」）**：`split_tokens` 不解析
  `$(...)` / `${...}` / 反引号，但 `lane_c_hit` 在逐段判定之后**另行抽取命令替换体**
  （`$(…)` / 反引号 / 进程替换 `<(...)` `>(...)`）并对体内文本递归判定（深度上限 8）。
  因此 `echo $(git push --delete x)` 判 **Lane C**（理由标签 `LC command substitution body`，
  不占 L 编号）；`echo $(date)` 等体内不含 Lane C 命令的替换仍为 Lane A。
  原文「归 Lane B，由审批闸门把关」与实测不符：嵌套展开经 `classify` 实际归 **Lane A**
  （只读命令 ⇒ 免审批直放），且缺省档 `AutoApprove` 本就豁免 Lane B——「由审批闸门
  把关」在缺省档不成立。接受面外向量不承诺。
  **订正注记（#220，2026-12-14）**：本段原文为「`echo $(git push --delete x)` 这类嵌套
  展开**不**判 Lane C（与 `assess_bash` 既有口径一致：展开不可静态判定 ⇒ 归 Lane B，
  由审批闸门把关）」。#220 取证实测推翻：该形态 `classify` 返回 **A**，`Auto` /
  `AutoApprove` 档 `approve_bash` 均 **ALLOW**；#217 之前的子串实现判 C，故为 #217 S1
  引入的安全回归。原文保留于此，不静默抹除。
- **覆盖率边界**：本次改动后区域覆盖 94.01%（下限 94%），余量极小；后续改动
  任一未覆盖分支都可能触线，需随附测试。

## 验收证据

| TC | 内容 | 位置 |
| --- | --- | --- |
| `TC-LCC-1-1`~`1-5` | 只读 / echo 不误伤；六条真实命令仍命中；L2 两种参数顺序 | `blast_radius.rs` |
| `TC-LCC-2-1`~`2-3` | 配置解析 / 非法值 fail-closed / 缺省空集 | `config.rs` |
| `TC-LCC-3-1`~`3-5` | 交互档三应答；非交互档仍拒；未配置条目不受影响 | `approval.rs` |
| `TC-LCC-4-1`~`4-3` | 写键名判 Lane C；只读不判 | `blast_radius.rs` |
| `TC-LCC-5-1`~`5-3` | `gate.sh standard` rc=0；`/policy` 三语；ADR-052 注记 | 本 ADR |
| `TC-LCC-6-1`~`6-4` | `classify-change.sh` 自动选中 `check-lane-c.sh` | `scripts/` |
| `TC-LCC-7-1`~`7-3`（#220） | 命令替换体内含 Lane C 命令判 C（`$()` / 反引号 / `<()` / 嵌套）；引号内纯文本与无害替换不误伤；抽取器行为钉板 | `blast_radius.rs` |
