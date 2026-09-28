# spike(media-render) harness — #2-T2

测量 harness 与**播放器契约**。判定口径的唯一登记载体是 [`fixtures/scenarios.json`](fixtures/scenarios.json)（采数前登记，TC-AC2-2/3）；阈值已业主确认（2026-09-29，见 `docs/tasks/issue-2.md`）。

## 播放器契约（T3 路径(i) / T4 路径(ii) 必须实现；`mock_player.py` 为参考实现）

```
<player> --scenario <scenarios.json> --scenario-name S1|S2|S3 --sample-dir <dir>
```

| 产物 | 内容 | 用于 |
|------|------|------|
| `frames.csv` | 每呈现帧一行 `presented_at_ns,logical_id,boundary`；`logical_id` 跨循环稳定（`t<轨>:f<帧>`）；**循环接缝后首帧 `boundary=1`** | M1（MR-1.1：boundary 不计分子/分母） |
| `ready.json` | 原子更新：`first_presented_ns`（首帧）/ `last_seek_seq` / `last_first_presented_ns` | harness 10ms 轮询面（MR-1.15，沿用 #1 ready.json 模式） |
| `seeks.jsonl` | S2 每次 seek 一行 `{seq,track,target_s,at_ns}` | T6 M2 对齐 |
| `latency.jsonl` | S3 每步 `{step,injected_ns,first_presented_ns}`（T6 由 CGEvent 注入器写 `injected_ns`；mock 模拟） | M3 |

## 用法

```bash
# 采集（一条路径 × 一个场景；warmup 丢弃 + N 判定样本；快照逐样本落盘）
harness/measure.sh --bin "<player 命令模板>" --scenario fixtures/scenarios.json \
  --scenario-name S1 --label avfoundation --results harness/results --samples 20 --warmup 2

# 校验（3 场景 × 2 路径 × 20 = 120 判定样本单元；CSV↔样本目录双向一致）
harness/measure.sh validate --results harness/results

# 统计自校验（门禁豁免补偿证据①）
bash harness/measure.test.sh
```

CSV schema：`scenario,label,sample,metric,value,unit`（`sample` 形如 `sample-01`；`warmup-*` 不入判定）。
指标：S1 → `m1_drop`(%) / `m4_cores` / `m4_rss_mb`；S2 → `frames`（**M2 判定是 T6 采集面**：≥120fps 屏幕采集 + 离线比对，T2 仅记完整性哨兵）；S3 → `m3_ms`（中位数）。

## 口径登记（与 fixtures/scenarios.json 同源）

- **M1** = (expected_counted − 非boundary实呈) / expected_counted；S1 期望 3585（3600 − 15 接缝帧）
- **M3** = 注入 → 首帧更新（墙钟，10ms 轮询量化误差 ≤10ms 声明）
- **M4** = Δcputime/Δwall（**pgid 进程树聚合**代理口径，含同组子进程；**cputime 单调包络**：成员中途退出不回吐已耗 CPU——sh 包裹层瞬态成员曾致负核数，launch 已改 `bash -c "exec …"` 双保险；RSS 取窗口内树和峰值）——若 T4 采用独立 Rust 进程 + 原生宿主，采样时必须并入同组（MR-1.16/M4：否则系统性低估）
- **M2**（T6 交付）：MR-1.16 手段 = 每帧烧录帧号 + 音频脉冲轨 + ≥120fps 采集 + 离线比对；量化误差 ≤8.3ms 声明

## 现状（W1 收口时点）

- ✅ T1：素材生成/核对（`gen/`）；✅ T2：本 harness + 自校验全绿
- ⏳ T3/T4（真实播放器）→ W2；⏳ CGEvent 注入器 + M2 采集比对 → T6
- mock `--speed` 仅测试夹具；真实播放器恒速 1
