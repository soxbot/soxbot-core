# 功能清单与外部契约（CLI / TUI）

> 状态：**草稿 v3**（2026-09-12）—— 按业主重申的 **scope** 重写：**CLI/TUI 与 pi agent 同级，只做简单功能**
> 目的：**以终为始**——先把"用户能看到、能敲到的表面"定下来，再由它反推实现与 roadmap。
> 事实基准：本机实测 pi agent 的 CLI 面（**35 个参数 / 3 个子命令 / 23 个斜杠命令**）与 `models.json` 结构。

## 0. Surface 归属原则（scope 铁律）

| Surface | 定位 | 承载 |
|---------|------|------|
| **CLI / TUI** | **和 pi agent 一样简单**——对话 + 工具 + 配置 + 一次性执行 | 会话、模型/provider、工具调用、指令、技能、MCP、角色**切换**、审批、诊断 |
| **GUI / Studio** | **所有复杂的东西**——可视化、编辑、批量编排、资产管理 | 时间线剪辑、画布、波形、文档编辑与预览、产物库、任务图可视化、多 agent 编排、跨设备完整体验 |

**判定问句（新增能力必须过这道门）**：

> **这项能力 pi agent 有没有？如果没有，且不是 daemon 架构强制的，就不许进 CLI/TUI。**

**关键澄清**："概念存在于 core" 与 "表面不暴露" 不矛盾：

- `Run` / `Artifact` 等概念**必须在 core 存在**（任务图、产物溯源、审批归属、预算分摊的架构需要）；
- 但它们的**可视化与管理归 GUI**；TUI 里"一次委托"就是**一句话 + 执行**，用户不需要看见 Run 的图。

## 1. 命名与形态

| 项 | 决定 |
| ---- | ------ |
| 二进制名 | `soxbot`（**不提供短别名**，业主 2026-09-12 决议） |
| 无参数启动 | `soxbot` → 启动 TUI，并**自动拉起 Runtime**（若未运行） |
| 一次性执行 | `soxbot -p "<目标>"` → 执行后打印结果并退出（**与 pi 的 `-p` 一致，不引入 `run` 子命令**） |
| 配置位置 | 用户级 `~/.soxbot/`；项目级 `.soxbot/`（覆盖） |
| Shell 清单 | TUI（M1）；macOS / Windows / Linux / Android GUI（M2+） |

**与 pi 的关键结构差异**：pi 是单进程；我们是 **Runtime（常驻）+ Shell（多个）**。因此 CLI 只多出**一层运行时管理**，其余保持一致。

## 2. 功能清单（按 Surface 归属）

图例：✅ 主要承载 ｜ ⚠️ 最小/只读 ｜ ❌ 不承载

| 域 | 功能项 | CLI/TUI | GUI/Studio | 期次 |
| ---- | -------- | --------- | ------------ | ------ |
| **A 会话与上下文** | 新建/恢复/分支/克隆/会话树/压缩/导出导入/命名 | ✅ 全部 | ⚠️ 会话侧栏（可视化） | CLI M1 / GUI M2 |
| | 跨设备 attach | ✅ `/attach`/`/detach` 监看（[#195](https://github.com/soxbot/soxbot-core/issues/195)，2026-11-24 入库：事件流投影 + 审批回流） | ✅ 完整多端视图 | M7 已落 CLI 面 / GUI M4+ |
| **B 任务与编排** | "一次委托"（会话内一句话触发 Run） | ✅ 对话即执行 | ✅ 同一状态的可视化 | M1 |
| | 队列可见 | ⚠️ **一行指示 + `/cancel`** | ✅ 完整队列与进度面板 | M1 / GUI M3+ |
| | 任务图 / 节点可视化 | ❌ | ✅ | M3+ |
| | 多 agent 编排（team/swarm）与监控 | ❌（见 [multi-agent.md](multi-agent.md) §5） | ✅ | M4/M5 |
| | 审批 | ✅ **内联 yes/no 确认** | ✅ 审批中心（队列、历史、策略） | M1 / GUI M3+ |
| **C 生成能力** | chat（对话/推理） | ✅ | ✅ | M1 |
| | image / video / audio **生成** | ⚠️ 对话触发 + 打印产物路径 | ✅ 参数面板、预览、重生成 | M4/M5 |
| | 资产**编辑**（滤镜/裁剪/剪辑/音轨/调色） | ❌ | ✅ | M4/M5 |
| **D 技能与扩展** | 技能发现/加载/热重载 | ✅ | — | M1 |
| | 技能**显式调用**（强制注入本轮） | ✅ `/demo [args]`（裸名；`/skill:demo` 同效）——`SKILL.md` 全文 + args 合并为**一条用户消息**；未命中/同名并存 ⇒ fail-loud 列清单 | ✅ 菜单内选 | #150 |
| | 技能**按需加载**（渐进披露） | ✅ **模型侧**：层 4 只列索引（`name`/`description`/`location`），模型用 **`skill` 工具**读全文（ADR-034）；工具面与清单**同源**（用 `-t`/`-xt`/`-nt` 或角色策略关掉 `skill` 组 ⇒ 清单换变体且如实告知无加载手段） | — | #168 |
| | 技能安装 | ✅ `soxbot install <source>` | ⚠️ 商店视图 | M1 / 后期 |
| | MCP 连接 | ✅ 配置驱动 | ⚠️ 图形化配置 | M1 / 后期 |
| **E 角色与指令** | 角色**切换** | ✅ `/role <name>` | ✅ | M1 |
| | 角色**管理**（新建/编辑） | ❌ **直接编辑 `~/.soxbot/roles/`** | ✅ 角色编辑器 | M1（文件）/ 后期 |
| | 指令分层与上下文文件（`AGENTS.md`） | ✅ | — | M1 |
| **F 产物** | 落盘 + 路径可查 | ✅（最小） | ✅ | M1 |
| | 产物库浏览/预览/版本对比/编辑/导出 | ❌ | ✅ | M3+（Office Desk 起） |
| **G 模型与来源** | `models.json`、`--list-models`、`/model`、`/login` | ✅ | ⚠️ 图形化 | M1 / 后期 |
| | 本地/局域网算力（ollama/llama.cpp/vLLM） | ✅ 配置 base_url | ⚠️ 自动发现 UI | M1 / M2 |
| | 上下文预算 | ✅ `/session` 显示 | ✅ 用量面板 | M1 |
| | 成本统计与上限 | ⚠️ 显示 | ✅ 成本面板 | M1（显示）/ 后期（上限） |
| **H 工具** | bash / fs（read/write/edit/list/patch）/ grep（字面+正则）/ find / glob / ls / git（只读）/ web / fetch | ✅ | — | M1 |
| | 移动端能力子集（仅 web/fetch） | — | ✅（移动 Shell） | M7 |
| **I 界面** | TUI | ✅ | — | M1 |
| | 4 个 Studio（Office Desk / Drawer / Sound / Director） | — | ✅ | M3~M5 |
| **J 治理与运维** | 审批策略 / 权限白名单 / 路径沙箱 | ✅（配置 + 内联确认） | ✅ 设置界面 | M1 / M2+ |
| | Runtime 生命周期 | ✅ `soxbot runtime` | ⚠️ 状态指示 | M1 |
| | 诊断导出 | ✅ `soxbot doctor --export` | — | M1 |
| | 配额 / 审计 / 多租户（服务端） | ❌ | ⚠️ 服务端控制台 | 后期 |

## 3. 与 pi 的对照

| 类别 | 内容 |
| ------ | ------ |
| **继承（保持一致性，降低迁移成本）** | `-p/--print`、`--mode json\|rpc`、`--provider`/`--model`/`--thinking`/`--api-key`/`--list-models`/`--models`、`-c/--continue`、`-r/--resume`、`--session`/`--fork`/`--session-dir`/`--no-session`、`-n/--name`、`-t/--tools`/`-xt/--exclude-tools`/`-nt/--no-tools`、`--skill`/`--no-skills`、`--no-context-files`、`--system-prompt`/`--append-system-prompt`、`--tui-mode`、`--theme`、`--verbose`、`-a/--approve`、`--`、`-h`、`-v`；子命令 `config` / `install` / `update`；斜杠命令 `/new` `/resume` `/fork` `/clone` `/tree` `/compact` `/copy` `/export` `/import` `/name` `/session` `/model` `/thinking` `/settings` `/login` `/logout` `/reload` `/hotkeys` `/changelog` `/quit` `/update skills`；**技能显式调用** `/<name> [args]`（裸名，与 `/skill:<name>` 同效；内置同名时用 `/skill:<name>`）；`models.json` 的 provider/model schema |
| **必要新增（仅 5 项，全部是架构或治理强制）** | ① `soxbot runtime <start\|stop\|status\|restart\|logs>`（**daemon 架构强制**，pi 单进程无此层）；② `/role <name>`（角色**切换**，管理归文件）；③ `--approval-policy`（治理；pi 只有 `--approve`）；④ `/runs`（**一行**）+ `/cancel`（ADR-014 的队列可见性要求）；⑤ `/status`、`/logs`（daemon 状态与日志，架构强制） |
| **归 GUI（不在 CLI/TUI）** | 产物库管理、资产编辑（滤镜/裁剪/剪辑/音轨/调色）、时间线/画布/波形、任务图与多 agent 可视化、编排配置、Studio 切换、跨设备完整体验、审批中心、成本面板 |
| **不做 / 保留** | `/share`（上传 gist）——**M2+ 前不实现，但保留设计（保留命令名与扩展点）**；理由：隐私与合规，内容外发一律走用户手动导出。`--trust` 的"项目信任"改为**显式白名单 + 审批策略** |

## 4. `soxbot --init` 做什么

**目标**：一条命令把机器变成"可用状态"，且**幂等**（已存在不覆盖，除非 `--force`）。

| 步骤 | 内容 |
| ------ | ------ |
| 1 | 创建 `~/.soxbot/` 目录骨架（sessions / artifacts / roles / skills / logs） |
| 2 | 生成 `config.json`（默认模型、TUI 偏好、审批策略、上下文预算、并发参数） |
| 3 | 生成 `models.json` 模板：常见 provider 骨架（**含本地/局域网类型**：`ollama` / `llama.cpp` / `vLLM` 的 base_url 形式） |
| 3b | 生成 `roles/EXAMPLE.toml` —— 角色 sidecar 的**纯注释**示例（不构成角色：无同名 `.md`，`list_roles` 不收录）。**不计入** TC-AC7-1 的「两文件」结果计数（该契约冻结 `outcomes.len()==2`），在报告里单列一行 |
| 4 | 凭据引导：写 `$ENV_VAR` 引用或存入 **OS Keychain**（不落明文） |
| 5 | 环境自检（等价 `doctor` 前置）：平台工具（bash/git/ffmpeg）、终端能力、磁盘、编码 |
| 6 | 打印"下一步"：`soxbot` 直接开始；修改 `models.json` 接入本地算力 |
| 参数 | `--force`（覆盖）、`--no-keychain`、`--profile <name>` |

## 5. CLI 子命令（收敛后：pi 级 + daemon 强制）

| 子命令 | 说明 | 期次 |
| -------- | ------ | ------ |
| `soxbot` / `soxbot "<prompt>"` | 启动 TUI（自动拉起 Runtime）；带 prompt 作为首条输入 | M1a |
| `soxbot -p "<goal>"` | 一次性执行并打印结果后退出（对齐 pi 的 `-p`） | M1a |
| `soxbot --init` | 初始化向导（见 §4） | M1a（同格注明：`--force` → M1c） |
| `soxbot onboard` | 首次引导：选供应商 → 填 key/登录 → 选默认模型（写 models.json / config.json） | M1c |
| `soxbot config <get\|set\|edit\|path\|list>` | 配置读写（对齐 pi 的 `pi config`） | M1c |
| `soxbot install <source>` | 安装技能/扩展包（对齐 pi 的 `pi install`；支持 npm/git/path） | M1c |
| `soxbot update [--all\|--skills\|--models\|--self]`（`update skills` 与 `--skills` 同义） | 更新（对齐 pi 的 `pi update`）。`--skills` = 拉官方技能到 `skills/official/`（`soxbot/skills`，可用 `SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF` 覆盖）+ 按 registry 重拉已装技能 | M1c |
| `soxbot runtime <start\|stop\|status\|restart\|logs>` | **常驻运行时管理**（架构强制新增） | M1a |
| `soxbot doctor [--export]` | 环境自检 / 诊断包导出 | M1c |
| `soxbot gui` | 启动 GUI 客户端（**仅启动器**，不含编辑功能） | M2+ |
| `soxbot version` | 版本（完整版 `x.y.z-{hash}`） | M1a |

> **已移除**（归 GUI 或改为文件编辑）：`run` / `runs` / `artifact` / `role` / `model` / `skill` / `session` / `mcp` / `studio` 等子命令组。
> 理由：pi 没有这些；会话与产物的**管理**是 GUI 的职责，配置类改动直接编辑文件。

## 6. CLI 全局参数

| 分组 | 参数 | 期次 |
| ------ | ------ | ------ |
| **模型** | `--provider`、`--model <pattern\|provider/id[:thinking]\|auto>`（auto = 开意图路由的保留字，见 §4 CLI-3 注）、`--thinking <off…max>`、`--api-key`、`--list-models [search]`、`--models <patterns>` | M1a |
| **会话** | `-c, --continue`、`-r, --resume`、`--session <path\|id>`、`--fork <path\|id>`、`--new`、`-n, --name`、`--session-dir <dir>`、`--no-session` | M1a（**✅ CLI-4 已入库**） |
| **角色与指令** | `--role <name>`（★新增） | M1c |
| **角色与指令** | `--system-prompt`、`--append-system-prompt`、`--no-context-files, -nc` | M1a |
| **能力与工具** | `-t, --tools`、`-xt, --exclude-tools`、`--no-tools, -nt`、`--no-builtin-tools, -nbt` | M1a（**✅ CLI-6 已入库**） |
| **能力与工具** | `--skill <path>`、`--no-skills` | M1c |
| **MCP** | `--mcp <name\|path>`、`--no-mcp` | M1c |
| **权限与审批** | `--approval-policy <ask\|auto\|deny-readonly>`（★新增） | M1b |
| **权限与审批** | `-a, --approve` | M1a |
| **权限与审批** | `--no-approve` | M1a |
| **运行时** | `--runtime <auto\|spawn\|attach>`、`--runtime-url <path\|host:port>` | **✅ [#194](https://github.com/soxbot/soxbot-core/issues/194) CLI-8 已入库**（语义见 §6.1.1；M7 `/attach` 跨设备 TUI 面另立） |
| **输入（多模态）** | `@path`（裸位置参数：文本/图片附件）、管道 stdin（**非 TTY** 时自动读取并前置） | M1a（**✅ [#132](https://github.com/soxbot/soxbot-core/issues/132) 已入库**） |
| **输出与集成** | `-p, --print` | M1a |
| **输出与集成** | `--mode <json\|rpc>` | M1c |
| **输出与集成** | `--export <in> [out]` | M1a |
| **界面与运行态** | `--theme <名称>`、`--use-theme <名称>`、`--no-themes`、`--verbose`、`--offline` | M1a（**✅ [#124](https://github.com/soxbot/soxbot-core/issues/124) CLI-7 已入库**） |
| **TUI** | `--tui-mode <regular\|fullscreen>` | M1a（**✅ [#124](https://github.com/soxbot/soxbot-core/issues/124) CLI-7 ①(a) 已入库**；**缺省 = `fullscreen`**（**ADR-024 D-60**，2026-10-21 翻转：与 pi/codex 缺省对齐；自绘文档 + `ctrl+shift+f` 屏内搜索 + 退出 dump transcript）；`regular` = **显式 opt-in**（#112-P6a inline 主屏，输出进终端**原生 scrollback** ⇒ 系统滚动/搜索/复制可用）） |
| **元信息** | `--`、`-h, --help`、`-v, --version` | M1a |

> **`@path` 与 stdin 的语义（[#132](https://github.com/soxbot/soxbot-core/issues/132)；业主 2026-10-05 裁定 **(b)**）**：
> `@path` **只**从**裸位置参数**识别；**`-p <goal>` 的值永远是字面文本**（`-p "@a.md 总结"` 不会被切成附件——
> 否则 "a.md 总结" 整串会被当成路径吞掉）。首轮消息顺序 = **`stdin` → `@file`（出现序）→ `-p` 文本**；
> 路径按**工作目录**解析、**沙箱与 `read` 一致**（越界/缺失/不支持类型一律 fail-loud，不静默忽略附件）；
> stdin 仅**非 TTY** 时读取（交互终端绝不阻塞），上限 **5 MiB**（业主 2026-10-05 裁定；超出 fail-loud，不静默截断）。

> **`-p` 面的本地命令分流（agent-autonomy-loop S1 增量；业主选定「范围 1」）**：
> `-p` 的值若以 `/tasks` 或 `/task` 开头（按首个空白切词，须完全相等），则**在本地执行**：
> 不读 stdin、不装配 runtime、不加载模型、不联网；成功退出码 0，失败 1。
> 分流点位于一切副作用之前。**其余输入（含其它 `/` 开头者）行为不变**，照旧作为字面文本交给模型。
> 此条与上条裁定 **(b)** 互不冲突：`-p` 的值仍不做 `@path` 识别；仅新增这两条命令的分流。
> 这是**刻意的不一致**：同为斜杠命令，仅这两条在 `-p` 面本地执行。行为实现见
> `crates/cli/src/main.rs` 的 `local_task_request`；执行逻辑与 TUI 共用
> `soxbot_core::tasks::run_request`。

> **`-p` 面的 S2 锚定边界（agent-autonomy-loop S2）**：`/task anchor|unanchor|resume` 同样本地执行；
> 锚定所需的会话 id 取自 `--session <id>` 旗标（无该旗标 ⇒ `anchor`/`unanchor` 失败退出 1，`resume` 不需要）。
> `/task handoff` 在 `-p` 面**拒绝**（退出 1）：交接摘要需要会话转写与模型调用，属 TUI 面能力；
> `-p` 面不为此装配模型（范围 1 的边界不变）。

> **TUI 面的退出强制交接（agent-autonomy-loop S2，plan Q11=A「宽松 + 强制交接」）**：
> 会话锚定了 task 时，常规退出（`/quit`、空行 `Ctrl+C` / `Ctrl+D`）**先在后台生成交接摘要**（四段：
> Anchored / Done / Remaining / Next），摘要落盘后才放行退出；生成中再按退出 ⇒ 如实提示「仍在生成」；
> 生成失败 ⇒ 提示 `Enter` 重试 / `Esc` 放弃并退出（**宽松**：放弃不阻止退出，但回显留痕，task 留在看板，
> 下次可用 `/task handoff` 补写）。对话框内的 `Ctrl+C`（取消对话框语义）不拦截。
> 摘要由模型生成，写入 task 文件正文（frontmatter 之下）；`/task resume` 读取最近交接摘要接续。

> 优先级：**CLI > 项目 `.soxbot/` > 用户 `~/.soxbot/` > 内置默认**。
> **无 `--orchestration`**：编排配置归 GUI（见 [multi-agent.md](multi-agent.md) §5）。
> **与 Epic #3 §2.3 字面的差异**（期次表注）：Epic #3 §2.3 的**参数面**字面例外**仅 3 项**，而其 **§2.2** 能力面把**角色 / 技能 / MCP → M1c**。本表**按能力面优先**：`--role` / `--skill` / `--no-skills` / `--no-mcp` → **M1c**（共 4 个参数**超出 §2.3 字面**）。该差异**显式登记**（由 Issue #32 的 **AC-6d** 机械断言），**不静默取任一侧**；「§2.3 例外清单同步为能力面口径」已登记于 **Epic #3**。依据：Epic #3 §2.2 + 业主 2026-09-14 裁定 **B**。

### 6.1 实现状态对账（[#124](https://github.com/soxbot/soxbot-core/issues/124) CLI-1）

> - **已入库**：**首轮输入面**（[#132](https://github.com/soxbot/soxbot-core/issues/132) / Epic #125 MM-4）——
>   `@path`（**裸位置参数**，文本/图片，可多次、按出现序）与**管道 stdin**（非 TTY 时读取并**前置**）。
>   口径（顺序 / 转义 / TTY / 上限 / 沙箱）见本文件 §6 的裁定 **(b)** 注。
>   - **帮助面已同步**并有**防漂移断言**（#133 T6.6）：`@path` / stdin **不是旗标**，不匹配 AC-9 的
>     旗标形扫描 ⇒ 单列 `FIRST_INPUT_HELP` + `help_covers_first_input_face` 断言；stdin 上限
>     「5 MiB」另由 `stdin_limit_label_matches_runtime_constant` 与运行时常量对账。
>   - **TUI 面**：**`@path` 附件与 `@` 文件补全已入库**（[#149](https://github.com/soxbot/soxbot-core/issues/149) P4a，
>     2026-10-08）——输入行里 `@path` **按空白分词**识别（`@@x` ⇒ 字面 `@x`；孤立 `@` 不猜），
>     文本段即本轮 goal；附件经 **同一** `runtime::run::FirstInputs`（沙箱/魔数/DEC/落盘与 `-p` 面同源）。
>     与 `-p` 面裁定 **(b)** 的差别只在**载体**：`-p` 的值是字面文本（argv 里 `@` 不触发），
>     TUI 的整行就是用户输入（`@` 触发附件 + 补全）。裸词补 `./`（`FirstInputs` 是路径语义）。
>     图片**在终端里渲染**仍未做（属 MM-5，与 [#2](https://github.com/soxbot/soxbot-core/issues/2) 一并议）。

> **本节不重复本表，只记录「合同 vs 实现」的落地点。** 机械对账结果与逐项处置建议见
> [#124 的对账评论](https://github.com/soxbot/soxbot-core/issues/124#issuecomment-5982174411)。
>
> - **已入库**：CLI-2 帮助系统（`-h/--help` + 子命令帮助 + 单一真源表 + 防漂移断言，
>   提交见 `docs/tasks/fastlane.md`）；并补齐 `--print`（`-p` 长形）与 `-v`（`--version` 别名）。
> - **业主裁定（2026-10-05）：(a) 补实现** —— 合同 §6 的未实现项按 §4.2 全部实现；
>   仅 `-e/--ne`（等 #123）与 `--prompt-template`（等模板机制）显式改期限。
> - **已入库**：**CLI-3 模型组 6 项**（`--provider` / `--model <p/id[:thinking]>` /
>   `--thinking` / `--api-key` / `--models` / `--list-models`）。
>   - **`--thinking <off|minimal|low|medium|high|xhigh|max>` 已端到端接线**（[#126](https://github.com/soxbot/soxbot-core/issues/126)，
>     口径见 [ADR-022](../decisions/adr-022-thinking-level-wiring.md)）：归并优先级
>     **`--thinking` > 角色 `<name>.toml [model].thinking` > `config.defaultThinkingLevel`**；
>     `openai-completions` 面发顶层 `reasoning_effort`（**原样透传**，含 `xhigh`/`max`），
>     `anthropic-messages` 面发 `thinking{budget_tokens}`（表值 `1024/2048/8192/16384`，
>     `xhigh`/`max` **clamp 到 `high`**）；`off` = **不发任何思考字段**；
>     预算装不下（`max_tokens < 2048`）⇒ **fail-loud**（不发请求）；模型不支持推理 ⇒
>     档位不生效 + **stderr 显式告警**（不静默假装已生效）。以上数字**抄自 pi**（ADR-022 §2 逐条标注源码位置）。
>   - `--models` 当前语义为**白名单**（约束 `--model` 解析）；pi 的 Ctrl+P 循环本仓暂无。
>   - **`--model auto`（`backlog-model-auto-toggle` S1–S5）**：`auto` 是**保留字**（不是模型名）——
>     选中/传入 `auto` ⇔ **开启意图路由**（`decision.enabled=true`，`defaultModel` 不动，
>     留作关路由时的回落基准）；选中/传入任何具体模型 ⇔ 路由关 + 该模型成为 `defaultModel`。
>     - **可用前提**：`config.json` 的 `decision` 段存在且 `decision.model` 与 `decision.low` 均非空；
>       未齐备 ⇒ 候选面**不出现 `auto`**，文本命令/旗标**当场拒绝并指名缺失项**（不半写、不静默回落主力）。
>     - **`--model auto` 只在启动时应用一次**（不每轮重放）：TUI 里之后 `/model <具体模型>` 写盘
>       关路由，旗标不抢回。`--provider` 与 `--model auto` 同用 ⇒ **拒绝**（`auto` 无 provider 语义）；
>       `--models` 白名单对 `auto` 跳过。
>     - **三个候选面**都出现 `auto`（齐备时）：模型选择器首行、`/model ` 参数补全首位、
>       `ctrl+p` 循环首位；路由开着时「（当前）」**只标 `auto` 行**。
>     - **状态栏**：路由开 ⇒ `{decision.model} (intent) → {执行目标}`，其中执行目标 = `decision.high`
>       （配了时）否则 `defaultProvider/defaultModel`（显示与实跑一致）；路由关 ⇒ intent 段消失。
>       每帧从 `config.decision` 派生，热切换无需重启；本会话装配失败过后再选 `auto` 会重置重试。
>     - **关闭路由时 `approvalAssist` 同时停用**（复用同一 router）：回显会明示「审批辅助同时停用」
>       （`approvalAssist` 段本身保留不删）。
> - **已入库**：**CLI-4 会话组 8 项**（`-c/--continue` / `-r/--resume` / `--session <id|path>` /
>   `--fork <id|path>` / `--new` / `-n/--name` / `--session-dir <dir>` / `--no-session`）。
>   - **冲突规则单一真源** = `SessionFlags::plan()`（解析期即跑，fail-loud）：
>     `-c` / `-r` / `--session` / `--fork` / `--new` **五选一互斥**；`--no-session` 与一切
>     会话选择旗 + `-n` + `--session-dir` 互斥；`-n/--name` 只对**新建**有效。
>   - **`-c` 无活跃会话 ⇒ fail-loud**（不静默新建）；**`-p` 面的裸 `-r` ⇒ fail-loud**
>     （无交互，不静默挑一个）；`-p` 面**唯一**的交互选择器只在 TUI（编号 + stdin）。
>   - 目录优先级：`--session <dir>/<id>.jsonl` **自带目录** > `--session-dir` > 缺省
>     `<SOXBOT_HOME>/sessions`；TUI 内置斜杠会话族与 runner **同源同一目录**（不静默不一致）。
>   - `--fork` 为**全量**前缀复制（= TUI `/clone` 语义，非 `/fork` 的分点复制）。
>   - `--session-dir` / `--no-session` / `-n` 由 `RunOverrides` 下达（TUI 面**每轮重放**，
>     与 `--api-key` 同生命周期）。
>   - ✅ **存量缺陷已修**（CLI-4 暴露、[#128](https://github.com/soxbot/soxbot-core/issues/128) 修复）：
>     journal 曾把**交付契约全文**当 assistant 消息落盘，`load_messages` 再喂回模型 ⇒ 模型模仿契约格式
>     （`-p` 面出现两个契约块）、**会话记忆失真**。现口径：有正文 ⇒ 只记**模型原文**；
>     无正文 ⇒ `system` + `[运行结论]` 前缀（失败原因不丢、不冒充模型所言）；stdout 契约不变。
>     真机复核见 #128 评论（三段 assistant 文本互不相同，无伪记忆）。
> - **已入库**：**CLI-5 系统提示面 3 项**（`--system-prompt <文本|路径>` /
>   `--append-system-prompt <文本|路径>` / `-nc, --no-context-files`）。
>   - **`text|path` 口径**（**业主 2026-10-05 裁定**：要 `text|path` 形式）三条，**fail-loud 优先**：
>     ① `@<路径>`（沿用 #132 的显式路径约定）⇒ **必读**，缺失/不可读/非 UTF-8 ⇒ 报错；
>     ② 值指向**存在的文件** ⇒ 读其内容；③ 否则 ⇒ **字面文本**。
>     **`@` 单列一条的理由**：裸值 `./x.md` 不存在时会**静默降级成字面文本**
>     （把路径当提示词发给模型，而用户毫不知情）——`@` 让「我要读文件」**可表达且不静默**。
>     **IO 在 CLI 侧**（解析器只存原样值，不读文件）。
>   - 语义：`--system-prompt` **覆盖** base 段；`--append-system-prompt` **追加在覆盖之后**；
>     `-nc` **不发现** `AGENTS.md` / `CLAUDE.md`（context 段**仍在**，但**写明「已禁用」**，不静默消失）。
>   - **`/view-prompt` 展示即实发**：TUI 面把**同一份**覆盖经 `TuiInfo.prompt_ov` 交给视图
>     （`system_prompt_view_with`）——视图与实发同一份输入，视图不骗人。
>   - 本批**之前**本仓**根本没有** `-nc`，而全局 `AGENTS.md` 把它当**唯一逃生通道**写 —— 本批首次真正对齐。
>     pi 侧无 `@` 显式形（**本仓新增**，如实登记）。
> - **已入库**：**CLI-6 工具选择面 4 项**（`-t/--tools` / `-xt/--exclude-tools` /
>   `-nt/--no-tools` / `-nbt/--no-builtin-tools`）——语义见 §6.2；判定收在单一函数
>   （`RolePolicy::allows`），TUI 面**每轮**与角色策略合流（否则角色策略重载会把 CLI 选择冲掉）。
>   - ⚠️ **登记差异**：`-nbt/--no-builtin-tools` 原**不在** §6 参数表（#124 §3 的 CLI-6 行才有）——
>     本批把它**显式登进 §6**（机械对账打破字面：参数全集 **39 → 40**、M1a **32 → 33**），
>     属**有意识的表面扩张**，非漂移。
> - **已入库**：**CLI-7 部分**（`--theme <名称>` / `--no-themes` / `--verbose` / `--offline`）——
>   语义见 §6.3；`--offline` 在 **TUI 每轮重放**（TUI 每轮重读 `config.json`，不重放会被冲掉）。
>   - **②(a) 已入库**：`--use-theme <名称>` = `--theme` 的**别名**（同一槽；不一致 ⇒ 报错）。
>   - **①(a) 已入库**：`--tui-mode <regular|fullscreen>`（**缺省 `fullscreen`**（ADR-024 D-60）；
>     `regular` = #112-P6a 的 inline 主屏，进终端原生 scrollback）。值白名单**两面同源**校验，其它值 fail-loud。
>     **DOC-1（[#143](https://github.com/soxbot/soxbot-core/issues/143)）+ DOC-2（[#144](https://github.com/soxbot/soxbot-core/issues/144)）
>     已把 `fullscreen` 做成可用形态**：自绘文档 + **滚动交互**（PageUp/Down / `ctrl+home|end` / 滚轮 +
>     滚动条）+ 退出 dump transcript（⇒ 退屏后原生搜索/复制可用）；**缺省已于 2026-10-21 翻为 `fullscreen`**
>     （**ADR-024 D-60**；`regular` 降为显式 opt-in）。语义与差异（D-24～D-37）见 §6.3 与 [ADR-024](../decisions/adr-024-tui-render-model-document-viewport.md)。
> - **已入库（#124 CLI-8 附录）**：`--`（结束选项解析）。**作用域 = `-p` 面**（本仓**只有该面**
>   有位置参数）：① `soxbot -p -- <目标>`（`--` 可省，目标槽本就吃字面）；② **`soxbot -p <目标> -- <文本…>`
>   —— `--` 之后 token **一律字面**（不再当旗 ⇒ 可传以 `-` 开头的提示词；也**不**再按 `@` 解释成附件，
>   因为 `--` 之后无转义必要）；③ TUI 面**无位置参数** ⇒ `soxbot --` **显式 fail-loud**（不静默吞掉）。
> - **`--runtime` / `--runtime-url` 后置（业主裁定 (b)，2026-10-05）→ 已解禁（#193/#194，2026-11-23）**：二者语义是「**这次 Run 走哪条通道**」
>   （本进程 / 常驻 daemon）。当时的后置理由是 daemon 尚无 Run 通道且**不留「一半可用」的假旗面**——
>   该前提已随 #193（T12 执行核）+ #194（CLI-8 旗面）消除，裁定自然失效；语义见 §6.1.1。

### 6.1 daemon Run 通道（#193 T12，2026-11-23 落地；CLI 旗面见 §6.1.1）

> **server 侧执行核已通**（R2-1 收官）：`SessionList/Create/Get/Resume` 四请求承接
> （ADR-046 `SessionMetaPage`=150）+ `RunStart` 执行核（`run_driver.rs`：串行闸防重投、
> fail-loud 三臂在 spawn 前拦截、`spawn_blocking` 承载 `run_once_in_session`）+
> 审批闭环（`ApprovalAnswer` → 阻塞桥 → `recv_timeout` 超时 fail-closed Deny；
> 断线 `deny_all` 清扫）+ 事件回流（EventBus 历史缓冲 + serve 循环 `select!` 转发 +
> `EventsResume` 回放，缺口 fail-closed 不回半段历史，ADR-047 `EventsResumed`=151）。
> 无 driver 装配时 RunStart/ApprovalAnswer 保持结构化 UNSUPPORTED（诚实降级钉板）。
> **CLI `--runtime`/`--runtime-url` 旗面已随 CLI-8 入库（#194）**——三态语义与守卫纪律见 §6.1.1；
> `soxbot runtime start` 已接 serve 循环常驻（CLI-8 T1，ADR-048）。

### 6.1.1 CLI-8 `--runtime` / `--runtime-url` 旗面语义（#194，2026-11-23 落地）

> **三态判定收在一个函数**（`attach::decide`，与 CLI-6 的 `RolePolicy::allows` 同构——单一判定点）。三态语义与落地行为：
>
> - **`auto`（缺省）**：socket 在 ⇒ attach；不在 ⇒ **本地路径不动**（**永不自动 spawn**——防意外挂后台进程，AC-1）；与 CLI-8 之前逐字节一致（零行为变化）。
> - **`spawn`**：显式起 daemon 子进程再 attach——`current_exe` 守卫（找不到自身二进制 fail-loud，不猜路径）→ 轮询真连判定 socket 就绪（stale 文件冒充会继续轮询）→ attach → run → **`SpawnedDaemon` Drop 守卫 kill+wait 非 detach**（任何退出路径均回收，无孤儿）。
> - **`attach`**：只连不 spawn——socket 不在 ⇒ fail-loud（诚实降级，AC-7）。
> - **`--runtime-url <path|host:port>`**：显式对端——本地 socket 或远程地址，优先于 `--runtime` 模式判定。

> **stdio 纪律**（与 eprintln 污染教训同源）：spawn 的 daemon 子进程 **stdout piped 吞**（防污染父终端）、**stderr 继承**（fail-loud 可见）。
> **scope 纪律**：M7 `/attach`（跨设备 TUI 监看）不在 CLI-8 范围——旗面三态已备，TUI 面另立。**后续（2026-11-24）**：M7 TUI 面已随 #195 落地（见 §6.1.2）。

### 6.1.2 M7 `/attach` TUI 监看语义（#195，2026-11-24 落地）

> **监看态**（TUI 内）：`/attach` 连接 daemon（缺省 socket，`--runtime-url` 同源路径约定）→ `connect_only` 握手 + SessionList 路由验证（fail-loud，AC-1）→ 进入监看态；已连接 ⇒ 幂等拒绝（AC-7）。`/detach` 收口回本地视图（本地会话零触碰，AC-3）；无监看会话 ⇒ 诚实报错。
>
> **事件投影**（AC-2）：daemon 事件流经 `project_watch_line` 投影为 `[attach]` 前缀行入转录——delta（片段追加/行收口）、tool 起止（✓ 耗时 / ✘ 错误不吞）、审批（明示问询）、状态（wire 值原样）；未知变体与 `None` 应答体诚实跳过说明，不静默。
>
> **审批回流**（AC-4）：`ApprovalRequested` 下行 → TUI `y`/`a`/`n` 应答（本地会话审批优先；监看审批经 `AttachWatch::answer` 上行 `ApprovalAnswer`）→ 执行核消费 verdict。EOF/断线 ⇒ 挂起审批清空 + `TuiAttachLost` 提示 + 自动回本地视图，不悬挂（AC-5）；重连 `/attach` 可用。
>
> **纪律**：监看流与本地会话流以 `[attach]` 前缀视觉区分；无第二泵线程（复用 client 内置读线程，主循环 16ms 轮询非阻塞排空）。

### 6.2 CLI-6 工具面语义（[#124](https://github.com/soxbot/soxbot-core/issues/124) CLI-6）

> 口径对齐 pi（`pi --tools read,grep …`）：`-t` **替换**缺省选择、`-xt` **最后生效**、
> `-nt` 全禁、`-nbt` 保留扩展/自定义工具。
> - **本仓落地**：判定收在**一个**函数（`RolePolicy::allows`），判定顺序
>   ① `-xt` 名字黑名单（**最后生效**）→ ② `-nt` 全禁 → ③ `-nbt` 禁内置（MCP 豁免）→
>   ④ `-t` 名字白名单 → ⑤ **角色策略**（组语义：`deny` 优先、空 `allow` = 全放行）。
>   于是 **prompt 工具段 / `request.tools` / 执行层纵深拒绝** 三处**共用一个判定点** ——
>   不会出现「prompt 看得见、请求调不动」或「请求能调、执行层不认」。
> - **CLI 选择与角色策略 = 交集**（两者都放行才放行）；两者皆缺省 ⇒ 不过滤（**零行为变化**）。
> - **`-t` / `-xt` 用工具名**（native 名或 `mcp_` 前缀）；**未知名字 fail-loud** ——
>   静默忽略等于「用户以为限制住了工具，其实一点没限制」。**空名单亦拒**（不静默全禁）。
> - **`-nbt` 的「内置」= native 12 项**，**MCP 动态工具豁免**（= pi 的「扩展与自定义工具」；
>   本仓无扩展机制，MCP 即外部工具）。**登记差异**：与 pi 的 `-nbt` 覆盖面**不同源**（pi 含扩展），
>   扩展机制立项见 [Issue #123](https://github.com/soxbot/soxbot-core/issues/123)。
> - **重复旗 ⇒ 并集**（`-t a -t b` ≡ `-t a,b`）。
> - **工具暴露档位缺省（S1 / `plan-skills-official-and-tool-surface` D4+D9）**：
>   `tools.exposure` 未显式覆盖时，**MCP 工具**（wire 名 `mcp_<server>_<tool>`）缺省
>   `deferred`（只进 `tool_search` 索引，命中后按需注入 —— 单个 MCP server 可达数百个
>   工具、描述+schema 合计数百 KB，全量注入会把工具段撑到 10 万 token 量级），
>   **内建工具**缺省 `full`。显式覆盖优先（两个方向均可）。`tool_search` 单次最多
>   promote 12 条（`exposure::MAX_SEARCH_HITS`），超出部分提示缩小关键词。
>   判定单点：`ExposureConfig::default_for`。

### 6.3 CLI-7 界面与运行态旗语义（[#124](https://github.com/soxbot/soxbot-core/issues/124) CLI-7）

> - `--theme <名称>`：**覆盖** `config.theme`；名称词汇表 = `dark` / `light` / `system` /
>   `themes/<名>.json` 的 `<名>`（与 `config.theme`、TUI `/theme` **同一真源**）。
>   **登记差异**：pi 的 `--theme` 收**路径**（加载主题文件/目录），`--use-theme <name[/name]>`
>   才是按名选择；本仓 `--theme` 收**名字**，`--use-theme` = **别名**（业主 #124 CLI-7 裁定 ②(a)）
>   —— 二者写**同一槽**，**同给且不一致 ⇒ fail-loud**（不静默择一）。
> - `--no-themes`：启动期**忽略** `config.theme` 且**不读** `themes/` 目录 —— 只认内置
>   `dark` / `light` / `system`，自定义名 **fail-loud**（不静默落 dark 让人以为加载了）。
>   按 pi 同口径：**禁的是「自动/配置来的」主题，显式 `--theme` 仍生效**；TUI 内 `/theme` 仍可用。
> - `--verbose`：启动期把**解析后的关键状态**（面/根/渠道/模型/思考档位/审批/net/离线/会话目录/主题）
>   打到 **stderr**（人读；**不改行为**）。**登记差异**：pi 是「覆盖 `quietStartup`」；
>   本仓**没有** startup 静默机制 ⇒ 该旗**只增不减**。
> - `--offline`：本进程**强制** `net.enabled=false`（= 关掉 net 组工具；capabilities 段会**写明已禁用**，
>   不静默假装联网可用）。**登记差异**：pi 的 `--offline` 还含「模型目录自动刷新」——本仓**没有**
>   任何自动网络活动（无目录刷新/无自更新检查）⇒ 本仓 `--offline` 的覆盖面 = **net 组**。
> - `--theme` / `--no-themes` 在 **`-p` 面**（无界面）**如实提示不生效**（stderr），不静默假生效。
> - `--tui-mode <regular|fullscreen>`：渲染模式。**缺省 `fullscreen`**（ADR-024 **D-60**，2026-10-21 业主裁定翻转：`ctrl+shift+f` 屏内搜索已落地 + 滚轮 1.0–2.5 ms ⇒ 当年两条否决理由均消解；与 pi/codex 缺省对齐）——
>   备用屏 + 自绘文档，页面滚动/滚动条/选中复制（OSC 52）齐备，退出 dump transcript 回主屏。
>   `regular` = **显式 opt-in**（inline 主屏）：输出块经 `commit` 流入**终端原生 scrollback**，滚轮回看 / 终端搜索 / 复制历史可用。
>   面同源白名单校验，其它值 **fail-loud**（不静默择一让人以为另一个生效了）；`config.tuiMode` 的**未知值落缺省值**（D-60 裁定 A）。
>   **2026-10-20 P0**：regular 档的 `draw`+`commit` 两支曾于 `#166-block` 被删（当时缺省已翻 fullscreen）⇒
>   首帧后活动区永不重绘、输出永不落 scrollback（业主实测「启动后输入任何东西都没反应」）；已恢复（写出口统一
>   交渲染线程，不破 #166-render-thread 不变量）。**两条轨道现均可用于**；缺省取值**已裁定：2026-10-21 翻转为 `fullscreen`（触发点=屏内搜索落地+滚动跟手，均已满足；ADR-024 D-60）**（参见总账 §5.1）。
> - **`fullscreen` 现状（[#143](https://github.com/soxbot/soxbot-core/issues/143) DOC-1 起；[ADR-024](../decisions/adr-024-tui-render-model-document-viewport.md)）**：
>   进屏 = `?1049h` + **禁自动换行 `?7l`** + 清屏；每帧**整屏差分重绘**（同步输出 `?2026h/l` 包裹，
>   宽度由文档层保证）；**退出时把 transcript 逐行 dump 回主屏**（`preserveScreen:false` 语义）
>   ⇒ **退出后终端原生搜索 / 复制 / 回看照常可用**（这正是 #112-P6a 当初担心的点，已被转写解掉）。
>   **`ctrl+o` / `ctrl+t` 在 fullscreen 下是文档级的** ⇒ 已归档的历史块也会随之重排
>   （ADR-023 **D-14** 在 fullscreen 下消解；regular 下仍成立）。
> - **滚动交互（[#144](https://github.com/soxbot/soxbot-core/issues/144) DOC-2；键位照 pi）**：
>   `pageUp`/`pageDown` 整页（步长 = 视口高 − 4，pi `PAGE_SCROLL_OVERLAP`）、`ctrl+home`/`ctrl+end`
>   到顶/底、**滚轮**（鼠标上报；行数用 pi `WheelScrollAccelerator`，**Alt ×5**）。滚动条 `auto`：
>   **内容溢出 &&（近 1 s 滚动过 \|\| **指针 hover 在滚动条列** \|\| 拖拽中）**才画
>   （轨道 `│`、滑块 `┃`/活动 `█`；活动态只由 hover/拖拽决定 = pi `isScrollbarActive`），右列**覆盖**（不改折行宽度）。
>   **2026-10-20 P1**（业主实测「滚动条非常慢、根本无法使用」）三处修正：①`Wheel`/`PageUp` 分支取总行数改用
>   **缓存版**（原 `doc.render_lines()` = 无缓存全量重渲染，1763 块/16075 行实测 **164 ms/次**，且把事件间隔拉到
>   >100 ms ⇒ pi 的自适应加速永远起不来）⇒ 每事件延迟 **164 ms → 0.5–2.5 ms**；②`auto` 档补 **hover/拖拽可见性**
>   （此前 `MouseEventKind::Moved` 被丢成 `Key::Other` ⇒ 开着 `?1003h` any-motion 却永远没有 hover ⇒ 指针还没到最右列
>   就淡出 ⇒ 拖不到）；③加速判据改**终端感知**（kitty/Ghostty/VS Code/Alacritty/WezTerm/Hyper 在鼠标上报下每档只发一个
>   事件 ⇒ 视为不加速、走自适应加速；其余终端保持 pi 原判据）= **有意偏离 pi**，登记 ADR-024 **D-54**。
> - **重排（[#145](https://github.com/soxbot/soxbot-core/issues/145) DOC-3；口径照 pi `ScrollView.updateLayout`）**：
>   宽度/resize/主题/折叠变化后 —— **跟随尾部 ⇒ 钉到底**；**手动上滚（已脱离跟随）⇒ 只夹紧**
>   （不做位移补偿、不猜用户在看第几行）：这是 pi 的实测语义。`/theme <名称>` 热切后**已上屏的历史块**
>   在下一帧即按新主题重渲染（文档存源文本 ⇒ 渲染是 `(源文本 × 宽度 × 主题)` 的纯函数）。
>   ⚠️ 登记差异：每帧**全量重渲染**（pi 为可视区虚拟化）= ADR-024 **D-38**，属 DOC-5 性能红线；`followEnd` 配置面 = **D-39**。
> - **鼠标（[#146](https://github.com/soxbot/soxbot-core/issues/146) DOC-4）**：左键拖动**选择文本**（反显；
>   锚在文档坐标 ⇒ 滚动/重排后跟着内容走），**释放即复制**（pi `copyOnSelect` 缺省开）——复制走
>   **OSC 52**（`ESC]52;c;{base64}BEL`，编码超 100000 字符**拒绝**并提示；本仓**不**回退 `pbcopy`/`xclip` = D-43）；
>   **拖动滚动条**滑块/点轨道可跳转（换算照 pi `scrollScrollbarToPointer`）。
>   差异：双击选词/三击选行 = **D-41**、拖到边缘自动滚动 = **D-42**、复制提示非浮层 = **D-47**；
>   **hover 态 = D-46 已于 2026-10-20 P1 收口**（滚动条 `auto` 档 hover/拖拽常驻可见）。
> - **配置面（[#148](https://github.com/soxbot/soxbot-core/issues/148) DOC-6；pi 同名键）**：`config.json` 的
>   `tuiMode`（缺省 `fullscreen`（ADR-024 D-60）；写 `regular` 回 inline 主屏）、`fullscreenScrollbar`（`auto` 缺省 / `always` / `hidden`）、
>   `fullscreenWheelScrollLines`（`auto` 缺省或数值 1..=100）、`fullscreenCopyOnSelect`（缺省 `true`）；
>   归并优先级 = **CLI 旗 > `config.json` > pi 缺省**；未知 `tuiMode` 值一律按 `fullscreen`（**照 pi，不 fail-loud**）。
> - **回放（[#147](https://github.com/soxbot/soxbot-core/issues/147) DOC-5）**：`--resume <id>` / `--continue` 或
>   斜杠 `/resume <id>` 进全屏时，**从 journal 重建历史**（按 `seq` 归并消息与工具事件；用户条与实时同款渲染），
>   回放后**钉底**看最近；journal 读不到则**如实提示**。regular 不受影响（历史在 scrollback）。
>   ⚠️ 已知：**图像回放为一行占位**（D-48）、**思考块不持久化 ⇒ 回放无思考块**（D-49）、回放为全量重建（D-51）；
>   **性能实测**：500 块 2.49 ms / 万块 53.6 ms（每帧全量重渲染 = **D-38**，DOC-6 先做缓存再翻缺省）。
> - ⚠️ **仍存差异与缺口（2026-10-20 核对）**：**逐项总账与优先级 backlog 见
>   [`tui-alignment-pi-codex.md`](tui-alignment-pi-codex.md)（P2 产出；含 pi 真源逐参数对账与 codex 可核实项）**。高优：
>   **键位可重绑定**（pi `keybindings.json` + 命名 action）~~本仓无配置面~~ ⇒ **已落地（#177 T2，2026-11-09）**：
>   `$SOXBOT_HOME/keybindings.json` 覆盖先行 + 默认表兜底、30 项 action、fail-closed（机制文档
>   [`docs/schema/config/keybindings-json.md`](../../schema/config/keybindings-json.md)）；**残余**：`/hotkeys` 仍为静态文案，未按覆盖表如实显示（总账 backlog #1）。
  ~~屏内搜索~~（**2026-10-20 已落地**，pi `ctrl+shift+f`；ADR-024 **D-31** 收口，细节残余 ~~D-56~~ **2026-10-22 M2 清零**：查询字段完整 Input 化）、~~`ctrl+c` 两步语义（清空→退出）/`ctrl+d`~~（**2026-10-22 M1 已落地**）。
>   **已收口（2026-10-20 渲染对齐片）**：~~`shift+enter` 插换行~~（backlog#1）、**markdown 结构口径**（H1 粗+下划线无前缀 / H2 无前缀 / H3+ 保留 `### ` / 引用斜体 / `hr` 封顶 80）、
>   **块间距**（`heading`/`code`/`blockquote`/`hr` 后补空行、源自带空行不叠双空行；pi `Markdown.renderToken` 口径）、
>   **配色方案**（`crates/cli/src/pi_theme.rs` vendor pi `dark.json`/`light.json`：56 token + 8 vars **逐位一致**，机械断言 `scripts/check-pi-theme-drift.sh`，缺/多/值不一致 ⇒ rc=1 fail-closed；变异验证已做）。
>   **块 idiom**（**2026-10-20 收口**：user = pi `Markdown(padX=1,padY=1,{fg:userMessageText,bg:userMessageBg})` 背景盒（**无 `❯`**）；thinking = pi `Markdown({color:thinkingText,italic:true})`（**无 bg/无 badge**）；流式（未提交）块同步去 badge；tool 块自 #136 TUI-4 即 pi `Box(1,1,bg)` + `bold(toolTitle)`；`NO_COLOR` 降级档回落 badge）——ADR-024 **D-58**；
>   普通**段落**的段后空行仍由源文本承担（逐行渲染无法区分段落续行，**D-58 附注**）；思考**时长**只在 `ctrl+t` 折叠标签显示（**D-58 保留差异**）。
>   中低优：语义跳跃（**D-32**，pi `ctrl+↑/↓`）、双击/三击选词（**D-41**）、拖缘自动滚动（**D-42**）、
>   内联图片呈现（pi `terminal.showImages`）、
>   中文按词切分（**D-57**）。已收口：**编辑能力**（按词移动/删除、`ctrl+u`/`ctrl+k`、yank/undo，2026-10-20 item 3）。
>   已收口：滚动条拖拽/点轨道（**D-34**，DOC-4 已实现）、hover（**D-46**，P1）。
>   转写**封顶屏高 × 200**，超出只 dump 尾部并提示 journal 路径（**D-25**）。
> - `--tui-mode` 在 **`-p` 面**（无界面）与 `--theme` 同一条 stderr **如实提示不生效**。

## 7. TUI 斜杠命令（收敛后：pi 级 + 5 项强制）

| 分组 | 命令 | 来源 | 期次 |
| ------ | ------ | ------ | ------ |
| **会话** | `/new` `/resume` `/compact` `/copy` `/quit` | pi 继承 | M1a |
| **会话** | `/fork` `/clone` `/name` `/session` `/tree` `/export` `/import` | pi 继承 | M1c |
| **模型与设置** | `/login`（裸命令 = **交互向导**：provider 凭据条目列表（ENV/已存/OAuth/缺失实查）→ **按认证方式分派**：API key 类走掩码输入（不回显明文）→ 写凭据存储（条目名 = `apiKeyRef` 变量名，C-1 口径回显）；OAuth 类（`auth: {kind:"oauth"}`）**走真实授权流程**（后台线程跑 catalog 里的 OAuth 参数，结果经通道回主循环，写入的同一动作打开 `useKeychain`）；`<account> <key>` 两参用法保留） `/logout` | pi 继承 + ★向导化 + **S7 OAuth 接线** | M1c |
| **模型与设置** | `/model` `/thinking` `/settings` | pi 继承 | M1a |
| **角色** | `/role <name>`（**仅切换**；管理=编辑文件） | ★新增 | M1c |
| **任务** | `/runs`（**一行**：当前 N 个 / 排队 M 个）、`/cancel` | ★新增（ADR-014） | M1c |
| **诊断** | `/status`（Runtime/会话概览）、`/logs`、`/reload`、`/update skills`（= `soxbot update skills` 同路径：拉官方技能到 `skills/official/` 后重载；ADR-065） | ★新增 2 项 + pi 继承 | M1a |
| **诊断** | `/view-prompt` | ★新增（Epic #3 §2.3 的 M1a 子集） | M1a |
| **诊断** | `/hotkeys` `/changelog` | pi 继承 | M1c |
| **跨设备** | `/attach`（连接 daemon 进入监看态，事件流投影 + 审批 y/a/n 回流）、`/detach`（收口回本地） | ★新增（#195，2026-11-24 入库；语义见 §6.1.2） | M7 |

> **会话作用域（[#149](https://github.com/soxbot/soxbot-core/issues/149) P1，2026-10-08 入库）**：上表
> `/resume`（无参）、裸 `-r` 选择器、`-c/--continue` **缺省只看本工作区**（作用域键 = `canonicalize(cwd)`，
> 建会话时写进 `sessions.cwd`，schema v1→v2）；`/resume --all` = **机器全部**并标注各会话工作区
> （v1 时期旧会话标「位置未知」）；本工作区为空时**如实报数并指路**，不静默隐藏数据。
> 口径来源：pi `SessionList` 实测（缺省 `current folder`，空态 `Press Tab to view all.`）。
> **选择器已入库（P2，2026-10-08）**：`/resume`（无参 / `--all`）与**无参** `/model` 打开**键盘选择器**——
> `↑`/`↓` 选（`PgUp`/`PgDn`/`Home`/`End` 也支持）、`Enter` 确认、`Esc` 取消；会话列表另有 `Tab` 切
> 「本工作区 ↔ 全部工作区」。窗口 10 行（选中项居中）、选中行反显；画在输入框上方，**regular 与全屏同一路径**。
> 模型列表一行 `provider/model` + `ctx/out`，当前档标「（当前）」且光标初始对准它；跨 provider 选择会**同时**落
> `defaultProvider` + `defaultModel`（先校验后写，不半切换）。
> **`auto` 保留行（`backlog-model-auto-toggle`）**：`decision` 段齐备时列表**首行**是 `auto`（意图路由开），
> 选中 ⇒ 只写 `decision.enabled=true`（`defaultModel` 不动）；选中任一具体模型 ⇒ 路由关 + 落 `defaultModel`。
> 路由开着时「（当前）」**只标 `auto` 行**（一屏一个「当前」；`defaultModel` 此时只是关路由时的回落基准）。
> `/model auto` 文本命令、`/model ` 补全首位、`ctrl+p` 循环首位与此同语义同落盘路径。
> **`/` 命令补全已入库（P3，同日）**：输入 `/` ⇒ 候选菜单（前缀过滤、**≤5 条** = pi `autocompleteMaxVisible`，
> 首条默认高亮）、`Tab` **接受**（写进输入行、**不提交**）、`↑`/`↓` 移高亮（菜单开着时优先于输入历史）、
> `Esc` 关菜单（**不清输入行**）、`Enter` 照常提交。regular 与全屏同一路径（ADR-025 §2c）。

> **已移除**（归 GUI）：`/plan`（任务图）、`/approvals`（审批列表）、`/artifact`、`/budget`、`/context`、`/studio`、`/mcp`（配置驱动即可）。

## 8. 目录与配置布局

```text
~/.soxbot/                      # 用户级（全局）
├─ config.json                  # 应用配置：默认模型、TUI 偏好、审批策略、上下文预算、路由、并发
├─ models.json                  # provider 与模型目录（云 / 本地 / 局域网）★沿用 pi schema
├─ roles/                       # 角色预设（数据：role.toml + prompt.md + skills 列表）
├─ skills/                      # 技能（说明 + 提示 + 可选脚本）；三层子目录见下
├─ skills/official/             # 官方层：`soxbot update skills` 拉到（S2；D1=1B）；更新判据 = official/.official.json 的 commit sha；启动时后台只查不写（S7：有更新/离线各回一行，不改文件、不阻塞）
├─ skills/community/            # 社区层（目录保留，手工放入）
├─ skills/user/                 # 用户层（可改）；平铺 `<id>/SKILL.md` 旧布局仍扫为用户层（D6=A）
├─ mcp.json                     # MCP server 配置
├─ docs/                        # 用户配置手册（S9 / D10=A）：6 篇随二进制 `include_str!`，首启/`--init` 落盘、版本变化重写；版本一致时不写（用户改动不被覆盖）
├─ sessions/                    # 会话存储（SQLite + 会话文件）
├─ artifacts/                   # 内容寻址产物库（按哈希寻址，天然去重）
├─ logs/                        # 日志（结构化）
└─ runtime.sock|.pid|.lock      # Runtime 生命周期（单实例互斥）

<project>/.soxbot/              # 项目级（覆盖用户级）
├─ config.json
├─ roles/  skills/  mcp.json
└─ AGENTS.md                    # 上下文文件（与现有 AI 指令约定一致）
```

**凭据**：存储引导优先 OS Keychain；**解析顺序 ENV > keychain**（M1b 业主裁定 2026-09-24，C-1：M1a `$ENV_VAR` 语义不回退）；`models.json` 的 `apiKey` 只允许写 **`$ENV_VAR` 引用**或 keychain 键名（`keychain://<service>/<account>`，M1b 值域文法见 #101），**禁止明文**（红线 R13）。
**跨平台凭据存储（S2 / plan-onboard-provider-login D4）**：macOS = 系统 keychain；其余平台 = `~/.soxbot/auth.json`（**0600**，原子写）。单一真源 `keychain::default_store(root)`——生产装配不再各处硬编码 `MacKeychain`。
**`auth` 字段（S2 / D8）**：`models.json` 的 provider 可写 `"auth": {"kind":"oauth","account":"<凭据条目名>"}`（token 本体**不进** models.json，只在凭据存储；与 `apiKey` **互斥**，同时给 ⇒ 加载期拒绝；未知 `kind` 容忍前向兼容；oauth 缺 `account` ⇒ fail-loud）。
**OAuth 引擎（S4 / D7；2026-12-21 修订：D9 解冻，新增订阅型两家）**：`provider::oauth`——四条流：**回环 PKCE**（OpenRouter，无 client_id：`/auth?callback_url=&code_challenge=&code_challenge_method=S256` → `POST /api/v1/auth/keys` 换 API key）与**设备码**（Qwen Coder，RFC 8628：`device/code` → 轮询 `token`；2026-12-21 迁至 `auth.qwen.ai/api/oauth/*`，旧 `chat.qwen.ai/api/v1/oauth2/token` 被服务端 WAF 拦成 405）；**ChatGPT 订阅设备码**（`auth.openai.com/api/accounts/deviceauth/{usercode,token}` → 换 token，`id_token` 解 `chatgpt_account_id` 作后续 `chatgpt-account-id` 头）与 **Google Code Assist PKCE**（`accounts.google.com/o/oauth2/v2/auth` + `cloudcode-pa.googleapis.com`，取 `cloudaicompanionProject`）。**Google 的 client_id / client_secret 不进仓库**：运行时从环境变量 `SOXBOT_GOOGLE_OAUTH_CLIENT_ID` / `SOXBOT_GOOGLE_OAUTH_CLIENT_SECRET` 读取（`GoogleClient::from_env`），缺任一即 fail-closed 并指名缺哪两个变量——GitHub Push Protection 会把明文 `client_secret` 字面量判为泄漏并拒绝推送，故不内嵌；Google token 端点实测**强制**要 secret（缺它 ⇒ HTTP 400 `client_secret is missing.`），不能只给 client_id。配套新 API 适配器：`openai-responses`（`POST {base}/responses`）与 `gemini-code-assist`（`POST {base}/v1internal:streamGenerateContent?alt=sse`）。Claude 订阅仍只有 API key（`console.anthropic.com/v1/oauth/authorize` 仍 403，无公开 client_id）。参数来自 catalog 的 `oauth` 段（`kind` = `pkce` | `device`，`account` = 凭据条目名）；HTTP 与时钟是注入面（`HttpExchange` / `PollClock`）⇒ 离线单测覆盖 pending / slow_down / approved / timeout / denied。OAuth token 落凭据存储（`StoredOAuthToken` JSON：access + refresh + expires_at，订阅型另带 `account_id` / `project`），`select_with_store` 读它时只取 `access_token` 作 Bearer（订阅型另加 `SelectedModel.oauth_extra` 携带 `chatgpt-account-id` 头 / `cloudaicompanionProject` 字段）。向导：OAuth 类供应商不再问 key，走流；`models.json` 写 `auth: {kind:"oauth", account}`（不写 `apiKey`，S2 互斥）。
**provider catalog（S3 / D6）**：`crates/core/data/provider-catalog.json`（编进二进制，`provider::ProviderCatalog::builtin()`）是向导的**数据驱动真源**——哪家供应商、用哪种认证方式（`api_key` / `oauth_pkce` / `oauth_device` / `unknown`）、`baseUrl`、`envVar`、模型能力字段（`contextWindow` / `maxTokens` / `reasoning` / `supportsTools`）都在 JSON 里，**改 JSON 即改向导**（`onboard::presets_from_catalog`）。`auth: unknown` 与无模型者（当前 opencode / workbuddy / soxai）**不进向导**。线上镜像 `https://sox.bot/providers/catalog.json`（`www.sox.bot/public/providers/catalog.json`）；本机刷新 `bash scripts/update-provider-catalog.sh`（R1：无 CI，人工跑；只更新既有条目的能力数值，不增删品牌/模型）。远程抓取失败 ⇒ **回落内置副本**（`catalog::load_with`）。

**模型列表合并（S5 / D5）**：向导在认证完成后调用 `GET <baseUrl>/v1/models`（`catalog::fetch_live_models` → `sync::http_fetch_models`，按 `api` 分类鉴权头：`anthropic-messages` ⇒ `x-api-key` + `anthropic-version`，其余 ⇒ `Authorization: Bearer`；超时 8s）。**live 是增补不是必需**：失败（401/无网/无端点）⇒ 回落 catalog，向导照走。合并语义（`catalog::merge_models`，确定性）：**目录顺序为主**（命中者用目录能力字段、`capsSource=catalog`），live 新出现的按 live 顺序追加、能力给保守缺省（`contextWindow=128000` / `maxTokens=8192` / `supportsTools=true`）并标 `capsSource: assumed` 写进 `models.json`，界面上会有一行提示「这些能力是假设的，可在 models.json 修改」。离线/确定性开关 `SOXBOT_NO_LIVE_MODELS=1` ⇒ 直接回落目录（e2e 用例与无网环境用）。`--init`/`models.json` 既有文件零迁移（`capsSource` 是未知键，加载期容忍）。

**语言配置（#173 / [ADR-035](../decisions/adr-035-multilingual-locale-and-prompt-english.md)）**：`config.json` 的 `lang`（可 `config set lang <zh|en|ja>`）——
判定链 `config.lang` > `LC_ALL` > `LC_MESSAGES` > `LANG` > 平台探测（macOS `AppleLocale` / Windows 用户默认 locale）> `en`；
**列表外一律回落 `en`**（写入即 fail-closed，不留脏值）；`/settings` 的 `lang` 行同时给出**生效值与判定来源**。
prompt 面（基座/能力/角色/技能/压缩模板/工具描述）**统一英文**，「按用户输入语言回答」由基座末段 `## Language` 承担；
**本地用户文档指针（S10 / D5+D10）**：基座提示升 **v10**，层 1 新增 `## Local docs` 一段英文单句
（`User configuration docs live in ~/.soxbot/docs/ (or $SOXBOT_HOME/docs/ when SOXBOT_HOME is set)…`
——只给指针不内联正文；要求模型在用户问到配置时读对应文件而非猜键名）。指针句全英文，
`t173_builtin_prompt_layers_are_ascii_english` 的「层 1–4 零 CJK」约束仍成立；
`BASE_PROMPT_VERSION` 9→10 + 黄金前缀快照重钉。
TUI **界面文案**的 i18n 不在本条范围（第二刀，另立 Issue）。

**升级渠道与启动版本检查（0.12.2）**：`soxbot update --self` 只打印当前版本与升级命令
（零下载、零执行），升级命令是**重跑安装器** `curl -fsSL https://sox.bot/install.sh | sh`
（解析 `releases/latest` 并校验 SHA-256）。旧文案指向的 `brew upgrade soxbot` /
`cargo install soxbot-cli` 实测均不存在（crates.io 404、brew formula 404），已改正。
TUI 启动另起一条**独立的**后台版本检查（`runtime::version_check`：`GET
https://api.github.com/repos/soxbot/soxbot-core/releases/latest`，6 s 超时、64 KB 上限、
零下载零写盘）——比 `CARGO_PKG_VERSION` 新才在会话开头推一行（`RtInstVersionCheckHint`）；
`UpToDate` / `Offline` 均静默。**仅正式构建启用**（`has_build_hash()`；开发二进制与测试
二进制不查——否则 `run_tui` 的 93 个测试调用点每个都要等一次 6 s 超时，这是实现取舍
而非能力边界）。可达性边界：对已装机的 0.12.0 无效（它的二进制里没有这段代码）；
`Offline` 覆盖不止断网（含 GitHub 匿名限额 403，与技能 sha 检查共用 60 次/小时/IP）；
该通道**不经** `net.denyDomains` 域名策略（只作用于 `fetch`/`web` 工具）。

**流活性看门狗配置（#152 回写）**：`config.json` 的 `timeoutTotalSecs`（可 `config set timeoutTotalSecs <n>`）——
缺省 `300`（秒，单轮总预算 `T_total`；`T_first_byte` 120s / `T_idle` 60s 固定缺省（`TimeoutBudget::{FIRST_BYTE,IDLE}`），无独立键）；`n>0` 覆写 `T_total`；`0` **关闭看门狗**（回退无看门狗行为）。超时/banner/断流下自动重试至上限 `retryMaxAttempts`（缺省 10，`0` = 关闭；ADR-041 Amended）并逐次提示 `⟳ 第 N 次重试：原因`；错误细分（400 诊断/401·403·余额暂停/429-限流退避）详见 [core-usage.md §2.2.1](core-usage.md) 与 [ADR-041](../decisions/adr-041-orchestrator-transient-retry.md)。

## 9. 映射到 roadmap

| 里程碑 | 本契约覆盖的部分 |
| -------- | ------------------ |
| **M1**（core + TUI + Runtime） | **M1c = §5 全部子命令 + §6 全部参数 + §7 全部命令**；**M1a 的子集边界见 Issue #3 §2.3**。即 CLI/TUI 达到 pi agent 规模，**不额外增加 GUI 级功能**。core 内部保留 Run/Artifact/Role 概念与 [multi-agent.md](multi-agent.md) §4 的结构预留，但**表面不暴露** |

> **M1 内部分期（自 Issue #3 起）**：**M1a** 最小可用闭环（协议 + Runtime + 会话 + 模型 + 工具 + TUI，含 `-a/--approve`）→ **M1b** 可靠干活（Run 图 / Artifact 库 / 完整审批 / `web`·`fetch` / **技能热重载 `/reload`**——归属按方案 b 修正：早于本表原 M1c 归属，业主裁定见 [Epic #98](https://github.com/soxbot/soxbot-core/issues/98) §2；已随批 A #99 交付）→ **M1c** 可扩展自用（技能管理面其余（`/skills` 台账类） / MCP / 角色 / 其余 CLI 面）。每期的子集边界在对应 Epic 内声明。
| **M2**（GUI 外壳） | `soxbot gui`；会话侧栏、设置界面、审批中心雏形 |
| **M3**（Office Desk） | 产物库、文档预览与编辑（转换后查看）、任务图/进度面板 |
| **M4**（Drawer / 多 agent） | 资产编辑（图片）、编排配置与多 agent 可视化、Swarm |
| **M5**（Director / Sound） | 时间线、音轨、A/V 同步、导出 |
| **M6**（Windows） | Windows Shell |
| **M7**（attach） | 多端完整视图、局域网发现、云端会话同步 |

## 10. 并发模型（已由 [ADR-014](../decisions/adr-014-concurrency-model.md) 固化）

| 概念 | 期次 |
| ------ | -------- |
| **A 多会话并存** | M1a ✅ 必须支持（Runtime + 多 Shell 的架构必然） |
| **B 会话内多 Run** | M1a ⚠️ 排队不并行；**TUI 仅一行指示**，完整视图归 GUI |
| **C 单 Run 内多 agent** | M4 📐 设计在、实现后置（见 [multi-agent.md](multi-agent.md)） |

配置口：`concurrency.max_concurrent_runs`（默认 1）/ `per_session_max` / `queue_policy` → M1a；`per_run_max_agents` → M4 生效。
**"串行 ≠ 单线程"**：Runtime 必须异步非阻塞。

## 11. 决议记录

### 11.1 业主决议

| # | 事项 | 决议 |
| --- | ------ | ------ |
| 1 | 短别名 `sx` | ❌ 不提供 |
| 2 | 配置格式 | ✅ `config.json`（与 pi 一致）；`models.json` 沿用 pi schema |
| 3 | `--init --from-pi` | ❌ 已移除（开源前剥离 pi 耦合；历史决议仅内部存档） |
| 4 | Run 暴露方式 | ✅ 自然语言即 Run |
| 5 | 并发模型 | ✅ 固化为 ADR-014（A 支持 / B 排队 / C 设计在实现后置） |
| 6 | `/share` 类外发 | ✅ **M2+ 前不实现**（保留设计） |
| 7 | **scope** | ✅ **CLI/TUI 与 pi agent 同级（只做简单功能）；Studio 是 GUI** |
| 8 | 一次性执行 | ✅ 用 `-p "<goal>"`（对齐 pi），**不引入 `run` 子命令** |
| 9 | `soxbot gui` | ✅ 保留（仅启动器） |
| 10 | 角色管理 | ✅ **不做子命令**，直接编辑 `~/.soxbot/roles/` |
| 11 | 技能安装 | ✅ 合并为 `soxbot install <source>`（对齐 `pi install`） |
| 12 | 分期术语口径 | ✅ **分期术语唯一口径 = `M1a` / `M1b` / `M1c`；`M1` = 三者并集（仅汇总）；旧分期称谓一律不再用于分期**（**本条文案刻意不含该历史术语的字面**，以与 AC-5b 的全文计数 = 0 相容——v5 修正 R2-F2） |

### 11.2 待确认

**（无）**

### 11.3 代码块语法高亮（#161）

- **零依赖手写 tokenizer**（`crates/shell-tui/src/highlight.rs`）：关键字/字符串/注释/数字/函数名/类型名六类 token 着色。
- 语言覆盖：rust / python / js / ts / go / bash / json / yaml；未知语言 fallback 到 `code_prefix_sc`（`mdCodeBlock` 统一色）。
- 配色接 pi `syntax*` token（`syntaxComment` / `syntaxKeyword` / `syntaxString` / `syntaxNumber` / `syntaxFunction` / `syntaxType`）；16 色档降级近似；降级态（非 TTY）原样。
- 块注释跨行状态（`BlockCommentState`）在围栏内跨行跟踪（`/* */` / `""" """`）。
- 代码块 left=2（#160 裁决，与普通块 left=1 区分）。
