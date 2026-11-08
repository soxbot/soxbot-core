# `mcp.json` — MCP server 声明（#173 M1 / ADR-020 F-1）

> 真源：本文件（schema）；解析实现：`crates/core/src/mcp_config.rs`（纯函数 fail-closed）；
> 加载点：`build_mcp_pool`（`crates/cli/src/main.rs`，`-p` 与 TUI 两口共用）。

## 1. 位置与形态

路径：`$SOXBOT_HOME/mcp.json`（`~/.soxbot/mcp.json`）。**文件存在才加载**；不存在 = 零声明（非错误）。

```json
{
  "servers": {
    "weather": { "path": "/usr/local/bin/weather-mcp", "args": ["--verbose"] },
    "fs":      { "path": "/opt/fs-mcp" }
  }
}
```

## 2. 字段表

| 字段 | 层级 | 类型 | 必填 | 语义 |
|---|---|---|---|---|
| `servers` | 根 | object | ✅ | name → 定义 的 map（map 形天然防重名） |
| `path` | `servers.<name>` | string | ✅ | MCP server 启动命令（可执行文件路径；非空） |
| `args` | `servers.<name>` | string[] | — | 启动参数（缺省 `[]`） |
| *其他* | `servers.<name>` | any | — | **忽略**（前瞻兼容——schema 只增不改） |

约束：

- **`name` 值域**：`[A-Za-z0-9._-]{1,128}`（与 `--mcp` name 同口径 = F4 值域）；
- 工具名前缀规则不变：`mcp_<server>_<tool>`（`#108-T3` 结构性防撞）；
- 空 `servers` 对象 = 合法（零声明）。

## 3. fail-closed 错误定位（AC-1）

任何非法形态 ⇒ 启动失败（exit 1），错误信息**定位到字段**：

| 违规 | 报错定位 |
|---|---|
| JSON 解析失败 | `<root>: JSON 解析失败：…` |
| 缺 `servers` | `servers: 缺失（顶层须为 {"servers": {...}}）` |
| name 违值域 | `servers.<name>: name 不符值域 …` |
| 缺 `path` | `servers.<name>.path: 缺失（必填）` |
| `args` 非数组/含非字符串 | `servers.<name>.args` / `servers.<name>.args[<i>]` |
| 连接失败 | `MCP connection failed: …`（沿用 `#108-T3` fail-closed） |

## 4. 合并语义（AC-2，评审定稿口径）

| 输入 | 行为 |
|---|---|
| 仅 `mcp.json` | 按声明加载 |
| 仅 `--mcp name=path` | 按旗标加载（既有行为，零变化） |
| 同名双声明 | **旗标覆盖**文件项 + stderr 告警（旗标 = 显式意图，文件 = 持久基线） |
| `--no-mcp` | **整体禁用**（文件 + 旗标都跳过——既有语义） |

加载顺序：按 name 字典序（跨平台 JSON 对象序不一致 ⇒ 确定性优先）。

## 5. 与既有面的关系

- 不改 `McpPool`/`McpServerConn`（既有原子操作——ADR-020：声明层落在原子操作上）；
- `--mcp` 解析产物与文件声明**同构**（`McpFileSpec` ⇒ `McpServerSpec` 零映射）；
- `--mcp` 的 `args` 旗标面仍为裸路径（S4 范围）；`mcp.json` 开放 `args`。
