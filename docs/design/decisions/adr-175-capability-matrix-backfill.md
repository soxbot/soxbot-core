# ADR-175：`vs-pi-agent.md` 能力覆盖矩阵按当前实现回填（F-1/F-3/F-4/F-5/F-6 已落地）

- 日期：2026-12-31
- 轨道：轻轨（`contract_check=0`，`gates=ci-check,doc-flags`）
- 状态：accepted

## 1. 背景：研究快照的「本仓现状」列停在 2026-10-05

`docs/design/product/vs-pi-agent.md` §6 有一张「待补的能力形态（#123 §4.1 覆盖矩阵）」表，
「本仓现状」列记录的是 **2026-10-05** 的快照。该快照之后，这七格里**有五格已经变成别的样子**，
而表格没有回填 —— 读它的人会以为 hooks / 自定义命令 / a2a / `mcp.json` 都还没有。

## 2. 逐格核实（读代码，不猜）

| # | 快照写的 | 当前事实（证据） |
| --- | --- | --- |
| F-1 工具（外部程序） | 🟡 半个：「配置文件式声明未实现，`TOOL_TABLE` 为编译期常量」 | ✅ **已补全**：`core/src/mcp_config.rs`（`parse_mcp_json`）+ `runtime/src/assembly.rs:138-165` 读 `mcp.json` 并与 `--mcp` 合并（同名旗标覆盖） |
| F-3 自定义斜杠命令 | ❌ 无（`SlashAction` 是编译期枚举） | ✅ **已实现**：`core/src/custom_commands.rs` |
| F-4 hooks | ❌ 无（事件底座已存在） | ✅ **已实现**：`core/src/hooks.rs` + `cli/src/main.rs:1076-1162` 接 5 个事件（RoundStarted / ToolStarted / ToolFinished / NodeStarted / NodeFinished / RunFinished）；`docs/schema/config/hooks-json.md` |
| F-5 子 agent | 🟡 半个：「无模型覆盖、无任务交接」 | ✅ **已实现**：`prompt/roles.rs` sidecar `[model]`（`preferred` 模型覆盖 + `thinking` 档位，`#126`/`#173 M4`）+ `agent::delegate` / `councilMembers` |
| F-6 a2a | ❌ 无 | ✅ **已实现**：`cli/src/intercom.rs`（每 TUI 会话一 socket 的 serve 面；`/tell`、ask、handover；ADR-033 M3） |
| F-2 skill | ✅ 已有 | ✅ 仍是（未动） |
| F-7 权限声明 | 🟡 零件齐、未组装 | 🟡 **仍成立**：`EffectivePolicy.approval` 未接闸门（ADR-116 §4） |

## 3. 改法

- 覆盖矩阵表「本仓现状」列逐格按上表改写（每格带**文件指针**，不写「已完成」这种无法核对的断言）；
- 结论段前加一句「覆盖矩阵已按当前实现回填（见 ADR-174 §5 与表内文件指针）」；
- §6 结论表里「**C 侧文件式声明未实现**（`mcp.json` 仍是目标态）」改为「**当时未实现**……**现已补齐**：`mcp_config.rs` + `assembly.rs`」——
  保留「当时」二字是因为那行记录的是**当时的选型结论**，改写成「已实现」会抹掉结论的语境；
- 变更记录追加一行（2026-12-31），不改写历史行（2026-10-05 那两条是当时的事实）。

## 4. 边界（诚实登记）

- 只改「本仓现状」与一句结论指向；**不改**研究结论（「声明式 + 既有原子操作」仍是选型结论）；
- F-7 的「未组装」保持原样（`EffectivePolicy.approval` 未接闸门是**当前**事实）；
- 没做同类文档的全面扫（`docs/design/product/*.md` 其他篇是否也有同型陈旧未核）；
- `roles.md` 里「尚未实现——写了不报错也不生效」那段（`:56`）**未核**（是设计草案页自述口径）。

## 5. 同族第 15 批

「文档的现状列停在某个日期、实现往前走了」——与 ADR-159/160/161 的源码注释同型，
但发生在**设计文档的覆盖矩阵**里。这类矩阵没有机器判据（「✅/❌」是人写的），
只能靠读代码逐格核。
