# `hooks.json` — hooks 声明层（#173 M3 / F-4）

> 声明式 + 既有原子操作（ADR-020）：执行原子 = 子进程 spawn（**不经 shell**——argv 形，
> 载荷经 stdin JSON 传入，杜绝拼接注入面）；监控/超时/策略在 `HookRunner::dispatch_async`。

## 1. 位置与形态

路径：`$SOXBOT_HOME/hooks.json`。**文件存在才装配**；不存在/空 `hooks` = 零声明（非错误）。

```json
{
  "hooks": [
    { "event": "RunFinished", "command": ["/usr/local/bin/notify", "--chan", "dev"],
      "timeoutMs": 3000, "onFailure": "ignore" }
  ]
}
```

## 2. 字段表

| 字段 | 类型 | 必填 | 语义 |
|---|---|---|---|
| `hooks` | array | —（缺 = 空声明） | 条目数组 |
| `event` | string | ✅ | 见 §3 事件域；未知值 ⇒ 报错并列出合法域 |
| `command` | string[] | ✅ | **argv 形**（非空；`argv[0]` = 可执行文件，其余 = 参数）；不经 shell |
| `timeoutMs` | u64 | —（缺 5000） | 超时 kill；`0` = 无限等待（不推荐） |
| `onFailure` | `ignore`\|`inject` | —（缺 `ignore`） | 失败/超时策略（§5） |

## 3. 事件域（`RunEvent` 稳定子集）

`RoundStarted | ToolStarted | ToolFinished | NodeStarted | NodeFinished | RunFinished`

**delta / Usage 等高频类不进 hooks**（每帧 spawn 进程 = 滥用面；终态与工具面才是集成点）。

载荷（hook 进程 stdin，JSON）：

```json
{ "event": "ToolFinished", "fields": { "name": "git", "ok": true, "duration_ms": 120, "summary_len": 45 } }
```

`fields` = 对应变体的字段投影（snake_case；`summary` 只传长度不传正文——hook 可按需自行读取，
避免大输出跨进程复制）。`RunFinished.fields = { ok, outcome }`（`outcome ∈ succeeded | cancelled | failed: <detail>`）。

## 4. fail-closed（同 mcp.json 口径）

JSON 坏 / `hooks` 非数组 / 缺 `event`/`command` / `command` 空或含非串 / 未知 `event` / `onFailure` 值域外
⇒ 启动失败（exit 1），错误定位 `hooks[<i>].<field>`。

## 5. 执行语义（AC-4）

- **不阻塞 run 主路径**：`dispatch_async` spawn + 监控线程后**立即返回**；
- 超时：轮询 `try_wait`（零依赖），到点 `kill` + 等待回收（无僵尸）；
- `ignore`（缺省）：失败/超时仅 stderr 诊断（fail-loud 不静默）；
- `inject`：失败/超时文本压入注入汇集（供下一轮上下文自省）；
- 进程 stdin 载荷写入失败（hook 不读 stdin）不判失败（尽力而为）；
- spawn 失败（命令不存在）= 失败事件（策略判定一致）。
