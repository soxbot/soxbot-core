# Release 0.7.0 独立评审报告（发布门 MANUAL 步）

- 评审者：独立评审（未参与本批实现）
- 评审对象：`v0.6.0..HEAD`（69 commits，135 files，+25177/−3716）
- 评审重点面（Release Note §4 声明）：① plan 模式白名单判定面；② journal schema v4 兼容；③ intercom 排水/ask 语义 + wait/phase；④ TUI 输入语义变更（ctrl+c/ctrl+d）

## 0. 评审方式与限制

与 0.5.0/0.6.0 判例同口径：**静态读码为主 + 机械核对为辅**。本会话 bash 可用，完成了 0.6.0 评审因工具受限未完成的机械核对项（见 §1）；门禁绿状态采信发布门五步实跑输出（GATE-ALL 10/0/0、CONTRACT 2/0、NEGATIVE 214/214，`failed=0`，原文已回填 `release-0.7.0.md` §3）。

**机械核对（0.6.0 评审 §4 遗留项，本轮完成）**：
- `git diff --name-only v0.6.0 HEAD` 按目录聚合：crates/core 52、runtime 20、cli 16、shell-tui 9、protocol 4、docs 22、spikes/gpui-gui 7、proto 3、scripts 2——与 Release Note §1 十二批次声明范围一致，无范围外夹带（135 vs 批次表 134 的差 1 = Release Note 草案提交 `a39a89e` 本身）。
- 仓库巡检：`main` 干净且与远端同步；open Issue 仅 #2（spike，长期跟踪项）；无未合并分支、无残留 worktree。

## 1. 上批遗留已知问题（M-4）闭环核验

0.6.0 评审唯一维持未决项 **M-4**（server 请求循环 EOF 半帧被静默当正常关闭）**已在本批修复并钉板**：
- `crates/runtime/src/server.rs:762-769`：`read_frame` EOF 臂先 `feed(&[])` 取余帧，随后显式 `decoder.finish()`——半帧残留 ⇒ 上抛 `TruncatedFrame`（`RuntimeError::Protocol`），不再静默 `Ok(None)`；
- `crates/runtime/src/server.rs:1240` 起：回归测试「M-4 回归钉板（0.6.0 发布门已知问题收口）」钉住该语义。
**闭环成立**，Release Note 已知问题段不再需要保留 M-4。

## 2. 重点风险面核验记录

### 2.1 ADR-044 plan 模式 bash 白名单判定面（重点①）
- **单一判定源成立**：`plan_bash_allowed` = 层一 `assess_bash`（复用，无平行表）+ 层二 `has_flag_level_write`（`find -delete/-exec/-execdir/-fprint*`、`awk system(/open(`、`sort -o/--output`），fail-closed 注释明确（「宁可误拒」），`bash_assess.rs:355-398`。
- **三面接线核验**（`registry.rs:1772` 测试 `adr044_plan_mode_bash_allowlist_wiring`）：执行面（只读放行 / 层一写类拒 / 层二 flag 拒）+ 请求面（bash 保留在 plan 可用集、fs_write 裁出）+ normal 缺省零变化（`fs_write` 真写成功）四臂断言齐全；请求面同源裁减另有 `adr043_plan_mode_filters_active_tool_defs` 钉板。
- **层二含引号内字符串扫描**（awk `system(/open(` 连引号内也命中）——设计声明「宁可误拒」，诚实口径。发现一处层二漏报缺口，见 §3 m-1。

### 2.2 journal schema v3→v4 兼容（重点②）
- **纯加行型成立**：v4 = 新增 `Mode` 行型（`journal.rs:389` `append_mode` + `last_mode`），`CURRENT_SCHEMA_VERSION = 4`（`model.rs:455` 测试钉住）。
- **向前读**：v3 文件（无 Mode 行）在 v4 代码下照读——`journal.rs:675` 测试手工构造 `schema_version: 3` 文件断言照读成立；`schema_version > CURRENT` ⇒ `SchemaTooNew` fail-closed（`journal.rs:178`）。
- **向后读（旧二进制读 v4 文件）**：fail-closed 成立但有分类偏差，见 §3 m-2。
- **未知模式词**：`SessionMode::parse("yolo")` 报错不猜测（`model.rs:472` 钉板）。

### 2.3 intercom wait/phase + 排水（重点③）
- **`peer_run_phase` 纯函数**（`intercom.rs:469`）：空⇒NoRun / `running|queued`⇒Pending / 其余非空⇒Settled——**未知状态串诚实透传 Settled**（注释声明 + `m3s3_peer_run_phase_arms` 含 `weird-state` 臂钉板），无静默吞。
- **`wait_peer` 轮询核**：探活前置（对端进程死 ⇒ 立返，不假装在等）、deadline 如实报 Timeout（OQ-26）、cancel 立返、RPC 失败摘要降级——测试面 8 个 e2e（含 not-found / unexpected-body / degraded-on-rpc-fail / cancel-immediate）覆盖各臂。
- **wire 面零新增**：状态读取族复用 `protocol.v1` 既有 GetState/GetMessages，CONTRACT 步 2/0 印证。

### 2.4 TUI 输入语义变更（重点④）
- **ctrl+c 两步语义**（`tui_session.rs:5525-5543`）：有选区⇒复制+清选区（pi 同）/ 空⇒退出 / 非空⇒清空——「首按清空、再按退出」经无状态机方式实现（注释说明语义等价性：清空后下一按必命中空臂）。测试臂钉板齐全（`tui_session.rs:18558` 起：非空清空不退出 / 空态退出 / 补全行两步清空）。
- **ctrl+d**：空⇒退出、非空⇒前向删（emacs `DeleteForward`），`apply_key` 层（`input.rs:664-669`）与会话层双处一致。
- **易误读点澄清**：`apply_key` 的 `Key::CtrlC => Quit` 是旧接口保留路径；会话层先行拦截（搜索态/选区/编辑器臂），生产主循环走会话层语义，两层不冲突。
- **风险③（旧肌肉记忆）**：交互习惯变更属实，Release Note §6 已如实登记，非缺陷。

### 2.5 其余批次抽查
- gpui spike（ADR-042）：`spikes/gpui-gui` 三验证面独立目录，未混入 crates 生产代码。
- RunEvent 分级 TTL + 红行按键确认：红行需按键确认防误清（`bde2d5e`），观测面诚实。
- `delegate.enabled` 全局开关：缺省零变化（无角色主会话缺省关），config 文档面同步。

## 3. Findings 清单

> 级别口径同 0.6.0：**B** = 阻塞发布；**M** = 发布前应修或业主明示接受；**m** = 低风险改进项。

**无 B 级、无 M 级 finding。** 2 项 m 级备忘：

### m-1 层二 flag 扫描的 `sort -o` 粘连形式漏报
- 位置：`crates/core/src/tools/bash_assess.rs:392`（`lower.contains(" -o ")` 要求 flag 两侧空格）
- 理由：`sort -ofile.txt in.txt`（flag 与参数粘连，bash 合法写法）不命中 ` -o `（后随非空格），层一 sort 在白名单判只读 ⇒ plan 模式放行 ⇒ 产生文件写入。`--output` 长形式与带空格形式已覆盖，仅粘连形式缺口。属 ADR-044 声明的「漏报可能有」风险的具体化，建议下批轻轨改 token 级判定（词首 `-o` 前缀）并补回归。不阻塞发布（plan 模式写面尚有 journal 留痕与冒烟走查兜底，且模型粘连写法非典型路径）。

### m-2 旧版本二进制读 v4 journal 文件的错误分类偏差
- 位置：`crates/core/src/session/journal.rs:130-155`（逐行 serde 解析先于 header 版本检查的语义后果）
- 理由：旧二进制（`CURRENT_SCHEMA_VERSION=3`，无 `Mode` 行型 variant）读 v4 文件时，首个 Mode 行的 serde 反序列化失败 ⇒ 报 `CorruptJournal`（「文件损坏」）而非 `SchemaTooNew`（「文件版本过新」）。**fail-closed 方向正确、不静默误读**，仅诊断文案失真——用户可能误以为文件损坏去做修复。与「旧版本二进制读 v4 文件遇未知行型的行为需评审确认」（Release Note 风险②）对应：确认结果 = 拒读 + 分类偏差。建议下批在 `JournalLine` 加 catch-all 未知行型分支或调整解析序，让版本检查先行。不阻塞发布。

## 4. 结论：**通过**

无 B/M 级 finding；四个重点风险面（plan 白名单、journal v4、intercom wait、TUI 键位语义）实现质量良好且测试钉板齐全；0.6.0 遗留已知问题 M-4 已闭环；机械核对补齐了 0.6.0 评审因工具受限未完成项。2 项 m 级备忘均不阻塞，建议随下批轻轨修复并登记。

> **备忘处置（2026-11-30）**：m-1 / m-2 均已随轻轨批 `8f7ba81` 修复并回归钉板（token 级 `-o` 判定 + 版本校验先行），门禁 unit/coverage/ci-check/i18n 全绿。本报告 §3 两项备忘就此闭环。

**发布前残留项**：无（Release Note §3 已回填五步原文与 `not_implemented` 处置、§4 本报告、§5 评分待业主、§7 动作清单待逐项勾）。
