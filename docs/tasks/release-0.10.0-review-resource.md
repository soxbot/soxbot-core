# release-0.10.0 独立评审 —— 资源维度

评审员：reviewer（只读）
评审面：S1 增量落盘 / S3 资源守卫 / S5 TUI viewer / 无界缓冲与队列
定位命令：`git log v0.9.0..HEAD --oneline` → 逐条 `git show`

## 1. 批次范围（资源维度）

| 步 | commit | 资源相关改动 |
| --- | --- | --- |
| S1 | `7279206f` | `bg_registry.rs`：append 共享句柄 + stdout/stderr 双读线程实时落盘 |
| S2 | `a18686a7` | `bg_registry.rs`/`tui_session.rs`/`run.rs`：250ms `ps` 采样峰值 RSS、`pending_notices` tap |
| S3 | `6b0455ab` | `bg_registry.rs`/`config.rs`：`sample_group_cpu_seconds`、`check_resource_limits`、整组 SIGKILL |
| S5 | `ed57398a` | `tui_viewer.rs`（新 543 行）/`tui_session.rs`：分页读、搜索、viewer 状态机 |

复核基线（非本批引入，仅作对照）：`TOOL_EVENT_TEXT_LIMIT_BYTES = 1 MiB`（`events.rs:322`）、
`DRAIN_TIMEOUT = 5s` / `KILL_GRACE = 2s`（`proc.rs:32,36`）、`finished_rx` 为无界 `mpsc`。

## 2. 发现列表

### F-1【blocker】S2/S3 把外部进程 `ps` 放进监控线程关键路径，无超时保护 —— 监控线程可被永久阻塞，`task.finished` 发不出

- 定位：`crates/core/src/agent/bg_registry.rs:485-496`（采样节拍）、`:140-165`（`sample_group_rss_kb`）、`:172-196`（`sample_group_cpu_seconds`）
- 事实依据：
  - 监控线程循环里，每 250ms（`:485`）**无条件**调用 `sample_group_rss_kb(pid)`（`:486`，即使 `limits.is_active() == false`、用户从未配置资源守卫，仍然 fork 一个 `ps -axo pgid=,rss=`）；
  - 若 `limits.is_active()`，同拍再进 `check_resource_limits`（`:490-491`），其 CPU 维度**再 fork 第二个** `ps -axo pgid=,cputime=`（`:234-238`）；
  - 两个采样都用 `Command::output()`（`:141-146` / `:173-178`），**没有任何超时**；`ps` 卡住（系统进程表争用、NFS 路径、极端负载）⇒ 监控线程挂死。
- 影响：这正是 #174 P0-1 事故的同一失效形态（「`task.finished` 永远发不出去」）。旧设计里监控线程只做 `try_wait` + `sleep`（纯 syscall，不依赖外部进程），S2 引入 `ps`、S3 加倍，**把「必定收口」的硬保证重新变成了条件保证**。此外 4 个并发 bg 任务（`max_concurrent = 4`）⇒ 每 250ms 最多 8 次全量 `ps -axo`（全进程表扫描，macOS 上数十 ms 级），这段开销还排在 `try_wait` 之前 ⇒ 超时响应与被 kill 后的完成事件都会被推迟。
- 建议（任一即可解 blocker）：
  1. **给采样加死线**：`ps` 走 `spawn()` + 自建轮询 `try_wait`（复用 `recv_with_deadline` 同思路），超过 ~500ms 直接 kill 并记 `None`（走既有「采样不可用 ⇒ 不判超限」的降级）；
  2. **合并成一次调用**：`ps -axo pgid=,rss=,cputime=` 一进程同时出两个维度（顺带把开销砍半）；
  3. `limits.is_active() == false` 且不需要峰值 RSS 时**跳过采样**（或把峰值 RSS 采样降频到 1s 级，并在常量处写明开销）。

### F-2【blocker】S1 读线程输出缓冲仍是**无界**，且本批把内存放大到约 4 份输出 —— commit 说明「不再全量缓冲」与实现不符

- 定位：`crates/core/src/agent/bg_registry.rs:429,436`（stdout `o`）、`:451,459`（stderr `e`）、`:519-528`（主线程 `out`/`err`）、`:605`（`truncate_tool_text`）
- 事实依据：
  - 两个读线程各自 `let mut o/e = Vec::new()`，循环里 `extend_from_slice(&buf[..n])` —— **没有上限**，任务跑多久就涨多久（一个 `cargo test` 几十 MB ⇒ 读线程内存几十 MB）；
  - 主线程 `for _ in 0..2` 把两条 channel 的结果 `extend_from_slice` 进新的 `out`/`err`（走进度：**输出再拷一份**），再拼成 `text: String`（**第三份**），`truncate_tool_text(&text)` 做 `to_string()`（**第四份**；未超限时 `text.to_string()` 是一次全量复制，`events.rs:329-332`）；
  - 即：输出 N 字节 ⇒ 稳态/收口峰值 ≈ **4N**（S1 之前是 `read_to_end` + lossy String + to_string ≈ 3N，即本批**净增一份**），截断到 1 MiB 发生在**第 599 行之后**，对峰值毫无约束。
- 影响：S1 的卖点是「文件是真相、内存不再兜全量」，但实现只是把 `read_to_end` 展开了，**有界性没有落地**。叠加 F-1 的挂死路径（读线程被 `DRAIN_TIMEOUT` 放弃后仍在 `extend_from_slice`）⇒ 可永久增长。
- 建议：
  - `summary` 只需要「头尾各若干 KiB 的预览」：读线程里维护**有界环形/双端缓冲**（头 N KiB + 尾 N KiB，与 `TOOL_EVENT_TEXT_LIMIT_BYTES` 同源），实时写文件的路径不受影响；
  - 主线程不要在 `out`/`err` 上再拷贝：直接把 channel 传来的分块写进 `text`，或让 `truncate_tool_text` 接受 `&str` 只截不拷。

### F-3【high】S1 双线程写同一 append 句柄 ⇒ `[stderr]` 标记语义失效，文件格式与 `summary` 不一致

- 定位：`bg_registry.rs:416-420`（共享 `Arc<Mutex<File>>`）、`:437-438`（stdout 写）、`:460-465`（stderr 写 `\n[stderr]\n` 仅一次）
- 事实依据：互斥锁只保证**字节不撕裂**，不保证**两流的相对顺序**。stderr 的第一块之后，stdout 后续输出仍会追加到同一文件里 ⇒ 文件形态变成
  ```
  <stdout 块1>
  [stderr]
  <stderr 块>
  <stdout 块2>   ← 出现在 [stderr] 头之后，被误读为 stderr 内容
  ```
  而 `summary`（`:531-541`）是「全部 stdout → 换行 → `[stderr]` → 全部 stderr」的**两段式**，与文件**是两种格式**；commit 说明写的「与既有 summary 格式一致」只对 summary 成立。
- 影响：`tail -f` 与 S5 viewer 的读方（人 + 模型）会把 stdout 误认为 stderr，影响「死得明」的因果判断。
- 建议：分两文件 `{id}.out` / `{id}.err`（最干净），或每条写入前加来源前缀（`out|` / `err|`）做行级标注；最低限度在 viewer 里按行识别 `[stderr]` 头并说明「此后为混合输出」。

### F-4【high】S3 采样口径以 `pid` 之名传 `pgid`，且 `ps` 采样对「组内进程数」无界 —— 一个任务的 RSS 是所有子孙之和，与用户心智的「单任务内存」不同

- 定位：`bg_registry.rs:228`（`fn check_resource_limits(pid: u32, ...)`，内部传给 `sample_group_cpu_seconds`）、`:140-165`（按 pgid 求和）
- 事实依据：`check_resource_limits` 形参名为 `pid`，语义是 pgid；`sample_group_rss_kb` 对**整组**求和。组内所有子孙进程（`cargo` → `rustc` × N）计入同一个上限。一个有 8 个并发 `rustc` 的 `cargo test`，即便每个只 300 MiB，也会撞上 `maxRssMb = 1024`。
- 影响：这是**口径意义上的误杀**（不是采样 bug，是语义与 配置项命名 `maxRssMb` 隐含的「单任务」不符，用户难以预期），且 fail-closed 方向是「杀掉」而非「告警」。
- 建议：配置项/文档显式写「进程组聚合（所有子孙之和）」；形参改名 `pgid` 消除误导；可选：首次超限只告警（写标注 + 通知）而不立即杀，或加「连续 ≥N 拍超限才杀」的防抖。

### F-5【medium】S1 `fs::write(&out_path, "")` 的 truncate + `OpenOptions::open().ok()` 失败静默丢实时面

- 定位：`bg_registry.rs:415-419`
- 事实依据：`let _ = fs::write(&out_path, "");` 先截空；`open(...).ok()` 失败 ⇒ `live` 里是 `None`，之后**所有** `if let Some(file)` 分支（`:437`、`:461`、`:611`）静默跳过，无任何诊断留痕 ⇒ 用户 `/bg id` 打开看到空文件（S5 侧只对「文件不存在」如实报错，对「文件存在但写不进」是静默空文件，`tui_session.rs:5238-5252`）。
- 影响：可观测性退化路径静默，违反 ADR-018「不静默丢」。
- 建议：`open` 失败直接把错误记录到 `TaskFinished.summary`（或 `spawn_internal` 返回 `Err`），并在 S5 的空文件态文案里区分「无输出」与「写入失败」。

### F-6【medium】S5 `read_page` 的内存上界不是 64 KiB，而是约 3 MiB —— 声称的上界在超长行路径不成立

- 定位：`crates/cli/src/tui_viewer.rs:86`（`let limit = MAX_SINGLE_LINE_BYTES.max(cap)`）、`:27-32`（`WINDOW_BYTES = 64 KiB`、`MAX_SINGLE_LINE_BYTES = 1 MiB`）、`:106`（`from_utf8_lossy`）、`:112-117`（每行 `.to_string()`）
- 事实依据：窗口内无换行且未到 EOF ⇒ 继续读到 `MAX_SINGLE_LINE_BYTES`（1 MiB）。此时 `buf` 1 MiB，`from_utf8_lossy` 再产一份 String（+1 MiB），`lines` 里该行 `.to_string()` 再一份（+1 MiB）⇒ **单次 `read_page` 峰值 ≈ 3 MiB**，是模块文档与 commit 宣称「内存上界 = 一个窗口（64 KiB）」的 **约 48 倍**。测试 `single_overlong_line_is_isolated_page` 只验「整行都在」，未验上界；`pages_cover_large_file_in_bounded_windows` 断言建立在全是短行的文件上，**绕过了这条路径**。
- 建议：把「上界 = 3 MiB（超长行路径）」写进模块文档与 commit 口径；或把 `MAX_SINGLE_LINE_BYTES` 收到 256 KiB，并让 `from_utf8_lossy` 的结果直接 move 进 `lines`（省一份）；`MAX_SINGLE_LINE_BYTES.max(cap)` 的 `.max` 应保证 cap 更大时也受 1 MiB 硬顶约束。

### F-7【medium】S5 `search_forward` 在 TUI 主线程同步执行且逐行 `to_lowercase()`，大文件搜索会阻塞事件循环

- 定位：`tui_viewer.rs:197,207`（`l.to_lowercase()`）、`:809-812` 调用链（`submit_query_or_report` ← `tui_session.rs:7033`，主循环 `match key` 内同步调用）
- 事实依据：`search_forward` 逐页扫到命中或 EOF，**整文件**都要走一遍；每一行都分配一个新 String（`to_lowercase`）。几十 MB 日志 ⇒ 上百万次分配 + 全量 UTF-8 解码，全部发生在 TUI 主线程（无异步、无预算），期间输入/渲染全停。Rust 的 `to_lowercase` 还是 Unicode 全表映射，比 `to_ascii_lowercase` 贵一个数量级。
- 建议：先判 ASCII 快路径（`needle.is_ascii()` 时用 `to_ascii_lowercase`，或直接按字节 `eq_ignore_ascii_case` 扫描不分配）；给搜索加**字节/页预算**（例如单次搜索最多扫 8 MiB，超预算返回「继续搜索」提示），避免长阻塞。
- 备注（正面）：未命中时**不挪视口**、命中即返页起点，语义本身正确。

### F-8【medium】S2 `pending_notices` 上限 64「条」≠ 字节上界；且注释承诺的「溢出计数」未实现

- 定位：`bg_registry.rs:290-293`（注释：上限 64「超出丢最旧的并记在溢出计数里，不静默」）、`:631-635`（实现：`pop_front()` + `push_back()`，**无溢出计数**）
- 事实依据：
  - 封顶本身**成立**（`len() >= 64` 时先丢最旧，恒 ≤ 64）✓；
  - 但每条 `TaskFinished` 含 `summary: String`，其大小上限是 `TOOL_EVENT_TEXT_LIMIT_BYTES = 1 MiB`（`events.rs:322`）⇒ tap 的**字节**上界最坏约 **64 MiB** 常驻；通知渲染只需要一行，根本用不到全文；
  - 溢出**没有任何计数或告警**，与注释直接矛盾（「不静默」未兑现）⇒ 违反 R3 / ADR-018。
- 建议：通知里只放 `summary` 的前 1–2 KiB（或单独字段 `notice_line`），把 tap 做成真正的小对象；实现溢出计数（或 `tracing`/诊断日志一行），或改注释如实描述「静默丢最旧」。

### F-9【low】S5 viewer 的字节偏移在「同路径被 truncate」时会静默错位（当前路径下不可达，但缺少防御）

- 定位：`tui_viewer.rs:66-68`（`let start = start.min(len)`）、`:76-104`（`cut == None && reached_eof` 分支返回空 `lines` 且 `has_prev = true`）、对照 `bg_registry.rs:415`（spawn 时 `fs::write(&out_path, "")`）
- 事实依据：`read_page` 遇到 `start > len` 会把偏移**静默压到文件尾**并返回空页（不报错、不提示）。触发条件：同一 `bg-tasks/{id}.out` 被另一个 Run 截断为空。实际可达性评估：`seq` 在 registry 内单调（`bg_registry.rs:336`），TUI 内 registry 跨 Run 共享（`main.rs:2093-2101`），viewer 生命周期限于 TUI 进程 ⇒ **当前不会真正发生**；仅当将来引入「跨进程复用 task_id」或 viewer 持久化 offset 时才会暴露。
- 建议（防御性，非阻塞）：`read_page` 对 `start > len` 显式返回一个「文件已缩短」的状态（或 `Viewer::refresh` 检测 `len < off` ⇒ 重置 `off = 0` + 置提示），不要静默给空页。
- 正面结论（同一面）：**append-only 语义下 offset 是安全的** —— S1 只追加不改写（除 spawn 时 truncate），已读偏移不会因文件增长而漂移；`viewer_sees_growing_file` 已钉住这一点。

### F-10【low】S3 形参命名误导（可维护性，非资源）

- 定位：`bg_registry.rs:228` `fn check_resource_limits(pid: u32, ...)`，内部 `sample_group_cpu_seconds(pid)` 按 pgid 解释
- 建议：改名 `pgid`，与 `sample_group_*` 同口径；与 F-4 合并处理。

## 3. 检查过但未发现问题的面

| 面 | 结论 | 依据 |
| --- | --- | --- |
| S1 文件句柄是否泄漏 | 正常句柄在监控线程结束时 `drop(live)`（全程按作用域管理，无裸 `File` 逃逸）；**异常路径见 F-2**（读线程被 `DRAIN_TIMEOUT` 放弃后仍持 `Arc<Mutex<File>>` 直到管道 EOF，若孙进程脱离进程组握管则 fd 与线程都不释放——旧实现同形，本批为「加重」而非新引入） | `bg_registry.rs:416,610-618,518-528`、`proc.rs:133-138` |
| S1 并发写交错 / 重复写 | 字节层面**不撕裂**（单一 `Mutex<File>`）、**不会重复写**（每块只 `write_all` 一次，收口标注只追加不重写）；跨流顺序问题见 F-3 | `bg_registry.rs:437,461,611-616` |
| S1 任务取消 / 超时路径是否都能收口线程 | 三条终止路径（`try_wait` 得到状态 / 超时 `terminate_group` / 超限 `terminate_group`）**都**走同一收口段 ⇒ `tx.send(finished)` 必达；`for _ in 0..2` 收两条 channel 结果，总等待上界 2×`DRAIN_TIMEOUT`（10s），`break` on `None` 保证不会等满 | `bg_registry.rs:487-534` |
| S3 `ps` 失败降级是否安全 | 安全：`out.status.success()` 失败 / 解析不出 / 组已消失 ⇒ `None`；`check_resource_limits` 对 `peak_rss_kb == 0` 与 `None` 一律**不判超限**（宁可不杀） | `bg_registry.rs:147-150,181-184,229-240` |
| S3 CPU 解析取整 | 向下取整（`s.parse::<f64>() as u64`）⇒ 判定**偏迟**，方向是保守（不会提前误杀） | `bg_registry.rs:199-222` |
| S3 溢出防护 | `max_mb.saturating_mul(1024)` 防乘溢；配置侧 `<= 0` fail-closed 并定位字段（`bgTasks.*` 非法矩阵已测） | `bg_registry.rs:233`、`config.rs:1062-1078` |
| S5 分页是否真的不整读文件 | 是：`File::open` + `seek(start)` + 有界 `read` 循环（每轮 ≤ 8192 字节，总量 ≤ `cap`，超长行路径 ≤ 1 MiB）；`search_forward` 逐页推进、每页 ≤ 一窗；`prev_page_start` 也只用 `read_page` ⇒ 无整读 | `tui_viewer.rs:56-104,138-180,191-215` |
| S5 超长行 | 单行被隔离成页、`has_next` 由 `end < len` 给出、`prev_page_start` 有 `page.end <= off` 防死循环；上界问题见 F-6 | `tui_viewer.rs:84-100,170-175` |
| S5 CRLF / 空文件 / 非 UTF-8 | `\r` 剥离、空文件返回空 `lines`、`from_utf8_lossy` 不 panic；均有单测 | `tui_viewer.rs:106-121,390-410` |
| 无界队列复核 | `pending_notices` **封顶成立**（恒 ≤ 64，F-8 是「条数 vs 字节」与「静默丢」问题）；`pending`（并发等待队列）**无上限**——`register` 超并发即 `push_back`，但由上游工具调用次数约束、且本批未改（既有形态），不列 finding | `bg_registry.rs:673-679,631-635` |
| `finished_rx` 无界 mpsc | 既有（S2 前即如此），本批未改其量级（`TaskFinished.summary` 大小口径未变）；建议后续纳入观察 | `bg_registry.rs:333-338` |

## 4. 结论

**需修改。**

资源维度的核心问题是三条：

1. **S2/S3 的资源守卫自己变成了新的收口阻塞面**（F-1，blocker）：`ps` 无超时地跑在监控线程关键路径上，且未配置守卫时也无条件每 250ms 采样一次。这是 #174 P0-1 同一失效形态的回归，必须回收口上界。
2. **S1 的「不再全量缓冲」名不副实**（F-2，blocker）：两个读线程仍各自无界累积，叠加主线程三处拷贝，峰值约 4 份输出；`truncate` 发生在拷贝之后，对内存无约束。
3. **S5 的内存上界声称不成立**（F-6，medium）：超长行路径单次 `read_page` 峰值约 3 MiB（对外宣称 64 KiB）。

## 5. 未决 finding 数

| 严重度 | 条数 | 编号 |
| --- | --- | --- |
| blocker | **2** | F-1、F-2 |
| high | 2 | F-3、F-4 |
| medium | 4 | F-5、F-6、F-7、F-8 |
| low | 2 | F-9、F-10 |
| **合计未决** | **10** | — |

- 未决 finding 数：**10**（其中 blocker **2**）。
- 本轮只写本文件，未改仓库任何其他文件，未执行 git 提交。
