# ADR-109：Project instructions / knowledge / context provenance（#229 T7）

- 状态：已采纳
- 日期：2026-12-29
- 任务：#229 T7（依赖 T2 领域模型）
- 前置：ADR-103 §1（Project 认知边界 + 默认隔离 + 「文件存在不自动成为 knowledge」）、
  ADR-030（上下文 provenance：工具输出是数据不是指令）、ADR-104（原意引用）、
  ADR-106（Relay）
- 落地：`crates/core/src/project/context.rs`（纯判定层，18 个单元测试）
- 轨道：轻轨（契约层，不做 I/O）

## 1. 决定

AC-8 要求「instructions、knowledge、session history、memory、原始消息、Thread relay 的
来源和版本可诊断；`/view-prompt` 与实际装配一致」。本 ADR 把这件事落成五个可机械判定的
部件：**六类来源的封闭集与固定次序**、**Project registry**、**显式知识边界**、
**带来源/版本的上下文项**、**上下文计划（预算 + 诊断视图与实发一致）**。

不做 I/O：读文件仍归 `prompt::discovery`，六层渲染仍归 `prompt::assembly`，本层只回答
「哪些上下文允许进、按什么次序、带什么来源和版本」。

## 2. 六类来源（AC-8 的清单，封闭集）

`ContextSourceKind`：`ProjectInstructions` / `ProjectKnowledge` / `ProjectMemory` /
`SessionHistory` / `OriginalMessage` / `ThreadRelay`，wire 名 `snake_case`。

**注入次序**（`rank()`，数字小 = 优先级高）——文章未给次序，本 ADR 裁定 🔍：

```text
project-instructions (0) > project-knowledge (1) > project-memory (2)
  > session-history (3) > original-message (4) > thread-relay (5)
```

原则：**越像「规则」的越不能丢，越像「记录」的越先砍**。`label()` 给稳定诊断标签；
测试断言 rank 是从 0 起的全排列且严格递增（次序一改就红）。

## 3. Project registry 与显式知识边界

`ProjectSpec = { project_id, workspace_root, instructions[], knowledge[] }`；
`ProjectRegistry` 按 `project_id` 去重（重复注册 fail-closed，已有条目不被打动）。

- **声明路径必须是项目内相对路径**：空 / 以 `/` 或 `\` 开头 ⇒ `AbsolutePath`；
  含 `..` 段 ⇒ `PathEscape`（防越出 workspace）；同类重复声明 ⇒ `DuplicateDeclaration`。
  校验发生在**构造时**（`ProjectSpec::new`），不是查的时候。
- **显式知识边界**（`resolve(project_id, kind, path)`）：先看项目在不在，再看路径合不合法，
  然后才看是否声明。拒绝理由四种，互不混淆：
  | 情形 | 结果 |
  | --- | --- |
  | 项目未注册 | `UnknownProject` |
  | 路径绝对 / 含 `..` / 空 | `InvalidPath` |
  | 本项目没声明 | `NotDeclared` ← **「文件在 Workspace 里」不自动成为 knowledge**（ADR-103 §1 ③） |
  | **别的**项目声明过 | `CrossProject { owner }` ← 默认隔离，且**指名归属**便于诊断（不泄漏内容） |
- **两类声明不互通**：声明在 `instructions` 的路径不能当 `knowledge` 读，反之亦然。
- **多别家声明**：按 `project_id` 排序取首个作 `owner`——归属报告必须确定，不能随注册顺序变。
- 只有 `ProjectInstructions` / `ProjectKnowledge` 是可声明类；其余四类走声明边界 ⇒
  `KindNotDeclarable`（它们不是声明式来源，硬套边界只会制造假拒绝）。

## 4. 上下文项：来源 + 版本

`ContextItem = { kind, source_id, source_version, content, captured_at_ms, level }`：

- `source_id` 空 / `content` 空 ⇒ fail-closed。`source_id` 形态约定：
  项目内相对路径 / `session:<id>:<seq>` / `relay:<relay_id>`。
- `source_version` = **正文摘要**（复用 T3 的 `sha256_hex`，同文同版本、异文异版本）；
  构造时算出，`version_matches_content()` 是复核判据（**改正文不改版本 ⇒ 判假**，
  防来源/版本被改）。
- `level: u8`（默认 0）：**同类之内**的高低，`level` 大者优先——对应 `prompt::discovery`
  规则表里「最内层最后追加、优先级最高」的口径（`AGENTS.md` 链由外向内）。

## 5. 上下文计划：预算、优先级与 `/view-prompt` 一致（AC-8 的判据）

`plan_context(items, budget_bytes) -> Result<ContextPlan, ContextError>`：

1. **确定性排序**：`(kind.rank() ↑, level ↓, source_id ↑)`，与输入顺序无关（有测试打乱
   输入验证结果相同）。同 kind 同 source_id 重复 ⇒ `DuplicateSource` fail-closed。
2. **预算**：按排序依次整项装入；装不下即**停止**（更低优先级不得越过更高优先级插队）。
3. **裁定 #3（与 `prompt::assembly::render_context_files` 同口径）**：最高优先级**单条
   独超预算** ⇒ 保留整条并标 `oversized = Some(source_id)`，渲染层就地截断；其余全丢。
   已有装入项之后才出现的超大项 ⇒ 按普通丢弃处理（不标 oversized）。
4. `ContextPlan.items` **就是实际装配的次序**（不止是「计划」——同一份数据既给装配也给视图）。

**`/view-prompt` 一致性的判据不是恒真**：

`view_matches_assembly(&self, injected_text: &str) -> bool` 收**实发文本**作参数，三条全过才真：
① 视图行数 == 注入项数（不多不少）；② 每条注入项的正文出现在实发文本里；
③ 每条 `[label] source @ version (N bytes)` **同时**出现在视图与**实发文本**里。

（③ 原本只查「在视图里逐字命中」——但视图是 `view()` 现场算的，自比恒真；
现改为**在实发文本里**逐字命中，才有判别力：装配没带来源就红。）
测试给三条反例：实发文本为空 ⇒ 假、正文被截断 ⇒ 假、注入项追加但视图没重算 ⇒ 假。

`view()` 格式（诊断面）：

```text
context provenance: 4 item(s), 20 bytes (budget 1000000)
- [project-instructions] AGENTS.md @ 1a2b3c4d5e6f7788 (5 bytes)
- [project-knowledge] docs/a.md @ 8f7e6d5c4b3a2918 (2 bytes)
oversized (kept whole, truncated in place by the renderer): <id>
dropped by budget: 1 item(s)
- [thread-relay] relay:r1 (10 bytes)
```

丢弃项**必须可见**（不静默），`oversized` 单独一行。

## 6. 验收

- `six_source_kinds_have_stable_order_and_labels`：封闭集 + rank 全排列 + 次序严格递增 + 标签互异。
- `registry_registers_and_rejects_duplicates` / `project_spec_validation`：注册表与声明校验。
- `declared_paths_are_admitted` / `undeclared_path_in_workspace_is_not_knowledge`：
  显式边界（第 ③ 条：`README.md` 在 workspace 里也不算 knowledge）。
- `cross_project_knowledge_is_denied_with_owner`：跨 Project 拒绝 + 归属确定（排序取首个）。
- `unknown_project_and_invalid_paths_are_denied` /
  `non_declarable_kinds_are_rejected_by_the_declaration_boundary`：其余拒绝路径。
- `context_item_version_is_content_digest`：版本 = 正文摘要 + 篡改判假。
- `plan_orders_by_rank_then_source_id` / `same_kind_orders_by_level_desc_then_source_id`：
  确定性排序。
- `over_budget_drops_lowest_priority_first` / `oversized_only_applies_to_the_first_item`：
  预算与 oversized 裁定。
- `duplicate_source_is_rejected` / `view_matches_assembly_one_to_one` / `plan_versions_are_verified`。
- `registry_to_plan_end_to_end`：registry 放行 → 构项 → 计划 → 视图与实发一致。
- `context_error_display_covers_all_variants`：诊断文案可渲染。

## 7. 明确不做

- **不接线 `/view-prompt`**（`runtime::run::system_prompt_view_with` 仍按六层渲染旧面）：
  把 `ContextPlan.view()` 拼进 `AssembledPrompt::view()` 会改公开面与既有快照，归 T10；
  本模块只提供判据函数（`view_matches_assembly`）与数据形状。
- 不读文件、不落盘（`prompt::discovery` / T9）；不实现 Project Memory 的存储与 OCC（T8）。
- 不把 `PromptOverrides`（`--system-prompt` / `-nc` / `--role`）纳入 `ContextPlan`：
  那是 CLI 覆盖面，优先级与 provenance 的表现形式另议（T10）。
- 不改 `prompt::assembly` 的六层顺序与 `SegmentKind`：T7 的六类是**上下文项**的分类，
  不是六层的替代；层 5 的项目上下文仍是 `AGENTS.md` 家族（ADR-103 §6 的「不改旧行为」）。
- 不实现 `knowledge` 的版本升级 / 失效（`source_version` 只做摘要复核，不追历史）。

## 8. 后果

- T8（Project Memory）直接消费 `ContextSourceKind::ProjectMemory` 与 `ContextItem` 的
  `source_version` 形态；T9（持久化/迁移）消费 `ProjectSpec` 的声明面与 `resolve` 的拒绝理由；
  T10（CLI/TUI 最小表面）把 `ContextPlan::view()` 接进 `/view-prompt` 并用
  `view_matches_assembly` 做机械守卫。
- `ProjectRegistry::resolve` 是「跨 Project 无隐式读取」的判据函数（AC-9 负例口径）——
  跨 Project 不是「记一条警告」，而是**拒绝并指名归属**。
- 阈值为零的旧行为不变：本模块不参与 `prompt::assemble` 的六层装配，既有黄金快照零改动。
