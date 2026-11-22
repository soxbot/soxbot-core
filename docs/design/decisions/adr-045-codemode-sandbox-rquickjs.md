# ADR-045: codemode 沙箱引擎选型——rquickjs 可行性确认（P0 spike 结论）

- 状态：**accepted**（P0 spike #191 判定规则 1 命中；P1 Epic #192 已落地——状态见 §3.5 P1 实施回填）
- 日期：2026-11-22
- 关联：#191（P0 spike，本轮）、#173 M1（TOOL_TABLE 动态化）、#174 T1（exposure 三档 + tool_search）、roadmap 挂起清单「codemode 唤醒条件」、`spikes/codemode/`（证据代码，不入 workspace）

## 1. 背景与问题

roadmap 挂起清单登记：codemode（QuickJS 沙箱代码执行工具）的唤醒条件为「#173 M1 + #174 落地后评估」。两项均已收口，评估结论（2026-11-22 会话留痕）：收益真实（大输出工具脚本内过滤、多工具并行编排、只有脚本输出进上下文），成本集中在沙箱——两个硬骨头：**异步桥接**与**审批面复用**。P1 Epic 立案与否取决于此，故先立 P0 spike（#191）验证。

## 2. 实验结果（证据见 `spikes/codemode/README.md` 与 evidence/）

E1–E3 共 10 项确定性断言全部通过（连跑 5 次一致）：

| 实验 | 验证点 | 结果 |
| --- | --- | --- |
| E1 | Rust async 工具（tokio）在脚本内可 await；`Promise.allSettled` 5×并行无死锁/无串行化 | ✅ |
| E2 | `auto`/`deny`/`ask` 三档审批语义在沙箱嵌套调用下保持；`deny` 错误可捕获、脚本可继续；`ask` pending 记录 + fail-closed 回落 | ✅ |
| E2 负例 | `Function` 构造器/原型链无宿主逃逸面（无 `process`/`require`/`os`） | ✅ |
| E3 | 输出超限截断 + 标注（多字节安全）；console 不进返回值 | ✅ |

**判定：按 #191 §4.3 机械规则，规则 1 命中 ⇒ rquickjs 可行，P1 Epic 可立案。**

## 3. 决策

### 3.1 引擎选型：rquickjs 0.14（锁定 0.14.x）

- **采用**：`rquickjs 0.14` + `futures` feature。C 依赖（QuickJS-ng）带来的工程风险已由 E1–E2 实证排除：异步桥接**无需自建事件循环**（`async_with` 调度循环自带 poll 根 future + pending jobs 驱动）。
- **不选 Wasmtime-JS / 自研 JS 子集解释器**：前者体积与集成成本高一个量级，后者开发成本不可控且语义兼容性无保障——两者作为备选保留在 #191 风险表，无需启用。

### 3.2 桥接模式（P1 实现规范）

```
脚本 = async IIFE 包裹（QuickJS eval 不支持 top-level await）
eval::<Promise, _> → Promise::into_future::<T>() → Rust 侧 await
异步工具注册 = Func::new(Async(f))（Async 单独不实现 IntoJs）
```

### 3.3 审批面复用模式（P1 实现规范）

沙箱内嵌套工具调用**必须走与顶层完全相同的闸门实例**（spike E2 已验证形状可复用）。P1 立案时以真实面重验两处：

1. `approve_bash_assessed`（越界/write_class 评估）在嵌套调用路径的接线；
2. `InteractiveGate` + `PromptHook` 的**真挂起语义**——spike 用 `Mutex<Option<Decision>>` 模拟裁决注入，真实面需脚本挂起至用户回答（预计经 tokio oneshot / watch channel 桥接，属 P1 实现范围）。

### 3.4 分期（P1 Epic 的裁剪基线）

- **P1 最小 codemode**：脚本执行 + `tools.<name>()`（同步与异步工具）+ `@options` 输出上限 + 仅脚本输出进上下文；
- **P2 并行与治理**：`allSettled` 并行驱动已实证可用（E1），deferred 工具脚本面、嵌套 usage 上卷；
- **P3 模型调用/store**：`models.*`、`store/load`（视实际需求，不在本 ADR 决议内）。

## 4. 后果

- 正面：P1 立案的最大技术不确定性（沙箱异步桥接 + 审批复用）已实证排除；soxbot 侧 `exposure`/`tool_search` 基建与 codemode 天然互补（deferred 工具脚本可调、不进 prompt）。
- 代价：引入 C 依赖（QuickJS-ng）进构建链——`spikes/codemode` 目前独立编译，P1 落地时进入 workspace `crates/`，需在发布门重新评估构建影响。
- 风险登记：rquickjs 沙箱逃逸（unsafe C 面）——E2 负例仅验证了 JS 层无内置逃逸路径，P1 落地前建议做一次依赖审计（`cargo audit` + QuickJS-ng CVE 检索）。
- 复现：`cd spikes/codemode && cargo test --release` ⇒ 10 passed（确定性）。

### 3.5 P1 实施回填（#192，2026-11-23）

P1 Epic 已按本 ADR 落地，两处与原案的**偏差与修订**（判定依据见 #192 T1 留痕）：

1. **桥接模式收敛为同步**：§3.2 的 `AsyncRuntime`/`async_with` 桥**未迁移**——core 无 tokio（依赖白名单红线），P1 收敛为同步 QuickJS `Runtime` + 中断处理器。脚本侧 `await`/`Promise` 编排移交 P2（届时随执行模型一并决策）。
2. **审批复用由「tokio oneshot 桥」改为 owned seam**：QuickJS native 闭包 `'static` 约束（`Ctx<'js>` Invariant 实测）+ workspace `forbid(unsafe_code)` ⇒ 借用注册非法。落地形态：runtime 把 registry/闸门 move 进 `Arc`（同一实例），`CodeSeam` owned executor 体内构造嵌套 `ToolContext`——闸门/台账同源不变，§3.3 两条重验项均闭合（assessed 路径经真实面、ask 档真挂起经既有阻塞桥 + `PendingGate` 脚本预算超时回落 deny）。

**依赖审计（T5 前置阻断项，2026-11-23）**：`cargo audit`（v0.23.0）全量通过——rquickjs 零命中；捆绑 QuickJS-ng **0.16.2**（`QJS_VERSION_*` 实测），NVD 登记的 13 条 quickjs-ng CVE 影响面全部止于 0.16.0 之前，捆绑版本在影响面外。既有 7 条 finding（rustls/libsqlite3/rustix/tokio/webpki）经 `git show v0.7.0:Cargo.lock` 对照为基线存量，非本批引入、不属本 Epic 范围。

## 5. 证据索引

- 代码：`spikes/codemode/`（E1 `e1_async_bridge.rs` / E2 `e2_approval_reuse.rs` / E3 `e3_output_limit.rs`）
- 运行日志：`docs/design/decisions/evidence/spike-codemode/run-20261122.log`
- 立案文档：Issue #191（判定规则前置登记 §4.3）
- 技术发现记录：`spikes/codemode/README.md`「桥接模式」节
