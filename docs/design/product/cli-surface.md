# 功能清单与外部契约（CLI / TUI）

> 状态：**草稿 v2**（2026-09-12）—— 6 项决议已落 §11.1；并发模型待确认（§10）
> 目的：**以终为始**——先把"用户能看到、能敲到的表面"定下来，再由它反推实现与 roadmap。
> 事实基准：本机实测 pi agent 的 CLI 面（**35 个参数 / 3 个子命令 / 23 个斜杠命令**）与 `models.json` 结构。

## 1. 命名与形态

| 项 | 决定 |
| ---- | ------ |
| 二进制名 | `soxbot`（**不提供短别名**，业主 2026-09-12 决议） |
| 无参数启动 | `soxbot` → 启动 TUI，并**自动拉起 Runtime**（若未运行） |
| 单次执行 | `soxbot run "<目标>"` → 以 **Run** 为单位执行，可 `-p` 输出后退出 |
| 配置位置 | 用户级 `~/.soxbot/`；项目级 `.soxbot/`（覆盖） |
| Shell 清单 | TUI（第一期）；macOS / Windows / Linux / Android（后续） |

**与 pi 的关键结构差异**：pi 是单进程；我们是 **Runtime（常驻）+ Shell（多个）**。因此 CLI 必须多出一层"运行时管理"，且**所有 Shell 共享同一份会话与产物**。

## 2. 功能清单（10 个域 · 标注里程碑）

| 域 | 功能项 | 期次 |
| ---- | -------- | ------ |
| **A 会话与上下文** | 新建 / 恢复 / 分支 / 克隆 / 会话树跳转 / 手动压缩 / 导出导入 / 命名 / 多会话列表 | **M1** |
| | 跨设备 attach（他端接入同一会话，不做状态合并） | M7 |
| **B 任务与编排（Run）** | Run 生命周期（目标 → 节点 → 进度 → 产物 → 交付） | **M1** |
| | 审批闸门（命令执行 / 外发 / 付费 / 删除） | **M1** |
| | Workflow（预定义步骤图） | M1（最小）/ M4 |
| | Loop（按条件反复到满足目标） | M1（最小） |
| | Swarm / Agent Team（单 Run 内多 agent 并行）——设计见 [multi-agent.md](multi-agent.md)，**设计在、实现后置** | M4 |
| **C 生成能力** | chat（对话 / 推理） | **M1** |
| | image（生图） | M4 |
| | video（生视频） | M5 |
| | audio（音乐 / 配音） | M5 |
| **D 技能与扩展** | Skill 发现 / 加载 / 热重载 / 安装 | **M1** |
| | MCP 连接（桌面 stdio + http/sse；移动端仅 http/sse） | **M1** |
| | wasm 沙箱扩展 | 后期 |
| **E 角色与指令** | Role preset（数据驱动）：上下文 + instruction + prompt + 工具白名单 | **M1** |
| | 指令分层装配（基础 → 宿主 → 角色 → 技能 → 项目 → 用户） | **M1** |
| | 上下文文件（`AGENTS.md` 等） | **M1** |
| **F 产物（Artifact）** | 内容寻址产物库：列表 / 打开 / 导出 / 删除 / GC | **M1**（最小） |
| | 产物版本树 / 对比 | M4 |
| | **资产编辑**（图片滤镜裁剪、时间线剪辑、音轨编排、文档编辑预览） | **M4/M5（Studio）** |
| **G 模型与来源** | `models.json` 目录（云 + 本地 + 局域网） | **M1** |
| | Provider 路由与降级、能力校验（本地模型可能无视觉/无工具调用） | **M1**（最小） |
| | 成本统计与上限 | 后期（第一期只做**上下文预算**） |
| **H 工具（平台能力）** | 桌面：bash / 文件读写改 / grep / find / ls / web / fetch（+ ssh / ping 等按需） | **M1** |
| | 移动：仅 web / fetch（能力清单数据化） | M7 |
| | 远端 runner（真实工具在远端执行） | 后期 |
| **I 界面** | TUI（第一期唯一 Shell） | **M1** |
| | Studio 视图：Office Desk → Drawer → Sound Master → Director | M3 → M4 → M5 → M5 |
| **J 治理与运维** | 审批策略 / 权限白名单 / 路径沙箱 | **M1** |
| | Runtime 生命周期（自动拉起 / 状态 / 日志 / 重启） | **M1** |
| | `doctor` 环境自检 / 诊断导出 | **M1** |
| | 配额 / 审计 / 多租户（服务端形态，复用 soxai） | 后期 |

## 3. 与 pi 的对照（继承 / 新增 / 不做）

| 类别 | 内容 |
| ------ | ------ |
| **继承（保持一致性，降低迁移成本）** | `-p/--print`、`--mode json\|rpc`、`--provider`/`--model`/`--thinking`/`--list-models`、`-c/--continue`、`-r/--resume`、`--session`/`--fork`/`--session-dir`/`--no-session`、`-n/--name`、`-t/--tools`/`-xt/--exclude-tools`/`-nt/--no-tools`、`--skill`/`--no-skills`、`--no-context-files`、`--system-prompt`/`--append-system-prompt`、`--tui-mode`、`-a/--approve`、`--`、`-h`、`-v`；斜杠命令 `/new` `/resume` `/fork` `/clone` `/tree` `/compact` `/copy` `/export` `/import` `/name` `/session` `/model` `/thinking` `/settings` `/reload` `/hotkeys` `/changelog` `/quit`；`models.json` 的 provider/model schema |
| **新增（我们的增量）** | `soxbot --init`（初始化向导）；`soxbot runtime …`（常驻运行时管理）；**`soxbot run` / `soxbot runs`**（Run 概念）；`soxbot artifact …`（产物库）；`soxbot role …`（角色数据）；`soxbot studio <name>`（打开 Studio）；`--role`、`--approval-policy`、`--runtime`；斜杠 `/runs` `/run` `/approve` `/reject` `/artifact` `/role` `/roles` `/context` `/budget` `/studio` `/status` `/doctor` `/logs` |
| **不做 / 保留** | `/share`（上传 gist）——**第一期不实现，但保留设计**（保留命令名与扩展点）——理由：隐私与合规，内容外发一律走用户手动导出；`--trust` 的"项目信任"改为**显式白名单 + 审批策略**（更贴合权限模型） |

## 4. `soxbot --init` 做什么

**目标**：一条命令把机器变成"可用状态"，且**幂等**（已存在不覆盖，除非 `--force`）。

| 步骤 | 内容 |
| ------ | ------ |
| 1 | 创建 `~/.soxbot/` 目录骨架（sessions / artifacts / roles / skills / logs） |
| 2 | 生成 `config.json`（默认模型、TUI 偏好、审批策略、上下文预算、并发参数） |
| 3 | 生成 `models.json` 模板：内置常见 provider 骨架（**含本地/局域网类型**：`ollama` / `llama.cpp` / `vLLM` 的 base_url 形式） |
| 4 | 凭据引导：写入 `$ENV_VAR` 引用或存入 **OS Keychain**（不落明文） |
| 5 | 环境自检（等价 `doctor` 的前置部分）：平台工具（bash/git/ffmpeg）、终端能力、磁盘、编码 |
| 6 | 打印"下一步"：`soxbot` 直接开始；`soxbot model add …` 加本地算力 |
| 参数 | `--force`（覆盖）、`--from-pi`（**从现有 pi 配置只读导入**，业主已批准）、`--no-keychain`、`--profile <name>` |

## 5. CLI 子命令

| 子命令 | 说明 | 期次 |
| -------- | ------ | ------ |
| `soxbot` / `soxbot "<prompt>"` | 启动 TUI（自动拉起 Runtime）；带 prompt 则作为首条输入 | M1 |
| `soxbot --init` | 初始化向导（见 §4） | M1 |
| `soxbot run "<goal>"` | 以 Run 为单位执行目标，完成后退出（支持 `-p` / `--mode json`） | M1 |
| `soxbot runs (list\|show\|pause\|continue\|cancel\|retry)` | Run 管理 | M1 |
| `soxbot session (list\|show\|export\|import\|rm\|prune)` | 会话管理 | M1 |
| `soxbot artifact (list\|show\|open\|export\|rm\|gc)` | 产物库管理 | M1 |
| `soxbot model (list\|add\|remove\|test\|default)` | provider / 模型管理（写 `models.json`） | M1 |
| `soxbot auth (login\|logout\|status)` | 凭据管理 | M1 |
| `soxbot role (list\|show\|new\|edit\|rm)` | 角色预设管理（数据文件） | M1 |
| `soxbot skill (list\|install\|remove\|new\|edit)` | 技能管理 | M1 |
| `soxbot mcp (list\|add\|remove\|test)` | MCP server 管理 | M1 |
| `soxbot config (get\|set\|edit\|path\|list)` | 配置读写 | M1 |
| `soxbot runtime (start\|stop\|status\|restart\|logs)` | 常驻运行时管理 | M1 |
| `soxbot doctor [--export]` | 环境自检 / 诊断包导出 | M1 |
| `soxbot studio <name>` | 打开指定 Studio（GUI；无 GUI 时提示） | M3+ |
| `soxbot gui` | 启动 GUI 客户端 | M2+ |
| `soxbot attach <runtime>` | 接入远端 Runtime（跨设备） | M7 |
| `soxbot version` | 版本（完整版 `x.y.z-{hash}`） | M1 |

## 6. CLI 全局参数

| 分组 | 参数 |
| ------ | ------ |
| **模型** | `--provider <name>`、`--model (pattern \| provider/id[:thinking])`、`--thinking <off…max>`、`--api-key <key>`、`--list-models [search]`、`--models <patterns>`（Ctrl+P 轮换集合） |
| **会话** | `-c, --continue`、`-r, --resume`、`--session (path \| id)`、`--fork (path \| id)`、`--new`、`-n, --name <name>`、`--session-dir <dir>`、`--no-session` |
| **角色与指令** | `--role <name>`（★新增）、`--system-prompt <text>`、`--append-system-prompt <text>`、`--no-context-files, -nc` |
| **能力与工具** | `-t, --tools <list>`、`-xt, --exclude-tools <list>`、`--no-tools, -nt`、`--skill <path>`、`--no-skills` |
| **MCP** | `--mcp (name \| path)`、`--no-mcp`（★新增） |
| **权限与审批** | `--approval-policy (ask \| auto \| deny-readonly)`（★新增）、`-a, --approve`、`--no-approve` |
| **运行时** | `--runtime (auto \| spawn \| attach)`（★新增）、`--runtime-url (path \| host:port)`（★新增） |
| **输出与集成** | `-p, --print`、`--mode (json \| rpc)`、`--export <in> [out]` |
| **TUI** | `--tui-mode (regular \| fullscreen)`、`--theme <name>`、`--verbose` |
| **元信息** | `--`（停止解析）、`-h, --help`、`-v, --version` |

> 参数优先级：**CLI > 项目 `.soxbot/` > 用户 `~/.soxbot/` > 内置默认**（沿用 pi 的优先级思路）。

## 7. TUI 斜杠命令

| 分组 | 命令 | 期次 |
| ------ | ------ | ------ |
| **会话** | `/new` `/resume` `/fork` `/clone` `/name <n>` `/session` `/tree` `/compact [prompt]` `/export [file]` `/import <file>` `/copy` `/quit` | M1 |
| **模型与来源** | `/login` `/logout` `/model` `/thinking` `/models` `/settings` | M1 |
| **任务（Run）** | `/runs [list]`、`/run (id \| status \| pause \| continue \| cancel \| retry)`、`/plan`（显示任务图）、`/approve`、`/reject`、`/approvals` | M1 |
| **产物** | `/artifact [list \| show \| open \| export]`、`/open (path \| id)` | M1 |
| **角色与技能** | `/role [name]`、`/roles`、`/skill [name \| list]`、`/skills`、`/mcp [list \| test]` | M1 |
| **上下文与预算** | `/context`（查看装配后的指令与来源）、`/budget`（上下文用量与上限） | M1 |
| **视图** | `/studio <name>`（在 GUI 打开对应 Studio；无 GUI 时给出提示） | M3+ |
| **运维与诊断** | `/status`（Runtime / 会话 / Run 概览）、`/doctor`、`/logs`、`/reload`（技能/指令/角色热重载）、`/hotkeys`、`/changelog` | M1 |
| **跨设备** | `/attach <runtime>`、`/detach` | M7 |

**设计约定**：`/resume` 保留给**会话**（与 pi 一致）；Run 的"继续"用 `/run continue`，避免与会话语义撞车。

## 8. 目录与配置布局

```text
~/.soxbot/                      # 用户级（全局）
├─ config.json                  # 应用配置：默认模型、TUI 偏好、审批策略、上下文预算、路由、并发
├─ models.json                  # provider 与模型目录（云 / 本地 / 局域网）★沿用 pi schema
├─ roles/                       # 角色预设（数据：role.toml + prompt.md + skills 列表）
├─ skills/                      # 技能（说明 + 提示 + 可选脚本）
├─ mcp.json                     # MCP server 配置
├─ sessions/                    # 会话存储（SQLite + 会话文件）
├─ artifacts/                   # 内容寻址产物库（按哈希寻址，天然去重）
├─ logs/                        # 日志（结构化）
└─ runtime.sock|.pid|.lock      # Runtime 生命周期（单实例互斥）

<project>/.soxbot/              # 项目级（覆盖用户级）
├─ config.json
├─ roles/  skills/  mcp.json
└─ AGENTS.md                    # 上下文文件（与现有 AI 指令约定一致）
```

**凭据**：**优先 OS Keychain**；`models.json` 里的 `apiKey` 只允许写 **`$ENV_VAR` 引用**或指向 keychain 的键名，**禁止明文**（红线 R13）。

## 9. 映射到 roadmap

| 里程碑 | 本契约覆盖的部分 |
| -------- | ------------------ |
| **M1**（core + TUI + Runtime） | §2 中所有标 **M1** 的域 + §5 的 M1 子命令 + §6 全部参数 + §7 的 M1 命令。**目标：CLI/TUI 达到 pi agent 规模，并多出 Run / Artifact / Role 三个增量** |
| **M2**（GUI 外壳） | `soxbot gui` + macOS Shell（OAuth/公证基线、Studio 承载框架） |
| **M3**（Office Desk） | `soxbot studio office-desk` + Artifact 的文档预览与编辑（转换后查看） |
| **M4**（Image Studio / swarm） | `/studio drawer` + 图片编辑 + Swarm + Provider 路由增强 |
| **M5**（Director / Sound） | 时间线、音轨、A/V 同步、导出（依赖 #2 的 L2 决议） |
| **M6**（Windows） | Windows Shell + WinUI 外壳 |
| **M7**（attach） | `/attach`、`soxbot attach`、局域网发现与鉴权、云端会话同步 |

## 10. 并发模型（已由 [ADR-014](../decisions/adr-014-concurrency-model.md) 固化）

> **名词澄清**：我上一轮问的"多 Run 并行"一个词套了**三种不同含义**，必须分开命名——这正是 [glossary.md](glossary.md)「高危撞词」纪律要防的情况。

| 概念 | 正式名称 | 含义 | 第一期 |
| ------ | ---------- | ------ | -------- |
| **A** | **多会话并存**（Multi-session concurrency） | 一个 Runtime 同时服务**多个 Session**（多个 TUI 窗口，或 TUI + GUI 客户端） | ✅ **支持** |
| **B** | **会话内多 Run 并发**（Concurrent Runs per Session） | **同一个 Session 内**多个 Run 同时执行 | ⚠️ **排队不并行**（默认队列，上限可配） |
| **C** | **单 Run 内多 agent 并行**（Swarm / fan-out） | 一个 Run 内派生子 agent 并行执行再汇总 | ❌ 放到 M4 |

### 为什么 A 必须支持（架构必然，不是可选项）

我们的拓扑是 **Runtime（单进程，常驻）+ 多个 Shell**：

- 开着两个终端窗口 = 两个 TUI 客户端 → 同一个 Runtime → **两个 Session**；
- M2 之后 GUI 与 TUI 同时打开，共享同一 Runtime 与同一份 `artifacts/`；
- M7 的手机 attach，本质也是"第二个客户端"。

若 M1 反而不支持多会话并存，**第二个窗口就会失败**——不可接受。结论：**A 从第一天就要支持。**

### 为什么 B 第一期要排队

Session 是**线性叙事**（用户看到一条对话流）。同一会话里两个 Run 同时产出，会出现"这条结果是哪个任务给的"的歧义；并发还会显著抬高编排、审批、产物的验证复杂度（不利于 M1 的"单测覆盖 + 机械验收"）。

因此：**会话内串行**——一个会话同一时刻只有一个 Run 在执行，其余入队；队列对用户可见（`/runs`），可取消、可调序。

### 并发参数（写进 `config.json`，第一期即留口）

| 键 | 默认 | 说明 |
| ---- | ------ | ------ |
| `concurrency.max_concurrent_runs` | `1` | **全局**同时执行的 Run 数上限（跨会话） |
| `concurrency.per_session_max` | `1` | 单会话内同时执行的 Run 数（第一期固定 1） |
| `concurrency.queue_policy` | `"fifo"` | 队列策略（保留 `"priority"` 口子） |

> **关键澄清**：第一期 `max_concurrent_runs = 1` 表示"**多个会话可并存，但同一时刻只有一个 Run 真在跑**"。若你希望"两个会话各自同时跑"，把它改成 `2` 即可——**这是配置项，不是架构限制**。
>
> 另：即便并发为 1，**Runtime 仍必须是异步非阻塞的**（多客户端流式、后台产物写入）。"串行"指的是 **agent 执行**，不是进程模型。

## 11. 决议记录与待确认

### 11.1 业主决议（2026-09-12）

| # | 事项 | 决议 |
| --- | ------ | ------ |
| 1 | 短别名 `sx` | ❌ **不提供**，只用 `soxbot` |
| 2 | 配置格式 | ✅ **`config.json`**（与 pi 一致，便于迁移与机器生成）；`models.json` 保持 JSON 并沿用 pi schema |
| 3 | 从 pi 导入（`--init --from-pi`） | ✅ **支持**（只读导入，不做双向同步） |
| 4 | Run 暴露方式 | ✅ **自然语言即 Run**（`/runs` 仅用于查看与管理） |
| 5 | 并发模型 | ✅ **已确认**（A 必须支持 / B 排队不并行 / C 设计在、实现后置 M4）→ 固化为 [ADR-014](../decisions/adr-014-concurrency-model.md) |
| 6 | `/share` 类外发 | ✅ **第一期不实现，但保留设计**（保留命令名与扩展点；理由：隐私与合规） |
| — | `--trust` 项目信任 | ✅ 改为**显式白名单 + 审批策略** |

### 11.2 待确认

**（无）**—— 业主已于 2026-09-12 对 §11.1 全部 6 项作出决议，并发模型已固化为 ADR-014。
