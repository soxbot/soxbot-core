# Plan · 审批辅助消费面（Issue #211）

> 状态：已确认（业主裁定 1A/2A/3A/4A/5A，2026-07-26）
> 前置：decision-model Epic（S1–S6）+ 3tier Epic（T1–T5）已收口；`JevTransport::route()`（choice + Noul 双闸）为生产验证过的架构基线。
> 关联：Issue #211；拆解台账 `backlog-approval-assist.md`。
> 备注：本文首次落盘于 2026-07-26——此前会话中曾误报「已提交 7c58f60」，该提交不存在，以本文件为准。

## 业主裁定（2026-07-26 访谈轮）

| # | 决策 | 裁定 |
| --- | --- | --- |
| D1 | 建议在链路里的位置 | **A：纯旁路观测**——审批请求产生时**并行**发判定（不阻塞提问），建议以 journal 行 + TUI 提示行呈现，`y/a/n` 完全由人按；零延迟代价、审批主链路逐字节不变 |
| D2 | 出域内容 | **A：类型化请求上下文**——`PromptHook` 签名由 `Fn(&str)` 扩为 `Fn(&ApprovalRequest)`，`ApprovalRequest{kind: Bash/FsWrite/FsRead/Net, text, blast_radius}`；Jev 题面写明操作类型；TUI/daemon 两桥零语义变化 |
| D3 | 判定协议 | **A：choice 两目 `allow/escalate` + 独立 Noul 门**（「该操作是否低风险、无需人工确认」）；双闸：`allow && noul ≥ threshold` 才给 allow 建议，其余一律 escalate；**fail-closed**——不可用/超时/不达标/解析失败 ⇒ Escalate |
| D4 | 触发范围 | **A：仅 `ask` 档的全部提问**（bash/net/fs 写/fs 读，凡到 hook 的都判）；auto/deny 档不判（判了无人消费） |
| D5 | 配置面 | **A：`decision.approvalAssist: { enabled: false, threshold: 0.7, timeoutMs: 800 }` 子段**，复用 `decision.model` 单一决策模型；缺段即关 |

### 与 Issue 原文的差异

- Issue「目标」段写 `allow / deny / escalate` 三态；「语义要点」段与 D3 裁定均为 `allow/escalate` 两目（deny 语义由 escalate 承载）。**以两目为准**，Issue 关闭时在评论中说明。
- Issue「零配置不变式」提到 `jev.approvalAssist`；decision-model Epic 后 `jev` 段已废弃迁移为 `decision`，**以 `decision.approvalAssist` 为准**。
- Issue AC-4「不拦截不等待判定完成」由 D1 纯旁路满足（判定在独立请求中发起，提问不等它）。

## 事实面（已核，2026-07-26）

- `PromptHook` 真源：`crates/core/src/tools/approval.rs`（类型别名 `Fn(&str) -> PromptAnswer + Send + Sync`）；**非** `agent/approval.rs`。
- 审批主链路：`ApprovalStack`（六档 mode）→ `LedgerGate`（拒绝台账）→ `BlastRadiusGate`（Lane C 硬拒，纯规则）→ 各档闸门 → `PromptHook`。
- 提问两消费面：TUI `ask_rx` 收文本 → `approval_prompt_line` 两行式渲染 → `y/a/n` 键盘；daemon `rpc_approval_hook` 发 `ApprovalRequested{approval_id, run_id, tool, summary}` 帧 → 阻塞等应答，超时 Deny。
- Jev 原语：`JevTransport::classify(question, options)` 单发 choice、无 Noul 门（无生产消费面）；`route()` 是 choice+Noul 两发（生产消费面）。
- `Classifier`（chat 面）有 `classify_with_policy` 把 Noul 门内建成策略；Jev 面无对应物——D3 需在 `JevTransport` 侧新增 `approval_assist()`。

## 方案要点

1. **类型化上下文**（D2）：`ApprovalRequest` 在闸门层构造——kind 按调用入口分类（`approve_bash` ⇒ Bash，fs 写路径 ⇒ FsWrite，fs 读 ⇒ FsRead，net ⇒ Net），`text` 为现有一段文本，`blast_radius` 透传现有 `blast_radius::classify` 结果（可观测用，不改变闸门判定）。
2. **判定协议**（D3）：`JevTransport::approval_assist(&ApprovalRequest) -> ApprovalAdvice`。两发独立请求（与 `route()` 同构）：第 1 发 choice `["allow", "escalate"]`，题面含操作类型与文本；第 2 发 Noul 相关性门。映射：`allow && noul ≥ threshold` ⇒ `Allow`；其余（含 Unclear/Unavailable/解析失败）⇒ `Escalate`。`ApprovalAdvice` 透传证据（choice prob、noul prob、evidence）供 journal。
3. **旁路接线**（D1）：run 侧在 hook 调用点旁路发起判定（独立任务，不进入 hook 同步路径）；结果经 `RunEvent::ApprovalAdvised` 派发：TUI 渲染 `⚡ jev: 低风险 0.94` / `⚡ jev: 建议人工确认`；journal 落 `approval-assist` 行（op/kind/advice/prob/target/evidence）。
4. **守卫**（D4/D5）：`decision.approvalAssist.enabled=false` 或缺段 ⇒ 旁路不发起（审批路径逐字节不变，AC-1）；仅 `ask` 档触发；装配期 `decision.model` 缺失/无 role ⇒ 旁路静默禁用 + 一次性 warning（沿用路由 fail-open 装配语义——审批辅助自身是观测面，不禁用会话）。
5. **重复识别**：会话内相同 `(kind, text)` 已被人批准 N 次时，建议行追加 `(会话内已批准过 N 次)`——纯观测标记，不改变审批语义，不进入 auto 档。
6. **出域**：仅发 `kind` 标签 + `text`；不带会话历史/系统提示/工作区内容；请求体沿用 `model/state/questions` 三键；wire 抓包测试钉板（AC-3）。

## 验收口径

- AC-1：`approvalAssist` 缺省/关闭 ⇒ 审批路径逐字节不变（回归测试钉板）。
- AC-2：判定不可用/超时/不达标 ⇒ `Escalate`（fail-closed），journal 留痕。
- AC-3：wire 请求体抓包测试钉板出域面（仅 kind+text，三键）。
- AC-4：建议不拦截不等待——提问延迟与关闭时逐字节一致（测试钉板：hook 返回延迟不含判定耗时）。
- AC-5：仅 `ask` 档触发；auto/deny 档不发请求（测试钉板）。

## 改动面预估

`core/src/tools/approval.rs`（ApprovalRequest + hook 签名）、`core/src/provider/jev.rs`（approval_assist + 题面常量 + ApprovalAdvice）、`host/src/bridge.rs`（两桥随签名同步）、`runtime/src/config.rs`（approvalAssist 子段 + known_keys/schema/校验）、`runtime/src/run.rs`（旁路接线 + journal + 守卫 + 重复识别）、`core/src/agent/events.rs`（RunEvent::ApprovalAdvised）、`cli/src/{tui_bridge,tui_session}.rs`（建议行渲染）、shell-tui 测试构造点、`docs/schema/config/decision.md`（approvalAssist 键表）、`fastlane.md`。

## 风险

- hook 签名变更波及 TUI/daemon 两桥与 3 个测试模块构造点——A1 必须先于 A2 落地并全绿，否则后续切片无锚点。
- 建议行的「习惯性放行」风险：Allow 建议若准确率不足，人会在噪声中习惯性按键——T4 式 live 标定（建议本次一并做：bash 只读/工作区写/越界写/off-topic 各 ≥3 例）作为收口前软门禁。
- 旁路判定与提问竞态：建议行可能在人已按键后才到达——TUI 面需容忍迟到建议（不改变已做出的裁决，仅渲染）。

## 未决项

- 无——五项均已裁定。W1：`blast_radius` 是否进题面（首版进，作为上下文；若 live 标定显示其对 choice 产生偏置则移出）。
