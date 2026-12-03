# spike(media-render) harness — #2-T2

测量 harness 与**播放器契约**。判定口径的唯一登记载体是 [`fixtures/scenarios.json`](fixtures/scenarios.json)（采数前登记，TC-AC2-2/3）；阈值已业主确认（2026-09-29，见 `docs/tasks/issue-2.md`）。

## 播放器契约（T3 路径(i) / T4 路径(ii) 必须实现；`mock_player.py` 为参考实现）

```
<player> --scenario <scenarios.json> --scenario-name S1|S2|S3 --sample-dir <dir>
```

| 产物 | 内容 | 用于 |
| ------ | ------ | ------ |
| `frames.csv` | 每呈现帧一行 `presented_at_ns,logical_id,boundary`；**行语义（W2a 修正登记）：每行 = 一个呈现的合成帧（vsync drawable）**；`logical_id` 跨循环稳定：S1 = 脉冲基准轨 `t0:f<帧>`（MR-1.2 A/V 基准）、S2 = 当前活跃（被跳）轨 `t<轨>:f<帧>`；**循环接缝后首个合成帧 `boundary=1`**（三轨同钟锁步→接缝重合） | M1（MR-1.1：boundary 不计分子/分母） |
| `ready.json` | 原子更新：`first_presented_ns`（首帧）/ `last_seek_seq` / `last_first_presented_ns` | harness 10ms 轮询面（MR-1.15，沿用 #1 ready.json 模式） |
| `seeks.jsonl` | S2 每次 seek 一行 `{seq,track,target_s,at_ns}` | T6 M2 对齐 |
| `latency.jsonl` | S3 每步 `{step,injected_ns,first_presented_ns}`（T6 由 CGEvent 注入器写 `injected_ns`；mock 模拟） | M3 |

## 用法

```bash
# 构建辅助二进制（cg_injector / tcc_probe / occlusion_check；产物入 bin/，不入库）
bash harness/build.sh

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

- **W2 播放器实现约定（T3/T4 同构，MR-1.9/1.12/1.14/1.15）**：
  - **窗口与布局（MR-1.12）**：基线窗口内容 1920×1080；视频面 = 独立 surface 全窗（无 UI 覆盖层）；S1 = 2×2 网格（t0 左上·t1 右上·t2 左下·1:1 半尺寸无畸变），S2/S3 = 活跃轨全窗；两路径一致
  - **呈现回调（MR-1.14）**：路径 (i) = `MTLDrawable.addPresentedHandler`（真实上屏后触发，`presented_at_ns` = handler 触发时的墙钟）；路径 (ii) = wgpu `present()` 返回时刻（提交至合成器语义，无逐 drawable 上屏回调）——差异写入 T5/T8 报告
  - **注入方式（MR-1.15）**：播放器自驱（`--s2-injection self --s3-injection self`，默认；S3 的 `injected_ns` = 内部派发墙钟，mock 对齐）与 CGEvent 外注（`cgevent`：键 1/2/3 切活跃轨、视频区点击 = seek 至 x 映射时刻、拖动 = scrub；`latency.jsonl` 的 `injected_ns` 置 null 由 T6 注入器落盘合并）；S2/S3 外注时 x→时间映射 = `(x−内容左沿)/内容宽×10s`，两路径同构
  - **S3 活跃轨 = t0**（脉冲基准轨；场景 JSON 无 track 字段，登记于此）；S2 活跃轨 = 跳转目标轨（mock 对齐：仅呈现被跳轨）
  - **S2 音频语义跨路径分歧（T5-F4 登记）**：路径(i) 音频跟随活跃轨（跳后即静音轨）vs 路径(ii) 音频恒为 seg1（主时钟+脉冲基准轨，静音轨切换等价）——M2 判定场景为 S1（恒 t0 脉冲轨），此分歧不影响判定；T8 报告披露，产品化（ADR-006）需统一
  - **遮挡语义（T6 实证登记）**：路径(ii) wgpu surface 对被遮挡窗口报 `Occluded` 且零呈现（行缺失属环境遮挡非媒体丢失）；路径(i) Metal 直呈不受遮挡影响——T6 采集窗口必须可见（window.json `on_screen` 门禁），ADR-006 报告载明
  - **M5a 胶水构成与排除项登记载体** = `docs/tasks/issue-2.md` §T7 记录（288/800 行；`c/engine_ffi.c` 240 行登记排除）

- **M1** = (expected_counted − 非boundary实呈) / expected_counted；S1 期望 **3595**（3600 − 5 接缝帧；W2a 修正：原登记 3585=3600−15 混用逐轨接缝计数与单流期望基数，完美播放器会得出负掉帧率——合成流口径下接缝帧 = LOOPS−1 = 5，修改依据 `gen/make_scenarios.py` 文件头 + MR-1.9，**采数前重登记**，阈值不动）
- **M3** = 注入 → 首帧更新（墙钟，10ms 轮询量化误差 ≤10ms 声明）
- **M4** = Δcputime/Δwall（**pgid 进程树聚合**代理口径，含同组子进程；**cputime 单调包络**：成员中途退出不回吐已耗 CPU——sh 包裹层瞬态成员曾致负核数，launch 已改 `bash -c "exec …"` 双保险；RSS 取窗口内树和峰值）——若 T4 采用独立 Rust 进程 + 原生宿主，采样时必须并入同组（MR-1.16/M4：否则系统性低估）
- **M2**（T6 交付）：MR-1.16 手段 = 每帧烧录帧号 + 音频脉冲轨 + ≥120fps 采集 + 离线比对；量化误差 ≤8.3ms 声明
  - **M2 管线现状（W3-T6 进行中，`harness/m2_capture.swift` + `m2_compare.py`）**：
    - ✅ 采集器（SCK 窗口级 `desktopIndependentWindow`，帧号区裁剪 + **自适应锚点**——AppKit 可能把 1920×1080 基线钳制到 1440pt 显示区（T5-F3 实证复现），固定右下裁剪会全落黑区）；产物 `frames.bin`/`frames.idx.jsonl`/`audio.wav`/`meta.json`
    - ✅ 比对器（逐位识别 + 素材原件模板库 + 绝对帧号索引配对）；**合成域自校验 4/4 全过**（`m2_compare.test.py`：零漂移/+10ms/-20ms/5%丢帧+噪声，测回真值误差 ≤0.01ms）
    - ⏳ **真机缺口 1（采集帧率）**：窗口级 SCK 交付率受窗口所在显示器刷新率约束——60Hz 外接屏实测 81.8/101.2/104.9/108.5fps 波动，**MR-1.16 的 ≥120fps 在 60Hz 呈现屏上不可达**；120Hz 内置屏窗口级实测 165-189fps 达标，但 MR-1.12 基线 1920×1080 在内置屏 visibleFrame（1728×1084）内放不下 → **两约束互斥，须业主重登记口径**（候选：窗口级采集+120Hz 屏+缩减基线 / 60Hz 屏+量化误差如实声明 ~10ms）
    - ⏳ **真机缺口 2（音频采集）**：SCK `desktopIndependentWindow` filter + `capturesAudio=true` 实测 **0 音频样本**（窗口级 filter 不采集音频；MR-1.16 需屏幕级 filter 或独立音频面）——音频侧脉冲轨提取未在真机验证
    - ✅ 已实证可工作部分：锚点定位、字形识别（逐位，识别率 70% 真机样本）、投影切位、素材模板库构建
    - 缺口收口方案登记于 issue-2.md T6 行；**不重登记不采数**（MR-1.9：采数前重登记）

## 现状（W1 收口时点）

- ✅ T1：素材生成/核对（`gen/`）；✅ T2：本 harness + 自校验全绿
- ✅ T3 路径(i)：`player-avfoundation/`（Swift·AVComposition+CAMetalLayer·presented handler 口径）
- ✅ T4 路径(ii)：`player-wgpu/`（Rust 引擎 cdylib + Swift 薄宿主·MR-1.11 栈零拷贝·present 返回口径）
- ⏳ CGEvent 注入器 + M2 采集比对 → T6；S4 定性走查（(ii) 已备 resize FFI）
- mock `--speed` 仅测试夹具；真实播放器恒速 1
