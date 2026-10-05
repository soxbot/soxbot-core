# 轻轨流水账（fastlane）

> 轻轨（A 轨）日常改动的记账载体。**每次轻轨提交追加一行**。
> 规则见 [docs/agents/templates/task-tracking.md](../agents/templates/task-tracking.md#2-流水账fastlanemd格式)。
> 一行说明不得为空；`结果` 只写 `绿` / `红`，**红则必须当场修复，不得留红行**。
> `受影响门禁` 取自 `bash scripts/classify-change.sh` 的输出。

| 日期 | commit | 说明（一行） | 受影响门禁 | 结果 |
| --- | --- | --- | --- | --- |
| 2026-09-19 | 545b3cc | 新增变更分级判定器（不可逆面单一真相源 + 四例自检） | locale-robust, ci-check | 绿 |
| 2026-09-19 | 134a169 | 新增契约兼容机械检查（四层判定 + 四例自检） | locale-robust, ci-check | 绿 |
| 2026-09-19 | 404c9e1 | 新增发布门编排（五步 + 三态判定矩阵自检） | locale-robust, ci-check | 绿 |
| 2026-09-19 | b90eea5 | 新增 appendix（教训 / 校准依据），自 workflow 与 issue-guide 迁出 | standard, ci-check | 绿 |
| 2026-09-19 | b954b07 | workflow.md 双轨重写（199 行）；修复旧文件中的失效链接 | standard, ci-check | 绿 |
| 2026-09-19 | c79aa16 | 门禁 / 角色 / 任务追踪按双轨改造 + 两种追踪载体 | standard, ci-check | 绿 |
| 2026-09-19 | 7530289 | 链接布局约定 + 标准安装布局缺陷登记 | standard, ci-check | 绿 |
| 2026-09-19 | 318dc8c | 项目 AGENTS.md 双轨登记 + R4 改写 | standard, ci-check | 绿 |
| 2026-09-19 | 28ce8ce | standard-map 纳入 appendix 两项映射 | standard | 绿 |
| 2026-09-19 | 927b3fc | tuning §4 并行与编排（自旧 workflow §4 迁入） | standard | 绿 |
| 2026-09-19 | 0fb2bf9 | 全局框架 M4/A6 + docs/tasks 索引去阶段化 | standard | 绿 |
| 2026-09-19 | 7cecb42 | 补齐既有机械断言所需的条款关键词 | standard, locale-robust | 绿 |
| 2026-09-19 | c6a88f0 | 负例断言改指条款新载体（内容未变） | locale-robust | 绿 |
| 2026-09-19 | 0641a1f | testing-gates §6 补关键词落点 | standard | 绿 |
| 2026-09-19 | dc77e92 | workflow 精简至 198 行 | standard | 绿 |
| 2026-09-19 | a867b61 | 发现项引用 #71 / #72（不留未跟踪孤儿） | standard | 绿 |
| 2026-09-19 | 4ff013a | 合并到 main（--no-ff），分支已删除 | standard, drift | 绿 |
| 2026-09-19 | 147922e | Issue #70 台账归档（done + 合并记录） | ci-check | 绿 |

### Issue #71（全量 TC 回放既有红归零）

| 日期 | 提交 | 摘要 | 受影响门禁 | 结果 |
| --- | --- | --- | --- | --- |
| 2026-09-19 | cd1f083 | 负向用例路径错位/装配缺陷归零：18 例 → 0（162/0/0） | locale-robust, ci-check | 绿 |

> **说明（避免与 Issue 台账双记）**：同一 Issue 的提交同时出现在本流水账与该 Issue 的台账：
> 本表是 **commit 粒度**的轻轨记账（受影响门禁 + 结果），`docs/tasks/issue-{ID}.md` 是
> **AC/TC/门禁**粒度的 Issue 台账。两者**粒度不同、非重复**。#70 为双轨化试点，#71 沿用同一分工。

### Issue #65（判据 1b 的 kill 序贯语义）

| 日期 | 提交 | 摘要 | 受影响门禁 | 结果 |
| --- | --- | --- | --- | --- |
| 2026-09-19 | 2efc375 | 判据 1b 的 kill 改为序贯事件（裸声明后的携带-L 赋值重新入集） | locale-robust, ci-check | 绿（但见下） |
| 2026-09-19 | 222f73b | **修 59× 性能回归**：行序判定改 lockstep 重放（41.3s → 1.04s） | locale-robust, ci-check | 绿 |
| 2026-09-19 | f3eb4b2 | TC-65-1~4 成对负例 + AC-5 边界声明 | locale-robust, ci-check | **红**（自我命中，见下） |
| 2026-09-19 | 8f514bb | **修自我命中**：TC-65 描述行改间接构造（本仓 violations 2 → 0） | locale-robust, ci-check | 绿 |

> **记一笔（两个坑）**：`2efc375` 引入 59× 性能回归（全量回放因此超时）；
> `f3eb4b2` 的**描述行**自我命中了判据 1（本仓基线变红），连带 19 个既有用例失败。
> 两者都**由全量回放当场捕获**——说明「先跑全量再谈完成」是有效的，也说明
> 轻轨的"受影响门禁"集合（`locale-robust, ci-check`）**不包含**全量负例回放，
> 故本 Issue 另外手工跑了双 locale 全量（166/0/0）。
| 2026-09-20 | 3c49095…30c0f38（合并 3896225） | T2（#74）runtime 9 模块（paths/error/config/lock/lifecycle/server/dispatch/queue/logging）+76 单测+覆盖率 95.54% | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | b8ee0d0…30170d2（合并 75b2872） | T3（#75）core/session 5 模块（model/error/journal/store/migrate）+61 单测+覆盖率 95.89%；E5/E7/迁移三态/撕裂尾全覆盖 | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | 3162639（合并 6ad8393） | T4（#76）core/prompt 4 模块（mod/builtin/discovery/assembly）+19 测试；六层装配/发现规则表写死/黄金前缀快照/能力变体 byte-identical | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | ade62fc（合并 a166926） | T5（#77）core/provider 5 模块（mod/config/error/capability/client）+39 测试；R13 fail-closed/能力校验双轨/SSE 双 api mock 全链路；新增外部依赖 ureq =3.4.2 | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | 2cdeaf2（合并 3a0f6bb） | T6（#78）core/tools 8 文件（mod/sandbox/approval/error/fs_tools/search_tools/bash_tool/registry）+60 测试；路径沙箱/审批双策略/fnmatch 引擎/§4.6 声明测试；零新依赖 | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | e2582aa（合并 faee3da） | T7（#79）shell-tui 6 文件（state/event/render/slash/backend/lib）+27 测试；7 态机/Esc 级联/排队用量旁路行/fnmatch 无关——12 斜杠命令解析；新依赖 crossterm =0.29.0 + unicode-width =0.2.2 | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | 0a68087（合并 2b2b3db） | T8（#80）core/tools/approval 扩展（InteractiveGate/ApprovalMode/LedgerGate/ApprovalStack）+ shell-tui/approval（提示渲染/键位）+10 测试；零新依赖 | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | c5a1ed5（合并 8555fab） | T9（#81）cli 5 文件（args/init/bootstrap/lib/main）+17 测试；init 幂等/白名单 7→8 边（cli→shell-tui）/runtime 子命令接 T2/诚实 exit 3；零新外部依赖 | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | c0144d1（合并 68710b8） | T12（#82）client.rs wire 补全 + agent 4 文件（events/report/run/mod）+23 测试；聚合器/双 api 工具轮 wire/取消级联/用量事件；零新依赖 | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | 2b8ec76（合并 bc3e92d） | T10（#83）agent/contract + runtime/run + cli 接线 +11 测试；契约 3 项/失败交付/-p 真执行；零新依赖 | unit, coverage, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | 49193d3（合并 69b7918） | T11（#84）measure_s4_11（首事件/吞吐/取消）+ check-ac-tc-mapping（含负例）+ gate mapping 注册（7/0/3）+ coverage.json 落盘 +6 测试；零新依赖 | unit, coverage, mapping, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | df987c5（合并 f889609） | T13（#85）smoke/e2e/perf 三 gate 落地（10/0/0）+ 30s 全样本吞吐真测（缺口=0）+ TC-F11 归位 + 走查手册 + README + conformance 目录式布局（E0583 类别消除） | unit, coverage, conformance, smoke, e2e, perf, mapping, ci-check, check-deps, locale-robust | 绿 |
| 2026-09-20 | 91cc316（合并 5f4f773） | T14（#86）SP1/SP5 实测证据落档（adr-012 v6 + adr-003/005 收口）；文档-only | conformance, standard, ci-check, mapping, check-deps | 绿 |
| 2026-09-21 | 13055af（合并 292c8ba） | #63 方案 b 语义锚（TW-2 全流程：test-acceptor B 89/100→F-1/F-3 整改复验 + pr-reviewer 干净可合并；全套负例 17→21 条基线分裂出 #87） | conformance, standard, ci-check, mapping, check-deps, locale-robust | 绿 || 2026-09-22 | 5420aaa..52eef68（合并 d09f2eb） | #87 全套负例清零 21→0 + 轻轨门禁接入方案 C（TW-1 四族修复+非恒真三件套；TW-2 GATE_ORDER 双轨口径+lessons §10 四条；验收 B 89/100，终审干净 0B/0M） | negative, classify-self-test, standard, ci-check, locale-robust, gate.sh all | 绿 |
| 2026-09-24 | 8a36ed0..5110ef4（合并 684a653） | #89 #87 遗留清尾：lessons §10.4 收窄 7 处口径（R5 同步订正 acceptance F-3 误数）+ classify self-test 第五例（5/0）+ AGENTS.md §7 negative 次序注记；零行为变更，审计面 N=1338 零漂移 | classify-self-test, standard, negative, locale-robust, ci-check, contract-compat | 绿 |
| 2026-09-25 | 6c1424b..96d74ce（合并 5a271ec） | #92 provider openai 流式解析修复（假 Done 提前收尾/同块多事件丢弃——真云批次发现的 T5 既有缺陷，真实字节回归测试）+ #91 jingyuan 网关接线对齐（openai-completions/gateway/去 /v1 尾）+ 真环境批次证据归档（smoke 五断言/e2e/401 fail-closed） | unit, coverage, conformance, negative, standard, ci-check, smoke(real), e2e(real) | 绿 |
| 2026-09-25 | f5c225c..a321431（合并 PR#96 批次） | #94 TUI 输入回路接通（行编辑+run_once 驱动+审批桥点亮 7 态）+ 排版修正（垂直截断/帧去重/同步上屏/winsize 兜底）+ 会话回环入 lib（Mock 回环测试×4）+ coverage 口径 C（IO 薄壳排除 + gate.sh JSON 同源缺陷修复）+ tui_bridge 翻译层 | unit, coverage, conformance, negative, standard, ci-check, PTY 真云冒烟 | 绿 |
| 2026-09-25 | T6 F7 慢消费者 p99 基线对照 bench（`2eb718c`）：三窗口双客户端对照（fast=AC-11 复验面·slow 停读 5s 注入）·五判据全过（发布零失败 16000/0·丢弃 4489 可观测·快面 stall p99=0ms·慢面恢复 p99=4963ms≈stall N·FIFO 保序）·机理注记（通道先占冻结⇒慢面上界=停读时长）·证据档 bench/f7-slow-consumer-p99-evidence.md·README 行·perf.sh --full 挂载 | unit✓ coverage- n/a locale-robust✓ ci-check✓ negative✓193/0 |
| 2026-09-25 | T5 流式 usage 收口（`1a58ec5`）：StreamUsage+StreamEvent::Usage 变体·openai usage 块提取（usage-only 不再空过）·anthropic Vec 化（start=input/delta=output 先于 Done·无字段⇒诚实零）·agent 记账（轮内 max-merge+跨轮 cumulative_real+finish 终局真值帧·真值优先不混算）·TC-D3-7 五测+agent 级真值断言（100+50⇒150） | unit✓ core 263/0 runtime 129/0 clippy 0·ci-check✓ locale-robust✓ |
| 2026-09-25 | T7 门禁收口（批C）：gate all 两跑——run1 9/1（unit 内 lock_is_released_after_drop 满载孤发抖动·单测隔离 3/3 过·实现纯同步 flock 无竞态面·下轮未复现）；run2 9/1（**coverage 93.79%<95% 结构性缺口**·R6 既有登记延续·T5 新增 src 行微稀释 93.96→93.79）；conformance C-1~C-6 10 PASS·smoke/perf/e2e/ci-check/standard/locale-robust/mapping 全绿 | gate all 9/1×2（R6 登记项）negative 193/0（T6 轮）五 lib 全绿 |
| 2026-09-25 | R6 扩围落地批（`3e349ac`）：批准执行→工具链三硬约束实证（stable 1.96 E0658 无 item 级排除·cfg(test) 行入分母⇒补测净零·file 级排除低占比文件增益<0.4pt）→补测六连（journal 映射臂/config sibs·警告/args --mode 双口/doctor R13·providers/tui 斜杠守卫臂）runtime 134/0 cli 47/0·coverage 93.79→93.82（+0.03）·残余 ~242 行=结构性（真机门店/终端适配器/#[ignore] 体）——两选项交业主：A keychain 扩围→94.2%+登记工具链缺口 / B 专批收尾测试 ~30-40 测 | unit✓ cli47 runtime134 clippy0 |
| 2026-09-25 | T8 专批波1-3（`3e349ac`+后续）：业主裁 B——补测 10 连（journal 映射/终态+skip 双测·config sibs/警告·args --mode 双口+mcp 错误矩阵+缺值七臂·doctor R13/providers·tui 斜杠守卫臂）·runtime 135/0 cli 49/0·coverage 93.79→**94.13**（llvm-cov clean 实测·profraw 陈影澄清）·产额法则实证=只收处女臂（walk -3 vs mcp 矩阵 -54）·余 ~0.87pt≈30-40 测（tui_session 200 单行/args 90/net_tools 68/installer 74 长尾）——波4+ 续 | unit✓ clippy0 |
| 2026-09-25 | T8 波4-5（`5427bb0`+`96efeb4`）：net_tools 处女臂矩阵（fetch 空校验+host 双臂+ddg 段语义四 continue 臂·链吸语义注记）+ tui_session 斜杠马拉松（F4 预检不触真钥匙串）+ store 武装（export 拒/成+tree 空态+import Ok·flock 先释）——core 264/0 cli 51/0 clippy0·coverage 94.17→**94.20**（clean 口径）·**冲抵率实证 86-92%**（wave5 总行 +191/未盖 -16 ⇒ 收 207 冲 191）——后续主力=扩既有测（少新行多收臂）·余 0.80pt≈15-30 测 | unit✓ |
| 2026-09-25 | T8 波6（`563b5ec`）：三簇 virgin 臂——args 扩既有测（doctor extras+TUI --mode 仅-p面+**=-形双面语义发现**：TUI 后值覆盖/-p 警告取先）+ search_tools walk 败臂 + approval net 拒入台账——cli 51/0 core 266/0 clippy0·coverage 94.20→**94.31**（+0.11 波峰·扩测杠杆生效）·余 0.69pt≈135 净行 | unit✓ |
| 2026-09-25 | T8 波7（`3965d91`）：installer 三件（parse_source 矩阵扩·derive_name .. 败臂·install_path Git 源拒·update 坏条目双臂）——runtime 136/0 clippy0·coverage 94.31→**94.38**·余 0.62pt≈120 净行（server 59/installer 余/client 32/mcp 28/approval 余 27） | unit✓ |
| 2026-09-25 | T8 波8（`cfe5d35`+`15ce115`）：server 双测（握手静默 EOF fatal 臂+首帧非 Handshake 拒绝上抛臂·socket-pair harness）+clippy unused-mut 自纠——runtime 138/0 clippy0·coverage 94.38→**94.39**（socket 测冲抵~90% 劣产——后续避 IO 沸水·回纯函数簇：mcp 452-484/client 853-857/approval notes） | unit✓ |
| 2026-09-25 | T8 波9（`fb69520`）：纯函数簇三件（mcp extract_text 矩阵·client anthropic stop/passthrough 臂·approval Interactive net AlwaysAllow 短路 Atomic 正型）——core 269/0 clippy0·coverage 94.39→**94.46**·余 0.54pt≈105 净行 | unit✓ |
| 2026-09-25 | T8 波10（`c9c02d1`）：散臂三件（client anthropic 坏 JSON Sse 拒·search walk 2000 候选早停·approval Allow 透传不记台账）——core 270/0 clippy0·coverage 94.46→**94.49**（复跑清 flake·同 T7 仪器化负载瞬态签名）·余 0.51pt≈100 净行 | unit✓ |
| 2026-09-25 | T8 波11（`9d8374c`）：mcp/store 双件（pool 未知名协议违规拒+shutdown 幂等·runs 坏 state CorruptRow runs_of 臂+洗白 Interrupted 收敛·recover 防御臂 SQL 滤后不可达诚实注记）——core 272/0 clippy0·coverage 94.49→**94.53**·余 0.47pt≈92 净行 | unit✓ |
| 2026-09-25 | T8 波12（`bb606ea`）：search/store 双件（find/glob 截断旗+无匹配·NotFound 双臂+journal 重放 RunState 全臂）——core 274/0 clippy0·coverage 94.53→**94.58**（三跑 1→2→0 lock 抖动定谳环境性·flock 压力假设）·余 0.42pt≈78 净行 | unit✓ |
| 2026-09-25 | T8 波13（`f3eafaa`）：散臂四件（config_ops load fail+set 深路·client anthropic_role/openai 臂·dispatch default/policy·mcp Display/list 防御臂）——runtime 140/0 core 276/0 clippy0·coverage 94.58→**94.72**（单波最大增幅+0.14）·lock 抖动 3/6 复发→强化隔离提案·余 0.28pt≈50 净行 | unit✓ |
| 2026-09-25 | T8 波14（`45dfb94`）：installer 失败臂双测（update Git/npm 源失败⇒✘ 行带 stderr·假 npm 坏 tgz⇒tar 解包失败）——runtime 142/0 clippy0·coverage 94.72→**94.86**（+0.14·本轮无抖动）·余 0.14pt≈26 净行 | unit✓ |
| 2026-09-28 | T8 波15（`a5912c8`）：四件（search grep 防御矩阵+glob尾星+递归·mcp null-schema+重名工具前缀冲突·dispatch dead-sink·installer @空scope+providers缺失）——runtime 144/0 core 278/0 clippy0·coverage 94.86→**94.92**·余 0.08pt≈15 净行·lock 抖动 1/2（复跑清） | unit✓ |
| 2026-09-28 | T8 波16（`b0d7b59`）：六件（server 路由回路+干净EOF+EPIPE·store runs_of 投影·client ToolCallAccumulator+SSE空行·mcp fixture 空行）——runtime 146/0 core 281/0·coverage 94.92→**94.94** | unit✓ |
| 2026-09-28 | T8 波16b（`b3660a5`）：三件（registry 余臂 fs_read/fetch/web/未知工具·build_with_mcp 前缀隔离+冲突臂防御性不可达诚实注记·approval 越界写标注）——core 284/0·coverage 94.94→**94.98** | unit✓ |
| 2026-09-28 | T8 波16c（`a844d85`）：三件（DenyBashGate 默认 impl 越界写臂·anthropic 多 system 合并·glob 尾星）——core 287/0·coverage **95.01% ✓ 达线**·gate all **10/0** | all✓ |
| 2026-09-28 | S6 批C 验收（test-acceptor 代行）：**A− 90/100** 准予 S7（代行−5·fastlane 补账−2·计数偏差−1·达线余量−1·lock 抖动−1）·gate all 复跑 10/0·1200 单测/负例 193/0·coverage 两跑 95.01% 独立复算 | accept✓ |
| 补记 | #108-T1（`651823b`）：MCP client 骨架（McpError 四面/Transport/ChildTransport/McpClient/spawn_server/TC-D3-1/2 五测）——core 255/0 | unit✓ |
| 补记 | #108-T2（`a9c3e41`）：MCP tools 桥接（McpServerConn/McpPool/前缀防撞/tool_defs/call 路由/Registry::build_with_mcp/McpFailed/进程级三测）——core 258/0 | unit✓ |
| 补记 | #108-T2（`e3099cc`）：clippy 归零（call 守卫去 mut） | clippy✓ |
| 补记 | #108-T3（`2fc9948`）：--mcp/--no-mcp 旗面+双口接线（args/build_mcp_pool/RunPrint 口/TUI 口/assemble 缝/t3 双测）——runtime 128/0 cli 44/0 | unit✓ |
| 补记 | #108-T4（`ae4a580`）：--mode json|rpc（RpcProjector 投影/frame::encode/RunMode/main 双出口/t4 双测）——runtime 129/0 cli 45/0 | unit✓ |
| 补记 | #108-T7（`689f537`）：t3_mcp_flags_matrix 测试属性复位（裸 fn 锚吞 #[test] 复发） | unit✓ |
| 2026-09-28 | S7-F4 补账：T1–T4 六笔实现提交记账缺口（pr-reviewer 0.71.0 机械核对发现·R4/R5 整改） | ledger✓ |
| 2026-09-28 | S7 清偿主体（`929286f`）：四 major——#1 MCP IO 超时 fail-closed（读线程+recv_timeout 10s·TC-D3-2 闭环·HANG 测 10.01s）#2 rpc 终态单帧 #3 rpc 前置失败 Error 帧 #4 fastlane 六笔补账·另 F5 断言实义化——core 287/0 cli 51/0 runtime 146/0 clippy0 | unit✓ |
| 2026-09-28 | S7-F6 回退（`475abb6`）：撤单测内目录预清理——共享 fixture 并行互踩实证（gate 8/2）·tempdir 化需 deps() 签名变更归批 D 登记 | revert✓ |
| 2026-09-28 | S7 覆盖率回补（`8fc48d1`）：fs_write 失败双臂（父目录为文件/写目标为目录）+ list symlink 标签 + 空目录——gate all 10/0·coverage 95.02%·commit 信息误含 mcp fixture 项（该编辑未落盘·详见次行） | coverage✓ |
| 2026-09-28 | S7-F4 真清偿（本笔）：fastlane 字面 \n 单行还原 + 三笔整改提交补账 + mcp fixture 空行 skip 臂/带 schema 透传臂真落盘——核验后放行 | ledger✓ |
| 2026-09-28 | #108 收口：S6 A− 90/100 → S7 有条件通过（4 major）→ 全清偿（MCP 超时/rpc 单帧/Error 帧/记账两轮）→ S7-r2 聚焦复审放行——gate all 10/0·coverage 95.03%·评审报告持久化验收档 | close✓ |
| 2026-09-28 | #111-D-W1 六段整合：core AssemblyConfig+role_override(--role//role 进层3·source=role:override) + runtime compose_system_prompt(过渡形)→assemble_system_prompt(assemble 单一真源·tool_groups_of 组元数据·soxbot_home 入参) + system_prompt_view(/view-prompt 数据侧公开) + t5 测试重写(六段断言)——runtime 146/0 core 288/0 clippy0 | gate:compile,clippy,unit✓ |
| 2026-09-28 | #111-D-W2 十命令接线：/new(真建会话)/resume(列表+前缀唯一切换)/status(快照)/model/thinking(config_ops set·下次启动生效明示)/settings(路径+键值)/copy(pbcopy fail-loud)/logs(三态)/compact(诚实口径:/fork 等效)/view-prompt(system_prompt_view 同源·mcp 入参入 run_tui) + 助手 8 fn + 测试 7 桩(含 fallback 臂退役/防御兜底臂)——cli 57/0 clippy0 | gate:unit,clippy✓ |
| 2026-09-28 | #111-D-W3 mcp 三小项：MCP_IO_TIMEOUT 可配置(SOXBOT_MCP_IO_TIMEOUT_MS·parse_timeout_ms 纯函数不动全局 env·≤0/非数容错回落) + extract_text 256KiB 截断上限(循环后 char-boundary 安全截断+注记·评审 #9 清) + McpPool::call O(n)→O(1)(conn_by_server 索引·conns 留 shutdown) + 测试 2 桩——core 290/0 clippy0 | gate:unit,clippy✓ |
| 2026-09-28 | #111-D-W4：Box::leak 所有权重构(AnthropicBody.system→Cow<str>·单 system 借用零分配·多 system Owned 合并——#77 预存泄漏清偿·评审 #8) + rpc e2e 帧流集成测试(cli/tests/rpc_mode_e2e.rs·2 桩：真二进制+真装配+迷你 SSE mock→stdout 帧流 protocol 解码断言 seq 单调/Budget/文本/SUCCEEDED 终态 + select 前置失败契约口径)——诊断插曲：canned 手误多 } 致 col48 坏 JSON·dbg 插桩实锤后即撤——cli 57+14+2/0 clippy0 | gate:unit,clippy✓ |
| 2026-09-28 | #111-D-W5 测试卫生 F6 真清偿：deps() 签名+tempdir 所有权随元组返回(21 调用点机械适配·路径动态注入) + t8_store_armed 改同径开库(共享 /tmp/n94-test-home 退役·预清理陈影防陈步骤删除·并行互踩根除)——cli 57/0 clippy0 | gate:unit,clippy✓ |
| 2026-09-28 | #111-D-W6 真机走查（业主选项②）：PTY 逐命令实键 /status /model /thinking /settings /logs /view-prompt /new /resume /compact 全过（10/10 证据断言·段头被 40 行屏裁属渲染窗口语义·键值/元数据段在证）+ rpc release 二进制真进程 3 帧（Budget/文本/SUCCEEDED）——WALK PASS | evidence:/tmp/pty_walk_transcript.txt |
| 2026-09-28 | #111-D-W2b 覆盖回补（gate coverage 94.48→95.00 达线·随测入账补漏波）：dispatch 十臂走查 d_wired_arms_dispatch_sweep(/status/settings/logs/copy 空回复/compact/resume 列表/model/thinking/view-prompt/set 双臂) + system_prompt_view 直打(runtime·视图段头/角色覆盖) + copy_via_cmd 参数化(true/false/不存在 三臂) + store 不可用臂群(sessions 造文件 fail-closed·6 臂) + /reload 错误臂(extra 根指文件→错误清单)——cli 61/0 runtime 147/0 clippy0 | gate:unit,coverage✓ |
| 2026-09-28 | #111 批D 收口：六波全落（W1 六段整合/W2 十命令/W3 mcp三小项/W4 Cow+rpc e2e/W5 tempdir/W2b+W6 回补与真机走查）——gate all 10/0·coverage 95.00%·D1/D2/D3 全勾 | close✓ |
| 2026-09-28 | #2-W0 前置：rpc_mode_e2e.rs 编辑器格式化（纯格式·语义零变化·本轮手动复跑 2/0 ✓） | gate:unit✓ |
| 2026-09-28 | #2-W0 T0 落地：issue-guide §1 判定树+类型表纳入 spike（七条额外要求：feature 级评审/五项必填/采数前登记/禁自判/豁免须批/终态纪律/spikes 目录）+ §7 标签 + §8 模板表 + 新增 .github/ISSUE_TEMPLATE/spike.md（五项必填骨架）+ docs/tasks/issue-2.md 台账建档（波次表 T0–T10 + 业主待确认 3 项） | gate:standard,ci-check,unit,coverage（本笔后跑） |
| 2026-09-29 | #2-W1a T1 场景固化+素材生成+核对（种子 20260929 落盘·S2 固定序列含向后×2/跨轨全覆盖·S3 25步@200ms；ffmpeg9 无 drawtext→Pillow 帧号烧录管线；实验定案 colr 原子不映射 primaries/transfer→x264 VUI 三标；3×10s 1080p60 all-intra·PCM 脉冲 k×800±1·SHA-256 台账；核对清单 24/24 全过） | gate:locale-robust✓ |
| 2026-09-29 | #2-W1b T2 harness+自校验（measure.sh warmup 丢弃+快照逐样本落盘·metrics.py M1/M3/validate 双向一致·sample_cpu.py M4 pgid 树聚合+cputime 单调包络·mock_player.py 契约参考实现·README 契约与口径登记；负核数根因=sh 包裹层瞬态成员→exec+包络双修；自校验 17/17 含故意破坏→FAIL 捕获） | gate:locale-robust✓ |
| 2026-09-29 | #2-W2a（`3acdc34`）：S1 口径修正（采数前重登记）——expected_counted 3585→3595（boundary 15→5·原登记逐轨接缝×单流基数混算致完美播放器负掉帧率·MR-1.9 实现前钉死合成流行语义）+ frames.csv 行语义/W2 实现约定登记（窗口 1920×1080·S1=2×2 网格·呈现回调语义·注入双模）——S2/S3 序列零变化·阈值不动 | gate:ci-check✓ |
| 2026-09-29 | #2-W2b T3（`2f6b332`）：路径(i) AVFoundation+Metal——AVComposition 锁步+CVDisplayLink/渲染线程分离+decode-ahead+present(at:) 网格+handler 丢失去死锁+cgevent 双注入+colorspace 证据；实测 3600tick@60Hz·boundary=5·S2 10跳·S3 25步·m1_drop=1.22%（latch 缺口 1-3% 如实登记·T6 受控复核）·m4=0.109核/132MB·m3=108.4ms | gate:ci-check✓ |
| 2026-09-29 | #2-W2c T4（`d7f5867`）：路径(ii) Rust+wgpu→原生 surface 嵌入——MR-1.11 栈全通（ffmpeg9+VT 硬解 C shim→CVPixelBuffer 420v→IOSurface→objc2-metal MTLTexture→wgpu-hal 零拷贝→CAMetalLayer·宿主薄胶水）+ cpal 主时钟 + WGSL 709 与(i)同数学 + 循环语义 + cgevent 双注入 + resize FFI——实测 S1 counted=3595 精中 M1=0.0%·S2 10跳·S3 中位 16.8ms·零拷贝探针 100/100 | gate:ci-check✓ |
| 2026-09-29 | #2-W3 T5（test-acceptor `ef4c6176`）：场景一致性核对 C 级 49/100——10 findings（F1/F2 High·F3-F6 Med·F7-F10 Low）·9/12 项过；处置：F1/F2/F3/F5 修·F4 登记分歧·F6 回滚未提交基线·F7-F10 入 T8 报告 | gate:ci-check✓ |
| 2026-09-29 | #2-W3.5 修正迭代（`2e3610e`）：F1 S1 合成末端钳制（loops×seg，越界帧不计·boundary=5 复验精中）+ F2 seeks.jsonl 契约 JSON 行（10 行复验）+ F3 择屏 1920×1080 强制 + F5 colorspace sRGB/drawable/backing_scale 字段 + on_screen 自报周期 window.json + occlusion_check 门禁（CGWindowList+自报双判据）+ canJoinAllSpaces（Occluded 零呈现实证后加）+ decode_probe 类型修正 | gate:ci-check✓ |
| 2026-09-29 | #2-W3 T7（`2e3610e`）：M5a 胶水 288/800 行达标（host 246 + ffi.rs 42；engine_ffi.c 240 登记排除·构成入 issue-2.md T7 记录节）+ M5b 风险清单 6 条草案（**待业主终审**） | gate:ci-check✓ |
| 2026-09-29 | #112 epic(polish-cli) 立案：业主实测四缺陷（F1 提示词无回显/F2 切换要退出重进/F3 排队内容不显示/F4 纯 ASCII 无色）——业主裁决两原则：新开 Epic（不重开 #111）+ 所有切换立即生效（「下次启动生效」语义全仓退役）；波次 P0 ANSI 样式基建→P1 热切换基建（并行）→P2 回显/P3 排队预览→P4 业主终验；验收口径修正：工程评级=准入非完成，业主实测=唯一裁判 | issue:112 |
| 2026-09-29 | 事故留痕：#112 立案轮误判 create 未成功（输出核读不严）→ 重复建 #113 → 已关 not planned 留痕 duplicate；教训：gh issue create 的 URL 输出即成功凭证，台账回填前必核 issue list 实态 | R6✓ |
| 2026-09-29 | #112-P0 样式系统基建（`87a4259`）：tui_style.rs 五类角色→ANSI（User 1;36/Assistant 1;32/Thinking 2;35/ToolOk 1;34/ToolErr 1;31）+ badge 色块 + wrap_stream_push 块级流式着色（块首开码/块间闭旧开新/delta 不加码防色码雨）+ 默认关闭非 TTY 降级零回退 + main.rs IsTerminal+NO_COLOR 探测 + F4 附带：ReasoningDelta/ToolFinished Ignored→渲染臂（thinking 流/工具成败行）——79/0（lib 63=61+快照 2）·clippy 0（core must_use pre-existing 另册）·coverage 门 PASS·rustfmt 全文件搅动已回退（46 行语义 diff） | gate:unit,coverage✓ |
| 2026-09-29 | #112-P1 热切换基建：main.rs runner 每轮重读盘上 config.json（方案 G·单一真源·与 role 重载同构·25 测试点零签名扰动）+ config_set_key 热生效（盘写+重读+Arc 重绑·已生效回显·失败 fail-loud 降级）+ /status/状态栏 provider_model 活值化（TuiInfo 冻结面退役）——「下次启动生效」全仓退役 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P2+P3 用户回显+排队预览：idle/入队双臂 ❯ 回显（User 粗青）+ 入队位次内容 + /runs 逐条预览（queue_preview_lines 纯函数 24 字截断）——纯函数直测修复 coverage 95.01% 回线（插测 /runs 排队态被当任务入队的时序教训：运行中斜杠入队既定设计） | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P4 业主实测回流双修复：P4a 渲染层 SGR 感知（truncate/pad 剥码宽·不劈序列·保尾码——真 TTY 撕裂吞字＝「无反馈」根因；此前测试全在降级态、启用分支零覆盖为漏网根源）+ P4b 运行中斜杠分级即时处理（Runs/Model/Thinking/Settings/Logs/Cancel 即时；会话类回落排队）+ 队满拒绝测试（#99 臂首次覆盖）+ t8 马拉松扩容——coverage 95.00% 回线 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P4c 流式可见性：build_frame 列方向截头＝「无流式输出」根因（delta 无换行→超宽单行→新内容恒在截断点后）——tail_slice 仅末行尾随切片（SGR 感知）+ tui_style close() 块断行（换行+复位·降级保留断行）+ open_block 去块内复位；配套 lock 测试瞬时 Held 重试（macOS close→重取竞争 ~1/6 flake）+ 3 处分支探针——coverage 95.02% 回线 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P4d 动态指示：status_line 此前定义/测试但从未接进 build_frame（恒显「工具: 待命」）——状态区改「转轮+状态行+工具段」组合，运行态 10 帧 braille 转轮每帧推进 + 2s 无事件占位提示「⏳ 已提交，正在连接模型」（无网络不再静默；失败原因经交付契约已有链路入流） | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P4e 未知模型卡死根修：runtime 层前置失败（模型选择/会话索引等）从不发 Finished ⇒ TUI 永久 Thinking+contract 不入流（存量缺陷·非本 Epic 引入）——runner 出口 run_round_with_backfill 恰一次兜底补发终态帧 + /model 前移校验 models.json 当场拒绝 + lock 测试瞬时态重试——coverage 95.03% 回线 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P5a pi-agent 配色档 1：okhsl.rs（Ottosson OKLab/OKHSL Rust 移植，与 pi-tui 逐常量位级一致）+ tui_theme.rs（dark/light 烘焙 9 token + RwLock<Arc> 热替换 + truecolor/256/16 降级链 + 自定义 themes/<name>.json）——**顺带修复 P4e 误删 set_enabled 生产接线的回归**（TUI 自 054f040 起一直降级纯文本） | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P5b pi-agent 配色档 2：config.theme 可选键（schema+known_keys）+ /theme 命令（27→28）双臂热切换（运行中拦截臂+idle 臂）+ 启动 init(config.theme) 持久化闭环 + settings 面显示；并行互踩根除（theme 测试不动全局开关） | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P5c pi-agent 配色档 3：system 主题——OSC 10/11/4+DA1 查询（rustix 安全读，forbid-unsafe 合规）+ pi system-theme.js 生成器子集移植（FAMILIES/LEVELS 照抄 + WCAG 明暗判定 + 100ms 窗口 fail-soft 探针暗底）——三档全落：dark/light 双烘焙 + /theme 热切换持久化 + system 动态生成 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6a TUI inline 重锚：弃备用屏（alt screen 禁原生 scrollback＝历史不可回看根因），commit/活动区重绘协议 + 行水位机制（committed_slice/pending_tail，\n 计数语义修幻影行/漂移双根因）；修旧测试 bottom_status_block 语义——业主实测问题 1 修复 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6b TUI 真光标+行编辑：MARKER（APC）硬件光标定位（IME 跟随）+ LineEditor（插入位/方向/历史环，CJK 不劈）+ 假块光标退役 + APC 零宽补齐——业主实测问题 2 修复 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6c TUI markdown 渲染：块级解析+行内 span+SGR 感知硬换行（零依赖纯函数）+ commit 结构行渲染口径（prose 原样/着色行跳过）——业主实测问题 3 修复 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6d TUI 状态栏 token 着色：StatusColors 四段（state/label/value/warn，token_sgr 直通主题降级链）——业主实测问题 4 修复；P6 四波全落 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6e 滚动协议热修：paint 行尾去 \r\n（每帧净滚 1 行=残影首恶）+ erase_active 恰 A 行（多抹 1 行吃历史）+ erase_rows 抹旧区顶部（残影位置修对）+ active_top 纯函数+滚动数学测试 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6e2 行内标记补漏（列表项/prose 成对 ** 与 \` 渲染）+ token_sgr Ansi16 16 色降级（状态栏全裸半根因）+ 三档矩阵测试 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6f 流式折行（pending 软折行，长行不再裁成一行）+ 行内色态自包含（reinject 逐行补码；commit 分批写色态断链根因）+ markdown 剥码渲染套色 + system 主题 user 前景修正（原赋面板底色致用户行不可见）+ 16 色提对比 | gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6g 修 OSC 查询阻塞读致启动挂死（drain_osc 直读 stdin 阻塞=业主「报错/退出」根因；改 poll 探就绪）+ 迟到应答三处排干（main 宽限/poll_key 吞/leave 排）| gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6h 输入行 OSC 污染根治：事件层吞除状态机（Alt+] 起始/ST·BEL·预算耗尽终止）+ drain_osc 真非阻塞（ioctl_fionbio）| gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6i 回答内容不显示根治：活动区改「内容跟随」模型（commit 推进 content_row，块落活动区之上不再被下帧 draw 清掉）| gate:unit,coverage,ci-check✓ |
| 2026-09-29 | #112-P6jkl 富色彩区块化：用户满宽色条（蓝底白字）/ thinking 斜体 / 输出语法着色（accent 标题·绿列表符·真彩色码）| gate:unit,coverage,ci-check✓ |
| 2026-10-04 | #2-T6（`8f2498d`）：harness 基建可复现性——`build.sh`（swiftc -O 三件→bin/）+ `tcc_probe.swift` 源码入库（此前仅在 /tmp，已丢失）+ `collect_all.sh` 探针路径 `/tmp/tcc_probe`→`$ROOT/bin/tcc_probe` + 缺件 fail-loud + README 构建步骤——T6 采集不再依赖外部易失物·**待 Ghostty 授「辅助功能」后采数** | gate:locale-robust,ci-check✓ |
| 2026-10-04 | #115 工具面 v2 M1 地基（`4e18e77`）：registry 表驱动重构——`TOOL_TABLE` 单—真源派生名字/schema/分发/组归属（消除三处手写与 `M1A_TOOL_GROUPS` 硬编码）+ `TOOL_GROUP_NAMES` 组词表 + `active_tool_defs` 可用集（prompt 工具段与 `request.tools` 同源，net 禁用/角色裁减一处生效）+ `AgentLoop.role_policy` 接缝（#118 装载）；TC-AC3-4 判据修订为「同可用集 ⇒ byte-identical」（业主 2026 裁定 2） | gate:unit,coverage(95.06%),ci-check✓ |
| 2026-10-04 | #116 grep 正则（`4066f11`）：`Matcher`（字面/正则·预编译一次）+ `GrepParams.regex`（默认 false·向后兼容）+ 非法正则 `InvalidParams` fail-loud（不降级为字面）+ 表内 schema/描述更新（去「正则 → M1b」陈旧文案）；新依赖 `regex =1.13.1`（业主批准）；顺带回退 `cargo fmt` 对无关文件的改写 | gate:unit,coverage(95.09%),ci-check✓ |
| 2026-10-04 | #117 fs_read 定位读（`53e76b3`）：`ReadParams{offset,limit}`（0 基行号）+ `read_slice`——越界诚实空面 / limit 钳制 `MAX_LINES=2000` 并提示 / 所选区间仍受 256KB 字节上限 / 恒附「共 N 行·本次第 a–b 行」注记；无参数路径逐字节不变（AC-2）；表内 schema/描述/形状提示同步。顺带修存量 flaky：`lock_is_released_after_drop` 改用既有 `acquire_until_not_held`（`ab4a6c7`） | gate:unit,coverage(95.12%),ci-check✓ |
| 2026-10-04 | #118 角色工具白名单（`5c306e9`）：`roles/<name>.toml` sidecar（`tools_allow`/`tools_deny`）+ `load_role_policy`（未知组/语法错 fail-loud·缺文件=全允许）+ `ToolContext.role_policy`/`execute` 纵深守卫（`ToolErrorCode::ToolNotAllowed`）+ prompt·request·执行三处同源 + `-p`/TUI 两入口每轮重载 + `/view-prompt` 一致；新依赖 `toml =1.1.6`（parse+serde+std） | gate:unit,coverage(95.13%),ci-check✓ |
| 2026-10-04 | #119 web provider 抽象（`05e4f63`）：`SearchHit`+`SearchProvider`+`provider_for`（未知 id fail-closed 列可用）+ `DuckDuckGoHtml`（迁移+摘要）/`SearxngJson`（实例 JSON API）+ `http_get` 统一防线（fetch 与 provider 共用策略/审批/重试/限长）+ 结构化输出 + `net.search` 配置校验（未知 provider/searxng 缺 baseUrl/明文凭据拒启）+ schema/已知键；未新增 HTML 依赖 | gate:unit,coverage(95.16%),ci-check✓ |
| 2026-10-04 | #120 git 只读工具（`cf2117f`）：`git_tool.rs`——只读子命令白名单（status/diff/log/show/blame/branch）+ 每子命令开关白名单 + `Command` 数组传参（不经 shell·零注入）+ 沙箱路径校验 + 非仓库明确错误 + 输出上限截断；`branch` 不授权位置参数（会建/删分支）；写操作仍走 bash+审批；`TOOL_GROUP_NAMES` 增 git + 黄金快照同步；**流程教训**：coverage「扫描面断言」要求计入文件已被 git 跟踪 ⇒ 新增源文件须先提交再跑 coverage | gate:unit,coverage(95.12%),ci-check✓ |
| 2026-10-04 | #121 fs_patch 多文件补丁（`c654a48`）：两阶段原子——阶段 1 全量校验（沙箱 + 每 hunk 在原内容中唯一匹配 + 同文件 hunk 不重叠，任一失败即**零写入**）+ 阶段 2 临时文件+rename 落盘（权限对齐 + 失败回滚已写文件）；结构化 `edits[]` 输入；`MAX_EDITS=50` | gate:unit,coverage(95.13%),ci-check✓ |
| 2026-10-04 | #122 工具面 v2 收口（`34a8862`）：**ADR-016**（工具注册与能力治理：表单一真源/可用集唯一函数/工具段随可用集裁减/纵深拒绝/角色 sidecar）+ **ADR-017**（外部依赖与检索 provider 抽象：regex·toml 台账，未引 HTML 库）+ 索引登记 accepted + roles.md §5 组表加「实现状态」列 + cli-surface H 行 10→12 工具；**版本号未递增**（属发布门·B 轨待业主批准） | gate:ci-check✓ |
| 2026-10-05 | **修复 `finish_reason` 空串掐流**（`f0513f5`，P0 静默失败）：`parse_openai_events` 把空串也产出 `Done` ⇒ `ChatStream` 首块（content 空）即断流 ⇒ `final_text` 空却判 `Succeeded`；受控实验定位（同二进制仅改应答桩一处差异：桩 A 带 `"finish_reason":""` = deepseek 形态 ⇒ 空白；桩 B 不带 = GLM 形态 ⇒ 正常）；修：空串不产 `Done` + 回归测试钉真实网关字节形状。**非 #114 引入**（`client.rs` 末次改动早于该 Epic） | gate:unit,coverage(95.14%),ci-check✓ |
| 2026-10-05 | **net 缺省启用 + fail-loud + 托管强制关**（`0e15897`，ADR-018，业主裁定方案 A）：`NetConfig` 缺省 `enabled` false→true（core + schema 两处）——**真实防线是审批闸门（C-2）+ 域名策略**，本开关只管「可不可见」；新增 `SOXBOT_NET_ENABLED`（env > config，非法值 fail-loud）；能力段注记（**仅由配置开关决定**，角色裁剪不写）+ `/status` 联网行；`AssemblyConfig.net_enabled` + 工厂穿透；3 处既有断言改显式禁用 + 3 新测；`run.rs` 叠 ① 纵深守卫；版本号未递增（属发布门） | gate:unit,coverage(95.14%),ci-check✓ ; check-contract-compat✓ |
| 2026-10-05 | **net 外发缺省免审批（ADR-019）**：`NetConfig.requireApproval` 缺省 `false` ⇒ `http_get` 不咨询 `approve_net`（只读外发不设闸门），`denyDomains` 仍**始终**生效为唯一防线，C-2 机制保留可开关；工具描述「外发默认需审批」→「缺省免审批」（此前导致模型误报「需要你审批」）；schema/文档/ADR-018 修订块同步；新增 `adr019_net_approval_default_off` | gate:unit,coverage(95.15%),ci-check✓ |
| 2026-10-05 | **pi agent 差距对照落档 + 扩展机制选型立案**：新增 `docs/design/product/vs-pi-agent.md`（基线 pi 1.0.2 / soxbot 0.3.0；真差距 13 项 / 反超 9 项 / 内部落差「合同 ~40 参数 vs 实现 ~20」）；扩展机制三条路线（进程外协议 / 内嵌脚本 / 声明式能力）立 **Issue #123** spike（阈值待业主批准前不得采数） | gate:ci-check✓ |
| 2026-10-05 | **P0 两项立案**：#124 epic(cli) CLI 面补全（合同 ~40 参数 vs 实现 13 项；无 `--help`）+ #125 epic(input) 多模态输入（protocol 无 ImageContent / read 只读文本 / 无 @file 与 stdin；与 #2 明文划界；体积上限等开放项待业主裁定）；`vs-pi-agent.md` §5/§7 回写 | gate:ci-check✓ |
| 2026-10-05 | **#124 CLI-1 对账 + CLI-2 帮助系统**：合同 §6 机械对账（已实现 19 / 未实现 33 项，含 `--models`/`--export` 同名不同义、`--` 缺终止符）；新增 `help.rs`（6 组 20 条选项 + 6 子命令，**单一真源表**）+ `-h/--help` + 子命令帮助 + `--print`/`-v` 别名；**AC-9 防漂移断言**（扫 args.rs 非测试段旗标字面量；负例已验：注入 `--zzz-fake` ⇒ 精确失败）；UnknownFlag 文案改指向 `--help`；对账表回写 §6.1 + #124 评论（**33 项补实现 vs 改期限 待业主裁定**） | gate:unit,coverage(95.13%),ci-check✓ |
| 2026-10-05 | **#124 CLI-3 模型面（业主裁定 (a) 补实现）**：新增 `ModelFlags`/`ModelTarget`/`THINKING_LEVELS`(7 档) + `Command::ListModels`；`--provider`(单独出现 ⇒ fail-loud)/`--model <p/id[:thinking]>`(档位后缀仅在值域内才切;provider/档位冲突 ⇒ fail-loud)/`--thinking`/`--api-key`/`--models`(手写 glob 零新依赖,白名单,空清单 ⇒ fail-loud)/`--list-models`；`RunOverrides{api_key}` 穿 `run_once`+`run_once_in_session`（**TUI 面每轮重放**——否则第二轮起静默失效）；新增 `ArgsError::Invalid`（把「取值非法」与「未知参数」分开）；**修 fail-silent bug**：`--list-models --provider x` 原会静默吞掉 `--provider x`。**`--thinking` 只校验+记录+打 stderr 告警**（推理档位端到端未接线 ⇒ 立 #126，不假装生效）。实机：`--api-key sk-bogus` 在 env 有真 key 时得 **401**（覆盖优先证明）；`--list-models`/`--list-models glm`/无匹配 rc=1 均核。测试 113(+11)；coverage 95.13% | gate:unit,coverage(95.13%),ci-check✓ |
| 2026-10-05 | **#127 fix(scripts)：`classify-change.sh` 不可逆面判定 fail-open**｜根因：`case "${path}" in "${pat}")` 把 pattern **引号化** ⇒ `*` 退化为字面量 ⇒ 清单里 `crates/*/src/lib.rs` 与 `scripts/check-*.sh` **恒不命中**，`contract_check` 恒为 0 ⇒ 按 Checkpoint「若 contract_check=1 才跑契约检查」**整条契约门被静默跳过**（`GATES_ALL` 亦不含 `contract-check`，`gate all` 不兜底）。对照 `check-contract-compat.sh:94` 未加引号（正确），且**该检查器本身能正确识别 lib.rs**（`--files crates/cli/src/lib.rs` ⇒ L1 触及 + L2 FAIL）——坏的只是触发器。实证：提交 `8835504` 改了 `crates/cli/src/lib.rs` 而 `contract_check=0`。修：去掉引号（与 :102 尾随 `*` 在引号外的写法、及 check-contract-compat 口径统一）+ 登记 SC2254 豁免 + **自测补两例 glob 敏感面**（原 5 例无一覆盖 ⇒ bug 长期不可见）| gate:locale-robust,ci-check,negative✓ |
| 2026-10-05 | **#123 重写 + 文档同步（业主裁定扩展方向）**：#123 正文整体重写——原「A/B/C 三选一（进程外协议/内嵌脚本/声明式）」框架**推翻**，改为「**能力形态补齐路线图**」；业主五条需求口径（不必用 Rust / 声明式调本机 app / 权限由用户声明 + 前置围栏 / 外部能力是 prompt 子集而非 function 扩展）**原文照录**为 Issue 第一性依据。**B 路（Rhai/mlua/rquickjs 内嵌脚本）记录为被否**；**A 与 C 合并**（同家族两端：运行时握手 vs 配置声明，MCP 已把两种都演过）。核心交付改为 **F-1～F-7 覆盖矩阵**（工具/skill/自定义命令/hooks/子 agent/a2a/权限声明）+ 骨干实验（macOS 声明式调本机 app，含权限声明）+ 权限声明五维草案（目录/命令/sudo/网络/环境）。同步重写 `docs/design/product/vs-pi-agent.md` §6（原 A/B/C 表 + 「倾向 A」已删）+ §4.3 P2 行 + §7 变更记录 2 行 | gate:ci-check✓ |
| 2026-10-05 | **#123 采数前自纠（Agent 引入的事实错误）**：先前 §1.1/§6 写「MCP 在本仓已把两种都演过一遍（`mcp.json` 声明 + `McpPool` 握手）」，**`mcp.json` 系我误记、该文件不存在**（`grep -rn "mcp\.json" --include=*.rs crates/` 无命中；`ls ~/.soxbot/` 仅 `config.json`/`models.json`/`runtime.lock`/`sessions/`）。核实后：本仓 MCP **A 侧握手已落地**（`McpPool`），**C 侧文件式声明未实现**（只能 `--mcp name=path`，`crates/cli/src/main.rs:220`）；`TOOL_TABLE` 为**编译期常量**（`registry.rs:359`，13 项）⇒ **F-1 现状由「✅ 已有」下调为「🟡 半个」**。已同步修正 #123 正文（含 §4.1 矩阵、§9 变更记录）+ `vs-pi-agent.md` §6 与其变更记录 | gate:ci-check✓ |
| 2026-10-05 | **#123 T2 完成：spike 搭建 + 骨干实验 AC-1 达成**。新建 `spikes/capability-forms/`（不入 workspace，天然不计覆盖率）：① `decl/capabilities.toml` 声明文件提案（5 能力：本机 CLI `say` / 声明式调 mac app `osascript` / **沙箱外目录** `~/Documents` 读 / **网络白名单** `curl` / sudo 负例）；② `runner/capability_runner.py` 通用引擎——读声明→暴露 MCP 工具→**五维前置围栏**（exec/sudo/read_dirs+write_dirs/net/env）→执行，走 soxbot **既有** `--mcp` 通道，**workspace 零改动**；③ `harness/probe.py` 围栏探针 **8/8 全符预期**（4 allow / 4 deny）；④ `harness/e2e.sh` **真实模型端到端 AC-1 达成**（deepseek-v4.1-flash 仅凭声明读起沙箱外文件并原样返回）。**本 spike 自抓 2 缺陷**：(a) 围栏按 `expand()` 判定但执行 argv 未展开 `~`——不对称，**已修**；(b) `-p` 交付契约「① 结论」**把模型前言吞入**——**workspace 侧缺陷**，已记录、未改码、待业主定是否立案。证据：`evidence/{probe.md,e2e.md,runner.log}` | gate:locale-robust✓ ci-check✓ |
| 2026-10-05 | **#123 T3/T4/T5/T6 完成（spike 主体收口）**。**T3**：采数出 **F-1～F-7 覆盖矩阵**（`spikes/capability-forms/evidence/matrix.md`）——① 可覆盖性/② 权限可声明性/③ 成本（估）；关键取证：**F-3** 斜杠命令为编译期枚举（`shell-tui/src/slash.rs:12-45`）⇒ 用户不能加；**F-4** **事件底座已存在**（`runtime/src/dispatch.rs:87` `EventBus`、`core/src/agent/events.rs:16` `RunEvent`）⇒ 缺口只是「声明→订阅→执行」；**F-5** 更正（role = `roles/<name>.md` prompt + `roles/<name>.toml` **仅**工具组白/黑名单，**无模型覆盖、无任务交接**，`core/src/prompt/roles.rs:44-60`）。**T4**：机械分档 **甲 F-2/F-7 · 乙 F-1/F-3/F-4/F-5 · 丙 F-6（交业主）**（优先级由业主排）。**T5**：落 **ADR-020** `docs/design/decisions/adr-020-capability-forms.md`（状态 **proposed**）+ 登记 `decisions/README.md` 索引与待决事项。**T6**：回写 `vs-pi-agent.md` §6（结论段 + F-3/F-4/F-5 现状更正）+ §7 变更记录。**新发现的硬约束**：F-4 hooks 若在审批路径外执行会**绕过「审批是唯一闸门」**（`core/src/tools/mod.rs` 文档测试断言）⇒ 实现时必须复用同一围栏。**剩余**：T7 = 业主批准 ADR-020 + 丢弃 `spikes/` | gate:ci-check✓ |
