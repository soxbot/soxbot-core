# Backlog — 后台任务治理与 subagent 预算（`plan-bg-task-governance` 拆解）

> 产出自 `socratic-plan` 确认稿 + `to-backlog`（技能流程见 AGENTS.md §1）。
> 本文件是该计划的**本地任务唯一真相源**（R5）；提交记账仍走 `fastlane.md`，两者不合并。

- 计划文档：`docs/tasks/plan-bg-task-governance.md`
- 确认日期：2026-11-06
- 状态：**confirmed**（业主 2026-11-06 确认粒度，S1–S5 维持原样，无合并/拆分）

## 1. 范围摘要

- Goal：后台任务与 subagent 的运行**看得见、死得明、管得住**——输出实时可 tail、完成/失败主动浮现（带资源摘要）、资源超阈可配置击杀并记录死因；subagent 取消补齐为「每个 subagent 可寻址地协作式取消」（非进程级硬杀，见下方修订记）。
- Acceptance criteria：见 plan §Acceptance criteria（7 条，逐条映射到 S1–S5 的 acceptance 列）。
- Out of scope：完整调度器（优先级/配额/隔离/抢占）；跨平台资源采样精细调优；subagent token/费用预算；工作区未提交批（Esc/鼠标/auto compact）的任何改动。

## 2. 任务台账（纵切片）

| id | slice（可观察成果） | blocked_by | acceptance | touches | size | status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | **回显 tracer bullet**：起一个 bg 任务，运行中 `tail -f {task_id}.out` 已可见实时输出；任务结束尾部的内容不丢 | — | 单测：监控线程写临时文件，任务进行中读到部分输出、结束后读到全部内容（`bg_registry` 测试）；手工：跑一个有周期性输出的命令，tail 实时可见 | `crates/core/src/agent/bg_registry.rs`（`read_to_end` → 增量流式落盘） | M | done |
| S2 | **主动通知**：任务非零退出/信号死亡后，agent loop 空闲或 tick 时立即浮现带资源摘要（峰值 RSS/耗时/死因）的消息；同 tick 多个完成事件合并为一条；连续 ≥2 次异常死亡升级为「检查机器资源」提醒 | S1 | 单测：注入一个立即失败的任务，loop 空闲 tick 即收到通知消息（不等下一轮工具调用）；死因=信号时消息含 `-1/信号` 语义；合并与升级逻辑各一条测试 | `crates/core/src/agent/bg_registry.rs`（事件携带资源摘要）、`crates/core/src/agent/run.rs`（空闲/tick drain + 合并）、`crates/core/src/i18n/messages.rs`（通知文案） | L | done |
| S3 | **资源守卫**：config.json 配 `bg_tasks.max_rss_mb` / `bg_tasks.max_cpu_seconds`（缺省不限），超限任务被整组 SIGKILL 且死因记 `resource_limit` | S1 | 单测：设 `max_rss_mb=1` 跑 `yes > /dev/null`，任务被杀且死因=`resource_limit`（采样失败降级为不限、记日志）；配置缺省时行为与现状一致 | `crates/core/src/agent/bg_registry.rs`（采样+击杀）、`crates/runtime/src/config.rs`（`bg_tasks` 段）、`crates/core/src/agent/run.rs`（事件死因字段） | L | done |
| S4 | **subagent 可寻址取消**：每个运行中的 subagent 都有 cancel 句柄，`/cancel <handle>` 可指定停掉任一个（协作式，在其 Run 轮次检查点生效） | — | 单测：两个 Running 的 subagent 各有独立 cancel 旗标，`cancel(handle_a)` 后 a 的旗标置位、b 不受影响（此前只能停最近一个）；仅 Running 受理，Idle/Finished/未知不受理；**不断言毫秒级退出**（协作式语义：下一个检查点生效） | `crates/runtime/src/subagent.rs`（`SubagentEntry.cancel` + `cancel(handle)`）、`crates/cli/src/tui_session.rs`（`/cancel` 路由）、`crates/core/src/i18n/messages.rs`（文案） | M | done |
| S5 | **TUI viewer**：状态树点开任一后台任务，可滚动、可搜索查看完整输出（内存分页，不整读大文件） | S1 | 手工：TUI 里点开一个长输出任务，滚动+搜索可用；单测：分页切片函数对超大文件只加载窗口内数据 | `crates/cli/src/tui_session.rs`（状态树+viewer）、`crates/cli/src/tui_document.rs`（如需） | L | done |

> **2026-12-19 事实修订（业主指令「先 B」）**：S4 原文「subagent 取消 = 进程级即时 SIGKILL（对比现状 30s 心跳）」两处均为误记——(1) subagent 是 `std::thread::scope` / `thread::spawn` 的**同进程线程**，无 pid，不存在进程级 SIGKILL；(2) 代码中不存在 `cancel_requested` / `subagent_watchdog` / 30s 心跳兜底，真实机制是 `Arc<AtomicBool>` 标志 + 子 Run 在轮次安全点协作式退出，超时由 `delegate.timeout_secs` 置同一标志。S4 目标据此重定义为「可寻址取消 + 在飞上限」。

> 纪律（to-backlog §1–§2）：
> - 每条切片独立可演示、独立可验收，大小适配单个上下文窗口；
> - `blocked_by` 只写**真实前置**，无边即并行可派（fanout 时排除有边的条目）；
> - **宽面重构例外**：无。本计划全部为纵切片，无全局形态迁移。

## 3. 关键路径与并行度

- 关键路径（最长 blocked_by 链）：**S1 → S3**（2026-12-19 修订：S4 原先于 S3 的依赖边基于错误前提——取消是协作式标志，不涉及 S3 的进程采样/击杀原语，故 **S4 无边**，与 S2/S3/S5 均可并行）。
- 可并行：S2 ∥ S3 ∥ S4 ∥ S5（均只依赖 S1 或无依赖）。
- fanout 建议：S1 落地后四线均可并行；S2/S3 都碰 `bg_registry.rs` 与 `run.rs`，并行时以**提交顺序**错峰。

## 4. 执行记录

| 日期 | 任务 | commit | 门禁 | 结果 | 备注 |
| --- | --- | --- | --- | --- | --- |
| 2026-12-19 | S1 | `7279206f` | unit,coverage,ci-check,i18n | 绿 | core 1069 passed；bg_registry 11 passed（新增 `s1_output_streamed_to_artifact_while_running`）。单测验收已满足；手工验收（`tail -f {task_id}.out` 实时可见）待业主实跑 |
| 2026-12-19 | S2 | `a18686a7` | unit,coverage,ci-check,i18n | 绿 | core 1073 / runtime 426 / cli 525 全绿；bg_registry 15 passed（新增 4 条 S2 单测：tap 即刻通知、信号死因、合并与升级、连击升级）。TUI 侧每 tick drain tap（不等 Run 下一轮）；手工验收待业主实跑 |
| 2026-12-19 | S3 | `6b0455ab` | unit,coverage,ci-check,i18n | 绿 | core 1078 / runtime 429 / cli 525(+27) 全绿；bg_registry 20 passed（新增 5 条 S3 单测：RSS 上限 `yes > /dev/null` 被杀且死因 ResourceLimit/exit 137、缺省旁路基线、CPU 上限、cputime 解析四形状、死因三语标签）+ runtime config 3 条（缺省不限/显式折算/非法值 fail-closed）。注：段名用 `bgTasks.*`（camelCase，与 config.json 既有键风格一致；backlog 原写 `bg_tasks.*` 为 snake_case 笔误）。手工验收（真实大任务撞上限被杀）待业主实跑 |
| 2026-12-19 | S4 | `7c8c20ae` | unit,coverage,ci-check,i18n | 绿 | core 1078 / runtime 431 / cli 526 全绿；测试 +3（runtime 2：可寻址取消互不影响、仅 Running 受理；cli 1：路由半边——无参回落 / 按 handle 接手 / 未知回落）。**范围说明**：原 S4 行里的「在飞数上限可配置」未实现——`delegate.maxConcurrent` 已是既有并发闸（Q2 裁定复用之），无新缺口，故本笔只交可寻址取消（已在 plan/backlog 修订记里如实声明 subagent 为同进程线程、不存在进程级硬杀）。手工验收（多子代理下 `/cancel <handle>` 只停指定那个）待业主实跑 |
| 2026-12-19 | S5 | `ed57398a` | unit,coverage,ci-check,i18n,capability-matrix | 绿 | cli 537 / core 1078 / shell-tui 27 全绿（0 failed）；新增 `crates/cli/src/tui_viewer.rs` 10 条单测（整行切分/半行归下一页/页间无缝/5MiB×4KiB 全量翻页且不重不漏/跨页搜索/未命中不挪视口/CRLF/空文件/超长行独占一页/增长中 refresh 见新行）+ `s5_slash_bg_routes_and_reports_missing_file` 1 条（空态/清单/打开/未知 id 四臂）。**范围说明**：viewer 以 `#[path] mod tui_viewer` 声明在 `tui_session` 内（不进 `lib.rs` pub 面 ⇒ 不触契约面）。手工验收（TUI 里 `/bg <id>` 打开长输出任务、滚动+搜索）待业主实跑 |

> 每完成一条：本表追加一行 + §2 状态改 `done` + `fastlane.md` 记一行。
> 升格 Issue 的条件（发布批次 / Epic / 业主明示）见 AGENTS.md §4 R4/R6；发布批次 Release Note 引用本表 id。
