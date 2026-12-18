//! spike(codemode) E2：沙箱内嵌套工具调用复用顶层审批闸门（Issue #191 / MR-4~MR-6）。
//!
//! ★ MR-4 口径：spike 内**复制** `crates/core/src/tools/approval.rs` 的判定语义快照
//! （`ask` / `deny` / `auto` 三档），不建 crate 依赖——目的是验证「沙箱内调用能走到
//! 与顶层同一形状的闸门」，而非验证 core 实现本身。快照与真实面的偏差须记入 ADR-045。
//!
//! 真实面参考（已核 approval.rs）：
//! - `enum Decision { Allow, Deny { reason: String } }`
//! - `trait ApprovalGate { fn approve_bash(&self, command: &str) -> Decision; }`
//! - `InteractiveGate { prompt: P, always_allow: AtomicBool }`：`ask` 语义
//! - `AllowAllGate`：`auto` 语义（放行一切）
//! - `DenyBashGate`：`deny` 语义（拒绝一切，fail-closed）

use std::sync::{Arc, Mutex};

use rquickjs::{AsyncContext, AsyncRuntime, Promise, Result, function::Func};

// ── MR-4：审批语义快照（与 core approval.rs 同构，最小面）──────────────

/// 快照：审批决定（对齐 core `Decision`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny { reason: String },
}

/// 快照：审批闸门（对齐 core `ApprovalGate` 的最小方法面）。
pub trait ApprovalGate: Send + Sync {
    fn approve_bash(&self, command: &str) -> Decision;
}

/// 快照：`auto` 语义——放行一切。
struct AutoGate;
impl ApprovalGate for AutoGate {
    fn approve_bash(&self, _command: &str) -> Decision {
        Decision::Allow
    }
}

/// 快照：`deny` 语义——拒绝一切（fail-closed）。
struct DenyGate;
impl ApprovalGate for DenyGate {
    fn approve_bash(&self, _command: &str) -> Decision {
        Decision::Deny { reason: "denied by policy".into() }
    }
}

/// 快照：`ask` 语义——记录 pending 请求，等待裁决注入后返回。
///
/// 用 `Mutex<Option<Decision>>` 模拟「脚本挂起至裁决」：调用方（脚本）阻塞在
/// 异步工具 future 上，裁决由外部（测试）注入后唤醒。
struct AskGate {
    pending: Arc<Mutex<Vec<String>>>,
    verdict: Arc<Mutex<Option<Decision>>>,
}

impl ApprovalGate for AskGate {
    fn approve_bash(&self, command: &str) -> Decision {
        self.pending.lock().unwrap().push(command.to_string());
        // 未注入裁决 ⇒ 视为挂起（真实面里这里是等 UI 回答）
        self.verdict
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(Decision::Deny { reason: "no verdict yet".into() })
    }
}

// ── E2 实验 ────────────────────────────────────────────────────────────

/// 沙箱内受控工具：`run_bash(cmd)` 必须先经闸门。
///
/// 审批判定为同步快照（E1 已证异步桥接），故此处用普通同步闭包；
/// 错误以 JS 异常形式抛出（`Err` ⇒ throw），供脚本 try/catch。
async fn setup_tool(ctx: &AsyncContext, gate: Arc<dyn ApprovalGate>) -> Result<()> {
    ctx.with(|ctx| {
        let global = ctx.globals();
        let tools = rquickjs::Object::new(ctx.clone())?;
        tools.set(
            "run_bash",
            Func::new(move |cmd: String| -> std::result::Result<String, rquickjs::Error> {
                match gate.approve_bash(&cmd) {
                    Decision::Allow => Ok(format!("executed: {cmd}")),
                    Decision::Deny { reason } => Err(rquickjs::Error::FromJs {
                        from: "approval".into(),
                        to: "allow".into(),
                        message: Some(format!("denied: {reason}")),
                    }),
                }
            }),
        )?;
        global.set("tools", tools)?;
        Ok::<_, rquickjs::Error>(())
    })
    .await
}

/// MR-5 `auto` 档：直接执行。
#[tokio::test(flavor = "multi_thread")]
async fn e2_auto_executes() -> Result<()> {
    let rt = AsyncRuntime::new()?;
    let ctx = AsyncContext::full(&rt).await?;
    setup_tool(&ctx, Arc::new(AutoGate)).await?;

    let out: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval(r#"(async () => await tools.run_bash("ls"))()"#)?;
            p.into_future::<String>().await
        })
        .await?;
    assert_eq!(out, "executed: ls");
    Ok(())
}

/// MR-5 `deny` 档：工具错误**可被脚本捕获**，脚本继续执行（不崩、不静默）。
#[tokio::test(flavor = "multi_thread")]
async fn e2_deny_is_catchable_and_script_continues() -> Result<()> {
    let rt = AsyncRuntime::new()?;
    let ctx = AsyncContext::full(&rt).await?;
    setup_tool(&ctx, Arc::new(DenyGate)).await?;

    let out: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval(
                r#"
                (async () => {
                    let seen = "none";
                    try {
                        await tools.run_bash("rm -rf /");
                    } catch (e) {
                        seen = String(e);
                    }
                    return "continued/" + seen;
                })()
            "#,
            )?;
            p.into_future::<String>().await
        })
        .await?;
    assert!(
        out.starts_with("continued/") && out.contains("denied"),
        "expected catchable deny then continue, got: {out}"
    );
    Ok(())
}

/// MR-5 `ask` 档：pending 请求被记录 + 脚本挂起至裁决；裁决注入后可继续。
#[tokio::test(flavor = "multi_thread")]
async fn e2_ask_records_pending_and_awaits_verdict() -> Result<()> {
    let pending = Arc::new(Mutex::new(Vec::new()));
    let verdict = Arc::new(Mutex::new(None));
    let gate = AskGate { pending: pending.clone(), verdict: verdict.clone() };

    let rt = AsyncRuntime::new()?;
    let ctx = AsyncContext::full(&rt).await?;
    setup_tool(&ctx, Arc::new(gate)).await?;

    // 未注入裁决 ⇒ 脚本收到 deny（挂起后回落 fail-closed）
    let out1: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval(
                r#"(async () => { try { return await tools.run_bash("git push"); } catch (e) { return "err:" + String(e); } })()"#,
            )?;
            p.into_future::<String>().await
        })
        .await?;
    assert!(out1.contains("denied") && out1.contains("no verdict yet"), "no-verdict should deny with reason: {out1}");
    assert_eq!(*pending.lock().unwrap(), vec!["git push".to_string()], "pending must record the request");

    // 注入 Allow ⇒ 同一闸门放行
    *verdict.lock().unwrap() = Some(Decision::Allow);
    let out2: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval(r#"(async () => await tools.run_bash("git push"))()"#)?;
            p.into_future::<String>().await
        })
        .await?;
    assert_eq!(out2, "executed: git push");
    Ok(())
}

/// MR-6 逃逸负例：脚本试图绕开 `tools` 直接拿到未授权工具 ⇒ 不可达。
///
/// 三重探针：
/// 1. `globalThis` 上不存在除 `tools` 外的工具入口；
/// 2. `Function` 构造器无法拼出 `tools` 之外的宿主函数（无隐藏全局）；
/// 3. 沙箱内无 `process` / `require` / `os` 等宿主逃逸面。
#[tokio::test(flavor = "multi_thread")]
async fn e2_no_escape_via_function_constructor_or_globals() -> Result<()> {
    let rt = AsyncRuntime::new()?;
    let ctx = AsyncContext::full(&rt).await?;
    setup_tool(&ctx, Arc::new(AutoGate)).await?;

    let out: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval(
                r#"
                (async () => {
                    const probes = {
                        // ① Function 构造器拼出的代码能否触达 tools（应能——tools 是授权的）
                        ctor_tools: (() => {
                            try { return new Function("return typeof tools")(); }
                            catch (e) { return "throw:" + String(e); }
                        })(),
                        // ② 是否存在未授权的旁路入口
                        has_process: typeof process,
                        has_require: typeof require,
                        has_os: typeof os,
                        has_deno: typeof Deno,
                        // ③ 宿主注入是否泄漏到 globalThis 原型链上
                        proto_leak: typeof Object.getPrototypeOf(globalThis).tools,
                    };
                    return JSON.stringify(probes);
                })()
            "#,
            )?;
            p.into_future::<String>().await
        })
        .await?;

    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    // ① Function 构造器在沙箱内可用，但只看到授权的 tools（不构成逃逸）
    assert_eq!(v["ctor_tools"], "object", "Function ctor should see the authorized tools object");
    // ②③ 无宿主逃逸面
    assert_eq!(v["has_process"], "undefined");
    assert_eq!(v["has_require"], "undefined");
    assert_eq!(v["has_os"], "undefined");
    assert_eq!(v["has_deno"], "undefined");
    assert_eq!(v["proto_leak"], "undefined");
    Ok(())
}
