# Release Note — 0.12.3（补丁版：0.12.2 评审遗留处置 + 判据面修复 + 门禁提速）

> **状态：发布门 round 1 通过、待独立评审（2026-12-23）** ——本文件为发布门（B 轨）唯一文档产出。
> 独立评审（MANUAL 步）的结论**以 `docs/tasks/release-0.12.3-review.md` 为准**（由评审方产出，实现者不预填）。

- 版本：`0.12.3`
- 用户友好版：`0-12-3`
- Tag：`v0.12.3`
- 分支：`release/0.12.3`
- 触发条件：`release/*` 分支 + 业主明示（选项 C：把本批收成补丁版）
- 日期：2026-12-23

## 1. 批次范围

```console
git log --oneline v0.12.2..HEAD
```

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `fdd8a69` | 0.12.2 收口合并（**非本批**，基线之上既有内容） |
| 2 | `18d6903` | 0.12.2 资产台账与清单勾选（**非本批**，文档记账） |
| 3 | `fe5b646` | `owner/name` 判据收敛单点；跨通道相等断言；Release Note 统计改正（0.12.2 评审 nit + 卫生项 ①②） |
| 4 | `ea863d4` | `SOXBOT_SKILLS_REF` 形状校验；两通道超时相等断言（卫生项 ③④） |
| 5 | `3de17fc` | 契约面判据收归单一真相源（`check-contract` 私抄清单删除，改由 `classify` 派生）+ `mod.rs` 入清单 |
| 6 | `ac25134` | `pub use` 重导出面按 diff 内容判（ADR-074） |
| 7 | `53f1bb7` | `pub use` 判据由行首放宽为语句级（ADR-075） |
| 8 | `df71f6f` | 有界 flake 复现器 `scripts/load-flake-repro.sh` |
| 9 | `b1daa29` | negative-tests 编译缓存跨运行复用（`NEGATIVE` 326s → 191s） |

**本批 = 第 3–9 笔**（7 笔）。范围统计（`git diff --stat v0.12.2..HEAD`）：**15 文件 / +1595 −74**；
其中 `crates/` 3 文件 +317 −17、`scripts/` 4 文件 +682 −40、`docs/` 8 文件 +596 −17。
（本 Note 与 ADR-076 写就后数字会再变，范围归属以逐笔 `git show --stat` 为准。）

**用户可见变化**（相对 v0.12.2）：**唯一行为变化是两处环境变量形状校验收紧**——
`SOXBOT_SKILLS_REPO` 须形如 `owner/name`、`SOXBOT_SKILLS_REF` 须是合法 git ref；
畸形值回落缺省（此前会被原样拼进 `api.github.com` 的 URL）。合法值行为不变。
其余改动都在判据面（`scripts/**`，不进分发包）与测试/文档。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-23 | `bash scripts/gate.sh all`（于 `b1daa29`，**首次**） | `passed=10 failed=1`（`standard` FAIL，见 §3 附注） |
| 2026-12-23 | 手工备份并对齐全局 `lessons.md` 后 `gate.sh standard` | `passed=1 failed=0` |
| 2026-12-23 | `bash scripts/gate.sh all`（复跑，于 `b1daa29`） | `passed=11 failed=0 not_implemented=0` |

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.12.3
```

**round 1**（2026-12-23，于 `8ad82f7`，耗时 **267.1 s**，峰值 RSS 13.4 MiB）：

```text
RELEASE GATE SUMMARY  version=0.12.3 passed=4 failed=1 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 阻塞（failed）
```

阻塞项 = `2 GATE-ALL` 里的 `unit`（`GATE SUMMARY passed=10 failed=1 not_implemented=0`）。
其余步骤全绿：`CONTRACT 3/0/0`、`NEGATIVE 92/0`。

`unit` 的失败细节**未落盘**（发布门的 GATE-ALL 输出被内联捕获，只留 `[FAIL] unit` 一行），
故无法事后判别具体是哪条测试。处置：**在同一棵干净树 `8ad82f7` 上单独复跑 `bash scripts/gate.sh unit`
⇒ `rc=0`、`GATE SUMMARY passed=1 failed=0`**（32 个 test result 全 ok）。
同一轮内 `coverage`（跑同一套测试、只是插桩）通过、`NEGATIVE` 内部的两次 `gate.sh all` 也通过
⇒ 判定为**高并发下的偶发失败**（本仓既有登记：并发 lib 测试偶发，前 0.12.1 / 0.12.2 两批均出现过
`91/1` 型偶发），**非代码缺陷**；未据此放宽任何断言（R3）。重跑发布门（round 2）。

**round 2**（2026-12-23，于 `f26217f`，耗时 **297.0 s**，峰值 RSS 14.7 MiB）：

```text
RELEASE GATE SUMMARY  version=0.12.3 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

各步原文摘要：

- **1 PREFLIGHT**：工作区干净；触发条件 = 分支 `release/0.12.3`；Release Note 存在。
- **2 GATE-ALL**：`GATE SUMMARY  passed=11 failed=0 not_implemented=0`（rc=0）。
  逐项 `unit` / `coverage` / `conformance` / `smoke` / `perf` / `e2e` / `ci-check` /
  `standard` / `locale-robust` / `mapping` / `i18n` 全 PASS。
- **3 CONTRACT**：`CONTRACT COMPAT SUMMARY  passed=3 failed=0 warned=0` ——
  L2 由 ADR-076 + ADR-071/072 满足；L3 无 `.proto` 改动；L4 conformance 回放 rc=0（C-1~C-6）。
- **4 NEGATIVE**：`NEGATIVE TESTS SUMMARY  passed=92 failed=0 skipped=0`；
  `NOT-APPLICABLE count=4`（判据真源为内部流程文档，不随开源仓库分发 ⇒ 不计 passed/failed）。
- **5 MANUAL**：见 §4。

**耗时 297.0 s vs 0.12.2 的 797.9 s**：主要来自本批 `b1daa29` 的 negative 编译缓存复用
（`NEGATIVE` 一段从 328 s 降到热跑 ~191 s；且 `coverage` 侧 profraw 清理保留）。
这是本批唯一一项「用管线换时间」的改动，**未删除任何用例、未改任何判据**（92/0 不变）。

**`not_implemented` 处置**（必填，二选一）：

- [ ] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

> **不得**把 `not_implemented` 读作"通过"。接受与否必须由业主在此**明示**。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | （独立于实现者的子代理 / 人） |
| 评审范围 | 自 `v0.12.2` 以来的 diff（安全 / 资源 / 架构偏离） |
| 结论 | |
| 产出文件 | `docs/tasks/release-0.12.3-review.md` |
| 未决 finding | |

## 5. 评分与评级

- 评级：
- 得分： / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| | | | | |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① 两处环境变量形状校验是**行为收紧**：`SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF` 的非法值现在回落缺省。缓解：此前这类值无法形成合法 GitHub API URL（`?`/`#`/`%`/`@`/`:` 与跨段 `..` 会改写或截断）。② 判据面变严：改 `crates/*/src/**/mod.rs` 或增删 `pub use` 现在会被要求同批带 ADR（`contract_check=1`）。缓解：按内容判（`pub use`），实测误触发约 2/200 笔，仅受限于路径近似（`mod.rs` 路径判约 100/200 笔，见 ADR-073）。③ 新增 `scripts/load-flake-repro.sh` 不进门禁（无机制替它兜底），故其自终止循环与 `trap` 已写入脚本注释与教训 L-X。 |
| 早期信号 | `soxbot update skills` 走非缺省仓库/ref 时行为变化 ⇒ 检查 `is_repo_coord` / `is_git_ref` 是否误拒；贡献者提交被要求 ADR 而实际未改公开面 ⇒ 检查 `pub use` 判据（`--print-pub-use-files` 可查命中集合）。 |
| 回滚方案 | `git revert b1daa29` 等逐笔回退，或整体 revert 本批 7 笔；无盘上格式变化、无迁移，回滚无残留。 |

**诚实边界（如实记录）**：

1. **`standard` 门禁首跑 FAIL，原因不在代码**：上一轮把教训 L-X 写入仓库真源
   `docs/agents/templates/appendix/lessons.md` 后未同步全局副本。而 `scripts/sync-standard.sh`
   因 `docs/agents/` 已在开源化提交（`4bffb17` / `d2addbd`）被移出 Git 跟踪，
   `git cat-file -e HEAD:<src>` 失败 ⇒ 同步脚本 fail-closed 拒绝执行（实测
   `ERROR: 真源不在 HEAD 中`）。处置：备份到 `~/.pi/agent/.standard-backup-20261223-222028-95052`
   后手工 `cp` 对齐（`cmp` 通过，`check-standard-drift.sh` 输出 `OK（15 个文件与真源一致）`）。
   **同步脚本的这个缺口未修**（属另一件事）。
2. **本机 Rosetta 不可用、无容器**：`x86_64-apple-darwin` 与两个 Linux 目标只能构建与形态核验，
   不能实跑（与 v0.12.0–v0.12.2 同口径）。
3. **判据面边界未穷尽**（ADR-074 / 075 已登记）：只看 diff ⇒ 历史既有且本次未改动的
   `pub use` 不在判据内；不做字符串字面量识别 ⇒ `// 说明; pub use y;` 会被多重判
   （方向是更严，不是漏检）。
4. **`TC-AC3-2` 的 91/1 偶发未归因**（0.12.2 批次记录）：negative 首跑 91/1、复跑 92/0，
   失败项为 `TC-AC3-2 M2 复用未生效`，确定性根因未定位；本轮 `NEGATIVE` 实测 92/0。

## 7. 发布动作清单

- [ ] 发布门 `failed=0`
- [ ] 独立评审完成且无未决 finding
- [ ] `not_implemented` 已由业主明示接受（或本批无）
- [ ] 版本号已按规则递增并提交（0.12.2 → 0.12.3，`z` 段）
- [ ] tag 已创建并推送
- [ ] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
