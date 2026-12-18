# Release 0.6.0 独立评审报告（发布门 MANUAL 步）

- 评审者：独立评审（未参与实现）
- 评审日期：本会话（v0.5.0..HEAD 范围）
- 评审对象：ADR-033 M4 council / rolling chain / intercom / delegate 接力四条风险面

## 0. 评审方式与限制（必须先读）

**工具限制**：本次会话 bash 执行被运行时审批策略拒绝（非交互模式，多次尝试均 `bash_denied`），因此：

- **未能执行 `git log / git diff v0.5.0..HEAD`**：无法机械核对 diff 范围，无法排除范围内无关改动或遗漏文件；
- **未能执行 `gh issue list` / `git branch --no-merged` / `git worktree list`**：会话开始的仓库巡检（open Issue / 未收尾分支 / 残留 worktree）**未完成**；
- **未能运行 `cargo test` / `scripts/gate.sh`**：测试与门禁的绿状态仅采信仓库内测试代码的存在性与断言内容，未实际执行验证。

替代手段：对指定风险面文件（`crates/core/src/agent/council.rs`、`crates/core/src/agent/run.rs` council 臂、`crates/runtime/src/run.rs` delegate 三入口与并行核、`crates/runtime/src/intercom.rs`、`crates/cli/src/intercom.rs`、`crates/cli/src/tui_session.rs` chain/council 路由、`crates/runtime/src/config.rs` 新键、`crates/runtime/src/server.rs` 粘包修复、`crates/protocol/src/frame.rs`）做了逐文件静态读码评审。

**本报告结论以「静态读码 + 未跑门禁」为前提**；若业主要求机械证据，需补跑 §4 所列命令后再落发布决定。

## 1. Findings 清单

> 级别口径：**B** = 阻塞发布（安全/正确性缺陷）；**M** = 发布前应修或业主明示接受（语义/资源/文档契约偏离）；**m** = 低风险改进项。

### M-1 `councilMembers` 的钳制口径：实现与配置文档契约不一致
- 位置：`crates/runtime/src/config.rs:155-161`（字段文档）vs `crates/core/src/agent/council.rs:25`（`MAX_COUNCIL_MEMBERS = 8`）、`crates/core/src/agent/run.rs:963` 与 `crates/runtime/src/run.rs:962-963`（钳制点）
- 理由：config.rs 字段文档写「`>3` 由调用面钳制到 3（……语义重复无收益，故钳制）」，但实际钳制到 `MAX_COUNCIL_MEMBERS = 8`。用户配置 `councilMembers: 8` 会被接受且每次 council 调用发起 **8 路** advisor 请求（4..8 号成员视角循环重复），成本放大 2.7× 于文档承诺。`Config::validate()` 对该键无值域校验，fail-closed 只发生在调用面且上限与文档不符。属「文档契约 ≠ 机械行为」的诚实性偏离，正是本评审重点面 4）的语义问题。

### M-2 config 文档声称「council 并发闸复用 maxConcurrent」——实现中不存在该闸
- 位置：`crates/runtime/src/config.rs:158-159`（声称）vs `crates/core/src/agent/run.rs:319-346`（`run_council` 无闸直接 `thread::scope` N 线程）、`crates/runtime/src/run.rs:969`（core 拦截臂直调）、`crates/runtime/src/run.rs:913`（`run_council_manual` 直调）
- 理由：runtime 侧确有 `DelegateBudgetState`（`maxSubagents`/`maxConcurrent`，`Mutex` 同锁防竞态 + RAII `BudgetGuard`，实现质量好），但 council 的 N 路并行**完全绕过**该闸——N 条 advisor HTTP 请求并发发出，不受 `maxConcurrent=1`（缺省）约束。上限实际只有 `MAX_COUNCIL_MEMBERS=8`（见 M-1）。文档摆了一个不存在的闸（违反 ADR-018「不摆假闸」的诚实纪律）。风险有界（≤8 并发只读请求）但资源语义声明失实。

### M-3 首棒 spawn `Err` 路径观测面泄漏：`SubagentStarted` 无配对 `SubagentFinished`
- 位置：`crates/runtime/src/run.rs:790-800`（spawn：Started 在 `run_delegate_child(...)?` 之前发出，Err 提前 return，Finished 不发）、`crates/runtime/src/run.rs:1280-1287`（chain 的 Err 臂 `if i > 0` 才补发 Finished——i==0 依赖 spawn 自带，但 spawn 仅 Ok 路径自带）
- 理由：chain 首棒 role 装载失败（`run_delegate_child` 唯一的 `Err` 来源）时，TUI 状态区树收到 `SubagentStarted`（probe id）却永远收不到 `SubagentFinished`——状态区残留一个「运行中」的幽灵子代理条目，直到进程退出。registry 侧 `chain_done_render` 的 Err 臂会 transition Finished，但事件流（`ev_tx`）里的条目未收口。观测面泄漏，非正确性缺陷。

### M-4 server 侧 EOF 不调用 `FrameDecoder::finish()`：半帧截断被静默当正常关闭
- 位置：`crates/runtime/src/server.rs:644-650`（`read_frame` EOF 臂只 `feed(&[])` 后返回 `Ok(None)`）；`crates/protocol/src/frame.rs:312-330`（`finish()` 即为此语义存在，server 生产路径零调用）
- 理由：协议层明确「EOF 落在 length/payload 中途 ⇒ `TRUNCATED_FRAME`（致命）」，但 server 的 `read_frame` 在 EOF 时若解码器持半帧，直接返回 `None`（对端正常关闭），`TRUNCATED_FRAME` 判定在生产路径结构性不可达。后果：客户端异常断连留下的半帧与服务端状态被静默吞掉，日志/诊断面失去协议错误信号。与粘包修复（pending 队列）同文件的对称缺口。

### M-5 `chainMaxSteps = 0` 语义（无限链）未写入配置契约
- 位置：`crates/runtime/src/config.rs:163-167`（文档只写「超限 ⇒ 启动即拒」）、`crates/cli/src/tui_session.rs:568-575`（`cap > 0` 才校验 ⇒ 0 = 不设限）；`Config::validate()` 无该键校验
- 理由：`0` 作为「关闭护栏」的哨兵值是本文件其它键的既定口径（`maxSubagents=0`/`timeoutSecs=0`/`maxTokens=0` 均显式文档化），唯独 `chainMaxSteps=0` = 无限棒数未被文档化。fail-closed 方向本身正确（>0 超限启动即拒、不截链），但哨兵语义漂移在文档面，且 `validate()` 不拦负向误配（u32 天然非负，可接受）。另注意：棒数上限只存在于 TUI 层（`start_chain`），runtime `run_delegate_chain` 自身不设——目前唯一调用方是 TUI，属诚实边界但未在函数 doc 注明。

### m-1 `tell_peer` 静默丢弃帧解码错误（含 fatal）
- 位置：`crates/runtime/src/intercom.rs:205-219`（`if let Ok(env) = out` 忽略所有 `Err` outcome）
- 理由：对端发致命帧错误（如 `FrameTooLarge`）时，客户端不立即失败，而是继续读到 5s 超时后报「对端无应答」——原因文本失真、无谓等待。失败面不放大（最终仍 `Unreachable`），故降为 m。同文件 `scan_peers`/注册原子写（tmp+rename）/探活剔除 stale 的口径本身正确且有测试覆盖。

### m-2 chain 取消判定用字符串匹配 `e.contains("cancelled")`
- 位置：`crates/cli/src/tui_session.rs:~647`（`chain_done_render` Err 臂）
- 理由：`run_delegate_chain` 的取消契约是字面量 `"chain: cancelled"`，渲染层靠 `contains` 识别。任何未来错误文本含 "cancelled" 都会被冒充为用户取消（评审 F2 修复的残余脆弱点）。建议结构化（枚举或前缀常量单源）。

### m-3 `run_delegate_resume` 内联复制了 `run_delegate_child` 的看护线程块
- 位置：`crates/runtime/src/run.rs:1044-1095` vs `crates/runtime/src/run.rs:1428-1495`
- 理由：墙钟/token 看护 + 父 cancel 镜像 + 「scope 收线放行」三段约 50 行逐字重复（含关键注释「不置位则挂满墙钟——实测踩过」）。当前两份一致且各有测试，但这是将来单点修复漏一处的经典温床（scope 收线放行这种不写就假红的坑尤其如此）。非行为缺陷，重构建议。

### m-4 `run_council_manual` 每次调用重建 advisor transport
- 位置：`crates/runtime/src/run.rs:925-943`
- 理由：`/council` 每次手动调用按 advisor api 新建 transport（含 `timeout_budget`），无复用。单发手动面成本可忽略，记录备忘。另外该函数对 `Bedrock/Vertex` 显式 `Err`（不静默），门控①②③（members=0 / advisor 未配置 / rank / 空历史）逐条 fail-loud，方向正确。

### m-5 council 拦截臂 `n` 的防御式默认值依赖注入闸的间接保证
- 位置：`crates/core/src/agent/run.rs:949`（`self.council_members.unwrap_or(0).max(1)`）
- 理由：`council_active` 已由「工具是否在 `active_tool_defs` 存活」同源判定（未注入 ⇒ 拦截臂结构性不可达），故 `unwrap_or(0).max(1)` 不会真实生效。逻辑正确但可读性差：读者需推两层才能确认该默认值不可达。有测试 `tc_m4_council_disabled_not_injected` 钉住零注入回归，风险低。

## 2. 重点风险面核验记录（无 finding 的项）

### 2.1 council 并行核（core）
- **N 路 `thread::scope`**：`run_council`（run.rs:319-346）槽位 `Vec<Mutex<Option<_>>>` 按 index 回填，worker 乱序完成不影响拼装序；scope 结构性保证 join；`into_inner().expect(...)` 假设成立的前提是 scope 内线程必然写槽（成立——`council_member_round` 无提前 panic 路径，错误均转 `Unavailable` 三态）。**通过**。
- **稳定序**：`assemble_report` 按 member 编号序拼装，测试 `assemble_report_stable_order_and_labels` 钉死 m1<m2；事件面 AdvisingFinished 逐成员按槽序派发（拦截臂 run.rs:975-982），测试断言 `[Reviewed, Declined, Reviewed]` 稳定序。**通过**。
- **拦截臂 fail-closed**：`parse_args` question 必填非空（trim 后空拒）；失败路径错误文本入 tool_result、不发成员请求、不炸会话（测试 `tc_m4_council_missing_question_fail_closed` 双断言：ok=false + 零 AdvisingFinished）。**通过**。
- **未配置零变化**：注入闸 = `advisor.is_some() && council_members.is_some_and(|n| n≥1)` 且经 `active_tool_defs` 同源过滤（run.rs:604-609 + 0.5.0 评审 B1/B9 的统一可用集闸 `in_active_set`）——`-xt`/角色裁减/Disabled 档下 council 硬调落 registry fail-loud「未知工具」，不盲调。测试覆盖三臂（注入/缺失 fail-closed/未注入 fail-loud）。**通过**。
- **防环**：成员请求经 `advisor_consult_round` 单源复用（#155 重试/看门狗语义），无工具（AC-7，测试断言 `tools.is_empty()`）。**通过**。

### 2.2 delegate 接力（runtime）
- **run_delegate_chain**：单线程顺序接力；cancel 置位 ⇒ 整链 fail-closed 返回 `Err("chain: cancelled")`，剩余棒丢弃；单棒 Err/契约失败 ⇒ 文本如实透传、跳过继续（OQ-14 口径），失败计入 `failed`；首棒未建会话时后续棒诚实记失败原因而非空 id 新建（resume 守卫）。**通过**（观测面泄漏除外，见 M-3）。
- **取消传播**：`run_delegate_child` / resume 的看护线程只置 `child_cancel`（预算超限不污染父 cancel），父 cancel 镜像线程反向传播（Esc 收口子 Run）；scope 收线放行显式置位（实测教训已注释化）；resume 无预算配置时直接透传父 cancel，语义一致。**通过**。
- **失败透传**：`ChainStepOutcome.ok=false` 携带 contract/错误原文；`chain_done_render` 逐棒回显失败文本，registry 迁移「链内失败 ⇒ Finished(chain-step-failed)，全绿 ⇒ Idle 可续」语义诚实（F2 修复：Err 不冒充取消，见 m-2 残余）。**通过**。
- **registry 迁移**：整链单条 registry 条目（首棒摘要作 goal_head），`/send /wait /subagents` 全程单 handle 可见——与接力顺序性匹配。**通过**。
- **origin_label 诚实留痕**：chain 强制覆写 `chain_overrides.origin_label = Some("tui:/chain")`（run.rs:1203），spawn/resume 的 journal payload（`delegate.spawned`/`delegate.finished`/`delegate.resumed`）统一经 `overrides.origin_label` 落盘；手动 `/spawn` 缺省 `tui:/spawn`、resume 缺省 `tui:/send`。留痕 fail-open（append 失败仅 warn），不阻塞主流程。**通过**。
- **run_delegate_spawn / resume**：`/spawn` 无父 Run ⇒ `maxSubagents`/`maxConcurrent` 诚实移除不摆假闸（doc 注明，真实护栏 = 单实例门 + 子 Run 墙钟/token）；resume role prompt/policy/preferred 重载、`skip_recover=true`（C4 防误杀兄弟 Run）、预算独立起算、`delegate.resumed` 留痕——与文档声明逐条对上。**通过**。
- **run_delegate_child 预算闸**：`DelegateBudgetState.try_acquire` 双值同锁 + `BudgetGuard` RAII（失败路径不泄漏并发计数）——实现质量良好。**通过**（council 绕过此闸除外，见 M-2）。

### 2.3 intercom（runtime + cli）
- **注册目录原子写**：`register_peer` tmp+rename（`with_extension("json.tmp")` 生成 `abc.json.tmp`，`scan_peers` 按 extension=非 json 跳过 tmp 残留）；`scan_peers` 探活即真相、stale 当场剔除、损坏条目跳过不剔除（容错优先）；`unregister_peer` 幂等。**通过**。
- **探活**：`probe_peer` connect 即判活，与 `lifecycle::probe_socket` 同口径，不读 pid/不 kill。**通过**。
- **粘包修复**：`serve_connection` 持 `pending: VecDeque<Envelope>`，`take_first_frame` 首帧返回、余帧入队、非致命错误跳帧、致命上抛；回归测试 `M3 粘包修复回归`（两帧一次写入 ⇒ 两次 `read_frame` 各取一帧）。**通过**（EOF 半帧缺口除外，见 M-4）。
- **tell_peer Ack 消费**：`HandshakeAck` 收下继续等业务应答（旧实现当终帧 ⇒ 假拒绝）；Warning 跳过；`QueueUpdated`/`Error` 分别映射 `Queued`/`Rejected`；5s 读超时兜底。测试覆盖「Ack 前插 Warning」「先 Ack 后带未读数据」「真实 serve e2e」。**通过**。
- **cli 侧宿主**：自有后台线程 + current-thread tokio runtime（cli 保持 tokio-free）；`IntercomRuntime::stop` shutdown → join → 删 socket 文件，`Drop` 兜底；socket 路径 `tui-<pid>.sock` pid 隔离多 TUI 并存。**通过**。

### 2.4 config 新键 fail-closed 语义
- `councilMembers`：缺省 3，serde default + `Default::impl` 双源一致；`0` = 关闭（工具不注入 + 手动面门控①同源拒绝，`RtCouncilDisabled`）；测试覆盖缺省与显式 0。**钳制口径与并发闸声明失实，见 M-1/M-2**。
- `chainMaxSteps`：缺省 16；>0 超限启动即拒（TUI `TuiChainCap`，不截链——诚实口径）；**`0` = 无限未文档化，见 M-5**。
- 两者均入 `Config` JSON Schema 的 `delegate` properties（config.rs:769），schema 面已同步。**通过**。

### 2.5 测试覆盖印象（未实际执行，仅静态采信）
council：三臂拦截臂测试 + 私有 `council_member_round` cancel/unavailable 直测（诚实口径注明「结构性不可达经拦截臂触达」）。chain：真 e2e（mock server）+ 多个 Err/取消臂。intercom：粘包回归 + Ack 消费 + 真实 socket e2e。config：缺省/显式 0。覆盖面与本轮风险面匹配。

## 3. 结论：**有条件通过**

无 B 级 finding；核心并行核、接力取消/失败语义、intercom 协议修复的实现质量良好且有测试钉板。但存在 5 项 M 级，其中 **M-1/M-2（config 文档契约与机械行为不一致：钳制上限 3≠8、声称的 maxConcurrent 闸不存在）直接命中本轮评审重点面 4）「fail-closed 语义」的诚实性要求**，且违反本项目「不摆假闸」纪律。

**通过条件（发布门前二选一处理 M-1+M-2）**：
- A（推荐）：改文档就实——config.rs 字段注释改为「钳制到 MAX_COUNCIL_MEMBERS=8；>3 视角循环重复；并发不受 maxConcurrent 约束」，如实暴露；
- B：改实现就文——调用面钳制到 3，或在 council 手动/拦截臂真实接入 `DelegateBudgetState`（改动面大，不建议本批做）。

M-3/M-4/M-5 可随下批轻轨修复（均小改动），不阻塞本发布；但 M-4 属协议语义缺口，建议在 Release Note 的已知问题段如实登记。

## 4. 发布门残留核验项（本次评审因工具受限未完成，业主/门禁脚本需补）

1. `git diff v0.5.0..HEAD --stat` 机械核对变更范围与本报告评审对象一致（无范围外夹带）；
2. `gh issue list --state open` + `git branch --no-merged main` + `git worktree list` 仓库巡检（R6：有 Issue 必须闭合）；
3. `bash scripts/gate.sh all`（Epic 收口全量门禁）+ `bash scripts/release-gate.sh` 输出 `failed=0`；
4. `cargo test -p soxbot-core -p soxbot-runtime -p soxbot-cli` 实跑绿（本报告仅静态采信测试存在）；
5. `docs/tasks/release-0.6.0.md` Release Note 已按模板填写（R4），并将 M-1~M-5 的处置结果（修/接受）登记其中。

## 5. 复核（发布门第二轮）

- 复核者：独立评审（同报告续轮，仍未参与实现）
- 复核对象：实现者对 M-1/M-2/M-3/M-5 的四处修复 + M-4 现状确认
- **方式与限制**：bash 仍被运行时审批策略拒绝（本轮实跑 `cargo test -p soxbot-runtime m4_chain_guard_arms` 得 `bash_denied`），结论仍以逐文件静态读码为据；测试绿状态采信断言内容，未实跑。本轮未修改任何代码。

### M-1 修复成立
- 证据：`crates/runtime/src/config.rs:155-158` 字段文档现写「值域 `0..=MAX_COUNCIL_MEMBERS(8)`，调用面钳制到 8（`core::agent::council` `MAX_COUNCIL_MEMBERS`；超过视角数 3 的成员循环复用视角）」——与机械行为逐点对上：
  - `crates/core/src/agent/council.rs:25`：`pub const MAX_COUNCIL_MEMBERS: usize = 8`；
  - core 拦截臂 `crates/core/src/agent/run.rs:967`：`let n = n.min(crate::agent::council::MAX_COUNCIL_MEMBERS);`；
  - runtime 手动面 `crates/runtime/src/run.rs:975`：同款 `.min(soxbot_core::agent::council::MAX_COUNCIL_MEMBERS)`。
- 原 finding 指控的「钳制到 3」声明已消除，「>3 视角循环重复」的成本语义如实暴露。即首轮通过条件 A 项（改文档就实）已落实。

### M-2 修复成立
- 证据：`crates/runtime/src/config.rs:158-160` 新增并发语义段：「council N 路 advisor 单轮并行**不经** `maxConcurrent` 闸——成员上限 8 即并发上界（只读单轮请求，无工具面），`DelegateBudgetState` 仅约束 delegate 子代理，两闸互不相干」。
- 与实现一致：council 并行核（core `run_council` `thread::scope` N 线程）及 core 拦截臂 / runtime 手动面两处调用均无 budget 闸接入（本轮未改实现，即首轮方案 A 口径）。假闸声明已移除，符合「不摆假闸」纪律。

### M-3 修复成立
- **spawn Err 臂补发**：`crates/runtime/src/run.rs`（`run_delegate_child` 的 `Err(e)` 臂）在 `return Err(e)` 之前补发 `SubagentFinished { id: probe_id, ok: false, duration_ms: started_at.elapsed()... }`，注释标明「评审 M-3：首棒 Err 也要给 Started 配对 Finished」。配对 id 正确：Err 路径子会话必未落库，`probe_id` 与 Started 同源；Ok 路径 session_id 为空时亦回退 probe_id（同口径）。
- **单源不双发核验**：`run_delegate_chain` 的 Err 臂仍 `if i > 0` 才补发 Finished（i==0 依赖 spawn 自带）⇒ 首棒 Err 恰好一次 Finished，无重复派发；Ok 路径不变。
- **测试钉板**：`m4_chain_guard_arms`（`crates/runtime/src/run.rs:6094` 起）新增臂④（注释「评审 M-3 钉板」）：复用首棒 role fail-closed 构造，事件 sink 统计 `SubagentStarted` 计数与 `SubagentFinished{ok:false}` 计数，断言 `started == finished`（Started/Finished 必须配对）。
- 限制：`cargo test` 实跑被 bash 审批拒绝，臂④绿状态为静态采信（断言逻辑完整、构造与臂③一致）。

### M-5 修复成立
- 证据一：`run_delegate_chain` 函数 doc（`crates/runtime/src/run.rs`，签名前）新增「**棒数上限边界（评审 M-5 如实口径）**」段：「本函数自身不设棒数上限（`delegate.chainMaxSteps` 的校验在 TUI `start_chain` 层执行）；`0` = 不设限。直接以代码调用本函数的下游须自行设限」——首轮 finding 的两点（`0` 哨兵未文档化 + runtime 层不设限未注明）均覆盖。
- 证据二：`crates/runtime/src/config.rs` `chain_max_steps` 字段 doc 同步补齐：「**`0` = 不设上限（评审 M-5 如实口径）**：哨兵语义与 `maxSubagents=0`/`timeoutSecs=0` 同族（关闭护栏）；上限校验在 TUI `start_chain` 层，`run_delegate_chain` 本身不设限（当前唯一调用方即 TUI，函数 doc 已注明）」——哨兵同族口径与函数边界两处一致。

### M-4 维持未决（本轮未修）
- 静态复核现状：`read_frame` EOF 臂（`crates/runtime/src/server.rs:645-651`）仍只 `decoder.feed(&[])` 后返回 `Ok(None)`；`decoder.finish()` 在 server 生产路径确认**零调用**（全文件 decoder 调用仅 `feed` 两处 + 测试一处）。协议层判据明确区分：`feed(&[])` 对半帧静默返回空 outcomes（frame.rs:238 起，半帧留在解码器内），只有 `finish()`（frame.rs:313-321）才判 `TRUNCATED_FRAME`——即 `feed(&[])` **不构成** EOF 收口。
- 后果链不变：请求循环 `serve_connection` 的 `None => break`（server.rs:598）把半帧截断当对端正常关闭，`TRUNCATED_FRAME` 在请求循环结构性不可达。首轮 M-4 finding 原样成立，**维持未决**。
- 澄清一条易混淆细节：测试 `truncated_frame_at_eof_is_fatal`（server.rs:1085-1110）钉的是**握手臂** fatal（`serve_connection` 首帧 `None` ⇒ `HandshakeEof`，server.rs:546-554），不能外推证明请求循环已收口——首轮「生产路径结构性不可达」以请求循环为准仍准确。
- 处置建议维持首轮口径：不阻塞本发布，但须在 Release Note 已知问题段如实登记；建议下批轻轨在 `read_frame` EOF 臂接入 `decoder.finish()`（半帧 ⇒ 上抛 `TruncatedFrame`）并补「请求循环半帧 EOF」回归测试。

### 复核结论汇总

| 项 | 结论 | 依据摘要 |
| --- | --- | --- |
| M-1 | **修复成立** | config doc 钳制=8 + 循环复用视角如实，与 core/runtime 两处钳制点逐点对上 |
| M-2 | **修复成立** | 「不经 maxConcurrent 闸」如实声明，与实现（无闸）一致 |
| M-3 | **修复成立** | spawn Err 臂补发 Finished（id 配对正确、单源不双发）+ 臂④钉板（绿为静态采信） |
| M-5 | **修复成立** | 函数 doc「棒数上限边界」+ config doc `0` 哨兵同族口径，两处一致 |
| M-4 | **维持未决** | 未修；`finish()` 生产路径零调用，请求循环半帧 EOF 仍静默；须登记 Release Note 已知问题段 |

**通过条件复核更新**：首轮通过条件「二选一处理 M-1+M-2」已按 A 项满足；M-3/M-5 已随批修复成立。发布前残留项 = 首轮 §4 清单（机械 diff 核对 / 仓库巡检 / `gate.sh all` + `release-gate.sh` / 实跑测试 / Release Note 登记 M 处置——其中 **M-4 必须写入已知问题段**）。
