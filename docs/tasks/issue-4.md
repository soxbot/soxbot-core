# Issue #4 — chore(workspace): Rust workspace 骨架与门禁基础设施（T0a）

- 类型：chore
- 状态：in_progress（T0a-1 ~ T0a-5 全部 done；待 S6 验收测试 / S7 PR 评审）
- 分支：`chore/4-workspace-skeleton`
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/4>
- 设计文档：Issue #4 正文（§4.1 结构 / §4.2 依赖方向 / §4.3 门禁判据表 / §4.4 覆盖率 / §4.5 边界）
- 版本：`0.1.0-dev-aa2b23c`（占位版本号，正式版本号机制 → M1b）
- 评级：-（S6 由 `test-acceptor` 给出）
- 评分：100/100

> **测量规格唯一真相源**：Epic #3 §4.11（性能/冒烟/一致性/端到端门禁的测量方法、样本量与阈值）。
> **判据唯一真相源**：Issue #4 §4.3「逐门禁『已实现』判据表」。二者均不得由实现者临时发明。

## 1. 目标与 AC 摘要

| AC | 描述 | 状态 | 证据（命令 / 结果） |
| ---- | ------ | ------ | ---------------------- |
| AC-1 | `cargo build/test/clippy -D warnings` 全通过 | ✅ done | 三条命令退出码均为 0（`cargo fmt --check` 亦为 0）；22 个测试用例全绿 |
| AC-2 | 依赖方向检查退出 0，注入违规边必失败 | ✅ done | `./scripts/check-deps.sh` → 0；`./scripts/negative-tests.sh` 的 TC-AC2-2 → 1（临时 worktree） |
| AC-3 | 七项门禁按 §4.3 判据表给出正确三态 | ✅ done | `unit`/`coverage`/`ci-check` → 0；`conformance`/`smoke`/`perf`/`e2e` → 1 且打印 `NOT IMPLEMENTED: <门禁> 缺失: <判据项>` |
| AC-4 | 覆盖率报告落盘 + 排除清单可机械核对 | ✅ done | `target/coverage/html/index.html` 落盘；`./scripts/check-coverage-ignore.sh` → 0（缺项/多项 → 1，见 TC-AC4-2-S1） |
| AC-5 | `gate.sh ci-check` 退出 0（7 类 CI 路径均不存在） | ✅ done | `./scripts/gate.sh ci-check` → 0；7/7 `[ OK ] 不存在` + allow 清单 files=13/todo=13/unpaired=0 |
| AC-6 | `gate.sh all` 固定汇总格式，失败/未实现时非零 | ✅ done | `GATE SUMMARY  passed=3 failed=0 not_implemented=4`，退出码 1；两次运行判定一致 |

## 2. 依赖图

```mermaid
flowchart LR
    A["T0a-1 workspace + 6 crate 骨架"] --> B["T0a-2 依赖方向检查"]
    A --> C["T0a-3 gate.sh 六类门禁 + ci-check"]
    A --> D["T0a-4 覆盖率机制 + 排除清单载体"]
    B --> E["T0a-5 README"]
    C --> E
    D --> E
```

## 3. 任务清单

| Task | 内容 | 依赖 | 状态 | 负责人 | 分支/提交 | 产出 | 备注 |
| ------ | ------ | ------ | ------ | -------- | ----------- | ------ | ------ |
| T0a-1 | workspace + 6 crate 骨架 + `rust-toolchain.toml`(1.96.0) | - | done | coder | `chore/4-workspace-skeleton` / `7780dbb` | 可编译 workspace（`Cargo.toml`、`rust-toolchain.toml`、`rustfmt.toml`、`crates/*`、`tests/`） | `soxbot --version` → `soxbot 0.1.0-dev` |
| T0a-2 | `check-deps.sh` + 负向用例（临时 worktree） | T0a-1 | done | coder | `970523f`、`d4b96c3`、`aa2b23c` | `scripts/check-deps.sh`、`scripts/negative-tests.sh` | 仅用 `cargo metadata`；解析自校验 fail-closed |
| T0a-3 | `gate.sh`：六类门禁 + `ci-check`（按 §4.3 判据表） | T0a-1 | done | coder | `970523f`、`d4b96c3`、`aa2b23c` | `scripts/gate.sh` | 三态 + 固定汇总 + allow 清单检查 |
| T0a-4 | 覆盖率机制 + 排除清单载体 + `llvm-tools-preview` 确认 | T0a-1 | done | coder | `970523f`、`aa2b23c` | `scripts/coverage-ignore.txt`、`scripts/check-coverage-ignore.sh`、`target/coverage/` | `llvm-tools-preview` **原缺失，已安装** |
| T0a-5 | `README`（构建 + 门禁，指向 Epic §4.11） | T0a-1~4 | done | coder | `6a36f60` | `README.md` | §0 显式指向 Epic #3 §4.11 为唯一真相源 |

## 4. AC ↔ 测试用例 ↔ 任务 映射

| AC | TC | 门禁类型 | 实现任务 | 状态 | 证据 |
| ---- | ---- | ---------- | ---------- | ------ | ------ |
| AC-1 | TC-AC1-1 | 功能 | T0a-1 | ✅ | `cargo build --workspace` → 0 |
| AC-1 | TC-AC1-2 | 功能 | T0a-1 | ✅ | `cargo test --workspace` → 0；22 用例（含 `cli` 可执行入口集成测试） |
| AC-1 | TC-AC1-3 | 功能 | T0a-1 | ✅ | `cargo clippy --workspace -- -D warnings` → 0 |
| AC-2 | TC-AC2-1 | 功能 | T0a-2 | ✅ | `./scripts/check-deps.sh` → 0（6 crate 边集合 = 白名单） |
| AC-2 | TC-AC2-2 | **负向** | T0a-2 | ✅ | 临时 worktree 注入 `core → shell-tui` → `check-deps.sh` → 1，输出 `VIOLATION: 白名单外内部依赖：soxbot-core → soxbot-shell-tui（…/crates/core/Cargo.toml）`；原工作区 `git status --porcelain` 为空 |
| AC-3 | TC-AC3-1 | 功能 | T0a-3 | ✅ | `unit`/`coverage`/`ci-check` → 0；`conformance`/`smoke`/`perf`/`e2e` → 1 + `NOT IMPLEMENTED` + 缺失判据项 |
| AC-3 | TC-AC3-2 | **负向** | T0a-3 | ✅ | 临时 worktree 注入「必通过桩」→ `passed 3→4`、`not_implemented 4→3`、`failed 0→0` |
| AC-3 | TC-AC3-2-S1 | **负向（补充）** | T0a-3 | ✅ | 仅探针恒真、执行体真实 → `failed=1`、`not_implemented=0`（证明 failed 与 not_implemented 可区分） |
| AC-3 | TC-AC3-3 | 功能 | T0a-3 | ✅ | 注入 `panic!` 用例 → `gate.sh unit` → 1，`[FAIL] unit`，`failed=1`，无 `NOT IMPLEMENTED` |
| AC-4 | TC-AC4-1 | 功能 | T0a-4 | ✅ | `./scripts/gate.sh coverage` → 0；`target/coverage/html/index.html` 落盘；行覆盖 100.00% |
| AC-4 | TC-AC4-2 | 功能 | T0a-4 | ✅ | `./scripts/check-coverage-ignore.sh` → 0（3 行，与 §4.4 登记清单字符串级一致） |
| AC-4 | TC-AC4-2-S1 | **负向（补充）** | T0a-4 | ✅ | 临时 worktree：多项 → 1 且打印 `+` 差异行；缺项 → 1 且打印 `-` 差异行 |
| AC-5 | TC-AC5-1 | 功能 | T0a-3 | ✅ | `./scripts/gate.sh ci-check` → 0；7/7 路径不存在（另查 1 个变体） |
| AC-6 | TC-AC6-1 | 功能 | T0a-3 | ✅ | `./scripts/gate.sh all` → 1，输出 `GATE SUMMARY  passed=3 failed=0 not_implemented=4`；两次运行判定一致 |

## 5. 门禁执行记录

环境：macOS 26.6.2（M5 Max）；`rustc`/`cargo` **1.96.0**（`rust-toolchain.toml` 固定）；`cargo-llvm-cov 0.9.0`；`llvm-tools-preview` **由本次任务安装**（`rustup component add llvm-tools-preview`，安装后 `rustup component list --installed` 显示 `llvm-tools-aarch64-apple-darwin`）。
HEAD：`aa2b23c`（最后一项实现提交；之后仅文档变更）。

| 时间 | 门禁 | 命令 | 结果 | 覆盖率 | 执行人 |
| ------ | ------ | ------ | ------ | -------- | -------- |
| 2026-09-13 09:57 | 构建 | `cargo build --workspace` | 退出 0 | - | coder |
| 2026-09-13 09:57 | 单元测试 | `cargo test --workspace` | 退出 0；22 用例全绿 | - | coder |
| 2026-09-13 09:57 | lint | `cargo clippy --workspace -- -D warnings` | 退出 0（无 warning） | - | coder |
| 2026-09-13 09:57 | 格式 | `cargo fmt --check` | 退出 0 | - | coder |
| 2026-09-13 09:57 | 依赖方向 | `./scripts/check-deps.sh` | 退出 0（6 crate = 白名单） | - | coder |
| 2026-09-13 09:57 | 覆盖率 | `./scripts/gate.sh coverage` | 退出 0；报告落盘 `target/coverage/html/index.html`；并显式打印「非 nightly → 分支数据不可用」提示 | 行 **100.00%**（94/94）；区域 100.00%（117/117）；函数 100.00%（23/23）；**分支：见 §10 风险 R1** | coder |
| 2026-09-13 09:57 | 一致性 | `./scripts/gate.sh conformance` | 退出 1（未实现，缺失 C-1~C-6） | - | coder |
| 2026-09-13 09:57 | 冒烟 | `./scripts/gate.sh smoke` | 退出 1（未实现，`scripts/smoke.sh` 缺失） | - | coder |
| 2026-09-13 09:57 | 性能 | `./scripts/gate.sh perf` | 退出 1（未实现，`scripts/perf.sh` + `bench/` 缺失） | - | coder |
| 2026-09-13 09:57 | 端到端 | `./scripts/gate.sh e2e` | 退出 1（未实现，`scripts/e2e.sh` + `tests/e2e/` 缺失） | - | coder |
| 2026-09-13 09:57 | CI 检查 | `./scripts/gate.sh ci-check` | 退出 0（7/7 路径不存在） | - | coder |
| 2026-09-13 09:57 | 汇总 | `./scripts/gate.sh all` | 退出 1；`GATE SUMMARY  passed=3 failed=0 not_implemented=4`；复跑一致 | - | coder |
| 2026-09-13 10:04 | 负向用例 | `./scripts/negative-tests.sh` | `NEGATIVE TESTS SUMMARY  passed=10 failed=0`（实跑两次：实现提交 `aa2b23c` 与含本文件的最终提交，均 10/10） | - | coder |

## 6. 评审与验收记录

| 阶段 | 执行人 | 结论 | 链接 |
| ------ | -------- | ------ | ------ |
| S2 issue-reviewer（glm-5.3，第 1 轮） | issue-reviewer | 4 major / 9 minor / 2 nit，全部处置 | Issue #4 §9 |
| S2 issue-reviewer（glm-5.3，第 2 轮） | issue-reviewer | **干净，可进入 S3** | Issue #4 §9 |
| S3 业主批准 | 业主 | 已批准（含覆盖率排除项 ② 显式放弃） | Issue #4 §9 / Epic #3 变更日志 |
| S6 验收测试 | test-acceptor | 待执行 | - |
| S7 PR 评审 | pr-reviewer | 待执行 | - |

## 7. 评分台账

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
|------|------|------|------|--------|
| - | - | 暂无 | 0 | - |

## 8. 变更日志

| 时间 | 变更 | 原因 |
| ------ | ------ | ------ |
| 2026-09-13 | 创建任务文档（S4 后由 coder 执行 T0a） | Issue #4 已过 S2/S3，进入 S5 实现 |
| 2026-09-13 | T0a-1~T0a-5 全部实现并提交（`7780dbb`、`970523f`、`6a36f60`、`d4b96c3`） | S5 实现完成 |
| 2026-09-13 | 本地门禁全量执行并记录（§5）；负向用例 10/10 通过（含补充用例 TC-AC3-2-S1 / TC-AC4-2-S1） | 准备 S6 验收 |
| 2026-09-13 | 记录风险 R1（分支覆盖率需 nightly） | 实测发现，`cargo llvm-cov --branch` 在 stable 1.96.0 失败 |
| 2026-09-13 | 修复：`manifest_path` 解析空字段；`$VAR` 紧邻非 ASCII 字符被并入变量名 | 负向用例暴露的真实缺陷（已复跑验证） |

## 9. 关键决策记录（实现层技术细节，自主决定）

| # | 决策 | 理由 |
| --- | ------ | ------ |
| D1 | package 名用 `soxbot-` 前缀（`soxbot-core` 等），crate 目录名保持 Issue §4.1 的 `core` | 避免与 Rust 标准 `core` crate 同名冲突；目录名与 Issue 完全一致 |
| D2 | `check-deps.sh` **不引入 jq/python**，用 `grep + awk` 解析 `cargo metadata` 的紧凑 JSON | 规格要求"仅依赖 `cargo metadata`（不得引入新工具）"；并加**解析自校验**（packages 数 = `"manifest_path":` 出现次数、dep 数 = `"req":"` 出现次数），不符即 fail-closed |
| D3 | `check-deps.sh` 连续两次修 bug 均由自校验/负向用例暴露（package 起点不是 `manifest_path` 所在行；`val()` 空字段） | 证明"fail-closed + 负向用例"不是形式主义；修复后复跑全绿 |
| D4 | 未实现门禁的探测口径写成 T0a 约定路径（`tests/conformance/c-N-*.rs`、`scripts/{smoke,perf,e2e}.sh`、`bench/`、`tests/e2e/`） | §4.3 只给判据语义，需可机械判定；已在 `gate.sh` 文件头注明"落地时同步更新探测，判据不得放宽" |
| D5 | `gate.sh` 对单门禁也输出同一 `GATE SUMMARY` 行 | 使 TC-AC3-2/3-3 的三态计数可机械断言；`all` 的固定格式要求不受影响 |
| D6 | allow 清单检查默认 informational，另有 `GATE_ALLOW_LIST_STRICT=1` 强制非空即失败 | AC-5 要求默认 `ci-check` 退出 0（骨架期豁免是允许的），同时满足 §4.5"M1a 收口必须为空（可机械判定）" |
| D7 | 「标注成对」检查（有 `#![allow(dead_code)]` 必须有 `TODO(remove-allow)`，反之亦然）在任何模式下都失败 | Issue §4.5 明确"用 `#![allow(dead_code)]` + `TODO(remove-allow)` 标注"，成对性是机械可判定的硬约束 |
| D8 | 每个 `.rs` 文件（含测试文件）都带豁免标注 | T0a-1 要求"每个文件都要有该标注"；统一后 allow 清单 files=13 / todo=13 / unpaired=0，M1a 收口时整体归零 |
| D9 | `coverage-ignore.txt` 允许 `#` 注释行；构建 `--ignore-filename-regex` 时先剥离注释与空行；若有效行为空则不传该参数 | 兼顾"注释说明 ③ 的 T9 计划"与"行集合字符串级断言"；避免**空正则匹配全部文件**导致"假装排除" |
| D10 | 覆盖率命令加 `--workspace --html --output-dir target/coverage`，并在报告中复跑 `cargo llvm-cov report --summary-only` 打印数字 | AC-4 要求报告落盘 `target/coverage/`；数字必须可见（禁止只写"已达标"） |
| D11 | `cli` 的 `--version` 输出 `soxbot 0.1.0-dev`（而非裸 `0.1.0-dev`） | 标准 CLI 约定且**包含**占位值；集成测试断言 stdout 等于 `soxbot <版本>`，并对 `CARGO_PKG_VERSION == "0.1.0-dev"` 单独断言（占位值可机械核对） |
| D12 | 骨架期未实现的调用以退出码 2 + stderr 提示失败 | "不伪装成功"的门禁精神同样适用于 CLI 入口 |
| D13 | 负向用例固化为 `scripts/negative-tests.sh`（临时 worktree） | Issue §4.3/§5 要求"可执行负向用例""可复跑"；脚本化后任何人可复现，且结束断言原工作区 `git status --porcelain` 为空 |
| D14 | 脚本只用 bash 3.2 可用特性（无关联数组、无 `mapfile`） | 避免 `#!/usr/bin/env bash` 在不同机器上落到 macOS `/bin/bash` 3.2 时失效；已在 bash 3.2 与 5.3 双版本验证 |

## 10. 风险与未完成项

| # | 项 | 等级 | 说明 | 处置 |
| --- | ---- | ------ | ------ | ------ |
| R1 | **分支覆盖率无法在固定 stable 工具链上测量** | **需业主裁定** | `cargo llvm-cov --branch` 依赖 `-Z coverage-options=branch`（仅 nightly）：实测 `warning: --branch flag requires nightly toolchain`，rustc 报 `the option Z is only accepted on the nightly compiler`。而 §4.4 的阈值含"分支 ≥90%"，`rust-toolchain.toml` 固定 stable 1.96.0 | 已上报主 Agent（`need_decision`）：A 覆盖率门禁用 nightly 工具链取分支数据；B 分支阈值改为等价可测判据；C M1a 只判行覆盖。**本次未擅自改判据**；`gate.sh coverage` 在非 nightly 下会**显式打印该限制**（不静默） |
| R2 | `conformance`/`smoke`/`perf`/`e2e` 四类门禁在 T0a 必然未实现 | 低（预期） | `gate.sh all` 因此恒非零——这是 §4.3 的**正确**行为，非缺陷 | T1/T13/T11 落地后自然转绿；探测口径见 D4 |
| R3 | 覆盖率排除项 ①③ 在 T0a 为空集 | 低 | "排除生效"只能由**配置一致性**（TC-AC4-2）验证，不能由覆盖率数字变化验证 | 已在 README 与 Issue §4.4 一致地如实说明；T1/T9 起填入并保持断言 |
| R4 | 骨架期 `#![allow(dead_code)]` 豁免 | 中 | 若沉淀为永久豁免则违反 §4.5 | `ci-check` 的 allow 清单 + `GATE_ALLOW_LIST_STRICT=1` 机械判定；M1a 收口时必须为 0 |
| R5 | 四类未实现门禁的探测路径属 T0a 约定 | 低 | 后续任务若采用不同命名，需同步更新探测 | 已在 `gate.sh` 文件头注明同步义务；判据文字不得放宽 |

未完成项：**无**（T0a-1~T0a-5 全部 done；未提交 `push`/PR/merge——按流程由主 Agent 执行）。

### 10.1 分支覆盖率口径：裁定记录（C，仅限 T0a）

#### ① 证据（命令 + 原始输出）

```console
$ cargo llvm-cov --workspace --branch
warning: --branch option is unstable
warning: --branch flag requires nightly toolchain; consider using `cargo +nightly llvm-cov`
error: the option `Z` is only accepted on the nightly compiler
error: process didn't exit successfully: `rustc ... -C instrument-coverage -Z coverage-options=branch --cfg=coverage` (exit status: 1)

$ rustc --version
rustc 1.96.0 (ac68faa20 2026-05-25)
```

固定工具链下覆盖表的 Branches 列为 `-`（无分支数据）；本期骨架代码亦**无任何分支点**，故分支阈值在本期**无可判定对象**。

#### ② C 的适用范围

**仅限 T0a**。不得据此推断 T1 及以后免测分支覆盖率。

#### ③ 待业主裁定项（A/B/C）

**必须在 T1 真实分支代码出现前定案**（阈值口径涉 R6，不由实现方自定）：

| 选项 | 内容 | 代价 / 影响 |
| --- | --- | --- |
| A | 覆盖率门禁单独用**夜间构建**取分支数据（其余门禁与构建仍固定 1.96.0） | 不降低判据、机械可判定；需安装**固定日期的 nightly**，且覆盖率数字可能随工具链略变 |
| B | 分支阈值改为**等价可测判据**（如区域 100% + 关键路径分支用例清单核验） | 无需 nightly；但**等价于改判据**（涉 **R6**），需业主批准 |
| C（**本期已取**） | M1a 暂只判行/区域覆盖，分支阈值**延后** | 最简单；但**延后了原定标准**，需在 Issue/Epic 记录 |

#### ④ 当前实现行为（不得变动）

`gate.sh coverage` 在非 nightly 工具链下**显式打印**"分支覆盖数据不可用（`-Z coverage-options=branch` 仅 nightly）→ 阈值口径待裁定"，**不静默跳过**；`rust-toolchain.toml` 仍固定 `1.96.0`；**未安装任何 nightly 工具链**。

#### ⑤ 裁定来源与时间

主 Agent（supervisor）对 `need_decision` 的回复，2026-09-13；裁定原文要点已逐条落入本节 ①~③ 与本表 R1 行。

## 11. 复现命令（任何人可复跑）

```bash
git checkout chore/4-workspace-skeleton
cargo build --workspace && cargo test --workspace && cargo clippy --workspace -- -D warnings && cargo fmt --check
./scripts/check-deps.sh
./scripts/gate.sh all                  # 期望：GATE SUMMARY  passed=3 failed=0 not_implemented=4；退出码 1
./scripts/negative-tests.sh            # 期望：NEGATIVE TESTS SUMMARY  passed=10 failed=0（需工作区已提交且干净）
GATE_ALLOW_LIST_STRICT=1 ./scripts/gate.sh ci-check   # 期望：退出码 1（M1a 收口判据，当前 13 个豁免文件）
```
