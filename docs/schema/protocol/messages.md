# RPC 消息与事件语义（逐条）

> **真相源**：`.proto`（字段与编号一律以 `proto/soxbot/v1/*.proto` 为准）；本文给**集成方语义**。
> 每个成员一节，锚点 = `### <成员名>`（**校验脚本 `scripts/check-protocol-docs.sh` 的判定锚点**，改名即 fail）。
> 方向标注：**C→H** = 客户端请求；**H→C** = 服务端事件/应答；**H→C(resp)** = 请求-响应面应答（`seq=0`）。

## 客户端 → 服务端（10..29）

### Handshake {#handshake}
**C→H**，连接首帧，`seq=0`。字段：`protocol_version`（`^\d+\.\d+$`）、`capabilities`（字符串数组）、`client_id`（仅日志用）。未握手先发其他请求 ⇒ `DECODE_ERROR` 关连接。三行判定表见 [protocol-v1.md §7](../messages/protocol-v1.md#7-版本与兼容策略)。

### SessionCreate {#sessioncreate}
**C→H**，`seq=0`。`session_id` 空串 ⇒ 服务端生成 UUID；显式 id 幂等建名（journal `create_new`——id 冲突 ⇒ 创建失败 `Error`，fail-loud）。`title` 可空。应答 [`SessionMetaInfo`](#sessionmetainfo)。**daemon 可用**（#193 T12-T1 承接——与 fork/tree 同库同语义，真源 `SessionStore`）。

### SessionList {#sessionlist}
**C→H**，`seq=0`。`include_archived` 控制归档会话是否列入（false ⇒ 仅 `Active`）。应答 [`SessionMetaPage`](#sessionmetapage)。**当前版本列表分页无游标**（会话量小语义下全量返回）。**daemon 可用**（#193 T12-T1 承接）。

### SessionGet {#sessionget}
**C→H**，`seq=0`。按 `session_id` 读元数据。不存在 ⇒ `Error(NOT_FOUND)`。应答 [`SessionMetaInfo`](#sessionmetainfo)。**daemon 可用**（#193 T12-T1 承接；状态概要另可经 [`GetState`](#getstate) 获取）。

### SessionResume {#sessionresume}
**C→H**，`seq=0`。**RPC 面为 get 语义别名**（core 判例：恢复**绝不自动续跑**，只如实返回会话状态）。不存在 ⇒ `Error(NOT_FOUND)`。应答 [`SessionMetaInfo`](#sessionmetainfo)。**daemon 可用**（#193 T12-T1 承接）。

### RunStart {#runstart}
**C→H**，`seq=0`。自然语言即 Run：`goal` + `session_id`（**均必填**：goal 空 ⇒ `DECODE_ERROR`；session_id 空 ⇒ `DECODE_ERROR`——首版诚实要求显式 id；未知会话 ⇒ `NOT_FOUND`，spawn 前拦截不产生伪 RUNNING 帧）。`orchestration` 预留 ① 不解析。成功 ⇒ 同步 ack（`RunStart` 回显，`seq=0`），同时执行核向**事件流面**开始推送（`RunStateChanged(PENDING/RUNNING)` 起）。**daemon 可用**（#193 T12-T2 承接）；serve 未装配执行环境的极简 build ⇒ 结构化 `UNSUPPORTED`（诚实降级，不静默）。

### RunCancel {#runcancel}
**C→H**，`seq=0`。级联取消指定 run。命中活动任务 ⇒ 同步 ack（`RunCancel` 回显，`seq=0`）+ 执行任务收取消信号后释放 RunPermit；无此活动 run ⇒ `Error(UNSUPPORTED)`（当前实现语义——`NoActiveCancel`；**连接不断**）。**daemon 可用**（#101 T5 路由 + #193 执行核）。

### ApprovalAnswer {#approvalanswer}
**C→H**，`seq=0`。对 [`ApprovalRequested`](#approvalrequested) 的应答：`decision ∈ {ALLOW, DENY, ALLOW_SESSION}`（首值 `UNSPECIFIED=0`——**忘填 ≠ 批准**，非法值按 DENY 兜底）。审批超时语义见 [ADR-029](../../design/decisions/) 与 [errors.md](errors.md#审批时序)。成功 ⇒ 同步 ack（`ApprovalAnswer` 回显，`seq=0`；机器判定以 pending 解除为准）；`approval_id` 不在 pending 表 ⇒ `Error(NOT_FOUND)`。**daemon 可用**（#193 T12-T2 承接——审批源 = run 执行核；serve 未装配 ⇒ `UNSUPPORTED`）。

### DebugTasks {#debugtasks}
**C→H**，`seq=0`。活动任务计数（`run_id` 空 ⇒ 全会话范围）。Epic AC-2/AC-11 的机械判定依据。**应答携带真计数**（#232 AC-5）：`active` = 执行中（`RunGate::active_tasks`）、`queued` = 排队中（`queued_tasks`）、`dropped` = 背压丢弃事件总数（`EventBus::dropped_events`，AC-6 可观测面）；`run_id` 仍**原样回显**（wire 只增不改）。请求方向这三个字段留空（客户端发来即被忽略）。

### EventsResume {#eventsresume}
**C→H**，`seq=0`。断线续传：从 `since_seq` **之后**续传事件流。应答 [`EventsResumed`](#eventsresumed)（回放批次 + `last_seq` 衔接起点）；请求起点滑出历史窗口 ⇒ fail-closed：`replayed` 为空、`gap_from` 标注窗口首条（不静默回放半段历史）。结构化拒绝，**连接不断**。**daemon 可用**（#193 T12-T3 承接——历史缓冲回放 + 实时流单连接顺序接续）。

### RunSteer {#runsteer}
**C→H**，`seq=0`。**高优先级臂**插话：`run_id` 空 ⇒ 当前活动 run；无活动 run ⇒ **转 follow_up 排队（不报错——契约钉死）**；`text` 落 journal 带 steer 来源标注（ADR-030）。回执 [`QueueUpdated`](#queueupdated)（事件流面）。**daemon 可用**（排水消费侧随 T12）。

### RunFollowUp {#runfollowup}
**C→H**，`seq=0`。**FIFO 臂**排队：run 结束后由宿主循环以队首开启下一 run。`session_id` 空 ⇒ 宿主侧拒绝（`Error`）。回执 [`QueueUpdated`](#queueupdated)。**daemon 可用**。

### QueueClear {#queueclear}
**C→H**，`seq=0`。清空 steer/follow_up 两臂；`session_id` 空 ⇒ 全部队列。**空队列 clear 合法（幂等）**。回执 [`QueueUpdated`](#queueupdated)。**daemon 可用**。

### GetState {#getstate}
**C→H**，`seq=0`。会话元数据 + 最近 run 状态 + 两臂队列深度。不存在 ⇒ `Error(NOT_FOUND)`。应答 [`StateSnapshot`](#statesnapshot)。**daemon 可用**。

### GetMessages {#getmessages}
**C→H**，`seq=0`。journal 消息分页：`after_seq`（严格大于；0 = 从头）+ `limit`（0 ⇒ 100，上限 500，超出按 500 截断）。应答 [`MessagePage`](#messagepage)。收敛判定：`has_more=false` ⇒ 拉取完成。**daemon 可用**。

### SessionFork {#sessionfork}
**C→H**，`seq=0`。派生新会话：`upto_seq` 空 = `/clone` 全量语义；有值 = 复制**至该 seq 为止（含）**。应答 [`SessionMetaInfo`](#sessionmetainfo)（新会话）；源不存在 ⇒ `Error(NOT_FOUND)`。**与 TUI `/fork` 同库同语义**。**daemon 可用**。

### SessionTree {#sessiontree}
**C→H**，`seq=0`。journal 事件树只读投影（node 终态 + 最近 run 终态——与 TUI `/tree` 同源）。应答 [`TreeGraph`](#treegraph)。**daemon 可用**。

### SessionImport {#sessionimport}
**C→H**，`seq=0`。外部 journal 导入为新会话：`path` = **服务端可见路径**（daemon 同机语义）；`title` 空 ⇒ 缺省标题。路径不存在 ⇒ `Error(NOT_FOUND)`；解析失败 ⇒ `Error(DECODE_ERROR)`（文件级校验 fail-closed）。应答 [`SessionMetaInfo`](#sessionmetainfo)。**daemon 可用**。

### ModelSwitch {#modelswitch}
**C→H**，`seq=0`。默认模型热切换：`model` 语义与 CLI `--model` 同域（`pattern` 或 `provider/id[:thinking]`）；`provider` 可选限定（与 `--provider` 同语义，需与 `--model` 同用）。**持久化即生效**（run 间读盘 ⇒ 下一回合生效）；复验失败 ⇒ **原配置不变** + `Error`。成功应答 [`SwitchApplied`](#switchapplied)。**daemon 可用**。

### ThinkingSwitch {#thinkingswitch}
**C→H**，`seq=0`。思考档位热切换：`level ∈ off|minimal|low|medium|high|xhigh`（CLI 同域）。持久化即生效；值域外 ⇒ 原配置不变 + `Error`。成功应答 [`SwitchApplied`](#switchapplied)。**daemon 可用**。

### RunAsk {#runask}
**C→H**，`seq=0`。**ADR-033 M3 slice 2**：跨进程单轮咨询（intercom 客户端专用；`peer_session_id` = **发起方**会话 id，对端据此装载发起方历史上下文）。对端语义 = advisor 式单轮（只读、无工具、**不落对端 journal**、不耗对端 delegate 预算——OQ-16）。应答 [`AskReply`](#askreply)；对端未注入跨进程面 ⇒ `Error(UNSUPPORTED)`（旧端解码 body=None 静默丢帧——`intercom.ask` 能力门控让发起方主动拒发，语义防呆）。**TUI peer 可用**。

### RunHandover {#runhandover}
**C→H**，`seq=0`。**ADR-033 M3 slice 2**：跨进程移交（破坏性——发起方显式 confirm；`payload` = 发起方装配的 journal 尾部 50 条 + 任务摘要，OQ-20）。对端按 payload 开新 run 承接（journal 留痕 `handover.received`，origin=`intercom:handover`）；**发起方侧挂起不归档**（`/resume` 可续，OQ-17——本协议不携带发起方状态指令）。应答 [`AskReply`](#askreply)。能力门控 `intercom.handover`。**TUI peer 可用**。

## 服务端 → 客户端（30..52、120）

### HandshakeAck {#handshakeack}
**H→C**，`seq=0`。`degraded=true` ⇔ AcceptDegraded，**必须**另发一条 [`Warning`](#warning)（该连接 Ack 后的下一事件）；`capabilities` = 客户端声明 ∩ 服务端支持（排序去重）。

### HandshakeRejected {#handshakerejected}
**H→C**，`seq=0`。Reject 后**关连接**。`code ∈ {PROTOCOL_VERSION_MISMATCH, PROTOCOL_VERSION_MALFORMED, UNSUPPORTED}`（`optional` 显式存在性：`None` ⇒ 协议错误，不得按真实码处理）；`hint` 必含双方版本串。

### SessionMessageDelta {#sessionmessagedelta}
**H→C**，事件流（run 驱动后）。流式文本增量：`text` 为**增量片段非全量**；`done=true` 标记该消息结束。生产者 = run 驱动（T12）。

### ToolCallStarted {#toolcallstarted}
**H→C**，事件流。`args_json` = 模型给的原始入参 JSON（不可解析 ⇒ `null`）；**可能含路径/命令 ⇒ 日志脱敏面**。生产者 = run 驱动。

### ToolCallFinished {#toolcallfinished}
**H→C**，事件流。`result_json`（成功正文）/ `error`（失败文本）**互斥不同时重复**；`duration_ms` 核心测量墙钟毫秒。正文上限 1 MiB（超限截断并标注）。生产者 = run 驱动。

### ApprovalRequested {#approvalrequested}
**H→C**，事件流。待批动作；客户端以 [`ApprovalAnswer`](#approvalanswer) 应答。审批时序与超时见 [errors.md](errors.md#审批时序)。生产者 = run 驱动。

### RunStateChanged {#runstatechanged}
**H→C**，事件流。`status ∈ RunStatus`（PENDING/RUNNING/SUCCEEDED/FAILED/CANCELLED/SKIPPED/SUSPENDED；`UNSPECIFIED=0` 不产生）。生产者 = run 驱动。

### ArtifactCreated {#artifactcreated}
**H→C**，事件流。产物路径 + `media_type` + 字节数。生产者 = run 驱动。

### BudgetUpdated {#budgetupdated}
**H→C**，事件流。**量纲注意**：`tokens_used/tokens_limit` = **瞬时上下文占用**（比值才可读作百分比）；`input_tokens/output_tokens` = **跨轮累计计费量**（0 = 无真值 ⇒ 客户端不显示，不造数）。`cost_micros` 整数微美元。生产者 = run 驱动。

### Error {#error}
**H→C**，两面皆有：请求-响应面（失败应答，`seq=0`）与事件流面（运行期错误，`seq≥1`）。`code`（`optional`）逐值语义见 [errors.md](errors.md)；`message` 人类可读；`detail` 结构化补充。**非致命码（DECODE_ERROR/UNSUPPORTED/NOT_FOUND）之后连接继续**。

### Warning {#warning}
**H→C**，事件流。当前唯一生产者 = AcceptDegraded（必发，Ack 后下一事件）。

### NodeStarted {#nodestarted}
**H→C**，事件流。节点生命周期开始（journal 扩展，append-only）：`run_id` + `node_id`。生产者 = run 驱动。M1a 单节点。

### NodeFinished {#nodefinished}
**H→C**，事件流。节点生命周期结束；`ok=false` 按 `status` 细分 failed/cancelled/skipped。生产者 = run 驱动。M1a 单节点。

### AgentSpawned {#agentspawned}
**H→C**，事件流。**M3 起已产生**（`RunEvent::SubagentStarted` → 本消息，ADR-132）。`parent_agent_id` 空串 = 根 agent；`agent_id` = 子代理 id（`sub-N`）。

### AgentMessage {#agentmessage}
**H→C**，事件流。**M3 起已产生**（`RunEvent::SubagentProgress` → 本消息，`text` 形如 `tool:<name>`，ADR-132）。

### AgentCompleted {#agentcompleted}
**H→C**，事件流。**M3 起已产生**（`RunEvent::SubagentFinished` → 本消息，ADR-132）。`SubagentHeartbeat` **仍不上 wire**（显式跳过，有反向断言钉住）。

### QueueUpdated {#queueupdated}
**H→C**，事件流。[`RunSteer`](#runsteer)/[`RunFollowUp`](#runfollowup)/[`QueueClear`](#queueclear) 的回执：`steer_depth`/`follow_up_depth` 为**机器判定真值**；`action`（`steer|follow_up|clear`）仅诊断可读。**daemon 可用**。

### StateSnapshot {#statesnapshot}
**H→C(resp)**。[`GetState`](#getstate) 应答：`session_status ∈ {active, archived}`（未知值按 `active` 处理）；`last_run_state ∈ {queued, running, completed, cancelled, failed, interrupted}`（无 run ⇒ 空串；值域真源 = `RunState::as_str`——评审 M-C1 勘误，旧文 `succeeded` 系笔误）。两臂深度；`updated_at_ms` Unix 毫秒。**daemon 可用**。

### MessagePage {#messagepage}
**H→C(resp)**。[`GetMessages`](#getmessages) 应答：`messages` 按 journal seq 升序；`next_cursor` = 本页末条 seq（空页 ⇒ 与 `after_seq` 相同）；`has_more=false` ⇒ 拉取完成。`JournalMessage.role ∈ {user, assistant, tool, system}`。**daemon 可用**。

### SessionMetaInfo {#sessionmetainfo}
**H→C(resp)**。[`SessionCreate`](#sessioncreate)/[`SessionFork`](#sessionfork)/[`SessionImport`](#sessionimport)/[`SessionGet`](#sessionget)/[`SessionResume`](#sessionresume) 应答体（新会话/目标会话元数据）。**daemon 可用**。

### SessionMetaPage {#sessionmetapage}
**H→C(resp)**。[`SessionList`](#sessionlist) 应答体：`items` = [`SessionMetaInfo`](#sessionmetainfo) 数组；`include_archived=false` ⇒ 仅 `Active` 会话；**分页无游标**（全量返回）。**daemon 可用**（#193 T12-T1 承接）。

### EventsResumed {#eventsresumed}
**H→C(resp)**。[`EventsResume`](#eventsresume) 应答体：`replayed` = 回放事件批次（`since_seq` 之后升序；从实时流接续前先行下发）；`last_seq` = 服务端当前事件流水位（客户端后续续传起点）；`gap_from` ≠ 0 ⇒ 请求起点已滑出历史窗口的 fail-closed 标注（`replayed` 为空，`gap_from` = 窗口首条 seq——不静默回放半段历史）。**daemon 可用**（#193 T12-T3 承接）。

### TreeGraph {#treegraph}
**H→C(resp)**。[`SessionTree`](#sessiontree) 应答：`nodes` = node 终态行（`✓/✗ <node_id>`，与 TUI 渲染同构）；`last_run_event`（无 ⇒ 空串）。**daemon 可用**。

### SwitchApplied {#switchapplied}
**H→C(resp)**。热切换生效确认：`key`（`default_model`/`default_thinking_level`）+ `value` 原样；`message` 人类可读提示（**机器判定以 key/value 为准**）。**daemon 可用**。

### ArtifactsList {#artifactslist}
**C→S**。**#234**：会话产物索引查询——`session_id`；读 `<sessions_dir>/artifacts.json` 后按 `by_session` 过滤。会话不存在 ⇒ `Error(NOT_FOUND)`；空 `session_id` ⇒ `Error(DECODE_ERROR)`；**无产物 ⇒ 空列表**（不是错误）。**daemon 可用**。

### ArtifactsPage {#artifactspage}
**H→C(resp)**。**#234**：[`ArtifactsList`](#artifactslist) 应答——`artifacts` = `ArtifactEntryInfo[]`（`reference`/`session_id`/`path`（**相对 workspace**）/`hash`/`version`/`bytes`/`missing`）。`missing` 是**读取时 live 判定**（原位文件丢失或指纹不符 ⇒ true；无 driver 时不 audit，取索引里登记的值——不猜）。**daemon 可用**。

### AskReply {#askreply}
**H→C(resp)**，`seq=0`。**ADR-033 M3 slice 2**：[`RunAsk`](#runask)（成功 ⇔ 答复正文）/ [`RunHandover`](#runhandover)（成功 ⇔ 对端回执摘要）共用应答体：`ok=false` ⇔ 对端拒绝或执行失败（`answer` 携带原因文本，非 `Error` 帧——发起方三态文案消费）；`session_id` = 对端路由键原样回显（对端不落 journal，仅供发起方渲染）。**TUI peer 可用**。

## 客户端 → 服务端（102..109，#232 M2 / #233）

### ConfigGet {#configget}
**C→H**，`seq=0`。**#232 M2**：点路径读配置（`key` 如 `approval.mode`；顶层键须在 schema `known_keys` 内）。应答 [`ConfigValue`](#configvalue)。未知键 ⇒ `Error`（fail-closed，不猜）。**daemon 可用**。

### ConfigSet {#configset}
**C→H**，`seq=0`。**#232 M2**：点路径写配置（`raw_value` 与 CLI `config set <key> <value>` 完全同域）。写入前复验 + 原子落盘。应答 [`ConfigValue`](#configvalue)。非法值/未知键 ⇒ `Error`。**daemon 可用**。

### ModelsList {#modelslist}
**C→H**，`seq=0`。**#232 M2**：列出 `models.json` 登记的模型。无入参（`reserved 1..15`）。应答 [`ModelsPage`](#modelspage)。**daemon 可用**。

### SkillsList {#skillslist}
**C→H**，`seq=0`。**#232 M2**：列出发现到的 skill。无入参。应答 [`SkillsPage`](#skillspage)。**daemon 可用**。

### RolesList {#roleslist}
**C→H**，`seq=0`。**#232 M2**：列出可用角色名。无入参。应答 [`RolesPage`](#rolespage)。**daemon 可用**。

### DoctorGet {#doctorget}
**C→H**，`seq=0`。**#232 M2**：跑一次 doctor 自检。无入参。应答 [`DoctorReport`](#doctorreport)。**daemon 可用**。

### SessionRename {#sessionrename}
**C→H**，`seq=0`。**#232 M2**：改会话标题（`session_id` + `title`）。不存在 ⇒ `Error(NOT_FOUND)`。应答 [`SessionMetaInfo`](#sessionmetainfo)。**daemon 可用**。

### SessionDelete {#sessiondelete}
**C→H**，`seq=0`。**#233**：**物理删除**（不可逆，ADR-155）。三道闸：**`confirm` 非 true ⇒ `Error(DECODE_ERROR)`（零删除）**；会话不存在 ⇒ `Error(NOT_FOUND)`；有 `queued`/`running` 的 run ⇒ `Error(UNSUPPORTED)`（先停再删，**不连带取消**）。删 `sessions` 行（`runs` 级联）+ `session_bindings` 行 + journal 文件，并写 `session_tombstones` 留痕。应答 [`SessionMetaInfo`](#sessionmetainfo)（删除前的快照）。**daemon 可用**。

## 服务端 → 客户端（152..159，#232 M3 / M2）

### BackgroundTaskEvent {#backgroundtaskevent}
**H→C**，事件流。**#232 M3**（ADR-132）：后台任务**四阶段共用**一条消息，`phase ∈ {queued, started, finished, orphaned}`（未知 phase ⇒ 反投影 fail-closed）。`task_id` / `command` / `exit_code` / `reason`。**daemon 可用**。

### ReasoningDelta {#reasoningdelta}
**H→C**，事件流。**#232 M3**（ADR-132）：推理流增量（`text`）。**聚合责任在调用方**（投影器是纯函数，不做节流/合并）。**daemon 可用**。

### Compacted {#compacted}
**H→C**，事件流。**#232 M3**（ADR-132）：上下文压缩历史事件，字段同 `proto/soxbot/v1/server.proto::Compacted`——`run_id` / `est_before` / `est_after` / `kept_messages` / `compact_cost_tokens`。**daemon 可用**。

### ConfigValue {#configvalue}
**H→C(resp)**。**#232 M2**：[`ConfigGet`](#configget) / [`ConfigSet`](#configset) 的应答——`key` + `value`（生效值原样串）+ `source`（诊断用，机器判定以 `value` 为准）。**daemon 可用**。

### ModelsPage {#modelspage}
**H→C(resp)**。**#232 M2**：[`ModelsList`](#modelslist) 应答——`models` = `ModelInfo[]`（`provider`/`id`/`name`/`reasoning`/`context_window`/`max_tokens`/`is_decision`）+ `default_id` + `default_provider`。**daemon 可用**。

### SkillsPage {#skillspage}
**H→C(resp)**。**#232 M2**：[`SkillsList`](#skillslist) 应答——`skills` = `SkillInfo[]`（`id`/`name`/`source`（`official`/`community`/`user`/`workspace`/`extra`）/`path`）+ `roots`（技能根列表，诊断用；顺序 = 发现层序）。**daemon 可用**。

### RolesPage {#rolespage}
**H→C(resp)**。**#232 M2**：[`RolesList`](#roleslist) 应答——`roles`（角色名字符串数组）。**daemon 可用**。

### DoctorReport {#doctorreport}
**H→C(resp)**。**#232 M2**：[`DoctorGet`](#doctorget) 应答——`checks` = `DoctorCheck[]`（`ok`/`name`/`detail`）。**daemon 可用**。
