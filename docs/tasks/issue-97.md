# Issue #97 — feat(tui): 布局重构——pi 式底部输入框 + 状态栏

- 类型：feature
- 状态：done（S8：业主真机 7 态走查确认通过，2026-09 收官关闭）
- 分支：main（直接提交，无独立分支）
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/97
- 设计文档：见 Issue 正文
- 版本：0.1.0-f596dcb
- 评级：A
- 评分：96/100

## 1. 落地内容

| 项 | 说明 | 提交 |
| ---- | ------ | ------ |
| FrameCtx 底部锚定布局 | 横线/输入框（`> █`）/横线 + 三行状态栏（⚙ 工具·skill / 📁 目录·渠道模型 / ⏳ 用量，80%/95% 预警） | `d730285` |
| `/` 补全清单 | 12 命令前缀过滤，插于输入框上方 | `f596dcb` 同轮 |
| 诊断残留根除 | make_ctx stderr 刷行致「不停产生字符」；撤除后 idle 零输出（10s 字节 10122→1374→初始帧） | `6a992dd` |
| raw mode 行分隔 | 显式 `\r\n`（ONLCR 关闭） | #94 回写 |
| Mock 回环 4/4 | 事件间停顿绘制中间态帧 + 有界 cancel 等待 + idle 阈值 4000 帧 | `f596dcb` |

## 2. 质量面

- gate all **10/0/0**；coverage **95.61% ≥ 95%**（口径 C）；clippy 0；PTY 终验齐全。

## 3. AC ↔ 证据

| AC | 结果 |
| ---- | ------ |
| AC-1 空输入帧恒 24 行、状态区钉底 | ✅ 单测 `bottom_status_block_always_present` |
| AC-2 垂直截断不顶飞状态区 | ✅ 单测 `vertical_truncation_and_tool_display` |
| AC-3 CJK 不劈字 | ✅ 单测同上 |
| AC-4 诊断零残留 | ✅ PTY 实测 diag=0 |
| AC-5 业主走查通过 | ✅ 业主裁定（2026-09） |
