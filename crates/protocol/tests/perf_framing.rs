//! **帧层性能证据 harness** —— Issue #67 · TT-6 / §4.6-B / TC-T1-20（**★ 证据，非判据**）。
//!
//! # 定位（为什么本文件**不参与 rc**）
//!
//! Epic §4.11 把四类指标的**端到端**判定交给 T2 / T11（`scripts/gate.sh` 的 `perf` 门禁判据原文 =
//! 「Epic §4.11 的四类指标测量 harness 齐备（**T11/T2 起**）」）⇒ **T1 不得**把帧层墙钟数字升格为门禁判据。
//! 本合同 §4.6-B 明确：本 harness 的作用是**为 T2/T11 的预算提供输入**、并保证**帧层不吃光预算**，
//! 超预算的处置是「**输出落盘 → S6 过目 → 登记 Epic #3 风险行**」，而**不是**让本 Issue 变红。
//!
//! 因此本文件的 rc 语义被**刻意切分**为两类断言（`clippy` / `rustc` 层面无任何 `#[allow]`）：
//!
//! | 类别 | 内容 | 是否影响 rc |
//! |---|---|---|
//! | **结构性断言**（确定性的） | 每轮恰 1000 帧、每帧恰 1 条 `Ok`、解码结果与合成源**逐字段相等**、样本非空且非全零、计时器实测分辨率 > 0、判据函数在「预算内 / 预算外」两侧都取到预期值 | **是**（真实缺陷必须让本用例失败） |
//! | **预算判据**（墙钟的） | 每轮 p99 < 3ms、编码吞吐 ≥ 20,000 帧/s | **否**（仅**打印** `WITHIN_BUDGET` / `OVER_BUDGET`，按 §4.6-B 走风险登记） |
//!
//! 这不构成「空断言」：结构性断言足以让 harness 在被测实现损坏时**必失败**（见
//! `tc_t1_20_budget_verdict_is_not_vacuous` 与 `tc_t1_20_synthetic_source_is_deterministic_and_varied`），
//! 而预算数字走**落盘 + 人读**通道（§4.6-B）。
//!
//! # 为什么**不用** `#[ignore]`（对任务简报的两个可选方案的取舍，如实登记）
//!
//! 简报给出「`#[ignore]` **或**独立 target」两个选项。本文件选择**第三个**：**照常参与
//! `cargo test --workspace`（不加 `#[ignore]`）**，理由：
//!
//! 1. 简报指定的复跑命令是 `cargo test -p soxbot-protocol --release --test perf_framing -- --nocapture`
//!    —— **没有** `--ignored` ⇒ 若加 `#[ignore]`，该命令会「跑 0 个用例、静默绿」，**证据失效**；
//! 2. 独立 target（`tests/perf_framing.rs` 本身就是独立 target）已满足「不侵入 `conformance` 目标」；
//!    再加 `#[ignore]` 只会让**常规门禁完全不执行**本 harness ⇒ 结构性断言**永不生效**（等于被删除）；
//! 3. 本 harness 在 **debug** profile 下也只需约 1 秒（合成源、无模型/网络）⇒ 对 `unit` 门禁的
//!    时间开销可接受（实测值见 `docs/tasks/issue-67.md` §5.8）；
//! 4. 预算判据**不影响 rc** ⇒ 不存在「debug 慢 ⇒ `cargo test --workspace` 变红」的风险。
//!
//! # 测量口径（**唯一**，取自 §4.6-B 已登记规格；不得自创）
//!
//! | 项 | 口径 |
//! |---|---|
//! | 样本 | 每轮 **1000 帧 × 20 轮**，**前 2 轮丢弃**（共跑 **22** 轮） |
//! | 事件源 | **合成**（确定性 LCG + 尺寸阶梯），**不依赖模型 / 网络 / 文件 / 子进程** |
//! | 时钟 | 单调 `Instant`（`std`；macOS 上基于 `mach_absolute_time`，结算单位 1ns） |
//! | 统计 | **每一轮各自**的 p99 都必须达标 ⇒ **不做跨轮聚合**（避免「取哪组」的裁量） |
//! | 分位数 | **nearest-rank**（升序排序后 `idx = ⌈n·p/100⌉ − 1`，下标从 0 起；n = 1000 ⇒ p50 = 第 500 个、p99 = 第 990 个） |
//! | 帧解析延迟 | **单帧一次 `feed`**（该帧的完整 wire 字节一次喂入）的墙钟耗时；**逐帧**计时 ⇒ 1000 个样本/轮 |
//! | 编码吞吐 | `frame::encode` 阶段（1000 次 `encode` + 结果容器 push）/ 该阶段墙钟 ⇒ 帧/s |
//! | 量化误差 | 声明：`Instant` 结算单位 1ns、每次测量 2×`now()` 开销 < 100ns ⇒ 相对 3ms **不可辨识**；**实测**分辨率由 `measure_timer_resolution()` 打印（`min_nonzero_delta` 为量子**上界**估计） |
//! | 环境 | 沿用 Epic §4.11：测量期**接电**、**与录屏互斥**、记录**环境快照**（本文件打印快照行；电源/录屏状态由执行者**人工填入落盘日志**） |
//!
//! # 合成事件源与「帧解析」的代表性（边界，**如实登记**）
//!
//! 合成事件源只产生 `Envelope{ seq, body: SessionMessageDelta }`，文本尺寸取阶梯
//! `{0, 16, 64, 256, 1024, 4096}` 字节（含**空 payload 边界**与 4 KiB 级块）。
//! 它**不覆盖**：大帧尾部（接近 4 MiB）、未知字段、分片乱序粘包——前两者的性能证据属 T11（§4.6-B 未要求）。
//!
//! 输出经 `std::io::stdout()` **直写**（与 `tests/conformance.rs` 的 `harness::line` 同法）：
//! libtest 的线程局部捕获会让裸跑（无 `--nocapture`）看不到数字，直写则**任何调用方式下都可见**。
//!
//! # 复跑
//!
//! ```text
//! cargo test -p soxbot-protocol --release --test perf_framing -- --nocapture | tee target/perf-protocol-<date>.log
//! ```

#![deny(clippy::wildcard_enum_match_arm)]

use std::io::Write as _;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use soxbot_protocol::frame::{self, FrameDecoder, LENGTH_PREFIX_BYTES};
use soxbot_protocol::v1;

/// 每轮帧数（§4.6-B）。
const FRAMES_PER_ROUND: usize = 1000;
/// 前置丢弃轮数（§4.6-B：**前 2 轮丢弃**）。
const ROUNDS_DISCARDED: usize = 2;
/// 计入统计的轮数（§4.6-B：20 轮）。
const ROUNDS_MEASURED: usize = 20;
/// 总轮数 = 2 + 20 = **22**（§4.6-B）。
const ROUNDS_TOTAL: usize = ROUNDS_DISCARDED + ROUNDS_MEASURED;

/// 预算：帧解析 **p99 < 3ms**（= Epic §4.11 首事件延迟 30ms 的 **10%**；§4.6-B）。
const PARSE_P99_BUDGET: Duration = Duration::from_micros(3_000);
/// 预算：编码吞吐 **≥ 20,000 帧/s**（= Epic §4.11 注入率 1000 events/s 的 **20×**；§4.6-B）。
const ENCODE_FPS_BUDGET: f64 = 20_000.0;

/// 合成事件的文本尺寸阶梯（字节）——含 **0**（空 payload 边界）与 4 KiB 级块。
const PAYLOAD_SIZES: [usize; 6] = [0, 16, 64, 256, 1024, 4096];

/// 文本内容字母表（确定性填充，避免全同字符造成的 protobuf 退化）。
const TEXT_ALPHABET: &[u8] = b"soxbot-perf-framing-evidence-0123456789-ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// 计时器分辨率测量的迭代次数。
const TIMER_PROBES: usize = 10_000;

/// 直写 stdout 的一行（越过 libtest 的捕获，保证落盘日志可见）。
macro_rules! evidence {
    ($($arg:tt)*) => {{
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        let _ = writeln!(out, $($arg)*);
        let _ = out.flush();
    }};
}

/// 确定性合成事件源（LCG；**不依赖模型 / 网络 / 随机库**）。
struct SyntheticSource {
    state: u64,
}

impl SyntheticSource {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// 下一伪随机数（**取高位**：LCG 低位周期短、质量差）。
    fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state >> 33
    }

    /// 下一个 `Envelope`（尺寸按阶梯均匀抽样；内容确定性）。
    fn envelope(&mut self, seq: u64) -> v1::Envelope {
        let size = PAYLOAD_SIZES[(self.next_u64() % PAYLOAD_SIZES.len() as u64) as usize];
        let text = deterministic_text(size);
        v1::Envelope {
            seq,
            body: Some(v1::envelope::Body::SessionMessageDelta(
                v1::SessionMessageDelta {
                    session_id: format!("s-{}", seq % 8),
                    run_id: "r-1".to_string(),
                    message_id: format!("m-{seq}"),
                    text,
                    done: size == 0,
                },
            )),
        }
    }
}

/// 确定性文本（长度 = `size`；周期填充 `TEXT_ALPHABET`）。
fn deterministic_text(size: usize) -> String {
    let mut text = String::with_capacity(size);
    for k in 0..size {
        text.push(TEXT_ALPHABET[k % TEXT_ALPHABET.len()] as char);
    }
    text
}

/// 单轮统计（**每轮各自**的 p50/p99 与吞吐 —— §4.6-B 的「唯一统计口径」）。
struct RoundStats {
    parse_p50: Duration,
    parse_p99: Duration,
    encode_fps: f64,
    decode_fps: f64,
    wire_bytes: usize,
}

/// nearest-rank 分位数（升序排序；`idx = ⌈n·p/100⌉ − 1`，下标 0 起）。
fn percentile(samples: &mut [Duration], p: u32) -> Duration {
    assert!(!samples.is_empty(), "分位数样本不得为空（空样本 = 空断言）");
    samples.sort_unstable();
    let n = samples.len();
    let idx = (n * p as usize).div_ceil(100).saturating_sub(1).min(n - 1);
    samples[idx]
}

/// 跑一轮：① 合成 1000 帧（窗口外）→ ② 计时 `encode` → ③ 逐帧计时 `feed` + 结构断言。
fn run_round(source: &mut SyntheticSource, seq_base: u64) -> RoundStats {
    // ① 合成事件源（**计时窗口之外**：合成/字符串构造不进任何被测量窗口）。
    let envelopes: Vec<v1::Envelope> = (0..FRAMES_PER_ROUND)
        .map(|i| source.envelope(seq_base + i as u64 + 1))
        .collect();

    // ② 编码阶段（**计时**：含每次 `encode` 的分配与结果容器 push —— 真实调用路径）。
    let mut frames: Vec<Vec<u8>> = Vec::with_capacity(FRAMES_PER_ROUND);
    let encode_start = Instant::now();
    for envelope in &envelopes {
        frames.push(frame::encode(envelope));
    }
    let encode_elapsed = encode_start.elapsed();

    let wire_bytes: usize = frames.iter().map(Vec::len).sum();

    // ③ 解析阶段（**逐帧计时**：每次 `feed` = 该帧完整 wire 字节）。
    let mut decoder = FrameDecoder::new();
    let mut latencies: Vec<Duration> = Vec::with_capacity(FRAMES_PER_ROUND);
    let decode_start = Instant::now();
    for bytes in &frames {
        let start = Instant::now();
        let outcomes = decoder.feed(bytes);
        let elapsed = start.elapsed();
        latencies.push(elapsed);
        // 结构断言（确定性；断言开销落在计时窗口**之外**的语句上）
        assert_eq!(
            outcomes.len(),
            1,
            "每帧必须恰好产出 1 条结果（实际 {}）",
            outcomes.len()
        );
    }
    let decode_elapsed = decode_start.elapsed();

    // 结构断言：1000 帧全部 `Ok` 且与合成源**逐字段相等**（正确性并入同一轮，避免"只测速度不测对错"）。
    let mut decoder = FrameDecoder::new();
    let mut decoded_count = 0usize;
    for (i, bytes) in frames.iter().enumerate() {
        let mut outcomes = decoder.feed(bytes);
        let outcome = outcomes.pop().expect("每帧必须产出 1 条结果");
        let decoded =
            outcome.unwrap_or_else(|err| panic!("第 {i} 帧解析失败：{err:?}（TCP 上的静默丢帧）"));
        assert!(
            outcomes.is_empty(),
            "第 {i} 帧产出多于 1 条结果（帧边界切分错误）"
        );
        assert_eq!(decoded, envelopes[i], "第 {i} 帧往返后与合成事件源不一致");
        decoded_count += 1;
    }
    assert_eq!(
        decoded_count, FRAMES_PER_ROUND,
        "解码帧数不等于每轮帧数（丢帧）"
    );
    assert!(
        latencies.iter().any(|d| !d.is_zero()),
        "全部解析延迟样本为 0 ⇒ 计时机制失效（空断言风险）"
    );
    // 分帧喂入后解码器必须回到空闲（无残留尾巴）—— 帧边界口径的直接证据。
    assert!(decoder.is_idle(), "解码器在整轮流结束后非空闲（残留尾巴）");

    // 分位数（就地排序；nearest-rank）
    let mut sorted = latencies;
    let parse_p50 = percentile(&mut sorted, 50);
    let parse_p99 = percentile(&mut sorted, 99);

    RoundStats {
        parse_p50,
        parse_p99,
        encode_fps: frames_per_second(FRAMES_PER_ROUND, encode_elapsed),
        decode_fps: frames_per_second(FRAMES_PER_ROUND, decode_elapsed),
        wire_bytes,
    }
}

/// 帧/s（`elapsed == 0` 视为「超出计时分辨率」⇒ 返回 `f64::INFINITY`，不得伪造成 0）。
fn frames_per_second(frames: usize, elapsed: Duration) -> f64 {
    let seconds = elapsed.as_secs_f64();
    if seconds <= 0.0 {
        return f64::INFINITY;
    }
    frames as f64 / seconds
}

/// 判据函数（**纯函数**，便于用「预算内 / 预算外」两侧输入证明非空断言）。
fn within_budget(p99: Duration, encode_fps: f64) -> (bool, bool) {
    (p99 < PARSE_P99_BUDGET, encode_fps >= ENCODE_FPS_BUDGET)
}

/// 计时器实测分辨率（量子**上界**估计）：连续两次 `Instant::now()` 的最小**非零**间隔。
struct TimerResolution {
    min_nonzero: Duration,
    zero_delta_successors: usize,
    probes: usize,
}

/// 实测计时器分辨率（§4.6-B 要求的「报告须打印实测的计时器分辨率」）。
fn measure_timer_resolution(probes: usize) -> TimerResolution {
    let mut min_nonzero = Duration::MAX;
    let mut zero_delta_successors = 0usize;
    let mut prev = Instant::now();
    for _ in 0..probes {
        let now = Instant::now();
        let delta = now.saturating_duration_since(prev);
        if delta.is_zero() {
            zero_delta_successors += 1;
        } else if delta < min_nonzero {
            min_nonzero = delta;
        }
        prev = now;
    }
    TimerResolution {
        min_nonzero,
        zero_delta_successors,
        probes,
    }
}

/// 环境快照（Epic §4.11：记录环境快照）。电源/录屏状态**无法程序化判定**，由执行者人工补记。
fn environment_snapshot() -> String {
    let epoch_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!(
        "os={} arch={} profile={} frame_count_per_round={FRAMES_PER_ROUND} rounds_total={ROUNDS_TOTAL} \
         (discard {ROUNDS_DISCARDED} + measure {ROUNDS_MEASURED}) epoch_secs={epoch_secs} \
         \n  NOTE: Epic §4.11 要求「测量期接电 + 与录屏互斥」——该两项**无法程序化判定**，须人工在落盘日志补记",
        std::env::consts::OS,
        std::env::consts::ARCH,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
    )
}

/// **TC-T1-20（§4.6-B）**：帧层性能**证据** harness（22 轮 × 1000 帧；**预算判据不参与 rc**）。
#[test]
fn tc_t1_20_perf_framing_evidence() {
    evidence!("=== perf_framing（Issue #67 · TT-6 / §4.6-B / TC-T1-20）★ 证据，非判据 ===");
    evidence!("env: {}", environment_snapshot());
    evidence!(
        "budget: parse_p99 < {:.3}ms ; encode_throughput >= {:.0} frames/s",
        PARSE_P99_BUDGET.as_secs_f64() * 1_000.0,
        ENCODE_FPS_BUDGET
    );

    let timer = measure_timer_resolution(TIMER_PROBES);
    evidence!(
        "timer: min_nonzero_delta={:?} ({}ns) zero_delta_successors={}/{} probes ; declared: Instant 结算单位 1ns（macOS mach_absolute_time），2×now() 开销 < 100ns ⇒ 相对 3ms 不可辨识（§4.6-B）",
        timer.min_nonzero,
        timer.min_nonzero.as_nanos(),
        timer.zero_delta_successors,
        timer.probes
    );
    assert!(
        !timer.min_nonzero.is_zero() && timer.min_nonzero != Duration::MAX,
        "实测计时器分辨率必须 > 0（否则计时机制不可用 ⇒ 后续全部数字无效）"
    );

    evidence!(
        "round | phase      | frames | p50_us      | p99_us      | encode_fps | decode_fps | wire_bytes"
    );

    let mut source = SyntheticSource::new(0x5A6B_7C8D_9E0F_1122);
    let mut measured: Vec<RoundStats> = Vec::with_capacity(ROUNDS_MEASURED);
    let mut total_wire_bytes = 0usize;
    for round in 1..=ROUNDS_TOTAL {
        let stats = run_round(&mut source, (round as u64 - 1) * FRAMES_PER_ROUND as u64);
        total_wire_bytes += stats.wire_bytes;
        let discarded = round <= ROUNDS_DISCARDED;
        evidence!(
            "{round:>5} | {:<10} | {FRAMES_PER_ROUND:>6} | {:>11.3} | {:>11.3} | {:>10.0} | {:>10.0} | {:>10}",
            if discarded { "DISCARDED" } else { "MEASURED" },
            micros(stats.parse_p50),
            micros(stats.parse_p99),
            stats.encode_fps,
            stats.decode_fps,
            stats.wire_bytes
        );
        if !discarded {
            measured.push(stats);
        }
    }

    // 统计口径：**每轮各自**都必须达标（不取跨轮聚合）⇒ 取「最坏轮」做判据（比聚合更严）。
    let worst_p99 = measured
        .iter()
        .map(|s| s.parse_p99)
        .max()
        .expect("measured 非空（20 轮）");
    let best_p99_ns = measured
        .iter()
        .map(|s| s.parse_p99)
        .min()
        .expect("measured 非空（20 轮）");
    let worst_p50 = measured
        .iter()
        .map(|s| s.parse_p50)
        .max()
        .expect("measured 非空（20 轮）");
    let min_encode_fps = measured
        .iter()
        .map(|s| s.encode_fps)
        .fold(f64::INFINITY, f64::min);
    let max_encode_fps = measured
        .iter()
        .map(|s| s.encode_fps)
        .fold(0.0_f64, f64::max);
    let (parse_ok, encode_ok) = within_budget(worst_p99, min_encode_fps);
    let per_round_ok = measured
        .iter()
        .filter(|s| within_budget(s.parse_p99, s.encode_fps) == (true, true))
        .count();

    evidence!(
        "PERF SUMMARY  rounds_measured={ROUNDS_MEASURED} rounds_discarded={ROUNDS_DISCARDED} frames={}",
        ROUNDS_MEASURED * FRAMES_PER_ROUND
    );
    evidence!("PERF SUMMARY  wire_bytes_total={total_wire_bytes}");
    evidence!(
        "PERF SUMMARY  parse_p99_us: worst={:.3} best={:.3} ; parse_p50_us_worst={:.3}",
        micros(worst_p99),
        micros(best_p99_ns),
        micros(worst_p50)
    );
    evidence!(
        "PERF SUMMARY  encode_fps: min={:.0} max={:.0}",
        min_encode_fps,
        max_encode_fps
    );
    evidence!(
        "PERF SUMMARY  rounds_within_budget(both)={per_round_ok}/{ROUNDS_MEASURED} (每轮各自达标口径)"
    );
    evidence!(
        "PERF VERDICT  metric=parse_p99 worst_us={:.3} budget_us={:.3} within_budget={parse_ok}",
        micros(worst_p99),
        PARSE_P99_BUDGET.as_secs_f64() * 1_000_000.0
    );
    evidence!(
        "PERF VERDICT  metric=encode_throughput min_fps={:.0} budget_fps={ENCODE_FPS_BUDGET:.0} within_budget={encode_ok}",
        min_encode_fps
    );
    evidence!(
        "PERF VERDICT  overall={} (★ 证据非判据：本裁决**不进 rc**；若 OVER_BUDGET ⇒ 按 §4.6-B 登记 Epic #3 风险行，不得调阈值/改口径)",
        if parse_ok && encode_ok {
            "WITHIN_BUDGET"
        } else {
            "OVER_BUDGET"
        }
    );

    // ★ 结构性断言（影响 rc）：样本规模必须与 §4.6-B 登记规格**逐一相等** ——
    //   样本被悄悄改小（凑数）会使证据失效。
    assert_eq!(measured.len(), ROUNDS_MEASURED, "计入统计的轮数不符");
    assert_eq!(ROUNDS_TOTAL, 22, "总轮数必须 = 22（2 丢弃 + 20 计入）");
    assert!(total_wire_bytes > 0, "wire 字节总数为 0 ⇒ 合成源失效");
}
/// **TC-T1-20 自检①**：合成事件源**确定性 + 尺寸有界覆盖**（反「空断言」：
/// 若源退化为恒定小帧，前面的 p99 数字将不再代表阶梯负载）。
#[test]
fn tc_t1_20_synthetic_source_is_deterministic_and_varied() {
    let mut a = SyntheticSource::new(42);
    let mut b = SyntheticSource::new(42);
    let envelopes_a: Vec<v1::Envelope> = (1..=FRAMES_PER_ROUND as u64)
        .map(|i| a.envelope(i))
        .collect();
    let envelopes_b: Vec<v1::Envelope> = (1..=FRAMES_PER_ROUND as u64)
        .map(|i| b.envelope(i))
        .collect();
    assert_eq!(envelopes_a, envelopes_b, "同种子必须产出完全相同的序列");

    let mut sizes: Vec<usize> = envelopes_a
        .iter()
        .map(|envelope| match &envelope.body {
            Some(v1::envelope::Body::SessionMessageDelta(delta)) => delta.text.len(),
            other => panic!("合成源必须恒发 SessionMessageDelta，实际 {other:?}"),
        })
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    assert_eq!(
        sizes,
        PAYLOAD_SIZES.to_vec(),
        "尺寸阶梯必须被全覆盖（含 0 与 4096 两端）"
    );

    // 边界：空 payload 的帧也能**通过帧层往返**（length = 0 的 wire 前缀不得被误判为 EMPTY_FRAME）。
    let mut source = SyntheticSource::new(7);
    let empty = loop {
        let envelope = source.envelope(1);
        if let Some(v1::envelope::Body::SessionMessageDelta(delta)) = &envelope.body
            && delta.text.is_empty()
        {
            break envelope;
        }
    };
    let wire = frame::encode(&empty);
    // 边界口径：**空文本事件 ≠ 空帧** —— `length == 0`（wire 仅 4 字节）才是致命的 `EMPTY_FRAME`；
    // 空文本事件仍有非空 payload（`seq` + `body` 标签 + 嵌套字段）。
    assert!(
        wire.len() > LENGTH_PREFIX_BYTES,
        "空文本事件的 wire 必须 > 4 字节"
    );
    let declared = u32::from_be_bytes([wire[0], wire[1], wire[2], wire[3]]) as usize;
    assert!(declared > 0, "空文本事件的 payload 不得为 0 字节");
    assert_eq!(
        declared,
        wire.len() - LENGTH_PREFIX_BYTES,
        "长度前缀语义 = payload 字节数（不含前缀自身）"
    );
    let mut decoder = FrameDecoder::new();
    let mut outcomes = decoder.feed(&wire);
    assert_eq!(outcomes.pop(), Some(Ok(empty)), "空 payload 帧往返失败");
    assert!(decoder.is_idle(), "空 payload 帧后解码器应空闲");
}

/// **TC-T1-20 自检②**：预算判据函数**非恒真/非恒假**（两侧输入都取到预期值 ⇒ 不参与 rc 的裁决仍有意义）。
#[test]
fn tc_t1_20_budget_verdict_is_not_vacuous() {
    // 预算内：p99 = 1µs、吞吐 = 100_000 帧/s
    assert_eq!(
        within_budget(Duration::from_micros(1), 100_000.0),
        (true, true),
        "预算内输入必须判为达标"
    );
    // 预算外（**恰好取到边界两侧**）：p99 = 3ms 本身**不**达标（严格 <），吞吐 = 19_999 帧/s 不达标
    assert_eq!(
        within_budget(PARSE_P99_BUDGET, ENCODE_FPS_BUDGET),
        (false, true),
        "p99 == 3ms 必须**不**达标（判据为严格 <）"
    );
    assert_eq!(
        within_budget(Duration::from_micros(2_999), 19_999.0),
        (true, false),
        "吞吐 19,999 帧/s 必须不达标"
    );
    assert_eq!(
        within_budget(Duration::from_secs(1), 20_000.0),
        (false, true),
        "吞吐恰 20,000 帧/s 必须达标（判据为 ≥）"
    );
}

/// 微秒（f64；打印用）。
fn micros(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000_000.0
}
