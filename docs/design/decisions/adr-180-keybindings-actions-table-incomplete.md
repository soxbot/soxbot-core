# ADR-180：`keybindings-json.md` 动作表漏了 10 个可绑定动作

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-178（文档→代码标识符守卫）· ADR-179（`tasks-board.md` 漏 `profile`）

## 1. 问题（第 14 轮自查，反向维度）

`docs/schema/config/keybindings-json.md` 的「可绑定动作」表只列了 **20 个**动作名，而 `BindAction::parse`（`crates/shell-tui/src/keymap.rs:155`）接受 **30 个**——**漏 10 个**：

`halfPageUp` · `halfPageDown` · `lineUp` · `lineDown` · `modelSelect` · `modelNext` · `modelPrevious` · `thinkingCycle` · `promptPrevious` · `promptNext`

文档该节标题写「可绑定动作（`bindings` 值域，camelCase 大小写敏感）」，并写着「未知动作名 ⇒ 逐条错误定位到键串或动作名，stderr 回显后 exit 1」。后果与 ADR-179 同型：**用户会以为这 10 个动作名非法**（它们是合法的、可绑定的），而照文档只能绑那 20 个。

## 2. 改法

补 5 行表格（成对项合并，与既有表风格一致），默认键取自 `keymap.rs` 的默认表：

| 动作 | 默认键 |
|---|---|
| `halfPageUp` / `halfPageDown` | 无绑定（`Key::Other`，占槽待绑） |
| `lineUp` / `lineDown` | 无绑定 |
| `modelSelect` | `ctrl+l` |
| `modelNext` / `modelPrevious` | `ctrl+p` / `ctrl+shift+p` |
| `thinkingCycle` | `shift+tab` |
| `promptPrevious` / `promptNext` | `ctrl+↑` / `ctrl+↓` |

机械核对（一次性脚本）：从 `keymap.rs` 抽 `BindAction::parse` 的 match 臂（30 个）与文档表首列反引号动作名比对 ⇒ 修后 `missing=[] extra=[]`（**30/30 完全对齐**）。

## 3. 顺带核对（准确，未动）

- `hooks-json.md` 字段表（`hooks`/`event`/`command`/`timeoutMs`/`onFailure`）与 `hooks.rs` 解析键一致；事件域 6 个与 `HookEventName::as_str` 完全一致。
- `mcp-json.md` 字段表（`servers`/`path`/`args`）与 `mcp_config.rs` 的 `get("servers")/get("path")/get("args")` 一致。
- `prompt-templates.md` 的 `$ARGS` 与 `templates.rs::expand_args` 一致（含「未传参 ⇒ 空串」）。

## 4. 边界

- 这一轮仍是**一次性脚本**，没有把它加进 `doc-flags` 第六判据（该判据只查「文档里的标识符在代码里存在」，不含反向；且「代码可绑定动作清单」需要从 `parse` 的 match 臂抽取，各模块形态不同）。
- 只做了 `keybindings-json.md` / `hooks-json.md` / `mcp-json.md` / `prompt-templates.md` 四篇的「表行 ⇄ 代码枚举/字段」对账；`models-api.md` / `decision.md` / `compact.md` / `auth-command.md` / `custom-commands.md` 的同类反向对账未做。
