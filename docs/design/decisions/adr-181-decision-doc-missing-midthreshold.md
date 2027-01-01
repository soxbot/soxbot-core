# ADR-181：`decision.md` 键表漏了真实存在的 `midThreshold`

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-179（`tasks-board.md` 漏 `profile`）· ADR-180（`keybindings-json.md` 漏 10 个动作）

## 1. 问题（反向维度第三例）

`docs/schema/config/decision.md` 的键表列了 `decision` 段的 **12** 个键，漏了真实存在的 **`midThreshold`**：

- 代码里它是正式键：`DecisionConfig.mid_threshold: f64`（`serde(default = "decision_default_mid_threshold")`，缺省 **0.85**），`known_keys()` 与 `json_schema()` **都登记了**（ADR-171 的两份清单一节里也列着 `("midThreshold","number")`），`validate` 还会校验它：值域 `0.0..=1.0`、且必须 `>= threshold`（3tier D4 序错 ⇒ 拒载）。
- 文档键表有 `threshold`、`timeoutMs`、`showInTui` 等，唯独没写 `midThreshold`。
- 后果：读者按文档无法知道可以配这个键（它还有额外的 `>= threshold` 约束 —— 不知道就改 `threshold` 时容易撞序错被拒载）。
- `docs/user/config.md:135` 已经提到 `midThreshold`，两处口径不一致。

## 2. 改法

`decision.md` 键表在 `threshold` 之后补一行：

`| midThreshold | number | 0.85 | 3tier（3tier D4）mid 档置信带下限：light 判档要求更高置信度，否则取高档。值域 0.0 ..= 1.0，且必须 >= threshold（序错 ⇒ 拒载） |`

机械核对：从文档表行抽 13 个键（含 `approvalAssist.*` 4 个），与 `DecisionConfig` 字段（`model`/`high`/`mid`/`low`/`enabled`/`threshold`/`mid_threshold`/`timeout_ms`/`show_in_tui`/`approval_assist`）一致。

## 3. 本轮同时核对（一致，未动）

- `compact.md` 的 8 个键与 `CompactConfig` 8 字段一致；§3 `branchSummary` 两键与 `BranchSummaryConfig` 一致。
- `models-api.md` 的 7 个 `api` 取值与 `Api::parse` 一致（含 `bedrock`/`vertex` 标「已识别未实现」——准确）。

## 4. 边界

反向对账仍是**一次性人工脚本**，未机械化（各模块的「代码键清单」形态不同：serde 结构字段、常量表、`parse` 的 match 臂）。
本轮覆盖到的 schema 配置文档：`images.md`（ADR-178）· `tasks-board.md`（ADR-179）· `keybindings-json.md`（ADR-180）· `decision.md`（本文）· `hooks-json.md`/`mcp-json.md`/`prompt-templates.md`/`compact.md`/`models-api.md`（核对一致）。
**未做**：`auth-command.md`、`custom-commands.md`、`tui-presentation.md` 的同类反向对账。
