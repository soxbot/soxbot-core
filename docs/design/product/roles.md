# 角色与技能矩阵（Roles & Skills）

> 状态：**草稿 v1 · 待业主确认**（2026-09-12）
> 前置：[glossary](glossary.md)（Role = agent 的上下文/指令/prompt 差异；候选=数据不是代码）｜[multi-agent](multi-agent.md)（角色可作为子 agent 被派生）｜[surfaces](surfaces.md)（Studio 与 Role 解耦，Studio 只提供推荐角色）
> 目的：定清楚**有哪些角色、每个角色能做什么、用什么技能、在哪个入口用**——这是 M1 的最后一个阻塞项（因为 `/role` 是 M1 功能）。

## 1. 设计原则

| # | 原则 | 说明 |
| --- | ------ | ------ |
| 1 | **角色是数据，不是代码** | 新增行业/角色 = 加文件，**不改代码、不发版** |
| 2 | **组合而非继承** | `角色 = 基础提示 + 指令 + 技能集合 + 工具白名单 + 预算`（ADR-003）。**不做多层继承链** |
| 3 | **技能可复用、角色引用技能** | 一个技能（如 `docx-authoring`）可被多个角色引用；共享内容放技能里，不放角色里 |
| 4 | **Studio 与角色解耦** | 角色的 `studio` 字段只是**推荐入口**；用户可在任意 Studio 换角色（[surfaces §7-3](surfaces.md)） |
| 5 | **能力靠组合** | 角色声明**需要哪些能力**（chat/image/video/audio/mcp/skill），由 Host 与 Capability 组合提供 |

## 2. 角色的数据模型

一个角色 = 一个目录（`~/.soxbot/roles/<id>/`）：

```text
roles/coding/
├─ role.toml        # 元数据、能力、工具白名单、预算、默认模型、是否可被派生
├─ prompt.md        # 系统提示（角色人格与工作方式）
└─ instructions/    # 附加指令片段（可选，按场景拼装）
```

```toml
# role.toml 示例
id          = "coding"
name        = "编程助手"
description = "写代码、改代码、查代码、跑测试；遵循仓库约定"
studio      = "tui"                    # 推荐入口（非强制）
capabilities = ["chat", "skill", "mcp"] # 需要的能力
skills      = ["repo-conventions", "test-gates"]
tools_allow = ["fs", "search", "bash", "git"]
tools_deny  = ["network-external"]      # 显式拒绝，优先级高于 allow
can_delegate = false                    # 能否作为子 agent 被派生（M4 用）
approval    = "ask"                     # 覆盖全局审批策略（可选）

[budget]
context = 128000
max_turns = 200

[model]
preferred = "jingyuan/glm-5.3"
thinking  = "medium"
```

> **实现状态（2026-10-05，2026-11-08 更新）**：sidecar `<home>/roles/<name>.toml` 目前实际读取
> `tools_allow` / `tools_deny`（#118）、**[model] thinking**（#126，[ADR-022](../decisions/adr-022-thinking-level-wiring.md)，
> 优先级低于 `--thinking`、高于 `config.defaultThinkingLevel`；值域七档，非法 ⇒ fail-loud）、
> **[model] preferred**（#173，形状 `provider/model` 或短名）与**顶层 `can_delegate`**（#173 M4，
> 见下节）。
> **其余字段（`id`/`capabilities`/`skills`/`approval`/`[budget]` 等）仍为设计草案**，
> 尚未实现——写了**不报错也不生效**，按此口径阅读本页。

### 2.1 开启子代理派生（`can_delegate`，已实装）

`delegate` 工具**不进** `TOOL_TABLE`，而是像 `advisor` 一样由主环条件注入：只有当前
`--role` 的 sidecar 里 `can_delegate = true` 时，工具定义才会出现在该会话的工具表中。
（这是 AC-6「零配置零变化」的设计要求：默认不派生任何工具，`tool_names()` 与文档的零配置
基线不受污染。）

**开启步骤**（两个文件缺一不可）：

> **先看现成模板**：`soxbot --init` 会在 `~/.soxbot/roles/EXAMPLE.toml` 落一份**纯注释**
> 示例（不构成角色——`list_roles` 只认 `.md`，故 `--role EXAMPLE` 仍报「不存在」）。
> 复制改名即可，无需从零手写。

```bash
# ① 角色提示词：存在性锚点，--role 认的就是它
printf '你是资深审阅者。\n' > ~/.soxbot/roles/senior.md

# ② sidecar：派生开关（顶层字段，不要写进 [model] 段）
#    可从 --init 生成的 EXAMPLE.toml 复制：cp ~/.soxbot/roles/EXAMPLE.toml ~/.soxbot/roles/senior.toml
printf 'can_delegate = true\n' > ~/.soxbot/roles/senior.toml

# ③ 验证：工具表应出现 delegate（默认 14 个工具，开启后 15 个）
soxbot -p "list your tools" --role senior
```

实测行为（#173 M4 验收口径）：

| 事实 | 结果 |
| ------ | ------ |
| `.md` + `.toml(can_delegate=true)` | 工具表 **15** 个，含 `delegate`；可真实派生子 agent |
| 只建 `.md` | 工具表 **14** 个，`delegate` **不出现**（角色可用但不可派生） |
| 只建 `.toml` | 角色**不存在**（`.md` 才是存在性锚点） |
| 子会话工具表 | **14** 个，不含 `delegate` ⇒ 深度硬限 **1**，防派生环 |
| journal | 父记 `delegate.finished{ok}`，子记 `delegate.spawned`（双留痕） |

> **未实装的能力**（ADR-033 的 D2/D3/D4 仍为方案）：并行 fanout、流式 handoff、
> intercom 跨进程通信、council 蜂群、TUI `/spawn` 入口。当前只有**单次同步委派**。


> **无 `extends` 字段**：角色之间**不继承**。重复内容下沉到技能（原则 3）。若将来确有大量重复，再议（见 §9-4）。

## 3. 技能的数据模型

一个技能 = 一个目录（`~/.soxbot/skills/<层>/<id>/`，层 = `official` / `community` / `user`）：

```text
skills/<layer>/<id>/
├─ SKILL.md        # 说明 + 何时使用 + 提示要点
├─ scripts/        # 可选：脚本/模板/资源
└─ assets/         # 可选：模板文件
```

> 三层均按 `<id>/SKILL.md` 发现；旧平铺布局 `~/.soxbot/skills/<id>/SKILL.md` 仍扫为 `user` 层（兼容）。
> `official/` 由 `soxbot update skills` 拉取更新；要对官方技能做修改，用 `/skill copy <id>` 复制到 `user/` 层再改。

**技能 vs 角色的分工**：

| | 角色 | 技能 |
| --- | --- | --- |
| 回答的问题 | **"谁在干活"**（人格、口径、边界） | **"怎么干这类活"**（方法、模板、检查清单） |
| 可复用性 | 一个角色用多个技能 | **一个技能被多个角色引用** |
| 用户视角 | `/role <name>` 切换 | 隐式生效（角色已声明） |

## 4. 内置角色目录

| # | 角色 id | 显示名 | 能力 | 默认入口 | 期次 |
| --- | --------- | -------- | ------ | ---------- | ------ |
| 1 | `general` | 通用助手 | chat, skill, mcp | TUI | **M1** |
| 2 | `coding` | 编程助手 | chat, skill, mcp | TUI | **M1** |
| 3 | `ops` | 运维/自动化助手 | chat, skill, mcp | TUI | **M1** |
| 4 | `office` | 办公助手 | chat, skill, mcp | Office Desk | M3 |
| 5 | `painter` | 绘画/图像助手 | chat, image, skill | Drawer | M4 |
| 6 | `designer` | 设计助手 | chat, image, skill | Drawer | M4 |
| 7 | `screenwriter` | 编剧/分镜 | chat, skill | Director | M5 |
| 8 | `director` | 导演 | chat, video, skill | Director | M5 |
| 9 | `editor` | 剪辑 | chat, video, skill | Director | M5 |
| 10 | `sound-master` | 音乐/混音 | chat, audio, skill | Sound Master | M5 |
| 11 | `narrator` | 配音 | chat, audio, skill | Director / Sound | M5 |
| 12 | `legal` | 法律顾问 | chat, skill, mcp | TUI / Office Desk | 后期 |
| 13 | `kb` | 知识库 | chat, skill, mcp | TUI / Office Desk | 后期 |
| 14 | `support` | 客服 | chat, skill, mcp | **服务端** | 后期 |

**M1 只做前 3 个**（`general` / `coding` / `ops`）——正好对应 P1 画像（专业开发者/IT 专家）的三类活：通用问答、写代码、运维自动化。

> 角色 #7–#11 是 **M4/M5 中作为子 agent 被 `director` 派生**的（呼应 [multi-agent.md](multi-agent.md)）：一次短片 Run 里，编剧、分镜、剪辑、配音各自是独立上下文的 agent。

## 5. ★ 能力矩阵（角色 × 能力 × 工具组）

图例：✅ 必备 ｜ ⚠️ 可选 ｜ ❌ 不开放

| 角色 | chat | image | video | audio | skill | mcp | 工具组 | 期次 |
| ------ | ------ | ------- | ------- | ------- | ------- | ----- | -------- | ------ |
| `general` | ✅ | ❌ | ❌ | ❌ | ✅ | ✅ | fs, search, net | M1 |
| `coding` | ✅ | ❌ | ❌ | ❌ | ✅ | ✅ | fs, search, **bash, git** | M1 |
| `ops` | ✅ | ❌ | ❌ | ❌ | ✅ | ✅ | fs, search, **bash, net-remote** | M1 |
| `office` | ✅ | ⚠️ | ❌ | ❌ | ✅ | ✅ | fs, search, net, **doc** | M3 |
| `painter` | ✅ | ✅ | ❌ | ❌ | ✅ | ⚠️ | fs, **image** | M4 |
| `designer` | ✅ | ✅ | ❌ | ❌ | ✅ | ⚠️ | fs, **image, doc** | M4 |
| `screenwriter` | ✅ | ❌ | ❌ | ❌ | ✅ | ⚠️ | fs, net | M5 |
| `director` | ✅ | ⚠️ | ✅ | ✅ | ✅ | ⚠️ | fs, **video, timeline** | M5 |
| `editor` | ✅ | ❌ | ✅ | ✅ | ✅ | ⚠️ | fs, **timeline** | M5 |
| `sound-master` | ✅ | ❌ | ❌ | ✅ | ✅ | ⚠️ | fs, **audio, mixer** | M5 |
| `narrator` | ✅ | ❌ | ❌ | ✅ | ✅ | ❌ | fs, **tts** | M5 |
| `legal` | ✅ | ❌ | ❌ | ❌ | ✅ | ✅ | fs, doc-read, net | 后期 |
| `kb` | ✅ | ❌ | ❌ | ❌ | ✅ | ✅ | fs, **mcp** | 后期 |
| `support` | ✅ | ❌ | ❌ | ❌ | ✅ | ✅ | net, **mcp** | 后期 |

**工具组定义**：

| 组 | 含 | 备注 | 实现状态（2026-10-04 核） |
| ---- | ----- | ------ | ------ |
| `fs` | read / write / edit / list / **patch** | 受路径沙箱约束 | ✅ 已实现（#114/#121） |
| `search` | grep / find / glob | grep 缺省字面，`regex=true` 走正则 | ✅ 已实现（#114/#116） |
| `bash` | shell 执行 | **需审批**（默认 `ask`） | ✅ 已实现 |
| `git` | git 读操作（写操作走 bash + 审批） | 只读免审批；子命令白名单 | ✅ 已实现（#120） |
| `net` | web search / fetch | `web` 走 provider（缺省 ddg；可切 searxng） | ✅ 已实现（缺省**启用** `net.enabled=true` + **免审批** `requireApproval=false`，ADR-018/019） |
| `net-remote` | ssh / ping / 远端连接 | **需审批**（ops 专用） | ❌ 未实现（后期） |
| `doc` | docx / xlsx / pptx 生成 | 依赖 ADR-009 转换链路 | ❌ 未实现（M3） |
| `image` | 生图 + 图像编辑 ops | 依赖非破坏性 ops 栈 | ❌ 未实现（M4） |
| `video` | 生视频 + 时间线操作 | 依赖媒体引擎 L1/L2 | ❌ 未实现（M5） |
| `audio` | 生音频/音乐 + 混音 | 依赖音频引擎 | ❌ 未实现（M5） |
| `mcp` | MCP 工具 | 用户配置决定（`mcp_` 前缀动态组） | ✅ 已实现（#108） |
| `skill` | **读取技能全文**（`skill { id }`） | **ADR-034 渐进披露**：层 4 只列索引，正文按需加载；`location=skill:<id>`（不暴露宿主路径；技能正文由发现阶段读入内存，无内置嵌入层——D1=1B） | ✅ 已实现（#168） |

> ⚠️ **命名区分（ADR-034 §5）**：本表的 `skill` 是**工具组**（执行层：模型用何加载技能正文）；
> 上面「能力矩阵」的 `skill` 列是**声明式能力形态**（ADR-020，治理层）。两者不同层，不得混用。
>
> **组词汇表唯一真源**：`crates/core/src/tools/registry.rs` 的 `TOOL_GROUP_NAMES`。角色
> sidecar 声明未登记组 ⇒ **启动 fail-fast**（ADR-016）。
> **工具登记唯一真源**：同文件的 `TOOL_TABLE`（名字/schema/分发/组归属均由其派生）。

> ⚠️ **工具组 ≠ 平台能力**：移动端 Host 只提供 `net`（[surfaces §2.6](surfaces.md)）。角色声明"需要 bash"而 Host 不提供时，**启动即校验失败并明确提示**（ADR-003 的 fail fast）。

## 6. 技能目录

| # | 技能 id | 用途 | 被谁引用 | 期次 |
| --- | --------- | ------ | ---------- | ------ |
| 1 | `repo-conventions` | 遵循仓库约定（读 `AGENTS.md`、目录结构、命名） | coding | **M1** |
| 2 | `test-gates` | 本仓库的测试门禁与覆盖率要求 | coding | **M1** |
| 3 | `data-wrangling` | CSV/表格清洗与汇总套路 | general, ops, office | M1 |
| 4 | `doc-authoring` | docx 产出规范（标题层级、样式、页码） | office, design | M3 |
| 5 | `sheet-authoring` | xlsx 产出规范（表头、公式、格式） | office | M3 |
| 6 | `deck-authoring` | pptx 产出规范（一页一观点、图表） | office | M3 |
| 7 | `image-compose` | 图像编辑套路（构图、滤镜组合、批量一致） | painter, designer | M4 |
| 8 | `story-structure` | 短剧结构（钩子、转折、时长节奏） | screenwriter, director | M5 |
| 9 | `shot-language` | 镜头语言（景别、运镜、转场） | director | M5 |
| 10 | `audio-arrange` | 音乐编排（结构、BPM、情绪曲线） | sound-master | M5 |
| 11 | `legal-review` | 合同审查清单（条款比对、风险等级） | legal | 后期 |
| 12 | `kb-curate` | 知识库维护（切分、去重、引用） | kb | 后期 |

**M1 只做前 3 个**（`repo-conventions` / `test-gates` / `data-wrangling`）。

## 7. 角色与 Studio / 画像的对应

| 画像 | 主入口 | 默认角色 | 可切换角色 |
| ------ | -------- | ---------- | ------------ |
| P1 专业开发者 | TUI | `coding` | `general` / `ops` |
| P2 办公 | Office Desk | `office` | `general` |
| P3 视觉 | Drawer | `painter` | `designer` / `general` |
| P4 内容 | Director | `director` | `screenwriter` / `editor` / `narrator` |
| P5 音乐 | Sound Master | `sound-master` | `narrator` / `general` |

> **Studio 的默认角色就是"Studio preset"**（[glossary #20](glossary.md)）：打开 Studio 时自动选好角色、工具白名单与产物类型过滤；**用户随时可换**。

## 8. 扩展路径（不写代码即可扩行业）

| 扩展方式 | 做法 | 期次 |
| ---------- | ------ | ------ |
| 用户自定义角色 | 在 `~/.soxbot/roles/` 加目录（`role.toml` + `prompt.md`），`/reload` 生效 | **M1** |
| 项目级角色 | 放 `<project>/.soxbot/roles/`，仅该项目可见 | **M1** |
| 新增技能 | 在 `~/.soxbot/skills/` 加目录（`SKILL.md`） | **M1** |
| 安装第三方技能包 | `soxbot install <npm/git/path>` | **M1** |
| 行业角色包（如"制造业质检"） | 打包成技能/角色包分发 | 后期 |
| 角色市场（分享/评价/付费） | marketplace | **后期（第一期不做）** |

## 9. 决议记录（业主 2026-09-12 全部确认）

| # | 事项 | 决议 |
| --- | ------ | ------ |
| 1 | M1 角色只要 `general` / `coding` / `ops` | ✅ 够（对应 P1 的三类活；其余随 M3~M5 加） |
| 2 | M1 技能只要 3 个（`repo-conventions` / `test-gates` / `data-wrangling`） | ✅ 够 |
| 3 | 角色**不做 `extends`**，重复下沉到技能 | ✅ 是（与 ADR-003 组合优于继承一致） |
| 4 | 角色的 `studio` 仅作**推荐**，用户可换角色 | ✅ 是 |
| 5 | `can_delegate` 字段**现在就留**（M4 用） | ✅ 留 |
| 6 | 角色可**覆盖默认模型/thinking**（`role.toml` 的 `[model]`） | ✅ 要 |

> **至此 M1 的设计依据全部就绪**（①②③④⑤⑥ 均完成）。下一阶段：立案 M1a Epic（本文件为其实施依据之一）。
