# 架构决策记录（ADR）

本目录记录**不可逆或高代价**的架构决策。每条 ADR 包含：背景、决策、理由、后果（正面/负面）、替代方案、待验证事项。

## 状态约定

| 状态 | 含义 |
| ------ | ------ |
| `accepted` | 业主已批准，可据此实现 |
| `proposed` | 已给出建议与理由，**待业主拍板**或待 spike 结论 |
| `superseded by adr-XXX` | 被后续 ADR 取代（不删除历史） |
| `rejected` | 曾评估但未采纳（保留理由，避免重复讨论） |

## 索引

| ADR | 标题 | 状态 |
| ----- | ------ | ------ |
| [adr-001](adr-001-rust-as-core-language.md) | 核心实现语言选择 Rust（放弃 C++） | accepted |
| [adr-002](adr-002-process-topology.md) | 进程拓扑：core 作为 library + daemon，单机单 runtime | accepted |
| [adr-003](adr-003-agent-abstraction-composition.md) | Agent 抽象：正交能力组合，放弃继承链 | accepted |
| [adr-004](adr-004-work-model-and-studio-projection.md) | 工作模型：Run→Node→Artifact→Approval，Studio 为投影 | accepted |
| [adr-005](adr-005-shell-contract-protocol.md) | Shell 契约：语言中立 IDL + 版本协商 + IPC | accepted |
| [adr-006](adr-006-client-layering-reuse.md) | 客户端分层策略（引擎共享，UI 原生）——**同日按 adr-013 修订** | accepted |
| [adr-007](adr-007-shared-ui-framework.md) | 共享 UI 框架选型：Compose MP vs Flutter | **rejected**（被 adr-013 取代，全文存档） |
| [adr-008](adr-008-media-engine.md) | 媒体引擎自建（ffmpeg + OS 硬编解码 + wgpu）与许可策略 | accepted |
| [adr-009](adr-009-office-document-preview.md) | 办公文档：生成 OOXML，预览走"转换后查看" | accepted |
| [adr-010](adr-010-mobile-attach-session-ownership.md) | 移动端为 attach 客户端；会话归属单一 runtime | accepted |
| [adr-011](adr-011-storage-offline-and-budget.md) | 存储、离线算力与预算策略 | accepted |
| [adr-012](adr-012-phasing-and-verification-gates.md) | 分期与验证门禁（spike 清单 + 里程碑）——**同日修订：SP7 取消、SP6 转化、SP2 由 Issue #2 取代** | accepted |
| [adr-013](adr-013-ui-strategy-native-per-platform.md) | **UI 实现策略：各平台原生（放弃共享 UI 框架）** | accepted |
| [adr-014](adr-014-concurrency-model.md) | 并发模型：多会话并存 / 会话内串行 / 多 agent 设计在实现后置 | accepted |
| [adr-015](adr-015-session-state-memory-model.md) | 会话状态内存模型：arena + 代际索引 + 历史结构共享（终选 A′） | accepted |
| [adr-016](adr-016-tool-registry-and-capability-governance.md) | **工具注册与能力治理模型**（表单一真源 / 可用集唯一函数 / 工具段随可用集裁减 / 纵深拒绝 / 角色 sidecar） | accepted |
| [adr-017](adr-017-external-deps-and-search-provider.md) | **外部依赖引入与检索 provider 抽象**（`regex` / `toml` / 未引 HTML 库 / provider trait） | accepted |
| [adr-018](adr-018-net-tool-default-and-fail-loud.md) | **能力开关的缺省值与 fail-loud 可感知性**（net 缺省启用 / 托管强制关 / 能力段注记 + `/status` 行） | accepted（决策 1–5；「外发防线」部分由 [adr-019](adr-019-net-outbound-no-approval.md) 修订） |
| [adr-019](adr-019-net-outbound-no-approval.md) | **net 外发免审批**（只读外发不设闸门；`denyDomains` 是唯一防线；`requireApproval` 可选恢复 C-2） | accepted |
| [adr-020](adr-020-capability-forms.md) | **能力扩展方向：声明式 + 既有原子操作**（补齐形态，不引内嵌脚本引擎；权限 = 声明 + 前置围栏；F-1～F-7 分档） | **proposed**（待业主批准，[#123](https://github.com/soxbot/soxbot-core/issues/123) T7） |
| [adr-022](adr-022-thinking-level-wiring.md) | **思考档位端到端接线**（七档；openai 面 `reasoning_effort` **透传** / anthropic 面预算表 + `xhigh`/`max` clamp 到 `high`；归并 `--thinking` > 角色段 > config；装不下 fail-loud） | accepted（[#126](https://github.com/soxbot/soxbot-core/issues/126)） |
| [adr-023](adr-023-tui-presentation-fidelity.md) | **TUI 呈现层 1:1 对齐 pi**（主题全表 56 token 逐字照抄 + 位级金标；footer 两行；计数段数据面 `Usage.input/output`；差异登记 D-1~D-8） | accepted（[#136](https://github.com/soxbot/soxbot-core/issues/136)） |
| [adr-021](adr-021-multimodal-content-blocks.md) | **多模态内容块**（图像作为模型输入；层归属 = `core` 而非 `protocol`；块序即语义；纯文本路径逐字节不变；零新增依赖；落盘 = 引用 + sha256） | **proposed**（待业主批准，[#125](https://github.com/soxbot/soxbot-core/issues/125) / [#129](https://github.com/soxbot/soxbot-core/issues/129)） |
| [adr-024](adr-024-tui-render-model-document-viewport.md) | **TUI 渲染模型换代**（文档 → 视口 → 帧；备用屏 + `?7l` + 同步输出；退出 dump transcript；`ctrl+o`/`ctrl+t` 改**文档级**折叠态 ⇒ 历史块可重排；缺省 2026-10-21 翻为 `fullscreen`（D-60，原 DOC-5 项兑现）；差异 D-24~D-60；DOC-2 滚动交互；**DOC-3 重排口径改为 pi `updateLayout`**） | accepted（DOC-1 [#143](https://github.com/soxbot/soxbot-core/issues/143) + DOC-2 [#144](https://github.com/soxbot/soxbot-core/issues/144) + DOC-3 [#145](https://github.com/soxbot/soxbot-core/issues/145)，Epic [#142](https://github.com/soxbot/soxbot-core/issues/142)） |

| [adr-025](adr-025-session-workspace-scope.md) | **会话语义：工作区作用域**（`sessions.cwd` = schema **v2**；`/resume`/`-c`/`-r` 缺省只看本工作区；`--all` 逃生舱；旧会话「位置未知」不回填）+ 选择器/Tab 补全口径（P2/P3） | accepted（[#149](https://github.com/soxbot/soxbot-core/issues/149) P1 已落地） |
| [adr-026](adr-026-approval-bridge-session-scope.md) | **审批桥：会话级「总是允许」+ 常驻应答通道**（`a` 跨轮保持、不再静默代拒；与 pi「不逐条问」的差异登记） | accepted |
| [adr-027](adr-027-approval-default-parity-with-pi.md) | **审批缺省姿态：对齐 pi**（`approval.mode` 三态 `auto`/`ask`/`deny-bash`，**缺省 `auto`** = 不逐条审批；`-p` 缺省同改；严格模式须显式 `--no-approve`） | accepted |
| [adr-028](adr-028-advisor-dual-model-collaboration.md) | **双模型协作第一轴：advisor 顾问工具**（主模型自主唤起更强模型做只读咨询；agent-loop 拦截 / Declined 内置模板 / rank 声明制配对 / 模型自主触发 / `active_tool_defs` 三面同源注入 / 免审批只读子会话 / `advising.finished` 独立记账；与 Claude 子代理差异表 6 条） | accepted（[#151](https://github.com/soxbot/soxbot-core/issues/151)） |
| [adr-029](adr-029-interrupt-blocking-read.md) | **中断阻塞读机制选型**：`DefaultConnector` 后追加固定空闲超时的 `Transport` 包装层（S1）——覆写 `NextTimeout.after` 为固定 `T_idle`，SO_RCVTIMEO 落 socket；实测 1.00×T_idle / 服务端侧关闭 5/5 / 零泄漏 / 零新增依赖；否 S2（线程泄漏）、S3（改动量大+新依赖） | accepted（2026-10-10 业主批准 + spike 覆盖率豁免；[#153](https://github.com/soxbot/soxbot-core/issues/153) 已关） |
| [adr-030](adr-030-context-provenance.md) | **上下文装配来源标注（provenance）**：工具输出是数据/证据而非指令；**`is_tool_output` 标记驱动**包裹边界（amended：v1 仅 Role::Tool → 扩展到 Role::User task.finished，ChatMessage 加 `is_tool_output: bool`）；TUI/journal 保持原文；不承诺安全（缓解非防住） | accepted（amended 2026-10-12 业主批准 ADR-031 New-M1；原 2026-10-11 方案 B 落地） |
| [adr-031](adr-031-background-task-wake.md) | **后台任务句柄与唤醒——`wake=task_result`**（长工具不锁回合）：独立 `bash_bg` 工具（schema 对齐 bash）/ 下一轮开始注入（**Role::User**，非重试轮）/ 纯内存句柄（run() 清理 kill+report 孤儿）/ 复用 bash 截断 / **mpsc 完成队列**（ADR-015 无锁，RefCell 范围澄清）/ Run 终止立即返回+孤儿 / **RunEvent 3 变体**；`task.finished` 适用 ADR-030 amended provenance 边界（`is_tool_output` 标记）；M1/M2/M3 三里程碑 | **accepted**（2026-10-12 业主批准；S2 终评干净；[#154](https://github.com/soxbot/soxbot-core/issues/154)） |
| [adr-032](adr-032-context-compaction.md) | **上下文压缩与预算管理**（长会话不弃）：三层触发（自动阈值 0.8 / `/compact` 手动 / 失败引导）/ **Run 边界执行**（ADR-014 串行，Run 内维持 fail-closed）/ self-summarization 六段式模板（禁工具有界输出，失败 fail-closed 不静默截断）/ 泛化 wire 合法性约束（仅防压缩边界引入新非法序列）/ **journal `Compact` 标记**（schema v2→v3 纯 JSONL，append-only 不改写）/ `load_assembled_history` 装配层 + 前缀合并（保留段首条 User）/ 工具输出统一预算（与压缩正交，M2 独立交付）/ `RunEvent::Compacted` + `/compact` `/context` 命令面 / 诚实计量（装配后口径，压缩成本不隐藏）；S2 两轮评审干净（18+8 findings 全闭环）；M1/M2/M3 三里程碑；**通往 pi 迁移的第一块硬骨头** | **accepted**（2026-10-13 业主批准；§6 七项按建议裁决） |
| [adr-033](adr-033-subagent-orchestration.md) | **子代理编排与多 Agent 协作**（subagent / intercom / 蜂群）：子代理抽象（独立 Run / 上下文隔离 / 受限工具集）/ bounded handoff（单次委派 + 并行 fanout + 流式 steer）/ intercom 本机通信（复用 #108 server）/ 蜂群模式（council + rolling fanout + mission）/ 安全治理（工具提权限制 + 并发上限 + 写隔离 + 预算硬上限）；5 开放问题（上下文继承 / 传输 / 调度 / model / pi 协议对齐）；M1–M5 五里程碑排 v0.6 | **accepted**（2026-10-13 proposed；业主 2026-11-08 裁定转 accepted，为 #173 M4 前置——M4 已落地单次委派，D2 并行/D3 intercom/D4 蜂群仍在 v0.6） |
| [adr-034](adr-034-skill-progressive-disclosure.md) | **技能渐进披露（索引 + 按需加载）**：层 4 由「SKILL.md 全文内联（10.7 KB / 39% 前缀）」改为**索引**（name/description/location）+ **专用 `skill` 工具**按需读全文（新能力组 `skill`；`location=skill:<id>` 不暴露宿主路径；内置技能直接从二进制返回）/ **不照抄 pi 的理由**（本仓 `fs` 是单根白名单沙箱 + 内置技能未落盘 ⇒ 照抄要拆安全边界 + 加物化）/ 索引来源 = YAML frontmatter（旧格式「标题 + `> **用途**：`」回落，不强迫迁移）/ **工具面与清单同源**（关了该组 ⇒ 提示语变体且如实告知无加载手段）/ 基座 v4→v5 + 重打黄金快照 / 删 `tui-design` 孤儿技能；实测层 4 −75%、前缀 −7.5 KB（27,570→20,051）；段级缓存模型与工具 schema 精简列入 backlog | **accepted**（2026-10-20 业主三裁决：专用工具 / 升 v5 / 删孤儿） |

| [adr-035](adr-035-multilingual-locale-and-prompt-english.md) | **多语言（locale 判定 + prompt 面统一英文 + `lang` 覆盖）**：判定链 `config.lang` > `LC_ALL` > `LC_MESSAGES` > `LANG` > 平台探测（macOS `AppleLocale` / Windows 用户默认 locale；Linux 不读 `/etc/locale.conf`）> `en`，值域 `zh`/`en`/`ja`，列表外回落 `en`；**prompt 只有英文一份**（不做三份平行 prompt——缓存前缀整体失效 + 文案必然漂移），多语言由基座末段 `## Language`「按用户输入语言回答」承担，`lang` 只落「无语言信号时的默认语言」；`config.lang` 写入即 fail-closed、`/settings` 显示生效值+来源；UI 文案 i18n 属第二刀另立 Issue；**顺带修** footer 上下文占用口径（D-24，业主实测 125.9%/1.0M） | **accepted**（2026-10-21 业主三裁定：A 口径修法 / 判定链认可但须覆盖 Linux·Windows / 第一刀只做 prompt 面） |
| [adr-036](adr-036-process-tree-lifecycle.md) | **进程树生命周期控制**（spawn 自成进程组 + 整组回收 + 超时不丢输出）：新增 `tools::proc`（`spawn_shell` = `process_group(0)` + `stdin(null)`；`terminate_group` = TERM→宽限→KILL；`recv_with_deadline` 永不永久阻塞）；**根因**=旧超时只杀 `sh` 而 `cargo`/`rustc` 逃逸握管道 ⇒ 前台 `join()` 永挂、后台 `wait_with_output()` 等不到 EOF ⇒ `task.finished` 永不发出（实测 `bg-7`/`bg-10`），且逃逸进程占 `target/` 构建锁形成雪崩；**P0-2** 超时分支先收尸再把已产生输出并入错误文案（旧实现 `return Err` 早于 `join` ⇒ 日志全丢）；**P0-3** 兑现 ADR-031 m3：`BgTaskRegistry` 接 `BashConfig`、超时整组终止 + `exit_code=124` + `[超时]` 标记；**P0-4** `bash`/`bash_bg` 同形补 `timeout?`（上限 3600s 收紧留痕），消除「文案说有参数、schema 没有」漂移；**P0-5** `ToolContext.cancel` 接进 20ms 轮询 ⇒ Esc 真的停子进程；**诚实边界**：只覆盖同进程组后代（`setsid` 逃逸属 M1b）、Windows 无进程组语义、P1 面（TUI 耗时显示 / `gate.sh` 的 `2>/dev/null` 与 `run-with-timeout`）另立 Issue | **accepted**（2026-10-22 业主裁定「开始 A」：P0 一片走轻轨，P1 另立） |
| [adr-037](adr-037-message-catalog-form.md) | **消息目录形态**（#169 第二刀 T1–T5 的形态决策成文化）：`enum Key` + `catalog!` 宏（三语缺一 ⇒ 穷尽 `match` 编译失败，AC-2/AC-6 由编译器保证）+ `render(lang, &[&str])` 唯一取词入口（只支持 `{}` 顺序占位符；arity 运行时 panic fail-loud，编译期无调用点检查为已知接受）；**双面分离判例**（journal/契约③/`--export` 恒 zh，人类可读面随 `lang`——`ToolError`/`RuntimeError`/`McpError`/`SessionError` 等判例族）；棘轮门禁（baseline 只许下调，self-test 反向验证要求注入样本 > baseline）；**顺带更正 ADR-035 §2.4 的 947 错误数字**（完整口径演进链 947→1285→1215→303 存档） | **accepted**（T1–T5 已实施落地，本文将其成文化） |
| [adr-038](adr-038-protocol-wire-text-extraction.md) | **协议层文案出清（T5-G）**：`Negotiation` 全结构化（`Reject` 删 `hint`、`AcceptDegraded` 的 `reason` → 双方版本串字段）；`response()`/`warning_event()` 改**收渲染闭包**、`events_resume_reply` 文案参数化、`parse_orchestration_mode` 返回结构化 `OrchestrationModeError` ⇒ protocol 裸 CJK **6 → 0**（棘轮 303 → 297）；渲染上移消费边（runtime 走 `RpcDetail` 判例 + 新键 `RpcDetailDegradedReason`/`OrchestrationModeInvalid`，loopback 对端与测试持同形本地副本），**wire 字节逐字节不变**（C-1~C-6 全绿）；zh 真源以 4 条「迁移参照常量」留协议层并按机器协议真源登记进扫描器豁免（`PROTOCOL_SENTINELS`，逐字匹配） | **accepted**（业主 2026-11-02 批准 T5-G 立项，同日落地） |
| [adr-candidate-homebrew](adr-candidate-homebrew.md) | **Homebrew 摊子评估（#178 T3，AC-4）**：四路径盘点（源码 formula / 预编译 URL / bottle / cargo-binstall）+ R1 冲突面（预编译产物构建常规靠 CI ⇒ 被禁，手工流程 ~30–60min/发版）；**建议暂缓**（当前分发面 install.sh 已达「一条命令装上」目标，brew 源码构建形态无增量价值）；重评估触发条件四条（a. 业主接受手工成本 → 路径 B；b. 放宽 R1 → C/D；c. 非开发者画像出现；d. homebrew-core 门槛达标） | **candidate（待业主裁定；实施另案）** |
| [adr-041](adr-041-orchestrator-transient-retry.md) | **编排层 transient 错误重试——语义定案与 #152 骨架确认（#179）**：盘点结论 = #152 已落地重试骨架（`is_retryable` 分类清单 / 1s-2s-4s ≤3 次 / 三触发面含 #166 text_only / 可中断退避 / `Retrying` 事件 + 契约台账 / advisor 同源），**沿用不另起炉灶**；唯一行为增量 = AC-3 耗时台账（`RunReport.retry_elapsed_ms` 退避累计实际休眠，契约在次数>0 且耗时>0 时追加耗时行；零退避 ⇒ 0 ⇒ 不写——诚实语义）；AC-7b 不放宽（半截工具调用仍不重试）；compact 摘要/分类器不纳入主环台账（各有独立失败路径）；B3 边界划清（降档换参重试 ≠ 原样重发，复用台账与退避） | **accepted**（T1 成文 + T2/T3 钉板落地，[#179](https://github.com/soxbot/soxbot-core/issues/179)） |
| [adr-042](adr-042-desktop-gui-unified-gpui.md) | **桌面 GUI 统一 gpui（修订 ADR-013 的 UI 策略）**：桌面端一份 Rust UI（gpui 0.2.x，纯静态链接零运行时）覆盖 macOS/Windows/Linux；移动端维持 ADR-013 原生；观感约束成文（gpui 自有风格统一品牌感、暗色优先、Noto Sans SC + JetBrains Mono 字体链、macOS hiddenTitleBar 顶栏自绘）；**流程 = 独立调研 → disposable spike（`spikes/gpui-gui`，V1 自绘时间线拖拽 / V2 双窗独立 / V3 中文 IME 三项实测通过 + 命中偏移修复复测）→ 独立成文呈批**；代价显式登记（pre-1.0 波动 / 无障碍与系统集成自担 / 文档薄）；待验证门禁 = 无障碍 spike（M4 立项前）+ Windows/Linux IME/HiDPI（首个跨平台构建）+ 打包/冷启动（M4 发布门指标） | **accepted**（2026-11-13 业主裁定选项 C → spike 三项通过 → 裁定选项 A 闭环；**取代 adr-013 桌面部分**） |
| [adr-043](adr-043-session-mode-switching.md) | **会话级模式切换**（`/plan` 真·模式）：M1 只做 `normal`/`plan` 两值（`/debug` `/review` 保持技能注入不升模式）；状态 = 会话内存态 + journal `Mode` 行型（v3→v4 纯加行型免 DB 迁移，ADR-032 先例）；拼接点 = **层 6 前置模式段，不进层 1–5 缓存前缀**（黄金快照零破坏）；围栏 = 工具注册表前置拦截 fail-loud（#123 F-4：约束必须在审批路径内，不靠 prompt 自觉）；bash 写面判定 = **整组禁用**（ADR-016 可用集裁减形态），否决启发式文本判定 | **proposed**（待业主批准后立 Epic） |
| [adr-044](adr-044-plan-mode-bash-allowlist.md) | **M2 — plan 模式 bash 只读白名单**：单一判定源 = 既有 `assess_bash`（ADR-031 fail-closed 白名单）+ plan 专用 flag 级否定扫描（`find -delete` / `find -exec` / `awk system(` / 重定向）双层判定；三面接线（执行面 `ModeBlocked` + 请求面描述 + prompt 文案）同 #185 形态；`/debug` `/review` 重估后**维持技能注入不升模式**；回滚可独立 revert（不动 schema/DB/快照） | **accepted**（M2 已落地：#188/#189/#190） |
| [adr-045](adr-045-codemode-sandbox-rquickjs.md) | **codemode 沙箱引擎选型——rquickjs 可行性确认（P0 spike 结论）**：P0 spike #191 按 §4.3 机械规则判定规则 1 命中（E1 异步桥接 / E2 审批面复用 / E3 输出上限 10 项确定性断言全绿）；核心技术发现 = async IIFE + `Promise::into_future()` 桥接（无需自建事件循环）；P1 分期裁剪基线登记（P1 最小形态 / P2 并行治理 / P3 模型调用）；风险登记 = 依赖审计（QuickJS-ng CVE）P1 前置 | **accepted**（spike 判定通过，P1 Epic #192 已收官——状态见 §3.5 P1 实施回填） |
| [adr-046](adr-046-session-meta-page.md) | **daemon Session\* 应答面扩帧——SessionMetaPage（Envelope.150）**：`session.list` 批量语义需 repeated 容器，新增 wire message 挂 oneof 150（批 121..149 已整批 reserved，protoc 建议 150——一并修正编号图注释「服务端应答扩展自 150 起」）；不复用 SessionMetaInfo 单帧（无游标无终止帧）/ 不做分页（量级=会话数，扩展位保留）；方向 = 服务端→客户端（旧端解码 body=None 忽略继续，fail-safe）；contract-compat L2 准入判据（同提交附本 ADR） | **accepted**（#193 T1 交付同提交） |
| [adr-047](adr-047-events-resume-replay.md) | **daemon 事件回放扩帧——EventsResumed（Envelope.151）+ EventBus 历史缓冲**：`events.resume`（断线续传）三断链一次性收口——EventBus 增容量=capacity 的历史环形缓冲（`replay_since` 回放真源）+ **fail-closed 缺口检测**（`since_seq+1 < 窗口首条` ⇒ 不回放半段历史，`gap_from` 显式标注）；扩帧 `EventsResumed`（`repeated Envelope replayed` + `last_seq` 衔接起点 + `gap_from`）挂 oneof 151；serve 循环改 `select!` 双臂（事件转发与应答共写端，顺序写无交错，回放帧先于实时帧 seq 单调衔接）；方向 = 服务端→客户端（旧端 body=None 忽略继续）；contract-compat L2 准入判据 | **accepted**（#193 T3 交付同提交） |
| [adr-048](adr-048-daemon-serve-wiring.md) | **daemon serve 生产装配（`runtime start` 进入 Run 执行核）**：`serve_until_shared_at` 穿引 `run_driver`（既有 wait-peer 面显式 `None` 语义不变）；新增 `runtime::daemon::serve_forever`（config → RunDriverHandle 装配 + RunGate/Cancel/EventBus/SteerQueue 共享面 + SIGTERM/ctrl_c 停机）；`ExclusiveLock` 移入持有——**锁保活 = daemon 存活**；CLI `runtime start` BecameDaemon 分支进 serve（此前「取锁即返回」为 T12 确认欠账）；协议零改动 | **accepted**（#194 T1 交付同提交） |
| [adr-050](adr-050-tui-layout-budget.md) | **TUI 声明式行数预算（LayoutSpec / FrameBudget）**：帧 reserved 六项散落加法（base/completions/spacer/bg/tree/hint/events）收口到 `shell-tui::layout` 唯一真源——`FRAME_BASE_LINES` + `LayoutSpec`（正文保底 4 / 状态区上限镜像 / 统计行 / 淡出 30s，M2/M3 启用前登记不改行为）+ `FrameBudget::reserved_total()` 显式求和器；`build_frame` 保持纯函数、帧输出逐字节等价（帧单测兜底）；M2–M5（统计行上移 / TaskKind::Shell / 折叠规则 / Fullscreen 同步）只动本表；contract-compat L2 准入判据（同提交附本 ADR） | **accepted**（业主批准 TUI layout 改组 M1–M5；M1 交付同提交） |
| [adr-051](adr-051-capability-registry.md) | **双面能力注册表（CapabilitySpec）与 `/cap` `/verify` 人行面（Epic #202 #203）**：`/` 命令面与模型工具面的唯一真相源 = `core::capabilities::CAPABILITIES`（I1 双面齐备 / I2 门禁同一 / I3 证据同一；`human_only=true` ⇒ 必须无工具面——防模型自提权限）；能力卡片进 prompt 层 4（`BASE_PROMPT_VERSION` 8→9，缓存前缀失效一次；卡片禁命令语法——模型看语义不报菜名）；`/verify` 无自检 ⇒ FAIL 不 SKIP（fail-closed）；矩阵脚本条件触发不进 GATES_ALL（沿用 i18n/negative 先例）；contract-compat L2 准入判据（同提交附本 ADR） | **accepted**（业主 2026-12-05 选 A 裁定两处张力后开工；M1 底座交付同提交） |

| [adr-052](adr-052-lane-c-hard-deny.md) | **Lane C 难逆操作硬拒（爆炸半径三车道门，Epic #202 #206）**：`core::tools::blast_radius` Code Node 三车道分类（A 直放 / B 需证据或审批 / C 白名单 L1–L6 硬拒），签名无模型输入（AC-7 编译期钉死）；`BlastRadiusGate` 接进 `ApprovalStack`（LedgerGate 内层——**bypass 逃不过 Lane C**）；`bypass` 语义变更 = 仅豁免 Lane B 证据要求（ADR-051 判例的 I2 门禁同一落地）；`check-lane-c.sh` 白名单唯一真相源比对 + 行为断言 + self-negative（条件触发）；`bash_assess::head_is_known` 单一判定源（未知命令位 fail-closed 归 B，不复制表）；挂点修正：立项 §3.2 的 `PreStepHook` 按轮触发拿不到命令文本 ⇒ 实际挂 `approve_bash_assessed`（bash 唯一防线） | **accepted**（业主 2026-12-05 选 A；M2 交付） |
| [adr-053](adr-053-lane-c-i18n-ratchet.md) | **Lane C 文案 i18n 化（棘轮修复）**：中文可逆性依据移入 `i18n::Key`（`BlastLaneWhy*` 族三语）；英文标签 `L1–L6` 保留为追溯锚点（check-lane-c.sh 比对 / /verify / 台账同源）；`lane_c_reason` = `<英文标签>：<中文载荷>`，语种策略单一真源（审批面恒 `Lang::Zh`）；**硬拒语义零变化**（匹配式逐字节未动、负例 0 误伤、六档行为断言通过） | **accepted**（#206 后续；形态变更留痕） |
| [adr-054](adr-054-auto-triggered-capability.md) | **学习边自动触发型能力（Epic #202 #208 M4）**：`CapabilitySpec` 新增 `auto_triggered` 字段，I1 双面判据扩展为三形态（human_only / 双面齐备 / 自动触发型：slash 验证面 + JournalTail 证据面，工具面必须缺席）；`core::agent::learning_edge` 约束库（配额 N=8 报错非截断 AC-4、连续 miss K=3 淘汰 AC-3、JSON 持久化 `~/.soxbot/constraints.json`、损坏 fail-loud）；蒸馏器为 **Code Node**（无模型参与，源无结构即丢弃 AC-4b，只从 Fail/Blocked 学习——与立案原文「accepted 后蒸馏」的偏差已登记）；注入点 = 层 6 前不计入前缀（`SegmentKind::LearnedConstraints`，ModeNotice 先例 ⇒ 黄金快照仅因能力卡片变化而非约束段）；`constraint_sink` 闭包解耦（core 不依赖存储实现）；`/verify learning_edge` 全链自检；contract-compat L2 准入判据（同提交附本 ADR） | **accepted**（业主 2026-12-06 回复「开工」；M4 交付） |
| [adr-058](adr-058-shell-tui-lang-test-lock.md) | **shell-tui 语言全局态测试锁（#214 根因①）**：`strs::LANG` 进程级静态变量被写者/读者测试并发读写且无锁（单独跑两测试 19/30 失败）；新增 `#[cfg(test)] test_lock_lang()`（取锁即复位 Zh 基线）+ 2 写者/30 读者统一持锁 + 机械守卫 `global_lang_writers_hold_lock`（剥离字符串与注释后断言 `set_lang(` 调用者必持锁，自带夹具自测与 fail-closed 路径测试）；读者面由运行时探针取事实而非静态推断；纯测试代码改动，生产契约面零变化（同提交附本 ADR 满足 L2 准入） | **accepted**（Issue #214 交付） |
| [adr-059](adr-059-lane-c-structured-match-and-confirm.md) | **Lane C 结构化匹配 + 交互档人工确认通道（#217）**：判定由整串子串匹配改为「命令位 + 参数位」（引号感知切词 `split_tokens`；只读命令 / `echo` 引用 Lane C 字面量不再误伤；补 `git push -d`；白名单 L1–L6 条目不变）；新增 `approval.laneCConfirm`（`L1`–`L6` 数组，缺省空 = 硬拒不变，非法值 fail-closed）；**仅交互档**且条目已列出时弹一次人工确认（`y` 放行本条 / `n` 拒 / `a` 拒并明示不接受会话级放行）；写该配置键的命令本身判 Lane C（只读形态不命中，不占 L 编号）；`/policy` 视图三语同步修订 | **accepted**（Issue #217 交付） |
> **#160 / #161 补记**（2026-10-13，非 ADR 级——登记于 `docs/design/product/cli-surface.md` §11.3）：TUI 块布局 padding + 块体背景色（#160，`tui_style`/`tui_theme`/`render` 层）+ 代码块语法高亮（#161，`shell-tui/src/highlight.rs` 零依赖手写 tokenizer）。`crates/shell-tui/src/lib.rs` 新增 `pub mod highlight;`（L2 契约说明：新增模块声明，不改既有契约面）。

## 参考书目（外部）

- **[从请求-响应到事件驱动：长周期 Agent 系统的内核设计](https://holon.run/zh-CN/blog/event-driven-kernel)**（holon.run，2026）
  - 命名/分类的引用源：工作状态与执行激活正交分离、等待-唤醒四分类（`wake=timer` / `task_result` / `external` / `operator_input`）、因果切片（最小上下文重入）、信任拓扑（`UNTRUSTED_DATA` vs `OPERATOR_AUTHORITY`）。
  - **采纳的**：`wake=task_result`（→ [#154](https://github.com/soxbot/soxbot-core/issues/154)）、信任拓扑（→ [adr-030](adr-030-context-provenance.md)）。
  - **登记但暂不采纳**：`wake=external` / `wake=operator_input` / WorkItem 任务账本 / 守护进程形态（产品定位为交互式代理，非数字同事）。

## 待决事项

- **ADR-006 的 L2（预览渲染路径）**：由 [Issue #2](https://github.com/soxbot/soxbot-core/issues/2) 的 spike 定案（平台原生媒体栈 vs Rust+wgpu 合成）。
- **ADR-020（已 `accepted`）的能力补齐优先级**：甲/乙/丙 三档已出（`spikes/capability-forms/evidence/matrix.md` §3），但**先做哪个须业主排序**（优先级属业主取舍，不属机械判定）；F-6（a2a）仍在丙档待裁（本 ADR 不承诺）。

## 关联文档

- 设计总览：[../README.md](../README.md)
- 标准工作流：[../../agents/workflow.md](../../agents/workflow.md)
- 测试门禁：[../../agents/testing-gates.md](../../agents/testing-gates.md)
