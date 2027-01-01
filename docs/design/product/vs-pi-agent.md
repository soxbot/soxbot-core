# 与 pi agent 的差距对照（研究快照）

- 状态：**研究快照**（2026-10-05）—— 一次性摸底，**不是路线图承诺**；结论凡涉及「做不做」的，须业主裁定后另立 Issue / ADR。
- 研究基线：
  - **pi `@earendil-works/pi-coding-agent` 1.0.2**（npm 最新；本机安装 1.0.0）
  - **soxbot 0.3.0**（本地 `main`，HEAD 见当时提交）
- 证据来源：本机 pi 安装包（`README.md` / `docs/*.md` / `CHANGELOG.md`）、`pi --help` 实机输出、GitHub Releases（1.0.1 / 1.0.2 发行说明）、soxbot `crates/` 源码扫描 + `soxbot --help` / `--print-config-schema` 实机输出。
- 相关：[cli-surface.md](cli-surface.md)（**外部契约**，本文 §4 的落差即「合同 vs 实现」）、[roles.md](roles.md)、[surfaces.md](surfaces.md)、[core-usage.md](core-usage.md)

> **本文的读法**：§2/§3 是**双方能力快照**，§4 分三层（**真差距** / **反超** / **内部落差**），§5 是**按性价比的建议**，§6 记录**必须业主裁定**的架构选型。

## 1. 双方形态对照

| 维度 | pi 1.0.2 | soxbot 0.3.0 |
|---|---|---|
| 语言 / 运行时 | TypeScript / Bun + Node（dist 约 20 MB） | Rust（workspace，46.5k 行） |
| 进程拓扑 | **单进程** | **常驻 Runtime + 多 Shell**（daemon，ADR-002） |
| 内置工具 | `read` `bash` `powershell` `edit` `write` `grep` `find` `ls`（默认 `read/bath/edit/write`）+ 内置扩展 `codemode` `tool_search`（默认关） | 12 个：`bash` `fs_read` `fs_write` `fs_edit` `fs_patch` `fs_list` `glob` `search_grep` `search_find` `git` `web` `fetch`（`registry.rs` `TOOL_TABLE`）+ 动态条目 `code`（#192，`tools.codeTool` 配置启用，QuickJS 沙箱） |
| 主要可扩展点 | **TypeScript 扩展**（进程内） | **无**（工具表编译期静态） |
| 界面 | TUI（1.0 起**默认全屏**）+ print / JSON / RPC / SDK | TUI（`shell-tui`）+ `-p` / `--mode json\|rpc` |
| 分发 | npm 包 + Pi Packages（npm/git）+ 安装脚本 + Nix flake | 源码构建（`soxbot install` 仍在设计） |

## 2. pi 1.0.2 能力面（快照)

### 2.1 工具与暴露治理

- 内置工具 8 个（见上表）；**没有内置联网工具**、**没有内置 git 工具**。
- 两个「内置扩展」工具（默认关，MCP 场景自动开）：
  - **`codemode`** —— 模型写 **JavaScript**，在 **QuickJS 沙箱**里调用其他工具与**非 LLM 模型**。
    - 全局：`tools.<name>(args)`、`text()`、`image()`、`console.log`、`store/load`、`ALL_TOOLS`、`searchTools(query,{limit,namespace})`（BM25，默认 8）、`describeTool`、`describeNamespace`、`models`。
    - `models.classify()`（分类器小模型）、`models.generateImages()`（图像模型）。
    - **只有脚本输出进模型上下文** ⇒ 可并行（`Promise.allSettled`）、可在脚本内过滤大结果。
    - 选项行 `// @options: {"max_output_tokens":2000,"timeout_ms":60000}`；默认输出上限 10000 token，超限保留首尾并把全文写临时文件。
  - **`tool_search`** —— 对**未声明**的工具（`codemode`/`deferred` 暴露，如 MCP 工具）排序并**为下一次调用声明**命中项。
- **`exposure` 五档**：`direct`（默认，进模型）/ `model-only`（进模型、不可被脚本调）/ `codemode`（脚本可调，不进模型）/ `deferred`（同前但 `codemode` 不列，靠 `tool_search` 捞）/ `hidden`（注册但不可达）。
- **`namespace`**：把相关工具分组（MCP server 即此），`instructions` 由 `describeNamespace()` 读取。
- **`annotations`**：MCP 风格 `readOnlyHint` / `destructiveHint` / `idempotentHint` / `openWorldHint`，**不校验**，供权限类扩展自行决策。
- **`prepareLoadout(loadout)`**：工具可动态改写「模型看到的声明」与 `hiddenDeclarations`。`codemode` 仅靠这个钩子 + `exposure` + `ctx.executeTool()` 实现。
- **`ctx.executeTool(name, args, {signal, onUpdate})`**：嵌套调用走**完整**参数校验与 `tool_call`/`tool_result` 钩子，发出带 `parentToolCallId` 的事件；`nestedCalls` 有界记录（每次 ≤8 KiB 参数 / ≤32 KiB 结果、≤256 条）供压缩与 HTML 导出使用；嵌套 `usage` 逐层上卷。

### 2.2 扩展机制（pi 的护城河）

`pi` 的 TypeScript 扩展可注册：**工具、命令、快捷键、provider、工具渲染器、MCP server、事件处理器、终端 UI（`select/confirm/input/editor/notify/setStatus/setWidget/setTitle/setEditorText`）**。

- 工厂函数在进程内加载；扩展可改 instruction、可转换上下文。
- 《Extensions》文档 270 行，规定生命周期、事件与并发、状态、错误与清理、UI 与模式。
- `withFileMutationQueue()` 用于「读-改-写」原子化（文件变更类工具的推荐做法）。

### 2.3 资源与分发

| 资源 | 形态 | 加载 |
|---|---|---|
| **Skills** | markdown + frontmatter（**按需加载**全文，平时只进描述） | 发现 / `--skill` / 包 |
| **Prompt templates** | markdown，作 `/name` 使用 | 发现 / `--prompt-template` |
| **Themes** | 终端配色 | 发现 / `--theme` / `--use-theme` |
| **Pi Packages** | npm / git，声明依赖、可选资源子集、scope 与 identity | `pi install/remove/update/list` |
| **MCP** | `mcp.json`（+ 项目 `.pi/mcp.json` 覆盖）；stdio / HTTP；**OAuth**（动态注册、CIMD、copy-code、per-server 凭据）、`--auth provider <p>` 借用 provider token、`exposure`/`toolExposure` 控制 | 配置驱动 / `pi mcp login\|logout\|list` |

### 2.4 会话、上下文与压缩

- 会话是**事件树**，持久化为 **JSONL**；11 种 entry（`SessionHeader` / `SessionMessage` / `ModelChange` / `ThinkingLevelChange` / `Usage` / `Compaction` / `ContextEdit` / `BranchSummary` / `Custom` / `CustomMessage` / `Label` / `SessionInfo`）。
- 分支：`/fork`（从某条用户消息另开）、`/clone`（原位复制）、`/tree`（导航）、`/import`。
- **`compaction`**：`enabled` / `reserveTokens`(16384) / `keepRecentTokens`(20000) / `modelOverrides`（按 `provider/modelId`）；溢出与长度恢复有**顺序**规则、cut point 规则、`split user-message spans`。
- **`branchSummary`**：切分支时把旧分支总结成一条 entry（`reserveTokens` / `skipPrompt`），并**累积跟踪文件**。

### 2.5 接口面

| 接口 | 说明 |
|---|---|
| **print** | `-p` / `--print`，把最终文本写 stdout；**任一流被重定向且未选 JSON/RPC 时自动进 print** |
| **JSON** | `--mode json`：226 行事件序列规格（agent/turn/message/tool_execution/queue/compaction/retry/RPC-only），可重建流式消息 |
| **RPC** | `--mode rpc`：JSONL 命令/响应，860 行命令参考（prompt/steer/follow_up/abort/clear_queue、get_state/get_messages、模型/思考级/队列模式/树导航/…）；另有 **RPC 扩展 UI** 协议（200 行） |
| **SDK** | TypeScript，进程内建会话；事件订阅、会话配置、自定义存储 |

### 2.6 输入、模型与平台

- 输入：`@path`（文本**或图片**）、管道 stdin、选中文件/图片/粘贴文本/shell 输出转消息内容。
- 消息内容块：`Text` / **`ImageContent`** / `ThinkingContent` / `ToolCall`。
- 模型：订阅 / API key / 本地（llama.cpp router、`/llama`）/ 兼容端点 / **自定义 provider** / **虚拟模型**（路由与状态）/ **分类器模型** / **图像模型**。
- 认证命令：`pi auth check`（`ready`/`not_ready`/`invalid` → 0/1/2）`print-api-key` `print-bearer-token`（`--no-refresh` / `--min-expiry`）。
- 云专有：Radius、Azure OpenAI、Amazon Bedrock（profile / IAM / bearer / 临时凭据）、Google Vertex、Cloudflare AI Gateway、Cloudflare Workers AI（含 Clef 分类器）。
- 平台：Windows 原生（`powershell` 工具、Git Bash）、Termux/Android、tmux、容器化（Docker / Docker Sandboxes / OpenShell / Gondolin）、8+ 终端专有适配（Kitty/iTerm2/Apple Terminal/Ghostty/WezTerm/Alacritty/VS Code/Zed/IntelliJ）、IME 候选窗、Shift+Enter 转发。
- 其它：`/scoped-models`（Ctrl+P 循环）、`samplingParamsByThinkingLevel`（**1.0.2 新增**，按思考级配 temperature/top_p）、`--offline` / `PI_OFFLINE`。

### 2.7 安全模型

- **project trust** 决定是否加载项目资源；文档**明确说明不沙箱工具调用**——「工具与扩展以 pi 进程的操作系统权限运行」。
- 隔离靠**外部**（容器 / 沙箱 / OpenShell）。
- 审批不是内建概念，示例用扩展的 `tool_call` 钩子 + `ui.confirm` 自行实现。

## 3. soxbot 0.3.0 能力面（快照）

### 3.1 内置工具（12 个，`TOOL_TABLE` 单一真源，ADR-016）

| 组 | 工具 | 说明 |
|---|---|---|
| `bash` | `bash` | `sh -c`，**不受路径沙箱约束**；**审批闸门缺省不问**（`approval.mode=auto`，ADR-027 对齐 pi；`ask` 才逐条问，`deny-bash` 全拒） |
| `fs` | `fs_read` `fs_write` `fs_edit` `fs_patch` `fs_list` | 受 workspace 沙箱；`fs_patch` 为**两阶段原子**多文件补丁（≤50 hunk，任一失败**零写入**） |
| `search` | `search_grep`（字面/正则，`regex` crate）`search_find` `glob` | |
| `git` | `git` | **只读** 6 子命令（`status/diff/log/show/blame/branch`）+ 每子命令开关白名单 + `--` 分隔 + 数组传参（零注入） |
| `net` | `web` `fetch` | provider 抽象（`ddg` 缺省 / `searxng`）；**缺省启用 + 缺省免审批**（ADR-018/019）；`denyDomains` 始终生效 |
| `mcp` | MCP 工具 | `mcp.json` 驱动 |

治理：`RolePolicy`（`tools_allow`/`tools_deny` sidecar，deny 优先）+ `net.enabled` + `active_tool_defs(defs, net, role)` 唯一函数 ⇒ prompt 工具段与 `request.tools` **同源**。

### 3.2 已实现（源码扫描 / 实机）

- **TUI**：`shell-tui`（3798 行）+ `hotkeys`、`truecolor`、braille spinner、markdown 渲染。
- **斜杠命令 28 条**：`/new` `/resume` `/fork` `/clone` `/tree` `/compact` `/copy` `/export` `/import` `/name`(?) `/session` `/model` `/thinking` `/settings` `/login` `/logout` `/reload` `/hotkeys` `/changelog` `/quit` `/role` `/runs` `/cancel` `/status` `/logs` `/view-prompt` `/skills` `/nodes` `/theme`。
- **审批**：核心内置 `ApprovalGate`（`approve_bash` / `approve_net`）+ 策略档 + **拒绝台账** + TUI 内联 y/a/n。
- **路径沙箱** + **域名策略** + **凭据**（`$ENV` / `os keychain`，禁明文 R13）。
- **技能** `prompt/skills.rs`、**MCP** `core/src/mcp.rs`、**角色 sidecar** `prompt/roles.rs`（#118）、**主题** `tui_theme.rs`。
- **会话存储** `core/src/session/`、**Runtime**（start/stop/status/restart/logs）、**RPC/JSON 模式**（有 `rpc_mode_e2e` 测试）、`--export`。
- **门禁**：`gate.sh all` 10 门 + 覆盖率下限 95%；`classify-change.sh` 轻轨选门。

### 3.3 CLI 实机面（`args.rs` + `soxbot --help` 实测）

```text
--init  --force  --from-pi  --print-config-schema  -p  -a  --no-approve
--approval-policy  --mode  --export  --role  --skill  --no-skills
--mcp  --no-mcp  --models  --all  --self  --version   + runtime <子命令>
```

- 无 `--help`（顶层报「未知参数」）；TUI 入口旗仅 `--role`/`--skill`/`--no-skills`/`--mcp`/`--no-mcp`/`--mode tui`。
- 无 `@file`、无管道 stdin。

## 4. 差距分层

### 4.1 真差距（pi 有 / soxbot 无）

| # | 能力 | 严重度 | 备注 |
|---|---|---|---|
| 1 | **扩展机制**（TS 扩展注册工具/命令/快捷键/provider/渲染器/MCP/事件/UI） | **分水岭** | 「`TOOL_TABLE` 是**编译期**常量，用户无法新增任何东西」——**部分已解**（ADR-211）：`custom_commands.rs`（自定义斜杠命令）、`hooks.rs`（5 事件）、`mcp.json`（外部工具）；**仍缺**：TS 式扩展脚本（注册新工具/provider/渲染器） |
| 2 | **codemode**（QuickJS 沙箱脚本调工具/模型） | 高 | ~~未实现~~ → **已实现**（ADR-211 核对）：`core/src/tools/codemode.rs` + `rquickjs` 依赖 |
| 3 | **工具暴露治理**（`exposure` 五档 + `tool_search` + `prepareLoadout`） | 高 | ~~只有二元「在/不在」~~ → **已实现**（ADR-211 核对）：`exposure.rs`（`Full`/`Deferred` 等）+ `tool_search`（registry 的 deferred 索引，命中后 promote） |
| 4 | **CLI 面** | 高 | ~~实现 ~20~~ → **已扩**（ADR-211 核对）：`args.rs` 现解析 **90** 个 `--` 长旗标 |
| 5 | **多模态输入**（读图 / `@file` / 管道 stdin / ImageContent） | 高 | ✅ **已入库**（Epic #125）：#129 内容块（保序）/ #131 `read` 读图 + DEC（5 MiB·2000px·6000px·20 张） + `images.autoResize` / #130 两类 provider 编码（**并修 anthropic 保序缺陷**）/ #132 `@file` + 管道 stdin。**未做**：TUI 面粘贴/附加（MM-5 后置）⇒ 与 pi 的差距**仅剩交互面** |
| 6 | **prompt 模板** | 中 | ~~无「可复用消息文本」~~ → **已实现**（ADR-211 核对）：`core/src/templates.rs`（`PromptTemplate`/`TemplateLibrary`/`find`），TUI 侧已接入（`tui_session.rs:6792`） |
| 7 | **键位自定义** | 中 | ~~0 处实现~~ → **已实现**（ADR-211 核对）：`cli/src/keybindings.rs`（`keybindings.json`，fail-closed）+ `shell-tui/src/keymap.rs`（30 个可绑定动作） |
| 8 | **压缩参数化 + 分支摘要** | 中 | ~~无 `reserveTokens`/`keepRecentTokens`/`BranchSummary`~~ → **已实现**（ADR-211 核对）：`config.rs:636-697`（`reserve_tokens`/`keep_recent_tokens`/`branch_summary`）；**仍缺**：溢出恢复顺序 |
| 9 | **provider 矩阵 + 认证命令** | 中 | ~~云专有认证全缺；无 `auth check`~~ → **部分已解**（ADR-211）：`auth list`/`auth check` 已在 `args.rs:2052-2053`；**仍缺**：bedrock/vertex 传输层（`is_implemented()` 为假，加载期报错） |
| 10 | **分发体系** | 中 | 无包概念（因无扩展机制）；无 pip/npm 类安装路径 |
| 11 | **平台适配** | 中 | ~~`powershell` 工具、Windows 归 M6~~ → **Windows 已可构建/运行**（ADR-123/125，回环 TCP 传输 + PowerShell shell 选择：`shell.rs:27`）；**仍缺**：Termux、tmux 等 |
| 12 | **SDK** | 低 | 语言生态使然；RPC 已有 |
| 13 | **`/share`** | — | **有意不做**（隐私，业主已裁），不算差距 |

### 4.2 反超（soxbot 有 / pi 无）

| # | 能力 | 说明 |
|---|---|---|
| 1 | **内置联网** | pi **无** `web`/`fetch`；联网须 bash+curl 或 MCP。soxbot 有 provider 抽象 + 域名策略 |
| 2 | **内置 git（只读）** | pi 走 bash |
| 3 | **多文件原子补丁** | pi 只有逐处 `edit` |
| 4 | **核心内置审批闸门** | pi 靠扩展手写；`--approve` 只是「信任项目文件」 |
| 5 | **路径沙箱** | pi 明文「不沙箱工具」 |
| 6 | **daemon Runtime + 多 Shell attach** | pi 单进程 |
| 7 | **角色一等公民（sidecar + 工具白名单）** | pi 靠 skills + templates 组合 |
| 8 | **交付契约**（结论/产物路径/如何验证/风险） | pi 无此约束 |
| 9 | **产物库 + GUI/Studio 路线** | pi 无 GUI 路线 |

### 4.3 内部落差（**不是** pi 的差距：合同 vs 实现）

[cli-surface.md](cli-surface.md) §6 把约 40 个参数列为 **M1a**；`args.rs` 实际只认 §3.3 那批。**合同有、实现无**：

`--provider` `--model` `--thinking` `-c/--continue` `-r/--resume` `--session` `--fork` `--session-dir` `--no-session` `-n/--name` `-t/--tools` `-xt/--exclude-tools` `-nt/--no-tools` `-nbt/--no-builtin-tools` `--system-prompt` `--append-system-prompt` `-nc/--no-context-files` `--prompt-template` `--theme` `--list-models` `-e/--extension` `--tui-mode` `--verbose` `--offline` `@file` 管道 stdin `-h/--help`

> TUI 斜杠命令反而基本齐备 —— **落差集中在 CLI 面**。
> **已立案**：[#124](https://github.com/soxbot/soxbot-core/issues/124) epic(cli)；机械对账（已实现 19 / 未实现 33 项）见该 Issue 评论。
> **已入库**：CLI-2 帮助系统（`-h/--help`，此前 `soxbot --help` 报「未知参数」）。
> **待裁定**：剩余 33 项——补实现（合同字面义，建议）还是改期限。

## 5. 按性价比的建议（**建议，非承诺**）

| 优先 | 项 | 理由 |
|---|---|---|
| **P0** | 补 CLI 面 + `-h/--help` | 合同已承诺、纯加法、成本低；当前**连 `--help` 都没有**，用户无法自助 → **已立案 [#124](https://github.com/soxbot/soxbot-core/issues/124)** |
| **P0** | 多模态输入（`read` 读图 + `@file` + 管道 stdin） | pi 的日常刚需；soxbot 完全没有 → **已立案 [#125](https://github.com/soxbot/soxbot-core/issues/125)** |
| **P1** | 工具暴露治理（`deferred` + `tool_search`） | 比全量 codemode 便宜得多，收益相近；不做则 MCP 一接就撑爆 prompt |
| **P1** | 压缩参数化 + 分支摘要 | 长会话可用性的前提 |
| **P2** | **扩展机制** | pi 的护城河；但**是架构决策** ⇒ 方向已收敛（见 §6）：**声明式 + 既有原子操作**，工作重心是**补齐能力形态** |
| **P2** | codemode | 依赖扩展/沙箱基建；收益大但后置 |
| **P3** | provider 矩阵、平台适配、分发、SDK | 按实际场景驱动 |

**一条判断**：pi 的**反超项无需追平**——soxbot 的路线是 **daemon + 沙箱 + 审批 + 产物库**，不是「更好的 pi」。必须补的是 **P0**（「连基本用法都缺」），**P2 扩展机制**已定方向（§6）——不再是「选机制」，而是「**补齐形态**」。

## 6. 扩展机制：方向已收敛（原「三选一」已推翻）

> **已立案**：[Issue #123](https://github.com/soxbot/soxbot-core/issues/123) —— **spike(extension): 声明式能力扩展——能力形态补齐路线图（skill/mcp/agent/hooks/a2a + 权限声明）**。
> **2026-10-05 重写**：业主裁定需求五条口径后，原「A/B/C 三选一」框架被推翻（详见 #123 §1.0/§1.1）。判定阈值**待业主批准**（批准前不得采数）；结论落 ADR 后回写本节。

**收敛结果**（依据业主五条需求口径）：

| 原路线 | 结论 | 依据 |
|---|---|---|
| **A 进程外扩展协议** | **不单独存在** —— 与 C 同属「声明式 + 外部执行」家族的**两端**（运行时握手 vs 配置声明） | 本仓 **A 侧握手已落地**（`McpPool`）；**C 侧文件式声明当时未实现**（MCP 仅能由 `--mcp name=path` 声明，`mcp.json` 是目标态）——**现已补齐**：`core/src/mcp_config.rs` + `assembly.rs` 读 `mcp.json` 并与 `--mcp` 合并（同名旗标覆盖），见下表 F-1 |
| **B 内嵌脚本引擎**（Lua / Rhai / QuickJS） | **否决** —— 它要求用户**改学脚本语言**（开发成本并未下降），且脚本跑在**主进程内**、权限关不住 | 业主需求第 **2**、**4** 点 |
| **C 声明式能力** | **即选定方向** —— 但**不以「不做扩展」为前提**：仍需补齐 hooks / 子 agent / a2a / 自定义命令 | 业主需求第 **1**、**3**、**5** 点 |

**为什么不需要新的 function 执行通道**（业主需求第 5 点）：soxbot 的 `bash` / `fs_*` / `git` / `web` / `fetch` **已是「全部原子操作」的完备集**——「声明式调 mac 上的 app」现在就能用 `bash` 做到。缺的只有三样：① **声明**（名字 / 参数 / 何时该用）② **prompt 子集**（skill 式注入）③ **前置围栏**（权限准入）。

**行业参照**（判定「和其他 agent 差不多」的参照系）：**Claude Code / Codex / opencode 均为「声明式 + 外部进程」**（MCP + markdown 定义的 skill / 子 agent / 命令 + 配置化 hooks）；**唯有 pi** 以**进程内 TypeScript 扩展**为主力——而那条路要求用户写 TS，开发成本高、生态锁死。

**待补的能力形态**（#123 §4.1 覆盖矩阵）：

| # | 形态 | 本仓现状 |
|---|---|---|
| F-1 | 工具（外部程序，MCP 即此） | ✅ **已补全**（MCP 通道 + **`mcp.json` 文件式声明**（`core/src/mcp_config.rs`；`assembly.rs` 读它并与 `--mcp` 合并，同名旗标覆盖）） |
| F-2 | skill（prompt 子集） | ✅ 已有 |
| F-3 | 自定义斜杠命令 | ✅ **已实现**（`core/src/custom_commands.rs`，模板目录式） |
| F-4 | hooks（事件时执行命令） | ✅ **已实现**（`core/src/hooks.rs` + `cli/src/main.rs` 接线 5 个事件；`docs/schema/config/hooks-json.md`） |
| F-5 | 子 agent（能独立跑完任务） | ✅ **已实现**（role = prompt `.md` + sidecar `.toml`：工具白/黑名单、`[model]` 模型覆盖与 thinking 档位；`agent::delegate` + `councilMembers`） |
| F-6 | a2a（agent 间通信） | ✅ **已实现**（`cli/src/intercom.rs` 每 TUI 会话一 socket 的 serve 面；`/tell`、ask、handover；ADR-033 M3） |
| F-7 | 权限声明（前置围栏） | 🟡 **零件齐、未组装**（路径沙箱 + `denyDomains` + 审批 gate；`EffectivePolicy.approval` 仍未接闸门，见 ADR-116 §4） |

> **覆盖矩阵已按当前实现回填**（F-1/F-3/F-4/F-5/F-6 均已落地，见 ADR-174 §5 与表内文件指针）。
> **原 T3/T4 结论（2026-10-05）**：覆盖矩阵已采数、机械分档已完成 ——
> 甲（声明式直通）**F-2 / F-7**；乙（需专门机制）**F-1 / F-3 / F-4 / F-5**；丙（交业主判）**F-6**。
> 完整矩阵与证据：`spikes/capability-forms/evidence/matrix.md`；
> **结论（**`accepted`**，业主 2026-10-05 批准）：[ADR-020](../decisions/adr-020-capability-forms.md)** —— 「声明式 + 既有原子操作，补齐形态，不引内嵌脚本引擎」。
> **补充优先级待业主排序**（#123 §4.4：优先级不属机械判定）。
> **spike 实证**：真实模型仅凭一份声明就读起沙箱外（`~/Documents`）文件，workspace 零改动；围栏 8/8 验真。

## 7. 变更记录

| 日期 | 内容 |
|---|---|
| 2026-10-05 | 首版研究快照（pi 1.0.2 / soxbot 0.3.0）；业主确认落档 + 扩展机制选型立 Issue（[#123](https://github.com/soxbot/soxbot-core/issues/123)） |
| 2026-10-05 | 业主批准 P0 两项立案：[#124](https://github.com/soxbot/soxbot-core/issues/124)（CLI 面补全）、[#125](https://github.com/soxbot/soxbot-core/issues/125)（多模态输入）；均含待业主裁定的开放项 |
| 2026-10-05 | **多模态输入全链路入库**（Epic #125：#129 协议块 → #131 `read` 读图/DEC/开关 → #130 两类 provider 编码 → #132 `@file`/stdin）⇒ **§4.1 第 5 行随之更新**；收口回写见 #133（`docs/schema/messages/journal-message-v1.md`、`docs/schema/config/images.md`、`cli-surface.md §6/§6.1`、`core-usage.md`）|
| 2026-10-05 | **§6 重写**：业主裁定需求五条口径 ⇒ 扩展机制**方向收敛为「声明式 + 既有原子操作」**，原 A/B/C 三选一推翻（B 否决）；工作重心转为**补齐能力形态**（F-3/F-4/F-5/F-6/F-7） |
| 2026-10-05 | **Agent 自纠**：§6 删去误记的 `mcp.json`（不存在）；**F-1 由「✅ 已有」下调为「🟡 半个」**——A 侧握手已有、C 侧文件式声明未实现 |
| 2026-10-05 | **#123 T2～T5 收口**：spike 搭建 + 骨干实验 AC-1 达成；出 **F-1～F-7 覆盖矩阵**与机械分档（甲 F-2/F-7 · 乙 F-1/F-3/F-4/F-5 · 丙 F-6）；**F-5 描述更正**（role 无模型覆盖、无任务交接）；**ADR-020 落 `proposed`**；本节增结论段 |
| 2026-10-05 | **ADR-020 转 `accepted`**（业主批准，T7）⇒ 本节结论段随之更新；T7 的「丢弃 `spikes/capability-forms/`」**修订为保留证据**（该 ADR 正文引用其 `evidence/*`，照原计划丢弃会使引用悬空）|
| 2026-10-05 | [#125](https://github.com/soxbot/soxbot-core/issues/125) 开放项 O-1/O-2/O-3 业主已裁定：单图 5 MiB / >2000px 触发降采样 / 6000px 硬拒 / 20 张每请求 / 做压缩 |
| 2026-12-31 | **覆盖矩阵按当前实现回填**（ADR-174 §5）：**F-1 / F-3 / F-4 / F-5 / F-6 已落地**（`mcp.json` 文件式声明 / `custom_commands.rs` / `hooks.rs` + `main.rs` 5 事件接线 / role `[model]` 覆盖与 thinking 档位 / `intercom.rs` a2a），§6 结论段的「C 侧文件式声明未实现」同步改为「当时未实现、现已补齐」；**F-7 仍为「零件齐、未组装」**（`EffectivePolicy.approval` 未接闸门） |
