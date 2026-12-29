# ADR-117：层 5 实发字节带 provenance（AC-8 收口）

- 状态：已采纳
- 日期：2026-12-30
- 任务：#231 后续（AC-8 的最后半句）
- 前置：ADR-109（上下文来源与视图一致性）、ADR-116（W1 接线）
- 轨道：轻轨（`contract_check=1`，本 ADR 与代码同提交）

## 1. 背景

ADR-116 的 W1 把层 5 的**预算与优先级**接到 `plan_context`，但留了一条尾巴
（当时写在「诚实边界」里）：**层 5 的字节仍不含 provenance 行**，理由是「黄金前缀
快照会破」。

实际核查后这条顾虑不成立：`golden_prefix_literal_snapshot` 的 fixture 是
`fixture(&[])`（**空**上下文文件），层 5 在那条快照里是占位 `(no context files)`；
带文件的层 5 形状**没有任何快照钉死**。

于是「AC-8 的判据对象」悬着：`view_matches_assembly(injected_text)` 要求实发文本里
**有** provenance 行（判据 ③），而层 5 不给 ⇒ 判据只能拿手拼文本跑，等于没判。

## 2. 裁定

**层 5 的字节 = `ContextPlan::render_injected()` 的输出。** `prompt::assembly` 的
`render_context_files` 不再自己排版（原 `### context file i: path` 排版逻辑删除），
只做「discovery → 上下文项（带 `level`）→ `plan_context` → `render_injected()`」。

三件事因此成立：

1. **唯一渲染器**：`render_injected`。原先存在两份渲染（`render_context_files` 与
   `render_injected`），它们会对同一 `ContextPlan` 给出**不同的字节**——同一事实两个计算点。
2. **层 5 实发带 provenance**：`[project-instructions] <path> @ <version> (N bytes)`，
   每项一行，紧跟原 `### context file i: <path>` 段头与正文。
3. **AC-8 判据有了真实判据对象**：`segments[4].content`（装配真的产出的字节）喂给
   `ContextPlan::view_matches_assembly`；`/view-prompt` 视图里同样看得见 provenance 行
   （同一份 `ContextPlan`）。

**呈现序不变**：`render_injected` 按 `level` 升序排（用户级 0 / 项目级 1..n），外层在前、
最内层最后 —— 与 `prompt::discovery` 的既有约定一致。

**摘要行措辞统一**：`render_injected` 的尾部摘要从 `skipped N item(s)` 改为
`skipped N file(s)`（与层 5 既有测试 `tc_f11_3_...` 断言一致；同一件事不该有两种数法）。

## 3. 代价 / 风险

- **前缀字节变长**：每条上下文项多一行 provenance（约 60–100 字节/项）。缓存前缀仍然是
  **同配置 ⇒ 同字节**（判据对象是 `prefix_text`，与确定性无关的只是长度）。
- **`token_baseline` 不受影响**（它用固定合成语料，不走层 5）。
- 若有外部快照断言「层 5 不含 `[` 开头行」——核查后**不存在**这样的测试。

## 4. 测试

| 测试 | 钉住什么 |
| --- | --- |
| `tc_ac1_1_context_plan_drives_assembly_and_view_matches`（改动） | 判据对象从手拼文本改为**装配层真实字节**；去 provenance ⇒ 假；层 5 确实以 provenance 行开头 |
| `tc_ac1_1_view_prompt_shows_context_provenance`（新增） | `/view-prompt` 视图与实发含**同一条** provenance 行；同源判据为真 |
| `tc_ac1_1_context_plan_oversized_still_truncates_in_place`（既有） | oversized 就地截断 + 标记不丢（走 `render_injected` 后仍成立） |

全量 `cargo test --workspace` 绿。

## 5. 后果

- ADR-116 里「裁定 3（provenance 只进诊断视图）」**被本 ADR 推翻**（ADR-116 §2 已同步）。
- `prompt::assembly::render_context_files` 变薄：只剩 discovery → 项 → plan → 渲染委托。
- AC-8 的「`/view-prompt` 与实际装配一致」现在有**真实**的机械判据（此前只有手拼文本）。
