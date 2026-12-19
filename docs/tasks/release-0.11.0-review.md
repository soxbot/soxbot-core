# Release 0.11.0 独立评审报告（v0.10.0..HEAD）

> 评审者：独立子代理评审（与实现者隔离）
> 评审范围：`git diff v0.10.0..HEAD -- 'crates/*' 'scripts/*' 'Cargo.toml'`（43 文件，+8035/-1305 行）
> 评审维度：正确性 / 安全 / 资源 / 风格一致性
> 日期：2026-12-19

## 结论：**可发布**（无 blocker；3 条 major 建议发布前修复或明示接受）

## 检查过并判定无问题的面

| 面 | 判据 |
| --- | --- |
| `store.rs` 并发/SQL | `meta()`/`set_model_override()` 均持 `Mutex` 连接、参数化查询（无注入）、未知 id 返回 NotFound（fail-closed）；v2→v3 纯加列迁移链完整、全新库直接 v3 DDL、迁移测试覆盖到回滚路径 |
| `init.rs` 默认模板 | 私有关卡（jingyuan）已移除，改为 openai 官方端点；`apiKey` 仍是 `$OPENAI_API_KEY` 环境变量引用（R13 纪律保持）；`logging.rs` 脱敏未破坏（仅假密钥样本改名） |
| `memory_dream.rs` 写入面 | fail-closed 语义完整（Unavailable/Malformed ⇒ 库字节级不变，有测试钉板）；落盘顺序 = 先备份 → 写库 → 留痕，备份失败不写；`tools: []` 防递归；rewrite 受 200 字符/单行约束且不截断 |
| `run.rs` idle 看护 | 长工具宽限窗（`tool_grace_until`）修复了「600s 命令 300s 被误杀」；心跳/宽限用 Mutex 无死锁路径 |
| 帧循环资源 | `meta()` 点查替代 `get()` 全量 JSONL 回放是正确修复；`NodeClock` 终态摘表防 `started` 无限增长；事件环同文本去重防行数抖动 |
| i18n | 新增界面文案全部走 `Key::` 三语表；无裸中文界面串新增 |
| 安全注入面 | `strip_spawn_model_flag` 纯文本剥离、`validate_spawn_model` 受理即验；无命令拼接、无路径遍历新面 |

## 问题清单（无 blocker）

| # | 严重度 | 定位 | 问题 | 建议 |
| --- | --- | --- | --- | --- |
| F1 | major | `crates/cli/src/tui_session.rs:12190-12196` | 帧循环内**每帧两次**独立 SQLite 点查（`session_model_display` + `session_model_pinned`），且 `session_cell` 锁取两次。虽 µs 级，但属每帧热路径重复查询，与「git 分支探测 5s TTL 缓存」的同款轻读纪律不一致 | 每帧合并为一次 `meta()` 查询，并对 `session_cell.lock()` 取一次值复用 |
| F2 | major | `crates/core/src/agent/memory_dream.rs:556-600` | `resolve_sources` 对**每个唯一 unit 全量 `read_to_string` 整个 sessions 目录**的 JSONL；会话多/大时是 O(units × Σ文件) 的内存+IO 放大 | 按 unit 建一次性倒排索引再反查；或对 `scan_session` 结果做跨 unit 复用 |
| F3 | major | `crates/core/src/agent/run.rs:873-915` | 后台任务超时臂：完成事件未命中 `bg_task_args` 时静默跳过（无告警），超时账本可能漏记 | 完成事件未命中时记一条诊断（journal 或日志） |
| F4 | minor | `crates/core/src/session/store.rs:1195` | `set_model_override` 的 DB 错误借用 `Key::SesOpRename`（「重命名」语义错位） | 新增 `SesOpSetModel` 键 |
| F5 | minor | `crates/runtime/src/run.rs:2344-2359` | idle 宽限窗只认 `ToolStarted{args.timeout}`；无 timeout 参数的工具不开窗 | 无 timeout 时按工具类型给缺省宽限，或文档明示 |
| F6 | minor | `crates/cli/src/tui_session.rs:4604` | `session_effective_model` 走 `st.get(sid)` 全量回放（当前仅测试可达，但接线即引入每帧 CPU 回归） | 改走 `st.meta(sid)` |
| F7 | nit | `crates/cli/src/tui_session.rs:5560` | `session_model_pinned` 与下一函数间缺空行 | 补一行空行 |

## 可发布判定依据

- 正确性：核心修复均有配套测试且断言行为而非实现；迁移链有回滚测试。
- 安全：无新增凭证落盘/日志泄露面；默认模板去私有化是安全改进；fail-closed 语义有测试钉板。
- 资源：唯一新增的每帧开销是 F1 的两次 µs 点查，不阻塞、可接受。
- 无 blocker 级发现；F1–F3 为「建议发布前处理、不处理也可发布」级别。

## 处置建议

F1（帧循环双查询合并）与 F4（错误键语义）修复成本极低，建议随本发布一并收口；F2/F3 可记入轻轨流水账另案处理。

## 处置记录（业主裁定 A：随本批收口）

- **F1 已修**：`tui_session.rs` 新增 `session_model_view()`——每帧一次 `meta()` 点查同时产出 `display` + `pinned`，替换原两次独立点查（锁取/查询各减半）；启动帧与帧循环两处调用点同步。
- **F4 已修**：`set_model_override` 错误键改用新增 `SesOpSetModel`（zh/en/ja 三语），不再借用 `SesOpRename`。
- **F6 顺手收口**：`session_effective_model` / `session_effective_pair` 从 `st.get()` 全量回放改走 `st.meta()` 点查（与 CPU 修复 b4ce51ee 同款纪律）。
- **F2/F3/F5 转轻轨另案**（记入 docs/tasks/fastlane.md）；F7 随 F1 重构自然消解（函数合并）。
- 验证：cli+core 单测全绿（560+1173 passed / 0 failed）、i18n 棘轮 0 行、cargo check 无新 warning。
