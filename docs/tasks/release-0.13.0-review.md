# Release 0.13.0 — 独立评审记录（MANUAL 步产出）

> **出处声明（先读这个）**：发布门 MANUAL 步要求「独立于实现者的第三方」。
> 本轮两次派发独立评审子代理（role=reviewer）均被业主取消，故本文件改由**主会话
> （即实现者本人）**按 code-review 四维清单产出。它是否满足「独立性」要求，
> **由业主在批准点裁决**——本文件不自称独立评审。
>
> 评审范围：`v0.12.4..bd90d1fd`（14 笔功能提交 + bump + ADR-099）。
> 方法：逐文件读 diff（非泛读），每条 finding 附定位；分级 B（blocker）/ M（major）/
> m（minor）/ n（nit）。

## 1. 安全绕过面

| # | 结论 | 证据 |
| --- | --- | --- |
| S-1 | **注入中和无绕过**：`neutralize` 幂等（换形后标记不再是标记）、同位置取最长、只动括号字符；唯一出口 `finalize_tool_output` 由源码级断言钉住（`registry.rs` 中 `cap_tool_output_with` 直调 = 0、三处出口恰 3） | `tools/injection.rs`；测试 `s8_registry_exits_all_use_finalize` |
| S-2 | **豁免面机械可判**：仅 `fs_read` + 代码/文档扩展名豁免（不中和但仍计数）；`bash` 通道一律中和——「bash 读 .md 也不豁免」有专测 | `is_exempt_source`；`s8_bash_output_is_neutralized_with_footnote` |
| S-3 | **出域拦截先于发送且留痕**：`scan_outbound` 命中 ⇒ `record_security` + `Err`，subject 只含 host/hash 不含原文（凭据不落 journal） | `tools/net_tools.rs` 接线；ADR-098 决定 3；`s9_ac5_security_record_truncates_subject_and_keeps_hash_only` |
| S-4 | **baseUrl scheme 校验不改既有诊断优先级**：位于 provider 构造后、`NoProviders` 前；本地例外限于回环（localhost/*.localhost/127.0.0.0-8/::1）；不可解析 fail-closed 不猜 | `provider/config.rs::validate_base_url_scheme`；`s7_scheme_check_does_not_reorder_existing_diagnostics` |
| S-5 | **重试决策接缝一致**：`ModelMismatch` 在 `decide()` 与 `is_retryable()` 两处同判不可重试——正是 AGENTS.md §7「同一事实两处答案」模式，且有相等断言钉住 | `provider/retry.rs`；`seam_is_retryable_agrees_with_decide` |

## 2. 资源泄漏

| # | 结论 | 证据 |
| --- | --- | --- |
| R-1 | **git 工具不再可挂死**：60s 超时 + stdin null + 进程组收口（复用 proc 纪律） | `tools/git_tool.rs::run_program_with_timeout`；`s5_git_timeout_returns_instead_of_hanging` |
| R-2 | **看门狗无泄漏**：`watchdog_decision` 纯函数 + 矩阵测试；user_cancel 原子旗标每秒检查；超时 TERM→KILL 对 `-PGID`（孙进程不逃逸）；`AwaitGuard` drop 保证 leave；重启预算有界（backoff 2/4/8） | `runtime/guardian_run.rs`；`watchdog_decision_matrix`、`user_cancel_is_not_restarted` |
| R-3 | **安全收集器单份**：`ApprovalStack` 委托 `self.gate`，不另持副本（无双重记账、无悬空引用） | ADR-098 决定 2；反向验证记录在 ADR-098 §验证 |

## 3. 架构越层

| # | 结论 | 证据 |
| --- | --- | --- |
| A-1 | `runtime::guardian_run` 为薄入口，复用 `core::agent::guardian` 的 backoff 单一真源；三面（daemon/attach/tui）共用同一入口 = ADR-094 的收敛目标本身 | `guardian_run.rs` 头部；ADR-094 |
| A-2 | #224 两笔各守本 crate：登记/死因在 core、呈现在 cli、journal sink 在 runtime；回放白名单同步于 `core::session::resume`，接缝双侧有测试 | `ed255728`、`96207e91` diff；`seam_journal_producers_are_all_whitelisted` |
| A-3 | journal 新 kind 全部「存结构不存渲染句」，与既有 `bg.task.finished` 判例同形 | `runtime/run.rs:477/512` 两臂 |

## 4. 回归风险

| # | 级别 | finding |
| --- | --- | --- |
| G-1 | m | `run.idleTimeoutSecs` 新默认 300s 可能误杀长任务。已登记 Release Note §6 风险 + 早期信号（journal idle 判定行）。建议发布后一周观察 |
| G-2 | m | 既有 flaky 族：libtest 下 `spawn_daemon::current_exe` 自举 ⇒ `Unrecognized option: 'p'` stderr 噪声 + 插桩运行偶发失败（fastlane L628/L827 已留痕）。**非本批引入**，但本轮实际造成发布门 TC-AC3-2 M2 下游红。建议另立 Issue 跟进，不阻塞本发布 |
| G-3 | n | 注入词表仅 11 条，词表外模板不中和——ADR-097 已登记的诚实边界，非缺陷 |

## 结论

**无 B / M 级 finding**。2 条 m（G-1 观察项、G-2 跟进建议）+ 1 条 n（已登记边界）。
就代码面而言：**APPROVE**——前提是业主对「评审出处不独立」这一点给出裁决（认可 /
改派独立评审 / 业主亲审）。