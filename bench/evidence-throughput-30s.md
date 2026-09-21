# §4.11 事件吞吐 · 30s 全样本 —— 实测证据（AC-2 尾款）

| 项 | 值 |
|---|---|
| 执行 | `cargo test -p soxbot-runtime --test throughput_30s -- --ignored --nocapture` |
| 日期 | T13 批次（#85，feat/85-e2e 分支） |
| 结果 | **published=30000 received=30000 gaps=0 elapsed=30.00051275s** |
| 判据 | 1000 events/s × 30s ⇒ 缺口 = 0 且时长 ≥29s |
| 判定 | **PASS**（缺口 0；时长 30.0005s ≥29s） |

注入端 `MissedTickBehavior::Skip` 保证速率不超发；接收端按序号链断言连续性。
落位：`crates/runtime/tests/throughput_30s.rs`（`#[ignore]`，`scripts/perf.sh --full` 聚合）。
