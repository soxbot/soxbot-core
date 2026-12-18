//! spike(codemode) E1：rquickjs 异步桥接可行性（Issue #191 / MR-1~MR-3, MR-8）。
//!
//! 验证：脚本内 `tools.<name>(args)` 调用 Rust 异步工具（tokio）能正确驱动
//! completion，含 `Promise.allSettled` 并行且无死锁/串行化。
//!
//! 桥接模式（dbg 探路确认）：QuickJS eval 不支持 top-level await ⇒ 用
//! async IIFE 包裹脚本，`eval::<Promise, _>` 拿到 Promise 后
//! `into_future()` 在 Rust 侧 await（由 `async_with` 调度循环驱动）。

use std::time::Instant;

use rquickjs::{AsyncContext, AsyncRuntime, Promise, Result, function::{Async, Func}};
use tokio::time::sleep;

/// MR-1：E1 工具集——`sleep_ms(u64)->String` / `echo(String)->String`，
/// Rust `async fn`，tokio multi-thread runtime。
async fn sleep_ms(ms: u64) -> String {
    sleep(std::time::Duration::from_millis(ms)).await;
    format!("slept {ms}ms")
}

async fn echo(s: String) -> String {
    s
}

/// 在 globalThis 上注册 `tools` 对象：{ sleep_ms, echo }（经 `Func::new(Async(..))`
/// 包装，调用返回 JS Promise）。
async fn setup_tools(ctx: &AsyncContext) -> Result<()> {
    ctx.with(|ctx| {
        let global = ctx.globals();
        let tools = rquickjs::Object::new(ctx.clone())?;
        tools.set("sleep_ms", Func::new(Async(sleep_ms)))?;
        tools.set("echo", Func::new(Async(echo)))?;
        global.set("tools", tools)?;
        Ok::<_, rquickjs::Error>(())
    })
    .await
}

/// MR-2①：串行——`await tools.echo(await tools.sleep_ms(200))`（async IIFE）。
#[tokio::test(flavor = "multi_thread")]
async fn e1_serial_bridge() -> Result<()> {
    let rt = AsyncRuntime::new()?;
    let ctx = AsyncContext::full(&rt).await?;
    setup_tools(&ctx).await?;

    let t0 = Instant::now();
    let out: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval("(async () => await tools.echo(await tools.sleep_ms(200)))()")?;
            p.into_future::<String>().await
        })
        .await?;
    let elapsed = t0.elapsed();

    assert_eq!(out, "slept 200ms");
    // 串行单次 sleep 至少 200ms；不设上界（非性能判定）。
    assert!(elapsed.as_millis() >= 200, "serial: {elapsed:?}");
    Ok(())
}

/// MR-2② / MR-3：并行——`Promise.allSettled(5 × tools.sleep_ms(200))`，
/// 总耗时 ∈ [200, 600)ms 宽区间（防死锁/防串行化，非性能判定）。
#[tokio::test(flavor = "multi_thread")]
async fn e1_parallel_all_settled() -> Result<()> {
    let rt = AsyncRuntime::new()?;
    let ctx = AsyncContext::full(&rt).await?;
    setup_tools(&ctx).await?;

    let t0 = Instant::now();
    let out: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval(
                r#"
                (async () => {
                    const rs = await Promise.allSettled([
                        tools.sleep_ms(200), tools.sleep_ms(200), tools.sleep_ms(200),
                        tools.sleep_ms(200), tools.sleep_ms(200),
                    ]);
                    return JSON.stringify(rs.map(r => r.status));
                })()
            "#,
            )?;
            p.into_future::<String>().await
        })
        .await?;
    let elapsed = t0.elapsed();

    assert_eq!(out, r#"["fulfilled","fulfilled","fulfilled","fulfilled","fulfilled"]"#);
    let ms = elapsed.as_millis();
    assert!(
        ms >= 200 && ms < 600,
        "parallel total {ms}ms not in [200, 600) — serialised or deadlocked?"
    );
    Ok(())
}
