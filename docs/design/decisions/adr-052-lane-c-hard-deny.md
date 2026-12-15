# ADR-052：Lane C 硬拒——bypass 不再豁免难逆操作

- **日期**：2026-12-06
- **状态**：已接受（业主裁决，Epic #202 G2 / Issue #206）
- **关联**：ADR-027（审批缺省 auto）、ADR-044（plan 层二否定扫描）、#206
- **修订注记（2026-12-14，#217）**：本 ADR 的「任何档位硬拒」自 [ADR-059](adr-059-lane-c-structured-match-and-confirm.md)
  起为「**缺省**任何档位硬拒」——(1) 判定由整串子串匹配改为「命令位 + 参数位」结构化匹配，
  只读命令引用 Lane C 字面量不再误伤；(2) 新增 `approval.laneCConfirm` 配置键，业主列出条目后
  **仅交互档**可逐条人工确认放行（`AlwaysAllow` 不受理）。白名单 L1–L6 条目与 `check-lane-c.sh`
  真相源地位不变。
- **修订注记（2026-12-16，`lane-c-option`）**：本 ADR 决定 1 的「任何档位硬拒」与决定 3 的
  「bypass 对 Lane C 无效」自 [ADR-060](adr-060-lane-c-option-by-mode.md) 起**作废**——
  Lane C 改为**按档位给选项**：`ask` / `auto` / `strict` 三档命中时弹一次确认（`y` 放行本条 /
  `a` 按完整命令文本记住 / `n` 拒绝），`bypass`（缺省档）**直接放行**，`deny` 两档与无 UI 桥
  仍硬拒。三车道分类、`BlastRadiusGate` 挂点、白名单 L1–L6 与 `check-lane-c.sh` 真相源地位不变。

## 背景

`ApprovalMode::AutoApprove`（bypass）原先放行一切 bash，包括难逆操作
（`push --force`、删远端引用、`rm -rf` 出工作区等）。#206 裁定：难逆车道
**根本不开道**——阈值会被调，关死的道不会被说服。

## 决定

1. 新增 `tools::blast_radius`（Code Node：纯静态分类，签名无模型输入，
   AC-7）三车道：
   - **Lane A** 可逆局部（只读 / 界内写）→ 直放；
   - **Lane B** 可逆面宽（越界写 / 未知命令位 fail-closed）→ 需证据或审批；
   - **Lane C** 难逆（白名单 L1–L6）→ **任何档位硬拒**。
2. `BlastRadiusGate` 接进 `ApprovalStack::new`（`LedgerGate` **内层**）：
   任何档位（含 `AutoApprove`/bypass）都先过 Lane 门。
3. **`bypass` 语义修正**：保留名称，语义 = "跳过 Lane B 的证据要求"，
   **对 Lane C 无效**。`/policy` 视图文本已明示（不静默变更）。
4. Lane C 白名单（L1–L6）唯一真相源在 `scripts/check-lane-c.sh`
   `APPROVED_LANES`；变更须业主明示确认（AC-6，R3）。

## Lane C 白名单（业主批准，AC-6）

| # | 模式 | 可逆性依据 |
|---|---|---|
| L1 | `git push --force` / `-f` | 覆写远端历史，协作面不可恢复 |
| L2 | `git push <remote> --delete` | 远端引用（分支/tag）不可恢复 |
| L3 | `rm -rf` 目标出工作区 | 工作区外递归删除不可恢复 |
| L4 | 管道进 shell（`curl|sh` 类） | 远端代码执行 |
| L5 | `git config credential.*` 写 | 凭据面污染 |
| L6 | `pkill`/`killall`/`kill` | 他进程信号不可逆中断 |

## 后果

- **用户可感知语义变更**：bypass 用户跑 `rm -rf /tmp/x` 会被拒。影响面已
  在 `/policy` 视图与帮助文本明示。
- 旧测试 `t196_m2_stack_modes` / `tc_ac5_4` 的 bypass 全放行断言随语义
  更新（测试随语义，非弱化——新断言更强：六档 × 白名单逐条硬拒）。
- `kill <pid>` 按非自身进程 fail-closed 判 C（静态分类无法判定 pid 归属；
  宁可误拒——AC-5 负例集已相应调整）。
- 已知边界：分类是字符串口径（同 `assess_bash` 先例），接受面外向量不
  承诺；漏项由 S 层（#204）评估后按 AC-6 流程补。
