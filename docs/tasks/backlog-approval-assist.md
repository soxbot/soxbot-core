# Backlog — 审批辅助消费面（`plan-approval-assist` 拆解）

> 产出自 `socratic-plan` 确认稿（docs/tasks/plan-approval-assist.md，业主裁定 1A/2A/3A/4A/5A）+ `to-backlog`。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-approval-assist.md`
- 关联 Issue：#211
- 确认日期：2026-07-26
- 状态：done（2026-07-26）

## 1. 范围摘要

- Goal: 为审批 `ask` 档提问挂上决策模型旁路建议（choice `allow/escalate` + Noul 门双闸，fail-closed），建议以 journal 行 + TUI 提示行呈现，不拦截不等待；审批主链路语义零变化。
- Acceptance criteria:
  - `PromptHook` 签名 `Fn(&ApprovalRequest)`，`ApprovalRequest{kind, text, blast_radius}` 在闸门层构造；TUI/daemon 两桥零语义变化；
  - `JevTransport::approval_assist()` 双闸：`allow && noul ≥ threshold` ⇒ Allow，其余一律 Escalate（含 Unclear/Unavailable/解析失败）；
  - `decision.approvalAssist{enabled:false, threshold, timeoutMs}` 子段全链（解析/known_keys/schema/校验），缺段即关；
  - 仅 `ask` 档触发；hook 返回延迟不含判定耗时（旁路）；
  - journal `approval-assist` 行（op/kind/advice/prob/target/evidence）；TUI 建议行；
  - wire 抓包钉板出域面（仅 kind+text，`model/state/questions` 三键）；
  - live 标定判例入档（收口前软门禁，R3）。
- Out of scope:
  - 建议绑定默认键（访谈 1C，未裁定）；
  - 独立 `approvalModel`（访谈 5B，未裁定）；
  - auto/deny 档的任何模型参与。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| A1 | 类型化请求上下文：`ApprovalRequest{kind, text, blast_radius}` + `PromptHook` 签名改造；kind 在闸门层按调用入口分类；两桥与测试构造点随签名同步 | — | 全 workspace 测试绿；两桥行为逐字节不变（既有测试不改断言即过）；钉板：ApprovalRequest 构造 + hook 收到类型化入参 | `core/src/tools/approval.rs`、`host/src/bridge.rs`、`runtime/src/run.rs`（测试）、`shell-tui/src/app.rs`（测试） | M | done (`2c07763`) |
| A2 | 判定协议：`JevTransport::approval_assist()` + 题面常量（带 kind）+ `ApprovalAdvice{Allow, Escalate}` + fail-closed 映射 | A1 | 钉板：allow 判例 / escalate 判例 / noul 门拦截 / 不可用 fail-closed；wire 抓包（AC-3） | `core/src/provider/{jev,mod}.rs` | M | done (`2cb57a4`) |
| A3 | 旁路接线 + TUI 建议行：run 侧独立任务发起判定；`RunEvent::ApprovalAdvised`；TUI `⚡ jev: 低风险 0.94` / `⚡ jev: 建议人工确认`；迟到建议容忍 | A2 | 钉板：hook 返回延迟不含判定耗时（AC-4）；TUI 行渲染 | `runtime/src/run.rs`、`core/src/agent/events.rs`、`cli/src/{tui_bridge,tui_session}.rs` | M | done (`269eb9d`) |
| A4 | journal 观测：`approval-assist` 行（advice/kind/excerpt/prob/choiceProb/priorApprovals/detail） | A2 | journal 断言：字段齐全、证据含 choice/noul prob | `runtime/src/run.rs` | S | done (`aeb4de2`；`269eb9d` 只接了 TUI 队列、journal 未落——复核时发现并补遗) |
| A5 | 守卫 + 配置：`decision.approvalAssist` 子段全链；缺段/关闭 ⇒ 旁路不发起；仅 `ask` 档触发；装配缺失 ⇒ 一次性 warning + 旁路禁用 | A2 | 钉板：关闭时审批路径逐字节不变（AC-1）；auto/deny 档不发请求（AC-5）；值域校验 | `runtime/src/{config,error}.rs`、`core/src/i18n/messages.rs` | S | done (`269eb9d`) |
| A6 | 会话级重复识别：相同 `(kind, text)` 已被人批准 N 次 ⇒ 建议行追加 `(会话内已批准过 N 次)` | A3 | 钉板：首次无标记、批准后再次提问带计数；纯观测不改语义 | `runtime/src/run.rs`、CLI 渲染 | S | done (`269eb9d`) |
| A7 | 收口：`decision.md` 键表加 approvalAssist；live 标定判例入档（bash 只读/工作区写/越界写/off-topic 各 ≥3 例）；Issue #211 评论说明两目裁定；fastlane 记账 | A3, A4, A5, A6 | 文档无死链；标定判例表落档；准确率不足 ⇒ 记录并暂停发布（R3） | `docs/schema/config/decision.md`、`docs/design/modules/decision-routing.md`、`fastlane.md` | S | done |

## 3. 关键路径与并行度

- 关键路径：A1 → A2 → A3 → A7
- 可并行：A4 / A5 / A6（均只依赖 A2 或 A3；改动面若与 A3 连体则一并提交）
- 备注：A1 是硬前置——hook 签名变更波及两桥与测试构造点，A1 不全绿不得进 A2。

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-07-26 | A1 | 2c07763 | unit,coverage,ci-check,conformance,standard | 全绿 2206 | 两桥零语义变化（既有断言不改即过） |
| 2026-07-26 | A2 | 2cb57a4 | unit,coverage,ci-check | 全绿 2211 | 5 钉板含 wire 出域面 |
| 2026-07-26 | A7 live 标定 | （随收口提交） | — | 9/12；安全向零误放行；fs_write 信息缺口记已知限制 | 见 decision-routing.md §审批辅助 live 标定 |
| 2026-07-26 | A3–A6 | 269eb9d | unit,coverage,ci-check,conformance | 全绿 2214 | 入口级 3 钉板；A6 prior>0 路径留真机验证（双 tool_call stub 未做）。**复核更正**：此提交的 A4 未落地（journal 无行）、`approvalAssist.timeoutMs` 未生效、`showInTui=false` 会丢弃建议 |
| 2026-07-26 | A4/D5 补遗 | aeb4de2 | unit,coverage,ci-check,standard | 全绿 2217 | journal `approval-assist` 行（sink 单一映射点）；`with_timeout` 子段超时生效；`showInTui=false` 仅关 TUI 行。新增 3 钉板 |
