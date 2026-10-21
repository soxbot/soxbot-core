# ADR-034：技能渐进披露（索引 + 按需加载）

- 状态：`accepted`（2026-10-20 业主三裁决：①专用 `skill` 工具（不照抄 pi 的「放宽 fs 沙箱」）②基座升 v5 ③删 `tui-design` 孤儿技能）
- 日期：2026-10-20
- 关联：Epic #3 §4.4（六层装配）、#162（内置只读技能层）、#99 / #150（技能发现与显式调用）、
  [ADR-016](adr-016-tool-registry-and-capability-governance.md)（工具注册与能力治理：新工具必须进 `TOOL_TABLE` + 组词表）、
  [ADR-020](adr-020-capability-forms.md)（**声明式能力形态 `skill`**——与本文的 **`skill` 工具组**不是同一层，见 §5）、
  pi `dist/core/system-prompt.js` + `dist/core/skills.js::formatSkillsForPrompt`、
  Claude Code Prompt Source Map（`Skill` 工具 + skill listing 附件）、codex CLI 系统提示（AGENTS.md scope 语义）

## 1. 背景

层 4（技能段）自 #162 起把**每个 SKILL.md 全文原样内联**进系统前缀。实测（2026-10-20，真实仓库）：

| 层 | 字节 | 占前缀 |
| --- | --- | --- |
| 4 skills | **10,718** | **39%** |
| 5 project context files | 9,670 | 35% |
| 2 host capabilities | 5,669 | 21% |
| 1 base system prompt | 1,346 | 5% |
| 合计前缀 | 27,570 | 100% |

两类成本：

1. **token 成本**：6 个技能里 4 个（规划 / 代码评审 / PR 评审 / git）只在特定场景用，却每轮都进上下文；
2. **前缀缓存成本**：本仓缓存判据是「前缀 byte-identical」（TC-AC3-2），**粒度 = 整段**。
   技能正文一改，10.7 KB 整段失效；且技能段越大，模型「顺带读到」的噪音越多。

对标实现（三家都读真源，2026-10-20）：

| | 技能在提示里的形态 | 二级加载 |
| --- | --- | --- |
| pi | `<available_skills>`：`<name>` + `<description>` + `<location>` | **`read` 工具**读 `<location>` 的 SKILL.md |
| Claude Code | `The following skills are available for use with the Skill tool:` + 每技能一行 `- name: description` | **专用 `Skill` 工具**（用户 `/skill-name` 亦走它） |
| codex CLI | 无技能概念（最接近的是 AGENTS.md 的 scope 语义） | — |

⇒ **只有本仓（和 codex 的工具定义）在把可枚举资源的正文塞进系统提示**，这是本轮要改掉的结构。

## 2. 决策

### 2.1 层 4 = 索引，不再内联正文

```text
技能：共 N 个（builtin x + user y + workspace/extra z；/reload 热重载）

以下技能为特定任务提供专门指引。
当任务与某技能的 description 匹配时，先用 `skill` 工具读取该技能全文，再按其中指引执行
（简单改动无需触发，不要为了用技能而用技能）。
读到技能文件后，其中的相对路径按 SKILL.md 所在目录解析。
技能只提供方法指引，**不改变**基座提示与项目上下文文件的优先级。

<available_skills>
  <skill>
    <name>…</name>
    <description>…</description>
    <location>skill:&lt;id&gt;</location>
  </skill>
  …
</available_skills>
```

0 技能仍走显式占位行（**不静默成空段**，`/view-prompt` 可核）。

### 2.2 二级加载 = 专用 `skill` 工具（新能力组 `skill`）

- 工具形状：`skill { id }` → 返回该技能全文（**剥离 frontmatter**，描述已在清单里）；
- `id` = 技能目录名（稳定键）；同时**容忍 frontmatter `name`** 作为查询键（防「看得到调不动」）；
- `location` 一律给 `skill:<id>`：**不暴露宿主绝对路径**（可移植、不泄露 home），内置技能根本没有磁盘文件；
- 未找到 ⇒ `NotFound` + 可用 id 清单（fail-loud）；未接线（无技能库）⇒ `ToolNotAllowed` + 明确说明；
- 工具是 `TOOL_TABLE` 的正式条目 ⇒ 角色策略（`tools_allow/deny`）与 CLI（`-t/-xt/-nt`）**照常可关**。

### 2.3 为什么不用 `fs_read`（不照抄 pi）

本仓 `fs`/`search` 是**单根白名单沙箱**（Epic #3 §4.6，`PathSandbox` 严格 `starts_with(root)`），而：

- 技能根在 workspace 之外（`~/.soxbot/skills`、`--skill <path>` 附加根）；
- 6 个**内置技能没有落盘**（`include_str!` 编进二进制）。

照抄 pi 需要同时（a）把沙箱改成多根只读（新的逃逸面）与（b）首次运行物化内置技能到磁盘（升级覆盖语义）。
**Claude Code 用专用工具证明了另一条路更干净**：工具自己按 id 查会话内的技能库，零新 IO、零安全面改动。

### 2.4 索引来源 = YAML frontmatter（旧格式回落）

- frontmatter 形状与 pi / Claude Code 同款：`--- name: … description: … ---`（支持单行 / 引号 / `>`·`|` 块标量）；
- 无 frontmatter ⇒ 回落链：前 `# 标题` + `> **用途**：…` → 首个标题 → id（**旧写法不强迫迁移**，兼容 #162 当年格式）；
- description 统一**压空白 + 300 字符截断**（列表是索引，正文走工具）；
- 6 个内置 SKILL.md 已补 frontmatter。

### 2.5 工具面与清单**同源**（结构上不可能不一致）

层 4 的提示语分支由 `Capabilities.tool_groups.contains("skill")` 决定（该集合由**可用集** `active_tool_defs` 派生）：

- 可用 ⇒ 「先用 `skill` 工具读取全文」；
- 被角色策略 / CLI 关掉 ⇒ 变体文案 **+ 明确告知无加载手段**（「不要声称已按某个技能执行」）——
  沿用 ADR-018 的 fail-loud 口径：**关掉必须可见**，不得静默变成「模型以为自己会用技能」。

### 2.6 基座版本 v4 → v5

层内容变更（层 4 形态 + 层 2 新增工具）必然导致前缀字节漂移 ⇒ 显式升版 + **重打黄金前缀快照**（TC-AC3-2）。
基座文字本身未改（v5 是「层内容变更」而非「基座重写」）。

### 2.7 删除 `tui-design` 孤儿技能

`546e4d9` 移植了 `crates/core/skills/tui-design/SKILL.md`，但它**从未接入发现链**（不在 `builtin_skills()`，也不在任何可发现根）⇒ 从未进过任何提示。裁决：**删掉**（避免继续当死文件），代码里对它的设计引用注释改为「曾参考」。

## 3. 实测（真实仓库，`cargo run --example dump_prompt`）

| | 改前 | 改后 | Δ |
| --- | --- | --- | --- |
| 层 4 skills | 10,718 B | **2,724 B** | **−7,994（−75%）** |
| 层 2 capabilities | 5,669 B | 6,144 B | +475（`skill` 工具定义） |
| 前缀合计 | 27,570 B / 486 行 | **20,051 B / 240 行** | **−7,519 B（−27%）** |

技能正文改为在**对话**里按需读取（进对话 token，**不再扰动前缀字节**）⇒ 前缀更稳定、缓存命中面更大。

## 4. 影响与回滚

- **影响面**：`core::prompt`（层 4 渲染 + frontmatter 解析）、`core::tools`（新工具 + 新组 + `ToolContext.skills`）、
  `core::agent`（`AgentLoop.skills`）、`runtime`（注入技能库）、`cli`（测试构造面）。协议 / 会话 / 模型层**零改动**。
- **回滚**：`segment_content` 恢复内联 + 摘掉 `TOOL_TABLE` 的 `skill` 条目 + 基座回到 v4 + 重打快照即可（编译期自洽，无数据迁移）。
- **兼容**：用户/工作区技能无需改格式（回落链覆盖旧写法）；`/skill`（显式调用注入全文）与 `/skill copy` 语义不变。

## 5. 与 ADR-020 的命名区分（防混淆）

- **ADR-020 的 `skill`** = **声明式能力形态**（「外部能力是 prompt 子集的扩充」——治理层：能力如何声明与授权）；
- **本文的 `skill`** = **工具组名**（`TOOL_GROUP_NAMES` 成员，执行层：模型用什么加载技能正文）。

两者不同层、不同命名空间，文档中不得混用（`roles.md` 的「能力矩阵」列属前者，「工具组定义」表属后者）。

## 6. 已知不足与后续（不在本片）

1. **段级缓存/更新模型**：pi 有 section diff + 会话中 patch，Claude Code 按段 `cache_control`（静态段 `scope:global`）；
   本仓仍是「整段 byte-identical」。本片只把失效字节量变小的段收窄，**段级机制另立 backlog**；
2. **层 2 工具 schema 仍全量内联**（6,144 B，13→14 工具）——对照 pi「一句话 snippet」仍有压降空间；
3. **codex 的 AGENTS.md scope 语义**（目录树范围 / 深者优先 / 直接指令优先）未被层 5 采纳——见 §7 backlog；
4. **description 质量成为唯一索引**：描述写不好 ⇒ 技能不被触发。守卫只保证「非空 + 截断 + 不内联」，语义质量靠人工评审。

## 7. 未采纳备选

| 备选 | 否决理由 |
| --- | --- |
| 放宽 `PathSandbox` 为多根只读 + 内置技能物化落盘（= 照抄 pi） | 拆安全边界（§4.6 单根白名单是既有承诺）+ 新增物化/升级语义；专用工具零成本达到同一效果 |
| 只压缩不加载（把正文换短摘要） | 技能正文的完整能力丢失 ⇒ 名为对齐、实为阉割 |
| 每技能拆成独立段（缓存粒度下放到技能） | 六层段序是写死的契约（`SegmentKind` 值域 + 黄金快照）；拆段是段级缓存模型的活，不该和本片混做 |