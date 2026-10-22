# Issue #168 — bug(test-perf): Mock 回环 idle 阈值致 TUI 测试物理空转

- 类型：bug（测试性能 / 门禁地基）
- 状态：**立案（未实施）**，2026-10-22
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/168>
- 设计文档（真源）：**见 Issue 正文**（现象 / 证据 E1–E6 / 根因 / AC-1..6 / TC-TSF-1..6 / F1–F4）
- 立案日期：2026-10-22
- 来源：#167 实施中受控 A/B 测量意外暴露（原「coverage 跑两遍测试」判断被证伪）

> **本地真相源（R5）**：本文件与 Issue #168 正文必须一致。

## 1. 一句话

`MockBackend::poll_key` 的空闲退出逻辑**无条件**跑满 4001 帧、每帧**无条件** `sleep(2ms)` ⇒ 每个 `run_tui` 回环测试至少白等 11.6s，`tui5_outcome_notice_lines` 一个测试 79–92s，吃掉 cli 套件 84% 的墙钟时间。

## 2. 关键实测

| 证据 | 数值 | 命令 |
|---|---|---|
| 单测耗时（3 次） | **79.22 / 84.32 / 92.08 s** | `cargo test -p soxbot-cli --lib tui5_outcome_notice_lines -- --nocapture` |
| cli lib 全量 | **137.12 s** | `/usr/bin/time -p cargo test -p soxbot-cli --lib` |
| cli tui 组串行 | **> 10 min 未完**（159/161+ 测试已过仍在跑） | `-- --test-threads=1` |
| 帧数 | **精确 4001**（4/4 次相同） | 临时探针 `__probe_frames` |
| 4001×sleep(2ms) 单独实测 | **11.60 s** | 独立 rustc 小程序 |
| `idle_ticks` 重置点 | **0 处** | `grep -n idle_ticks`（仅声明/初始化/取锁递增 5 处） |
| 队列空判断 | **0 处** | 同上 |

## 3. 三处设计缺陷

1. **计数不判队列空、不重置**：注释 `:4992` 声称「队列空 && exit_when_idle ⇒ 计满 30 帧 ≈1s」，实现两者皆无。
2. **sleep 无条件**：即使本帧有真实事件（`got_event=true`）也照睡 2ms。
3. **阈值被放大掩盖竞态**：`d730285` 2000 帧 → `f596dcb` 4000 帧（理由「插桩/慢调度下 400ms 早于契约送达」）——竞态未消除，只用更长等待稀释。

## 4. 注释三说法并存（E5）

| 位置 | 说法 |
|---|---|
| `:4992` | 「计满 **30 帧 ≈1s**」 |
| `:5179` | 「**2000 帧 × 2ms ≈ 4s**」 |
| commit `f596dcb` | 「≈8s」 |
| **实际** | **4000 帧 ≈ 11.6s+** |

## 5. 影响面

- 触发全量的门禁：`gate.sh unit`、`gate.sh coverage`、`scripts/negative-tests.sh`
- 这是 #174 雪崩的**真实前置条件**：#167 原判断「coverage 跑两遍测试超 120s」被受控 A/B 证伪（旧 183s / 新 176s，只省 7s），真瓶颈是测试本身。

## 6. 任务拆分

| Task | 内容 |
|---|---|
| F1 | `idle_ticks` 仅在真空闲递增，有事件即重置（恢复注释语义） |
| F2 | `sleep(2ms)` 移入真空闲分支 |
| F3 | 阈值改双条件（帧数 + 时间上界），保留 #94/#97 契约时序 |
| F4 | 三处注释改单一真源（常量 + 一处说明） |

## 7. 不允许的「达标」方式（R3）

- ❌ 加 `#[ignore]`、❌ 调 `--test-threads`、❌ 删/放宽既有断言、❌ 把 `run_tui` 调用次数改少以凑时间
- ✅ 只允许改「等待策略」，且 AC-4/TC-TSF-3 必须证明契约不丢
