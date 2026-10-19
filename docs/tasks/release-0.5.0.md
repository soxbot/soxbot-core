# Release Note — 0.5.0（TUI 块驱动 + 输入卡顿根治 + 上下文压缩 + 后台任务 + 代码高亮）

> **状态：发布门运行中**（2026-10-20 业主批准触发）。
> 按 AGENTS.md §5「版本号在发布门递增」，发布门通过后抬升 Cargo.toml 0.4.0 → 0.5.0 + 打 tag v0.5.0。

- 版本：`0.5.0-{commit-short-hash}`（**待发布门抬升**；当前 workspace 仍为 `0.4.0`）
- 用户友好版：`0-5-0`
- Tag：`v0.5.0`（**未打**，沿用 0.4.0 惯例：业主明示时补）
- 分支：`main`（本批各 Epic 均直推 main 载体）
- 触发条件：**业主明示**（「现在离产品级发布还差多少」→「开始」）
- 日期：2026-10-20

## 1. 批次范围

```console
git log --oneline v0.4.0..HEAD   # 207 commits（含 merge；51 个非 docs/style 实质提交）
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

**新增 ADR**：ADR-031（后台任务句柄与唤醒）/ ADR-032（上下文压缩）/ ADR-033（子代理编排，proposed）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-10-20 | `bash scripts/gate.sh all` | passed=8 failed=2（unit 被 cli_entry 挂起阻塞 + coverage 同因）——当日已修复（`af413d7`），修复后重跑 |
| 2026-10-20 | `cargo test --workspace`（cli_entry 修复后，两次独立运行） | cli 260 / core 516 / runtime 175 / cli_entry 14 / shell-tui 176 全绿，合计 ~1070 tests，0 failed（bg-12: 98s / bg-14: 114s） |
| 2026-10-20 | `bash scripts/gate.sh all`（cli_entry 修复后） | 待填（bg-15 运行中） |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.5.0
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.5.0 passed= failed= not_implemented= manual= skipped=
```

（**待跑**——需先确认 unit + coverage 全绿）

**`not_implemented` 处置**（必填，二选一）：

- [ ] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | （独立于实现者的子代理 / 人） |
| 评审范围 | 自 v0.4.0 以来的 diff（安全 / 资源 / 架构偏离） |
| 结论 | |
| 产出文件 | |
| 未决 finding | （无则写"无"） |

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

- [ ] 发布门 `failed=0`
- [ ] 独立评审完成且无未决 finding
- [ ] `not_implemented` 已由业主明示接受（或本批无）
- [ ] 版本号已按规则递增并提交
- [ ] tag 已创建并推送
- [ ] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
- [ ] #166 关闭（本批根治）