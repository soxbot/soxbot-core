# 门禁判定提取面审计表（Issue #69 / TG-1b1）

> **归属**：Issue #69「门禁判定器精度审计」→ 任务 **TG-1b1**（TG-1 的文档半边；TG-1a 已交付判据脚本 `scripts/gate-judgment-audit.sh`）。
> **判据载体**：`scripts/gate-judgment-audit.sh`（**唯一真源**）；本文件是它的**审计表与口径说明**，不复制判据实现。
> **口径**：本表所有数字均为**在该脚本所在提交上现测**（命令见 §2），**不以历史记录为准**。

## 1. 目的：什么是「判定提取面」

门禁脚本（`scripts/*.sh`）的价值在于它对**事实**做**判定**并据此放行/阻断。若某类判定形态**未被纳入盘查面**，那么当判定器被改坏（漏判、拿不到事实仍放行、阈值口径漂移）时，**没有任何门禁会报警**——这是 Issue #69 要关的核心风险（§9 失效点 #1）。

因此定义**判定提取面**＝ `scripts/*.sh` 中**表达判定的行**的集合，由九个族 F1–F9 以正则提取、并集去重。提取面是**审计的盘查对象**，其自身正确性由四项证据（§3）自证。

### 关键约定

| 项 | 取值/说明 |
| --- | --- |
| 盘查面 | `git ls-files 'scripts/*.sh'` **全量**，**含本审计脚本自身，不豁免任何文件**（自指陷阱：豁免自己即给判据留下后门） |
| 去重 | 按 `file:lineno:content` **整行**去重（`sort -u`）⇒ 一行命中多族只计 1 |
| 退出码 | `0` = 全部断言通过；`1` = 断言失败（超集被破坏／金丝雀缺族／面外入面） |
| 现测规模 | **文件 32 个**｜族计数合计 **1586**｜**并集 N = 1532**（重叠 54 行） |

> **N 漂移史（按 §8 纪律回写；每次均在提交内同步）**：
> `1066`（18 文件，§5.20–§5.25 期）→ **`1177`**（合并 `main`：+`classify-change.sh` / `check-contract-compat.sh` / `release-gate.sh` ⇒ 21 文件；
> 且 `negative-tests.sh` 因 #65/#71 增行）→ **`1201`**（TG-2 新增 `TC-G-2` 块）→ **`1210`**（挂入 A/B 形态规则 `FR_*`）
> → **`1251`**（TG-7 新增 5 个 AC 断言块 `TC-G-1/3/8/9/11`）。
> → **`1272`**（S6 验收缺陷 A/B 修复：`--classify` 判定序与 K6 登记扩展、派生布尔/位置参数、`--forms-loose`；
> 并回写 §3 逐族列；把 `--classify` 接入 `TC-G-1` 机器守卫）→ **`1271`**（S7 评审 Finding #1 加固：
> `--classify-override` 模式 + §4.1 覆盖项登记表 + `TC-G-1` 集合相等断言；Finding #2/#3 与 nit 微修）。
> → **`1329`**（#87 TW-1：族(a) 12 条夹具改 standard-map 机械派生（map 解析函数 + 启动自证 + 埋障随 map）与族(b) TC-G-9 锚 9→10 推移面 +58（旧面同步 1262→1320）；文件面 21→25；#87 T4 后 K6 登记 +3，不移动面）。
> → **`1329`**（0.2.0 发布门回填：M1a #94 a321431 的 gate.sh JSON 同源修复行 `if [ -n "$want_regex" ]` 入面 +1——属定稿族 F2，超集自证不受影响；#87 TW-1 T5 同步后漏两次同提交回写（gate.sh all 不回放负例/审计的盲区），发布门 TC-G-1 首次暴露并按「同一提交内同步」纪律补记）。
> → **`1338`**（#87 TW-1 T5：TC-AC3-2 注入式重设计——合成 NI 门禁注入器 `inject_synth_ni_gate`（+判据体）与空 TARGET_GATE case 收拢 + 判定行一条一 claim 拆分 ⇒ 面 +9（旧面同步 1320→1328）；K6 登记 +2（`probe_hits/run_hits` `-ne 1`，注入自证规格，见 §4.1 续登），不移动面）。**十处**均**同一提交内**同步本表与台账，不做“先报后改”。
> → **`1339`**（#94：gate.sh coverage 阈值数据源接排除正则——`coverage_enforce_thresholds` 增 `$1` 透传、`cargo llvm-cov report` 带 `--ignore-filename-regex`（+1 行 `if [ -n "$want_regex" ]`）⇒ 面 +1（F2 818→819，gate.sh 74→75）；排除清单 +2（`shell-tui/src/backend.rs` crossterm IO 薄壳／`cli/src/main.rs` 进程入口装配层——业主 2026-09-25 批准测量口径 C，逻辑已下沉 lib 并有测试，真机走查验证）。同一提交内同步本表。
> → **`1341`**（门禁缺陷修复：`check-contract-compat.sh` 的 **L2 兼容说明判定结构上恒 FAIL**——`has_note` 的赋值被写在 `if needs_note` 分支内，而 `docs/design/decisions/**` 永远 `needs_note=假` ⇒ 一旦触及契约类不可逆面，L2 必然报「无兼容说明」，该门禁**无法通过**；修复 = 把兼容说明判定移出分支（判定独立于不可逆面判定）⇒ 面 +2（F2 819→821）；`--self-test` 四例→**六例**（新增 ⑤ 两项回归守卫：必须**非恒假**且**非恒真**）。同一提交内同步本表。
> → **`1344`**（门禁缺陷修复（#136 TUI-1 实测暴露）：`check-contract-compat.sh` 的 **L3 字段扫描按字段号全局配对**——`proto_fields` 不输出**归属 message**，而 `compare_proto` 以 `$1==k` 查首条 ⇒ 多 message 文件（`server.proto` 30+ message，各从 1 编号）里**不同 message 的同号字段互相配对** ⇒ 一次**纯新增字段**被判 **22 个 FAIL**（实测输出「字段号 1 类型由 string 变为 bool」等，全部跨 message 错配）；修复 = `proto_fields`/`proto_reserved` 增**归属 message**（花括号栈跟踪 `message|enum|service`，匿名块继承父块名）+ 配对键改 **(message, 字段号)** + `reserved` 改**同 message 才算合规**（不得跨 message 顶替）⇒ 面 **+3**（F2 821→**825**：新增 4 条自测断言；F3 109→**108**：`case` 判据被 awk 查询取代），`--self-test` 六例→**十例**（新增 ⑥/⑥b/⑦/⑦b 四条回归守卫：**不得跨 message 配对**、同 message 真改类型**仍须判违规**（防修过头变恒绿）、`reserved` 必须同 message）。同一提交内同步本表。
> → **`1346`**（#152 T6（`064d8ef`）`e2e.sh` 新增 `--mock-hang` 用例登记与面移动断言（`E2E_ASSERT_PEER_CONN_COUNT`/CONN 计数比较行）⇒ F2 825→**827**、N 1344→**1346**（旧面同步 1334→**1336**）。**补记**：该提交当时未按「同一提交内同步本表」纪律回写（T6 记账门禁集合漏了 `negative`/`locale-robust`），由 #152 独立验收 S6 复跑 negative ⇒ TC-G-1 红暴露，经验官确证源头后主 Agent 本提交补回写——漂移史第 11 次，机械拦截生效（#69 TC-G-1 的设计意图）。同一提交内同步本表与台账。）
> → **`1348`**（ADR-030 e2e 挂载（`dccef57`）：`e2e.sh` self_check 新增 2 处「文件存在性检查」形态（`case-adr030-provenance.sh` + `mock-tool-call.py` 在位断言）⇒ F2 827→**829**、N 1346→**1348**（旧面同步 1336→**1338**）。**补记**：该提交 classify 给 `negative` gate，但主 Agent 跑 negative 时 pi-lens autofix 污染工作树（4 fmt 债文件）致「工作区清洁」断言红 + TC-G-1 计数漂移红（F2 实测 829 vs 表 827）；stash 隔离重跑确认源头后本提交补回写——漂移史第 12 次（T6 教训重演：改 `scripts/*.sh` 必须同一提交回写本表）。同一提交内同步本表与台账。）
> → **`1350`**（ADR-031 M3 TC-5 e2e 挂载（`da8b30e`）：`e2e.sh` self_check 新增 2 处「文件存在性检查」形态（`case-tc5-bg-wake.sh` + `mock-bg-task.py` 在位断言）+ `tc5_run()`/`--tc5` 入口 ⇒ F2 829→**831**、N 1348→**1350**（旧面同步 1338→**1340**）。**补记**：该提交 classify 给 `negative` gate，主 Agent 跑 negative ⇒ TC-G-1 红暴露（F2 实测 831 vs 表 829），经验官确证源头后本提交补回写——漂移史第 13 次（T6 教训第三次重演：改 `scripts/*.sh` 必须同一提交回写本表）。同一提交内同步本表与台账。）
> → **`1356`**（渲染对齐片（`f0e4d36`）：新增 `scripts/check-pi-theme-drift.sh`（把 vendor 的 pi 主题表与已安装 pi 的 `dark.json`/`light.json` 逐 token 比对，缺/多/值不一致 ⇒ rc=1 fail-closed）⇒ 文件面 25→**26**、F2 831→**835**、F6 40→**42**、N 1350→**1356**（旧面同步 1340→**1346**）。**补记**：该提交 classify 已给 `negative` gate，但主 Agent 按「改 → 提交 → 复跑」次序跑 `negative` 时，TC-G-1 红暴露（表 1350 vs 实测 1356、文件 25 vs 26）——即**改 `scripts/*.sh` 必须同一提交回写本表**，本提交补回写；**漂移史第 14 次**（T6 教训第四次重演），机械拦截再次生效。）
> → **`1365`**（#167 S1/S5：`gate.sh` 门禁 stderr 留痕与超时包装——新增 `gate_log()`/`gate_log_tail()`/`gate_run()`/`gate_is_timeout()` 四个函数 + `GATE_CMD_TIMEOUT` 常量 + `target/gate-logs` 日志目录，并把 coverage 的 4 处 `2>/dev/null` 改为落日志、3 条 cargo 命令改经 `gate_run` ⇒ F1 382→**383**（`gate_log_tail` 内的 `grep` 族命中）、F2 835→**843**（新增的 `[ -s ]`/`-eq`/`-ne` 判定行），N 1356→**1365**（旧面同步 1346→**1355**）。**补记**：本片按轻轨「改 → 提交 → 复跑」次序执行，`negative` 复跑时 TC-G-1 红暴露（表 N=1356 vs 实测 1365、F1 382 vs 383、F2 835 vs 843）⇒ 本提交补回写本表；**漂移史第 15 次**（T6 教训第五次重演），机械拦截再次生效——**这正是 TC-G-1 存在的意义**，本条如实登记而非归因于环境。）
> → **`1366`**（#167 T3/S5 收尾：`release-gate.sh` 三步外层调用接 `scripts/run-with-timeout.sh`——新增 `rg_run()`/`rg_is_timeout()` 两函数 + `RG_TIMEOUT_GATE_ALL`/`RG_TIMEOUT_CONTRACT`/`RG_TIMEOUT_NEGATIVE` 三常量，并把 `$(bash "${ROOT_DIR}/scripts/…")` 裸跑改为 `rg_run` 包装 ⇒ F2 843→**844**（`rg_is_timeout` 的 `[ … -eq 124 ]`）、N 1365→**1366**（旧面同步 1355→**1356**）。**补记**：本片同样按轻轨「改 → 提交 → 复跑」次序执行（`fe301be` 提交后才跑 negative），TC-G-1 机械拦截的正是这一类漏回写；本提交补回写本表。**漂移史第 16 次**（T6 教训第六次重演）——机械拦截再次生效，如实登记而非归因于环境。）
> → **`1367`**（#169 T2：`classify-change.sh` 新增 `i18n` 轻轨门禁——`GATE_ORDER` 增 `i18n`、`gates_for_path` 新增一条 `crates/*) acc="${acc} i18n"` 分支 ⇒ F3 108→**109**（新增一个 `case` 分支）、N 1366→**1367**（旧面同步 1356→**1357**）。**补记**：本片按轻轨「改 → 提交 → 复跑」次序执行（`2a95a98` 提交后才跑 negative），`negative` 复跑时 TC-G-1 机械拦截红暴露（表 N=1366 vs 实测 1367、F3 108 vs 109），本提交补回写本表。**漂移史第 17 次**（T6 教训第七次重演）——机械拦截再次生效，如实登记而非归因于环境。★ 注意本次 `GATES_ALL` 与 `EXPECTED_GATE_COUNT=10` **未改**：`i18n` 沿用 `negative` 先例，只挂 `classify-change` 路径触发层，不进全量门禁（AGENTS.md §1「轻轨不新增门禁」），故 TC-G-9 保持绿。）
> → **`1382`**（#167 S6：`scripts/run-with-timeout.sh` 超时整组回收 + `negative-tests.sh` 新增 TC-13-9/TC-13-10/TC-13-11 三条守卫——① `run-with-timeout.sh` 新增 `set -m` 独立进程组、fd 3 分离、`</dev/null`、对 `-PGID` 发 TERM/KILL ⇒ F1 383→**387**（新增 4 处 `grep`）、F2 844→**854**（`-eq`/`-ge`/`-lt` 等判定行）、F7 6→**7**（`kill -0` 存活判定）、F3 109→**110**（`case` 分支）；② `negative-tests.sh` 三条新守卫（TC-13-9 整组回收含反向对照、TC-13-10 stderr 洁净+透传、TC-13-11 stdin 不被 SIGTTIN 停住）⇒ 上述计数含其贡献。N 1367→**1382**（旧面同步 1357→**1372**）；族计数合计 1416→**1432**（重叠 50）。**补记**：本片按轻轨「改 → 提交 → 复跑」次序执行（`139793f`/`53bd104` 提交后才跑 negative），`negative` 复跑时 TC-G-1 机械拦截红暴露（表 N=1367 vs 实测 1382、F1 383 vs 387、F2 844 vs 854、F3 109 vs 110、F7 6 vs 7），本提交补回写本表。**漂移史第 18 次**（T6 教训第八次重演）——机械拦截再次生效，如实登记而非归因于环境。
 > → **`1397`**（#170 M2：`gate.sh` 新增 `coverage_reuse_check()` + 复用分支 + sidecar 落盘（+62 行）⇒ F1 387→**391**（4 处 `grep`）、F2 854→**862**（8 处 `-eq`/`-ne`/`-s` 判定）、F3 110→**111**（1 处 `case`）；`negative-tests.sh` 新增 TC-M2 组（4 条断言 + TC-AC3-2 的 M2 marker 断言与诊断行，+58 行）⇒ 其贡献含在上述 F1/F2/F3 内。N 1382→**1397**；族合计 1432→**1448**（旧面同步 1372→**1387**）。**漂移史第 19 次**——TC-G-1 判据：表内数字必须 == 脚本实测，本提交同批回写，未等机械拦截。复用分支曾把 `coverage_ignore_regex` 调用点复制成第 2 处 ⇒ TC-G-5「构造点唯一」拦截红（期望恰 1 处），已改为两分支共用同一构造点后回绿——机械守卫对**新增调用点**同样有鉴别力，登记为本次收口的一部分。
 > → **`1401`**（渲染画廊 D-63（`2d21d6f`）：`scripts/e2e.sh` self-check 新增画廊用例在位断言（1 处 `[ -f` ⇒ F2 865→**866**）+ `gallery_run()` 函数与 `--gallery` 入口（无判定行；`case` 复用既有行 ⇒ F3 不动）。N 1400→**1401**；族合计 1451→**1452**（重叠 51 不变；旧面同步 1390→**1391**）。**漂移史第 21 次**——TC-G-1 判据：表内数字必须 == 脚本实测，本提交同批回写，未等机械拦截（特性提交 `2d21d6f` 按「改→提交→复跑」次序先落码，negative 复跑暴露 表 N=1400 vs 实测 1401、F2 865 vs 866 ⇒ 本提交补回写） |
> → **`1428`**（walkthrough 批：新增 `scripts/walkthrough.sh`（`eeaa817` 一键真机走查脚本；`da33cc8` 仅模板加固、未动判定行）⇒ 文件面 26→**27**、F1 394→**397**、F2 866→**888**、F3 111→**112**、F6 42→**43**（F4/F5/F7/F8/F9 不动；walkthrough 贡献 27 判定行 = F1 3 + F2 22 + F3 1 + F6 1）。N 1401→**1428**；族合计 1452→**1479**（重叠 51 不变；旧面同步 1391→**1418**，差=0）。**漂移史第 22 次**——TC-G-1 判据：表内数字必须 == 脚本实测；特性提交按「改→提交→复跑」次序先落码，negative 复跑机械拦截暴露（表 N=1401 vs 实测 1428、文件 26 vs 27）⇒ 本提交补回写） |
> → **`1435`**（#170 M1 收尾：`negative-tests.sh` 新增 TC-M1 组（negative 触发面判定守卫——sed 抽取 `classify-change.sh` 的 `gates_for_path()`：scripts ⇒ 含 negative / crates ⇒ 不含 / 纯文档面为空三路径判定 + 摘除「scripts ⇒ negative」分支的变异验证，+55 行）⇒ F1 397→**399**（2 处 `grep`：抽取核验 + 变异分支残留核验）、F2 888→**889**（1 处 `[ -z` 判定）、F3 112→**116**（4 处 `case` 分支）；F4–F9 不动。N 1428→**1435**；族合计 1479→**1486**（重叠 51 不变；旧面同步 1418→**1425**，差=0）。**漂移史第 23 次**——TC-G-1 判据：表内数字必须 == 脚本实测；特性提交 `fc4bdc2` 按「改→提交→复跑」次序先落码，negative 复跑机械拦截暴露（表 N=1428 vs 实测 1435、F1 397 vs 399、F2 888 vs 889、F3 112 vs 116）⇒ 本提交补回写（同批含 TC-M1 判定行 `sh -c` 闭括号 typo 修复——该 typo 致 TC-M1 (i) 实得空串，属实现缺陷非判据缺陷）） |
> → **`1436`**（#170 M3 第一半：`perf.sh` 重写——快路径补 `--include-ignored`（#170-M3 预算墙钟用例 `#[ignore]` 迁入，A1/A2 原位标 ignore、A3/A4 迁新 `budget_wallclock.rs`）+ `perf_guard()` passed 计数防呆（0 用例/漏迁假绿 fail-closed）⇒ F2 889→**890**（`perf_guard` 内 `[ … -ne … ]` 判定行）、N 1435→**1436**（族合计 1486→**1487**；旧面同步 1425→**1426**，差=0）。本表与 `perf.sh` 同一提交内同步（轻轨「改→提交→复跑」次序含本表同批回写，无机械拦截，不计漂移史）） |
> → **`1444`**（#170 M3 第二半：`negative-tests.sh` 新增 TC-M3 组（AC-4 机械判据——内嵌词法级 perl 抽取器扫描 `crates/**`：`#[test]`/`#[tokio::test]` 未 `#[ignore]` 的测试函数 × assert 块（平衡括号、字符串字面量/turbofish 剥离、raw string 掩码）含 Duration 且含不等式比较 ⇒ 实测面 vs `gate-judgment-audit.md` §9 登记面逐项 diff + 合成探针 p1/p2/p3=1/0/0 防恒真，+98 行）⇒ F1 399→**404**（5 处 `grep`：登记面抽取 + 实测面 `find|xargs perl` 接线 + 三探针行 + `m3_live_n`/`m3_reg_n` 计数）、F2 889→**893**（4 处判定行：三探针 rc 核验 + 面相等主断言 + FAIL 侧 `m3_live_n` 提示行）、F3 116→**117**（1 处 `case`）；F4–F9 不动。N 1436→**1444**；族合计 1487→**1495**（重叠 51 不变；旧面同步 1426→**1434**，差=0）。**漂移史第 24 次**——本批审计表与 negative-tests.sh 同一提交内同步（登记真源 §9 与 TC-M3 判据同批落码，按第 19/23 次先例同批回写，未等机械拦截）；同批补 `d4687c0`（M3 第一半）漏改的 §3/§4 行（F1 399→404/F2 889→893 含其 +1/+1 贡献，N 1435→1436 当批已改 :20 但 §3 F1/F2、§4①②③ 三行漏改）
> → **`1479`**（#176/#177/#178 批次：新增测试文件 +3（`shell-tui/src/keymap.rs` / `cli/src/keybindings.rs` / `core/src/templates.rs`）⇒ 文件面 27→**29**，族计数合计 1508→**1532**（F2 +21 / F3 +1 / F4 +2，F1/F5–F9 不动）；并集 N 1455→**1479**（重叠 53 不变；旧面同步 1445→**1469**，差=0）。**漂移史第 26 次**——特性提交（`77ba59f` #177、`ce88f5e` #178）按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1455 vs 实测 1479、文件 27 vs 29、`--classify` 未归类 `install.sh:31 -lt 96`）⇒ 本提交补回写：§3/§4 计数三行 + K6 规格载体登记 +1（`install.sh:RUSTC_MINOR|lt|96`，rust-version 预算常量规格，同 `smoke.sh waited ge/le 300` 判例——RHS 非仓库枚举 ⇒ 不入 K6o 表，见 §4.1「非 K6o 登记」追加段）+ `gate-judgment-audit.sh` `classify_k6` 常量同步。同一提交内同步本表与台账）

> → **`1400`**（方案A item 4：`scripts/e2e.sh` 新增 `vt100_run()` 分支 + self-check 三行（case 用例/回放器/canned 场景，其中 1 处 `grep -q`）⇒ F1 391→**394**（3 处 `grep`）、F2 862→**865**（3 处判定行）；`tests/e2e/**` 非盘查面不计。N 1397→**1400**；族合计 1448→**1451**（重叠 51 不变；旧面同步 1387→**1390**）。**漂移史第 20 次**——TC-G-1 判据：表内数字必须 == 脚本实测，本提交同批回写，未等机械拦截（上一提交 `aba64f1` 按「改→提交→复跑」次序先落码，negative 复跑暴露 表 N=1397 vs 实测 1400、F1 393 vs 394、F2 863 vs 865 ⇒ 本提交补回写） |
> → **`1483`**（coverage 插桩产物新鲜度守卫（`78b7894`）：`scripts/gate.sh` 的 `run_coverage` 新增四函数 `coverage_source_sha()` / `coverage_artifacts_stamp_path()` / `coverage_artifacts_fresh()` / `coverage_write_artifacts_stamp()` + 新鲜度判定分支 ⇒ F3 117→**119**（2 处 `case`：sha 合法性校验）、F2 920→**922**（2 处比较判定：标记存在性 `[ ! -s`、指纹相等 `!=`）；F1/F4–F9 不动。N 1479→**1483**；族合计 1532→**1536**（重叠 53 不变；旧面同步 1469→**1473**，差=0）。**漂移史第 27 次**——特性提交 `78b7894` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1479 vs 实测 1483、族合计 1532 vs 1536、逐族 F2 920 vs 922、F3 117 vs 119、§4① 1469/1479 vs 1473/1483）⇒ 本提交补回写。★ 反查证实差异确由新增的两处 `case`（`$sha`/`$now` 合法性校验）与两处比较判定贡献，非环境噪声。)
> → **`1530`**（#217 S6（`fb1f8fa2`）：`scripts/classify-change.sh` 新增 `crates/core/src/tools/*) acc="${acc} check-lane-c"` 映射（+1 处 `case … in`）⇒ F3 122→**123**；F1/F2/F4–F9 不动。文件面 32 不变；N 1529→**1530**；族合计 1583→**1584**（重叠 54 不变；旧面同步 1519→**1520**，差=0）。**漂移史第 37 次**——特性提交 `9f097bc1` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1529 vs 实测 1530、F3 122 vs 123、族合计 1583 vs 1584、§4① 1519/1529 vs 1520/1530）⇒ 本提交补回写。★ 同批 negative 复跑另暴露 TC-G-9 转红（`gate.sh` 曾为 `check-lane-c` 登记 `gate_criteria` 分支 ⇒ 判据分支数 12 ≠ GATES_ALL 词数 11），已由 `fb1f8fa2` 回退为与 negative 同形态直接调脚本，TC-G-9 恢复绿。）
> → **`1484`**（`--init` roles 示例 sidecar（`19a61bd`）：`scripts/negative-tests.sh` 的 TC-M7 夹具改为**机械派生**靶行（原写死 `init.rs:249`）——新增一行 `if [ -z "${m7_line_a}" ]` 前置守卫（派生失败 ⇒ fail-loud，不静默用假行号继续）⇒ F2 922→**923**（1 处 `[ -z ]` 比较判定）；F1/F3–F9 不动。N 1483→**1484**；族合计 1536→**1537**（重叠 53 不变；旧面同步 1473→**1474**，差=0）。**漂移史第 28 次**——特性提交 `19a61bd` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1483 vs 实测 1484、族合计 1536 vs 1537、逐族 F2 922 vs 923、§4① 1473/1483 vs 1474/1484）⇒ 本提交补回写。★ 反查证实差异确由**新增的这一处判定点**贡献（该行 `git show 19a61bd` 可见），非环境噪声。★★ 附带教训（已记入 `negative-tests.sh` m7 段注）：**该夹具此前硬编码行号**，`init.rs` 任意增删行都会让 `kind_of()` 判成非 MapErr ⇒ 报告 `MapErr=0` ⇒ 断言必红；而 `negative` **仅在 `scripts/**` 变更时触发**（`classify-change.sh:143`）⇒ 只改 `init.rs` 时根本不跑它，该回归会**静默通过**。本次是改 `--init` 顺带写 `scripts/`"撞出"的，属**门禁盲区**而非脚本写错；修法（改用同一真源派生）已落地。)
> → **`1490`**（#181 T1：coverage 主判据改区域覆盖——`gate.sh` 判据函数重写（行阈值块 → 行证据 + 区域阈值块，+7 处判定行）+ `negative-tests.sh` TC-G-4b 受控 JSON 补 regions 键与区域边界成对/缺 regions 键 fail-closed/旧行常量残留拦截用例（+若干判定行）⇒ F1 411→**415**、F2 923→**925**、F3 119→**120**、F4–F9 不动。N 1484→**1490**；族合计 1537→**1544**（重叠 53→**55**；旧面同步 1474→**1480**，差=0）。**漂移史第 29 次**——特性提交 `fd02333` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1484 vs 实测 1490、族合计 1537 vs 1544、逐族 F1 411 vs 415 / F2 923 vs 925 / F3 119 vs 120、§4① 1474/1484 vs 1480/1490）⇒ 本提交补回写。★ 反查证实差异确由 #181 T1 新增的判定点（gate.sh 区域判据块 7 处 + TC-G-4b 新用例若干处，重叠 +2）贡献，非环境噪声。)
> → **`1493`**（0.8.1 发布门 negative 稳定化（业主拍板修 flaky）：① `check-task-ledger.sh` AC-Y-4 的 gh 单发 `|| true` 在 GitHub API 间歇 504 时静默取空 ⇒ FAIL——加 `gh_state()` 3 次尝试 + 1s/2s 退避（ADR-041 同形），持续失败仍走原 FAIL 路径（不降级 NOT_VERIFIED，不弱化门禁）；② `negative-tests.sh` BODYF/BODY_Z 两处取正文同款重试 `gh_body3`/`gh_body_z`（取不到仍走既有 skipped，断言面不变）⇒ 新增 3 处 `[ "$i" -lt 3 ]` 判定行 ⇒ F2 925→**928**、N 1490→**1493**（族合计 1544→**1547**，重叠 55 不变；旧面同步 1480→**1483**，差=0）。**漂移史第 33 次**——TC-G-1 判据：改 `scripts/*.sh` 必须同一提交回写本表；本批 stash 前后基线对照机械算得 Δ（F2 +3/N +3/旧面 +3），同批回写未等机械拦截。TC-Y-6a/T10b 三轮漂移红面的网络根因由本轮修复吸收；TC-AC3-2 M2 sidecar 状态依赖用例本轮未改代码，靠复跑取数） |
> → **`1514`**（#203 M1 底座（`70bd62c`）：新增 `scripts/check-capability-matrix.sh`（双面能力注册表覆盖矩阵，+21 判定行）+ `classify-change.sh` 新增 `capability-matrix` case 分支（+1 case）⇒ F1 415→**422**（7 处 grep：注册表条目解析 awk 内 2 + slash/工具面存在性判定 5）、F2 928→**941**（13 处数值/比较判定：矩阵脚本 violations 计数与断言 8 + classify case 1 + 负例 rc 断言 4）、F3 120→**121**（1 处 case）；F4–F9 不动。文件面 29→**30**；N 1493→**1514**；族合计 1547→**1568**（重叠 55→**54**；旧面同步 1483→**1504**，差=0）。**漂移史第 34 次**——特性提交 `70bd62c` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1493 vs 实测 1514、文件 29 vs 30、族合计 1547 vs 1568、逐族 F1 415 vs 422 / F2 928 vs 941 / F3 120 vs 121、§4① 1483/1493 vs 1504/1514）⇒ 本提交补回写。★ 同批 TC-M7 ④真 profdata 失败根因为 coverage 插桩产物过期（新文件 `capabilities.rs` 不在旧 SF 集）——按「复跑 coverage 产出新报告」处置，非判据弱化。)
> → **`1526`**（#204 M5 判卷 harness（`47d643a`）：新增 `scripts/check-eval-harness.sh`（S 层判卷 harness 冒烟 + 全 miss 负例防恒真 + AC-5 时间戳序，+1 判定行 ⇒ F2）⇒ F2 943→**944**（1 处 `[ ! -x ]` 可执行存在性判定）；F1/F3–F9 不动。文件面 31→**32**；N 1525→**1526**；族合计 1579→**1580**（重叠 54 不变；旧面同步 1515→**1516**，差=0）。**漂移史第 36 次**——特性提交 `47d643a` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1525 vs 实测 1526、文件 31 vs 32、族合计 1579 vs 1580、逐族 F2 943 vs 944、§4① 1515/1525 vs 1516/1526）⇒ 本提交补回写。★ 反查证实差异确由 `check-eval-harness.sh` 的 `[ ! -x "$EVALS" ]` 判定行贡献，非环境噪声。
> → **`1527`**（i18n 纳入 GATES_ALL（`7f2f251`，0.9.0 delta 评审结构性缺口 + 业主裁定）：`gate.sh` 新增 `probe_i18n`/`run_i18n` 判定体（+1 判定行 ⇒ F2）⇒ F2 944→**945**（1 处 `[ ! -f ]` 门禁脚本存在性判定）；F1/F3–F9 不动。文件面 32 不变；N 1526→**1527**；族合计 1580→**1581**（重叠 54 不变；旧面同步 1516→**1517**，差=0）。**漂移史第 37 次**——特性提交 `7f2f251` 与本表同批改了 TC-G-9/TC-AC3-2 锚但**漏了本表**（同一提交多锚同步纪律的又一次漏项：锚有机械拦截、本表自身无自锚）⇒ 发布门 negative 复跑 TC-G-1 机械拦截暴露（表 N=1526 vs 实测 1527、逐族 F2 944 vs 945、§4① 1516/1526 vs 1517/1527）⇒ 本提交补回写。★ 反查证实差异确由 `gate.sh` 新增的 `probe_i18n` 判定行贡献，非环境噪声。
> → **`1532`**（#217 复核修复 B2（`ecfc8eba`）：`scripts/check-lane-c.sh` 新增第⑥条结构断言（`run.rs` 必须含 `new_with_lane_c_confirm` 且无残留裸 `ApprovalStack::new(`，+2 处 `grep`）⇒ F1 431→**433**；F2–F9 不动。文件面 32 不变；N 1530→**1532**；族合计 1584→**1586**（重叠 54 不变；旧面同步 1520→**1522**，差=0）。**漂移史第 39 次**——修复提交 `ecfc8eba` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1530 vs 实测 1532、F1 431 vs 433、族合计 1584 vs 1586、§4① 1520/1530 vs 1522/1532）⇒ 本提交补回写。★ 同批复跑另暴露 TC-G-4b/TC-G-5「工作区仍无改动」红：根因是主 Agent 在回放期间 `mv` 了评审记录文件（污染工作树），非脚本缺陷，干净树复跑归绿。）
> → **`1529`**（agent-autonomy-loop S3（`f0bdaf35`）：`scripts/perf.sh` 新增 token 基线步 + `perf_guard` 的 `PERF_GUARD_SHOW` 透传开关（+2 判定行）⇒ F1 430→**431**（1 处 `grep -E "${PERF_GUARD_SHOW}"` 日志行透传）、F2 945→**946**（1 处 `[ -n "${PERF_GUARD_SHOW:-}" ]` 开关判定）；F3–F9 不动。文件面 32 不变；N 1527→**1529**；族合计 1581→**1583**（重叠 54 不变；旧面同步 1517→**1519**，差=0）。`--classify` 子空间 rc=0（未归类 0 / C 违规 0，新判定行无需 K6 登记）。**漂移史第 38 次**——特性提交 `f0bdaf35` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1527 vs 实测 1529、逐族 F1 430 vs 431 / F2 945 vs 946、族合计 1581 vs 1583、§4① 1517/1527 vs 1519/1529）⇒ 本提交补回写。★ 反查证实差异确由 `perf.sh` 新增的两条判定行贡献（`git diff` 逐行比对：F1 命中 1 / F2 命中 1），非环境噪声。
> → **`1525`**（#206 G2（`e16bda4`）：新增 `scripts/check-lane-c.sh`（Lane C 硬拒门禁：白名单唯一真相源比对 + 接线断言 + 行为断言 + self-negative，+11 判定行）⇒ F1 422→**430**（8 处 grep：白名单提取/接线断言/AC-1 单测在册断言）、F2 941→**943**（2 处判定行：fail 与 exit 2 用法分支）、F3 121→**122**（1 处 case）；F4–F9 不动。文件面 30→**31**；N 1514→**1525**；族合计 1568→**1579**（重叠 54 不变；旧面同步 1504→**1515**，差=0）。**漂移史第 35 次**——特性提交 `e16bda4` 按「改→提交→复跑」次序先落码，negative 复跑 TC-G-1 机械拦截暴露（表 N=1514 vs 实测 1525、文件 30 vs 31、族合计 1568 vs 1579、逐族 F1 422 vs 430 / F2 941 vs 943 / F3 121 vs 122、§4① 1504/1514 vs 1515/1525）⇒ 本提交补回写。★ 反查证实差异确由 `check-lane-c.sh` 的判定行贡献（fail()×9 / pass()×4 / grep 断言×8 / case×1），非环境噪声。)

> 任何人改了盘查面而未回写本表 ⇒ **负例套件即红**（不再依赖人工纪律）。
> ★S6 验收缺陷 B 修法：断言范围由「仅合计」**扩展为逐族逐项**（原守卫漏掉 7/9 个族的漂移）。

## 2. 复现（七条命令）

```console
$ scripts/gate-judgment-audit.sh            # 证据 ①②③ + 差异登记（候选→定稿，逐条理由）
$ scripts/gate-judgment-audit.sh --canary   # 证据 ④：金丝雀反向探针（临时目录，跑完即删）
$ scripts/gate-judgment-audit.sh --classify # 裁定「丙」限定子空间（数字比较 ③⑤）⇒ rc 必须为 0
$ scripts/gate-judgment-audit.sh --forms    # A/B 形态分类（**A 类清单唯一来源**）：`file:line:A|B` + SUMMARY
$ scripts/gate-judgment-audit.sh --forms-stdin   # stdin 每行 ⇒ 一行分类（A|B|-）+ SUMMARY（逐条/成对断言用）
$ scripts/gate-judgment-audit.sh --forms-loose   # stdin 每行 ⇒ 用 **D-5 过宽原判据**分类（A|-）；成对对照/诊断
$ scripts/gate-judgment-audit.sh --classify-override  # K6 **覆盖项**清单（`file:var:-op lit`）——须与 §4.1 登记集合逐项相等
```

★**全部命令的 rc 均为判据**：`0` = 通过。**任何改动 `scripts/*.sh` 的提交都应复跑全部命令**
（面会移动，见 §3/§6）——其中 `--classify` 与 `--classify-override` **均已接入负例套件 `TC-G-1`**：未登记的分类缺口、与**未登记的 K6 覆盖项**都会**直接使套件变红**
（此项为 S6 验收缺陷 A 的根因修复：此前它不在任何门禁/复现清单内，故静默腐烂）。

## 3. 定稿面：九族（F1–F9）

**现测数字（本表在脚本所在提交上实测；② 为准）**：

| 族 | 判定语义（为何算判定点） | 提取正则 | 命中 |
| --- | --- | --- | --- |
| **F1** | **事实查询**：在文件/命令输出中查找事实（结果是判定的直接依据） | `(^\|[^[:alnum:]_])grep([[:space:]]\|$)` | **433** |
| **F2** | **数值/测试表达式**：`[[ … ]]` 与 `-eq -ne -lt -gt -ge -le` 比较 | `\[\[?[[:space:]]\|(^\|[^[:alnum:]_-])-(eq\|ne\|lt\|gt\|ge\|le)([^[:alnum:]_]\|$)` | **946** |
| **F3** | **多分支判定**：`case … in` | `(^\|[[:space:]])case[[:space:]].*[[:space:]]in([[:space:]]\|$)` | **123** |
| **F4** | **工具可用性判定**：`command -v` / `type -p` / `type -P` | `command[[:space:]]+-v\|type[[:space:]]+-[pP]` | **16** |
| **F5** | **表达式判定（`test` 命令形式）** | `(^\|[;\|&(]\|&&\|\|\|\|then\|do\|else\|elif\|if\|while\|!)[[:space:]]*test[[:space:]]` | **9** |
| **F6** | **一致性判定**：`cmp` / `diff`（文本、文件、快照比对） | `(^\|[^[:alnum:]_-])(cmp\|diff)([[:space:]]\|$)` | **43** |
| **F7** | **进程存活判定**：`kill -0` / `kill -s 0` | `(^\|[^[:alnum:]_-])kill[[:space:]]+-0\|kill[[:space:]]+-s[[:space:]]+0` | **7** |
| **F8** | **算术条件分支**：`(( … ))` 作条件（与 F2 的数值判定同类） | `(^\|[;\|&(]\|&&\|\|\|\|then\|do\|else\|elif\|if\|while\|until)[[:space:]]*\(\(` | **5** |
| **F9** | **循环条件判定**：`until <cond>` 的命令位置 | `(^\|[[:space:];\|&(])until([[:space:]]\|$)` | **4** |

**F8/F9 命中来源已定位**（证明二者**可命中、非空边界**）：

```console
scripts/gate-judgment-audit.sh:285:(( n > 0 ))                     ← F8（**真判定**：数值条件；金丝雀夹具）
scripts/gate-judgment-audit.sh:286:until read -r line; do :; done   ← F9（**真判定**：循环条件；金丝雀夹具）
scripts/gate-judgment-audit.sh:423/430/435:…if ((…))…（awk 程序文本） ← F8（口径事实：**本脚本自身 awk 源码**；★D2 说明文案已改**措辞规避**（写 `((` 条件形态而不写 `if ((`）⇒ 文案自身**不再**自指命中 F8）
scripts/gate-judgment-audit.sh:255/256:…将 until 列为待补验证命令项…  ← F9（口径事实：**注解文本**提及命令名）
scripts/negative-tests.sh:4097:…D1 行首 test / D2 (( )) / D3 until…  ← F9（口径事实：**printf 散文**提及命令名）
```

> ⚠️ **口径事实（须记住的假阳性）**：**F9 的 4 次命中中 3 次**、**F8 的 4 次命中中 3 次**均来自「本脚本自身的
> 注解文字 / awk 程序文本 / 负例的 printf 散文」——即**命令名或 `((` 出现在非 shell 判定的上下文里也算入面**。
> 这是「按行正则提取」的固有特性。方向：加宽会同时放大此类噪音；消除需语法级提取（超出本 Issue 范围）。
> ★**注意**：F8/F9 的**真实判定**各只有 1 行（：285 / ：286，均为金丝雀夹具），因此**二者是否"非空边界"
> 由 `TC-G-11` 的金丝雀双向探针负责证明**（17/17 命中 + 面外 0），不依赖此处的行数。

## 4. 四项证据（自证判据不是摆设）

| # | 证据 | 内容 | 现测 |
| --- | --- | --- | --- |
| **①** | **超集自证** | 旧面（§13 七族候选，逐字取自 Issue #69）∖ 定稿面 = ∅ ⇒ **定稿面不缩小**（改宽不改窄，不漏原面） | 旧面 **1522** ／ 定稿面 **1532** ／ **差 = 0** ✅ |
| **②** | **族计数 + 并集 N** | 逐族 `grep -cE` 求和 + `sort -u` 去重 | 合计 **1583** ／ **N = 1529**（重叠 54） |
| **③** | **每文件命中数（含 0 命中）** | 全量 32 个文件逐文件列出，**不隐藏 0 命中文件**（避免“只报命中的文件”造成面被高估） | 32 文件／合计 1529 ✅ |
| **④** | **金丝雀反向探针**（`--canary`） | 临时目录内构造 canary：**要求九族各有代表命中**（缺族即 FAIL），且**面外动作不得入面** | **命中 17/17**；**面外 0**；rc=0 ✅ |

**④ 的意义**：它是**反向**证据——证明每族都能被"应该命中"的输入命中（判据**非恒真**），且不会把非判定动作误收（**非恒假/非泛收**）。这与 §5 的 TG-4b/TG-5 反向对照是同一方法论。

### 4.1 K6 覆盖项（override）登记表 —— **可问责面**（S7 评审 Finding #1 加固）

**背景**：`--classify` 的判定序是「**K6 显式登记优先于一切启发式**」。若不加约束，它就构成一条
**单向通过通道**：把一行加进 K6 表即可把真实的「仓库计数 vs 裸数值比较」洗成"规格"，且**没有任何断言会转红**
（`TC-G-1` 只拦"未登记 ⇒ 红"，不拦"过度登记 ⇒ 静默变绿"）。

**加固**：分类器把「K6 命中 **且** 该变量被 C 启发式认定」的行记为 **`K6o`（override）**，
并由 `--classify-override` 输出 `file:var:-op lit` 清单（≈ `--classify` 共用同一 awk 与同一 K6 表 ⇒ 单一真相源）。
`TC-G-1` 断言「**脚本 override 集合 == 本表登记集合**」（集合相等，与 N/逐族同型的漂移守卫）：

- 新增覆盖项而**未登记在本表** ⇒ 集合不等 ⇒ **`TC-G-1` 转红**（不可能静默洗白）；
- 本表登记而代码中不存在 ⇒ 同样转红（防止表变成空洞的免责声明）。

**当前覆盖项（实测 4 条，`--classify-override` 现测）**：

| 覆盖项（`file:var:-op lit`） | 为何是规格（而非仓库规模断言） |
| --- | --- |
| `negative-tests.sh:g11_s1:-eq 1` | 金丝雀**夹具源行**规格：D1（行首 `test`）形态在本脚本夹具源中**恰 1 行**（防形态被改走样） |
| `negative-tests.sh:g11_s2:-eq 1` | 同上，D2（`(( ))` 条件）形态恰 1 行 |
| `negative-tests.sh:g11_s3:-eq 1` | 同上，D3（行首 `until`）形态恰 1 行 |
| `negative-tests.sh:g8_hit_pb:-eq 1` | 排除模式**判别力**规格：合成 `crates/core/src/x.pb.rs` 须被 `\.pb\.rs$` 命中（且 `x.rs` 不得命中） |

> ⚠️ 被数对象说明：前三条的 `grep -c` 数的是**本脚本自身的夹具源行**、第四条数的是**字面量合成路径**——
> 三者被 C 启发式（RHS 含 `grep -c` + 仓库路径片段）误认，故须以显式登记覆盖；**均非仓库规模断言**。
>
> **非 K6o 的 K6 规格登记（#87 TW-1 T4，不进入上表与 `--classify-override` 清单）**：
> `negative-tests.sh` 的 `D|gt|1`（TC-26 语义锚期望表 MX_SPEC 中 nlink 单值整数锚的 claim 子串「gt 1」——
> 夹具字面量）与 `smoke.sh` 的 `waited|ge|300`、`waited|le|300`（冒烟 5 分钟预算看门狗
> SMOKE_ASSERT_5_TIMEOUT_5MIN 及其收尾断言，300 秒为预算常量）。三者的变量均未被 C 启发式
> （仓库枚举/计数 RHS）认定 ⇒ 登记后按普通 K6 归类（实测 `--classify` 未归类 3→0、K6 维持 30 条、
> K6o 维持 4 条），故上表与 `--classify-override` 清单不变；登记载体为 `gate-judgment-audit.sh` 的 `classify_k6` 常量。
> **追加（#178 T1）**：`install.sh` 的 `RUSTC_MINOR|lt|96`（一键安装工具链版本门——rustc minor < 96 即拒装，
> workspace `rust-version = 1.96` 的两位数比较锚，同 `waited|ge|300` 预算常量判例）⇒ 同载体
> `classify_k6` 登记（K6 33→34、K6o 维持 4 条；见漂移史第 26 次）。
>
> **非 K6o 的 K6 规格登记（#87 TW-1 T5 续登，同样不进入上表与 `--classify-override` 清单）**：
> `negative-tests.sh` 的 `probe_hits|ne|1`、`run_hits|ne|1`（TC-AC3-2 合成 NI 门禁注入器的**自证规格**：注入后 `probe_synth_ni`/`run_synth_ni` 判据体必须**恰 1 处**；变量虽为 `grep -c` 计数，但 RHS 无仓库路径字面量 ⇒ C 启发式不认定，且 `-ne 1` 不属 K2 兜底形态 ⇒ 只能登记）。实测 `--classify` 未归类维持 0、K6 30→32 条、K6o 维持 4 条；登记载体同上。
>
> **纪律（§8）**：**新增任何覆盖项必须在 PR 描述中单列并附理由**，同时更新本表——否则 `TC-G-1` 转红。

## 5. 差异登记（候选七族 → 定稿九族）

| # | 变更 | 理由 | 方向 |
| --- | --- | --- | --- |
| **D1** | F5 **加宽**：前缀后的 `[[:space:]]+` 改为 `[[:space:]]*`（旧面 C5 为 `+`） | `test` 紧贴前缀（如 `if test` 之间恰一空格仍可；`+`→`*` 收掉零宽情形）⇒ 收掉潜在漏面 | 加宽 |
| **D2** | **新增 F8**：`(( … ))` 作条件 | §4.6 将「`(( … ))` 作条件」登记为**空边界**并写明「出现须扩面」；算术条件是对数值事实的分支判定（与 F2 同类） | 加宽（**实测 F8 = 4 行**） |
| **D3** | **新增 F9**：`until` 命令位置 | §4.6 将 `until` 列为**待补验证命令项**；`until <cond>` 的循环条件即判定点 | 加宽（**实测 F9 = 4 行**） |

> **口径订正（如实登记）**：本脚本「差异登记」段的**手写文案**曾写着「实测本仓库当前 0 行」，与 **② 现测（F8=4 / F9=4）不一致**（**历史叙述**：已随 S6/S7 修复更新为现测值）。**以 ② 为准**。
> 原因：该文案是加宽前的手记；且本脚本**自身被纳入盘查面且不豁免**——其**注解文本、awk 程序文本与金丝雀行本身**都会贡献 F8/F9 命中（见 §3 口径事实）。
> ★**自指教训（S7 复评抓到）**：我最初把 D2 文案写成含字面 `if ((` 的句子，**该句自身即成为 F8 的第 5 个命中**，于是文案里的「4 行」与实测「5 行」失配——**修 Finding #3 的动作自身又造出一处「声明≠产物」**。现改为**措辞规避**（写「`((` 条件形态」而不写 `if ((`）⇒ 文案不再自指，F8 稳定为 **4**。
> ⇒ 纪律：凡在**被盘查的文本**里写数字，必须跑一次主模式取**写入后**的现测值（数字改动本身会移动面）。
> D1/D2/D3 三条**均为加宽方向**，不影响 ① 的超集性质。

## 6. §4.6 空边界声明回写（TG-1 结论）

**已关闭的空边界**（原登记为"空"、现证明可命中）：

| 原登记 | 现状 | 证据位置 |
| --- | --- | --- |
| `(( … ))` 作条件 | **F8 已收**，命中 **4**（真实判定 **1**：金丝雀夹具；另 3 为本脚本 awk 程序文本，见 §3 口径事实） | `gate-judgment-audit.sh:285`（真判定）｜`:416/423/428`（awk 文本） |
| `until` 命令位置 | **F9 已收**，命中 **4**（真实判定 **1**：金丝雀夹具；另 3 为散文/注解文本，见 §3 口径事实） | `gate-judgment-audit.sh:286`（真判定）｜`:255/256` 注解 ｜`negative-tests.sh:4037` printf 散文 |

**仍属边界（未收 / 已知不覆盖）**：

| 边界 | 说明 |
| --- | --- |
| **`$(( … ))` 算术展开** | **不匹配 F8**（前缀非 `[;\|&(]`/`&&`/关键字）⇒ **不误收**；它是**求值**而非**判定**，本就不该入面 |
| **散文提及命令名** | 见 §3 口径事实（F9 的 2 次注解文本命中）；需语法级提取才能消除 |
| **其它命令位置变体** | 如 `elif`/`&&` 与 `test` 的组合变体、`((` 在 `case` 内等；当前 F5/F8 前缀集合未穷尽 |

> **待业主裁定**：是否将"**散文/注解文本入面**"视为可接受噪音（当前**接受**，理由：加宽方向 + 去重后 N 只增不漏 + 金丝雀可验证），或需改为语法级提取（**另立 Issue**）。见 §10-8 边界登记。

## 7. 与其它门禁的关系（避免重复造轮子）

| 门禁 | 与提取面的关系 |
| --- | --- |
| **TC-G-11 金丝雀**（`scripts/negative-tests.sh`） | 复用本脚本的 `--canary` 口径：要求九族**各自可命中** + 面外不入面 |
| `locale-robust`（Issue #43） | 独立的**语用**扫描（变量引用紧邻非 ASCII），与本表**正交**；它曾抓出本 Issue 新引入的 `（$g5_expect）` ⇒ 证明门禁是活的 |
| 覆盖率阈值（TG-4a/TG-4b） | 门禁**判定阈值**的精度问题；提取面关注**判定形态是否可被盘查**，二者互补 |
| 排除正则空分支守卫（TG-5） | `coverage_ignore_regex()` 的空分支 fail-closed；同属"判定器不得静默假绿" |

## 8. 维护约定

1. **改 `scripts/*.sh` ⇒ 必须复跑 §2 全部七条命令**（其中 `--classify` 与逐族一致性已由 `TC-G-1` 机器拦截），并把 ①②③④ 的新数字回写本表（面会移动：TG-4b/TG-5 后 N 由 1012 → 1056；**TG-3 后 1056 → 1058**（F1 317→319）；**TG-1b2 `--classify` 后 1058 → 1066**（F1 319→320、F2 645→650、**F8 1→3**：新增两处 `((…))` 算术条件））。
2. **只许加宽，不许收窄**：收窄会破坏 ①（旧面 ∖ 定稿面 = ∅）；若确需收窄，须在 Issue 中论证并同步修订旧面口径。
3. **新增族须同时满足**：① ② ③ 更新 + ④ 金丝雀有代表命中（否则是空边界，应登记在 §6 而非入面）。
4. **本表数字一律现测**：禁止沿用历史数字（本 Issue 已有一次教训：`gate.sh all` 的报告须为本次实测）。
5. **★新增 K6 覆盖项（override）必须在 PR 描述中单列并附理由**，并同步更新 §4.1 登记表——
   否则 `TC-G-1` 的「覆盖项集合 == §4.1 登记集合」断言**转红**（S7 评审 Finding #1 加固：
   该判定序是"登记优先于启发式"，若不问责即为**单向通过通道**）。
6. **本表 §4.1 与 §3 的行号引用随脚本演进会移动**：凡引用 `gate-judgment-audit.sh:<行号>` 者，
   改该脚本后须重新定位（`TC-G-1` 只断言**数字与集合**，**不**断言行号 ⇒ 行号需人工维护）。

## 9. unit 面时间不等式断言登记表（#170 AC-4 —— TC-M3 真源）

> **登记面 = `#[test]`/`#[tokio::test]` 且未 `#[ignore]` 的测试函数内**，`assert*!` 块含
> `Duration` 且含不等式比较（`< <= > >=`）的**断言块数**（抽取器 = `TC-M3` 内嵌 `scan.pl`，
> 字符串字面量/turbofish 剥离、raw string 掩码）。**实测面（crates/** 工作树扫描）必须与本表
> 逐项相等**——新增计时断言不登记即红（单向通道闭合）；行以 `file fn n=N` 锚定（fn 名不随行号漂移）。
>
> **IGNORED 排除面（与断言面同表逐项比对）**：扫描器语义 = `#[ignore]` **且含 Duration 不等式断言**
> （非计时 ignore 测试不入面）；A 类 ×4（`measure_s4_11.rs` 两测、`budget_wallclock.rs` 两测，perf 门禁执行）、
> B1（`throughput_30s.rs`，perf `--full` 执行）、B11（`net_tools.rs tc_c1_4`，真网门禁执行）。摘除 ignore ⇒ IGNORED 行变 `n=` 行，双向钉死。

| 登记项（抽取器行格式） | 归类与理由 |
| ------ | ------ |
| `crates/cli/src/spawn_daemon.rs daemon_early_exit_reports_loud n=1` | B5 fail-loud 预算（早退报错不等式 `<10s`，#194 T3 引入） |
| `crates/cli/src/tui_session.rs tc_tsf_4_streak_resets_on_activity n=1` | B12 行为契约（`<50ms` 计时也重新起算） |
| `crates/cli/src/tui_session.rs tc_tsf_7_done_ack_window_keeps_product_value_and_renders_at_least_one_frame n=2` | 常量边界（`DONE_ACK_WINDOW` 设计值 2 处，非墙钟） |
| `crates/core/src/agent/run.rs retry_backoff_plan n=1` | ADR-041 退避序列常量边界（合计 + 每项 `≤60s` 封顶；非墙钟，与 `tc_tsf_7` 同形态一并登记） |
| `crates/core/src/agent/run.rs tc_f3_backoff_cancel_collects_promptly n=1` | B4 行为契约（退避中断及时回收 `<800ms`） |
| `crates/core/src/agent/run.rs tc_f3_interruptible_backoff_wakes_on_cancel n=2` | B2+B3 行为契约（退避中断性 `<500ms`/`≥75ms` 成对） |
| `crates/core/src/hooks.rs tc_ac4_10_hook_failure_and_timeout n=1` | B9 同族行为契约（hook 失败/超时预算不等式，#173 M3 引入） |
| `crates/core/src/hooks.rs tc_ac4_11_dispatch_async_nonblocking n=1` | B9 同族行为契约（异步派发不阻塞 `<预算` 不等式，#173 M3 引入） |
| `crates/core/src/mcp.rs t8_io_timeout_hang_server n=1` | B9 行为契约（MCP IO 超时 `<30s`） |
| `crates/core/src/provider/client.rs tc_ac1_1_first_byte_timeout n=1` | B5 行为契约（首字节超时预算 `[300,450]ms`） |
| `crates/core/src/provider/client.rs tc_ac11a_1_total_budget_timeout n=1` | B6 行为契约（总预算超时 `≥250ms`） |
| `crates/core/src/tools/bash_tool.rs p0_4_per_call_timeout_overrides_config n=1` | B7 行为契约（单调用超时覆盖 `<20s`，#174 核心守卫） |
| `crates/core/src/tools/bash_tool.rs p0_5_cancel_terminates_child n=1` | B8 行为契约（取消终止子进程 `<30s`，#174 核心守卫） |
| `crates/core/src/tools/net_tools.rs tc_c1_4_offline_negative IGNORED` | B11 行为契约（真网 `<15s`；`#[ignore]` 真网门禁执行） |
| `crates/core/src/tools/proc.rs recv_with_deadline_bounds_wait n=1` | B10 行为契约（deadline 截断等待 `≥50ms`） |
| `crates/runtime/src/run.rs m2_delegate_batch_end_to_end_parallel n=1` | ADR-033 M2 真并发契约（批量耗时 `< 3s` 串行下限；#173 M2 引入） |
| `crates/runtime/src/run_driver.rs approval_hook_times_out_fail_closed n=1` | B3 行为契约（审批超时 fail-closed `≤预算+宽限`，#193 T4 引入，0.8.0 发布门补登） |
| `crates/shell-tui/src/clipboard.rs real_runner_timeout_kills n=1` | B6 行为契约（剪贴板超时杀 `<5s` 不得等满命令时长，D-43 批次引入） |
| `crates/runtime/src/run.rs spawn_direct_entry_bad_preferred_model_fails_fast n=1` | ADR-033 /spawn fail-fast 契约（坏 preferred 毫秒级前置失败 `<2s`，TUI busy 臂计时依据；0.6.0 C 批引入，发布门 TC-M3 补登） |
| `crates/runtime/tests/budget_wallclock.rs tc_c5_1_cancel_release_wallclock IGNORED` | A4 计时半边（取消释放中位 `≤100ms`，perf 门禁执行） |
| `crates/runtime/tests/budget_wallclock.rs tc_c6_1_publish_overhead_wallclock IGNORED` | A3 计时半边（50 发发布 `<250ms`，perf 门禁执行） |
| `crates/runtime/tests/measure_s4_11.rs cancel_latency_median_under_100ms_and_zero_active IGNORED` | A2（取消时效中位 `≤100ms`，perf 门禁执行） |
| `crates/runtime/tests/measure_s4_11.rs first_event_latency_median_under_30ms IGNORED` | A1（首事件中位 `<30ms`，perf 门禁执行） |
| `crates/runtime/tests/throughput_30s.rs throughput_30s_full_sample_zero_loss IGNORED` | B1 行为契约（30s 吞吐结构性 `≥29s`，perf `--full` 执行） |

> 断言面 **18 fn / 20 断言** + 排除面 **6 测试（IGNORED）**（2026-10-29 #170 M3 现测；2026-11-08 #176/#177/#178 批次 +2 fn/+2 断言——`hooks.rs` 两测，漂移史第 26 次同批回写；2026-11-14 0.6.0 发布门 +1 fn/+1 断言——`spawn_direct_entry_bad_preferred_model_fails_fast` C 批漏登，TC-M3 拦截后第 30 次补登；2026-11-23 0.8.0 发布门 +2 fn/+2 断言——`spawn_daemon.rs daemon_early_exit_reports_loud` / `run_driver.rs approval_hook_times_out_fail_closed`（#194 T3 / #193 T4 批次漏登），TC-M3 拦截后第 31 次补登；2026-11-29 0.8.1 发布门 +2 fn/+2 断言——`run.rs retry_backoff_plan`（ADR-041，常量边界）/ `clipboard.rs real_runner_timeout_kills`（D-43，超时杀）批次漏登，TC-M3 拦截后第 32 次补登）。口径：行为契约计时断言豁免留在 unit
> （业主批准，2026-10-29）；常量边界与真墙钟同形态（`Duration` 不等式），机械判别子不分 ⇒ 一并登记。
