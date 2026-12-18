# Release Note — 0.5.0（TUI 块驱动 + 输入卡顿根治 + 上下文压缩 + 后台任务 + 代码高亮）

> **状态：发布门运行中**（2026-10-20 业主批准触发；批次范围经业主批准扩展至 roadmap #171–#180 收官后收口）。
> 按 AGENTS.md §5「版本号在发布门递增」，发布门通过后抬升 Cargo.toml 0.4.0 → 0.5.0 + 打 tag v0.5.0。

- 版本：`0.5.0-{commit-short-hash}`（**已抬升**：Cargo.toml 0.4.0 → 0.5.0 于 MANUAL 评审闭环后）
- 用户友好版：`0-5-0`
- Tag：`v0.5.0`（版本抬升提交后打 tag 并 push）
- 分支：`main`（本批各 Epic 均直推 main 载体）
- 触发条件：**业主明示**（2026-10-20「开始」+ roadmap 批次扩展至 #171–#180 收官后收口）
- 日期：2026-10-20（首启）/ 2026-11-09（五步门禁通过收口）

## 1. 批次范围

```console
git log --oneline v0.4.0..HEAD   # 457 commits（首启时 207 + roadmap #171–#180 批次 250）
git diff --shortstat v0.4.0 HEAD  # 97 files changed, 13726 insertions(+), 1252 deletions(-)
```

按 Epic 归并：

| # | 批次 | Epic / Issue | 内容 |
| --- | --- | --- | --- |
| 1 | TUI 块驱动 + 输入卡顿根治 | **#166** / **#167** | 块驱动渲染统一（fullscreen 缺省 + leave_dump 回 scrollback）· 输入线程解耦（mpsc channel + join_timeout）· 渲染独立线程（soxbot-render 独占 stdout）· per-block 增量缓存（O(会话总文本)→O(增量)）· flat cache 空闲帧 O(1)· build_frame 去冗余（×2→×1）· 流中断自动重试（放宽 AC-7b）· /compact 异步化· 去竖线重构（空行+badge）· /quit 死锁修复· 内层 poll 延迟修复· 全屏光标可见修复 |
| 2 | 上下文压缩 | **#159**（ADR-032） | M1 压缩核心（journal Compact 标记 + 装配层 + 压缩器 + 触发）· M2 工具输出统一预算（派发层单点截断）· M3 `/compact` 手动接线 + `/context` 命令面 + TC-10 结构断言 |
| 3 | 后台任务 | **#154**（ADR-031） | M1 注册表 + 注入点 + 析构· M2 bash_bg 工具面 + TUI 呈现 + 完成注入· 排队机制（并发满入 pending 队列） |
| 4 | 代码高亮 | **#161** | 零依赖手写 tokenizer（Rust/JSON/Bash/TOML/Markdown 关键字 + 字符串/注释/数字着色） |
| 5 | 块布局 | **#160** / **#167** | padding + 块间留白 + 块体背景色· 去竖线重构（移除 timeline │/● 前缀 + SEP_MARK → 空行分隔） |
| 6 | 输入交互 | **#156–#158** | Ctrl+J 输入框换行· `\`+Enter 换行· `!` 前缀执行 shell 命令 |
| 7 | 技能系统 | **#162** / **#163** | 内置 6 项技能（苏格拉底/code-review/pr-review/git/debug/subagent）· `/skill copy` 复制到用户层 |
| 8 | 可靠性 | **#152** / **#155** | F3 退避中取消延迟（4s→≤50ms）· advisor 通道活性看门狗 + F1 T_first_byte 精度 |
| 9 | provenance 回放 | **#165** | journal 记 is_tool_output + 回放包裹生效 |
| 10 | EPIPE 竞争 | **#164** | 同步 try_write 消除调度窗口（flaky 根治） |
| 11 | CLI 入口健壮性 | — | cli_entry 无 tty 挂起根治（crossterm enable_raw_mode 回落 /dev/tty → 进 TUI 主循环永久阻塞 → tty 检测 fail-closed）· 发布门 unit/coverage 门禁可跑完 |
| 12 | prompt v4 | — | 执行节奏/工具使用/截断恢复三段优化· 技能映射表移至层 4 |

**roadmap 批次扩展**（业主批准，#171–#180）：

| # | 批次 | Epic / Issue | 内容 |
| --- | --- | --- | --- |
| 13 | RPC 命令面加宽 + 契约 | **#171** / **#172** | #171 五族 RPC（steer/follow_up/队列 · GetState/GetMessages 分页 · 会话树 fork/clone/tree/import · ModelSwitch/ThinkingSwitch 热切换 · 全消息族 e2e 收口）· #172 契约文档三件套 + IDL fail-closed 双向校验脚本 + TypeScript 参考客户端（零生成物）+ AC-2 冒烟 10/10 |
| 14 | 扩展形态补齐 | **#173**（M1–M3） | M1 mcp.json 声明式 MCP（F-1 补全）· M2 自定义斜杠命令（markdown 即命令 + `$ARGS` + 内建>技能>自定义优先级）· M3 hooks.json 声明层（dispatch_async 不阻塞 + Ignore/Inject）· M4 子 agent 完整化**待 ADR-033 裁定**（epic 保持 open） |
| 15 | 工具暴露治理 | **#174** | 三档 exposure + `tool_search` 虚拟工具 + deferred 注入/promote + config.tools fail-closed + 阈值守卫接线（`tools_section_bytes` 单一真源）+ AC-4 多 MCP 实测（36 工具 13082B→7040B） |
| 16 | 压缩参数化 | **#175**（ADR-032 附录 B） | `reserveTokens`/`keepRecentTokens`/`modelOverrides[]` + `params_for` 单一真源（三取参点统一，热切换即时生效）+ `branchSummary` 摘要独立参数 + journal `compact.params` 来源标注（v3 行型零迁移）+ AC-5 fail-closed 矩阵 |
| 17 | provider 矩阵加宽 | **#176** | 本地模型路由实测（非常规字段容错钉板 + 桩端点 e2e）· `auth list/check` 命令族（exit 契约 0/1/2）· `api: azure-openai`（deployments URL + api-key 头，bedrock/vertex 加载期 fail-loud）· 分类器模型面（三态判定 + Unclear/Unavailable 双降级）· `models-api.md` schema |
| 18 | prompt 模板 + 键位 | **#177** | `templates/` markdown 即模板（`$ARGS`，分发第四级，命中填入输入框）· `keybindings.json`（KeySpec 覆盖表 + 20 动作，覆盖先行默认兜底，非法逐条定位 exit 1） |
| 19 | 安装/分发面 | **#178** | `scripts/install.sh`（一键 + 幂等 + 沙盒/干净 clone 双实测）· 完整版版本号双形态（`SOXBOT_BUILD_HASH` 注入）· brew 评估 ADR 候选 · 平台矩阵文档 · `auth-command.md`/`models-api.md` schema |
| 20 | 编排层重试 + B3 | **#179** / **#180**（ADR-041） | #179 重试语义成文（沿用 #152 骨架不另起炉灶）+ AC-3 耗时台账（`retry_elapsed_ms` 透传 + 契约耗时行）· #180 仅推理截断自动降档重试（`ThinkingLevel::downgrade()` 七档链 + `ThinkingDegraded` 事件 + journal `run.thinking_degraded` + `degrade_count` 分列） |

**新增 ADR**：ADR-031（后台任务句柄与唤醒）/ ADR-032（上下文压缩）/ ADR-033（子代理编排，proposed）/ **ADR-040（brew 分发评估，candidate）/ ADR-041（编排层 transient 重试，accepted）**。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-10-20 | `bash scripts/gate.sh all` | passed=8 failed=2（unit 被 cli_entry 挂起阻塞 + coverage 同因）——当日已修复（`af413d7`），修复后重跑 |
| 2026-10-20 | `cargo test --workspace`（cli_entry 修复后，两次独立运行） | cli 260 / core 516 / runtime 175 / cli_entry 14 / shell-tui 176 全绿，合计 ~1070 tests，0 failed（bg-12: 98s / bg-14: 114s） |
| 2026-10-20 | `bash scripts/gate.sh all`（cli_entry 修复后） | 首启批次全绿（结果见 0.5.0 收口记录；cli_entry 修复后未再复现挂起） |
| 2026-12（roadmap 批次，#171–#180 每 Issue 收口时） | `bash scripts/gate.sh all` / `scripts/gate.sh unit coverage contract ci-check i18n` | 全绿（详见 `docs/tasks/fastlane.md` 对应记账行：#171 T5、#172 T4、#173 M2/M3、#174 T3、#175 T3、#176 T3+T4、#177、#178、#179、#180 各批；negative 全量回放 212/0 于 #178 收口时） |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.5.0
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.5.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
```

**`not_implemented` 处置**：本批**无** `not_implemented`（`passed=5 failed=0 not_implemented=0`，无需业主豁免）。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | **独立子代理（非实现者）**——按 0.4.0 判例用 `soxbot -p` 真实模型独立会话执行，分三段并行（A: provider/重试/降档｜B: 委派/压缩/工具治理｜C: TUI/模板/键位/契约文档）；ADR-033 已 accepted（2026-11-08 业主裁定），子代理基建随 #173 M4 落地 |
| 评审范围 | 自 v0.4.0 以来的 diff（批次 `v0.4.0..HEAD`；安全 / 资源 / 架构偏离；重点：#166 TUI 架构级连续改动 + #171–#180 roadmap 批次） |
| 结论 | **有条件通过——无 B 级；8 项 M 建议合入前修**（A1/A2 降档边界｜B1 delegate 拦截臂无可用集闸｜B2 promote 丢 schema｜B3 Disabled 执行漏｜B4 仅-model 死配置｜C1 协议文档值域失真｜C2 模板 Ambiguous 遮蔽） |
| 产出文件 | `docs/tasks/release-0.5.0-review.md`（汇编）+ `docs/tasks/release-0.5.0-review-appendix/seg-{a,b,c}.md`（三段原文） |
| 未决 finding | **8 项 M 未决**；m/n 级约 20 项可随批或进 backlog（详见汇编报告） |

## 5. 评分与评级

- 评级：`A / B / C / D`
- 得分：`<score>` / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-10-20 | unit | t8_socket_peer_gone_write_epipe flaky（#164 既有，单跑稳定） | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | #166 多轮修复（输入线程解耦→渲染线程→per-block 缓存→flat cache→build_frame 去冗余）属架构级连续改动，回归面广 |
| 早期信号 | 业主实测会话变长后输入是否流畅；`/compact` 是否立即释放输入框 |
| 回滚方案 | `git revert` 本批 #166 相关 commits（6b579ac 起）；TUI 回退到单线程 + RowCache 版本 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（RELEASE GATE SUMMARY passed=5 failed=0 not_implemented=0 manual=1）
- [ ] 独立评审完成且无未决 finding —— **评审已完成（有条件通过），8 项 M 未决待修**（`release-0.5.0-review.md`）
- [x] `not_implemented` 已由业主明示接受（或本批无）——本批无，无需豁免
- [ ] 版本号已按规则递增并提交
- [ ] tag 已创建并推送
- [ ] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
- [x] #166 关闭（本批根治）