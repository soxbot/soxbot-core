# ADR-060：Lane C 由「硬拒 + 配置开关」改为「按档位给选项」（`lane-c-option`）

- **日期**：2026-12-16
- **状态**：已接受（业主裁决，`docs/tasks/plan-lane-c-option.md` 确认稿）
- **取代**：ADR-052 决定 1/3 的「任何档位硬拒」与「bypass 对 Lane C 无效」；
  ADR-059 决定 2/3/4（`approval.laneCConfirm` 配置键、仅交互档确认、`a` 不受理、
  写该键判 Lane C）
- **保留**：ADR-052 的三车道分类与 `BlastRadiusGate` 挂点；ADR-059 决定 1
  （命令位 + 参数位结构化匹配）与 #220 的命令替换体递归判定；白名单 L1–L6 条目不变
- **关联**：ADR-027（审批缺省 auto）、ADR-052、ADR-053（Lane C 文案 i18n）、ADR-059
- **计划文档**：`docs/tasks/plan-lane-c-option.md`；台账：`docs/tasks/backlog-lane-c-option.md`

## 背景

ADR-052 把 Lane C（难逆操作）设为「任何档位硬拒」，理由是「阈值会被调，关死的道不会
被说服」。ADR-059 发现 Agent 因此无法自行处理难逆操作，补了一个 `approval.laneCConfirm`
配置键作为放行通道，但那条通道有三个实际缺陷：

1. **需要业主先改配置文件**才给选项——程序默认形态是「功能不完整」，而不是「可询问」；
2. 通道只在 `Interactive`（`ask`）档生效，而缺省档是 `AutoApprove`（bypass），
   两者交集为空 ⇒ 缺省配置下永远拿不到选项；
3. 放行粒度是**条目编号**（列出 `L2` 即放开所有删远端引用的命令），业主无法只放一条。

业主诉求（本会话原话要点）：危险操作应当**给出提示让业主 accept**，选项不能硬写在代码里，
否则程序就是功能不完整。

## 决定

### 1. 档位 → Lane C 行为（单一真源 `ApprovalStack::lane_c_confirms_in`）

| 档位 | CLI | Lane C 命中时的行为 |
| --- | --- | --- |
| `Interactive` | `--approval-policy ask` | 弹一次确认 |
| `Auto` | `--approval-policy auto-fs` | 弹一次确认 |
| `Strict` | `--approval-policy strict` | 弹一次确认 |
| `AutoApprove` | bypass（**缺省**） | **直接放行**（不问） |
| `DenyBash` / `DenyReadonly` | `--no-approve` / `deny-readonly` | 硬拒（无人可问） |

交互面存在但**无 UI 桥**（codemode / 程序内构造 `BlastRadiusGate`）⇒ 硬拒（fail-closed）。

### 2. 确认框的三个应答

| 应答 | 结果 |
| --- | --- |
| `y`（AllowOnce） | 放行本条，**不记忆** |
| `a`（AlwaysAllow） | 放行并**按完整命令文本**记住（见 §3） |
| `n`（Deny） | 拒绝，理由明示「业主在人工确认中选择了拒绝」 |

`a` 从 ADR-059 的「拒绝并明示不接受会话级放行」改为**受理**——业主裁决 8B。

### 3. 会话记忆的粒度 = 完整命令文本（业主裁决 11B）

ADR-059 拒绝 `a` 的理由是「会话级放行等于整段放开该条目」。该理由在**按命令文本记忆**
下不成立：放过 `git push origin --delete feature-x` 不会放开 `--delete other-branch`。
记忆集合是 `HashSet<String>`（命令全文），不是条目编号集合。

### 4. 命令替换体内含 Lane C ⇒ 同样弹确认（业主裁决 3B/6B/10A）

ADR-059 §4 把「写配置键」列为不占编号的 Lane C 补充条目；该条随配置键删除而消失。
剩下的 `LC command substitution body`（`echo $(git push --delete x)` 类）改为弹确认，
确认框展示**原始完整命令**并附一行提示：

> ⚠ 本命令含命令替换（$(…) / 反引号）：框里的命令文本不是执行结果的全貌，
> 实际行为取决于替换体内的输出

提示由 `ApprovalRequest::note` 承载（新增字段），闸门判定不读它。

### 5. 配置键 `approval.laneCConfirm` 删除（业主裁决 4C）

- 字段、值域校验、错误变体 `ConfigError::LaneCConfirmInvalid`、JSON schema 登记、
  「写该键判 Lane C」规则**全部移除**；
- 旧配置文件残留该键 ⇒ **忽略并告警一行**（`RuntimeWarning::ConfigRemovedKey`），
  不报错、不拒启（前向兼容口径与 `ConfigUnknownKey` 一致）。

### 6. Lane C 放行必须留痕（本 ADR 新增，非业主明示要求）

拒绝进 `denials()` 台账，放行进 `released()`（`LaneCReleasedRecord`：命令 / 命中条目 /
途径 `confirm`｜`session`｜`bypass`），两者都进交付契约第 3 项
（`contract_lines()`）。理由：难逆操作被放行若只留在会话里，事后无从追溯；
放行与拒绝同样需要证据。

## 后果

- **缺省档语义变更（业主知悉并接受）**：缺省 = bypass，故缺省配置下 `rm -rf`、
  `git push --force`、`curl | sh` **不再有任何拦截**。这是业主裁决 5C/9A 的直接结果，
  已在 R3 轮次向业主明示「比 #206 之前更宽」后作出。
- **`/policy` 视图三语同步**：不再提配置键，改为「三档弹确认 / bypass 全放行 / deny 硬拒」。
- **测试随语义**：`t206_ac1_lane_c_denied_in_all_modes` 由「六档全硬拒」改写为
  「档位分流」（deny 两档 + 交互档答 n ⇒ 拒；bypass ⇒ 放行且留痕）；
  `t196_m2_stack_modes` 的 bypass 断言反转；新增 `t221_*` 系列 12 例。
  断言强度不降：新增「弹确认次数」「记忆粒度」「留痕进契约」「档位映射全覆盖」四类断言。
- **已知边界（诚实留痕，未解决）**：TUI 生产桥（`cli/src/main.rs`）在 UI 层
  `ApprovalBridge` 有**轮级/进程级 always 短路**——置位后 hook 直接返回 `AlwaysAllow`
  而不再问 UI。对 Lane C 而言，该短路落在 `BlastRadiusGate` 的确认分支内，
  效果是「`a` 之后同档位后续 Lane C 命令直接放行」。core 层的命令文本记忆因此
  在 TUI 生产路径上**被 UI 短路覆盖**（daemon RPC 路径无此短路，行为与 core 一致）。
  收口需要改 `ApprovalBridge` 的短路语义（波及所有审批类型），本批次未做，
  登记为待办，不在本 ADR 承诺范围内。
- **覆盖率**：区域覆盖 94.08%（下限 94%）。

## 验收证据

| TC | 内容 | 位置 |
| --- | --- | --- |
| `t221_s2_interactive_modes_offer_release` | 三档各弹一次；`y` 不记忆 | `approval.rs` |
| `t221_s2_session_allow_remembers_command_text_only` | `a` 后同命令不问、**别的命令仍问** | `approval.rs` |
| `t221_s3_command_substitution_prompts_with_note` | 嵌套体弹框且带替换提示；普通命令无提示 | `approval.rs` |
| `t221_ac5_non_interactive_hard_denies_without_prompting` | deny 两档硬拒且不弹确认 | `approval.rs` |
| `t221_no_ui_bridge_hard_denies` | 无 UI 桥 ⇒ 硬拒 | `approval.rs` |
| `t221_s4_mode_to_lane_c_policy_is_total` | 六档映射全覆盖、互斥无重叠 | `approval.rs` |
| `t221_lane_c_release_enters_contract` | 放行留痕并进交付契约 | `approval.rs` |
| `t221_session_remembered_release_is_recorded` | 记忆命中也留痕，`via=session` | `approval.rs` |
| `t221_every_lane_entry_asks_in_interactive` | L1–L6 逐条弹确认（无「未列出条目」概念） | `approval.rs` |
| `t206_ac1_lane_c_denied_in_all_modes`（改写） | 档位分流；bypass 放行且零提问 | `approval.rs` |
| `t219_lane_c_decision_uses_structured_id`（改写） | 结构化命中 + 途径字面量，不得从文案反解 | `approval.rs` |
| `TC-LCC-2-*`（config.rs，S1 改写） | 残留键忽略 + 告警一行；schema 不含该键 | `config.rs` |
