# 0.12.3 发布批次独立评审报告

- 评审角色：独立评审者（发布门 MANUAL 步，独立于实现者；本人即评审者，未启用任何子代理）
- 时间：2026-12-23
- 仓库：`/Users/liangbo/Development/onedotnet/sox.bot`
- 分支@HEAD：`release/0.12.3` @ `de6c0b7`
- 评审范围：`git diff v0.12.2..HEAD`；本批 7 笔 = `fe5b646` `ea863d4` `3de17fc` `ac25134` `53f1bb7` `df71f6f` `b1daa29`
  （`fdd8a69` / `18d6903` 属 0.12.2 收口；`8ad82f7` / `f26217f` / `de6c0b7` 为版本号 + ADR-076 + Release Note + 发布门记录）
- 依据：三维度（安全 / 资源 / 架构偏离）+ 7 个必查点；只做只读轻量核验（`git show/diff/log`、`grep`、`sed`、`cat`、
  `bash scripts/classify-change.sh --self-test`）+ 两个 `/tmp` 一次性隔离实验（不改仓库、不跑 cargo / 门禁）

## 1. 结论

**需修改**（不阻塞；4 条 finding，其中 3 条 major 必须在打 tag 前处置）

本批实质质量高：两处环境变量形状校验的实现正确、边界清楚；判据面「单一真相源」的收口方向是对的且 fail-closed 成立；
`load-flake-repro.sh` 的无界空转修复（自终止循环 + `trap ... EXIT INT TERM`）是真正的缺陷修复；
R1 / R2 / R3 / 无明文 secret 四条硬约束均满足。

问题集中在**「声称与代码实况的落差」**与**缓存复用的一处真实判据失真**：

- **F-1（major）** `scripts/negative-tests.sh:190` 的缓存复用检出命令是 `git -C "$WT" checkout --detach --force HEAD`
  —— `HEAD` 在子 worktree 语境里解析到**子 worktree 自己的** detached HEAD，不是 `$ROOT_DIR` 的新 HEAD。
  隔离实验（`/tmp/ctest`）实测：root 已到 `c1→c2→c3`，子 worktree 停在 `c1`，跑该命令后子 worktree 仍在 `c1`
  且 `f` 仍是 `v1`。⇒ 缓存 worktree **不会**被推进到当前 `HEAD`，`negative-tests.sh` 在缓存开启时
  跑的是「首次建缓存那次」的源码树。这不是理论风险：本仓当前磁盘上的缓存 worktree 正是
  `target/neg-cache/wt` @ `b1daa29`（root @ `de6c0b7`，`git worktree list` 可见），
  且 `target/neg-cache/wt/Cargo.toml:17` 仍是 `version = "0.12.2"`（root 已 `0.12.3`）。
  与 release note 声称的「`git checkout --detach --force HEAD` 把它复位到新 HEAD」直接矛盾。
- **F-2（major）** `docs/tasks/release-0.12.3.md:130` 给出的排障手段 ``--print-pub-use-files`` 这个旗标**不存在**：
  `scripts/classify-change.sh` 的旗标是 `--pub-use-files`（见 `classify-change.sh:486`），
  全仓 `grep -rn "print-pub-use-files"` 只在该行命中。这正是项目自身 §7 checklist 明令的形态
  （「在文档里承诺某能力 ⇒ 先确认代码真能做到」），也是 AGENTS.md §7 记的 doc-flags 类缺陷。
- **F-3（major）** 文档数字与标识符有多处与代码实况不符（详见 findings 表）：
  - §1 写「范围统计 `git diff --stat v0.12.2..HEAD`：**15 文件 / +1595 −74**」，但该区间实测是
    **19 文件 / +1856 −81**；`15 文件 / +1595 −74` 恰好是 `v0.12.2..b1daa29`（到 commits 第 9 笔为止）的数字。
    同处又说「本批 = 第 3–9 笔（7 笔）」，而 7 笔的真实统计是 **15 文件 / +1558 −71**。两个数字都不是它声称的区间。
  - §1 的提交表只列 9 行并写「`git log --oneline v0.12.2..HEAD`」——该命令实测输出 **12 行**（含 `8ad82f7` `f26217f` `de6c0b7`）。
  - §2 的「防漂移证据」、§6 的「门禁：…」把 `standard` 门禁的处置描述为「手工 `cp` 对齐全局副本」——
    这条本身已如实登记，属诚实边界，不扣；但 ADR-076「验证」段的
    「新增测试 `s5_repo_env_shape_validation`（**12** 畸形）」与代码不符：该测试的 `bad` 数组实测 **11** 条
    （`crates/core/src/prompt/official.rs:457-469`）；`s5_ref_env_shape_validation` 实测 **8 合法 + 17 畸形**
    （与 ADR 所述一致，此项核对通过）。
- **F-4（minor）** `docs/tasks/release-0.12.3.md:118` 「§5 评分与评级 / §4 独立评审」各项留空——本轮由本报告填，属流程时序，不扣。

## 2. 评级与得分

- 评级：**B**
- 得分：**84 / 100**

扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-12-23 | 发布门 MANUAL | F-1 缓存 worktree 未推进到新 HEAD（`HEAD` 自解析），缓存开启时判据对象是旧源码树；与 release note 记载相反 | −9 | 独立评审 |
| 2026-12-23 | 发布门 MANUAL | F-2 文档承诺不存在的旗标 `--print-pub-use-files`（R3 形态：凭印象承诺） | −4 | 独立评审 |
| 2026-12-23 | 发布门 MANUAL | F-3 文档数字/标识符与代码与 git 实况不符（3 处） | −3 | 独立评审 |
| — | — | 加分项（不参与扣分账，仅备注）：`load-flake-repro.sh` 有界化、`derive_needs_note_list` fail-closed、判据单一真相源收口方向正确 | — | — |

## 3. findings

| id | 严重度 | 位置 文件:行 | 事实与证据 | 建议 |
| --- | --- | --- | --- | --- |
| F-1 | **major** | `scripts/negative-tests.sh:190` | 复用分支命令 `git -C "$WT" checkout --detach --force HEAD` 里的 `HEAD` 解析到 **WT 自身**的 detached HEAD（不是 `$ROOT_DIR` 的）。隔离实验（`/tmp/ctest`，git 2.54.0）：root `c1→c2→c3`、WT 停 `c1` 时跑该命令，WT HEAD 前后均为 `c1`、文件内容仍 `v1`。仓库实况同向：`git worktree list` 显示 WT @ `b1daa29`、root @ `de6c0b7`；`target/neg-cache/wt/Cargo.toml:17` = `0.12.2` 而 root = `0.12.3`。⇒ 缓存开启下 `NEGATIVE` 跑的是旧树，与文档「只 `checkout --detach --force HEAD` ⇒ 复位到新 HEAD」相反。另：缓存分支的 `cleanup()`（`:176-185`）不做 `worktree remove`，一旦 WT 损坏/路径变更，只能靠 `git worktree prune` 手工收尾。 | 改成显式基点 `git -C "$WT" checkout --detach --force "$(git -C "$ROOT_DIR" rev-parse HEAD)"`；或改成 `git -C "$WT" reset --hard "$(git -C "$ROOT_DIR" rev-parse HEAD)"`。补一条负例断言：「WT HEAD == root HEAD」在复用后必真（同 AGENTS.md「同一输入下两处答案必须相等」形态）。 |
| F-2 | **major** | `docs/tasks/release-0.12.3.md:130` | ``--print-pub-use-files`` 全仓只在此行出现；`classify-change.sh:486` 的真旗标是 `--pub-use-files`，且 `usage()`（`:141-143` 一带）也只登记了 `--pub-use-files`。⇒ 文档承诺了一个不存在的 CLI 旗标，属 R3（不凭印象承诺）与 AGENTS.md §7「在文档/界面文案里承诺某能力 ⇒ 先确认代码真能做到」。`scripts/check-doc-flags.sh` 只覆盖 `soxbot <flag>` 形态，抓不到本处。 | 把 `:130` 的旗标名改成 `--pub-use-files`（或若真要提供 `--print-pub-use-files`，在 classify 里加别名并在 usage 同步）。顺手 `grep` 全批文档确认无同类笔误。 |
| F-3 | **major** | `docs/tasks/release-0.12.3.md:34`（§1 范围统计）、`:28`（提交表引的命令）、`docs/design/decisions/adr-076-release-0.12.3-contract-compat.md:88`（验证段） | ① §1 写「范围统计（`git diff --stat v0.12.2..HEAD`）：**15 文件 / +1595 −74**」，实测该区间 = **19 文件 / +1856 −81**；`15 / +1595 −74` 是 `v0.12.2..b1daa29` 的数字；本批 7 笔（`fe5b646^..b1daa29`）实测 = **15 文件 / +1558 −71**。三个数字互不对应。② §1 声称表来自 `git log --oneline v0.12.2..HEAD` 并只列 9 行，实测该命令输出 **12 行**。③ ADR-076 §验证 写 `s5_repo_env_shape_validation`「12 畸形」，代码 `official.rs:457-469` 的 `bad` 数组实测 **11** 条。 | 数字用命令重算后逐处回写（或改成「以逐笔 `git show --stat` 为准」并把区间写准：本批 = 7 笔 / 15 文件 / +1558 −71）。⑨ 处数字建议在写 Note 时用脚本落盘，不手抄。 |
| F-4 | minor | `scripts/classify-change.sh:191`（判据） vs `crates/core/src/prompt/official.rs:457-469`（测试） | `line_has_top_pub_use` 只认段首**恰好** `pub use` 后紧跟空白；`pub  use x;`（两个空格）与 `pub\tuse x;`（制表符）实测 **MISS**（本地 `/tmp/lhpu.sh` 复现：`HIT pub use x;` / `MISS pub  use x;` / `MISS pub\tuse x;`）。方向是**漏判**（真实公开面增删可能不进契约面）。ADR-075 已登记若干多判边界，但这条漏判未登记。 | 判据改成正则（`^\s*pub\s+use\b`）或把 `case` 分支扩到 `pub[[:space:]]+use`；至少把该边界写进 ADR-075「已知边界」。 |
| F-5 | minor | `scripts/negative-tests.sh:215-216` | profraw 清理 `find "${NEG_TARGET}/llvm-cov-target" "${WT}/target/llvm-cov-target" -maxdepth 1 ...`：其中任一路径不存在时 `find` 返回 rc=1（实测），但整行以 `2>/dev/null \|\| true` 兜掉 ⇒ 首轮（两目录都不存在）静默不清理，与 `gate.sh:656` 的 **fail-closed**（`mkdir -p` 后清理、删不掉即 FAIL）不同口径。仓库实况：`target/neg-cache/target/llvm-cov-target` 下现存 **95 个 profraw**（22:32 生成，非本次评审产生），说明清理确实有漏。 | 对齐 `gate.sh`：先 `mkdir -p` 再 `find`，并把失败转成 FAIL（或至少 `\|\| printf 'WARN…' >&2` 留痕）。 |
| F-6 | nit | `scripts/load-flake-repro.sh:44` | `WALL_SECS=900` 定义后**从不被使用**（脚本自身无墙钟检查；脚本头 D3 说「整脚本再套一层 run-with-timeout.sh」），属死常量。trap 覆盖 EXIT/INT/TERM ✅；负载进程自终止（`end=$(( $(date +%s) + hog_secs ))` 循环）✅；但 `HOG_PIDS` 未 `trap` 里加 `wait`/`prune` 确认。 | 删除未用常量，或真接进去（如用 `run-with-timeout.sh` 调用）并在注释说明；可选：`cleanup` 末尾 `wait 2>/dev/null`。 |

以上行号请以 `git show` 为准（本报告写在 `de6c0b7` 之上）。

横向说明（未单列为 finding，但必须点出）：
- `is_repo_coord` / `is_git_ref`（`crates/core/src/prompt/official.rs:83-131`）行为核对通过：
  `release/0.12`、`refs/tags/v1`、`v0.12.2`、`dc1bb2d`、40 位 sha、`feat/tool-surface_defaults`、
  带 `_.-` 的 `a.b-c_d/e.f-g_h`、恰好 255 长度全部**被接受**（代码逻辑与 `s5_*` 测试一致性确认；
  255 边界在 `official.rs:535` 有断言）。两端都是 fail-safe 方向：不合形状 ⇒ 回落缺省（不拼进 URL），
  不存在「错拒 ⇒ 静默变空」的风险。
- 但 `is_repo_coord` 只判「恰两段」不判「非空段以外」，与 ADR-076 描述一致；合法值里有 `_` 是 GitHub 允许的，
  无误拒证据。
- `check-contract-compat.sh::derive_needs_note_list`（`:53-70`）fail-closed 核对通过：子脚本 rc≠0 或输出为空 ⇒
  `return 2` ⇒ 顶层 `exit 2`；三处调用点（git 推导入口 `:581`、`--files` 入口 `:544`、`--sensitive-stdin` 的
  `SENS_ANY` 算点 `:559`）都跟着 fail-closed。没有「静默当空清单」路径。
- `negative-tests.sh` 其它项：WT 与 NEG_TARGET 都固定到 `target/neg-cache/`（`:164-165`）✅、
  `reset_worktree` 开工复位（`:224`）✅、`target/neg-cache` 已被 `.gitignore` 的 `target/` 覆盖 ✅、
  `SOXBOT_NEG_NO_CACHE=1` 逃生 ✅；`TC-AC2-5` 相对路径 `../../../outside/ext` → 绝对 `${TMP_BASE}/outside/ext`
  的夹具耦合修（`:515-519`）✅ 且是必需的。

## 4. 硬约束

| 规则 | 结论 | 证据 |
| --- | --- | --- |
| R1 禁止任何 CI pipeline | **通过** | `.github/workflows/` 不存在（`ls` 报 No such file or directory）；`.github/` 下仅 `pull_request_template.md` 与 `ISSUE_TEMPLATE/*`；`git diff v0.12.2..HEAD --name-only` 无 `.github/` 条目。 |
| R2 禁止 Co-authored-by / 共同作者 | **通过** | `git log v0.12.2..HEAD --format='%H%n%an <%ae>%n%b' \| grep -i co-authored` 无输出；批次内提交作者均为 `liangbo-odn <liangbo@onedotnet.com>`。 |
| R3 未弱化 / 跳过 / 伪造门禁 | **基本通过（带一处扣分，见 F-2 / F-5）** | 本批 `gate.sh all` = `passed=11 failed=0 not_implemented=0`、`negative` 92/0 均为**未删用例**（`negative-tests.sh` 改动是「换在哪编译/在哪检出」，用例数 92 不变）；round 1 的 `unit` 偶发未据以放宽断言（release note 记为「非代码缺陷」并复跑）；`classify-change.sh --self-test` 本轮实跑 `passed=25 failed=0`。未发现 `\| true` 兜掉真失败（唯一可疑兜底是 F-5 的 profraw 清理）。扣分项 F-2 是「文档承诺超过代码实际」，属 R3 形态但非「弱化门禁」。 |
| 无明文 secret | **通过** | `git diff v0.12.2..HEAD \| grep -iE "ghp_\|sk-[A-Za-z0-9]{16}\|BEGIN (RSA\|OPENSSH\|PRIVATE)\|password *= *\|api[_-]?key *= *"` 无输出；新增 docs/脚本仅含环境变量名（`SOXBOT_SKILLS_REPO` / `SOXBOT_SKILLS_REF`），不含值；无凭据字面量写入源码或夹具。 |

## 5. 未决 finding 数

**5 条未决**（1 条 major 主线 F-1、2 条 major 文档类 F-2 / F-3、2 条 minor F-4 / F-5，另 1 条 nit F-6 —— 合计 6 条，
其中扣分台账涉及 3 条 major）。

> 按「必须先修才能打 tag」口径：**F-1 / F-2 / F-3 三条属 must-fix**；F-4 / F-5 / F-6 可随下一批或升为 ID 记录。

## 6. 未能验证的部分

1. **未跑任何 cargo / gate / negative / release-gate**（按评审纪律：只读轻量 + 时间预算 15 分钟）。因此
   「`gate.sh all` passed=11 / 区域覆盖 94.04% / 新增生产代码 100% / 92-0」这些数字**采信了已核实材料**，
   本轮未独立复算。
2. **`f26217f` / `de6c0b7` 记载的 round 1 / round 2 发布门原始输出**无法核对（本机无落盘日志；
   `docs/tasks/release-0.12.3.md` §3 也自陈「`unit` 的失败细节未落盘」）。「非代码缺陷」的定性属实现者判断，
   本轮无法证伪。
3. **F-1 的端到端影响**（缓存开启时 `NEGATIVE` 究竟跑的是 `b1daa29` 还是 `de6c0b7`）由 `target/neg-cache/wt`
   的磁盘实况 + `/tmp` 隔离实验推出；未在本仓实跑 `negative-tests.sh` 观测（会超预算）。
4. **Rosetta / 无容器**：与 v0.12.x 同口径，跨目标构建未验（ADR 已登记为诚实边界）。
5. **`docs/agents/` 与全局副本的手工对齐**（§6/§2 所述 `standard` 门禁 FAIL 的处置）无法验证：该目录已在开源化
   提交被移出 Git 跟踪，本轮 `ls` 不可见的「全局副本」无从 cmp。
6. **i18n 0 行**、**契约 compat L4 conformance** 未复跑（采信材料）。

---

未决 finding：6 条
