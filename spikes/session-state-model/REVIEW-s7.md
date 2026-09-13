# S7 评审报告（Issue #6 · T0b 会话状态内存模型 ADR · 变更集 9ce8a42..88471ad）

- 评审人：`pr-reviewer`（glm-5.3）
- 评审对象：**变更集** `9ce8a42..HEAD`（15 个提交，30 文件，+7894/−14）——**无 PR，已直接落 main**（已知流程偏离，见 §5 风险评估）
- 洁净基线：HEAD `88471ad318f4ee5d92eb8bbc602949e306a93d8c`；版本口径 `0.1.0-dev-88471ad`
- 结论：**需修改（0 blocker / 3 major / 1 minor / 2 nit）**——S8 前必须清零全部 major

---

## 1. 洁净基线

```text
$ git rev-parse HEAD
88471ad318f4ee5d92eb8bbc602949e306a93d8c
$ git status --short
（无输出 ⇒ 工作区干净；评审全程三次复查均干净，未遭遇回合外格式化弄脏）
$ git log --oneline 9ce8a42..HEAD | wc -l
15
$ git diff --stat 9ce8a42..HEAD | tail -1
30 files changed, 7894 insertions(+), 14 deletions(-)
```

## 2. 红线合规（机械核验）

### R1（禁止 CI / `.github/workflows/`）

```text
$ find .github -type f
.github/pull_request_template.md
.github/ISSUE_TEMPLATE/epic.md
.github/ISSUE_TEMPLATE/bug.md
.github/ISSUE_TEMPLATE/config.yml
.github/ISSUE_TEMPLATE/feature.md
（无 workflows/ 目录 ⇒ 合规）
$ git diff 9ce8a42..HEAD --name-only | grep -Ei 'workflows|\.gitlab-ci|\.travis|jenkins|circleci|azure-pipelines|bitbucket-pipelines|\.drone|cloudbuild|buildkite'
（无输出，exit=1 ⇒ 变更集未引入任何 CI 配置 ⇒ 合规）
```

### R2（身份 + 禁止 co-author）

```text
$ git log 9ce8a42..HEAD --format='%an <%ae> / %cn <%ce>' | sort -u
liangbo-odn <liangbo@onedotnet.com> / liangbo-odn <liangbo@onedotnet.com>
（15 提交的作者与提交者唯一且正确）
$ git log 9ce8a42..HEAD --format='%b' | grep -i co-authored
（无输出，exit=1 ⇒ 无 Co-authored-by ⇒ 合规）
```

### 密钥 / 令牌 / 凭据 / 路径个人信息

```text
$ git diff 9ce8a42..HEAD | grep -nEi '(api[_-]?key|secret|token|password|passwd|credential|private[_-]?key|BEGIN (RSA|OPENSSH|EC) PRIVATE)'
（无输出 ⇒ 无密钥类内容）
$ git grep -n '/Users/' -- spikes docs  （跟踪文件）
（无输出；`/Users/liangbo` 仅出现在未跟踪的 target/ 构建产物中，git ls-files 不含 target ⇒ 合规）
```

## 3. 独立复跑（不采信任何自报）

| 门禁 | 命令 | 结果 |
| ------ | ------ | ------ |
| 单测 top1 | `cargo test`（top1） | ✅ exit=0：lib 10 + s1 3 + s2 2 + s3 2 + s4 1 = **18 用例 0 failed 0 ignored**（与 EVIDENCE/验收报告一致） |
| 单测 top2 | `cargo test`（top2） | ✅ exit=0：lib 15 + s1 3 + s2 2 + s3 2 + s4 1 = **23 用例 0 failed 0 ignored** |
| clippy 加强版 ×2 | `cargo clippy --all-targets -- -D clippy::await_holding_lock -D warnings`（top1/top2） | ✅ 均 exit=0、**零告警**（lint 名带 `clippy::` 前缀，规避 macOS 假失败坑） |
| unsafe | `grep -rnw 'unsafe' top1/src top2/src` | ✅ 无输出（exit=1）；`lib.rs:1` 双双 `#![forbid(unsafe_code)]` + Cargo.toml `[lints.rust]` 双重声明 |
| 内部可变性 | `grep -rnE 'Rc<\|RefCell<\|Cell<\|Mutex<\|RwLock<' top1/src top2/src` | ✅ 无输出（exit=1） |
| 依赖 | `grep 'name = ' top{1,2}/Cargo.lock` | ✅ 各仅 3 包：spike 自身 + `tokio 1.53.1` + `pin-project-lite`（tokio 传递依赖）；`default-features = false, features = ["rt","rt-multi-thread","sync"]`——**未启 `time`/`net`**，与 ADR 不变量 5/7 一致 |
| workspace 隔离 | `cargo metadata --no-deps`（根） | ✅ packages = 6 个正式 crate，**spikes 未混入**；根 Cargo.toml 在变更集中零改动 |
| 评分算式复算 | 手工复核阶段一表 8 行 + S6 分歧格两口径 | ✅ A/A′=30、C=27、B=26、G=24、F=23、D/E=19 逐行自洽；LOC 口径 A′=26 > A=24（6+6+4+4+4+0+2 / 6+6+4+2+4+0+2）；F7 勘误（27→28）已落实（§5.2、备选一览、裁定表旁注三处一致） |

篡改拒绝实测（抽查 `scenario3_rejects_tampered_or_malformed_sources`，两原型同构）：(a) 行/事件不一致 → `Err(Persist)`；(c) 坏 JSON → `is_err()`；(d) ordinal 不连续 → 拒绝；(e) 非数组/缺字段 → 拒绝；(f) 非法 key 前缀 → 拒绝；(g) A′ 特有 key 形状不一致 → 拒绝。**7 类（≥登记的 6 类）全部为真实断言，无空断言/注释断言**；A14 式弱化扫描（`#[ignore]`、`unwrap_or(true)`）由 T0b-5 已覆盖，本轮抽查未发现反例。SQL 构造经 `sql_str`（单引号加倍，SQLite 正确转义，含 `it's` 单测）+ 静态 DDL，标识符全部代码内定值，无注入面；路径拼接仅 `CARGO_MANIFEST_DIR + 固定名`，无穿越。

## 4. Findings

| # | 严重度 | 位置 | 问题 | 证据 | 建议 |
| --- | -------- | ------ | ------ | ------ | ------ |
| M1 | **major** | `docs/design/decisions/adr-015-*.md`「接口契约」/ `spikes/session-state-model/drafts.md` | **接口契约未收录「关闭会话」**。Issue §3 AC-5 清单第 1 项 = 「创建 / **载入 / 关闭**会话」，且两原型**均已实现** `pub fn close(&mut self, SessionId) -> bool`（top1 `lib.rs:246`、top2 `lib.rs:367`，注释自称「操作 1：关闭会话」）——但 ADR 接口契约表（6 项）与 drafts.md 的 6 签名清单**均无 `close`**。AC-5 明文「必须逐项在**接口草案**中出现」；T3 作者按 ADR 契约落地会漏掉槽位回收/generation 失效语义 | `grep -n "close\|关闭" adr-015`：仅命中「tokio 关闭 time feature」；原型代码 `close()` 存在且被单测覆盖（`aborted_slot_reuse_*`） | ADR 接口契约补第 7 行 `close`（`(&mut self, SessionId) -> bool`，槽位回收 + generation 递增 ⇒ 陈旧句柄失效），与原型实现对齐 |
| M2 | **major** | 同上 + 两原型 src | **恢复「含 interrupted 状态」全链缺失**。Issue §3 AC-5 清单第 4 项 = 「从持久化恢复（**含 `interrupted` 状态**）」；`grep -rn interrupted` 在 ADR-015、drafts.md、top1/src、top2/src **均无匹配**——既未实现、也未登记到「待验证/后置」，属 AC 子要求被静默丢弃 | `grep -rn interrupted docs/design/decisions/adr-015-*.md spikes/session-state-model/{drafts.md,top1/src,top2/src}` → 无输出 | 在 ADR「待验证/后置」显式登记（会话 interrupted 状态的表示与恢复语义 → T3），或补最小契约（如 `SlotStatus` 持久化映射）；不得无记录缺席 |
| M3 | **major** | `docs/tasks/issue-6.md` §1/§3/状态头 | **本地唯一真相失真（R5）**：T0b-2、T0b-4 仍标 **blocked**，AC-4/AC-5 仍标 **todo**，状态头仍写「F1 必修项待主 Agent 修正 ADR 后复核；之后 S7」——而 ADR-015 已落地并被验收（61c3953）、F1/F2/F3/F5/F7 已闭环（ba7f169..170e095，含验收方「S7 放行 GO」）、S7 本评审已在执行。522b05f 曾更新该文件却未同步状态列 | 对照该文件 §3 任务表（T0b-4「blocked」）与 `git log --oneline -- docs/design/decisions/adr-015-*`（已 5 次修订） | S8 前全面刷新 §1 AC 表 / §3 任务表 / §4 映射表 / 状态头至真实状态；本案项目对「状态失实」有 −10 先例，不应复发 |
| m1 | minor | ADR「接口契约」#5 /「后果·正面」 | **`view` 复杂度未标注口径**：ADR 称「view 廉价」，但 A′ 的继承历史读路径 `History::get` 为 **O(块数) = O(n/64)**（`history.rs:122` 代码注释已如实标注）；REVIEW-t0b5 §7.4 称「已在 ADR『待验证』登记」不确切——ADR 仅登记「分页策略未定」，未登记该复杂度本身 | `grep -n "O(块数)" top2/src/history.rs` → `122: /// 取第 index 条（0 起）。O(块数)。`；ADR 待验证节无对应行 | ADR 接口契约 #5 补注「活动消息 O(1)；继承历史 O(块数)，分页/缓存策略 → M1b」，消除「view 廉价」的过度概括 |
| n1 | nit | REVIEW-t0b5 §6 | 延后项确认（评审方已同意延后、非本轮新发现，S8 归档前收尾）：**F4**（EVIDENCE §2.5 LOC 为重排前旧值 1619/2029 vs 现值 1925/2392）、**F6**（`tests/util` `#![allow(dead_code)]` 掩盖未使用的 `run_sqlite_available`）、**F8**（备选一览 A′=30 未标口径脚注）、**F9**（差距 ≤2 条款触发未显式声明） | REVIEW-t0b5 §6 缺陷表与 §5「延后确认」 | 按 REVIEW-t0b5 建议逐项收尾 |
| n2 | nit | `tests/util/mod.rs` `sqlite3_bin()` | 测试工具允许 `SQLITE3_BIN` 覆盖为任意可执行文件（env 注入执行）。spike + 测试专用可接受；**T3 正式实现不得沿用该模式** | `std::env::var("SQLITE3_BIN").unwrap_or_else(\|_\| "sqlite3".to_string())` → `Command::new(...)` | 无需改动 spike；T3 实现时使用绑定参数的 SQL 接口（rusqlite 等）而非 CLI 拼接 |

**自旋预算判定（重点 3 的专项结论）**：`prove_parallel_execution` 的 `SPIN_BUDGET = 200_000_000`（两原型 `scenario4_async.rs:52`）——**测试专用**（仅存在于 tests/，不进 src）、**有界**（每任务独立计数）、**fail-closed**（预算耗尽 ⇒ `max_concurrent < 2` ⇒ `assert!(max_concurrent >= 2)` **失败**，不会静默通过）⇒ 不构成掩盖真实死锁的通道；真实 owner 死锁会使场景④挂起（S5 锚点强制无 sleep/超时，属已知且已登记的取舍，REVIEW-t0b5 §7.3 已登记单核机器理论 flake 风险）。**可接受**。

## 5. 对「无 PR 直接落 main」的风险评估

1. **门禁时序倒置**：S7 的"合并前最后防线"退化为**事后审计**——本轮 3 个 major 在代码已进 main 后才被发现，修复需追加提交（本次修复成本低：2 条是 ADR/文档补写，1 条是状态表刷新，均不触碰产品代码）。
2. **回滚面可控**：变更集只新增 `spikes/`（非 workspace 成员、`publish = false`、可整目录删除）与 docs 文档，根 Cargo.toml 与 crates/ 零改动 ⇒ `git revert`/删除即完全回退，实际风险被"纯增量"特性大幅缓解。
3. **红线核验后置但结果干净**：R1/R2/密钥三项事后核验全部通过（§2），未造成不可逆后果。
4. **建议**：主 Agent 不得再把 S7 对象直接推 main；若因工具链限制无法开 PR，至少应在推送前冻结并完成等效评审留档。本次偏离已由主 Agent 自认，此处仅确认风险量级：**中低**（纯增量 + 事后核验干净），但流程上不可惯例化。

## 6. 八项评审重点逐项结论

1. **红线合规**：✅ R1（无 workflows/CI）、R2（15 提交身份唯一正确、无 co-author）、无密钥/个人信息（§2 原始输出）。
2. **安全**：✅ 无 unsafe（forbid + grep 双重）；SQL 单引号加倍转义正确（SQLite 口径）+ 静态 DDL + 代码内定值标识符，无注入面；路径无穿越；篡改输入 7 类真实拒绝断言。n2 为测试工具模式的预防性提醒。
3. **资源与可靠性**：✅ 自旋预算有界、测试专用、fail-closed（不掩盖死锁）；mpsc 容量 256 有界；ledger 计数器为 thread-local（测试插桩）；History 链按会话增长属模型本性且 fork 恒定成本已由独立探针证实；O(块数) 读路径未在 ADR 标注 → m1。
4. **依赖卫生**：✅ 仅 `tokio`（未启 time/net）+ 其传递依赖 pin-project-lite；Cargo.lock 各 3 包无异常；无未登记新依赖；未触碰根 workspace。
5. **正确性与自洽**：✅ 接口契约 6 项与原型一一对应（验收 D 组 + 本轮抽查）；不变量 7 条一致（不变量 6 已按 F2 标注 T3 实现项）；S6 分歧格登记消除了一致性矛盾（两口径 A′ 均最高：30>28、26>24），F7 算式勘误三处一致；例外：close/interrupted 契约缺口 → M1/M2。
6. **交付契约**：ADR + 两原型 + EVIDENCE ×2 + 验收报告齐备；AC-1/2/3/4/6 有证据（AC-2/3 本轮独立复跑证实；AC-1 分阶段复算 + 规则 5 处置成立）；**AC-5 部分未满足**（M1/M2）——「失败也必须交付」的兜底（原型丢弃时证据必须落文档）目前无需触发（原型入仓）。Issue §8 Checklist 尚未勾选，待 S8。
7. **流程产物质量**：issue-guide §10.2 可执行（4 条强制动作 + 两个真实失败样例，与 §10.1 第 9 项互补、与 testing-gates 不冲突）；`docs/tasks/issue-6.md` 与实际状态**不同步** → M3。
8. **可维护性**：✅ spike 真不并入 workspace（cargo metadata 证实仅 6 正式 crate）、空 `[workspace]` 表自成根、`publish = false`、删除 `spikes/session-state-model/` 即安全回收；正式 crates 零污染（根 Cargo.toml/Cargo.lock 未出现在变更集）。

## 7. 已核对

- [x] 设计一致性（含 M1/M2 契约缺口）
- [x] 安全（注入/穿越/凭据/unsafe）
- [x] 资源与稳定性（自旋预算专项判定）
- [x] 性能（S4/S7 实测经 T0b-5 独立探针 + 本轮算式复算；m1 读路径口径）
- [x] 可观测性（spike 无运行时产物，证据链 EVIDENCE/REVIEW 完整可复算）
- [x] 配置与回滚（纯增量，删除即回退；无 schema/接口破坏性变更）
- [x] 测试真实性（18/23 用例本轮独立复跑全绿；断言抽查真实；无舞弊——与 T0b-5 结论一致）
- [x] 红线合规（R1/R2/R3/R4/R5/R6/R7 逐项，R5 → M3）

## 8. 总评

**需修改。** 交付物本体（ADR-015 决策链、两原型、证据链）质量过硬：机械门禁独立复跑全绿、评分算式全部自洽、S6 分歧格按规则 5 闭环、反作弊无发现、终选 A′ 在全部有效口径下稳固。但 S8 前必须修复：

1. **M1**：ADR 接口契约补 `close`（原型已实现，契约漏收录）；
2. **M2**：`interrupted` 状态恢复语义——补契约或显式登记后置（当前无任何记录）；
3. **M3**：`docs/tasks/issue-6.md` 状态全面刷新至真实进度（R5）。

三项均为文档/ADR 层面修复，不触碰产品代码与原型源码；修复后只需对本报告 findings 做针对性复核（无需全文重审）。m1 建议随 M1 一并修；n1/n2 留 S8 归档前收尾。
