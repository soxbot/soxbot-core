# Release Note — 0.11.0（开源化收口 + memory-dream Epic + ADR-063 会话模型隔离 + TUI 修复批次 + CPU 点查修复）

> **状态：待发布门**——本文件为发布门（B 轨）唯一文档产出；§2/§3/§4 数字以实际执行产出为准。

- 版本：`0.11.0`（Cargo.toml 已抬升 0.10.0 → 0.11.0）
- 用户友好版：`0-11-0`
- Tag：`v0.11.0`（待创建）
- 分支：`release/0.11.0`（待创建）
- 触发条件：**业主明示**（开源发布批次）
- 日期：2026-12-18（v0.10.0 tag 后）～ 发布门执行

## 1. 批次范围

```console
git log --oneline v0.10.0..HEAD   # 38 commits（含 3 个 merge）
git diff --shortstat v0.10.0 HEAD # 358 files changed, 8427 insertions(+), 56449 deletions(-)
```

按批次归并：

| # | 批次 | 代表 commit | 内容 |
| --- | --- | --- | --- |
| 1 | **TUI 修复批次（状态区 + 任务基础设施 + 选区 + 超时）** | `74772f47` `9fb8e8ad` `a36f7d40` `e762c0ad` `54d2957f` | 状态区双分组 + 子代理模型名 + 全类型计时 + 折叠展开 → 任务基础设施（卡住检测/自动续跑/循环检测/timeout 必填/状态区上移）→ 选区反向拖动稳定 → 超时重试有界 + 指数放大超时预算 + 子代理长工具宽限 → 超时告警去重 + 终态停表 + 帧区可选 |
| 2 | **memory-dream Epic（约束库离线复核通道 P1，merge `d70b075d`）** | `7497962d` `0969c4ca` `3422e9d7` | S1 约束库离线复核内核 memory_dream → S2 反查与写入面（来源会话定位、写前备份、reviewed 事件）→ S3 dream CLI 接线 + 执行核 + 测试 |
| 3 | **ADR-063 会话模型隔离 Epic** | `f960d5f0` `27634b98` `1aabb70e` `d22eff98` `dd652a7a` `bb6854de` | 模型切换落会话行不再写全局 config → /spawn 级显式指定模型（尾缀 --model 旗）→ 循环当前位对齐会话生效模型 + /model auto 生产臂恢复 → 选择器「当前」标记会话化 → 会话自选模型 ⇒ 本会话不路由 → auto 臂热重绑 + TuiAutoSelected 文案更正 |
| 4 | **0.10.0 发布收口（merge `e136a16d` / `87fa0285`）** | `f635d6d9` `7c0239a9` | 0.10.0 §7 清单勾选 + 记账（上版遗留收口，随本批入库） |
| 5 | **开源化批次（10 commits）** | `a8807b1c` `40951548` `5a3e0a76` `a052ba52` `4bffb17d` `9663340e` `3567ffec` `00256a03` `15a506f5` `d2addbde` | 剥离 pi import 链 + 去 jingyuan 私有网关默认 + 私人残留清理 + MIT LICENSE + 英文 README；AGENTS.example.md 泛化模板；docs/README 开源索引重写；untrack 内部流程文档（docs/agents、docs/tasks、spikes、.pi/agents、AGENTS.md、.pi-lens.json）；假 key 中性化；真云探针 untrack |
| 6 | **CPU 点查修复** | `b4ce51ee` | TUI 每帧模型查询从全量 journal 回放（`SessionStore::get`）改为 SQLite 主键点查（`SessionStore::meta`）——19MB 会话实测 239.9ms/次 → 39.7µs/次（6042 倍），消除 TUI 高 CPU |

**新增/更新文档**：`LICENSE`（MIT）、`README.md`（英文开源门面）、`AGENTS.example.md`（泛化模板）、`docs/README.md`（英文开源索引）、`docs/tasks/release-0.11.0.md`（本文件）。

**ADR 变动**：ADR-063（会话模型隔离：模型切换落会话行）；开源化不涉 ADR。

**开源可见性**：仓库 `soxbot/soxbot-core` 已由 PRIVATE 翻转为 PUBLIC（本批前置动作，业主确认）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 开源化批次期间 | `bash scripts/gate.sh all` | passed=11 failed=0 not_implemented=0（见 fastlane 对应行） |
| CPU 修复批次 | `cargo test --workspace` + `gate.sh all` | passed=11 failed=0；区域覆盖 94.03% ≥ 94% ✓ |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.11.0
```

`RELEASE GATE SUMMARY` 原文：

```text
（待发布门执行后填写）
```

**`not_implemented` 处置**（必填，二选一）：

- [ ] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立子代理评审（与实现者隔离） |
| 评审范围 | `git diff v0.10.0..HEAD -- 'crates/*' 'scripts/*' 'Cargo.toml'`（43 文件，+8035/-1305 行）；四维：正确性/安全/资源/风格 |
| 结论 | **可发布**（无 blocker；3 major 建议发布前处理或明示接受，F2/F3 评审者建议转轻轨另案） |
| 产出文件 | `docs/tasks/release-0.11.0-review.md` |
| 未决 finding | F1–F7（无 blocker）；处置见 §4 附注 |

**§4 附注（finding 处置）**：F1（帧循环双查询合并）/F4（错误键语义）修复成本极低，随本批收口；F2（dream 反查 IO 放大）/F3（超时账本漏记诊断）转轻轨流水账另案；F5/F6/F7 记轻轨待办。

## 5. 评分与评级

- 评级：`A / B / C / D`（口径见 [testing-gates.md](../agents/templates/testing-gates.md#4-验收评级)）
- 得分：`<score>` / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| | | | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | 开源化批次触及 290+ 文件 untrack（内部流程文档移出跟踪）；CPU 修复改 store API 表面（新增 `meta()` 公开点查，`get` 保留） |
| 早期信号 | 发布门 failed>0；评审 blocker；CPU 修复后 TUI 帧耗时未回落 |
| 回滚方案 | tag 未打前可 `git reset`；tag 后 revert 对应 commit 即可（单点查改动可独立回退） |

## 7. 发布动作清单

- [ ] 发布门 `failed=0`
- [ ] 独立评审完成且无未决 finding
- [ ] `not_implemented` 已由业主明示接受（或本批无）
- [ ] 版本号已按规则递增并提交（Cargo.toml 0.10.0 → 0.11.0）
- [ ] tag 已创建并推送
- [ ] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
