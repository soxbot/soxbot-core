# ADR-138：#232 M5——AC-2 结构断言入 unit 门禁（棘轮形态）+ AC-1 相等断言的既有着落

- **状态**：accepted（轻轨）
- **日期**：2026-12-31
- **关联**：Epic #232（执行核统一）· ADR-131（M1 装配抽取）· ADR-137（收尾三笔）

## 1. 背景

M5 的原文是「**源码结构断言 + 相等断言测试入 CI 门禁**」（T9，验收 AC-2 / AC-8）。
动手前先查两件事，结论决定了 M5 该做成什么样：

1. **AC-1 的相等断言已经存在且已在门禁里**：
   `crates/runtime/src/assembly_tests.rs::tc_ac1_1_assemble_role_is_deterministic_and_fieldwise_equal`
   （断言 `RoleAssembly: PartialEq` 逐字段相等，配反向对照 `..._differs_for_different_roles`）
   + `crates/runtime/src/run_driver.rs::m1_assembly_tests` 的四条结构断言。
   它们都是**普通 `#[test]`** ⇒ 随 `gate.sh unit`（`cargo test --workspace`）跑 ⇒
   **M5 的 AC-1 半边已在位，不需要另接**。
2. **不能新增门禁**：`scripts/gate.sh` 的 `EXPECTED_GATE_COUNT=11` 与 `GATES_ALL`
   集合被 `TC-G-9` 逐字钉住（`negative-tests.sh` 断言「常量未改 + 门禁集合未改 +
   每门禁都有 `gate_criteria` 分支 + 两个独立来源互证」）。新增门禁会连带打红
   TC-G-9，且 AGENTS.md §1「轻轨不新增门禁」。
3. **AC-2 的终态未达**：`run_once_in_session(` 的生产调用点**现 5 处**
   （`run.rs` 2 + `run_driver.rs` 1 + `cli/main.rs` 2）。终态「只有 1 处」要先把
   `run_once`（593 行）与 `run_once_in_session`（574 行）这两份**平行实现**
   （相似度 0.435）合并成一份——高风险重构（ADR-137 §4 已登记）⇒ **本轮不做**。

## 2. 裁定

### 2.1 AC-2 的结构断言：**棘轮**形态（不许再多），不是「等于 1」

新增 `crates/runtime/src/run_driver.rs::m1_assembly_tests::tc_ac2_1_run_once_in_session_call_sites_ratchet`：

- 断言 `run_once_in_session(` 的**生产调用点数 ≤ 5**（`CURRENT_MAX = 5`）；
- **逐文件钉住现状**：`run.rs` 2 / `run_driver.rs` 1 / `cli/main.rs` 2
  —— 防「换个文件写」绕过总数棘轮；
- **非恒真双向**：① 断言计数 **> 0**（若取景失效把文件剥空，「≤5」会假通过）；
  ② 实测注入第 6 个调用点 ⇒ **立刻红**（`从 5 增到 6`，per_file 明细给出定位）。

**为什么是棘轮而不是「等于 1」**：AC-2 终态要等 `run_once` / `run_once_in_session`
合并（高风险重构）。在那之前锁住「**不许再多**」——任何人新增第 6 个调用点立刻红
（否则「各写一份」的债会悄悄回来）；等合并完成，把 `CURRENT_MAX` 改成 1 即可
（棘轮只会往下调，不会往上）。

### 2.2 取景口径：两个坑（都实测过）

写这条断言时踩到并记下：

| 坑 | 现象 | 处置 |
| --- | --- | --- |
| **`#[cfg(test)]` 不能按「第一个」截断** | `run.rs` 的第一个 `#[cfg(test)]` 在**第 285 行**（`policy_tests` 小模块），而真正的生产调用点在第 **2025 / 2052** 行。若照 `run_driver.rs` 里那个「截断到第一个 `#[cfg(test)]`」的 `prod` 口径，这两处会被**误判成测试段**（实测那样数出来是 3 而不是 5） | 按**括号配对**剥掉每个 `#[cfg(test)]` 模块（`strip_test_modules`） |
| **定义处也被匹配** | `pub fn run_once_in_session(` 也含 `run_once_in_session(` ⇒ `run.rs` 会多算 1（3 而非 2） | 统计时按「前面不是 `fn`」排除（`pre.trim_end().ends_with("fn")`） |

### 2.3 M5 的门禁归属

`tc_ac2_1_...` 是普通 `#[test]` ⇒ 随 `gate.sh unit`（全量 `cargo test --workspace`）
跑；按 ADR-124 的轻轨裁定，日常开发由 `scoped`（局部测试）覆盖、全量由**专用测试机**
的 `gate.sh all` 覆盖。**不新增门禁**（§1 第 2 点）。

## 3. 结果

- **AC-2 的结构断言已入 unit 门禁**（棘轮 ≤5 + 逐文件钉住 + 双向非恒真）。
- **AC-1 的相等断言已在位**（`assembly_tests.rs` + `m1_assembly_tests` 四条），
  随 `unit` 门禁跑。
- 实测：`soxbot-runtime` lib **557 passed**；负向对照（注入第 6 处）⇒
  `**AC-2 棘轮**：… 从 5 增到 6（per_file=[("run.rs", 2), ("run_driver.rs", 2), ("cli/main.rs", 2)]）`。

## 4. 不做 / 边界（如实记）

- **AC-2 终态（调用点唯一）未达**：仍 5 处。要达终态须合并 `run_once` 与
  `run_once_in_session`（两份平行实现，相似度 0.435）——高风险重构，需单独裁定
  （合并后 `no_session` 语义、建会话时机、`parent_slot` late-fill 都要重排）。
- ~~**`CURRENT_MAX` 是棘轮不是目标值**~~ → **已到终态（ADR-148）**：调用点 5 → 1，
  棘轮改为 `assert_eq!(total, 1)`。
- ~~**M4 主体未做**~~ → **已做**（ADR-141/142/143/145）。
- ~~旧账：`ArtifactCreated` 缺产物登记能力~~ → **已接**（ADR-147）；
  `session.delete` 无 store 语义 → **#233**；
  ~~`BackpressurePolicy` 仍固定 DropOldest~~ → **已接** config（ADR-139）。
