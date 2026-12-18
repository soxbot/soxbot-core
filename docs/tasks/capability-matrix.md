# 能力归类清单（#203 AC-8 / Epic #202 M1）

> 判据（§3 #203）：**不是所有 `/` 命令都是能力**。
> 归类为「能力」的命令必须已登记进 `crates/core/src/capabilities.rs::CAPABILITIES`
> （双面齐备或显式声明 `human_only`）；其余三类不得进注册表。
> 本清单与注册表由 `scripts/check-capability-matrix.sh` 双向核对（能力行）。

## 1. 能力（已登记，11 项）

| id | 显式面 | 工具面 | 人类专属 | 自动触发 | 代价 | 爆炸半径 | 证据形状 |
|---|---|---|---|---|---|---|---|
| policy | /policy | — | ✔ |  | free | hard-to-reverse | config-readback |
| advisor | /advisor | advisor |  |  | expensive | reversible | tool-pair |
| delegate | /spawn | delegate |  |  | expensive | wide-reversible | settle-tuple |
| skill | /skill | skill |  |  | cheap | reversible | tool-pair |
| learning_edge | /verify | — |  | ✔ | free | reversible | journal-tail |
| subagent_send | /send | — | ✔ |  | cheap | wide-reversible | journal-tail |
| subagents | /subagents | — | ✔ |  | free | reversible | journal-tail |
| council | /council | — | ✔ |  | expensive | reversible | tool-pair |
| ask | /ask | — | ✔ |  | expensive | reversible | journal-tail |
| tell | /tell | — | ✔ |  | cheap | wide-reversible | journal-tail |
| handover | /handover | — | ✔ |  | cheap | hard-to-reverse | journal-tail |

注：`/tell`（含 `/peers` 发现面）当前**无模型工具**；`council`/`ask`/`handover` 同理 ——
`human_only=true` 显式声明，模型面缺席是**登记的事实**而非遗漏（I1 收紧分支）。

注（#208 M4）：`learning_edge` 是**自动触发型**（`auto_triggered=true`）——由 run
结算自动触发，无模型工具面、无人类介入面（零介入裁决）；I1 对该形态的「双面」
= `/verify` 验证面 + journal 证据面（`ConstraintLifecycle` 事件流）。

## 2. 语法糖（不登记为能力；等价动作已登记）

| 命令 | 等价于 | 说明 |
|---|---|---|
| /chain | delegate（多次） | rolling 接力链：同一子代理逐棒续跑，是 `/spawn` 的编排语法糖 |
| /skill:\<name\> | /skill | pi 肌肉记忆兼容前缀 |
| /skill copy \<id\> | /skills | 内置技能复制到用户层 |
| /peers | — | /tell 的发现面（列出可插话会话） |

## 3. 纯 TUI / 会话操作（不登记为能力；不进 prompt）

| 命令 | 类别 |
|---|---|
| /new /resume /fork /clone /name /session /tree /export /import /runs /cancel | 会话文件操作 |
| /model /thinking /role /plan /settings /theme /hotkeys /login /logout | 本地设置/连接 |
| /compact /context /view-prompt /status /logs /reload /skills /cap | 诊断/视图 |
| /copy /quit | TUI 操作 |
| /attach /detach | daemon 监看（本地 UI 通道） |

注（#208）：`/verify` 是**能力的验证面**（G4a `#203` 引入），不是独立能力——
它对每个已登记能力逐个跑自检；`learning_edge` 的显式面即取它。`/cap` 是注册表
只读视图（诊断类）。

未登记命令若日后长出模型面，**必须先登记进 CAPABILITIES**（门禁红 otherwise）。
