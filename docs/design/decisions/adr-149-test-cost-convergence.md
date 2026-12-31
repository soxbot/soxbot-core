# ADR-149 收敛测试：轻轨不再自动触发全量回放，`scoped` 不再回落整包

- 状态：`accepted`（业主 2026-12 裁定：「我们这个项目，90% 的时间是在跑测试，无法正常推进功能迭代」）
- 日期：2026-12
- 相关：ADR-124（`scoped` 局部测试门禁）

## 1. 背景：两处「测试开销」的真实来源

业主反馈「改一行代码要跑几个小时测试」。实测（只读脚本 + `classify-change.sh` 实测输出，
**未运行任何测试**）定位到两处，都不是 `cargo test` 本身慢：

### 1.1 主因：`scripts/**` 改动触发 `negative`（全量回放）

`classify-change.sh::gates_for_path()` 里 `scripts/*) acc="${acc} locale-robust negative"`。
而 `scripts/negative-tests.sh` 会在**临时 worktree** 里跑：

- `gate.sh all` **两次**（BEFORE / AFTER，注入合成 NI 门禁）——含全量 `cargo test --workspace` + llvm-cov 插桩；
- `gate.sh unit` 一次；
- `gate.sh conformance` 多次（`TC-T1-17` 等注入用例）。

⇒ 改**一行** `scripts/*.sh` = 几小时。而 ADR-124 落地后，我每轮都在改脚本（`e2e.sh` /
`gate.sh` / `test-scoped.sh`），于是每轮都撞上它（前几轮实测 `timeout 1500`/`3000` 超时即此）。

### 1.2 次因：`scoped` 遇「同包多个模块过滤串」回落整包

`test-scoped.sh` 的 `single_filter` 分支：一个包只有一个过滤串才精确跑；**两个及以上就
`cargo test -p <pkg>`（整包）**。改 `run.rs` + `run_driver.rs` 两个文件 ⇒ 跑整个 `soxbot-runtime`。

### 1.3 第三处：`src/main.rs` 改动 ⇒ 整个包（`soxbot-cli` 700+ 测试）

`test-scoped.sh` 的映射规则里 `lib | main) mod=""` ⇒ 空过滤串 ⇒ 走「整包」分支。
而 `crates/cli/src/main.rs` **自己只有 3 个 `#[test]`**（在 `mod tests` 里），却是唯一带
`[[bin]]` 的 crate 根（`[[bin]] name = "soxbot"`, `path = "src/main.rs"`）。
⇒ 改一行 `main.rs` 要跑整个 `soxbot-cli` 包。这是「改一行 CLI 也要等很久」的第三个来源。

### 1.4 第四处：`src/lib.rs` 与 `tests/*.rs` 改动 ⇒ 整个包

`lib.rs` 是库根（无模块过滤串）⇒ 整包（含 6 个集成测试文件 + 700 条库测试）；
`tests/<name>.rs` 是集成测试 target，改动它却跑**所有** target + 库测试。
⇒ 改一个集成测试文件 = 跑整个 crate。

## 2. 决策

| # | 决策 | 口径 |
| --- | --- | --- |
| 1 | **`negative` 移出轻轨** | `scripts/**` 只挂 `locale-robust`（秒级）。`negative` 与 `unit`/`coverage` **同口径**：全量交专用测试机（`test-machine-loop.sh` 已含）与发布门（`release-gate.sh` 第 4 步）。手工入口仍在：`bash scripts/negative-tests.sh`（须干净树）。 |
| 2 | **`scoped` 逐个过滤串跑** | 同包多个过滤串 ⇒ 依次 `cargo test -p <pkg> <串1>`、`<串2>`…，**不再回落整包**。仅「无过滤串」（`lib.rs`/`main.rs`/`tests/*.rs`）才整包。 |
| 3 | 失败时回落仍保留 | 过滤串**命中 0 个测试** ⇒ 仍 fail-closed 回落整包（不能把「没跑到」算成通过）。 |
| 4 | **`src/main.rs` 收窄到 `--bin <name>`** | 若该 crate 的 `Cargo.toml` 有 `[[bin]] path = "src/main.rs"` ⇒ 跑 `cargo test -p <pkg> --bin <name>`（不跑整包）。**取不到 bin 名 ⇒ 回落整包，不猜**（fail-closed）。实测 `crates/cli/src/main.rs` 从「整个 `soxbot-cli` 700+ 测试」降到「`--bin soxbot` 3 个测试」。 |
| 5 | **`src/lib.rs` 收窄到 `--lib`** | 库根没有模块过滤串 ⇒ 跑 `cargo test -p <pkg> --lib`（只跑库测试，不跑各集成测试文件）。 |
| 6 | **`tests/<name>.rs` 收窄到 `--test <name>`** | 集成测试 target 名 = 文件名；嵌套入口 `tests/<dir>/main.rs` ⇒ target 名 `<dir>`。**其余**（`tests/<dir>/<other>.rs`、`tests/data/*` 不是独立 target）⇒ 回落整包，不猜。 |

**不变的东西**：`gate.sh all` 的 11 项集合与计数（`EXPECTED_GATE_COUNT=11`）未动；`negative`
仍留在 `GATE_ORDER` 里（手工/显式指定时输出顺序稳定）；`release-gate.sh` 第 4 步照旧。
**失败时仍 fail-closed 回落整包**（target 选择命中 0 个测试 ⇒ 整包）。

## 3. 连带改动（机械守卫必须同步，否则转红）

- `classify-change.sh` self-test 的 ⑤⑦ 两例期望从 `locale-robust,ci-check,negative` 改为
  `locale-robust,ci-check`（28/28 仍全过）。
- `negative-tests.sh` 的 **TC-M1** 判据方向**反转**：(i) 由「scripts ⇒ 必含 negative」改为
  「scripts ⇒ **不得**含 negative」；变异验证 (iv) 由「摘除分支」改为「**注入**分支 ⇒ (i) 必须转红」
  —— 保持非恒真（否则把断言改松就没人能发现）。
- `GATE_ORDER` 上方注释、`AGENTS.md` §7、`docs/agents/templates/{workflow,testing-gates}.md`
  同步新口径。

## 4. 后果

**正面**：改 `scripts/**` 从「几小时」降到「秒级」；改两个同包模块从「整包」降到「两次单模块」；
改 `cli/src/main.rs` 从「整个 `soxbot-cli` 700+ 测试」降到「`--bin soxbot` 3 个测试」；
改一个集成测试文件从「整个 crate」降到「`--test <name>` 一个 target」；
改 `lib.rs` 从「整个 crate」降到「`--lib`」。
轻轨耗时现在只剩：`scoped`（局部测试）+ `ci-check`（git ls-files 扫一遍）+ `i18n`（python 扫一遍）
+ `locale-robust` + 条件触发的 `doc-flags`/`conformance`/`check-lane-c`/`capability-matrix`。

**负面 / 代价**：
- **`scripts/**` 的负例回放不再随提交跑** ⇒ 门禁脚本被弱化时，轻轨当场发现不了；**对冲**：
  专用测试机（`test-machine-loop.sh` 每轮含 `negative-tests.sh`）+ 发布门第 4 步 + 手工入口。
  这是业主明确接受的代价（与 `unit`/`coverage` 移出轻轨同一逻辑）。
- **`lib.rs` 只跑 `--lib` 是取舍**：`lib.rs` 改动（尤其增删 `pub use`）**可能影响集成测试**（它们
  link 这个库），但 `scoped` 不会再跑那些集成测试文件。**对冲**：`lib.rs` 的 `pub use` 变动会命中
  `contract_check=1`（走契约兼容门禁 + conformance 回放），而全量（含全部集成测试）由专用测试机与
  发布门跑。这是「开发期只覆盖改动模块」这一裁定的直接推论，已如实登记。
- `scoped` 逐个过滤串跑 ⇒ 同一包会起多次 `cargo test` 进程（编译只发生一次，后续是增量）。
  实测开销仍远低于整包。

## 5. 待验证

- 专用测试机是否已在跑 `test-machine-loop.sh`（脚本已就位；启动由业主定）。
- `scoped` 的「多过滤串」路径**已实跑验证**（2026-12-31）：
  `bash scripts/test-scoped.sh --files "crates/host/src/lib.rs crates/core/tests/issue229_negative.rs"`
  ⇒ 0.22s、`test-scoped: PASS`，两个 target 分别跑（`-p soxbot-host --lib` 2 passed、
  `-p soxbot-core --test issue229_negative` 12 passed）。
- `--lib` / `--test <name>` / `--bin <name>` 三条收窄**已实跑补齐证据**（2026-12-31，增量编译）：

  | 命令 | 结果 | 墙钟 |
  | --- | --- | --- |
  | `cargo test -p soxbot-core --test issue229_negative` | **12 passed / 0 failed** | 4.1s |
  | `cargo test -p soxbot-cli --bin soxbot` | **3 passed / 0 failed**（整包是 700+） | 10.7s |
  | `cargo test -p soxbot-host --lib` | **2 passed / 0 failed**，且只跑 1 个 target（`unittests src/lib.rs`，`grep -c Running` = 1） | 6.4s |

  dry-run 形态（`--files` 单文件）也已验：
  | 改动文件 | 打印的 cargo 命令 |
  | --- | --- |
  | `crates/core/src/lib.rs` | `cargo test -p soxbot-core --lib` |
  | `crates/cli/src/main.rs` | `cargo test -p soxbot-cli --bin soxbot` |
  | `crates/core/tests/issue229_negative.rs` | `cargo test -p soxbot-core --test issue229_negative` |
  | `crates/protocol/tests/conformance/main.rs` | `cargo test -p soxbot-protocol --test conformance` |
  | `crates/core/src/project/notify.rs` | `cargo test -p soxbot-core project::notify` |
  | `crates/protocol/tests/conformance/c-1-*.rs`（非独立 target） | `cargo test -p soxbot-protocol`（整包，回落） |
