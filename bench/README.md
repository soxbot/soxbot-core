# bench/ —— §4.11 性能指标落位（T13，#85）

门禁入口：`scripts/perf.sh`（默认快路径；`--full` 追加 30s 全样本）。

| §4.11 指标 | 落位 | 执行 | 判据 |
|---|---|---|---|
| 首事件延迟（<30ms） | `crates/runtime/tests/measure_s4_11.rs` | `scripts/perf.sh`（快路径 `--include-ignored`，#170-M3） | N=20 丢前 2，中位数 <30ms |
| 事件吞吐·量级 | `crates/runtime/tests/measure_s4_11.rs` | 同上 | 1000 events，缺口=0 |
| 事件吞吐·**30s 全样本** | `crates/runtime/tests/throughput_30s.rs` | `cargo test -p soxbot-runtime --test throughput_30s -- --ignored` | 30000 events @1000/s，缺口=0，时长 ≥29s |
| 取消时效（≤100ms 且 active=0） | `crates/runtime/tests/measure_s4_11.rs` | 同上 | N=20 丢前 2，中位数 ≤100ms |
| 发布端预算（<250ms / 50 发） | `crates/runtime/tests/budget_wallclock.rs` | `scripts/perf.sh`（快路径 `--include-ignored`，#170-M3 迁出） | 慢消费者在场，50 次 publish <250ms（F7） |
| 取消释放预算（≤100ms） | `crates/runtime/tests/budget_wallclock.rs` | 同上 | cancel→active=0，N=20 中位数 ≤100ms |
| 帧层性能（T1 补充） | `crates/protocol/tests/perf_framing.rs` | `cargo test -p soxbot-protocol --test perf_framing` | 1000 帧 ×20 轮，p99<3ms |
| 并发客户端 | `docs/design/e2e-walkthrough.md`（TC-AC11-4） | 真机走查（验收批次） | 互不串扰 + 排队可见提示 |
| 慢消费者 p99 基线对照（#108-T6·AC-6/F7 收口） | `crates/runtime/tests/f7_slow_consumer_p99.rs` | `cargo test -p soxbot-runtime --test f7_slow_consumer_p99 -- --ignored` | 快面 stall p99<100ms · 慢面 ≥100ms 且 ≥10× 基线 · 丢弃可观测 · 零发布失败；证据落档 `bench/f7-slow-consumer-p99-evidence.md` |
| SP5 cache-hit/成本量化（#101 AC-4） | `crates/core/tests/sp5_cache_probe.rs` | `cargo test -p soxbot-core --test sp5_cache_probe -- --ignored --nocapture` | 真云探针（JINGYUAN_API_KEY）；机制层可量化必达；命中数值落档 `bench/sp5-cache-hit-evidence.md`（当前网关面不暴露缓存 ⇒ 0%，如实记录） |
| token 基线（agent-autonomy-loop S3，Q5=A） | `crates/core/tests/token_baseline.rs` | `scripts/perf.sh`（快路径，`PERF_GUARD_SHOW` 透传 `[token]` 行） | 固定合成语料 ⇒ `[token] est=<n> cost_cny=<x> model=baseline-s3` 行必产出且可复现；口径 = `estimate_tokens` + `ModelPrice::cost`；**无网络、无硬阈值**（基线积累后由业主另定） |

**裁定（#84）**：M1a Run 事件传输骨架 = `EventBus`（bus 级 publish→recv）；agent→delta 端到端与 daemon 真执行 → T13/验收批次。
