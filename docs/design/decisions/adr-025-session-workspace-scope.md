# ADR-025：会话语义——**工作区作用域**与选择器形态

- **状态**：accepted（**P1 + P2 + P3 已落地**，2026-10-08）
- **归属**：Epic [#149](https://github.com/soxbot/soxbot-core/issues/149)（业主实测三条）
- **上游**：`docs/schema/database/sessions.md`（v1→v2 迁移）、ADR-024（TUI 渲染模型）

## 1. 问题（业主实测）

1. `/resume` 列出的是**机器上全部历史会话**，不是本工作区的；
2. `/resume` 列表**无法用上下键选择**（只能看前缀再手打 ID）；选择模型、`/` 命令选单同样缺选择器；
3. `/` 开头敲命令**没有 Tab 补全**。

## 2. 决策

| # | 决策 | 依据 |
| --- | --- | --- |
| 1 | **会话归属工作区**：新建会话时把 `canonicalize(cwd)` 写入 `sessions.cwd`（schema **v2**） | pi 的会话按 cwd 组织（`projectDir`），会话天然属于某个目录；本仓用**列**而非目录分层，改动面最小 |
| 2 | **缺省作用域 = 本工作区**：`/resume`（无参）、裸 `-r` 选择器、`-c/--continue` 全部只看本工作区 | pi `SessionList` 实测：缺省 `current folder`，空态文案 `No sessions in current folder. Press Tab to view all.` |
| 3 | **逃生舱 = 显式全局**：`/resume --all`（pi 里是 Tab「view all」） | 不静默隐藏数据；非交互面无法用 Tab ⇒ 用旗标 |
| 4 | **旧会话（v1，无 cwd）= 位置未知**：迁移**不回填**；不入工作区列表，但**在 `--all` 里可见并标注** | 无法从 DB/journal 复原归属（journal 头没有 cwd）⇒ **宁可为 NULL，不猜**（契约纪律：不写未经事实核对的数据） |
| 5 | 作用域键 = `soxbot_core::session::scope_key()`（`canonicalize`，失败退回原串），**写入/查询同源** | 符号链接会让同一目录分裂成两个作用域（macOS `/tmp` → `/private/tmp`） |
| 6 | 空态与跨工作区命中**如实报数 + 指路**（例如「本工作区暂无会话；机器上共 N 个 —— `/resume --all` 查看」） | 预防「我的会话不见了」误判；fail-loud 而非静默 |
| 7 | **P2 选择器**：↑↓ + Enter + Esc + Tab（本工作区/全部切换），`/resume` 与 `/model` 共用；全屏与 regular 双模式 | pi 选择器（`selectedIndex`/`maxVisible`/`Tab to view all`） |
| 8 | **P3 补全**：输入 `/` 触发候选（前缀过滤、最多 5 条、↑↓ 移动、**Tab 接受**、Esc 关闭），候选真源 = 既有斜杠命令表 | pi `autocompleteProvider` + `triggerCharacters` + `autocompleteMaxVisible`（缺省 5）——**口径见 §2c** |

## 2b. P2 落地口径（**键盘选择器**，2026-10-08）

pi 依据：`dist/bundle/chunks/chunk-H33F2TZD.js` 的 `SessionList`（`maxVisible = 10`）+ 模型选择器
（同样 `maxVisible = 10`，`updateList()` 公式见下）+ 空态文案 `No sessions in current folder. Press Tab to view all.`。

| 项 | 口径 | 与 pi 的关系 |
| --- | --- | --- |
| 窗口大小 | `MAX_VISIBLE = 10` | 照抄（pi 会话列表与模型列表均 10；编辑器 autocomplete 是另一处 5，属 P3） |
| 窗口起点 | `start = clamp(sel - 10/2, 0, len - 10)` | 照抄 pi `updateList`；选中项居中、两端夹紧 |
| 键位 | `↑`/`↓` 移动；`PgUp`/`PgDn` 翻一屏；`Home`/`End`（含 `ctrl+home/end`）跳首末；`Enter` 接受；`Esc` 取消；`Tab` 切作用域 | 照抄 pi 会话列表（`selectedIndex`/`maxVisible` + Tab 视角切换） |
| 选中态呈现 | 整行**铺满帧宽** + **pi `selectedBg` 底色**（`tui_theme::selected_sgr()`；降级 ⇒ 反显 `7`） | **pi 同款**（业主实测修正：反显 `7` 是黑白，pi 的选中是 `selectedBg` 蓝底；本仓主题表有该 token，先前判断有误） |
| 会话候选 | 一行 = 短 id + 标题 + `（N 条）`；`--all` 档追加 `· 工作区末段` / `· 位置未知` | 本仓（诚实标注是 P1 口径） |
| 模型候选 | 一行 = `provider/model` + `ctx N / out M [· reasoning]`，当前档标 `（当前）` 且**光标对准它** | pi 同构（pi 模型列表也标当前、光标落在当前项） |
| 模型候选**顺序** | **显式排序：先 provider、再模型 id** | **本仓定案**：`models.json` 的 `providers` 是 `HashMap`，迭代序随进程随机 ⇒ 不排序会「同一命令两次运行顺序不同」（也断言不了）。pi 侧无此约束（其模型表是数组） |
| 跨 provider 选择 | 载荷 = `provider/model`；接受时**先全量校验**（该 provider 下确有该模型）**再写**：必要时先写 `defaultProvider`、再写 `defaultModel` | pi 的模型选择同样跨 provider 切换；本仓两键分离，故**两步都落盘**，且校验在前（不半切换） |
| 空候选 | 如实画「（无候选）」+ 仅 `Esc 取消` 提示；会话档还会推一行「本工作区暂无会话；机器上共 N 个 —— Tab 切『全部工作区』」 | 照抄 pi 的「不假装有内容」+ 本仓 fail-loud 报数口径 |
| 摆放 | 画在**输入框上方**（接在内容区尾部）⇒ regular 与全屏**同一代码路径**；全屏下帧行数变化 ⇒ 文档区自动让位 | 本仓（pi 是浮层；本仓无浮层基建，接内容区 = 行为等价、实现最小） |
| 打开方式 | `/resume`（无参）与 `/resume --all` 打开会话选择器；**无参** `/model` 打开模型选择器 | pi 同构（pi 也是命令打开列表）；**有参**路径（`/resume <前缀>`、`/model <名>`）行为不变 |

## 2c. P3 落地口径（`/` 命令菜单 + Tab 补全，2026-10-08）

pi 依据：编辑器 `autocompleteProvider` + `triggerCharacters`（`/`、`@`）+ **`maxVisible = options.autocompleteMaxVisible ?? 5`**
（另有 `setAutocompleteMaxVisible`），输入变化时 `updateAutocomplete()`。

| 项 | 口径 | 与 pi 的关系 |
| --- | --- | --- |
| 触发 | 输入以 `/` 开头且**非空** ⇒ 弹候选；无匹配 ⇒ 不弹（不硬塞） | 照抄（`triggerCharacters = ["/"]`） |
| 候选真源 | `shell-tui/slash::COMMANDS`（**单一真源**，`slash::complete(input, max)` 前缀过滤） | 本仓（命令表只有一个来源 ⇒ 不会与解析器漂移） |
| 数量 | **≤ 5 条**（`slash::COMPLETION_MAX`） | 照抄 pi `autocompleteMaxVisible` 缺省 5 |
| 键位 | `Tab` = **接受**选中候选（写进输入行、光标落尾）；`↑`/`↓` = 移高亮（**优先于输入历史**，菜单开着时才占键）；`Esc` = **关菜单**（**不清输入行**，再按一次才清）；`Enter` = 菜单开着 ⇒ **接受高亮候选**（同 Tab 写入，**不提交**——再按一次才提交；候选已完整即接受无变化 ⇒ 照常提交）；菜单关着 ⇒ 照常提交 | 原「照抄 pi：Enter 照常提交（不接受候选）」**2026-10-29 业主实测修订**——菜单高亮着 `/advisor` 时 Enter 却把裸 `/` 提交落「无此技能」，是交互陷阱；`Tab` 语义不变 |
| 选中视觉 | 候选行前缀 `▸` + **整行 `selectedBg` 底色**（与 P2 选择器同一实现） | **pi 同款**（业主实测修正） |
| 状态归属 | 菜单态在**会话层**（`tui_session`：`complete_sel` / `complete_hidden` / 上一帧输入行），呈现面只收一个 [`CompletionView`](../../../crates/shell-tui/src/render.rs)（`sel` + `hidden`） | 本仓（`build_frame` 是纯函数：不给它塞可变状态） |
| 重置规则 | 输入**变了** ⇒ 选中归零 + 被 Esc 关掉的菜单**重新弹出**（`sync_completion`，纯函数可测） | 照抄 `updateAutocomplete()` 语义（否则 Esc 会被当成永久关闭） |
| **绘制位置** | 候选画在**输入框之外**（上边框**之上**）——业主实测口径：「命令列表要在输入框外，不受输入框高度限制」；顺序 = 正文 → 菜单 → 上边框 → 输入行 | **本仓自定**（pi 候选位置随编辑器实现；业主口径优先） |
| 与 P2 的关系 | 两者**互斥**：选择器打开时吞掉全部按键（含 Tab/↑↓），`/` 补全菜单只在**行编辑**状态下工作 | 本仓（选择器是「选一份数据」，补全是「补一段文本」，交互模型不同） |

## 2d. #149 P4：补全对齐 pi（P4-1 / P4b / P4a 已落地；P4c → **#150**）

**pi 实测口径**（`dist/bundle/chunks/chunk-64GOPQSC.js` `CombinedAutocompleteProvider`）：

- 候选**四源合一**：`[...slashCommands, ...templateCommands, ...extensionCommands, ...skillCommandList]`，
  另带 `basePath`（cwd）与 `fdPath`（fd 可执行文件）；
- `/` 分支：命令名 + `description`（`argumentHint` 存在时拼成 `hint — desc`）；
  **技能命令支持裸名匹配**（`item.name.startsWith("skill:") ? name.slice(6) : name` ⇒ 输 `foo` 也能命中 `skill:foo`）；
- `/cmd <arg>` 分支：命令自带的 `getArgumentCompletions(argumentText)`（如 `/model`、`/theme`）；
- `@` 分支：`extractAtPrefix` ⇒ **文件路径建议**（fuzzy）；
- 其余：`extractPathPrefix` ⇒ 路径补全；
- 显示上限 = `autocompleteMaxVisible`（缺省 **5**，夹 3..20）——与本仓 `COMPLETION_MAX = 5` 一致。

**P4-1（已落地）**：候选从「只有名字」升级为「名字 + 说明」，并把候选项结构从 `&'static str`
改成 owned [`Candidate`]（`insert` / `label` / `desc`）——这是 P4a/P4b/P4c 的地基（参数补全、
文件补全都要「显示名 ≠ 插入文本」）。命令说明表 = `shell-tui/src/slash.rs::COMMANDS`（**唯一真源**，
不再在别处抄一份）；说明色 = 主题 `muted`（`CompletionView.desc_sgr`，空串 ⇒ 不带色）。
`Candidate.insert` 的不变量 = **Tab 接受后写进输入行的整行文本**（上层 Tab 处理只做「清空 + 写入」）。

**P4b（已落地）**：`/cmd <arg>` 参数补全——`/thinking` / `/theme` / `/model` / `/resume` / `/role`。

- **架构**：`slash::complete_with(input, max, &dyn ArgCompletions)`——命令名阶段仍走 `COMMANDS`
  前缀过滤；**含空格** ⇒ 进入参数阶段，候选**全部**来自注入的数据源（shell-tui 保持无 IO，
  cli 侧 `TuiArgCompletions` 接 config / `models.json` / 角色目录 / sessions 库）。
- **空前缀 ⇒ 全给**（`/model ` 刚敲空格就列全部候选）——修的正是业主实测的「敲了空格就什么都不补」。
- **过滤口径归数据源**（pi `getArgumentCompletions(argumentText)` 同权责）；`complete_with` 只按 `max` 截断。
- **参数候选**：`/thinking` 七档；`/theme` 内置三档 + `themes/*.json` 自定义名；`/model` **当前 provider**
  的模型 id（按 id 排序，带 `ctx/out` 说明）；`/resume` **本工作区**会话（与 P1 同源，label 带短 id/标题）；
  `/role` 角色目录名（排序）。读盘失败（`models.json` 缺失等）⇒ **空**（不弹错候选；提交侧的
  fail-loud 校验不变）。
- **`Candidate.insert` = 整行**（`/model sonnet`），故 Tab 处理无需改动（仍是「清空输入行 + 写入 insert」）。

**P4a（已落地）**：TUI 输入行的 `@path` ——**先补语义，再补补全**（业主 2026-10-08 裁定 A）。

为何必须这样排序：**纯补全 = 补出一个没有语义的候选**（补全 ≠ 附件）⇒ 属「宣称面失真」
（lessons **L-S**）。落地前实测事实：`#132` 的 `@path` 附件**只在 `-p` 面**（正文明确
`Out of scope: TUI`），`main.rs::run_tui_round` 当时传 `FirstInputs::default()` 并注
「TUI 面附件属 MM-5」——即 TUI 的 `@foo` 原为**字面文本**。

- **语义（与 `-p` 面同源）**：`shell-tui/src/at_path.rs`（新，纯逻辑）——`classify_token` /
  `parse` 与 `args::classify_positional` **同口径**（`@path` ⇒ 附件；`@@x` ⇒ 字面 `@x`；
  孤立 `@` 不猜）；差别只在**载体**（`-p` 是 argv token，TUI 是**输入行** ⇒ 按空白分词）。
  cli 侧 `split_attachments` 把附件交给既有 **`runtime::run::FirstInputs`** ⇒ 沙箱/魔数/
  DEC/落盘**全部复用**（本仓零新嗅探、零新读取路径）。
- **路径形态**：`attachment_path`（cli 纯函数）把**裸词**补 `./`（`a.md` ⇒ `./a.md`）——
  `FirstInputs` 是**路径**语义（不是 `@` 前缀），裸词会让沙箱按 PATH/命令名去解析；含 `/`
  的路径原样。
- **附件只有首轮才有意义？** 否：`runtime` 的附件消息由 `assemble_first_message` 组装并
  经 `append_chat_message` 落盘 ⇒ **续跑轮同样生效**（与 `-p` 面同一实现点）。
- **管线**：`RunFn` 增 `attachments: &[String]` 参数（**与本轮文本一同入队/入线程**——
  否则排队一轮会**静默丢附件**）；`RunOverrides.first` 的 `attachments` 填本轮；无 `@` ⇒
  空 ⇒ 与既有行为**逐字节一致**。
- **补全**：`at_path::at_prefix(line, cursor)`（pi `extractAtPrefix` 同口径：光标所在 token 以
  `@` 开头且未闭合；`@@` 不触发）⇒ cli 侧 `at_path_candidates` 列**工作区**当前层条目
  （目录补尾 `/` 可继续下一级；隐藏项不列；`../`/绝对路径**不列** ⇒ 与附件读取的沙箱同口径，
  提前少一个误导）；`Tab` 经 `apply_completion` **只替换 `@` 之后那段**（`@` 与行内其他内容原地不动）。
- **候选真源入参（一个存量缺陷的修复）**：`render::build_frame` 原先**自己**调
  `slash::complete(ctx.line)` 画菜单，而 `Tab` 用的是会话层算的 `candidates` ⇒ **“看到的”
  与“补的”不同源**；且 `build_frame` 必须保持**纯函数**（`@path` 候选要读目录）。现改为
  `CompletionView.candidates: &[Candidate]` **入参**，两侧同源。
- **键入位标记改可见**（build_frame）：`^` 取代零宽 APC——终端硬件光标在本渲染层不可靠且
  不可见（`#112-P6b` 零宽方案实测「看不到插入位」）⇒ `^` 占 1 列、pad 目标随之减 1（整行
  总列宽不变）；数据侧用 `LineEditor::pos()`（**字节**偏移，与 `at_prefix` 同坐标系）。
- **如实回显**：提交时 `ⓘ 附件：<path>` 上屏（不静默）；纯附件行（文本段为空）⇒ 用
  `@<path>` 清单充作本轮文本（`goal` 不能是空串）；排队预览标 `（附件 N）`。

**P4c → 另立 [#150](https://github.com/soxbot/soxbot-core/issues/150)（业主 2026-10-08 裁定：新增命令面属新功能）**

事实（实测读码）：本仓**没有** `skill:<id>` 命令面——`slash::parse` 无 `skill:` 分支、`COMMANDS` 也无技能项；
技能是**发现后自动进系统提示层 4**（`prompt/skills.rs` → `assembly.rs`），**不是可调用的命令**。
pi 的 `/skill:name` 属 extension 命令面（`docs/skills.md`：「use `/skill:name` when you need to force it」）。

⇒ 补全层面**无从谈起**（菜单里没有可补的东西）⇒ 必须先建命令面，故拆为 feature Issue **#150**。
本 ADR 只登记拆分事实与理由；**命令面本身的设计与裁定见 #150**（含业主 2026-10-09 裁定的
**注入面 = 用户消息前缀（A）** 与 **命令形状 = 裸名 + 兼容 `skill:`（甲）**）。

### P4c / #150 已落地（2026-10-09；T1~T3）

- **命令形状（甲）**：`slash::parse` 的 `match cmd` 新增降级路径——首词**精确命中 `COMMANDS`**
  ⇒ 内置（**内置优先**）；`/skill:<name>` ⇒ 剥 7 字节；否则 `/` 后子串 ⇒ `SlashAction::Skill{name}`。
  **`parse` 不再对未知 `/` 首次产出 `Err`**（错误面移至 `SkillLibrary::find`；这是 #150 NF-2
  的刻意变更——旧 `unknown_command_is_actionable` 测试已同批迁移）。
- **真源（不猜）**：`SkillLibrary::find(&str) -> Result<&Skill, SkillLookupError>`：1 命中 `Ok`；
  0 ⇒ `NotFound{available}`；**≥2（同 id 跨层合法并存）⇒ `Ambiguous{candidates}`**（用 `Skill::label()`
  ⇒ 带来源）——**不静默取第一个**（AC-11）。`SkillLookupError::message(extra)` 携带 fail-loud 文案。
- **注入面（A）**：`skill_goal(&Skill, args)` 纯函数 ⇒ `「技能 <label>」` + `SKILL.md` 全文 +
  空行 + args（**技能在前、请求在后**，与 pi 同序），走**既有** `runner(goal, &[], …)` ⇒
  **RunFn 零签名变更**；journal 记的就是本条用户消息原文 ⇒ **回放天然一致**（AC-8）。
  超 `SKILL_INJECT_LIMIT`（= `AssemblyConfig::DEFAULT_CONTEXT_LIMIT`，256 KiB）⇒ **明示截断**，
  标注**写进正文**（journal 也记，不出现「视图有、实发无」）。否决 B/C 的理由与 A 的 token
  重复代价见 #150 评论（业主裁定留痕）。
- **补全（补上原本缺失的接入面）**：新增 `CommandCompletions` trait（命令**名**阶段动态候选）
  ——`ArgCompletions` 只管**参数**阶段，两者互不覆盖；`complete_with` 增第 4 参，顺序 = 内置优先 +
  动态追加、按 `insert` 去重。cli 侧 `TuiCommandCompletions{skills: &SkillLibrary}`（**与 `/skills`
  台账同一实例** ⇒ 同源）；`insert` 规则：内置同名 ⇒ `/skill:<name>`、否则 ⇒ `/<name>`；
  **`insert` 必以 `/` 开头**（`apply_completion` 对 `SlashCommand` 是整行替换且不补 `/`，`parse`
  首步又拒非 `/` ⇒ 缺 `/` 会让候选「可见但不可达」，即 #150 **NF-1**），且 `label ≡ insert`。

### 补全空名 fail-loud（2026-10-29，业主实测轻轨）

- **空命令名不再降级成空名技能调用**：`/`（补全菜单开着直接回车的旧交互残留）、`/skill:`
  （pi 前缀空名）原落到 `Skill{name: ""}` ⇒ 上层 `find("")` 报「无此技能：（空 id）」，误导
  排查方向。现 `slash::parse` 产出 **`SlashAction::Unknown`** ⇒ 上层 fail-loud 回显命令清单
  （i18n `TuiUnknownCmd`，idle 与运行中两个消费点同文）。**带名**未知命令（`/advisr x`）
  仍走技能降级（调用带参合法），不改。
- **Enter = 接受高亮候选**（§2c 键位行同步修订）：补全菜单开着时 Enter 先写入候选（同 Tab：
  `/` 菜单整行替换、`@` 菜单原地补路径）且**不提交**，再按一次才提交；判据 = **接受后的新行
  != 当前行**（候选已完整即接受无变化 ⇒ 照常提交——`@` 候选 `insert` 是纯路径，与整行永不相等，
  不能直接比 `insert`）。此为对 §2c 原「照抄 pi：Enter 不接受候选」的**业主实测修订**，
  `Tab` 语义不变。

> **本 ADR 不改版本号（轻轨）；实现细节与 AC/TC 映射见 #150 正文与 `docs/tasks/issue-150.md`。**
>
> **修正**（P4-1 提交 `b377460` 的 ADR 行曾写「本仓 `@` 附件语义已在 #132 落地 ⇒ 缺的只是补全」）：
> 该句**不准确**——#132 的范围**显式排除 TUI**。此处按事实更正；随后 P4a 已**补上**这个语义缺口。

## 3. 明确不做（本 ADR 不承诺）

- 跨工作区的**合并视图**（pi 也没有把两个目录的会话混在一个列表里）；
- 旧会话归属的**启发式回填**（禁止；见决策 4）；
- **P4c / 技能命令面**的具体实现（已拆为 #150；T1~T3 已落地，见 §2d）；
- **技能安装/卸载**（`soxbot install`）、技能 `allowed-tools` 强制、角色 `skills = [...]` 声明；
- **图片在终端里渲染**（`@path` 指向图片时只进**模型上下文**；屏幕上的图片预览属 #125 MM-5，与 #2 媒体预览渲染一并议）。

## 4. 影响面

- `crates/core/src/session/{model,store,migrate}.rs`（列 + 迁移 + `list_in/latest_in`）；
- `crates/runtime/src/run.rs`（新建会话记 cwd）、`crates/cli/src/{main,tui_session}.rs`（作用域消费）；
- `docs/schema/database/sessions.md`（新）、`docs/design/product/cli-surface.md`（`/resume` 语义）。

## 5. 回滚

- 代码回滚：旧实现读 v2 库**只是忽略 `cwd` 列**（纯加列）⇒ 可安全回退到 v1 版二进制；
  但库内 `schema_version=2` 会让旧实现报 `SchemaTooNew` ⇒ 正式回滚须**用迁移前的 `.bak`** 恢复。
- 数据回滚：`.bak` 在 `<sessions_dir>` 下（`index.db.v1.<ts>.bak`）。
