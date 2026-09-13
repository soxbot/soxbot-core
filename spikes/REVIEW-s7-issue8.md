# S7 评审报告 · Issue #8 / PR #11（标准工作流同步与漂移检测机制）

- 评审人：pr-reviewer（只读评审 + 隔离沙箱证伪；未修改任何被评审文件）
- 评审对象：PR #11（`chore/8-standard-sync`，6 提交，`7f92daf..17cfcdb`）+ 实现提交 `45df737`（main 直推，PA-3 已知，本报告只评估风险不重复立项）
- 基线：`17cfcdbf09ef171d1d395deaea58096c7ab6337f`（= `origin/chore/8-standard-sync`）
- 版本：`0.1.0-dev-17cfcdb`
- 证伪环境：本地 clone `/tmp/s7-issue8/repo`（同一提交）+ 临时 `PI_AGENT_DIR`；**未触碰真实 `~/.pi/agent` 与主工作区任何被评审文件**
- **结论：需修改（1 blocker / 2 major / 3 minor / 3 nit）—— 不得合并（S8 门禁：blocker/major 未清零）**

## 0. 洁净基线与必做命令原始输出

```text
$ git rev-parse HEAD
17cfcdbf09ef171d1d395deaea58096c7ab6337f
$ git status --short
（空——洁净；本次评审全程工作区保持洁净，无回合外格式化残留入库）

$ scripts/check-standard-drift.sh
标准漂移检查: OK（8 个文件与真源一致）        exit=0
（任务预期 7：F1 修复把 standard-sync.md 加入映射 → 8 为预期演进，非偏差）

$ scripts/gate.sh all | tail -1
GATE SUMMARY  passed=4 failed=0 not_implemented=4   exit=1
（conformance/smoke/perf/e2e 为 T1/T11/T13 起的前置门禁，未实现非零退出=设计内 fail-closed）

$ scripts/negative-tests.sh
NEGATIVE TESTS SUMMARY  passed=32 failed=0         exit=0
（TC-8-1~10 全过：正向防哑巴/篡改指名/缺真源/空映射/dry-run/幂等/未跟踪拒绝/全局目录缺失/gate 口径/备份非空）

$ cargo test --workspace      → 全绿（cli 4+2 / core 8 / host 2 / protocol 2 / runtime 2 / shell-tui 2）
$ cargo test（spikes top1）   → 10+3+2+2+1 = 18 passed
$ cargo test（spikes top2）   → 15+3+2+2+1 = 23 passed
```

红线：R1 无 CI 配置 ✅（7 类路径 + 全仓 yaml 扫描，仅 `.github/ISSUE_TEMPLATE/config.yml` 属 Issue 模板）；R2 身份 ✅（`45df737` 与 PR 六提交均 `liangbo-odn <liangbo@onedotnet.com>`，全文无 Co-authored-by/Signed-off-by）。

S6 findings 闭环独立复核：F1（standard-sync.md 入库且入映射）✅；F3（提交对象哈希 + 默认拒绝脏源，见证伪 1/2/3）✅；F4（probe 认 `STANDARD_MAP`，三处同口径）✅；F5（TC-8-1~10 入库且 32/32 过）✅；F6（`printf %q` 可见化，实测空白行报错输出 `\ \ \`）✅；F7（措辞与 §5.1 偏离记录在）✅。

## 1. 证伪 1~7 结论与证据（全部独立实测）

| # | 证伪项 | 结论 | 关键证据 |
| - | ------ | ---- | -------- |
| 1 | 溯源真实性 | ✅ 通过 | 清单 8 个文件 sha256 逐个 == `git show HEAD:<src> \| shasum -a 256`（8/8 MATCH）；工作区文件 == HEAD。附注：`repo_head=57a3e67` 滞后于 HEAD `17cfcdb`——`changed=0` 时清单不刷新，属内容等价的设计内行为，但文档未说明（并入 n1） |
| 2 | `--allow-dirty` 静默削弱 | ✅ 不静默 | 脏源 + `--allow-dirty`：清单 `allow_dirty=1` + stderr `警告: 真源含未提交改动…溯源可能不准确`。但两点注意：① 不带该参数被拒时**已写盘部分文件**（→ M2）；② 带该参数时清单记 HEAD sha（f93c10…）而实际拷贝为脏工作区内容（cb9ba9…）——文档已声明此妥协，可接受 |
| 3 | 绕过脏源检查 | ✅ 不可绕（1 个残留） | staged（`git add` 未 commit）→ `git diff --quiet HEAD` 检出、拒绝 ✅（注：初测误报为绕过，系我的两个测试块并发共享 git index 所致，串行复测确认被拒）；index 脏但 worktree==HEAD → 放行，但拷贝==HEAD、清单 sha==副本 sha，无失真 ✅；未提交 symlink → typechange 被拒 ✅；**已提交 symlink → 放行且清单失真**（→ m2）；src 含 `../../../etc/hosts` → `cat-file -e HEAD:` 拒绝 ✅ |
| 4 | dst 路径穿越 | ❌ **实锤（B1）** | `dst=../ESCAPED-MARKER.txt` → 文件写到 `$AGENT_DIR` **之外**（`/tmp/s7-issue8/ESCAPED-MARKER.txt`），exit=0 无告警；`dst=../../…` 任意深度同；第三列含 TAB+`../` → `read` 把余下全部并入 dst，产生怪异目录与逃逸路径；drift 侧：dst 指向目录外文件 → `diff -u` **打印该文件内容**（12 行，伪造 secret 被完整打印）。绝对路径 dst 不逃逸（字符串拼接） |
| 5 | 备份完整性 | ⚠️ 部分缺陷 | 多文件覆盖：3/3 手工版逐字节完整保留 ✅；**同秒两次覆盖性同步共用同一备份目录，早先版本被覆盖丢失**（假时钟固定秒实测：V1-MANUAL 计数归零，仅剩 V2）→ m1；`.standard-version` 从不入备份（文档 §5「将被覆盖的全局文件备份」不含它） |
| 6 | gate 恒真 | ✅ 不恒真（固有边界如实记录） | 全局目录 chmod 000 → `[FAIL] standard` ✅；完整脚本 + 篡改副本 → `[FAIL]` ✅（独立复跑）；drift 脚本不可执行 → `NOT IMPLEMENTED` ✅；**副本仓库中把 drift 脚本换成 `exit 0` + 篡改副本 → `[PASS]`**——门禁无法防自身脚本被驯化，属一切本地门禁的固有信任边界，依赖 R3/R4 流程防线（n2 记录，不作为 finding） |
| 7 | shell 健壮性 | ⚠️ 1 个 fail-open | `bash -n`（含 `/bin/bash` 3.2）四脚本全过 ✅；`set -u` 无未定义变量路径 ✅；含空格 src/dst 正常 ✅；纯空白行 → `ERROR` 非零（printf %q 可见化）✅；**映射表末行无换行符 → 条目被 sync/drift 双双静默跳过**（→ M1）；`mktemp -d` 失败路径无法无 root 模拟，未实测（n3 如实说明） |

新机器行为（可维护性）：无全局目录 → drift `DRIFT: 全局目录不存在` exit=1、gate `[FAIL]`、sync `ERROR` exit=1——**正确失败而非静默通过** ✅。

## 2. Findings

| # | 严重级别 | 文件:行 | 问题 | 证据 | 影响 | 建议 |
| - | -------- | ------- | ---- | ---- | ---- | ---- |
| B1 | **blocker**（安全） | `scripts/sync-standard.sh:67,90-95`；`scripts/check-standard-drift.sh:39,52` | 映射表 `dst` 字段零校验 → 路径穿越**写**（sync）与任意文件**读+泄露**（drift） | 实测：`PI_AGENT_DIR=/tmp/s7-issue8/agent` + `dst=../ESCAPED-MARKER.txt` → 写到 agent 目录外（`/tmp/s7-issue8/ESCAPED-MARKER.txt`，5491B，exit=0）；`dst=../../…` 任意深度；第三列 TAB 逃逸同；drift：`dst=../outside/secret.txt` → `diff -u` 打印目录外文件内容 | 持有 `STANDARD_MAP` 控制权（env）或仓库映射文件写权限者，可把仓库内任意已提交内容**写到 `$AGENT_DIR` 之外任意路径**（`mkdir -p` 连目录都可建），或借 drift 输出**读取并泄露任意可读文件**（12 行）。本项目威胁模型（子 Agent 可写仓库、门禁被设计为可安全反复执行）下构成真实攻击链：注入 → 改映射 → sync/gate | 逐条校验 dst：拒绝绝对路径与任何 `..` 路径分量（含 TAB 吸收的第三列——解析后整体校验）；拼接后做规范化前缀校验（`cd & pwd` 或逐段比对）确保仍在 `$AGENT_DIR/` 内；src 同样校验（现仅靠 `cat-file -e HEAD:` 间接约束）。修复后补负向用例（恶意 dst 必须非零拒绝）进 `negative-tests.sh` |
| M1 | **major** | `scripts/sync-standard.sh:55,119`；`scripts/check-standard-drift.sh:27` | 映射表**末行无换行符** → 该条目被 `while IFS=$'\t' read` 的 EOF 语义**静默跳过**（sync 与 drift 一致跳过），fail-open | 实测：映射两行、末行无 `\n`，篡改 `roles.md` 后 `check-standard-drift.sh` → `OK（1 个文件与真源一致）` exit=0；`gate.sh standard` → probe 报「映射条目 2 条」却只查 1 个文件 → `[PASS]` | 映射最后一个文件**永久逃出漂移检测**且无任何告警；probe 计数与实际 checked 数不一致无人交叉校验。直接证伪 S6 报告「解析健壮性 6 类反例无一静默绕过」——该验证未含此第 7 类反例。这是本 Issue 要防的「文档与事实不一致」在守卫机制自身的复现 | `while IFS=$'\t' read -r src dst \|\| [ -n "${src:-}" ]; do`（处理无换行末行）；或读入数组/`grep` 预处理；gate 增 probe 条目数 vs 实际 checked 数的一致性断言。补负向用例（末行无换行 + 篡改末条目 → 必须非零） |
| M2 | **major** | `scripts/sync-standard.sh:55-95`（逐文件边校验边拷贝） | 「拒绝同步」**非原子**：脏源/缺真源检查在循环内逐文件进行，**检查到问题前已写盘的文件不回滚**，且清单未写 | 实测：agent 预置 5 字节 `workflow.md`，真源 `roles.md` 有未提交改动 → 输出 `~ docs/agents/workflow.md` 后 `ERROR: 真源有未提交改动… roles.md` exit=1；agent 中 workflow.md 已被覆盖为 12354B（=真源），`.standard-version` 未生成 | 被「拒绝」的同步留下混合中间态：部分文件已更新 + 清单缺失/陈旧。与脚本头注释及文档「默认拒绝…→ 非零退出」的 fail-closed 承诺不符；自动化调用方若只看退出码会误以为无副作用 | 改两遍式：第一遍全量校验（存在性/HEAD/脏检查），全部通过后第二遍才拷贝+备份+写清单；或失败时从本次备份回滚已写文件 |
| m1 | minor | `scripts/sync-standard.sh:40-41,92-94` | 备份目录名秒级时间戳：同秒两次覆盖性同步共用同一目录，**早先备份被覆盖丢失**；`.standard-version` 永不入备份 | 假时钟固定 `date +%Y%m%d-%H%M%S`：sync#1 备份 V1-MANUAL，sync#2 同「秒」→ 同目录，`V1-MANUAL` 计数=0（被 V2 覆盖）；`find .standard-backup-* -name .standard-version` 无输出 | 回滚只能到最近一步，更早状态不可恢复；清单被覆盖后无历史。手动使用难触发（需同秒两次覆盖），脚本/Agent 连续调用可触发 | 时间戳加 `$$` 或 `date +%s%N`/`gdate` 纳秒；备份目录已存在时换新名或拒绝；把 `.standard-version` 一并备份 |
| m2 | minor | `scripts/sync-standard.sh:74-79,127` | 已提交的 **symlink 真源** → 清单哈希失真（F3 同类残留） | 实测：把 `docs/agents/roles.md` 提交为 `-> workflow.md` 的 symlink 后 sync：清单记 symlink blob sha `c9c1a0c0…`，实际拷贝为**目标文件内容**（regular file，sha `6c397529…`） | 清单声称的来源与实际内容不符（正是 F3 要消除的失真类别）；且全局副本形态（regular file）≠ 真源形态（symlink）。前置条件是 symlink 入库——会过 PR 评审，风险低但机制不自洽 | `git ls-files -s "$src"` 检查 mode `120000` → 拒绝同步或按解析后目标内容取哈希并注明 |
| m3 | minor | `scripts/negative-tests.sh:463-473` | TC-8-7 在**真实仓库工作区**创建未跟踪文件 `docs/agents/.tmp-untracked-negtest.md`；且「工作区清洁」断言（L384 起）在该用例**之前**执行，捕获不到它的残留 | 代码：`printf 'x\n' >"$ROOT_DIR/$UNTRACKED"` … `rm -f "$ROOT_DIR/$UNTRACKED"`——若中途中断（Ctrl-C/崩溃）文件残留，无任何断言发现 | 测试自身污染被测仓库；残留文件可能被后续显式路径提交误收 | 该用例迁入临时 worktree（同文件 TC-AC3 系列已有此模式）；或在 TC-8 块后追加一次工作区清洁断言 |
| n1 | nit | `docs/tasks/issue-8.md:15,37`；`docs/agents/standard-sync.md` §5 | 任务文档仍写「7/7 一致」「7 个文件」（F1 后实际 8）；「changed=0 不刷清单 → repo_head 滞后」的语义未文档化 | `grep` 实测：文档 7 vs `check-standard-drift.sh` 输出 8；线上清单 `repo_head=57a3e67` ≠ HEAD `17cfcdb` | 文档数字与事实轻微不一致（本 Issue 主防的问题类型）；溯源读者可能误解 repo_head 语义 | 更新任务文档数字；standard-sync.md §5 补一句「无变更同步不刷新清单，repo_head 表示最近一次**有变更**同步的基线」 |
| n2 | nit | `scripts/gate.sh:296-335` | 信任边界如实记录：`STANDARD_MAP`/`PI_AGENT_DIR` 环境变量可收窄门禁检查范围；drift 脚本被替换为 `exit 0` 后 gate 恒真 | 副本仓库实测：`printf '#!/bin/sh\nexit 0'` 覆盖 drift 脚本 + 篡改全局副本 → `gate.sh standard` `[PASS]` exit=0 | 固有边界（任何本地门禁无法防自身被驯化），防线是 R3/R4 流程 + PR 评审；不是缺陷，但应在 standard-sync.md 写明「门禁结果的可信度 = 仓库脚本的可信度」 | 文档补一句信任边界说明即可 |
| n3 | nit | `scripts/negative-tests.sh:421`（`mktemp -d`） | `mktemp -d` 失败路径未实测（无 root 无法确定性模拟磁盘/句柄耗尽）；且脚本 `set -u -o pipefail` 无 `-e`，mktemp 失败会以空 `STD_TMP` 继续跑出混乱结果而非干净中止 | 如实声明：本次未验证 | 极低概率；后果是测试输出混乱而非误绿（各用例仍会 ko） | `STD_TMP=$(mktemp -d) \|\| { echo 'mktemp 失败'; exit 1; }` |

未决事项（非新 finding，沿用 S6 登记）：**F2** 全局 `git-conventions.md:8-9` 仍含真实业主身份（「本机默认 `liangbo-odn` / `liangbo@onedotnet.com`」），读法 A/B 仍待业主裁定；**PA-3** 见 §3。

## 3. PA-3（实现提交 `45df737` 直推 main）风险评估

1. **终态质量有双评审背书**：S6 与本次 S7 均按「`45df737` + 分支」合并终态评审，PR #11 合并后 main 即为已评审状态；`45df737` diffstat 核对（3 脚本 + 映射 + gate 接入 + 6 份文档去项目化 + 2 个 spike 的 `TODO(remove-allow)` 标记 + issue-6 任务文档补记）与 Issue #8 范围一致，无越权改动；连带修复（ci-check 被掩盖失败）在 PR 描述如实登记。
2. **残余风险（低）**：main 历史中存在 F3 修复前的 sync 语义（工作区哈希溯源）；checkout 该历史提交者会得到旧语义脚本。考古风险，不影响 HEAD。
3. **残余风险（中，流程）**：PA-1 模式第 2 次重演且「可核验执行点」（§2）未拦住——说明该规则目前只是纸面承诺。若不处置，S7 环节将持续沦为「对既成事实的补审」，PR 评审对实现提交的约束力被架空。
4. **建议**：不必 revert 重走（成本高，终态已双评审）；由业主按评分机制记分；并把「建分支」变成 S4 出口/合并前的**机械判据**（如 `docs/tasks` 模板必填分支字段 + 主 Agent 合并前校验「实现提交 ⊆ PR」），否则第三次重演概率高。

## 4. 总评

**需修改 —— 不得合并。** 机制主体（映射、单向生成、逐字节比对、三态门禁、dry-run、幂等、备份、fail-closed 主路径、32 项负向用例、S6 F1~F7 闭环）经独立证伪大体成立、实现与文档基本一致、R1/R2 合规、回归全绿；但 B1（dst 路径穿越写 + 任意读）属安全红线，M1（末行无换行静默 fail-open）直接击穿本 Issue 的存在目的，M2（拒绝非原子）违背 fail-closed 承诺——三者修复量都很小（dst 校验 ~10 行、read 末行兜底 1 行、两遍式重排 ~20 行 + 3 个负向用例），修复后**重新评审**（重点复测 B1/M1 的负向用例）。修复由主 Agent 执行；同一 finding 若复评再现将记录根因。

### 已核对

- [x] 设计一致性（M1/M2/m2/n1 列入 findings）
- [x] 安全（B1：dst 路径穿越写 + drift 任意读泄露；已实测）
- [x] 资源与稳定性（M2 非原子、m1 备份冲突）
- [x] 性能（7~8 个小文件 cmp/cp，无问题）
- [x] 可观测性（printf %q 生效；清单字段齐备；probe 计数与 checked 交叉校验缺失 → M1 建议）
- [x] 配置与回滚（env 覆盖三处同口径 ✅；回滚在同秒冲突下丢版本 → m1）
- [x] 测试真实性（negative-tests 32/32 独立复跑；TC↔AC 映射完整；无跳测/注释断言/伪造；S6 自报偏差为高估非投机，维持不触发 −30 条款）
- [x] 红线合规（R1 无 CI ✅；R2 身份/无 co-author ✅；本评审未 push/未改被评审文件）
