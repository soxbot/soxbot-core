# ADR-062：0.10.0 发布批次的契约兼容说明

- 状态：Accepted（2026-12-17）
- 关联：`docs/tasks/release-0.10.0.md`、ADR-056（同判例先例——0.9.0 发布批次）、ADR-057 / ADR-060 / ADR-061

## 背景

0.10.0 批次（`v0.9.0..release/0.10.0`，117 提交）触及契约类不可逆面
（`Cargo.toml` 版本号递增、`RunEvent` 新变体、journal 新 kind、config 新段、
`ApprovalRequest` 消费面变更），按 `check-contract-compat.sh` 的 L2 准入要求补本兼容说明。

（判例：ADR-056 是 0.9.0 发布的同形兼容说明；`Cargo.toml` 的版本号递增本身即在
不可逆面清单内 ⇒ 每个发布批次都需要一份。）

## 契约面清单与兼容性

1. **版本号**：`workspace.package.version` 0.9.0 → 0.10.0（发布门语义，非 API 变更）。
   Cargo.lock 六个 workspace 成员同步（`chore(release)` 提交内）。
2. **`config.bgTasks` 新段**（后台任务治理 S3）：
   `maxRssMb` / `maxCpuSeconds`（均为可选，**缺省 = 不设限**）。
   兼容性：旧 config.json 逐字节不变仍有效；缺段 ⇒ 行为与 0.9.0 一致（守卫旁路）。
   非法值 fail-closed（≤0 拒绝并定位字段）。
3. **`RunEvent` 新变体 `EffectiveModel { model }`**（intent-cache-echo S2）：
   只增不改；TUI 消费面显式处理。
   `RunEvent::BackgroundTaskFinished` **增字段**（`death_cause` / `peak_rss_kb` /
   `elapsed_ms` 等资源摘要）——同进程事件面，非 wire 契约，两处构造点同步更新。
4. **journal 新 kind**：`bg.task.finished` 增加 `death_cause` 与资源留痕字段
   （**增键不改既有键**）；读取路径向后兼容，缺键按缺省处理。
5. **`ApprovalRequest.note` 消费面**（发布门整改 F2）：
   审批通道载荷由 `String` 改为 `ApprovalAsk { text, note }`——**内部面**（
   `crates/cli` / `crates/shell-tui` 之间的进程内通道，无外部 API 消费方）；
   新增 `approval_prompt_line_with_note`；无 note 时提示行行为逐字节不变。
6. **`ApprovalRequest::note` 语义修正**：ADR-060 §4 已要求「命令文本非执行结果全貌」提示上屏；
   本批补齐其消费面（此前只填不消费，属缺陷修复而非语义变更）。
7. **`DelegateSpawnExecutor` 签名**（subagent 幽灵节点修复）：
   增加 `probe_id: &str` 参数——**内部 trait/闭包面**（core ↔ runtime，无外部消费方）。
   事件 id 口径统一为 probe id（真子会话 id 仍记 journal）；`SubagentFinished` 现与
   `SubagentStarted` 成对（此前异步 spawn 路径漏发）。
8. **`/cancel <handle>` 路由**（S4）：新增参数形态；**无参或未知 handle 回落到既有
   `/cancel` 单飞语义**（#106-T5），既有行为不变。
9. **`/bg [task_id]` 新斜杠命令**（S5）：`COMMANDS` 计数 50 → 51，`command_desc` 表补三语。
10. **`estimate_tokens` 口径修订**（`0ed806b2`）：`ceil(bytes/4) + 宽字符数`
    ——修中文低估与 ASCII 高估 5 倍回归。签名不变、调用方零改动；
    既有测试断言按新口径重钉（`capability.rs` / `mod.rs` / `compact.rs`）。

## 兼容性结论

- **协议层无字段级变更**（L3 已核：`*.proto` 改动数为 0）。
- config 新段**缺省即旧行为**（缺段 = 逐字节零变化）；新键均为可选。
- `RunEvent` / journal / `ApprovalRequest` 面均为**只增不改**或**进程内面修正**；
  旧数据（旧 journal 行）读取向后兼容。
- `DelegateSpawnExecutor` 为内部闭包面，无外部 API 消费方。
- L1 满足；L2 = 本 ADR。

## 验证

- 全量门禁 `gate.sh all`：**passed=11 failed=0 not_implemented=0**
- 契约兼容：`check-contract-compat.sh` rc=0（L2 本 ADR + L3 无 proto 改动 + L4 conformance 回放）
- 负例全量回放：`negative-tests.sh` passed / failed=0
