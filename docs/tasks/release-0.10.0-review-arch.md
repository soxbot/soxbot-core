# 0.10.0 批次独立评审 —— 架构与红线维度

- 评审范围：`v0.9.0..HEAD`（0.10.0 发布批次，107 commits / 101 files）
- 评审角色：reviewer（只读评审子代理，不改代码、不提交）
- 评审面：红线机械核验 / ADR 与代码一致性 / 架构偏离迹象 / 测试可信度抽查
- 评审时点：HEAD = `255320bd`
- **结论：可合并（无 blocker；4 项非阻塞备忘见 §5）**
- **未决 finding 数：4（均为非阻塞 / 备忘级）**

---

## 1. 红线机械核验

| 规则 | 核验方式 | 结果 |
| --- | --- | --- |
| **R1** 仓库内不得存在 `.github/workflows/` | `search_glob .github/workflows/**` 无匹配；`fs_list .github/` 仅见 `ISSUE_TEMPLATE/` 与 `pull_request_template.md` | **通过**（不存在 workflows 目录） |
| **R2** 本批 commit 不得有 Co-authored-by | 全仓库文本检索 `Co-authored-by` 无匹配（强于仅看 `git log` 消息面）；`git log v0.9.0..HEAD` 抽查提交均以 `liangbo-odn <liangbo@onedotnet.com>` 单一身份提交 | **通过** |
| **R4** 发布门 Release Note 必须存在 | `docs/tasks/release-0.10.0.md` 存在，10185 字节，§1 批次范围 / §2 防漂移全量门禁（passed=11 failed=0）/ §3 发布门结果（passed=5 failed=0 not_implemented=0 manual=1）均已实填 | **通过** |

补充事实：
- `Cargo.toml` 的 `workspace.package.version` 当前仍为 **`0.9.0`** —— 与 Release Note 头部「待抬升 0.9.0 → 0.10.0」一致，属**发布门动作项**（§7 清单第 4 项），非评审 blocker；但 tag `v0.10.0` 之前必须完成（否则构建产物版本与 Release Note 不符）。
- `release-0.10.0.md` §4 独立评审 / §5 评级 / §7 发布动作清单仍为待填充态 —— 符合「评审先行、动作后置」的时点顺序。

---

## 2. ADR 与代码一致性（抽查 3 条）

### 2.1 ADR-057（profile/fallback + models sync）

- **事实依据**：`crates/core/src/provider/profile.rs` 存在 `ModelProfile { provider, model, temperature, max_tokens, fallback }` 与 `ProfileTable::new()`（校验：自引用 / 成环 / 未知引用 ⇒ fail-loud，`ProfileError` 五变体），`crates/core/src/provider/sync.rs` 存在（`models sync` 候选片段）。
- **与 ADR 一致点**：ADR 明言「`profiles` 表为声明层、**本切片未启用加载接线**」；全仓检索 `ProfileTable::new` / `profiles` 的调用点**仅落在 profile.rs 自身（含其单测）**，即确无运行时装配接线 —— 与 ADR 表述逐字相符，没有「文档说声明层、代码偷偷接线」的漂移。
- **结论：一致**。

### 2.2 ADR-060（Lane C 按档位给选项，取代 ADR-052/059 相关决定）

- **事实依据**：
  - 档位单一真源 `ApprovalStack::lane_c_confirms_in` 存在于 `crates/core/src/tools/approval.rs:1098`，并被生产路径（`approval.rs:1070`）与档位全覆盖测试（`approval.rs:1611/1624`）引用；
  - 会话级短路收口 `ApprovalBridge::decide_lane_c_aware` 存在于 `crates/cli/src/tui_session.rs:1275`，生产装配点 `crates/cli/src/main.rs:1989`；
  - 配置键 `approval.laneCConfirm` 在代码中**已完全消失**（全仓检索仅命中文档 `adr-052/059/060` 与 README 索引，无任何 `crates/` 命中）；残留键告警走 `RuntimeWarning::ConfigRemovedKey`（`crates/runtime/src/error.rs:957`、`crates/runtime/src/config.rs:1245` 触发、`config.rs:1893/1907` 测试覆盖）；
  - 留痕：`ApprovalRequest::note` 字段（`approval.rs:206`）、`LaneCReleasedRecord`（`approval.rs:1021`）、`released()`（`approval.rs:1088`）、`contract_lines()`（`approval.rs:1124`）均在位；
  - 判据 `is_lane_c` 用 `blast_radius::is_lane_c(&self.text)` 重判命令串（`approval.rs:246`→`blast_radius.rs:627`），**不**解析中文文案 —— 与 ADR §6 表述一致；
  - 验收证据表列出的 13 个测试名逐个核对全部存在于代码（`t221_*` / `t206_ac1_lane_c_denied_in_all_modes` / `approval_bridge_lane_c_bypasses_session_short_circuit` / `auto_mode_and_strict_bridge_lane_c_prompts`），无「测试名在 ADR 有、代码无」的空头验收证据。
- **结论：一致**。

### 2.3 ADR-058 两处事实订正

- **事实依据**：`docs/design/decisions/adr-058-shell-tui-lang-test-lock.md` 内含两处显式「订正（2026-12-13）」段落 —— ① 根因②初稿描述被推翻（改为「作答键被答案门提前放行」，并指明 #215 跟踪）；② §设计决策 2 的 6/20→11/20 实测数据声明「受 CPU 抢占污染，已撤回」。
- **与代码一致点**：订正后的机制表述与 `crates/cli/src/tui_session.rs` 的 `#215` 修复（`995627e4` / `a5056742`）及 `crates/shell-tui/src/strs.rs:114` 的 `test_lock_lang` 锁形态相符。
- **结论：一致**（订正留痕自洽，未见「改了文档没改结论」的残留矛盾）。

---

## 3. 架构偏离检查

| 检查面 | 事实依据 | 判定 |
| --- | --- | --- |
| 新 crate | `crates/` 目录仍为 `host / shell-tui / core / protocol / runtime / cli` 六个，与 `Cargo.toml` 依赖白名单注释一致 | **无偏离** |
| `core` 反向依赖 cli/runtime | `crates/core/Cargo.toml` 依赖面 = `host / protocol` + 外部库（既有清单）；`search_grep soxbot_cli\|soxbot_runtime` 在 `crates/core` 下**零命中** | **无偏离** |
| 新进程级全局状态 | `tui_viewer.rs` 全文无 `static / thread_local / OnceLock / unsafe`；新增的 bg 资源守卫用**实例字段** `Mutex<...>`（`bg_registry.rs:272-293`）而非全局；本批未见新增 `static`。既有全局（`tui_style::LANG`、`ACTIVE_PRICE_SERVICE`）均为先前批次遗留 | **无偏离** |
| 逻辑塞进 TUI 主循环 | S5 viewer 的分页/搜索/渲染从主循环抽到 `crates/cli/src/tui_viewer.rs`，主循环只调用 `submit_query_or_report`（`tui_session.rs:7031`）与 `render_lines`（`tui_session.rs:11584`）；两方法自带单测 | **无偏离（正向：可测性重构）** |
| `#[path]` 子模块声明方式 | `tui_session.rs:22-23`：`#[path = "tui_viewer.rs"] mod tui_viewer;` | **合理，见下** |

对 `#[path]` 的判定依据：

1. **可达性正确**：`tui_session.rs` 是文件模块，若写 `mod tui_viewer;` 编译器会去找 `src/tui_session/tui_viewer.rs`；用 `#[path]` 把实现文件平铺在 `src/` 同级、又**不**暴露为 `lib.rs` 的 `pub mod`，正是作者意图（doc 注释 `tui_session.rs:18-21` 已写明「不 进 lib.rs 的 pub 面」）。
2. **有同仓先例**：`crates/core/src/agent/mod.rs:33` 的 `#[path = "loop.rs"]` 同形（`loop.rs` 也是只供该模块使用的私有实现）。
3. **无公共 API 面扩散**：`lib.rs` 未新增 `pub mod tui_viewer`，`soxbot_cli::tui_viewer` 不可达，契约面零变化（ADR-058 判例的同类要求被自动满足）。
4. 非阻塞备忘：`#[path]` 属不常见写法，若未来 `tui_viewer` 需要被 `tui_session` 之外引用，应改回 `pub mod` 并把文件挪正；当前 doc 注释已把理由写清，**不需要改动**。

---

## 4. 测试可信度抽查（2 处）

### 4.1 `crates/core/src/capabilities.rs` 的 `audit_one` 抽取（正面判例）

- **事实依据**：`cbb365b5` 把 `audit()` 内核抽成 `pub fn audit_one(c, prior, index, out) -> bool`（`capabilities.rs:357`），`audit()` 自身改为循环调用（`:349`）；新增 `mod audit_one_tests`（`:593`）**直接调 `audit_one` 打真实违规分支**，不复刻逻辑。
- **对照历史教训**：历史事故是「测试复刻一份 audit 逻辑」，本次恰是该教训的**整改落地**——测试与生产共用同一函数。
- **扣分点（非阻塞）**：`duplicate_id_reports` / `empty_selftest_reports` / `human_only_with_tool_reports` / `missing_slash_reports` / `missing_tool_non_auto_reports` 五条只断言 `!out.is_empty()`（或 `out.iter().any(|s| s.contains("probe"))`），**未校验命中的是哪一条违规**。若后续误删一个分支而另一分支同时触发（如 `base()` 的夹具字段变动），测试仍会绿。建议收紧为按 Key 渲染串或消息差异断言（判据可参考同文件 `auto_triggered_with_wrong_evidence_reports` 的 `contains("JournalTail")` 写法）。

### 4.2 `crates/core/src/tasks/store.rs` 新增 10 条单测

- **事实依据**：`cbb365b5` 新增 `mod tests`（`tasks/store.rs` 追加 203 行），直接打 `TaskStore::create / load_all / load / set_status / anchor / unanchor / set_body` 真实方法，用临时目录落盘验证（不 mock 存储层）。
- **质量点**：`anchor_rules_and_idempotence` 覆盖双规则 + 幂等 + 解锚后重锚，`read_counter_corrupt_fails_closed` 覆盖损坏计数器 fail-closed —— 均打真实代码路径，非复刻。
- **扣分点（非阻塞）**：`load_rejects_invalid_id_and_id_mismatch` 的断言为 `format!("{err:?}").contains("id") || err.reason_in(Lang::Zh).len() > 0` —— 右臂（任意错误渲染出的 reason 非空）几乎恒真，使该断言退化为「有错误即可」，无法区分「id 不符」与「io 错误」等其它失败。建议改为对具体错误变体/错因关键词做断言（`assert!(matches!(err, ...))` 或检查 `reason` 含 id 字样）。

---

## 5. 发现列表

| # | 严重度 | 定位 | 事实依据 | 建议 |
| --- | --- | --- | --- | --- |
| F-1 | 非阻塞（备忘，发布动作项） | `Cargo.toml:18`（`version = "0.9.0"`） | Release Note 标注版本待抬升，tag 前未抬升会使产物版本与 Note 不符 | 打 tag 前把 `workspace.package.version` 抬到 `0.10.0` 并同步 `Cargo.lock`（§7 清单第 4 项） |
| F-2 | 非阻塞（测试强度） | `crates/core/src/capabilities.rs:630,637,647,657,667`（5 条 `audit_one` 测试） | 5 条 `audit_one` 测试仅断言 `!out.is_empty()`，无法区分命中哪条违规分支 | 按违规类型渲染串/关键片段收紧断言（同文件 `auto_triggered_with_wrong_evidence_reports` 有现成写法） |
| F-3 | 非阻塞（测试强度） | `crates/core/src/tasks/store.rs:327`（`load_rejects_invalid_id_and_id_mismatch` 断言） | `\|\| err.reason_in(...).len() > 0` 右臂恒真，断言退化 | 改为对具体错误变体或 `reason` 关键词断言 |
| F-4 | 非阻塞（流程/文档） | `docs/tasks/release-0.10.0.md` §3 MANUAL 行 / §4 | §3 登记的评审产出文件名为 `release-0.10.0-review.md`，与本次维度评审产出 `release-0.10.0-review-arch.md` 不是同一文件 | 发布门收口时在 §4 汇总两份评审（安全维度 + 架构红线维度）的结论与未决 finding 数，避免「§4 待填充」遗留 |

无 blocker。红线 R1/R2/R4 全部通过；三条 ADR 抽查均与代码一致；无新 crate / 新全局状态 / core 反向依赖；两处新测试均打在真实代码上（方向正确），仅断言强度有两处偏弱的备忘。

---

## 6. 结论

**可合并 / 可进入发布门收口**（0 blocker，4 项非阻塞备忘）。

- 红线：R1 通过（无 `.github/workflows/`）、R2 通过（无 Co-authored-by）、R4 通过（`docs/tasks/release-0.10.0.md` 已按模板实填）。
- 架构：本批无偏离既有架构的迹象；`#[path] mod tui_viewer` 属合理且带注释与先例的私有子模块声明；`core` 未反向依赖 cli/runtime。
- 测试可信度：`audit_one` 抽取是历史教训（复刻逻辑）的正面整改，两次抽查均打到真实代码；仅 F-2/F-3 两处断言强度值得后续收紧。
- **未决 finding 数：4（均非阻塞）。**
