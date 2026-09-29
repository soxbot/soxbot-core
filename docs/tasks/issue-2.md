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
| W3 | T5 | 场景一致性核对（A 类 MR 项 + MR-1.14 回调语义） | test-acceptor | ☐ |
| W3 | T6 | 指标采集（120 判定样本 + 快照逐条关联；缺失作废重采） | 主 Agent | ☐ |
| W3 | T7 | M5a 胶水行数（tokei，列明排除项）+ M5b 风险清单起草 | **业主终审 M5b** | ☐ |
| W3 | T8 | 报告 + ADR-006 L2 决议（命中规则 3 必须报业主，禁止 Agent 自判） | 主 Agent | ☐ |
| W4 | T9 | 洁净环境复现校验（删全部构建产物从零复跑；禁止作者自证） | test-acceptor | ☐ |
| W4 | T10 | 环境处置记录（ffmpeg / Rust crate 版本快照、依赖处置） | 主 Agent | ☐ |

## 业主待确认清单（2026-09-29 业主「确认」：三项全批准·T0 验收通过·W1 开工）

| # | 事项 | 阻塞 | 状态 |
|----|------|------|------|
| 1 | **阈值数值**（§4.3：M1 ≤0.5% / M2 ≤1 帧 / M3 ≤50ms / M4 CPU ≤2.0 核·RSS ≤800MB / M5a ≤800 行） | ~~T6 采数前~~ | ✅ 已确认（业主 2026-09-29） |
| 2 | **门禁豁免**（spikes/media-render 豁免 ≥95% 覆盖率 + 五条补偿证据） | ~~T3/T4 前~~ | ✅ 已批准（业主 2026-09-29·S3 口径） |
| 3 | **证据归档策略**（§5.5：录屏不入 git / CSV·截图 ≤2MB 入库 / SHA-256 台账） | ~~T6 前~~ | ✅ 已确认（业主 2026-09-29） |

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
