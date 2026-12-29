# ADR-107：`no_reply_needed` 原因值取证与补全（#229 T6 前置）

- 状态：已采纳
- 日期：2026-12-29
- 任务：#229（T6 前置取证）
- 修订：ADR-103 §2 / ADR-104 §5 / ADR-105 §5 / ADR-106 §7 中「原因值未取证」的表述作废

## 1. 背景

T1 事实矩阵 F7 登记：`no_reply_needed` 的四个原因值「以图片形式存在于原文、API 数据无文字、
无法复核」，据此 T3–T5 只保留 `NoReplyReason::Unspecified` 占位，并规定「禁止凭常识编造」。
这条登记**是错的**，本轮取证纠正。

## 2. 取证（事实）

上一轮只读了 `article.content.blocks`。F7 对应的 block 是 `type: "atomic"`、`text: " "`、
`entityRanges: [{key: 0, ...}]`——它是一个**占位符**，内容在 `article.content.entityMap`。
`entityMap` 里 `key=0` 的 `MARKDOWN` 实体逐字如下（取自本地固化的 FxTwitter 响应
`/tmp/fx229.json`，与 `docs/research/issue-229-claude-project-harness.md` 同源）：

```text
mcp__hearthbot__no_reply_needed({
  reason:
    | "nothing_to_add"
    | "not_for_me"
    | "asked_to_be_quiet"
    | "holding_updates"
})
```

- `media_entities` 为空，`cover_media` 为空——原文里**没有**这一段的图片；上一轮把
  `atomic` 块误当成图片。
- 文章对该组取值**只解释了一个**：`holding_updates` 的副作用是「Harness 会在后续重新唤醒
  Coordinator」，唤醒方式即 F8 的 Time Limit / Quiet / Catch-up 三种 Wake。
- 其余三个取值**只有名字、没有解释**。因此：取值名是有据的（逐字可回溯到 entityMap），
  其含义只能按名推断——这一点在代码注释里显式标注（🔍），不冒充原文。

## 3. 决定

`NoReplyReason` 补全为四个变体，`#[serde(rename_all = "snake_case")]` 使 wire 名与原文
字面量逐字一致：

| 变体 | wire 名 | 依据 |
| --- | --- | --- |
| `NothingToAdd` | `nothing_to_add` | 名有据；含义按名推断 🔍 |
| `NotForMe` | `not_for_me` | 名有据；含义按名推断 🔍 |
| `AskedToBeQuiet` | `asked_to_be_quiet` | 名有据；含义按名推断 🔍 |
| `HoldingUpdates` | `holding_updates` | 名有据；**文章明述副作用**：后续重新唤醒 Coordinator |

新增 `NoReplyReason::schedules_followup_wake()`，只有 `HoldingUpdates` 返回 `true`。
这是文章明述的唯一行为差异，落成函数以便 T6 通知分类直接消费，不必在调用点重复 match。

## 4. 验收

- `no_reply_reason_values_match_article_and_side_effect`：四个变体的 serde 名逐字等于原文
  字面量、往返解码一致、且只有 `HoldingUpdates` 的副作用位为真。
- `relay_no_reply_reason_rules`（回归）：`requires_reply == false` 缺原因仍拒绝、
  带原因通过、`requires_reply == true` 带原因拒绝、自环拒绝。
- `relay_no_reply_records_only`（回归）：`requires_reply == false` 不唤醒目标。

## 5. 明确不做

- 不按原因值细分 `TurnOutcome::Completed { requires_followup }`（ADR-105 §5 的细分留给 T6
  通知分类，那里才需要区分「暂存待汇报」与「无话可说」）。
- 不实现 `holding_updates` 的后续唤醒：`schedules_followup_wake()` 只是把文章明述的语义
  落成可查询的判据；真正安排 Wake 归 T6/T9（要接 Wake 记录与持久化）。
- 不替另外三个取值编造行为差异：原文没写，代码里就只有名字。

## 6. 后果

- 上一轮在 T1 矩阵、README、ADR-103/104/105/106 里写的「四原因值以图片呈现、未取证」全部
  更正；`docs/research/issue-229-claude-project-harness.md` 的 F7 行与缺口段改写为取证结论。
- 这类「block 只是占位符、内容在 entityMap」的结构在本文档里出现了 5 次（5 个 atomic 块），
  取证任何引用原文的地方都必须同时读 `entityMap`，不能只看 `blocks`。
- `Unspecified` 占位变体删除：没有代码再引用它，留着会让「未知原因」继续可被构造。
