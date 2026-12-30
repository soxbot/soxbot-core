# ADR-124：开发期只跑局部测试（轻轨新增 `scoped` 门禁，全量测试移交专用测试机）

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：AGENTS.md §1 / §7、workflow.md §2.3、testing-gates.md §1、`scripts/classify-change.sh`、`scripts/test-scoped.sh`

## 1. 背景（业主裁定）

业主 2026-12-30 明示：

> 我们一天 24 小时，感觉有 20 个小时都 pending 在测试上。怎么改一行代码都要跑几个小时测试吗？
> 重新规划 AGENTS.md 定的规则：开发阶段不要跑完整测试，只覆盖修改的文件和模块的测试即可。
> 完整的测试我们另有安排，会专门安排一台跑测试的机器，24 小时不停跑。
> 另外这个会话，你也不要去测量测试需要多长时间了，你每跑一次，我就损失几个小时时间。

**根因**（可定位到行）：`scripts/classify-change.sh` 的 `gates_for_path()` 对
`crates/*` / `proto/*` / `tests/*` / `Cargo.toml` / `Cargo.lock` 一律挂
`unit coverage` —— `unit` = `cargo test --workspace`（全量测试），`coverage` =
全量 `cargo llvm-cov` 插桩。于是**改一行**就要重跑整个 workspace 的测试并重新插桩，
开发时间被测试等待吃掉。

## 2. 裁定

| 轨道 | 测试面 | 谁跑 |
| --- | --- | --- |
| **A 轻轨（开发期）** | **局部测试**：只跑本次改动文件 / 模块对应的测试 | 主 Agent，每次提交前 |
| **专用测试机** | 全量 `unit` + `coverage`（硬阈值） | 24 小时不停跑 |
| **B 发布门** | 全量（`gate.sh all` 含 unit/coverage + 负例回放） | 发布前 |

**改动**：
1. `classify-change.sh` 的 `gates_for_path()`：`crates/* | proto/* | tests/* | Cargo.toml | Cargo.lock`
   由 `unit coverage` 改为 **`scoped`**。
2. 新增 `scripts/test-scoped.sh`（`scoped` 门禁的实现）：git 推导改动文件 → 映射到
   「cargo 包 + 模块过滤串」→ `cargo test -p <包> <过滤串>`。
3. `GATE_ORDER` 增 `scoped`（放最前）；`scoped` **不进** `GATES_ALL`（沿用 i18n / negative /
   check-lane-c 先例，全量门禁计数维持 11；否则 TC-G-9 的「分支数 == GATES_ALL 词数」独立对照会红）。
4. `gate.sh all` / `gate.sh unit` / `gate.sh coverage` / `release-gate.sh` **一行未改** ——
   全量判据与硬阈值原样保留给专用测试机与发布门。

## 3. `test-scoped.sh` 的映射与 fail-closed 边界

| 改动路径 | 包 | 过滤串 |
| --- | --- | --- |
| `crates/<d>/src/a/b.rs` | `crates/<d>` 的 `package.name` | `a::b`（末段 `lib`/`main`/`mod` 时取父路径；父路径空 ⇒ 整包） |
| `crates/<d>/tests/n.rs` | 同上 | 空 ⇒ 整包（集成测试文件整跑） |
| `Cargo.toml` / `Cargo.lock` | — | **回落全量** `cargo test --workspace`（依赖面影响全仓） |
| 其余（`docs/`、`scripts/` 等） | — | 无 Rust 测试面 ⇒ 无需跑 |

**fail-closed 两条**（不得读作「过滤串打不中就通过」）：
- 过滤串**命中 0 个测试**（`test result: ok. 0 passed` 或 `0 passed` 行不匹配 `[1-9]`）⇒ 回落整包 `cargo test -p <包>`；
- 同一包有**多个**模块过滤串（> 1）⇒ 直接整包（避免逐串跑出重复编译与语义交叉）；
- 取不到 `package.name` ⇒ rc=2 fail-closed（不静默跳过）。

**诚实边界**：过滤串是 cargo 的子串匹配（`cargo test -p X a::b` 匹配测试名含该串者），
不是「只编译该模块」。它省掉的是**跑全量测试 + 全量插桩**的时间，不是「只编译一个文件」。

## 4. 连带修正（同一事实的两处计算点）

- `crates/core/src/agent/checks.rs` 的 `l0_gates_for_path` 复刻 classify 的映射，
  其对照锚点测试 `l0_mapping_matches_classify_paradigm` 断言「classify 对 crates/* 给
  `unit coverage i18n`」——classify 改口径后该断言失准，已同步注释与断言文案
  （L0 的 `unit` = 局部测试面，与 `scoped` 对齐；全量 `coverage` 不在 L0）。
  **未改** L0 的便宜集成员（`["i18n","unit"]` 原样）——L0 是 Rust 侧自有的档位语义，不是 classify 的镜像。
- `scripts/negative-tests.sh` 的 TC-M1 (iii) 断言「纯文档面不含 negative/unit」——
  文档面本就不含 `scoped`，断言仍成立（实测未红）。
- `classify-change.sh --self-test` 的 28 例期望值已随 `scoped` 同步（`passed=28 failed=0`）。

## 5. 不做 / 边界

- **不删** `unit` / `coverage` 门禁，**不降** 阈值（区域 94% / 新增 90% 原样）。
- **不改** `gate.sh` 的 `GATES_ALL`（仍 11 项）与 `EXPECTED_GATE_COUNT=11`。
- **不引入**「跳过测试」：`scoped` 只缩小「跑哪些」，不豁免「必须跑」。
- 专用测试机的调度/看板/告警不在本 ADR（属运维侧，业主另行安排）。

## 6. 专用测试机的循环体（同批交付）

`scripts/test-machine-loop.sh` —— 那台机器上的循环体（**不是 CI pipeline**，本地 shell 循环，
业主手工启动；仓库内无 `.github/workflows/`，R1 完好）：

| 选项 | 语义 |
| --- | --- |
| `--once` | 只跑一轮 |
| `--interval N` | 两轮间隔秒数（默认 600） |
| `--ref REF` | 轮询引用（默认 `main`） |
| `--no-fetch` | 不 fetch（离线 / 只测当前 HEAD） |
| `--dry-run` | 只打印会跑什么 |

每轮：`git fetch` → `gate.sh all` → `negative-tests.sh` → 写
`target/test-machine/<时间戳>-run.log`，末行机器可读
`TEST-MACHINE SUMMARY round=N head=<sha> gate_all=<rc> negative=<rc> verdict=<PASS|FAIL|SKIPPED>`。
**脏树 ⇒ `SKIPPED`**（不切分支、不覆盖本地改动；`negative-tests.sh` 本身也要求干净树）。
