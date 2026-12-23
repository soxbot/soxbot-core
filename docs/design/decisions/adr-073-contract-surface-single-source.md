# ADR-073：契约面判据收归单一真相源 + `pub use` 重导出面入清单

- **日期**：2026-12-23
- **状态**：已接受
- **关联**：ADR-071 / ADR-072（两次「路径近似盲区」的临时补登记）、ADR-067 / ADR-068（同源判例）、
  `docs/agents/gate-judgment-audit.md`（判定提取面审计表）
- **触发**：轻轨提交（处置 ADR-071 结尾登记的「盲区本身仍在」）

## 背景

ADR-071 与 ADR-072 两次都是同一个痛点：改动落在**不可逆面清单的路径近似盲区**里，
`scripts/classify-change.sh` 给出 `contract_check=0`，只能靠人工识别后补 ADR。
ADR-071 的结尾把这件事如实记为未修：

> 这个盲区本身仍然存在（清单注释自承不得读作已穷尽）。

盲区有两条，本轮都处理：

1. **清单只认 `crates/*/src/lib.rs`**。`pub use` 重导出可以出现在任何 `mod.rs`
   （`pub mod` + `pub use` 组合即对外公开面）。本仓现存 7 个 `mod.rs`，其中 6 个含 `pub use`
   （`agent` / `i18n` / `prompt` / `provider` / `session` / `tasks`）。ADR-071 改的正是
   `prompt/mod.rs` 的重导出、ADR-072 又加一行 —— 两次都靠人记得，不是判据在管。
2. **`check-contract-compat.sh` 私抄了一份契约类清单**（`NEEDS_NOTE_LIST`，5 行），
   而它的文件头注释写的是「不可逆面清单**不在本文件**，唯一真相源是 `classify-change.sh`」。
   注释与实现对不上，且这一份是可独立编辑的副本。

## 关键实证：双份清单会造成 fail-open（不是理论风险）

把 `crates/*/src/**/mod.rs` 只加进 `SENSITIVE_LIST`（不改另一份副本），实测：

```
classify-change.sh  --files crates/core/src/prompt/mod.rs
  ⇒ CLASSIFY DECISION files=1 track=light contract_check=1 ...   sensitive=1

check-contract-compat.sh --files crates/core/src/prompt/mod.rs --no-conformance
  ⇒ [PASS] L1 前置: 未触及不可逆面 ⇒ 契约检查无事可做
  ⇒ CONTRACT COMPAT SUMMARY  passed=1 failed=0 warned=1
```

即：触发器说「必须做契约检查」，检查器说「无事可做，通过」。**契约门被静默跳过**，
方向 fail-open。这正是「同一事实有两个算点、各自测试都绿、接缝处互相抬杠」的教科书形态
（AGENTS.md §7 轻轨 Checklist 第 3 条）。所以本轮**必须先消双份真源**，再改清单内容。

另一处同源分歧（顺带实测发现）：同一组文件经两个入口得到不同 L1 提示——
`--files scripts/classify-change.sh` 报「未触及不可逆面」，而 git 推导入口报「治理类不可逆面」。
成因是 `--files` 路径用 `needs_note`（仅契约类）自己算 `SENS_ANY`，
git 路径取 `classify` 的 `contract_check`（含治理类）。

## 决定

1. **`classify-change.sh` 的清单内建「契约类 / 治理类」二分，仍是唯一真源**：
   - `SENSITIVE_CONTRACT_LIST`：需要同一提交内兼容说明的那半；
   - `SENSITIVE_GOVERN_LIST`：治理面（由 standard / locale-robust / ci-check 覆盖）；
   - `SENSITIVE_LIST="${SENSITIVE_CONTRACT_LIST}${SENSITIVE_GOVERN_LIST}"` 保留合并视图，
     **`--print-sensitive` 输出与拆分前逐行一致**（既有消费者零改动）。
2. **新增 `--print-contract-sensitive`**：只输出契约类子集。
3. **`check-contract-compat.sh` 删掉私抄副本**，改为 `derive_needs_note_list()` 调用上一条派生。
   派生出错或结果为空 ⇒ `rc=2` fail-closed，不假装「无事可做」。
4. **新增 `--sensitive-stdin`**：从 stdin 读文件列表，输出合并敏感判定（任一命中 ⇒ 1）。
   `check-contract-compat.sh` 的 `--files` 入口改用它，使两条入口对同一输入给出同一答案。
5. **清单补 `crates/*/src/mod.rs` 与 `crates/*/src/*/mod.rs`**（两条，而非一条 `**`）。
   理由：bash 3.2 下 `crates/*/src/**/mod.rs` 的 `**` 可跨 `/`（实测命中一级与多级），
   但**不命中** `crates/core/src/mod.rs`（顶层模块文件）——补两条才闭合这个缺口。

## 边界（不声称穷尽）

`src/foo.rs` 里的 `pub use` 仍是公开面，且**仍然漏检**。本仓现存两处：

- `crates/core/src/agent/run.rs:168` `pub use crate::provider::retry::RETRY_BACKOFF;`
- `crates/runtime/src/run.rs:37` `pub use soxbot_core::agent::RunEvent;`

把它们也纳入需要「按内容判」而不是「按路径判」，与清单现有的纯路径形态不同
（清单的匹配目标始终加引号、只看路径字符串，不看文件内容）。**本轮不做**，理由：
按内容扫会让 `is_sensitive` 依赖 git 工作树内容，而 `--files` 入口（self-test 用、
以及 check-contract 的 `--files`）没有内容可读，判据会分叉出两种语义。
该缺口在此登记，不读作已闭合。

> **后续（2026-12-23）**：该缺口已由 **ADR-074** 处置——按 diff 增删行判「行首 `pub use`」，
> `--files` 入口用显式 `--pub-use-files` 喂同一集合，两个入口的判据仍单一。
> 本条保留原文以记录当时的取舍（为什么不能用「把这两个路径加进清单」的办法：
> 那会让 183/200 笔提交被要求写契约说明）。

## 契约影响（L2）

按新判据，`crates/*/src/mod.rs` 与 `crates/*/src/*/mod.rs` 现在**是**契约面 ⇒ 本提交触及
`scripts/classify-change.sh`、`scripts/check-contract-compat.sh`（治理类，不需说明）
加本 ADR（`docs/design/decisions/**`，满足 L2 的「同提交内有说明」要求）。

对外契约面本身**无变化**：无新公开项、无签名变更、无盘上格式变化、无协议改动、
无新 i18n 键、无新错误变体。

## 影响面（如实）

- **`contract_check=1` 的频次上升**。近 200 笔提交中触及任一 `mod.rs` 的有 **100 笔**，
  对照触及 `crates/*/src/lib.rs` 的 87 笔。这是**收紧**：以前这些提交里只有 genuinely
  改 `lib.rs` 的会被要求兼容说明。代价是更多提交需要一句话的 ADR 或同批 `docs/design/decisions/**`
  改动。判定为可接受：`pub use` 改动本身就是公开 API 变化。
- 既有自检：`classify --self-test` 由 11 例增至 **14 例**（新增 ⑫子目录 `mod.rs`、
  ⑬顶层 `src/mod.rs`、⑭非 `mod.rs` 不判契约面）；旧文案写死「九例」「七例」，已改为
  不声称具体例数。
- `check-contract-compat --self-test` 仍 **10/0**（`NEEDS_NOTE_LIST` 换成派生值后行为不变）。

## 验证（非恒真）

- **⑫⑬⑭ 三例非恒真**：删掉清单里两条 `mod.rs` 模式后，`--files crates/core/src/prompt/mod.rs`
  由 `contract_check=1` 回到 `0`，且 `check-contract-compat` 由 `[FAIL] L2` 回到
  `[PASS] L1 未触及不可逆面` ⇒ 断言确实随实现变化。
- **双份真源消除后不再 fail-open**：现在同一输入两条通道都判「契约类需说明」，
  `check-contract-compat --files crates/core/src/prompt/mod.rs` 给出 `[FAIL] L2`（缺说明），
  补同批 `docs/design/decisions/**` 后转 `[PASS]`。
- **入口一致性**：`--files scripts/classify-change.sh` 与 git 入口现在都报「治理类」，
  不再一个「未触及」一个「治理类」。

## 未做 / 后续

- 不按内容识别 `src/foo.rs` 的 `pub use`（见「边界」）。
- 不改 `GATES_ALL`：`contract-check` 仍在 `gate all` 之外（#127 裁定「不加」）。
  本 ADR 只改触发器的判据精度，不新增门禁。
