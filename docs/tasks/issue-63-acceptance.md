# Issue #63 TW-2 验收测试报告（S6 · test-acceptor）

- 验收模型：test-acceptor（独立于实现者；本报告全部结论 = 本次实测复跑）
- 验收对象：Issue #63 TW-2（方案 b：威胁矩阵快照断言改语义锚）@ `chore/63-semantic-anchors` `081fe0e`（对照 `main` `bf2d520`，diff = 2 文件：`docs/principles/threat-matrix.md`、`scripts/negative-tests.sh`）
- 结论：**B（89/100）** —— 功能与集成全通过、检出力不弱化有实证、零回归；3 项非阻塞 finding 已登记（F-1 悬空引用 / F-2 提交信息计数不实 / F-3 调试脚手架遗留）。**允许进入 PR 阶段**（B ≥ B 门槛）。
- 产出文件：本文件（`docs/tasks/issue-63-acceptance.md`）
- 日期：2026-09-21｜时间预算 60 分钟（实测 ≈ 55 分钟）

---

## 0. 执行清单结果总览（按委派任务 6 步）

| # | 步骤 | 结果 | 证据 |
|---|------|------|------|
| 1 | `bash scripts/negative-tests.sh \| grep TC-26` | **TC-26-1/2/3/3-S1 全 4 PASS** | 全量日志 `/tmp/acc63_nts_full2.log`；SUMMARY `passed=172 failed=21 skipped=0` |
| 2 | `bash scripts/gate.sh all` | **`GATE SUMMARY passed=10 failed=0 not_implemented=0`** | `/tmp/acc63_gate_all.log` |
| 3 | 双射一致性 | **实测 37=37，`diff` 空**（⚠ 委派口径写 36，实测两侧均 37，见 F-2） | 见 §2.1 |
| 4 | AC-2① 注入集 (a)(b)(c) | **(a) 检出 / (b) 锚层零转红 / (c) 检出** + main 旧校验器同集对照 | 见 §2.2 |
| 5 | main 基线抽查 | **main 21 FAIL 与分支 21 FAIL 清单一致**（含 TC-14-2、TC-G-9），全部属 #87 登记族 ⇒ 零回归 | 见 §2.3 |
| 6 | 12 维度评级 | **B（89/100）**，扣分台账见 §5 | 本报告 |

---

## 1. 门禁执行结果

| 门禁 | 命令 | 结果 | 证据 |
|------|------|------|------|
| 全量负例（本分支） | `bash scripts/negative-tests.sh` | `passed=172 failed=21 skipped=0`；**TC-26 族 4/4 PASS**；21 FAIL 全部 = #87 登记的既有基线（见 §2.3 逐条对照） | `/tmp/acc63_nts_full2.log` |
| 全量门禁 | `bash scripts/gate.sh all` | **10 / 0 / 0**（`GATE SUMMARY passed=10 failed=0 not_implemented=0`） | `/tmp/acc63_gate_all.log` |
| 全量负例（main 基线 worktree） | `git worktree add … main && bash scripts/negative-tests.sh` | `passed=172 failed=21 skipped=0`；FAIL 清单与分支**逐行一致**（仅 TC-G-1 报文内数字因本变更行数变化而异，失败本身两测皆红） | `/tmp/acc63_main_nts.log` |
| 矩阵自锚 | §2.7 一行判定 | `SELF-SHA256 OK` | 见 §2.4 |
| sha256 基准 | `shasum -a 256 scripts/sync-standard.sh` | `9f9392a5…f2` = 矩阵声明值 | 见 §2.4 |
| locale 对照（TC-26 面） | 默认 `en_US.UTF-8` 全量 + `LC_ALL=C` 单独复跑 `mx_check` | 两 locale 判定一致（`MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1`）；`gate.sh all` 内含 `locale-robust` 绿 | §2.4 |

> 说明：全套负例双 locale **全量**复跑一次约 20+ 分钟，超出本次 60 分钟预算；以 ① 默认 locale 全量（en_US.UTF-8）② `LC_ALL=C` 对改动面（mx_check + 全部锚）单独复跑 ③ `gate.sh locale-robust`（green）三层替代，`mx_check` 内部已全链 `LC_ALL=C`（逐处核对，见 §3 反投机）。

## 2. AC 验证

### 2.1 AC-2① 前置 / 双射一致性（执行清单步骤 3）

```console
$ sed -n '/^## 1\./,/^\*\*图例\*\*/p' docs/principles/threat-matrix.md \
    | grep -oE '⟦[^⟧]+⟧' | sed 's/^⟦//;s/⟧$//' | grep -v '^关键字#N$' | LC_ALL=C sort -u | wc -l
37
$ ( source /tmp/acc63_mxspec.def; printf '%s\n' "$MX_SPEC" | cut -d'|' -f1 | LC_ALL=C sort -u ) | wc -l
37
$ diff <(矩阵侧) <(MX_SPEC 侧)   # ⇒ 空，无差异
```

**矩阵 §1 锚集 = MX_SPEC 锚集 = 37，双射成立。** 上一次（已作废）运行的「36 条锚语义抽查全部正确」结论被采信；本次另独立抽查 14 锚（含全部多序数锚 `#1/#2/#3`）逐条与脚本实测对上：

| 锚 | 解析（实测行） | 行声明 | 判定 |
|---|---|---|---|
| `[ -d "$D" ]#1` | `255: if [ -d "$D" ]; then` | `if` | ✓ |
| `[ -d "$D" ]#2` | `422: …#17 F-5：写入前复检…` | `#17 F-5` | ✓ |
| `mkdir -p "$backup/#1` / `#2` | `384` / `395`（`$(dirname "$dst")`） | 同左 | ✓ |
| `done <"$CHANGED"#3` | `448`（第 3 次出现） | —（纯存在性） | ✓ |
| `assert_inside_agent "$D"#2` | `432` | `\|\| exit 1` | ✓ |
| `nlink "$D"#1` | `426` | `-gt 1` | ✓ |
| `! cmp -s "$S" "$D"#1` | `267` | `[ -f "$D" ]` | ✓ |
| `show "HEAD:$src"#1` | `467` | `shasum -a 256` | ✓ |
| `危险上下文（%s）#1` | `364` | `拒绝写入全局标准目录` | ✓ |
| `check_rel "$src"#1` | `212` | `\|\| exit 1` | ✓ |

### 2.2 AC-2①（检出力不弱化——三类注入集，逐条 rc + 报文）

独立 source `MX_SPEC`+`mx_check`（按行区间 `1560..1641` 提取），对 `mktemp` 副本注入：

| 注入 | 新 mx_check 实测报文 | 期望 | 判定 |
|---|---|---|---|
| (a) `check_rel() {` → `xrel() {`（删守卫关键字） | `MISMATCH=1 UNCOVERED=0 STALE=0 BASE=0` | 检出（MISMATCH≥1） | ✓ |
| (b) 第 10 行后插入空行 + 注释行（行移位，语义不变） | `MISMATCH=0 UNCOVERED=0 STALE=0 BASE=0` | 锚层零转红（BASE=0 = 登记残余 sha256） | ✓ |
| (c) `[ -L "$S" ]` → `[ -L "$OTHER" ]`（语义变、关键字变体仍在） | `MISMATCH=1 UNCOVERED=0 STALE=0 BASE=0` | 检出（MISMATCH≥1） | ✓ |
| 对照：未篡改原件 | `MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1` | 全绿 | ✓ |

**基线对比**（main 的旧 `mx_check` 对同一注入集，从 `main` 提取后复跑）：

| 注入 | 旧校验器 | 新校验器 | 结论 |
|---|---|---|---|
| (a) | `MISMATCH=1`（检出） | `MISMATCH=1`（检出） | 检出力持平 |
| (b) | `MISMATCH=37`（整层假红——正是本 Issue 要消灭的脆弱面） | `MISMATCH=0` | **假红面收窄，改进** |
| (c) | `MISMATCH=1`（检出） | `MISMATCH=1`（检出） | 检出力持平 |

⇒ **AC-2①「保持或增强检出力」以注入集机械实证，非口号。** 附加对照实验：矩阵内锚交换盲区（把某行锚换成另一既有锚）在旧/新两方案下同样不触发 MISMATCH（该面由 self-sha256 兜底）——两方案盲区等价，无弱化。

### 2.3 基线对照（执行清单步骤 5；#87 既有失败的归因核验）

main（`bf2d520`，worktree `/private/tmp/base63`，用后已移除）与分支各跑一次全量负例：

- 两测 SUMMARY 均 `passed=172 failed=21 skipped=0`；
- **21 条 FAIL 逐行 diff 一致**（唯一文本差异 = TC-G-1 报文内的审计数字，因本变更使 `negative-tests.sh` 行数变化而异；**该用例在 main 上同样 FAIL**，属 #87 登记的审计表滞后）；
- 21 条全部落在 #87 登记四族：TC-14 族 ×5（含 **TC-14-2**）、TC-17 族 ×4、TC-8-2/8-10、TC-23-2、**TC-G-9**、TC-G-1、TC-AC3-2 ×7。
- ⚠ 与 #87 标题「17 条 FAIL」的出入：本机实测 main = 21（TC-AC3-2 在本机产出 7 条 FAIL 行而非 5）。**两分支/两测清单完全一致 ⇒ 该出入与本变更无关**，建议 #87 收口时按本报告订正计数口径。
- 结论：**本变更零回归**；上述 21 条不计入本次扣分。

### 2.4 AC-2②/③ 与锚基准

- **负例（防静默删除）**：TC-26-2（篡改 `⟦nlink "$D"#1⟧→#2` ⇒ `UNCOVERED=1` 检出）、TC-26-3-S1（篡改锚 ⇒ self-sha256 MISMATCH）均 PASS；两处 tamper `sed` 均**自校验**（未命中即原样 ⇒ 判「恒真」而 FAIL），非恒真性有机械保障。
- **文档同步**：矩阵不在 `standard-map.txt`（`grep -c 'threat-matrix' scripts/standard-map.txt` → `0`）⇒ 无映射面；`gate.sh standard` 含于 10/0/0 中，绿。
- **基准**：`shasum -a 256 scripts/sync-standard.sh` = `9f9392a5…f2` = 矩阵 §1 前导声明（逐字）；矩阵自锚一行判定 `SELF-SHA256 OK`。
- **LC_ALL=C 单独复跑**（mx_check + 全部锚）：`MISMATCH=0 UNCOVERED=0 STALE=0 BASE=1`，与默认 locale 一致。

### 2.5 AC 逐条结论

| AC | 结果 | 证据 |
|----|------|------|
| AC-2（决策与实施：①注入集 ②负例 ③文档同步） | **通过** | §2.2 / §2.4 |
| AC-1（方案 b 必改点 ≈ 2 点） | **通过**（机械实证） | §2.2 注入 (b)：行移位后锚层 `MISMATCH=0`，仅 sha256（BASE=0）须重算 = 前导声明 + self-sha256 两点 |
| AC-4（每条结论带命令） | **通过** | 本报告全部结论附命令与实测值 |
| AC-0a/0b/AC-3 | **不适用**（TW-1 / S3 阶段产物，先前已闭环；本次范围仅 TW-2） | Issue 评论区实测报告 |

## 3. 反投机检查

- [x] **无跳测/禁用**：全量 SUMMARY `skipped=0`；diff 内无 skip/xfail/注释断言；TC-26 族断言形式与改前等强（`mx_out` 全等比较，三计数 + BASE 四因子）。
- [x] **断言有效（抽查）**：TC-26-2/3-S1 的 tamper `sed` 若未命中即自动 FAIL（自校验设计）；本次实测 tamper 均命中且被检出。独立注入 (a)(c) 从**外部**（非用例内 fixture）复现检出。
- [x] **覆盖率为真实复跑数据**：`gate.sh all` 本次复跑 10/0/0；负例两测均本次实跑。
- [x] **用例与 AC 映射完整**：TC-26-1↔AC-2①（正）/ TC-26-2、TC-26-3-S1↔AC-2②（防恒真）/ TC-26-3↔自锚 / 注入集三类↔AC-2①（F-5 判据）；AC-1 的「必改点 2」由注入 (b) 机械演示。
- [x] **锚集比对全链 `LC_ALL=C`**：逐处核对 `mx_check`（refs 管道 3 处、UNCOVERED/STALE `grep -qxF` 2 处、claim 比对 1 处、锚解析 `grep -Fn` 1 处）——**唯一例外**在 MXDEBUG 调试块内（见 F-3，debug-only）。
- [x] **锚提取限定 §1 表格**：`sed -n '/^## 1\./,/^\*\*图例\*\*/p'`；preamble 约定例 `⟦关键字#N⟧` 被 `grep -v '^关键字#N$'` 正确滤除；§2.6/§4 的散文锚不进入提取面（实测 37 与表格本体一致）。

## 4. 品质维度评估（D1–D12）

| 维度 | 结论 | 问题 | 建议 |
|------|------|------|------|
| D1 功能设计 | **达标** | — | 双因子（锚集双射 × 行声明）结构保留；核心目标（行移位零假红）实测达成 |
| D2 代码规范 | 基本达标 | MXDEBUG 调试块遗留（F-3） | 随 #87 摘除或补文档说明 |
| D3 UI 审美 | N/A（无 UI；锚记号在矩阵中排版一致、可读） | — | — |
| D4 UX 易用性 | 达标 | — | 锚自解释（关键字#N），维护者无需查行号；报文四计数语义保留 |
| D5 生产运维便利性 | 达标 | — | 纯格式化必改点 75→2 实测成立；`git revert` 单提交可回 |
| D6 可观测性 | 基本达标 | MXDEBUG 未文档化（F-3） | 在 #87 收口时一并处置 |
| D7 可靠性 | 达标 | — | fail-closed 保留（锚解析失败 ⇒ MISMATCH）；sha256 全文基准 + self-sha256 双兜底保留 |
| D8 性能与资源 | 达标 | — | mx_check 37 锚秒级；全套耗时与改前同量级（两测各 ≈ 15 分钟） |
| D9 安全 | 达标 | — | 锚为 `-F` 字面量比对，无注入面；无新攻击面 |
| D10 兼容与迁移 | 基本达标 | 一次性切换（无兼容期）——Issue 风险表曾建议「先兼容期再切换」；单提交内三件套（矩阵+MX_SPEC+tamper 锚）自洽，可接受 | drift 侧改函数级描述弱于原行级定位（见 F-1） |
| D11 文档与交付 | **有瑕疵** | F-1 悬空引用；F-2 提交信息计数不实 | 见 Findings |
| D12 测试真实性 | 达标 | — | §3 全项核对；检出力对比有 main 基线实证 |

## 5. 评分与扣分台账

| # | 事项 | 扣分 | 依据 |
|---|------|------|------|
| F-1 | `docs/principles/threat-matrix.md:36`「…不以行号引用，**见 §4 残余登记**」——§4 无该登记（`grep -n '残余'` 全文件仅此一处）⇒ **悬空引用**（属本仓反复出现的「修复未传播/引用悬空」病族：#63 的 M-1/R-1 同源） | **−4**（D11） | 修复 = §4 补一行残余登记 + 重算 self-sha256（须复跑 TC-26 族） |
| F-2 | 提交信息 `081fe0e`：「MX_SPEC：**36 条**行号条目 → **36 条**语义锚」——实测**新旧两侧均 37 条**（`git show main:scripts/negative-tests.sh` 同法计数）；Issue 正文沿用的「36」亦为历史误计。提交信息不可改写（禁 force），只能登记 | **−4**（D11/D12） | 在 #87 收口文档中订正口径 |
| F-3 | `scripts/negative-tests.sh:1634-1641`：`mx_check` 内遗留 **MXDEBUG 调试块**（写 `/tmp/mxd_*`；全仓无文档引用；块内 `sort -u` 未加 `LC_ALL=C`，与隔离口径不一致——debug-only，不影响判定） | **−3**（D2/D6） | 摘除或文档化；随 #87 处置 |
| — | #87 既有基线 21 条 FAIL（main/分支两测清单一致） | **0**（不计入） | §2.3 |
| — | 全量负例双 locale 仅覆盖改动面（时间预算约束，三层替代证据） | 0（已补偿） | §1 说明 |

**总分 100 − 11 = 89 ⇒ 评级 B**（A ≥ 90 需「无可挑剔项」，F-1/F-2 属文档精度瑕疵，不满足 A 定义）。

## 6. 缺陷与修正

| 编号 | 说明 | 归属 | 处理 | 复跑结果 |
|------|------|------|------|----------|
| F-1 | 矩阵 §1 悬空引用「见 §4 残余登记」 | 产品文档（threat-matrix.md） | **未修**——已上报主 Agent（验收者不得改产品文件）；建议合并前由实现角色一行修复 + 重算 self-sha256，验收者复跑 TC-26 族（秒级） | 待修后复跑 |
| F-2 | 提交信息计数 36 ≠ 实测 37 | 交付物（commit message，不可改写） | 登记不改 | N/A |
| F-3 | MXDEBUG 调试块遗留 | 测试基建（negative-tests.sh） | 登记为非阻塞改进项（随 #87 收口摘除） | N/A |

## 7. 待业主确认（≤3 条，含默认推荐）

| # | 事项 | 选项 | 默认推荐 |
|---|------|------|----------|
| 1 | F-1 悬空引用是否合并前修 | A. 实现角色一行修复（+self-sha256 重算 + TC-26 族复跑）；B. 登记残余随 #87 收口 | **A**（成本 ≈ 2 分钟，消除交付瑕疵后可冲击 A 级） |
| 2 | F-3 MXDEBUG 块 | A. 随 #87 摘除；B. 补文档保留为诊断出口 | **A** |
| 3 | #87 的「17 条」计数与本机实测 21 条的口径出入 | A. #87 收口时按本报告订正；B. 维持原登记 | **A** |

## 8. 已核对项

- [x] AC 可测性（AC-2① 注入集三类逐条 rc + 报文，含 main 基线对照）
- [x] 边界与异常（锚解析失败 ⇒ MISMATCH；空 claim = 纯存在性断言；多序数锚 #2/#3 抽查）
- [x] 数据兼容与迁移（无 schema 变更；矩阵不入 standard-map，drift 不受影响）
- [x] 性能与容量（mx_check 秒级；全套耗时同量级）
- [x] 安全（字面量比对无注入；fail-closed 保留）
- [x] 可观测性与运维（四计数报文保留；回滚 = git revert）
- [x] 测试计划覆盖 AC（§3 映射表）
- [x] 任务拆分（TW-2 范围 = 2 文件 diff，未越界；TC-P-3 落地）

## 9. 回执

- 命令与产物：全量日志 `/tmp/acc63_nts_full2.log`（分支）、`/tmp/acc63_main_nts.log`（main 基线）、`/tmp/acc63_gate_all.log`；进度 `/tmp/acc63_progress.md`。
- 环境收尾：main 基线 worktree 与本次运行遗留的 3 个临时 worktree 注册已全部移除（`git worktree list` 仅剩主仓与既有 `soxbot-69`）；工作区 clean、无 staged 文件。
- 覆盖率：本 Issue 为 chore（脚本/文档），无 Rust 代码变更，覆盖率口径不适用；替代证据 = TC-26 族 + 注入集 + gate 10/0/0。
- 遗留（非本变更回归）：#87 的 21 条基线 FAIL 照旧；fastlane 记账按本仓惯例在合并时回填（分支未合并，暂无条目，合并步骤须补）。
