# ADR-146：#232 M4——`BackgroundTask` 块去重 + `SessionCreate.cwd`（wire 补宽）

- **状态**：accepted（轻轨，`contract_check=1`）
- **日期**：2026-12-31
- **关联**：Epic #232 · ADR-145（`Subagent`/`BgTask` 块）· ADR-144（`SessionCreate` 记 cwd）

## 1. 背景（两笔登记的小账）

1. **ADR-145 §4**：`BackgroundTaskQueued` 与 `Started` 同 `task_id` ⇒ `push_bgtask`
   **不去重** ⇒ 历史里同一条后台任务**出现两次**（真实事件流里 Queued 只在并发满时出现，
   正常路径只有 Started —— 但「并发满」是正当场景，不该产重复块）。
2. **ADR-144 §4**：`SessionCreate` **无法指定 cwd** ⇒ 跨 cwd 的 TUI 建出来的是
   daemon workspace 的 scope（`-c` 找不到）。要支持得改 wire。

## 2. 裁定

### 2.1 `push_bgtask` 按 `task_id` 去重

已有同 id 块 ⇒ **只更新 command**（新串非空且不同时），**不新建**。
`Queued`+`Started` 同 id ⇒ 仍 1 块。判据：`m4_subagent_and_bgtask_blocks_render_their_state`
新增 ④（`n6 == 1`）。

### 2.2 `SessionCreate.cwd`（占扩展位 3，**只增不改**）

```proto
message SessionCreate {
  string session_id = 1;
  string title = 2;
  string cwd = 3;        // 空串 = 未指定 ⇒ 服务端默认（daemon 的 workspace）
  reserved 4 to 15;
}
```

- `route_request` 的 `SessionCreate`：`cwd` 非空 ⇒ 用它（`scope_key` 归一化）；
  **空串 ⇒ 回落 daemon 的 workspace**（ADR-144 的既有语义，逐字不变）。
- 新增 `AttachClient::session_create_in(title, cwd)`（`session_create` 变成它的
  `cwd=""` 薄包装 —— 8 处既有调用点不动）。
- `run_via_protocol` 在 `session_id` 为空（首轮）建会话时，**带上本进程的 cwd**
  （`scope_key(current_dir())`）——TUI 用它自己的工作区建会话 ⇒ 跨 cwd 的 TUI 也
  `-c` 找得到。取不到 cwd ⇒ 空串（回落服务端默认）。
- 判据：`tc_ac7_5_session_create_records_workspace_scope` 新增 ③（客户端显式 `cwd`
  生效 ⇒ `scope_key("/tmp/client-ws")` 覆盖 daemon 默认）。

## 3. 结果

- 历史里同一条后台任务**只出现一次**（`Queued`+`Started` 去重）。
- `SessionCreate` 可指定工作区（wire 只增不改，旧客户端 `cwd` 缺省为空 ⇒ 逐字不变）。
- 实测：`soxbot-runtime` lib **560 passed**、`soxbot-protocol` lib **32 passed**、
  `soxbot-cli` lib **724 passed**。

## 4. 不做 / 边界（如实记）

- **`scope_key` 对不存在的路径不 canonicalize**（回落原串）⇒ 客户端给的 cwd 若不是
  真实存在目录，键就是原串（与进程内路径同一口径，不是新问题）。
- **`SessionCreate.cwd` 未有客户端 UI 接**（TUI 的协议模式建会话已带上本进程 cwd；
  其它调用面未用该字段）。
- 其余 #232 剩余：`run_once_in_session(` 仍 5 处（棘轮 ≤5，ADR-138）· `session.delete`
  仍 `UNSUPPORTED` · `ArtifactCreated` 缺产物登记能力。
