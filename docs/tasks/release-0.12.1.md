# Release Note — 0.12.1（补丁版：官方技能解包守卫 + 评审遗留处置）

> **状态：已发布（2026-12-22）** ——发布门（第 4 次执行）passed=5 failed=0 not_implemented=0 manual=1；独立评审 round-2 复评 **B+ 90/100，0 blocker / 0 major，判定可放行** ——本文件为发布门（B 轨）唯一文档产出。
> tag `v0.12.1` 已推送（annotated tag → `fc23144`）；`release/0.12.1` 已合并进 `main`（`9297449`）并删除。
> GitHub Release 已发布，**设为 latest**（`/releases/latest` 指向它）。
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
| 2026-12-22 | `bash scripts/release-gate.sh --version 0.12.1` | round 2 `passed=5 failed=0 not_implemented=0 manual=1`（于 `ae0b5c3`，529.1s，round-1 整改后重跑） |
| 2026-12-22 | `bash scripts/release-gate.sh --version 0.12.1` | round 3 `passed=4 failed=1`（164.7s）——负例干净树守卫拒绝（报告未提交），**非代码缺陷** |
| 2026-12-22 | `bash scripts/release-gate.sh --version 0.12.1` | round 4 `passed=5 failed=0 not_implemented=0 manual=1`（380.9s，round-2 整改后重跑） |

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

**round 2**（2026-12-22，于 `ae0b5c3`，耗时 529.1s）—— 复评判 B+ 90/100 可放行，但列 5 minor + 1 nit
（m-1~m-5、n-1）⇒ 本批一并处置后重跑。

**round 3**（于 `35c26bb`，耗时 **164.7s**）: `passed=4 failed=1` —— **阻塞**，
原因是 `NEGATIVE: negative-tests.sh rc=2 工作区不干净`（我把 round-2 复评报告搬进 worktree 后
未提交，负例的干净树守卫 fail-closed）。**非代码缺陷**；提交该报告后重跑。

**round 4**（2026-12-22，于 `35c26bb` 之后的工作树，耗时 380.9s）：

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
| 评审者 | 两个独立只读子代理（round 1 与 round 2），均独立于实现者 |
| 评审范围 | `v0.12.0..HEAD` diff（安全 / 资源 / 架构偏离） |
| 结论 | **round 1**：不可发布，C 76/100（0 blocker / 3 major / 5 minor / 1 nit）<br>**round 2（复评）**：**可放行（无条件）**，B+ 90/100（0 blocker / 0 major / 5 minor / 1 nit） |
| 产出文件 | `docs/tasks/release-0.12.1-review.md`（round 1）<br>`docs/tasks/release-0.12.1-review-round2.md`（round 2） |
| 未决 finding | **无**。round-1 的 3 major 全部关闭（F-1/F-2/F-3）；round-2 的 5 minor + 1 nit 由本批一并处置（m-1 如实记录为门禁 NOT-APPLICABLE 而非缺陷，见 ADR-068 附段） |

## 5. 评分与评级

- 评级：**B+**（以 round-2 复评为准：可放行、0 major）
- 得分：**90** / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-12-22 | round 1 | F-1 符号链接目录逃逸（守卫只拦文件级链接） | −8 | 评审 round 1 |
| 2026-12-22 | round 1 | F-2 更新失败会先删旧层（数据丢失窗口） | −6 | 评审 round 1 |
| 2026-12-22 | round 1 | F-3 Release Note 称品牌线未推送（实际已推送） | −4 | 评审 round 1 |
| 2026-12-22 | round 1 | F-4~F-8 五项 minor 各 −1 | −5 | 评审 round 1 |
| 2026-12-22 | round 1 | F-9 nit | −1 | 评审 round 1 |
| 2026-12-22 | round 2 | m-2 读取线程 panic 被静默成空输出（解包前守卫可空转） | −4 | 评审 round 2 |
| 2026-12-22 | round 2 | m-3/m-5 主题表过期、m-4 ADR 漏列、n-1 断言选错字符串 | −4 | 评审 round 2 |
| 2026-12-22 | round 2 | m-1 计时断言未登记进内部审计表（判 NOT-APPLICABLE，如实保留） | −2 | 评审 round 2 |

> round-1 扣分后为 76；整改关闭 3 major 后在 round 2 回升至 90。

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

- [x] 发布门 `failed=0`（第 4 次执行 `passed=5 failed=0 not_implemented=0 manual=1`）
- [x] 独立评审完成且无未决 finding（round-1 3 major 全闭；round-2 判可放行）
- [x] `not_implemented` 已由业主明示接受（或本批无）—— **本批无**
- [x] 版本号已按规则递增并提交（0.12.0 → 0.12.1，`z` 段）
- [x] tag 已创建并推送（`v0.12.1` annotated tag 指向 `fc23144`，与 `main` 树一致；`git ls-remote` 已核）
- [x] 分支已删除（本地无残留；远端只有 `main`，`release/0.12.1` 从未推送）
- [x] GitHub Release 已创建并上传 4 平台资产 + `SHA256SUMS.txt`（`v0.12.1`，已设为 latest，`/releases/latest` 解析为它）

## 8. 分发产物台账（GitHub Release `v0.12.1`）

构建基线：tag `v0.12.1`（annotated → `fc23144`）；四目标各自从该 tag 独立构建，未复用他版产物。
`SOXBOT_BUILD_HASH=fc23144` 注入，产物版本形态 `soxbot 0.12.1-fc23144`（完整版 `x.y.z-{hash}`，符合 §5）。

| 平台 | 架构 | 资产 | 构建方式 | 大小 | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| macOS | arm64 | `soxbot-aarch64-apple-darwin.tar.gz` | 本机 `cargo build --release` | 7,106,372 | `4174f0d6d6b453a9c1eb911c616ccd37eb4c1200e3046df935df679a80f816f1` |
| macOS | x86_64 | `soxbot-x86_64-apple-darwin.tar.gz` | 本机交叉 `cargo build --release --target` | 7,462,298 | `1c704bfeab2d636a50f073df671af7fa9bee88492df3a5fc2ee1fbc9d4411ce5` |
| Linux | x86_64 | `soxbot-x86_64-linux.tar.gz` | `cargo zigbuild --target x86_64-unknown-linux-gnu.2.17` | 6,919,012 | `449448b1b30edcf0828950d032fa92d0d24976428ea931ce02e09a563440b104` |
| Linux | aarch64 | `soxbot-aarch64-linux.tar.gz` | `cargo zigbuild --target aarch64-unknown-linux-gnu.2.17` | 6,453,221 | `c77dd091a5da4e72dc6b03dcb5c25d13b48a7629f017e6ef0917371e673391fc` |

校验文件 `SHA256SUMS.txt`（388 字节，每行 `<sha256>  <asset>`）随 Release 上传。

**验收证据（实跑，非声明）**：

1. **版本形态**：本机 `aarch64-apple-darwin` 产物实跑 `soxbot --version` → `soxbot 0.12.1-fc23144`。
2. **归档形态**：`tar -tzf` 仅一个条目 `soxbot`；解包后实跑通过。
3. **glibc 上限**：`objdump -T` 实测 Linux x86_64 最高 `GLIBC_2.17`、aarch64 最高 `GLIBC_2.17`，与平台矩阵「≥ 2.17」一致。
4. **线上端到端**：按 `web/install/install.sh` 第 59/75/77-79 行逻辑实跑——从 `/releases/latest` 解析下载基址 → 取 `SHA256SUMS.txt` → 取资产 → 比对 SHA-256 → 解包 → 冒烟。结果 `CHECKSUM OK` + `soxbot 0.12.1-fc23144`。
5. **`/releases/latest` 解析**：`gh api .../releases/latest` → `v0.12.1`（修复版为 latest，符合「安装器据此解析」的要求）。

**未覆盖（如实记录）**：本机 Rosetta 不可用（`arch -x86_64` 报 `Bad CPU type`）且无容器，故 `x86_64-apple-darwin` 与两个 Linux 目标**只做了构建与二进制形态核验**（`file` / `objdump`），未在对应架构实跑。与 v0.11.1 的既有口径一致（平台矩阵标为 P1/P2「未在目标机实跑」）。
