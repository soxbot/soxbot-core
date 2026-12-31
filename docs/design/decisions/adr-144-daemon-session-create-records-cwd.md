# ADR-144：#232 M4 修——daemon 的 `SessionCreate` 记 `cwd`（`-c/--continue` 能找到 daemon 侧会话）

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232 · ADR-140 §2.2（登记的事实：`-c` 找不到 daemon 侧会话）

## 1. 背景

ADR-140 §2.2 实测登记：

> `-c/--continue` 按**工作区 scope** 过滤（`scope_key(cwd)`），而 daemon 侧建的会话
> `cwd` 是 **NULL**（实测 `select id, cwd from sessions` ⇒ `('9c65ea6f-…', None, 2)`）
> ⇒ `-c` 报「本工作区没有可续的活跃会话（全局上共 1 个…）」。

根因在 `crates/runtime/src/server.rs` 的 `SessionCreate` 分支：

```rust
store.create_session(&sc.title)                    // ≡ create_session_in(title, None) ⇒ cwd=NULL
store.create_session_with_id(&sc.session_id, …)    // ≡ …_in(…, None) ⇒ cwd=NULL
```

而进程内路径（`run.rs:4095`）是 `create_session_in(&title, Some(&scope))` 带 scope 的。
**同一件事（建会话）两个计算点口径不同** —— daemon 建的会话不在任何工作区作用域里。

## 2. 裁定

### 2.1 `SessionCreate` 记 `scope_key(daemon 的 workspace)`

- 新增 `RunDriverHandle::workspace()`（返回 `&driver.workspace`）；
- `route_request` 的 `SessionCreate` 分支：
  ```rust
  let scope = run_driver.map(|h| soxbot_core::session::scope_key(h.workspace()));
  store.create_session_in(&sc.title, scope.as_deref())              // 空 id
  store.create_session_with_id_in(&sc.session_id, &sc.title, scope) // 显式 id
  ```
- **口径同源**：`scope_key`（`canonicalize`，失败退回原串）与 `run.rs:4095` 建会话**同一个
  归一化** ⇒ 同一个 workspace 同一个键。
- **无 driver ⇒ 仍为 `NULL`**（未装配时不猜工作区 —— 既有行为不变）。

### 2.2 前提：daemon 与 TUI 的 cwd 相同

daemon 的 `workspace` = **它启动时的 cwd**（`daemon.rs:74`）；TUI 的 `-c` 用**自己的**
cwd 算 scope。⇒ 只有两者 cwd 相同时 `-c` 才找得到。**这不是缺陷而是语义**：daemon 是
单工作区（ADR-135 §4 登记），不同 cwd 的 TUI 本来就不该续那个工作区的会话（要跨工作区
用 `/resume --all` 或 `--session <id>`）。

## 3. 结果

- **`-c` 现在能续上 daemon 侧会话**（实测：TUI 与 daemon 同 cwd ⇒ 屏上出现 `E2E-VT100-OK`，
  不再报「本工作区没有可续的活跃会话」）。
- 判据 `tc_ac7_5_session_create_records_workspace_scope`（双向）：① 有 driver ⇒
  `cwd == scope_key(workspace)`；② **无 driver ⇒ `cwd` 仍为空**（不猜）。
- e2e `case-tc-ac7-4-reopen-tui-shows-history.sh` 改回用 **`-c`**（此前为绕开该缺陷用
  `--session <id>`），并让 daemon 与 TUI 共用 `WS` 工作区；三断言仍 PASS。
- 实测：`soxbot-runtime` lib **560 passed**；e2e 三断言 PASS。

## 4. 不做 / 边界（如实记）

- **跨工作区续会话**仍要 `--session <id>` 或 `/resume --all`（`-c` 只续**本工作区**最近会话
  —— 语义未改）。
- **`SessionCreate` 无法由客户端指定 cwd**（`SessionCreate` 消息只有 `session_id`/`title`）——
  要支持「给会话指定工作区」得改 wire（属协议面，未做）。
- 其余 #232 剩余：`run_once_in_session(` 仍 5 处（棘轮 ≤5，ADR-138）· `session.delete`
  仍 `UNSUPPORTED` · `ArtifactCreated` 缺产物登记能力 · `TuiDocument` 侧无子代理/后台任务块。
