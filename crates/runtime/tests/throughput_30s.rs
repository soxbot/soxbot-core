//! §4.11 事件吞吐——**30s 全样本**批次（T13，#85）：AC-2 尾款。
//!
//! T11（#84）已按裁定以 1000 events 即时注入落了量级判定（`measure_s4_11`）；
//! 本文件按 Epic §4.11 **原规格**真测：**1000 events/s 持续 30s**（=30000
//! events），接收端断言**序号连续性（缺口 = 0）**。
//!
//! 执行（默认 `#[ignore]`，不进每轮 gate）：
//! ```text
//! cargo test -p soxbot-runtime --test throughput_30s -- --ignored --nocapture
//! # 或聚合入口：scripts/perf.sh --full
//! ```

use soxbot_protocol::v1;
use std::time::{Duration, Instant};
use tokio::time::MissedTickBehavior;

/// 合成 `session.message.delta` 事件体（确定性内容）。
fn delta_body(seq: u64) -> v1::envelope::Body {
    v1::envelope::Body::SessionMessageDelta(v1::SessionMessageDelta {
        session_id: "s-throughput-30s".to_string(),
        run_id: "r-throughput-30s".to_string(),
        message_id: format!("m-{seq}"),
        text: format!("δ{seq}"),
        done: false,
    })
}

/// TC-AC2（30s 全样本，§4.11 原规格）：1000 events/s × 30s ⇒ 缺口 = 0。
#[tokio::test(flavor = "multi_thread")]
#[ignore = "30s 全样本批次：cargo test -- --ignored 或 scripts/perf.sh --full"]
async fn throughput_30s_full_sample_zero_loss() {
    const TARGET_RATE_PER_S: u64 = 1000;
    const DURATION_SECS: u64 = 30;
    const TOTAL: u64 = TARGET_RATE_PER_S * DURATION_SECS; // 30000

    // #101-T5：总线有界背压化 ⇒ 本测试测吞吐（零丢失意图）需大容量构造。
    let bus = soxbot_runtime::dispatch::EventBus::with_backpressure(
        50_000,
        soxbot_runtime::dispatch::BackpressurePolicy::DropOldest,
    );
    let mut rx = bus.attach();

    // 注入端：1ms 间隔逐条发布；MissedTickBehavior::Skip 保证**速率不超发**
    //（落后时跳过补发、整体时长仍 ≥30s），发布总数由循环次数钉死 = 30000。
    let injector = tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(1));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        tick.tick().await; // 首跳立即到期，消费掉
        let mut published: u64 = 0;
        for _ in 0..TOTAL {
            tick.tick().await;
            published += 1;
            bus.publish_body(delta_body(published))
                .unwrap_or_else(|e| panic!("publish {published} 失败：{e}"));
        }
        published
    });

    // 接收端：序号连续性（缺口 = 收到的跳号数）。
    let receiver = tokio::spawn(async move {
        let t0 = Instant::now();
        let mut got: u64 = 0;
        let mut expect: u64 = 1;
        let mut gaps: u64 = 0;
        let mut first_seq: u64 = 0;
        while got < TOTAL {
            let env = rx.recv().await.expect("事件流");
            if got == 0 {
                first_seq = env.seq;
            }
            if env.seq != expect {
                gaps += 1;
            }
            expect = env.seq + 1;
            got += 1;
        }
        (got, gaps, first_seq, t0.elapsed())
    });

    let published = injector.await.expect("注入端任务");
    let (got, gaps, first_seq, elapsed) = receiver.await.expect("接收端任务");

    assert_eq!(published, TOTAL, "注入总数必须 = 30000");
    assert_eq!(got, TOTAL, "必须全部收到");
    assert_eq!(gaps, 0, "丢失数（缺口数）必须为 0——§4.11 判据");
    assert_eq!(first_seq, 1, "首条序号从 1 起（连续性锚点）");
    assert!(
        elapsed >= Duration::from_secs(29),
        "注入时长 {elapsed:?} < 29s——「持续 30s」不成立（Skip 语义应保证 ≥29s）"
    );
    println!(
        "throughput-30s: published={published} received={got} gaps={gaps} elapsed={elapsed:?}"
    );
}
