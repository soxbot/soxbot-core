# ADR-099：0.13.0 发布批次的契约兼容说明

- 状态：Accepted（2026-12-27）
- 关联：`docs/tasks/release-0.13.0.md`、ADR-094 ~ ADR-098（本批逐条决定）、
  ADR-091（0.12.4 同形说明）、ADR-076（0.12.3 同形说明）

## 背景

0.13.0 是 `y` 段 minor 版：相对 `v0.12.4` 共 **14 笔**（`589c5bcc..96207e91`），
含三类内容——① longrun 稳定性 S1–S5 + S10/S11 拆雷；② 安全加固 L1–L4
（ADR-095 ~ ADR-098）；③ #224 后台任务孤儿化收口（呈现面 + 归因降噪 + journal 留痕）。

本批触及契约类不可逆面（`Cargo.toml` 版本号递增、`crates/runtime/src/lib.rs`
新增 `pub mod`、`core::agent` / `core::tools` 的 `pub use` / `pub mod` 面扩张、
journal 新 kind、config 新段），按 `check-contract-compat.sh` L2 准入要求补本兼容说明。

## 契约面清单与兼容性

1. **版本号**：`workspace.package.version` 0.12.4 → 0.13.0（发布门语义，非 API 变更）。
   Cargo.lock 六个 workspace 成员同步（bump 提交内）。
2. **`RunEvent` 新变体**（`core::agent::events`）：`RunStallDetected { axis, secs }`、
   `GuardianPaused { attempts }`、`SecurityEvent { class, subject, decision, reason, hash }`；
   新增枚举 `StallAxis` / `SecurityClass`（六类）/ `SecurityDecision`（四值）与
   `SecurityRecord` / `SecuritySink`。只增不改；消费方（journal sink / TUI / 交付契约）
   显式处理。`security.event` **不上 wire/RPC**（同 `run.stall` 判例，ADR-098）。
3. **新公开模块**：`runtime::guardian_run`（S4 运行级守护薄入口）、
   `core::tools::injection`（S8）、`core::tools::sensitive`（S6）。均为新增命名空间，
   无既有导出变更。
4. **journal 新 kind**：`security.event`、`run.stall`、`run.guardian_paused`、
   `bg.task.orphaned`（#224 §5.3-A：存结构 {task_id, command} 不存渲染句）。
   只增不改；回放白名单（`session::resume` KNOWN_KINDS）同批全集对账（S11），
   读取路径向后兼容。
5. **config 新段/新键**：`run.idleTimeoutSecs` / `run.maxWallSecs`（缺省 = core 常量，
   0 = 禁用）、`approval.answerTimeoutMs`（缺省 = 无超时；0 fail-closed）。
   旧 config.json 逐字节不变仍有效；非法值 fail-closed 并定位字段。
6. **provider 错误面新变体**：`ProviderError::ModelMismatch`、
   `ConfigErrorKind::InsecureBaseUrl` / `MalformedBaseUrl`、流内错误结构化
   `StreamErrorKind`（S1）。只增不改；重试决策表与 `is_retryable()` 一致性由
   接缝测试 `seam_is_retryable_agrees_with_decide` 钉住（ADR-098 并记的既有缺陷修正：
   `ModelMismatch` 原落 `_ => Retry` 兜底）。
7. **后台任务死因面**：`DeathCause::KilledByUs` 新变体（#224 §5.2）——同进程事件面，
   非 wire 契约；异常连击计数加时间窗且该变体不进计数。

## 兼容性结论

全部为**只增不改**或**内部面修正**；旧配置缺键即旧行为（缺省 = core 常量）；
无 `.proto` 改动（L3 字段扫描通过）；conformance C-1~C-6 回放通过（L4）。