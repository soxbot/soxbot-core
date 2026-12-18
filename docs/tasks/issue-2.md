# Issue #2 — spike(media-render)：媒体预览渲染路径验证

- **状态**: in-progress
- **类型**: spike（首例基准；按 feature 模板标准评审与批准）
- **关联**: ADR-006（L2 决议）· ADR-008 · ADR-012（v4：M1 收口后、M2 之前执行）· ADR-013
- **一句话**: macOS 上双路径最小预览实测——(i) 平台原生媒体栈 vs (ii) Rust+wgpu 合成——按采数前登记的机械规则定 ADR-006 的 L2。
- **跟踪轨道**: 双轨·轻轨波次推进（T0–T10 线性链，不拆子 Issue——任务台账即本文件；波内记账 fastlane）

## 波次表（T0–T10 · 依赖与验收人见 Issue §6）

| 波 | Task | 内容 | 验收人 | 状态 |
|----|------|------|--------|------|
| W0 | **T0** | 流程补充：issue-guide §1/§7/§8 纳入 `spike` + `.github/ISSUE_TEMPLATE/spike.md`（五项必填） | 业主 | ✅ 本波·**业主已验收（2026-09-29）** |
| W1 | T1 | 统一素材与场景脚本（MR-1.1–1.8 + 每帧烧录帧号 + 固定种子序列 + S2 瞬态窗口落盘） | 主 Agent | ✅ 素材 3×10s 生成 + 核对清单 24/24 全过（VUI 三标·脉冲 ±1 采样） |
| W1 | T2 | harness（`measure.sh` + `measure.test.sh` 统计自校验 + 环境快照自动化） | 主 Agent | ✅ 自校验 17/17 全过（mock 端到端 S1/S2/S3 + validate 双向一致） |
| W2 | T3 | 路径 (i)：AVFoundation + Metal 最小预览（release；`CAMetalLayer`，MR-1.12） | 主 Agent | ✅ `2f6b332` |
| W2 | T4 | 路径 (ii)：Rust+wgpu → 原生 surface 嵌入（release；解码栈 MR-1.11 钉死 VideoToolbox） | 主 Agent | ✅ `d7f5867` |
| W3 | T5 | 场景一致性核对（A 类 MR 项 + MR-1.14 回调语义） | test-acceptor | ✅ C 级 49/100（10 findings·9/12 过·报告 /tmp/t5-review-report.md；F1/F2 High 处置见 W3.5） |
| W3 | T6 | 指标采集（120 判定样本 + 快照逐条关联；缺失作废重采） | 主 Agent | 🟡 基建可复现性已修（`8f2498d`·build.sh+探针入库）；**阻塞：Ghostty 未授「辅助功能」**（screen_capture 已 OK）——授权后 `bash collect_all.sh --injection cgevent` 即采 |
| W3 | T7 | M5a 胶水行数（tokei，列明排除项）+ M5b 风险清单起草 | **业主终审 M5b** | ✅ 288/800 行 + **M5b 终审完成（2026-10-04）·两路径各 6 条全「可解决（有成本）」⇒ M5b 达标**（见下记录节） |
| W3.5 | 修正迭代 | T5 F1/F2 High + F3/F5 Medium 修复 + 遮挡门禁（主 Agent） | 主 Agent | ✅ 见 fastlane |
| W3 | T8 | 报告 + ADR-006 L2 决议（命中规则 3 必须报业主，禁止 Agent 自判） | 主 Agent | ⏸ **阻塞于 T6**（M1–M4 无判定数据 ⇒ 「缺失即 Fail」不可出结论）·M5b 终审已先行完成 |
| W4 | T9 | 洁净环境复现校验（删全部构建产物从零复跑；禁止作者自证） | test-acceptor | ☐ |
| W4 | T10 | 环境处置记录（ffmpeg / Rust crate 版本快照、依赖处置） | 主 Agent | ☐ |

## 业主待确认清单（2026-09-29 业主「确认」：三项全批准·T0 验收通过·W1 开工）

| # | 事项 | 阻塞 | 状态 |
|----|------|------|------|
| 1 | **阈值数值**（§4.3：M1 ≤0.5% / M2 ≤1 帧 / M3 ≤50ms / M4 CPU ≤2.0 核·RSS ≤800MB / M5a ≤800 行） | ~~T6 采数前~~ | ✅ 已确认（业主 2026-09-29） |
| 2 | **门禁豁免**（spikes/media-render 豁免 ≥95% 覆盖率 + 五条补偿证据） | ~~T3/T4 前~~ | ✅ 已批准（业主 2026-09-29·S3 口径） |
| 3 | **证据归档策略**（§5.5：录屏不入 git / CSV·截图 ≤2MB 入库 / SHA-256 台账） | ~~T6 前~~ | ✅ 已确认（业主 2026-09-29） |

## T7 记录：M5a 胶水构成（登记载体·test-acceptor 前置结论采纳）

**胶水面**（路径(ii)，登记于 2026-09-29 采数前）：

| 构成 | 文件 | 行数 | 说明 |
| --- | --- | --- | --- |
| Swift 宿主 | `player-wgpu/host/main.swift` | 246 | NSWindow/CAMetalLayer 装配·FFI 声明·事件转发·window.json 证据面 |
| FFI 面 | `player-wgpu/engine/src/ffi.rs` | 42 | extern 声明（engine_new/start/signal/key/click/drag_end/resize/done/free + ffmpeg/VT/CV 桥） |
| **合计** | | **288** | **阈值 800（业主已批）→ 达标** |

**排除项**（此前仅在提交信息自称，现正式入登记载体）：

| 排除 | 行数 | 依据 |
| --- | --- | --- |
| `player-wgpu/engine/c/engine_ffi.c` | 240 | ffmpeg 9 结构体知识封装（产品化按当时 ffmpeg API 重写并评审，无复用价值） |
| `engine/src/{decoder,render,audio,artifacts,scenario,engine}.rs` | — | 复用引擎代码（解码/合成/时钟/产物），非胶水 |
| `player-avfoundation/**` | — | 路径(i) 非 M5a 对象 |

**M5b 风险清单草案（业主终审项·6 条）**：

1. **wgpu 版本耦合**：零拷贝桥依赖 wgpu-hal metal `texture_from_raw` 与 `SurfaceTargetUnsafe::CoreAnimationLayer`——wgpu 大版本升级可能破坏（缓解：桥层隔离在 render.rs，升级面小）
2. **遮挡敏感性**：wgpu surface 对被遮挡窗口报 `Occluded` 且零呈现（本轮实证）；(i) Metal 直呈不受影响——产品化需定策略（遮挡暂停 vs 持续呈现），ADR-006 报告必须载明
3. **Space/多屏行为**：`canJoinAllSpaces` 为采数口径；产品化窗口策略需重审（1920×1080 基线在小屏受 AppKit 钳制→畸变）
4. **音频时钟漂移**：cpal 回调样本计数为主时钟，与真实输出的长期偏差未测（spike 窗口 ≤60s 不暴露；产品化需漂移补偿设计）
5. **ffmpeg 9 API 面**：C shim 封装 AVFrame/VT 解码知识，ffmpeg 升级需重审（字段改名/ABI）
6. **shader 手写 709 数学**：BT.709 系数在 WGSL 手写（与(i) Metal 同系数）——产品化色彩管理需系统级校验（MR-1.17 记录不调整口径已覆盖 spike）

## T8 前置：M5b 终审记录（业主 2026-10-04 裁决「全部按建议」）

**判级标准**（§4.3 预登记·不得重定义）：可解决（有成本）= 有已知技术路径且不改架构；**无法解决** = 无路径 / 需改架构 / 弃需求 / 不可接受的运行时或平台依赖。

### (ii) 侧（Rust+wgpu）——T7 草案 6 条

| # | 风险 | 判级 |
| --- | --- | --- |
| 1 | wgpu 版本耦合（`texture_from_raw` / `CoreAnimationLayer`，桥层隔离在 `render.rs`） | 可解决（有成本） |
| 2 | 遮挡敏感性（wgpu surface 报 `Occluded` 零呈现；(i) 不受影响）——产品化需定遮挡策略 | 可解决（有成本） |
| 3 | Space/多屏（`canJoinAllSpaces` 为采数口径；小屏 AppKit 钳制致畸变） | 可解决（有成本） |
| 4 | 音频时钟漂移（cpal 样本计数 vs 真实输出长期偏差未测） | 可解决（有成本） |
| 5 | ffmpeg 9 API 面（C shim 封装 AVFrame/VT 知识，升级需重审 ABI） | 可解决（有成本） |
| 6 | WGSL 手写 BT.709（产品化需系统级色彩校验） | 可解决（有成本） |

### (i) 侧（AVFoundation+Metal）——T8 补充 6 条（两路径对称要求）

| # | 风险 | 判级 |
| --- | --- | --- |
| 1 | **双份实现维护成本**：合成器/timeline 需 macOS 与 Windows 各写一份（ADR-013 L3 原生 UI 既定代价） | 可解决（有成本） |
| 2 | **CAMetalLayer 手动管线**：禁用 `AVPlayerLayer` 捷径以获得 presented drawable 回调（MR-1.12 测量前提） | 可解决（有成本） |
| 3 | **跨语言契约一致性**：Swift/ObjC 与 Rust core 不共享类型/产物模型，需契约维护 | 可解决（有成本） |
| 4 | **平台 API 演进**：AVFoundation/VideoToolbox/Metal 随 macOS 版本变化，需跟版重审 | 可解决（有成本） |
| 5 | **A/V 同步与 seek 精度**：各平台语义独立，M2/M3 需逐平台独立验证 | 可解决（有成本） |
| 6 | **S2 音频语义跨路径分歧**（T5-F4：(i) 音频跟随活跃轨 vs (ii) 恒 seg1）——产品化需统一口径 | 可解决（有成本） |

### 终审结论

两路径**各 6 条、全部「可解决（有成本）」、无「无法解决」级项** ⇒ **M5b 达标**（两路径对称满足）。

> 注：M5b 达标 ≠ L2 定案。L2 须待 T6 采得 M1–M4 后按 §4.3 规则 1→2→3 机械判定；T8 不得抢跑。

## 记账

| 日期 | 波 | commit | 事项 | 门禁 |
|------|----|--------|------|------|
| 2026-09-28 | W0 | d40a374 | T0 落地：issue-guide 纳入 spike + spike.md 模板 + 本台账建档 | standard/ci-check/unit/coverage |
| 2026-09-29 | W0+ | — | 业主「确认」：三项待确认全批准·T0 验收通过·W1 开工 | — |
| 2026-09-29 | W1a | （见 fastlane） | T1：场景固化（种子 20260929）+ 素材生成（Pillow 管线·ffmpeg 9 无 drawtext 的替代路线）+ 核对清单 24/24 | 本笔后跑 |
| 2026-09-29 | W1b | （见 fastlane） | T2：harness（measure.sh/metrics.py/sample_cpu.py/mock_player.py）+ 自校验 17/17（含 M4 负核数修复：exec 包裹 + cputime 单调包络） | 本笔后跑 |
| 2026-09-29 | W2a | `3acdc34` | T1 口径修正（采数前重登记）：S1 合成流行语义钉死（expected 3595·boundary 5）+ frames.csv 行语义 + W2 实现约定（窗口/回调/注入/活跃轨）——原登记 3585 混用逐轨接缝与单流基数（MR-1.9 缺陷） | ci-check ✓ |
| 2026-09-29 | W2b | `2f6b332` | T3 路径(i)：AVFoundation+Metal 最小预览（AVComposition 锁步 + CVDisplayLink/渲染线程分离 + decode-ahead/present(at:) 网格 + self/cgevent 双注入 + colorspace 证据）——实测 3600tick@60Hz·boundary=5 精中·S2 10 跳·S3 25 步·m1_drop=1.22%（submission-vs-latch 缺口 1~3% 如实登记·T6 受控复核）·m4=0.109 核/132MB·m3=108.4ms | ci-check ✓ |
| 2026-09-29 | W2c | `d7f5867` | T4 路径(ii)：Rust+wgpu→原生 surface 嵌入（MR-1.11 栈全通：ffmpeg9+VT→CVPixelBuffer→IOSurface→wgpu-hal 零拷贝 + cpal 主时钟 + WGSL 709 同数学 + 循环语义 + cgevent + resize FFI）——实测 S1 counted=3595 精中 M1=0.0%·S2 10 跳·S3 中位 16.8ms·零拷贝探针 100/100 | ci-check ✓ |
| 2026-10-04 | W3 | `8f2498d` | T6 基建可复现性修复（build.sh + tcc_probe 源码入库 + collect_all 探针路径修正）——TCC 实测：screen_capture OK·accessibility **NO**（阻塞 cgevent 采集） | locale-robust/ci-check ✓ |
| 2026-10-04 | W3 | （本笔） | T7 M5b 终审（业主「全部按建议」）：(ii) 侧 6 条 + (i) 侧补 6 条，全部「可解决（有成本）」⇒ M5b 达标；T8 阻塞于 T6 | ci-check |
