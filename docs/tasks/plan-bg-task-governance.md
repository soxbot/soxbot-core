# Plan — 后台任务治理与 subagent 预算（`bg-task-governance`）

> 产出自 `socratic-plan` 访谈确认稿（业主明示确认后才算定稿）；下游拆解走 `to-backlog`。

- 状态：confirmed（业主 2026-11-06 确认，含 O1–O3 按推荐拍板）
- 确认日期：2026-11-06

## Plan summary

- **Goal**：让后台任务（bg task）与 subagent 的运行**看得见、死得明、管得住**——输出可实时 tail、完成/失败主动浮现（带资源占用摘要）、单任务资源超阈可配置击杀并记录死因；subagent 取消从「只有最近一个 /spawn 能被停」补齐为「每个 subagent 可寻址地协作式取消」。

- **Constraints**：
  - 不引入新调度器/队列系统——在现有 `BgTaskRegistry`（ADR-031）、`bg_registry.rs`、`delegate.rs`、agent loop 事件消费点上改；
  - 不触碰工作区未提交的那 10 个文件改动（Esc/鼠标/auto compact），实现等那批提交后另起分支；
  - 沿用 R1（无 CI）、轻轨记账（fastlane.md）纪律；
  - macOS 为主平台（进程监控基于 `waitpid`/信号；资源采样优先零依赖方案，跨平台降级）。

- **Acceptance criteria**：
  1. 后台任务输出**增量落盘**：运行中 `tail -f {task_id}.out` 可见实时输出；结束不丢尾部；
  2. 任务完成/失败/被杀事件在 **agent loop 空闲或 tick 时即被消费**（不再等下一轮工具调用），非零退出或信号死亡立即注入带资源摘要的消息（峰值 RSS、耗时、死因）；
  3. TUI 状态树可**点开任一后台任务**查看可滚动、可搜索的完整输出（内存分页，不整读大文件）；
  4. 连续 ≥2 次任务异常死亡时，通知升级为提醒（提示检查机器资源）；
  5. `config.json` 支持 `bg_tasks.max_rss_mb` / `bg_tasks.max_cpu_seconds`（缺省不限）；超限击杀任务并记录死因 `resource_limit`；
  6. subagent 可寻址取消：任一运行中的 subagent 都能被指定 handle 取消（协作式，在其 Run 的轮次检查点生效——subagent 是同进程线程，**不存在**进程级硬杀）；在飞数上限可配置；
  7. 状态机与通知路径有单元测试；真机验收：人为制造一个 OOM 任务，全程可见、死即通知、死因带数字。

- **Out of scope**：
  - 完整调度器（优先级/配额/隔离/抢占）；
  - 跨平台资源采样精细调优（先做 macOS + 保守降级）;
  - subagent 的 token/费用预算（本期只做进程与资源维度）；
  - 工作区未提交批（Esc/鼠标/auto compact）的任何改动。

- **Decisions taken**：
  - D1（范围）= 1B+C：回显+通知+守卫+subagent 预算一个议题、一份 plan，实现按纵切片拆分。理由：事实同根（任务资源无治理），分开立项重复设计。
  - D2（可见性）= 2B：TUI 状态树点开看任务完整输出（滚动+搜索 viewer）。业主明示选 B，非推荐的「尾部预览」。
  - D3（通知）= 3C：空闲注入 + TUI 提示条双通道。
  - D4（通知内容）= 8C：带资源占用摘要（峰值 RSS/耗时/死因）+ 连续异常死亡升级提醒。理由：死机元凶是资源压垮，通知带数字才 actionable。
  - D5（守卫参数）= 9A：config.json `bg_tasks.max_rss_mb` / `max_cpu_seconds`，缺省不限。理由：与现有 `compact`/`background_max_concurrency` 同构，零新机制。
  - D6（subagent）= 10A（**2026-12-19 按事实修订**）：可寻址取消（每个 subagent 一个 cancel 句柄 + 路由）+ 在飞数上限可配置。原文「进程级硬杀/心跳期资源超阈即杀」基于错误事实（见下方 BG-4 修订），作废。
  - D7（与工作区关系）= 5A：本议题纯设计，实现等未提交批落库后另起。
  - D8（守卫实现深度）= 4A 延伸：单任务资源上限+超限击杀，不做完整调度器。

- **Open items**（已全部拍板，2026-11-06 业主「按推荐」）：
  - ✅ O1：资源采样=零依赖自采（macOS `ps -o rss= -p <pid>` 子进程 + 整组聚合；采样失败降级为「不限」并记日志）。不引入 `sysinfo` crate。
  - ✅ O2：输出文件保留=不新增上限/期限（保留现状）。viewer 用内存分页防大文件撑爆 UI。
  - ✅ O3：空闲注入=每 tick drain + 消息合并去抖（同 tick 多个完成事件合并为一条汇总消息）。

- **Slices**（纵切片，确认后进 to-backlog）：
  - S1 **回显**：监控线程改增量流式落盘（替换 `read_to_end` 一次性写），含任务结束尾部落盘保证。独立可测（写临时文件验证增量）。
  - S2 **主动通知**：agent loop 空闲/tick 消费 `task.finished`，非零/信号死亡注入带资源摘要消息 + TUI 提示条 + 连续异常升级提醒。依赖 S1（摘要引用输出文件）。
  - S3 **资源守卫**：`bg_tasks.max_rss_mb`/`max_cpu_seconds` 配置 + 采样 + 超限击杀（SIGKILL 整组）+ 死因 `resource_limit` 记录。依赖 S1/S2 的通知通道。
  - S4 **subagent 可寻址取消**：`SubagentEntry` 加 `cancel: Arc<AtomicBool>` + `registry.cancel(handle)` + `/cancel <handle>` 路由；在飞数上限可配置。不依赖 S3（取消是协作式标志，不涉及进程采样/击杀）。
  - S5 **TUI viewer**：状态树点开任务输出，滚动+搜索+内存分页。依赖 S1（增量落盘的文件路径稳定）。S2–S5 之间可并行度按资源评估。

## 访谈记录（保留决策依据）

| 轮次 | 前沿决策 | 业主答复 |
| --- | --- | --- |
| R1 | Q1 范围边界 / Q2 回显形态 / Q3 通知通道 / Q4 守卫进不进 / Q5 与工作区关系 | 1B+C / 2B / 3C / 4A / 5A |
| R2 | Q6 范围形态 / Q7 可见性 / Q8 通知内容 / Q9 守卫参数 / Q10 subagent 预算含义 | 6A / 7B / 8C / 9A / 10A |

**关键事实（访谈中自查，非业主决策）**：
- BG-1：`BgTaskRegistry` 已有 pid/整组回收/并发上限 4+排队/超时 124——缺的是回显与主动通知，不是进程管理。
- BG-2：监控线程 `read_to_end` 到结束才落盘 ⇒ 运行中零回显；`task.finished` 只在 agent loop 每轮开始 `try_recv` ⇒ 空闲时完成事件无声堆积（「非要追问才看到失败」的机制根因）。
- BG-3：`exit -1` = 进程被信号杀死（`code()` 为 `None` 时 `unwrap_or(-1)` 的诚实编码），不是后台机制丢失；死因可判定但无人上报。
- BG-4（**2026-12-19 事实修订**）：subagent 是**同进程线程**（`std::thread::scope` / `thread::spawn`），**没有 pid**，因此不存在进程级 SIGKILL（杀它等于杀 soxbot 自身）。真实取消机制：`Arc<AtomicBool>` cancel 标志，子 Run 在轮次安全点**协作式**检查并退出；超时由 `delegate.timeout_secs` 到期置同一标志。代码中**不存在** `cancel_requested` / `subagent_watchdog` / 30s 心跳兜底（原文为误记）。真实缺口：`SubagentRegistry::SubagentEntry` 没有 cancel 字段，全进程只保存**最近一个** `/spawn` 的句柄 ⇒ 多个 busy subagent 只能停掉最后一个，其余只能等超时。

> 纪律：事实自己查（grep/读码），只问决策；每问带 ➡️ 推荐答案；
> 访谈结束 ≠ 开工，只有业主确认才解锁 `to-backlog` 或实现。
