# Release Note — 0.12.3（补丁版：0.12.2 评审遗留处置 + 判据面修复 + 门禁提速）

> **状态：已发布（2026-12-23）** ——本文件为发布门（B 轨）唯一文档产出。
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

**本批 = 第 3–9 笔**（7 笔）。范围统计（评审 F-3 改正：三个区间的数字各不相同，须写准）：

| 区间 | 实测（`git diff --numstat`） |
| --- | --- |
| **本批 7 笔** `fe5b646^..b1daa29` | **15 文件 / +1558 −71** |
| `v0.12.2..b1daa29`（含两笔 0.12.2 收口） | 15 文件 / +1595 −74 |
| `v0.12.2..de6c0b7`（写本 Note 时的锚点；含 Note/ADR/发布门记录） | 19 文件 / +1856 −81 |

逐面（本批 7 笔，复评 N-1 已改正）：`crates/` 3 文件 **+317 −17**、`scripts/` 4 文件 **+682 −40**、
`docs/` 8 文件 **+559 −14**（三项相加 = 15 文件 / +1558 −71，与上表首行一致）。

> 复评 N-2 提醒：上表是**写就时**的数字，随 HEAD 前进会变（每加一份文档就多几行）。
> 打 tag 时的 `v0.12.2..HEAD` 实测见 §8 台账；**范围归属判断不依赖这些数字**，依据是逐笔
> `git show --stat`。当前 `git log --oneline v0.12.2..HEAD` 的行数同理随 HEAD 增长
> （写就时 12 行，复评时 14 行）。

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

**round 3**（2026-12-23，于 `89ffa91`，耗时 **444.9 s**，峰值 RSS 14.6 MiB，评审 F-1..F-6 整改后重跑）：

```text
RELEASE GATE SUMMARY  version=0.12.3 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

`GATE SUMMARY passed=11 failed=0` / `CONTRACT 3/0/0` / `NEGATIVE 92/0`。
（耗时高于 round 2 的 297.0 s：F-1 整改把缓存 worktree 从 `b1daa29` 推进到新 HEAD，
触发一次增量重编；这是**修复换来的正确性代价**，不是回归。）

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
| 评审者 | 独立子代理（发布门 MANUAL 步，独立于实现者） |
| 评审范围 | `v0.12.2..de6c0b7`（本批 7 笔 + 版本号/ADR/Release Note） |
| 结论 | **round 1：需修改**，B 84/100（0 blocker / 3 major / 2 minor / 1 nit）<br>**round 2（复评）：可放行**，A 95/100（N-1/N-2 两条 minor 文档数字已改） |
| 产出文件 | `docs/tasks/release-0.12.3-review.md`（round 1）<br>`docs/tasks/release-0.12.3-review-round2.md`（round 2） |
| 未决 finding | **无**（round 1 的 6 条已全部闭合；复评新提 N-1/N-2 已改） |

## 5. 评分与评级

- 评级：**A**（以 round 2 复评为准）
- 得分：**95** / 100（round 1 为 B 84）
- 扣分台账（round 1）：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-12-23 | 发布门 MANUAL | F-1 缓存 worktree 未推进到新 HEAD（`HEAD` 自解析）⇒ 缓存开启时 NEGATIVE 跑旧源码树 | −9 | 独立评审 |
| 2026-12-23 | 发布门 MANUAL | F-2 文档承诺不存在的旗标 `--print-pub-use-files` | −4 | 独立评审 |
| 2026-12-23 | 发布门 MANUAL | F-3 文档数字/计数与实况不符（3 处） | −3 | 独立评审 |

## 4b. round 1 整改（全部已修，逐条附证据）

| id | 严重度 | 整改 | 证据 |
| --- | --- | --- | --- |
| F-1 | major | `negative-tests.sh` 复用分支由 `HEAD` 改为 `$(git -C "$ROOT_DIR" rev-parse HEAD)`，并在之后**断言** `WT HEAD == root HEAD`（不等即 exit 2 fail-closed） | 实测：`target/neg-cache/wt` 之前停在 `b1daa29`（`Cargo.toml` 仍是 0.12.2），修复后 `git -C target/neg-cache/wt rev-parse HEAD` = `de6c0b7`、`Cargo.toml` = `0.12.3` |
| F-2 | major | 文档旗标名 `--print-pub-use-files` → `--pub-use-files`（与 `classify-change.sh` 一致） | `grep -rn 'print-pub-use-files' docs scripts` 现在只在评审报告里（引用原文） |
| F-3 | major | §1 改为三行区间表（本批 7 笔 `fe5b646^..b1daa29` = 15 文件 / +1558 −71；`v0.12.2..b1daa29` = 15 / +1595 −74；`v0.12.2..HEAD` = 19 / +1856 −81），注明 `git log --oneline v0.12.2..HEAD` 实测 **12** 行；ADR-076 的 `s5_repo_env_shape_validation` 由「12 畸形」改为 **11 畸形** | 三个区间数字均 `git diff --numstat` 实测；`bad` 数组逐条数得 11 |
| F-4 | minor | `line_has_top_pub_use` 放宽为 `pub` 后**至少一个**空白再 `use`（`pub  use` / `pub<TAB>use` 现命中）；自检 25 → 28 例（㉖㉗㉘） | **反向验证非恒真**：换回旧判据后 `26 passed / 2 failed`（㉖㉗ 转红）；恢复后 28/0 |
| F-5 | minor | profraw 清理改 `mkdir -p` + **不吞失败**（删不掉即 exit 2 fail-closed，与 `gate.sh` 同口径），不再 `2>/dev/null \|\| true` | 实测清理前 `target/neg-cache/target/llvm-cov-target` 有 **95** 个 profraw 残留；新实现会清空并在失败时报错 |
| F-6 | nit | 删除从未被读取的死常量 `WALL_SECS=900`，并在注释说明 D3 的墙钟由调用方 `run-with-timeout.sh` 提供 | `grep WALL_SECS` 仅剩注释里的说明行 |

**复评（round 2）的 2 条 minor（已改）**：

| id | 事由 | 整改 |
| --- | --- | --- |
| N-1 | §1 逐面表 `docs/` 写 `+596 −17`，实测 **+559 −14**（三项相加才等于同段合计 +1558 −71） | 已改；并把「三项相加 = 首行合计」写进文中 |
| N-2 | 标「`v0.12.2..HEAD`」的数字是写就时的（`de6c0b7`），随 HEAD 前进会变（复评时已是 20 文件 / +2071 −80、`git log` 14 行） | 锚点改写为 `v0.12.2..de6c0b7`，并注明数字随 HEAD 增长、范围归属不依赖数字 |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① 两处环境变量形状校验是**行为收紧**：`SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF` 的非法值现在回落缺省。缓解：此前这类值无法形成合法 GitHub API URL（`?`/`#`/`%`/`@`/`:` 与跨段 `..` 会改写或截断）。② 判据面变严：改 `crates/*/src/**/mod.rs` 或增删 `pub use` 现在会被要求同批带 ADR（`contract_check=1`）。缓解：按内容判（`pub use`），实测误触发约 2/200 笔，仅受限于路径近似（`mod.rs` 路径判约 100/200 笔，见 ADR-073）。③ 新增 `scripts/load-flake-repro.sh` 不进门禁（无机制替它兜底），故其自终止循环与 `trap` 已写入脚本注释与教训 L-X。 |
| 早期信号 | `soxbot update skills` 走非缺省仓库/ref 时行为变化 ⇒ 检查 `is_repo_coord` / `is_git_ref` 是否误拒；贡献者提交被要求 ADR 而实际未改公开面 ⇒ 检查 `pub use` 判据（`--pub-use-files` 可查命中集合；`classify-change.sh --help` 有登记）。 |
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

- [x] 发布门 `failed=0`（round 3，`passed=5 failed=0 not_implemented=0 manual=1`）
- [x] 独立评审完成且无未决 finding（round 1 的 6 条全部闭合；round 2 复评 **A 95/100 可放行**，未决 0）
- [x] `not_implemented` 已由业主明示接受（或本批无）—— **本批无**
- [x] 版本号已按规则递增并提交（0.12.2 → 0.12.3，`z` 段）
- [x] tag 已创建并推送（`v0.12.3` annotated → `d49d1d6`；`git ls-remote` 命中 `596b48f4`）
- [x] 分支已删除（`release/0.12.3` was `d49d1d6`；`git branch -a` 仅 `main` + `origin/main`）；合并回 `main` = `c851de4`（树与 tag 逐字节一致）
- [x] GitHub Release 已创建并上传四平台资产（`v0.12.3`，**latest**；5 资产：4 个 `.tar.gz` + `SHA256SUMS.txt`；台账见 §8）

## 8. 分发产物台账（GitHub Release `v0.12.3`）

构建基线：tag `v0.12.3`（annotated → `d49d1d6`）；四目标各自从该 tag 的临时 worktree 独立构建
（`/tmp/soxbot-rel-0123`，detached HEAD `d49d1d6`）。`SOXBOT_BUILD_HASH=d49d1d6` 注入，
产物版本形态 `soxbot 0.12.3-d49d1d6`（完整版 `x.y.z-{hash}`，符合 §5）。

| 平台 | 架构 | 资产 | 构建方式 | 大小 | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| macOS | arm64 | `soxbot-aarch64-apple-darwin.tar.gz` | 本机 `cargo build --release` | 7,093,253 | `b32ab05890bf8db964db776696249c60657350aa211482940f4db49bc74bf778` |
| macOS | x86_64 | `soxbot-x86_64-apple-darwin.tar.gz` | 本机交叉 `cargo build --release --target` | 7,479,008 | `73b347c6c75178a5511c63daea0f6b7e73555c16090cd033c613acfe7af38910` |
| Linux | x86_64 | `soxbot-x86_64-linux.tar.gz` | `cargo zigbuild --target x86_64-unknown-linux-gnu.2.17` | 6,924,215 | `b0e7c9fa70e038793888c3e614caea809c6ee5a105dd72b02d32a6221ccdf4be` |
| Linux | aarch64 | `soxbot-aarch64-linux.tar.gz` | `cargo zigbuild --target aarch64-unknown-linux-gnu.2.17` | 6,463,350 | `ace2a85881da1eb6258fc020f59c78c9089468cbd512286da40db891d0a5e6ce` |

校验文件 `SHA256SUMS.txt`（388 字节，每行 `<sha256>  <asset>`；自身 digest `9edb062b2330a2ff5f543f8711c3926f05c346a44f565e2c0ad9ce63e26d7b87`）随 Release 上传。
**设为 latest**：`gh api repos/soxbot/soxbot-core/releases/latest` → `v0.12.3`（实测）。

**验收证据（实跑，非声明）**：

1. **版本形态**：本机 `aarch64-apple-darwin` 产物实跑 `./soxbot --version` → `soxbot 0.12.3-d49d1d6`。
2. **归档形态**：`tar -tzf` 四个资产**均只有一个条目 `soxbot`**；解包后实跑通过。
3. **二进制形态**：`file` 实测 —— arm64 Mach-O、x86_64 Mach-O、x86_64 ELF（pie）、aarch64 ELF（pie）。
4. **glibc 上限**：`objdump -T` 实测两 Linux 目标最高 `GLIBC_2.17`，与平台矩阵「≥ 2.17」一致。
5. **线上端到端**：按 `web/install/install.sh` 逻辑实跑 —— 从 `/releases/latest` 解析下载基址 →
   取 `SHA256SUMS.txt` → 取资产 → 比对 SHA-256 → 解包 → 冒烟。结果 `CHECKSUM OK` +
   `soxbot 0.12.3-d49d1d6`。
6. **平台大小与 digest 一致**：`gh release view v0.12.3 --json assets` 的 5 项 size 与 digest
   逐一与上表及 `SHA256SUMS.txt` 相符。

**累积关系（实测）**：`git merge-base --is-ancestor v0.12.2 v0.12.3` = **YES**（v0.12.0 / v0.12.1 同），
即本版包含此前三版全部能力。

**未覆盖（如实记录）**：本机 Rosetta 不可用且无容器，故 `x86_64-apple-darwin` 与两个 Linux 目标
**只做了构建与二进制形态核验**（`file` / `objdump`），未在对应架构实跑（与 v0.12.0–v0.12.2
既有口径一致）。
