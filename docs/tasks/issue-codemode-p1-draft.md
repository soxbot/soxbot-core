# epic(core): codemode P1 — QuickJS 沙箱代码执行工具（最小形态）

---

```yaml
name: Epic 需求
title: "epic(core): codemode P1 — QuickJS 沙箱代码执行工具（最小形态）"
labels: ["epic"]
```

设计依据：**ADR-045**（accepted）。前置：P0 spike #191（CLOSED，10/10 断言全绿）。

## 1. 背景与目标

- 现状：模型逐轮逐工具调用，大输出工具的完整结果进上下文；多工具编排只能靠多轮往返。exposure 三档 + `tool_search`（#174）已做 prompt 面**减法**，codemode 是**编排面**加法。
- 问题：spike E1–E3 已实证 rquickjs 0.14 桥接可行（async IIFE + `Promise::into_future()` + `Func::new(Async(f))`），但 spike 的审批闸门是模拟面；真实面两处接线（`approve_bash_assessed` 嵌套路径、`InteractiveGate`/`PromptHook` 真挂起）未验。
- 目标（可量化）：
  1. `code` 工具进 `TOOL_TABLE`（exposure 缺省 **deferred**——零配置下不进 prompt 面，AC 逐字节不变）；
  2. 脚本内可 `await tools.<name>(argsJson)` 调任意**已注册**工具（含 deferred 提升后与 `mcp_*`），**走与顶层完全相同的闸门实例**；
  3. `// @options {maxOutput, timeoutMs}` 解析 + 超限截断标注（多字节安全）+ 超时 fail-closed；
  4. 仅脚本返回值（+ 截断标注）进上下文；`console.*` 不进；
  5. 嵌套审批触发时**真挂起**等待 UI 裁决（tokio channel 桥接），裁决可注入、超时回落 deny。
- 非目标（→ P2/P3）：`Promise.allSettled` 显式治理项（E1 已证可用，不单列验收）、deferred 工具脚本内免提升直调、嵌套 usage 上卷、`models.*` / `store/load`、BM25 检索、跨调用状态持久化。

## 2. 范围

- In scope：`crates/core/src/tools/codemode.rs`（新模块：沙箱宿主 + 桥接 + 输出上限）、`registry.rs`（TOOL_TABLE 追加 + exec_rich）、`approval.rs`（挂起桥接适配）、`exposure.rs`（`code` 缺省 deferred）、`config.rs`（`codeTool.*` 配置）、journal 无 schema 变更（脚本调用经既有 ToolCall 行记录）。
- Out of scope：TUI/CLI 面改动（`code` 对模型暴露即可）、`spikes/codemode`（归档保留）、发布门（收口时另行触发）。

## 3. 验收标准（AC）

| AC | Given | When | Then |
|----|-------|------|------|
| AC-1 | 零配置启动 | 装配 prompt 工具面 | `code` 不在 defs（deferred 缺省），行为与现状逐字节不变 |
| AC-2 | `tools.code` 进注入面（配置提升后） | 模型提交脚本 `await tools.fs_read(...)` | 执行成功，返回值 = 脚本 return；嵌套调用走同一闸门（deny 脚本可捕获） |
| AC-3 | 脚本内调用 bash 触发审批（ask 档） | InteractiveGate 挂起 | **真挂起**至 UI 裁决；allow 放行 / deny 脚本捕获错误继续 / 超时（`timeoutMs`）回落 deny |
| AC-4 | 脚本输出超 `maxOutput` | 返回 | 截断 + `…[truncated N chars]` 标注，多字节不切半个字符 |
| AC-5 | 脚本 `console.log` | 返回 | console 输出不进返回值、不进上下文 |
| AC-6 | 脚本死循环 / 超时 | `timeoutMs` 到期 | fail-closed 结构化错误，无宿主资源泄漏（runtime drop 干净） |
| AC-7 | 脚本尝试逃逸面（Function/原型链） | 执行 | 无 `process`/`require`/`os`/宿主对象泄漏（E2 负例同款钉板进正式测试） |

## 4. 设计

### 4.1 架构与模块

```mermaid
flowchart LR
    subgraph AgentLoop
      REG["Registry::execute('code')"]
    end
    subgraph codemode.rs
      HOST["SandboxHost（AsyncContext per call）"]
      BR["桥接：async IIFE + Promise::into_future"]
      OPL["@options 解析 + 截断/超时"]
    end
    REG --> HOST --> BR
    BR -- "tools.<name>(args)" --> GATE["同一 ApprovalGate 实例（挂起桥接）"]
    GATE --> EXEC["registry::execute（真实分发含 mcp_*）"]
    OPL --> OUT["ToolOutput：仅脚本返回值"]
```

- 沙箱宿主每次调用新建 `AsyncRuntime` + `AsyncContext`（调用结束 drop ⇒ AC-6 无泄漏）；**复用**调用方的 `ToolContext` 各引用面（sandbox/gate/bash_config/net/role_policy）构造嵌套执行。
- 嵌套工具注册：`Func::new(Async(move |args| async move { registry.execute(..., ctx_clone) }))`——闸门取**同一实例**（spike E2 模式 + 真实面重验）。
- 真挂起：`InteractiveGate` 的 `PromptHook` 为同步回调；P1 引入 `PendingGate` 适配层——嵌套路径下经 `tokio::sync::oneshot` 把问题投给 UI 任务并 await 回执，顶层交互语义不变（T2 核心工程量）。

### 4.2 接口契约

- `code` 工具 schema：`{"script": "…", "options": {"maxOutput": 20000, "timeoutMs": 30000}}`（options 可选，缺省取 `codeTool` 配置）。
- 返回：脚本 return 的字符串化（非字符串 JSON 序列化）+ 截断标注；错误结构化（`ToolErrorCode` 新增 `CodeScriptFailed` / `CodeTimeout`）。
- 配置：`codeTool.maxOutput`（缺省 20000）、`codeTool.timeoutMs`（缺省 30000）、`codeTool.exposure`（缺省 `deferred`）。

### 4.3 数据模型与迁移

无 journal schema 变更；`code` 调用按既有 ToolCall/ToolResult 行记录（`tool=name "code"`），嵌套工具调用**逐条**经 `registry::execute` 自然落既有审批/记账面（台账、denials 快照照常生效）。回滚：配置 exposure 改 `disabled` 或移除注册即可，无数据迁移。

### 4.4 关键流程

见 §4.1 图。审批挂起时序：脚本调用 → 闸门判定 ask → oneshot 投递 UI → 脚本 Promise pending → 裁决回执 → Allow/Deny 回到脚本。

### 4.5 边界与异常

空脚本 / 非 IIFE 语法错 / return 非字符串 / 嵌套工具名不存在 / 沙箱内 panic（catch_unwind 包裹）/ UI 侧进程退出（oneshot 断线 ⇒ deny）/ `maxOutput=0` 视为未配置取缺省。

## 5. 测试计划

> TC-CM 前缀已被 #191 占用（留痕：`TC-CM-AC1-1`~`TC-CM-AC4-1`），本 Epic 改用 **`TC-CT<n>-<m>`**（Task 前缀）。

| TC | 对应 AC | 门禁类型 | 步骤 | 期望 |
|----|---------|----------|------|------|
| TC-CT1-* | AC-1/2 | 功能（单测） | deferred 缺省零变化 + 配置提升后嵌套读写 | 全绿 |
| TC-CT2-* | AC-3 | 功能（单测，oneshot 脚本化裁决） | ask 挂起三臂（allow/deny/timeout） | 真挂起语义 + 回落正确 |
| TC-CT3-* | AC-4/5 | 功能 | 截断多字节 + console 隔离 | 全绿 |
| TC-CT4-* | AC-6/7 | 功能 | 超时/死循环 + 逃逸负例矩阵 | fail-closed 无泄漏 |
| TC-CT5-* | AC-2/3 | API 集成 | 经 AgentLoop 真实工具面端到端脚本 | 台账/记账照常生效 |

覆盖率要求：单元 ≥ 95%（轻轨口径不下降；发布门恢复硬阈值）。

## 6. 任务拆分

| Task | 内容 | 依赖 | 产出 | 验收 |
|------|------|------|------|------|
| T1 | `codemode.rs` 沙箱宿主 + `code` 注册（deferred 缺省）+ 配置 | — | TC-CT1 | AC-1/2 |
| T2 | `PendingGate` 挂起桥接（oneshot + 超时回落） | T1 | TC-CT2 | AC-3 |
| T3 | `@options` 解析 + 截断 + console 隔离 | T1 | TC-CT3 | AC-4/5 |
| T4 | 超时/逃逸负例矩阵 + runtime drop 卫生 | T1 | TC-CT4 | AC-6/7 |
| T5 | AgentLoop 集成端到端 + 文档（tool 描述 / README / ADR-045 状态回填） | T1–T4 | TC-CT5 | 全 AC |

```mermaid
flowchart LR
  T1 --> T2
  T1 --> T3
  T1 --> T4
  T2 & T3 & T4 --> T5
```

## 7. 风险与回滚

| 风险 | 概率/影响 | 缓解 | 回滚 |
|------|-----------|------|------|
| C 依赖（QuickJS-ng）进 workspace 构建链 | 中/中 | 发布门重评构建影响；cargo audit（T5 前置） | exposure=disabled 移除注册面 |
| 嵌套审批挂起死锁（UI 未消费 oneshot） | 低/高 | 超时回落 deny（AC-3）；TC-CT2 三臂钉板 | 同上 |
| 依赖审计发现 CVE | 低/高 | T5 前置 `cargo audit` + QuickJS-ng CVE 检索，发现即阻断收口 | 同上 |

## 8. 评分与 Checklist

- 基线分：100
- 扣分台账：（时间 / 阶段 / 事由 / 扣分 / 记录人）
- [x] 设计完成
- [x] 测试计划完成
- [x] issue-reviewer 评审通过（glm-5.3）——**业主代行**（本会话无子代理工具，同 #191 先例；2026-11-22 业主审读全文后明示批准，无未决 finding）
- [x] 业主批准
- [ ] 门禁落地
- [ ] 任务拆分并建立 docs/tasks/issue-{ID}.md
- [ ] 单元测试 ≥ 95% 且 AC 全覆盖
- [ ] 验收测试评级 ≥ B
- [ ] PR 评审干净
- [ ] 文档与版本号更新
