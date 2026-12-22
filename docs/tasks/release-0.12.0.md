# Release Note — 0.12.0（官方技能可更新层 + 工具面瘦身 + 本地用户文档）

> **状态：已发布（2026-12-22）** ——发布门（round 2）passed=5 failed=0 not_implemented=0 manual=1，本文件为发布门（B 轨）唯一文档产出。
> 独立评审（MANUAL 步）已执行，报告见 [`docs/tasks/release-0.12.0-review.md`](release-0.12.0-review.md)（评审方产出，实现者不预填结论）；
> round 1 的 8 条 finding 已在打 tag 前逐条处置（处置表见 §4），round 2 发布门在修复后重跑为全绿。
> tag `v0.12.0` 已推送（指向 `def59b6`，即发布门通过的那棵树）；`release/0.12.0` 已合并进 `main`（`d246188`）并删除。
> GitHub Release 已发布但**显式非 latest**：本版缺解包守卫，`/releases/latest` 保持指向修复版 `v0.12.1`。

- 版本：`0.12.0`（Cargo.toml 已抬升 0.11.1 → 0.12.0）
- 用户友好版：`0-12-0`
- Tag：`v0.12.0`
- 分支：`release/0.12.0`
- 触发条件：**业主明示**（2026-12-22 会话选 C：开新发布门批次）
- 日期：2026-12-22

## 1. 批次范围

```console
git log --oneline v0.11.1..HEAD   # 16 commits（含 1 个 merge）
```

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `e271202` | feat(tools): S1 工具面瘦身——`mcp_` 前缀工具缺省 `deferred`，`tool_search` 命中上限 12 |
| 2 | `a980267` | feat(skills): S2 技能层三子目录扫描（official / community / user） |
| 3 | `4c9ee2e` | refactor(skills): S3 移除编译进二进制的内置技能层 |
| 4 | `097c00f` | test(cli): 技能 copy 与生效模型两族测试与全局语言态隔离 |
| 5 | `1a2a423` | test(cli): 补 S8 验收②（复制后 `/skills` 两层条目） |
| 6 | `cc867aa` | feat(onboard): S5 官方技能拉取 + 增量覆盖率判据（业主批准） |
| 7 | `7b9eb7c` | test(gate): TC-G-4c 改用真实 git 仓库夹具 |
| 8 | `68aa9c1` | feat(skills): S6 `/update skills` 斜杠命令（与 CLI 同路径）+ ADR-065 |
| 9 | `9b5e88a` | feat(skills): S7 启动后台检查官方技能更新 |
| 10 | `70f63fe` | feat(docs): S9 本地用户文档（6 篇随二进制落盘 `~/.soxbot/docs/`） |
| 11 | `15bdc0d` | feat(prompt): S10 基座提示 v9 → v10（一句英文指针） |
| 12 | `bccbe93` | merge: `feat/tool-surface-defaults` → main（S1–S10 收口） |
| 13 | `bd6abd0` | feat(onboard): OAuth 授权 URL 始终打印、Qwen 新端点、订阅型 OAuth（ChatGPT / Gemini Code Assist） |
| 14 | `914a1dc` | docs(onboard): Google OAuth client 凭据来自环境变量 |
| 15 | `24826b4` | docs(deploy): 平台矩阵记录发布二进制的分发路径 |
| 16 | `ff7ec79` | docs(release-0.11.1): 关闭 0.11.1 发布清单 |
| 17 | `0c443b0` | docs(release-0.11.1): 记录业主的发布裁定并关闭 MANUAL 步（tag 指向） |
| 18 | `chore(release)` | 本提交：版本号 0.11.1 → 0.12.0 + ADR-066 + 本 Release Note |

> 第 13–17 项是 0.11.1 发布后的收尾提交（tag `v0.11.1` 指向 `0c443b0`），随本批入库。
> 真正的新能力批次是第 1–12 项（S1–S10，`feat/tool-surface-defaults` 分支 11 笔 + 合并提交）。

**范围统计**（`git diff --shortstat v0.11.1..HEAD`，量于 `bccbe93`）：**57 文件，+7554 / −430**；
其中源码 + 脚本 + 版本面（`crates/* scripts/* Cargo.toml`）：**44 文件，+6843 / −405**；
文档面（`docs/*` + `README.md`）：**13 文件，+711 / −25**。

> 数字随提交变动（本 Release Note 自身的修改也在 diff 里）；以本节标注的提交为准。

**主要变化（按主题）**：

| 主题 | commit |
| --- | --- |
| 工具面瘦身：`mcp_*` 缺省 `deferred`（120k token → 正常量级）+ `tool_search` 命中上限 12 | `e271202` |
| 技能体系三层化：`official` / `community` / `user`；移除编译进二进制的内置层 | `a980267` `4c9ee2e` |
| 官方技能更新通道：`soxbot update skills` / `--skills`（HTTPS tarball，不要求 git）+ `/update skills` + 启动后台检查 | `cc867aa` `68aa9c1` `9b5e88a` |
| 本地用户文档：6 篇随二进制 `include_str!`，落盘 `~/.soxbot/docs/` + 系统提示 v10 指针 | `70f63fe` `15bdc0d` |
| 增量覆盖率判据 `coverage_increment_enforce`（业主批准；整体阈值 94% 不下调） | `cc867aa` `7b9eb7c` |
| OAuth 跟进：授权 URL 始终打印 + 订阅型 OAuth（ChatGPT Responses / Gemini Code Assist） | `bd6abd0` `914a1dc` |
| 文档 / 版本号 / ADR | `24826b4` `ff7ec79` `0c443b0` `chore(release)` |

**用户可见变化**（相对 v0.11.1）：

- **工具面**：装了 MCP server 的用户，`mcp_*` 工具默认**不进** system prompt，模型用 `tool_search`
  检索后按需加载；内建 14 个工具仍全量注入。要恢复旧行为，在 `config.json` 的
  `tools.exposure` 里把工具名显式写 `"full"`。
  （根因：单个 MCP server 可达数百工具，实测 288 个工具 → 477.8 KB tool JSON ≈ 12 万输入 token。）
- **技能**：不再有编译进二进制、不可改的内置技能；7 条既有技能已推送到 `soxbot/skills`，
  由 `soxbot update skills` 拉到 `~/.soxbot/skills/official/`。
  层序 `official → community → user → workspace → extra`；`/skill copy <id>` 把 official / community
  技能复制到 `user/` 层再改。平铺旧布局 `<id>/SKILL.md` **仍扫为用户层**（无需搬家）。
- **新命令**：`soxbot update skills`（= `soxbot update --skills`）；TUI 里 `/update skills`。
- **启动提示**：TUI 启动时后台查一次官方技能更新，有更新/离线各回一行提示，**不改文件、不阻塞启动**。
- **本地用户文档**：`--init` 与启动时把 6 篇配置手册写到 `~/.soxbot/docs/`（版本一致时不重写，改过不会被覆盖）；
  系统提示里只放一句指针指向该目录（不内联正文）。
- **OAuth**：授权 URL 始终打印；Qwen 端点迁至 `auth.qwen.ai`；新增 ChatGPT（订阅）与
  Gemini Code Assist 两条流。Gemini 的 Google OAuth client 须由用户自行导出
  `SOXBOT_GOOGLE_OAUTH_CLIENT_ID` / `SOXBOT_GOOGLE_OAUTH_CLIENT_SECRET`（仓库不内嵌凭据）。

**ADR 变动**：新增 **ADR-065**（`/update skills` 命令面）、**ADR-066**（0.12.0 契约兼容说明）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-22 | `bash scripts/gate.sh all`（于 `15bdc0d` / `= bccbe93` 树） | passed=11 failed=0 not_implemented=0 |
| 2026-12-22 | `bash scripts/gate.sh all`（经 `release-gate.sh` round 1，于 `2b055bd` 树） | passed=11 failed=0 not_implemented=0 |
| 2026-12-22 | `bash scripts/gate.sh all`（经 `release-gate.sh` round 2，于 `6d4a8bb` 树，评审整改后） | passed=11 failed=0 not_implemented=0 |

> 轻轨把完整验证推到发布前，故本批期间的定期全量门禁记录是**必需的防漂移证据**。
> 本批每一切片提交前均跑过该切片受影响门禁（见 `docs/tasks/fastlane.md` 逐条记账）。

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.12.0
```

运行于 `6d4a8bb`（工作树干净，分支 `release/0.12.0`，独立评审整改后），耗时 575.9s，`rc=0`。
（round 1 于 `2b055bd` 跑出同一组结论，563.6s；round 2 因整改触及 `crates/*` 而重跑，以下是 round 2 的原文。）

`RELEASE GATE SUMMARY` 原文：

```text
GATE SUMMARY  passed=11 failed=0 not_implemented=0
CONTRACT COMPAT SUMMARY  passed=3 failed=0 warned=0
NEGATIVE TESTS SUMMARY  passed=92 failed=0 skipped=0
NEGATIVE TESTS NOT-APPLICABLE  count=4（判据真源为内部流程文档，不随开源仓库分发 ⇒ 不计 passed/failed，不读作通过）
RELEASE GATE SUMMARY  version=0.12.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

**`not_implemented` 处置**（必填，二选一）：

- [x] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

> **不得**把 `not_implemented` 读作"通过"。接受与否必须由业主在此**明示**。

**覆盖率证据（GATE-ALL coverage 步）**：区域覆盖 **94.02%**（round 1，下限 94%）/ **94.06%**（round 2，整改后重测）✓；增量判据「本次无新增生产区域 ⇒ 不适用」。

> **⚠ 增量判据对本批的诚实边界（独立评审 M1 指出，2026-12-22 补记）**：
> 本批 0.12.0 的 `coverage_increment_enforce` **没有对 S1–S10 那 7803 行改动求过值**——
> 该判据本身是在本批内（`cc867aa`）随 S5 引入的，运行发布门时它的基线
> `origin/main` 已含 `bccbe93`（S1–S10 全部内容）⇒ `git diff base HEAD` 对
> `crates/*/src/*.rs` 为空 ⇒ 判据打印 `NO_ADDED_PROD_REGIONS` 并放行。
> 该判据对**分支上的切片门禁**生效——只有在 `git merge-base origin/main HEAD` 与 `HEAD`
> 之间确实存在 `crates/*/src/*.rs` 新增区域时，它才会求值。**任何已经把代码并回 `main`
> 之后再跑的门禁**（本批就是这个形态：`bccbe93` 先并 `main` 再推 `origin/main`，
> 随后才在 `release/0.12.0` 上跑发布门）本判据仍会打印 `NO_ADDED_PROD_REGIONS`。
> 即：它不是「第一批之后自动生效」，而是「基线落后于改动时才生效」。
> S1–S10 期间该切片的实际覆盖证据不是这条判据，而是每一切片提交前**逐条**测得的
> 区域覆盖（94.00–94.02%）与新增生产代码覆盖（**95.47–98.37%**；下限值来自 S10
> `15bdc0d`，最高值来自 S5 `cc867aa`），逐条记在 `docs/tasks/fastlane.md`。
> **不得**把本节的「增量判据不适用」读作「本批新增代码已被该判据验证」。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立评审子代理（reviewer 角色，只读，独立于实现者） |
| 评审范围 | `git diff v0.11.1..HEAD`（61 文件，+7803/−437，量于 `8fe3576`） |
| 结论 | 以 `docs/tasks/release-0.12.0-review.md` 为准（实现者不预填）；round 1：**0 blocker / 1 major / 4 minor / 3 nit**，评级 C 78/100；round 2 复评（§7）：**可发布，0 blocker / 0 major / 1 minor / 2 nit，评级 B 87/100** |
| 产出文件 | `docs/tasks/release-0.12.0-review.md` |
| 未决 finding | 无 blocker；以下 finding 已在打 tag 前处置（见下行） |

**finding 处置（实现者陈述，不代替评审结论）**：

| finding | 严重度 | 处置 |
| --- | --- | --- |
| M1 增量覆盖率判据未对本批求值、但 §3 把它写成门禁证据 | major | 已处置：§3 补「诚实边界」块说明该判据引入于本批内（`cc867aa`）⇒ 基线已含 S1–S10 ⇒ `NO_ADDED_PROD_REGIONS`，对下一批起生效；S1–S10 的实际覆盖证据逐条在 `fastlane.md`（区域 94.00–94.02%，新增生产 96.12–98.37%） |
| n2 `skills.rs` 两条 `#[test]` 叠在同一函数上 ⇒ S2 层序验收测试**从未被测试框架收集** | nit | **已修**（代码）：拆回两条各自完整（S2 doc + `#[test]` 归位到它自己的函数）；修后实跑 `cargo test -p soxbot-core --lib s2_layer_subdirectories_scan_into_their_own_sources` → `1 passed` |
| m2 「内建 15 个工具」与 `TOOL_TABLE` 实际 14 项不符 | minor | **已修**：Release Note §1 的数字更正为 **14**（仍为硬编码——那是给人读的事实陈述，不给机器用）；两处代码注释（`runtime/run.rs`、`tools/registry.rs`）改为**不写死数字**，断言继续由 `tool_names().len()` 派生（不造第二个真源）。全仓复核：`15 个` 仅剩两处无关命中（`tui_session.rs` 的调用点数、§4 本表引用 round 1 原文） |
| n1 `main.rs` 整段重复注释 | nit | **已修**（删重复两行） |
| m1 官方 tarball 解包无路径遍历 / 符号链接守卫 | minor | 转轻轨待办（记 `fastlane.md`）；当前上限：压缩体 16 MiB（`http_get_bytes` 限长）+ 只从 codeload 固定域名取 |
| m3 S7 启动检查线程无 `JoinHandle` / 回收 | minor | 转轻轨待办；有界：`timeout_global(6s)` + 单次请求 |
| m4 TC-G-4c 夹具 hunk 行号手算（2..3） | minor | 转轻轨待办 |
| n3 `updated_at` 在时钟异常时写 0 | nit | 转轻轨待办（不参与判定，仅 trace） |

## 5. 评分与评级

- 评级：**由评审方在 `docs/tasks/release-0.12.0-review.md` §6 给出**（实现者不预填、不改写）。
  评审 round 1 的原始评级：**C（需修改后放行）78 / 100**，并注明「若 M1 的文档增补在打 tag 前落地，
  可上调至 B（88）并放行」。
- 得分：同上（以评审文件为准）。
- 扣分台账（评审方原始记录，实现者照抄不改）：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-12-22 | 发布门 round 1 | M1 记录失实 | −12 | 独立评审子代理 |
| 2026-12-22 | 发布门 round 1 | m1 解包无守卫 | −4 | 独立评审子代理 |
| 2026-12-22 | 发布门 round 1 | m3 线程无回收 | −3 | 独立评审子代理 |
| 2026-12-22 | 发布门 round 1 | m4 夹具行号手算 | −2 | 独立评审子代理 |
| 2026-12-22 | 发布门 round 1 | n2 S2 验收测试失活 | −1 | 独立评审子代理 |

> **实现者不做自我评分**：M1（−12）与 n2（失活测试，已修并实跑复验）已在 §4 处置，
> 但「处置是否足以改变评级」属评审方判定，不由实现者上调。

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① `mcp_*` 缺省 deferred 改变既有用户行为（装了 MCP 的用户看不到工具，需 `tool_search`）；② 内置技能层移除后，未跑过 `update skills` 的用户技能列表为空（既有用户技能不受影响）；③ 新增 `~/.soxbot/docs/` 写盘面（版本一致时不写，失败只告警不阻断） |
| 早期信号 | 启动后提示无技能（官方未安装）；模型看不到 MCP 工具；`/skills` 段头从 `builtin N` 变为 `official N`；`config.json` 未改却少了工具 |
| 回滚方案 | tag 未打前 `git reset`；tag 后 `git revert` 本批提交。本批无协议改动（L3 零 proto），无需数据迁移；用户侧回滚只需 `git checkout` 到 `v0.11.1` 的二进制（`~/.soxbot/` 下的 `docs/` 与 `skills/official/` 为新增目录，回滚后可留可删） |
| 已知未闭环 | ① 官方技能仓库 `soxbot/skills` 中 `to-backlog` / `socratic-plan` / `subagent-orchestration` 三篇正文含**本仓路径**（跨仓库内容需另案改写）；② 实账号验证 ChatGPT / Gemini OAuth 未做（订阅模型清单暂复制 API key 条目）；③ `crates/core/skills/` 目录已成孤儿（S3 后无引用），是否删除未决；④ 既有 time-based flake `attach_watch_approval_answer_roundtrip`（20s deadline，`crates/cli/tests/cli_entry.rs`，本批未触碰）；⑤ 独立评审 4 条未在本批修的 minor/nit（m1 解包路径守卫 / m3 线程回收 / m4 夹具行号 / n3 `updated_at` 退化值）已转轻轨待办并记 `fastlane.md`；⑥ **增量覆盖率判据的适用边界**（见 §3 「诚实边界」块）：它只在「`merge-base` 与 `HEAD` 之间有新增生产区域」时求值；代码先并回 `main` 再跑发布门的批次形态下会打印 `NO_ADDED_PROD_REGIONS`，届时须按本批的处理方式在 §3 如实留痕 |
| 发布后处置（2026-12-22，轻轨 `5893eac` / `4b6989c`） | 上表 ①③⑤ 已闭环，②④⑥ 仍开放：① `soxbot/skills` 三篇正文已去本仓化（`4369352`：具体路径标注为 soxbot 默认值、按"角色"而非"位置"命名、项目专有机制改为条件式），并删掉 `crates/core/skills/`（②③）——删除前逐篇比对确认其内容在官方仓库中完整保留（4 篇逐字相同，3 篇差异正是上述去本仓化，即官方版本更新）；⑤ 四条 minor/nit 全部处置（m1 加解包前条目名校验 + `copy_dir` 拒非普通文件 + 拷贝失败回滚 `official/`；m3 `JoinHandle` 经 Drop 守卫回收，覆盖全部退出路径；m4 夹具 hunk 由 `git diff` 实测并断言等于手算值；n3 `updated_at` 改 `Option`，见 **ADR-067**——该改动落在不可逆面清单的路径近似盲区，故未走自动契约判定而由 ADR 显式登记）。② **实账号 OAuth 验证**仍需真实订阅账号；④ 既有 flake 未触碰；⑥ 判据边界本身不变。 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（round 2，于 `6d4a8bb`：passed=5 failed=0 not_implemented=0 manual=1）
- [x] 独立评审完成且无未决 finding（round 1 全量评审 + round 2 复评，见 `release-0.12.0-review.md`；
  round 2 结论 **可发布 B 87/100**，0 blocker / 0 major；1 minor + 2 nit 已在本批以文字修订收口）
- [x] `not_implemented` 已由业主明示接受（或本批无）——本批**无** `not_implemented`
- [x] 版本号已按规则递增并提交（0.11.1 → 0.12.0，`2b055bd`）
- [x] tag 已创建并推送（`v0.12.0` 指向发布门通过的 `def59b6`，已推送到 `origin`）
- [x] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
- [x] GitHub Release 已创建并上传 4 平台资产 + `SHA256SUMS.txt`（`v0.12.0`，**显式非 latest**：`/releases/latest` 保持指向修复版 `v0.12.1`）

## 8. 分发产物台账（GitHub Release `v0.12.0`）

构建基线：tag `v0.12.0`（annotated → `def59b6`）；四目标各自从该 tag 独立构建，**未复用** v0.12.1 产物
（校验和与 0.12.1 全部不同，见下）。`SOXBOT_BUILD_HASH=def59b6` 注入，版本形态 `soxbot 0.12.0-def59b6`。

| 平台 | 架构 | 资产 | 构建方式 | 大小 | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| macOS | arm64 | `soxbot-aarch64-apple-darwin.tar.gz` | 本机 `cargo build --release` | 7,093,213 | `c6865c82926fa7f0dfa12da77e73b34c2829e49dd7b6c08b05dd69df16ccf313` |
| macOS | x86_64 | `soxbot-x86_64-apple-darwin.tar.gz` | 本机交叉 `cargo build --release --target` | 7,444,790 | `0671533fcb90748fb67206871d728f758b85bdcae304ef0daee0d5b419f71cdd` |
| Linux | x86_64 | `soxbot-x86_64-linux.tar.gz` | `cargo zigbuild --target x86_64-unknown-linux-gnu.2.17` | 6,912,942 | `3857c77d311b0863745af9cc3e7868e26527d8cedbd9e2e39f6378cd658c3f87` |
| Linux | aarch64 | `soxbot-aarch64-linux.tar.gz` | `cargo zigbuild --target aarch64-unknown-linux-gnu.2.17` | 6,441,976 | `f8619b35910697b1cbb27f0238b6f1c0dac63a14748599e9e00ee304ec1f8372` |

校验文件 `SHA256SUMS.txt`（388 字节）随 Release 上传。

**发布形态决策（如实记录）**：本版 GitHub Release **显式设为非 latest**（`gh release create --latest=false`），
因本版缺解包守卫（见 §6 已知边界 1）；`/releases/latest` 必须指向修复版 `v0.12.1`，否则
`curl -fsSL https://sox.bot/install.sh | sh` 会装出带缺陷的版本。实测 `gh api .../releases/latest` → `v0.12.1`。

**验收证据（实跑，非声明）**：

1. **版本形态**：本机实跑 `soxbot --version` → `soxbot 0.12.0-def59b6`。
2. **归档形态**：`tar -tzf` 仅一个条目 `soxbot`；解包后实跑通过。
3. **线上端到端**：从 `releases/download/v0.12.0` 直取 `SHA256SUMS.txt` 与资产，比对 SHA-256 → `CHECKSUM OK (v0.12.0)`。

**未覆盖（如实记录）**：同 0.12.1——本机 Rosetta 不可用且无容器，`x86_64-apple-darwin` 与两个 Linux 目标
只做构建与形态核验（`file`），未在对应架构实跑。
