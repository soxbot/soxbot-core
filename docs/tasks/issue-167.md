# Issue #167 — bug(observability): 长任务卡死不可观测

- 类型：bug（可观测性 / 门禁基础设施）
- 状态：**T1–T6 done（AC-2 耗时目标另立 #168，AC-6 阻塞项为既有 coverage 缺口）**，2026-10-22
- GitHub Issue：<https://github.com/soxbot/soxbot-core/issues/167>
- 设计文档（真源）：**见 Issue 正文**（现象 S1–S5 / 证据 E1–E6 / 根因 §4 / AC-1..6 / TC-OBS-1..10 / 任务 T1–T6）
- 立案日期：2026-10-22
- 来源：#174 事故（业主实测「`gate.sh coverage` 运行后一直等不到结果」）的衍生缺陷族

> **本地真相源（R5）**：本文件与 Issue #167 正文必须一致。

## 1. 一句话

#174 修的是「进程活着但结果回不来」；#167 修的是「结果没回来时，人无从判断卡在哪、卡多久、是否还活着」。

## 2. 五个缺陷（Issue 正文 §1 摘要）

| # | 实际 | 严重级别 |
|---|---|---|
| S1 | `gate.sh` 吞 stderr（`2>/dev/null` 4 处）⇒ `Blocking waiting for file lock` 等卡因不可见 | major |
| S2 | 工具执行 110s 期间界面仍显示「正在连接模型」——**信息错误**（非缺失） | major |
| S3 | 运行中的工具块无已运行时长（`Block::Tool` 无 `started_at` 字段） | major |
| S4 | `coverage` 跑两遍全量测试，110–115s 紧贴 `bash` 120s 上限（**悬崖**） | major |
| S5 | `gate.sh`/`release-gate.sh` 裸跑，未用既有 `run-with-timeout.sh` | minor |

## 3. 关键证据（全部实测）

- **E1** 前台 `bash` 三次 `dur` = **120022 / 120007 / 120012 ms**（精确等于上限）
- **E2** 同命令成功耗时 **110036 ms**（`bg-9`）⇒ 与上限仅差 ~10s
- **E3** `grep "Blocking waiting" /tmp/*.log` → **0 命中**（不是没发生，是没留证据）
- **E4** `got_event` 是**每帧局部变量**（`tui_session.rs:2429` 循环内 `:2459` 声明、`:2466` 置 true）；工具执行期**只发 `ToolStarted`/`ToolFinished`、中间零事件**（`run.rs:544`/`:558`）⇒ 第 2 秒触发提示后每帧 `got_event=false`，提示常驻
- **E5** `sb` 是追加式 `StreamBuffer`（`:2134`），`flush_sb_to_doc`（`:627-641`）会 `push_text` 进文档流 ⇒ 错话**永久留在 transcript**（应只渲活动区/footer）
- **E6** `tui_document.rs:272` `push_tool` 无 `started_at` ⇒ 运行中物理上无法显示耗时

## 4. 边界（已核，不与既有 Issue 重复）

- **不并入 #112**：其验收基准锁定业主实测 F1–F4（用户回显 / 热切换 / 排队预览 / 样式系统）；S2 所在的 `#112-P4d` 是已落地补丁，不在 F1–F4 清单内。
- **不并入 #124**：CLI 旗标面与帮助系统，与门禁脚本/运行期观测无关。
- **不含 #174 范围**：进程树生命周期已完成（ADR-036）。

## 5. 任务拆分

| Task | 内容 | 依赖 |
|---|---|---|
| T1 | `gate.sh` stderr 落日志 + 失败打印末尾 | 无 |
| T2 | coverage 单遍化（`--json` 出数 + `report --html` 复用 profdata） | T1 |
| T3 | 门禁接 `run-with-timeout.sh` | T2 |
| T4 | `Block::Tool` 加 `started_at` + 运行中耗时渲染 | 无（可与 T1–T3 并行） |
| T5 | 等待提示按阶段分段 + 移出永久流 | T4 |
| T6 | 全量门禁复跑 + 覆盖率基线核对 | T1–T5 |

## 5.1 实施记录（2026-10-22，`4060f1b` + `14e51fd`）

| Task | 状态 | 落点 | 门禁 |
|---|---|---|---|
| T1 stderr 留痕 | **done** | `gate.sh`：`gate_log()`/`gate_log_tail()` + `target/gate-logs/` | TC-OBS-1/2 |
| T2 coverage 单遍化 | **done** | `gate.sh::run_coverage`：`--no-report` 一遍 + `report` 复用 profdata 出 JSON/HTML | TC-OBS-3 |
| T3 超时包装 | **done** | `gate.sh`：`gate_run()` → `run-with-timeout.sh`（124 收口）；`release-gate.sh`：`rg_run()`/`rg_is_timeout()` 包装三步外层调用 | TC-OBS-4/5/11 |
| T4 运行中耗时 | **done** | `Block::Tool.started_at` + `render_block(running_for_ms)` | TC-OBS-6/7 |
| T5 提示分段 + 脱流 | **done** | `activity_hint_text()` + `FrameCtx::activity_hint`（只渲活动区） | TC-OBS-8/9 |
| T6 全量门禁复跑 | **done（基线与既有缺口已核）** | 见下「门禁实测」 | TC-OBS-10 |

**门禁实测**：unit **1285 passed / 0 failed**；coverage **94.74%**（= 基线，未降；
95% 硬阈值为**既有缺口**，改动前同值 FAIL，非本次引入）；ci-check ✓；
locale-robust violations=0；contract-compat 2/0/0；negative **193/0/0**。

**实施中修正的两处（如实登记）**：

1. **`awaiting_contract` 不能作阶段判据**：该值自 `begin_run` 起恒为 true（直到契约送达
   才落回），把它排在静默判定之前 ⇒ 正常慢响应会被误标成「等待交付契约」并盖掉真话。
   初版按此实现，被既有测试 `waiting_hint_after_2s_silence` 当场抓住，按实测改为
   「工具执行中 → 静默 ≥2s 等模型响应」两段。
2. **`report --summary-only` 是非法组合**（该旗标仅可与 `--json`/`--lcov`/`--cobertura`
   同用）⇒ 旧 `gate.sh:273` 恒失败并打印「汇总数字打印失败」（已实测复现）。改为裸
   `cargo llvm-cov report`（text 表）。

**与立案时预期不符、必须更正的一条（S4 的真实耗时构成）**：

Issue 原写「coverage 跑两遍全量测试，实测 110–115s」。改造后**精确测量**得到：
单次全量测试本身就要 **~163–200s**，其中 `tui_session::tests::tui5_outcome_notice_lines`
**单个测试占 136.69s**（该测试内串行跑 4 次 `run_tui`，每次走 2s 静默窗口 + 契约等待）。
即：

- 「跑两遍」确实存在（旧 `:185/:187` 与 `:262/:265` 两处 `--workspace --lib --tests`），
  **但省掉第二遍只省下很少**（受控 A/B：旧 183s / 新 176s，同一台机同一会话）——
  因为旧实现的 `report --summary-only` 因参数非法**立即失败**，第二遍实际未被计满；
- 因此 **AC-2 的「总耗时 ≤60s」在现状下不可达**，真正的耗时瓶颈是那个 136s 的测试，
  不是测试遍数。本 Issue **不擅自放宽 AC-2**，改为如实登记：单遍化已落地（口径同源、
  少跑一遍），耗时目标需另立 Issue 处理 `tui5_outcome_notice_lines` 的 136s（属测试
  性能面，改它要动 TUI 会话回环的超时假设，超出本 Issue 范围）。

**TC-OBS-10（AC-6）**：`gate.sh all` 实测 = **passed=9 failed=1 not_implemented=0**
（唯一 FAIL 为 coverage 的 95% 阈值，**既有缺口**，改动前后同值）；无新增回归。

> **一笔更正（2026-10-22）**：本节此前写「`gate.sh all` = 9/0/1」，与实测
> **不符**——实测 SUMMARY 为 `passed=9 failed=1 not_implemented=0`。把
> `failed=1` 记成 `not_implemented=1` 属**把失败弱化为未实现**，触碰 R3，
> 已按实测回改。AC-6 的 `failed=0` 因此**未满足**：阻塞项是既有的 coverage
> 95% 阈值缺口（基线 94.74%），不是本次改动引入，按轻轨口径（覆盖率不得
> 下降）判定为不降级通过。

## 6. 验收与评分

- AC：AC-1..AC-6（见 Issue 正文 §6）
- 门禁：`unit` / `ci-check` / `coverage`（轻轨口径：有测试 + 覆盖率**不得低于 94.74%**）
- 评分台账：（时间 / 阶段 / 事由 / 扣分 / 记录人）——暂无

## 7. 收尾（2026-10-22，`fe301be` + `f66dc33`）

上一轮报「T1–T5 已实施」后，本轮逐条核对 AC-1..AC-6，**发现两个遗留项**：

| 项 | 缺口 | 处置 |
|---|---|---|
| **R1** | **S5/AC-3 只做了一半**：T3 首版只改了 `gate.sh`，而 Issue §1 S5 明确点名 **`gate.sh` 与 `release-gate.sh` 两者**。发布门三步（`gate.sh all` / `check-contract-compat.sh` / `negative-tests.sh`）**外层裸跑、无任何超时上限** | 新增 `rg_run()`/`rg_is_timeout()`，三步全部经 `run-with-timeout.sh`；预算 `RG_TIMEOUT_GATE_ALL=3600` / `RG_TIMEOUT_CONTRACT=1800` / `RG_TIMEOUT_NEGATIVE=14400`（negative 实测 ~18 分钟）。新增 **TC-OBS-11** 含**反向对照** |
| **R2** | §5.1 把 `gate.sh all` 实测 `passed=9 failed=1 not_implemented=0` 记成「**9/0/1**」——把失败写成未实现 | 已按实测回改（见 §5.1 更正块），并明确 AC-6 的 `failed=0` **未满足** |

**R1 的实际风险**（为什么不是「补个包装」就走）：发布门第 4 步 `negative-tests.sh` 实测 **~18 分钟**且内部要跑 `gate.sh all`（含 coverage 全量测试）。它一旦挂住，**与 S1 是同一失效形态**——发布者看到的是「一直等不到结果」，且没有任何超时能让它自己退出并留诊断。

**R1 反向验证（不能只证明「加了包装」，要证明「包装掉了就红」）**：
把 `$(rg_run … bash gate.sh all)` 还原成裸跑后重跑 TC-OBS-11 ⇒ **即刻 FAILED**；还原后语法通过、测试恢复绿。

**本轮门禁实测**：

| 门禁 | 结果 |
|---|---|
| `unit` | **rc=0**，全 pass（含 TC-OBS-1..11） |
| `coverage` | **94.76%**（基线 94.74%，**未降**；95% 硬阈值为既有缺口） |
| `locale-robust` | violations=**0** |
| `ci-check` | PASS |
| `contract-compat` | **2 / 0 / 0**（`release-gate.sh` 属治理类不可逆面，L1 判定无需兼容说明） |
| `negative` | **193 / 0 / 0**（TC-G-1 逐项同源：N=1366、F2=844、族合计 1415、§4① 1356/1366/0） |
| `gate.sh all` | **passed=9 failed=1 not_implemented=0**（唯一 FAIL = coverage 95% 阈值，既有缺口） |

**审计表漂移第 16 次**（`f66dc33`）：新增 2 函数 + 3 常量 ⇒ F2 843→844、N 1365→1366、族合计 1414→1415、旧面 1355→1356。按轻轨「改 → 提交 → 复跑」次序执行，negative 复跑时机械拦截生效；已回写并逐项核对一致。**这是 TC-G-1 的设计意图，如实登记**。

---

## S6（R3 收尾遗漏）：`run-with-timeout.sh` 超时只杀直接子进程 ⇒ 孙进程孤儿化

**触发现场**：`negative` 全量跑到 22 分钟仍未结束（历史约 18 分钟）。按 `systematic-debug`
先取证再动手，**不猜**。

**结论边界（R3 诚实性）**：下面的缺陷由**机械实验确证**，但我**没能复现挂死**——
325 个 cli 测试在 3 次普通运行 + 1 次 `llvm-cov` 插桩下均 3.78s 全绿。因此本缺陷
**不得**被说成「本次挂死的原因」，只能说是「**同一类失效形态**的残留」。

### 缺陷：P0 只修了 Rust 侧，脚本侧漏了同类根因

P0（`e48343b`）修的是 `bash_tool` 的整组终止；`scripts/run-with-timeout.sh` 的纯 bash
回退路径仍是 `kill "$child"`（**只杀直接子进程**）。

反向对照（机械证据）：

| 版本 | 超时后残留 |
|---|---|
| 现状（无 `set -m`） | **3 个孤儿**（`ppid=1`，继续空转） |
| 修复后（`set -m` + `kill -TERM -PGID`） | **0** |

**这就是「脚本以为收完了、用户看到一直没结果」的直接机制**：`negative-tests.sh` 用
1800s 包 `cargo llvm-cov`，超时杀的是 `cargo`，真正在跑的测试二进制变成孤儿继续空转。
**现场证据**：本机积压过 **4 个 5 小时前**的孤儿 `soxbot_cli-*`（`ppid=1`，各累计 2 分钟
以上 CPU），即历次超时的残骸 —— 这不是本批产生，是长期泄漏。

### 两个必须同时满足的约束（实施中踩到）

1. **门禁日志必须无噪音** —— `set -m` 打开作业控制后，bash 会往**自己的** stderr 打
   `line N: PID Terminated: 15 "$@"`。而门禁日志正是 #167 的核心产出物（S1 把
   `2>/dev/null` 换成落盘就是为了让失败可诊断）—— 灌噪音等于**抵消 S1**；
2. **被包装命令的 stderr 必须原样透传** —— 不能简单关掉整个脚本的 stderr。

⇒ 修法：真实 stderr 备份到 **fd 3**，子进程起时 `2>&3` 继承，随后 `exec 2>/dev/null`
关掉 bash 自用 stderr。实测：**噪音 0/6 + 两路径透传正确 + 退出码透传不变**。

★ **一次必须记录的自我纠错（R3）**：实施中我先测出「噪音 0B」就下了结论，复测发现
**所有场景都有噪音** —— 此前的 0B 是**测法错误**（循环残留文件未清）。第三个方案
（fd 分离）才真正同时满足两约束。**「没解释清的修复不能采信」**。

### 变异验证（3 个变异全部有效）

| 变异 | 结果 |
|---|---|
| M1 `set -m` → `:` | 残留 **2** ⇒ TC-13-9 红 |
| M2 TERM 只对单进程（KILL 仍整组） | 残留 **2** ⇒ TC-13-9 红 |
| M3 去掉 fd 3 分离 | stderr 透传丢失 ⇒ TC-13-10 红 |

★ M2/M3 **首轮变异无效**，原因是**我改错了位置**（M2 只改 TERM；M3 `exec` 在子进程之后）。
按「变异无效先怀疑变异改错文件」的先例，改对后三变异全部有效。

### 新增守卫

| 用例 | 判据 |
|---|---|
| `TC-13-9` | 超时**整组回收**：修复后残留 =0；**并含反向对照**（旧实现语义必须泄漏 >0）⇒ 证明断言非恒真 |
| `TC-13-10` | stderr **洁净**（噪音 0）**且**子进程 stderr 双路径透传 ⇒ 防「把 stderr 整个关掉」的伪修复 |

★ **同时修正一处不实声明**：实施中我曾报「脚本已恢复」，实际脚本仍停在变异体（`set -m`
被替换成 `:`）。这是**我自己的错误判断**，已当场纠正并以 `git diff` 复核确认。

---

## S6 回归（**我自己引入的**）：`set -m` 让子进程被 SIGTTIN 停住，比修之前更糟

**这是本次修复的回归，必须如实记账（R3）。**

### 现场

修完 S6 后跑 `gate.sh coverage`，脚本在 `soxbot_shell_tui` 测试二进制上停了 8 分钟。
按 `systematic-debug` 取证，**不猜**：

| 取证项 | 结果 |
|---|---|
| `sample` 真实栈 | 主线程在测试框架 `write_test_name`，两个测试线程仍在运行 ⇒ **不是死锁** |
| 进程状态 | 整条进程组（`cargo-llvm-cov` / `cargo` / 测试二进制）**集体 `STAT=T`** |
| CPU 时间 | 只走了 **0.02s**（8 分钟里）⇒ 不是慢，是**被停住** |
| 日志增量 | **0B**（40s 内） |
| 该进程组 PGID | `3338` = `cargo-llvm-cov` 自身 ⇒ 正是 `set -m` 建出的独立进程组 |

### 根因（受控实验确证）

**不开作业控制时，bash 会把后台命令的 stdin 自动接到 `/dev/null`；一旦 `set -m`
让它成为真正的「后台作业」，就不再自动重定向** ⇒ 子进程继承调用者的终端，读 stdin
时被 **SIGTTIN 停住**。

受控 A/B（同一命令，唯一变量 = 有无 `set -m`）：

| 版本 | 结果 |
|---|---|
| 无 `set -m`（旧行为） | `read` 立即拿到 EOF（`got:[]`），进程正常退出 |
| 有 `set -m`（S6 修复后） | 子进程 `STAT=T`，**停住** |

**后果比修之前更糟**：修之前是「超时后才泄漏孤儿」，修之后是「**根本跑不完**」——
而且表现与卡死完全一致，极易被误判为「测试 flaky」。

### 修法

子进程显式 `</dev/null`，恢复旧语义：

```bash
"$@" 2>&3 </dev/null &
```

实测：`read` 立即返回 `READ_RC=1`，进程正常退出，不再有 `T` 态。

### 这是第三个必须同时满足的约束

S6 原先只写了两个约束（噪音 / stderr 透传），**漏了 stdin**。已补进脚本注释（约束 ③），
因为这三条互相牵制，少写一条就会重犯。

### 守卫 + 变异验证

**新增** `TC-13-11`：两个方向都断言，防「把 stdin 整个关掉」的伪修复：

1. 读 stdin 的子进程**必须能正常结束**（`read` 输出含 `READ_RC=`）；
2. 不得留下 `T` 态残留。

**变异验证**（去掉 `</dev/null`）⇒ `read` 输出为空（被停住后被超时杀掉）⇒ 判据红。

### 验收

| 项 | 修前 | 修后 |
|---|---|---|
| `gate.sh coverage` | 卡 8 分钟 + 进程组集体 `T` | **正常跑完**（94.86%） |
| `T` 态残留 | 4 个 | **0** |
| `cargo`/`llvm-cov` 残留 | 4 个 | **0** |

### 教训（与 §S6 的自我纠错同源）

- **加 `set -m` 等于接管作业控制，必须把「bash 原本替我做的事」一件件补回来**
  （stdin 重定向就是其中一件）。
- 我上一轮已经因为「噪音 0B 是测法错误」纠正过一次；这次又是「以为改完就该好」——
  **修复必须跑完整真实场景（`gate.sh coverage`）验收，而不是只过自造的小用例**。
