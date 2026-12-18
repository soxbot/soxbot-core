# spike(codemode) — rquickjs 沙箱异步桥接与审批面复用

> **Issue**：[#191](https://github.com/soxbot/soxbot-core/issues/191) · **决策载体**：ADR-045
> **性质**：一次性技术验证（spike）——**不入 workspace**，不合入产品

## 结论（T5 判定，按 Issue §4.3 机械规则）

| 规则 | 条件 | 结果 |
| --- | --- | --- |
| **规则 1** | E1 ∧ E2 ∧ E3 全部断言通过 | ✅ **命中** |

**ADR-045 = rquickjs 可行，P1 Epic 可立案。**

## 复现（AC-4）

```sh
cd spikes/codemode
cargo test --release
```

期望：**10 passed, 0 failed**（0.2s 量级）。连跑 5 次结果一致（确定性断言，无性能阈值采样）。

环境：macOS / Rust 1.96.0 / rquickjs 0.14.0 / tokio 1.x multi-thread。

## 实验与断言

| 实验 | 断言 | 状态 |
| --- | --- | --- |
| **E1** 异步桥接（MR-1~3） | 串行 `await tools.echo(await tools.sleep_ms(200))` ⇒ `"slept 200ms"` | ✅ |
| | 并行 `Promise.allSettled(5 × sleep_ms(200))` ⇒ 全 fulfilled，总耗时 ∈ [200, 600)ms（防死锁/防串行化） | ✅ |
| **E2** 审批面复用（MR-4~6） | `auto` ⇒ 直接执行 | ✅ |
| | `deny` ⇒ 错误**可被脚本捕获**（try/catch）且脚本继续执行 | ✅ |
| | `ask` ⇒ pending 请求被记录（`["git push"]`）+ 无裁决时 fail-closed 回落 + 注入 Allow 后放行 | ✅ |
| | 逃逸负例：`Function` 构造器只看到授权 `tools`；无 `process`/`require`/`os`/`Deno`；`globalThis` 原型链无泄漏 | ✅ |
| **E3** 输出上限（MR-7） | 超限截断 + 标注（`…[truncated N chars]`，多字节字符安全）；console 输出不进返回值 | ✅ |

## ★ 桥接模式（本次 spike 的核心技术发现）

**QuickJS `eval` 不支持 top-level `await`**（会报 `SyntaxError: expecting ';'`），
必须用 **async IIFE 包裹 + `Promise::into_future()`**：

```rust
// 脚本侧：(async () => { ... await tools.x() ... })()
let p: Promise = ctx.eval("(async () => await tools.sleep_ms(200))()")?;
let out: String = p.into_future::<String>().await?;   // 由 async_with 调度循环驱动
```

工具注册面（异步工具）：

```rust
tools.set("sleep_ms", Func::new(Async(sleep_ms)))?;   // Func::new(Async(..)) 才实现 IntoJs
```

注意点（P1 立案时的实现清单）：
- `Async<T>` 只实现 `IntoJsFunc`，**不**实现 `IntoJs` ⇒ 必须包 `Func::new(..)` 才能 `Object::set`；
- `ctx.async_with(async |ctx| {..})` 的闭包返回值必须 `'static`（不能借用 `Ctx<'js>` 生命周外），
  因此 `eval` 出的值要先落 `String`/`Promise` 再返回；
- 异步工具返回 `Result<T, E>` ⇒ JS 侧得到 resolve/reject；`Err` 以 JS 异常形式 throw，可被 `try/catch` 捕获；
- `async_with` 的调度循环（`core/src/context/async/future.rs`）会 poll 根 future + 跑 pending jobs
  + 驱动 tokio 工具 future ⇒ **无需自建事件循环**（这是本次验证的最大成本不确定性，已排除）。

## E2 审批快照与真实面的偏差（须记入 ADR-045）

| 维度 | spike 快照 | core 真实面（`crates/core/src/tools/approval.rs`） |
| --- | --- | --- |
| 判定枚举 | `Decision::{Allow, Deny{reason}}` | 同构（已核） |
| 闸门 trait | `approve_bash(&self, &str) -> Decision` | 完整面含 `approve_bash_assessed` / `approve_net` / `denials` |
| `ask` 挂起 | `Mutex<Option<Decision>>` 模拟裁决注入 | `InteractiveGate` + `PromptHook`（UI 注入闭包）+ `AtomicBool` always_allow |
| 越界评估 | 无 | `BashAssessment`（write_class / out_of_scope） |
| 拒绝台账 | 无 | `LedgerGate::denials()` → `RunReport` |

结论：**形状可复用**（沙箱内嵌套调用能走到同一形状的闸门），但 P1 立案时必须用真实面重验，
特别是 `approve_bash_assessed`（越界评估）与 `PromptHook` 的异步等待语义（真实面里脚本需真正挂起到用户回答）。

## 文件

| 文件 | 内容 |
| --- | --- |
| `src/e1_async_bridge.rs` | E1 异步桥接（2 测试） |
| `src/e2_approval_reuse.rs` | E2 审批面复用 + 逃逸负例（4 测试） |
| `src/e3_output_limit.rs` | E3 输出上限（4 测试，含 2 单测） |
| `Cargo.toml` | 独立 crate，`[workspace]` 脱离父 workspace |

证据日志：`docs/design/decisions/evidence/spike-codemode/`。
