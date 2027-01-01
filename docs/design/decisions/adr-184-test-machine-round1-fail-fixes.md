# ADR-184：测试机首轮 FAIL 的两处根因与修复（标准漂移 + `*_tests.rs` 期望面）

- **状态**：已采纳（轻轨，`contract_check=1`）
- **日期**：2027-01-01
- **关联**：ADR-149（测试收敛）· ADR-150（测试机循环两缺陷）· ADR-124/163/177 相关

## 1. 事实：测试机循环首轮实测 FAIL

`bash scripts/test-machine-loop.sh`（pid 25517）首轮跑完后日志末行：

```
TEST-MACHINE SUMMARY round=1 head=9a8586ba gate_all=1 negative=1 verdict=FAIL
```

`gate_all=1`（11 项里 1 项失败）· `negative=1`（TC-M7 ④ 与工作区污染断言失败）。逐条定位如下。

## 2. 根因 ①　`standard` 门禁失败：本地标准模板与 `~/.pi/agent` 漂移

```
DRIFT: docs/agents/templates/testing-gates.md ≠ docs/agents/templates/testing-gates.md
DRIFT: docs/agents/templates/workflow.md ≠ docs/agents/templates/workflow.md
```

这两份模板我在 ADR-149 改过（测试收敛的规则），**但忘了同步到全局副本** —— `gate.sh standard` 检查的就是「真源 ⇄ 全局副本逐字节一致」（`scripts/check-standard-drift.sh`）。

**修复**：`bash scripts/sync-standard.sh --allow-untracked-sources --allow-global-write`（`docs/agents/**` 开源化后已不在 Git 跟踪，默认口径会 fail-closed，须该旗标）⇒ `已同步 2/15 个文件`，之后 `check-standard-drift.sh` ⇒ `OK（15 个文件与真源一致）`。

> 教训：改 `docs/agents/**` 后必须 `sync-standard.sh`。ADR-149 当时改完没跑这一步，直到测试机首轮才暴露。

## 3. 根因 ②　`TC-M7 ④` 失败：`*_tests.rs` 纯测试文件被算进覆盖期望面

`coverage-debt-report.py --profdata …` ⇒ `rc=1`，stderr：

```
coverage-debt: **fail-closed**：期望面文件缺失于 SF 集（整段漏报）：crates/runtime/src/assembly_tests.rs
```

- 该文件是 **纯测试模块**：`crates/runtime/src/assembly.rs:199-201` 的 `#[cfg(test)] #[path = "assembly_tests.rs"] mod tests;` 引入，里面全是 `#[test] fn`。
- `expect_face()` 的既有判据 `has_executable_code()` 只看「有没有 `fn`」⇒ 它有 `#[test] fn` ⇒ 判为「有可执行代码」⇒ 留在期望面。
- 但 llvm-cov 的 SF 集里没有它（非测试构建不编译该文件 ⇒ 无 region）⇒ R3 判「整段漏报」⇒ 假红。
- 这是 **ADR-131（#232 M1）新增 `assembly_tests.rs` 时引入的**，此前只在 `gate.sh coverage` 与 `negative` 一起跑时才会暴露（轻轨不跑 coverage）。

**修复**：`expect_face()` 新增 `is_test_only_module(rel_path)`（文件名以 `_tests.rs` 结尾 ⇒ 跳过，并在 stderr 打印文件名），与 ADR-163 的 `has_executable_code` 并列。

**守卫**（`negative-tests.sh` TC-M7 新增 **⑦** 臂，双向）：`assembly_tests.rs` ⇒ `True`（跳过）；`assembly.rs` ⇒ `False`（留期望面，防恒真）。

**实测**：`coverage-debt-report.py --profdata target/llvm-cov-target/sox.bot.profdata` ⇒ **rc=0**，`COVERAGE-DEBT-SUMMARY MapErr=15 ErrArm=23 UnwrapOr=74 Other=180 non_error=7077 files=184`。

## 4. 连带：negative 的「工作区污染」断言失败

`TC-G-4b/4c/5` 报「本仓工作区仍无改动 期望 [0] 实际 [3]」—— 因 `standard` 失败时 `gate.sh all` 已把模板改回（或测试机在跑 negative 时工作树有 3 个脏文件）。属**由 ① 引起的次生**：修好 ①（同步并使其成为已提交状态）后应消失。

> 诚实边界：本轮**未重跑** `negative-tests.sh`（它会跑两次 `gate.sh all` + 全量 unit，数小时；按业主裁定不在开发机等）。修复的正确性由 `coverage-debt-report.py` 直跑 rc=0 + ⑦ 臂探针 + standard drift OK 三项本地证据支撑。

## 5. 边界

- `is_test_only_module` 用**文件名后缀**判定（本仓 `#[path = "<name>_tests.rs"]` 约定）；若有其它形态的纯测试文件（不同命名），这条判据抓不到。
- 未做的：测试机首轮失败里，`gate_all` 失败的只有 `standard` 一项（其余 10 项 PASS）；`negative` 失败项除 TC-M7 ④ 外都是工作区污染的连带断言。
