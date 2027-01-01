# `config.json` 参考

路径：`~/.soxbot/config.json`（或 `$SOXBOT_HOME/config.json`）。改完可 `soxbot config list`
或 `soxbot doctor` 复核。未知顶层键**只告警不拒启**（前向兼容）；写错类型/枚举值会拒启并指名字段。

`soxbot config get <key>` / `soxbot config set <key> <value>` / `soxbot config list` /
`soxbot config path` / `soxbot config edit` 是官方改法（写入前复验，原子落盘）。
全量 schema：`soxbot --print-config-schema`。

## 必填项

```json
{
  "schema_version": 1,
  "defaultProvider": "openai",
  "defaultModel": "gpt-4o",
  "defaultThinkingLevel": "off",
  "sessionDir": "~/.soxbot/sessions",
  "approval": { "mode": "ask" },
  "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" },
  "logging": { "level": "info", "dir": "~/.soxbot/logs" }
}
```

`soxbot --init` 生成的就是上面这份最小模板（幂等：已存在即跳过，`--force` 会先存 `.bak`）。

> **键名风格**：`schema_version` 是 snake_case；其余顶层键是 camelCase；`concurrency`
> 内部三个键是 snake_case。这是规格事实。

## 默认模型与思考档位

| 键 | 取值 | 说明 |
| --- | --- | --- |
| `defaultProvider` | `models.json` 里的 provider 名 | 默认用哪个供应商 |
| `defaultModel` | 该 provider 下的模型 id | 默认模型 |
| `defaultThinkingLevel` | `off` `minimal` `low` `medium` `high` `xhigh` `max` | 思考档位（模型不支持推理时只剩 `off`） |
| `advisorModel` | `provider/model` 或短名 | 可选：顾问模型 |
| `classifierModel` | 同上 | 可选：内部结构化判定用（不注入工具段） |

优先级：命令行旗标（如 `--model` / `--thinking`）> 角色 `<name>.toml` 的 `[model]` > 这里的默认值。

## 审批（`approval`）

```json
{ "approval": { "mode": "ask" } }
```

| `mode` | 行为 |
| --- | --- |
| `auto` | **缺省**：bash 自动放行，不逐条审批 |
| `ask` | 交互内联确认（y / a / n） |
| `deny-bash` | 一律拒绝 bash（模型须换方案或明确上报） |
| `auto-mode` | 读放行；文件写入需同意 |
| `strict` | bash / net / fs 读写全需同意 |

命令行另有 `-a`（本次运行自动批准）、`--no-approve`、`--approval-policy <v>`。
旧键 `approval.laneCConfirm` 已删除：残留会被忽略并告警一行（不报错、不拒启）。

## 并发（`concurrency`）

```json
{ "concurrency": { "max_concurrent_runs": 1, "per_session_max": 1, "queue_policy": "fifo" } }
```

- `max_concurrent_runs`：全局同时执行的 Run 数上限（≥1）。
- `per_session_max`：单会话同时执行上限（≤ 全局值）。
- `queue_policy`：目前只有 `fifo`。

## 超时与重试

| 键 | 缺省 | 说明 |
| --- | --- | --- |
| `timeoutTotalSecs` | 300 | 单轮总预算 `T_total`；`0` = 关闭看门狗 |
| `timeoutFirstByteSecs` | 120 | 首字节超时；`0` = 只关这一项 |
| `retryMaxAttempts` | 10 | 瞬时错误自动重试上限；`0` = 关闭重试 |

瞬时错误（网络 / 5xx / 429 限流 / 首字或空闲超时 / 坏载荷 / 空响应）会退避重试；
确定性错误（400 / 413 / 协议 / 配置）不重试。

## 日志（`logging`）

```json
{ "logging": { "level": "info", "dir": "~/.soxbot/logs" } }
```

`level` 取值：`trace` `debug` `info` `warn` `error`。

## 网络工具（`net`）

缺省启用：`{ "enabled": true, "requireApproval": false }`。其余可用键：
`denyDomains`（域名黑名单数组）、`timeoutSecs`、`maxBodyBytes`、`maxRetries`、
`search.provider`（`ddg` | `searxng`）、`search.baseUrl`、`search.apiKeyRef`、`search.topN`。

## 工具暴露（`tools`）

```json
{ "tools": { "exposure": { "my_tool": "deferred" }, "promptCharsLimit": 20000 } }
```

- 缺省分档：**MCP 工具（wire 名 `mcp_<server>_<tool>`）缺省 `deferred`**——只进
  `tool_search` 的索引，命中后才按需注入工具定义；**内建工具缺省 `full`**（直接进提示）。
- `tools.exposure` 可逐名覆盖，两个方向都行（也可把内建工具设成 `deferred`）。

## 界面与语言

| 键 | 取值 | 说明 |
| --- | --- | --- |
| `lang` | `zh` `en` `ja` | 界面语言；缺省按 `LC_ALL` / `LC_MESSAGES` / `LANG` / 平台 locale 判定，未识别回落 `en` |
| `theme` | 主题名 | `dark` / `light` / `system` / 自定义 |
| `tuiMode` | `regular` `fullscreen` | 缺省 `fullscreen`；`--tui-mode regular` 可临时改 |
| `fullscreenScrollbar` | `auto` `always` `hidden` | 全屏滚动条 |
| `fullscreenWheelScrollLines` | `auto` 或正整数 | 全屏滚轮一次滚几行；缺省 `auto` |
| `fullscreenCopyOnSelect` | 布尔 | 缺省 `true` |
| `priceSource` | `pricemon` `models-dev` | footer 成本的价格源 |
| `currency` | `CNY` `USD` `GBP` `EUR` `JPY` `SGD` `AUD` `KRW` | footer 成本币种 |
| `useKeychain` | 布尔 | 缺省 `false`；凭据解析顺序始终是 ENV 优先，再 keychain |

`lang` / `priceSource` / `currency` 的非法值在 `config set` 时就拒绝（不写脏值）。

## 上下文压缩（`compact`）

缺省启用自动压缩。可用键：`threshold`、`keepRatio`、`maxSummaryTokens`、
`minKeepMessages`、`reserveTokens`、`keepRecentTokens`、`modelOverrides`、
`branchSummary`（子对象：`maxSummaryTokens`、`thinking`——分支摘要用）。

## 子代理（`delegate`）

缺省是保守护栏。可用键：`enabled`、`maxSubagents`（单 Run 累计上限，缺省 8）、
`maxConcurrent`（缺省 4）、`timeoutSecs`（缺省 3600）、`maxTokens`、`councilMembers`、
`chainMaxSteps`、`intercom`。

## 可选段：决策路由（`decision`）

缺段 = 完全不挂载（零配置零变化）。启用时填 `enabled`、`model` / `high` / `mid` / `low`
（均须是 `models.json` 里登记过的 `provider/model`）、`threshold`、`midThreshold`、
`timeoutMs`、`showInTui`。模型本身仍走 `models.json`，不另设凭据。

子段 `approvalAssist`（审批辅助）：`enabled`、`threshold`、`timeoutMs`。

旧键 `jev` 段（0.8.1 形态）读到时会自动迁到 `decision` 并告警，两个版本后移除——
新配置直接写 `decision`，不要写 `jev`（详见 [decision.md](../schema/config/decision.md)）。

## 图片（`images`）

`{ "images": { "autoResize": true } }` —— `models.json` 中每个模型也可单独覆盖。

## 后台任务（`bgTasks`）

`maxRssMb` / `maxCpuSeconds`，缺省两项都不设（不设限）。超限整组收口。

## 默认角色（`role`）

选填；`<home>/roles/<name>.md`。缺省无角色（与不写这个键完全一样）。
daemon 与 TUI 读同一个值（`--role` / `/role` 仍可会话级覆盖）。未知角色名会报错并列出可用清单。

## 父 Run 活性（`run`）

| 键 | 缺省 | 说明 |
| --- | --- | --- |
| `idleTimeoutSecs` | 300 | 无进展判死阈值；`0` = 关闭 |
| `maxWallSecs` | 0 | 墙钟总预算；`0` = 关闭 |
| `eventCapacity` | 256 | 事件总线容量（同时是事件回放的历史窗口） |
| `eventBackpressure` | `drop-oldest` | 队列满时：`drop-oldest` 丢最旧 / `disconnect` 摘除慢消费者 |
