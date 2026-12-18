# Issue #150 — feat(tui): 技能命令面 —— 显式调用 /<name>（含 pi 裸名匹配）+ 补全

- 类型：feature
- 状态：in_progress
- 分支：main（轻轨；本项目日常改动不以 Issue 分支开发，见 AGENTS.md §1 轨道 A）
- GitHub Issue：https://github.com/soxbot/soxbot-core/issues/150
- 设计文档：Issue #150 正文（v3，12 AC / 15 TC）
- 版本：0.0.0（轻轨不动版本号；发布门递增）
- 评级：-（A/B/C/D）
- 评分：100/100

## 0. 设计定稿与批准留痕

| 事项 | 结论 | 留痕 |
| --- | --- | --- |
| issue-reviewer 第 1 轮 | 需修改（2 blocker / 4 major / 3 minor） | [comment-6076100280](https://github.com/soxbot/soxbot-core/issues/150#issuecomment-6076100280) |
| issue-reviewer 第 2 轮 | 需修改（**1 blocker** NF-1 / 1 minor / 1 nit）；F1~F9 8 条闭合 | [comment-6076226841](https://github.com/soxbot/soxbot-core/issues/150#issuecomment-6076226841) |
| issue-reviewer 第 3 轮 | **干净**（0 blocker / 0 major / 0 minor / 1 nit） | [comment-6077073224](https://github.com/soxbot/soxbot-core/issues/150#issuecomment-6077073224) |
| **业主裁定：注入面** | **A** — 技能正文 + args 合并为**一条用户消息**（`goal`），走既有落盘 ⇒ journal 天然含注入；**RunFn 签名不变** | [comment-6073130562](https://github.com/soxbot/soxbot-core/issues/150#issuecomment-6073130562) |
| **业主裁定：命令形状** | **甲** — 裸名 `/demo`；`/skill:demo` **亦**命中；首词命中 `COMMANDS` ⇒ **内置优先** | 同上 |
| **业主批准进入 S3** | 2026-10-09 口头「批准」（本会话） | 本文件 + fastlane |

**已否决方案（防翻案）**：B（系统提示追加 —— journal 不记正文 ⇒ 技能删/改后**回放漂移**）；
C（RunFn 加 `skill_injection` 参数 —— 只解决「怎么传」不解决「传到哪」，纯增签名成本）。

**如实登记的代价**：A 下技能正文占**用户消息**位，多轮调用同一技能会**重复占 token**
（可接受：显式调用 = 用户知情；**层 4 自动发现走系统提示，不重复**，不受影响）。

## 1. Nit 处置（第 3 轮 N3F-1，实现前定死）

第 3 轮评审遗留 1 nit：撞名时技能候选的 `label` 文案未定。**现定死**（写入实现契约）：

| 候选来源 | `insert`（Tab 后整行） | `label`（菜单显示） | `desc` |
| --- | --- | --- | --- |
| 内置命令（既有） | `/model` | `/model` | `COMMANDS` 表说明（如「切换模型」） |
| 非撞名技能 `demo` | `/demo` | `/demo` | `SKILL.md` 首行 |
| **撞名**技能 `model`（内置已有 `/model`） | `/skill:model` | `/skill:model` | `SKILL.md` 首行 |

**理由**：`label` 与 `insert` 一致 ⇒ 菜单里**看到的形状就是 Enter 后会生效的形状**（消除「显示裸名、实际走 skill:」的认知落差）；
两条候选的 `insert` 天然不同（`/model` vs `/skill:model`）⇒ 菜单内可区分，不依赖 `desc` 兜底。

> **硬不变量**（NF-1 修复的固化）：**技能候选的 `insert` 必以 `/` 开头**。
> `apply_completion` 对 `MenuSource::Slash` 是**整行替换且不补 `/`**（`tui_session.rs:656`），
> `parse` 首步要求 `/` 开头（`slash.rs:210`）⇒ `insert` 缺 `/` 会让技能**不可达**。

## 2. 目标与 AC 摘要

| AC | 描述 | 状态 |
|----|------|------|
| AC-1 | 显式调用必发技能全文 + 回显如实 | done |
| AC-2 | 参数透传（技能在前、args 作为本轮用户请求） | done |
| AC-3 | 未命中 fail-loud（含技能清单 + 内置命令清单） | done |
| AC-4 | `/demo` 与 `/skill:demo` 等价 | done |
| AC-5 | 补全（非撞名）：`insert = /demo` + **Tab 后可达** | done |
| AC-6 | 内置优先 + **撞名可达**（`insert = /skill:model`） | done |
| AC-7 | 无技能：无技能候选；`/demo` fail-loud | done |
| AC-8 | journal 含注入（回放一致） | done |
| AC-9 | 与 `/skills` 同源 | done |
| AC-10 | 拼错命令 `/modle` 不误导（同时列内置与技能） | done |
| AC-11 | 同 id 多来源不猜（`Err(Ambiguous)` 列带来源候选） | done |
| AC-12 | 零回归（既有命令/文本逐字节不变） | done |

## 3. 依赖图

```mermaid
flowchart LR
    T1["T1 解析(Skill)+find 真源+测试迁移"] --> T2["T2 注入面 A（goal 组装）"]
    T1 --> T3["T3 补全接入（insert 带 /）"]
    T2 --> T4["T4 文档"]
    T3 --> T4
    T4 --> T5["T5 真机 pty 冒烟"]
```

T1 落地后 **T2 / T3 可并行**（设计前提已在 v3 定死，无设计阻塞 —— 第 3 轮 F9 判定）。

## 4. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
|------|------|------|------|--------|-----------|------|------|
| T1 | `SlashAction::Skill` + `parse` 五步规则（含**去 `Err` 分支**）+ `SkillLibrary::find` / `SkillLookupError` + **既有测试迁移** | - | **done** | | | `slash.rs` / `skills.rs` + 单测 | TC-AC1/3/4/10/11/12 |
| T2 | 注入面 **A** 落地：goal 组装（技能正文 + args）+ 既有落盘；`skill_inject_limit` 定值入文档 | T1 | **done**（`ab7c6ae`/`3fe6919`） | | | cli/runtime 接线 | TC-AC2/8 |
| T3 | 补全接入：`CommandCompletions` + `complete_with` 扩参 + **`insert` 带 `/`** + 撞名走 `/skill:` | T1 | **done**（`9687815`） | | | `slash.rs` + cli 侧实现 | TC-AC5/5-2/6/6-2/7/9 |
| T4 | 文档：ADR-025 §2d 收口 + `docs/design/product/cli-surface.md` + 走查表 `owner-walkthrough-tui.md` | T1~T3 | **done**（`45d06b5`） | | | 文档同步 | 门禁 |
| T5 | 真机 pty 冒烟（真实模型读技能并照做） | T2 | **done**（见 `docs/tasks/evidence-issue-150/`） | | | 证据 | 真机 |

## 5. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
|----|----|----------|----------|------|------|
| AC-1 | TC-AC1-1 | 单元测试 | T1 | done | |
| AC-2 | TC-AC2-1 | 单元测试 | T2 | done | |
| AC-3 | TC-AC3-1 | 单元测试 | T1 | done | |
| AC-4 | TC-AC4-1 | 单元测试 | T1 | done | |
| AC-5 | TC-AC5-1 / **TC-AC5-2（回灌可达性）** | 单元测试 | T3 | done | |
| AC-6 | TC-AC6-1 / **TC-AC6-2（回灌可达性）** | 单元测试 | T3 | done | |
| AC-7 | TC-AC7-1 | 单元测试 | T3 | done | |
| AC-8 | TC-AC8-1 | 集成（journal 往返） | T2 | done | |
| AC-9 | TC-AC9-1 | 单元测试 | T3 | done | |
| AC-10 | TC-AC10-1 | 单元测试 | T1 | done | |
| AC-11 | TC-AC11-1 | 单元测试 | T1 | done | |
| AC-12 | TC-AC12-1 | 单元测试 | T1 | done | |

**NF-2 既有测试迁移（必做，T1 内）**：`slash.rs::unknown_command_is_actionable`（`slash.rs:441-443`）
现断言 `parse("/nope").expect_err(...)`；T1 后 `parse("/nope")` 返回 `Ok(Command(Skill{name:"nope"}, ""))`
⇒ **必须同批迁移**为 `find("nope") ⇒ Err(NotFound)` + 错误含清单（并入 TC-AC3-1）。
**不得**保留 `parse` 的 `Err` 分支来"兼容"（否则 AC-1/2/4 全崩）。

## 6. 门禁执行记录

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
|------|------|------|------|--------|--------|
| 2026-10-09 | ci-check | `bash scripts/gate.sh ci-check` | PASS | - | 主 Agent（文档改动） |
| 2026-10-09 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent（T1） |
| 2026-10-09 | coverage | `bash scripts/gate.sh coverage` | PASS | **95.19%** | 主 Agent（T1） |
| 2026-10-09 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent（T2） |
| 2026-10-09 | coverage | `bash scripts/gate.sh coverage` | PASS | **95.21%** | 主 Agent（T2） |
| 2026-10-09 | unit | `bash scripts/gate.sh unit` | PASS | - | 主 Agent（T3） |
| 2026-10-09 | coverage | `bash scripts/gate.sh coverage` | PASS | **95.21%** | 主 Agent（T3） |
| 2026-10-09 | **真机 pty** | `python3 /tmp/p4c_pty.py` / `_pty2.py` | **4/4 过** | - | 主 Agent（T5，见证据目录） |

## 7. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| Issue 独立评审（第 3 轮） | issue-reviewer (glm-5.3) | **干净**（0/0/0，1 nit） | [comment-6077073224](https://github.com/soxbot/soxbot-core/issues/150#issuecomment-6077073224) |
| 业主批准进入 S3 | 业主 | 批准（2026-10-09） | 本会话 |
| 验收测试 | test-acceptor (glm-5.3) | **A（94/100）放行**（12 AC 全过 / 门禁全绿 / 真机 4/4 / 反投机干净；N1 nit 当场修复闭合，N2 留档） | /tmp/issue150-acceptance.md（待回写 Issue） |
| 发布门 | `release-gate.sh` | —（并入下个发布批次） | |

## 8. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| 2026-10-09 | S2 设计 | **自伤 1 次**：v2 把撞名技能候选 `insert` 写成 `skill:model`（缺 `/`）⇒ Tab 后不可达，且**把错值写成测试断言**；由 issue-reviewer 第 2 轮抓出（NF-1），第 3 轮确认闭合 | 0（评审在立案期拦下，未流入实现） | 主 Agent |
| 2026-10-12 | S6 验收 | N1：AC-9 测试 len-only 断言（注释声称集合等值但未比较值）——**当场修复闭合**：`assert_eq!(from_menu, from_ledger)` 集合等值（撞名按 insert 规则推导），复跑 3 passed | 0（验收期当场修复） | test-acceptor → 主 Agent |
| 2026-10-12 | S6 验收 | N2：MCP 测试环境性 flaky（需 MCP server 进程，非 #150 引入；mcp.rs diff 为空）——留档待业主裁决 | -3 | test-acceptor |

## 9. 变更日志

| 时间 | 变更 | 原因 |
|------|------|------|
| 2026-10-09 | 建台账（S3 启动） | 业主批准进入实现 |
| 2026-10-09 | 定死 N3F-1（label 规则） | 消除实现期歧义：`label` 与 `insert` 一致 |
| 2026-10-09 | T1 落地（`ab7c6ae`） | `SlashAction::Skill` + parse 五步（`parse` 不再产出 `Err`）；`find` 三态；既有测试迁移（NF-2） |
| 2026-10-09 | T3 落地（`9687815`） | `CommandCompletions` 接入面 + 内置优先 + `insert` 带 `/` + 回灌可达性断言 |
| 2026-10-09 | T2 落地（`3fe6919`） | 注入面 A：`skill_goal` + `truncate_skill_body`（256 KiB 上限）；RunFn 零签名变更 |
| 2026-10-09 | `skill_inject_limit` 定值 | 复用 `AssemblyConfig::DEFAULT_CONTEXT_LIMIT` = 256 KiB，已记入 ADR-025 §2d |
| 2026-10-09 | T4 落地（`45d06b5`） | ADR-025 §2d / cli-surface.md / owner-walkthrough-tui.md（D-7l~D-7p） |
| 2026-10-09 | T5 落地 | 真机 pty 4 断言全过（注入生效 / 补全 / fail-loud）；证据存 `docs/tasks/evidence-issue-150/` |
| 2026-10-12 | **独立验收 A（94/100）放行 + N1 修复** | test-acceptor 第 1 轮：12 AC 全过 + 门禁全绿（unit 6 crate 零失败 / coverage 95.03% / ci-check）+ 反投机干净 + 无产品代码缺陷；N1（AC-9 len-only）当场修复为集合等值断言；N2（MCP 环境性 flaky）留档 |
