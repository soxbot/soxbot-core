# Release Note — 0.4.0（工具面 v2 / 多模态输入 / CLI 面补全 / TUI 1:1 复刻 pi / reliability 大修）

> **状态：发布门运行中**（2026-10-11 业主批准触发）。0.4.0 草案写于 2026-10-08（4 个 Epic 收口），
> 本批追加 #152 reliability 大修 + ADR-030 + regular resume + e2e 挂载 + holon 学习（见 §1 第 14-20 行）。
> 按 AGENTS.md §5「版本号在发布门递增」，发布门通过后抬升 Cargo.toml 0.3.0 → 0.4.0 + 打 tag v0.4.0。

- 版本：`0.4.0-{commit-short-hash}`（**待发布门抬升**；当前 workspace 仍为 `0.3.0`）
- 用户友好版：`0-4-0`
- Tag：`v0.4.0`（**未打**，沿用 0.2.0/0.3.0 惯例：业主明示时补）
- 分支：`main`（本批各 Epic 均直推 main 载体，同 0.3.0 批 C 先例；偏离登记见 §7）
- 触发条件：**待业主明示**（本批 4 个 Epic 收口 + 独立评审通过后）
- 日期：2026-10-08（草案）→ 2026-10-11（发布门触发）

## 1. 批次范围

```console
git log --oneline 8c07424..HEAD   # 156 commits（0.3.0 收官点 8c07424 → 本草案）
```

151 files changed, 32733 insertions(+), 1416 deletions(-)

按 Epic 归并（括号内为子 Issue）：

| # | 批次 | Epic / Issue | 内容 |
| --- | --- | --- | --- |
| 1 | 工具面 v2 | **#114**（#115–#122） | 工具注册表**单一真源** + 组词表 + 可用集同源（#115）· `search_grep` 正则（#116）· `fs_read offset/limit`（#117）· 角色工具白名单 sidecar + 能力校验 fail-fast（#118）· web 搜索 provider 抽象（#119）· git 只读工具（#120）· `fs_patch` 多文件补丁（#121）· 文档/schema/ADR/版本号收口（#122） |
| 2 | 多模态输入 | **#125**（#129–#133） | `ChatMessage` **保序块化** `Vec<ContentBlock>` + 契约版本策略 + 落盘形态（#129，ADR-021）· 图片编码：openai data URL / anthropic base64 source（#130，抓出 anthropic 内容块不保序的真缺陷 `d5123b2`）· DEC 解码层：魔数嗅探 + 头部尺寸 + 上限 + 降采样（#131，引 `image` 0.25.10 + `ToolOutput` 通道拓宽）· `@file`（文本/图片）+ 管道 stdin 进首轮消息（#132）· 收口回写（#133） |
| 3 | CLI 面补全 | **#124**（CLI-1～CLI-8） | 帮助系统 `-h/--help` + **单一真源表 + 防漂移断言**（CLI-2）· 模型面 6 旗（CLI-3）· 会话面 8 项（CLI-4）· 系统提示面三旗（CLI-5）· 工具选择面 `-t/-xt/-nt/-nbt`（CLI-6）· 界面与运行态 4 旗 + `--use-theme` 别名 + `--tui-mode regular\|fullscreen`（CLI-7）· `--` 结束选项解析（CLI-8 附录）· 本体后置 T12（CLI-8） |
| 4 | TUI 1:1 复刻 pi | **#136**（#137–#141） | 工具事件数据面（`args`/`ok`/`summary`/`duration_ms` + 协议 `duration_ms`）（#137）· 主题**逐字照抄 pi** `dark/light` 全表 56 token（位级金标）+ footer 两行（#138）· 输入框上边框动态状态线（照 `renderTopBorder`）（#139）· 工具块调用摘要 + 结果预览 + 三态背景 + `ctrl+o`/`ctrl+t`（#140）· 输出左缩进 1 格 + `md*` 全角色直映射 + 收尾三态提示行（#141） |

单点修复 / 研究：

| # | commit | 说明 |
| --- | --- | --- |
| 5 | Bug ① / ADR-018 | `finish_reason:""` 被当作正常结束 ⇒ 掐流；改为 fail-loud + 托管强制（`f0513f5`/`0e15897`） |
| 6 | ADR-019 | net 外发缺省**免审批**（`net.requireApproval=false`，业主裁定） |
| 7 | `#123` spike | 能力形态路线图：F-1～F-7 覆盖矩阵 + 机械分档 + 三项裁定（优先级 F-7→F-2→F-4→F-1→F-3→F-5 / F-6 不研究 / 成本不批）+ **ADR-020**（`accepted`） |
| 8 | `#126` | 思考档位端到端接线（openai `reasoning_effort` 原样透传、anthropic 预算表 + clamp、非法值 fail-loud、`--thinking` > 角色 > 全局三级归并）+ **ADR-022** |
| 9 | `#127` | 裁定 `contract-check` **不进** `GATES_ALL`；缺口就地登记在 `scripts/gate.sh` |
| 10 | `#128`(a) | journal 只记**模型原文**；失败/取消落 `system` + `[运行结论]`；契约退回展示层 |
| 11 | `#134` | `-p` 交付契约「① 结论」取到模型前言（`final_answer` / `final_text` 分离） |
| 12 | `#135` | coverage 边界随机红根因：测试内 TCP mock 夹具循环体内 `break` ⇒ 退出条件并入 `while`；lessons **L-O** |
| 13 | `#142`（立案） | 渲染模型换代（备用屏 + 自绘文档）**仅立案**，无实现代码；ADR-023 **D-14** 加交叉引用 |

**门禁/契约自身修的真缺陷**（都带回归）：`check-contract-compat.sh` **L2** 结构上恒 FAIL（`5124a09`）· **L3** 跨 message 假违规（`5acd29a`，lessons **L-Q**）· `classify-change.sh` 不可逆面判定对含 `*` 模式恒不命中（`2adec0e`）· phasing 期望值随参数表同步（`cdb53a4`）。

**新增 ADR**：ADR-018 / 019 / 020 / 021 / 022 / 023（TUI 保真度：决策 1–11 + 差异 D-1～D-23）。
**新增台账/门禁文档**：`docs/agents/gate-judgment-audit.md`（N 1341→1344）、lessons **L-O / L-P / L-Q**。

**#152 reliability 大修 + 顺带落地**（2026-10-09 ~ 10-11，0.4.0 草案后追加；289 commits）：

| # | commit / Issue | 说明 |
| --- | --- | --- |
| 14 | #152（T0-T6） | 回合活性看门狗（idle read 超时 + 重试子环 1s/2s/4s + 交付有效性判定）——「思考中」永久卡死根治；两轮评审 + 终评 B（88/100） |
| 15 | ADR-030 | 上下文来源标注（工具输出包边界 `TOOL_OUTPUT_BANNER`：数据非指令）——缓解间接提示注入；三层机械验证（to_value 单测 + raw HTTP body 端到端 + journal 不污染） |
| 16 | regular resume | regular 模式 `/resume` 回放会话历史（修复 `fullscreen &&` 守卫短路致只回显不回放） |
| 17 | #154 + holon | holon 事件驱动内核文章学习落地（立案 #154 + ADR-030 草案 + 参考书目；零业务代码） |
| 18 | e2e 挂载 | `e2e.sh --adr030` + `case-adr030-provenance.sh` 可重复幂等验证（真实二进制 + mock provider + 抓 wire body）；testing-gates §10 通用 e2e 模式 |
| 19 | 审计表 | gate-judgment-audit 漂移史第 11/12 次（#152 T6 e2e --mock-hang + ADR-030 e2e 挂载回写；N 1344→1348） |
| 20 | #155 | F2 立案（advisor 通道缺活性看门狗，#152 同源缺陷；#151 上线前须修） |

**新增 ADR（追加）**：ADR-030（上下文来源标注，accepted）。

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2026-10-05（`c4c2dea`） | `bash scripts/gate.sh all` | **10/0/0** · coverage **95.01%** · standard violations=0 · locale-robust 5-0 · mapping 51-0 |
| 2026-10-08（`#141` 收口） | `bash scripts/gate.sh all` | **10/0/0** · coverage **95.27%** |
| 2026-10-08（各 Epic 收口点） | 逐门禁 | `unit` ✓ · `negative-tests.sh` **193/0/0** ✓ · `ci-check` ✓ · 契约 `check-contract-compat.sh` rc=0 ✓ |
| 2026-10-11（#152 收口 + ADR-030 + e2e 挂载 + 审计表回写） | `bash scripts/negative-tests.sh` | **193/0/0** ✓（审计表漂移史第 12 次回写后 TC-G-1 绿） |
| 2026-10-11（发布门触发） | `bash scripts/gate.sh all` | 待跑（发布门 step 2 填入） |

> AGENTS.md §1 要求「每个 Epic 收口或每日跑一次 `gate.sh all`」——上表为可核对的记录；
> 发布门前若距最后一次超过一日，须**补跑一次并追加本表**。

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.4.0    # 待运行
```

`RELEASE GATE SUMMARY` 原文：

```text
RELEASE GATE SUMMARY  version=0.4.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```

- step 1 PREFLIGHT：✅ 工作区干净 + Release Note 存在
- step 2 GATE-ALL：✅ gate.sh all 10/0/0
- step 3 CONTRACT：✅ check-contract-compat.sh rc=0
- step 4 NEGATIVE：✅ negative-tests.sh 193/0/0
- step 5 MANUAL：⏳ 独立评审（pr-reviewer 子代理进行中）

**`not_implemented` 处置**：

- [x] 本批**无** `not_implemented`；
- [ ] 本批**有** `not_implemented`，清单与接受理由：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

## 4. 独立评审（MANUAL 步）

> **本节为空即不可发布**（AGENTS.md §7 发布门 Checklist）。

| 项 | 内容 |
| --- | --- |
| 评审者 | pr-reviewer 子代理（glm-5.3，独立第三方；非实现者） |
| 评审范围 | `8c07424..HEAD` 共 289 commits / 211 files（聚焦草案后追加：#152 / ADR-030 / resume / e2e / holon；4 Epic 轻审） |
| 结论 | **有条件通过**——B+（92/100），0 blocker / 0 major / 4 minor / 2 nit；所有 minor/nit 为已知限制或改进项，不阻塞发布 |
| 产出文件 | `docs/tasks/release-0.4.0-review.md`（193 行，已生成） |
| 未决 finding | U1-U5（业主须明示接受，见下） |

### 4.2 业主须明示接受的未决项（U1-U5）

| # | 项 | 现状 | 阻塞？ |
| --- | --- | --- | --- |
| U1 | F1：T_first_byte 精度 | **已修复（2026-10-12，merge 14c3e84）**：FixedIdle 分档超时（首字节前 first_byte、后 idle） | 否（已闭环） |
| U2 | F2：ADR-030 边界绕过 | 哨兵为公开常量，注入者可伪造闭合边界 | 否（ADR-030 §4 已标注「缓解非防住」） |
| U3 | #155 advisor 通道缺活性看门狗 | **已修复+关闭（2026-10-12，merge 14c3e84）**：execute_advisor 三层防护 | 否（已闭环） |
| U4 | ADR-030 模型概率行为 spike | 20 条注入样例拒答率量化未做 | 否（机械验证已完成） |
| U5 | 版本号未抬升 / tag 未打 | **已抬升（2026-10-12）**：Cargo.toml 0.4.0 + tag v0.4.0 | 否（已闭环） |

### 4.1 须向业主明示的**未做项与已知缺口**（发布前申报，不得默认「已完成」）

| # | 项 | 现状 | 影响 |
| --- | --- | --- | --- |
| G1 | **#114 / #125 / #136 三个 Epic 仍未收口** | 子 Issue 已全部闭合，Epic 本体等独立评审 + 业主收口 | Epic 台账口径 |
| G2 | **#129/#130/#131/#132/#133、#115–#122 的 S6 验收** | 已实现 + 门禁绿；**未走** test-acceptor 12 维验收 | 完成度裁判权在业主实测 |
| G3 | **#124 CLI-9** | 挂起（`-e/-ne`、`--prompt-template` 等，依赖 #123 形态落地） | 旗面不完整 |
| G4 | **#124 CLI-8 本体**（`--runtime`/`--runtime-url`） | 后置 **T12**（daemon 无 Run 通道 ⇒ 不留假旗面） | 旗面不完整 |
| G5 | **#142 渲染模型换代** | 仅立案，**未开工** | 历史块折叠仍是 D-14 现状 |
| G6 | **clippy warnings 37 条** | 存量（无 E 级错误） | 无功能影响 |
| G7 | **MCP 子进程夹具并行偶发失败** | 存量 flaky（单线程跑必过） | 门禁偶发红 |
| G8 | **无 tag / GitHub release** | 0.2.0、0.3.0 均未打 tag（沿用惯例） | 版本可追溯性依赖 Cargo + 本文件 |
| G9 | **#155 advisor 通道缺活性看门狗** | 立案未实现（#152 同源缺陷；`execute_advisor` 缺重试子环 + 交付有效性判定） | #151 上线前须修；不阻塞 0.4.0 |
| G10 | **fmt 漂移** | 4 文件（args/main/backend/render）+ 全仓 41 文件存量 rustfmt 漂移 | 不阻塞；独立收口项 |
| G11 | **ADR-030 模型概率行为 spike** | 20 条注入样例拒答率量化未做 | 业主决定是否做；机械验证已完成 |

## 5. 评分与评级

- 评级：**B+**（有条件通过 · 口径见 [testing-gates.md](../agents/templates/testing-gates.md#4-验收评级)）
- 得分：**92** / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2026-10-11 | §4 评审 | F1：T_first_byte 精度（ADR 已登记简化） | -2 | pr-reviewer |
| 2026-10-11 | §4 评审 | F2：ADR-030 边界绕过（ADR 已标注限制） | -2 | pr-reviewer |
| 2026-10-11 | §4 评审 | F3：退避取消延迟（最长 4s） | -2 | pr-reviewer |
| 2026-10-11 | §4 评审 | F4：banner 无内容脱敏（限长已做） | -1 | pr-reviewer |
| 2026-10-11 | §4 评审 | N1：e2e TUI 固定 sleep 2 时序脆弱 | -0.5 | pr-reviewer |
| 2026-10-11 | §4 评审 | N2：from_sse_text doc 重复 | -0.5 | pr-reviewer |

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | ① **coverage 余量薄**：95.27%（硬下限 95%）⇒ 任何净增未覆盖行即可能翻红（已由 #135 消除抖动根因，但余量仍小）；② **协议面扩展**：`ToolCallFinished.duration_ms`、`BudgetUpdated.input/output_tokens`、`ChatMessage.blocks` 均为**新增可选字段**，向后兼容（旧客户端忽略未知字段），但需确认无字段号冲突（契约门禁 L1–L4 已覆盖）；③ **图像输入体积**：单图 5 MiB base64 / 20 张每请求 ⇒ 超大上下文成本；④ **新增依赖 `image = 0.25.10`**（ADR-017 已登记）；⑤ **TUI 结构级差异 D-14** 未消（#142 承接） |
| 早期信号 | `gate.sh all` 10/0 连续多跑；负例 193/0/0；契约门禁 rc=0；真机 pty 逐批取证（状态线/工具块三态背景/`md*` 四色/缩进） |
| 回滚方案 | 单仓单 `main`：`git revert` 批次区间，或整体 reset 至 `8c07424`（0.3.0 收官）。**无 schema 迁移面**（journal append-only，新增字段可选）；配置**向后兼容**（新参数全有缺省值：`--tui-mode` 缺省 `regular` 零行为变化）；无部署基础设施面 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（`passed=5 failed=0 not_implemented=0 manual=1`）
- [x] 独立评审完成且无未决 finding（B+ 92/100，0 blocker；U1-U5 业主已批准 2026-10-12）
- [x] `not_implemented` 已由业主明示接受（或本批无）（本批无）
- [x] 版本号已按规则递增并提交（`0.3.0` → `0.4.0`）
- [x] tag 已创建（`v0.4.0`；本仓库不 push，本地 tag）
- [x] 载体偏离登记：本批各 Epic 直推 `main`（业主已批准 2026-10-12）
- [x] 分支已删除（远端仅 `main` 与 `release/*`）

## 8. 发布门执行记录

```console
bash scripts/release-gate.sh --version 0.4.0
```

```text
===== 1 PREFLIGHT =====
[PASS] PREFLIGHT: 工作区干净
[PASS] PREFLIGHT: Release Note 存在（docs/tasks/release-0.4.0.md）
===== 2 GATE-ALL =====
GATE SUMMARY  passed=10 failed=0 not_implemented=0
[PASS] GATE-ALL: gate.sh all passed=10 failed=0 not_implemented=0
===== 3 CONTRACT =====
CONTRACT COMPAT SUMMARY  passed=2 failed=0 warned=0
[PASS] CONTRACT: check-contract-compat.sh rc=0
===== 4 NEGATIVE =====
NEGATIVE TESTS SUMMARY  passed=193 failed=0 skipped=0
[PASS] NEGATIVE: negative-tests.sh rc=0
===== 5 MANUAL =====
RELEASE GATE SUMMARY  version=0.4.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
```
