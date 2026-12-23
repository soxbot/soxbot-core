# 0.12.3 发布批次独立评审报告（round 2 · 复评）

- 评审角色：独立评审者（发布门 MANUAL 步 round 2 复评，独立于实现者；未启用任何子代理）
- 时间：2026-12-24
- 仓库：`/Users/liangbo/Development/onedotnet/sox.bot`
- 分支@HEAD：`release/0.12.3` @ `dfa3e4e`
- 评审范围：round-1 报告 `docs/tasks/release-0.12.3-review.md` 的 6 条 finding（F-1..F-6）是否有效闭合；整改提交 `89ffa91` 的全量 diff；以及整改是否引入新的失实或新缺陷。同时复核 `v0.12.2..HEAD` 区间数字与 `git log --oneline v0.12.2..HEAD` 行数。
- 依据：只读轻量核验 —— `git show/show --stat/diff --numstat/log`、`grep`、`sed`、`cat`、`awk`、`bash scripts/classify-change.sh --self-test`（实跑，28/0）、`/tmp/pu.sh`（一次性判据探针，不改仓库）。未跑 cargo / gate.sh / negative-tests.sh / release-gate.sh。

## 1. 结论

**需修改（仅文档数字，4 处；不涉代码，代码侧 5 条全部有效闭合）**

round-1 的问题集中在三处：**代码侧 F-1（缓存 worktree 基点）**、**文档侧 F-2 / F-3 的失实**、**判据侧 F-4 的漏判**。整改提交 `89ffa91` 的代码改动全部**核实正确**：

- F-1 基点改为 `$(git -C "$ROOT_DIR" rev-parse HEAD)`，且复用/新建之后有 `WT HEAD == root HEAD` 断言，不等即 `exit 2`（fail-closed）。实测 `target/neg-cache/wt` 在 89ffa91（root 现在是 `dfa3e4e`，为纯文档提交，缓存 WT 落后一提交属「下次运行前」的静止状态，被新断言拦截/推进）⇒ 断言本身**当前会报命**，能拦住旧树静默复用。
- F-2 文档旗标已改为真旗标 `--pub-use-files`（`classify-change.sh:136` 的 `usage()` 确已登记）。
- F-4 判据放宽为「`pub` 后至少一个空白再 `use`」；`--self-test` 实跑 **28 passed / 0 failed**（㉖㉗㉘ 在内）。独立探针验证**新判据没有把不该命中的形态误命中**：`pub(crate) use` / `pub(super) use` / `pub mod` / `pub struct` / `pub fn` / `pub const` / `// pub use` / `pub use_x` 全部 miss；`pub  use` / `pub\tuse` / `pub  use {a,b};` hit。
- F-5 profraw 清理改为 `mkdir -p` + `find` 失败 `exit 2`，已无 `|| true` 兜底。
- F-6 死常量 `WALL_SECS` 已删（仅剩注释里的说明行）。

**残留问题**都属文档层面的**数字/锚点失实**，且 F-3 的整改本身**新引入了一处表内自相矛盾**（逐面 `docs/` 仍是旧区间的数字）。三处残留均不影响代码/门禁行为，但正是 round-1 F-3 点名过的同一类缺陷（「凭印象写数字」），而本项目的 §7 checklist 明令「在文档里承诺某能力/数字 ⇒ 先确认实况」。修起来是 4 行文字，建议打 tag 前改掉。

## 2. 评级与得分

- 评级：**A**
- 得分：**95 / 100**

扣分台账（round 2 增量）：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-12-24 | 发布门 MANUAL 复评 | N-1：§1「逐面（本批 7 笔）」的 `docs/` 数字仍是旧区间的 `+596 −17`（实测本批 7 笔为 `+559 −14`）⇒ 逐面合计 `+1595 −74` 与同表总计 `+1558 −71` 自相矛盾（F-3 整改时只改总计、没改逐面） | −3 | 独立评审 |
| 2026-12-24 | 发布门 MANUAL 复评 | N-2：区间表 `v0.12.2..HEAD` 行与「`git log --oneline v0.12.2..HEAD` 实测 **12** 行」的数值实为 `de6c0b7` 时的数字，但标签写的是 `HEAD`；当前 HEAD（`dfa3e4e`）实测为 **20 文件 / +2071 −80**、**14 行** | −2 | 独立评审 |

round-1 的扣分（−9 / −4 / −3）本轮**全部撤销**（对应 finding 已闭合）。加分备注不计分：F-1 附带了断言（同 AGENTS.md「两处答案必须相等」形态）；F-4 在 ADR-075 记了反向验证（换回旧判据 26/2 转红）。

## 3. round-1 六条逐条闭合判定表

| id | 严重度 | 是否闭合 | 证据 |
| --- | --- | --- | --- |
| F-1 | major | **闭合** | `scripts/negative-tests.sh:189-215`：`ROOT_HEAD="$(git -C "$ROOT_DIR" rev-parse HEAD)"`；复用分支 `git -C "$WT" checkout --detach --force "${ROOT_HEAD}"`（`:191`）；新建分支 `worktree add --detach "$WT" "${ROOT_HEAD}"`（`:200`）；之后断言 `WT_HEAD == ROOT_HEAD`，不等 `exit 2`（`:208-215`）。实测：`git -C target/neg-cache/wt rev-parse --short HEAD` = **89ffa91**、`git rev-parse --short HEAD` = **dfa3e4e**（不等，但 `dfa3e4e` 是 89ffa91 之后的纯文档提交；新断言在下次运行会判别，不会静默跑旧树）；`b1daa29`→已推进，缓存 WT 的 `Cargo.toml:17` = `0.12.3`（不再是 0.12.2）。 |
| F-2 | major | **闭合** | `docs/tasks/release-0.12.3.md:162` 已改成 `--pub-use-files`，并追加「`classify-change.sh --help` 有登记」。`grep -rn 'print-pub-use-files' docs scripts` 现只命中评审报告与扣分台账/整改表里的**引用原文**（`docs/tasks/release-0.12.3.md:143,151` 与 `release-0.12.3-review.md` 多处），无任何「承诺该旗标可用」的语句。真旗标核对：`classify-change.sh:136`（usage）、`:496`（解析）均有。 |
| F-3 | major | **部分闭合**（残留并入 N-1 / N-2） | ① §1 三行区间表已建（`:33-37`）：`fe5b646^..b1daa29` = **15 文件 / +1558 −71** ✅（实测吻合）、`v0.12.2..b1daa29` = **15 / +1595 −74** ✅（实测吻合）、`v0.12.2..HEAD` = 19 / +1856 −81 ✗（实测该数字是 `de6c0b7` 的；当前 HEAD = 20 文件 / +2071 −80）→ N-2；② 「`git log --oneline v0.12.2..HEAD` 实测 12 行」✗（当前实测 14 行；12 是 `de6c0b7` 时的数）→ N-2；③ ADR-076 `s5_repo_env_shape_validation` 由「12 畸形」改为「**11 畸形** —— 评审 F-3 改正；另有 2 条合法值断言」✅（`crates/core/src/prompt/official.rs:457-469` 的 `bad` 数组逐条数得 11；同处 `assert_eq!(with("me/mirror"),…)` 与 `with("  a.b-c_d/e.f-g_h  ")` 确为 2 条合法值断言）；④ 但 §1 `:39`「逐面（本批 7 笔）」里的 `docs/` **仍是 +596 −17**（实测本批 7 笔 `docs/` = 8 文件 **+559 −14**；`+596 −17` 是 `v0.12.2..b1daa29` 的）→ N-1。 |
| F-4 | minor | **闭合** | `scripts/classify-change.sh:215-225`：`case "${seg}" in pub[[:space:]]*)` + 去 `pub` 后剥前导空白 + `case '"use" | "use"[[:space:]]*'`。自检实跑：`CLASSIFY SELF-TEST SUMMARY passed=28 failed=0`（新增 ㉖ 两空格 / ㉗ TAB / ㉘ `pub   struct` 反向对照，全 PASS）。独立探针（`/tmp/pu.sh`）复核无误命中：`pub(crate) use` miss、`pub(super) use` miss、`pub mod` miss、`pub struct` miss、`pub fn` miss、`pub const` miss、`// pub use` miss、`pub use_x` miss、`pubself` miss；命中集只落在 `pub use` / `pub  use` / `pub\tuse` / `pub  use {a,b};` 这类真有 `use` 的形态。ADR-075 已追加「后续」段记录该漏判与修改。 |
| F-5 | minor | **闭合** | `scripts/negative-tests.sh:233-241`：`for d in …; mkdir -p "$d" \|\| { ERROR; exit 2 }; if ! find "$d" -maxdepth 1 \( -name '*.profraw' -o -name '*.profdata' \) -delete 2>/dev/null; then ERROR; exit 2; fi`。`grep -n 'profraw\|profdata\|mkdir -p' scripts/negative-tests.sh` 该段已无 `\|\| true` 兜底，与 `gate.sh` 的 fail-closed 同口径。 |
| F-6 | nit | **闭合** | `scripts/load-flake-repro.sh:41-47`：`WALL_SECS=900` 定义行已删，改为注释说明「本脚本自身不设墙钟，D3 的墙钟由调用方 `run-with-timeout.sh <秒>` 提供（超时 124）」。`grep -rn WALL_SECS scripts docs/tasks/release-0.12.3.md` 只命中注释行与两处台账引用行。 |

## 4. 新引入的问题

| id | 严重度 | 位置 | 事实与证据 | 建议 |
| --- | --- | --- | --- | --- |
| N-1 | minor | `docs/tasks/release-0.12.3.md:39` | 标题写「逐面（**本批 7 笔**）」，却列 `crates/` 3 文件 +317 −17（✅）、`scripts/` 4 文件 +682 −40（✅）、`docs/` 8 文件 **+596 −17**（✗：本批 7 笔实测 `docs/` = 8 文件 **+559 −14**；`+596 −17` 是 `v0.12.2..b1daa29` 的数字）。⇒ 同一段里逐面合计 `+1595 −74` 与正上方总计行 `+1558 −71` **自相矛盾**（差 37 行）。这是 F-3 整改时「只改总计、漏改逐面」留下的；证据命令：`git diff --numstat fe5b646^..b1daa29 \| awk '{split($3,p,"/"); k=p[1]; f[k]++; a[k]+=$1; d[k]+=$2} END{for(k in f) print k": "f[k]" +"a[k]" -"d[k]}'` | 把 `:39` 的 `docs/` 改成 `+559 −14`；并顺手核 `crates/`/`scripts/` 两列（本轮复核吻合并无需改）。 |
| N-2 | minor | `docs/tasks/release-0.12.3.md:37`、`:41-42`（另 `docs/design/decisions/adr-076-release-0.12.3-contract-compat.md:29-35` 同形态） | 标着 `v0.12.2..HEAD` 的行写 `19 文件 / +1856 −81`、正文写「`git log --oneline v0.12.2..HEAD` 实测 **12** 行」——这两个数只对 `v0.12.2..de6c0b7` 成立；当前 HEAD（`dfa3e4e`）实测为 **20 文件 / +2071 −80**、**14 行**。`HEAD` 是自指的：这份 Note 每被改写/提交一次，`HEAD` 数字就变一次，写死的数字必然在下一个 commit 立刻失实。ADR-076 `:29` 的 `git diff --stat v0.12.2..HEAD` = 15 / +1595 −74 同样其实是 `v0.12.2..b1daa29` 的数。 | 把「HEAD」改成显式锚点（`v0.12.2..de6c0b7`），或把该行改成「以 `git diff --numstat v0.12.2..<打 tag 时的 HEAD>` 现算为准」。ADR-076 的范围统计标题同理改成具体区间。 |

横向复核（未单列 finding）：
- F-1 的断言在「残留损坏 WT」路径也成立：损坏分支 `worktree remove --force` → `prune` → `worktree add --detach "$WT" HEAD`（`:197`，注意此处 `-C "$ROOT_DIR"` 语境，`HEAD` 就是 root HEAD）—— 之后统一走 `WT_HEAD` 断言，不会漏出半坏 WT。
- F-1 的 `cleanup()`：缓存模式下仍不 `worktree remove`（设计如此，保留做缓存），非缓存模式下保留原有 `remove --force || true` + `prune || true`（这里 `|| true` 属于清理收尾、不属判据面，可接受）。
- F-1 / F-4 以外的原有改动（`ADR-075` 后附加 18 行、`adr-076` 一行）均只增不删，未动既有判据。

## 5. 未决 finding 数

**2 条**（均为文档数字类 minor：N-1、N-2）。round-1 的 6 条（含 3 条 major）**全部闭合**或部分闭合后转化（F-3 的残留编号为 N-1/N-2）。

> 按「必须先修才能打 tag」口径：本轮**无** must-fix 代码项；N-1 / N-2 建议在打 tag 前顺手改掉（4 行文字），也可由业主明示接受后放行。

## 6. 未能验证的部分

1. 未跑任何 cargo / gate.sh / negative-tests.sh / release-gate.sh（按复评纪律 10 分钟只读预算）。因此 round-3 记录里「GATE SUMMARY passed=11 failed=0 / CONTRACT 3/0/0 / NEGATIVE 92/0 / RELEASE GATE passed=5 manual=1」这些数字**采信了 release note §3 的记录**，本轮未独立复算。
2. ADR-075 新记的「换回旧判据后自检 26 passed / 2 failed（㉖㉗ 转红）」未复现（复现需要改脚本，本轮为只读；自检 28/0 已实跑确认）。
3. `target/neg-cache/wt` 当前 @ `89ffa91` 与 root @ `dfa3e4e` 不等：这是 round-3 门禁（在 89ffa91 上）之后又提交了纯文档的 `dfa3e4e` 所致，非缺陷；本轮未实际运行 `negative-tests.sh` 观测「断言拦住/推进到 dfa3e4e」的端到端结果。
4. `git worktree list` 当前 2 条（root + 缓存 WT），未超上限 4；未做 `git branch --no-merged main` 全量巡检（非本次复评任务范围）。
5. `standard` 门禁的手工 `cp` 对齐、round 1/2 门禁的原始日志落盘，与 round 1 同样无法在本机核对（材料自陈已落盘为诚实边界）。

---

未决 finding：2 条（N-1、N-2）
