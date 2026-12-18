# 0.9.0 发布门 MANUAL 独立评审报告

- 评审对象：`release/0.9.0` 分支，`v0.8.1..HEAD`（HEAD = `08c87fd1`，实际 146 commits / 162 files / +30652 −2195）
- 评审者：PR 终审子代理（独立评审，只读，未改动任何源码）
- 日期：2026-12-10
- 结论：**需修改（1 blocker，2 major，5 minor，3 nit）——有未决 finding，暂不得打 tag `v0.9.0`**

## 0. 评审方法与复核证据

- 通读 `git diff v0.8.1..HEAD` 安全敏感面：`tools/approval.rs`、`tools/blast_radius.rs`、`tools/net_tools.rs`、`provider/client.rs`、`provider/jev.rs`、`session/store.rs`、`runtime/daemon.rs`、`runtime/server.rs`、`runtime/intercom.rs`、`runtime/router.rs`、`runtime/run.rs`（审批辅助/学习边/delegate 面）、`core/price.rs`、`core/agent/admission.rs`、`core/agent/learning_edge.rs`、`cli/bootstrap.rs`、`cli/intercom.rs`、末位提交 08c87fd1 全量。
- 测试真实性抽查（本机真实执行）：
  - `cargo test --workspace` ×5：4 次全绿 **2222 passed / 0 failed**（与 Release Note §2 声称一致，数字核实为真）；1 次出现 1 例失败（见 F2）。
  - 专项复跑全绿：blast_radius 6/6、t206 4/4（六档 × Lane C 白名单）、t211 8/8（含 fail-closed/Noul 双闸）、journal_concurrency 3/3、`socket_file_guard` 2/2、`cleanup_stale_peer_sockets` 1/1、daemon SIGTERM/bootstrap TC-AC7-4 均过。
  - 机械门禁真实执行：`check-lane-c.sh` PASS、`check-capability-matrix.sh` PASS（11/0）、`check-standard-drift.sh` OK、`gate.sh ci-check` PASS、`check-contract-compat.sh` 3/0、`gate.sh locale-robust` / `standard` PASS；`check-i18n-hardcoded.py` **FAIL（rc=1）**、`--self-test` PASS（扫描器自身有效，非工具假阴性）。
- 红线机械核查：R1 ✓（无 `.github/workflows/`）；R2 ✓（146 commits 单一作者 `liangbo-odn <liangbo@onedotnet.com>`，无 Co-authored-by）；R6 部分（见 F6）。

## 1. 末位提交 08c87fd1（stale socket 自愈链路）专项复核

- `bootstrap.rs`：`NotReady → StartThenEnter` 语义对齐 lifecycle E4/E5（锁空闲自愈 bind / 锁被占走重试窗口后 `LockHeldSocketNotReady` 报错不接管）——与 daemon 侧既有自愈对称，测试同步改写且更强（不再断言报错文案，改断言路由动作）。✓
- `server.rs` `SocketFileGuard`：bind 成功即挂，覆盖 graceful 停机与 panic unwind 两臂；双 Drop 幂等；SIGKILL/断电由 lifecycle E5 兜底，链路自洽。✓（两条测试均真实执行通过）
- `intercom.rs` `cleanup_stale_peer_sockets`：仅 `runtime/tui-*.sock` 命名形态、探活不达才删、目录缺失返 0 不炸、幂等；与 `scan_peers` 同口径；清扫目录 `<root>/runtime` 与 CLI `peer_socket_path` 同根（`crates/cli/src/intercom.rs:229-233`）✓。残余理论竞态见 F9（nit）。
- `BootstrapSocketNotReady` i18n key 三语移除，仓库内 0 残留引用 ✓。
- **但本提交带入了 F1（i18n 棘轮 FAIL）与 F4（台账哈希漂移）**，见下。

## 2. 安全复核（无新增 blocker 级安全缺陷）

- **Lane C 硬拒（#206/ADR-052）**：`BlastRadiusGate` 包在 `LedgerGate` 最内层——六档（含 bypass/AutoApprove）都先过 Lane 门，`t206_ac1_lane_c_denied_in_all_modes` 真实复跑通过；拒绝入台账不静默。`bypass` 语义修正（只豁免 Lane B）已在 `/policy` 明示。✓
- **审批辅助（#211）**：`map_approval` fail-closed（choice=allow 且 noul≥阈值才 Allow，其余一律 Escalate；传输失败 ⇒ escalate_unavailable）；**建议 ≠ 决策**——裁决仍走人/既有审批策略，旁路不改变闸门判定；出域面最小化（仅 kind+text+blast radius 标签，无会话历史）✓。
- **journal 并发（#209 S1）**：路径级写锁注册表（`OnceLock` + `Box::leak` 每-路径 `Mutex`）贯通 append/load/fork/import/create；锁中毒 fail-open 降级不炸会话；`journal_concurrency` 3 条回归真实通过。锁对象为进程级泄漏（按 distinct journal 路径数有界）——可接受。✓
- **price.rs（#198）**：固定 HTTPS 端点、30s 全局超时、有界退避（500ms/2s/8s）、stale-on-error 不造数、限长读取；无 SSRF 面（URL 不可配置注入）。✓
- **decision 段（decision-model/3tier）**：装配期 fail-open（不中止会话）+ 旧 `jev` 段 load 期自动迁移；`InvalidRole` 加载期 fail-loud；契约兼容性 ADR-056 与抽查一致（`RunEvent` 只增不改、`PromptHook` 为内部面、models.json `role` 可选缺省 execution）。✓
- 未发现：注入（SQL/命令/模板/路径穿越）、硬编码密钥、越权读写、不安全反序列化、CORS/重定向面新增。

## 3. Findings

| # | 严重级别 | 文件:行 | 问题 | 证据 | 影响 | 建议 |
|---|----------|---------|------|------|------|------|
| F1 | **blocker** | `crates/runtime/src/daemon.rs:56`、`crates/runtime/src/router.rs:272`、`docs/tasks/fastlane.md:746,754` | i18n 裸中文棘轮在 HEAD 上 **FAIL**，且末位提交跳过了机械选择的门禁（R3 红线合规问题） | `python3 scripts/check-i18n-hardcoded.py` → `[FAIL] 实测 2 行 > 基线 0 行`（rc=1；`--self-test` PASS 证明扫描器有效）：①daemon.rs:56 `eprintln!("soxbot runtime: 已清扫 {swept} 个残留 TUI socket")`（08c87fd1 引入）；②router.rs:272 `format!(" 证据={}", …)`（journal 载荷，3d188722 引入）。`classify-change.sh` 对 08c87fd1 文件集机械选择 `gates=unit,coverage,ci-check,i18n`，但 fastlane:754 只记 `unit,coverage,ci-check`；fastlane:746（3d188722）记录含 i18n 而该行自引入起基线恒为 0（`scripts/i18n-baseline.txt` 本批未改）⇒ 当时不可能绿。**注意：`gate.sh all` 不含 i18n，release-gate.sh 第 2 步不会机械拦截** | 红线 R3（不得跳过/弱化门禁）+ i18n 棘轮（Epic #169 §4.2、ADR-053 同族）被突破；与 ecb9ba51「12 行裸中文误判 PASS」同类复发 | ①两处改走 `core::i18n::messages` 文案表（三语）；②补跑 i18n 门禁至绿；③fastlane:746/754 台账更正（补 i18n 结果）；④复跑 release-gate |
| F2 | major | `crates/runtime/src/daemon.rs:183-213`（`serve_forever_at_serves_then_sigterm_ok`） | 新增 SIGTERM 停机测试**不稳定**（约 1/6~1/10 概率失败） | 本机复现：隔离跑 10 轮第 6 轮 FAILED——`panicked at daemon.rs:213: serve 返回后锁必须已释放，实得 Held`；全 workspace 5 轮 1 轮失败。同因先例在案：`lock.rs` 测试 `#112-P4c` 注释明确 macOS「close fd → 立即重取偶现瞬时 Held（内核 flock 释放传播竞争，llvm-cov 下 ~1/6）」并为自身加了 `acquire_until_not_held` 有界重试；新测试未沿用该模式，裸 `try_acquire` 单发断言 | `cargo test --workspace` 非确定 ⇒ release-gate 第 1 步随机挂；生产面锁随进程退出必释（E1），非产品缺陷 | 测试侧复用 lock.rs 的有界重试助手（10×10ms 容忍瞬时态，持续 Held 仍判失败，语义不弱化） |
| F3 | major | `docs/tasks/release-0.9.0.md:3` | Release Note 头部**预记**「发布门通过（failed=0）+ 独立评审完成」，但 §3 门禁 SUMMARY 仍是「（执行后回填）」、§4/§5/§7 均待填 | 该断言在初稿 410b6b8a 即已写入（`git show 410b6b8a:docs/tasks/release-0.9.0.md`）；fastlane:753 记录的是「release-gate.sh 五步后台执行中 + 独立评审子代理进行中」——**无任何台账记录门禁已完成**；本评审（MANUAL 步）此刻才真实完成 | 文档级不实陈述（R3 邻接：门禁结果不得预记）；业主/下游据错误状态决策 | 删除/改写头部状态行，待 gate SUMMARY 真实产出后回填；§4 引用本报告 |
| F4 | minor | `docs/tasks/fastlane.md:754`；`88b1f755` | 台账漂移：①stale-socket 收口记 commit `64253b7`，实际入库哈希 `08c87fd1`（rebase 后未回写）；②`88b1f755`（门禁三项修复，改 daemon.rs）提交信息声称「fastlane 记账」，但 fastlane 无对应条目 | `git log --all --oneline | grep 64253b7` 无此提交；fastlane 全文 grep `88b1f7\|三项修复\|serve_forever_at` 零命中 | R5（本地台账=唯一真相）漂移；追溯断链 | 补一笔更正行（哈希对齐 08c87fd1）+ 为 88b1f755 补记账 |
| F5 | minor | `docs/tasks/release-0.9.0.md:17-19`、§1 | 批次统计过期：初稿记 144 commits / 155 files / +30245，HEAD 实际 146 / 162 / +30652 −2195（88b1f755、08c87fd1 未计入） | `git rev-list --count v0.8.1..HEAD`=146；`git diff --shortstat` | Release Note 数字失真 | 打 tag 前刷新 §1 与批次表（stale socket 自愈链路应作为第 16 批登记） |
| F6 | minor | Issue #2（远端） | R6：批次 #15 声称「#2 media-render spike 收尾（T7/T8）」，Issue #2 仍 OPEN（18 评论，最后为 M5b 终审合并说明） | `gh issue list --state open` → #2 OPEN | R6「做完即关」欠账；或余留范围应另立 Issue | 打 tag 前业主明示处置：以 spike 报告为终态关 #2，或把未完范围拆新 Issue |
| F7 | minor | `crates/runtime/src/run.rs:4756-4794` | 审批辅助 sidecar：每次提问 `std::thread::spawn` **分离线程**，run 结束不 join；迟到建议 push 进共享队列后无人 drain ⇒ 观测行丢失；线程数仅受交互频率约束 | 代码审读：`std::thread::spawn(move || { … q.lock().push(RunEvent::ApprovalAdvised …) })` 无 join/handle 收集 | 观测面丢行（不影响裁决）；线程生命周期可能越过 run 边界持有 Router Arc | run 收尾时对队列做末次 drain（drop 前 drain 已入队建议）；或记录 sidecar 在途计数 |
| F8 | minor（已由业主接受的残余） | `crates/core/src/tools/blast_radius.rs:108-121` | Lane C 白名单是字符串口径，脚本间接触达（如 `echo 'git push --force …' > t.sh && sh t.sh`）可绕过静态匹配 | ADR-052「已知边界：分类是字符串口径…接受面外向量不承诺」 | 难逆操作在 bypass 档仍可能经间接路径执行 | 维持业主已接受边界；S 层（#204）评估补漏项走 AC-6 流程；建议在 /policy 帮助文本明示「硬拒为模式级，非沙箱级」 |
| F9 | nit | `crates/runtime/src/intercom.rs:145-160` | `cleanup_stale_peer_sockets` 理论 TOCTOU：TUI peer「已 bind 未 accept」窗口内探活 ECONNREFUSED ⇒ 被误删 | 代码审读；但顺序上 daemon 清扫先于 daemon socket bind，而 TUI peer socket 仅在 attach（daemon socket 可达）之后创建 ⇒ 实际不可达 | 极低概率丢 intercom 消息（fail-open 面） | 可选：探活失败后延迟二次确认再删 |
| F10 | nit | `crates/core/src/agent/learning_edge.rs:343-367` | `ConstraintStore::save` 非原子写（无 tmp+rename），崩溃窗口可致 constraints.json 损坏 | 代码审读；open 失败侧已是 fail-open + warning（run.rs:5005-5013） | 学习面失效直至手工删除文件（不影响正确性） | 改 tmp+rename 原子落盘（journal 同款先例） |

### 附注（环境事实，非本批评判）
- 评审时点工作树存在 8 个未提交修改文件（`git status`：cli/main.rs、render_gallery.rs、tui_session.rs、tui_theme.rs、runtime/config.rs、run.rs、server.rs）——内容为格式化级差异，非本评审所为（本评审只读）。**打 tag 前须树净**（negative 门禁有干净树守卫，先提交或还原）。
- 覆盖率 ≥94% 声明未在本评审中重测（llvm-cov 耗时原因），以 release-gate 第 2 步产出为准——发布门执行时须真实回填。

## 4. 已核对

- [x] 设计一致性（ADR-049/052/053/054/055/056 抽查一致；契约面只增不改；无未更新文档的设计冲突）
- [x] 安全（注入/鉴权/数据安全/Web 面无新增缺陷；审批双闸 fail-closed；Lane C 六档硬拒真实复跑）
- [x] 资源与稳定性（journal 路径锁、SocketFileGuard 双臂、锁中毒 fail-open；F2/F7/F9/F10 已列）
- [x] 性能（热路径抽查无 N+1/循环 IO；price TTL+退避+stale-on-error）
- [x] 可观测性（intent-route/approval-assist/delegate.* journal 行带判定证据；Lane C 拒绝入台账）
- [x] 配置与回滚（decision 段删即回退；旧 jev 段迁移；代码级 tag 回退 v0.8.1）
- [x] 测试真实性（2222 passed 复核为真；专项抽查 8 组全绿；无空断言/改期望值造假迹象；台账/门禁真实性缺口见 F1/F4）
- [x] 红线合规（R1 ✓ / R2 ✓ / R3 **✗（F1）** / R4 部分（F4）/ R5 漂移（F4）/ R6 部分（F6））

## 5. 结论

**需修改。** 1 blocker（F1：i18n 棘轮 FAIL + 门禁机械选择被跳过，R3）未清零，2 major（F2 flaky 测试、F3 Release Note 预记门禁通过）待处置。修复路径明确且代价小（两处文案入 i18n 表 + 测试加有界重试 + 文档回填 + 台账更正）。F1–F5 处置完毕并复跑 release-gate 全绿后，本评审结论可翻转为「干净」；F6–F10 可随批或立案后置。

评分建议（供 §5）：-30（F1，门禁跳过/失效类）-5（F2）-5（F3）-4（F4/F5/F6）-3（F7–F10）≈ **53/100**，评级按 testing-gates 口径由主 Agent 落定。
