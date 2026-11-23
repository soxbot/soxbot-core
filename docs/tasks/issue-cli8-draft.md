# Epic 草案：CLI-8 —— `--runtime` 旗面 + attach 客户端（R2-2）

> 立案流程留痕（业主代行评审 + S3 批准，同 #191/#192/#193 先例）：
> S2 独立评审：业主代行（本会话无子代理工具，roles.md 判例）——2026-11-23 批准。
> TC 前缀核对：`TC-DRC` 全局空闲（代码/Issue/PR 0 命中，2026-11-23 实核）。
> ⚠️ 过程留痕：上一轮曾声称「草案已落盘 + Issue #194 已创建」——均未发生（第三次
> 失实，本文件为补落的真实草案；T1 代码 `a7c3e83` 为真实交付）。

## 1. 背景与问题

T12/#193 已交付 daemon 侧全部能力（Session*/RunStart/审批闭环/事件回放），#194 T1（`a7c3e83`）已把 daemon 生产装配补齐（`runtime::daemon::serve_forever`，`runtime start` 真跑 serve）。但 CLI 零旗面：用户无法把 daemon 能力接到手上。

- 业主裁定（#124 留痕）：不留「一半可用」的假旗面，CLI-8 整件后置到 daemon 可跑会话之后——该前提现已满足。
- roadmap R2-2（已登记）：CLI-8 = `--runtime auto|spawn|attach` + `--runtime-url` + attach 客户端。

## 2. 范围

**做**：
- T1 ✅（已交付 `a7c3e83`）：daemon serve 生产装配（`runtime start` 进入 serve 循环 + RunDriverHandle 装配 + 端到端钉板 + ADR-048）。
- T2 CLI 旗面：`--runtime auto|spawn|attach`（缺省 `auto`）+ `--runtime-url <socket|host:port>`；旗面只在语义可达时暴露（AC：无 daemon 能力面时 fail-loud）。
- T3 attach 客户端：negotiate 握手 → SessionCreate/Resume → RunStart → 事件流直通打印（M7 才入 TUI——roadmap 裁定口径）；审批 `ApprovalRequested` → `ApprovalAnswer` 闭环；断线 `EventsResume` 衔接。
- T4 端到端 + `cli-surface.md` 文档 + fastlane 记账 + Epic 收口。

**不做**（边界）：TUI 内嵌 attach（M7）；`stop/restart/logs` lifecycle 面（T10）；多 Run 并行（R2 后续）；attach 客户端 cwd 语义（首版 daemon 单工作区，诚实留痕）。

## 3. 验收标准（AC）

- AC-1（旗面语义）：`--runtime attach` 无 `--runtime-url` 时连接缺省 socket；socket 不可达 ⇒ fail-loud（不静默回落本地模式）；`--runtime spawn` 起子进程 daemon 后转 attach。
- AC-2（全链路）：attach 客户端完成 握手→SessionCreate→RunStart→事件流消费→终态 退出的完整会话（真 socket 集成测试钉板）。
- AC-3（审批闭环）：ask 档下 `ApprovalRequested` 下行 → 客户端应答 → run 继续；超时/断线 ⇒ fail-closed Deny（T12-T4 语义复用）。
- AC-4（诚实降级）：`auto` 缺省无 daemon ⇒ 走既有本地路径（行为逐字节不变——零配置不变钉板）。
- AC-5（文档）：`cli-surface.md` §6.1 状态从「attach 配线态」更新为旗面已交付。

## 4. 设计要点

- 复用 `soxbot_protocol` 帧编解码与 `negotiate`（零 IDL 新增——#172 契约文档已覆盖 Run* 族）。
- attach 客户端放 `crates/cli/src/attach.rs`（同步 std::os::unix::net::UnixStream + 线程读事件流；cli 不引 tokio async 风格——`Cargo.toml` 依赖注释判例）。
- `auto` 语义：socket 可达 ⇒ attach；不可达 ⇒ 本地路径（不动 lifecycle 的 spawn——`spawn` 是显式选择才起子进程，避免意外挂后台进程）。

## 5. 测试计划

- `TC-DRC-AC1-*`：旗面解析矩阵 + fail-loud 臂。
- `TC-DRC-AC2-*`：真 socket 端到端（mock 模型 SSE——run.rs 判例）。
- `TC-DRC-AC3-*`：审批闭环（同 T12-T4 钉板形态，客户端侧）。
- `TC-DRC-AC4-*`：零配置不变钉板。
