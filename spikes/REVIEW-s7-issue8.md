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

---

# 复核（第二轮）· B1/M1/M2 闭环验证 —— 基线 `1dbe04f`

- 复核人：pr-reviewer（同上；沙箱 clone + 临时 `PI_AGENT_DIR`，全程未触碰真实 `~/.pi/agent`，未 push）
- 复核对象：`4a23ca8`（S7 findings 处置）+ `a3a5bd4`（`$var` 全角括号 bug）+ `1dbe04f`（自述清单）；真实全局侧已被主 Agent 重新同步（`repo_head=4a23ca8`，漂移 8/8 OK）
- **结论：可合并（0 blocker / 0 major / 2 minor 未决均降级自上轮，3 nit）**

## 0. 命令原始输出（本机独立复跑）

```text
git rev-parse HEAD → 1dbe04fbcb0128ba73af3088f1c69803f3a00d39（chore/8-standard-sync，工作区洁净）
scripts/check-standard-drift.sh → OK（8 个文件与真源一致）          exit=0
scripts/gate.sh standard          → [PASS] standard                 exit=0
scripts/gate.sh all               → GATE SUMMARY passed=4 failed=0 not_implemented=4  exit=1（设计内）
scripts/negative-tests.sh         → NEGATIVE TESTS SUMMARY passed=43 failed=0        exit=0
                                  （跑毕 git status 为空 ✓ —— m3 的 worktree 化改造生效）
cargo：workspace 全绿（经 gate unit/coverage）；spikes top1=18 / top2=23 全绿
R1：7 类 CI 路径全不存在 ✓；R2：三新提交均 liangbo-odn <liangbo@onedotnet.com>、无 co-author ✓
bash -n：四脚本 bash5 + /bin/bash 3.2 全过 ✓；可执行位完好 ✓
```

## 1. B1 闭环验证（独立反例矩阵，全部沙箱实测）

| 反例 | 结果 |
| ---- | ---- |
| `dst=../ESCAPE.txt`（原始 B1） | ❌ 拒绝：`映射 dst 不得含 ".." 分量` exit=1，目录外零文件 |
| `dst=../../DEEP.txt` / `foo/../../../bar` | ❌ 拒绝（同上） |
| **`dst=./../x`** | ❌ 拒绝（`*/../*` 命中） |
| **`dst=a/./../../x`** | ❌ 拒绝 |
| **`src=docs/agents/../agents/roles.md`** | ❌ 拒绝（src 同校验） |
| `dst=..` / `a/..` / `foo/../bar` / `~/../x` | ❌ 全部拒绝 |
| `src=/etc/hosts`（绝对路径） | ❌ 拒绝：`映射 src 不得为绝对路径` |
| 第三列 TAB 吸收（`x.md\t../../esc`） | ❌ 拒绝（`..` 规则先行命中；纯第三列 `x.md\textra` 由 TAB 规则拦，负测 TC-8-13 覆盖） |
| **Windows 反斜杠 `dst=..\..\win.txt`** | ✅ 放行但**不越界**：POSIX 下反斜杠是文件名字面量，落点 `$AGENT_DIR/..\..\win.txt`（实测界内）；drift 侧无 `/../` 不可能拼出界外路径 |
| **`dst=~/.ssh/authorized_keys`** | ✅ 放行但**不越界**：`D="$AGENT_DIR/$dst"` 是字符串拼接、无波浪号展开，实测落在 `$AGENT_DIR/~/.ssh/` 字面量目录内 |
| **值前后含空格**（`dst=" docs/…"` / `"docs/… "`） | 放行、落点界内（前导空格目录/尾随空格文件名）；src 前导空格 → `真源缺失` fail-closed |
| drift 侧越界读（`dst=../outside/secret`） | ❌ 拒绝：check_rel 同口径 ERROR exit=1，`diff -u` 不再被喂到界外路径 |

**结论：写穿越与越界读原语已消除**——`dst` 无法再使 `$AGENT_DIR/$dst` 解析到界外（无绝对路径、无 `..` 分量、无 TAB 吸收；drift 同）。未拦截项（反斜杠、`~`、空格）在 POSIX 语义下均**界内字面量**，不构成逃逸；drift 侧即使 `dst` 含反斜杠/`~` 也只在 `$AGENT_DIR` 内寻址。

## 2. M1 闭环验证

| 验证 | 结果 |
| ---- | ---- |
| 上轮原始 PoC（两行映射、末行无 `\n`、篡改 `roles.md`） | ✅ 修复：drift 报 `DRIFT: docs/agents/roles.md ≠ …` 非零；gate `[FAIL]` |
| gate 覆盖数交叉断言（probe 计数 vs drift 实查数） | ✅ 报假数的驯化桩（打印 `OK（7 个文件）`、映射 1 条）→ `[FAIL] 覆盖数不一致：映射条目 1，实际检查 7` |
| **抗驯化增强（上轮 6b 复测）**：drift 换 `exit 0` 桩 + 篡改副本 | ✅ 由上轮的 `[PASS]` 变为 `[FAIL] 覆盖数不一致：映射条目 8，实际检查 ?`——纯 `exit 0` 驯化已被计数断言拆穿（打印正确计数的桩仍可骗过，属 §5.1 已声明的信任边界） |
| 跳行类映射（`\tfoo` 前导 TAB 行） | ✅ read 的 IFS 剥离使 dst 为空 → check_rel `ERROR: 映射 dst 为空` fail-closed（比静默跳更好） |
| TC-8-15/15b（自动化） | ✅ 43/0 中实跑通过 |

## 3. M2 闭环验证（原子性）

| 验证 | 结果 |
| ---- | ---- |
| 上轮原始 PoC（agent 预置 5 字节旧 workflow.md + roles.md 脏） | ✅ 修复：`ERROR: 真源有未提交改动` exit=1，agent 目录**零改动**（旧文件原样、无清单、无备份目录） |
| 非法条目在**前**、合法在后（顺序变体） | ✅ 同样零写盘（两遍式先全量校验，与顺序无关） |
| TC-8-16（合法在前、非法在后） | ✅ 实跑通过（workflow.md 保持 ORIGINAL） |
| 结构核验 | ✅ 第一遍只写临时 `$TODO`；备份/拷贝/清单全部位于第二遍校验之后；`trap EXIT` 清理临时文件 |

## 4. m/n 项落实核验

| 项 | 结果 |
| - | ---- |
| m1 备份唯一 + 清单备份 | ✅ 假时钟同秒双同步 → **两个**独立备份目录（同秒不同 PID：`…-000000-19276` / `…-000000-19389`）；第二个**含 `.standard-version` 备份**；最早版本（V1-MANUAL）在备份#1 中可恢复 |
| m2 symlink 拒绝 | ✅ 沙箱提交 symlink 真源 → `ERROR: 真源是符号链接 …` exit=1、零写盘；TC-8-17 实跑通过 |
| m3 TC-8-7 worktree 化 | ✅ 负测跑毕主仓库 `git status` 为空（上轮隐患消除） |
| n1 文档 | ✅ §5 补 `repo_head` 滞后语义 + 路径校验说明；任务文档 7→8。**残留**：§5:59 备份路径仍写 `.standard-backup-<ts>/`，实际已是 `<ts>-<PID>`，且未提清单备份（→ 新 n4） |
| n2 信任边界 | ✅ §5.1「门禁可信度 = 仓库脚本可信度，靠流程兜住」如实声明 |
| n3 mktemp 守卫 | ✅ `sync-standard.sh` 两处 `mktemp \|\| { ERROR; exit 1 }`。**残留**：`negative-tests.sh:397/442`仍裸用（编排者已知悉、主动申报）；`check-deps.sh`/`check-coverage-ignore.sh` 为 Issue #4/#6 遗留、非本 PR 范围（→ 新 n5，含编排者询问的回答：建议一并加守卫，工作量 2 行） |
| `a3a5bd4` `$var` 修复完整性 | ✅ 四脚本 perl 扫描 `$var` 紧邻非 ASCII 字符 = 0 处残留；该 bug 的主动申报（"写了但没跑"）如实、处理得当 |

## 5. 回归与新引入问题排查

- 三态语义无回归：新机器（无全局目录）→ `[FAIL]`；全局目录 chmod 000 → `[FAIL]`；drift 不可执行 → `NOT IMPLEMENTED`；空映射 → `NOT IMPLEMENTED`（负测 TC-8-9 实跑）。
- `--allow-dirty` 无回归：清单 `allow_dirty=1` + `working_tree_dirty=1` + stderr 告警；脏内容如实拷贝。
- 溯源无回归：干净树同步后清单 8/8 sha == `git show HEAD:<src>` 提交对象哈希。
- 幂等/`--dry-run` 无回归（TC-8-5/6 实跑）。
- `gate.sh all` 仍 4/0/4（门禁脚本自身改动未破坏既有门禁）。
- 文档-事实一致性：`standard-sync.md` §4 三态、§5 溯源与滞后语义与实测行为一致；仅 §5:59 备份路径格式落后于实现（n4）。
- 本会话副作用：仅 `/tmp/s7b`（已删）；真实 `~/.pi/agent` 未触碰（最新备份/清单 mtime 均为本会话之前的 23:49）。

## 6. 复核 Findings（新增）

| # | 严重级别 | 文件:行 | 问题 | 证据 | 影响 | 建议 |
| - | -------- | ------- | ---- | ---- | ---- | ---- |
| n4 | nit | `docs/agents/standard-sync.md:59` | 备份路径文档写 `.standard-backup-<ts>/`，实际实现为 `<ts>-<PID>`（m1 修复后未同步文档），且未说明 `.standard-version` 亦入备份 | `grep standard-backup` 文档 vs `ls -d ~/.pi/agent/.standard-backup-*`（`…-234933-2482`） | 读者按文档找不到备份目录名模式；轻微文档-事实漂移（本 Issue 主防类型） | 文档改为 `<ts>-<pid>/` 并补一句"清单一并备份" |
| n5 | nit | `scripts/negative-tests.sh:397,442` | `mktemp -d` 裸用（n3 只修了 sync-standard.sh；编排者已知悉并征询） | 代码无 `\|\|` 守卫；脚本 `set -u -o pipefail` 无 `-e`，失败会以空变量继续 | 极低概率磁盘/句柄耗尽时负测输出混乱（仍非误绿） | 两处加 `\|\| { printf 'ERROR: mktemp 失败\n' >&2; exit 1; }` |
| n6 | nit（备忘） | `sync-standard.sh` check_rel | 未拦截 POSIX 界内但易误导的映射值：反斜杠、前导 `~`、前后空格（实测均落 `$AGENT_DIR` 内，**无安全影响**；Windows/Git-Bash 下反斜杠可能被当分隔符——本项目目标平台 macOS，非缺陷） | §1 反例矩阵 3/4 项 | 可读性/跨平台健壮性 | 可选：check_rel 追加拒绝前导 `~` 与含反斜杠/首尾空格的值；不作为合并条件 |

未决（均非本 PR 引入、不阻塞）：F2（全局标准含业主真实身份字面量）已上报业主裁定；PA-3 由业主记分。

## 7. 复核总评

**可合并。** B1（写穿越 + 越界读原语消除，16 组反例 + drift 侧交叉验证）、M1（末行无换行兜底 + gate 覆盖数交叉断言，且附带拆穿纯 `exit 0` 驯化桩）、M2（两遍式原子性，原始 PoC 与顺序变体均零写盘）**全部独立实测闭环**；m1/m2/m3/n1/n2/n3 落实（n1/n3 各留一条 nit 尾巴，n4~n6 新增 nit 均不阻塞）；无新引入的 blocker/major；回归全绿（43 项负测、4/0/4 门禁、cargo 全绿、R1/R2 合规）。上轮三条根因（输入零校验、`read` EOF 语义、边校验边写）均已被机制性修复并有负向用例钉住。F2/PA-3 维持移交业主。S8 门禁条件满足。

### 已核对（复核轮）

- [x] B1/M1/M2 独立实测闭环（16+ 反例矩阵，含编排者指定的 6 组）
- [x] m1/m2/m3/n1/n2/n3 逐项核验（n1/n3 残留降级为 nit）
- [x] 无新回归（三态/溯源/幂等/dry-run/allow-dirty/新机器/驯化抗性）
- [x] 测试真实性（43/43 独立复跑；`$var` 主动申报核实为真、无残留）
- [x] 红线合规（R1/R2；本会话未 push、未改被评审文件、未触碰真实全局侧）
