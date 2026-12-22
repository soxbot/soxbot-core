# Release Note — 0.12.1（补丁版：官方技能解包守卫 + 评审遗留处置）

> **状态：发布门（round 2）passed=5 failed=0 not_implemented=0 manual=1** ——本文件为发布门（B 轨）唯一文档产出。
> 独立评审（MANUAL 步）的结论**以 [`docs/tasks/release-0.12.1-review.md`](release-0.12.1-review.md) 为准**（由评审方产出，实现者不预填）。

- 版本：`0.12.1`
- 用户友好版：`0-12-1`
- Tag：`v0.12.1`
- 分支：`release/0.12.1`
- 触发条件：`release/*` 分支 + 业主明示（安全修复不应跨批次拖延）
- 日期：2026-12-22

## 1. 批次范围

```console
git log --oneline v0.12.0..HEAD
```

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `d246188` | 0.12.0 收口合并（本批基线之上的既有内容，非本批新增） |
| 2 | `9948a18` | 0.12.0 发布后清单勾选（文档） |
| 3 | `5893eac` | **安全修复**：`update skills` 解包守卫（绝对路径 / `..` 段 / 非普通文件）+ 拷贝失败回滚 + `updated_at` 可选化 + TUI 启动检查线程回收 + 删除孤儿 `crates/core/skills/` |
| 4 | `4b6989c` | 门禁自检：TC-G-4c 按模式取期望 hunk 行数 |
| 5 | `12dcbdd` | ADR-067：登记 `OfficialMeta::updated_at` 的契约变更 |
| 6 | `505842e` | 上述四项的收口合并 |
| 7 | （本批） | 版本号 0.12.0 → 0.12.1；ADR-068 契约说明 |

**范围统计**（`git diff --stat v0.12.0..505842e`）：**16 文件，+486 / -490**
（含删除 7 篇孤儿 `SKILL.md` 共 -448 行）。

**主要变化（按主题）**：

| 主题 | 判据 / 证据 |
| --- | --- |
| **官方技能解包守卫**（`tar -tzf` 先列条目 → `check_tar_entry_names` 拒绝绝对路径与 `..` 段；`copy_dir` 拒非普通文件与**符号链接目录**） | `m1_symlink_entry_is_rejected` / `m1_parent_dir_entry_is_rejected_by_name_check` / `m1_parent_dir_archive_fails_closed_end_to_end` / **`f1_symlinked_skill_dir_is_rejected`** |
| **更新失败不破坏旧层**（staging + 整体换名；旧层与 `.official.json` 不被触碰） | **`f2_failed_update_keeps_previous_layer`**（断言旧 `alpha/SKILL.md` 仍在 **且** 旧元数据逐字段相等） |
| **`tar` 调用有界**（`tar -tzf` / `tar -xzf` 均 60s 上限；并发排空管道防死锁） | **`f6_large_listing_does_not_deadlock`**（400 条目、列表输出超管道缓冲，断言完成而非超时） |
| **换行条目名不拆行**（按行解析的前提变成可执行事实） | **`f7_newline_entry_name_is_not_split_into_two_names`** |
| `OfficialMeta::updated_at` → `Option<u64>`，时钟不可信时省略键 | ADR-067 + 单测 |
| TUI 启动检查线程回收（Drop 守卫覆盖全部退出路径） | 单测 + 门禁 |
| 删除孤儿 `crates/core/skills/`（7 篇） | 全仓零引用核验 |

**用户可见变化**（相对 v0.12.0）：

- `soxbot update skills` 遇到含符号链接 / 符号链接目录 / 路径穿越条目的归档 ⇒ **明确报错并拒绝**，
  **已装的旧版本原封不动**（先拷到 `.official-staging` 再整体换名；失败时旧层与
  `.official.json` 都不被触碰）。此前有两层缺陷：① 符号链接目标会被当作技能正文拷入
  `official/` 并进入 system prompt；② 更新失败会先把旧层删掉、留下空目录。
- `.official.json` 在系统时钟不可信（早于 2020-01-01）时**不带 `updated_at` 键**（此前写 `0`）。
- 其它行为与 0.12.0 相同（无新功能面）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-22 | `bash scripts/gate.sh all` | `passed=11 failed=0 not_implemented=0`（于 `12dcbdd`，109.4s） |
| 2026-12-22 | `bash scripts/gate.sh all` | `passed=11 failed=0 not_implemented=0`（于 `505842e` 合并树，109.4s） |
| 2026-12-22 | `bash scripts/release-gate.sh --version 0.12.1` | round 1 `passed=5 failed=0 not_implemented=0 manual=1`（于 `3110e10`，540.1s，含 GATE-ALL 复跑） |
| 2026-12-22 | `bash scripts/release-gate.sh --version 0.12.1` | round 2 `passed=5 failed=0 not_implemented=0 manual=1`（于 `ae0b5c3`，529.1s，整改后重跑） |

> 本批在 0.12.0 收口后立即进行，其间每次提交树均经过全量门禁。
>
> **复核状态**：前两行由实现者执行并留存原文；第三行（`release-gate.sh`）含其内部的
> GATE-ALL 复跑。**独立评审未能复跑**（评审会话无 shell 权限）——该事实已在
> `release-0.12.1-review.md` F-6/F-8 如实登记，此处不把它读作"已由第三方复验"。

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.12.1
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.12.1 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

**round 1**（2026-12-22，于 `3110e10`，耗时 540.1s）：`passed=5 failed=0 not_implemented=0 manual=1`。
评审给出 3 major / 5 minor / 1 nit（C 76/100，判不可发布）⇒ 整改后重跑。

**round 2**（2026-12-22，于 `ae0b5c3`，耗时 529.1s）：

```text
RELEASE GATE SUMMARY  version=0.12.1 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
```

各步原文（round 2）：

- **2 GATE-ALL**：`GATE SUMMARY  passed=11 failed=0 not_implemented=0`（rc=0）。
  逐项：`unit` / `coverage` / `conformance` / `smoke` / `perf` / `e2e` / `ci-check` / `standard` /
  `locale-robust` / `mapping` / `i18n` 全 PASS。`standard` 与 `mapping` 本次**未**落 `not_implemented`，
  因为执行前已把被 gitignore 管理的本地真源（`.pi/agents/*.md`、`docs/tasks/issue-3.md`、
  `docs/agents/`、`AGENTS.md`）复制进临时 worktree。
- **3 CONTRACT**：`CONTRACT COMPAT SUMMARY  passed=3 failed=0 warned=0` —— L2 由 ADR-068 满足；
  L3 无 `.proto` 改动；L4 conformance 回放 rc=0（C-1~C-6）。
- **4 NEGATIVE**：`NEGATIVE TESTS SUMMARY  passed=92 failed=0 skipped=0`；
  `NOT-APPLICABLE count=4`（判据真源为内部流程文档，不随开源仓库分发 ⇒ 不计 passed/failed）。

**`not_implemented` 处置**（必填，二选一）：

- [x] 本批**无** `not_implemented`；

> 注：若在**临时 worktree** 中执行发布门，`standard` 与 `mapping` 两门禁会因缺少被 gitignore 管理的
> 本地真源（`.pi/agents/*.md`、`docs/tasks/issue-3.md`、`docs/agents/`）而判 `not_implemented`。
> 这是环境缺失而非判据缺口——本批执行前已把本地真源复制进 worktree（见 §2 记录）。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | （待派发只读子代理） |
| 评审范围 | `v0.12.0..HEAD` diff（安全 / 资源 / 架构偏离） |
| 结论 | （待填） |
| 产出文件 | `docs/tasks/release-0.12.1-review.md` |
| 未决 finding | （待填） |

## 5. 评分与评级

- 评级：（待填）
- 得分：（待填） / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| | | | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | 解包守卫可能误拒**合法**归档。缓解：守卫只拒绝绝对路径与含 `..` 段的条目，`tar -tzf` 列出的普通相对路径一律放行；`m1_parent_dir_archive_fails_closed_end_to_end` 与既有 477 项 runtime 测试均绿，说明既有合法夹具未被误伤。 |
| 早期信号 | 用户报告 `update skills` 报「不安全归档」但来源可信 ⇒ 检查 `check_tar_entry_names` 的判据是否过严（当前只拒绝对路径 / `..` / 空名）。 |
| 回滚方案 | `git revert` 本批提交即可回到 0.12.0 行为；**不建议**保留 0.12.0 的守卫缺失状态（安全面）。若必须回滚，应在下一版以更窄的判据重新引入。 |

**测试归属（如实记录，修正初版错述）**：`m1_symlink_entry_is_rejected`（文件级符号链接）与
`m1_parent_dir_entry_is_rejected_by_name_check`（名称判据）各自断言自己的面；
`m1_parent_dir_archive_fails_closed_end_to_end` **只**断言错误文本含 `parent-dir`
（该路径在解包前就拒，本就不会碰 `official/`），**没有**落盘状态断言。
「失败不得留下已落盘条目」的断言在第一条测试末尾，且它是弱断言
（`!exists() || count == 0`，旧层被清空时同样为真）——本批新增的
`f2_failed_update_keeps_previous_layer` 补上了「旧层与旧元数据都未变」这条强断言。

**已知边界（如实记录）**：

1. **已发布的 `v0.12.0` tag 不含本守卫**（实测 `grep -c check_tar_entry_names` = 0）。tag 是不可变历史，
   本批**不移动**它；0.12.1 是修复版。已安装 0.12.0 的用户在执行 `soxbot update skills` 前仍暴露于
   该缺陷，升级到 0.12.1 即修复。
2. **本批不含品牌资产**。品牌线提交（`fb79b9a` / `b58ab68` / `f1196c5`）与本安全修复无关，
   **刻意不混入**本补丁版（本批基线取 `505842e`）。
3. **品牌线已推送**（修正初版错述）：实测 `git rev-parse main origin/main` 同为 `f1196c5`，
   `git ls-remote origin refs/heads/main` = `f1196c5`。本批分支从 `505842e` 切出，合并回 `main` 时
   会与品牌线共存；两者文件重叠为零（品牌线只动 `docs/design/brand/`、
   `scripts/gen-brand-assets.mjs` 与 `scripts/gen-brand-png.mjs`）。

## 7. 发布动作清单

- [ ] 发布门 `failed=0`
- [ ] 独立评审完成且无未决 finding
- [ ] `not_implemented` 已由业主明示接受（或本批无）
- [ ] 版本号已按规则递增并提交
- [ ] tag 已创建并推送
- [ ] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
