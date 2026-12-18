# Plan：session journal seq 竞争（异步 delegate 全链）

> 状态：**已定稿**（业主 2025-12-08 确认；台账 `docs/tasks/backlog-session-journal-seq-race.md`） ｜ 日期：2025-12-08 ｜ 来源会话事故：`~/.soxbot/sessions/3d86c49c-….jsonl` 第 4547 行 seq 断裂
> 流程：socratic-plan 产出 → 业主确认后 `to-backlog` 拆台账。

## 1. 事故与根因

- 现场会话文件第 4546/4547 行两事件 seq 均为 4545（`tool.call.finished` + `delegate.finished`），加载器按「中间行损坏」拒载（自动修复只覆盖末尾半行）。
- 根因：`SessionJournal`（`crates/core/src/session/journal.rs`）声明 **seq 会话内严格连续**（回放校验，断裂=拒载），但 `SessionStore::append_event`（`crates/core/src/session/store.rs:658`）的 journal 追加是每次 `open → 回放算 next_seq → append → drop`，**不持任何锁**（`conn: Mutex<Connection>` 只护 SQLite）。
- 触发器：`wait:false` 异步派生臂由后台 worker 线程写父会话 `delegate.finished`（run.rs），与父 Run 主线程 sink（`make_journal_sink`）并发 → 两线程各算出同一 next_seq → 重复 append。

## 2. 写入面清单（Q3A 全链梳理结论）

| # | 写入点 | 位置 | 线程 | 冲突面 |
|---|--------|------|------|--------|
| W1 | 父 Run 主环事件 sink（round/tool/advising/…） | run.rs `make_journal_sink` → `append_event` | Run 主线程 | 与 W2/W3 并发 |
| W2 | 异步单任务臂：父 `delegate.spawn_started`/`delegate.finished` + 子 `delegate.spawned` | run.rs:729/785/796 | `thread::scope` 后台 worker | **本次事故现场** |
| W3 | 批量 fanout 臂：每 worker 写父 `delegate.finished`（带 fanoutIndex） | run.rs:949–1060 | **多 worker 互相竞争** | 修 W2 后仍残留 |
| W4 | `journal_run_state` / `append_compact` / fork·import `copy_journal_lines` | store.rs | Run 主线程 | 与 W2/W3 理论并发 |

> **S2 复核（2026-12-08，随 S1 `d5f3a46` 收口）**：W1–W4 已全部收敛到 `with_journal` 路径级写锁；全仓 `SessionJournal::open` 审计确认**无旁路写路径**——剩余生产直接 open 均为纯读（`events()` / `last_mode()`：state.rs:143、tui_session.rs:1723/7538、store fork/import 源读、main.rs:1689 resume 布局修复后读），其余命中均为测试代码。W3 批量 fanout 留痕（run.rs:1055+）走 `store.append_event`，锁面内；多 worker 并发写由 S1 的 `journal_concurrency`（AC-① 混合面 + S2 fanout 形态）覆盖。

**结论**：修复必须落在 `SessionStore` 层统一串行化（W1–W4 全收敛到它），不做逐调用点补丁。

## 3. 决策记录

- **D1（Q1）= A：会话级写入锁**——`SessionStore` journal 写路径统一过锁，seq 分配与落盘原子化。弃 B（集中式单一 writer，动 runtime 事件链波及面大）、C（放弃严格连续不变量，破坏 compact `cut_seq`/`kept_from_seq` 下游）。
- **D2（Q2）= A：加载器不动**——写入器修好后断裂不应再产生；放宽加载器自修复会掩盖未来真损坏。
- **D3（Q3）= A：全链梳理**——已完成（§2）；子代理 34f7320c 启动即失败（`stopReason:"error"`）的根因排查单列 S3。

## 4. 目标 / 约束 / 验收 / 边界

- **Goal**：journal seq 竞争消除——「seq 严格连续」不变量在异步 delegate 全链下成立。
- **Constraints**：journal 文件格式与加载器校验不变；fail-open 留痕语义不变（写失败只告警）；M1a 单守护进程低并发假设保留；铁律 R1–R6 不触碰。
- **Acceptance**：
  1. 并发回归测试：N 线程并发 `append_event` 同一会话 → 重放校验 seq 严格连续（修前必红）；
  2. W3 多 worker 并发写父 journal 有测试覆盖；
  3. `scripts/classify-change.sh` 选出门禁全绿；
  4. §2 锁归属核对表随实现复核更新并留痕 fastlane。
- **Out of scope**：加载器自修复放宽；单一 writer 重构；34f7320c 失败根因的修复（仅排查，有独立 bug 另立案）。

## 5. 切片（纵切片，S1 阻塞 S2；S3 可并行）

- **S1** `SessionStore` journal 写路径统一过锁：`append_event` / `journal_run_state` / `append_compact` / fork·import 复制全覆盖 + 并发竞争回归测试。
- **S2** W3 批量 fanout 竞争点纳入 S1 锁面 + 多 worker 并发写测试。
- **S3** 34f7320c 启动即失败原因排查（只读复盘 + 结论记账）。

## 6. 风险

- 锁粒度：`SessionStore` 单一写入锁在低并发（M1a）下无瓶颈；若未来并发提高需重估（届时再议 D1-B）。
- 锁中毒（fail-open 留痕路径 panic）：锁获取失败需保持 fail-open 语义，测试覆盖。
