# ADR-012：分期与验证门禁（spike 清单 + 里程碑）

- 状态：`accepted`
- 日期：2026-09-12
- 关联：adr-006、adr-007（已否决）、adr-008、adr-009、adr-013、adr-014

## 修订记录

| 版本 | 变更 | 依据 |
| ------ | ------ | ------ |
| v1 | 7 项 spike（SP1–SP7）+ M1–M7 | 初版 |
| **v2** | **SP7（CJK IME）取消**——原生控件使 IME 不再是风险项；**SP6 转化**为「各平台原生打包/签名/公证基线」，折叠进 M2/M6 里程碑 Epic，**不单独立案**（避免孤儿 Issue）；**SP2 由 [Issue #2](https://github.com/soxbot/soxbot-core/issues/2) 取代**（细化为两条候选渲染路径的对比） | [adr-013](adr-013-ui-strategy-native-per-platform.md)；Issue #1 关闭并重新立案为 Issue #2 |
| **v3** | **M1 内部拆为 M1a/M1b/M1c**（M1a 最小可用闭环、M1b 可靠干活、M1c 可扩展自用，见 [Issue #3](https://github.com/soxbot/soxbot-core/issues/3)）；**SP5 分期**（前缀稳定 → M1a；cache hit 率与成本量化 → M1b）；**SP1 口径**（M1a 以 Rust↔Rust 实测过阈值，跨语言一致性验证 → M2 前） | Issue #3 立案（S1）+ 业主决议 |
| **v4（当前）** | **Issue #2 的执行时点确定：`M1a 收口后、M2 之前`**——#2 决定 ADR-006 的 **L2（预览渲染路径）**，是 M3+ 媒体类 Studio（Office Desk 之后的 Drawer / Sound / Director）的前置；不阻塞 M1a。排期已同步到 Issue #2 评论与本 ADR | 业主批准（2026-09-13） |
| **v5** | **M1a/M1b/M1c 三行登记**（M1 改汇总行）+ 关联补 `adr-014` + 悬空 SP2 引用改指 Issue #2 | 业主裁定 R-a=A（2026-09-14）+ 拆解审计（见本 Issue） |
| **v6（当前）** | **SP1/SP5 M1a 实测证据落档**（决策 1「spike 结论必须落文档」）：新增「M1a 实测证据」节——SP1 三判据全过（Rust↔Rust 口径不变）+ SP5 前缀 byte-identical 可判定过；背压与 cache-hit 量化按口径留 M1b | [Epic #3](https://github.com/soxbot/soxbot-core/issues/3) T11/#84、T13/#85、T14/#86 |

## 背景

本项目的工程量级（参照实测：单个 CLI agent 约 **105,700 行**自有代码）与跨端广度（Rust core + 5 个 GUI + 媒体引擎 + 编排 + 调度 + 记忆 + 策略）意味着：**在未验证关键假设前做工期估算都是猜测**。

同时，本仓库工作流已确立"**门禁先于实现**"原则（见 [testing-gates.md](../../agents/templates/testing-gates.md)）：测试与验证用例应在实现前落地。

## 决策

1. 先执行 **7 项 spike**，每项有**可判定的通过标准**；spike 结论必须落文档（作为对应 ADR 的验证证据）。
2. **里程碑顺序锁定**：CLI/TUI（M1）→ 首个 GUI 外壳（M2）→ 办公视图（M3）→ 图片编辑器（M4）→ 时间线 Studio（M5）→ Windows（M6）→ 移动端 attach（M7）。
3. **M2 与 M4 为强门禁节点**：M2 需原生打包/签名基线；M4 需 Issue #2 的 L2 决议。不通过则调整方案，**不得带病推进**。
4. spike 代码可丢弃；结论与证据必须保留。

## Spike 清单（门禁）

| Spike | 内容 | 通过标准 | 阻塞 |
| ------- | ------ | ---------- | ------ |
| **SP1** 协议往返 | Rust daemon ↔ JVM（或 Dart）客户端；流式事件/取消/背压 | 首事件延迟 < 30ms；1000 events/s 无丢失；取消后 100ms 内停止且活动任务数=0（**M1a 以 Rust↔Rust 实测**；跨语言 → M2 前） | M1a / M2 |
| **SP2** 预览渲染与音画同步 | VideoToolbox 解码 → `CVPixelBuffer` → GPU 纹理（力争零拷贝） | 1080p60 稳定播放，CPU 占用可接受；60 秒多轨跳转漂移 < 1 帧 | **已由 [Issue #2](https://github.com/soxbot/soxbot-core/issues/2) 取代** |
| **SP3** 时间线 UI 性能 | 500 片段 + 波形 + 缩放/拖拽；视频画面嵌入 UI 树 | 交互保持 60fps；嵌入路径可用（原生 surface 或共享纹理） | M5 |
| **SP4** 办公预览链路 | 生成 OOXML → LibreOffice headless → PDF → UI 渲染 | 保真度达可接受基线；单文件转换 < 3s；下载策略与包体可控 | M3 |
| **SP5** 提示缓存稳定性 | 同一会话在 desktop/mobile 能力变体下的 system prompt 前缀 | 前缀稳定（M1a 可判定）；cache hit 率与成本差异可量化（M1b） | M1a / M1b |
| **SP6** 打包与冷启动 | CMP 专属（jlink/AppCDS），**已随方案否决而取消**；转化为「各平台原生打包/签名/公证基线」，折叠进 M2/M6 Epic | 各平台原生产物可签名、可启动、体积可接受 | **取消（转化）** |
| ~~**SP7**~~ CJK IME 与文本渲染 | ~~中文输入法组合输入、候选框定位、字体回退、HiDPI~~ | — | **取消**（原生控件使其不再是风险项，见 adr-013） |

## 里程碑

| 里程碑 | 内容 | 出口条件 |
| -------- | ------ | ---------- |
| **M1** | （汇总）M1a + M1b + M1c | M1 = M1a ∪ M1b ∪ M1c |
| **M1a** | 最小可用闭环（协议 + Runtime + 会话 + Provider + 工具 + 审批 + TUI + CLI 子集） | 12 AC 全绿；覆盖率 行≥95%（stable）/ 分支≥90%（**测量口径定案见 `docs/tasks/issue-4.md §10.1`**）；SP1（Rust↔Rust）与 SP5（前缀 byte-identical）通过；交付契约 3 项；端到端**冒烟**（一次真实小活，≤5 分钟） |
| **M1b** | 可靠干活 | Run 图 + Artifact 库 + 完整审批（含技能热重载 `/reload`，方案 b）+ web/fetch；SP5 的 cache hit 率与成本量化；keychain 凭据；完整 config schema；会话恢复重放（**session.resume journal replay**；协议 `events.resume` 保持 UNSUPPORTED 至 M7——业主裁定 2026-09-24 D-4，防撞词）；daemon cancel（≤100ms）+ EventBus 背压。**✅ 已收官（2026-09-24，Epic #98）**：三批次 #99/#100/#101 全闭（验收 A− 92/91/90，PR #102/#103/#104 合并）；gate all 10/0 · coverage ≥95% · clippy 0 · 真云回归 e2e/smoke `--real` 绿 |
| **M1c** | 可扩展自用 | 技能 + MCP + 角色（`/role`）+ `soxbot install` / `doctor` + 其余 CLI 面（§5/§6/§7 全含）+ `--mode json\|rpc` + 完整 `/session` 形态 |
| **M2** | GUI 外壳（macOS/Swift）+ 一条流式对话 + 一次审批 | 原生打包/签名/公证基线通过；4 端 UI 分层落地 |
| **M3** | `artifact/` + **Office Desk**（生成文档 + 预览） | SP4 通过；"投影"范式验证成功 |
| **M4** | 媒体引擎 L1/L2 + **Image Studio** | [Issue #2](https://github.com/soxbot/soxbot-core/issues/2) 给出 L2 决议；编辑模型与撤销栈可用 |
| **M5** | **Director Studio**（时间线）+ Sound Studio | SP3 通过；预览与导出逐帧一致 |
| **M6** | Windows 外壳 | L1/L2 跨平台真实性验证 |
| **M7** | 移动端 attach（先局域网） | attach/重连续作可用；能力差异表达清晰 |

## M1a 实测证据（SP1 / SP5，T14）

> 决策 1 要求「spike 结论必须落文档（作为对应 ADR 的验证证据）」。以下为 M1a 口径的
> **实测结论**（判据全部来自本 ADR Spike 清单表）与**测量方法**。执行批次：#84（T11）、
> #85（T13）。

### SP1 协议往返 —— **通过（Rust↔Rust 口径）**

| 判据（Spike 清单） | 实测结果 | 判定 |
| --- | --- | --- |
| 首事件延迟 < 30ms | N=20 丢前 2，**中位数 < 30ms**（EventBus publish→recv，合成事件源不依赖模型） | ✅ |
| 1000 events/s 无丢失 | 量级判定 1000 events 缺口=0；**30s 全样本 30000/30000、缺口=0（30.0005s）** | ✅ |
| 取消后 100ms 内停止且活动任务数=0 | N=20 丢前 2，**中位数 ≤ 100ms** 且 active=0 / queued=0（RunPermit 释放语义；M1a 无独立 cancel API，daemon cancel 路由 → M1b） | ✅ |

- **口径声明（v3 不变）**：M1a 以 **Rust↔Rust** 实测过阈值；**跨语言一致性验证 → M2 前**。
- **背压行为**：M1a 事件通道为 unbounded（无背压语义），daemon 多客户端背压 → M1b——**不构成 SP1 M1a 口径失败**（清单判据为延迟/吞吐/取消三项，均过）。
- **UDS 往返真实性**：conformance C-1~C-6（版本握手/拒绝、未知字段与事件、分片粘包、超大帧）经**真实 UDS 字节协议**执行（loopback 对端），非桩。

**测量方法**：Epic #3 §4.11（合成事件源、单调时钟、N=20 丢前 2、`MissedTickBehavior::Skip` 防超发）。
**Harness 落位**：`bench/README.md`（指标↔测试文件映射表）。**复现**：`scripts/perf.sh`（`--full` 含 30s 全样本）。
**证据落盘**：`bench/evidence-throughput-30s.md`（30000/30000、缺口=0、30.0005s 实测记录）。

### SP5 提示缓存稳定性 —— **通过（M1a 可判定口径）**

| 判据（Spike 清单） | 实测结果 | 判定 |
| --- | --- | --- |
| 前缀稳定（M1a 可判定） | 同配置两次装配 **byte-identical**（黄金快照钉死层 1–4 字节形状）；跨能力变体前缀 **byte-identical** 且元数据互异 | ✅ |
| cache hit 率与成本差异可量化 | → **M1b**（v3 分期口径不变） | 留白 |

**落位**：`crates/core/src/prompt/assembly.rs`（TC-AC3-2/3/4 机测：黄金前缀快照、超预算压缩不静默、能力变体）；`tc_f11_3`（超预算压缩+提示）。

### 批次门禁状态（证据可信度）

`gate.sh all` **10/0/0**（unit/coverage/conformance/smoke/perf/e2e/ci-check/standard/locale-robust/mapping 全 PASS）；工作区 372 测试全绿；clippy 0；行覆盖 95.26%。

## 理由

- 把"最可能推翻架构"的假设（跨语言边界、A/V 同步、UI 框架能力）放在最前面验证，避免后期返工。
- 顺序遵循"先最通用视图（Office）验证投影 → 再用最简编辑器（图片）验证编辑模型 → 最后做时间线"：避免把两个未验证假设同时撞在一起。
- 与工作流的 S0–S8 一致：每个里程碑是一个 Epic，spike 是其前置门禁。

## 后果

### 正面

- 关键假设早验证，成本估算有实测依据。
- 门禁明确，避免"带病推进"与后期大规模返工。
- adr-007（UI 框架）的抉择有实证而非偏好。

### 负面

- 前期不产出面向用户的完整功能，需要业主接受"验证期"投入。
- spike 代码可能被丢弃，存在"看起来的浪费"（实际是最便宜的保险）。
- 多个 ADR 在 spike 前保持 `proposed`，决策链条暂时未闭环。

### 待验证

- 各 spike 的具体工作量估算（在 M1 完成后基于实测数据重新评估）。
- Issue #2 的 L2 决议与「漂移 < 1 帧」的测量方法（原悬空引用已收口）

## 修订记录

### 2026-11 业主裁定 C：移除机械契约框架块（轻轨）

M1a AC 的「交付契约 3 项」（`── 交付契约 ──` + ① 结论 / ② 产物 / ③ 未完成/风险）
**经业主明示裁定移除**，口径修订如下：

- **干净成功 ⇒ 无附注**：成功轮模型正文即结论，`-p` stdout 零尾巴、TUI 零重复块；
  原三段与模型自述四段（base prompt v7 `## Delivery contract`）在对话面重复。
- **失败 / 取消 / 有风险 ⇒ 无标题、无 ①②③ 标记的平文行**（`core::agent::contract`）：
  失败原因、已产出产物、重试台账、风险注记、审批拒绝——§4.6「拒绝/失败不得静默」
  由终态附注承载，不随框架块移除而丢失。
- **通道不变**：`RunOnceOutcome.contract` 字段名与消费通道保留（TUI 专用 outcome 通道、
  多节点图父结果注入、journal 幂等原料均不换面）；仅内容语义改为「终态附注」。
- **同步面**：i18n 删 5 个标记类 key、新增 `CtrArtifactLine`；smoke/e2e 锚点从
  「①②③ 三标记」改为「stdout 非空 / `Run 失败：` 终态附注」；fastlane 记账见
  `docs/tasks/fastlane.md`。
