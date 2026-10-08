# 端到端真机走查手册（T13，#85）

> 执行人：test-acceptor（验收批次）/ 业主。**真环境执行点**：真云凭证 + 真机终端。
> 本手册步骤化 Epic #3 的真机 TC；每步给出**操作 → 预期 → 断言记录位**。

## 0. 前置

| 项 | 要求 |
|---|---|
| 真云凭证 | `SOXBOT_API_KEY`（jingyuan 提供方）；`--init` 生成配置的 provider 须与凭证匹配 |
| 构建 | `cargo build -p soxbot-cli`（`target/debug/soxbot`） |
| 隔离 | 每用例 `SOXBOT_HOME=$(mktemp -d)`（`runtime/src/paths.rs`：SOXBOT_HOME > `$HOME/.soxbot`） |
| 非交互纪律 | **缺省即 `auto`**（ADR-027，业主裁定对齐 pi：不逐条审批）；**不管道应答**；正常无需任何旗标。要「拒绝一切 bash」用 `--no-approve`；报告按实际策略声明 |
| 真云用例（已脚本化） | `scripts/e2e.sh --real`（TC-AC7-2 + 文件委托 diff）；`scripts/smoke.sh --real`（TC-AC10-1 五断言） |

## 1. TC-AC7-2 —— `--init` 后直接启动并对话（可用判据）

已脚本化：`tests/e2e/case-tc-ac7-2-init-usable.sh`（`scripts/e2e.sh --real` 聚合）。

- **Given** 干净 `SOXBOT_HOME`；**When** `soxbot --init` 后立即 `soxbot -p "请只回复两个字：就绪"`；
- **Then** 退出码 0、stdout 含 `① 结论：`、**全程无手工编辑**。

记录：`[ ] 通过  [ ] 失败（现象：____）`

## 2. TC-AC10-1 —— 冒烟（断言点五项，5 分钟预算）

已脚本化：`scripts/smoke.sh --real`（五项断言逐项打印 ✓/✗）。

1. 退出码 0　2. stdout 含契约三标记（`① 结论：/② 产物：/③ 未完成/风险：`）　3. 目标文件 diff 命中预期　4. 所用模型 = `config.json:defaultModel`　5. ≤300s。

记录：`[ ] 五项全过  [ ] 第____项失败`

## 3. TC-AC6-1 —— 真机走查 7 态（无闪烁）

在真实终端（非管道）运行 `soxbot`（无参进 TUI），按 T7 的 7 态机逐一诱导：

| # | 态 | 诱导操作 | 断言 |
|---|---|---|---|
| 1 | idle | 启动 | 提示符就绪、无残留 |
| 2 | producing | 发送消息 | 流式增量上屏、**不劈 CJK 字**、整行重绘无闪烁 |
| 3 | tool | 触发工具调用（如让 agent 列目录） | 工具卡显示、状态行切换 |
| 4 | approval | 触发 bash（**ADR-027 起缺省 `auto` 不会触发** ⇒ 需 `approval.mode: "ask"` 或 `-p --approval-policy ask`） | 三选项 `y/a/n` 可见 |
| 5 | waiting-ack | 工具/回复完成 | AckReturn 后回 idle（双通道） |
| 6 | queued/usage | 并行提交第二条 / 观察 usage 行 | Queued/Usage 旁路显示不改状态 |
| 7 | cancelled/failed | Esc / 断网（或无效 key） | 级联到 failed→idle，错误可见不静默 |

**观察点**：resize 终端窗口（StreamBuffer 按宽度重排）、长行折行、CJK 宽度对齐。

记录：`[ ] 7 态均可达  [ ] 无闪烁  [ ] resize 正常`

## 4. TC-AC6-2 —— Esc 取消

- **When** producing/tool/approval 态按 `Esc`；
- **Then** 级联取消生效（tool/approval → failed → idle），回到 idle 提示符，部分输出保留不丢。

记录：`[ ] 通过`

## 5. TC-AC11-4 —— 并发客户端（两客户端先后连接）

- **Given** `soxbot runtime start`（daemon serve loop，T2）；
- **When** 客户端 A 发起 Run（流式中），客户端 B 连接并发起第二条 Run；
- **Then** 两端流式**互不串扰**；B 的 Run **排队且有可见提示**。
- **M1a 边界（如实记录）**：M1a 的 Run 传输骨架为进程内 EventBus（#84 裁定）；daemon 多客户端排队 UI 若未实现，**如实记录现象并移交 M1b**，不计为冒烟失败——判据演进走 Epic 变更。

记录：`[ ] 互不串扰  [ ] 排队提示可见  [ ] M1b 移交项：____`

## 6. 验收产出

- 本手册各节记录位全部填写；失败项附现象与复现步骤。
- `test-acceptor` 按 12 品质维度出具 A/B/C/D 评级与扣分台账（`docs/tasks/` 归档）。
