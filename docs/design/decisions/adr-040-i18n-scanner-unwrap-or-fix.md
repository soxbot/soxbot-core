# ADR-040: i18n 扫描判据修正——`unwrap_or*` 系移出诊断豁免名单

- 状态: Accepted（2026-11-03，Epic #169 T6-2.0）
- 关联: ADR-037（文案表形态）、ADR-039（shell-tui 文案目录）、Issue #169 §4.4、`scripts/check-i18n-hardcoded.py`

## 背景与发现

T6-2 侦查阶段，对 `tui_session.rs::status_snapshot` 做逐点核对时发现：992 行
`out.push_str(&format!("角色：{}\n", role.unwrap_or("（无）")));` 含两处用户面文案，
却不在扫描命中内。归因复现：扫描器 `DIAG_NAMES`（诊断面豁免名单）把
`unwrap_or` / `unwrap_or_else` / `unwrap_or_default` / `unwrap_or_insert` 误列为诊断发射器。

**定性**：`unwrap_or*` 系是**取值回退方法**，不是诊断面——其实参是正常业务数据流
（用户可见的缺省值、fallback 文案），把整行豁免会让这类文案漏出棘轮。
与 `panic!`/`assert!`/`expect`（面向开发者、翻译妨碍 grep 排障）性质不同。

## 全仓影响量化

按修复后判据重扫全仓，误豁免面共 11 处：

| 落点 | 定性 | 处置 |
| --- | --- | --- |
| `cli/pi_theme.rs:381/382` | 真诊断面（`unwrap_or_else(\|e\| panic!(…))`，内层 panic 兜底） | 代码不动，删 unwrap_or 系后仍被 `panic!` 正确豁免 |
| `cli/tui_session.rs` 4 行（992/2293/4070/5298） | 用户面文案漏计 | 归 T6-2 各批迁移（本批先入计基线） |
| `core/tools/git_tool.rs:188` | payload 面（`ToolErrorKind::GitFailed.detail` 随 serde 走，T5 判例恒 zh） | 新键 `TlGitNoStderr` + `.get(Lang::Zh)` |
| `core/tools/decode.rs:216/218` | 呈现面（`DecodeError::message(lang)` 内手工三语 match） | 新键 `DecUnnamedPath` 三语 + `.get(lang)` |
| `runtime/installer.rs:477` | 恒 zh 判例函数（`doc_fixed_zh` 同函数） | 新键 `RtInstNoModels` + `.get(Lang::Zh)` |

## 决策

1. `DIAG_NAMES` 移除 `unwrap_or` / `unwrap_or_else` / `unwrap_or_default` / `unwrap_or_insert`；
   保留 `unwrap_err`（真诊断面：断言 Err 形态）并补登（此前漏登、按现状生效）；
2. 上述 4 处非 cli 落点随本批迁入 `core::i18n` 文案表（zh 面逐字节不变）；
3. 基线按「漏计修正」口径 **246 → 250**（+4 = tui_session 漏计文案入面），
   属**上调而非放宽**：246 基线掩盖了 4 行真实生产面，250 才是诚实底数；
   T6-2 各批迁移完成后将随总棘轮归零；
4. self-test 豁免面守卫（消费者文件仍计入）全部通过；工具有效性自证通过。

## 后果

- 正面：棘轮口径诚实；`unwrap_or` 链上的缺省文案今后必入面；
- 风险与缓解：pi_theme 两处依赖内层 `panic!` 兜底豁免——若未来把 panic 改为非诊断
  路径会入面，届时按文案表迁移即可（守卫自动抓）；
- 记账：`docs/tasks/fastlane.md` T6-2.0 条目。
