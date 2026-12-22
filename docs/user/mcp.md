# `mcp.json` 与 MCP 工具

MCP（Model Context Protocol）server 能让 soxbot 多出一批外部工具。声明写在
`~/.soxbot/mcp.json`（或 `$SOXBOT_HOME/mcp.json`）；也可以只用命令行的 `--mcp` 旗标临时加。

## 文件形状

```json
{
  "servers": {
    "weather": {
      "path": "/usr/local/bin/weather-mcp",
      "args": ["--verbose"]
    }
  }
}
```

- 顶层对象必须含 `servers`（对象：server 名 → 定义）。
- 每个 server：`path`（字符串，必填，非空）、`args`（字符串数组，可选）、**其余字段忽略**
  （前瞻兼容）。
- server 名值域 `[A-Za-z0-9._-]{1,128}`。
- `"servers": {}` 合法（= 零声明）。
- 解析是 **fail-closed** 的：任何形态违规都会报错并**定位到字段**（如
  `servers.weather.path: 缺失`），不会静默跳过。
- 完整 schema：`docs/schema/config/mcp-json.md`。

## 命令行覆盖

```text
soxbot --mcp weather=/usr/local/bin/weather-mcp
soxbot --no-mcp
```

合并语义：

- 同名时 **旗标覆盖 mcp.json**，并产一行告警（旗标是显式意图，文件是持久基线）。
- `--no-mcp` 优先于两者，整体禁用 MCP（发现与桥接都跳过）。
- `--mcp <name=path>` 的 `=` 必须有，两端非空，且与 `--no-mcp` 互斥（同时给会 fail-closed）。

## 工具暴露（为什么要关心 `deferred`）

MCP server 往往一次暴露几十上百个工具，全量塞进系统提示会吃掉大量上下文。所以从
S1 起默认策略是：

- **MCP 工具（wire 名 `mcp_<server>_<tool>`）缺省 `deferred`** —— 不进系统提示，
  只进 `tool_search` 的索引；模型想用某个 MCP 工具时先用 `tool_search` 搜，
  命中后才把该工具的完整定义按需注入（**单次最多注入 12 个**，超出会提示缩小关键词）。
- **内建工具缺省 `full`**（直接进提示）。

按需调整（`config.json`）：

```json
{ "tools": { "exposure": { "mcp_rea_grep": "full" }, "promptCharsLimit": 20000 } }
```

- `tools.exposure` 可逐名覆盖：可以把某个 MCP 工具改回 `full`，也可以把内建工具设成 `deferred`。
- `tools.promptCharsLimit` 是工具段的字符上限阈值。

## 排障

- **server 起不来 / 握手失败**：是**诚实报错**（fail-closed），不会静默降级成"少一个工具"。
  先确认 `path` 可执行、`args` 正确。
- **解析报错指名字段**：按提示修 `mcp.json` 那一项即可，一次只报第一个错误（改完再跑）。
- 只想临时不挂 MCP：加 `--no-mcp`。
