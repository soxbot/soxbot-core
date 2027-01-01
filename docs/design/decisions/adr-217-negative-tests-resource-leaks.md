# ADR-217：`negative` 的两处资源泄漏（陈旧临时目录 + 无界失败现场）

- 状态：accepted（轻轨，`contract_check=0`，2027-01-01）
- 关联：ADR-212（清扫兜底）· ADR-216 §4（自己登记的边界）

## 1. 背景

ADR-216 §4 登记了一条边界：「若某轮已进入 `negative-tests.sh`，整组终止可能留下临时
worktree —— 那属它自己的清理责任，本轮未改」。本轮去核这条**责任到底落没落地**，
查出两处真泄漏。

### 泄漏① 陈旧 `soxbot-negatives.*` 临时目录无人清

`negative-tests.sh:147` 用 `mktemp -d "${TMPDIR:-/tmp}/soxbot-negatives.XXXXXX"`，靠
`trap cleanup EXIT` 删。但进程被 **SIGKILL**（整组终止的第二步 / 用户 `kill -9`）时
**trap 不执行** ⇒ 目录泄漏。实测 `grep`：**全仓没有任何清理点**（`grep -n
'soxbot-negatives' scripts/*.sh` 只命中创建它的那一行）。

### 泄漏② `target/neg-failures/` 只增不删

失败现场留档（`cleanup` 里 `cp -R` 到 `target/neg-failures/<RUN_ID>/`）**没有任何保留
上限**。实测攒到 **13 份 / 26M**（最老 2026-12-25，最新 2027-01-01）。

## 2. 决策

| # | 改法 | 位置 |
| --- | --- | --- |
| ① | `sweep-orphans.sh` 新增 `sweep_stale_tmpdirs()`：扫 `${TMPDIR:-/tmp}` 与 `/tmp` 下的 `soxbot-negatives.*` 目录，**mtime 早于 24 小时**才删（正在跑的那份不动）；`--dry-run` 只列不删；汇总行加「陈旧临时目录=N」 | `scripts/sweep-orphans.sh`（门禁收尾自动跑） |
| ② | `negative-tests.sh` 新增 `prune_failures()`：按目录名（`YYYYMMDD-HHMMSS-pid`，字典序即时间序）倒序保留最近 **N=5** 份，其余 `rm -rf`；在 `cleanup` 的失败分支里先拷贝再裁剪（保证刚生成的那份在 N 之内） | `scripts/negative-tests.sh` |

`NEG_KEEP_FAILURES` 可覆盖（默认 5）。

## 3. 验证（实测）

| 项 | 结果 |
| --- | --- |
| ① dry-run 识别 | 造 mtime=2020 的 `/tmp/soxbot-negatives.STALE1` ⇒ `[dry] 会清陈旧临时目录 …`，汇总 `陈旧临时目录=1` |
| ① **双向**（陈旧清、新鲜留） | 再建 `FRESH1`（mtime 现在）⇒ 真跑后 STALE1 **消失**、FRESH1 **留存** |
| ② 裁剪生效 | 实跑 prune：`target/neg-failures` **13 → 5 份**、**26M → 11M**；保留的正是最新 5 个（`20261230-…` ~ `20270101-191253-…`） |
| 自测不回归 | `sweep-orphans.sh --self-test` **4/4 PASS** |

## 4. 边界（如实）

- ① 的 24 小时门槛：用 `find -mtime +0`（一天前）。**正在跑的那份**（刚创建）不会被动；
  但若某次跑超 24 小时，理论上会被误删 —— `negative` 实测几十分钟，余量充足。
- ① 只在 `sweep-orphans.sh` 里做（`gate.sh` 收尾会自动调）⇒ 若长期不跑门禁，目录仍会攒
  （但每次跑门禁都会清，不会再无界增长）。
- ② 的裁剪只在**失败时**触发（成功路径本来就不写 `neg-failures`）。若**从不失败**，旧的
  那份不会被主动裁 —— 但也不会再增长。
- `target/neg-cache/wt`（跨运行保留的缓存 worktree）经核是**设计如此**（固化增量编译），
  不是泄漏；开工时 `reset_worktree` 会复位它（实测干净）。
- 另发现一个**孤儿 worktree** `sox.bot-gui`（分支 `feat/gui-surface`，停在 `a73a6034`）——
  按 AGENTS.md 巡检规则应报给业主，**本轮未动**（不是我建的；是否清理需业主决定）。
