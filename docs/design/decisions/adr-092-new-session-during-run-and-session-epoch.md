# ADR-092：运行中 `/new` 立即生效（会话代次守卫 + 共用 `do_new_session!`）

- 状态：Accepted（2026-12-25）
- 关联：ADR-089（退出信号旗标 / 启动清扫，`shutdown_requested` 同一 trait 扩展面）、
  `docs/tasks/release-0.12.4.md`

## 背景

发布门 round 3 被一条既有 flake 拦住：`slash_new_clears_content_area` 偶发红，
断言 `/new` 必须触发 `backend.on_resize()`（清物理屏幕）。

追下去不是测试问题，是**产品缺陷**：运行期斜杠分支（`if running.is_some()` 块）
没有 `SA::New` 臂，于是 `/new` 落 `_ => handled = false`，被当作**对话文本入队**
（`run_queue.push_back`）。用户敲 `/new` 的后果是：

1. 这条命令变成一句发给模型的话（出队后作为下一轮 goal）；
2. 屏幕不清（`SA::New` 分支里的 `on_resize()` 从未执行）；
3. 会话不切（`session_cell` 不动）。

同一个缺陷也让那条测试概率性失败：Mock 的 `poll_key` 在有可交付键时不 sleep，
`你好⏎` 与 `/new⏎` 可以在 runner 线程尚未被调度的几帧内连续交付 ⇒ 有时
`/new` 落到运行期分支（红），有时落到非运行期分支（绿）。

**另一面（同一根因的家族）**：`session_cell` 是**无代次**的
`Arc<Mutex<Option<String>>>`。run 线程结束时无条件写回 `o.session_id`。所以即使
把 `/new` 改成立即执行，旧 run 的迟到输出仍会污染新会话，更糟的是它结束时会把
**旧会话 id** 写回 `session_cell`，把刚切过去的新会话覆盖掉。

## 决定

1. **`/new` 与「是否在运行」无关**：在运行期斜杠分支补 `SA::New` 臂，与非运行态
   **共用同一个宏** `do_new_session!`（放在 `Key::Enter` 分支的宏定义区，与既有
   `do_reload!` 同址）。两个入口从此不会各自漂移。
2. **`do_new_session!` 的三条语义**（都收口在宏里）：
   - **立即生效**：若在运行，先 `cancel_running(&mut running, &mut contract_grace)`
     （置取消旗标 + 当场脱离运行态，同 Esc 口径），再发 `Cancelled` → `AckReturn`
     直接回 idle（不排 ack 展示窗口——用户已明确要换会话）；
   - **旧 run 的迟到输出作废**：`session_epoch`（`Arc<AtomicU64>`）自增；
   - **队列里的输入属于旧会话**：`run_queue` 一并丢弃并如实回显一行
     `TuiAbortHint`（不静默——那些提示词本是发给旧会话的，静默漂到新会话执行
     等于换了上下文）。
   另清活块/瞬时行/工具态（`live_thinking`、`live_tool`、`thinking_open`、
   `producing_open`、`thinking_started_at`、`current_tool`、`events`、
   `retry_ev_count`、`intent_failed`、`first_event_at`）——同属旧会话的呈现面。
3. **会话代次守卫**（`session_epoch: Arc<AtomicU64>`，`run_tui` 内定义，每次
   `/new` 自增）：4 处 run 线程 spawn（`spawn_user_message_run` + 3 处内联）都在
   spawn 时捕获 `ep_at_spawn`，并在**两处**检查（共 4 个效应：事件转发 / 生效模型
   回显 / 会话 id 回写 / 契约投递）：
   - `on_event` 转发前（代次变了 ⇒ 不送 `ev_tx`）；
   - `emit_effective_model` 之前（代次变了 ⇒ `return`，不回显生效模型、不写
     `session_cell`、不投递契约）。

   **为何不是只在回写处检查**：旧 run 的 `TextDelta` 若进了 `ev_rx`，主循环会把它
   当新会话的输出渲染进文档。转发处也必须拦。

   **代次守卫覆盖不到「已在通道里」的输出**（R2-F3 指出，已补）：代次自增**之前**
   已入队的 `ev_rx` 事件（帧内排空早于本宏）与 `outcome_rx` 契约仍会在下一帧/下一轮
   被读到。宏里补了排空——**实现形态是抽出的函数**（round 3 评审 N3 更正：
   本文原写「两条 `while … try_recv().is_ok() {}`」，实为
   `drain_stale_run_channels(&ev_rx, &outcome_rx)`（`tui_session.rs` 内定义，宏内调用；
   单测 `drain_stale_run_channels_empties_both_channels` 负责钉住「两条通道都排空」）。
   **仍未覆盖**：`compact_running` / `spawn_running` / `council_running` / `chain_running`
   / `ask_running` 不随 `/new` 取消（它们不属「旧 run」，属并行的后台态）；
   `/new` 之后它们的完成回显仍会出现在新会话里。

## 代价与边界

- **`spawn_user_message_run` 签名 +1 参数**（`session_epoch`）——它是 `fn`（私有），
  不是公开 API；5 个调用点（2 生产 + 3 单测）同批更新。`contract_check=0` 对这条
  改动（不在不可逆面清单），但本 ADR 仍登记，因为行为面变了。
- **取消是协作式的**：`cancel_running` 只置旗标并 detach 线程，正在 provider 读上
  阻塞的 run 线程会在下一轮界才退出。它的迟到输出由代次守卫丢弃（这是代次存在
  的全部意义），但线程本身不会立刻消失。
- **不做「只取消不换会话」**：`/new` 的语义就是换会话；「取消」已有 `/cancel`
  与 Esc 两条路。
- **`/new` 仍不受 `approval_wait` 影响**（`approval_wait.is_some()` 分支在更早的
  `if` 里直接 `continue`）——审批态下键入的键只作审批作答，这是既有语义，未改。

## 验证

- `slash_new_during_run_takes_effect_immediately`（新）：runner 慢 300ms 保证
  `/new` 送达时 `running` 仍为 `Some`；断言 ① 退出码 `Quit`；② `goals ==
  ["跑一轮"]`（`/new` **未**作为 goal 进入 runner）；③ `新会话` 回显上屏；
  ④ `on_resize_called()` 为真。
- **反向验证非恒真**：删掉运行期 `SA::New` 臂后该测 FAILED（`新会话` 回显不上屏），
  恢复后 3/3 通过。
- `queued_input_auto_dequeues_in_order` 的期望由
  `["你好","第二","/new","/nosuch"]` 改为 `["你好","第二","/nosuch"]`
  ——`/new` 已不属「回落排队」那一族（原断言正是旧缺陷的化石）。
- `cargo test -p soxbot-cli --lib` → **667 passed / 0 failed / 1 ignored**。
