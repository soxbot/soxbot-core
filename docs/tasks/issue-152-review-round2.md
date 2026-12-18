# Issue #152 复评报告（S2.1 · issue-reviewer 第 2 轮）+ 主 Agent 复核

- 评审模型：`jingyuan/glm-5.3`（thinking high，只读）
- 评审对象：Issue #152 **v2 修订版正文** + 评论「S2 独立评审报告 + S2 修订台账」+ Issue #153（spike）+ 本目录第 1 轮报告
- 运行：async run `bee1c96c-2098-42e4-bfbd-ea811dc0a2a5`（mission `0000238e`）
- **结论：可进 S3**（blocker=0 / major=0 / minor=4 / nit=1）
- 第 1 轮报告（需修改：2 blocker / 7 major / 9 minor）：[`issue-152-review.md`](issue-152-review.md)

## 1. 第 1 轮 18 项 finding 的逐条清零状态（复评者独立核实）

| 原编号 | 级别 | 当前状态 | 依据 |
| --- | --- | --- | --- |
| B1 | blocker | **已清零** | §6.2.1 + §9 T0 + #153 已立项（OPEN）；B1 判定选 **(i)** |
| B2 | blocker | **已清零** | §6.7 列 3 处 match 点；独立核实：**2 处无通配臂 + 1 处有通配臂**，无遗漏第 4 处；不加 `#[non_exhaustive]` 决策成立 |
| M1 | major | **已清零** | §6.5 通则「已产生任何有效载荷即不可重试」+ 4 中间态枚举 |
| M2 | major | **已清零** | §6.2 固定 300s + config 覆盖 + 置 0 可关；§13 #1 裁决 (a) 生效 |
| M3 | major | **已清零** | AC-11a / AC-11b 拆分 + 两条 TC |
| M4 | major | **已清零** | §3.3 A1 更正为两条路径（3015+3121） |
| M5 | major | **已清零** | §11 更正为「Mock 已存在、18 处使用」 |
| M6 | major | **已清零** | §5 范围已新增（In / Out / 非目标，5 条 Out of scope） |
| M7 | major | **已清零** | §6.5 退避 7s + ≤ `T_total` 剩余预算 |
| m1–m9 | minor | **已清零（9/9）** | 措辞统一 / 检查时机 / API 特异性 / R3 优先 / proto 路径 / E8 行号 / 图引用 / 覆盖率口径 / §13 拆分 |
| | | **统计：2 blocker + 7 major + 9 minor 全部清零** | |

## 2. B1 判定（复评者单独小节，选 **(i) 已可清零**）

理由（复评者原文要点）：

1. **机制无法在文档内定案属客观事实**——ureq 3.4.2 `Config`/`ConfigBuilder` 确无 `connector`，
   只能走 `Agent::with_parts`（`agent.rs:130`）并经 `Connector::chain`（`transport/mod.rs:120`）穿 TLS 链；
   rustls 在 read 超时下是否判连接 poisoned、`Transport` trait 约束是否允许——**必须实测**，推理不可定。
2. **前置 spike 是正当前置，不是转移**——#153 已立项且有完整「假设/实验设计/**采数前登记的判定规则**/覆盖率豁免声明」；
   T2 **显式依赖** #153 结论 + ADR。
3. **设计已可执行**——T1（类型与 `classify()`）、T4（TUI 自救兜底）、T5（契约 ③ 渲染）**均与 T0 解耦**；
   **进 S3 后可立即启动 T1/T4**，T2/T3 并行等 #153。
4. **§12 checklist 已把「T0 spike 完成且 ADR 决议」登记为完成门条件**（非 S3 准入条件）。

> **后果**：#152 **可进 S3**；S3 规划须把 **T0 → T2 → T3** 标为关键路径。

## 3. B2 穷尽性核实（复评者独立搜索，与正文 3 处对照）

**方法**：`grep -rn "match.*RunEvent\|match ev\|match &ev" crates/ --include=*.rs` + 逐一判通配臂。

| # | 位置 | 函数 | 通配臂 | 编译器强制 | 正文是否列出 |
| --- | --- | --- | --- | --- | --- |
| 1 | `tui_bridge.rs:22`（fn@21） | `translate_run_event` | **无**（10 变体全显式） | ✅ | ✅ 列出（标「无通配臂」） |
| 2 | `runtime/run.rs:159`（fn@150） | `make_journal_sink` | **有** `_ => None`（@**225**） | ❌ | ✅ 列出（标「逐臂映射」，未误标） |
| 3 | `runtime/run.rs:1040`（fn@1037） | `RpcProjector::project` | **无**（末臂显式列举） | ✅ | ✅ 列出（标「无通配臂」） |
| 4 | `tui_style.rs:235` | `wrap_stream_push` | **有** `_ => t`（@278） | ❌ | 未列出（**正确**：`Retrying` 无文本需包裹） |
| 5 | `tui_session.rs:1814` | TUI 渲染 match | **有** `_ => {}`（@1914） | ❌ | 未列出（**正确**：经 `translate_run_event` 处理） |

**结论**：真正**无通配臂**的穷举点 **恰好 2 处**（#1、#3），正文均已列出；#2 有通配臂但设计上需加臂（落盘），
正文**正确区分**了「无通配臂」与「逐臂映射」。**不存在遗漏的第 4 处**。
`RunEvent`（`crates/core/src/agent/events.rs`，10 变体）**确无** `#[non_exhaustive]`；
「不加」的决策理由成立（跨 crate 消费时编译期强制更新，加了反而迫使下游写通配臂、掩盖漏处理）。

## 4. 本轮 Findings（4 minor + 1 nit，均不阻塞 S3）

| # | 级别 | 位置 | 问题 | 影响 | 处置 |
| --- | --- | --- | --- | --- | --- |
| F1 | minor | §8 / 评论 / fastlane | TC 实际 **18 行**，正文评论与 fastlane 声称「17 条」（漏计 TC-REG-1） | 实现者按 17 核对会漏 TC-REG-1 | ✅ **已修正**：§8 增「TC 共 18 条（17 条对应 AC + 1 条回归 TC-REG-1）」；旧评论/fastlane 的笔误在 S2.1 评论与本次 fastlane 行中更正 |
| F2 | minor | §5 Out of scope ① / §10 末行 | 两处写「另立 Issue」但 `gh issue list` 中**无对应 Issue**（#151 是 advisor 功能，非超时缺陷） | 同源缺陷无追踪，可能遗忘 | ⏳ **升为 §13 #5 待裁**；正文措辞已改为「另立 Issue（**编号待补**，见 §13 #4/#5）」以**不再出现假陈述** |
| F3 | minor | §6.5 退避段 | 「总重试耗时上限 7s」歧义（字面可读成含 3 次请求本身时间 ≈ 90s） | 实现者可能误实现 | ✅ **已修正**为「**退避睡眠合计上限 7s（1+2+4）**」，与「≤ `T_total` 剩余预算」分开表述 |
| F4 | minor | §6.5 中间态表 | 表头称「逐条枚举」但缺第 5 种「已收 `Usage`、零 `TextDelta`/`ToolCallDelta`」（通则已覆盖，表未列） | 只看表者可能漏判 | ✅ **已补行**：新增该行并注明「通则已含 `Usage`，此处显式列出」 |
| F5 | nit | AC-13 | 「事件流 + 正文 + 终态三者不变」未定义各自取值点与比对方式 | 回归判定依赖人工判断 | ✅ **已修正**：Then 改为「① 事件序列（`Vec<RunEvent>` 序列化）+ ② 聚合正文（String）+ ③ 终态（`RunOutcome`）与基线 fixture **逐项比对**」；TC-AC13-1 同步 |

## 5. 主 Agent 复核台账（不采信转述，逐条复跑）

| 被复核项 | 复评者结论 | 我的复跑命令与结果 | 一致？ |
| --- | --- | --- | --- |
| F1 TC 计数 | 18（非 17） | `gh issue view 152 --json body -q .body \| grep -c "^\| TC-"` ⇒ **18**；`^\| AC-` ⇒ **15** | ✅ 一致，**我原声称的 17 为笔误** |
| B2 `make_journal_sink` 有通配臂 | 有 `_ => None` @224 | `grep -n "_ => None" crates/runtime/src/run.rs` ⇒ **225**（非 224） | ✅ 一致（行号微差 **1 行**，不影响结论） |
| B2 `tui_style.rs` 有通配臂 | `_ => t` @278 | `grep -n "_ => t" crates/cli/src/tui_style.rs` ⇒ **278** | ✅ 一致 |
| B2 `tui_session.rs` 有通配臂 | `_ => {}` @1914 | `grep -n "_ => {}" crates/cli/src/tui_session.rs` ⇒ **1914** | ✅ 一致 |
| proto `oneof body` | `envelope.proto:24` | `grep -n "oneof body" proto/soxbot/v1/envelope.proto` ⇒ **24** | ✅ 一致 |
| 环境 D1–D5 | 提交/行数/工作树/fastlane | 与我在上一轮实际执行的命令结果一致 | ✅ 一致 |

**复核结论**：复评者**全部关键事实准确**（唯一偏差为 1 行行号）。第 1 轮我方 4 处实证更正亦被其独立复跑确认。

## 6. 结论与流转

- **#152 已满足 S3 准入**（blocker / major 清零）。
- 本轮 4 minor + 1 nit：**4 项已当场修正**（F1/F3/F4/F5），**1 项（F2）升为 §13 #5 待业主裁决**。
- 开工次序：**T1 + T4 可立即并行**（与 T0 解耦）；**T2/T3 待 #153 出 ADR 结论**。
- 依据纪律：`docs/tasks/issue-53.md` AC-1（评审产出落盘 + 主 Agent 机械对账 + 关键断言逐条复跑）。
