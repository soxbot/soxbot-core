# Issue #2 — spike(media-render)：媒体预览渲染路径验证

- **状态**: in-progress
- **类型**: spike（首例基准；按 feature 模板标准评审与批准）
- **关联**: ADR-006（L2 决议）· ADR-008 · ADR-012（v4：M1 收口后、M2 之前执行）· ADR-013
- **一句话**: macOS 上双路径最小预览实测——(i) 平台原生媒体栈 vs (ii) Rust+wgpu 合成——按采数前登记的机械规则定 ADR-006 的 L2。
- **跟踪轨道**: 双轨·轻轨波次推进（T0–T10 线性链，不拆子 Issue——任务台账即本文件；波内记账 fastlane）

## 波次表（T0–T10 · 依赖与验收人见 Issue §6）

| 波 | Task | 内容 | 验收人 | 状态 |
|----|------|------|--------|------|
| W0 | **T0** | 流程补充：issue-guide §1/§7/§8 纳入 `spike` + `.github/ISSUE_TEMPLATE/spike.md`（五项必填） | 业主 | ✅ 本波 |
| W1 | T1 | 统一素材与场景脚本（MR-1.1–1.8 + 每帧烧录帧号 + 固定种子序列 + S2 瞬态窗口落盘） | 主 Agent | ☐ |
| W1 | T2 | harness（`measure.sh` + `measure.test.sh` 统计自校验 + 环境快照自动化） | 主 Agent | ☐ |
| W2 | T3 | 路径 (i)：AVFoundation + Metal 最小预览（release；`CAMetalLayer`，MR-1.12） | 主 Agent | ☐ |
| W2 | T4 | 路径 (ii)：Rust+wgpu → 原生 surface 嵌入（release；解码栈 MR-1.11 钉死 VideoToolbox） | 主 Agent | ☐ |
| W3 | T5 | 场景一致性核对（A 类 MR 项 + MR-1.14 回调语义） | test-acceptor | ☐ |
| W3 | T6 | 指标采集（120 判定样本 + 快照逐条关联；缺失作废重采） | 主 Agent | ☐ |
| W3 | T7 | M5a 胶水行数（tokei，列明排除项）+ M5b 风险清单起草 | **业主终审 M5b** | ☐ |
| W3 | T8 | 报告 + ADR-006 L2 决议（命中规则 3 必须报业主，禁止 Agent 自判） | 主 Agent | ☐ |
| W4 | T9 | 洁净环境复现校验（删全部构建产物从零复跑；禁止作者自证） | test-acceptor | ☐ |
| W4 | T10 | 环境处置记录（ffmpeg / Rust crate 版本快照、依赖处置） | 主 Agent | ☐ |

## 业主待确认清单（阻塞点标注）

| # | 事项 | 阻塞 | 状态 |
|----|------|------|------|
| 1 | **阈值数值确认**（§4.3 第一步/第二步标「待业主确认」：M1 ≤0.5% / M2 ≤1 帧 / M3 ≤50ms / M4 CPU ≤2.0 核·RSS ≤800MB / M5a ≤800 行） | **T6 采数前必须确认**（TC-AC3-2 要求登记早于采集） | ☐ 待业主 |
| 2 | **门禁豁免批准**（spikes/media-render 一次性验证代码豁免 ≥95% 覆盖率 + 等强度补偿证据五条） | T3/T4 实现前（S3 批准；R6 不允许自批） | ☐ 待业主 |
| 3 | **证据归档策略确认**（§5.5：录屏不入 git、CSV/截图 ≤2MB 入库、报告入 docs、SHA-256 记录） | T6 采集前 | ☐ 待业主 |

## 记账

| 日期 | 波 | commit | 事项 | 门禁 |
|------|----|--------|------|------|
| 2026-09-28 | W0 | （见 fastlane） | T0 落地：issue-guide 纳入 spike + spike.md 模板 + 本台账建档 | standard/ci-check/unit/coverage |
