# Release Note — 0.13.0（minor：安全加固 L1–L4 + longrun 稳定性 S1–S5 + #224 后台任务孤儿化收口）

> **状态：发布门通过**——本文件为发布门（B 轨）唯一文档产出；第 3/4/5 节已回填。
> MANUAL 评审结论见 `docs/tasks/release-0.13.0-review.md`（出处与业主裁决见 §4）。

- 版本：`0.13.0`
- 用户友好版：`0-13-0`
- Tag：`v0.13.0`
- 分支：`release/0.13.0`
- 触发条件：业主明示（「发布新版本」）+ `release/*` 分支
- 日期：2026-12-27

## 1. 批次范围

```console
git log --oneline v0.12.4..HEAD
```

`v0.12.4..HEAD` 共 16 笔，其中 2 笔属于 0.12.4 收口（非本批）：`9662fab5` 合并、
`484484b0` 清单勾选。**本批 = 第 3–16 笔，共 14 笔**（`589c5bcc..96207e91`）：

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `589c5bcc` | fix(provider): 流内 error 对象产出结构化失败，不再静默落成零事件（S1） |
| 2 | `aa455042` | fix(agent,cli): 终局零交付守卫——有 stop 无正文无完整工具调用不再谎报成功（S2） |
| 3 | `02d43b6b` | feat(core,runtime,cli): 父 Run 纳管——run.idleTimeoutSecs + TrackedKind::Model 生产者 + is_failure 消费点（S3） |
| 4 | `d771422f` | feat(runtime,cli,core): 运行级守护三面统一 + 看门狗判死（S4，ADR-094） |
| 5 | `27369196` | fix(runtime,core,cli): 等审批不算卡住 + 审批超时单一键 + git 工具超时（S5） |
| 6 | `63f54f47` | feat(core,runtime): 安全 L1 工件边界——敏感工件门 + 会话哨兵 + 出域形态比对（S6，ADR-095） |
| 7 | `ff8fa038` | docs(principles): threat-matrix 新增 §5 模型侧威胁面（S6 / ADR-095） |
| 8 | `e977752b` | feat(core): 安全 L3 上游可信——baseUrl 强制 https + 响应 model 比对接线（S7，ADR-096） |
| 9 | `4bf1b637` | fix(core): journal 回放白名单全集对账（S11 拆雷，plan-context-injection-and-audit） |
| 10 | `595b97b0` | feat(core): 安全 L2 上下文注入设防——聊天模板标记换形中和（S8，ADR-097） |
| 11 | `0164c754` | feat(core,runtime,cli): 安全 L4 安全事件审计——SecurityEvent + journal security.event（S9，ADR-098） |
| 12 | `0c8e01ea` | feat(core): 契约缺口修复——Lane C 放行不再静默（S10，plan-context-injection-and-audit） |
| 13 | `ed255728` | fix(core,cli): Run 结束清理杀的后台任务——持久回显 + 归因降噪（#224 §5.1+§5.2） |
| 14 | `96207e91` | fix(core,runtime): 孤儿化后台任务 journal 留痕——bg.task.orphaned 事件行 + transcript 消息行（#224 §5.3-A） |

**范围统计**（本批 14 笔 `484484b0..96207e91`，实测）：

| 区间 | 文件 | 行 |
| --- | --- | --- |
| 本批 14 笔 | **45** | **+9078 −587** |

逐面（本批 14 笔）：`crates/` 38 文件 **+8440 −587**、`docs/` 7 文件 **+638**。

> 数字是 `484484b0..96207e91` 的实测；随 HEAD 前进（本 Note / bump 提交）会变，
> **范围归属不依赖数字**，依据是逐笔 `git show --stat`。

**用户可见变化**（相对 v0.12.4）：

1. **安全 L1 工件边界**：敏感工件（凭据类路径）默认拒绝读取/出域；会话哨兵防内容外带；出域形态比对拦截异常上行（ADR-095）。
2. **安全 L2 上下文注入设防**：工具输出中的聊天模板标记换形中和，注入指令不再冒充系统位（ADR-097）。
3. **安全 L3 上游可信**：provider baseUrl 强制 https（本地回环除外）；响应 model 与请求比对，防上游调包（ADR-096）。
4. **安全 L4 安全事件审计**：拒绝/放行/出域拦截统一落 `security.event` journal 行，事后可查（ADR-098）。
5. **longrun 稳定性 S1–S5**：流内错误不再静默零事件；终局零交付不谎报成功；父 Run 空闲纳管（`run.idleTimeoutSecs`）；运行级守护三面统一 + 看门狗判死（ADR-094）；等审批不算卡住、审批超时单一键。
6. **#224 后台任务孤儿化收口**：Run 结束清理杀的后台任务有持久回显（黄线 + `sb` 行，不再被按键清除/30s 自吞）；死因归因区分「我方终止」与真实异常，不再误报「机器资源不足」；孤儿化事件落 journal（`bg.task.orphaned`）+ transcript。
7. **契约缺口**：Lane C 放行不再静默；journal 回放白名单全集对账。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-12-27 | `bash scripts/release-gate.sh --version 0.13.0`（步骤 2 GATE-ALL = `gate.sh all`） | 见第 3 节回填 |

> 如实登记：本批期间（2026-12-25 ~ 2026-12-27）**未单独跑过** `gate.sh all`——
> #224 两笔按轻轨只跑了受影响门禁（unit / coverage / ci-check / i18n）。
> 按模板要求「期间未跑过 ⇒ 必须在发布门之前补跑一次并记录」，本批以发布门步骤 2
> （GATE-ALL）作为补跑，结果回填于第 3 节。

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.13.0
```

**round 1–3**（2026-12-27 23:00 ~ 23:50）：**均未跑完**——宿主回收会话进程组时门禁
进程被信号 15 连带杀死（日志分别停在 GATE-ALL / NEGATIVE 中段，无 SUMMARY）。
属执行环境问题，非门禁失败；期间完成的唯一完整 `gate.sh all`（22:56，`passed=11 failed=0`）
跑在 ADR-099 之前的树上且 NEGATIVE 未在最终树上通过，**不作为本批证据**。

**round 4**（2026-12-27 23:51 → 12-28 00:04，于 `bd90d1fd`，以 `nohup` 脱离进程组运行，
日志 `target/release-gate-0.13.0-r4.log`）——**通过**：

```text
RELEASE GATE SUMMARY  version=0.13.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

- **1 PREFLIGHT**：工作区干净；Release Note 存在。
- **2 GATE-ALL**：`passed=11 failed=0 not_implemented=0`（rc=0；unit / coverage / conformance /
  smoke / perf / e2e / ci-check / standard / locale-robust / mapping / i18n 全过）。
  coverage：区域覆盖 94.20% ≥ 94% ✓，新增生产区域 95.02% ≥ 90% ✓。
- **3 CONTRACT**：`check-contract-compat.sh` rc=0（L2 由 ADR-099 满足；L3 无 `.proto` 改动；
  L4 conformance rc=0，C-1~C-6）。
- **4 NEGATIVE**：`NEGATIVE TESTS SUMMARY passed=100 failed=0 skipped=0`（rc=0）。
  此前 round 中 TC-AC3-2 M2 的下游红系 BEFORE 轮 coverage 被既有插桩 flaky
  （`Unrecognized option: 'p'` 族，fastlane L628/L827）打红、coverage.json 未产出所致；
  round 4 全量通过，该 flaky 未复现。
- **5 MANUAL**：见 §4。

**`not_implemented` 处置**：**本批无**（round 4 为 `not_implemented=0`）。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | **主会话（实现者本人）**——独立评审子代理三次派发均被业主取消；业主于批准点以 A 方案裁决：认可主会话评审 + 业主亲审 findings。出处已在评审文件头部如实声明，本表不自称独立评审 |
| 评审范围 | `v0.12.4..bd90d1fd` 的 diff（安全绕过面 / 资源泄漏 / 架构越层 / 回归风险，逐文件读 diff） |
| 结论 | **APPROVE**——无 B/M 级 finding；2 条 m + 1 条 n |
| 产出文件 | `docs/tasks/release-0.13.0-review.md` |
| 未决 finding | **无阻塞项**。m-1（G-1）：`run.idleTimeoutSecs` 默认 600s→300s，建议发布后一周观察误杀率（已登记 §6 风险与早期信号）；m-2（G-2）：coverage 插桩 flaky 族建议另立 Issue 跟进（非本批引入）；n-1（G-3）：注入词表边界为 ADR-097 已登记的诚实边界 |

## 5. 评分与评级

- 评级：**B（良好）**——功能与集成全通过（发布门五步全绿、NEGATIVE 100/0/0）、无 B/M 级
  finding；未达 A 的原因：① MANUAL 评审出处不独立（业主 A 方案裁决接受，但独立性打了折扣）；
  ② 2 条 m 级跟进项未闭合（G-1 观察期未满、G-2 未立案）。
- 得分：**85 / 100**
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| — | — | 无投机取巧 / 伪造 / 绕过流程类扣分事件（round 1–3 的中断为宿主进程组回收，非流程违规，已如实登记于 §3） | 0 | 主 Agent |

> 85 = 满分 100 − 评审独立性折损 10 − m 级跟进未闭合 5（评级映射 B：80–89）。

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① 安全 L1/L2 的判定面可能误伤正常操作（敏感门拒绝合法读取 / 中和误标正常文本）——早期信号 = 用户报「读不了/被拦截」类反馈；② `run.idleTimeoutSecs` 新默认值可能误杀长任务——早期信号 = 任务无故被判 idle 终止；③ baseUrl https 强制可能打断自定义 http 上游（本地回环已豁免） |
| 早期信号 | journal `security.event` 行密度（L1/L4 落痕可直接查）；TUI 黄/红事件线频率；`gate-logs` 与运行日志中的 idle/watchdog 判定行 |
| 回滚方案 | tag `v0.13.0` 之前为 `v0.12.4`（`9662fab5`）；单提交 revert 本批不可行（14 笔联动），回滚 = 检出 `v0.12.4` 重新构建分发。配置面新增键（`run.idleTimeoutSecs`、审批超时等）在旧版本被忽略，无迁移残留 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（**round 4**，`bd90d1fd`，`passed=5 failed=0 not_implemented=0 manual=1`；round 1–3 因宿主进程组回收未跑完，见 §3）
- [x] 独立评审完成且无未决 finding（主会话四维评审 + 业主 A 方案裁决；无 B/M finding，2 m + 1 n 均已登记处置 —— 见 §4）
- [x] `not_implemented` 已由业主明示接受（或本批无）—— **本批无**（round 4 为 `not_implemented=0`）
- [x] 版本号已按规则递增并提交（0.12.4 → 0.13.0，`y` 段，Epic 级批次）
- [x] tag 已创建并推送（`v0.13.0`，annotated，指向 `3c6a47a6`）
- [x] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）
- [x] GitHub Release 已创建并上传四平台资产（`v0.13.0`，**latest**；5 资产：4 个 `.tar.gz` + `SHA256SUMS.txt`；台账见 §8）

## 8. 分发产物台账（GitHub Release `v0.13.0`）

构建基线：tag `v0.13.0`（annotated → `3c6a47a6`）；四目标从该 tag 的临时 worktree
（`/tmp/soxbot-rel-0130`，detached HEAD `3c6a47a6`）独立构建。`SOXBOT_BUILD_HASH=3c6a47a6` 注入，
产物版本形态 `soxbot 0.13.0-3c6a47a6`（完整版 `x.y.z-{hash}`，符合 §5）。配方与 v0.12.3 §8 相同。

| 平台 | 架构 | 资产 | 构建方式 | 大小 | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| macOS | arm64 | `soxbot-aarch64-apple-darwin.tar.gz` | 本机 `cargo build --release -p soxbot-cli` | 7,211,013 | `25dbffe12eee1717f79e465a827f4c948b49f4161a0bad547465d61e7fb7cbf6` |
| macOS | x86_64 | `soxbot-x86_64-apple-darwin.tar.gz` | 本机交叉 `cargo build --release --target` | 7,596,070 | `75cce4bba51584a914b6282937fb2c42ea41911af2226fd3748a2216c29299a3` |
| Linux | x86_64 | `soxbot-x86_64-linux.tar.gz` | `cargo zigbuild --target x86_64-unknown-linux-gnu.2.17` | 7,038,913 | `4117a64343d32e11088e1df192c5a4dff1b79ba79c16118dcb7cf6411e201078` |
| Linux | aarch64 | `soxbot-aarch64-linux.tar.gz` | `cargo zigbuild --target aarch64-unknown-linux-gnu.2.17` | 6,548,180 | `ee938d080abd32c7dc7f90b66958aadd24b2a83b7c5578a6898955087749e52e` |

校验文件 `SHA256SUMS.txt` 随 Release 上传。**设为 latest**：
`gh api repos/soxbot/soxbot-core/releases/latest` → `v0.13.0`（实测）。
注：v0.4.0–v0.10.0 / v0.12.4 的补录 Release 均建为 `--latest=false`（无二进制资产，避免打断安装器下载通道）；本版为其后首个带资产的版本。

**验收证据（实跑，非声明）**：

1. **版本形态**：本机 `aarch64-apple-darwin` 产物实跑 `./soxbot --version` → `soxbot 0.13.0-3c6a47a6`。
2. **归档形态**：`tar -tzf` 四个资产**均只有一个条目 `soxbot`**。
3. **二进制形态**：`file` 实测 —— arm64 Mach-O、x86_64 Mach-O、x86_64 ELF（pie）、aarch64 ELF（pie）。
4. **glibc 上限**：`objdump -T` 实测两 Linux 目标最高 `GLIBC_2.17`，与平台矩阵「≥ 2.17」一致。
5. **线上端到端**：按 `web/install/install.sh` 逻辑实跑 —— `/releases/latest` 解析下载基址 →
   取 `SHA256SUMS.txt` → 取资产 → 比对 SHA-256（`OK`）→ 解包 → 冒烟 `soxbot 0.13.0-3c6a47a6`。
6. **平台大小一致**：`gh release view v0.13.0 --json assets` 的 5 项 size 与上表逐一相符。

**未覆盖（如实记录）**：本机无 Rosetta 执行环境与容器，故 `x86_64-apple-darwin` 与两个 Linux 目标
**只做了构建与二进制形态核验**（`file` / `objdump`），未在对应架构实跑（与 v0.12.0–v0.12.3 既有口径一致）。
## 9. 追加：Windows 资产（#223，2026-12-30）

原 §8 台账为 4 个 Unix 资产。2026-12-30 追加 Windows x64 资产（Issue #223 AC-2 的验收前置），
详见 [ADR-130](../design/decisions/adr-130-windows-ac2-release-asset-and-installer-live.md)。

| 平台 | 架构 | 资产 | 构建方式 | 大小 | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| Windows | x86_64 | `soxbot-x86_64-pc-windows-msvc.zip` | Windows 11 主机 `cargo build --release --workspace`（`SOXBOT_BUILD_HASH=8ed499c5`） | 6,977,278 | `ffd0278619c54a23889be54e49346a1d9d47bc8501f29e22c528de82d332cb45` |

**基线差异（如实登记，不隐瞒）**：该资产从 `8ed499c5` 构建，**不是** tag `v0.13.0`（→ `3c6a47a6`）——
Windows 移植（#223 M1–M5）在 v0.13.0 之后落地，该 tag 树里没有 Windows 代码
（`crates/runtime/src/transport.rs` 不存在）。四个 Unix 资产仍从 tag 构建、未受影响。
`SHA256SUMS.txt` 由 388 字节增为 488 字节（4 Unix 行 + 1 Windows 行）；两个安装器各按资产名取自己的行。

**AC-2 验收（真机实跑）**：干净 Windows 11 x64 —— `irm https://sox.bot/install.ps1 | iex`
→ 解析 latest `v0.13.0` → 下载 → **`checksum OK`** → 装至 `%LOCALAPPDATA%\soxbot\soxbot.exe`
→ 用户 PATH 追加 → `soxbot --version` 输出 `soxbot 0.13.0-8ed499c5`（rc=0）。

**同批顺带**：`scripts/build-windows-release.sh` 补 `SOXBOT_BUILD_HASH` 注入（commit `8ed499c5`）——
此前产出的版本行无 hash 段，违反 AGENTS.md §5；网站侧 `public/install.ps1` 上线
（`https://sox.bot/install.ps1` 原返回站点首页 HTML，无法安装）。
