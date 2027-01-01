# ADR-211：`vs-pi-agent.md` §4.1 差距表逐条按当前实现回填

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-175（同一文档的能力覆盖矩阵回填）、ADR-208/209/210（同族前几批）

## 1. 问题

`docs/design/product/vs-pi-agent.md` §4.1「真差距（pi 有 / soxbot 无）」表 13 行里，
**有 10 行的备注已与当前实现不符**（ADR-175 只回填了 §6 的覆盖矩阵，没动这张表）：

| # | 表里写 | 实测 |
| --- | --- | --- |
| 1 扩展机制 | 「`TOOL_TABLE` 编译期常量，用户无法新增任何东西」 | **部分已解**：`custom_commands.rs`、`hooks.rs`、`mcp.json`；**仍缺** TS 式扩展脚本 |
| 2 codemode | （未实现） | **已实现**：`tools/codemode.rs` + `rquickjs` |
| 3 工具暴露治理 | 「只有二元在/不在」 | **已实现**：`exposure.rs` + `tool_search`（deferred 索引） |
| 4 CLI 面 | 「合同 ~40 参数，实现 ~20」 | **已扩**：`args.rs` 现解析 **90** 个长旗标 |
| 6 prompt 模板 | 「只有 roles，无可复用消息文本」 | **已实现**：`core/src/templates.rs`（`PromptTemplate`/`TemplateLibrary`），TUI 已接 |
| 7 键位自定义 | 「0 处实现」 | **已实现**：`cli/src/keybindings.rs` + `keymap.rs`（30 动作） |
| 8 压缩参数化+分支摘要 | 「无 `reserveTokens`/`keepRecentTokens`/`BranchSummary`」 | **已实现**：`config.rs:636-697`；**仍缺**溢出恢复顺序 |
| 9 provider 矩阵+认证命令 | 「无 `auth check` 类接口」 | **部分已解**：`auth list`/`auth check`（`args.rs:2052-2053`）；**仍缺** bedrock/vertex 传输层 |
| 11 平台适配 | 「`powershell` 工具…Windows 归 M6」 | **Windows 已可构建/运行**（ADR-123/125）：回环 TCP + PowerShell shell 选择 |

（#5 多模态、#10 分发、#12 SDK、#13 `/share` 经核与表述一致，未动。）

## 2. 改法

只改备注列、**不动结论列**（严重度）；每条写明「已实现/部分已解 + 代码位置」或「仍缺什么」。

## 3. 边界

- 这是**人工核对**（无机械守卫）；核对方式是 grep 代码 + 读实现点。
- 严重度列（分水岭/高/中/低）**未重估** —— 能力已实现后该行严重度是否该下调，属产品判断，
  本轮不改（例如 #2 codemode 已实现，是否仍算「高」差距需要重新评估）。
- 该表的「**pi 侧**」描述未核（本仓没有 pi 源码，只核了「soxbot 侧」是否做到）。
