# Issue #167 — bug(observability): 长任务卡死不可观测

- 类型：bug（可观测性 / 门禁基础设施）
- 状态：**open**（立案完成，待实施）
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/167>
- 设计文档（真源）：**见 Issue 正文**（现象 S1–S5 / 证据 E1–E6 / 根因 §4 / AC-1..6 / TC-OBS-1..10 / 任务 T1–T6）
- 立案日期：2026-10-22
- 来源：#174 事故（业主实测「`gate.sh coverage` 运行后一直等不到结果」）的衍生缺陷族

> **本地真相源（R5）**：本文件与 Issue #167 正文必须一致。

## 1. 一句话

#174 修的是「进程活着但结果回不来」；#167 修的是「结果没回来时，人无从判断卡在哪、卡多久、是否还活着」。

## 2. 五个缺陷（Issue 正文 §1 摘要）

| # | 实际 | 严重级别 |
|---|---|---|
| S1 | `gate.sh` 吞 stderr（`2>/dev/null` 4 处）⇒ `Blocking waiting for file lock` 等卡因不可见 | major |
| S2 | 工具执行 110s 期间界面仍显示「正在连接模型」——**信息错误**（非缺失） | major |
| S3 | 运行中的工具块无已运行时长（`Block::Tool` 无 `started_at` 字段） | major |
| S4 | `coverage` 跑两遍全量测试，110–115s 紧贴 `bash` 120s 上限（**悬崖**） | major |
| S5 | `gate.sh`/`release-gate.sh` 裸跑，未用既有 `run-with-timeout.sh` | minor |

## 3. 关键证据（全部实测）

- **E1** 前台 `bash` 三次 `dur` = **120022 / 120007 / 120012 ms**（精确等于上限）
- **E2** 同命令成功耗时 **110036 ms**（`bg-9`）⇒ 与上限仅差 ~10s
- **E3** `grep "Blocking waiting" /tmp/*.log` → **0 命中**（不是没发生，是没留证据）
- **E4** `got_event` 是**每帧局部变量**（`tui_session.rs:2429` 循环内 `:2459` 声明、`:2466` 置 true）；工具执行期**只发 `ToolStarted`/`ToolFinished`、中间零事件**（`run.rs:544`/`:558`）⇒ 第 2 秒触发提示后每帧 `got_event=false`，提示常驻
- **E5** `sb` 是追加式 `StreamBuffer`（`:2134`），`flush_sb_to_doc`（`:627-641`）会 `push_text` 进文档流 ⇒ 错话**永久留在 transcript**（应只渲活动区/footer）
- **E6** `tui_document.rs:272` `push_tool` 无 `started_at` ⇒ 运行中物理上无法显示耗时

## 4. 边界（已核，不与既有 Issue 重复）

- **不并入 #112**：其验收基准锁定业主实测 F1–F4（用户回显 / 热切换 / 排队预览 / 样式系统）；S2 所在的 `#112-P4d` 是已落地补丁，不在 F1–F4 清单内。
- **不并入 #124**：CLI 旗标面与帮助系统，与门禁脚本/运行期观测无关。
- **不含 #174 范围**：进程树生命周期已完成（ADR-036）。

## 5. 任务拆分

| Task | 内容 | 依赖 |
|---|---|---|
| T1 | `gate.sh` stderr 落日志 + 失败打印末尾 | 无 |
| T2 | coverage 单遍化（`--json` 出数 + `report --html` 复用 profdata） | T1 |
| T3 | 门禁接 `run-with-timeout.sh` | T2 |
| T4 | `Block::Tool` 加 `started_at` + 运行中耗时渲染 | 无（可与 T1–T3 并行） |
| T5 | 等待提示按阶段分段 + 移出永久流 | T4 |
| T6 | 全量门禁复跑 + 覆盖率基线核对 | T1–T5 |

## 6. 验收与评分

- AC：AC-1..AC-6（见 Issue 正文 §6）
- 门禁：`unit` / `ci-check` / `coverage`（轻轨口径：有测试 + 覆盖率**不得低于 94.74%**）
- 评分台账：（时间 / 阶段 / 事由 / 扣分 / 记录人）——暂无
