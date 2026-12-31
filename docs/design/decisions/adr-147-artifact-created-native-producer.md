# ADR-147：#232 M4——产物登记能力（`RunEvent::ArtifactCreated` 终于有生产者）

- **状态**：accepted（轻轨，`contract_check=0`）
- **日期**：2026-12-31
- **关联**：Epic #232 · ADR-132 §4（`ArtifactCreated` 只有定义、没有生产者）· ADR-134（`session.delete` 判例）

## 1. 背景（ADR-137 §2.3 / ADR-132 §4 登记的那条旧账）

ADR-134 与 ADR-137 把 `ArtifactCreated` 的缺口定性为「**缺产物登记能力**，不是接线」——
「谁产生产物、判定标准是什么」没有答案，所以协议侧的 `Body::ArtifactCreated` 只有定义、**没有生产者**。

本轮把这条查清并落地。

## 2. 查明的事实（动手前的三处核实）

1. **判定已经存在，且是单一真源**：`AgentLoop::record_artifact`（`crates/core/src/agent/run.rs`）
   早已判定「`name ∈ {fs_write, fs_edit}` 且 `args.path` 经沙箱 `ensure_inside` 解析成功」
   ⇒ 记进 `report.artifacts: Vec<PathBuf>`。
   也就是说 **「谁产生产物 / 判定标准」并不缺** —— 缺的只是它**没有对外发出任何信号**
   （`report.artifacts` 只被 `contract.rs` 消费）。
2. **`RunEvent` 没有 artifact 变体** ⇒ 事件面无从表达「产物被登记」。
3. **proto 早已有 `Body::ArtifactCreated`**（`artifact_id / run_id / path / media_type / bytes`），
   但 `RpcProjector` 无对应臂（没有 `RunEvent` 变体可投影）。

## 3. 裁定

### 3.1 判定不收窄也不放宽，只把**结果**广播出去

`record_artifact` 的签名从 `()` 改为 `Option<(String, u64)>`：登记成功时返回
**（workspace 相对路径，字节数）**；`run.rs:1995` 处 `ok` 分支拿到 `Some` 就派发
`RunEvent::ArtifactCreated { path, bytes }`。

- **相对路径** = `resolved.strip_prefix(sandbox.root())`（不在 root 下 ⇒ 空串，不硬算）；
- **bytes** = `std::fs::metadata(&resolved).map(|m| m.len()).unwrap_or(0)`（取不到 ⇒ `0`，**不造数**）；
- **重复写同一路径** ⇒ `artifacts.contains(&resolved)` 早退 `None` ⇒ **不发第二个事件**
  （既有去重语义逐字不变）。

### 3.2 不新增「产物存储」

`ArtifactIndex` / `session::artifact::register` **仍无生产调用点**（ADR-137 §2.3 的结论不变）：
本轮**只**补「事件面有生产者」这一层，**不**引入产物库表/落盘。
理由：落盘属「新增不可逆的存储面」，且产品上没有消费方（GUI 尚未有 artifacts 面板）；
先把信号接出来，存储等有消费方时单独裁定。

### 3.3 上 wire：`RpcProjector` 投影到既有 `Body::ArtifactCreated`

`RpcProjector::project` 新增臂：

```rust
RunEvent::ArtifactCreated { path, bytes } => Body::ArtifactCreated(v1::ArtifactCreated {
    artifact_id: String::new(),
    run_id: String::new(),
    path: path.clone(),
    media_type: String::new(),
    bytes: *bytes,
})
```

**`artifact_id` / `run_id` / `media_type` 留空** —— wire 侧此刻没有真值，**不编造**
（与 ADR-134 对 `ConfigValue.source` / `ModelsList.is_decision` 同口径）。

### 3.4 TUI 侧不另起一行

`tui_bridge::translate_run_event` 新增 `RunEvent::ArtifactCreated { .. } => UiAction::Ignored`：
产物已由工具块的 `ToolFinished` 摘要呈现；该事件是给协议/审计面的信号。

## 4. 判据（双向）

`crates/core/src/agent/run.rs`：

- 新增 `m4_fs_write_emits_artifact_created_event`：`fs_write` 成功 ⇒ **恰一条**
  `ArtifactCreated`，`path == "out/report.md"`（**相对路径，不是绝对**）、
  `bytes == content.len()`（真值）；
- 既有 `tool_error_feeds_back_not_fatal`（越界写）**加反向对照**：越界失败 ⇒
  **零条** `ArtifactCreated`（没登记就没事件）。

## 5. 未做（如实登记）

- **产物存储**（`ArtifactIndex` / `session::artifact::register` / 库表）仍无生产调用点；
- `RunEvent::ArtifactCreated` 的 `bytes` 为 0 时与「空文件」不可区分（wire 上只有一个数）；
- 未在 e2e 层断言「protocol 模式下 `/artifacts` 能看到」—— 该命令面尚不存在；
- `ArtifactCreated` 的调用点仅 `fs_write` / `fs_edit`（`bash_tool` 产出文件不算产物——既有判定口径）。
