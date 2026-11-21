//! spike(codemode) E3：输出上限截断 + console 隔离（Issue #191 / MR-7）。
//!
//! 验证：`max_output_chars` 超限 ⇒ 截断 + 标注；console 输出不进返回值，
//! 只回脚本 return 值（对齐 pi codemode 输出契约）。

use rquickjs::{AsyncContext, AsyncRuntime, Promise, Result};

/// MR-7①：超限截断 + 标注。
#[tokio::test(flavor = "multi_thread")]
async fn e3_output_truncation_marks_overflow() -> Result<()> {
    let rt = AsyncRuntime::new()?;
    let ctx = AsyncContext::full(&rt).await?;

    let max_chars: usize = 100;
    let out: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval(
                r#"
                (async () => {
                    // 生成 1000 字符的"工具输出"
                    let big = "x".repeat(1000);
                    return big;
                })()
            "#,
            )?;
            let raw: String = p.into_future::<String>().await?;
            Ok::<_, rquickjs::Error>(raw)
        })
        .await?;

    // 桥接层截断（Rust 侧，对齐 pi：超限截断 + 标注）
    let truncated = truncate_with_marker(&out, max_chars);
    let marker_len = MARKER_PREFIX.len() + 4 + MARKER_SUFFIX.len(); // 1000-100=900 为 3 位
    assert!(truncated.chars().count() <= max_chars + marker_len);
    assert!(truncated.starts_with('x'));
    let over = out.chars().count() - max_chars;
    assert!(truncated.contains(&format!("{MARKER_PREFIX}{over}{MARKER_SUFFIX}")));
    Ok(())
}

/// MR-7②：console 输出不进返回值——脚本 return 值才是唯一回传面。
#[tokio::test(flavor = "multi_thread")]
async fn e3_console_does_not_enter_result() -> Result<()> {
    let rt = AsyncRuntime::new()?;
    let ctx = AsyncContext::full(&rt).await?;

    // 注册 console（宿主收集面，不进返回值）
    let collected: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let sink = collected.clone();
    ctx.with(|ctx| {
        let global = ctx.globals();
        let console = rquickjs::Object::new(ctx.clone())?;
        console.set(
            "log",
            rquickjs::function::Func::new(move |msg: String| {
                sink.lock().unwrap().push(msg);
            }),
        )?;
        global.set("console", console)?;
        Ok::<_, rquickjs::Error>(())
    })
    .await?;

    let out: String = ctx
        .async_with(async |ctx| {
            let p: Promise = ctx.eval(
                r#"
                (async () => {
                    console.log("SHOULD-NOT-APPEAR-IN-RESULT");
                    return "clean-return";
                })()
            "#,
            )?;
            p.into_future::<String>().await
        })
        .await?;

    assert_eq!(out, "clean-return");
    assert!(!out.contains("SHOULD-NOT-APPEAR"));
    let logged = collected.lock().unwrap();
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0], "SHOULD-NOT-APPEAR-IN-RESULT");
    Ok(())
}

const MARKER_PREFIX: &str = "…[truncated ";
const MARKER_SUFFIX: &str = " chars]";

/// 截断 + 标注（桥接层语义快照；P1 立案时按真实面定稿格式）。
fn truncate_with_marker(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let kept: String = s.chars().take(max_chars).collect();
    let over = s.chars().count() - max_chars;
    format!("{kept}{MARKER_PREFIX}{over}{MARKER_SUFFIX}")
}

#[cfg(test)]
mod marker_unit {
    #[test]
    fn below_limit_passes_through() {
        assert_eq!(super::truncate_with_marker("abc", 10), "abc");
    }

    #[test]
    fn char_boundary_safe() {
        // 多字节字符不切半个字符
        let s = "你好".repeat(100);
        let t = super::truncate_with_marker(&s, 50);
        assert!(t.chars().count() <= 50 + super::MARKER_PREFIX.len() + 3 + super::MARKER_SUFFIX.len());
        assert!(t.contains('…'));
    }
}
