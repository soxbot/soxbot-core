# soxbot（soxbot-core）

> 当前状态：**M1a 功能齐备**（Epic [#3](https://github.com/soxbot/soxbot-core/issues/3)：T0a–T13 完成；协议/会话/装配/Provider/工具沙箱/执行循环/TUI/CLI/契约全部落地，工作区 371 测试全绿、`gate.sh all` 10/0/0）。
> 剩余：真云/真机**验收批次**（真云用例已脚本化，执行需 `SOXBOT_API_KEY`；走查手册 [docs/design/e2e-walkthrough.md](docs/design/e2e-walkthrough.md)）。

---

## 快速开始

### 一键安装（源码构建，要求 Rust 1.96+）

```bash
bash scripts/install.sh             # cargo install --path crates/cli + 冒烟自检（幂等，可重跑）
soxbot --version                    # 验证：输出完整版本号 x.y.z[-{hash}]
```

或直接 `cargo install --path crates/cli`（产物 `~/.cargo/bin/soxbot`）。三平台支持矩阵与依赖面见 [docs/design/deploy/platform-matrix.md](docs/design/deploy/platform-matrix.md)；Homebrew 摊子评估（暂缓，待裁定）见 [docs/design/decisions/adr-candidate-homebrew.md](docs/design/decisions/adr-candidate-homebrew.md)。

### 初始化

```bash
cargo build -p soxbot-cli          # 产物 target/debug/soxbot

export SOXBOT_API_KEY=<你的凭证>   # 真云凭证（jingyuan）
soxbot --init                      # 生成 ~/.soxbot/config.json（defaultModel 即所用模型）
cd <你的项目>                       # workspace = 进程 cwd（沙箱边界）

soxbot -p "统计 src 下 TODO 数量并写入 docs/todos.md"      # 非交互：bash 默认 deny-bash（agent 改方案或上报）
soxbot -p "修复 flaky 测试" -a     # -a = 显式 auto-approve（§4.12；报告中声明）
soxbot                             # 无参进 TUI（7 态；内联审批 y/a/n；Esc 取消）
```

- **交付契约**：每次 Run（含失败）必出 `① 结论：/② 产物：/③ 未完成/风险：` 三项。
- **门禁**：`scripts/gate.sh all`（10/0/0）；性能聚合 `scripts/perf.sh`（`--full` 含 30s 全样本吞吐）。
- **e2e/冒烟真云执行**：`scripts/e2e.sh --real`、`scripts/smoke.sh --real`（凭证 fail-closed：无 key 不伪造结果）。

---

## 0. 测量规格的唯一真相源

> **所有性能、冒烟、一致性门禁的测量方法、样本量与判定阈值，唯一真相源是
> [Epic #3 §4.11「门禁测量规格」](https://github.com/soxbot/soxbot-core/issues/3)。**
> 门禁脚本、`NOT IMPLEMENTED` 占位输出、本文档与任何测试报告**都不得另起炉灶**，
> 也不得自行发明判据；判据文字与 `scripts/gate.sh` 中的 `gate_criteria()` 必须逐字一致。

门禁「已实现」判据表的唯一真相源是 [Issue #4 §4.3](https://github.com/soxbot/soxbot-core/issues/4)。

---

## 1. 环境要求

| 项 | 值 | 说明 |
| ---- | ---- | ---- |
| Rust 工具链 | **1.96.0** | 由 `rust-toolchain.toml` 固定（`channel = "1.96.0"`） |
| 组件 | `rustfmt`、`clippy`、`llvm-tools-preview` | 同上文件声明；`llvm-tools` 是覆盖率工具前提 |
| 覆盖率工具 | `cargo-llvm-cov` | `cargo install cargo-llvm-cov` |
| CI | **无（禁止）** | 铁律 R1：不得引入 GitHub Actions / 任何托管 CI 配置 |

首次准备（本地）：

```bash
rustup toolchain install 1.96.0
rustup component add rustfmt clippy llvm-tools-preview
cargo install cargo-llvm-cov
```

---

## 2. 构建与测试

```bash
cargo build --workspace                                  # 编译
cargo test --workspace                                   # 单测（骨架用例）
cargo clippy --workspace -- -D warnings                  # lint（警告即失败）
cargo fmt --check                                        # 格式（rustfmt.toml）
cargo run -p soxbot-cli -- --version                     # → soxbot 0.1.0-dev
```

`soxbot --version` 打印占位版本 `0.1.0-dev`（正式版本号机制 → M1b）。
骨架期其余调用**故意以非零退出并提示"尚未实现"**——不伪装成功。

---

## 3. 门禁（一条命令）

```bash
./scripts/gate.sh all      # 七项全跑，输出固定汇总格式
```

输出固定格式（供机械解析）：

```text
GATE SUMMARY  passed=N failed=M not_implemented=K
```

**退出码语义**：存在任一 `failed` 或 `not_implemented` → 非零；全通过 → 0。

三态语义（判据表见 [Issue #4 §4.3](https://github.com/soxbot/soxbot-core/issues/4)）：

| 状态 | 输出 | 退出码 |
| ------ | ------ | -------- |
| 判据**未满足**（未实现） | `NOT IMPLEMENTED: <门禁名> 缺失: <判据项>` + 逐项缺失清单 | 非零 |
| 判据满足但**执行失败** | `[FAIL] <门禁>` + 失败详情 | 非零（计入 `failed`） |
| 判据满足且执行通过 | `[PASS] <门禁>` | 0 |

> 两侧都防：既不允许"未实现就 `exit 0`"（虚设门禁），也不允许"一律非零"（哑巴门禁）。

### 3.1 单项门禁

```bash
./scripts/gate.sh unit          # cargo test --workspace（判据：存在 ≥1 测试目标）
./scripts/gate.sh coverage      # cargo llvm-cov → target/coverage/（判据：工具可运行并产出报告）
./scripts/gate.sh ci-check      # 7 类已知 CI 路径不存在（R1）+ allow 清单检查
./scripts/gate.sh conformance   # T1 起：一致性用例集 C-1~C-6
./scripts/gate.sh smoke         # T13 起：冒烟脚本 + Epic #3 §4.11 断言点
./scripts/gate.sh perf          # T11/T2 起：Epic #3 §4.11 四类指标 harness
./scripts/gate.sh e2e           # T13 起：端到端脚本 + 目标文件 diff 断言
```

T0a 期状态：`unit` / `coverage` / `ci-check` 已实现（返回 0）；
`conformance` / `smoke` / `perf` / `e2e` **未实现**（非零 + 缺失判据项），因此
`./scripts/gate.sh all` 在 T0a **必然非零**——这是正确行为，不是缺陷。

### 3.2 依赖方向检查

```bash
./scripts/check-deps.sh
```

数据源只有 `cargo metadata --no-deps`；断言 6 个 crate 的**内部**依赖边**等于**白名单
（[Issue #4 §4.2](https://github.com/soxbot/soxbot-core/issues/4)）：

```text
cli / shell-tui → protocol → runtime → core → host
```

| crate | 允许的内部依赖 |
| ------- | ---------------- |
| `soxbot-host` | 无（叶节点） |
| `soxbot-protocol` | 无（叶节点） |
| `soxbot-core` | `soxbot-host` |
| `soxbot-runtime` | `soxbot-core`、`soxbot-host`、`soxbot-protocol` |
| `soxbot-shell-tui` | `soxbot-protocol` |
| `soxbot-cli` | `soxbot-protocol`、`soxbot-runtime` |

**断言对象 = 内部 crate（本 workspace 的成员）；外部依赖不参与方向断言**：

| 依赖类别 | 判定依据 | 是否参与方向断言 |
| -------- | -------- | ---------------- |
| **内部** | 依赖名 ∈ workspace 成员（`cargo metadata --no-deps` 的 `packages`） | ✅ 参与（等值断言白名单，**不得放宽**） |
| **外部** | `path` 字段**缺失**且 `source` 非 null（registry / git） | ❌ 不参与；但会被**显式列出**并打印 `source` |
| **未分类** | `path` 依赖但**不属于** workspace 成员（如指向仓库外的独立 crate） | ❌ 不参与，但 **fail-closed 上报**（要求先在 Issue #4 §4.2 登记判据） |

> 说明（判据语义，2026-09-13 修复）：registry 依赖在 `cargo metadata` 里**没有** `path`
> 字段（不是 `null`），因此分类必须区分「字段不存在」与「值为 null」。
> 此前版本把**所有**依赖（含外部 crate）都当作内部依赖断言，导致 `serde` 之类的
> 外部依赖被误报为「白名单外内部依赖」并在 T1 阻塞门禁；现已修正为仅断言内部边
> （回归用例：`TC-AC2-3` ~ `TC-AC2-6`）。
> 脚本同时打印 `解析自校验 OK packages=… dependencies=…（内部边=… 非内部依赖=… 未分类=…）`，
> 依赖计数与原始 JSON 计数不一致时 **fail-closed**（防「看不见依赖」的假阴）。

违规（反向边 / 跨层跳跃 / 白名单外内部依赖 / 缺少白名单依赖 / 白名单未登记的内部 crate /
未分类依赖）→ 非零并逐条打印。**外部依赖既不误报也不被静默忽略**（列出 + 计数）。

### 3.3 负向用例（可复跑）

```bash
./scripts/negative-tests.sh
```

前置：工作区必须**已提交且干净**（脚本在临时 `git worktree` 中注入故障，不污染工作区）。
用例（[Issue #4 §5](https://github.com/soxbot/soxbot-core/issues/4)）：

| 用例 | 内容 | 期望 |
| ------ | ------ | ------ |
| TC-AC2-2 | 注入 `core → shell-tui` 违规依赖 | `check-deps.sh` 非零并指出违规边（内部断言不放宽） |
| TC-AC2-3（补充·正向） | 注入**外部依赖** `serde = "1"` | `check-deps.sh` **exit=0**（不误报），且把 serde 列为「非内部依赖」 |
| TC-AC2-4（补充·防假阴） | 同上状态检查依赖计数 | 依赖总数 **+1**、内部边数**不变**、解析自校验通过（外部依赖「被看见但不参与断言」） |
| TC-AC2-5（补充·fail-closed） | `path` 依赖但不属 workspace 成员 | 判为「未分类依赖」并 **非零**（不静默放过） |
| TC-AC2-6（补充·组合） | 外部依赖 + 内部违规并存 | **只报内部违规**（`VIOLATION` 恰 1 条，serde 不误报） |
| TC-AC3-2 | 注入「必通过桩」（未实现门禁的探测+执行体恒真） | 汇总 `passed+1` / `not_implemented-1`（证明三态计数真实工作） |
| TC-AC3-3 | 人为令 `cargo test` 失败 | `gate.sh unit` 非零且计为 `failed`（与 `not_implemented` 区分） |

---

## 4. 覆盖率机制

- 工具：`cargo-llvm-cov`（行 + 分支）。
- 阈值（本期只建配置，达标判定在 S5/S6）：行 ≥ 95%、分支 ≥ 90%。
- 报告落盘：`target/coverage/html/index.html`（由 `./scripts/gate.sh coverage` 生成）。
- 排除清单载体：`scripts/coverage-ignore.txt`（**每行一个正则**；空行与 `#` 注释不参与匹配）。
- 排除清单 = ① + ③（[Issue #4 §4.4](https://github.com/soxbot/soxbot-core/issues/4)）：
  ① protobuf 生成绑定（`/protobuf/`、`/OUT_DIR/`、`\.pb\.rs$`，T0a 期为空集）；
  ③ 平台样板（CLI 参数纯声明，T0a 期为空集，T9 起填具体文件）。
  **② derive 展开产物已被业主显式放弃，不得写入清单。**
- 清单一致性（字符串级）：

  ```bash
  ./scripts/check-coverage-ignore.sh   # TC-AC4-2；缺项/多项 → 非零并打印 diff
  ```

- **变更排除清单或降低阈值必须重新申请**（红线 R6）。

---

## 5. 骨架期豁免（`#![allow(dead_code)]`）

骨架期每个 `.rs` 文件都带：

```rust
#![allow(dead_code)] // TODO(remove-allow): 骨架期占位豁免，M1a 收口时必须删除本属性（Issue #4 §4.5）
```

`./scripts/gate.sh ci-check` 会列出全部带 `#![allow(dead_code)]` 的文件与
`TODO(remove-allow)` 标注，并检查二者**成对**（不成对 → 非零）。

```bash
GATE_ALLOW_LIST_STRICT=1 ./scripts/gate.sh ci-check   # M1a 收口判据：清单必须为空
```

默认（不加该环境变量）为 informational，因为骨架期豁免是**允许**的；但 M1a 收口时清单必须归零。

---

## 6. 目录结构

```text
Cargo.toml            # workspace（resolver = "3"）
rust-toolchain.toml   # 固定 1.96.0
rustfmt.toml          # 仅 stable 选项
crates/
  protocol/           # 协议（T1）
  core/{session,prompt,provider,tools,agent}/   # Core 五个模块（T3~T6/T12）
  host/  runtime/  shell-tui/                   # 其余层
  cli/                # 可执行入口 soxbot
tests/                # 工作区级测试资产（e2e 用例：tests/e2e/，scripts/e2e.sh 聚合）
bench/                # §4.11 性能指标落位表（scripts/perf.sh 聚合）
scripts/
  gate.sh                 # 门禁总入口（10 门禁：unit/coverage/conformance/smoke/perf/e2e/ci-check/standard/locale-robust/mapping）
  smoke.sh                # 冒烟（TC-AC10-1 五断言；--real 真云）
  e2e.sh                  # e2e 聚合（--real 真云；用例在 tests/e2e/）
  perf.sh                 # 性能聚合（--full 含 30s 全样本吞吐）
  check-deps.sh           # 依赖方向检查
  check-coverage-ignore.sh# 排除清单字符串级断言
  negative-tests.sh       # 负向用例（临时 worktree）
  coverage-ignore.txt     # 覆盖率排除清单
```

---

## 7. 规则入口

- 铁律与文档地图：[AGENTS.md](AGENTS.md)
- 工作流：[docs/agents/templates/workflow.md](docs/agents/templates/workflow.md)
- 测试门禁与评分：[docs/agents/templates/testing-gates.md](docs/agents/templates/testing-gates.md)
- 红线：[docs/principles/red-lines.md](docs/principles/red-lines.md)
- 任务追踪：[docs/tasks/issue-4.md](docs/tasks/issue-4.md)
